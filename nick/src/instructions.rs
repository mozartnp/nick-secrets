//! The standard of the instructions of a project (NS-92), with no screen and no write: the names
//! of its files, its size limits, the templates the nick writes when a project adopts it (the
//! writes are in docs.rs, `adopt_instructions`), the read of the state of a project (`inspect`,
//! from the disk at each call), the check (`check`, pure: what the NS-94 will reuse) and the
//! fingerprint of the files loaded in every session (`fingerprint`, the "before" and the "after"
//! of a cleanup in the database). The standard itself is `STANDARD_TEMPLATE`, written to the
//! folder of the ticket of migration (`docs::write_migration_standard`), never to the project.

use std::collections::BTreeMap;
use std::path::Path;

use crate::docs::NICK_DIR_NAME;

/// Read in every session, by Claude and by Codex: the rules of every task and the index.
pub const AGENTS_FILE: &str = "AGENTS.md";
/// When there, only the import of `AGENTS_FILE` (`@AGENTS.md`).
pub const CLAUDE_FILE: &str = "CLAUDE.md";
/// The rules of code (piloto do siga, NS-92): read by who writes, changes or reviews code.
pub const QUALITY_FILE: &str = "QUALITY.md";
/// Keeps no rule: removed, or a short presentation.
pub const ABOUT_FILE: &str = "ABOUT.md";
/// The history of the decisions, inside `NICK_DIR_NAME` (versioned).
pub const HISTORY_FILE: &str = "HISTORY.md";
/// The rules of one subject each, read on demand.
pub const RULES_DIR: &str = "docs/regras";
/// The line of `.nick/.gitignore` that versions the history.
pub const HISTORY_LINE: &str = "!HISTORY.md";
/// The import of `AGENTS_FILE` by Claude Code.
pub const IMPORT_LINE: &str = "@AGENTS.md";

/// `AGENTS.md` + `CLAUDE.md`: half of the default limit of Codex (`project_doc_max_bytes`, 32
/// KiB), the smaller of the two engines (official docs, 2026-12-22).
pub const ALWAYS_MAX_BYTES: u64 = 16 * 1024;
/// Each `docs/regras/*.md` (a warning, not a failure: not read in every session).
pub const RULE_MAX_BYTES: u64 = 8 * 1024;
/// The standard (`STANDARD_TEMPLATE`): read once, by the Tech Leader of a migration, from the
/// folder of the ticket, never in every session.
pub const STANDARD_MAX_BYTES: u64 = 12 * 1024;
/// Each record of the history (the NS-94 checks it).
pub const RECORD_MAX_LINES: usize = 6;
/// `ABOUT.md`, when there.
pub const ABOUT_MAX_BYTES: u64 = 4 * 1024;
/// The `QUALITY.md`: read whole by the Dev and the Review in every session (piloto do siga).
pub const QUALITY_MAX_BYTES: u64 = 16 * 1024;

pub const AGENTS_TEMPLATE: &str = include_str!("instructions/AGENTS.md");
pub const CLAUDE_TEMPLATE: &str = include_str!("instructions/CLAUDE.md");
pub const HISTORY_TEMPLATE: &str = include_str!("instructions/HISTORY.md");
pub const STANDARD_TEMPLATE: &str = include_str!("instructions/instrucoes.md");
pub const QUALITY_TEMPLATE: &str = include_str!("instructions/QUALITY.md");

/// `.nick/HISTORY.md`, relative to the project.
pub fn history_path() -> String {
    format!("{NICK_DIR_NAME}/{HISTORY_FILE}")
}

/// `.nick/.gitignore`, relative to the project.
pub fn gitignore_path() -> String {
    format!("{NICK_DIR_NAME}/.gitignore")
}

/// A file loaded in every session: its size and the identity of its content
/// (`variants::fnv1a`: not security, only identity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub bytes: u64,
    pub id: String,
}

/// The `.nick/.gitignore` of the project and the history (`inspect`): the line `!HISTORY.md`
/// read in the file, and what git does with it read in git itself (review of the NS-92, round
/// 2: the rules of every `.gitignore`, of the config and of the machine count, so the nick does
/// not interpret them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gitignore {
    /// No `.nick/.gitignore`.
    Missing,
    /// The file without the line: appending it is the fix (`Item::HistoryLine`).
    NoLine,
    /// The line is there, but git still ignores the history, by the rule it gives
    /// (`<source>:<line>:<pattern>`): a conflict to fix by hand.
    Ignored(String),
    /// The line is there, and git could not say (the error, in one line): not counted as passed.
    Unchecked(String),
    /// The line is there and git does not ignore the history (or the project is not in git).
    Versioned,
}

/// The state of the instructions of a project, read by `inspect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub agents: Option<Loaded>,
    pub claude: Option<Loaded>,
    /// Whether the `CLAUDE.md` holds only the import (`is_import_only`); false without one.
    pub claude_import_only: bool,
    /// Whether the `CLAUDE.md` has rules of its own (`has_rules`); false without one.
    pub claude_has_rules: bool,
    /// The size of each other file, when it is there.
    pub about: Option<u64>,
    pub history: Option<u64>,
    pub quality: Option<u64>,
    pub gitignore: Gitignore,
    /// The `docs/regras/*.md` over `RULE_MAX_BYTES`, by name.
    pub large_rules: Vec<(String, u64)>,
}

impl Report {
    /// `AGENTS.md` + `CLAUDE.md`, in bytes.
    pub fn always_bytes(&self) -> u64 {
        [&self.agents, &self.claude]
            .into_iter()
            .flatten()
            .map(|file| file.bytes)
            .sum()
    }
}

/// Why a project does not follow the standard (`check`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    NoAgents,
    ClaudeNotImport,
    AlwaysTooLarge(u64),
    NoQuality,
    QualityTooLarge(u64),
    NoHistory,
    NoHistoryLine,
    /// The line is there, but git still ignores the history, by this rule.
    HistoryIgnored(String),
    /// The line is there, but git could not say whether it ignores the history (the error).
    HistoryUnchecked(String),
    AboutTooLarge(u64),
}

impl Failure {
    /// The message, in PT-BR, with the file and how much it passed.
    pub fn message(&self) -> String {
        match self {
            Failure::NoAgents => format!("Falta o {AGENTS_FILE} na raiz do projeto."),
            Failure::ClaudeNotImport => format!(
                "O {CLAUDE_FILE} deve ter só a linha {IMPORT_LINE} (além de linhas em branco e \
                 comentários): cada regra fica só no {AGENTS_FILE}."
            ),
            Failure::AlwaysTooLarge(bytes) => format!(
                "{AGENTS_FILE} + {CLAUDE_FILE} têm {}; o limite é {}.",
                sized(*bytes),
                sized(ALWAYS_MAX_BYTES)
            ),
            Failure::NoQuality => format!("Falta o {QUALITY_FILE} na raiz do projeto."),
            Failure::QualityTooLarge(bytes) => format!(
                "O {QUALITY_FILE} tem {}; o limite é {}.",
                sized(*bytes),
                sized(QUALITY_MAX_BYTES)
            ),
            Failure::NoHistory => format!("Falta o {}.", history_path()),
            Failure::NoHistoryLine => format!(
                "O {} não tem a linha {HISTORY_LINE}: o histórico ficaria fora do git.",
                gitignore_path()
            ),
            Failure::HistoryIgnored(rule) => format!(
                "O {} tem a linha {HISTORY_LINE}, mas o git ainda ignora o histórico pela regra \
                 {rule}: ajuste à mão.",
                gitignore_path()
            ),
            Failure::HistoryUnchecked(error) => format!(
                "Não deu para conferir com o git se o {} é versionado: {error}.",
                history_path()
            ),
            Failure::AboutTooLarge(bytes) => format!(
                "O {ABOUT_FILE} tem {}; o limite é {}.",
                sized(*bytes),
                sized(ABOUT_MAX_BYTES)
            ),
        }
    }
}

/// `41,2 KiB (42189 bytes)`; a limit, a whole number of KiB, as `16 KiB (16384 bytes)`.
fn sized(bytes: u64) -> String {
    if [
        ALWAYS_MAX_BYTES,
        RULE_MAX_BYTES,
        ABOUT_MAX_BYTES,
        QUALITY_MAX_BYTES,
    ]
    .contains(&bytes)
    {
        format!("{} KiB ({bytes} bytes)", bytes / 1024)
    } else {
        format!("{} ({bytes} bytes)", kib(bytes))
    }
}

/// A `docs/regras/*.md` over its limit: said, never a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub file: String,
    pub bytes: u64,
}

impl Warning {
    pub fn message(&self) -> String {
        format!(
            "{} tem {}; o limite é {} KiB (aviso).",
            self.file,
            sized(self.bytes),
            RULE_MAX_BYTES / 1024
        )
    }
}

/// `bytes` in KiB with one decimal and a comma, as the messages say it (`41,2 KiB`).
pub fn kib(bytes: u64) -> String {
    let tenths = (bytes * 10 + 512) / 1024;
    format!("{},{} KiB", tenths / 10, tenths % 10)
}

/// The kinds of the lines of a `CLAUDE.md`, or `None` when it is not UTF-8: (imports, rules), the
/// rest being blank lines and HTML comments of one line.
fn claude_lines(bytes: &[u8]) -> Option<(usize, usize)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (mut imports, mut rules) = (0, 0);
    for line in text.lines().map(str::trim) {
        let comment = line
            .strip_prefix("<!--")
            .and_then(|rest| rest.strip_suffix("-->"))
            .is_some_and(|inside| !inside.contains("-->"));
        if line == IMPORT_LINE {
            imports += 1;
        } else if !line.is_empty() && !comment {
            rules += 1;
        }
    }
    Some((imports, rules))
}

/// Whether a `CLAUDE.md` holds only the import: the line `@AGENTS.md` exactly once (review of
/// the NS-92, 2: Claude Code reads the `AGENTS.md` only through it, so an empty one, or one of
/// only comments, fails), with blank lines and HTML comments of one line around it.
pub fn is_import_only(bytes: &[u8]) -> bool {
    claude_lines(bytes) == Some((1, 0))
}

/// Whether a `CLAUDE.md` has rules of its own: a line other than the import, a blank one or a
/// comment (one not UTF-8 counts as rules). Beside one, the `AGENTS.md` is not offered.
pub fn has_rules(bytes: &[u8]) -> bool {
    claude_lines(bytes).is_none_or(|(_, rules)| rules > 0)
}

/// Whether a `.nick/.gitignore` has the line `!HISTORY.md` (spaces or a CR at its end count; a
/// commented one does not). The same reading for the check and for the adoption.
pub fn has_history_line(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .lines()
        .any(|line| line.trim_end() == HISTORY_LINE)
}

/// What git does with the history of `project` (`snapshot::check_ignore`, read only, with the
/// git of the PATH and the config of the user): `Versioned` when it does not ignore it or the
/// project is not in a repository, `Ignored` with the rule, `Unchecked` with the error.
fn git_history_state(project: &Path) -> Gitignore {
    use crate::snapshot::{Git, Ignore};
    let mut git = Git::default();
    if cfg!(test) {
        // The unit tests leave out the config of the machine (a core.excludesFile that ignores
        // .nick/ would decide a case for nothing), as `docs::test_support::git`.
        git.env = vec![
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
    }
    match crate::snapshot::check_ignore(&git, project, &history_path()) {
        Ignore::NotGit | Ignore::NotIgnored => Gitignore::Versioned,
        Ignore::Ignored(rule) => Gitignore::Ignored(rule),
        Ignore::Failed(error) => Gitignore::Unchecked(error),
    }
}

/// What git still says about the history in `report`, for the bar right after "Criar o que
/// falta" (piloto do NS-92): the message of the conflict (the rule, to fix by hand) or of the
/// failure of git; `None` when it is versioned or the line is still missing.
pub fn history_warning(report: &Report) -> Option<String> {
    match &report.gitignore {
        Gitignore::Ignored(rule) => Some(Failure::HistoryIgnored(rule.clone()).message()),
        Gitignore::Unchecked(error) => Some(Failure::HistoryUnchecked(error.clone()).message()),
        Gitignore::Missing | Gitignore::NoLine | Gitignore::Versioned => None,
    }
}

/// The items of the list of the section `heading` of the standard (lines from the first "- " on,
/// with their indented continuations): the one source of a text the `AGENTS.md` repeats.
/// The rules of every migration (piloto do siga, NS-92): what counts as a rule, fidelity before
/// size, the risk before the subject, merges side by side and the coverage line by line. The
/// brief of the Tech Leader carries them whole.
pub fn migration_rules() -> String {
    standard_list("Regras de toda migração")
}

fn standard_list(heading: &str) -> String {
    let section = STANDARD_TEMPLATE
        .split(&format!("## {heading}\n"))
        .nth(1)
        .unwrap_or_default();
    let mut list = String::new();
    for line in section
        .lines()
        .skip_while(|line| !line.starts_with("- "))
        .take_while(|line| line.starts_with("- ") || line.starts_with("  "))
    {
        list.push_str(line);
        list.push('\n');
    }
    list
}

/// The general rules of code every `QUALITY.md` brings (piloto do NS-92), under "Regras
/// gerais"; the template of the `QUALITY.md` carries the same lines (a test keeps them equal).
pub fn quality_rules() -> String {
    standard_list("Regras gerais que todo QUALITY.md traz")
}

/// The section "Como mudar estas instruções" every `AGENTS.md` brings (piloto do siga, NS-92):
/// what a later change of the rules needs, as the standard is not copied to the project.
pub fn change_rules_section() -> String {
    standard_list("Seção \"Como mudar estas instruções\" que todo AGENTS.md traz")
}

/// Reads the state of the instructions of `project` from the disk now (nothing written).
pub fn inspect(project: &Path) -> Report {
    let loaded = |name: &str| {
        let path = project.join(name);
        let bytes = path
            .is_file()
            .then(|| std::fs::read(&path).ok())
            .flatten()?;
        Some((
            Loaded {
                bytes: bytes.len() as u64,
                id: crate::variants::fnv1a([bytes.as_slice()]),
            },
            bytes,
        ))
    };
    let size = |name: &str| {
        let meta = std::fs::metadata(project.join(name)).ok()?;
        meta.is_file().then_some(meta.len())
    };
    let claude = loaded(CLAUDE_FILE);
    let gitignore = match std::fs::read(project.join(gitignore_path())) {
        Err(_) => Gitignore::Missing,
        Ok(bytes) if !has_history_line(&bytes) => Gitignore::NoLine,
        Ok(_) => git_history_state(project),
    };
    let mut large_rules: Vec<(String, u64)> = std::fs::read_dir(project.join(RULES_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let meta = std::fs::metadata(entry.path()).ok()?;
            (name.ends_with(".md") && meta.is_file() && meta.len() > RULE_MAX_BYTES)
                .then(|| (format!("{RULES_DIR}/{name}"), meta.len()))
        })
        .collect();
    large_rules.sort();
    Report {
        agents: loaded(AGENTS_FILE).map(|(file, _)| file),
        claude_import_only: claude
            .as_ref()
            .is_some_and(|(_, bytes)| is_import_only(bytes)),
        claude_has_rules: claude.as_ref().is_some_and(|(_, bytes)| has_rules(bytes)),
        claude: claude.map(|(file, _)| file),
        about: size(ABOUT_FILE),
        history: size(&history_path()),
        quality: size(QUALITY_FILE),
        gitignore,
        large_rules,
    }
}

/// The check: empty when the project follows the standard.
pub fn check(report: &Report) -> Vec<Failure> {
    let mut failures = Vec::new();
    if report.agents.is_none() {
        failures.push(Failure::NoAgents);
    }
    if report.claude.is_some() && !report.claude_import_only {
        failures.push(Failure::ClaudeNotImport);
    }
    if report.always_bytes() > ALWAYS_MAX_BYTES {
        failures.push(Failure::AlwaysTooLarge(report.always_bytes()));
    }
    match report.quality {
        None => failures.push(Failure::NoQuality),
        Some(bytes) if bytes > QUALITY_MAX_BYTES => failures.push(Failure::QualityTooLarge(bytes)),
        Some(_) => {}
    }
    if report.history.is_none() {
        failures.push(Failure::NoHistory);
    }
    match &report.gitignore {
        Gitignore::Versioned => {}
        Gitignore::Ignored(rule) => failures.push(Failure::HistoryIgnored(rule.clone())),
        Gitignore::Unchecked(error) => failures.push(Failure::HistoryUnchecked(error.clone())),
        Gitignore::Missing | Gitignore::NoLine => failures.push(Failure::NoHistoryLine),
    }
    if let Some(bytes) = report.about.filter(|bytes| *bytes > ABOUT_MAX_BYTES) {
        failures.push(Failure::AboutTooLarge(bytes));
    }
    failures
}

/// The warnings of the check (never failures).
pub fn warnings(report: &Report) -> Vec<Warning> {
    report
        .large_rules
        .iter()
        .map(|(file, bytes)| Warning {
            file: file.clone(),
            bytes: *bytes,
        })
        .collect()
}

/// What "Criar o que falta" would create or append in the project now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Agents,
    Claude,
    Quality,
    History,
    /// The line `!HISTORY.md` at the end of `.nick/.gitignore` (or the file, when missing).
    HistoryLine,
}

impl Item {
    /// The line of the confirmation, in PT-BR.
    pub fn label(&self, report: &Report) -> String {
        match self {
            Item::Agents => format!("criar {AGENTS_FILE} (o modelo do padrão)"),
            Item::Claude => format!("criar {CLAUDE_FILE} (só a linha {IMPORT_LINE})"),
            Item::Quality => format!("criar {QUALITY_FILE} (o modelo do padrão)"),
            Item::History => format!("criar {}", history_path()),
            Item::HistoryLine if report.gitignore == Gitignore::Missing => {
                format!("criar {} com a linha {HISTORY_LINE}", gitignore_path())
            }
            Item::HistoryLine => {
                format!("acrescentar a linha {HISTORY_LINE} ao {}", gitignore_path())
            }
        }
    }
}

/// The items missing in `report`, in the order they are created. An `AGENTS.md` is never offered
/// beside a `CLAUDE.md` with rules of its own (decision of the analyst, 2026-12-22): Codex reads
/// the `CLAUDE.md` only without an `AGENTS.md` (`project_doc_fallback_filenames`), so a skeleton
/// would hide its rules until the migration; the ticket of migration creates it.
pub fn missing(report: &Report) -> Vec<Item> {
    [
        (
            Item::Agents,
            report.agents.is_none() && !report.claude_has_rules,
        ),
        (Item::Claude, report.claude.is_none()),
        (Item::Quality, report.quality.is_none()),
        (Item::History, report.history.is_none()),
        // With the line there, a conflict with git is fixed by hand.
        (
            Item::HistoryLine,
            matches!(report.gitignore, Gitignore::Missing | Gitignore::NoLine),
        ),
    ]
    .into_iter()
    .filter_map(|(item, missing)| missing.then_some(item))
    .collect()
}

/// The files loaded in every session, by name: the "before" and the "after" of a cleanup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub files: BTreeMap<String, Loaded>,
}

impl Snapshot {
    pub fn total(&self) -> u64 {
        self.files.values().map(|file| file.bytes).sum()
    }

    /// `{"AGENTS.md":{"bytes":n,"id":"..."},...}`, what the database keeps.
    pub fn to_json(&self) -> String {
        let files: serde_json::Map<String, serde_json::Value> = self
            .files
            .iter()
            .map(|(name, file)| {
                (
                    name.clone(),
                    serde_json::json!({"bytes": file.bytes, "id": file.id}),
                )
            })
            .collect();
        serde_json::Value::Object(files).to_string()
    }

    /// The inverse of `to_json`; `None` for a text that is not one.
    pub fn from_json(text: &str) -> Option<Snapshot> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let mut files = BTreeMap::new();
        for (name, file) in value.as_object()? {
            let loaded = Loaded {
                bytes: file.get("bytes")?.as_u64()?,
                id: file.get("id")?.as_str()?.to_string(),
            };
            files.insert(name.clone(), loaded);
        }
        Some(Snapshot { files })
    }
}

/// The `Snapshot` of `report`.
pub fn fingerprint(report: &Report) -> Snapshot {
    let files = [(AGENTS_FILE, &report.agents), (CLAUDE_FILE, &report.claude)]
        .into_iter()
        .filter_map(|(name, file)| Some((name.to_string(), file.clone()?)))
        .collect();
    Snapshot { files }
}

/// The line of the state of the dialog "Instruções do projeto": "Padrão em dia." when the check
/// passes, or "Migração pendente:" with every failure.
pub fn state_line(report: &Report) -> String {
    let failures = check(report);
    if failures.is_empty() {
        return "Padrão em dia.".into();
    }
    let reasons: Vec<String> = failures.iter().map(Failure::message).collect();
    format!("Migração pendente: {}", reasons.join(" "))
}

/// One line per item of the standard, marked in text (not only by color, NS-94 adds the red):
/// `✓` follows the standard, `✗` fails the check, `–` is missing but not required; then the
/// warnings, with `!`.
pub fn item_lines(report: &Report) -> Vec<String> {
    let mark = |ok: bool| if ok { "✓" } else { "✗" };
    let always = report.always_bytes();
    let mut lines = vec![
        match &report.agents {
            Some(file) => format!("✓ {AGENTS_FILE}: {}", kib(file.bytes)),
            None => format!("✗ {AGENTS_FILE}: falta"),
        },
        match &report.claude {
            Some(_) if report.claude_import_only => format!("✓ {CLAUDE_FILE}: só {IMPORT_LINE}"),
            Some(file) => format!(
                "✗ {CLAUDE_FILE}: {}, não é só a linha {IMPORT_LINE}",
                kib(file.bytes)
            ),
            None => format!("– {CLAUDE_FILE}: não há"),
        },
        format!(
            "{} Carregado em toda sessão ({AGENTS_FILE} + {CLAUDE_FILE}): {} de {} KiB",
            mark(always <= ALWAYS_MAX_BYTES),
            kib(always),
            ALWAYS_MAX_BYTES / 1024
        ),
        match report.history {
            Some(_) => format!("✓ {}", history_path()),
            None => format!("✗ {}: falta", history_path()),
        },
        match &report.gitignore {
            Gitignore::Versioned => format!("✓ {} versiona o {HISTORY_FILE}", gitignore_path()),
            Gitignore::NoLine => format!("✗ {} sem a linha {HISTORY_LINE}", gitignore_path()),
            Gitignore::Ignored(rule) => format!(
                "✗ {}: o git ainda ignora o {HISTORY_FILE} (regra {rule})",
                gitignore_path()
            ),
            Gitignore::Unchecked(error) => format!(
                "✗ {}: não deu para conferir com o git ({error})",
                gitignore_path()
            ),
            Gitignore::Missing => format!("✗ {}: falta", gitignore_path()),
        },
        match report.quality {
            Some(bytes) => format!(
                "{} {QUALITY_FILE}: {} de {} KiB",
                mark(bytes <= QUALITY_MAX_BYTES),
                kib(bytes),
                QUALITY_MAX_BYTES / 1024
            ),
            None => format!("✗ {QUALITY_FILE}: falta"),
        },
        match report.about {
            None => format!("✓ {ABOUT_FILE}: não há"),
            Some(bytes) => format!(
                "{} {ABOUT_FILE}: {} de {} KiB",
                mark(bytes <= ABOUT_MAX_BYTES),
                kib(bytes),
                ABOUT_MAX_BYTES / 1024
            ),
        },
    ];
    lines.extend(
        warnings(report)
            .iter()
            .map(|w| format!("! {}", w.message())),
    );
    lines
}

/// The last cleanup recorded in the project, for the dialog.
pub fn cleanup_line(cleanup: Option<&crate::db::InstructionCleanup>) -> String {
    let Some(cleanup) = cleanup else {
        return "Nenhuma limpeza registrada.".into();
    };
    let total = |json: &str| Snapshot::from_json(json).unwrap_or_default().total();
    format!(
        "Última limpeza registrada: {}, ticket {} ({} → {}).",
        cleanup
            .finished_at
            .get(..10)
            .unwrap_or(&cleanup.finished_at),
        cleanup.ticket_key,
        kib(total(&cleanup.before)),
        kib(total(&cleanup.after))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap().join("p");
        fs::create_dir_all(root.join(".nick")).unwrap();
        (tmp, root)
    }

    /// A project that follows the standard: the four files of the templates and the line.
    fn adopted() -> (tempfile::TempDir, PathBuf) {
        let (tmp, root) = project();
        fs::write(root.join(AGENTS_FILE), AGENTS_TEMPLATE).unwrap();
        fs::write(root.join(CLAUDE_FILE), CLAUDE_TEMPLATE).unwrap();
        fs::write(root.join(history_path()), HISTORY_TEMPLATE).unwrap();
        fs::write(root.join(QUALITY_FILE), QUALITY_TEMPLATE).unwrap();
        fs::write(
            root.join(gitignore_path()),
            "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n",
        )
        .unwrap();
        (tmp, root)
    }

    #[test]
    fn the_names_and_the_limits_of_the_standard() {
        assert_eq!(history_path(), ".nick/HISTORY.md");
        assert_eq!(gitignore_path(), ".nick/.gitignore");
        assert_eq!(HISTORY_LINE, format!("!{HISTORY_FILE}"));
        assert_eq!(IMPORT_LINE, format!("@{AGENTS_FILE}"));
        assert_eq!(QUALITY_FILE, "QUALITY.md");
        assert_eq!(
            (
                ALWAYS_MAX_BYTES,
                RULE_MAX_BYTES,
                RECORD_MAX_LINES,
                ABOUT_MAX_BYTES
            ),
            (16_384, 8_192, 6, 4_096)
        );
    }

    /// The templates say what the standard asks (criteria of the NS-92), and fit its limits.
    #[test]
    fn the_templates_follow_the_standard() {
        assert_eq!(CLAUDE_TEMPLATE, "@AGENTS.md\n");
        assert!(is_import_only(CLAUDE_TEMPLATE.as_bytes()));
        for part in [
            "## Regras que valem sempre",
            "## Índice de regras por assunto",
            "## Histórico",
            "## Como mudar estas instruções",
            "leia o `QUALITY.md`",
            "grep -n -A5 'NS-41' .nick/HISTORY.md",
            "Nunca carregue o arquivo inteiro.",
        ] {
            assert!(AGENTS_TEMPLATE.contains(part), "{part}");
        }
        for part in [
            "`AGENTS.md`",
            "`docs/regras/<assunto>.md`",
            "`.nick/HISTORY.md`",
            "**só** a linha `@AGENTS.md`",
            "16 KiB (16 384",
            "**8 KiB**",
            "**6 linhas**",
            "**4 KiB**",
            "Conferido na documentação oficial em 2026-12-22.",
            "## Regra de vencimento",
            "**substituída**",
            "`~/.claude/CLAUDE.md` e `~/.codex/AGENTS.md`",
            "**só\nmudam com autorização explícita do usuário**",
            "`.nick/docs/<ID>/regras-revisao.md`",
            "- Onde vale hoje:",
        ] {
            assert!(STANDARD_TEMPLATE.contains(part), "{part}");
        }
        assert!(HISTORY_TEMPLATE.contains("- Onde vale hoje:"));
        // Read once, by the Tech Leader of a migration, from the folder of the ticket.
        assert_eq!(STANDARD_MAX_BYTES, 12 * 1024);
        assert!((STANDARD_TEMPLATE.len() as u64) <= STANDARD_MAX_BYTES);
        assert!(((AGENTS_TEMPLATE.len() + CLAUDE_TEMPLATE.len()) as u64) <= ALWAYS_MAX_BYTES);
    }

    /// The standard is no longer copied to the project (piloto do siga, NS-92): what a later
    /// change of the rules needs travels in the `AGENTS.md`, in a section the standard carries
    /// word for word and the template repeats.
    /// The rules of every migration (piloto do siga, NS-92): what counts as a rule, a rule mixed
    /// with an old decision split in two, fidelity before size, and the risk before the subject.
    #[test]
    fn the_standard_carries_the_rules_of_every_migration() {
        let rules = migration_rules();
        for needle in [
            "nunca, sempre, só, deve ou não",
            "vira dois itens",
            "Fidelidade vem antes do tamanho",
            "um revert não desfaz",
            "um teste ou linter barra antes do push",
            "frase a frase",
            "memória do Claude do projeto",
            "Memória do agente",
            "confira cada regra do modelo com o código",
            "A migração não traduz",
            "Mudar de lugar não é cortar",
        ] {
            assert!(rules.contains(needle), "{needle}");
        }
        assert!(
            rules
                .lines()
                .all(|line| line.starts_with("- ") || line.starts_with("  "))
        );
        let how = &STANDARD_TEMPLATE[STANDARD_TEMPLATE.find("## Como migrar").unwrap()..];
        assert!(how.contains("seguindo as \"Regras de toda migração\""));
        // The risk also decides where a rule lives after the migration.
        let place = &STANDARD_TEMPLATE[STANDARD_TEMPLATE
            .find("## O que entra em cada lugar")
            .unwrap()..];
        assert!(place.contains("um revert não desfaz"));
        assert!(change_rules_section().contains("um revert não desfaz"));
        // The index points by the paths of the files, so the agent finds its subject.
        assert!(place.contains("cita os caminhos"));
        assert!(place.contains("nem lista de comandos"));
        assert!(AGENTS_TEMPLATE.contains("Ao mexer em `caminho/`"));
    }

    /// Every cleanup goes through the stacks again (NS-92): new ones come in, old ones go out.
    #[test]
    fn the_standard_migrates_the_rules_of_code_and_reviews_the_stacks() {
        let how = &STANDARD_TEMPLATE[STANDARD_TEMPLATE.find("## Como migrar").unwrap()..];
        for needle in [
            "*movida para o QUALITY.md*",
            "Reavalie as stacks do projeto",
            "`.nick/docs/<ID>/qualidade.md`",
            "Stacks sem modelo no nick",
            "Stacks do projeto",
            "nenhum agente escreve no",
        ] {
            assert!(how.contains(needle), "{needle}");
        }
    }

    #[test]
    fn the_agents_template_carries_how_to_change_the_instructions() {
        let section = change_rules_section();
        for needle in [
            "`docs/regras/<assunto>.md`",
            "`.nick/HISTORY.md`",
            "16 KiB",
            "8 KiB",
            "nunca só para a memória do agente",
        ] {
            assert!(section.contains(needle), "{needle}: {section}");
        }
        assert!(AGENTS_TEMPLATE.contains(&format!("## Como mudar estas instruções\n\n{section}")));
        assert!(!AGENTS_TEMPLATE.contains("docs/regras/instrucoes.md"));
    }

    #[test]
    fn kib_has_one_decimal_and_a_comma() {
        assert_eq!(kib(0), "0,0 KiB");
        assert_eq!(kib(16_384), "16,0 KiB");
        assert_eq!(kib(42_189), "41,2 KiB");
        assert_eq!(kib(1_048_576), "1024,0 KiB");
    }

    #[test]
    fn an_adopted_project_passes_with_no_warning() {
        let (_tmp, root) = adopted();
        let report = inspect(&root);
        assert_eq!(check(&report), []);
        assert_eq!(warnings(&report), []);
        assert_eq!(missing(&report), []);
        assert!(report.claude_import_only);
        assert_eq!(
            report.always_bytes(),
            (AGENTS_TEMPLATE.len() + CLAUDE_TEMPLATE.len()) as u64
        );
    }

    #[test]
    fn without_agents_it_fails() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(AGENTS_FILE)).unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::NoAgents]);
        assert_eq!(
            Failure::NoAgents.message(),
            "Falta o AGENTS.md na raiz do projeto."
        );
    }

    #[test]
    fn a_claude_md_with_only_the_import_blanks_and_comments_passes() {
        for text in [
            "@AGENTS.md\n",
            "@AGENTS.md",
            "\n\n  @AGENTS.md  \n\n",
            "<!-- importa as regras -->\n@AGENTS.md\r\n\n<!-- fim -->\n",
        ] {
            assert!(is_import_only(text.as_bytes()), "{text:?}");
            assert!(!has_rules(text.as_bytes()), "{text:?}");
        }
        let (_tmp, root) = adopted();
        fs::write(root.join(CLAUDE_FILE), "<!-- x -->\n\n@AGENTS.md\n").unwrap();
        assert_eq!(check(&inspect(&root)), []);
    }

    /// Review of the NS-92, 2: a CLAUDE.md that exists must import the AGENTS.md, once. Empty,
    /// only comments or two imports fail: Claude Code reads the AGENTS.md only through it. None of
    /// them has rules of its own, so the AGENTS.md is still offered beside it.
    #[test]
    fn a_claude_md_without_exactly_one_import_fails() {
        for text in [
            "",
            "\n\n",
            "<!-- só um comentário -->\n",
            "@AGENTS.md\n@AGENTS.md\n",
        ] {
            assert!(!is_import_only(text.as_bytes()), "{text:?}");
            assert!(!has_rules(text.as_bytes()), "{text:?}");
            let (_tmp, root) = adopted();
            fs::write(root.join(CLAUDE_FILE), text).unwrap();
            let report = inspect(&root);
            assert_eq!(check(&report), [Failure::ClaudeNotImport], "{text:?}");
            fs::remove_file(root.join(AGENTS_FILE)).unwrap();
            assert_eq!(missing(&inspect(&root)), [Item::Agents], "{text:?}");
        }
        assert!(has_rules(b"regra\n@AGENTS.md\n"));
        assert!(
            has_rules(b"@AGENTS.md\n\xff\n"),
            "not UTF-8: taken as rules"
        );
    }

    #[test]
    fn a_claude_md_with_any_rule_fails() {
        for text in [
            "@AGENTS.md\nNão faça commit.\n",
            "# Regras\n@AGENTS.md\n",
            "@AGENTS.md @outro.md\n",
            "@docs/regras/x.md\n",
            "<!-- um\ncomentário de duas linhas -->\n",
            "<!-- abre --> e texto\n",
        ] {
            assert!(!is_import_only(text.as_bytes()), "{text:?}");
        }
        assert!(!is_import_only(b"@AGENTS.md\n\xff\n"));
        let (_tmp, root) = adopted();
        fs::write(root.join(CLAUDE_FILE), "@AGENTS.md\nNão faça commit.\n").unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::ClaudeNotImport]);
        assert_eq!(
            Failure::ClaudeNotImport.message(),
            "O CLAUDE.md deve ter só a linha @AGENTS.md (além de linhas em branco e \
             comentários): cada regra fica só no AGENTS.md."
        );
    }

    /// The exact limit: 16 384 bytes pass, 16 385 fail, with how much it passed.
    #[test]
    fn the_files_loaded_always_have_16_kib_at_most() {
        let (_tmp, root) = adopted();
        let claude = CLAUDE_TEMPLATE.len();
        let agents = "a".repeat(16_384 - claude);
        fs::write(root.join(AGENTS_FILE), &agents).unwrap();
        assert_eq!(inspect(&root).always_bytes(), 16_384);
        assert_eq!(check(&inspect(&root)), []);
        fs::write(root.join(AGENTS_FILE), format!("{agents}a")).unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::AlwaysTooLarge(16_385)]);
        assert_eq!(
            Failure::AlwaysTooLarge(16_385).message(),
            "AGENTS.md + CLAUDE.md têm 16,0 KiB (16385 bytes); o limite é 16 KiB (16384 bytes)."
        );
        assert_eq!(
            Failure::AlwaysTooLarge(42_189).message(),
            "AGENTS.md + CLAUDE.md têm 41,2 KiB (42189 bytes); o limite é 16 KiB (16384 bytes)."
        );
    }

    /// Piloto do NS-92: o Claude Code tira os comentários HTML (`<!-- … -->`) do `CLAUDE.md` e
    /// do que ele importa antes de pôr no contexto, então a sentinela da prova de sessão é uma
    /// linha de texto visível.
    #[test]
    fn the_sentinel_of_the_standard_is_visible_text() {
        assert!(STANDARD_TEMPLATE.contains("`Fim das instruções: <ID>.`"));
        assert!(!STANDARD_TEMPLATE.contains("<!-- fim"));
    }

    /// The general rules of code every `QUALITY.md` brings (pedido do analista no piloto do
    /// NS-92): one text, in the standard; the template of the `QUALITY.md` carries the same
    /// lines, under "Regras gerais". They left the `AGENTS.md` (piloto do siga): the PO does not
    /// write code, and the `AGENTS.md` is loaded in every session.
    #[test]
    fn the_quality_template_carries_the_general_rules_of_the_standard() {
        let rules = quality_rules();
        // DRY and Clean Code (piloto do NS-92); reuse before creating, no magic values and
        // readable before clever (vindas do siga, aprovadas no mesmo piloto).
        for needle in [
            "DRY",
            "Clean Code",
            "procure o que já existe",
            "é escrito do jeito do código",
            "mágicos",
            "escolha a legível",
        ] {
            assert!(rules.contains(needle), "{needle}: {rules}");
        }
        assert!(
            rules
                .lines()
                .all(|l| l.starts_with("- ") || l.starts_with("  ")),
            "{rules}"
        );
        let general = QUALITY_TEMPLATE
            .split("## Regras gerais\n\n")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .unwrap();
        // The rules first; after them, the guide for the rules of the project.
        assert!(general.starts_with(&rules), "{general}");
        assert!(!AGENTS_TEMPLATE.contains("DRY"));
    }

    /// The `QUALITY.md` is required like the history: the `AGENTS.md` points to it.
    #[test]
    fn the_quality_file_is_required() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(QUALITY_FILE)).unwrap();
        let report = inspect(&root);
        assert_eq!(check(&report), [Failure::NoQuality]);
        assert_eq!(
            Failure::NoQuality.message(),
            "Falta o QUALITY.md na raiz do projeto."
        );
        assert_eq!(missing(&report), [Item::Quality]);
        assert_eq!(
            Item::Quality.label(&report),
            "criar QUALITY.md (o modelo do padrão)"
        );
        assert_eq!(item_lines(&report)[5], "✗ QUALITY.md: falta");
    }

    /// The Dev and the Review read the `QUALITY.md` whole in every session (piloto do siga, a
    /// first migration of 24 KiB): over 16 KiB it fails like the `AGENTS.md`.
    #[test]
    fn a_quality_file_over_16_kib_is_a_failure() {
        assert_eq!(QUALITY_MAX_BYTES, 16_384);
        let (_tmp, root) = adopted();
        fs::write(root.join(QUALITY_FILE), "x".repeat(16_384)).unwrap();
        assert!(check(&inspect(&root)).is_empty());
        fs::write(root.join(QUALITY_FILE), "x".repeat(16_385)).unwrap();
        let report = inspect(&root);
        assert_eq!(check(&report), [Failure::QualityTooLarge(16_385)]);
        assert_eq!(
            Failure::QualityTooLarge(16_385).message(),
            "O QUALITY.md tem 16,0 KiB (16385 bytes); o limite é 16 KiB (16384 bytes)."
        );
        assert_eq!(item_lines(&report)[5], "✗ QUALITY.md: 16,0 KiB de 16 KiB");
        let limits = &STANDARD_TEMPLATE[STANDARD_TEMPLATE.find("## Limites de tamanho").unwrap()..];
        assert!(limits.contains("`QUALITY.md`: no máximo **16 KiB**"));
    }

    #[test]
    fn the_history_and_its_line_are_required() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(history_path())).unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::NoHistory]);
        assert_eq!(Failure::NoHistory.message(), "Falta o .nick/HISTORY.md.");
        let (_tmp, root) = adopted();
        fs::write(root.join(gitignore_path()), "*\n!.gitignore\n!nick.conf\n").unwrap();
        let report = inspect(&root);
        assert_eq!(report.gitignore, Gitignore::NoLine);
        assert_eq!(check(&report), [Failure::NoHistoryLine]);
        assert_eq!(
            Failure::NoHistoryLine.message(),
            "O .nick/.gitignore não tem a linha !HISTORY.md: o histórico ficaria fora do git."
        );
        // The line with spaces or a CR at its end counts; a commented one does not.
        fs::write(root.join(gitignore_path()), "*\n!HISTORY.md \r\n").unwrap();
        assert_eq!(inspect(&root).gitignore, Gitignore::Versioned);
        fs::write(root.join(gitignore_path()), "*\n# !HISTORY.md\n").unwrap();
        assert_eq!(inspect(&root).gitignore, Gitignore::NoLine);
        fs::remove_file(root.join(gitignore_path())).unwrap();
        let report = inspect(&root);
        assert_eq!(report.gitignore, Gitignore::Missing);
        assert_eq!(check(&report), [Failure::NoHistoryLine]);
    }

    /// Review of the NS-92, round 2, 1: the line is required even when no rule ignores the
    /// history (an empty file, or only comments): the check fails and the line is offered.
    #[test]
    fn the_line_is_required_even_when_nothing_ignores_the_history() {
        for text in ["", "# local\n", "\n# só comentário\n\n"] {
            let (_tmp, root) = adopted();
            fs::write(root.join(gitignore_path()), text).unwrap();
            let report = inspect(&root);
            assert_eq!(report.gitignore, Gitignore::NoLine, "{text:?}");
            assert_eq!(check(&report), [Failure::NoHistoryLine], "{text:?}");
            assert_eq!(missing(&report), [Item::HistoryLine], "{text:?}");
        }
    }

    /// A project in a git repository with the config of the machine left out.
    fn adopted_in_git() -> (tempfile::TempDir, PathBuf) {
        let (tmp, root) = adopted();
        crate::docs::test_support::git(&root, &["init", "-q"]);
        (tmp, root)
    }

    /// Review of the NS-92, round 2, 2: with the line there, what decides is the git itself
    /// (`git check-ignore`), whatever the rule that still ignores the history (after the line, in
    /// the `.gitignore` of the root, a class `[[:alpha:]]`): a conflict to fix by hand, with the
    /// rule that git gives.
    #[test]
    fn with_the_line_the_git_decides_and_its_rule_is_shown() {
        for (nick, root_ignore, rule) in [
            ("!HISTORY.md\n*\n", "", ".nick/.gitignore:2:*"),
            (
                "*\n!HISTORY.md\nHISTORY[.]m[[:alpha:]]\n",
                "",
                ".nick/.gitignore:3:HISTORY[.]m[[:alpha:]]",
            ),
            (
                "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n",
                ".nick/\n",
                ".gitignore:1:.nick/",
            ),
        ] {
            let (_tmp, root) = adopted_in_git();
            fs::write(root.join(gitignore_path()), nick).unwrap();
            fs::write(root.join(".gitignore"), root_ignore).unwrap();
            let report = inspect(&root);
            assert_eq!(
                report.gitignore,
                Gitignore::Ignored(rule.to_string()),
                "{nick:?} {root_ignore:?}"
            );
            assert_eq!(check(&report), [Failure::HistoryIgnored(rule.to_string())]);
            assert_eq!(missing(&report), [], "fixed by hand, nothing offered");
        }
        assert_eq!(
            Failure::HistoryIgnored(".gitignore:1:.nick/".into()).message(),
            "O .nick/.gitignore tem a linha !HISTORY.md, mas o git ainda ignora o histórico pela \
             regra .gitignore:1:.nick/: ajuste à mão."
        );
        // The standard in git: versioned, and the check passes.
        let (_tmp, root) = adopted_in_git();
        let report = inspect(&root);
        assert_eq!(report.gitignore, Gitignore::Versioned);
        assert_eq!(check(&report), []);
        // Out of a repository there is no git to ask: the line decides.
        let (_tmp, root) = adopted();
        fs::write(root.join(gitignore_path()), "!HISTORY.md\n*\n").unwrap();
        assert_eq!(inspect(&root).gitignore, Gitignore::Versioned);
    }

    /// When git fails (here, a broken config of the repository), the check fails: nothing is
    /// recorded on a state that could not be read (a false negative is accepted, a false positive
    /// is not).
    #[test]
    fn a_failure_of_the_git_fails_the_check() {
        let (_tmp, root) = adopted_in_git();
        fs::write(root.join(".git/config"), "[core\n").unwrap();
        let report = inspect(&root);
        let Gitignore::Unchecked(error) = &report.gitignore else {
            panic!("{:?}", report.gitignore)
        };
        assert!(error.contains("config"), "{error}");
        assert_eq!(check(&report), [Failure::HistoryUnchecked(error.clone())]);
        assert_eq!(missing(&report), []);
        assert!(
            Failure::HistoryUnchecked("x".into()).message().starts_with(
                "Não deu para conferir com o git se o .nick/HISTORY.md é versionado: x"
            )
        );
    }

    #[test]
    fn the_about_has_4_kib_at_most() {
        let (_tmp, root) = adopted();
        fs::write(root.join(ABOUT_FILE), "a".repeat(4_096)).unwrap();
        assert_eq!(check(&inspect(&root)), []);
        fs::write(root.join(ABOUT_FILE), "a".repeat(4_097)).unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::AboutTooLarge(4_097)]);
        assert_eq!(
            Failure::AboutTooLarge(4_097).message(),
            "O ABOUT.md tem 4,0 KiB (4097 bytes); o limite é 4 KiB (4096 bytes)."
        );
    }

    /// A large rule is a warning, never a failure; only `.md` files of `docs/regras/` count.
    #[test]
    fn a_rule_over_8_kib_is_a_warning() {
        let (_tmp, root) = adopted();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(root.join(RULES_DIR).join("x.md"), "a".repeat(9_216)).unwrap();
        fs::write(root.join(RULES_DIR).join("y.md"), "a".repeat(8_192)).unwrap();
        fs::write(root.join(RULES_DIR).join("z.txt"), "a".repeat(9_216)).unwrap();
        fs::create_dir_all(root.join(RULES_DIR).join("w.md")).unwrap();
        let report = inspect(&root);
        assert_eq!(check(&report), []);
        let found = warnings(&report);
        assert_eq!(
            found,
            [Warning {
                file: "docs/regras/x.md".into(),
                bytes: 9_216
            }]
        );
        assert_eq!(
            found[0].message(),
            "docs/regras/x.md tem 9,0 KiB (9216 bytes); o limite é 8 KiB (aviso)."
        );
    }

    /// The case of the siga: only a large CLAUDE.md, nothing of the standard. No panic.
    #[test]
    fn a_project_with_only_a_large_claude_md_fails_1_3_and_4() {
        let (_tmp, root) = project();
        fs::write(root.join(CLAUDE_FILE), "regra\n".repeat(11_000)).unwrap();
        let report = inspect(&root);
        assert_eq!(
            check(&report),
            [
                Failure::NoAgents,
                Failure::ClaudeNotImport,
                Failure::AlwaysTooLarge(66_000),
                Failure::NoQuality,
                Failure::NoHistory,
                Failure::NoHistoryLine,
            ]
        );
        // The AGENTS.md is not offered beside a CLAUDE.md of its own (decision of 2026-12-22).
        assert_eq!(
            missing(&report),
            [Item::Quality, Item::History, Item::HistoryLine]
        );
    }

    #[test]
    fn a_missing_project_is_read_without_panic() {
        let report = inspect(Path::new("/nao/existe/projeto"));
        assert_eq!(report.agents, None);
        assert_eq!(report.gitignore, Gitignore::Missing);
        assert_eq!(check(&report)[0], Failure::NoAgents);
    }

    #[test]
    fn what_is_missing_in_an_empty_project_and_its_labels() {
        let (_tmp, root) = project();
        let report = inspect(&root);
        let items = missing(&report);
        assert_eq!(
            items,
            [
                Item::Agents,
                Item::Claude,
                Item::Quality,
                Item::History,
                Item::HistoryLine
            ]
        );
        let labels: Vec<String> = items.iter().map(|i| i.label(&report)).collect();
        assert_eq!(
            labels,
            [
                "criar AGENTS.md (o modelo do padrão)",
                "criar CLAUDE.md (só a linha @AGENTS.md)",
                "criar QUALITY.md (o modelo do padrão)",
                "criar .nick/HISTORY.md",
                "criar .nick/.gitignore com a linha !HISTORY.md",
            ]
        );
        fs::write(root.join(gitignore_path()), "*\n").unwrap();
        let report = inspect(&root);
        assert_eq!(
            Item::HistoryLine.label(&report),
            "acrescentar a linha !HISTORY.md ao .nick/.gitignore"
        );
    }

    /// A CLAUDE.md with only the import: the AGENTS.md it imports is offered; an AGENTS.md
    /// without a CLAUDE.md gets the minimal one.
    #[test]
    fn agents_beside_an_import_and_claude_beside_agents() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(AGENTS_FILE)).unwrap();
        assert_eq!(missing(&inspect(&root)), [Item::Agents]);
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(CLAUDE_FILE)).unwrap();
        assert_eq!(missing(&inspect(&root)), [Item::Claude]);
        assert_eq!(check(&inspect(&root)), []);
    }

    #[test]
    fn the_fingerprint_has_the_files_loaded_always() {
        let (_tmp, root) = adopted();
        fs::write(root.join(ABOUT_FILE), "sobre").unwrap();
        let snap = fingerprint(&inspect(&root));
        assert_eq!(
            snap.files.keys().collect::<Vec<_>>(),
            [&AGENTS_FILE.to_string(), &CLAUDE_FILE.to_string()]
        );
        assert_eq!(
            snap.files[CLAUDE_FILE],
            Loaded {
                bytes: CLAUDE_TEMPLATE.len() as u64,
                id: crate::variants::fnv1a([CLAUDE_TEMPLATE.as_bytes()]),
            }
        );
        assert_eq!(snap.total(), inspect(&root).always_bytes());
        // Another content of the same size is another id.
        fs::write(root.join(CLAUDE_FILE), "@AGENTS.mx\n").unwrap();
        let other = fingerprint(&inspect(&root));
        assert_ne!(other.files[CLAUDE_FILE].id, snap.files[CLAUDE_FILE].id);
        assert_eq!(other.total(), snap.total());
        // Without any of them, an empty snapshot.
        let (_tmp, empty) = project();
        assert_eq!(fingerprint(&inspect(&empty)), Snapshot::default());
    }

    #[test]
    fn the_snapshot_goes_to_json_and_back() {
        let (_tmp, root) = adopted();
        let snap = fingerprint(&inspect(&root));
        let json = snap.to_json();
        assert!(json.starts_with("{\"AGENTS.md\":{\"bytes\":"), "{json}");
        assert_eq!(Snapshot::from_json(&json), Some(snap));
        assert_eq!(Snapshot::from_json("{}"), Some(Snapshot::default()));
        for bad in [
            "",
            "[]",
            "{\"a\":1}",
            "{\"a\":{\"bytes\":\"x\",\"id\":\"y\"}}",
        ] {
            assert_eq!(Snapshot::from_json(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_lines_of_an_adopted_project() {
        let (_tmp, root) = adopted();
        let report = inspect(&root);
        assert_eq!(state_line(&report), "Padrão em dia.");
        let always = kib(report.always_bytes());
        assert_eq!(
            item_lines(&report),
            [
                format!("✓ AGENTS.md: {}", kib(AGENTS_TEMPLATE.len() as u64)),
                "✓ CLAUDE.md: só @AGENTS.md".to_string(),
                format!("✓ Carregado em toda sessão (AGENTS.md + CLAUDE.md): {always} de 16 KiB"),
                "✓ .nick/HISTORY.md".to_string(),
                "✓ .nick/.gitignore versiona o HISTORY.md".to_string(),
                format!(
                    "✓ QUALITY.md: {} de 16 KiB",
                    kib(QUALITY_TEMPLATE.len() as u64)
                ),
                "✓ ABOUT.md: não há".to_string(),
            ]
        );
    }

    #[test]
    fn the_lines_of_a_project_with_only_a_large_claude_md() {
        let (_tmp, root) = project();
        fs::write(root.join(CLAUDE_FILE), "regra\n".repeat(11_000)).unwrap();
        fs::write(root.join(ABOUT_FILE), "a".repeat(5_120)).unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(root.join(RULES_DIR).join("x.md"), "a".repeat(9_216)).unwrap();
        fs::write(root.join(gitignore_path()), "*\n").unwrap();
        let report = inspect(&root);
        assert_eq!(
            state_line(&report),
            "Migração pendente: Falta o AGENTS.md na raiz do projeto. O CLAUDE.md \
             deve ter só a linha @AGENTS.md (além de linhas em branco e comentários): cada regra \
             fica só no AGENTS.md. AGENTS.md + CLAUDE.md têm 64,5 KiB (66000 bytes); o limite é 16 KiB (16384 bytes). Falta o \
             QUALITY.md na raiz do projeto. Falta o .nick/HISTORY.md. O .nick/.gitignore não tem a linha !HISTORY.md: o histórico \
             ficaria fora do git. O ABOUT.md tem 5,0 KiB (5120 bytes); o limite é 4 KiB (4096 \
             bytes)."
        );
        assert_eq!(
            item_lines(&report),
            [
                "✗ AGENTS.md: falta",
                "✗ CLAUDE.md: 64,5 KiB, não é só a linha @AGENTS.md",
                "✗ Carregado em toda sessão (AGENTS.md + CLAUDE.md): 64,5 KiB de 16 KiB",
                "✗ .nick/HISTORY.md: falta",
                "✗ .nick/.gitignore sem a linha !HISTORY.md",
                "✗ QUALITY.md: falta",
                "✗ ABOUT.md: 5,0 KiB de 4 KiB",
                "! docs/regras/x.md tem 9,0 KiB (9216 bytes); o limite é 8 KiB (aviso).",
            ]
        );
        fs::remove_file(root.join(CLAUDE_FILE)).unwrap();
        fs::remove_file(root.join(gitignore_path())).unwrap();
        fs::write(root.join(ABOUT_FILE), "sobre").unwrap();
        let lines = item_lines(&inspect(&root));
        assert_eq!(lines[1], "– CLAUDE.md: não há");
        assert_eq!(lines[4], "✗ .nick/.gitignore: falta");
        assert_eq!(lines[6], "✓ ABOUT.md: 0,0 KiB de 4 KiB");
        assert_eq!(
            item_lines(&Report {
                gitignore: Gitignore::Ignored(".gitignore:1:.nick/".into()),
                ..inspect(&root)
            })[4],
            "✗ .nick/.gitignore: o git ainda ignora o HISTORY.md (regra .gitignore:1:.nick/)"
        );
        assert_eq!(
            item_lines(&Report {
                gitignore: Gitignore::Unchecked("erro".into()),
                ..inspect(&root)
            })[4],
            "✗ .nick/.gitignore: não deu para conferir com o git (erro)"
        );
    }

    #[test]
    fn the_line_of_the_last_cleanup() {
        assert_eq!(cleanup_line(None), "Nenhuma limpeza registrada.");
        let cleanup = crate::db::InstructionCleanup {
            ticket_id: 1,
            ticket_key: "NS-9".into(),
            before: "{\"CLAUDE.md\":{\"bytes\":67584,\"id\":\"a\"}}".into(),
            finished_at: "2026-12-22T10:00:00Z".into(),
            after: "{\"AGENTS.md\":{\"bytes\":9216,\"id\":\"b\"},\
                    \"CLAUDE.md\":{\"bytes\":11,\"id\":\"c\"}}"
                .into(),
        };
        assert_eq!(
            cleanup_line(Some(&cleanup)),
            "Última limpeza registrada: 2026-12-22, ticket NS-9 (66,0 KiB → 9,0 KiB)."
        );
    }

    /// Reading writes nothing.
    #[test]
    fn inspect_writes_nothing() {
        let (_tmp, root) = adopted();
        let before = crate::projects::snapshot::snapshot(&root);
        inspect(&root);
        assert_eq!(crate::projects::snapshot::snapshot(&root), before);
    }
}
