//! Finding and running bin/nick-agent (NS-33), the only way the shell opens an agent: the
//! launcher loads the project config and launches claude through lib/ (the jail and the rules
//! of the nick), and the shell never builds that command itself. The path is under the root of
//! the files of the nick (resources.rs, NS-52: found by where the binary is, as bin/nick-init)
//! and, unlike the init, no variable swaps it: one would let something else run in place of the
//! path that guarantees the jail and the rules. Before the PTY, the shell runs `bash <launcher>
//! --check` (outside the PTY, so an error of the config or of the jail reaches the TUI) and learns
//! from its four lines whether the agent runs in the jail, which stage types the project offers
//! (Jira, Sentry) and the base of the Jira links (NS-53). `bash <launcher> --jira-url` (NS-53)
//! gives only that base, without the jail, for the panels of the list. Then `bash <launcher>
//! --render <type> <answers>` (NS-35) builds the prompt into its log (by bash until the NS-78;
//! since then by prompt.rs, which the launcher calls through the bridge, `nick __bridge prompt
//! render`), and the shell only reads that log for the preview: no Rust of the TUI builds a prompt
//! or reads a template (only src/prompt.rs does, called by the launcher), and the config of the
//! project is read by the launcher — through this same binary since the NS-77 (`nick __bridge
//! config ...`, bridge.rs and config.rs), whose path every process of the launcher gets as NICK_BIN
//! (`launcher_command` and `launcher_pty_command`, the only two builders). The launch goes through
//! the `AgentLauncher` trait, so the TUI state (app.rs) is tested with a fake one that only records
//! the calls.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use portable_pty::CommandBuilder;

use crate::agent_session::{AgentEvent, AgentSession};
use crate::agents::Stage;
use crate::paths::normalize;
use crate::stages::StageType;

/// When `--check` exits with 0 but its stdout is not exactly the four lines `jail=`, `jira=`,
/// `sentry=` and `jira_url=` (NS-53): nothing is ever presumed, and a launcher of another version
/// (the three lines of before) is refused.
pub const UNEXPECTED_CHECK_MESSAGE: &str =
    "O bin/nick-agent respondeu algo inesperado na verificação.";

/// When `--render` exits with 0 but its stdout does not start with `log=<absolute path>`.
pub const UNEXPECTED_RENDER_MESSAGE: &str =
    "O bin/nick-agent respondeu algo inesperado na montagem do prompt.";

/// When `--has-conversation` exits with 0 but its stdout is not exactly the line
/// `conversation=true` or `conversation=false` (NS-39).
pub const UNEXPECTED_CONVERSATION_MESSAGE: &str =
    "O bin/nick-agent respondeu algo inesperado na verificação da conversa.";

/// When `--link-check` exits with 0 but its stdout is not exactly one of its four answers
/// (NS-62): a link is never presumed.
pub const UNEXPECTED_LINK_MESSAGE: &str =
    "O bin/nick-agent respondeu algo inesperado na verificação do vínculo.";

/// How the PTY of an agent starts (NS-39): a new agent, with the prompt `--render` built, or the
/// resume of a stopped one in its own conversation, with no prompt. The launcher decides the
/// rest of the argv of claude (the auto mode by the type or the stage, the notices).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch<'a> {
    /// `--type <kind> --prompt-file <prompt_file>` (NS-35).
    New {
        kind: StageType,
        prompt_file: &'a Path,
    },
    /// `--stage <stage> [--opened-id <opened_key>] --ticket-id <key>` (or `--epic-id <key>`, an
    /// agent of an epic: NS-40): the stage of the agent (its type is not stored), the key it was
    /// opened with, when known (`agents::opened_key`), and the key of its ticket or epic now; when
    /// they differ, the launcher tells the agent the new folder. `jail_off` (NS-57) adds
    /// `--no-jail` at the end: the jail of the project off for this opening only (the operator
    /// released the agent, with `l`).
    Resume {
        stage: Stage,
        opened_key: Option<&'a str>,
        holder_key: HolderKey<'a>,
        jail_off: bool,
    },
}

/// The key now of the ticket or of the epic of a resumed agent (NS-40).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolderKey<'a> {
    Ticket(&'a str),
    Epic(&'a str),
}

impl Launch<'_> {
    /// The arguments of the launcher for the agent `session_id` named `name`.
    pub fn args(&self, session_id: &str, name: &str) -> Vec<std::ffi::OsString> {
        let mut args: Vec<std::ffi::OsString> = Vec::new();
        let mut push = |values: &[&OsStr]| args.extend(values.iter().map(|v| v.to_os_string()));
        match *self {
            Launch::New { kind, prompt_file } => {
                push(&["--session-id".as_ref(), session_id.as_ref()]);
                push(&["--name".as_ref(), name.as_ref()]);
                push(&["--type".as_ref(), kind.key().as_ref()]);
                push(&["--prompt-file".as_ref(), prompt_file.as_os_str()]);
            }
            Launch::Resume {
                stage,
                opened_key,
                holder_key,
                jail_off,
            } => {
                push(&["--resume".as_ref(), session_id.as_ref()]);
                push(&["--name".as_ref(), name.as_ref()]);
                push(&["--stage".as_ref(), stage.key().as_ref()]);
                if let Some(key) = opened_key {
                    push(&["--opened-id".as_ref(), key.as_ref()]);
                }
                match holder_key {
                    HolderKey::Ticket(key) => push(&["--ticket-id".as_ref(), key.as_ref()]),
                    HolderKey::Epic(key) => push(&["--epic-id".as_ref(), key.as_ref()]),
                }
                if jail_off {
                    push(&["--no-jail".as_ref()]);
                }
            }
        }
        args
    }
}

/// The path of this nick binary (NS-77), given to every process of bin/nick-agent as NICK_BIN:
/// the launcher reads the config through it (`nick __bridge config ...`, bridge.rs), so the
/// bridge is always the one of the same binary — no lookup in the PATH, no fixed path, no
/// fallback. Set once by main.rs, the only reader of `current_exe`.
static NICK_BIN: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the path of this binary for the launcher (main.rs, once, before the TUI). A second call
/// changes nothing.
pub fn set_nick_bin(path: PathBuf) {
    let _ = NICK_BIN.set(path);
}

/// The path set by `set_nick_bin`. In the unit tests (where `current_exe` is the test binary) it
/// is the nick of the same target dir (`test_support`).
fn nick_bin() -> Option<&'static Path> {
    #[cfg(test)]
    let path = Some(NICK_BIN.get_or_init(test_support::target_nick));
    #[cfg(not(test))]
    let path = NICK_BIN.get();
    path.map(PathBuf::as_path)
}

/// The only command of the launcher out of the PTY: `bash <launcher>` with NICK_BIN set
/// explicitly over any value inherited from the environment of the nick (removed when the path
/// is unknown, so an inherited one never reaches the launcher). Every run of launch.rs starts
/// from it (a structural test guards that).
pub(crate) fn launcher_command(launcher: &Path) -> Command {
    let mut command = Command::new("bash");
    command.arg(launcher);
    match nick_bin() {
        Some(path) => command.env("NICK_BIN", path),
        None => command.env_remove("NICK_BIN"),
    };
    command
}

/// The only command of the launcher in the PTY (agent_session.rs), the same as
/// `launcher_command`.
pub(crate) fn launcher_pty_command(launcher: &Path) -> CommandBuilder {
    let mut command = CommandBuilder::new("bash");
    command.arg(launcher);
    match nick_bin() {
        Some(path) => command.env("NICK_BIN", path),
        None => command.env_remove("NICK_BIN"),
    }
    command
}

/// The launcher: bin/nick-agent under `root` (resources.rs, NS-52: the prefix of an installation
/// or the checkout), normalized (without `..`).
pub fn launcher_path(root: &Path) -> PathBuf {
    normalize(&root.join("bin/nick-agent"))
}

/// What a successful `--check` said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Precheck {
    /// Whether the agent runs inside the jail (`jail=true`).
    pub jail: bool,
    /// Whether the project uses Jira (`jira=true`): the types with Jira are offered.
    pub jira: bool,
    /// Whether the project uses Sentry (`sentry=true`): the type with Sentry is offered.
    pub sentry: bool,
    /// The JIRA_URL of the config (`jira_url=<value>`, NS-53), the base of the Jira links;
    /// `None` when empty.
    pub jira_url: Option<String>,
    /// What the check wrote on stderr (the warnings of the config), when anything.
    pub warning: Option<String>,
}

/// The error of a run of the launcher outside the PTY that did not exit with 0 (`code` is None
/// when killed by a signal): its stderr (the message of the lib, or its usage error), or, when it
/// said nothing, a message with the code and `what` it was doing ("verificação", "montagem do
/// prompt").
fn launcher_failure(code: Option<i32>, stderr: String, what: &str) -> String {
    if !stderr.trim().is_empty() {
        return stderr;
    }
    match code {
        Some(code) => format!("O bin/nick-agent falhou na {what} (código {code})."),
        None => format!("O bin/nick-agent foi interrompido na {what}."),
    }
}

/// The value of the line `<name>=true` or `<name>=false`, exactly.
fn flag_line(line: &[u8], name: &str) -> Option<bool> {
    let value = line.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
    match value {
        b"true" => Some(true),
        b"false" => Some(false),
        _ => None,
    }
}

/// The value of the line `jira_url=<value>` (NS-53): the rest of the line, literally, when it is
/// UTF-8 (`Some("")` when empty).
fn jira_url_line(line: &[u8]) -> Option<String> {
    let value = line.strip_prefix(b"jira_url=")?;
    String::from_utf8(value.to_vec()).ok()
}

/// Reads the result of `--check`: the exit code (None when killed by a signal), its stdout and
/// its stderr. Exit 0 with exactly the four lines `jail=`, `jira=`, `sentry=` and `jira_url=`, in
/// this order, the first three `true` or `false` and the last one with the rest of the line as
/// the value, maybe empty (with or without the final line break), is a success, with the stderr as
/// a warning; anything else on stdout is an error, so nothing is ever presumed (NS-53: the three
/// lines of before included). A failure is the stderr of the launcher (the message of the lib),
/// or a message with the code when it said nothing.
pub fn parse_check(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> Result<Precheck, String> {
    let stderr = String::from_utf8_lossy(stderr).trim_end().to_string();
    if code != Some(0) {
        return Err(launcher_failure(code, stderr, "verificação"));
    }
    let stdout = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    let lines: Vec<&[u8]> = stdout.split(|b| *b == b'\n').collect();
    let fields = match lines.as_slice() {
        [jail, jira, sentry, jira_url] => (
            flag_line(jail, "jail"),
            flag_line(jira, "jira"),
            flag_line(sentry, "sentry"),
            jira_url_line(jira_url),
        ),
        _ => (None, None, None, None),
    };
    let (Some(jail), Some(jira), Some(sentry), Some(jira_url)) = fields else {
        return Err(UNEXPECTED_CHECK_MESSAGE.to_string());
    };
    let warning = (!stderr.trim().is_empty()).then_some(stderr);
    Ok(Precheck {
        jail,
        jira,
        sentry,
        jira_url: (!jira_url.is_empty()).then_some(jira_url),
        warning,
    })
}

/// Reads the result of `--jira-url` (NS-53): exit 0 with exactly the line `jira_url=<value>`
/// (with or without the final line break) is the value, `None` when empty. Anything else (another
/// code, another stdout, a value that is not UTF-8) is `None` too, without a message: the panel
/// only stops showing the links, and the real error shows up in the `g` (`--check`).
pub fn parse_jira_url(code: Option<i32>, stdout: &[u8]) -> Option<String> {
    if code != Some(0) {
        return None;
    }
    let line = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    if line.contains(&b'\n') {
        return None;
    }
    jira_url_line(line).filter(|url| !url.is_empty())
}

/// Runs `bash <launcher> --jira-url` with the cwd at `project`, the stdin closed and the output
/// captured (outside the PTY), and reads it with `parse_jira_url` (NS-53). Its stderr (the
/// warnings of the config) is ignored: they show up in the preview of the `g`. Without the jail
/// check, so a broken jail never hides the links; synchronous, like `run_check`.
pub fn run_jira_url(launcher: &Path, project: &Path) -> Option<String> {
    let output = launcher_command(launcher)
        .arg("--jira-url")
        .current_dir(project)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    parse_jira_url(output.status.code(), &output.stdout)
}

/// Reads the output of `--jail-requirements` (NS-75): the lines of stdout, with code 0 and a
/// stdout in UTF-8 with some text; None otherwise (deps.rs then keeps the warning of the PATH).
pub fn parse_jail_requirements(code: Option<i32>, stdout: &[u8]) -> Option<Vec<String>> {
    if code != Some(0) {
        return None;
    }
    let text = std::str::from_utf8(stdout).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    Some(text.lines().map(str::to_string).collect())
}

/// How long the nick waits for `--jail-requirements` when it opens (NS-75, review): it runs
/// `ai-jail --version`, and an ai-jail that hangs must not hold the nick on an empty screen.
pub const JAIL_REQUIREMENTS_TIMEOUT: Duration = Duration::from_secs(3);

/// Runs `bash <launcher> --jail-requirements` with the stdin closed and the output captured, and
/// reads it with `parse_jail_requirements` (NS-75). The launcher reads no config there and writes
/// nothing, so the cwd does not matter. Synchronous: once, when the nick opens (main.rs), for at
/// most `JAIL_REQUIREMENTS_TIMEOUT`.
pub fn run_jail_requirements(launcher: &Path) -> Option<Vec<String>> {
    run_jail_requirements_with_env(launcher, &[], JAIL_REQUIREMENTS_TIMEOUT)
}

/// `run_jail_requirements` with `env` added to the environment of the launcher (the tests put
/// the fakes of bin/tests/fixtures/bin in front of the PATH) and a time limit. The launcher runs
/// in a process group of its own: past `timeout` the whole group (bash and the ai-jail it runs)
/// gets SIGKILL and the answer is None, which keeps the warning of the PATH (deps.rs). Its output
/// is a few lines, far below the size of a pipe, so it is read only after the exit.
pub(crate) fn run_jail_requirements_with_env(
    launcher: &Path,
    env: &[(&str, &str)],
    timeout: Duration,
) -> Option<Vec<String>> {
    use std::os::unix::process::CommandExt;
    let mut command = launcher_command(launcher);
    command
        .arg("--jail-requirements")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let group = nix::unistd::Pid::from_raw(child.id() as i32);
                let _ = nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL);
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    parse_jail_requirements(output.status.code(), &output.stdout)
}

/// Runs `bash <launcher> --check` with the cwd at `project`, the stdin closed and the output
/// captured (outside the PTY), and reads it with `parse_check`. Synchronous: the jail check
/// runs `ai-jail ... -- true`, and the TUI waits for it.
pub fn run_check(launcher: &Path, project: &Path) -> Result<Precheck, String> {
    let output = launcher_command(launcher)
        .arg("--check")
        .current_dir(project)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("Não consegui rodar o bin/nick-agent: {err}."))?;
    parse_check(output.status.code(), &output.stdout, &output.stderr)
}

/// Whether `value` is a session id as claude writes it: a lowercase UUID (8-4-4-4-12 hex digits).
/// Also the check of the session id the operator pastes to link (NS-62), before any launcher.
pub(crate) fn is_session_id(value: &[u8]) -> bool {
    value.len() == 36
        && value.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
        })
}

/// Reads the result of `--has-conversation` (NS-39), like `parse_check`. Exit 0 with exactly the
/// line `conversation=false` is `None` (the conversation is lost); exit 0 with exactly the lines
/// `conversation=true` and `session=<lowercase UUID>` (NS-50: the last session of the chain of
/// `continued-in`, the session given when there is none) is that session. With or without the
/// final line break, whatever the stderr. Anything else on stdout is an error, so neither a
/// conversation nor a session is ever presumed; a failure is the stderr of the launcher, or a
/// message with the code.
pub fn parse_has_conversation(
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<Option<String>, String> {
    let stderr = String::from_utf8_lossy(stderr).trim_end().to_string();
    if code != Some(0) {
        return Err(launcher_failure(code, stderr, "verificação da conversa"));
    }
    let unexpected = || UNEXPECTED_CONVERSATION_MESSAGE.to_string();
    let stdout = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    let lines: Vec<&[u8]> = stdout.split(|b| *b == b'\n').collect();
    match lines.as_slice() {
        [line] if flag_line(line, "conversation") == Some(false) => Ok(None),
        [line, session] if flag_line(line, "conversation") == Some(true) => {
            let session = session
                .strip_prefix(b"session=")
                .filter(|session| is_session_id(session))
                .ok_or_else(unexpected)?;
            Ok(Some(String::from_utf8_lossy(session).into_owned()))
        }
        _ => Err(unexpected()),
    }
}

/// Runs `bash <launcher> --has-conversation <session_id>` with the cwd at `project`, the stdin
/// closed and the output captured (outside the PTY), and reads it with `parse_has_conversation`:
/// whether claude still keeps the conversation of the agent, before a resume (NS-39), and the
/// session it went on in (NS-50).
pub fn run_has_conversation(
    launcher: &Path,
    project: &Path,
    session_id: &str,
) -> Result<Option<String>, String> {
    run_has_conversation_with_env(launcher, project, session_id, &[])
}

/// `run_has_conversation` with `env` added to the environment of the launcher (the tests point
/// CLAUDE_CONFIG_DIR at a temporary dir).
pub(crate) fn run_has_conversation_with_env(
    launcher: &Path,
    project: &Path,
    session_id: &str,
    env: &[(&str, &str)],
) -> Result<Option<String>, String> {
    let mut command = launcher_command(launcher);
    command
        .arg("--has-conversation")
        .arg(session_id)
        .current_dir(project)
        .stdin(Stdio::null());
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|err| format!("Não consegui rodar o bin/nick-agent: {err}."))?;
    parse_has_conversation(output.status.code(), &output.stdout, &output.stderr)
}

/// What `--link-check <session>` said of the conversation of a claude opened out of the nick
/// (NS-62), in the claude folder of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCheck {
    /// `link=missing`: no file of the session in the claude folder of the project.
    Missing,
    /// `link=unknown-cwd`: the cwd written in the conversation can't be read without decoding.
    UnknownCwd,
    /// `link=other-cwd` + `cwd=<cwd>`: the conversation was opened in another folder (two projects
    /// may share a claude folder: `/x/meu_app` and `/x/meu-app`).
    OtherCwd(String),
    /// `link=ok` + `session=<latest>` + `age=<seconds>`: the conversation is of this project;
    /// `latest` is the last session of its chain (NS-50) and `age` how long ago its file changed.
    Ready { latest: String, age: u64 },
}

/// Reads the result of `--link-check` (NS-62), like `parse_has_conversation`. Exit 0 with exactly
/// one of the four answers, in their order (with or without the final line break, whatever the
/// stderr), is that answer: `link=missing`, `link=unknown-cwd`, `link=other-cwd` + `cwd=<not
/// empty>`, or `link=ok` + `session=<lowercase UUID>` + `age=<digits>`. Anything else on stdout
/// (a line more, the order swapped, a session or an age out of the format) is an error; a failure
/// is the stderr of the launcher, or a message with the code.
pub fn parse_link_check(
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<LinkCheck, String> {
    let stderr = String::from_utf8_lossy(stderr).trim_end().to_string();
    if code != Some(0) {
        return Err(launcher_failure(code, stderr, "verificação do vínculo"));
    }
    let stdout = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    let lines: Vec<&[u8]> = stdout.split(|b| *b == b'\n').collect();
    let answer = match lines.as_slice() {
        [b"link=missing"] => Some(LinkCheck::Missing),
        [b"link=unknown-cwd"] => Some(LinkCheck::UnknownCwd),
        [b"link=other-cwd", cwd] => cwd
            .strip_prefix(b"cwd=")
            .filter(|cwd| !cwd.is_empty())
            .map(|cwd| LinkCheck::OtherCwd(String::from_utf8_lossy(cwd).into_owned())),
        [b"link=ok", session, age] => {
            let latest = session
                .strip_prefix(b"session=")
                .filter(|session| is_session_id(session));
            let age = age
                .strip_prefix(b"age=")
                .filter(|age| !age.is_empty() && age.iter().all(u8::is_ascii_digit))
                .and_then(|age| std::str::from_utf8(age).ok()?.parse::<u64>().ok());
            match (latest, age) {
                (Some(latest), Some(age)) => Some(LinkCheck::Ready {
                    latest: String::from_utf8_lossy(latest).into_owned(),
                    age,
                }),
                _ => None,
            }
        }
        _ => None,
    };
    answer.ok_or_else(|| UNEXPECTED_LINK_MESSAGE.to_string())
}

/// Runs `bash <launcher> --link-check <session_id>` with the cwd at `project`, the stdin closed
/// and the output captured (outside the PTY), and reads it with `parse_link_check` (NS-62).
pub fn run_link_check(
    launcher: &Path,
    project: &Path,
    session_id: &str,
) -> Result<LinkCheck, String> {
    run_link_check_with_env(launcher, project, session_id, &[])
}

/// `run_link_check` with `env` added to the environment of the launcher (the tests point
/// CLAUDE_CONFIG_DIR at a temporary dir), in the mold of `run_has_conversation_with_env`.
pub(crate) fn run_link_check_with_env(
    launcher: &Path,
    project: &Path,
    session_id: &str,
    env: &[(&str, &str)],
) -> Result<LinkCheck, String> {
    let mut command = launcher_command(launcher);
    command
        .arg("--link-check")
        .arg(session_id)
        .current_dir(project)
        .stdin(Stdio::null());
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|err| format!("Não consegui rodar o bin/nick-agent: {err}."))?;
    parse_link_check(output.status.code(), &output.stdout, &output.stderr)
}

/// The answers of a form, for `--render`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderRequest {
    pub kind: StageType,
    /// The `--render` arguments and their values, in order (stages::render_args).
    pub answers: Vec<(&'static str, String)>,
    /// Where the log of the prompt goes (NS-52: `paths::prompt_logs_dir`), given to the launcher
    /// as NICK_PROMPT_LOGS_DIR over any value in the environment; None leaves the environment as
    /// it is (the tests that point it at a temporary dir themselves).
    pub logs_dir: Option<PathBuf>,
}

/// What a successful `--render` gave: the log with the prompt, read for the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The log of the prompt (<NICK_PROMPT_LOGS_DIR>/<type>_<date>.md), absolute.
    pub log: PathBuf,
    /// Its content: the prompt, as bash built it.
    pub prompt: String,
    /// The jail status (`jail::status_line`), the lines after `log=`.
    pub status: String,
    /// What the render wrote on stderr (the warnings of the config, the plan in the old place).
    pub warning: Option<String>,
}

/// The log and the status of a `--render`, before the log is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOutput {
    pub log: PathBuf,
    pub status: String,
    pub warning: Option<String>,
}

/// Reads the result of `--render`, like `parse_check`: a failure is the stderr of the launcher
/// (its usage error or the message of the lib), or a message with the code; exit 0 must start
/// with the line `log=<absolute path>`, and the rest of the stdout is the jail status.
pub fn parse_render(
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<RenderOutput, String> {
    let stderr = String::from_utf8_lossy(stderr).trim_end().to_string();
    if code != Some(0) {
        return Err(launcher_failure(code, stderr, "montagem do prompt"));
    }
    let (first, rest) = match stdout.iter().position(|b| *b == b'\n') {
        Some(at) => (&stdout[..at], &stdout[at + 1..]),
        None => (stdout, &b""[..]),
    };
    let log = first
        .strip_prefix(b"log=")
        .map(|path| PathBuf::from(OsStr::from_bytes(path)))
        .filter(|path| path.is_absolute())
        .ok_or_else(|| UNEXPECTED_RENDER_MESSAGE.to_string())?;
    let status = String::from_utf8_lossy(rest).trim_end().to_string();
    let warning = (!stderr.trim().is_empty()).then_some(stderr);
    Ok(RenderOutput {
        log,
        status,
        warning,
    })
}

/// Runs `bash <launcher> --render <type> <answers>` with the cwd at `project`, the stdin closed
/// and the output captured (outside the PTY), reads it with `parse_render` and then reads the
/// log for the preview (reading the log is not building the prompt). A log that cannot be read,
/// or is not UTF-8, is an error with its path.
pub fn run_render(
    launcher: &Path,
    project: &Path,
    request: &RenderRequest,
) -> Result<Rendered, String> {
    run_render_with_env(launcher, project, request, &[])
}

/// `run_render` with `env` added to the environment of the launcher (the tests point
/// NICK_PROMPT_LOGS_DIR at a temporary dir).
pub(crate) fn run_render_with_env(
    launcher: &Path,
    project: &Path,
    request: &RenderRequest,
    env: &[(&str, &str)],
) -> Result<Rendered, String> {
    let mut command = launcher_command(launcher);
    command
        .arg("--render")
        .arg(request.kind.key())
        .current_dir(project)
        .stdin(Stdio::null());
    for (flag, value) in &request.answers {
        command.arg(flag).arg(value);
    }
    for (key, value) in env {
        command.env(key, value);
    }
    // After the environment: the dir of the request always wins (NS-52).
    if let Some(dir) = &request.logs_dir {
        command.env("NICK_PROMPT_LOGS_DIR", dir);
    }
    let output = command
        .output()
        .map_err(|err| format!("Não consegui rodar o bin/nick-agent: {err}."))?;
    let out = parse_render(output.status.code(), &output.stdout, &output.stderr)?;
    let prompt = std::fs::read_to_string(&out.log).map_err(|err| {
        format!(
            "Não consegui ler o prompt gerado em {}: {err}.",
            out.log.display()
        )
    })?;
    Ok(Rendered {
        log: out.log,
        prompt,
        status: out.status,
        warning: out.warning,
    })
}

/// Opens an agent: the check before the form, the render of the prompt and the launch in the
/// PTY.
pub trait AgentLauncher {
    /// `bash <launcher> --check` with the cwd at `project`.
    fn check(&mut self, launcher: &Path, project: &Path) -> Result<Precheck, String>;
    /// `bash <launcher> --render <type> <answers>` with the cwd at `project`.
    fn render(
        &mut self,
        launcher: &Path,
        project: &Path,
        request: &RenderRequest,
    ) -> Result<Rendered, String>;
    /// `bash <launcher> --has-conversation <session_id>` with the cwd at `project` (NS-39):
    /// `None` when the conversation is lost, or the last session of its chain (NS-50).
    fn has_conversation(
        &mut self,
        launcher: &Path,
        project: &Path,
        session_id: &str,
    ) -> Result<Option<String>, String>;
    /// `bash <launcher> --link-check <session_id>` with the cwd at `project` (NS-62): whether the
    /// conversation of a claude opened out of the nick can be linked to an agent of the project.
    fn link_check(
        &mut self,
        launcher: &Path,
        project: &Path,
        session_id: &str,
    ) -> Result<LinkCheck, String>;
    /// Starts `bash <launcher> <arguments of launch>` in a PTY with the cwd at `project`, for
    /// the agent whose row has the id `agent_id` (its events carry it): a new one (`--session-id
    /// <session_id> --name <name> --type <kind> --prompt-file <prompt_file>`) or a resume
    /// (NS-39, `Launch::args`). The error is the system's.
    fn spawn(
        &mut self,
        launcher: &Path,
        project: &Path,
        agent_id: i64,
        session_id: &str,
        name: &str,
        launch: Launch,
    ) -> Result<(), String>;
}

/// The size (rows, columns) of the PTY of an agent, from its name (its header, which wraps,
/// takes rows from its terminal: ui.rs; NS-57, D11: whatever the jail).
pub type SizeOf = Box<dyn Fn(&str) -> (u16, u16)>;

/// The real launcher: the check by `run_check`, the render by `run_render`, and the launch in an
/// `AgentSession` whose events go to `tx`, of the size `size_of` gives for its name (review
/// NS-34, P2: the PTY is born with its final size). The loop takes the session from `session`.
pub struct TerminalAgentLauncher<E> {
    tx: Sender<E>,
    size_of: SizeOf,
    pub session: Option<AgentSession>,
}

impl<E> TerminalAgentLauncher<E> {
    pub fn new(tx: Sender<E>, size_of: SizeOf) -> TerminalAgentLauncher<E> {
        TerminalAgentLauncher {
            tx,
            size_of,
            session: None,
        }
    }
}

impl<E: From<AgentEvent> + Send + 'static> AgentLauncher for TerminalAgentLauncher<E> {
    fn check(&mut self, launcher: &Path, project: &Path) -> Result<Precheck, String> {
        run_check(launcher, project)
    }

    fn render(
        &mut self,
        launcher: &Path,
        project: &Path,
        request: &RenderRequest,
    ) -> Result<Rendered, String> {
        run_render(launcher, project, request)
    }

    fn has_conversation(
        &mut self,
        launcher: &Path,
        project: &Path,
        session_id: &str,
    ) -> Result<Option<String>, String> {
        run_has_conversation(launcher, project, session_id)
    }

    fn link_check(
        &mut self,
        launcher: &Path,
        project: &Path,
        session_id: &str,
    ) -> Result<LinkCheck, String> {
        run_link_check(launcher, project, session_id)
    }

    fn spawn(
        &mut self,
        launcher: &Path,
        project: &Path,
        agent_id: i64,
        session_id: &str,
        name: &str,
        launch: Launch,
    ) -> Result<(), String> {
        let session = AgentSession::spawn(
            launcher,
            project,
            agent_id,
            session_id,
            name,
            launch,
            (self.size_of)(name),
            self.tx.clone(),
        )
        .map_err(|err| err.to_string())?;
        self.session = Some(session);
        Ok(())
    }
}

/// The nick binary of the unit tests (NS-77): `target/<profile>/nick`, next to the
/// `target/<profile>/deps/` of the test binary. `cargo test` builds it for the integration
/// tests; `cargo test --lib` alone doesn't, hence the message.
#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};

    pub(crate) fn target_nick() -> PathBuf {
        let exe = std::env::current_exe().expect("current_exe");
        let path = exe
            .parent()
            .and_then(Path::parent)
            .expect("target/<profile>/deps")
            .join("nick");
        assert!(
            path.is_file(),
            "o binário nick não existe em {}: rode `cargo build` (o `cargo test` inteiro já o \
             compila)",
            path.display()
        );
        path
    }

    /// The NICK_BIN every launcher of the unit tests gets.
    pub(crate) fn nick_bin() -> &'static Path {
        super::nick_bin().expect("the nick of the tests")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Stage;
    use crate::resources::Resources;
    use std::fs;
    use std::path::Component;

    /// `launcher_path` on the checkout (the root of the tests).
    fn launcher_path() -> PathBuf {
        super::launcher_path(Resources::checkout().root())
    }

    // ---- NICK_BIN (NS-77): every process of bin/nick-agent gets the path of the nick ----

    /// The text of a file of src/, without its test modules (from the first `#[cfg(test)]` at the
    /// start of a line).
    fn production_source(name: &str) -> String {
        let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name))
            .unwrap();
        text.split("\n#[cfg(test)]").next().unwrap().to_string()
    }

    /// The body of `fn <name>` in `source` (up to the next `\n}\n`).
    fn body_of<'a>(source: &'a str, name: &str) -> &'a str {
        let start = source
            .find(&format!("fn {name}("))
            .unwrap_or_else(|| panic!("fn {name}"));
        let end = source[start..].find("\n}\n").unwrap() + start;
        &source[start..end]
    }

    /// A single function builds the command of the launcher out of the PTY and a single one in
    /// it, both in this file; no other place of launch.rs nor of agent_session.rs creates a
    /// process.
    #[test]
    fn only_the_two_builders_create_a_process_of_the_launcher() {
        // Built with concat!, so this test is no process for the structural test of agent.rs.
        const COMMAND: &str = concat!("Command", "::new(");
        const PTY: &str = concat!("CommandBuilder", "::new(");
        let bash = |builder: &str| format!("{builder}{}", concat!("\"", "bash", "\")"));
        let launch = production_source("launch.rs");
        let session = production_source("agent_session.rs");
        assert_eq!(launch.matches(COMMAND).count(), 1, "one {COMMAND}");
        assert!(body_of(&launch, "launcher_command").contains(&bash(COMMAND)));
        assert_eq!(launch.matches(PTY).count(), 1, "one {PTY}");
        assert!(body_of(&launch, "launcher_pty_command").contains(&bash(PTY)));
        for builder in [COMMAND, PTY] {
            assert!(!session.contains(builder), "agent_session.rs: {builder}");
        }
        assert!(session.contains("launch::launcher_pty_command(launcher)"));
        // Positive control: a second one would be counted.
        let doubled = format!("{launch}\nfn x() {{ {}; }}\n", bash(COMMAND));
        assert_eq!(doubled.matches(COMMAND).count(), 2);
    }

    /// The command out of the PTY: bash <launcher>, with NICK_BIN set explicitly, so it wins over
    /// any value inherited from the environment of the nick.
    #[test]
    fn the_command_of_the_launcher_carries_the_nick_bin() {
        let command = launcher_command(Path::new("/x/nick-agent"));
        assert_eq!(command.get_program(), "bash");
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(args, [OsStr::new("/x/nick-agent")]);
        let envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        assert_eq!(
            envs,
            [(
                OsStr::new("NICK_BIN"),
                Some(test_support::nick_bin().as_os_str())
            )]
        );
    }

    #[test]
    fn the_pty_command_of_the_launcher_carries_the_nick_bin() {
        let command = launcher_pty_command(Path::new("/x/nick-agent"));
        let argv: Vec<&OsStr> = command.get_argv().iter().map(|a| a.as_os_str()).collect();
        assert_eq!(argv, [OsStr::new("bash"), OsStr::new("/x/nick-agent")]);
        assert_eq!(
            command.get_env("NICK_BIN"),
            Some(test_support::nick_bin().as_os_str())
        );
    }

    /// Each run of the launcher out of the PTY gets the NICK_BIN: a fake launcher records it.
    #[test]
    fn every_run_of_the_launcher_gets_the_nick_bin() {
        let tmp = tempfile::tempdir().unwrap();
        let record = tmp.path().join("nick_bin");
        let fake = tmp.path().join("nick-agent");
        fs::write(
            &fake,
            format!(
                "printf '%s\\n' \"${{NICK_BIN-<unset>}}\" >> '{}'\n",
                record.display()
            ),
        )
        .unwrap();
        let request = RenderRequest {
            kind: StageType::PoDiscussion,
            answers: vec![],
            logs_dir: None,
        };
        let _ = run_check(&fake, tmp.path());
        let _ = run_jira_url(&fake, tmp.path());
        let _ = run_render(&fake, tmp.path(), &request);
        let _ = run_has_conversation(&fake, tmp.path(), "x");
        let _ = run_link_check(&fake, tmp.path(), "x");
        let _ = run_jail_requirements(&fake);
        let expected = format!("{}\n", test_support::nick_bin().display()).repeat(6);
        assert_eq!(fs::read_to_string(&record).unwrap(), expected);
    }

    /// Moving the crate without fixing the path breaks the agents: this pins it to
    /// <repository root>/bin/nick-agent, and the file must exist.
    #[test]
    fn the_launcher_is_bin_nick_agent_of_the_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let path = launcher_path();
        assert_eq!(path, root.join("bin/nick-agent"));
        assert!(path.is_file(), "{} exists", path.display());
        assert!(
            !path.components().any(|c| c == Component::ParentDir),
            "normalized: {}",
            path.display()
        );
    }

    /// A precheck without a warning and without a Jira URL.
    fn pre(jail: bool, jira: bool, sentry: bool) -> Precheck {
        Precheck {
            jail,
            jira,
            sentry,
            jira_url: None,
            warning: None,
        }
    }

    #[test]
    fn jail_true_and_jail_false_are_read() {
        assert_eq!(
            parse_check(
                Some(0),
                b"jail=true\njira=false\nsentry=false\njira_url=\n",
                b""
            ),
            Ok(pre(true, false, false))
        );
        assert_eq!(
            parse_check(
                Some(0),
                b"jail=false\njira=false\nsentry=false\njira_url=\n",
                b""
            ),
            Ok(pre(false, false, false))
        );
    }

    /// NS-53: the 4th line is the JIRA_URL of the config, literally (the rest of the line); an
    /// empty value is no URL.
    #[test]
    fn the_jira_url_is_the_rest_of_the_fourth_line() {
        for (line, url) in [
            (&b"jira_url="[..], None),
            (b"jira_url=https://j/browse/", Some("https://j/browse/")),
            (
                b"jira_url=https://x  a=b $(id) \\n",
                Some("https://x  a=b $(id) \\n"),
            ),
            (b"jira_url= ", Some(" ")),
            (b"jira_url=n\xc3\xa3o", Some("não")),
        ] {
            let mut stdout = b"jail=false\njira=true\nsentry=false\n".to_vec();
            stdout.extend_from_slice(line);
            for end in [&b"\n"[..], b""] {
                let mut stdout = stdout.clone();
                stdout.extend_from_slice(end);
                assert_eq!(
                    parse_check(Some(0), &stdout, b""),
                    Ok(Precheck {
                        jira_url: url.map(str::to_string),
                        ..pre(false, true, false)
                    }),
                    "{:?}",
                    String::from_utf8_lossy(&stdout)
                );
            }
        }
    }

    #[test]
    fn the_flags_of_jira_and_sentry_are_read() {
        for jail in [true, false] {
            for jira in [true, false] {
                for sentry in [true, false] {
                    let stdout = format!("jail={jail}\njira={jira}\nsentry={sentry}\njira_url=\n");
                    assert_eq!(
                        parse_check(Some(0), stdout.as_bytes(), b""),
                        Ok(pre(jail, jira, sentry)),
                        "{stdout:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn any_other_stdout_with_exit_0_is_an_error() {
        for stdout in [
            &b""[..],
            b"\n",
            // The one line of the NS-33, alone.
            b"jail=true\n",
            b"jail=false\n",
            // The three lines of the NS-35 (NS-53: a launcher of another version is refused).
            b"jail=true\njira=false\nsentry=false\n",
            b"jail=false\njira=true\nsentry=false",
            b"jail=TRUE\njira=false\nsentry=false\njira_url=\n",
            b"jail=1\njira=false\nsentry=false\njira_url=\n",
            b"jail=true\njail=true\n",
            b"Configura\xc3\xa7\xc3\xa3o carregada\njail=true\njira=false\nsentry=false\njira_url=\n",
            b"jail=true\njira=false\nsentry=false\nmais\n",
            b"jail=true\njira=false\nsentry=false\njira_url=\nmais\n",
            b" jail=true\njira=false\nsentry=false\njira_url=\n",
            b"jail=truex\njira=false\nsentry=false\njira_url=\n",
            // The order swapped, a line missing, a value not exact, a line too many.
            b"jira=false\njail=true\nsentry=false\njira_url=\n",
            b"jail=true\nsentry=false\njira=false\njira_url=\n",
            b"jira_url=\njail=true\njira=false\nsentry=false\n",
            b"jail=true\njira=false\njira_url=\nsentry=false\n",
            b"jail=true\njira=false\njira_url=\n",
            b"jail=true\nsentry=false\njira_url=\n",
            b"jail=true\njira=TRUE\nsentry=false\njira_url=\n",
            b"jail=true\njira=false\nsentry=sim\njira_url=\n",
            b"jail=true\njira=false\nsentry=false\njira_url=\n\n",
            b"jail=true\njira=false\nsentry=false\njira_url=\njail=true\n",
            b"jail=true\r\njira=false\r\nsentry=false\r\njira_url=\r\n",
            // The 4th line not exactly jira_url=<value>.
            b"jail=true\njira=false\nsentry=false\njira_url\n",
            b"jail=true\njira=false\nsentry=false\nJIRA_URL=x\n",
            b"jail=true\njira=false\nsentry=false\n jira_url=x\n",
            b"jail=true\njira=false\nsentry=false\njira_url=\xff\n",
        ] {
            assert_eq!(
                parse_check(Some(0), stdout, b""),
                Err(UNEXPECTED_CHECK_MESSAGE.to_string()),
                "{:?}",
                String::from_utf8_lossy(stdout)
            );
        }
        // Without the final line break, the lines are still the lines.
        assert!(
            parse_check(
                Some(0),
                b"jail=false\njira=true\nsentry=false\njira_url=",
                b""
            )
            .is_ok()
        );
    }

    #[test]
    fn the_stderr_of_a_success_is_a_warning() {
        assert_eq!(
            parse_check(
                Some(0),
                b"jail=false\njira=false\nsentry=false\njira_url=\n",
                b"Aviso: chave ausente\n  X=\"\"\n"
            ),
            Ok(Precheck {
                warning: Some("Aviso: chave ausente\n  X=\"\"".into()),
                ..pre(false, false, false)
            })
        );
        assert_eq!(
            parse_check(
                Some(0),
                b"jail=true\njira=false\nsentry=false\njira_url=\n",
                b"  \n"
            ),
            Ok(pre(true, false, false)),
            "blank stderr is no warning"
        );
    }

    /// NS-75: a jail that fails in the check of the jail (`jail::check`) ends its stderr with the
    /// requirements of the jail; the error is that whole text (the alert of the `g` shows it), not
    /// just its 1st line.
    #[test]
    fn a_jail_failure_keeps_the_requirements_of_the_jail() {
        let stderr = "Erro: JAIL_ENABLED=\"true\" em /p/.nick/nick.conf, mas a jail (ai-jail) não \
             funciona nesta máquina.\n  ai-jail não encontrado no PATH.\n\nRequisitos da jail \
             (JAIL_ENABLED=\"true\") — sistema detectado: Linux (Arch)\n  [falta] ai-jail  →  yay \
             -S ai-jail-bin\n  [ok]    bwrap (bubblewrap)\nDepois de instalar, confira com: \
             ai-jail --dry-run claude\n";
        assert_eq!(
            parse_check(Some(1), b"", stderr.as_bytes()),
            Err(stderr.trim_end().to_string())
        );
    }

    #[test]
    fn a_failure_is_the_stderr_or_the_code() {
        assert_eq!(
            parse_check(Some(1), b"", b"Erro: a jail falhou.\nDetalhe\n"),
            Err("Erro: a jail falhou.\nDetalhe".into())
        );
        // Even with the four lines: a non-zero exit never opens.
        assert_eq!(
            parse_check(
                Some(1),
                b"jail=false\njira=false\nsentry=false\njira_url=\n",
                b"Erro: x\n"
            ),
            Err("Erro: x".into())
        );
        assert_eq!(
            parse_check(Some(2), b"", b""),
            Err("O bin/nick-agent falhou na verificação (código 2).".into())
        );
        assert_eq!(
            parse_check(None, b"", b""),
            Err("O bin/nick-agent foi interrompido na verificação.".into())
        );
    }

    #[test]
    fn a_render_gives_the_log_the_status_and_the_warning() {
        assert_eq!(
            parse_render(
                Some(0),
                b"log=/x/logs/po_20261119_120000.md\nJail (ai-jail): desligada.\n",
                b""
            ),
            Ok(RenderOutput {
                log: PathBuf::from("/x/logs/po_20261119_120000.md"),
                status: "Jail (ai-jail): desligada.".into(),
                warning: None
            })
        );
        assert_eq!(
            parse_render(Some(0), b"log=/x/l.md\na\nb\n", b"Aviso: plano antigo\n"),
            Ok(RenderOutput {
                log: PathBuf::from("/x/l.md"),
                status: "a\nb".into(),
                warning: Some("Aviso: plano antigo".into())
            })
        );
        assert_eq!(
            parse_render(Some(0), b"log=/x/l.md", b"").map(|o| o.status),
            Ok(String::new())
        );
    }

    #[test]
    fn a_render_without_an_absolute_log_or_that_failed_is_an_error() {
        for stdout in [
            &b""[..],
            b"log=\n",
            b"log=logs/x_1.md\nstatus\n",
            b"status\nlog=/x/l.md\n",
            b" log=/x/l.md\n",
            b"LOG=/x/l.md\n",
        ] {
            assert_eq!(
                parse_render(Some(0), stdout, b""),
                Err(UNEXPECTED_RENDER_MESSAGE.to_string()),
                "{:?}",
                String::from_utf8_lossy(stdout)
            );
        }
        assert_eq!(
            parse_render(
                Some(1),
                b"log=/x/l.md\n",
                b"Erro: o tipo 'x' nao existe.\nUso: ...\n"
            ),
            Err("Erro: o tipo 'x' nao existe.\nUso: ...".into())
        );
        assert_eq!(
            parse_render(Some(3), b"", b""),
            Err("O bin/nick-agent falhou na montagem do prompt (código 3).".into())
        );
        assert_eq!(
            parse_render(None, b"", b""),
            Err("O bin/nick-agent foi interrompido na montagem do prompt.".into())
        );
    }

    #[test]
    fn run_check_runs_the_real_launcher_in_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = fs::canonicalize(tmp.path()).unwrap();
        // No config: the error of the launcher, pointing at bin/nick-init.
        let err = run_check(&launcher_path(), &proj).unwrap_err();
        assert!(
            err.starts_with(&format!(
                "Erro: não há configuração do projeto em {}/.nick/nick.conf.",
                proj.display()
            )),
            "{err}"
        );
        // With the jail off (no ai-jail involved), jail=false, the flags and the warnings of the
        // config.
        fs::create_dir_all(proj.join(".nick")).unwrap();
        fs::write(
            proj.join(".nick/nick.conf"),
            "JAIL_ENABLED=\"false\"\nJIRA_ENABLED=\"true\"\nSENTRY_ENABLED=\"TRUE\"\n",
        )
        .unwrap();
        let check = run_check(&launcher_path(), &proj).unwrap();
        assert!(!check.jail);
        assert!(check.jira, "jira=true with \"true\"");
        assert!(!check.sentry, "sentry=false with \"TRUE\" (not exact)");
        assert_eq!(check.jira_url, None, "no JIRA_URL in the config: no URL");
        assert!(
            check
                .warning
                .as_deref()
                .is_some_and(|w| w.contains("não tem todas as chaves")),
            "{check:?}"
        );
        assert!(
            !proj.join(".nick/.gitignore").exists(),
            "--check writes nothing in the project"
        );
    }

    /// NS-53: the 4th line of the real `--check` carries the JIRA_URL of the config.
    #[test]
    fn run_check_gives_the_jira_url_of_the_config() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = fs::canonicalize(tmp.path()).unwrap();
        fs::create_dir_all(proj.join(".nick")).unwrap();
        fs::write(
            proj.join(".nick/nick.conf"),
            "JAIL_ENABLED=\"false\"\nJIRA_URL=\"https://j/browse/ $(id)\"\n",
        )
        .unwrap();
        let check = run_check(&launcher_path(), &proj).unwrap();
        assert_eq!(check.jira_url.as_deref(), Some("https://j/browse/ $(id)"));
    }

    #[test]
    fn parse_jira_url_reads_one_line_or_gives_none() {
        assert_eq!(
            parse_jira_url(Some(0), b"jira_url=https://j/browse/\n"),
            Some("https://j/browse/".into())
        );
        assert_eq!(
            parse_jira_url(Some(0), b"jira_url=https://j/browse/"),
            Some("https://j/browse/".into()),
            "without the final line break"
        );
        assert_eq!(
            parse_jira_url(Some(0), b"jira_url=a b=c $(id)\n"),
            Some("a b=c $(id)".into()),
            "the rest of the line, literally"
        );
        for (code, stdout) in [
            (Some(0), &b"jira_url=\n"[..]),
            (Some(0), b"jira_url="),
            (Some(0), b""),
            (Some(0), b"\n"),
            (Some(0), b"https://j/browse/\n"),
            (Some(0), b"JIRA_URL=https://j/browse/\n"),
            (Some(0), b" jira_url=x\n"),
            (Some(0), b"jira_url=x\njira_url=y\n"),
            (Some(0), b"jira_url=x\n\n"),
            (Some(0), b"jira_url=\xff\n"),
            (Some(1), b"jira_url=x\n"),
            (None, b"jira_url=x\n"),
        ] {
            assert_eq!(
                parse_jira_url(code, stdout),
                None,
                "{code:?} {:?}",
                String::from_utf8_lossy(stdout)
            );
        }
    }

    #[test]
    fn parse_jail_requirements_gives_the_lines_or_none() {
        assert_eq!(
            parse_jail_requirements(Some(0), b"Requisitos da jail\n  [ok]    ai-jail 3.2.0\n"),
            Some(vec![
                "Requisitos da jail".to_string(),
                "  [ok]    ai-jail 3.2.0".to_string()
            ])
        );
        assert_eq!(
            parse_jail_requirements(Some(0), b"Requisitos da jail"),
            Some(vec!["Requisitos da jail".to_string()]),
            "without the final line break"
        );
        for (code, stdout) in [
            (Some(1), &b"Requisitos da jail\n"[..]),
            (None, b"Requisitos da jail\n"),
            (Some(0), b""),
            (Some(0), b"\n\n"),
            (Some(0), b"Requisitos da jail \xff\n"),
        ] {
            assert_eq!(
                parse_jail_requirements(code, stdout),
                None,
                "{code:?} {stdout:?}"
            );
        }
    }

    /// The PATH of the fakes of bin/tests/fixtures/bin (ai-jail 3.2.0, or FAKE_JAIL_VERSION) in
    /// front of the one of the tests, plus a bwrap of its own (any executable), so the result
    /// never depends on the jail of the machine.
    fn requirements_path(bwrap_dir: &Path) -> String {
        std::os::unix::fs::symlink("/bin/true", bwrap_dir.join("bwrap")).unwrap();
        format!(
            "{}:{}:{}",
            Resources::checkout()
                .root()
                .join("bin/tests/fixtures/bin")
                .display(),
            bwrap_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }

    /// An ai-jail that hangs on `--version` never holds the nick on its way up (review of the
    /// NS-75): past the time limit the launcher and its children are killed and the answer is
    /// None (the status bar keeps the warning of the PATH). Since the NS-80 the path is nick →
    /// bash nick-agent → `nick __bridge jail requirements` → `ai-jail --version`, none of them
    /// leaving the group: the killpg takes the bridge and the ai-jail too.
    #[test]
    fn run_jail_requirements_gives_up_after_the_time_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = requirements_path(tmp.path());
        let pid_file = tmp.path().join("ai-jail.pids");
        let start = std::time::Instant::now();
        let answer = run_jail_requirements_with_env(
            &launcher_path(),
            &[
                ("PATH", path.as_str()),
                ("FAKE_JAIL_SLEEP", "30"),
                ("FAKE_JAIL_PID_FILE", pid_file.to_str().unwrap()),
            ],
            Duration::from_millis(500),
        );
        let elapsed = start.elapsed();
        assert_eq!(answer, None);
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
        assert!(elapsed >= Duration::from_millis(500), "{elapsed:?}");
        // The fake ai-jail and its parent, the bridge, were reached and none survives (a short
        // wait for the reaper of the orphans: a zombie still answers kill(pid, 0)).
        let written = std::fs::read_to_string(&pid_file).expect("the fake ai-jail ran");
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[2].contains("__bridge jail requirements"),
            "the parent of ai-jail is the bridge: {lines:?}"
        );
        let pids: Vec<i32> = lines[..2].iter().map(|pid| pid.parse().unwrap()).collect();
        let gone = |pid: i32| {
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None)
                == Err(nix::errno::Errno::ESRCH)
        };
        let wait_until = std::time::Instant::now() + Duration::from_secs(3);
        while !pids.iter().all(|pid| gone(*pid)) && std::time::Instant::now() < wait_until {
            std::thread::sleep(Duration::from_millis(20));
        }
        for pid in &pids {
            assert!(gone(*pid), "the process {pid} survived the time limit");
        }
        // The limit of the nick is a few seconds, never the 30 of the fake.
        assert!(JAIL_REQUIREMENTS_TIMEOUT <= Duration::from_secs(5));
        assert!(JAIL_REQUIREMENTS_TIMEOUT >= Duration::from_secs(1));
    }

    #[test]
    fn run_jail_requirements_runs_the_real_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let path = requirements_path(tmp.path());
        let ok = run_jail_requirements_with_env(
            &launcher_path(),
            &[("PATH", path.as_str())],
            JAIL_REQUIREMENTS_TIMEOUT,
        )
        .expect("the requirements of the launcher");
        assert!(ok[0].starts_with("Requisitos da jail"), "{ok:?}");
        assert!(
            ok.iter().any(|line| line == "  [ok]    ai-jail 3.2.0"),
            "{ok:?}"
        );
        let old = run_jail_requirements_with_env(
            &launcher_path(),
            &[("PATH", path.as_str()), ("FAKE_JAIL_VERSION", "2.14.0")],
            JAIL_REQUIREMENTS_TIMEOUT,
        )
        .expect("the requirements of the launcher");
        assert!(
            old.iter()
                .any(|line| line.starts_with("  [atualizar] ai-jail 2.14.0  →  ")),
            "{old:?}"
        );
        assert!(matches!(
            crate::deps::JailState::from_requirements(Some(old)),
            crate::deps::JailState::Broken(_)
        ));
        // A launcher that does not run gives None (the status bar keeps the text of the PATH).
        assert_eq!(
            run_jail_requirements(&tmp.path().join("nao-existe/nick-agent")),
            None
        );
    }

    #[test]
    fn run_jira_url_runs_the_real_launcher_without_the_jail() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = fs::canonicalize(tmp.path()).unwrap();
        // No config: the launcher fails, and that is no URL (the error shows up in the g).
        assert_eq!(run_jira_url(&launcher_path(), &proj), None);
        assert!(!proj.join(".nick").exists(), "nothing created");
        fs::create_dir_all(proj.join(".nick")).unwrap();
        // Without the key: no URL (and the warning of a missing key is ignored).
        fs::write(proj.join(".nick/nick.conf"), "JAIL_ENABLED=\"false\"\n").unwrap();
        assert_eq!(run_jira_url(&launcher_path(), &proj), None);
        // With the key.
        fs::write(
            proj.join(".nick/nick.conf"),
            "JAIL_ENABLED=\"false\"\nJIRA_URL=\"https://j/browse/\"\n",
        )
        .unwrap();
        assert_eq!(
            run_jira_url(&launcher_path(), &proj),
            Some("https://j/browse/".into())
        );
        // The jail on and broken (an invalid clipboard level, which `jail::check` refuses before
        // anything else): the URL all the same, while --check fails.
        fs::write(
            proj.join(".nick/nick.conf"),
            "JAIL_ENABLED=\"true\"\nJAIL_CLIPBOARD=\"xyz\"\nJIRA_URL=\"https://j/browse/\"\n",
        )
        .unwrap();
        assert!(run_check(&launcher_path(), &proj).is_err(), "control");
        assert_eq!(
            run_jira_url(&launcher_path(), &proj),
            Some("https://j/browse/".into())
        );
        assert!(
            !proj.join(".nick/.gitignore").exists(),
            "--jira-url writes nothing in the project"
        );
    }

    #[test]
    fn run_jira_url_of_a_missing_launcher_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            run_jira_url(&tmp.path().join("nao-existe"), tmp.path()),
            None
        );
    }

    #[test]
    fn run_check_of_a_missing_launcher_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let err = run_check(&tmp.path().join("nao-existe"), tmp.path()).unwrap_err();
        // The app checks that the launcher is a file before (the alert with its path); here,
        // bash's own error is the message.
        assert!(err.contains("nao-existe"), "{err}");
    }

    #[test]
    fn run_render_runs_the_real_launcher_and_reads_the_log() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let proj = root.join("proj");
        let logs = root.join("logs");
        fs::create_dir_all(proj.join(".nick")).unwrap();
        fs::write(proj.join(".nick/nick.conf"), "JAIL_ENABLED=\"false\"\n").unwrap();
        let logs_env = logs.display().to_string();
        let env = [("NICK_PROMPT_LOGS_DIR", logs_env.as_str())];
        let request = RenderRequest {
            kind: StageType::PoDiscussion,
            answers: vec![("--title", "Assunto de teste".into())],
            logs_dir: None,
        };
        let rendered = run_render_with_env(&launcher_path(), &proj, &request, &env).unwrap();
        assert_eq!(rendered.log.parent(), Some(logs.as_path()), "{rendered:?}");
        let name = rendered
            .log
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(
            name.starts_with("po_discussion_") && name.ends_with(".md"),
            "{name}"
        );
        assert_eq!(rendered.prompt, fs::read_to_string(&rendered.log).unwrap());
        assert!(rendered.prompt.contains("Assunto de teste"), "{rendered:?}");
        assert_eq!(
            rendered.status,
            "Jail (ai-jail): desligada — o agente roda direto no seu shell."
        );
        assert!(
            rendered
                .warning
                .as_deref()
                .is_some_and(|w| w.contains("não tem todas as chaves")),
            "{rendered:?}"
        );
        assert!(
            !proj.join(".nick/.gitignore").exists(),
            "--render writes nothing in the project"
        );
        // A refusal of the launcher: its usage error, and no log.
        let bad = RenderRequest {
            kind: StageType::Po,
            answers: vec![("--title", "x".into())],
            logs_dir: None,
        };
        let err = run_render_with_env(&launcher_path(), &proj, &bad, &env).unwrap_err();
        assert!(
            err.starts_with("Erro: falta a resposta --description do tipo 'po'."),
            "{err}"
        );
        assert_eq!(
            fs::read_dir(&logs).unwrap().count(),
            1,
            "only the first log"
        );
    }

    /// NS-52: the dir of the request wins over a NICK_PROMPT_LOGS_DIR of the environment (the
    /// nick installed must never write in its prefix, nor in the checkout).
    #[test]
    fn run_render_writes_the_log_in_the_dir_of_the_request() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let proj = root.join("proj");
        let wanted = root.join("state/nick/logs/proj-1");
        let other = root.join("other");
        fs::create_dir_all(proj.join(".nick")).unwrap();
        fs::write(proj.join(".nick/nick.conf"), "JAIL_ENABLED=\"false\"\n").unwrap();
        let other_env = other.display().to_string();
        let env = [("NICK_PROMPT_LOGS_DIR", other_env.as_str())];
        let request = RenderRequest {
            kind: StageType::PoDiscussion,
            answers: vec![("--title", "Assunto de teste".into())],
            logs_dir: Some(wanted.clone()),
        };
        let rendered = run_render_with_env(&launcher_path(), &proj, &request, &env).unwrap();
        assert_eq!(
            rendered.log.parent(),
            Some(wanted.as_path()),
            "{rendered:?}"
        );
        assert!(rendered.log.is_file());
        assert!(!other.exists(), "nothing in the dir of the environment");
    }

    #[test]
    fn a_log_that_cannot_be_read_is_an_error_with_its_path() {
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("fake-agent");
        // A launcher that answers a log that does not exist.
        fs::write(&fake, "echo log=/nao/existe/po_x.md\necho status\n").unwrap();
        let request = RenderRequest {
            kind: StageType::Po,
            answers: Vec::new(),
            logs_dir: None,
        };
        let err = run_render(&fake, tmp.path(), &request).unwrap_err();
        assert!(
            err.starts_with("Não consegui ler o prompt gerado em /nao/existe/po_x.md:"),
            "{err}"
        );
        // Not UTF-8.
        let log = tmp.path().join("log.md");
        fs::write(&log, b"\xff\xfe").unwrap();
        fs::write(&fake, format!("echo log={}\n", log.display())).unwrap();
        let err = run_render(&fake, tmp.path(), &request).unwrap_err();
        assert!(err.contains(&log.display().to_string()), "{err}");
    }

    // ---- NS-39: the check of the conversation before a resume ----

    #[test]
    fn the_conversation_check_is_false_or_true_with_the_session() {
        let session = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";
        let found = format!("conversation=true\nsession={session}\n");
        assert_eq!(
            parse_has_conversation(Some(0), found.as_bytes(), b""),
            Ok(Some(session.to_string()))
        );
        // Without the final line break too.
        assert_eq!(
            parse_has_conversation(Some(0), found.trim_end().as_bytes(), b""),
            Ok(Some(session.to_string()))
        );
        assert_eq!(
            parse_has_conversation(Some(0), b"conversation=false", b""),
            Ok(None)
        );
        assert_eq!(
            parse_has_conversation(Some(0), b"conversation=false\n", b""),
            Ok(None)
        );
        // A warning on stderr does not change a success (the locale, say).
        assert_eq!(
            parse_has_conversation(Some(0), found.as_bytes(), b"aviso"),
            Ok(Some(session.to_string()))
        );
    }

    /// NS-50: anything out of the new format is refused with the message of before.
    #[test]
    fn the_conversation_check_refuses_anything_else() {
        let session = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";
        let upper = session.to_uppercase();
        let refused = [
            String::new(),
            "conversation=true\n".to_string(),
            "conversation=true".to_string(),
            "conversation=TRUE\n".to_string(),
            "conversation=true\nconversation=true\n".to_string(),
            "conversation=true\nsession=\n".to_string(),
            format!("conversation=true\nsession={upper}\n"),
            format!("conversation=true\nsession={}\n", &session[..35]),
            format!("conversation=true\nsession={session}x\n"),
            format!("conversation=true\nsession=../{}\n", &session[3..]),
            format!("conversation=true\nsession= {session}\n"),
            format!("conversation=true\nsession={session}\nmais\n"),
            format!("conversation=true\nsession={session}\n\n"),
            format!("session={session}\nconversation=true\n"),
            format!("conversation=false\nsession={session}\n"),
            "jail=true\n".to_string(),
            " conversation=true\n".to_string(),
            "conversation=".to_string(),
        ];
        for stdout in refused {
            assert_eq!(
                parse_has_conversation(Some(0), stdout.as_bytes(), b""),
                Err(UNEXPECTED_CONVERSATION_MESSAGE.to_string()),
                "{stdout:?}"
            );
        }
        assert_eq!(
            UNEXPECTED_CONVERSATION_MESSAGE,
            "O bin/nick-agent respondeu algo inesperado na verificação da conversa."
        );
    }

    #[test]
    fn a_failing_conversation_check_is_the_stderr_or_the_code() {
        assert_eq!(
            parse_has_conversation(Some(1), b"", b"Erro: x\nUso: y\n"),
            Err("Erro: x\nUso: y".to_string())
        );
        assert_eq!(
            parse_has_conversation(Some(2), b"conversation=true\n", b""),
            Err("O bin/nick-agent falhou na verificação da conversa (código 2).".to_string())
        );
        assert_eq!(
            parse_has_conversation(None, b"", b""),
            Err("O bin/nick-agent foi interrompido na verificação da conversa.".to_string())
        );
    }

    #[test]
    fn run_has_conversation_runs_the_real_launcher_in_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let proj = root.join("meu proj");
        fs::create_dir_all(&proj).unwrap();
        let config = root.join("cfg");
        let config_env = config.display().to_string();
        let env = [("CLAUDE_CONFIG_DIR", config_env.as_str())];
        let session = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";
        assert_eq!(
            run_has_conversation_with_env(&launcher_path(), &proj, session, &env),
            Ok(None),
            "no config is needed"
        );
        let dir = config.join("projects").join(
            proj.display()
                .to_string()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>(),
        );
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{session}.jsonl")), "{}\n").unwrap();
        assert_eq!(
            run_has_conversation_with_env(&launcher_path(), &proj, session, &env),
            Ok(Some(session.to_string()))
        );
        // NS-50: the chain session → b → c, in the real format of the record.
        let next = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a61";
        let last = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a62";
        let record = |from: &str, to: &str| {
            format!(
                "{{\"type\":\"continued-in\",\"timestamp\":\"2026-11-21T14:41:33.908Z\",\
                 \"sessionId\":\"{from}\",\"continuedInSessionId\":\"{to}\"}}\n"
            )
        };
        fs::write(dir.join(format!("{session}.jsonl")), record(session, next)).unwrap();
        fs::write(dir.join(format!("{next}.jsonl")), record(next, last)).unwrap();
        fs::write(dir.join(format!("{last}.jsonl")), "{}\n").unwrap();
        assert_eq!(
            run_has_conversation_with_env(&launcher_path(), &proj, session, &env),
            Ok(Some(last.to_string()))
        );
        assert_eq!(
            fs::read_dir(&proj).unwrap().count(),
            0,
            "nothing written in the project"
        );
        let err = run_has_conversation_with_env(&launcher_path(), &proj, "", &env).unwrap_err();
        assert!(err.starts_with("Erro: "), "{err}");
    }

    /// NS-40: the resume of an agent of an epic gives `--epic-id` in the place of `--ticket-id`;
    /// the one of a ticket is the argv of the NS-39.
    #[test]
    fn the_args_of_a_resume_name_the_ticket_or_the_epic() {
        let args = |holder_key| {
            Launch::Resume {
                stage: Stage::TechLeader,
                opened_key: Some("E-1"),
                holder_key,
                jail_off: false,
            }
            .args("s-1", "p · Tech Leader · E-1")
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect::<Vec<_>>()
        };
        let head = [
            "--resume",
            "s-1",
            "--name",
            "p · Tech Leader · E-1",
            "--stage",
            "tech_leader",
            "--opened-id",
            "E-1",
        ];
        let mut ticket = head.to_vec();
        ticket.extend(["--ticket-id", "NS-9"]);
        assert_eq!(args(HolderKey::Ticket("NS-9")), ticket);
        let mut epic = head.to_vec();
        epic.extend(["--epic-id", "E-2"]);
        assert_eq!(args(HolderKey::Epic("E-2")), epic);
    }

    /// NS-57: `jail_off` adds `--no-jail`, once and at the end; without it, the argv of before.
    #[test]
    fn the_args_of_a_resume_out_of_the_jail_end_with_no_jail() {
        let args = |jail_off| {
            Launch::Resume {
                stage: Stage::Development,
                opened_key: None,
                holder_key: HolderKey::Ticket("NS-9"),
                jail_off,
            }
            .args("s-1", "p · Dev · NS-9")
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect::<Vec<_>>()
        };
        let today = [
            "--resume",
            "s-1",
            "--name",
            "p · Dev · NS-9",
            "--stage",
            "development",
            "--ticket-id",
            "NS-9",
        ];
        assert_eq!(args(false), today);
        let mut off = today.to_vec();
        off.push("--no-jail");
        assert_eq!(args(true), off);
        assert_eq!(
            args(true).iter().filter(|arg| *arg == "--no-jail").count(),
            1
        );
    }

    // ---- NS-62: the check of a session linked from out of the nick ----

    const LINKED: &str = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";

    #[test]
    fn the_link_check_reads_each_answer() {
        assert_eq!(
            parse_link_check(Some(0), b"link=missing\n", b""),
            Ok(LinkCheck::Missing)
        );
        assert_eq!(
            parse_link_check(Some(0), b"link=unknown-cwd", b""),
            Ok(LinkCheck::UnknownCwd)
        );
        assert_eq!(
            parse_link_check(
                Some(0),
                "link=other-cwd\ncwd=/x/meu app é\n".as_bytes(),
                b""
            ),
            Ok(LinkCheck::OtherCwd("/x/meu app é".to_string()))
        );
        let ok = format!("link=ok\nsession={LINKED}\nage=119\n");
        let ready = Ok(LinkCheck::Ready {
            latest: LINKED.to_string(),
            age: 119,
        });
        assert_eq!(parse_link_check(Some(0), ok.as_bytes(), b""), ready);
        // Without the final line break, and with a warning on stderr (the locale, say).
        assert_eq!(
            parse_link_check(Some(0), ok.trim_end().as_bytes(), b"aviso"),
            ready
        );
        let zero = format!("link=ok\nsession={LINKED}\nage=0\n");
        assert_eq!(
            parse_link_check(Some(0), zero.as_bytes(), b""),
            Ok(LinkCheck::Ready {
                latest: LINKED.to_string(),
                age: 0
            })
        );
    }

    #[test]
    fn the_link_check_refuses_anything_else() {
        let upper = LINKED.to_uppercase();
        let refused = [
            String::new(),
            "\n".to_string(),
            "link=missing\n\n".to_string(),
            "link=missing\nlink=missing\n".to_string(),
            "link=MISSING\n".to_string(),
            " link=missing\n".to_string(),
            "link=other-cwd\n".to_string(),
            "link=other-cwd\ncwd=\n".to_string(),
            "link=other-cwd\nsession=/x\n".to_string(),
            "cwd=/x\nlink=other-cwd\n".to_string(),
            "link=other-cwd\ncwd=/x\nmais\n".to_string(),
            "link=unknown-cwd\ncwd=/x\n".to_string(),
            "link=ok\n".to_string(),
            format!("link=ok\nsession={LINKED}\n"),
            format!("link=ok\nage=1\nsession={LINKED}\n"),
            format!("session={LINKED}\nlink=ok\nage=1\n"),
            format!("link=ok\nsession={upper}\nage=1\n"),
            format!("link=ok\nsession={}\nage=1\n", &LINKED[..35]),
            format!("link=ok\nsession=../{}\nage=1\n", &LINKED[3..]),
            "link=ok\nsession=\nage=1\n".to_string(),
            format!("link=ok\nsession={LINKED}\nage=\n"),
            format!("link=ok\nsession={LINKED}\nage=-1\n"),
            format!("link=ok\nsession={LINKED}\nage=+1\n"),
            format!("link=ok\nsession={LINKED}\nage= 1\n"),
            format!("link=ok\nsession={LINKED}\nage=1x\n"),
            format!("link=ok\nsession={LINKED}\nage=1.5\n"),
            format!("link=ok\nsession={LINKED}\nage=99999999999999999999999\n"),
            format!("link=ok\nsession={LINKED}\nage=1\nmais\n"),
            "conversation=true\n".to_string(),
        ];
        for stdout in refused {
            assert_eq!(
                parse_link_check(Some(0), stdout.as_bytes(), b""),
                Err(UNEXPECTED_LINK_MESSAGE.to_string()),
                "{stdout:?}"
            );
        }
        assert_eq!(
            UNEXPECTED_LINK_MESSAGE,
            "O bin/nick-agent respondeu algo inesperado na verificação do vínculo."
        );
    }

    #[test]
    fn a_failing_link_check_is_the_stderr_or_the_code() {
        assert_eq!(
            parse_link_check(Some(1), b"", b"Erro: x\nUso: y\n"),
            Err("Erro: x\nUso: y".to_string())
        );
        assert_eq!(
            parse_link_check(Some(2), b"link=missing\n", b""),
            Err("O bin/nick-agent falhou na verificação do vínculo (código 2).".to_string())
        );
        assert_eq!(
            parse_link_check(None, b"", b""),
            Err("O bin/nick-agent foi interrompido na verificação do vínculo.".to_string())
        );
    }

    /// The real launcher, with a temporary CLAUDE_CONFIG_DIR and the conversation in the real
    /// format (D5): ok, missing and the other cwd of a folder shared by `meu_app` and `meu-app`.
    #[test]
    fn run_link_check_runs_the_real_launcher_in_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let proj = root.join("meu-app");
        let other = root.join("meu_app");
        fs::create_dir_all(&proj).unwrap();
        fs::create_dir_all(&other).unwrap();
        let config = root.join("cfg");
        let config_env = config.display().to_string();
        let env = [("CLAUDE_CONFIG_DIR", config_env.as_str())];
        let run = |dir: &Path| run_link_check_with_env(&launcher_path(), dir, LINKED, &env);
        assert_eq!(run(&proj), Ok(LinkCheck::Missing), "no config is needed");
        let folder = |dir: &Path| {
            config.join("projects").join(
                dir.display()
                    .to_string()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect::<String>(),
            )
        };
        assert_eq!(folder(&proj), folder(&other), "the same folder of claude");
        fs::create_dir_all(folder(&proj)).unwrap();
        let record = |cwd: &Path| {
            format!(
                "{{\"type\":\"mode\",\"mode\":\"normal\",\"sessionId\":\"{LINKED}\"}}\n\
                 {{\"parentUuid\":null,\"type\":\"user\",\"message\":{{\"role\":\"user\",\
                 \"content\":\"oi\"}},\"cwd\":\"{}\",\"sessionId\":\"{LINKED}\"}}\n",
                cwd.display()
            )
        };
        let file = folder(&proj).join(format!("{LINKED}.jsonl"));
        fs::write(&file, record(&other)).unwrap();
        assert_eq!(
            run(&proj),
            Ok(LinkCheck::OtherCwd(other.display().to_string()))
        );
        fs::write(&file, record(&proj)).unwrap();
        let Ok(LinkCheck::Ready { latest, age }) = run(&proj) else {
            panic!("{:?}", run(&proj));
        };
        assert_eq!(latest, LINKED);
        assert!(age < 60, "{age}");
        assert_eq!(
            fs::read_dir(&proj).unwrap().count(),
            0,
            "nothing written in the project"
        );
        let err = run_link_check_with_env(&launcher_path(), &proj, "X", &env).unwrap_err();
        assert!(err.starts_with("Erro: "), "{err}");
    }
}
