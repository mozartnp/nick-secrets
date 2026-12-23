//! NS-105: a case of controlled repetition, `.nick/repeticao/<caso>/` of the project: the type of
//! the stage, the engine, the state of the code, the answers, the criteria of quality and, in the
//! Review, the known defects and the plan. `parse` and `resolve` are pure; `load` and `list` are
//! the only ones that read `.nick/repeticao/`.

use crate::{
    agents::Engine,
    config::{Key, scan_keys},
    stages::StageType,
    tickets::jira_id_valid,
    variants::{self, Variant},
};
use std::{collections::BTreeMap, path::Path};

/// The folder of the cases in a project.
pub const CASES_DIR: &str = ".nick/repeticao";
/// The file of the keys of a case.
pub const CONF_FILE: &str = "caso.conf";
pub const DESCRIPTION_FILE: &str = "descricao.md";
pub const ANSWERS_FILE: &str = "respostas.md";
pub const CRITERIA_FILE: &str = "criterios.md";
pub const DEFECTS_FILE: &str = "defeitos.md";
pub const PLAN_FILE: &str = "plan.md";
/// The files a case may have, in order of name (the order of the fingerprint).
pub const FILES: [&str; 6] = [
    CONF_FILE,
    CRITERIA_FILE,
    DEFECTS_FILE,
    DESCRIPTION_FILE,
    PLAN_FILE,
    ANSWERS_FILE,
];
/// The largest file of a case that is read (the limit of the plans, `docs::MAX_PLAN_BYTES`).
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// The longest name of a case (the one of a variant).
pub const MAX_NAME_CHARS: usize = 40;

/// The repetitions of each participant, and the time limit of each run, in minutes.
pub const REPETITIONS: std::ops::RangeInclusive<u32> = 2..=10;
pub const TIMEOUT_MINUTES: std::ops::RangeInclusive<u32> = 1..=120;

/// A valid case. The text files are kept as they are (UTF-8 checked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub name: String,
    pub kind: StageType,
    pub engine: Engine,
    /// A ref of the NS-104, another ref or a sha of a commit of the project.
    pub state: String,
    /// Empty: the parent of `state` when it is a `refs/nick/review/*`, `state` itself otherwise.
    pub base: String,
    /// Tech Leader and Review; empty in the PO.
    pub jira_id: String,
    /// PO and Tech Leader; empty in the Review.
    pub title: String,
    /// The names of `VARIANTS`, in their order (`resolve` checks them).
    pub variants: Vec<String>,
    pub repetitions: u32,
    pub timeout_minutes: u32,
    /// `descricao.md` (PO and Tech Leader).
    pub description: Option<String>,
    /// `respostas.md`: the answers to the likely questions of the agent.
    pub answers: Option<String>,
    /// `criterios.md`: never goes to the agent (NS-106 reads it).
    pub criteria: String,
    /// The confirmed items (`- [x]`) of `defeitos.md` (Review): never go to the agent.
    pub defects: Vec<String>,
    /// `plan.md` (Review): the plan the Review got.
    pub plan: Option<String>,
    /// `fingerprint` of the files.
    pub fingerprint: String,
}

/// The types a case accepts (the ones that spend less and use no external MCP).
pub const TYPES: [StageType; 3] = [StageType::Po, StageType::TechLeader, StageType::Review];

/// A key of `caso.conf`, read by `config::scan_keys` like the ones of `variant.conf`.
const fn key(name: &'static str) -> Key {
    Key {
        name,
        default: "",
        note: "",
        comment: "",
        label: name,
    }
}
/// The keys of `caso.conf`, all required.
const CASE_KEYS: &[Key] = &[
    key("TYPE"),
    key("ENGINE"),
    key("STATE"),
    key("BASE"),
    key("JIRA_ID"),
    key("TITLE"),
    key("VARIANTS"),
    key("REPETITIONS"),
    key("TIMEOUT_MINUTES"),
];

/// FNV-1a (`variants::fnv1a`) of the name and the content of each file, in order of name.
pub fn fingerprint(files: &BTreeMap<String, Vec<u8>>) -> String {
    variants::fnv1a(
        files
            .iter()
            .flat_map(|(name, bytes)| [name.as_bytes(), bytes.as_slice()]),
    )
}

/// The confirmed defects of a `defeitos.md` (the checklist of the NS-104): the text of each
/// `- [x]` (or `- [X]`) item, trimmed.
pub fn confirmed_defects(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("- [")?;
            let rest = rest
                .strip_prefix("x] ")
                .or_else(|| rest.strip_prefix("X] "))?;
            Some(rest.trim().to_string()).filter(|t| !t.is_empty())
        })
        .collect()
}

/// Whether `value` can name a commit for git without being read as an option: not empty, no
/// space nor control character, and not starting with `-`.
fn revision_ok(value: &str) -> bool {
    !value.starts_with('-') && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A text file of the case: `None` when absent, the problem when it is not UTF-8.
fn text(
    files: &BTreeMap<String, Vec<u8>>,
    name: &str,
    problems: &mut Vec<String>,
) -> Option<String> {
    let bytes = files.get(name)?;
    match String::from_utf8(bytes.clone()) {
        Ok(text) => Some(text),
        Err(_) => {
            problems.push(format!("{name}: o texto não é UTF-8."));
            None
        }
    }
}

/// Top-level Markdown list items with their indented continuation lines.
pub fn criteria_items(text: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut continuing = false;
    for line in text.lines() {
        if continuing && line.starts_with([' ', '\t']) && !line.trim().is_empty() {
            let last = items.last_mut().unwrap();
            last.push(' ');
            last.push_str(line.trim());
            continue;
        }
        continuing = false;
        let Some((marker, body)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        if !matches!(marker, "-" | "*")
            && !marker
                .strip_suffix('.')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let body = body.trim();
        let item = body.strip_prefix("[ ]").unwrap_or(body).trim();
        if !item.is_empty() {
            items.push(item.into());
            continuing = true;
        }
    }
    items
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// The case `name` from its `files` (name → bytes), without reading the disk. The problems, one by
/// message, in PT-BR, with the file and the key.
pub fn parse(name: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Case, Vec<String>> {
    if !jira_id_valid(name) || name.chars().count() > MAX_NAME_CHARS {
        return Err(vec![format!("Nome do caso inválido: '{name}'.")]);
    }
    let Some(conf) = files.get(CONF_FILE) else {
        return Err(vec![format!("{CONF_FILE}: o arquivo é obrigatório.")]);
    };
    let loaded = scan_keys(CASE_KEYS, CONF_FILE.as_bytes(), conf).0;
    let value = |key: &str| {
        loaded
            .values
            .iter()
            .rev()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_slice())
    };
    let missing: Vec<String> = CASE_KEYS
        .iter()
        .filter(|k| value(k.name).is_none())
        .map(|k| {
            format!(
                "{CONF_FILE}: falta a chave {} no formato KEY=\"valor\".",
                k.name
            )
        })
        .collect();
    if !missing.is_empty() {
        return Err(missing);
    }
    let mut problems = Vec::new();
    let get = |key: &str, problems: &mut Vec<String>| match std::str::from_utf8(value(key).unwrap())
    {
        Ok(v) => v.to_string(),
        Err(_) => {
            problems.push(format!("{CONF_FILE}: {key} não é UTF-8."));
            String::new()
        }
    };
    let kind_text = get("TYPE", &mut problems);
    let kind = TYPES.into_iter().find(|t| t.key() == kind_text);
    if kind.is_none() {
        problems.push(format!(
            "{CONF_FILE}: TYPE precisa ser po, tech_leader ou review."
        ));
    }
    let engine_text = get("ENGINE", &mut problems);
    let engine = Engine::ALL.into_iter().find(|e| e.key() == engine_text);
    if engine.is_none() {
        problems.push(format!("{CONF_FILE}: ENGINE precisa ser claude ou codex."));
    }
    let state = get("STATE", &mut problems);
    let base = get("BASE", &mut problems);
    if state.is_empty() {
        problems.push(format!("{CONF_FILE}: STATE não pode ser vazio."));
    }
    for (key, v) in [("STATE", &state), ("BASE", &base)] {
        if !v.is_empty() && !revision_ok(v) {
            problems.push(format!(
                "{CONF_FILE}: {key} precisa ser uma ref ou um sha de commit, sem espaço e sem \
                 começar com '-'."
            ));
        }
    }
    let jira_id = get("JIRA_ID", &mut problems);
    let title = get("TITLE", &mut problems);
    let variants_text = get("VARIANTS", &mut problems);
    let mut names: Vec<String> = Vec::new();
    if !variants_text.is_empty() {
        for n in variants_text.split(',') {
            if n == "padrao" {
                problems.push(format!(
                    "{CONF_FILE}: VARIANTS não aceita padrao (o padrão sempre participa)."
                ));
            } else if !jira_id_valid(n) || n.chars().count() > MAX_NAME_CHARS {
                problems.push(format!(
                    "{CONF_FILE}: VARIANTS tem um nome inválido: '{n}'."
                ));
            } else if names.iter().any(|seen| seen == n) {
                problems.push(format!("{CONF_FILE}: VARIANTS repete a variante {n}."));
            } else {
                names.push(n.to_string());
            }
        }
    }
    let number = |key: &str, range: std::ops::RangeInclusive<u32>, problems: &mut Vec<String>| {
        let parsed = get(key, problems)
            .parse::<u32>()
            .ok()
            .filter(|n| range.contains(n));
        if parsed.is_none() {
            problems.push(format!(
                "{CONF_FILE}: {key} precisa ser de {} a {}.",
                range.start(),
                range.end()
            ));
        }
        parsed.unwrap_or_default()
    };
    let repetitions = number("REPETITIONS", REPETITIONS, &mut problems);
    let timeout_minutes = number("TIMEOUT_MINUTES", TIMEOUT_MINUTES, &mut problems);

    let description = text(files, DESCRIPTION_FILE, &mut problems);
    let answers = text(files, ANSWERS_FILE, &mut problems);
    let criteria = text(files, CRITERIA_FILE, &mut problems);
    let defects_text = text(files, DEFECTS_FILE, &mut problems);
    let plan = text(files, PLAN_FILE, &mut problems);
    if criteria.as_deref().is_none_or(blank)
        && !problems.iter().any(|p| p.starts_with(CRITERIA_FILE))
    {
        problems.push(format!(
            "{CRITERIA_FILE}: o arquivo é obrigatório e não pode ser vazio."
        ));
    }
    if let Some(text) = criteria.as_deref()
        && !blank(text)
        && criteria_items(text).is_empty()
    {
        problems.push(format!(
            r#"{CRITERIA_FILE}: nenhum critério em lista (use "- " ou "1. ")."#
        ));
    }
    let mut defects = Vec::new();
    if let Some(kind) = kind {
        let key = kind.key();
        let review = kind == StageType::Review;
        let required = |file: &str, present: bool, problems: &mut Vec<String>| {
            if !present && !problems.iter().any(|p| p.starts_with(file)) {
                problems.push(format!("{file}: o arquivo é obrigatório no tipo {key}."));
            }
        };
        let forbidden = |file: &str, problems: &mut Vec<String>| {
            if files.contains_key(file) {
                problems.push(format!("{file}: o arquivo não pode existir no tipo {key}."));
            }
        };
        if review {
            forbidden(DESCRIPTION_FILE, &mut problems);
            required(
                DEFECTS_FILE,
                defects_text.as_deref().is_some_and(|t| !blank(t)),
                &mut problems,
            );
            required(
                PLAN_FILE,
                plan.as_deref().is_some_and(|t| !blank(t)),
                &mut problems,
            );
            if let Some(t) = defects_text.as_deref().filter(|t| !blank(t)) {
                defects = confirmed_defects(t);
                if defects.is_empty() {
                    problems.push(format!(
                        "{DEFECTS_FILE}: marque [x] em ao menos um defeito confirmado."
                    ));
                }
            }
            if !title.is_empty() {
                problems.push(format!(
                    "{CONF_FILE}: TITLE precisa ser vazio no tipo {key}."
                ));
            }
        } else {
            required(
                DESCRIPTION_FILE,
                description.as_deref().is_some_and(|t| !blank(t)),
                &mut problems,
            );
            required(
                ANSWERS_FILE,
                answers.as_deref().is_some_and(|t| !blank(t)),
                &mut problems,
            );
            forbidden(DEFECTS_FILE, &mut problems);
            forbidden(PLAN_FILE, &mut problems);
            if blank(&title) {
                problems.push(format!("{CONF_FILE}: TITLE é obrigatório no tipo {key}."));
            }
        }
        if kind == StageType::Po {
            if !jira_id.is_empty() {
                problems.push(format!(
                    "{CONF_FILE}: JIRA_ID precisa ser vazio no tipo {key}."
                ));
            }
        } else if jira_id.is_empty() {
            problems.push(format!("{CONF_FILE}: JIRA_ID é obrigatório no tipo {key}."));
        } else if !jira_id_valid(&jira_id) {
            problems.push(format!("{CONF_FILE}: JIRA_ID inválido: '{jira_id}'."));
        }
    }
    let (Some(kind), Some(engine), true) = (kind, engine, problems.is_empty()) else {
        return Err(problems);
    };
    Ok(Case {
        name: name.to_string(),
        kind,
        engine,
        state,
        base,
        jira_id,
        title,
        variants: names,
        repetitions,
        timeout_minutes,
        description,
        answers,
        criteria: criteria.unwrap_or_default(),
        defects,
        plan,
        fingerprint: fingerprint(files),
    })
}

/// The variants of `case` among the valid ones of the project (`variants::load_all`): each one
/// must exist, have the engine of the case and the stage of its type, in the order of
/// `VARIANTS`. `warnings`: the ones of the invalid variants, shown when one of the case is
/// missing.
pub fn resolve(
    case: &Case,
    valid: &[Variant],
    warnings: &[String],
) -> Result<Vec<Variant>, Vec<String>> {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for name in &case.variants {
        let Some(v) = valid.iter().find(|v| &v.name == name) else {
            let prefix = format!("Variante {name}:");
            let why: Vec<_> = warnings
                .iter()
                .filter(|w| w.starts_with(&prefix))
                .map(String::as_str)
                .collect();
            problems.push(if why.is_empty() {
                format!("{CONF_FILE}: a variante {name} não existe ou é inválida.")
            } else {
                format!(
                    "{CONF_FILE}: a variante {name} não existe ou é inválida ({}).",
                    why.join(" ")
                )
            });
            continue;
        };
        if v.engine != case.engine {
            problems.push(format!(
                "{CONF_FILE}: a variante {name} é do motor {}, e o caso é do {}.",
                v.engine.key(),
                case.engine.key()
            ));
        } else if !v.stages.contains(&case.kind.stage()) {
            problems.push(format!(
                "{CONF_FILE}: a variante {name} não tem a etapa {} em STAGES.",
                case.kind.stage().key()
            ));
        } else {
            found.push(v.clone());
        }
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

/// The known files of the case folder `dir`, each at most `MAX_FILE_BYTES`; the others are not
/// part of the case (nor of its fingerprint).
fn read_files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, Vec<String>> {
    let mut files = BTreeMap::new();
    let mut problems = Vec::new();
    for name in FILES {
        let path = dir.join(name);
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => problems.push(format!("{name}: {e}.")),
            Ok(m) if !m.is_file() => problems.push(format!("{name}: não é um arquivo.")),
            Ok(m) if m.len() > MAX_FILE_BYTES => {
                problems.push(format!("{name}: o arquivo passa de 1 MiB."))
            }
            Ok(_) => match std::fs::read(&path) {
                Ok(bytes) => {
                    files.insert(name.to_string(), bytes);
                }
                Err(e) => problems.push(format!("{name}: {e}.")),
            },
        }
    }
    if problems.is_empty() {
        Ok(files)
    } else {
        Err(problems)
    }
}

/// The case `name` of `project`, with its variants.
pub fn load(project: &Path, name: &str) -> Result<(Case, Vec<Variant>), Vec<String>> {
    load_with(project, name, &variants::load_all(project))
}

/// `load` with the variants of the project already read (`variants::load_all`), so the list
/// reads them once and not once per case.
fn load_with(
    project: &Path,
    name: &str,
    (valid, warnings): &(Vec<Variant>, Vec<String>),
) -> Result<(Case, Vec<Variant>), Vec<String>> {
    if !jira_id_valid(name) || name.chars().count() > MAX_NAME_CHARS {
        return Err(vec![format!("Nome do caso inválido: '{name}'.")]);
    }
    let root = project.join(CASES_DIR);
    let dir = root.join(name);
    if !dir.is_dir() {
        return Err(vec![format!(
            "O caso {name} não existe em {}.",
            root.display()
        )]);
    }
    let case = parse(name, &read_files(&dir)?)?;
    let variants = resolve(&case, valid, warnings)?;
    Ok((case, variants))
}

/// A case of the list: its name and what `load` gave.
pub type Listed = (String, Result<(Case, Vec<Variant>), Vec<String>>);

/// Every case of `project` (each folder of `.nick/repeticao/`), in order of name, each one loaded
/// (`load`). No folder: none. `Err`: the folder could not be read.
pub fn list(project: &Path) -> Result<Vec<Listed>, String> {
    let root = project.join(CASES_DIR);
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("Não consegui ler {}: {e}.", root.display())),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Não consegui ler {}: {e}.", root.display()))?;
        if entry.path().is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    let variants = variants::load_all(project);
    Ok(names
        .into_iter()
        .map(|name| {
            let loaded = load_with(project, &name, &variants);
            (name, loaded)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Stage;

    pub(crate) fn files(entries: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
            .collect()
    }

    fn conf(kind: &str, engine: &str, jira: &str, title: &str, variants: &str) -> String {
        format!(
            "# caso de exemplo\nTYPE=\"{kind}\"\nENGINE=\"{engine}\"\nSTATE=\"refs/nick/review/NS-1/1\"\n\
             BASE=\"\"\nJIRA_ID=\"{jira}\"\nTITLE=\"{title}\"\nVARIANTS=\"{variants}\"\n\
             REPETITIONS=\"3\"\nTIMEOUT_MINUTES=\"30\"\n"
        )
    }

    const DEFECTS: &str = "# Defeitos\n\n- [x] (alta) falta o teste do prazo\n- [ ] (baixa) nome ruim\n- [X] (média) erro calado\n";

    fn po() -> BTreeMap<String, Vec<u8>> {
        files(&[
            (CONF_FILE, &conf("po", "claude", "", "Pedido", "")),
            (DESCRIPTION_FILE, "descrição"),
            (ANSWERS_FILE, "respostas"),
            (CRITERIA_FILE, "- critérios"),
        ])
    }
    fn tech_leader() -> BTreeMap<String, Vec<u8>> {
        files(&[
            (
                CONF_FILE,
                &conf("tech_leader", "codex", "NS-1", "Tarefa", "a,b"),
            ),
            (DESCRIPTION_FILE, "contexto"),
            (ANSWERS_FILE, "respostas"),
            (CRITERIA_FILE, "- critérios"),
        ])
    }
    fn review() -> BTreeMap<String, Vec<u8>> {
        files(&[
            (CONF_FILE, &conf("review", "codex", "NS-1", "", "a")),
            (CRITERIA_FILE, "- critérios"),
            (DEFECTS_FILE, DEFECTS),
            (PLAN_FILE, "# plano"),
        ])
    }

    fn problems(name: &str, f: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
        parse(name, f).expect_err("invalid")
    }

    #[test]
    fn rejects_prose_without_criteria() {
        let mut files = po();
        files.insert(CRITERIA_FILE.into(), b"no list".to_vec());
        assert!(
            problems("po", &files)
                .iter()
                .any(|s| s.contains("nenhum critério em lista"))
        );
    }
    #[test]
    fn a_valid_case_of_each_type() {
        let c = parse("ns1-po", &po()).unwrap();
        assert_eq!(
            (c.kind, c.engine, c.title.as_str(), c.jira_id.as_str()),
            (StageType::Po, Engine::Claude, "Pedido", "")
        );
        assert_eq!(c.description.as_deref(), Some("descrição"));
        assert_eq!(c.answers.as_deref(), Some("respostas"));
        assert_eq!((c.repetitions, c.timeout_minutes), (3, 30));
        assert!(c.variants.is_empty() && c.defects.is_empty() && c.plan.is_none());
        let c = parse("ns1-tl", &tech_leader()).unwrap();
        assert_eq!(
            (c.kind, c.jira_id.as_str()),
            (StageType::TechLeader, "NS-1")
        );
        assert_eq!(c.variants, ["a", "b"]);
        let c = parse("ns1-r1", &review()).unwrap();
        assert_eq!((c.kind, c.engine), (StageType::Review, Engine::Codex));
        assert_eq!(c.state, "refs/nick/review/NS-1/1");
        assert_eq!(c.base, "");
        assert_eq!(c.plan.as_deref(), Some("# plano"));
        assert_eq!(
            c.defects,
            ["(alta) falta o teste do prazo", "(média) erro calado"]
        );
        assert_eq!(c.answers, None, "respostas.md is optional in the Review");
        assert_eq!(c.criteria, "- critérios");
        let mut with_answers = review();
        with_answers.insert(ANSWERS_FILE.into(), b"r".to_vec());
        assert_eq!(
            parse("ns1-r1", &with_answers).unwrap().answers.as_deref(),
            Some("r")
        );
    }

    #[test]
    fn the_name_is_checked_like_the_one_of_a_variant() {
        for bad in ["a/b", "a..b", ".", "", "a b", &"a".repeat(41)] {
            assert_eq!(
                problems(bad, &po()),
                [format!("Nome do caso inválido: '{bad}'.")]
            );
        }
        assert!(parse(&"a".repeat(40), &po()).is_ok());
    }

    #[test]
    fn each_missing_key_is_named() {
        for k in CASE_KEYS {
            let text = String::from_utf8(po()[CONF_FILE].clone()).unwrap();
            let line = text
                .lines()
                .find(|l| l.starts_with(&format!("{}=", k.name)))
                .unwrap()
                .to_string();
            let mut f = po();
            f.insert(
                CONF_FILE.into(),
                text.replace(&format!("{line}\n"), "").into_bytes(),
            );
            assert_eq!(
                problems("c", &f),
                [format!(
                    "caso.conf: falta a chave {} no formato KEY=\"valor\".",
                    k.name
                )],
                "{}",
                k.name
            );
        }
        let mut f = po();
        f.insert(CONF_FILE.into(), b"TYPE=po\n".to_vec());
        let all = problems("c", &f);
        assert_eq!(all.len(), CASE_KEYS.len(), "{all:?}");
    }

    #[test]
    fn each_invalid_value_is_named() {
        let cases: &[(&str, &str, &str)] = &[
            (
                "TYPE=\"po\"",
                "TYPE=\"po_jira\"",
                "caso.conf: TYPE precisa ser po, tech_leader ou review.",
            ),
            (
                "TYPE=\"po\"",
                "TYPE=\"development\"",
                "caso.conf: TYPE precisa ser po, tech_leader ou review.",
            ),
            (
                "ENGINE=\"claude\"",
                "ENGINE=\"gpt\"",
                "caso.conf: ENGINE precisa ser claude ou codex.",
            ),
            (
                "STATE=\"refs/nick/review/NS-1/1\"",
                "STATE=\"\"",
                "caso.conf: STATE não pode ser vazio.",
            ),
            (
                "STATE=\"refs/nick/review/NS-1/1\"",
                "STATE=\"--output=x\"",
                "caso.conf: STATE precisa ser uma ref ou um sha de commit, sem espaço e sem começar com '-'.",
            ),
            (
                "STATE=\"refs/nick/review/NS-1/1\"",
                "STATE=\"a b\"",
                "caso.conf: STATE precisa ser uma ref ou um sha de commit, sem espaço e sem começar com '-'.",
            ),
            (
                "BASE=\"\"",
                "BASE=\"-x\"",
                "caso.conf: BASE precisa ser uma ref ou um sha de commit, sem espaço e sem começar com '-'.",
            ),
            (
                "JIRA_ID=\"\"",
                "JIRA_ID=\"NS-1\"",
                "caso.conf: JIRA_ID precisa ser vazio no tipo po.",
            ),
            (
                "TITLE=\"Pedido\"",
                "TITLE=\"  \"",
                "caso.conf: TITLE é obrigatório no tipo po.",
            ),
            (
                "VARIANTS=\"\"",
                "VARIANTS=\"padrao\"",
                "caso.conf: VARIANTS não aceita padrao (o padrão sempre participa).",
            ),
            (
                "VARIANTS=\"\"",
                "VARIANTS=\"a,,b\"",
                "caso.conf: VARIANTS tem um nome inválido: ''.",
            ),
            (
                "VARIANTS=\"\"",
                "VARIANTS=\"a/b\"",
                "caso.conf: VARIANTS tem um nome inválido: 'a/b'.",
            ),
            (
                "VARIANTS=\"\"",
                "VARIANTS=\"a,a\"",
                "caso.conf: VARIANTS repete a variante a.",
            ),
            (
                "REPETITIONS=\"3\"",
                "REPETITIONS=\"1\"",
                "caso.conf: REPETITIONS precisa ser de 2 a 10.",
            ),
            (
                "REPETITIONS=\"3\"",
                "REPETITIONS=\"11\"",
                "caso.conf: REPETITIONS precisa ser de 2 a 10.",
            ),
            (
                "REPETITIONS=\"3\"",
                "REPETITIONS=\"três\"",
                "caso.conf: REPETITIONS precisa ser de 2 a 10.",
            ),
            (
                "TIMEOUT_MINUTES=\"30\"",
                "TIMEOUT_MINUTES=\"0\"",
                "caso.conf: TIMEOUT_MINUTES precisa ser de 1 a 120.",
            ),
            (
                "TIMEOUT_MINUTES=\"30\"",
                "TIMEOUT_MINUTES=\"121\"",
                "caso.conf: TIMEOUT_MINUTES precisa ser de 1 a 120.",
            ),
        ];
        for (from, to, message) in cases {
            let mut f = po();
            let text = String::from_utf8(f[CONF_FILE].clone()).unwrap();
            assert!(text.contains(from), "{from}");
            f.insert(CONF_FILE.into(), text.replace(from, to).into_bytes());
            assert_eq!(problems("c", &f), [message.to_string()], "{to}");
        }
        let mut f = tech_leader();
        let text = String::from_utf8(f[CONF_FILE].clone()).unwrap();
        f.insert(
            CONF_FILE.into(),
            text.replace("JIRA_ID=\"NS-1\"", "JIRA_ID=\"\"")
                .into_bytes(),
        );
        assert_eq!(
            problems("c", &f),
            ["caso.conf: JIRA_ID é obrigatório no tipo tech_leader."]
        );
        f.insert(
            CONF_FILE.into(),
            text.replace("JIRA_ID=\"NS-1\"", "JIRA_ID=\"a/b\"")
                .into_bytes(),
        );
        assert_eq!(problems("c", &f), ["caso.conf: JIRA_ID inválido: 'a/b'."]);
        let mut f = review();
        let text = String::from_utf8(f[CONF_FILE].clone()).unwrap();
        f.insert(
            CONF_FILE.into(),
            text.replace("TITLE=\"\"", "TITLE=\"x\"").into_bytes(),
        );
        assert_eq!(
            problems("c", &f),
            ["caso.conf: TITLE precisa ser vazio no tipo review."]
        );
    }

    #[test]
    fn each_required_file_and_each_forbidden_one_is_named() {
        for (base, file, message) in [
            (po(), CONF_FILE, "caso.conf: o arquivo é obrigatório."),
            (
                po(),
                DESCRIPTION_FILE,
                "descricao.md: o arquivo é obrigatório no tipo po.",
            ),
            (
                po(),
                ANSWERS_FILE,
                "respostas.md: o arquivo é obrigatório no tipo po.",
            ),
            (
                po(),
                CRITERIA_FILE,
                "criterios.md: o arquivo é obrigatório e não pode ser vazio.",
            ),
            (
                tech_leader(),
                DESCRIPTION_FILE,
                "descricao.md: o arquivo é obrigatório no tipo tech_leader.",
            ),
            (
                review(),
                DEFECTS_FILE,
                "defeitos.md: o arquivo é obrigatório no tipo review.",
            ),
            (
                review(),
                PLAN_FILE,
                "plan.md: o arquivo é obrigatório no tipo review.",
            ),
            (
                review(),
                CRITERIA_FILE,
                "criterios.md: o arquivo é obrigatório e não pode ser vazio.",
            ),
        ] {
            let mut f = base.clone();
            f.remove(file);
            assert_eq!(problems("c", &f), [message], "{file}");
            if file != CONF_FILE {
                f.insert(file.into(), b" \n\t".to_vec());
                assert_eq!(problems("c", &f), [message], "{file} blank");
            }
        }
        for (base, file, kind) in [
            (po(), DEFECTS_FILE, "po"),
            (po(), PLAN_FILE, "po"),
            (tech_leader(), PLAN_FILE, "tech_leader"),
            (tech_leader(), DEFECTS_FILE, "tech_leader"),
            (review(), DESCRIPTION_FILE, "review"),
        ] {
            let mut f = base.clone();
            f.insert(file.into(), b"x".to_vec());
            assert_eq!(
                problems("c", &f),
                [format!(
                    "{file}: o arquivo não pode existir no tipo {kind}."
                )]
            );
        }
        let mut f = po();
        f.insert(DESCRIPTION_FILE.into(), vec![0xff, 0xfe]);
        assert_eq!(problems("c", &f), ["descricao.md: o texto não é UTF-8."]);
    }

    #[test]
    fn a_review_needs_a_confirmed_defect() {
        let mut f = review();
        f.insert(
            DEFECTS_FILE.into(),
            b"- [ ] (alta) x\n- [ ] (baixa) y\n".to_vec(),
        );
        assert_eq!(
            problems("c", &f),
            ["defeitos.md: marque [x] em ao menos um defeito confirmado."]
        );
        assert_eq!(
            confirmed_defects("- [x] a\n  - [X]  b  \n* [x] c\n- [ ] d\n-[x] e\n"),
            ["a", "b"]
        );
    }

    #[test]
    fn the_problems_are_all_given_at_once() {
        let mut f = review();
        f.remove(PLAN_FILE);
        f.insert(DESCRIPTION_FILE.into(), b"x".to_vec());
        let text = String::from_utf8(f[CONF_FILE].clone()).unwrap();
        f.insert(
            CONF_FILE.into(),
            text.replace("\"3\"", "\"0\"").into_bytes(),
        );
        assert_eq!(problems("c", &f).len(), 3);
    }

    #[test]
    fn the_fingerprint_is_stable_and_sees_every_file() {
        let base = fingerprint(&review());
        assert_eq!(base, fingerprint(&review()));
        assert_eq!(parse("c", &review()).unwrap().fingerprint, base);
        assert_eq!(base.len(), 16);
        for file in [CONF_FILE, CRITERIA_FILE, DEFECTS_FILE, PLAN_FILE] {
            let mut f = review();
            f.get_mut(file).unwrap().push(b'\n');
            assert_ne!(fingerprint(&f), base, "{file}");
        }
        let mut f = review();
        f.insert(ANSWERS_FILE.into(), Vec::new());
        assert_ne!(fingerprint(&f), base, "a new file, even empty");
        // The limits between the name and the content count.
        assert_ne!(
            fingerprint(&files(&[("ab", "c")])),
            fingerprint(&files(&[("a", "bc")]))
        );
        assert_eq!(
            fingerprint(&files(&[("a", "x")])),
            variants::fnv1a([b"a".as_slice(), b"x"])
        );
    }

    fn variant(name: &str, engine: Engine, stages: Vec<Stage>) -> Variant {
        Variant {
            name: name.into(),
            engine,
            stages,
            model: "m".into(),
            effort: String::new(),
            templates: Default::default(),
            alternate: false,
        }
    }

    #[test]
    fn the_variants_must_exist_with_the_engine_and_the_stage() {
        let case = parse("c", &tech_leader()).unwrap();
        let a = variant("a", Engine::Codex, vec![Stage::TechLeader]);
        let b = variant("b", Engine::Codex, vec![Stage::TechLeader, Stage::Review]);
        assert_eq!(
            resolve(&case, &[b.clone(), a.clone()], &[]).unwrap(),
            [a.clone(), b.clone()],
            "in the order of VARIANTS"
        );
        assert_eq!(
            resolve(
                &case,
                std::slice::from_ref(&a),
                &["Variante b: valor inválido em MODEL".into()]
            )
            .unwrap_err(),
            [
                "caso.conf: a variante b não existe ou é inválida (Variante b: valor inválido em MODEL)."
            ]
        );
        assert_eq!(
            resolve(&case, std::slice::from_ref(&a), &[]).unwrap_err(),
            ["caso.conf: a variante b não existe ou é inválida."]
        );
        let other = variant("b", Engine::Claude, vec![Stage::TechLeader]);
        assert_eq!(
            resolve(&case, &[a.clone(), other], &[]).unwrap_err(),
            ["caso.conf: a variante b é do motor claude, e o caso é do codex."]
        );
        let po_only = variant("b", Engine::Codex, vec![Stage::Po]);
        assert_eq!(
            resolve(&case, &[a, po_only], &[]).unwrap_err(),
            ["caso.conf: a variante b não tem a etapa tech_leader em STAGES."]
        );
    }
}
