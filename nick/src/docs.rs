//! The docs dir of a ticket in a project, `<project>/.nick/docs/<ID>/` (NS-36), with no screen:
//! its path, whether its artifacts (`plan.md`, `review.md`) exist right now, read from the disk
//! at each call, the plan content for the engine suggestion (NS-71), the rename of
//! the dir when the ID of the ticket is edited (`tickets::edit_id`) and, since the NS-81, the
//! `.nick/` tree an agent needs when it opens (`prepare_nick_dir`, the old `config_dir_prepare` of
//! bash) and, since the NS-82, the creation and the save of the `.nick/nick.conf` of the config
//! form (`create_config`, `update_config`: the old bin/nick-init, without the questions). These are
//! the only writes of the nick inside a project (a structural test checks that
//! only this file writes there). The rename uses `renameat2(RENAME_NOREPLACE)`: `rename(2)`
//! silently replaces an empty directory at the destination, and the edition must never overwrite
//! nor merge folders. The errors are the messages for the status bar, in PT-BR.

use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use nix::errno::Errno;
use nix::fcntl::{AT_FDCWD, RenameFlags, renameat2};

/// The dir of the nick in a project (`prepare_nick_dir` creates it; bin/nick-init until the NS-82).
pub const NICK_DIR_NAME: &str = ".nick";
/// The dir of the docs of the tickets, inside `NICK_DIR_NAME`.
pub const DOCS_DIR_NAME: &str = "docs";
/// The dir where the user and the agents trade files, inside `NICK_DIR_NAME` (NS-78: announced
/// at the end of every prompt, prompt.rs).
pub const EXCHANGE_DIR_NAME: &str = "troca";
/// The plan of a ticket (the Tech Leader writes it; Dev and Review read it).
pub const PLAN_FILE_NAME: &str = "plan.md";
/// The review of a ticket (the Review writes it).
pub const REVIEW_FILE_NAME: &str = "review.md";
/// The standard of the instructions, in the folder of a ticket of migration (the nick writes it).
pub const STANDARD_FILE_NAME: &str = "instrucoes.md";
/// The templates of quality of the stacks of the project, next to the standard (NS-92).
pub const QUALITY_FILE_NAME: &str = "qualidade.md";

/// `<project>/.nick/docs/<key>`.
pub fn docs_dir(project: &Path, key: &str) -> PathBuf {
    project.join(NICK_DIR_NAME).join(DOCS_DIR_NAME).join(key)
}

/// `.nick/docs/<key>/`, relative to the project: how the messages name the dir.
pub fn dir_text(key: &str) -> String {
    format!("{NICK_DIR_NAME}/{DOCS_DIR_NAME}/{key}/")
}

/// `.nick/docs/<key>/instrucoes.md`, relative to the project.
pub fn migration_standard_path(key: &str) -> String {
    format!("{}{STANDARD_FILE_NAME}", dir_text(key))
}

/// `.nick/docs/<key>/qualidade.md`, relative to the project.
pub fn migration_quality_path(key: &str) -> String {
    format!("{}{QUALITY_FILE_NAME}", dir_text(key))
}

/// Writes the standard of the instructions of this nick (`instructions::STANDARD_TEMPLATE`) and
/// `quality`, the templates of the stacks of the project (`stacks::document`), to the folder of
/// the ticket of migration `key` (piloto do siga, NS-92), replacing what is there: the agent
/// always reads the standard and the library of the nick that opened it, never a stale copy.
/// Folders and files are opened without following links. The message of the failure, in PT-BR.
pub fn write_migration_standard(project: &Path, key: &str, quality: &str) -> Result<(), String> {
    let write = |rel: String, text: &str| {
        write_ticket_file(project, &rel, text).map_err(|err| {
            format!(
                "Erro: não foi possível gravar {rel}: {err}. O agente da migração precisa dele."
            )
        })
    };
    write(
        migration_standard_path(key),
        crate::instructions::STANDARD_TEMPLATE,
    )?;
    write(migration_quality_path(key), quality)
}

/// The validation of the instructions kept in the folder of a ticket of the instructions
/// (NS-94, D12): when it was created, and when its Done passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validation {
    Before,
    After,
}

/// `.nick/docs/<key>/validacao-antes.txt` or `validacao-depois.txt`, relative to the project.
pub fn validation_path(key: &str, validation: Validation) -> String {
    let name = match validation {
        Validation::Before => "validacao-antes.txt",
        Validation::After => "validacao-depois.txt",
    };
    format!("{}{name}", dir_text(key))
}

/// Writes `text` (`instructions::validation_text`) over the file of `validation` of the ticket
/// `key` (NS-94, D12), without following links: only a record, so the failure is a note for the
/// bar, never a stop.
pub fn write_validation(
    project: &Path,
    key: &str,
    validation: Validation,
    text: &str,
) -> Result<(), String> {
    let rel = validation_path(key, validation);
    write_ticket_file(project, &rel, text)
        .map_err(|err| format!("Não consegui gravar {rel}: {err}."))
}

/// Writes `text` over the file `rel` of the project, without following links.
fn write_ticket_file(project: &Path, rel: &str, text: &str) -> io::Result<()> {
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    use std::io::Write;
    let (dir, name) = open_parent_beneath(project, rel)?;
    let flags = OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_TRUNC | OFlag::O_NOFOLLOW;
    let fd = openat(
        &dir,
        name,
        flags | OFlag::O_CLOEXEC,
        Mode::from_bits_truncate(0o666),
    )?;
    std::fs::File::from(fd).write_all(text.as_bytes())
}

/// `.nick/docs/<key>/plan.md`, relative to the project.
pub fn plan_path(key: &str) -> String {
    format!("{}{PLAN_FILE_NAME}", dir_text(key))
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReviewSummary {
    Unreadable,
    Rounds(Vec<ReviewRound>),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReviewRound {
    pub origins: Option<[i64; 2]>,
    pub at: String,
    pub approved: bool,
    pub severity: [i64; 3],
}

/// How the block of the rounds starts.
const REVIEW_ROUNDS_START: &[u8] = b"<!-- nick-review";

fn parse_review(bytes: &[u8]) -> Option<Vec<ReviewRound>> {
    let end = bytes.windows(3).position(|w| w == b"-->")?;
    let mut lines = std::str::from_utf8(&bytes[..end])
        .ok()?
        .trim()
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if lines.next()? != "<!-- nick-review" {
        return None;
    }
    let mut rows = Vec::new();
    while let Some(line) = lines.next() {
        if line.strip_prefix("rodada: ")?.parse::<usize>().ok()? != rows.len() + 1 {
            return None;
        }
        let at = lines.next()?.strip_prefix("gravada_em: ")?;
        crate::usage::utc_timestamp(at)?;
        let approved = match lines.next()? {
            "resultado: aprovado" => true,
            "resultado: reprovado" => false,
            _ => return None,
        };
        let mut severity = [0; 3];
        for (n, key) in severity.iter_mut().zip(["alta", "média", "baixa"]) {
            let (name, value) = lines.next()?.split_once(": ")?;
            if !(name == key || key == "média" && name == "media")
                || !value.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            *n = value.parse().ok()?;
        }
        rows.push(ReviewRound {
            origins: None,
            at: at.into(),
            approved,
            severity,
        });
    }
    (!rows.is_empty()).then_some(rows)
}

/// The rounds of the `review.md` whose bytes are `bytes`.
fn review_rounds(bytes: &[u8]) -> ReviewSummary {
    parse_review(bytes).map_or(ReviewSummary::Unreadable, ReviewSummary::Rounds)
}

/// The start of a `review.md`, up to the close of the block of its rounds, however many they are;
/// past `MAX_PLAN_BYTES`, or in a report with no block, what was read has no close.
fn read_review_block(mut file: impl Read) -> io::Result<Vec<u8>> {
    const PART: u64 = 4096;
    let mut bytes = Vec::new();
    loop {
        let read = file.by_ref().take(PART).read_to_end(&mut bytes)?;
        // The close may be split between two parts.
        let from = (bytes.len() - read).saturating_sub(2);
        if read == 0
            || bytes.len() >= MAX_PLAN_BYTES
            || !bytes.trim_ascii_start().starts_with(REVIEW_ROUNDS_START)
            || bytes[from..].windows(3).any(|w| w == b"-->")
        {
            return Ok(bytes);
        }
    }
}

pub fn review_summary(project: &Path, key: &str) -> io::Result<Option<(ReviewSummary, i64)>> {
    read_review(project, key, ReviewMode::All)
}

pub(crate) enum ReviewMode {
    All,
    RequireMarker,
}
pub(crate) fn read_review(
    project: &Path,
    key: &str,
    mode: ReviewMode,
) -> io::Result<Option<(ReviewSummary, i64)>> {
    if !crate::tickets::jira_id_valid(key) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let path = project.join(review_path(key));
    let file = match std::fs::File::open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let mtime = file
        .metadata()?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as i64;
    let mut file = file;
    let mut bytes = read_review_block(&mut file)?;
    // Legacy reports have no round marker. Their mtime cannot tell how many
    // reviews took place. Leave those sessions eligible for turn estimates.
    if matches!(mode, ReviewMode::RequireMarker)
        && !bytes.trim_ascii_start().starts_with(REVIEW_ROUNDS_START)
    {
        return Ok(None);
    }
    let mut summary = review_rounds(&bytes);
    if let ReviewSummary::Rounds(rows) = &mut summary {
        let first = rows.len() == 1;
        if let Some(last) = rows.last_mut() {
            last.origins = if first {
                Some([0, 0])
            } else {
                file.take((MAX_PLAN_BYTES + 1 - bytes.len()) as u64)
                    .read_to_end(&mut bytes)?;
                origin_counts(&bytes)
            };
        }
    }
    Ok(Some((summary, mtime)))
}

/// Keeps an unusually large plan from monopolizing the panel during engine selection.
const MAX_PLAN_BYTES: usize = 1024 * 1024;

/// Reads the default plan for a Jira key, rejecting plans larger than `MAX_PLAN_BYTES`.
pub fn read_plan(project: &Path, key: &str) -> io::Result<Vec<u8>> {
    read_capped(project, key, PLAN_FILE_NAME, MAX_PLAN_BYTES)
}

/// The file `name` of the docs of `key`, whole, when it has at most `max` bytes (`InvalidData`
/// past it; `InvalidInput` for a key that is not a Jira ID). The reader of `read_plan`, shared
/// with `read_review_file` since the NS-104.
fn read_capped(project: &Path, key: &str, name: &str, max: usize) -> io::Result<Vec<u8>> {
    let (bytes, whole) = read_up_to(project, key, name, max)?;
    if !whole {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

/// The first `max` bytes of the file `name` of the docs of `key`, and whether they are all of it.
fn read_up_to(project: &Path, key: &str, name: &str, max: usize) -> io::Result<(Vec<u8>, bool)> {
    if !crate::tickets::jira_id_valid(key) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let path = docs_dir(project, key).join(name);
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)?;
    let whole = bytes.len() <= max;
    bytes.truncate(max);
    Ok((bytes, whole))
}

/// The folder of the logs of the suite (NS-96), in the docs of the ticket.
const CHECK_LOGS_DIR_NAME: &str = "suite";
const CHECK_LOG_SUFFIX: &str = ".log";

/// `.nick/docs/<key>/suite/`: where the logs of the suite of a ticket are, for the messages.
pub fn check_logs_text(key: &str) -> String {
    format!("{}{CHECK_LOGS_DIR_NAME}/", dir_text(key))
}

/// `.nick/docs/<key>/suite-agente/`: where a Review agent keeps the output of the suite it runs
/// itself (NS-109); the nick never writes nor reads there.
pub fn agent_check_logs_text(key: &str) -> String {
    format!("{}{CHECK_LOGS_DIR_NAME}-agente/", dir_text(key))
}

/// `.nick/docs/<key>/suite/<run>-<position>.log`, relative to the project: the output of a command
/// of the suite before the Review (NS-96).
pub fn check_log_path(key: &str, run: i64, position: usize) -> String {
    format!(
        "{}{CHECK_LOGS_DIR_NAME}/{run}-{position}{CHECK_LOG_SUFFIX}",
        dir_text(key)
    )
}

/// `check_log_path`, refusing a key that is no name of a folder.
fn checked_log_path(key: &str, run: i64, position: usize) -> io::Result<String> {
    if crate::tickets::jira_id_valid(key) {
        Ok(check_log_path(key, run, position))
    } else {
        Err(io::Error::new(
            ErrorKind::InvalidInput,
            crate::tickets::INVALID_ID_MESSAGE,
        ))
    }
}

/// Creates the log of a command of the suite, new (`O_EXCL`) and readable only by the user, with
/// its folders and without following links: the file, for the thread that drains the output
/// (`exec::run_logged`), and its path relative to the project. The message, in PT-BR.
pub fn create_check_log(
    project: &Path,
    key: &str,
    run: i64,
    position: usize,
) -> Result<(std::fs::File, String), String> {
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    let create = || -> io::Result<(std::fs::File, String)> {
        let rel = checked_log_path(key, run, position)?;
        let (dir, name) = open_parent_beneath(project, &rel)?;
        let flags = OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_CLOEXEC;
        let fd = openat(&dir, name, flags, Mode::from_bits_truncate(0o600))?;
        Ok((fd.into(), rel))
    };
    create().map_err(|err| format!("Erro: não foi possível criar o log da suíte: {err}."))
}

/// The folder `rel` of `project`, opened one component at a time and never through a link.
fn open_dir_beneath(project: &Path, rel: &str) -> io::Result<std::os::fd::OwnedFd> {
    use nix::fcntl::{AT_FDCWD, OFlag, openat};
    use nix::sys::stat::Mode;
    let flags = OFlag::O_DIRECTORY | OFlag::O_CLOEXEC | OFlag::O_RDONLY;
    let mut dir = openat(AT_FDCWD, project, flags, Mode::empty())?;
    for part in rel.split('/') {
        dir = openat(&dir, part, flags | OFlag::O_NOFOLLOW, Mode::empty())?;
    }
    Ok(dir)
}

/// The last `max` bytes of the log of a command of the suite, without following links. Only of a
/// regular file: a fifo in its place would hold the TUI.
pub fn check_log_end(
    project: &Path,
    key: &str,
    run: i64,
    position: usize,
    max: u64,
) -> io::Result<Vec<u8>> {
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    use std::io::{Seek, SeekFrom};
    let rel = checked_log_path(key, run, position)?;
    let (dir, name) = rel.rsplit_once('/').ok_or(ErrorKind::InvalidInput)?;
    let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
    let dir = open_dir_beneath(project, dir)?;
    let mut file = std::fs::File::from(openat(&dir, name, flags, Mode::empty())?);
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let size = metadata.len();
    file.seek(SeekFrom::Start(size.saturating_sub(max)))?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Removes the logs of the run `run` of the suite, and nothing else of the folder, without
/// following links: only when a Review that never opened is given up (NS-96). The message, in
/// PT-BR.
pub fn remove_check_logs(project: &Path, key: &str, run: i64) -> Result<(), String> {
    use nix::dir::Dir;
    use nix::unistd::{UnlinkatFlags, unlinkat};
    let remove = || -> io::Result<()> {
        let rel = checked_log_path(key, run, 0)?;
        let (parent, _) = rel.rsplit_once('/').ok_or(ErrorKind::InvalidInput)?;
        let dir = match open_dir_beneath(project, parent) {
            Ok(dir) => dir,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        let prefix = format!("{run}-");
        let mut names = Vec::new();
        for entry in Dir::from_fd(dir.try_clone()?)?.iter() {
            let name = entry?.file_name().to_owned();
            let of_the_run = name
                .to_str()
                .ok()
                .and_then(|name| name.strip_prefix(&prefix)?.strip_suffix(CHECK_LOG_SUFFIX))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if of_the_run {
                names.push(name);
            }
        }
        for name in names {
            unlinkat(&dir, name.as_c_str(), UnlinkatFlags::NoRemoveDir)?;
        }
        Ok(())
    };
    remove().map_err(|err| format!("Não consegui apagar os logs da suíte: {err}."))
}

/// The gravity of a problem the Review marked in its report (NS-104): the template of the Review
/// (prompt.rs) asks to mark each one with `(alta)`, `(média)` or `(baixa)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    High,
    Medium,
    Low,
}

impl Severity {
    /// The word of the marker, in PT-BR (`média` with the accent, whatever the report wrote).
    pub fn label(self) -> &'static str {
        match self {
            Severity::High => "alta",
            Severity::Medium => "média",
            Severity::Low => "baixa",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Escaped,
    Introduced,
}

fn adjacent_origin(before: &str, after: &str) -> Option<Origin> {
    let separator = |c: char| c.is_whitespace() || matches!(c, '*' | '_' | '`');
    let before = before.trim_end_matches(separator).to_lowercase();
    let after = after.trim_start_matches(separator).to_lowercase();
    let markers = [
        ("(escapou)", Origin::Escaped),
        ("(correção)", Origin::Introduced),
        ("(correcao)", Origin::Introduced),
    ];
    markers
        .iter()
        .find(|(m, _)| before.ends_with(m))
        .or_else(|| markers.iter().find(|(m, _)| after.starts_with(m)))
        .map(|(_, origin)| *origin)
}
fn origin_counts(bytes: &[u8]) -> Option<[i64; 2]> {
    if bytes.len() > MAX_PLAN_BYTES {
        return None;
    }
    std::str::from_utf8(bytes).ok()?;
    let mut counts = [0, 0];
    for defect in review_defects(bytes) {
        match defect.origin {
            Some(Origin::Escaped) => counts[0] += 1,
            Some(Origin::Introduced) => counts[1] += 1,
            None => (),
        }
    }
    Some(counts)
}

/// A problem pointed by the Review, for the checklist of the saved code (NS-104, D1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defect {
    pub origin: Option<Origin>,
    pub severity: Severity,
    pub text: String,
}

/// The markers of the gravity, lowercase, and their `Severity`: `media` without the accent too.
const SEVERITY_MARKERS: [(&str, Severity); 4] = [
    ("(alta)", Severity::High),
    ("(média)", Severity::Medium),
    ("(media)", Severity::Medium),
    ("(baixa)", Severity::Low),
];

/// The most characters of the text of a defect.
const MAX_DEFECT_CHARS: usize = 300;

/// The first gravity marker of `line`, any case: its byte range in `line` and its gravity.
fn severity_marker(line: &str) -> Option<(std::ops::Range<usize>, Severity)> {
    line.char_indices().find_map(|(at, _)| {
        SEVERITY_MARKERS.iter().find_map(|(marker, severity)| {
            let rest = &line[at..];
            let len = rest
                .char_indices()
                .nth(marker.chars().count())
                .map_or(rest.len(), |(end, _)| end);
            (rest[..len].to_lowercase() == *marker).then(|| (at..at + len, *severity))
        })
    })
}

/// `line` without its list marker (`-`, `*` or `1.`) at the start.
fn without_list_marker(line: &str) -> &str {
    let line = line.trim_start();
    if let Some(rest) = line.strip_prefix(['-', '*']) {
        return rest;
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    match line[digits..].strip_prefix('.') {
        Some(rest) if digits > 0 => rest,
        _ => line,
    }
}

/// The problems of a `review.md` (NS-104, plan 3.4): each line out of the `nick-review` block
/// of the NS-103 with a gravity marker, `(alta)`, `(média)` (or `(media)`) or `(baixa)`, in
/// any case, as the template of the Review (prompt.rs) asks. The text is the line without its
/// list marker and without that first marker of gravity (decision of the analyst, 2026-12-22:
/// the checklist writes the gravity before it), up to `MAX_DEFECT_CHARS` characters. A report
/// that is not UTF-8, or whose block is never closed, has none.
pub fn review_defects(bytes: &[u8]) -> Vec<Defect> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Vec::new();
    };
    let body = match text.trim_start().strip_prefix("<!-- nick-review") {
        Some(block) => match block.split_once("-->") {
            Some((_, body)) => body,
            None => return Vec::new(),
        },
        None => text,
    };
    body.lines()
        .filter_map(|line| {
            let line = without_list_marker(line);
            let (range, severity) = severity_marker(line)?;
            let text = [line[..range.start].trim(), line[range.end..].trim()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Some(Defect {
                origin: adjacent_origin(&line[..range.start], &line[range.end..]),
                severity,
                text: text.chars().take(MAX_DEFECT_CHARS).collect(),
            })
        })
        .collect()
}

/// `defeitos-rodada-<round>.md`: the checklist saved beside the `review.md` (NS-104).
pub fn defects_file_name(round: usize) -> String {
    format!("defeitos-rodada-{round}.md")
}

/// The content of `defects_file_name(round)` (NS-104, plan 3.4): a `- [ ]` per defect, for the
/// analyst to mark the confirmed ones (read by the NS-105), and the counts the block declared
/// (`declared`: alta, média, baixa) against the ones found.
pub fn defects_document(key: &str, round: usize, declared: [i64; 3], defects: &[Defect]) -> String {
    let [high, medium, low] = declared;
    let total: i64 = declared.iter().sum();
    let found = defects.len();
    let mut out = format!(
        "# Defeitos apontados pelo Review - {key}, rodada {round}\n\n\
         Marque [x] nos defeitos confirmados. O nick não lê esta marca neste ticket (NS-105).\n\
         O review.md desta rodada declarou alta {high}, média {medium}, baixa {low}; a lista \
         abaixo achou {found}"
    );
    if total != found as i64 {
        out.push_str(&format!(", diferente do total declarado ({total})"));
    }
    out.push_str(".\n\n");
    if defects.is_empty() {
        out.push_str("Nenhum problema marcado com gravidade foi encontrado no review.md.\n");
    }
    for defect in defects {
        out.push_str(&format!(
            "- [ ] ({}) {}\n",
            defect.severity.label(),
            defect.text
        ));
    }
    out
}

/// The whole `review.md` of `key` (NS-104: the code saved when the Review rejects carries it),
/// rejecting one larger than `MAX_PLAN_BYTES`.
pub fn read_review_file(project: &Path, key: &str) -> io::Result<Vec<u8>> {
    read_capped(project, key, REVIEW_FILE_NAME, MAX_PLAN_BYTES)
}

/// The rounds and the defects of the `review.md` of `key`, from one read (NS-108). Past
/// `MAX_PLAN_BYTES` the rounds are still read, and the defects, which may be cut, are `None`.
pub fn read_review_report(
    project: &Path,
    key: &str,
) -> io::Result<(ReviewSummary, Option<Vec<Defect>>)> {
    let (bytes, whole) = read_up_to(project, key, REVIEW_FILE_NAME, MAX_PLAN_BYTES)?;
    Ok((review_rounds(&bytes), whole.then(|| review_defects(&bytes))))
}

/// `.nick/docs/<key>/review.md`, relative to the project.
pub fn review_path(key: &str) -> String {
    format!("{}{REVIEW_FILE_NAME}", dir_text(key))
}

/// Which artifacts of a ticket exist: only a regular file counts (a folder named `plan.md`
/// does not).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Artifacts {
    pub plan: bool,
    pub review: bool,
}

/// The artifacts of the ticket `key`, read from the disk now (one `stat` each; no cache, no
/// content read, nothing written).
pub fn artifacts(project: &Path, key: &str) -> Artifacts {
    let dir = docs_dir(project, key);
    Artifacts {
        plan: dir.join(PLAN_FILE_NAME).is_file(),
        review: dir.join(REVIEW_FILE_NAME).is_file(),
    }
}

/// Whether `.nick/docs/<key>` exists now, of any kind (what `rename` would move).
pub fn has_dir(project: &Path, key: &str) -> bool {
    std::fs::symlink_metadata(docs_dir(project, key)).is_ok()
}

/// What `rename` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renamed {
    /// `.nick/docs/<old>` became `.nick/docs/<new>`.
    Moved,
    /// There was no `.nick/docs/<old>` (nor, maybe, `.nick/` or `.nick/docs/`): nothing done,
    /// nothing created.
    NoFolder,
}

/// The refusal of a destination that already exists (folder, even empty, file or link).
fn exists_message(new: &str) -> String {
    format!(
        "Já existe a pasta {} no projeto. Nada foi mudado.",
        dir_text(new)
    )
}

/// Renames `.nick/docs/<old>` to `.nick/docs/<new>` in `project`, never replacing anything:
/// without the old folder nothing is done (`NoFolder`); a destination that exists, of any
/// kind, is refused; the rename itself is `renameat2(RENAME_NOREPLACE)`, so a destination
/// that appears after the check is refused too (EEXIST). The error is the message of the
/// refusal; nothing changed.
pub fn rename(project: &Path, old: &str, new: &str) -> Result<Renamed, String> {
    rename_with(project, old, new, &mut || {})
}

/// `rename` with `between` run after the checks and before the rename (the tests make a
/// destination appear there, the window only `RENAME_NOREPLACE` covers).
fn rename_with(
    project: &Path,
    old: &str,
    new: &str,
    between: &mut dyn FnMut(),
) -> Result<Renamed, String> {
    let from = docs_dir(project, old);
    let to = docs_dir(project, new);
    let failed = |err: &dyn std::fmt::Display| {
        format!(
            "Não consegui renomear {} para {}: {err}. Nada foi mudado.",
            dir_text(old),
            dir_text(new)
        )
    };
    match std::fs::symlink_metadata(&from) {
        Ok(_) => {}
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Renamed::NoFolder);
        }
        Err(err) => return Err(failed(&err)),
    }
    match std::fs::symlink_metadata(&to) {
        Ok(_) => return Err(exists_message(new)),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(failed(&err)),
    }
    between();
    match renameat2(
        AT_FDCWD,
        &from,
        AT_FDCWD,
        &to,
        RenameFlags::RENAME_NOREPLACE,
    ) {
        Ok(()) => Ok(Renamed::Moved),
        Err(Errno::EEXIST) => Err(exists_message(new)),
        Err(err) => Err(failed(&err.desc())),
    }
}

/// The lines of `.nick/.gitignore`: everything in `.nick/` is ignored but the file itself, the
/// config (`nick.conf`) and, since the NS-92, the history of the decisions (`HISTORY.md`), which
/// the team versions.
const GITIGNORE: &str = "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n";

/// Creates the `.nick/` tree of `project` before an agent opens (NS-81, C1: the
/// `config_dir_prepare` of the old lib/config/config.sh) and before the config is created (NS-82,
/// `create_config`; the bin/nick-init ran the bash one until then, and
/// `nick/tests/config_registry.rs` compared both): `.nick/troca` and `.nick/docs` (both tried, as
/// `mkdir -p` does), then `.nick/.gitignore` only when it does not exist (`[ -e ]`, which follows a
/// link: a broken one is written through, as the `>` of bash). An existing tree, an edited
/// `.gitignore` and whatever troca/ and docs/ hold stay as they are. Any failure gives the message
/// of the bash, with `project` as it comes (the launcher passes the physical path, the `$PWD` of
/// bash).
pub fn prepare_nick_dir(project: &Path) -> Result<(), String> {
    let nick = project.join(NICK_DIR_NAME);
    // A quota failure must not prevent opening an agent.
    let _ = std::fs::create_dir_all(nick.join("uso"));
    let exchange = std::fs::create_dir_all(nick.join(EXCHANGE_DIR_NAME));
    let docs = std::fs::create_dir_all(nick.join(DOCS_DIR_NAME));
    if exchange.is_ok() && docs.is_ok() {
        let ignore = nick.join(".gitignore");
        if ignore.exists() || std::fs::write(&ignore, GITIGNORE).is_ok() {
            return Ok(());
        }
    }
    Err(format!(
        "Erro: não foi possível criar a estrutura {NICK_DIR_NAME}/ (.gitignore, \
         {EXCHANGE_DIR_NAME}/ e {DOCS_DIR_NAME}/) em {}.",
        project.display()
    ))
}

/// Creates in `project` the `items` of the standard of the instructions (NS-92, the button
/// "Criar o que falta" of the dialog "Instruções do projeto"), in order, never overwriting: each
/// file is created with `create_new` (`O_EXCL`), so one that appeared after the dialog read the
/// state stays as it is (said "já existia"), as the race of `create_config`; the line `!HISTORY.md`
/// goes to the end of `.nick/.gitignore` only when it is not there (with a `\n` before it when the
/// file does not end with one), and a missing `.gitignore` is created whole (`GITIGNORE`). The
/// message lists what was done; the first failure stops, and its message says what was already
/// done (no partial write is hidden).
pub fn adopt_instructions(
    project: &Path,
    items: &[crate::instructions::Item],
) -> Result<String, String> {
    use crate::instructions::{self as ins, Item};
    let mut done: Vec<String> = Vec::new();
    for item in items {
        let (name, content) = match item {
            Item::Agents => (ins::AGENTS_FILE.to_string(), ins::AGENTS_TEMPLATE),
            Item::Claude => (ins::CLAUDE_FILE.to_string(), ins::CLAUDE_TEMPLATE),
            Item::Quality => (ins::QUALITY_FILE.to_string(), ins::QUALITY_TEMPLATE),
            Item::History => (ins::history_path(), ins::HISTORY_TEMPLATE),
            Item::HistoryLine => match append_history_line(project) {
                Ok(note) => {
                    done.push(note);
                    continue;
                }
                Err(err) => return Err(adopt_error(&ins::gitignore_path(), &err, &done)),
            },
        };
        match create_new(project, &name, content) {
            Ok(true) => done.push(format!("{name} criado")),
            Ok(false) => done.push(format!("{name} já existia (não foi tocado)")),
            Err(err) => return Err(adopt_error(&name, &err, &done)),
        }
    }
    if done.is_empty() {
        return Ok("Instruções do projeto: nada a criar.".into());
    }
    Ok(format!("Instruções do projeto: {}.", done.join("; ")))
}

/// The failure of `adopt_instructions` on `name`, with what was done before it.
fn adopt_error(name: &str, err: &io::Error, done: &[String]) -> String {
    let before = if done.is_empty() {
        "Nada foi criado.".to_string()
    } else {
        format!("Já feito: {}.", done.join("; "))
    };
    format!("Erro: não foi possível criar {name}: {err}. {before}")
}

/// The folder of `rel` (a path inside `project`, with no `..`) opened from the root, one
/// component at a time and never through a link (`O_NOFOLLOW`; review of the NS-92, 1), creating
/// each missing folder, and the name of the file in it.
fn open_parent_beneath<'a>(
    project: &Path,
    rel: &'a str,
) -> io::Result<(std::os::fd::OwnedFd, &'a str)> {
    use nix::fcntl::{AT_FDCWD, OFlag, openat};
    use nix::sys::stat::{Mode, mkdirat};
    let flags = OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_RDONLY;
    let mut dir = openat(
        AT_FDCWD,
        project,
        OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
        Mode::empty(),
    )?;
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    for part in parts {
        match mkdirat(&dir, part, Mode::from_bits_truncate(0o777)) {
            Ok(()) | Err(nix::errno::Errno::EEXIST) => {}
            Err(err) => return Err(err.into()),
        }
        dir = openat(&dir, part, flags, Mode::empty())?;
    }
    Ok((dir, name))
}

/// Writes `content` to `rel` (inside `project`) only when nothing is there (`O_EXCL`, which never
/// follows a link either), creating its folders first without following links: `false` when
/// something already was (nothing written).
fn create_new(project: &Path, rel: &str, content: &str) -> io::Result<bool> {
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    use std::io::Write;
    let (dir, name) = open_parent_beneath(project, rel)?;
    let flags = OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_CLOEXEC;
    match openat(&dir, name, flags, Mode::from_bits_truncate(0o666)) {
        Ok(fd) => std::fs::File::from(fd)
            .write_all(content.as_bytes())
            .map(|()| true),
        Err(nix::errno::Errno::EEXIST) => Ok(false),
        Err(err) => Err(err.into()),
    }
}

/// The line `!HISTORY.md` in `.nick/.gitignore` (see `adopt_instructions`), read and appended
/// through one descriptor opened without following links: the note of what was done. The line
/// is read as the check reads it (`instructions::has_history_line`).
fn append_history_line(project: &Path) -> io::Result<String> {
    use crate::instructions::{self as ins};
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    use std::io::{Read, Write};
    let rel = ins::gitignore_path();
    let (dir, name) = open_parent_beneath(project, &rel)?;
    let flags = OFlag::O_RDWR | OFlag::O_APPEND | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    let mut file = match openat(&dir, name, flags, Mode::empty()) {
        Ok(fd) => std::fs::File::from(fd),
        Err(nix::errno::Errno::ENOENT) => {
            create_new(project, &rel, GITIGNORE)?;
            return Ok(format!("{rel} criado com a linha {}", ins::HISTORY_LINE));
        }
        Err(err) => return Err(err.into()),
    };
    let mut current = Vec::new();
    file.read_to_end(&mut current)?;
    // Only the line is written here; a conflict with git (the line there and the history still
    // ignored) is shown by the dialog, to fix by hand.
    if ins::has_history_line(&current) {
        return Ok(format!("a linha {} já estava no {rel}", ins::HISTORY_LINE));
    }
    let newline = if current.is_empty() || current.ends_with(b"\n") {
        ""
    } else {
        "\n"
    };
    file.write_all(format!("{newline}{}\n", ins::HISTORY_LINE).as_bytes())?;
    Ok(format!("linha {} acrescentada ao {rel}", ins::HISTORY_LINE))
}

/// Temporary status line file for a Claude session in this project.
pub fn quota_path(project: &Path, session: &str) -> PathBuf {
    project
        .join(NICK_DIR_NAME)
        .join("uso")
        .join(format!("{session}.json"))
}
/// Remove the final sample and any interrupted write after the agent exits.
pub fn clear_quota(project: &Path, session: &str) {
    if session.contains('/') {
        return;
    }
    let path = quota_path(project, session);
    for file in [path.with_extension("json.tmp"), path] {
        let _ = std::fs::remove_file(file);
    }
}

/// The note of a creation that found a nick.conf there (NS-82, D3): nothing was written.
pub fn exists_config_message(project: &Path) -> String {
    format!(
        "Já existe {}. Nada foi alterado.",
        crate::projects::config_file(project).display()
    )
}

/// What the bar says when the form saved nothing (NS-82): no field changed, no key missing.
pub fn unchanged_config_message(project: &Path) -> String {
    format!(
        "Nada mudou em {}.",
        crate::projects::config_file(project).display()
    )
}

/// The failure to write the nick.conf (the text of the old `config_init`).
fn write_config_error(project: &Path) -> String {
    format!(
        "Erro: não foi possível gravar {}.",
        crate::projects::config_file(project).display()
    )
}

/// Why `create_config` created nothing (NS-82): the config already there (D3: the form closes,
/// and the project is registered when it was not), or a failure (it stays in the note). Each with
/// its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateConfigError {
    /// `exists_config_message`: nothing written nor completed.
    Exists(String),
    /// The error of the tree or of the write.
    Failed(String),
}

/// A nick.conf created by `create_config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedConfig {
    /// The warning of bash about the old `.nick.conf`, when the project has one (never read nor
    /// touched).
    pub legacy: Option<String>,
}

/// Creates the config of `project` (NS-82: the old `config_init` of bash, without its questions):
/// when `.nick/nick.conf` is a file (`is_file`, which follows a link, as `[ -f ]`), nothing is
/// written nor completed (D3: `CreateConfigError::Exists`); otherwise the `.nick/` tree
/// (`prepare_nick_dir`, its error as it is), then `config::skeleton(values)` written with
/// `fs::write`, which truncates and follows a link, as the `>` of bash. The paths of the messages
/// are `project` as it comes (the physical one, the `getcwd` of bash).
pub fn create_config(
    project: &Path,
    values: &[(&str, &str)],
) -> Result<CreatedConfig, CreateConfigError> {
    let file = crate::projects::config_file(project);
    if file.is_file() {
        return Err(CreateConfigError::Exists(exists_config_message(project)));
    }
    prepare_nick_dir(project).map_err(CreateConfigError::Failed)?;
    std::fs::write(&file, crate::config::skeleton(values))
        .map_err(|_| CreateConfigError::Failed(write_config_error(project)))?;
    let legacy = project.join(crate::config::CWD_LEGACY_FILE_NAME);
    Ok(CreatedConfig {
        legacy: legacy.exists().then(|| {
            format!(
                "Aviso: o arquivo antigo {} não foi lido nem alterado — copie os valores dele \
                 para {} e apague o antigo.",
                legacy.display(),
                file.display()
            )
        }),
    })
}

/// What `update_config` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatedConfig {
    /// The file was written.
    Saved,
    /// Nothing to change: nothing written (`unchanged_config_message`).
    Unchanged,
}

/// Saves the form in the existing config of `project` (NS-82, A4): reads it again and, when its
/// bytes are no longer `expected` (the ones the form opened with; a file gone or unreadable
/// counts), writes nothing (`Err` with the refusal); otherwise `config::update` of the changes,
/// written with `fs::write` only when it changed something.
pub fn update_config(
    project: &Path,
    expected: &[u8],
    changes: &[(&str, &str)],
    add_missing: bool,
) -> Result<UpdatedConfig, String> {
    let file = crate::projects::config_file(project);
    // The one read of the config out of the launcher (NS-82): the check of the form, exempt by
    // name in the guard of tests/agent.rs (`is_config_check_of_docs`).
    let current = std::fs::read(crate::projects::config_file(project)).ok();
    if current.as_deref() != Some(expected) {
        return Err(format!(
            "O {} mudou desde que o formulário abriu. Nada foi gravado: abra de novo.",
            file.display()
        ));
    }
    let updated = crate::config::update(expected, changes, add_missing);
    if updated == expected {
        return Ok(UpdatedConfig::Unchanged);
    }
    std::fs::write(&file, updated).map_err(|_| write_config_error(project))?;
    Ok(UpdatedConfig::Saved)
}

/// The inverse of a `rename` that moved the folder: `.nick/docs/<new>` back to
/// `.nick/docs/<old>`, with `RENAME_NOREPLACE` too (a folder that took the old name meanwhile
/// is never replaced). The error is the one of the system.
pub fn undo_rename(project: &Path, old: &str, new: &str) -> Result<(), String> {
    renameat2(
        AT_FDCWD,
        &docs_dir(project, new),
        AT_FDCWD,
        &docs_dir(project, old),
        RenameFlags::RENAME_NOREPLACE,
    )
    .map_err(|err| err.desc().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::snapshot::{Entry, snapshot};
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    fn project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap().join("p");
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::write(root.join(".nick/nick.conf"), "STACK_DESCRIPTION=\"\"\n").unwrap();
        fs::write(root.join("README.md"), "# p\n").unwrap();
        (tmp, root)
    }

    /// `.nick/docs/<key>/` with a plan, a review and a nested file.
    fn with_docs(root: &Path, key: &str) {
        let dir = root.join(".nick/docs").join(key);
        fs::create_dir_all(dir.join("prints")).unwrap();
        fs::write(dir.join("plan.md"), "# plano\n").unwrap();
        fs::write(dir.join("review.md"), "# review\n").unwrap();
        fs::write(dir.join("prints/tela.txt"), "tela\n").unwrap();
    }

    #[test]
    fn reads_only_an_existing_plan_for_a_valid_key() {
        let (_tmp, root) = project();
        with_docs(&root, "NS-1");
        assert_eq!(read_plan(&root, "NS-1").unwrap(), b"# plano\n");
        assert_eq!(
            read_plan(&root, "NS-2").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        fs::create_dir_all(docs_dir(&root, "NS-2").join(PLAN_FILE_NAME)).unwrap();
        assert!(read_plan(&root, "NS-2").is_err());
        for key in [".", "../docs/NS-1"] {
            assert_eq!(
                read_plan(&root, key).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn reads_a_plan_at_one_mib_and_rejects_one_byte_more() {
        let (_tmp, root) = project();
        with_docs(&root, "NS-1");
        let file = docs_dir(&root, "NS-1").join(PLAN_FILE_NAME);
        let bytes = vec![b'x'; 1024 * 1024];
        fs::write(&file, &bytes).unwrap();
        assert_eq!(read_plan(&root, "NS-1").unwrap(), bytes);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(bytes.len() as u64 + 1)
            .unwrap();
        assert_eq!(
            read_plan(&root, "NS-1").unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }

    /// NS-108: the block of the rounds is read to its end, however many they are and wherever its
    /// close falls; without one it is unreadable.
    #[test]
    fn a_long_block_of_rounds_is_read_whole() {
        let (_tmp, root) = project();
        with_docs(&root, "NS-1");
        let file = docs_dir(&root, "NS-1").join(REVIEW_FILE_NAME);
        let rounds: String = (1..=200)
            .map(|n| {
                format!(
                    "rodada: {n}\ngravada_em: 2026-12-20T10:00:00Z\nresultado: {}\nalta: 1\n\
                     média: 0\nbaixa: 0\n",
                    if n == 200 { "aprovado" } else { "reprovado" }
                )
            })
            .collect();
        let block = format!("<!-- nick-review\n{rounds}");
        // Every place of the close around a multiple of 4 KiB, the size of a part read.
        let to_the_edge = 4096 - block.len() % 4096;
        for padding in to_the_edge - 4..=to_the_edge + 1 {
            let block = format!("{block}{}-->", "\n".repeat(padding));
            fs::write(&file, format!("{block}\n- (alta) x\n")).unwrap();
            for mode in [ReviewMode::All, ReviewMode::RequireMarker] {
                let read = read_review(&root, "NS-1", mode).unwrap().unwrap().0;
                let ReviewSummary::Rounds(read) = read else {
                    panic!("{padding}: unreadable");
                };
                assert_eq!((read.len(), read[199].approved), (200, true));
            }
        }
        fs::write(&file, format!("<!-- nick-review\n{rounds}")).unwrap();
        assert_eq!(
            review_summary(&root, "NS-1").unwrap().unwrap().0,
            ReviewSummary::Unreadable
        );
    }

    /// NS-104, F2: the whole review, past the block of `read_review`, up to the limit of the plan.
    #[test]
    fn reads_the_whole_review_up_to_one_mib() {
        let (_tmp, root) = project();
        with_docs(&root, "NS-1");
        let file = docs_dir(&root, "NS-1").join(REVIEW_FILE_NAME);
        let big = vec![b'r'; 5000];
        fs::write(&file, &big).unwrap();
        assert_eq!(read_review_file(&root, "NS-1").unwrap(), big);
        let limit = vec![b'r'; 1024 * 1024];
        fs::write(&file, &limit).unwrap();
        assert_eq!(read_review_file(&root, "NS-1").unwrap(), limit);
        fs::write(&file, [limit.as_slice(), b"x"].concat()).unwrap();
        assert_eq!(
            read_review_file(&root, "NS-1").unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            read_review_file(&root, "NS-2").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        for key in [".", "../docs/NS-1"] {
            assert_eq!(
                read_review_file(&root, key).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
    }

    fn defect(severity: Severity, text: &str) -> Defect {
        Defect {
            origin: None,
            severity,
            text: text.into(),
        }
    }

    /// NS-104, plan 3.4: the block of the NS-103 is skipped, the three gravities (média without
    /// the accent too, any case), the list markers and the first gravity marker leave the text.
    #[test]
    fn the_defects_are_the_lines_marked_with_a_gravity() {
        let review = "<!-- nick-review\nrodada: 1\ngravada_em: 2026-12-22T10:00:00Z\n\
            resultado: reprovado\nalta: 1\nmédia: 2\nbaixa: 1\n(alta) dentro do bloco\n-->\n\
            # Review\n\n- (alta) Falta validar o ID\n* Teste fraco (MÉDIA)\n  \
            12. (media) Nome confuso\nTexto solto (Baixa) no fim\nSem gravidade nenhuma\n\
            - (alta) e (baixa) na mesma linha\n";
        assert_eq!(
            review_defects(review.as_bytes()),
            [
                defect(Severity::High, "Falta validar o ID"),
                defect(Severity::Medium, "Teste fraco"),
                defect(Severity::Medium, "Nome confuso"),
                defect(Severity::Low, "Texto solto no fim"),
                defect(Severity::High, "e (baixa) na mesma linha"),
            ]
        );
    }

    #[test]
    fn a_long_defect_is_cut_at_300_characters() {
        let long = format!("- (baixa) {}", "é".repeat(400));
        let defects = review_defects(long.as_bytes());
        assert_eq!(defects.len(), 1);
        assert_eq!(defects[0].text, "é".repeat(300));
    }

    #[test]
    fn a_review_without_defects_or_not_utf8_has_none() {
        assert_eq!(review_defects(b"# Review\n\nTudo certo.\n"), []);
        assert_eq!(review_defects(b""), []);
        assert_eq!(review_defects(b"- (alta) \xff\xfe quebrado\n"), []);
        // An unclosed block is not a review with defects either: nothing after it is read.
        assert_eq!(review_defects(b"<!-- nick-review\n- (alta) x\n"), []);
    }

    #[test]
    fn the_defects_document_is_a_checklist_with_the_counts() {
        assert_eq!(defects_file_name(2), "defeitos-rodada-2.md");
        let defects = [
            defect(Severity::High, "Falta validar o ID"),
            defect(Severity::Medium, "Teste fraco"),
        ];
        assert_eq!(
            defects_document("NS-7", 2, [1, 1, 0], &defects),
            "# Defeitos apontados pelo Review - NS-7, rodada 2\n\n\
             Marque [x] nos defeitos confirmados. O nick não lê esta marca neste ticket (NS-105).\n\
             O review.md desta rodada declarou alta 1, média 1, baixa 0; a lista abaixo achou 2.\n\n\
             - [ ] (alta) Falta validar o ID\n\
             - [ ] (média) Teste fraco\n"
        );
        assert_eq!(
            defects_document("NS-7", 3, [2, 1, 1], &defects),
            "# Defeitos apontados pelo Review - NS-7, rodada 3\n\n\
             Marque [x] nos defeitos confirmados. O nick não lê esta marca neste ticket (NS-105).\n\
             O review.md desta rodada declarou alta 2, média 1, baixa 1; a lista abaixo achou 2, \
             diferente do total declarado (4).\n\n\
             - [ ] (alta) Falta validar o ID\n\
             - [ ] (média) Teste fraco\n"
        );
        assert_eq!(
            defects_document("NS-7", 1, [1, 0, 0], &[]),
            "# Defeitos apontados pelo Review - NS-7, rodada 1\n\n\
             Marque [x] nos defeitos confirmados. O nick não lê esta marca neste ticket (NS-105).\n\
             O review.md desta rodada declarou alta 1, média 0, baixa 0; a lista abaixo achou 0, \
             diferente do total declarado (1).\n\n\
             Nenhum problema marcado com gravidade foi encontrado no review.md.\n"
        );
    }

    /// `snapshot` with the entries under `.nick/docs/<old>` moved to `.nick/docs/<new>`.
    fn moved(
        mut before: BTreeMap<PathBuf, Entry>,
        old: &str,
        new: &str,
    ) -> BTreeMap<PathBuf, Entry> {
        let from = Path::new(".nick/docs").join(old);
        let to = Path::new(".nick/docs").join(new);
        let keys: Vec<PathBuf> = before
            .keys()
            .filter(|k| k.starts_with(&from))
            .cloned()
            .collect();
        for key in keys {
            let entry = before.remove(&key).unwrap();
            before.insert(to.join(key.strip_prefix(&from).unwrap()), entry);
        }
        before
    }

    /// `snapshot` without the modification time of `.nick/docs`, the parent of the renamed dir
    /// (renaming an entry changes its parent's mtime; nothing else).
    fn but_the_docs_mtime(mut snap: BTreeMap<PathBuf, Entry>) -> BTreeMap<PathBuf, Entry> {
        if let Some(entry) = snap.get_mut(Path::new(".nick/docs")) {
            entry.modified = std::time::UNIX_EPOCH;
        }
        snap
    }

    #[test]
    fn the_paths_of_the_docs_of_a_ticket() {
        assert_eq!(
            docs_dir(Path::new("/w/p"), "NS-1"),
            PathBuf::from("/w/p/.nick/docs/NS-1")
        );
        assert_eq!(plan_path("NS-1"), ".nick/docs/NS-1/plan.md");
        assert_eq!(review_path("NS-1"), ".nick/docs/NS-1/review.md");
        assert_eq!(dir_text("NS-1"), ".nick/docs/NS-1/");
        assert_eq!((NICK_DIR_NAME, DOCS_DIR_NAME), (".nick", "docs"));
    }

    #[test]
    fn the_exchange_dir_is_troca_inside_the_nick_dir() {
        assert_eq!(EXCHANGE_DIR_NAME, "troca");
    }

    #[test]
    fn artifacts_are_read_from_the_disk_at_each_call_without_writing() {
        let (_tmp, root) = project();
        let none = Artifacts {
            plan: false,
            review: false,
        };
        assert_eq!(artifacts(&root, "NS-1"), none, "no .nick/docs at all");
        let dir = root.join(".nick/docs/NS-1");
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(artifacts(&root, "NS-1"), none);
        fs::write(dir.join("plan.md"), "x").unwrap();
        assert_eq!(
            artifacts(&root, "NS-1"),
            Artifacts {
                plan: true,
                review: false
            }
        );
        fs::write(dir.join("review.md"), "x").unwrap();
        assert_eq!(
            artifacts(&root, "NS-1"),
            Artifacts {
                plan: true,
                review: true
            }
        );
        fs::remove_file(dir.join("plan.md")).unwrap();
        assert_eq!(
            artifacts(&root, "NS-1"),
            Artifacts {
                plan: false,
                review: true
            }
        );
        // A folder named plan.md is not a plan.
        fs::create_dir(dir.join("plan.md")).unwrap();
        assert!(!artifacts(&root, "NS-1").plan);
        let before = snapshot(&root);
        artifacts(&root, "NS-1");
        artifacts(&root, "NS-2");
        assert_eq!(snapshot(&root), before, "reading writes nothing");
    }

    #[test]
    fn without_the_folder_rename_does_nothing_and_creates_nothing() {
        let (_tmp, root) = project();
        let before = snapshot(&root);
        assert_eq!(rename(&root, "abcd1234", "NS-9"), Ok(Renamed::NoFolder));
        assert_eq!(snapshot(&root), before);
        assert!(!root.join(".nick/docs").exists(), "not even .nick/docs");
        fs::create_dir_all(root.join(".nick/docs/NS-1")).unwrap();
        let before = snapshot(&root);
        assert_eq!(rename(&root, "abcd1234", "NS-9"), Ok(Renamed::NoFolder));
        assert_eq!(snapshot(&root), before);
        // Without .nick/ at all (it became a file, or never existed): no folder either.
        fs::remove_dir_all(root.join(".nick")).unwrap();
        fs::write(root.join(".nick"), "").unwrap();
        assert_eq!(rename(&root, "abcd1234", "NS-9"), Ok(Renamed::NoFolder));
    }

    #[test]
    fn with_the_folder_rename_moves_it_whole() {
        let (_tmp, root) = project();
        with_docs(&root, "abcd1234");
        with_docs(&root, "NS-1");
        let before = snapshot(&root);
        assert_eq!(rename(&root, "abcd1234", "NS-9"), Ok(Renamed::Moved));
        assert!(!root.join(".nick/docs/abcd1234").exists());
        assert_eq!(
            but_the_docs_mtime(snapshot(&root)),
            but_the_docs_mtime(moved(before, "abcd1234", "NS-9")),
            "only the name changed"
        );
    }

    /// The test that catches a `std::fs::rename`: rename(2) replaces an empty directory.
    #[test]
    fn an_empty_folder_at_the_destination_is_refused_and_both_stay() {
        let (_tmp, root) = project();
        with_docs(&root, "abcd1234");
        fs::create_dir_all(root.join(".nick/docs/NS-9")).unwrap();
        let before = snapshot(&root);
        assert_eq!(
            rename(&root, "abcd1234", "NS-9"),
            Err("Já existe a pasta .nick/docs/NS-9/ no projeto. Nada foi mudado.".into())
        );
        assert_eq!(snapshot(&root), before);
    }

    /// The guarantee of `RENAME_NOREPLACE`: an empty folder that appears at the destination
    /// after the check (another nick, the operator) is not silently replaced, as `rename(2)`
    /// would do. This is the test that catches a `std::fs::rename` in place of `renameat2`.
    #[test]
    fn an_empty_folder_that_appears_after_the_check_is_refused_too() {
        let (_tmp, root) = project();
        with_docs(&root, "abcd1234");
        let target = root.join(".nick/docs/NS-9");
        let mut appear = || fs::create_dir(&target).unwrap();
        assert_eq!(
            rename_with(&root, "abcd1234", "NS-9", &mut appear),
            Err("Já existe a pasta .nick/docs/NS-9/ no projeto. Nada foi mudado.".into())
        );
        assert!(
            root.join(".nick/docs/abcd1234/plan.md").is_file(),
            "the old one stays"
        );
        assert_eq!(
            fs::read_dir(&target).unwrap().count(),
            0,
            "the new one stays empty"
        );
    }

    #[test]
    fn a_file_or_a_link_at_the_destination_is_refused_too() {
        for kind in ["file", "link", "dangling"] {
            let (_tmp, root) = project();
            with_docs(&root, "abcd1234");
            let target = root.join(".nick/docs/NS-9");
            match kind {
                "file" => fs::write(&target, "x").unwrap(),
                "link" => symlink(root.join("README.md"), &target).unwrap(),
                _ => symlink(root.join("nada"), &target).unwrap(),
            }
            let before = snapshot(&root);
            assert_eq!(
                rename(&root, "abcd1234", "NS-9"),
                Err("Já existe a pasta .nick/docs/NS-9/ no projeto. Nada foi mudado.".into()),
                "{kind}"
            );
            assert_eq!(snapshot(&root), before, "{kind}");
        }
    }

    // ---- NS-81 (C1): the .nick/ tree, as the config_dir_prepare of lib/config/config.sh ----

    const GITIGNORE: &str = "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n";

    /// A project dir with nothing in it, physical (the message shows it as it comes).
    fn empty_project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap().join("p");
        fs::create_dir_all(&root).unwrap();
        (tmp, root)
    }

    fn prepare_error(root: &Path) -> Result<(), String> {
        Err(format!(
            "Erro: não foi possível criar a estrutura .nick/ (.gitignore, troca/ e docs/) em {}.",
            root.display()
        ))
    }

    #[test]
    fn prepare_creates_the_tree_in_an_empty_project() {
        let (_tmp, root) = empty_project();
        assert_eq!(prepare_nick_dir(&root), Ok(()));
        assert!(root.join(".nick/troca").is_dir());
        assert!(root.join(".nick/docs").is_dir());
        assert_eq!(
            fs::read_to_string(root.join(".nick/.gitignore")).unwrap(),
            GITIGNORE
        );
        let mut names: Vec<_> = fs::read_dir(root.join(".nick"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [".gitignore", "docs", "troca", "uso"]);
    }

    /// An existing tree stays as it is: the .gitignore, edited or not, and what is in troca/ and
    /// docs/.
    #[test]
    fn prepare_keeps_an_existing_tree_and_an_edited_gitignore() {
        let (_tmp, root) = project();
        with_docs(&root, "NS-1");
        fs::create_dir_all(root.join(".nick/troca")).unwrap();
        fs::create_dir_all(root.join(".nick/uso")).unwrap();
        fs::write(root.join(".nick/troca/print.png"), "x").unwrap();
        fs::write(root.join(".nick/.gitignore"), "editado\n").unwrap();
        let before = snapshot(&root);
        assert_eq!(prepare_nick_dir(&root), Ok(()));
        assert_eq!(snapshot(&root), before);
    }

    /// Only a missing .gitignore is written: one that only troca/ and docs/ lack gets them.
    #[test]
    fn prepare_writes_the_gitignore_only_when_it_is_missing() {
        let (_tmp, root) = project();
        assert_eq!(prepare_nick_dir(&root), Ok(()));
        assert_eq!(
            fs::read_to_string(root.join(".nick/.gitignore")).unwrap(),
            GITIGNORE
        );
        // The config is never touched (compared as bytes, as the fixture of `project` wrote it).
        let config = root.join(".nick/nick.conf");
        assert_eq!(
            fs::read(&config).unwrap(),
            b"STACK_DESCRIPTION=\"\"\n",
            "the config is never touched"
        );
    }

    /// `[ -e ]` follows a link: a broken link is a missing .gitignore, and the write goes through
    /// it (the `>` of bash), creating its target.
    #[test]
    fn a_broken_link_as_the_gitignore_is_written_through() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        symlink("alvo", root.join(".nick/.gitignore")).unwrap();
        assert_eq!(prepare_nick_dir(&root), Ok(()));
        assert_eq!(
            fs::read_to_string(root.join(".nick/alvo")).unwrap(),
            GITIGNORE
        );
        assert!(
            fs::symlink_metadata(root.join(".nick/.gitignore"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    /// `.nick/troca` as a file: the error, and docs/ is created all the same (mkdir -p goes on
    /// with the next dir), with no .gitignore.
    #[test]
    fn troca_as_a_file_is_the_error_and_docs_is_created_anyway() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::write(root.join(".nick/troca"), "arquivo").unwrap();
        assert_eq!(prepare_nick_dir(&root), prepare_error(&root));
        assert!(root.join(".nick/docs").is_dir());
        assert!(!root.join(".nick/.gitignore").exists());
        assert_eq!(
            fs::read_to_string(root.join(".nick/troca")).unwrap(),
            "arquivo"
        );
    }

    /// `.nick/` read-only: the error (skipped as root, which writes anyway).
    #[test]
    fn a_read_only_nick_dir_is_the_error() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o555)).unwrap();
        if fs::write(root.join(".nick/probe"), "").is_ok() {
            return;
        }
        let result = prepare_nick_dir(&root);
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(result, prepare_error(&root));
        // The tree there but the .gitignore missing and .nick/ read-only: the write fails.
        fs::create_dir_all(root.join(".nick/troca")).unwrap();
        fs::create_dir_all(root.join(".nick/docs")).unwrap();
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o555)).unwrap();
        let result = prepare_nick_dir(&root);
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(result, prepare_error(&root));
    }

    /// The path in the message comes as given (the launcher passes the physical one), with its
    /// control characters as they are, as the `$PWD` of bash.
    #[test]
    fn the_message_names_the_project_as_given() {
        let (_tmp, root) = empty_project();
        fs::write(root.join(".nick"), "arquivo").unwrap();
        assert_eq!(prepare_nick_dir(&root), prepare_error(&root));
    }

    #[test]
    fn undo_rename_moves_it_back_without_replacing_anything() {
        let (_tmp, root) = project();
        with_docs(&root, "abcd1234");
        let before = snapshot(&root);
        assert_eq!(rename(&root, "abcd1234", "NS-9"), Ok(Renamed::Moved));
        assert_eq!(undo_rename(&root, "abcd1234", "NS-9"), Ok(()));
        assert_eq!(
            but_the_docs_mtime(snapshot(&root)),
            but_the_docs_mtime(before)
        );
        // An empty folder took the old name meanwhile: undo refuses, both stay.
        assert_eq!(rename(&root, "abcd1234", "NS-9"), Ok(Renamed::Moved));
        fs::create_dir(root.join(".nick/docs/abcd1234")).unwrap();
        let before = snapshot(&root);
        assert!(undo_rename(&root, "abcd1234", "NS-9").is_err());
        assert_eq!(snapshot(&root), before);
    }
}

/// The creation and the edition of the nick.conf (NS-82: the old `config_init` of bash, without
/// the questions, and the save of the form).
#[cfg(test)]
mod config_tests {
    use super::test_support::git;
    use super::*;
    use crate::projects::snapshot::snapshot;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    const SKELETON_DEFAULTS: &str = include_str!("../tests/fixtures/config/nick.conf");
    const GITIGNORE: &str = "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n";

    fn empty_project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap().join("p");
        fs::create_dir_all(&root).unwrap();
        (tmp, root)
    }

    fn conf(root: &Path) -> PathBuf {
        root.join(".nick/nick.conf")
    }

    fn write_error(root: &Path) -> String {
        format!("Erro: não foi possível gravar {}.", conf(root).display())
    }

    fn prepare_error(root: &Path) -> String {
        format!(
            "Erro: não foi possível criar a estrutura .nick/ (.gitignore, troca/ e docs/) em {}.",
            root.display()
        )
    }

    /// Whether this process writes in a read-only dir anyway (root): the case proves nothing.
    fn writes_anyway(dir: &Path) -> bool {
        fs::write(dir.join("probe"), "").is_ok_and(|()| {
            fs::remove_file(dir.join("probe")).unwrap();
            true
        })
    }

    /// The names agree (NS-82: moved from tests/test_gitignore.sh, which read them from the
    /// config.sh): the config file is `<.nick>/nick.conf`, and the exception of the .gitignore is
    /// its name.
    #[test]
    fn the_names_of_the_tree_and_of_the_config_agree() {
        assert_eq!(
            crate::config::CWD_FILE_NAME,
            format!("{NICK_DIR_NAME}/nick.conf")
        );
        let name = Path::new(crate::config::CWD_FILE_NAME).file_name().unwrap();
        assert_eq!(
            GITIGNORE.lines().nth(2),
            Some(format!("!{}", name.to_str().unwrap()).as_str())
        );
    }

    /// With the real git (NS-82: moved from tests/test_gitignore.sh): in the tree the creation
    /// makes, only .nick/.gitignore and .nick/nick.conf can be versioned (nothing of troca/ nor of
    /// docs/), and `!docs/` and `!docs/**` open the docs, never the exchange.
    #[test]
    fn with_the_real_git_only_the_gitignore_and_the_config_are_versioned() {
        let (_tmp, root) = empty_project();
        git(&root, &["init", "-q"]);
        assert_eq!(
            create_config(&root, &[]),
            Ok(CreatedConfig { legacy: None })
        );
        fs::create_dir_all(root.join(".nick/docs/SC-1")).unwrap();
        fs::write(root.join(".nick/troca/prova.png"), "png").unwrap();
        fs::write(root.join(".nick/docs/SC-1/plan.md"), "plano").unwrap();
        let status = || git(&root, &["status", "--porcelain", "--untracked-files=all"]);
        assert_eq!(status(), "?? .nick/.gitignore\n?? .nick/nick.conf\n");
        let mut gitignore = fs::read_to_string(root.join(".nick/.gitignore")).unwrap();
        gitignore.push_str("!docs/\n!docs/**\n");
        fs::write(root.join(".nick/.gitignore"), gitignore).unwrap();
        let opened = status();
        assert!(opened.contains("?? .nick/docs/SC-1/plan.md\n"), "{opened}");
        assert!(!opened.contains("troca"), "{opened}");
    }

    #[test]
    fn create_writes_the_tree_and_the_skeleton_in_an_empty_project() {
        let (_tmp, root) = empty_project();
        assert_eq!(
            create_config(&root, &[]),
            Ok(CreatedConfig { legacy: None })
        );
        assert_eq!(fs::read_to_string(conf(&root)).unwrap(), SKELETON_DEFAULTS);
        assert_eq!(
            fs::read_to_string(root.join(".nick/.gitignore")).unwrap(),
            GITIGNORE
        );
        assert!(root.join(".nick/troca").is_dir());
        assert!(root.join(".nick/docs").is_dir());
        // Exactly the tree: nothing out of .nick/, nothing else in it.
        let names = |dir: &Path| {
            let mut names: Vec<String> = fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(&root), [".nick"]);
        assert_eq!(
            names(&root.join(".nick")),
            [".gitignore", "docs", "nick.conf", "troca", "uso"]
        );
        assert!(names(&root.join(".nick/troca")).is_empty());
        assert!(names(&root.join(".nick/docs")).is_empty());
    }

    #[test]
    fn create_writes_the_values_given() {
        let (_tmp, root) = empty_project();
        let values = [("JIRA_URL", "https://j/browse/"), ("TDD_ENABLED", "false")];
        assert!(create_config(&root, &values).is_ok());
        assert_eq!(
            fs::read_to_string(conf(&root)).unwrap(),
            crate::config::skeleton(&values)
        );
    }

    /// An existing tree, an edited .gitignore and the content of troca/ and docs/ stay.
    #[test]
    fn create_keeps_an_existing_tree() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick/troca")).unwrap();
        fs::create_dir_all(root.join(".nick/docs/NS-1")).unwrap();
        fs::write(root.join(".nick/troca/a.png"), "x").unwrap();
        fs::write(root.join(".nick/docs/NS-1/plan.md"), "p").unwrap();
        fs::write(root.join(".nick/.gitignore"), "editado\n").unwrap();
        assert!(create_config(&root, &[]).is_ok());
        assert_eq!(
            fs::read_to_string(root.join(".nick/.gitignore")).unwrap(),
            "editado\n"
        );
        assert_eq!(
            fs::read_to_string(root.join(".nick/troca/a.png")).unwrap(),
            "x"
        );
        assert_eq!(
            fs::read_to_string(root.join(".nick/docs/NS-1/plan.md")).unwrap(),
            "p"
        );
        assert_eq!(fs::read_to_string(conf(&root)).unwrap(), SKELETON_DEFAULTS);
    }

    /// The old .nick.conf is neither read nor touched: the warning of bash comes back.
    #[test]
    fn create_with_the_old_file_gives_the_warning_of_bash() {
        let (_tmp, root) = empty_project();
        fs::write(root.join(".nick.conf"), "JIRA_ENABLED=\"true\"\n").unwrap();
        let warning = format!(
            "Aviso: o arquivo antigo {}/.nick.conf não foi lido nem alterado — copie os valores \
             dele para {} e apague o antigo.",
            root.display(),
            conf(&root).display()
        );
        assert_eq!(
            create_config(&root, &[]),
            Ok(CreatedConfig {
                legacy: Some(warning)
            })
        );
        assert_eq!(
            fs::read_to_string(root.join(".nick.conf")).unwrap(),
            "JIRA_ENABLED=\"true\"\n"
        );
        assert_eq!(fs::read_to_string(conf(&root)).unwrap(), SKELETON_DEFAULTS);
    }

    /// D3: an existing nick.conf (a file, or a link to one) is never overwritten, and the tree is
    /// not completed; with the old file too, nothing is said of it.
    #[test]
    fn create_never_overwrites_nor_completes() {
        for legacy in [false, true] {
            let (_tmp, root) = empty_project();
            fs::create_dir_all(root.join(".nick")).unwrap();
            fs::write(conf(&root), "JIRA_URL=\"x\"\n").unwrap();
            if legacy {
                fs::write(root.join(".nick.conf"), "").unwrap();
            }
            let before = snapshot(&root);
            assert_eq!(
                create_config(&root, &[]),
                Err(CreateConfigError::Exists(exists_config_message(&root)))
            );
            assert_eq!(snapshot(&root), before);
        }
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::write(root.join("real.conf"), "x").unwrap();
        symlink("../real.conf", conf(&root)).unwrap();
        let before = snapshot(&root);
        assert_eq!(
            create_config(&root, &[]),
            Err(CreateConfigError::Exists(exists_config_message(&root)))
        );
        assert_eq!(snapshot(&root), before);
        assert_eq!(
            exists_config_message(&root),
            format!("Já existe {}. Nada foi alterado.", conf(&root).display())
        );
    }

    #[test]
    fn create_with_troca_as_a_file_is_the_error_of_the_tree() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::write(root.join(".nick/troca"), "arquivo").unwrap();
        assert_eq!(
            create_config(&root, &[]),
            Err(CreateConfigError::Failed(prepare_error(&root)))
        );
        assert!(!conf(&root).exists());
    }

    /// nick.conf as a directory: the tree is completed (as bash), the write fails.
    #[test]
    fn create_with_the_config_as_a_directory_is_the_error_of_the_write() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(conf(&root)).unwrap();
        assert_eq!(
            create_config(&root, &[]),
            Err(CreateConfigError::Failed(write_error(&root)))
        );
        assert!(conf(&root).is_dir());
        assert!(root.join(".nick/troca").is_dir());
    }

    /// A broken link as the nick.conf is no file: the skeleton is written through it (the `>` of
    /// bash), creating its target.
    #[test]
    fn create_writes_through_a_broken_link() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        symlink("alvo.conf", conf(&root)).unwrap();
        assert!(create_config(&root, &[]).is_ok());
        assert_eq!(
            fs::read_to_string(root.join(".nick/alvo.conf")).unwrap(),
            SKELETON_DEFAULTS
        );
    }

    #[test]
    fn create_in_a_read_only_nick_dir() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o555)).unwrap();
        if writes_anyway(&root.join(".nick")) {
            return;
        }
        let first = create_config(&root, &[]);
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(first, Err(CreateConfigError::Failed(prepare_error(&root))));
        // The tree complete, .nick/ read-only: the write of the nick.conf fails.
        prepare_nick_dir(&root).unwrap();
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o555)).unwrap();
        let second = create_config(&root, &[]);
        fs::set_permissions(root.join(".nick"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(second, Err(CreateConfigError::Failed(write_error(&root))));
    }

    /// A project with a complete nick.conf and `text` in it.
    fn configured(text: &str) -> (tempfile::TempDir, PathBuf) {
        let (tmp, root) = empty_project();
        fs::create_dir_all(root.join(".nick")).unwrap();
        fs::write(conf(&root), text).unwrap();
        (tmp, root)
    }

    #[test]
    fn update_saves_only_the_changed_lines() {
        let text = format!("# meu\r\n{SKELETON_DEFAULTS}");
        let (_tmp, root) = configured(&text);
        assert_eq!(
            update_config(&root, text.as_bytes(), &[("JIRA_URL", "https://n/")], false),
            Ok(UpdatedConfig::Saved)
        );
        assert_eq!(
            fs::read(conf(&root)).unwrap(),
            crate::config::update(text.as_bytes(), &[("JIRA_URL", "https://n/")], false)
        );
    }

    #[test]
    fn update_appends_the_missing_keys() {
        let text = "JIRA_URL=\"a\"\n";
        let (_tmp, root) = configured(text);
        assert_eq!(
            update_config(&root, text.as_bytes(), &[], true),
            Ok(UpdatedConfig::Saved)
        );
        let saved = fs::read(conf(&root)).unwrap();
        assert_eq!(saved, crate::config::update(text.as_bytes(), &[], true));
        assert!(crate::config::locate(&saved).missing.is_empty());
    }

    /// Nothing changed and nothing missing: the file is not written again (its mtime stays).
    #[test]
    fn update_with_nothing_to_do_writes_nothing() {
        let (_tmp, root) = configured(SKELETON_DEFAULTS);
        fs::set_permissions(conf(&root), fs::Permissions::from_mode(0o444)).unwrap();
        let before = snapshot(&root);
        assert_eq!(
            update_config(&root, SKELETON_DEFAULTS.as_bytes(), &[], true),
            Ok(UpdatedConfig::Unchanged)
        );
        assert_eq!(snapshot(&root), before);
        assert_eq!(
            unchanged_config_message(&root),
            format!("Nada mudou em {}.", conf(&root).display())
        );
    }

    /// The file changed since the form opened (or is gone): nothing is written.
    #[test]
    fn update_refuses_a_file_changed_meanwhile() {
        let (_tmp, root) = configured("JIRA_URL=\"b\"\n");
        let before = snapshot(&root);
        let refusal = format!(
            "O {} mudou desde que o formulário abriu. Nada foi gravado: abra de novo.",
            conf(&root).display()
        );
        assert_eq!(
            update_config(&root, b"JIRA_URL=\"a\"\n", &[("JIRA_URL", "c")], true),
            Err(refusal.clone())
        );
        assert_eq!(snapshot(&root), before);
        fs::remove_file(conf(&root)).unwrap();
        assert_eq!(
            update_config(&root, b"JIRA_URL=\"a\"\n", &[("JIRA_URL", "c")], true),
            Err(refusal)
        );
        assert!(!conf(&root).exists());
    }

    #[test]
    fn update_of_a_read_only_file_is_the_error_of_the_write() {
        let (_tmp, root) = configured("JIRA_URL=\"a\"\n");
        fs::set_permissions(conf(&root), fs::Permissions::from_mode(0o444)).unwrap();
        if writes_anyway(&root.join(".nick"))
            && fs::OpenOptions::new().write(true).open(conf(&root)).is_ok()
        {
            return;
        }
        assert_eq!(
            update_config(&root, b"JIRA_URL=\"a\"\n", &[("JIRA_URL", "b")], false),
            Err(write_error(&root))
        );
        assert_eq!(fs::read(conf(&root)).unwrap(), b"JIRA_URL=\"a\"\n");
    }

    /// nick.conf as a directory: it can't be read, so it "changed".
    #[test]
    fn update_of_a_directory_writes_nothing() {
        let (_tmp, root) = empty_project();
        fs::create_dir_all(conf(&root)).unwrap();
        assert!(update_config(&root, b"", &[("JIRA_URL", "b")], true).is_err());
        assert!(conf(&root).is_dir());
    }
}

/// Helpers of the unit tests of the crate (the mold of `agents::test_support`).
#[cfg(test)]
pub(crate) mod test_support {
    use std::path::Path;

    /// git without the global and the system config of the machine (a core.excludesFile that
    /// ignores .nick/ would pass or fail the case for nothing), as the git_isolated of the bash;
    /// NS-104: with `main` as the first branch and a fixed author, for the commits of a case.
    pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "init.defaultBranch=main"])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Teste")
            .env("GIT_AUTHOR_EMAIL", "teste@example.com")
            .env("GIT_COMMITTER_NAME", "Teste")
            .env("GIT_COMMITTER_EMAIL", "teste@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

/// The adoption of the standard of the instructions (NS-92): only what is missing is created,
/// nothing is ever overwritten.
#[cfg(test)]
mod instructions_tests {
    use super::test_support::git;
    use super::*;
    use crate::instructions::{self as ins, Item};
    use crate::projects::snapshot::snapshot;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const ALL: [Item; 5] = [
        Item::Agents,
        Item::Claude,
        Item::Quality,
        Item::History,
        Item::HistoryLine,
    ];

    /// A project with its config, as the nick creates it.
    fn configured() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap().join("p");
        fs::create_dir_all(&root).unwrap();
        create_config(&root, &[]).unwrap();
        (tmp, root)
    }

    fn read(root: &Path, name: &str) -> String {
        fs::read_to_string(root.join(name)).unwrap()
    }

    /// The new `.gitignore` versions the history too; `prepare_nick_dir` writes it.
    #[test]
    fn the_gitignore_of_a_new_project_versions_the_history() {
        assert_eq!(GITIGNORE, "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n");
        assert_eq!(
            GITIGNORE.lines().last(),
            Some(ins::HISTORY_LINE),
            "the line is the one of the check"
        );
    }

    #[test]
    fn an_empty_project_gets_the_four_files_of_the_templates() {
        let (_tmp, root) = configured();
        fs::write(
            root.join(".nick/.gitignore"),
            "*\n!.gitignore\n!nick.conf\n",
        )
        .unwrap();
        let report = ins::inspect(&root);
        assert_eq!(ins::missing(&report), ALL);
        assert_eq!(
            adopt_instructions(&root, &ALL),
            Ok(
                "Instruções do projeto: AGENTS.md criado; CLAUDE.md criado; QUALITY.md criado; \
                .nick/HISTORY.md criado; linha !HISTORY.md acrescentada ao .nick/.gitignore."
                    .into()
            )
        );
        assert_eq!(read(&root, "AGENTS.md"), ins::AGENTS_TEMPLATE);
        assert_eq!(read(&root, "CLAUDE.md"), ins::CLAUDE_TEMPLATE);
        assert_eq!(read(&root, ".nick/HISTORY.md"), ins::HISTORY_TEMPLATE);
        assert_eq!(read(&root, "QUALITY.md"), ins::QUALITY_TEMPLATE);
        // The standard goes to the folder of the ticket of migration, never to the project.
        assert!(!root.join("docs").exists());
        assert_eq!(
            read(&root, ".nick/.gitignore"),
            "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n"
        );
        let report = ins::inspect(&root);
        assert_eq!(ins::check(&report), []);
        assert_eq!(ins::missing(&report), []);
    }

    /// The standard of the ticket of migration (piloto do siga, NS-92): written to the folder of
    /// the ticket from the template inside this nick, and written again (never a stale copy).
    #[test]
    fn the_standard_of_a_ticket_of_migration_is_always_the_one_of_this_nick() {
        let (_tmp, root) = configured();
        assert_eq!(
            migration_standard_path("abcd1234"),
            ".nick/docs/abcd1234/instrucoes.md"
        );
        assert_eq!(
            migration_quality_path("abcd1234"),
            ".nick/docs/abcd1234/qualidade.md"
        );
        assert_eq!(
            write_migration_standard(&root, "abcd1234", "# Modelos\n"),
            Ok(())
        );
        let path = ".nick/docs/abcd1234/instrucoes.md";
        let quality = ".nick/docs/abcd1234/qualidade.md";
        assert_eq!(read(&root, path), ins::STANDARD_TEMPLATE);
        assert_eq!(read(&root, quality), "# Modelos\n");
        for file in [path, quality] {
            fs::write(
                root.join(file),
                "velho e mais comprido que o novo".repeat(200),
            )
            .unwrap();
        }
        write_migration_standard(&root, "abcd1234", "# Outros\n").unwrap();
        assert_eq!(read(&root, path), ins::STANDARD_TEMPLATE);
        assert_eq!(read(&root, quality), "# Outros\n");
    }

    /// NS-94, D12: the validation before and after, in the folder of the ticket, written over
    /// what is there, never through a link; a failure is the message for the bar.
    #[test]
    fn the_validation_goes_to_the_folder_of_the_ticket() {
        let (_tmp, root) = configured();
        assert_eq!(
            validation_path("abcd1234", Validation::Before),
            ".nick/docs/abcd1234/validacao-antes.txt"
        );
        assert_eq!(
            validation_path("NS-1", Validation::After),
            ".nick/docs/NS-1/validacao-depois.txt"
        );
        let before = ".nick/docs/abcd1234/validacao-antes.txt";
        fs::create_dir_all(root.join(".nick/docs/abcd1234")).unwrap();
        fs::write(root.join(before), "velho e mais comprido".repeat(50)).unwrap();
        assert_eq!(
            write_validation(
                &root,
                "abcd1234",
                Validation::Before,
                "Resultado: passou.\n"
            ),
            Ok(())
        );
        assert_eq!(read(&root, before), "Resultado: passou.\n");
        let target = root.join("fora.txt");
        fs::write(&target, "intacto").unwrap();
        std::os::unix::fs::symlink(
            &target,
            root.join(".nick/docs/abcd1234/validacao-depois.txt"),
        )
        .unwrap();
        let err = write_validation(&root, "abcd1234", Validation::After, "x").unwrap_err();
        assert!(
            err.starts_with("Não consegui gravar .nick/docs/abcd1234/validacao-depois.txt: "),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "intacto");
    }

    /// The `AGENTS.md` and the `CLAUDE.md` there stay byte by byte, even when the plan asked for
    /// them (they appeared after the dialog read the state).
    #[test]
    fn existing_files_are_never_overwritten() {
        let (_tmp, root) = configured();
        fs::write(root.join("AGENTS.md"), "minhas regras\n").unwrap();
        fs::write(root.join("CLAUDE.md"), "regras do claude\n").unwrap();
        fs::write(root.join(".nick/HISTORY.md"), "meu histórico\n").unwrap();
        fs::write(root.join("QUALITY.md"), "minha qualidade\n").unwrap();
        let before = snapshot(&root);
        assert_eq!(
            adopt_instructions(&root, &ALL[..4]),
            Ok(
                "Instruções do projeto: AGENTS.md já existia (não foi tocado); CLAUDE.md já \
                existia (não foi tocado); QUALITY.md já existia (não foi tocado); \
                .nick/HISTORY.md já existia (não foi tocado)."
                    .into()
            )
        );
        assert_eq!(snapshot(&root), before);
    }

    /// The siga: only the CLAUDE.md of its own, which stays; the AGENTS.md is not offered.
    #[test]
    fn a_claude_md_of_its_own_stays_and_gets_no_agents_md() {
        let (_tmp, root) = configured();
        fs::write(root.join("CLAUDE.md"), "regra\n".repeat(100)).unwrap();
        let claude = fs::read(root.join("CLAUDE.md")).unwrap();
        let items = ins::missing(&ins::inspect(&root));
        assert_eq!(items, [Item::Quality, Item::History]);
        assert!(adopt_instructions(&root, &items).is_ok());
        assert_eq!(fs::read(root.join("CLAUDE.md")).unwrap(), claude);
        assert!(!root.join("AGENTS.md").exists());
        assert_eq!(
            ins::check(&ins::inspect(&root)),
            [ins::Failure::NoAgents, ins::Failure::ClaudeNotImport]
        );
    }

    #[test]
    fn an_edited_gitignore_gets_only_the_line_at_its_end_once() {
        let (_tmp, root) = configured();
        let edited = "*\n!.gitignore\n!nick.conf\n!docs/\n!docs/**\n";
        fs::write(root.join(".nick/.gitignore"), edited).unwrap();
        assert!(adopt_instructions(&root, &[Item::HistoryLine]).is_ok());
        assert_eq!(
            read(&root, ".nick/.gitignore"),
            format!("{edited}!HISTORY.md\n")
        );
        // Twice: the line is there already, nothing appended.
        assert_eq!(
            adopt_instructions(&root, &[Item::HistoryLine]),
            Ok("Instruções do projeto: a linha !HISTORY.md já estava no .nick/.gitignore.".into())
        );
        assert_eq!(
            read(&root, ".nick/.gitignore"),
            format!("{edited}!HISTORY.md\n")
        );
    }

    #[test]
    fn a_gitignore_without_a_final_newline_gets_one_before_the_line() {
        let (_tmp, root) = configured();
        fs::write(root.join(".nick/.gitignore"), "*\n!nick.conf").unwrap();
        assert!(adopt_instructions(&root, &[Item::HistoryLine]).is_ok());
        assert_eq!(
            read(&root, ".nick/.gitignore"),
            "*\n!nick.conf\n!HISTORY.md\n"
        );
    }

    #[test]
    fn a_missing_gitignore_is_created_whole() {
        let (_tmp, root) = configured();
        fs::remove_file(root.join(".nick/.gitignore")).unwrap();
        assert_eq!(
            adopt_instructions(&root, &[Item::HistoryLine]),
            Ok("Instruções do projeto: .nick/.gitignore criado com a linha !HISTORY.md.".into())
        );
        assert_eq!(read(&root, ".nick/.gitignore"), GITIGNORE);
    }

    #[test]
    fn nothing_to_create_says_so() {
        let (_tmp, root) = configured();
        assert_eq!(
            adopt_instructions(&root, &[]),
            Ok("Instruções do projeto: nada a criar.".into())
        );
    }

    /// Review of the NS-92, round 2, 1: a `.gitignore` that ignores nothing (empty, only
    /// comments) still gets the line, once: the second adoption appends nothing.
    #[test]
    fn a_gitignore_that_ignores_nothing_still_gets_the_line_once() {
        for text in ["", "# local\n"] {
            let (_tmp, root) = configured();
            fs::write(root.join(".nick/.gitignore"), text).unwrap();
            assert_eq!(ins::missing(&ins::inspect(&root)), ALL);
            assert_eq!(
                adopt_instructions(&root, &[Item::HistoryLine]),
                Ok(
                    "Instruções do projeto: linha !HISTORY.md acrescentada ao .nick/.gitignore."
                        .into()
                ),
                "{text:?}"
            );
            assert_eq!(
                read(&root, ".nick/.gitignore"),
                format!("{text}!HISTORY.md\n")
            );
            assert_eq!(
                adopt_instructions(&root, &[Item::HistoryLine]),
                Ok(
                    "Instruções do projeto: a linha !HISTORY.md já estava no .nick/.gitignore."
                        .into()
                )
            );
            assert_eq!(
                read(&root, ".nick/.gitignore"),
                format!("{text}!HISTORY.md\n")
            );
            assert_eq!(ins::inspect(&root).gitignore, ins::Gitignore::Versioned);
        }
    }

    /// A line that git overrides (a rule after it) is a conflict the dialog shows, to fix by
    /// hand: the adoption never appends the line again.
    #[test]
    fn an_overridden_line_is_not_appended_again() {
        let (_tmp, root) = configured();
        let text = "!HISTORY.md\n*\n";
        fs::write(root.join(".nick/.gitignore"), text).unwrap();
        git(&root, &["init", "-q"]);
        assert_eq!(
            adopt_instructions(&root, &[Item::HistoryLine]),
            Ok("Instruções do projeto: a linha !HISTORY.md já estava no .nick/.gitignore.".into())
        );
        assert_eq!(read(&root, ".nick/.gitignore"), text);
        assert!(matches!(
            ins::inspect(&root).gitignore,
            ins::Gitignore::Ignored(_)
        ));
    }

    /// Review of the NS-92, 1: no write follows a link out of the project, in the file or in a
    /// folder of its path; the target outside stays intact and the error says what was done.
    #[test]
    fn no_write_follows_a_link_out_of_the_project() {
        use std::os::unix::fs::symlink;
        let (tmp, root) = configured();
        let outside = tmp.path().join("fora");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("gitignore"), "*\n").unwrap();
        fs::remove_file(root.join(".nick/.gitignore")).unwrap();
        symlink(outside.join("gitignore"), root.join(".nick/.gitignore")).unwrap();
        let result = adopt_instructions(&root, &[Item::HistoryLine]).unwrap_err();
        assert!(
            result.starts_with("Erro: não foi possível criar .nick/.gitignore: ")
                && result.ends_with("Nada foi criado."),
            "{result}"
        );
        assert_eq!(read(&outside, "gitignore"), "*\n");

        // A folder of the path of the standard of a ticket (.nick/docs, or the folder of the
        // ticket) that is a link.
        for link in [".nick/docs", ".nick/docs/abcd1234"] {
            let (tmp, root) = configured();
            let outside = tmp.path().join("fora");
            fs::create_dir_all(&outside).unwrap();
            fs::create_dir_all(root.join(".nick/docs")).unwrap();
            if link == ".nick/docs" {
                fs::remove_dir(root.join(link)).unwrap();
            }
            symlink(&outside, root.join(link)).unwrap();
            assert!(
                write_migration_standard(&root, "abcd1234", "x").is_err(),
                "{link}"
            );
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{link}");
        }
        // The file itself a link: not followed.
        for file in ["instrucoes.md", "qualidade.md"] {
            let (tmp, root) = configured();
            let target = tmp.path().join("alvo.md");
            fs::write(&target, "fora\n").unwrap();
            fs::create_dir_all(root.join(".nick/docs/abcd1234")).unwrap();
            symlink(&target, root.join(".nick/docs/abcd1234").join(file)).unwrap();
            assert!(
                write_migration_standard(&root, "abcd1234", "x").is_err(),
                "{file}"
            );
            assert_eq!(fs::read_to_string(&target).unwrap(), "fora\n", "{file}");
        }

        // A link with nothing behind it, in the place of a file: taken as there, nothing
        // created through it.
        let (tmp, root) = configured();
        let target = tmp.path().join("nada.md");
        symlink(&target, root.join("AGENTS.md")).unwrap();
        assert_eq!(
            adopt_instructions(&root, &[Item::Agents]),
            Ok("Instruções do projeto: AGENTS.md já existia (não foi tocado).".into())
        );
        assert!(!target.exists());
    }

    /// A read-only project: the error in PT-BR, with what was already created (nothing hidden).
    #[test]
    fn a_read_only_project_is_the_error_with_what_was_done() {
        let (_tmp, root) = configured();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();
        if fs::write(root.join("probe"), "").is_ok() {
            fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let result = adopt_instructions(&root, &[Item::History, Item::Agents, Item::Claude]);
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        let error = result.unwrap_err();
        assert!(
            error.starts_with(
                "Erro: não foi possível criar AGENTS.md: Permission denied (os error 13). \
                 Já feito: .nick/HISTORY.md criado."
            ),
            "{error}"
        );
        assert!(!root.join("AGENTS.md").exists());
        assert!(
            !root.join("CLAUDE.md").exists(),
            "stops at the first failure"
        );
        // Nothing done before the failure: said too.
        fs::remove_file(root.join(".nick/HISTORY.md")).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();
        let result = adopt_instructions(&root, &[Item::Agents]);
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            result,
            Err(
                "Erro: não foi possível criar AGENTS.md: Permission denied (os error 13). \
                 Nada foi criado."
                    .into()
            )
        );
    }

    /// With the real git: after the adoption, only .gitignore, nick.conf and HISTORY.md of
    /// .nick/ can be versioned; troca/, docs/, uso/ and repeticao/ stay ignored.
    #[test]
    fn with_the_real_git_the_history_is_versioned_and_nothing_else_of_the_nick() {
        let (_tmp, root) = configured();
        git(&root, &["init", "-q"]);
        let items = ins::missing(&ins::inspect(&root));
        adopt_instructions(&root, &items).unwrap();
        for dir in ["troca", "docs/SC-1", "uso", "repeticao"] {
            fs::create_dir_all(root.join(".nick").join(dir)).unwrap();
            fs::write(root.join(".nick").join(dir).join("x.md"), "x").unwrap();
        }
        let status = git(&root, &["status", "--porcelain", "--untracked-files=all"]);
        assert_eq!(
            status,
            "?? .nick/.gitignore\n?? .nick/HISTORY.md\n?? .nick/nick.conf\n?? AGENTS.md\n\
             ?? CLAUDE.md\n?? QUALITY.md\n"
        );
    }

    /// An existing project whose `.gitignore` is the old one: the adoption appends the line, and
    /// the history becomes versionable.
    #[test]
    fn with_the_real_git_an_old_gitignore_gets_the_history_versioned() {
        let (_tmp, root) = configured();
        fs::write(
            root.join(".nick/.gitignore"),
            "*\n!.gitignore\n!nick.conf\n",
        )
        .unwrap();
        git(&root, &["init", "-q"]);
        fs::write(root.join(".nick/HISTORY.md"), "h").unwrap();
        let status = || git(&root, &["status", "--porcelain", "--untracked-files=all"]);
        assert!(!status().contains("HISTORY"), "ignored before the line");
        adopt_instructions(&root, &[Item::HistoryLine]).unwrap();
        assert!(status().contains("?? .nick/HISTORY.md\n"), "{}", status());
    }
}

/// NS-96: the logs of the suite before a Review.
#[cfg(test)]
mod check_log_tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        (tmp, root)
    }

    #[test]
    fn a_log_is_new_private_and_in_the_folder_of_the_ticket() {
        let (_tmp, root) = project();
        let (mut file, rel) = create_check_log(&root, "NS-1", 7, 2).unwrap();
        assert_eq!(rel, ".nick/docs/NS-1/suite/7-2.log");
        assert_eq!(rel, check_log_path("NS-1", 7, 2));
        file.write_all(b"um\ndois\n").unwrap();
        assert_eq!(fs::read(root.join(&rel)).unwrap(), b"um\ndois\n");
        let mode = fs::metadata(root.join(&rel)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(
            create_check_log(&root, "NS-1", 7, 2).is_err(),
            "never over another"
        );
        assert_eq!(
            check_log_end(&root, "NS-1", 7, 2, 100).unwrap(),
            b"um\ndois\n"
        );
        assert_eq!(check_log_end(&root, "NS-1", 7, 2, 5).unwrap(), b"dois\n");
        assert!(check_log_end(&root, "NS-1", 7, 3, 5).is_err());
    }

    #[test]
    fn a_log_never_follows_a_link_nor_an_invalid_key() {
        let (_tmp, root) = project();
        let outside = root.join("fora");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("7-1.log"), "de fora").unwrap();
        fs::create_dir_all(root.join(".nick/docs/NS-1")).unwrap();
        symlink(&outside, root.join(".nick/docs/NS-1/suite")).unwrap();
        assert!(create_check_log(&root, "NS-1", 7, 9).is_err());
        assert!(check_log_end(&root, "NS-1", 7, 1, 9).is_err());
        assert!(remove_check_logs(&root, "NS-1", 7).is_err());
        assert!(outside.join("7-1.log").exists());
        fs::create_dir_all(root.join(".nick/docs/NS-2/suite")).unwrap();
        symlink(
            outside.join("7-1.log"),
            root.join(".nick/docs/NS-2/suite/7-1.log"),
        )
        .unwrap();
        assert!(create_check_log(&root, "NS-2", 7, 1).is_err());
        assert!(check_log_end(&root, "NS-2", 7, 1, 9).is_err());
        for key in ["../x", "", "a/b"] {
            assert!(create_check_log(&root, key, 1, 1).is_err(), "{key}");
            assert!(remove_check_logs(&root, key, 1).is_err(), "{key}");
        }
    }

    /// A fifo in the place of a log, with nobody writing in it, never holds the TUI.
    #[test]
    fn a_log_that_is_no_regular_file_is_refused_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        fs::create_dir_all(root.join(NICK_DIR_NAME)).unwrap();
        create_check_log(&root, "NS-1", 7, 1).unwrap();
        let path = root.join(check_log_path("NS-1", 7, 1));
        fs::remove_file(&path).unwrap();
        nix::unistd::mkfifo(&path, nix::sys::stat::Mode::S_IRWXU).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(check_log_end(&root, "NS-1", 7, 1, 9).is_err());
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(true));
    }

    #[test]
    fn only_the_logs_of_the_run_are_removed() {
        let (_tmp, root) = project();
        for (run, position) in [(7, 1), (7, 12), (77, 1), (6, 1)] {
            create_check_log(&root, "NS-1", run, position).unwrap();
        }
        let dir = root.join(".nick/docs/NS-1/suite");
        for name in ["7-x.log", "7-1.txt", "7-.log", "nota.md"] {
            fs::write(dir.join(name), "").unwrap();
        }
        fs::write(root.join(".nick/docs/NS-1/plan.md"), "").unwrap();
        remove_check_logs(&root, "NS-1", 7).unwrap();
        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "6-1.log", "7-.log", "7-1.txt", "7-x.log", "77-1.log", "nota.md"
            ]
        );
        assert!(root.join(".nick/docs/NS-1/plan.md").exists());
        // Without the folder there is nothing to remove, and nothing is created.
        remove_check_logs(&root, "NS-9", 1).unwrap();
        assert!(!root.join(".nick/docs/NS-9").exists());
    }
}
