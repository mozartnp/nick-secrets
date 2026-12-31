//! Consumption records. Keep conversation data out of the channel and database.
use crate::{
    agents::{Engine, Stage},
    claude, codex, config,
    db::Project,
    launcher::{self, Host},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader},
    path::Path,
    time::{Duration, Instant},
};

/// The key of the `nick.conf` with the size a context is big above (NS-108).
pub const CONTEXT_LIMIT_KEY: &str = "CONTEXT_LIMIT";
/// The limit of a project that sets none, in tokens.
pub const DEFAULT_CONTEXT_LIMIT: i64 = 100_000;

/// The size a context is big above, in `value` (`CONTEXT_LIMIT`, whole tokens); empty is the
/// default and 0 turns the suggestion off. Another value is the default too, with `true`: the
/// caller warns.
pub fn context_limit(value: &[u8]) -> (i64, bool) {
    let value = value.trim_ascii();
    if value.is_empty() {
        return (DEFAULT_CONTEXT_LIMIT, false);
    }
    let limit = std::str::from_utf8(value)
        .ok()
        .filter(|text| text.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|text| text.parse::<i64>().ok());
    (limit.unwrap_or(DEFAULT_CONTEXT_LIMIT), limit.is_none())
}

/// The `context_limit` of the project at `project`, from its config of now.
pub fn project_context_limit(project: &Path) -> (i64, bool) {
    let bytes = fs::read(project.join(config::CWD_FILE_NAME)).unwrap_or_default();
    config::load(config::CWD_FILE_NAME.as_bytes(), &bytes)
        .values
        .iter()
        .find(|(key, _)| *key == CONTEXT_LIMIT_KEY)
        .map_or((DEFAULT_CONTEXT_LIMIT, false), |(_, value)| {
            context_limit(value)
        })
}

/// Whether all candidate records in a session could be read.
#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub enum ReadStatus {
    #[default]
    Ok,
    Partial,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnKind {
    Prompt,
    Message,
    Interrupt,
}
#[derive(Debug)]
pub struct Turn {
    pub at: String,
    pub kind: TurnKind,
}

/// Metrics and attribution extracted from one session, without conversation text.
#[derive(Debug, Default)]
pub struct Reading {
    pub turns: Vec<Turn>,
    pub(crate) named: Option<(String, Stage, String)>,
    pub(crate) next: Option<String>,
    pub calls: BTreeMap<String, Call>,
    pub quotas: Vec<QuotaSample>,
    pub status: ReadStatus,
    pub parent: Option<String>,
    pub session: Option<String>,
}

/// A single model response. Missing token counts stay unknown.
#[derive(Debug)]
pub struct Call {
    pub at: String,
    pub model: Option<String>,
    pub input_new: Option<i64>,
    pub cache_write: Option<i64>,
    pub cache_read: Option<i64>,
    pub output: Option<i64>,
    pub context: Option<i64>,
    pub subagent: bool,
}

/// An observed percentage and reset time for one quota window.
#[derive(Debug)]
pub struct QuotaSample {
    pub window_minutes: i64,
    pub used_percent: f64,
    pub resets_at: i64,
    pub sampled_at: String,
}

/// `secs` since the epoch as `YYYY-MM-DDTHH:MM:SSZ`, the format of the dates of the database
/// (the civil date of the days by the algorithm of Howard Hinnant, `civil_from_days`, with the
/// Euclidean division, so an instant before 1970 is right too). Shared by the capture of the
/// NS-104 (`snapshot`) and the controlled repetition (NS-105).
pub(crate) fn utc_text(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

pub(crate) fn number(v: &Value) -> Option<i64> {
    v.as_i64().filter(|n| *n >= 0)
}
pub(crate) fn field(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.trim().is_empty())
}
pub(crate) fn timestamp(v: &Value) -> Option<&str> {
    utc_timestamp(field(&v["timestamp"])?)
}
/// `AAAA-MM-DD HH:MM UTC` from the RFC 3339 of the database, by string slicing (no date
/// crate); anything else shows raw.
pub(crate) fn short_date(date: &str) -> String {
    let b = date.as_bytes();
    let shaped = b.len() == 20
        && date.is_ascii()
        && (b[4], b[7], b[10], b[13], b[16], b[19]) == (b'-', b'-', b'T', b':', b':', b'Z');
    if shaped || utc_timestamp(date).is_some() {
        format!("{} {} UTC", &date[..10], &date[11..16])
    } else {
        crate::paths::printable(date)
    }
}
pub(crate) fn utc_timestamp(s: &str) -> Option<&str> {
    let utc = s.strip_suffix('Z')?;
    let (base, fraction) = utc.split_once('.').unwrap_or((utc, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(fraction) || base.len() != 19 || !base.is_ascii() {
        return None;
    }
    let mut parts = base.split(['-', 'T', ':']);
    for (width, min, max) in [
        (4, 1, 9999),
        (2, 1, 12),
        (2, 1, 31),
        (2, 0, 23),
        (2, 0, 59),
        (2, 0, 59),
    ] {
        let p = parts.next()?;
        if p.len() != width || !digits(p) || !(min..=max).contains(&p.parse::<i32>().ok()?) {
            return None;
        }
    }
    (base.as_bytes()[10] == b'T').then_some(s)
}

impl Reading {
    pub(crate) fn turn(&mut self, at: &str, interrupt: bool) {
        let kind = if interrupt {
            TurnKind::Interrupt
        } else if self.turns.iter().all(|t| t.kind == TurnKind::Interrupt) {
            TurnKind::Prompt
        } else {
            TurnKind::Message
        };
        self.turns.push(Turn {
            at: at.into(),
            kind,
        });
    }
    pub(crate) fn invalid(&mut self) {
        self.status = ReadStatus::Partial
    }
    pub(crate) fn finish(mut self) -> Self {
        if self.status == ReadStatus::Partial && self.calls.is_empty() {
            self.status = ReadStatus::Unreadable
        }
        self
    }
    pub(crate) fn scan(
        &mut self,
        path: &Path,
        tags: &[&str],
        mut parse: impl FnMut(&mut Self, Value) -> Option<()>,
    ) {
        let Ok(file) = File::open(path) else {
            return self.invalid();
        };
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Err(_) => return self.invalid(),
                _ => {}
            }
            if !line.ends_with(b"\n") {
                break;
            }
            let bytes = line.trim_ascii();
            if bytes.is_empty() {
                continue;
            }
            if !bytes.starts_with(b"{") {
                self.invalid();
                continue;
            }
            if bytes.ends_with(b"}")
                && let Ok(line) = std::str::from_utf8(bytes)
                && line.contains("\"type\"")
                && !tags.iter().any(|tag| line.contains(tag))
            {
                continue;
            }
            if serde_json::from_slice(bytes)
                .ok()
                .and_then(|v| parse(self, v))
                .is_none()
            {
                self.invalid()
            }
        }
    }
}

pub const READER_VERSION: i64 = 2;

/// One session ready for the main thread to save atomically.
#[derive(Debug)]
pub struct Import {
    pub engine: crate::agents::Engine,
    pub session: String,
    pub project: String,
    pub path: String,
    /// Stable snapshot id, independent of the live agent's rowid.
    pub agent: Option<i64>,
    pub named: Option<(String, crate::agents::Stage)>,
    pub size: i64,
    pub mtime: i64,
    pub reading: Reading,
}

/// Aggregates for a single engine. Subagents do not contribute to peak context.
#[derive(Default, Debug, Clone)]
pub struct Totals {
    pub input: Option<i64>,
    pub cache: Option<i64>,
    pub output: Option<i64>,
    pub peak: Option<i64>,
    pub calls: usize,
    /// A successfully read session may have no calls.
    pub has_reading: bool,
    pub partial: bool,
    pub models: BTreeSet<String>,
}
impl Totals {
    pub(crate) fn add(&mut self, c: &Call, engine: &str, partial: bool) {
        let input = if engine == "claude" {
            c.input_new
                .zip(c.cache_write)
                .and_then(|(a, b)| a.checked_add(b))
        } else {
            c.input_new
        };
        self.has_reading = true;
        self.calls += 1;
        self.partial |= partial || input.is_none() || c.cache_read.is_none() || c.output.is_none();
        for (dest, value) in [
            (&mut self.input, input),
            (&mut self.cache, c.cache_read),
            (&mut self.output, c.output),
        ] {
            if let Some(n) = value {
                *dest = Some(dest.unwrap_or_default().saturating_add(n))
            }
        }
        if !c.subagent {
            self.peak = self.peak.max(c.context)
        }
        if let Some(m) = &c.model {
            self.models.insert(m.clone());
        }
    }
}

/// Breakdown of a selection for one engine.
#[derive(Default, Debug)]
pub struct MotorReport {
    pub quality: crate::quality::Quality,
    pub total: Totals,
    pub after: Totals,
    pub corrections: Totals,
    pub reviews: Totals,
    pub stages: BTreeMap<String, Totals>,
    pub tickets: BTreeMap<String, Totals>,
    pub agents: BTreeMap<String, Totals>,
    pub sessions: BTreeMap<String, Totals>,
    pub missing: usize,
    pub first: String,
    pub last: String,
}

/// Cached consumption for the selected node and the latest quota samples.
#[derive(Default, Debug)]
pub struct Report {
    pub variants: crate::variants::VariantReport,
    pub baseline: BTreeMap<(String, String), crate::quality::Baseline>,
    pub invalid_limits: bool,
    pub reopened: i64,
    pub motors: BTreeMap<String, MotorReport>,
    pub label: String,
    pub quotas: Vec<(String, QuotaSample)>,
}

/// A measure of the panel, or "sem dados".
pub(crate) fn metric(n: Option<i64>) -> String {
    n.map_or_else(|| "sem dados".into(), |v| v.to_string())
}

/// The totals of one engine as the panel shows them (out of `ui.rs` since the NS-94, the text
/// unchanged, for the result of a cleanup of the instructions).
pub fn compact_usage(t: &Totals) -> String {
    if t.calls == 0 {
        return if t.has_reading && !t.partial {
            "nenhuma chamada"
        } else {
            "sem dados"
        }
        .into();
    }
    format!(
        "↑{}  cache {}  ↓{}{}",
        metric(t.input),
        metric(t.cache),
        metric(t.output),
        if t.partial { " (parcial)" } else { "" }
    )
}

/// The consumption of a selection read from the database (review 2 of the NS-94): its
/// `consumption_text`, or `não lido (<error>)`, so an error is never taken as "sem dados".
pub fn consumption_of(report: rusqlite::Result<Report>) -> Option<String> {
    match report {
        Ok(report) => consumption_text(&report),
        Err(err) => Some(unread(&err)),
    }
}

/// `não lido (<error>)`: the consumption that the database could not give.
pub fn unread(err: &rusqlite::Error) -> String {
    format!(
        "não lido ({})",
        crate::projects::db_error_message(err).trim_end_matches('.')
    )
}

/// The consumption of a selection by engine with calls (NS-94, D13: of a ticket of the
/// instructions), `Claude ↑…  cache …  ↓…`; `None` while the collection has none.
pub fn consumption_text(report: &Report) -> Option<String> {
    let engines: Vec<String> = report
        .motors
        .iter()
        .filter(|(_, motor)| motor.total.calls > 0)
        .map(|(key, motor)| {
            let label = crate::agents::Engine::from_key(key).map_or("?", |e| e.label());
            format!("{label} {}", compact_usage(&motor.total))
        })
        .collect();
    (!engines.is_empty()).then(|| engines.join("; "))
}

pub(crate) fn parse_name(name: &str) -> Option<(String, Stage, String)> {
    let (rest, key) = name.rsplit_once(" · ")?;
    let (project, label) = rest.rsplit_once(" · ")?;
    let stage = Stage::ALL.into_iter().find(|s| s.label() == label)?;
    if !crate::tickets::jira_id_valid(key) {
        return None;
    }
    Some((project.into(), stage, key.into()))
}

/// Serializes background scans and coalesces requests received during a scan.
#[derive(Debug)]
pub struct Schedule {
    running: bool,
    pending: bool,
    pub wake: Option<Instant>,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            running: false,
            pending: true,
            wake: None,
        }
    }
}
impl Schedule {
    pub fn request(&mut self) {
        self.pending = true
    }
    pub fn finish(&mut self) {
        self.running = false
    }
    pub fn start(&mut self, now: Instant, live: bool) -> bool {
        if live {
            let next = self.wake.get_or_insert(now + Duration::from_secs(60));
            if now >= *next {
                self.pending = true;
                *next = now + Duration::from_secs(60)
            }
        } else {
            self.wake = None
        }
        if self.running || !self.pending {
            return false;
        }
        self.running = true;
        self.pending = false;
        true
    }
}

pub(crate) struct Snapshot {
    pub id: i64,
    pub path: String,
    pub engine: String,
    pub session: String,
    pub resume: Option<String>,
}

pub struct ReviewImport {
    pub path: String,
    pub key: String,
    pub summary: crate::docs::ReviewSummary,
    pub mtime: i64,
}

/// NS-104: what the capture of the code of a rejected round gave (not `AlreadySaved`), for the
/// status bar (`App::report_snapshot`).
#[derive(Debug)]
pub struct SnapshotReport {
    pub path: String,
    pub key: String,
    pub round: usize,
    pub outcome: crate::snapshot::Outcome,
}

pub(crate) type LegacyReviews = std::sync::Arc<std::sync::Mutex<BTreeMap<std::path::PathBuf, i64>>>;

/// Snapshot of projects, attribution and file metadata for a background scan.
pub struct Collection {
    pub(crate) legacy_reviews: LegacyReviews,
    pub(crate) reviews: BTreeMap<(String, String), Option<i64>>,
    pub(crate) reviewers: BTreeMap<i64, String>,
    /// Project, next session, previous session. The target file may not exist yet.
    pub(crate) continuations: Vec<(String, String, String)>,
    pub(crate) projects: Vec<Project>,
    pub(crate) agents: Vec<Snapshot>,
    pub(crate) known: BTreeMap<(String, String), (i64, i64, Option<i64>)>,
    /// NS-104, D7: by project and ticket, the `opened_at` of its last Development agent.
    pub(crate) corrections: BTreeMap<(String, String), String>,
}
pub(crate) fn stamp(path: &Path) -> std::io::Result<(i64, i64)> {
    let m = path.metadata()?;
    let time = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    Ok((m.len() as i64, time.as_nanos() as i64))
}
impl Collection {
    /// `run`, then the `review.md` of the tickets with a Review session (NS-103). NS-104: when
    /// the last round read is rejected, the code of the project is saved
    /// (`snapshot::capture_last`), and `snapshot` gets what it gave (but `AlreadySaved`).
    pub fn run_with_reviews(
        &self,
        host: &Host,
        mut send: impl FnMut(Import),
        mut review: impl FnMut(ReviewImport),
        mut snapshot: impl FnMut(SnapshotReport),
    ) -> bool {
        let mut reviews = self.reviews.clone();
        let mut ok = self.run(host, |item| {
            let key = item
                .agent
                .and_then(|id| self.reviewers.get(&id))
                .or(match &item.named {
                    Some((key, Stage::Review)) => Some(key),
                    _ => None,
                });
            if let Some(key) = key {
                reviews.entry((item.path.clone(), key.clone())).or_default();
            }
            send(item);
        });
        // Deliver reviews after both engines, so every candidate session is visible.
        for ((path, key), last) in reviews {
            let project = Path::new(&path);
            if !crate::tickets::jira_id_valid(&key) {
                continue;
            }
            let file = project.join(crate::docs::review_path(&key));
            let stamp = match stamp(&file) {
                Ok((_, time)) if Some(time) == last => continue,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    ok = false;
                    continue;
                }
                Ok((_, time)) => time,
            };
            let mode = if last.is_some() {
                crate::docs::ReviewMode::All
            } else {
                if self.legacy_reviews.lock().unwrap().get(&file) == Some(&stamp) {
                    continue;
                }
                crate::docs::ReviewMode::RequireMarker
            };
            match crate::docs::read_review(project, &key, mode) {
                Ok(Some((summary, mtime))) => {
                    if let crate::docs::ReviewSummary::Rounds(rows) = &summary {
                        let last = self.corrections.get(&(path.clone(), key.clone()));
                        if let Some((round, outcome)) = crate::snapshot::capture_last(
                            project,
                            &key,
                            rows,
                            last.map(String::as_str),
                        ) && outcome != crate::snapshot::Outcome::AlreadySaved
                        {
                            snapshot(SnapshotReport {
                                path: path.clone(),
                                key: key.clone(),
                                round,
                                outcome,
                            });
                        }
                    }
                    review(ReviewImport {
                        path,
                        key,
                        summary,
                        mtime,
                    })
                }
                Ok(None) => {
                    self.legacy_reviews.lock().unwrap().insert(file, stamp);
                }
                Err(_) => ok = false,
            }
        }
        ok
    }
    pub fn initial(&self) -> bool {
        !self.projects.is_empty() && self.known.is_empty()
    }
    /// Send changed sessions to the writer. Continue after a source failure and report it once.
    pub fn run(&self, host: &Host, mut send: impl FnMut(Import)) -> bool {
        let mut ok = true;
        for p in &self.projects {
            let path = p.path.to_string_lossy();
            for engine in Engine::ALL {
                let agents: Vec<_> = self
                    .agents
                    .iter()
                    .filter(|a| a.path == path && a.engine == engine.key())
                    .collect();
                let mut owners = BTreeMap::new();
                for a in &agents {
                    owners.insert(a.session.clone(), a.id);
                    if let Some(s) = &a.resume {
                        owners.insert(s.clone(), a.id);
                    }
                }
                let mut sources = Vec::new();
                let mut turn_ids = BTreeMap::new();
                let mut files_by_id = BTreeMap::new();
                match engine {
                    Engine::Claude => {
                        let Ok(root) = launcher::claude_config_dir(host) else {
                            ok = false;
                            continue;
                        };
                        // An agent linked after import also owns the unchanged continuation.
                        for a in &agents {
                            let key = (a.engine.clone(), a.session.clone());
                            if self
                                .known
                                .get(&key)
                                .is_some_and(|prior| prior.2 != Some(a.id))
                            {
                                let latest = claude::conversation_latest(
                                    &root,
                                    p.path.as_os_str(),
                                    a.session.as_ref(),
                                );
                                if let Ok(id) = latest.into_string() {
                                    owners.insert(id, a.id);
                                }
                            }
                        }
                        let sample =
                            claude::conversation_file(&root, p.path.as_os_str(), "".as_ref());
                        let dir = sample.parent().unwrap();
                        let files = match fs::read_dir(dir) {
                            Ok(f) => f,
                            Err(e) => {
                                ok &= e.kind() == std::io::ErrorKind::NotFound;
                                continue;
                            }
                        };
                        for f in files {
                            let Ok(f) = f else {
                                ok = false;
                                continue;
                            };
                            let file = f.path();
                            if file.extension().is_none_or(|e| e != "jsonl") {
                                continue;
                            }
                            let Some(id) = file.file_stem().and_then(|s| s.to_str()) else {
                                continue;
                            };
                            sources.push((id.to_owned(), file, None));
                        }
                    }
                    Engine::Codex => {
                        let Ok(index) = launcher::codex_index(host) else {
                            ok = false;
                            continue;
                        };
                        let Ok(files) = codex::index::sources(&index, &p.path) else {
                            ok = false;
                            continue;
                        };
                        for f in files {
                            if let Some(a) = agents
                                .iter()
                                .find(|a| f.title.starts_with(&codex::marker(&a.session)))
                            {
                                owners.insert(f.id.clone(), a.id);
                            }
                            files_by_id.insert(f.id.clone(), f.path.clone());
                            sources.push((f.id, f.path, parse_name(&f.title)));
                        }
                    }
                }
                sources.sort_by(|a, b| a.0.cmp(&b.0));
                let mut links = BTreeMap::new();
                if engine == Engine::Claude {
                    for (project, next, previous) in &self.continuations {
                        if project == &path {
                            links.insert(next.clone(), previous.clone());
                        }
                    }
                }
                let mut changed = Vec::new();
                for (session, file, name) in sources {
                    let key = (engine.key().to_string(), session.clone());
                    let prior = self.known.get(&key);
                    if let Some((_, _, Some(id))) = prior {
                        owners.entry(session.clone()).or_insert(*id);
                    }
                    let fingerprint = match engine {
                        Engine::Claude => claude::usage::stamp(&file),
                        Engine::Codex => stamp(&file),
                    };
                    let (size, mtime) = match fingerprint {
                        Ok(pair) => pair,
                        Err(e) => {
                            ok &= e.kind() == std::io::ErrorKind::NotFound;
                            continue;
                        }
                    };
                    if prior == Some(&(size, mtime, linked_owner(&session, &owners, &links))) {
                        continue;
                    }
                    let reading = match engine {
                        Engine::Claude => {
                            if claude::conversation_cwd(&file).as_deref()
                                != Some(p.path.as_os_str())
                            {
                                continue;
                            }
                            claude::usage::read(&file)
                        }
                        Engine::Codex => {
                            codex::usage::read_session(&file, &files_by_id, &mut turn_ids)
                        }
                    };
                    if reading.status == ReadStatus::Unreadable {
                        ok = false;
                    }
                    if let Some(next) = &reading.next {
                        links.insert(next.clone(), session.clone());
                    }
                    if let Some(parent) = &reading.parent {
                        links.insert(session.clone(), parent.clone());
                    }
                    let named = name
                        .or_else(|| reading.named.clone())
                        .filter(|(project, _, _)| project == &p.name)
                        .map(|(_, stage, key)| (key, stage));
                    changed.push(Import {
                        engine,
                        session,
                        project: p.name.clone(),
                        path: path.to_string(),
                        agent: None,
                        named,
                        size,
                        mtime,
                        reading,
                    });
                }
                for mut item in changed {
                    item.agent = linked_owner(&item.session, &owners, &links);
                    if links.contains_key(&item.session) {
                        for t in &mut item.reading.turns {
                            if t.kind == TurnKind::Prompt {
                                t.kind = TurnKind::Message;
                            }
                        }
                    }
                    send(item)
                }
            }
        }
        ok
    }
}

/// Stop after at most one visit per edge, even for a malformed cycle.
fn linked_owner(
    session: &str,
    owners: &BTreeMap<String, i64>,
    links: &BTreeMap<String, String>,
) -> Option<i64> {
    let mut id = session;
    for _ in 0..=links.len() {
        if let Some(owner) = owners.get(id) {
            return Some(*owner);
        }
        id = links.get(id)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NS-108: only a whole number is a limit, and 0 turns it off; anything else is the default,
    /// told apart from the empty one. The note of the key says the default.
    #[test]
    fn the_limit_of_the_context() {
        for (value, expected) in [
            ("", (100_000, false)),
            ("  ", (100_000, false)),
            ("1", (1, false)),
            (" 250000 ", (250_000, false)),
            ("0", (0, false)),
            ("-5", (100_000, true)),
            ("+5", (100_000, true)),
            ("100.000", (100_000, true)),
            ("muito", (100_000, true)),
            ("99999999999999999999", (100_000, true)),
        ] {
            assert_eq!(context_limit(value.as_bytes()), expected, "{value:?}");
        }
        let key = crate::config::NICK_KEYS
            .iter()
            .find(|key| key.name == CONTEXT_LIMIT_KEY)
            .expect("the key");
        let start = format!("vazio usa o padrão {DEFAULT_CONTEXT_LIMIT}:");
        assert!(key.note.starts_with(&start), "{}", key.note);
    }

    /// NS-94, D13: the consumption of a ticket, by engine, as the panel says it; `None` while
    /// the collection has no call of it.
    #[test]
    fn the_consumption_of_a_report_by_engine() {
        let mut report = Report::default();
        assert_eq!(consumption_text(&report), None);
        report.motors.insert("codex".into(), MotorReport::default());
        assert_eq!(consumption_text(&report), None);
        report.motors.insert(
            "claude".into(),
            MotorReport {
                total: Totals {
                    input: Some(10),
                    cache: Some(20),
                    output: Some(3),
                    calls: 2,
                    ..Totals::default()
                },
                ..MotorReport::default()
            },
        );
        assert_eq!(
            consumption_text(&report).as_deref(),
            Some("Claude ↑10  cache 20  ↓3")
        );
        assert_eq!(compact_usage(&Totals::default()), "sem dados");
    }
}
