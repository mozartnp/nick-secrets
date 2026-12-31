//! The standard of the instructions of a project (NS-92), with no screen and no write: the names
//! of its files, its size limits, the templates the nick writes when a project adopts it (the
//! writes are in docs.rs, `adopt_instructions`), the read of the state of a project (`inspect`,
//! from the disk at each call), the check (`check`, pure: what the NS-94 will reuse) and the
//! fingerprint of the files loaded in every session (`fingerprint`, the "before" and the "after"
//! of a cleanup in the database). The standard itself is `STANDARD_TEMPLATE`, written to the
//! folder of the ticket of migration (`docs::write_migration_standard`), never to the project.

use std::collections::BTreeMap;
use std::path::Path;

use crate::agents::Engine;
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
/// What Codex reads of the instructions of the project: `project_doc_max_bytes`, by default; the
/// rest is cut (developers.openai.com, Codex "AGENTS.md", checked on 2026-12-23).
pub const CODEX_READ_MAX_BYTES: u64 = 32 * 1024;
/// Claude Code does not cut the `CLAUDE.md`, but warns in the `/status` over 40 000 characters
/// per file loaded at the start of the session ("With a 200K context window, the warning starts
/// at 40,000 characters per file", code.claude.com/docs/en/memory, checked on 2026-12-23).
/// Characters, not bytes.
pub const CLAUDE_READ_MAX_CHARS: u64 = 40_000;
/// A line counts as repeated text from this many characters on (NS-94, D4).
pub const DUPLICATE_MIN_CHARS: usize = 30;
/// The endings that make a text between backticks a path (NS-94, D5).
const PATH_EXTENSIONS: &[&str] = &[
    ".md", ".sh", ".rs", ".py", ".toml", ".json", ".yml", ".yaml", ".txt", ".conf",
];
/// What a path never has (an URL, a placeholder, a glob, a variable, the home, a Rust path, a
/// prompt `(s/N)` or an assignment): such a text is not checked.
const NOT_PATH_PARTS: &[&str] = &[
    "://", "<", ">", "*", "?", "$", "{", "}", "~", "::", "(", ")", "=",
];
/// The start of the sentinel of the `AGENTS.md` (`Fim das instruções: <ID>.`).
const SENTINEL_PREFIX: &str = "Fim das instruções:";
/// The days between two cleanups, when `INSTRUCTIONS_CLEANUP_DAYS` is empty.
pub const CLEANUP_DAYS_DEFAULT: u32 = 90;
/// The growth since the last cleanup, in %, when `INSTRUCTIONS_CLEANUP_GROWTH` is empty.
pub const CLEANUP_GROWTH_DEFAULT: u32 = 25;
/// The largest valid `INSTRUCTIONS_CLEANUP_GROWTH`, in %.
const CLEANUP_GROWTH_MAX: u32 = 1000;

pub const AGENTS_TEMPLATE: &str = include_str!("instructions/AGENTS.md");
pub const CLAUDE_TEMPLATE: &str = include_str!("instructions/CLAUDE.md");
pub const HISTORY_TEMPLATE: &str = include_str!("instructions/HISTORY.md");
pub const STANDARD_TEMPLATE: &str = include_str!("instructions/instrucoes.md");
pub const QUALITY_TEMPLATE: &str = include_str!("instructions/QUALITY.md");

/// The usage of the command of the check (NS-94, D1).
pub const USAGE: &str = "Uso: nick instructions validate [<projeto>]";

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
    /// The line is there, and git was not asked: `Scope::WithoutReferences`, for the alert,
    /// which never reads it (review of the NS-94, 5). Never a failure: only a `Scope::Full`
    /// report goes to the check that decides.
    NotRead,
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
    pub about: Option<Loaded>,
    /// The size of the history, when it is there.
    pub history: Option<u64>,
    pub quality: Option<Loaded>,
    pub gitignore: Gitignore,
    /// The `docs/regras/*.md` over `RULE_MAX_BYTES`, by name.
    pub large_rules: Vec<(String, u64)>,
    /// What each engine loads alone at the start of the session (NS-94, D3), Codex first.
    pub loads: Vec<EngineLoad>,
    /// The lines of the `CLAUDE.md` repeated in the `AGENTS.md` (D4).
    pub duplicated: Option<Repeated>,
    /// The lines repeated between two other files of instructions, by pair (D4).
    pub duplicated_across: Vec<Repeated>,
    /// The references to what does not exist (D5), by file and then by line; empty with
    /// `Scope::WithoutReferences`.
    pub broken: Vec<Broken>,
    /// The records of the history over `RECORD_MAX_LINES`: (line of the heading, lines).
    pub long_records: Vec<(usize, usize)>,
    /// The items of the standard a file lacks (D9): the file and the start of the item, in the
    /// order of the standard.
    pub missing_texts: Vec<(&'static str, String)>,
}

/// A file an engine loads alone at the start of the session (NS-94, D3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineLoad {
    pub engine: Engine,
    pub file: &'static str,
    pub bytes: u64,
    pub chars: u64,
}

/// Lines of `second` that appear the same in `first` (NS-94, D4): how many, and the first of
/// them in `second`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeated {
    pub first: String,
    pub second: String,
    pub lines: usize,
    pub first_line: usize,
}

impl Repeated {
    fn message(&self) -> String {
        let lines = plural(self.lines, "linha", "linhas");
        format!(
            "Texto repetido entre {} e {}: {lines} (a primeira na linha {} do {}).",
            self.first, self.second, self.first_line, self.second
        )
    }
}

/// A reference to a file or folder that is not there (NS-94, D5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub file: String,
    pub line: usize,
    pub target: String,
}

/// How much `inspect` reads: `WithoutReferences` leaves out the references (D5), the only part
/// that may walk the project, for the alert of the tree (NS-94, D14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Full,
    WithoutReferences,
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
    /// What an engine loads passes its limit (NS-94, D3): bytes for Codex, characters for
    /// Claude.
    EngineLimit {
        engine: Engine,
        file: &'static str,
        size: u64,
    },
    /// Lines of the `CLAUDE.md` repeated in the `AGENTS.md` (D4).
    Duplicated(Repeated),
    BrokenReference(Broken),
    /// An item of the standard the file lacks (D9), by its first words.
    MissingStandardText {
        file: &'static str,
        start: String,
    },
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
            Failure::EngineLimit {
                engine: Engine::Codex,
                file,
                size,
            } => format!(
                "O Codex lê no máximo {} das instruções: o {file} tem {}, {} além do limite.",
                sized(CODEX_READ_MAX_BYTES),
                sized(*size),
                kib(size.saturating_sub(CODEX_READ_MAX_BYTES))
            ),
            Failure::EngineLimit {
                engine: Engine::Claude,
                file,
                size,
            } => format!(
                "O Claude avisa acima de {} caracteres por arquivo: o {file} tem {} caracteres, \
                 {} além do limite.",
                thousands(CLAUDE_READ_MAX_CHARS),
                thousands(*size),
                thousands(size.saturating_sub(CLAUDE_READ_MAX_CHARS))
            ),
            Failure::Duplicated(repeated) => repeated.message(),
            Failure::BrokenReference(broken) => format!(
                "{}, linha {}: `{}` não existe.",
                broken.file, broken.line, broken.target
            ),
            Failure::MissingStandardText { file, start } if *file == QUALITY_FILE => {
                format!("O {file} não traz a regra geral do padrão que começa com \"{start}\".")
            }
            Failure::MissingStandardText { file, start } => format!(
                "O {file} não traz o item do padrão da seção \"Como mudar estas instruções\" \
                 que começa com \"{start}\"."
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
        CODEX_READ_MAX_BYTES,
    ]
    .contains(&bytes)
    {
        format!("{} KiB ({bytes} bytes)", bytes / 1024)
    } else {
        format!("{} ({bytes} bytes)", kib(bytes))
    }
}

/// `52 310`: a number with its thousands apart, as the messages say it.
pub(crate) fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(' ');
        }
        text.push(digit);
    }
    text
}

/// Said, never a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// A `docs/regras/*.md` over its limit.
    LargeRule { file: String, bytes: u64 },
    /// A record of the history over `RECORD_MAX_LINES` (NS-94): the line of its heading.
    LongRecord { line: usize, lines: usize },
    /// Lines repeated between two files of instructions other than the pair `AGENTS.md` and
    /// `CLAUDE.md` (NS-94, D4).
    DuplicatedAcross(Repeated),
}

impl Warning {
    pub fn message(&self) -> String {
        match self {
            Warning::LargeRule { file, bytes } => format!(
                "{file} tem {}; o limite é {} KiB (aviso).",
                sized(*bytes),
                RULE_MAX_BYTES / 1024
            ),
            Warning::LongRecord { line, lines } => format!(
                "{}, linha {line}: registro com {lines} linhas; o limite é {RECORD_MAX_LINES}.",
                history_path()
            ),
            Warning::DuplicatedAcross(repeated) => repeated.message(),
        }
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

/// The git of the checks: the one of the PATH, with the config of the user.
fn git() -> crate::snapshot::Git {
    let mut git = crate::snapshot::Git::default();
    if cfg!(test) {
        // The unit tests leave out the config of the machine (a core.excludesFile that ignores
        // .nick/ would decide a case for nothing), as `docs::test_support::git`.
        git.env = vec![
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
    }
    git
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
    use crate::snapshot::Ignore;
    match crate::snapshot::check_ignore(&git(), project, &history_path()) {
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
        Gitignore::Missing | Gitignore::NoLine | Gitignore::Versioned | Gitignore::NotRead => None,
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
    inspect_with(project, Scope::Full)
}

/// `inspect`, reading the references only with `Scope::Full`.
pub fn inspect_with(project: &Path, scope: Scope) -> Report {
    let read = |name: &str| {
        let path = project.join(name);
        path.is_file().then(|| std::fs::read(&path).ok()).flatten()
    };
    let loaded = |bytes: &Option<Vec<u8>>| {
        bytes.as_ref().map(|bytes| Loaded {
            bytes: bytes.len() as u64,
            id: crate::variants::fnv1a([bytes.as_slice()]),
        })
    };
    let text = |bytes: &Option<Vec<u8>>| {
        bytes
            .as_ref()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    };
    let agents_bytes = read(AGENTS_FILE);
    let claude_bytes = read(CLAUDE_FILE);
    let quality_bytes = read(QUALITY_FILE);
    let history_bytes = read(&history_path());
    let (agents, claude, quality) = (
        text(&agents_bytes),
        text(&claude_bytes),
        text(&quality_bytes),
    );
    let gitignore = match std::fs::read(project.join(gitignore_path())) {
        Err(_) => Gitignore::Missing,
        Ok(bytes) if !has_history_line(&bytes) => Gitignore::NoLine,
        // Review of the NS-94, 5: the alert never reads it, so git is not asked.
        Ok(_) if scope == Scope::WithoutReferences => Gitignore::NotRead,
        Ok(_) => git_history_state(project),
    };
    let rules = rule_files(project);
    let mut large_rules: Vec<(String, u64)> = rules
        .iter()
        .filter(|(_, bytes)| bytes.len() as u64 > RULE_MAX_BYTES)
        .map(|(name, bytes)| (name.clone(), bytes.len() as u64))
        .collect();
    large_rules.sort();
    let rule_texts: Vec<(String, String)> = rules
        .iter()
        .map(|(name, bytes)| (name.clone(), String::from_utf8_lossy(bytes).into_owned()))
        .collect();
    let mut instruction_files: Vec<(String, String)> = [
        (AGENTS_FILE, &agents),
        (CLAUDE_FILE, &claude),
        (QUALITY_FILE, &quality),
    ]
    .into_iter()
    .filter_map(|(name, text)| Some((name.to_string(), text.clone()?)))
    .collect();
    instruction_files.extend(rule_texts.iter().cloned());
    let across: Vec<(String, String)> = instruction_files
        .iter()
        .filter(|(name, _)| name != CLAUDE_FILE)
        .cloned()
        .collect();
    Report {
        loads: engine_loads(agents.as_deref(), claude.as_deref()),
        duplicated: match (&agents, &claude) {
            (Some(agents), Some(claude)) => repeated(AGENTS_FILE, agents, CLAUDE_FILE, claude),
            _ => None,
        },
        duplicated_across: across
            .iter()
            .enumerate()
            .flat_map(|(at, (first, first_text))| {
                across[at + 1..]
                    .iter()
                    .filter_map(move |(second, second_text)| {
                        repeated(first, first_text, second, second_text)
                    })
            })
            .collect(),
        broken: match scope {
            Scope::Full => broken_references(project, &instruction_files),
            Scope::WithoutReferences => Vec::new(),
        },
        long_records: text(&history_bytes)
            .map(|history| long_records(&history))
            .unwrap_or_default(),
        missing_texts: missing_standard_texts(agents.as_deref(), quality.as_deref()),
        agents: loaded(&agents_bytes),
        claude_import_only: claude_bytes.as_deref().is_some_and(is_import_only),
        claude_has_rules: claude_bytes.as_deref().is_some_and(has_rules),
        claude: loaded(&claude_bytes),
        about: loaded(&read(ABOUT_FILE)),
        history: history_bytes.map(|bytes| bytes.len() as u64),
        quality: loaded(&quality_bytes),
        gitignore,
        large_rules,
    }
}

/// The `docs/regras/*.md` of `project` (regular files, links followed), by name, with their
/// content.
fn rule_files(project: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(project.join(RULES_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            (name.ends_with(".md") && path.is_file())
                .then(|| Some((format!("{RULES_DIR}/{name}"), std::fs::read(path).ok()?)))
                .flatten()
        })
        .collect();
    files.sort();
    files
}

/// What each engine loads alone at the start of the session (NS-94, D3): Codex, the `AGENTS.md`
/// or, without one, the `CLAUDE.md` (the fallback the nick passes); Claude, the `CLAUDE.md` and
/// the `AGENTS.md` it imports, or only the `AGENTS.md` without a `CLAUDE.md`.
fn engine_loads(agents: Option<&str>, claude: Option<&str>) -> Vec<EngineLoad> {
    let load = |engine, file, text: &str| EngineLoad {
        engine,
        file,
        bytes: text.len() as u64,
        chars: text.chars().count() as u64,
    };
    let mut loads = Vec::new();
    match (agents, claude) {
        (Some(agents), _) => loads.push(load(Engine::Codex, AGENTS_FILE, agents)),
        (None, Some(claude)) => loads.push(load(Engine::Codex, CLAUDE_FILE, claude)),
        (None, None) => {}
    }
    match (agents, claude) {
        (agents, Some(claude)) => {
            loads.push(load(Engine::Claude, CLAUDE_FILE, claude));
            let imports = claude.lines().any(|line| line.trim() == IMPORT_LINE);
            if let Some(agents) = agents.filter(|_| imports) {
                loads.push(load(Engine::Claude, AGENTS_FILE, agents));
            }
        }
        (Some(agents), None) => loads.push(load(Engine::Claude, AGENTS_FILE, agents)),
        (None, None) => {}
    }
    loads
}

/// `text` with every HTML comment (one line or more) blanked, the line breaks kept: what the
/// agent never reads (Claude Code takes the comments out of the context).
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("<!--") {
        out.push_str(&rest[..open]);
        let after = &rest[open..];
        let close = after.find("-->").map_or(after.len(), |at| at + "-->".len());
        out.extend(
            after[..close]
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' }),
        );
        rest = &after[close..];
    }
    out.push_str(rest);
    out
}

/// The lines of `text` that count as repeated text (NS-94, D4), numbered from 1 and trimmed: at
/// least `DUPLICATE_MIN_CHARS` characters, and not a heading, a comment, a fence, a separator,
/// the import nor the sentinel.
fn counted_lines(text: &str) -> Vec<(usize, String)> {
    without_comments(text)
        .lines()
        .enumerate()
        .map(|(at, line)| (at + 1, line.trim()))
        .filter(|(_, line)| {
            line.chars().count() >= DUPLICATE_MIN_CHARS
                && !line.starts_with('#')
                && !line.starts_with("```")
                && !line.chars().all(|c| c == '-')
                && *line != IMPORT_LINE
                && !line.starts_with(SENTINEL_PREFIX)
        })
        .map(|(at, line)| (at, line.to_string()))
        .collect()
}

/// The counted lines of `second` that appear the same in `first`, if any.
fn repeated(first: &str, first_text: &str, second: &str, second_text: &str) -> Option<Repeated> {
    let known: std::collections::HashSet<String> = counted_lines(first_text)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    let found: Vec<usize> = counted_lines(second_text)
        .into_iter()
        .filter(|(_, line)| known.contains(line))
        .map(|(at, _)| at)
        .collect();
    Some(Repeated {
        first: first.to_string(),
        second: second.to_string(),
        lines: found.len(),
        first_line: *found.first()?,
    })
}

/// The candidates to a reference in `line` (NS-94, D5): the texts between single backticks, the
/// targets of Markdown links and the line `@path` of an import (the import of the `AGENTS.md`
/// left out: its own failures cover it).
fn candidates(line: &str) -> (Vec<String>, Option<String>) {
    let mut found = Vec::new();
    let parts: Vec<&str> = line.split('`').collect();
    for at in (1..parts.len().saturating_sub(1)).step_by(2) {
        found.push(parts[at].to_string());
    }
    // A span not closed on the line goes on to the next one (review of the NS-94, 8).
    let open = parts
        .len()
        .is_multiple_of(2)
        .then(|| format!("`{}", parts[parts.len() - 1]));
    let mut rest = line;
    while let Some(open) = rest.find("](") {
        let after = &rest[open + 2..];
        let Some(close) = after.find(')') else { break };
        found.push(after[..close].to_string());
        rest = &after[close..];
    }
    let trimmed = line.trim();
    if let Some(import) = trimmed.strip_prefix('@')
        && trimmed != IMPORT_LINE
    {
        found.push(import.to_string());
    }
    (found, open)
}

/// Whether a candidate is a path to check (NS-94, D5, with the refinement of the user): no
/// space nor `NOT_PATH_PARTS`, not starting with `-`, `/`, `!` nor `@`, and with a `/` or one of
/// `PATH_EXTENSIONS`.
fn is_path(candidate: &str) -> bool {
    !candidate.is_empty()
        && !candidate.contains(char::is_whitespace)
        && !NOT_PATH_PARTS.iter().any(|part| candidate.contains(part))
        && !candidate.starts_with(['-', '/', '!', '@'])
        && (candidate.contains('/') || PATH_EXTENSIONS.iter().any(|ext| candidate.ends_with(ext)))
}

/// The path of a candidate to look for: without `#anchor` and a final `:N`.
fn target_of(candidate: &str) -> &str {
    let path = candidate.split('#').next().unwrap_or_default();
    match path.rsplit_once(':') {
        Some((before, line)) if !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()) => {
            before
        }
        _ => path,
    }
}

/// `base` joined with `target` without the disk, `..` resolved; `None` when it goes out of the
/// project (review of the NS-94, 9: the validation only reads inside the project, D15).
fn inside(base: &Path, target: &str) -> Option<std::path::PathBuf> {
    let joined = base.join(target);
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for part in joined.components() {
        match part {
            std::path::Component::Normal(name) => parts.push(name),
            std::path::Component::ParentDir => {
                parts.pop()?;
            }
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.iter().collect())
}

/// Every end of every path of `paths` (`a/b/c`: `a/b/c`, `b/c`, `c`), to find a short name at
/// once (review of the NS-94, 5).
fn path_ends(paths: Vec<String>) -> std::collections::HashSet<String> {
    let mut ends = std::collections::HashSet::new();
    for path in paths {
        let mut rest = path.as_str();
        loop {
            ends.insert(rest.to_string());
            match rest.split_once('/') {
                Some((_, tail)) if !tail.is_empty() => rest = tail,
                _ => break,
            }
        }
    }
    ends
}

/// The files of the standard, checked by their own failures, never as references.
fn is_standard_file(target: &str) -> bool {
    [
        AGENTS_FILE,
        CLAUDE_FILE,
        QUALITY_FILE,
        ABOUT_FILE,
        HISTORY_FILE,
    ]
    .contains(&target)
        || target == history_path()
}

/// Every file and folder of `project`, relative and with `/`: where a short name is found
/// (NS-94, D5). In a repository, what git does not ignore (the files and their folders), so that
/// a leftover of a build never counts; out of one, or when git fails (the check of the history
/// fails then by the same git), the disk.
fn project_paths(project: &Path) -> Vec<String> {
    use crate::snapshot::Paths;
    match crate::snapshot::project_files(&git(), project) {
        Paths::Found(files) => with_folders(files),
        Paths::NotGit | Paths::Failed(_) => disk_paths(project),
    }
}

/// `files` with the folders of each one (`a/b/c`: also `a/b` and `a`).
fn with_folders(files: Vec<String>) -> Vec<String> {
    let mut paths = std::collections::BTreeSet::new();
    for file in files {
        let mut rest = file.as_str();
        while let Some((folder, _)) = rest.rsplit_once('/') {
            paths.insert(folder.to_string());
            rest = folder;
        }
        paths.insert(file);
    }
    paths.into_iter().collect()
}

/// Every file and folder of `project` on the disk, without going into `.git` nor following
/// links.
fn disk_paths(project: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    let mut pending = vec![(project.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name == ".git" {
                continue;
            }
            let relative = format!("{prefix}{name}");
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push((entry.path(), format!("{relative}/")));
            }
            paths.push(relative);
        }
    }
    paths
}

/// The references of `files` to what does not exist (NS-94, D5): found from the root, from the
/// folder of the file, or at the end of a path of the project (walked once, only when needed);
/// what the `.gitignore` covers from the root or the folder passes too (`covered`). The HTML
/// comments and the fenced blocks are left out.
fn broken_references(project: &Path, files: &[(String, String)]) -> Vec<Broken> {
    let missing = missing_references(project, files);
    if missing.is_empty() {
        return missing;
    }
    let covered = covered(project, &missing);
    missing
        .into_iter()
        .filter(|broken| !forms(broken).iter().any(|form| covered.contains(form)))
        .collect()
}

/// The paths of `broken` to ask git about: the target from the root and from the folder of its
/// file, with and without the final `/` (a rule of a folder only matches with it).
fn forms(broken: &Broken) -> Vec<String> {
    let target = target_of(&broken.target);
    let folder = Path::new(&broken.file).parent().unwrap_or(Path::new(""));
    let mut forms = Vec::new();
    for base in [Path::new(""), folder] {
        let Some(path) = inside(base, target) else {
            continue;
        };
        let path = path.to_string_lossy().into_owned();
        forms.push(format!("{path}/"));
        forms.push(path);
    }
    forms
}

/// Which `forms` of `missing` git ignores. Out of a repository none; when git fails none either,
/// so the references stay broken (never a pass by an error), and the check of the history shows
/// the failure of the same git.
fn covered(project: &Path, missing: &[Broken]) -> std::collections::HashSet<String> {
    use crate::snapshot::Paths;
    let asked: Vec<String> = missing.iter().flat_map(forms).collect();
    match crate::snapshot::ignored_paths(&git(), project, &asked) {
        Paths::Found(ignored) => ignored.into_iter().collect(),
        Paths::NotGit | Paths::Failed(_) => std::collections::HashSet::new(),
    }
}

/// The references of `files` not found on the disk nor at the end of a path of the project.
fn missing_references(project: &Path, files: &[(String, String)]) -> Vec<Broken> {
    let mut ends: Option<std::collections::HashSet<String>> = None;
    let mut broken = Vec::new();
    for (file, text) in files {
        let folder = Path::new(file)
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf();
        let mut fenced = false;
        let mut open: Option<String> = None;
        for (at, line) in without_comments(text).lines().enumerate() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                open = None;
                continue;
            }
            // A span of backticks never crosses a paragraph.
            if fenced || line.trim().is_empty() {
                open = None;
                continue;
            }
            let line = match open.take() {
                Some(start) => format!("{start} {line}"),
                None => line.to_string(),
            };
            let (found, still_open) = candidates(&line);
            open = still_open;
            for candidate in found.into_iter().filter(|c| is_path(c)) {
                let target = target_of(&candidate);
                let bare = target.trim_end_matches('/');
                let exists = |base: &Path| {
                    inside(base, target).is_some_and(|path| project.join(path).exists())
                };
                if bare.is_empty()
                    || is_standard_file(bare)
                    || exists(Path::new(""))
                    || exists(&folder)
                {
                    continue;
                }
                let all = ends.get_or_insert_with(|| path_ends(project_paths(project)));
                if all.contains(bare) {
                    continue;
                }
                broken.push(Broken {
                    file: file.clone(),
                    line: at + 1,
                    target: candidate.clone(),
                });
            }
        }
    }
    broken
}

/// The records of the history over `RECORD_MAX_LINES` (NS-94): each `## ` heading out of a
/// fenced block to the next one, without the blank lines at its end.
fn long_records(history: &str) -> Vec<(usize, usize)> {
    let mut records: Vec<(usize, usize)> = Vec::new();
    let mut fenced = false;
    for (at, line) in history.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with("## ") {
            records.push((at + 1, 1));
        } else if let Some(record) = records.last_mut()
            && !line.trim().is_empty()
            && !fenced
        {
            record.1 = at + 1 - record.0 + 1;
        }
    }
    records
        .into_iter()
        .filter(|(_, lines)| *lines > RECORD_MAX_LINES)
        .collect()
}

/// The items of a list of the standard (`standard_list`), each with its continuations joined by
/// a space and without the `- ` (NS-94, D9).
pub fn standard_items(list: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for line in list.lines() {
        if let Some(item) = line.strip_prefix("- ") {
            items.push(item.trim().to_string());
        } else if let Some(item) = items.last_mut().filter(|_| !line.trim().is_empty()) {
            item.push(' ');
            item.push_str(line.trim());
        }
    }
    items
}

/// `text` with every run of spaces and line breaks made one space.
fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How many words of an item of the standard name it in a failure.
const START_WORDS: usize = 8;

/// The items of the standard the `QUALITY.md` (`quality_rules`) and the `AGENTS.md`
/// (`change_rules_section`) lack, when they are there (NS-94, D9): an item is there when its
/// text, normalized, is inside the file normalized; a detail of the project before or after it
/// passes. By the file and the first `START_WORDS` words of the item.
fn missing_standard_texts(
    agents: Option<&str>,
    quality: Option<&str>,
) -> Vec<(&'static str, String)> {
    let mut missing = Vec::new();
    for (file, text, list) in [
        (QUALITY_FILE, quality, quality_rules()),
        (AGENTS_FILE, agents, change_rules_section()),
    ] {
        let Some(text) = text.map(normalized) else {
            continue;
        };
        for item in standard_items(&list) {
            if !text.contains(&normalized(&item)) {
                let words: Vec<&str> = item.split_whitespace().take(START_WORDS).collect();
                missing.push((file, format!("{}…", words.join(" "))));
            }
        }
    }
    missing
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
    match &report.quality {
        None => failures.push(Failure::NoQuality),
        Some(file) if file.bytes > QUALITY_MAX_BYTES => {
            failures.push(Failure::QualityTooLarge(file.bytes));
        }
        Some(_) => {}
    }
    if report.history.is_none() {
        failures.push(Failure::NoHistory);
    }
    match &report.gitignore {
        Gitignore::Versioned | Gitignore::NotRead => {}
        Gitignore::Ignored(rule) => failures.push(Failure::HistoryIgnored(rule.clone())),
        Gitignore::Unchecked(error) => failures.push(Failure::HistoryUnchecked(error.clone())),
        Gitignore::Missing | Gitignore::NoLine => failures.push(Failure::NoHistoryLine),
    }
    if let Some(file) = report.about.as_ref().filter(|f| f.bytes > ABOUT_MAX_BYTES) {
        failures.push(Failure::AboutTooLarge(file.bytes));
    }
    for load in &report.loads {
        let size = match load.engine {
            Engine::Codex => (load.bytes > CODEX_READ_MAX_BYTES).then_some(load.bytes),
            Engine::Claude => (load.chars > CLAUDE_READ_MAX_CHARS).then_some(load.chars),
        };
        if let Some(size) = size {
            failures.push(Failure::EngineLimit {
                engine: load.engine,
                file: load.file,
                size,
            });
        }
    }
    failures.extend(report.duplicated.clone().map(Failure::Duplicated));
    failures.extend(report.broken.iter().cloned().map(Failure::BrokenReference));
    failures.extend(report.missing_texts.iter().map(|(file, start)| {
        Failure::MissingStandardText {
            file,
            start: start.clone(),
        }
    }));
    failures
}

/// The warnings of the check (never failures): the large rules by name, the long records by
/// line, the repetitions between files by pair.
pub fn warnings(report: &Report) -> Vec<Warning> {
    let large = report
        .large_rules
        .iter()
        .map(|(file, bytes)| Warning::LargeRule {
            file: file.clone(),
            bytes: *bytes,
        });
    let records = report
        .long_records
        .iter()
        .map(|(line, lines)| Warning::LongRecord {
            line: *line,
            lines: *lines,
        });
    let across = report
        .duplicated_across
        .iter()
        .cloned()
        .map(Warning::DuplicatedAcross);
    large.chain(records).chain(across).collect()
}

/// `N falhas, M avisos`, of `report` now (NS-94: the bar of the creation and the dialog).
pub fn validation_counts(report: &Report) -> String {
    counts(check(report).len(), warnings(report).len())
}

fn counts(failures: usize, warnings: usize) -> String {
    format!(
        "{}, {}",
        plural(failures, "falha", "falhas"),
        plural(warnings, "aviso", "avisos")
    )
}

/// `1 falha`, `2 falhas`: `n` with the word of its number.
fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// What `nick instructions validate` prints, the dialog shows and the folder of a ticket keeps
/// (NS-94, D1): one line per failure (`FALHA:`) and per warning (`AVISO:`), then the result; with
/// the exit code, 0 when it passed (with warnings or not), 1 when it failed.
pub fn validation_text(report: &Report) -> (String, u8) {
    let failures = check(report);
    let warnings = warnings(report);
    let mut text = String::new();
    for failure in &failures {
        text.push_str(&format!("FALHA: {}\n", failure.message()));
    }
    for warning in &warnings {
        text.push_str(&format!("AVISO: {}\n", warning.message()));
    }
    if failures.is_empty() {
        let warnings = plural(warnings.len(), "aviso", "avisos");
        text.push_str(&format!("Resultado: passou ({warnings}).\n"));
        (text, 0)
    } else {
        text.push_str(&format!(
            "Resultado: falhou ({}).\n",
            counts(failures.len(), warnings.len())
        ));
        (text, 1)
    }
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

/// The `Snapshot` of `report` (NS-94, D6): always the four files that count in the growth, a
/// missing one with `bytes` 0 and an empty `id`.
pub fn fingerprint(report: &Report) -> Snapshot {
    let files = [
        (AGENTS_FILE, &report.agents),
        (CLAUDE_FILE, &report.claude),
        (QUALITY_FILE, &report.quality),
        (ABOUT_FILE, &report.about),
    ]
    .into_iter()
    .map(|(name, file)| {
        let file = file.clone().unwrap_or(Loaded {
            bytes: 0,
            id: String::new(),
        });
        (name.to_string(), file)
    })
    .collect();
    Snapshot { files }
}

/// The limits of the alert of a project (NS-94, D7), from its `nick.conf`: an empty value is the
/// default, an invalid one too, said by `invalid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub days: u32,
    pub growth: u32,
    pub invalid: bool,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            days: CLEANUP_DAYS_DEFAULT,
            growth: CLEANUP_GROWTH_DEFAULT,
            invalid: false,
        }
    }
}

impl Limits {
    /// The limits of the bytes of a `nick.conf` (`config::load`): `INSTRUCTIONS_CLEANUP_DAYS`,
    /// a whole number from 1; `INSTRUCTIONS_CLEANUP_GROWTH`, a whole number from 1 to
    /// `CLEANUP_GROWTH_MAX`.
    pub fn parse(conf: &[u8]) -> Limits {
        let loaded = crate::config::load(crate::config::CWD_FILE_NAME.as_bytes(), conf);
        let value = |key: &str| {
            loaded
                .values
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| String::from_utf8_lossy(value).trim().to_string())
                .unwrap_or_default()
        };
        let number = |text: &str, max: u32| {
            text.parse::<u32>()
                .ok()
                .filter(|n| (1..=max).contains(n) && text.bytes().all(|b| b.is_ascii_digit()))
        };
        let (days, growth) = (
            value("INSTRUCTIONS_CLEANUP_DAYS"),
            value("INSTRUCTIONS_CLEANUP_GROWTH"),
        );
        let (days_read, growth_read) =
            (number(&days, u32::MAX), number(&growth, CLEANUP_GROWTH_MAX));
        Limits {
            days: days_read.unwrap_or(CLEANUP_DAYS_DEFAULT),
            growth: growth_read.unwrap_or(CLEANUP_GROWTH_DEFAULT),
            invalid: (!days.is_empty() && days_read.is_none())
                || (!growth.is_empty() && growth_read.is_none()),
        }
    }
}

/// Why the cleanup of the instructions is due (NS-94, D8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// What an engine loads passes its limit (a `Failure::EngineLimit`).
    EngineLimit(Failure),
    /// No cleanup was ever recorded in the project.
    Never,
    Days {
        days: i64,
        limit: u32,
    },
    Growth {
        percent: i64,
        limit: u32,
    },
}

impl Reason {
    pub fn message(&self) -> String {
        match self {
            Reason::EngineLimit(failure) => failure.message(),
            Reason::Never => "Limpeza das instruções nunca foi feita.".into(),
            Reason::Days { days, limit } => {
                format!("Faz {days} dias desde a última limpeza (limite: {limit}).")
            }
            Reason::Growth { percent, limit } => format!(
                "As instruções cresceram {percent}% desde a última limpeza (limite: {limit}%)."
            ),
        }
    }
}

/// The days from the civil date of a day (`YYYY-MM-DD`) since 1970-01-01 (the inverse of the
/// algorithm of Howard Hinnant of `usage::utc_text`); `None` for another text.
fn days_from_civil(date: &str) -> Option<i64> {
    let mut parts = date.get(..10)?.split('-');
    let (year, month, day): (i64, i64, i64) = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The days between two dates (`YYYY-MM-DD`, the rest of a timestamp ignored), counted by the
/// UTC date (D8).
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    Some(days_from_civil(to)? - days_from_civil(from)?)
}

/// The growth of the instructions since `last`, in whole percent rounded down (D6): only the
/// files its "after" measured, now against then; `None` when the base is 0 or the "after"
/// cannot be read.
pub fn growth(report: &Report, last: &crate::db::InstructionCleanup) -> Option<i64> {
    let after = Snapshot::from_json(&last.after)?;
    let now = fingerprint(report);
    let base = i64::try_from(after.total()).ok().filter(|base| *base > 0)?;
    let current: u64 = after
        .files
        .keys()
        .filter_map(|name| now.files.get(name))
        .map(|file| file.bytes)
        .sum();
    let current = i64::try_from(current).ok()?;
    Some((current - base) * 100 / base)
}

/// The alert of the cleanup (NS-94, D8, pure): every reason active, in the order engine limit →
/// never done → days → growth, or `None`. The failures of the check never light it.
pub fn alert(
    report: &Report,
    last: Option<&crate::db::InstructionCleanup>,
    today: &str,
    limits: &Limits,
) -> Option<Vec<Reason>> {
    let mut reasons: Vec<Reason> = check(report)
        .into_iter()
        .filter(|failure| matches!(failure, Failure::EngineLimit { .. }))
        .map(Reason::EngineLimit)
        .collect();
    match last {
        None => reasons.push(Reason::Never),
        Some(last) => {
            let limit = limits.days;
            if let Some(days) =
                days_between(&last.finished_at, today).filter(|days| *days >= i64::from(limit))
            {
                reasons.push(Reason::Days { days, limit });
            }
            let limit = limits.growth;
            if let Some(percent) = growth(report, last).filter(|p| *p >= i64::from(limit)) {
                reasons.push(Reason::Growth { percent, limit });
            }
        }
    }
    (!reasons.is_empty()).then_some(reasons)
}

/// The text of the reasons of an alert (D14), with the note of an invalid limit.
pub fn alert_text(reasons: &[Reason], limits: &Limits) -> String {
    let mut text: Vec<String> = reasons.iter().map(Reason::message).collect();
    if limits.invalid {
        text.push("Limite inválido no nick.conf; usando o padrão.".into());
    }
    text.join(" ")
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
    let failures = check(report);
    // Review of the NS-94, 1: the line of a file says the failures of the NS-94 it has.
    let with = |ok: bool, file: &str, text: String| {
        let problems = file_problems(report, &failures, file);
        let mark = mark(ok && problems.is_empty());
        let mut line = format!("{mark} {text}");
        for problem in problems {
            line.push_str("; ");
            line.push_str(&problem);
        }
        line
    };
    let mut lines = vec![
        match &report.agents {
            Some(file) => with(
                true,
                AGENTS_FILE,
                format!("{AGENTS_FILE}: {}", kib(file.bytes)),
            ),
            None => format!("✗ {AGENTS_FILE}: falta"),
        },
        match &report.claude {
            Some(_) if report.claude_import_only => with(
                true,
                CLAUDE_FILE,
                format!("{CLAUDE_FILE}: só {IMPORT_LINE}"),
            ),
            Some(file) => with(
                false,
                CLAUDE_FILE,
                format!(
                    "{CLAUDE_FILE}: {}, não é só a linha {IMPORT_LINE}",
                    kib(file.bytes)
                ),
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
            Gitignore::NotRead => format!("– {}: não conferido com o git", gitignore_path()),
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
        match &report.quality {
            Some(file) => with(
                file.bytes <= QUALITY_MAX_BYTES,
                QUALITY_FILE,
                format!(
                    "{QUALITY_FILE}: {} de {} KiB",
                    kib(file.bytes),
                    QUALITY_MAX_BYTES / 1024
                ),
            ),
            None => format!("✗ {QUALITY_FILE}: falta"),
        },
        match &report.about {
            None => format!("✓ {ABOUT_FILE}: não há"),
            Some(file) => format!(
                "{} {ABOUT_FILE}: {} de {} KiB",
                mark(file.bytes <= ABOUT_MAX_BYTES),
                kib(file.bytes),
                ABOUT_MAX_BYTES / 1024
            ),
        },
    ];
    // The rule files with a broken reference, each on a line of its own, in their order.
    let mut rules: Vec<&str> = Vec::new();
    for broken in report
        .broken
        .iter()
        .filter(|b| b.file.starts_with(RULES_DIR))
    {
        if !rules.contains(&broken.file.as_str()) {
            rules.push(&broken.file);
        }
    }
    lines.extend(rules.into_iter().map(|file| {
        format!(
            "✗ {file}: {}",
            file_problems(report, &failures, file).join("; ")
        )
    }));
    lines.extend(
        warnings(report)
            .iter()
            .map(|w| format!("! {}", w.message())),
    );
    lines
}

/// What `file` has of the failures of the NS-94 (review of the NS-94, 1), for its line: the
/// limits of the engines, the repetition, the items of the standard missing and the broken
/// references.
fn file_problems(report: &Report, failures: &[Failure], file: &str) -> Vec<String> {
    let mut problems: Vec<String> = failures
        .iter()
        .filter_map(|failure| {
            // Only the limits of the engines here: the rest is read from the report below.
            let Failure::EngineLimit {
                engine, file: name, ..
            } = failure
            else {
                return None;
            };
            (*name == file).then(|| match engine {
                Engine::Codex => format!("passa dos {} KiB do Codex", CODEX_READ_MAX_BYTES / 1024),
                Engine::Claude => format!(
                    "passa dos {} caracteres do Claude",
                    thousands(CLAUDE_READ_MAX_CHARS)
                ),
            })
        })
        .collect();
    if file == AGENTS_FILE && report.duplicated.is_some() {
        problems.push(format!("texto repetido no {CLAUDE_FILE}"));
    }
    let missing = report
        .missing_texts
        .iter()
        .filter(|(name, _)| *name == file)
        .count();
    if missing > 0 {
        problems.push(if file == QUALITY_FILE {
            plural(
                missing,
                "regra geral do padrão faltando",
                "regras gerais do padrão faltando",
            )
        } else {
            plural(
                missing,
                "item de \"Como mudar estas instruções\" faltando",
                "itens de \"Como mudar estas instruções\" faltando",
            )
        });
    }
    let broken = report.broken.iter().filter(|b| b.file == file).count();
    if broken > 0 {
        problems.push(plural(broken, "indicação quebrada", "indicações quebradas"));
    }
    problems
}

/// `41,2 KiB → 12,0 KiB (−71%)`: the files of a cleanup before and after (NS-94, D13), the
/// percent rounded; without it when the "before" is 0.
pub fn reduction(before: u64, after: u64) -> String {
    let sizes = format!("{} → {}", kib(before), kib(after));
    if before == 0 {
        return sizes;
    }
    let percent = ((after as f64 - before as f64) * 100.0 / before as f64).round() as i64;
    let sign = match percent.signum() {
        -1 => "−",
        1 => "+",
        _ => "",
    };
    format!("{sizes} ({sign}{}%)", percent.abs())
}

/// The total of a `Snapshot` kept as JSON (0 for one that cannot be read).
pub fn snapshot_total(json: &str) -> u64 {
    Snapshot::from_json(json).unwrap_or_default().total()
}

/// The last cleanup recorded in the project, for the dialog: the date, the ticket and the
/// reduction.
pub fn cleanup_line(cleanup: Option<&crate::db::InstructionCleanup>) -> String {
    let Some(cleanup) = cleanup else {
        return "Nenhuma limpeza registrada.".into();
    };
    format!(
        "Última limpeza registrada: {}, ticket {}: {}.",
        cleanup
            .finished_at
            .get(..10)
            .unwrap_or(&cleanup.finished_at),
        cleanup.ticket_key,
        reduction(
            snapshot_total(&cleanup.before),
            snapshot_total(&cleanup.after)
        )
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
            // NS-94, D11: the date of the two limits of reading.
            "Conferido na documentação oficial em 2026-12-23.",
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
        // NS-94: with the section of the standard the AGENTS.md must carry (D9).
        let agents = agents_of(16_384 - claude);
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
        // NS-94: with the general rules the QUALITY.md must carry (D9).
        let quality = |size: usize| {
            format!(
                "{QUALITY_TEMPLATE}{}",
                "x".repeat(size - QUALITY_TEMPLATE.len())
            )
        };
        fs::write(root.join(QUALITY_FILE), quality(16_384)).unwrap();
        assert!(check(&inspect(&root)).is_empty());
        fs::write(root.join(QUALITY_FILE), quality(16_385)).unwrap();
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
            [Warning::LargeRule {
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
                // NS-94, D3: 66 000 bytes and characters, over the limit of each engine.
                Failure::EngineLimit {
                    engine: Engine::Codex,
                    file: CLAUDE_FILE,
                    size: 66_000
                },
                Failure::EngineLimit {
                    engine: Engine::Claude,
                    file: CLAUDE_FILE,
                    size: 66_000
                },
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
        // NS-94, D6: the four files, the ABOUT.md and the QUALITY.md included.
        assert_eq!(
            snap.files.keys().collect::<Vec<_>>(),
            [
                &ABOUT_FILE.to_string(),
                &AGENTS_FILE.to_string(),
                &CLAUDE_FILE.to_string(),
                &QUALITY_FILE.to_string()
            ]
        );
        assert_eq!(
            snap.files[CLAUDE_FILE],
            Loaded {
                bytes: CLAUDE_TEMPLATE.len() as u64,
                id: crate::variants::fnv1a([CLAUDE_TEMPLATE.as_bytes()]),
            }
        );
        let report = inspect(&root);
        assert_eq!(
            snap.total(),
            report.always_bytes() + 5 + QUALITY_TEMPLATE.len() as u64
        );
        // Another content of the same size is another id.
        fs::write(root.join(CLAUDE_FILE), "@AGENTS.mx\n").unwrap();
        let other = fingerprint(&inspect(&root));
        assert_ne!(other.files[CLAUDE_FILE].id, snap.files[CLAUDE_FILE].id);
        assert_eq!(other.total(), snap.total());
        // Without any of them, the four with nothing (NS-94, D6).
        let (_tmp, empty) = project();
        assert_eq!(fingerprint(&inspect(&empty)).total(), 0);
    }

    #[test]
    fn the_snapshot_goes_to_json_and_back() {
        let (_tmp, root) = adopted();
        let snap = fingerprint(&inspect(&root));
        let json = snap.to_json();
        // NS-94, D6: the ABOUT.md first, by name.
        assert!(
            json.starts_with("{\"ABOUT.md\":{\"bytes\":0,\"id\":\"\"},\"AGENTS.md\":{\"bytes\":"),
            "{json}"
        );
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
             bytes). O Codex lê no máximo 32 KiB (32768 bytes) das instruções: o CLAUDE.md tem \
             64,5 KiB (66000 bytes), 32,5 KiB além do limite. O Claude avisa acima de 40 000 \
             caracteres por arquivo: o CLAUDE.md tem 66 000 caracteres, 26 000 além do limite."
        );
        assert_eq!(
            item_lines(&report),
            [
                "✗ AGENTS.md: falta",
                // Review of the NS-94, 1: the limits of the engines on the line of the file.
                "✗ CLAUDE.md: 64,5 KiB, não é só a linha @AGENTS.md; passa dos 32 KiB do Codex; \
                 passa dos 40 000 caracteres do Claude",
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
            kind: crate::tickets::InstructionKind::Migration,
            before_check: None,
            after_check: None,
        };
        assert_eq!(
            cleanup_line(Some(&cleanup)),
            // NS-94: with the reduction (D13).
            "Última limpeza registrada: 2026-12-22, ticket NS-9: 66,0 KiB → 9,0 KiB (−86%)."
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

    // ---- NS-94, passo 1: as regras novas da conferência ----

    /// `AGENTS.md` with the section of the standard and `size` bytes in all (padded with `a`).
    fn agents_of(size: usize) -> String {
        let mut text = AGENTS_TEMPLATE.to_string();
        text.push_str(&"a".repeat(size - text.len()));
        text
    }

    fn engine_failures(report: &Report) -> Vec<Failure> {
        check(report)
            .into_iter()
            .filter(|f| matches!(f, Failure::EngineLimit { .. }))
            .collect()
    }

    #[test]
    fn codex_reads_32_kib_of_the_agents_md() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(CLAUDE_FILE)).unwrap();
        fs::write(root.join(AGENTS_FILE), agents_of(32_768)).unwrap();
        let codex = |r: &Report| {
            engine_failures(r)
                .into_iter()
                .filter(|f| {
                    matches!(
                        f,
                        Failure::EngineLimit {
                            engine: Engine::Codex,
                            ..
                        }
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(codex(&inspect(&root)), []);
        fs::write(root.join(AGENTS_FILE), agents_of(32_769)).unwrap();
        assert_eq!(
            codex(&inspect(&root)),
            [Failure::EngineLimit {
                engine: Engine::Codex,
                file: AGENTS_FILE,
                size: 32_769
            }]
        );
        assert_eq!(
            Failure::EngineLimit {
                engine: Engine::Codex,
                file: AGENTS_FILE,
                size: 42_189
            }
            .message(),
            "O Codex lê no máximo 32 KiB (32768 bytes) das instruções: o AGENTS.md tem 41,2 KiB \
             (42189 bytes), 9,2 KiB além do limite."
        );
        // Without an AGENTS.md, Codex reads the CLAUDE.md (the fallback the nick passes).
        let (_tmp, root) = project();
        fs::write(root.join(CLAUDE_FILE), "a".repeat(40 * 1024)).unwrap();
        assert!(
            engine_failures(&inspect(&root)).contains(&Failure::EngineLimit {
                engine: Engine::Codex,
                file: CLAUDE_FILE,
                size: 40 * 1024
            })
        );
    }

    #[test]
    fn claude_warns_over_40_000_characters_per_file() {
        let claude = |r: &Report| {
            engine_failures(r)
                .into_iter()
                .filter(|f| {
                    matches!(
                        f,
                        Failure::EngineLimit {
                            engine: Engine::Claude,
                            ..
                        }
                    )
                })
                .collect::<Vec<_>>()
        };
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(CLAUDE_FILE)).unwrap();
        let base = AGENTS_TEMPLATE.chars().count();
        let text =
            |chars: usize, fill: &str| format!("{AGENTS_TEMPLATE}{}", fill.repeat(chars - base));
        fs::write(root.join(AGENTS_FILE), text(40_000, "a")).unwrap();
        assert_eq!(claude(&inspect(&root)), []);
        fs::write(root.join(AGENTS_FILE), text(40_001, "a")).unwrap();
        assert_eq!(
            claude(&inspect(&root)),
            [Failure::EngineLimit {
                engine: Engine::Claude,
                file: AGENTS_FILE,
                size: 40_001
            }]
        );
        // Characters, not bytes: 40 000 accented characters pass.
        fs::write(root.join(AGENTS_FILE), text(40_000, "ç")).unwrap();
        assert!(fs::metadata(root.join(AGENTS_FILE)).unwrap().len() > 40_000);
        assert_eq!(claude(&inspect(&root)), []);
        assert_eq!(
            Failure::EngineLimit {
                engine: Engine::Claude,
                file: AGENTS_FILE,
                size: 52_310
            }
            .message(),
            "O Claude avisa acima de 40 000 caracteres por arquivo: o AGENTS.md tem 52 310 \
             caracteres, 12 310 além do limite."
        );
    }

    #[test]
    fn claude_checks_each_file_it_loads_and_never_the_quality_md() {
        let (_tmp, root) = project();
        let big = "b".repeat(40_001);
        // The CLAUDE.md and the AGENTS.md it imports, each by itself.
        fs::write(root.join(CLAUDE_FILE), format!("@AGENTS.md\n{big}")).unwrap();
        fs::write(root.join(AGENTS_FILE), &big).unwrap();
        let files: Vec<&str> = engine_failures(&inspect(&root))
            .into_iter()
            .filter_map(|f| match f {
                Failure::EngineLimit {
                    engine: Engine::Claude,
                    file,
                    ..
                } => Some(file),
                _ => None,
            })
            .collect();
        assert_eq!(files, [CLAUDE_FILE, AGENTS_FILE]);
        // An AGENTS.md the CLAUDE.md does not import is not loaded by Claude.
        fs::write(root.join(CLAUDE_FILE), "regra\n").unwrap();
        assert!(!engine_failures(&inspect(&root)).iter().any(|f| matches!(
            f,
            Failure::EngineLimit {
                engine: Engine::Claude,
                ..
            }
        )));
        // The QUALITY.md is read by the tool, not at the start: it never counts.
        let (_tmp, root) = adopted();
        fs::write(
            root.join(QUALITY_FILE),
            format!("{QUALITY_TEMPLATE}{}", "q".repeat(50_000)),
        )
        .unwrap();
        assert_eq!(engine_failures(&inspect(&root)), []);
    }

    #[test]
    fn a_line_of_the_claude_md_repeated_in_the_agents_md_fails() {
        let line30 = "x".repeat(29) + "y";
        let line29 = "z".repeat(29);
        let (_tmp, root) = adopted();
        fs::write(
            root.join(AGENTS_FILE),
            format!("{AGENTS_TEMPLATE}{line30}\n{line29}\n"),
        )
        .unwrap();
        fs::write(root.join(CLAUDE_FILE), format!("@AGENTS.md\n{line29}\n")).unwrap();
        let dup = |r: &Report| {
            check(r)
                .into_iter()
                .filter(|f| matches!(f, Failure::Duplicated(_)))
                .collect::<Vec<_>>()
        };
        assert_eq!(dup(&inspect(&root)), [], "29 characters do not count");
        fs::write(
            root.join(CLAUDE_FILE),
            format!("@AGENTS.md\n\n  {line30}  \n{line30}\n"),
        )
        .unwrap();
        let report = inspect(&root);
        let found = dup(&report);
        assert_eq!(
            found,
            [Failure::Duplicated(Repeated {
                first: AGENTS_FILE.into(),
                second: CLAUDE_FILE.into(),
                lines: 2,
                first_line: 3,
            })]
        );
        assert_eq!(
            found[0].message(),
            "Texto repetido entre AGENTS.md e CLAUDE.md: 2 linhas (a primeira na linha 3 do \
             CLAUDE.md)."
        );
        // It can come together with the failure of a CLAUDE.md that is not only the import.
        assert!(check(&report).contains(&Failure::ClaudeNotImport));
    }

    #[test]
    fn headings_comments_fences_separators_the_import_and_the_sentinel_never_repeat() {
        let long = "texto longo o bastante para contar como linha";
        let lines = [
            format!("# {long}"),
            format!("<!-- {long} -->"),
            format!("```{long}"),
            "-".repeat(40),
            format!("Fim das instruções: {long}."),
        ];
        let block = lines.join("\n") + "\n@AGENTS.md\n";
        let (_tmp, root) = adopted();
        fs::write(root.join(AGENTS_FILE), format!("{AGENTS_TEMPLATE}{block}")).unwrap();
        fs::write(root.join(CLAUDE_FILE), &block).unwrap();
        assert!(
            !check(&inspect(&root))
                .iter()
                .any(|f| matches!(f, Failure::Duplicated(_)))
        );
    }

    #[test]
    fn a_line_repeated_between_agents_and_quality_is_a_warning() {
        let line = "Uma regra que aparece em dois arquivos diferentes.";
        let (_tmp, root) = adopted();
        fs::write(
            root.join(AGENTS_FILE),
            format!("{AGENTS_TEMPLATE}- {line}\n"),
        )
        .unwrap();
        fs::write(
            root.join(QUALITY_FILE),
            format!("{QUALITY_TEMPLATE}\n- {line}\n"),
        )
        .unwrap();
        let report = inspect(&root);
        assert_eq!(check(&report), []);
        let quality_line = QUALITY_TEMPLATE.lines().count() + 2;
        let found = warnings(&report);
        assert_eq!(
            found,
            [Warning::DuplicatedAcross(Repeated {
                first: AGENTS_FILE.into(),
                second: QUALITY_FILE.into(),
                lines: 1,
                first_line: quality_line,
            })]
        );
        assert_eq!(
            found[0].message(),
            format!(
                "Texto repetido entre AGENTS.md e QUALITY.md: 1 linha (a primeira na linha \
                 {quality_line} do QUALITY.md)."
            )
        );
    }

    fn broken(report: &Report) -> Vec<Failure> {
        check(report)
            .into_iter()
            .filter(|f| matches!(f, Failure::BrokenReference(_)))
            .collect()
    }

    #[test]
    fn a_reference_to_a_missing_file_fails_with_file_and_line() {
        let (_tmp, root) = adopted();
        fs::write(
            root.join(QUALITY_FILE),
            format!("{QUALITY_TEMPLATE}\n- Leia `docs/regras/x.md` antes.\n"),
        )
        .unwrap();
        let line = QUALITY_TEMPLATE.lines().count() + 2;
        let found = broken(&inspect(&root));
        assert_eq!(
            found,
            [Failure::BrokenReference(Broken {
                file: QUALITY_FILE.into(),
                line,
                target: "docs/regras/x.md".into(),
            })]
        );
        assert_eq!(
            found[0].message(),
            format!("QUALITY.md, linha {line}: `docs/regras/x.md` não existe.")
        );
        assert_eq!(
            Failure::BrokenReference(Broken {
                file: "docs/regras/bash.md".into(),
                line: 12,
                target: "lib/assert.sh".into()
            })
            .message(),
            "docs/regras/bash.md, linha 12: `lib/assert.sh` não existe."
        );
    }

    /// A folder of the index, a link relative to the folder of the file, a name found at the end
    /// of a path of the project (decision of the user in the NS-94), `#anchor` and `:12` cut.
    #[test]
    fn references_that_exist_pass() {
        let (_tmp, root) = adopted();
        fs::create_dir_all(root.join("apps/stock")).unwrap();
        fs::create_dir_all(root.join("nick/src/db")).unwrap();
        fs::write(root.join("nick/src/db/migrations.rs"), "").unwrap();
        fs::write(root.join("nick/src/lib.rs"), "").unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(root.join(RULES_DIR).join("y.md"), "y\n").unwrap();
        fs::write(
            root.join(RULES_DIR).join("x.md"),
            "- Ao mexer em `apps/stock/`, leia [o outro](y.md#topo).\n\
             - Veja `lib.rs`, `db/migrations.rs:12` e `nick/src/lib.rs#L3`.\n",
        )
        .unwrap();
        assert_eq!(broken(&inspect(&root)), []);
    }

    #[test]
    fn what_is_not_a_path_is_never_checked() {
        let (_tmp, root) = adopted();
        fs::write(
            root.join(AGENTS_FILE),
            format!(
                "{AGENTS_TEMPLATE}- Veja `https://x.org/a.md`, `<ID>/plan.md`, `*.md`, \
                 `~/.claude/CLAUDE.md`, `/etc/x.conf`, `-flag/x`, `config::load`, \
                 `um texto/com espaço.md`, `!HISTORY.md`, `@outro.md`, `(s/N)`, `a=b/c`, \
                 `$HOME/x.md`, `x?.md`, `{{a}}/b`, `Cargo` e `lib`.\n\
                 <!-- Ao mexer em `caminho/`, leia `docs/regras/x.md`.\n\
                 em duas linhas: `docs/regras/y.md` -->\n\
                 ```\n@dentro/da/cerca.md\n```\n"
            ),
        )
        .unwrap();
        assert_eq!(broken(&inspect(&root)), []);
    }

    /// The files of the standard have their own failures (no double failure).
    #[test]
    fn the_files_of_the_standard_are_not_references() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(QUALITY_FILE)).unwrap();
        fs::remove_file(root.join(CLAUDE_FILE)).unwrap();
        fs::write(
            root.join(AGENTS_FILE),
            format!("{AGENTS_TEMPLATE}- `ABOUT.md`, `.nick/HISTORY.md`, `CLAUDE.md`.\n"),
        )
        .unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::NoQuality]);
    }

    #[test]
    fn the_history_is_not_checked_for_references() {
        let (_tmp, root) = adopted();
        fs::write(
            root.join(history_path()),
            format!("{HISTORY_TEMPLATE}\n- Onde vale hoje: `docs/regras/saiu.md`\n"),
        )
        .unwrap();
        assert_eq!(broken(&inspect(&root)), []);
    }

    /// The alert reads without the references (no walk of the project, NS-94).
    #[test]
    fn the_scope_of_the_alert_leaves_the_references_out() {
        let (_tmp, root) = adopted();
        fs::write(
            root.join(AGENTS_FILE),
            format!("{AGENTS_TEMPLATE}- `docs/regras/x.md`\n"),
        )
        .unwrap();
        assert_eq!(broken(&inspect(&root)).len(), 1);
        assert_eq!(broken(&inspect_with(&root, Scope::WithoutReferences)), []);
    }

    #[test]
    fn a_record_of_7_lines_is_a_warning() {
        let record = |lines: usize| {
            let mut text = "## 2026-12-23 NS-1 — assunto\n".to_string();
            for n in 1..lines {
                text.push_str(&format!("- linha {n}\n"));
            }
            text
        };
        let (_tmp, root) = adopted();
        fs::write(
            root.join(history_path()),
            format!("{HISTORY_TEMPLATE}\n{}\n", record(6)),
        )
        .unwrap();
        assert_eq!(warnings(&inspect(&root)), []);
        fs::write(
            root.join(history_path()),
            format!("{HISTORY_TEMPLATE}\n{}\n\n{}", record(6), record(7)),
        )
        .unwrap();
        let line = HISTORY_TEMPLATE.lines().count() + 2 + 6 + 2;
        let found = warnings(&inspect(&root));
        assert_eq!(found, [Warning::LongRecord { line, lines: 7 }]);
        assert_eq!(
            found[0].message(),
            format!(".nick/HISTORY.md, linha {line}: registro com 7 linhas; o limite é 6.")
        );
    }

    fn missing_texts(report: &Report) -> Vec<Failure> {
        check(report)
            .into_iter()
            .filter(|f| matches!(f, Failure::MissingStandardText { .. }))
            .collect()
    }

    #[test]
    fn standard_items_splits_the_items_of_a_list() {
        let items = standard_items("- um\n  dois\n- três\n- quatro\n  cinco\n  seis\n");
        assert_eq!(items, ["um dois", "três", "quatro cinco seis"]);
        assert_eq!(standard_items(&quality_rules()).len(), 5);
        assert_eq!(standard_items(&change_rules_section()).len(), 4);
    }

    #[test]
    fn the_templates_of_the_nick_have_the_text_of_the_standard() {
        let (_tmp, root) = adopted();
        assert_eq!(missing_texts(&inspect(&root)), []);
    }

    #[test]
    fn a_general_rule_missing_in_the_quality_md_fails_alone() {
        let items = standard_items(&quality_rules());
        let dry = quality_rules()
            .split("\n- ")
            .find(|item| item.starts_with("Mantenha"))
            .unwrap()
            .to_string();
        let (_tmp, root) = adopted();
        fs::write(
            root.join(QUALITY_FILE),
            QUALITY_TEMPLATE.replace(&format!("- {dry}\n"), ""),
        )
        .unwrap();
        let found = missing_texts(&inspect(&root));
        assert_eq!(
            found,
            [Failure::MissingStandardText {
                file: QUALITY_FILE,
                start: "Mantenha o código DRY: cada regra ou conhecimento…".into()
            }]
        );
        assert!(items[1].starts_with("Mantenha"));
        assert_eq!(
            found[0].message(),
            "O QUALITY.md não traz a regra geral do padrão que começa com \"Mantenha o código \
             DRY: cada regra ou conhecimento…\"."
        );
    }

    #[test]
    fn an_item_of_how_to_change_missing_in_the_agents_md_fails_alone() {
        let item = change_rules_section()
            .split("\n- ")
            .find(|item| item.starts_with("Uma regra do projeto"))
            .unwrap()
            .to_string();
        let (_tmp, root) = adopted();
        fs::write(
            root.join(AGENTS_FILE),
            AGENTS_TEMPLATE.replace(&format!("- {item}"), ""),
        )
        .unwrap();
        let found = missing_texts(&inspect(&root));
        assert_eq!(
            found,
            [Failure::MissingStandardText {
                file: AGENTS_FILE,
                start: "Uma regra do projeto vai para estas instruções,…".into()
            }]
        );
        assert_eq!(
            found[0].message(),
            "O AGENTS.md não traz o item do padrão da seção \"Como mudar estas instruções\" \
             que começa com \"Uma regra do projeto vai para estas instruções,…\"."
        );
    }

    #[test]
    fn another_line_break_and_a_detail_before_or_after_pass() {
        let (_tmp, root) = adopted();
        let quality = QUALITY_TEMPLATE
            .replace(
                "- Sem valores mágicos: números e textos com significado (códigos, estados, \
                 permissões) viram\n  uma constante",
                "- Projeto: no Django, nunca o número cru. Sem valores mágicos:\n  números e \
                 textos com significado (códigos, estados, permissões) viram uma constante",
            )
            .replace(
                "explícito é melhor que\n  implícito.",
                "explícito é melhor que implícito. Detalhe do projeto depois.",
            );
        assert_ne!(quality, QUALITY_TEMPLATE);
        fs::write(root.join(QUALITY_FILE), quality).unwrap();
        assert_eq!(missing_texts(&inspect(&root)), []);
    }

    #[test]
    fn a_word_changed_or_a_detail_in_the_middle_fails() {
        for (from, to) in [
            ("escolha a legível", "escolha a mais legível"),
            (
                "Sem valores mágicos: números",
                "Sem valores mágicos (ex: IntegerChoices): números",
            ),
        ] {
            let (_tmp, root) = adopted();
            fs::write(root.join(QUALITY_FILE), QUALITY_TEMPLATE.replace(from, to)).unwrap();
            assert_eq!(missing_texts(&inspect(&root)).len(), 1, "{to}");
        }
    }

    #[test]
    fn without_the_file_only_its_own_failure() {
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(QUALITY_FILE)).unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::NoQuality]);
        let (_tmp, root) = adopted();
        fs::remove_file(root.join(AGENTS_FILE)).unwrap();
        assert_eq!(check(&inspect(&root)), [Failure::NoAgents]);
    }

    /// The rules of the nick_secrets itself carry the text of the standard.
    #[test]
    fn the_quality_and_agents_of_the_nick_secrets_have_the_text_of_the_standard() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert_eq!(
            missing_texts(&inspect_with(root, Scope::WithoutReferences)),
            []
        );
    }

    #[test]
    fn the_validation_text_has_the_lines_in_order_and_the_result() {
        let (_tmp, root) = adopted();
        let (text, code) = validation_text(&inspect(&root));
        assert_eq!(
            (text.as_str(), code),
            ("Resultado: passou (0 avisos).\n", 0)
        );
        fs::remove_file(root.join(history_path())).unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(root.join(RULES_DIR).join("x.md"), "a".repeat(9_216)).unwrap();
        fs::write(
            root.join(QUALITY_FILE),
            format!("{QUALITY_TEMPLATE}`sumiu/x.md`\n"),
        )
        .unwrap();
        let line = QUALITY_TEMPLATE.lines().count() + 1;
        let (text, code) = validation_text(&inspect(&root));
        assert_eq!(code, 1);
        assert_eq!(
            text,
            format!(
                "FALHA: Falta o .nick/HISTORY.md.\n\
                 FALHA: QUALITY.md, linha {line}: `sumiu/x.md` não existe.\n\
                 AVISO: docs/regras/x.md tem 9,0 KiB (9216 bytes); o limite é 8 KiB (aviso).\n\
                 Resultado: falhou (2 falhas, 1 aviso).\n"
            )
        );
        fs::write(root.join(history_path()), HISTORY_TEMPLATE).unwrap();
        fs::write(root.join(QUALITY_FILE), QUALITY_TEMPLATE).unwrap();
        let (text, code) = validation_text(&inspect(&root));
        assert_eq!(code, 0);
        assert!(text.ends_with("Resultado: passou (1 aviso).\n"), "{text}");
        assert_eq!(validation_counts(&inspect(&root)), "0 falhas, 1 aviso");
    }

    // ---- NS-94, passo 5: o alerta, os limites e o crescimento ----

    fn cleanup(finished_at: &str, after: &str) -> crate::db::InstructionCleanup {
        crate::db::InstructionCleanup {
            ticket_id: 1,
            ticket_key: "NS-9".into(),
            before: "{}".into(),
            finished_at: finished_at.into(),
            after: after.into(),
            kind: crate::tickets::InstructionKind::Cleanup,
            before_check: None,
            after_check: None,
        }
    }

    /// A project with only an `AGENTS.md` of `bytes` bytes (the alert reads only sizes).
    fn agents_only(bytes: usize) -> (tempfile::TempDir, PathBuf) {
        let (tmp, root) = project();
        fs::write(root.join(AGENTS_FILE), "a".repeat(bytes)).unwrap();
        (tmp, root)
    }

    const AFTER_1000: &str = "{\"AGENTS.md\":{\"bytes\":1000,\"id\":\"x\"}}";
    const TODAY: &str = "2026-12-24";

    #[test]
    fn without_a_cleanup_the_alert_says_it_was_never_done() {
        let (_tmp, root) = agents_only(10);
        let reasons = alert(&inspect(&root), None, TODAY, &Limits::default()).unwrap();
        assert_eq!(reasons, [Reason::Never]);
        assert_eq!(
            reasons[0].message(),
            "Limpeza das instruções nunca foi feita."
        );
    }

    #[test]
    fn the_days_alert_from_the_limit_on() {
        let (_tmp, root) = agents_only(1000);
        let report = inspect(&root);
        let at = |date: &str| cleanup(&format!("{date}T23:59:00Z"), AFTER_1000);
        assert_eq!(
            alert(&report, Some(&at("2026-09-26")), TODAY, &Limits::default()),
            None
        );
        let reasons = alert(&report, Some(&at("2026-09-25")), TODAY, &Limits::default()).unwrap();
        assert_eq!(
            reasons,
            [Reason::Days {
                days: 90,
                limit: 90
            }]
        );
        assert_eq!(
            Reason::Days {
                days: 97,
                limit: 90
            }
            .message(),
            "Faz 97 dias desde a última limpeza (limite: 90)."
        );
        let limits = Limits::parse(b"INSTRUCTIONS_CLEANUP_DAYS=\"30\"\n");
        assert_eq!((limits.days, limits.invalid), (30, false));
        assert_eq!(
            alert(&report, Some(&at("2026-11-24")), TODAY, &limits),
            Some(vec![Reason::Days {
                days: 30,
                limit: 30
            }])
        );
        assert_eq!(days_between("2024-02-28", "2024-03-01"), Some(2));
        assert_eq!(days_between("x", TODAY), None);
    }

    #[test]
    fn the_growth_alerts_from_the_limit_on() {
        let yesterday = cleanup("2026-12-23T10:00:00Z", AFTER_1000);
        for (bytes, alerts) in [(1240, false), (1250, true)] {
            let (_tmp, root) = agents_only(bytes);
            let report = inspect(&root);
            assert_eq!(
                growth(&report, &yesterday),
                Some((bytes as i64 - 1000) / 10)
            );
            assert_eq!(
                alert(&report, Some(&yesterday), TODAY, &Limits::default()),
                alerts.then(|| vec![Reason::Growth {
                    percent: 25,
                    limit: 25
                }]),
                "{bytes}"
            );
        }
        assert_eq!(
            Reason::Growth {
                percent: 31,
                limit: 25
            }
            .message(),
            "As instruções cresceram 31% desde a última limpeza (limite: 25%)."
        );
        let limits = Limits::parse(b"INSTRUCTIONS_CLEANUP_GROWTH=\"50\"\n");
        let (_tmp, root) = agents_only(1490);
        assert_eq!(
            alert(&inspect(&root), Some(&yesterday), TODAY, &limits),
            None
        );
        // Base 0 never alerts.
        let empty = cleanup(
            "2026-12-23T10:00:00Z",
            "{\"AGENTS.md\":{\"bytes\":0,\"id\":\"\"}}",
        );
        assert_eq!(growth(&inspect(&root), &empty), None);
        assert_eq!(
            alert(&inspect(&root), Some(&empty), TODAY, &Limits::default()),
            None
        );
    }

    /// D6: the history and the rules never count; the `QUALITY.md` counts, but not against an
    /// old record (of the NS-92) that did not measure it.
    #[test]
    fn what_counts_in_the_growth() {
        let (_tmp, root) = adopted();
        let after = fingerprint(&inspect(&root)).to_json();
        let done = cleanup("2026-12-23T10:00:00Z", &after);
        fs::write(root.join(history_path()), "h".repeat(100_000)).unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(root.join(RULES_DIR).join("x.md"), "r".repeat(7_000)).unwrap();
        assert_eq!(growth(&inspect(&root), &done), Some(0));
        let quality = QUALITY_TEMPLATE.len() as u64;
        fs::write(
            root.join(QUALITY_FILE),
            format!("{QUALITY_TEMPLATE}{}", "q".repeat(5_000)),
        )
        .unwrap();
        let total = fingerprint(&inspect(&root)).total() - 5_000;
        assert_eq!(
            growth(&inspect(&root), &done),
            Some(5_000 * 100 / total as i64)
        );
        // A record of the NS-92: only AGENTS.md and CLAUDE.md.
        let old = Snapshot::from_json(&after).unwrap();
        let old: BTreeMap<String, Loaded> = old
            .files
            .into_iter()
            .filter(|(name, _)| name == AGENTS_FILE || name == CLAUDE_FILE)
            .collect();
        let old = cleanup("2026-12-23T10:00:00Z", &Snapshot { files: old }.to_json());
        assert_eq!(growth(&inspect(&root), &old), Some(0));
        assert!(quality > 0);
    }

    #[test]
    fn the_fingerprint_always_has_the_four_files() {
        let (_tmp, empty) = project();
        let snap = fingerprint(&inspect(&empty));
        assert_eq!(
            snap.files.keys().map(String::as_str).collect::<Vec<_>>(),
            [ABOUT_FILE, AGENTS_FILE, CLAUDE_FILE, QUALITY_FILE]
        );
        assert!(snap.files.values().all(|f| f.bytes == 0 && f.id.is_empty()));
        let (_tmp, root) = adopted();
        let snap = fingerprint(&inspect(&root));
        assert_eq!(
            snap.files[QUALITY_FILE].bytes,
            QUALITY_TEMPLATE.len() as u64
        );
        assert_eq!(snap.files[ABOUT_FILE].bytes, 0);
    }

    #[test]
    fn an_engine_over_its_limit_alerts_even_after_a_cleanup_yesterday() {
        let (_tmp, root) = agents_only(40_000);
        let yesterday = cleanup(
            "2026-12-23T10:00:00Z",
            "{\"AGENTS.md\":{\"bytes\":40000,\"id\":\"x\"}}",
        );
        let reasons = alert(&inspect(&root), Some(&yesterday), TODAY, &Limits::default()).unwrap();
        assert_eq!(
            reasons,
            [Reason::EngineLimit(Failure::EngineLimit {
                engine: Engine::Codex,
                file: AGENTS_FILE,
                size: 40_000
            })]
        );
        let Reason::EngineLimit(failure) = &reasons[0] else {
            panic!("{reasons:?}")
        };
        assert_eq!(reasons[0].message(), failure.message());
    }

    /// The failures of the check (here, a text of the standard missing) never light the red.
    #[test]
    fn a_failure_of_the_check_does_not_alert() {
        let (_tmp, root) = adopted();
        fs::write(root.join(QUALITY_FILE), "# Qualidade\n").unwrap();
        let report = inspect(&root);
        assert!(!missing_texts(&report).is_empty());
        let done = cleanup("2026-12-23T10:00:00Z", &fingerprint(&report).to_json());
        assert_eq!(alert(&report, Some(&done), TODAY, &Limits::default()), None);
    }

    #[test]
    fn every_reason_shows_in_the_order_of_the_plan() {
        let (_tmp, root) = agents_only(40_000);
        let old = cleanup("2026-01-01T10:00:00Z", AFTER_1000);
        let reasons = alert(&inspect(&root), Some(&old), TODAY, &Limits::default()).unwrap();
        assert!(matches!(reasons[0], Reason::EngineLimit(_)));
        assert!(matches!(reasons[1], Reason::Days { .. }));
        assert!(matches!(reasons[2], Reason::Growth { .. }));
        assert_eq!(reasons.len(), 3);
        let reasons = alert(&inspect(&root), None, TODAY, &Limits::default()).unwrap();
        assert!(matches!(
            reasons[..],
            [Reason::EngineLimit(_), Reason::Never]
        ));
        assert_eq!(
            alert_text(&[Reason::Never], &Limits::default()),
            "Limpeza das instruções nunca foi feita."
        );
    }

    #[test]
    fn an_invalid_limit_uses_the_default_and_says_so() {
        for conf in [
            "INSTRUCTIONS_CLEANUP_DAYS=\"0\"\n",
            "INSTRUCTIONS_CLEANUP_DAYS=\"dez\"\n",
            "INSTRUCTIONS_CLEANUP_GROWTH=\"0\"\n",
            "INSTRUCTIONS_CLEANUP_GROWTH=\"1001\"\n",
            "INSTRUCTIONS_CLEANUP_GROWTH=\"2.5\"\n",
        ] {
            let limits = Limits::parse(conf.as_bytes());
            assert_eq!(
                (limits.days, limits.growth, limits.invalid),
                (90, 25, true),
                "{conf}"
            );
        }
        let limits = Limits::parse(b"INSTRUCTIONS_CLEANUP_GROWTH=\"1000\"\n");
        assert_eq!((limits.growth, limits.invalid), (1000, false));
        assert_eq!(Limits::parse(b""), Limits::default());
        let invalid = Limits::parse(b"INSTRUCTIONS_CLEANUP_DAYS=\"0\"\n");
        assert_eq!(
            alert_text(&[Reason::Never], &invalid),
            "Limpeza das instruções nunca foi feita. Limite inválido no nick.conf; usando o \
             padrão."
        );
    }

    /// The notes of the two keys say the defaults the limits use.
    #[test]
    fn the_notes_of_the_keys_say_the_defaults() {
        let note = |name: &str| {
            crate::config::NICK_KEYS
                .iter()
                .find(|key| key.name == name)
                .unwrap()
                .note
        };
        let limits = Limits::default();
        assert!(
            note("INSTRUCTIONS_CLEANUP_DAYS")
                .starts_with(&format!("vazio usa o padrão {}:", limits.days))
        );
        assert!(
            note("INSTRUCTIONS_CLEANUP_GROWTH")
                .starts_with(&format!("vazio usa o padrão {}:", limits.growth))
        );
        assert_eq!(
            (limits.days, limits.growth),
            (CLEANUP_DAYS_DEFAULT, CLEANUP_GROWTH_DEFAULT)
        );
    }

    /// NS-94, D3 and D11: the standard says the two limits of reading, the source and the date,
    /// in the place of "o Claude Code recomenda arquivos curtos".
    #[test]
    fn the_standard_says_the_limits_of_the_two_engines() {
        let limits = &STANDARD_TEMPLATE[STANDARD_TEMPLATE.find("## Limites de tamanho").unwrap()..];
        let limits: String = limits.split_whitespace().collect::<Vec<_>>().join(" ");
        for part in [
            "O Codex lê no máximo 32 KiB das instruções do projeto (`project_doc_max_bytes`, \
             padrão);",
            "o Claude Code avisa acima de 40 000 caracteres por arquivo carregado no início da \
             sessão (code.claude.com/docs/en/memory).",
            "Conferido na documentação oficial em 2026-12-23.",
        ] {
            assert!(limits.contains(part), "{part}\n{limits}");
        }
        assert!(!STANDARD_TEMPLATE.contains("recomenda arquivos curtos"));
    }

    // ---- Review do NS-94 ----

    /// Review, 1: a file with a failure of the new checks is `✗` on its line, with what it has;
    /// a rule file with a broken reference gets a line of its own.
    #[test]
    fn the_line_of_a_file_with_a_new_failure_is_marked() {
        let (_tmp, root) = adopted();
        let report = inspect(&root);
        let lines = item_lines(&report);
        assert!(lines[0].starts_with("✓ AGENTS.md: "), "{lines:?}");
        assert!(lines[5].starts_with("✓ QUALITY.md: "), "{lines:?}");
        let agents = format!("{AGENTS_TEMPLATE}\nVeja `lib/x.sh` e `lib/y.sh`.\n");
        fs::write(root.join(AGENTS_FILE), &agents).unwrap();
        let dry = quality_rules()
            .split("\n- ")
            .find(|item| item.starts_with("Mantenha"))
            .unwrap()
            .to_string();
        let quality = QUALITY_TEMPLATE.replace(&format!("- {dry}\n"), "");
        assert_ne!(quality, QUALITY_TEMPLATE);
        fs::write(root.join(QUALITY_FILE), &quality).unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(root.join(RULES_DIR).join("x.md"), "Veja `lib/z.sh`.\n").unwrap();
        let report = inspect(&root);
        let lines = item_lines(&report);
        assert_eq!(
            lines[0],
            format!(
                "✗ AGENTS.md: {}; 2 indicações quebradas",
                kib(agents.len() as u64)
            )
        );
        assert_eq!(
            lines[5],
            format!(
                "✗ QUALITY.md: {} de 16 KiB; 1 regra geral do padrão faltando",
                kib(quality.len() as u64)
            )
        );
        assert_eq!(lines[7], "✗ docs/regras/x.md: 1 indicação quebrada");
        assert_eq!(lines.len(), 8, "{lines:?}");
    }

    /// Review, 1: the repetition and the missing items of the AGENTS.md on its line.
    #[test]
    fn the_repetition_and_the_items_of_the_agents_md_on_its_line() {
        let (_tmp, root) = adopted();
        let line = "Uma regra comprida que aparece igual nos dois arquivos de instrução.";
        let section = change_rules_section();
        let raw: Vec<&str> = section.split("\n- ").skip(1).collect();
        let agents = AGENTS_TEMPLATE
            .replace(&format!("- {}\n", raw[0]), "")
            .replace(&format!("- {}\n", raw[1]), "")
            + &format!("\n{line}\n");
        assert_eq!(missing_texts(&inspect_text(&root, &agents)).len(), 2);
        fs::write(root.join(AGENTS_FILE), &agents).unwrap();
        fs::write(root.join(CLAUDE_FILE), format!("@AGENTS.md\n{line}\n")).unwrap();
        let lines = item_lines(&inspect(&root));
        assert_eq!(
            lines[0],
            format!(
                "✗ AGENTS.md: {}; texto repetido no CLAUDE.md; 2 itens de \"Como mudar estas \
                 instruções\" faltando",
                kib(agents.len() as u64)
            )
        );
    }

    fn inspect_text(root: &Path, agents: &str) -> Report {
        fs::write(root.join(AGENTS_FILE), agents).unwrap();
        inspect(root)
    }

    /// Review, 8: a span of backticks broken by the line ends on the next one: its text is not a
    /// path, and the path after it is still checked.
    #[test]
    fn a_span_of_backticks_broken_by_the_line_goes_on_to_the_next() {
        let (_tmp, root) = adopted();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(
            root.join(RULES_DIR).join("x.md"),
            "- Passe com `claude --settings\n  \"<x>\"`; nunca altere o `lib/falta.sh` do projeto.\n\n\
             Um `parágrafo\n\nnovo` não continua.\n",
        )
        .unwrap();
        let report = inspect(&root);
        assert_eq!(
            report.broken,
            [Broken {
                file: "docs/regras/x.md".into(),
                line: 2,
                target: "lib/falta.sh".into(),
            }]
        );
    }

    /// Review, 9: a reference out of the project is never looked for outside it: broken, even
    /// when the path exists on this machine; `..` that stays inside is fine.
    #[test]
    fn a_reference_out_of_the_project_is_broken() {
        let (_tmp, root) = adopted();
        fs::write(root.parent().unwrap().join("fora.md"), "x").unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(
            root.join(RULES_DIR).join("x.md"),
            "Veja `../fora.md`, `../../fora.md`, `../../AGENTS.md` e `../regras/x.md`.\n",
        )
        .unwrap();
        let targets: Vec<String> = inspect(&root)
            .broken
            .into_iter()
            .map(|broken| broken.target)
            .collect();
        assert_eq!(targets, ["../fora.md", "../../fora.md"]);
    }

    fn broken_targets(root: &Path) -> Vec<String> {
        inspect(root)
            .broken
            .into_iter()
            .map(|broken| broken.target)
            .collect()
    }

    /// Manual test of the NS-94 (path 1 of the user): what the `.gitignore` covers passes even
    /// when it does not exist on this machine (a build folder, `.nick/troca/`), from the root or
    /// from the folder of the file, with or without the final `/`; what it does not cover still
    /// fails.
    #[test]
    fn a_reference_covered_by_the_gitignore_passes_without_existing() {
        let (_tmp, root) = adopted_in_git();
        fs::write(root.join(".gitignore"), "build/\n*.log\n").unwrap();
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(
            root.join(RULES_DIR).join("x.md"),
            "Gere em `build/` (`build/out/app.json`, `build/out`), veja `local/x.log` e\n\
             `.nick/troca/`; `falta/` e `build.md` não existem.\n",
        )
        .unwrap();
        assert_eq!(broken_targets(&root), ["falta/", "build.md"]);
    }

    /// Manual test of the NS-94: a short name is found only among the files that git does not
    /// ignore, never inside an ignored folder (leftovers of a build), so the result is the same
    /// on a new clone; out of git the whole disk still counts.
    #[test]
    fn a_short_name_is_never_found_inside_an_ignored_folder() {
        let (_tmp, root) = adopted_in_git();
        fs::write(root.join(".gitignore"), "build/\n").unwrap();
        for dir in ["build/sobra/refs/heads", "src/refs/tags"] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("v1"), "").unwrap();
        }
        fs::create_dir_all(root.join(RULES_DIR)).unwrap();
        fs::write(
            root.join(RULES_DIR).join("x.md"),
            "Fora de `refs/heads` e de `refs/tags`.\n",
        )
        .unwrap();
        assert_eq!(broken_targets(&root), ["refs/heads"]);
        fs::remove_dir_all(root.join(".git")).unwrap();
        assert_eq!(broken_targets(&root), Vec::<String>::new());
    }

    /// Review, 5: the scope of the alert never asks git (nor walks the project).
    #[test]
    fn the_scope_of_the_alert_does_not_ask_git() {
        let (_tmp, root) = adopted();
        let report = inspect_with(&root, Scope::WithoutReferences);
        assert_eq!(report.gitignore, Gitignore::NotRead);
        assert_eq!(check(&report), []);
        assert_eq!(inspect(&root).gitignore, Gitignore::Versioned);
    }

    // ---- NS-94, passo 6: o resultado ----

    #[test]
    fn the_reduction_says_before_after_and_the_percent() {
        assert_eq!(reduction(42_189, 12_288), "41,2 KiB → 12,0 KiB (−71%)");
        assert_eq!(reduction(1_000, 1_100), "1,0 KiB → 1,1 KiB (+10%)");
        assert_eq!(reduction(1_000, 1_000), "1,0 KiB → 1,0 KiB (0%)");
        assert_eq!(reduction(0, 9_216), "0,0 KiB → 9,0 KiB");
    }

    #[test]
    fn the_line_of_the_last_cleanup_has_the_reduction() {
        let mut cleanup = cleanup(
            "2026-12-22T10:00:00Z",
            "{\"AGENTS.md\":{\"bytes\":9216,\"id\":\"b\"}}",
        );
        cleanup.before = "{\"CLAUDE.md\":{\"bytes\":67584,\"id\":\"a\"}}".into();
        assert_eq!(
            cleanup_line(Some(&cleanup)),
            "Última limpeza registrada: 2026-12-22, ticket NS-9: 66,0 KiB → 9,0 KiB (−86%)."
        );
    }
}
