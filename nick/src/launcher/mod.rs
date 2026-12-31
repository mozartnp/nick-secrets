//! The launcher of the agents (NS-81, the R5 of the epic NS-76, in the place of the old
//! bin/nick-agent of bash): the only place of the crate that builds and runs the command of an
//! agent. It joins the pieces in the order of the old script — the config of the project
//! (config.rs), the jail (src/jail/), the prompt (prompt.rs) and the rules of claude
//! (src/claude/) — and gives typed values, in the process of the nick: no text protocol, no
//! bridge.
//!
//! Nothing here reads nor changes the cwd of the process: the nick has several projects open, so
//! every function gets the project as a parameter. Where the bash used `$PWD` or `pwd -P`, this
//! module uses the physical path of the project (`std::fs::canonicalize`): the nick started the
//! bash with the cwd at the project and no matching PWD, so its `$PWD` was the `getcwd()`.
//!
//! What it reads from the environment of the nick (the jail's HOME, PLAYWRIGHT_BROWSERS_PATH,
//! TMPDIR and PATH, the folder of claude) comes in a `Host`, so the tests never depend on the
//! machine.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;

mod prompt_log;

use crate::agents::Engine;
use crate::checks::{self, Check, JailPolicy, Suite};
use crate::claude;
use crate::codex::{self, index};
use crate::config::{self, Legacy};
use crate::docs;
use crate::jail;
use crate::launch::{
    HolderKey, Launch, LinkCheck, Precheck, RenderRequest, Rendered, is_session_id,
};
use crate::prompt;
use crate::stages::{Rule, StageType};
use crate::tickets;

/// What the launcher reads from the environment of the nick (the bash inherited it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// HOME, PLAYWRIGHT_BROWSERS_PATH and TMPDIR, for the options and the check of the jail.
    pub jail: jail::Env,
    /// The PATH where ai-jail is looked for, and the os-release of the requirements.
    pub probe: jail::Probe,
    /// CLAUDE_CONFIG_DIR (empty counts as missing, `${CLAUDE_CONFIG_DIR:-...}`).
    pub claude_config_dir: Option<OsString>,
    /// HOME, for the folder of claude when CLAUDE_CONFIG_DIR is missing, and of codex when
    /// CODEX_HOME is missing (NS-70).
    pub home: Option<OsString>,
    /// CODEX_HOME (NS-70; empty counts as missing, `${CODEX_HOME:-...}`): where the rules of a
    /// Codex agent go out of the jail (`codex::rules_target`).
    pub codex_home: Option<OsString>,
    /// The folder of the nick where the rules of a Codex agent go with the jail, mapped read-only
    /// over the `~/.codex/rules` of the jail (NS-70): `<state dir of the nick>/codex/rules`
    /// (`paths::state_dir`, the one of the database). None when the state dir is unknown.
    pub codex_rules_dir: Option<PathBuf>,
}

impl Host {
    /// The environment of this process.
    pub fn from_process() -> Host {
        Host {
            jail: jail::Env::from_process(),
            probe: jail::Probe::from_process(),
            claude_config_dir: std::env::var_os("CLAUDE_CONFIG_DIR"),
            home: std::env::var_os("HOME"),
            codex_home: std::env::var_os("CODEX_HOME"),
            codex_rules_dir: crate::paths::state_dir(
                std::env::var_os("XDG_STATE_HOME").as_deref(),
                std::env::var_os("HOME").as_deref(),
            )
            .ok()
            .map(|dir| dir.join("codex").join("rules")),
        }
    }
}

#[cfg(test)]
impl Host {
    /// The host of this process with the PATH where the jail is looked for (ai-jail and bwrap)
    /// set to `path`: the tests of other modules point it at the fakes, as the PATH of the
    /// command of the agent.
    pub(crate) fn with_probe_path(mut self, path: impl Into<OsString>) -> Host {
        self.probe.path = Some(path.into());
        self
    }
}

/// The physical path of `project` (the `pwd -P`, and the `$PWD`, of the old bash).
fn physical(project: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(project).map_err(|err| {
        format!(
            "Erro: não consegui abrir o projeto {}: {err}.",
            project.display()
        )
    })
}

/// What the bash wrote on stderr until it stopped: the text of an error (the whole stderr, with
/// the final line breaks and spaces trimmed, as `launch::parse_check` read it).
fn failure(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr).trim_end().to_string()
}

/// The values of the keys of a config (an absent key is empty, as the globals the old script
/// started empty).
#[derive(Debug, Clone, Default)]
struct Values(Vec<(&'static str, Vec<u8>)>);

impl Values {
    fn get(&self, key: &str) -> &[u8] {
        self.0
            .iter()
            .rev()
            .find(|(name, _)| *name == key)
            .map_or(&[], |(_, value)| value.as_slice())
    }

    fn is_true(&self, key: &str) -> bool {
        self.get(key) == b"true"
    }
}

/// The config of `dir` (physical), as `load_config` of the old script: the old .nick.conf, the
/// config of the project (NS-82, D2: the message points at the config of the project in the nick,
/// since bin/nick-init is gone) and its reading. The warnings go to `stderr`; an error too, and
/// then `Err` with the whole stderr.
fn load_config(dir: &Path, stderr: &mut Vec<u8>) -> Result<Values, String> {
    Ok(read_config(dir, stderr)?.1)
}

/// `AAAAMMDD_HHMMSS` of `secs` in the local time of the process (`prompt_log::stamp`, the name
/// of the logs of the prompt): the clock of the controlled repetition (NS-105).
pub fn local_stamp(secs: i64) -> String {
    prompt_log::stamp(secs)
}

/// The bytes of the config of `project` (`read_config`, the old .nick.conf refused as in a
/// launch): what the controlled repetition (NS-105) writes as the `.nick/nick.conf` of its
/// temporary repository, so the config is still read only here.
pub fn config_bytes(project: &Path) -> Result<Vec<u8>, String> {
    let dir = physical(project)?;
    Ok(read_config(&dir, &mut Vec::new())?.0)
}

/// The jail of `project` for the summary of a round of the controlled repetition (NS-105):
/// whether it is on and its status line (`jail::status_line`, without color), with the
/// requirements of the jail checked as in a launch (`load_and_check`), so a round that could not
/// run stops before the confirmation.
pub fn jail_status(project: &Path, host: &Host) -> Result<(bool, String), String> {
    let dir = physical(project)?;
    let checked = load_and_check(&dir, host, &mut Vec::new())?;
    let enabled = checked.values.get("JAIL_ENABLED");
    let status = jail::status_line(
        enabled,
        checked.values.get("JAIL_CLIPBOARD"),
        checked.landlock.as_bytes(),
        false,
    );
    Ok((
        enabled == b"true",
        String::from_utf8_lossy(&status).trim_end().to_string(),
    ))
}

/// `load_config` with the bytes of the file read too.
fn read_config(dir: &Path, stderr: &mut Vec<u8>) -> Result<(Vec<u8>, Values), String> {
    match config::legacy_check(dir.as_os_str(), Path::exists) {
        Legacy::Silent => {}
        Legacy::Warning(message) => stderr.extend_from_slice(&message),
        Legacy::Error(message) => {
            stderr.extend_from_slice(&message);
            return Err(failure(stderr));
        }
    }
    let file = config_file(dir);
    if !file.is_file() {
        stderr.extend_from_slice(
            b"Erro: n\xc3\xa3o h\xc3\xa1 configura\xc3\xa7\xc3\xa3o do projeto em ",
        );
        stderr.extend_from_slice(file.as_os_str().as_bytes());
        stderr.extend_from_slice(". Crie-a pelo nick, na configuração do projeto.\n".as_bytes());
        return Err(failure(stderr));
    }
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(err) => {
            stderr.extend_from_slice(b"Erro: n\xc3\xa3o consegui ler ");
            stderr.extend_from_slice(file.as_os_str().as_bytes());
            stderr.extend_from_slice(format!(": {err}.\n").as_bytes());
            return Err(failure(stderr));
        }
    };
    let loaded = config::load(file.as_os_str().as_bytes(), &bytes);
    stderr.extend_from_slice(&loaded.warnings);
    Ok((bytes, Values(loaded.values)))
}

/// `<dir>/.nick/nick.conf` (the `config_cwd_file` of bash).
fn config_file(dir: &Path) -> PathBuf {
    dir.join(config::CWD_FILE_NAME)
}

/// What `load_and_check` of the old script left: the config, the extra hosts of the jail (the
/// MCPs and `JAIL_ALLOW_HOSTS`) and the Landlock state of the check.
struct Checked {
    values: Values,
    hosts: Vec<u8>,
    landlock: String,
}

/// `load_and_check` of the old script: `load_config`, the hosts of the jail and its check (the
/// config of the project is always the team's shared one). Any failure is `Err` with the whole
/// stderr (the warnings before it included).
fn load_and_check(dir: &Path, host: &Host, stderr: &mut Vec<u8>) -> Result<Checked, String> {
    let values = load_config(dir, stderr)?;
    check_values(dir, host, stderr, values)
}

fn check_values(
    dir: &Path,
    host: &Host,
    stderr: &mut Vec<u8>,
    values: Values,
) -> Result<Checked, String> {
    let mut hosts = jail::mcp_hosts(values.get("JIRA_ENABLED"), values.get("SENTRY_ENABLED"));
    hosts.push(b' ');
    hosts.extend_from_slice(values.get("JAIL_ALLOW_HOSTS"));
    let conf = config_file(dir);
    let input = jail::CheckInput {
        enabled: values.get("JAIL_ENABLED"),
        clipboard: values.get("JAIL_CLIPBOARD"),
        hosts: &hosts,
        ports: values.get("JAIL_FORWARD_PORTS"),
        conf_path: conf.as_os_str().as_bytes(),
        shared: b"true",
    };
    match jail::check(&input, &host.jail, &host.probe) {
        Ok(landlock) => Ok(Checked {
            values,
            hosts,
            landlock,
        }),
        Err(message) => {
            stderr.extend_from_slice(&message);
            Err(failure(stderr))
        }
    }
}

/// How long the nick waits for the requirements of the jail when it opens (NS-75, review): they
/// run `ai-jail --version`, and an ai-jail that hangs must not hold the nick on an empty screen.
pub const JAIL_REQUIREMENTS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// What the jail needs on this machine (the `--jail-requirements` of the old script, NS-75), line
/// by line, for the status bar (deps.rs), with the `--version` of ai-jail run by
/// `run_with_time_limit`: `None` past `JAIL_REQUIREMENTS_TIMEOUT` (the bar keeps the text of the
/// `Unknown`). Needs no project, reads no config and writes nothing.
pub fn jail_requirements() -> Option<Vec<String>> {
    requirements_lines(
        jail::Probe::from_process()
            .requirements_with(&|command| run_with_time_limit(command, JAIL_REQUIREMENTS_TIMEOUT)),
    )
}

/// The lines of the requirements: UTF-8 with some text, otherwise `None` (as the
/// `parse_jail_requirements` of launch.rs read the old script).
fn requirements_lines(text: Option<Vec<u8>>) -> Option<Vec<String>> {
    let text = String::from_utf8(text?).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    Some(text.lines().map(str::to_string).collect())
}

/// The runner of the `--version` of the requirements (NS-81, decision C4: given to
/// `jail::Probe::requirements_with`, so src/jail/ never changes the process group of a child):
/// `command` runs in a process group of its own, with its stdout captured; past `timeout` the
/// whole group gets SIGKILL, is reaped, and the answer is `None`. Its output is a line or two, far
/// below the size of a pipe, so it is read only after the exit (the loop of the old
/// `run_jail_requirements_with_env` of launch.rs).
fn run_with_time_limit(
    mut command: std::process::Command,
    timeout: std::time::Duration,
) -> Option<std::io::Result<std::process::Output>> {
    use std::os::unix::process::CommandExt;
    command
        .process_group(0)
        .stdout(std::process::Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => return Some(Err(err)),
    };
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Some(child.wait_with_output()),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => {
                let group = nix::unistd::Pid::from_raw(child.id() as i32);
                let _ = nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL);
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// The JIRA_URL of a config, when it is UTF-8 and not empty (the links of the panel).
fn jira_url_of(values: &Values) -> Option<String> {
    String::from_utf8(values.get("JIRA_URL").to_vec())
        .ok()
        .filter(|url| !url.is_empty())
}

/// The check before an agent opens (the `--check` of the old script): the config and the jail of
/// `project`, writing nothing. `Ok` with the effective values (`true` only with `"true"`
/// exactly), the JIRA_URL and the warnings of the config; `Err` with the message (the warnings
/// before it included).
pub fn check(project: &Path, host: &Host) -> Result<Precheck, String> {
    let dir = physical(project)?;
    let mut stderr = Vec::new();
    let checked = load_and_check(&dir, host, &mut stderr)?;
    let warning = failure(&stderr);
    Ok(Precheck {
        jail: checked.values.is_true("JAIL_ENABLED"),
        jira: checked.values.is_true("JIRA_ENABLED"),
        sentry: checked.values.is_true("SENTRY_ENABLED"),
        jira_url: jira_url_of(&checked.values),
        warning: (!warning.trim().is_empty()).then_some(warning),
    })
}

/// The JIRA_URL of `project` (the `--jira-url` of the old script, NS-53): only the config,
/// without the jail, so a broken jail never hides the links. Any failure, an empty value or one
/// that is not UTF-8 is `None`: the real error shows up in the check of the `g`. Since the NS-82
/// the TUI takes it from `project_config` (with the missing keys); this one stays as the
/// `jira_url` field of it, so the tests of the NS-53 below prove the same as before.
pub fn jira_url(project: &Path) -> Option<String> {
    project_config(project).ok()?.jira_url
}

/// The config of a project for the TUI (NS-82), which never reads it itself: its bytes and values
/// (the form of Edit), the keys it lacks (the red warning to update it) and the JIRA_URL (NS-53),
/// by the reading of the check without the jail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectConfig {
    pub bytes: Vec<u8>,
    /// Each key that got a value, as `config::Loaded::values`.
    pub values: Vec<(&'static str, Vec<u8>)>,
    /// The keys of the registry the file lacks (`config::locate`), in its order.
    pub missing: Vec<&'static str>,
    pub jira_url: Option<String>,
}

/// The `ProjectConfig` of `project` (resolved to the physical path), only the config, without the
/// jail: `Err` with the message of the check (no config, only the old file, unreadable).
pub fn project_config(project: &Path) -> Result<ProjectConfig, String> {
    let dir = physical(project)?;
    let (bytes, values) = read_config(&dir, &mut Vec::new())?;
    Ok(ProjectConfig {
        missing: config::locate(&bytes).missing,
        jira_url: jira_url_of(&values),
        values: values.0,
        bytes,
    })
}

/// The folder of claude: `${CLAUDE_CONFIG_DIR:-$HOME/.claude}` (an empty value counts as missing;
/// an empty HOME gives `/.claude`, as in bash). Without both, the old script stopped on its
/// `set -u`; here, an error.
pub(crate) fn claude_config_dir(host: &Host) -> Result<OsString, String> {
    if let Some(dir) = host
        .claude_config_dir
        .as_ref()
        .filter(|dir| !dir.is_empty())
    {
        return Ok(dir.clone());
    }
    match &host.home {
        Some(home) => {
            let mut dir = home.clone();
            dir.push("/.claude");
            Ok(dir)
        }
        None => Err(
            "Erro: não sei onde fica a pasta do claude: nem o CLAUDE_CONFIG_DIR nem o HOME estão \
             definidos."
                .to_string(),
        ),
    }
}

pub(crate) fn codex_index(host: &Host) -> Result<PathBuf, String> {
    let home = host.home.as_deref();
    let fallback = || codex::home_dir(None, home);
    let primary = codex::home_dir(host.codex_home.as_deref(), home)
        .or_else(|error| fallback().map_err(|_| error))?
        .join(index::INDEX_FILE);
    if !matches!(primary.try_exists(), Ok(false)) {
        return Ok(primary);
    }
    if let Ok(fallback) = fallback().map(|home| home.join(index::INDEX_FILE))
        && fallback != primary
        && !matches!(fallback.try_exists(), Ok(false))
    {
        return Ok(fallback);
    }
    Ok(primary)
}

pub fn codex_session(
    project: &Path,
    session_id: &str,
    host: &Host,
) -> Result<crate::launch::CodexLookup, String> {
    let project = physical(project)?;
    let path = codex_index(host)?;
    let result = index::find_by_marker(
        &path,
        &codex::marker(session_id),
        project.as_os_str().as_bytes(),
    );
    Ok(crate::launch::CodexLookup { path, result })
}

fn validate_codex_session(session: &str) -> Result<(), String> {
    if !is_session_id(session.as_bytes()) {
        return Err(format!(
            "Erro: a sessão do codex '{}' não é um UUID.",
            crate::paths::printable(session)
        ));
    }
    Ok(())
}

fn codex_thread(host: &Host, session: &str) -> Result<Option<index::Thread>, String> {
    validate_codex_session(session)?;
    index::thread(&codex_index(host)?, session)
}

/// Whether claude keeps the conversation `session` of a session run with the cwd at `project`
/// (the `--has-conversation` of the old script, NS-39): `None` when its file is gone, or the last
/// session of its chain (NS-50: the `continued-in` records). Needs no config and writes nothing.
pub fn has_conversation(
    project: &Path,
    session: &str,
    engine: Engine,
    host: &Host,
) -> Result<Option<String>, String> {
    if engine == Engine::Codex {
        let dir = physical(project)?;
        let found = codex_thread(host, session)?.is_some_and(|thread| {
            thread.cwd.as_deref() == Some(dir.as_os_str().as_bytes())
                && thread.rollout.is_some_and(|path| path.is_file())
        });
        return Ok(found.then(|| session.to_owned()));
    }
    if session.is_empty() {
        return Err(
            "Erro: informe o --has-conversation <uuid> (não vazio), sem outros argumentos."
                .to_string(),
        );
    }
    let config_dir = claude_config_dir(host)?;
    let dir = physical(project)?;
    let session = OsStr::new(session);
    if !claude::conversation_file(&config_dir, dir.as_os_str(), session).is_file() {
        return Ok(None);
    }
    let latest = claude::conversation_latest(&config_dir, dir.as_os_str(), session);
    Ok(Some(latest.to_string_lossy().into_owned()))
}

/// Whether the conversation `session` of a claude opened out of the nick can be linked to an
/// agent of `project` (the `--link-check` of the old script, NS-62): its file in the folder of
/// claude of the project, the cwd written in it compared byte by byte with the physical path,
/// and, when it is this project, the last session of its chain and how long ago its file changed
/// (the `stat` of the link itself, as `stat -c %Y`; 0 when in the future). `session` must be a
/// lowercase UUID (it becomes a file name). Needs no config and writes nothing.
pub fn link_check(
    project: &Path,
    session: &str,
    engine: Engine,
    host: &Host,
) -> Result<LinkCheck, String> {
    if engine == Engine::Codex {
        let dir = physical(project)?;
        let Some(thread) = codex_thread(host, session)? else {
            return Ok(LinkCheck::Missing);
        };
        let Some(file) = thread.rollout.filter(|path| path.is_file()) else {
            return Ok(LinkCheck::Missing);
        };
        let Some(cwd) = thread.cwd.filter(|cwd| !cwd.is_empty()) else {
            return Ok(LinkCheck::UnknownCwd);
        };
        if cwd != dir.as_os_str().as_bytes() {
            return Ok(LinkCheck::OtherCwd(
                String::from_utf8_lossy(&cwd).into_owned(),
            ));
        }
        return Ok(LinkCheck::Ready {
            latest: session.to_owned(),
            age: conversation_age(&file)?,
        });
    }
    if !is_session_id(session.as_bytes()) {
        return Err(
            "Erro: informe o --link-check <uuid> (um UUID minúsculo), sem outros argumentos."
                .to_string(),
        );
    }
    let config_dir = claude_config_dir(host)?;
    let dir = physical(project)?;
    let session = OsStr::new(session);
    let file = claude::conversation_file(&config_dir, dir.as_os_str(), session);
    if !file.is_file() {
        return Ok(LinkCheck::Missing);
    }
    let cwd = match claude::conversation_cwd(&file) {
        Some(cwd) if !cwd.is_empty() => cwd,
        _ => return Ok(LinkCheck::UnknownCwd),
    };
    if cwd.as_bytes() != dir.as_os_str().as_bytes() {
        return Ok(LinkCheck::OtherCwd(cwd.to_string_lossy().into_owned()));
    }
    let latest = claude::conversation_latest(&config_dir, dir.as_os_str(), session);
    let latest_file = claude::conversation_file(&config_dir, dir.as_os_str(), &latest);
    Ok(LinkCheck::Ready {
        latest: latest.to_string_lossy().into_owned(),
        age: conversation_age(&latest_file)?,
    })
}

fn conversation_age(file: &Path) -> Result<u64, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let mtime = {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(file).map(|meta| meta.mtime())
    };
    let Ok(mtime) = mtime else {
        return Err(format!(
            "Erro: não consegui ler a data da conversa {}.",
            file.display()
        ));
    };
    Ok((now - mtime).max(0) as u64)
}

/// The six answers the old script took (`--render <type> <answers>`), whatever the type.
const ANSWER_FLAGS: [&str; 6] = [
    "--title",
    "--description",
    "--jira-id",
    "--jira-link",
    "--sentry-link",
    "--plan-path",
];

/// What `read` leaves of an answer of only spaces, tabs and line breaks: nothing.
fn blank(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\n'))
}

/// The answers of `request`, by flag, checked as `render_mode` of the old script did, before
/// anything of the project: each flag one of the six, of the type and given once; then, in the
/// order of the questions of the type (`StageType::fields`, the `type_answers` of bash), a
/// required one or the ID not blank, a long text not empty and the ID by the rule of the nick
/// (`tickets::jira_id_valid`). At least one `AnyOf` answer must be nonblank. The first refusal
/// keeps the first line of the old message.
fn render_answers(request: &RenderRequest) -> Result<Vec<(&'static str, &str)>, String> {
    let kind = request.kind;
    let fields = kind.fields();
    let mut given: Vec<(&'static str, &str)> = Vec::new();
    for (flag, value) in &request.answers {
        if !ANSWER_FLAGS.contains(flag) {
            return Err(format!("Erro: argumento desconhecido: '{flag}'"));
        }
        if !fields.iter().any(|field| field.flag == *flag) {
            return Err(format!(
                "Erro: a resposta {flag} não pertence ao tipo '{}'.",
                kind.key()
            ));
        }
        if given.iter().any(|(seen, _)| seen == flag) {
            return Err(format!("Erro: a resposta {flag} foi repetida."));
        }
        given.push((flag, value.as_str()));
    }
    for field in fields {
        let value = given
            .iter()
            .find(|(flag, _)| *flag == field.flag)
            .map_or("", |(_, value)| value);
        let missing = match field.rule {
            Rule::Required | Rule::JiraId => blank(value).then(|| field.flag.to_owned()),
            Rule::Text => value.is_empty().then(|| field.flag.to_owned()),
            Rule::AnyOf => {
                let flags: Vec<_> = fields
                    .iter()
                    .filter(|f| f.rule == Rule::AnyOf)
                    .map(|f| f.flag)
                    .collect();
                (!given
                    .iter()
                    .any(|(flag, v)| flags.contains(flag) && !blank(v)))
                .then(|| flags.join(" ou "))
            }
            Rule::Optional | Rule::Plan => None,
        };
        if let Some(flags) = missing {
            return Err(format!(
                "Erro: falta a resposta {flags} do tipo '{}'.",
                kind.key()
            ));
        }
        if field.rule == Rule::JiraId && !tickets::jira_id_valid(value) {
            return Err(format!("Erro: {}", tickets::INVALID_ID_MESSAGE));
        }
    }
    Ok(given)
}

/// Whether the project offers `kind` (`type_available` of the old script, the menu of
/// `choose_type`): the types of Jira only with `JIRA_ENABLED="true"`, the one of Sentry only with
/// `SENTRY_ENABLED="true"`.
fn type_available(kind: StageType, values: &Values) -> bool {
    kind.offered(
        values.is_true("JIRA_ENABLED"),
        values.is_true("SENTRY_ENABLED"),
    )
}

/// The prompt of a form (the `--render` of the old script, NS-35): the answers checked first
/// (`render_answers`: an invalid ID never reads the config), then the config and the jail of
/// `project` (`load_and_check`), the type offered by the project, the plan and the review of
/// Development and Review (`.nick/docs/<ID>/plan.md` when none is given, with the warnings of a
/// plan in the old place, `prompt::legacy_plan_warnings` of the physical project), and the prompt
/// of `prompt::render` written, as bytes, into `<logs_dir>/<type>_<AAAAMMDD_HHMMSS>.md` (the dir
/// of the request, absolute, created when missing; the local time). Nothing is written in the
/// project. `Ok` with the log and its content (read back for the preview), the status line of the
/// jail (no color) and the warnings (of the config and of the old plans); `Err` with the message.
pub fn render(project: &Path, request: &RenderRequest, host: &Host) -> Result<Rendered, String> {
    let kind = request.kind;
    let given = render_answers(request)?;
    let answer = |flag: &str| -> Vec<u8> {
        given
            .iter()
            .find(|(seen, _)| *seen == flag)
            .map_or(Vec::new(), |(_, value)| value.as_bytes().to_vec())
    };
    let dir = physical(project)?;
    let mut stderr = Vec::new();
    let checked = load_and_check(&dir, host, &mut stderr)?;
    if !type_available(kind, &checked.values) {
        stderr.extend_from_slice(
            format!(
                "Erro: o tipo '{}' não está disponível neste projeto.\n",
                kind.key()
            )
            .as_bytes(),
        );
        return Err(failure(&stderr));
    }
    let jira_id = answer("--jira-id");
    let mut plan_path = answer("--plan-path");
    let mut review_path = Vec::new();
    if matches!(kind, StageType::Development | StageType::Review) {
        stderr.extend_from_slice(&prompt::legacy_plan_warnings(&dir, &jira_id));
        let id = String::from_utf8_lossy(&jira_id);
        if plan_path.is_empty() {
            plan_path = docs::plan_path(&id).into_bytes();
        }
        if kind == StageType::Review {
            review_path = docs::review_path(&id).into_bytes();
        }
    }
    let logs_dir = prompt::logs_dir(request.logs_dir.as_deref().map(Path::as_os_str))?;
    let values = &checked.values;
    let prompt = prompt::render_with(
        request
            .template
            .as_deref()
            .unwrap_or_else(|| prompt::template(kind)),
        &prompt::Answers {
            title: answer("--title"),
            description: answer("--description"),
            jira_id,
            jira_link: answer("--jira-link"),
            sentry_link: answer("--sentry-link"),
            plan_path,
            review_path,
            checks_summary: request.checks.clone(),
            giveback: request.giveback.clone(),
        },
        &prompt::Flags {
            stack_description: values.get("STACK_DESCRIPTION").to_vec(),
            sentry_enabled: values.get("SENTRY_ENABLED").to_vec(),
            permission_enabled: values.get("PERMISSION_ENABLED").to_vec(),
            production_enabled: values.get("PRODUCTION_ENABLED").to_vec(),
            tdd_enabled: values.get("TDD_ENABLED").to_vec(),
        },
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let log = prompt_log::write(&logs_dir, kind.key(), now, &prompt).map_err(|message| {
        stderr.extend_from_slice(message.as_bytes());
        stderr.push(b'\n');
        failure(&stderr)
    })?;
    let status = jail::status_line(
        values.get("JAIL_ENABLED"),
        values.get("JAIL_CLIPBOARD"),
        checked.landlock.as_bytes(),
        false,
    );
    let prompt = std::fs::read_to_string(&log).map_err(|err| {
        format!(
            "Não consegui ler o prompt gerado em {}: {err}.",
            log.display()
        )
    })?;
    let warning = failure(&stderr);
    Ok(Rendered {
        log,
        prompt,
        status: String::from_utf8_lossy(&status).trim_end().to_string(),
        warning: (!warning.trim().is_empty()).then_some(warning),
    })
}

/// The command of an agent, ready for its PTY (`pty_command`), or of a check of the suite
/// (`prepare_check`): only this module builds one, so the argv of claude and of ai-jail never
/// comes from anywhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    /// NS-107, D6: mounts skipped without preventing the agent from starting.
    pub warnings: Vec<String>,
    /// The program, `ai-jail`, the engine or, since the NS-96, the one of a check of the suite
    /// (looked up in the PATH as the `exec` of bash did): a
    /// field of its own, so the PTY never needs a default one (NS-81 review: no path may fall back
    /// to claude, which would run it out of the jail).
    program: OsString,
    /// Its arguments.
    args: Vec<OsString>,
    /// The physical project: the cwd and the PWD of the agent.
    dir: PathBuf,
    /// NS-109: what changes in the environment of the program itself (`None` removes it), for a
    /// check of the suite; empty for an agent.
    env: Vec<(&'static str, Option<OsString>)>,
}

/// NS-107, D5–D6: validated mounts and warnings for this opening only.
#[derive(Default)]
struct Reads {
    mounts: Vec<jail::ReadLink>,
    warnings: Vec<String>,
}
impl Reads {
    fn validated(on: bool, dir: &Path, links: &[jail::ReadLink], host: &Host) -> Self {
        if !on {
            return Self::default();
        }
        let (mounts, warnings) = jail::read_mounts(dir, links, &host.jail);
        Self { mounts, warnings }
    }
}
impl AgentCommand {
    /// The program and its arguments.
    pub fn argv(&self) -> Vec<OsString> {
        std::iter::once(self.program.clone())
            .chain(self.args.iter().cloned())
            .collect()
    }
}

/// The checks of a resume before anything of the project (`resume_mode` of the old script): the
/// key of now (`--ticket-id` or `--epic-id`) not empty, then it and the key the agent was opened
/// with, when there is one (an empty one included), by the rule of the nick.
fn resume_ids(opened_key: Option<&str>, holder_key: HolderKey) -> Result<(), String> {
    let (holder, key) = match holder_key {
        HolderKey::Ticket(key) => ("ticket", key),
        HolderKey::Epic(key) => ("epic", key),
    };
    if key.is_empty() {
        return Err(format!("Erro: informe o --{holder}-id <id>."));
    }
    let invalid = || Err(format!("Erro: {}", tickets::INVALID_ID_MESSAGE));
    if !tickets::jira_id_valid(key) {
        return invalid();
    }
    if opened_key.is_some_and(|opened| !tickets::jira_id_valid(opened)) {
        return invalid();
    }
    Ok(())
}

/// The prompt of a launch, read as the `$(cat <file>)` of the old script: the NULs dropped and
/// every final line break; the file must be a regular file that can be read and is not empty.
fn read_prompt(file: &Path) -> Result<Vec<u8>, String> {
    let refused = || {
        format!(
            "Erro: o --prompt-file {} não é um arquivo legível e não vazio.",
            file.display()
        )
    };
    if !file.is_file() {
        return Err(refused());
    }
    match std::fs::read(file) {
        Ok(bytes) if !bytes.is_empty() => Ok(jail::command_substitution(bytes)),
        _ => Err(refused()),
    }
}

/// The launch or the resume of an agent (the old script with `--session-id ... --type
/// ... --prompt-file ...` or `--resume ...`, NS-33, NS-35, NS-39): the arguments checked first
/// (the session and the name not empty; the prompt file of a launch; the IDs of a resume), then
/// the config and the jail of `project` (`load_and_check`, with the JAIL_ENABLED of the project:
/// NS-57, `jail_off` turns the jail off only after its check, so a broken jail still fails), the
/// `.nick/` tree (C1, `docs::prepare_nick_dir`) and the argv:
/// - the notice (`--append-system-prompt`): the instruction of the NS-41, then, each after a blank
///   line, the notice of the jail (only with the jail on for this opening) and, in a resume whose
///   key changed (`opened_key` other than the key of now), the notice of the new folder;
/// - the arguments of claude (`claude::args`: the auto mode only in Development), with the session,
///   the name and the prompt last in a launch, the session and the name in a resume;
/// - with `JAIL_ENABLED="true"` exactly (and no `jail_off`), `ai-jail <jail::options> -- claude
///   ...` (the `--` ends the options of ai-jail, so no argument is ever read as one); otherwise
///   `claude ...`.
///
/// Nothing is run: the command goes to `pty_command`. `Err` with the message (the warnings of the
/// config before it included).
pub fn prepare(
    project: &Path,
    launch: Launch,
    session_id: &str,
    name: &str,
    host: &Host,
) -> Result<AgentCommand, String> {
    if session_id.is_empty() {
        let flag = claude::session_flag(matches!(launch, Launch::Resume { .. }));
        return Err(format!("Erro: informe o {flag} <uuid> (não vazio)."));
    }
    if name.is_empty() {
        let flag = claude::NAME_FLAG;
        return Err(format!("Erro: informe o {flag} <nome> (não vazio)."));
    }
    let prompt = match launch {
        Launch::New { prompt_file, .. } => Some(read_prompt(prompt_file)?),
        Launch::Resume {
            engine,
            opened_key,
            holder_key,
            ..
        } => {
            resume_ids(opened_key, holder_key)?;
            if engine == Engine::Codex {
                validate_codex_session(session_id)?;
            }
            None
        }
    };
    let dir = physical(project)?;
    let mut stderr = Vec::new();
    let checked = load_and_check(&dir, host, &mut stderr)?;
    let values = &checked.values;
    let jail_off = matches!(launch, Launch::Resume { jail_off: true, .. });
    let jail_on = values.is_true("JAIL_ENABLED") && !jail_off;
    let reads = Reads::validated(jail_on, &dir, launch.reads(), host);
    docs::prepare_nick_dir(&dir).map_err(|message| {
        stderr.extend_from_slice(message.as_bytes());
        failure(&stderr)
    })?;
    let codex = match (launch, &prompt) {
        (
            Launch::New {
                kind,
                engine: Engine::Codex,
                ..
            },
            Some(prompt),
        ) => Some(Codex {
            stage: kind.stage(),
            jail_on,
            session_id,
            session: CodexSession::New(prompt),
        }),
        (
            Launch::Resume {
                stage,
                engine: Engine::Codex,
                last_jail,
                message,
                ..
            },
            _,
        ) => Some(Codex {
            stage,
            jail_on,
            session_id,
            session: CodexSession::Resume {
                last_jail,
                id_notice: resume_id_notice(launch),
                message,
            },
        }),
        _ => None,
    };
    if let Some(codex) = codex {
        return prepare_codex(launch.variant(), dir, &codex, reads, &checked, host).map_err(
            |message| {
                stderr.extend_from_slice(message.as_bytes());
                failure(&stderr)
            },
        );
    }
    let mut notice = claude_notice(&checked, host, jail_on, &reads.mounts);
    let stage = match launch {
        Launch::New { kind, .. } => kind.stage(),
        Launch::Resume { stage, .. } => stage,
    };
    let session = match prompt {
        Some(prompt) => claude::Session::New {
            id: session_id,
            prompt: OsString::from_vec(prompt),
        },
        None => claude::Session::Resume {
            id: session_id,
            message: match launch {
                Launch::Resume { message, .. } => {
                    message.map(|message| OsString::from_vec(message.to_vec()))
                }
                Launch::New { .. } => None,
            },
        },
    };
    if let Some(id_notice) = resume_id_notice(launch) {
        notice.extend_from_slice(b"\n\n");
        notice.extend_from_slice(&id_notice);
    }
    let claude_args = claude::args(
        stage,
        OsStr::from_bytes(&notice),
        session,
        name,
        Some(&docs::quota_path(&dir, session_id)),
        launch.variant(),
    );
    Ok(agent_command(
        &checked,
        host,
        reads,
        jail_on.then(Vec::new),
        "claude",
        claude_args,
        dir,
    ))
}

/// The notice of a Claude agent (`--append-system-prompt`): the instruction of the NS-41 and,
/// with the jail on, after a blank line, the notice of the jail.
fn claude_notice(
    checked: &Checked,
    host: &Host,
    jail_on: bool,
    reads: &[jail::ReadLink],
) -> Vec<u8> {
    let mut notice = claude::permission_notice()
        .trim_end_matches('\n')
        .as_bytes()
        .to_vec();
    if jail_on {
        let jail_notice = jail::agent_notice(
            Engine::Claude,
            &checked.hosts,
            checked.values.get("JAIL_FORWARD_PORTS"),
            reads,
            &host.jail,
        );
        notice.extend_from_slice(b"\n\n");
        notice.extend_from_slice(&jail::command_substitution(jail_notice));
    }
    notice
}

/// The suite before the Review of `project` (NS-96): its commands, its time limit and whether it
/// runs in the jail, with the jail checked as in a launch (`load_and_check`).
pub fn review_suite(project: &Path, host: &Host) -> Result<Suite, String> {
    let dir = physical(project)?;
    let checked = load_and_check(&dir, &outside(host, &dir), &mut Vec::new())?;
    let values = &checked.values;
    let (timeout, invalid_timeout) = checks::timeout(values.get(checks::TIMEOUT_KEY));
    Ok(Suite {
        checks: checks::parse(values.get(checks::CHECKS_KEY))?,
        timeout,
        invalid_timeout,
        jail: jail_policy(&checked),
        venv: (values.get(checks::VENV_KEY) != b"false")
            .then(|| checks::find_venv(&dir))
            .flatten(),
    })
}

/// `host` with the PATH where the suite of the project `dir` looks for what runs out of the jail
/// (`paths::path_outside`, NS-109).
fn outside(host: &Host, dir: &Path) -> Host {
    let mut outside = host.clone();
    outside.probe.path = host
        .probe
        .path
        .as_deref()
        .map(|path| crate::paths::path_outside(path, dir));
    outside
}

/// The PATH of a command of the suite with the virtualenv `root`: its `bin/`, then `path`, the one
/// of the nick. Without one, nothing after it: an empty entry is the cwd.
fn venv_path(root: &Path, path: Option<&OsStr>) -> OsString {
    let mut inner = root.join("bin").into_os_string();
    if let Some(path) = path.filter(|path| !path.is_empty()) {
        inner.push(":");
        inner.push(path);
    }
    inner
}

/// The isolation the config of `checked` gives to the suite.
fn jail_policy(checked: &Checked) -> JailPolicy {
    let values = &checked.values;
    if !values.is_true("JAIL_ENABLED") {
        return JailPolicy::default();
    }
    JailPolicy {
        enabled: true,
        clipboard: values.get("JAIL_CLIPBOARD").to_vec(),
        hosts: checked.hosts.clone(),
        ports: values.get("JAIL_FORWARD_PORTS").to_vec(),
    }
}

/// The command of a check of the suite (NS-96), for `headless_command`: the program of the check
/// with its arguments, straight or, with the jail of the project on, behind the same `ai-jail
/// <jail::options> --` of an agent. The config and the jail are checked as in a launch
/// (`load_and_check`), so a broken jail refuses the check as it refuses an agent; and so does an
/// isolation that is no longer the one the suite started with (and the nick shows).
///
/// There are two PATHs (NS-109, docs/regras/suite-agente.md): the one inside, of the command, with
/// the virtualenv of the suite first; and the one outside, where `ai-jail` is looked for, with
/// nothing of the project. With the jail, the one inside goes only in its options.
pub fn prepare_check(
    project: &Path,
    check: &Check,
    suite: &Suite,
    host: &Host,
) -> Result<AgentCommand, String> {
    let (program, args) = check
        .argv
        .split_first()
        .ok_or_else(|| format!("Erro: {} tem um comando vazio.", checks::CHECKS_KEY))?;
    let dir = physical(project)?;
    let mut stderr = Vec::new();
    let outer = outside(host, &dir);
    let checked = load_and_check(&dir, &outer, &mut stderr)?;
    if jail_policy(&checked) != suite.jail {
        return Err(
            "Erro: a configuração da jail mudou depois do início da suíte. Rode a suíte de novo."
                .into(),
        );
    }
    docs::prepare_nick_dir(&dir).map_err(|message| {
        stderr.extend_from_slice(message.as_bytes());
        failure(&stderr)
    })?;
    if let Some(venv) = suite.venv
        && !venv.valid_in(&dir)
    {
        return Err(format!(
            "Erro: a venv {} deixou de ser válida. Rode a suíte de novo.",
            venv.folder()
        ));
    }
    let root = suite.venv.map(|venv| dir.join(venv.key()));
    let path = host.probe.path.as_deref();
    let (jail, env) = if checked.values.is_true("JAIL_ENABLED") {
        let mut options = Vec::new();
        if let Some(root) = &root {
            options.extend(jail::env_option("VIRTUAL_ENV", root.as_os_str()));
            options.extend(jail::env_option("PATH", &venv_path(root, path)));
        } else if let Some(path) = path.filter(|path| outer.probe.path.as_deref() != Some(path)) {
            // The command still sees the PATH of the nick.
            options.extend(jail::env_option("PATH", path));
        }
        let env = outer.probe.path.clone().map(|path| ("PATH", Some(path)));
        (Some(options), env.into_iter().collect())
    } else {
        let env = root.map(|root| {
            vec![
                ("PATH", Some(venv_path(&root, path))),
                ("VIRTUAL_ENV", Some(root.into_os_string())),
                ("PYTHONHOME", None),
            ]
        });
        (None, env.unwrap_or_default())
    };
    let command = agent_command(
        &checked,
        host,
        Reads::default(),
        jail,
        program,
        args.to_vec(),
        dir,
    );
    Ok(AgentCommand { env, ..command })
}

/// The command of `program` with `args` in `dir`: behind `ai-jail <jail::options> <jail> --`
/// when `jail` is given (the options of codex for a Codex agent, none for claude), alone
/// otherwise.
fn agent_command(
    checked: &Checked,
    host: &Host,
    reads: Reads,
    jail: Option<Vec<OsString>>,
    program: impl Into<OsString>,
    args: Vec<OsString>,
    dir: PathBuf,
) -> AgentCommand {
    match jail {
        Some(options) => {
            let values = &checked.values;
            let mut all = jail::options(
                values.get("JAIL_CLIPBOARD"),
                &checked.hosts,
                values.get("JAIL_FORWARD_PORTS"),
                &host.jail,
            );
            all.extend(jail::read_options(&reads.mounts));
            all.extend(options);
            all.extend(["--".into(), program.into()]);
            all.extend(args);
            AgentCommand {
                warnings: reads.warnings,
                program: "ai-jail".into(),
                args: all,
                dir,
                env: vec![],
            }
        }
        None => AgentCommand {
            warnings: vec![],
            program: program.into(),
            args,
            dir,
            env: vec![],
        },
    }
}

fn resume_id_notice(launch: Launch) -> Option<Vec<u8>> {
    let Launch::Resume {
        opened_key: Some(opened),
        holder_key,
        ..
    } = launch
    else {
        return None;
    };
    let (key, holder) = match holder_key {
        HolderKey::Ticket(key) => (key, prompt::Holder::Ticket),
        HolderKey::Epic(key) => (key, prompt::Holder::Epic),
    };
    (!opened.is_empty() && opened != key)
        .then(|| prompt::resume_id_notice(opened.as_bytes(), key.as_bytes(), holder))
}

/// How long the nick waits for the `codex --version` of a Codex agent (NS-70): a codex that hangs
/// must not hold the TUI (the real one answers in milliseconds).
pub const CODEX_VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// What `prepare_codex` needs of a launch of a Codex agent (NS-70).
struct Codex<'a> {
    stage: crate::agents::Stage,
    jail_on: bool,
    session_id: &'a str,
    session: CodexSession<'a>,
}

enum CodexSession<'a> {
    New(&'a [u8]),
    Resume {
        last_jail: Option<bool>,
        id_notice: Option<Vec<u8>>,
        /// NS-96: the first message of the operator.
        message: Option<&'a [u8]>,
    },
}

/// The command of a new Codex agent (NS-70), after the checks of `prepare` (the config and the
/// jail of the project, the `.nick/` tree), each refusal before anything is written:
/// - codex in the PATH and its `--version` at `codex::VERSION_MIN` or later
///   (`codex::check_program`, with the time limit `CODEX_VERSION_TIMEOUT`);
/// - with the jail, the options of codex (`jail::codex_options`: a home and a folder of the nick
///   for the rules are required), then the rules written into that folder; without it, the rules
///   written into `codex::rules_target`;
/// - the notice (`developer_instructions`): the instruction of the NS-41 of codex and, with the
///   jail, after a blank line, the notice of the jail of codex;
/// - `ai-jail <jail::options> <jail::codex_options> -- codex <codex::args>` with the jail, `codex
///   <codex::args>` without it.
fn prepare_codex(
    variant: Option<&crate::variants::Applied>,
    dir: PathBuf,
    codex: &Codex,
    reads: Reads,
    checked: &Checked,
    host: &Host,
) -> Result<AgentCommand, String> {
    let jail_options = codex_rules(host, codex.jail_on)?;
    let values = &checked.values;
    let jail_notice = codex_jail_notice(checked, host, codex.jail_on, &reads.mounts);
    let mcp = crate::codex::Mcp {
        jira: values.is_true("JIRA_ENABLED"),
        sentry: values.is_true("SENTRY_ENABLED"),
    };
    let codex_args = match &codex.session {
        CodexSession::New(prompt) => {
            let notice = codex_new_notice(jail_notice, codex.jail_on);
            crate::codex::args(
                codex.stage,
                codex.jail_on,
                &notice,
                codex.session_id,
                prompt,
                mcp,
                variant,
            )
        }
        CodexSession::Resume {
            last_jail,
            id_notice,
            message,
        } => {
            let notices = crate::codex::resume_message(
                *last_jail,
                codex.jail_on,
                &jail_notice,
                jail::read_notice_line(&reads.mounts).as_deref(),
                id_notice.as_deref(),
            );
            let message = match message {
                Some(message) => Some(crate::codex::resume_message_with(notices, message)),
                None => notices,
            };
            crate::codex::resume_args(
                codex.stage,
                codex.jail_on,
                codex.session_id,
                message.as_deref(),
                mcp,
                variant,
            )
        }
    };
    Ok(agent_command(
        checked,
        host,
        reads,
        jail_options,
        crate::codex::PROGRAM,
        codex_args,
        dir,
    ))
}

/// The checks and the rules of a Codex agent, each refusal before anything is written: codex in
/// the PATH at `codex::VERSION_MIN` or later; with the jail, the options of codex
/// (`jail::codex_options`), then the rules written into the folder of the nick; without it, the
/// rules written into `codex::rules_target`. Gives the options of codex for the jail.
fn codex_rules(host: &Host, jail_on: bool) -> Result<Option<Vec<OsString>>, String> {
    crate::codex::check_program(host.probe.path.as_deref(), &|command| {
        run_with_time_limit(command, CODEX_VERSION_TIMEOUT)
    })?;
    if jail_on {
        let Some(rules_dir) = host.codex_rules_dir.as_deref() else {
            return Err(
                "Erro: não sei onde fica a pasta das regras do codex do nick (nem o \
                        XDG_STATE_HOME nem o HOME estão definidos): o agente Codex não abre na \
                        jail sem elas."
                    .to_string(),
            );
        };
        let options = jail::codex_options(rules_dir, &host.jail)?;
        crate::codex::write_rules(&rules_dir.join(crate::codex::RULES_FILE_NAME))?;
        Ok(Some(options))
    } else {
        let target = crate::codex::rules_target(host.codex_home.as_deref(), host.home.as_deref())?;
        crate::codex::write_rules(&target)?;
        Ok(None)
    }
}

/// The notice of the jail of codex, empty without the jail.
fn codex_jail_notice(
    checked: &Checked,
    host: &Host,
    jail_on: bool,
    reads: &[jail::ReadLink],
) -> Vec<u8> {
    if jail_on {
        jail::agent_notice(
            Engine::Codex,
            &checked.hosts,
            checked.values.get("JAIL_FORWARD_PORTS"),
            reads,
            &host.jail,
        )
    } else {
        Vec::new()
    }
}

/// The instructions of a new Codex session: the instruction of the NS-41 of codex and, with the
/// jail, after a blank line, the notice of the jail.
fn codex_new_notice(jail_notice: Vec<u8>, jail_on: bool) -> Vec<u8> {
    let permission = crate::codex::permission_notice();
    let mut notice = permission.trim_end_matches('\n').as_bytes().to_vec();
    if jail_on {
        notice.extend_from_slice(b"\n\n");
        notice.extend_from_slice(&jail::command_substitution(jail_notice));
    }
    notice
}

/// The command of a run without interaction of the controlled repetition (NS-105), the sibling of
/// `prepare` for `dir`, the temporary repository of the run: the prompt not empty, then the
/// config and the jail of `dir` (`load_and_check`, with its `JAIL_ENABLED`), the `.nick/` tree
/// (`docs::prepare_nick_dir`) and, as in a launch, the notice of the NS-41 and of the jail:
/// - Claude: `claude::headless_args` (the `session_id` chosen by the nick);
/// - Codex: the checks and the rules of a launch (`codex_rules`), then `codex::exec_args`, with
///   no MCP (the types of the repetition use neither Jira nor Sentry); its last message comes
///   from its `--json`, so codex writes no file of its own out of `dir`.
///
/// With the jail, behind `ai-jail` as in a launch. Nothing is run.
pub fn prepare_headless(
    dir: &Path,
    engine: Engine,
    prompt: &[u8],
    variant: Option<&crate::variants::Applied>,
    session_id: &str,
    host: &Host,
    reads: &[jail::ReadLink],
) -> Result<AgentCommand, String> {
    prepare_batch(dir, engine, prompt, variant, session_id, host, reads, None)
}

pub fn prepare_judge(
    dir: &Path,
    judge: &crate::repetition::judge::Judge,
    prompt: &[u8],
    session_id: &str,
    host: &Host,
    conf: &[u8],
) -> Result<AgentCommand, String> {
    let variant = crate::variants::Applied {
        model: judge.model.clone(),
        effort: judge.effort.clone(),
    };
    prepare_batch(
        dir,
        judge.engine,
        prompt,
        Some(&variant),
        session_id,
        host,
        &[],
        Some(conf),
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_batch(
    dir: &Path,
    engine: Engine,
    prompt: &[u8],
    variant: Option<&crate::variants::Applied>,
    session_id: &str,
    host: &Host,
    reads: &[jail::ReadLink],
    judge_conf: Option<&[u8]>,
) -> Result<AgentCommand, String> {
    if prompt.is_empty() {
        return Err("Erro: o prompt da execução sem interação está vazio.".to_string());
    }
    let dir = physical(dir)?;
    let mut stderr = Vec::new();
    let checked = if let Some(bytes) = judge_conf {
        let loaded = config::load(config_file(&dir).as_os_str().as_bytes(), bytes);
        check_values(&dir, host, &mut stderr, Values(loaded.values))?
    } else {
        load_and_check(&dir, host, &mut stderr)?
    };
    let jail_on = checked.values.is_true("JAIL_ENABLED");
    let reads = Reads::validated(jail_on, &dir, reads, host);
    if judge_conf.is_none() {
        docs::prepare_nick_dir(&dir).map_err(|message| {
            stderr.extend_from_slice(message.as_bytes());
            failure(&stderr)
        })?;
    }
    match engine {
        Engine::Claude => {
            let notice = claude_notice(&checked, host, jail_on, &reads.mounts);
            let args = if let (Some(_), Some(v)) = (judge_conf, variant) {
                claude::judge_args(
                    OsStr::from_bytes(&notice),
                    session_id,
                    OsString::from_vec(prompt.to_vec()),
                    v,
                    crate::repetition::judge::SCHEMA,
                )
            } else {
                claude::headless_args(
                    OsStr::from_bytes(&notice),
                    session_id,
                    OsString::from_vec(prompt.to_vec()),
                    variant,
                )
            };
            Ok(agent_command(
                &checked,
                host,
                reads,
                jail_on.then(Vec::new),
                "claude",
                args,
                dir,
            ))
        }
        Engine::Codex => {
            let jail = codex_rules(host, jail_on).map_err(|message| {
                stderr.extend_from_slice(message.as_bytes());
                failure(&stderr)
            })?;
            let notice = codex_new_notice(
                codex_jail_notice(&checked, host, jail_on, &reads.mounts),
                jail_on,
            );
            let args = if let (Some(_), Some(v)) = (judge_conf, variant) {
                crate::codex::judge_args(&notice, prompt, v)
            } else {
                crate::codex::exec_args(
                    jail_on,
                    &notice,
                    prompt,
                    variant,
                    crate::codex::Mcp::default(),
                )
            };
            Ok(agent_command(
                &checked,
                host,
                reads,
                jail,
                crate::codex::PROGRAM,
                args,
                dir,
            ))
        }
    }
}

/// The command of a run without interaction of the controlled repetition (NS-105, decision of
/// the analyst on 2026-12-22: the sibling of `pty_command`, so the command of an agent is still
/// built only here): the argv of `command`, the cwd and the PWD at its dir (the temporary
/// repository), the environment of the nick without TERM and COLORTERM (there is no terminal),
/// and the PATH of `host` (where ai-jail and the engine were checked; the one of the nick in
/// production). The caller gives the stdio, the process group and the time limit.
pub fn headless_command(command: AgentCommand, host: &Host) -> std::process::Command {
    let mut built = std::process::Command::new(command.program);
    built.args(command.args);
    built.current_dir(&command.dir);
    built.env("PWD", &command.dir);
    built.env_remove("TERM");
    built.env_remove("COLORTERM");
    if let Some(path) = &host.probe.path {
        built.env("PATH", path);
    }
    for (name, value) in command.env {
        match value {
            Some(value) => built.env(name, value),
            None => built.env_remove(name),
        };
    }
    built
}

/// The only command of the PTY of an agent (agent_session.rs): the argv of `command` (the program
/// looked up in the PATH of the environment, as the `exec` of bash), with the cwd at the physical
/// project, the environment of the nick, TERM=xterm-256color and COLORTERM=truecolor, and
/// PWD=<the physical project> (decision of the analyst, NS-81: the bash in between gave the agent
/// that PWD, and without it the agent would get the PWD of the nick, another dir).
pub fn pty_command(command: AgentCommand) -> CommandBuilder {
    let mut builder = CommandBuilder::new(command.program);
    builder.args(command.args);
    builder.cwd(&command.dir);
    builder.env("PWD", &command.dir);
    builder.env("TERM", "xterm-256color");
    builder.env("COLORTERM", "truecolor");
    for (name, value) in command.env {
        match value {
            Some(value) => builder.env(name, value),
            None => builder.env_remove(name),
        }
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Stage;
    use crate::checks::{Venv, tests::make_venv};
    use crate::jail::test_support::write_executable;
    use crate::projects::snapshot::snapshot;
    use std::fs;

    /// A file of the repository.
    fn repo(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel)
    }

    /// A world for the launcher: a physical root with a home, a folder of claude, a TMPDIR, a dir
    /// for a bwrap of its own, and the fakes of bin/tests/fixtures/bin first in the PATH of the
    /// probe (the ai-jail 3.2.0 that never opens a sandbox).
    struct World {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        host: Host,
    }

    impl World {
        fn new() -> World {
            let tmp = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(tmp.path()).unwrap();
            for dir in ["home", "claude", "tmp", "bwrap"] {
                fs::create_dir_all(root.join(dir)).unwrap();
            }
            std::os::unix::fs::symlink("/bin/true", root.join("bwrap/bwrap")).unwrap();
            // The fake ai-jail uses /usr/bin/env bash, including for the probe.
            std::os::unix::fs::symlink("/bin/bash", root.join("bwrap/bash")).unwrap();
            let path = format!(
                "{}:{}",
                repo("bin/tests/fixtures/bin").display(),
                root.join("bwrap").display()
            );
            let host = Host {
                jail: jail::Env {
                    home: Some(root.join("home").into_os_string()),
                    playwright_browsers_path: None,
                    tmpdir: Some(root.join("tmp").into_os_string()),
                },
                probe: jail::Probe {
                    path: Some(path.into()),
                    os_release: root.join("os-release"),
                },
                claude_config_dir: Some(root.join("claude").into_os_string()),
                home: Some(root.join("home").into_os_string()),
                codex_home: Some(root.join("codex-home").into_os_string()),
                codex_rules_dir: Some(root.join("state/codex/rules")),
            };
            World {
                _tmp: tmp,
                root,
                host,
            }
        }

        /// A project `name` with `conf` as its config (None: no config).
        fn project(&self, name: &str, conf: Option<&str>) -> PathBuf {
            let dir = self.root.join(name);
            fs::create_dir_all(&dir).unwrap();
            if let Some(conf) = conf {
                fs::create_dir_all(dir.join(".nick")).unwrap();
                fs::write(dir.join(".nick/nick.conf"), conf).unwrap();
            }
            dir
        }

        /// The PATH of the probe without an ai-jail (only the bwrap).
        fn without_ai_jail(mut self) -> World {
            self.host.probe.path = Some(self.root.join("bwrap").into_os_string());
            self
        }

        /// NS-70: the PATH of the probe with a codex of its own first, whose `--version` answers
        /// `version` (the fake of bin/tests/fixtures/bin behind a wrapper), or without a codex
        /// (`None`: only the fake ai-jail and the bwrap).
        fn with_codex(mut self, version: Option<&str>) -> World {
            let dir = self.root.join("codex-bin");
            fs::create_dir_all(&dir).unwrap();
            // A link, never a copy: a file this process writes could be held open by the fork of
            // a test running in another thread, and running it would fail with ETXTBSY (126).
            std::os::unix::fs::symlink(repo("bin/tests/fixtures/bin/ai-jail"), dir.join("ai-jail"))
                .unwrap();
            if let Some(version) = version {
                write_executable(
                    &dir.join("codex"),
                    &format!(
                        "#!/bin/sh\nFAKE_CODEX_VERSION='{version}' exec '{}' \"$@\"\n",
                        repo("bin/tests/fixtures/bin/codex").display()
                    ),
                );
            }
            self.host.probe.path =
                Some(format!("{}:{}", dir.display(), self.root.join("bwrap").display()).into());
            self
        }
    }

    /// Every key, with the jail as given: no warning of a missing key.
    fn full_conf(jail: &str, extra: &str) -> String {
        let mut conf = String::new();
        for key in config::NICK_KEYS {
            let value = match key.name {
                "JAIL_ENABLED" => jail,
                _ => "",
            };
            conf.push_str(&format!("{}=\"{value}\"\n", key.name));
        }
        conf.push_str(extra);
        conf
    }

    // ---- the requirements of the jail, with the time limit (C4) ----

    /// An ai-jail that hangs on `--version` never holds the nick: past the limit the whole group
    /// of the `--version` gets SIGKILL and the answer is None (the status bar keeps the text of
    /// the `Unknown`). The fake writes its pid, which leads its own group (`process_group(0)`),
    /// and its parent, which is this process now (no bash, no bridge in between).
    #[test]
    fn the_runner_of_the_requirements_gives_up_after_the_time_limit() {
        let world = World::new();
        for helper in ["sleep", "tr"] {
            std::os::unix::fs::symlink(
                Path::new("/usr/bin").join(helper),
                world.root.join("bwrap").join(helper),
            )
            .unwrap();
        }
        let pid_file = world.root.join("ai-jail.pids");
        let start = std::time::Instant::now();
        let answer = requirements_lines(world.host.probe.requirements_with(&|mut command| {
            command
                .env("FAKE_JAIL_SLEEP", "30")
                .env("FAKE_JAIL_PID_FILE", &pid_file);
            run_with_time_limit(command, std::time::Duration::from_millis(500))
        }));
        let elapsed = start.elapsed();
        assert_eq!(answer, None);
        assert!(
            elapsed >= std::time::Duration::from_millis(500),
            "{elapsed:?}"
        );
        assert!(elapsed < std::time::Duration::from_secs(5), "{elapsed:?}");
        let written = fs::read_to_string(&pid_file).expect("the fake ai-jail ran");
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        let group: i32 = lines[0].parse().unwrap();
        assert_eq!(
            lines[1],
            std::process::id().to_string(),
            "the parent is the nick"
        );
        // No process of the group survives (its sleep included): a short wait for the reaper of
        // the orphans, since a zombie still answers.
        let gone = || {
            nix::sys::signal::killpg(nix::unistd::Pid::from_raw(group), None)
                == Err(nix::errno::Errno::ESRCH)
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !gone() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            gone(),
            "a process of the group {group} survived the time limit"
        );
        assert!(JAIL_REQUIREMENTS_TIMEOUT <= std::time::Duration::from_secs(5));
        assert!(JAIL_REQUIREMENTS_TIMEOUT >= std::time::Duration::from_secs(1));
    }

    /// In time, the requirements of the machine, line by line, as the status bar reads them
    /// (deps.rs); an old ai-jail is broken.
    #[test]
    fn the_requirements_in_time_are_the_lines_of_the_jail() {
        let world = World::new();
        let run = |version: &'static str| {
            requirements_lines(world.host.probe.requirements_with(&move |mut command| {
                command.env("FAKE_JAIL_VERSION", version);
                run_with_time_limit(command, JAIL_REQUIREMENTS_TIMEOUT)
            }))
        };
        let ok = run("3.2.0").expect("the requirements");
        assert!(ok[0].starts_with("Requisitos da jail"), "{ok:?}");
        assert!(
            ok.iter().any(|line| line == "  [ok]    ai-jail 3.2.0"),
            "{ok:?}"
        );
        let old = run("2.14.0").expect("the requirements");
        assert!(
            old.iter()
                .any(|line| line.starts_with("  [atualizar] ai-jail 2.14.0  →  ")),
            "{old:?}"
        );
        assert!(matches!(
            crate::deps::JailState::from_requirements(Some(old)),
            crate::deps::JailState::Broken(_)
        ));
        // Without an ai-jail: the requirements say so (it is not a failure of the runner).
        let world = World::new().without_ai_jail();
        let missing =
            requirements_lines(world.host.probe.requirements_with(&|command| {
                run_with_time_limit(command, JAIL_REQUIREMENTS_TIMEOUT)
            }))
            .expect("the requirements");
        assert!(
            missing
                .iter()
                .any(|line| line.starts_with("  [falta] ai-jail")),
            "{missing:?}"
        );
    }

    /// The lines as `launch::parse_jail_requirements` read them: UTF-8 with some text, or None.
    #[test]
    fn the_lines_of_the_requirements_are_utf8_with_some_text() {
        assert_eq!(
            requirements_lines(Some(
                b"Requisitos da jail\n  [ok]    ai-jail 3.2.0\n".to_vec()
            )),
            Some(vec![
                "Requisitos da jail".to_string(),
                "  [ok]    ai-jail 3.2.0".to_string()
            ])
        );
        assert_eq!(
            requirements_lines(Some(b"Requisitos da jail".to_vec())),
            Some(vec!["Requisitos da jail".to_string()])
        );
        for bad in [
            None,
            Some(Vec::new()),
            Some(b"\n\n".to_vec()),
            Some(b"x \xff\n".to_vec()),
        ] {
            assert_eq!(requirements_lines(bad.clone()), None, "{bad:?}");
        }
    }

    /// A command that does not start is its error, in time.
    #[test]
    fn a_runner_that_cannot_start_gives_the_error() {
        let command = std::process::Command::new("/nao-existe/ai-jail");
        let answer = run_with_time_limit(command, JAIL_REQUIREMENTS_TIMEOUT);
        assert!(matches!(answer, Some(Err(_))), "{answer:?}");
    }

    // ---- check (the --check of the old script) ----

    /// NS-82 (D2): the config is created by the nick, on the config of the project.
    #[test]
    fn check_without_a_config_points_at_the_config_of_the_project_in_the_nick() {
        let world = World::new();
        let proj = world.project("p", None);
        assert_eq!(
            check(&proj, &world.host),
            Err(format!(
                "Erro: não há configuração do projeto em {}/.nick/nick.conf. Crie-a pelo nick, na \
                 configuração do projeto.",
                proj.display()
            ))
        );
        assert!(snapshot(&proj).is_empty(), "nothing created");
    }

    /// The project opened through a link: the messages show the physical path, as the `$PWD` of
    /// the bash (started with the cwd at the project and no PWD).
    #[test]
    fn the_messages_show_the_physical_path_of_the_project() {
        let world = World::new();
        let proj = world.project("real", None);
        let link = world.root.join("atalho");
        std::os::unix::fs::symlink(&proj, &link).unwrap();
        let err = check(&link, &world.host).unwrap_err();
        assert!(
            err.starts_with(&format!(
                "Erro: não há configuração do projeto em {}/.nick/nick.conf.",
                proj.display()
            )),
            "{err}"
        );
        assert!(!err.contains("atalho"), "{err}");
    }

    #[test]
    fn check_refuses_the_old_config_alone_and_warns_with_both() {
        let world = World::new();
        let proj = world.project("p", None);
        fs::write(proj.join(".nick.conf"), "JAIL_ENABLED=\"false\"\n").unwrap();
        let Legacy::Error(expected) = config::legacy_check(proj.as_os_str(), Path::exists) else {
            panic!("the old file alone");
        };
        assert_eq!(check(&proj, &world.host), Err(failure(&expected)));
        fs::create_dir_all(proj.join(".nick")).unwrap();
        fs::write(proj.join(".nick/nick.conf"), "JAIL_ENABLED=\"false\"\n").unwrap();
        let Legacy::Warning(legacy) = config::legacy_check(proj.as_os_str(), Path::exists) else {
            panic!("both files");
        };
        let loaded = config::load(
            proj.join(".nick/nick.conf").as_os_str().as_bytes(),
            b"JAIL_ENABLED=\"false\"\n",
        );
        // The warning of the old file first, then the ones of the reading.
        let warning = check(&proj, &world.host).unwrap().warning.unwrap();
        assert_eq!(warning, failure(&[legacy, loaded.warnings].concat()));
    }

    #[test]
    fn check_gives_the_effective_flags_the_url_and_the_warnings_without_writing() {
        let world = World::new();
        let proj = world.project(
            "p",
            Some("JAIL_ENABLED=\"false\"\nJIRA_ENABLED=\"true\"\nSENTRY_ENABLED=\"TRUE\"\nJIRA_URL=\"https://j/browse/ $(id)\"\n"),
        );
        let before = snapshot(&proj);
        let pre = check(&proj, &world.host).unwrap();
        assert!(!pre.jail);
        assert!(pre.jira, "\"true\" exactly");
        assert!(!pre.sentry, "\"TRUE\" is not \"true\"");
        assert_eq!(pre.jira_url.as_deref(), Some("https://j/browse/ $(id)"));
        let warning = pre.warning.unwrap();
        assert!(warning.contains("não tem todas as chaves"), "{warning}");
        assert_eq!(warning, warning.trim_end(), "trimmed as before");
        assert_eq!(snapshot(&proj), before, "check writes nothing");
        // Every key: no warning, no URL.
        fs::write(proj.join(".nick/nick.conf"), full_conf("false", "")).unwrap();
        let pre = check(&proj, &world.host).unwrap();
        assert_eq!(
            pre,
            Precheck {
                jail: false,
                jira: false,
                sentry: false,
                jira_url: None,
                warning: None
            }
        );
    }

    /// Two projects (the case "dois projetos" of the old test_nick_agent.sh): each call reads the
    /// config of the project it gets, never the one of the cwd of the nick nor of the call before.
    #[test]
    fn each_project_is_read_with_its_own_config() {
        let world = World::new();
        let one = world.project("um", Some(&full_conf("false", "")));
        let two = world.project(
            "dois",
            Some("JIRA_ENABLED=\"true\"\nJIRA_URL=\"https://dois/\"\n"),
        );
        for _ in 0..2 {
            let first = check(&one, &world.host).unwrap();
            assert!(!first.jira && first.jira_url.is_none() && first.warning.is_none());
            let second = check(&two, &world.host).unwrap();
            assert!(second.jira);
            assert_eq!(second.jira_url.as_deref(), Some("https://dois/"));
            assert!(second.warning.unwrap().contains("dois/.nick/nick.conf"));
        }
        assert_eq!(jira_url(&one), None);
        assert_eq!(jira_url(&two).as_deref(), Some("https://dois/"));
    }

    #[test]
    fn check_with_the_jail_on_runs_the_check_of_the_jail() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", "")));
        let pre = check(&proj, &world.host).unwrap();
        assert!(pre.jail);
        assert_eq!(pre.warning, None);
        // A broken jail: the error of jail::check, with the physical path of the config, after
        // the warnings of the reading.
        fs::write(
            proj.join(".nick/nick.conf"),
            "JAIL_ENABLED=\"true\"\nJAIL_CLIPBOARD=\"xyz\"\n",
        )
        .unwrap();
        let conf = proj.join(".nick/nick.conf");
        let loaded = config::load(conf.as_os_str().as_bytes(), &fs::read(&conf).unwrap());
        let input = jail::CheckInput {
            enabled: b"true",
            clipboard: b"xyz",
            hosts: b" ",
            ports: b"",
            conf_path: conf.as_os_str().as_bytes(),
            shared: b"true",
        };
        let jail_error = jail::check(&input, &world.host.jail, &world.host.probe).unwrap_err();
        assert_eq!(
            check(&proj, &world.host),
            Err(failure(&[loaded.warnings, jail_error].concat()))
        );
        // ai-jail missing: the error ends with the requirements of the jail.
        let world = world.without_ai_jail();
        fs::write(proj.join(".nick/nick.conf"), full_conf("true", "")).unwrap();
        let err = check(&proj, &world.host).unwrap_err();
        assert!(err.contains("ai-jail não encontrado no PATH."), "{err}");
        assert!(err.contains("Requisitos da jail"), "{err}");
        assert_eq!(snapshot(&proj).len(), 2, "only .nick/ and the config");
    }

    /// The hosts of the check of the jail: the MCPs of the project, a space and JAIL_ALLOW_HOSTS
    /// (the string the old script built): an invalid host of the config is named in the error.
    #[test]
    fn the_hosts_of_the_jail_are_the_mcps_and_the_allowed_ones() {
        let world = World::new();
        let proj = world.project(
            "p",
            Some(&full_conf(
                "true",
                "JIRA_ENABLED=\"true\"\nJAIL_ALLOW_HOSTS=\"ok.com https://x\"\n",
            )),
        );
        let err = check(&proj, &world.host).unwrap_err();
        assert!(err.contains("tem um host inválido: \"https://x\""), "{err}");
    }

    // ---- render (the --render of the old script, NS-35) ----

    /// The status line of the jail off, literally (`jail_print_status` of before).
    const OFF_STATUS: &str = "Jail (ai-jail): desligada — o agente roda direto no seu shell.";

    fn request(world: &World, kind: StageType, answers: &[(&'static str, &str)]) -> RenderRequest {
        RenderRequest {
            template: None,
            kind,
            answers: answers.iter().map(|(f, v)| (*f, v.to_string())).collect(),
            logs_dir: Some(world.root.join("logs")),
            checks: None,
            giveback: None,
        }
    }

    /// The answers of `render_args` of the old bin/tests/test_nick_agent.sh.
    fn answers_of(kind: StageType) -> Vec<(&'static str, &'static str)> {
        let editor = "Descrição longa de teste\ncom duas linhas.";
        match kind {
            StageType::Po => vec![("--title", "Título de teste"), ("--description", editor)],
            StageType::PoDiscussion => vec![("--title", "Assunto de teste")],
            StageType::PoJira => vec![
                ("--jira-link", "https://jira.example.com/browse/SC-1"),
                ("--description", "extra do jira"),
            ],
            StageType::PoEpicPlan => vec![("--jira-id", "EPIC-1"), ("--title", "tema")],
            StageType::PoSentry => vec![("--sentry-link", "https://sentry.example.com/issues/1")],
            StageType::TechLeader => vec![
                ("--jira-id", "SC-1"),
                ("--title", "Título da tarefa"),
                ("--description", editor),
            ],
            StageType::TechLeaderJira => vec![
                ("--jira-link", "https://jira.example.com/browse/SC-2"),
                ("--description", "contexto extra"),
            ],
            StageType::Development => vec![("--jira-id", "SC-1")],
            StageType::Review => vec![("--jira-id", "SC-2"), ("--plan-path", "outro/plano.md")],
        }
    }

    /// Each type: one log in the dir of the request, named `<type>_<AAAAMMDD_HHMMSS>.md`, with the
    /// prompt (the captured one of the matrix: the whole matrix is in tests/launcher.rs), the
    /// status of the jail off and nothing written in the project.
    #[test]
    fn render_writes_the_log_of_each_type_and_nothing_in_the_project() {
        let world = World::new();
        let conf = "JAIL_ENABLED=\"false\"\nJIRA_ENABLED=\"true\"\nSENTRY_ENABLED=\"true\"\nTDD_ENABLED=\"false\"\n";
        for kind in StageType::ALL {
            let proj = world.project(&format!("p_{}", kind.key()), Some(conf));
            let logs = world.root.join(format!("logs_{}", kind.key()));
            let before = snapshot(&proj);
            let mut req = request(&world, kind, &answers_of(kind));
            req.logs_dir = Some(logs.clone());
            let rendered = render(&proj, &req, &world.host).unwrap();
            assert_eq!(rendered.log.parent(), Some(logs.as_path()), "{kind:?}");
            let name = rendered
                .log
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            let stamp = name
                .strip_prefix(&format!("{}_", kind.key()))
                .and_then(|rest| rest.strip_suffix(".md"))
                .unwrap_or_else(|| panic!("{name}"));
            assert!(
                stamp.len() == 15
                    && stamp.as_bytes()[8] == b'_'
                    && stamp
                        .bytes()
                        .enumerate()
                        .all(|(i, b)| i == 8 || b.is_ascii_digit()),
                "{name}"
            );
            assert_eq!(fs::read_dir(&logs).unwrap().count(), 1, "one log");
            assert_eq!(rendered.prompt, fs::read_to_string(&rendered.log).unwrap());
            assert!(
                rendered
                    .prompt
                    .contains("## Troca de arquivos com o usuário")
            );
            assert_eq!(rendered.status, OFF_STATUS);
            assert!(
                rendered
                    .warning
                    .as_deref()
                    .is_some_and(|w| w.contains("não tem todas as chaves"))
            );
            assert_eq!(
                snapshot(&proj),
                before,
                "{kind:?}: nothing written in the project"
            );
        }
    }

    #[test]
    fn epic_plan_needs_either_answer_and_has_no_default_plan() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let id = ("--jira-id", "EPIC-1");
        let run = |args: &[(&'static str, &str)]| {
            render(
                &proj,
                &request(&world, StageType::PoEpicPlan, args),
                &world.host,
            )
        };
        for answers in [vec![id], vec![id, ("--title", "  "), ("--plan-path", " ")]] {
            assert_eq!(
                run(&answers).unwrap_err(),
                "Erro: falta a resposta --title ou --plan-path do tipo 'po_epic_plan'."
            );
        }
        let prompt = run(&[id, ("--title", "tema")]).unwrap().prompt;
        assert!(prompt.contains("Assunto: tema"));
        assert!(!prompt.contains(".nick/docs/EPIC-1/plan.md"));
        let prompt = run(&[id, ("--plan-path", "fonte.md")]).unwrap().prompt;
        assert!(prompt.contains("Caminho de um plano existente: fonte.md"));
    }

    /// The rules of the answers, as `type_answers` of the old script: a required one (or the ID)
    /// of only spaces, tabs and line breaks is missing; a long text only when really empty; an
    /// optional one may be left out; each a message of before, without the line `Uso:`.
    #[test]
    fn render_refuses_the_answers_as_the_old_script() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let refused = |kind: StageType, answers: &[(&'static str, &str)]| {
            render(&proj, &request(&world, kind, answers), &world.host).unwrap_err()
        };
        assert_eq!(
            refused(StageType::Po, &[("--title", "x")]),
            "Erro: falta a resposta --description do tipo 'po'."
        );
        assert_eq!(
            refused(
                StageType::Po,
                &[("--title", " \t\n "), ("--description", "x")]
            ),
            "Erro: falta a resposta --title do tipo 'po'."
        );
        assert_eq!(
            refused(StageType::Po, &[("--title", "x"), ("--description", "")]),
            "Erro: falta a resposta --description do tipo 'po'."
        );
        // A long text of only blanks is taken (read_via_editor).
        assert!(
            render(
                &proj,
                &request(
                    &world,
                    StageType::Po,
                    &[("--title", "x"), ("--description", "  \n")]
                ),
                &world.host
            )
            .is_ok()
        );
        // A no-break space is not a blank of read.
        assert!(
            render(
                &proj,
                &request(&world, StageType::PoDiscussion, &[("--title", "\u{a0}")]),
                &world.host
            )
            .is_ok()
        );
        assert_eq!(
            refused(StageType::Development, &[("--jira-id", "SC 1")]),
            "Erro: ID do Jira inválido: não pode ter /, .., espaço nem caractere de controle (ele vira o nome da pasta .nick/docs/<ID>/)."
        );
        assert_eq!(
            refused(StageType::Development, &[]),
            "Erro: falta a resposta --jira-id do tipo 'development'."
        );
        // In the order of the answers: the ID of tech_leader before its title.
        assert_eq!(
            refused(StageType::TechLeader, &[("--jira-id", "a/b")]),
            "Erro: ID do Jira inválido: não pode ter /, .., espaço nem caractere de controle (ele vira o nome da pasta .nick/docs/<ID>/)."
        );
        assert_eq!(
            refused(
                StageType::PoDiscussion,
                &[("--jira-id", "SC-1"), ("--title", "x")]
            ),
            "Erro: a resposta --jira-id não pertence ao tipo 'po_discussion'."
        );
        assert_eq!(
            refused(
                StageType::PoDiscussion,
                &[("--title", "x"), ("--title", "y")]
            ),
            "Erro: a resposta --title foi repetida."
        );
        assert_eq!(
            fs::read_dir(world.root.join("logs")).map_or(0, |d| d.count()),
            2,
            "only the two taken"
        );
    }

    /// The answers are checked before the config: an invalid ID in a project without config is
    /// the error of the ID.
    #[test]
    fn render_checks_the_answers_before_the_config() {
        let world = World::new();
        let proj = world.project("p", None);
        assert!(
            render(
                &proj,
                &request(&world, StageType::Development, &[("--jira-id", "../x")]),
                &world.host
            )
            .unwrap_err()
            .starts_with("Erro: ID do Jira inválido")
        );
        assert!(
            render(
                &proj,
                &request(&world, StageType::Development, &[("--jira-id", "SC-1")]),
                &world.host
            )
            .unwrap_err()
            .starts_with("Erro: não há configuração do projeto em ")
        );
    }

    /// A type the project doesn't offer, after the warnings of the config.
    #[test]
    fn render_refuses_a_type_the_project_does_not_offer() {
        let world = World::new();
        let proj = world.project("p", Some("JAIL_ENABLED=\"false\"\n"));
        let conf = proj.join(".nick/nick.conf");
        let warnings =
            config::load(conf.as_os_str().as_bytes(), b"JAIL_ENABLED=\"false\"\n").warnings;
        for (kind, answers) in [
            (StageType::PoJira, vec![("--jira-link", "x")]),
            (StageType::TechLeaderJira, vec![("--jira-link", "x")]),
            (StageType::PoSentry, vec![("--sentry-link", "x")]),
        ] {
            let mut expected = warnings.clone();
            expected.extend_from_slice(
                format!(
                    "Erro: o tipo '{}' não está disponível neste projeto.\n",
                    kind.key()
                )
                .as_bytes(),
            );
            assert_eq!(
                render(&proj, &request(&world, kind, &answers), &world.host),
                Err(failure(&expected))
            );
        }
        assert!(!world.root.join("logs").exists(), "no log");
    }

    /// Development and Review: the plan of `.nick/docs/<ID>/plan.md` when none is given, the
    /// review of Review, and the warning of a plan in the old place (relative to the physical
    /// project).
    #[test]
    fn render_fills_the_plan_and_the_review_and_warns_of_an_old_plan() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let dev = render(
            &proj,
            &request(&world, StageType::Development, &[("--jira-id", "SC-7")]),
            &world.host,
        )
        .unwrap();
        assert!(
            dev.prompt.contains(".nick/docs/SC-7/plan.md"),
            "{}",
            dev.prompt
        );
        assert_eq!(dev.warning, None);
        let review = render(
            &proj,
            &request(
                &world,
                StageType::Review,
                &[("--jira-id", "SC-7"), ("--plan-path", "outro/p.md")],
            ),
            &world.host,
        )
        .unwrap();
        assert!(review.prompt.contains("outro/p.md"));
        assert!(review.prompt.contains(&docs::review_path("SC-7")));
        fs::create_dir_all(proj.join("docs/plans")).unwrap();
        fs::write(proj.join("docs/plans/SC-7_x.md"), "").unwrap();
        let link = world.root.join("atalho");
        std::os::unix::fs::symlink(&proj, &link).unwrap();
        let dev = render(
            &link,
            &request(&world, StageType::Development, &[("--jira-id", "SC-7")]),
            &world.host,
        )
        .unwrap();
        assert_eq!(
            dev.warning.as_deref(),
            Some(
                "Aviso: .nick/docs/SC-7/plan.md não existe, mas há um plano no lugar antigo: docs/plans/SC-7_x.md — para usá-lo, informe esse caminho na pergunta abaixo."
            )
        );
        let po = render(
            &proj,
            &request(&world, StageType::PoDiscussion, &[("--title", "x")]),
            &world.host,
        )
        .unwrap();
        assert_eq!(
            po.warning, None,
            "only Development and Review look at the old plans"
        );
    }

    /// The dir of the logs comes in the request, absolute; without one, the error of before.
    #[test]
    fn render_needs_an_absolute_dir_of_the_logs() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        for logs_dir in [None, Some(PathBuf::from("logs")), Some(PathBuf::new())] {
            let mut req = request(&world, StageType::PoDiscussion, &[("--title", "x")]);
            req.logs_dir = logs_dir.clone();
            assert_eq!(
                render(&proj, &req, &world.host),
                Err(crate::prompt::LOGS_DIR_ERROR.to_string()),
                "{logs_dir:?}"
            );
        }
        // A missing dir is created (mkdir -p).
        let mut req = request(&world, StageType::PoDiscussion, &[("--title", "x")]);
        req.logs_dir = Some(world.root.join("a/b/c"));
        let Rendered { log, .. } = render(&proj, &req, &world.host).unwrap();
        assert!(log.starts_with(world.root.join("a/b/c")));
    }

    /// The status of the jail on, after its check (Landlock and the clipboard level), never with
    /// color (the old script printed it into a pipe).
    #[test]
    fn render_gives_the_status_of_the_jail_on() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", "JAIL_CLIPBOARD=\"brando\"\n")));
        let rendered = render(
            &proj,
            &request(&world, StageType::PoDiscussion, &[("--title", "x")]),
            &world.host,
        )
        .unwrap();
        assert_eq!(
            rendered.status,
            "⚠️ Jail (ai-jail): ativa | Landlock: inativo | modo de clipboard brando"
        );
    }

    /// The name of the log in the local time, as `date +%Y%m%d_%H%M%S`: checked in a child run of
    /// this test with a TZ of its own (the TZ is read once by the process).
    #[test]
    fn the_name_of_the_log_is_in_the_local_time() {
        const CHILD: &str = "NICK_TEST_STAMP_CHILD";
        // 2026-12-07 03:04:05 UTC.
        const INSTANT: i64 = 1_796_612_645;
        if let Some(out) = std::env::var_os(CHILD) {
            fs::write(out, prompt_log::stamp(INSTANT)).unwrap();
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        for (tz, expected) in [
            ("UTC", "20261207_030405"),
            ("America/Sao_Paulo", "20261207_000405"),
            ("Asia/Tokyo", "20261207_120405"),
        ] {
            let out = tmp.path().join(tz.replace('/', "_"));
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "launcher::tests::the_name_of_the_log_is_in_the_local_time",
                    "--test-threads=1",
                ])
                .env(CHILD, &out)
                .env("TZ", tz)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            assert_eq!(fs::read_to_string(&out).unwrap(), expected, "{tz}");
            // The same as the date of the old script, while it exists.
            let date = std::process::Command::new("date")
                .arg(format!("--date=@{INSTANT}"))
                .arg("+%Y%m%d_%H%M%S")
                .env("TZ", tz)
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8(date.stdout).unwrap().trim_end(),
                expected,
                "{tz}"
            );
        }
    }

    /// The warnings of the old plans follow the collation of the locale of the environment
    /// (decision of the NS-78), now without `setlocale` (NS-81: `newlocale` + `strcoll_l`, safe
    /// with the threads of the TUI). Checked in a child run of this test with LC_ALL of its own;
    /// the locales the machine lacks are skipped, as before.
    #[test]
    fn the_old_plans_follow_the_collation_of_the_locale() {
        const CHILD: &str = "NICK_TEST_COLLATION_CHILD";
        let names = [
            "SC-1_b.md",
            "SC-1_B.md",
            "SC-1_a.md",
            "SC-1_A.md",
            "SC-1_á.md",
            "SC-1_Á.md",
            "SC-1_z.md",
            "SC-1_.md",
            "SC-1_ação.md",
            "SC-1_acao.md",
        ];
        if let Some(out) = std::env::var_os(CHILD) {
            let world = World::new();
            let proj = world.project("p", Some(&full_conf("false", "")));
            fs::create_dir_all(proj.join("docs/plans")).unwrap();
            for name in names {
                fs::write(proj.join("docs/plans").join(name), "").unwrap();
            }
            let rendered = render(
                &proj,
                &request(&world, StageType::Development, &[("--jira-id", "SC-1")]),
                &world.host,
            )
            .unwrap();
            fs::write(out, rendered.warning.unwrap()).unwrap();
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let order = |locale: &str| -> Vec<String> {
            let out = tmp.path().join(locale);
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "launcher::tests::the_old_plans_follow_the_collation_of_the_locale",
                    "--test-threads=1",
                ])
                .env(CHILD, &out)
                .env("LC_ALL", locale)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "{locale}");
            fs::read_to_string(&out)
                .unwrap()
                .lines()
                .map(|line| {
                    let start = line.find("docs/plans/").unwrap() + "docs/plans/".len();
                    line[start..line.find(" — ").unwrap()].to_string()
                })
                .collect()
        };
        let mut bytes: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        bytes.sort();
        assert_eq!(order("C"), bytes);
        let exists = |locale: &str| {
            std::process::Command::new("locale")
                .arg("-a")
                .output()
                .map(|out| {
                    String::from_utf8_lossy(&out.stdout).lines().any(|l| {
                        l.replace('-', "")
                            .eq_ignore_ascii_case(&locale.replace('-', ""))
                    })
                })
                .unwrap_or(false)
        };
        if exists("C.UTF-8") {
            assert_eq!(order("C.UTF-8"), bytes);
        }
        if exists("pt_BR.UTF-8") {
            assert_eq!(
                order("pt_BR.UTF-8"),
                [
                    "SC-1_acao.md",
                    "SC-1_ação.md",
                    "SC-1_a.md",
                    "SC-1_A.md",
                    "SC-1_á.md",
                    "SC-1_Á.md",
                    "SC-1_b.md",
                    "SC-1_B.md",
                    "SC-1_.md",
                    "SC-1_z.md",
                ]
            );
        } else {
            eprintln!("pt_BR.UTF-8 não existe nesta máquina: a ordem dele não foi conferida");
        }
    }

    // ---- prepare and pty_command (the launch and the resume of the old script) ----

    const NAME: &str = "p · PO · NS-1";

    /// A file of bin/tests/fixtures/, as text.
    fn fixture(rel: &str) -> String {
        fs::read_to_string(repo("bin/tests/fixtures").join(rel)).unwrap()
    }

    /// `$(cat ...)`: without the final line breaks.
    fn cat(text: &str) -> String {
        text.trim_end_matches('\n').to_string()
    }

    /// The hosts of the list of the nick (src/jail/allow_hosts.txt), in its order.
    fn default_hosts() -> Vec<String> {
        fs::read_to_string(repo("nick/src/jail/allow_hosts.txt"))
            .unwrap()
            .lines()
            .filter_map(|line| line.split('#').next().unwrap().split_whitespace().next())
            .map(str::to_string)
            .collect()
    }

    /// The case "tudo ligado" of the old suite: brando, Jira and Sentry, one allowed host and two
    /// ports.
    const ALL_ON: &str = "JIRA_ENABLED=\"true\"\nSENTRY_ENABLED=\"true\"\nJAIL_CLIPBOARD=\"brando\"\nJAIL_ALLOW_HOSTS=\"docs.example.com\"\nJAIL_FORWARD_PORTS=\"5050 54320\"\n";
    const ALL_ON_HOSTS: &str = "mcp.atlassian.com, auth.atlassian.com, api.media.atlassian.com, mcp.sentry.dev, docs.example.com";

    /// The notice of the argv: the instruction of the NS-41 (captured), and with the jail on a
    /// blank line and the notice of the jail of the case (captured, with its markers swapped as
    /// the old suite did), and then `extra` after another blank line.
    fn expected_notice(jail: bool, extra: Option<&str>) -> String {
        let mut notice = cat(&fixture("argv/aviso_permissao.txt"));
        if jail {
            let text = cat(&fixture(
                "jail/notice/toolchains-sem_hosts-com_portas-com_playwright-sem.txt",
            ))
            .replace("<hosts padrão>", &default_hosts().join(", "))
            .replace("mcp.atlassian.com, mcp.sentry.dev", ALL_ON_HOSTS)
            .replace("54320, 6379", "5050, 54320");
            notice.push_str("\n\n");
            notice.push_str(&text);
        }
        if let Some(extra) = extra {
            notice.push_str("\n\n");
            notice.push_str(extra);
        }
        notice
    }

    /// The argv the old script ran, from the literal skeletons of bin/tests/fixtures/argv/: with
    /// the jail on, `ai-jail <options of the case "tudo ligado"> -- claude ...`; off, `claude ...`.
    fn expected_argv(
        proj: &Path,
        jail: bool,
        development: bool,
        notice: &str,
        tail: &[&str],
    ) -> Vec<OsString> {
        let mut argv: Vec<OsString> = Vec::new();
        if jail {
            argv.push("ai-jail".into());
            for line in fixture("argv/ai_jail_tudo_ligado.txt").lines() {
                if line == "<hosts padrão>" {
                    for host in default_hosts() {
                        argv.extend(["--allow-host".into(), host.into()]);
                    }
                } else {
                    argv.push(line.into());
                }
            }
        }
        argv.push("claude".into());
        let skeleton = if development {
            "argv/claude_development.txt"
        } else {
            "argv/claude.txt"
        };
        for line in fixture(skeleton).lines() {
            match line {
                "<regras>" => {
                    let mut settings: serde_json::Value = serde_json::from_str(
                        &fs::read_to_string(repo("nick/src/claude/permissions.json")).unwrap(),
                    )
                    .unwrap();
                    let path = proj.join(".nick/uso").join(format!("{SESSION}.json"));
                    let path = path.display();
                    settings["statusLine"] = serde_json::json!({"type":"command","command":format!("cat > '{path}.tmp' && mv '{path}.tmp' '{path}'")});
                    argv.push(settings.to_string().into());
                }
                "<aviso>" => argv.push(notice.into()),
                "<prompt>" => argv.extend(tail.iter().map(OsString::from)),
                _ => argv.push(line.into()),
            }
        }
        argv
    }

    fn prompt_file(world: &World, content: &[u8]) -> PathBuf {
        let file = world.root.join("prompt.md");
        fs::write(&file, content).unwrap();
        file
    }

    fn new(kind: StageType, file: &Path) -> Launch<'_> {
        Launch::New {
            reads: &[],
            variant: None,
            kind,
            engine: Engine::Claude,
            prompt_file: file,
        }
    }

    // ---- NS-105: the command of a run without interaction ----

    /// The argv before the program of a launch in the jail of the case "tudo ligado":
    /// `ai-jail <options> [<options of codex>] --`.
    fn jail_prefix(argv: Vec<OsString>) -> Vec<OsString> {
        let end = argv.iter().position(|a| a == "--").unwrap();
        argv[..=end].to_vec()
    }

    #[test]
    fn linked_launches() {
        let world = World::new().with_codex(Some("0.174.0"));
        let file = prompt_file(&world, b"P");
        let path = world.project("other", None);
        let reads = [
            jail::ReadLink {
                name: "infra".into(),
                path: path.clone(),
            },
            jail::ReadLink {
                name: "gone".into(),
                path: path.join("gone"),
            },
        ];
        for on in [true, false] {
            let proj = world.project(
                if on { "on" } else { "off" },
                Some(&full_conf(if on { "true" } else { "false" }, ALL_ON)),
            );
            for engine in [Engine::Claude, Engine::Codex] {
                let launch = Launch::New {
                    engine,
                    reads: &reads,
                    variant: None,
                    kind: StageType::Development,
                    prompt_file: &file,
                };
                for jail_off in [true, false] {
                    let resume = Launch::Resume {
                        engine,
                        reads: &reads,
                        variant: None,
                        stage: Stage::Po,
                        opened_key: Some("NS-1"),
                        holder_key: HolderKey::Ticket("NS-1"),
                        jail_off,
                        last_jail: Some(true),
                        message: None,
                    };
                    let cmd = prepare(&proj, resume, SESSION, NAME, &world.host).unwrap();
                    assert_eq!(cmd.warnings.len(), usize::from(on && !jail_off));
                    assert_eq!(
                        cmd.argv()
                            .iter()
                            .any(|a| a.to_string_lossy().contains("infra (")),
                        on && !jail_off
                    );
                }
                for cmd in [
                    prepare(&proj, launch, SESSION, NAME, &world.host).unwrap(),
                    prepare_headless(&proj, engine, b"P", None, SESSION, &world.host, &reads)
                        .unwrap(),
                ] {
                    assert_eq!(cmd.warnings.len(), usize::from(on));
                    let args = cmd.argv();
                    assert_eq!(
                        args.iter().any(|s| s.to_string_lossy().contains("infra (")),
                        on
                    );
                    if on {
                        let base = jail_prefix(expected_argv(&proj, true, false, "", &[]));
                        let at = base.len() - 1; // Before the separator or the Codex rules.
                        let mut expected = match engine {
                            Engine::Claude => base,
                            Engine::Codex => {
                                jail_prefix(expected_codex_argv(&world, true, false, "P"))
                            }
                        };
                        expected.splice(
                            at..at,
                            [OsString::from("--map"), path.clone().into_os_string()],
                        );
                        assert_eq!(jail_prefix(args), expected);
                    } else {
                        assert!(!args.iter().any(|arg| arg == path.as_os_str()));
                    }
                }
            }
        }
    }

    /// Claude: the notice of the launch (the NS-41 and, with the jail, the jail), the skeleton of
    /// `claude::headless_args`, behind ai-jail with the jail; the cwd in the project given.
    #[test]
    fn a_headless_claude_run_is_its_skeleton_with_the_notice_of_a_launch() {
        let world = World::new();
        for jail in [false, true] {
            let proj = world.project(
                if jail { "com-jail" } else { "sem-jail" },
                Some(&full_conf(if jail { "true" } else { "false" }, ALL_ON)),
            );
            let command =
                prepare_headless(&proj, Engine::Claude, b"P", None, SESSION, &world.host, &[])
                    .unwrap();
            let mut expected = if jail {
                jail_prefix(expected_argv(&proj, true, false, "", &[]))
            } else {
                Vec::new()
            };
            expected.push("claude".into());
            expected.extend(claude::headless_args(
                OsStr::new(&expected_notice(jail, None)),
                SESSION,
                "P".into(),
                None,
            ));
            assert_eq!(command.argv(), expected, "{jail}");
            assert_eq!(command.dir, fs::canonicalize(&proj).unwrap());
        }
    }

    /// Codex: `codex exec` with the notice of a launch, the rules written as in a launch (the
    /// folder of the nick with the jail, `$CODEX_HOME` without it) and no MCP, even with Jira and
    /// Sentry on (the types of the repetition use neither).
    #[test]
    fn a_headless_codex_run_is_exec_with_the_rules_and_no_mcp() {
        let world = World::new().with_codex(Some("0.174.0"));
        for jail in [false, true] {
            let proj = world.project(
                if jail { "com-jail" } else { "sem-jail" },
                Some(&full_conf(if jail { "true" } else { "false" }, ALL_ON)),
            );
            let command =
                prepare_headless(&proj, Engine::Codex, b"P", None, SESSION, &world.host, &[])
                    .unwrap();
            let mut expected = if jail {
                jail_prefix(expected_codex_argv(&world, true, false, "P"))
            } else {
                Vec::new()
            };
            expected.push("codex".into());
            expected.extend(crate::codex::exec_args(
                jail,
                expected_codex_notice(jail).as_bytes(),
                b"P",
                None,
                crate::codex::Mcp::default(),
            ));
            assert_eq!(command.argv(), expected, "{jail}");
            assert!(
                !command
                    .argv()
                    .iter()
                    .any(|a| a.to_string_lossy().contains("mcp_servers.")),
                "{jail}"
            );
        }
        for rules in [
            world.root.join("codex-home/rules/nick.rules"),
            world.root.join("state/codex/rules/nick.rules"),
        ] {
            assert_eq!(fs::read_to_string(&rules).unwrap(), crate::codex::RULES);
        }
    }

    /// The variant goes to the argv of both engines; an old codex, a missing config and an empty
    /// prompt are refused before anything is written.
    #[test]
    fn a_headless_run_takes_the_variant_and_refuses_what_a_launch_refuses() {
        let world = World::new().with_codex(Some("0.174.0"));
        let proj = world.project("p", Some(&full_conf("false", "")));
        let v = crate::variants::Applied {
            model: "m1".into(),
            effort: "high".into(),
        };
        for engine in Engine::ALL {
            let argv = prepare_headless(&proj, engine, b"P", Some(&v), SESSION, &world.host, &[])
                .unwrap()
                .argv();
            assert!(
                argv.iter().any(|a| a.to_string_lossy().contains("m1")),
                "{engine:?}: {argv:?}"
            );
            assert_eq!(
                prepare_headless(&proj, engine, b"", None, SESSION, &world.host, &[]).unwrap_err(),
                "Erro: o prompt da execução sem interação está vazio."
            );
        }
        let none = world.project("sem-config", None);
        assert!(
            prepare_headless(&none, Engine::Claude, b"P", None, SESSION, &world.host, &[])
                .unwrap_err()
                .contains("não há configuração do projeto")
        );
        let old = World::new().with_codex(Some("0.173.9"));
        let proj = old.project("p", Some(&full_conf("false", "")));
        let err = prepare_headless(&proj, Engine::Codex, b"P", None, SESSION, &old.host, &[])
            .unwrap_err();
        assert!(err.contains(crate::codex::VERSION_MIN), "{err}");
        assert!(!old.root.join("codex-home").exists(), "no rules written");
    }

    // ---- NS-70: the launch of a Codex agent ----

    fn new_codex(kind: StageType, file: &Path) -> Launch<'_> {
        Launch::New {
            reads: &[],
            variant: None,
            kind,
            engine: Engine::Codex,
            prompt_file: file,
        }
    }

    /// The notice of a Codex agent: its instruction of the NS-41 and, with the jail on, after a
    /// blank line, the notice of the jail of codex of the case "tudo ligado" (captured, with its
    /// markers swapped as `expected_notice` does).
    fn expected_codex_notice(jail: bool) -> String {
        let mut notice = cat(&fixture("argv/aviso_permissao_codex.txt"));
        if jail {
            let text = cat(&fixture(
                "jail/notice/toolchains-sem_hosts-com_portas-com_playwright-sem_codex.txt",
            ))
            .replace("<hosts padrão>", &default_hosts().join(", "))
            .replace("mcp.atlassian.com, mcp.sentry.dev", ALL_ON_HOSTS)
            .replace("54320, 6379", "5050, 54320");
            notice.push_str("\n\n");
            notice.push_str(&text);
        }
        notice
    }

    /// The argv of a Codex agent, from the skeletons of bin/tests/fixtures/argv/: with the jail on,
    /// `ai-jail <options of the case "tudo ligado"> <the options of codex> -- codex ...`; off,
    /// `codex ...`. The prompt goes with the marker of the session (P1) as its first line.
    fn expected_codex_argv(
        world: &World,
        jail: bool,
        development: bool,
        prompt: &str,
    ) -> Vec<OsString> {
        let mut argv: Vec<OsString> = Vec::new();
        if jail {
            argv.push("ai-jail".into());
            let rules = world.root.join("state/codex/rules");
            for line in fixture("argv/ai_jail_codex_tudo_ligado.txt").lines() {
                if line == "<hosts padrão>" {
                    for host in default_hosts() {
                        argv.extend(["--allow-host".into(), host.into()]);
                    }
                } else {
                    argv.push(
                        line.replace("<regras>", &rules.display().to_string())
                            .replace("<home>", &world.root.join("home").display().to_string())
                            .into(),
                    );
                }
            }
        }
        argv.push("codex".into());
        let skeleton = match (jail, development) {
            (false, false) => "argv/codex.txt",
            (false, true) => "argv/codex_development.txt",
            (true, false) => "argv/codex_jail.txt",
            (true, true) => "argv/codex_jail_development.txt",
        };
        let notice = crate::codex::toml_basic_string(&expected_codex_notice(jail));
        for line in fixture(skeleton).lines() {
            match line {
                "<prompt>" => argv.push(format!("[nick-agent {SESSION}]\n{prompt}").into()),
                _ => argv.push(line.replace("<aviso>", &notice).into()),
            }
        }
        argv
    }

    /// Out of the jail: `codex` with the skeleton of its mode, the rules written into
    /// `$CODEX_HOME/rules/nick.rules` (never into the folder of the nick), the cwd in the project.
    #[test]
    fn a_codex_launch_out_of_the_jail_runs_codex_with_the_skeleton_and_writes_the_rules() {
        let world = World::new().with_codex(Some("0.174.0"));
        let proj = world.project("p", Some(&full_conf("false", "")));
        let file = prompt_file(&world, b"P1\nP2\n\n");
        for kind in StageType::ALL {
            let command =
                prepare(&proj, new_codex(kind, &file), SESSION, NAME, &world.host).unwrap();
            assert_eq!(
                command.argv(),
                expected_codex_argv(&world, false, kind == StageType::Development, "P1\nP2"),
                "{kind:?}"
            );
            assert_eq!(command.dir, fs::canonicalize(&proj).unwrap());
        }
        let rules = world.root.join("codex-home/rules/nick.rules");
        assert_eq!(fs::read_to_string(&rules).unwrap(), crate::codex::RULES);
        assert!(
            !world.root.join("state/codex").exists(),
            "not in the folder of the nick"
        );
    }

    /// In the jail: ai-jail with the options of the nick, then the ones of codex (its rules mapped
    /// read-only, the host of the login), then `-- codex`; the rules written in the folder of the
    /// nick (mapped), never in `$CODEX_HOME`.
    #[test]
    fn a_codex_launch_in_the_jail_runs_ai_jail_with_the_options_of_codex_then_codex() {
        let world = World::new().with_codex(Some("0.174.0"));
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let file = prompt_file(&world, b"P");
        for kind in [
            StageType::PoDiscussion,
            StageType::PoEpicPlan,
            StageType::Development,
        ] {
            let command =
                prepare(&proj, new_codex(kind, &file), SESSION, NAME, &world.host).unwrap();
            let argv = command.argv();
            assert_eq!(
                argv,
                expected_codex_argv(&world, true, kind == StageType::Development, "P"),
                "{kind:?}"
            );
            let separator = argv.iter().position(|arg| arg == "--").unwrap();
            assert_eq!(
                argv[separator + 1],
                "codex",
                "the preset of ai-jail is chosen by it"
            );
        }
        let rules = world.root.join("state/codex/rules/nick.rules");
        assert_eq!(fs::read_to_string(&rules).unwrap(), crate::codex::RULES);
        assert!(
            !world.root.join("codex-home").exists(),
            "the jail maps the folder of the nick"
        );
    }

    /// The map of the rules of codex goes only to a Codex agent: a Claude agent of the same
    /// project keeps its argv. The host of the login of the OpenAI (`auth.openai.com`) is in the
    /// list of the nick, for every agent, once (decision of the user in the NS-70): codex does not
    /// repeat it.
    #[test]
    fn the_map_of_the_rules_goes_only_to_a_codex_agent() {
        let world = World::new().with_codex(Some("0.174.0"));
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let file = prompt_file(&world, b"P");
        let claude = prepare(&proj, new(StageType::Po, &file), SESSION, NAME, &world.host)
            .unwrap()
            .argv();
        let codex = prepare(
            &proj,
            new_codex(StageType::Po, &file),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap()
        .argv();
        let maps = |argv: &[OsString]| {
            argv.iter()
                .filter(|arg| arg.to_string_lossy().ends_with("/.codex/rules"))
                .count()
        };
        assert_eq!(maps(&claude), 0);
        assert_eq!(maps(&codex), 1);
        for argv in [&claude, &codex] {
            assert_eq!(
                argv.iter().filter(|arg| *arg == "auth.openai.com").count(),
                1,
                "{argv:?}"
            );
        }
    }

    /// The refusals of a Codex agent, each with a clear message and nothing written: codex
    /// missing, older than the minimum, a version that can't be read; in the jail, without a home
    /// or a folder for the rules; out of it, a relative `CODEX_HOME`.
    #[test]
    fn a_codex_launch_is_refused_without_a_supported_codex() {
        let file_of = |world: &World| prompt_file(world, b"P");
        let refused = |world: World, conf: &str| {
            let proj = world.project("p", Some(conf));
            let file = file_of(&world);
            let err = prepare(
                &proj,
                new_codex(StageType::Po, &file),
                SESSION,
                NAME,
                &world.host,
            )
            .unwrap_err();
            assert!(!world.root.join("codex-home/rules").exists(), "{err}");
            assert!(!world.root.join("state/codex").exists(), "{err}");
            err
        };
        let off = full_conf("false", "");
        assert_eq!(
            refused(World::new().with_codex(None), &off),
            crate::codex::MISSING_MESSAGE
        );
        let old = refused(World::new().with_codex(Some("0.173.9")), &off);
        assert!(old.contains("0.173.9") && old.contains("0.174.0"), "{old}");
        let unreadable = refused(World::new().with_codex(Some("x")), &off);
        assert!(
            unreadable.contains("não consegui ler a versão do codex"),
            "{unreadable}"
        );
        let on = full_conf("true", "");
        let mut homeless = World::new().with_codex(Some("0.174.0"));
        homeless.host.jail.home = None;
        let err = refused(homeless, &on);
        assert!(err.contains("HOME"), "{err}");
        let mut stateless = World::new().with_codex(Some("0.174.0"));
        stateless.host.codex_rules_dir = None;
        let err = refused(stateless, &on);
        assert!(err.contains("regras do codex"), "{err}");
        let mut relative = World::new().with_codex(Some("0.174.0"));
        relative.host.codex_home = Some("codex-home".into());
        let err = refused(relative, &off);
        assert!(err.contains("CODEX_HOME"), "{err}");
    }

    /// Control: without codex in the PATH, a Claude agent still opens.
    #[test]
    fn a_claude_launch_does_not_need_codex() {
        let world = World::new().with_codex(None);
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let file = prompt_file(&world, b"P");
        let command =
            prepare(&proj, new(StageType::Po, &file), SESSION, NAME, &world.host).unwrap();
        assert_eq!(
            command.argv(),
            expected_argv(
                &proj,
                true,
                false,
                &expected_notice(true, None),
                &["--session-id", SESSION, "--name", NAME, "P"]
            )
        );
    }

    #[test]
    fn codex_lookup_prefers_the_first_index_and_can_use_the_default_home() {
        let world = World::new();
        let project = world.project("p", None);
        let cwd = project.canonicalize().unwrap();
        let cwd = cwd.to_str().unwrap();
        let home = Path::new(world.host.home.as_deref().unwrap()).join(".codex");
        let primary = Path::new(world.host.codex_home.as_deref().unwrap());
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(primary).unwrap();
        let marker = codex::marker("local");
        let default_index = codex::test_support::index(
            &home.join(index::INDEX_FILE),
            &[(SESSION, cwd, &marker, "/rollout")],
        );

        for host in [
            &world.host,
            &Host {
                codex_home: Some("".into()),
                ..world.host.clone()
            },
            &Host {
                codex_home: Some("relative".into()),
                ..world.host.clone()
            },
        ] {
            let lookup = codex_session(&project, "local", host).unwrap();
            assert_eq!(lookup.path, default_index);
            assert_eq!(lookup.result, index::Lookup::Found(SESSION.into()));
        }
        let file = codex::test_support::index(&primary.join(index::INDEX_FILE), &[]);
        let lookup = codex_session(&project, "local", &world.host).unwrap();
        assert_eq!(lookup.path, file);
        assert_eq!(lookup.result, index::Lookup::NotFound);
        std::fs::write(&file, "broken").unwrap();
        assert!(matches!(
            codex_session(&project, "local", &world.host)
                .unwrap()
                .result,
            index::Lookup::Unreadable(_)
        ));
    }

    #[test]
    fn codex_conversations_need_the_same_physical_directory_and_a_rollout() {
        let world = World::new();
        let project = world.project("p", None);
        let cwd = project.canonicalize().unwrap();
        let cwd = cwd.to_str().unwrap();
        let home = Path::new(world.host.codex_home.as_deref().unwrap());
        std::fs::create_dir_all(home).unwrap();
        let rollout = world.root.join("rollout.jsonl");
        std::fs::write(&rollout, "").unwrap();
        let rollout_path = rollout.to_str().unwrap();
        let other = "01a25336-098b-76c1-8bbe-5ae48613245f";
        let unknown = "01a25336-098b-76c1-8bbe-5ae486132450";
        let missing = "01a25336-098b-76c1-8bbe-5ae486132451";
        let has = |id| has_conversation(&project, id, Engine::Codex, &world.host);
        let link = |id| link_check(&project, id, Engine::Codex, &world.host);
        assert_eq!(has(SESSION), Ok(None));
        assert_eq!(link(SESSION), Ok(LinkCheck::Missing));
        let file = codex::test_support::index(
            &home.join(index::INDEX_FILE),
            &[
                (SESSION, cwd, "same", rollout_path),
                (other, "/other", "other", rollout_path),
                (unknown, "", "unknown", rollout_path),
                (missing, cwd, "missing", "/rollout-missing"),
            ],
        );
        assert_eq!(has(SESSION), Ok(Some(SESSION.into())));
        assert!(
            matches!(link(SESSION), Ok(LinkCheck::Ready { latest, age: 0..=2 }) if latest == SESSION)
        );
        for id in [
            other,
            unknown,
            missing,
            "01a25336-098b-76c1-8bbe-5ae486132452",
        ] {
            assert_eq!(has(id), Ok(None));
        }
        assert_eq!(link(other), Ok(LinkCheck::OtherCwd("/other".into())));
        assert_eq!(link(unknown), Ok(LinkCheck::UnknownCwd));
        assert_eq!(link(missing), Ok(LinkCheck::Missing));
        assert!(has("invalid").is_err());
        assert!(link("invalid").is_err());
        std::fs::write(file, "broken").unwrap();
        assert!(has(SESSION).is_err());
        assert!(link(SESSION).is_err());
    }

    /// NS-96: the message of a resume is the last argument of either engine; without it the argv
    /// is the one of before.
    #[test]
    fn a_resume_takes_a_message_of_the_operator() {
        let world = World::new().with_codex(Some("0.174.0"));
        let proj = world.project("p", Some(&full_conf("false", "")));
        for engine in [Engine::Claude, Engine::Codex] {
            let argv = |message| {
                let launch = Launch::Resume {
                    reads: &[],
                    variant: None,
                    stage: Stage::Review,
                    engine,
                    opened_key: Some("NS-1"),
                    holder_key: HolderKey::Ticket("NS-1"),
                    jail_off: false,
                    last_jail: Some(false),
                    message,
                };
                prepare(&proj, launch, SESSION, NAME, &world.host)
                    .unwrap()
                    .argv()
            };
            let mut expected = argv(None);
            expected.push("[nick] rodada\nfim".into());
            assert_eq!(
                argv(Some(b"[nick] rodada\nfim".as_slice())),
                expected,
                "{engine:?}"
            );
        }
    }

    fn resume_codex(
        stage: Stage,
        jail_off: bool,
        last_jail: Option<bool>,
        key: &str,
    ) -> Launch<'_> {
        Launch::Resume {
            reads: &[],
            variant: None,
            stage,
            engine: Engine::Codex,
            opened_key: Some("NS-1"),
            holder_key: HolderKey::Ticket(key),
            jail_off,
            last_jail,
            message: None,
        }
    }

    #[test]
    fn codex_prepare_resume_matches_the_argv_fixtures() {
        let world = World::new().with_codex(Some("0.174.0"));
        for (stage, jail, jail_off, file) in [
            (Stage::Po, false, false, "codex_resume.txt"),
            (
                Stage::Development,
                false,
                false,
                "codex_resume_development.txt",
            ),
            (Stage::Po, true, false, "codex_resume_jail.txt"),
            (
                Stage::Development,
                true,
                false,
                "codex_resume_jail_development.txt",
            ),
            (
                Stage::Development,
                true,
                true,
                "codex_resume_development.txt",
            ),
        ] {
            let effective = jail && !jail_off;
            let config = full_conf(
                if jail { "true" } else { "false" },
                if effective { ALL_ON } else { "" },
            );
            let project = world.project("p", Some(&config));
            let launch = resume_codex(stage, jail_off, Some(effective), "NS-1");
            let command = prepare(&project, launch, SESSION, NAME, &world.host).unwrap();
            let mut expected =
                expected_codex_argv(&world, effective, stage == Stage::Development, "unused");
            let program = expected.iter().position(|arg| arg == "codex").unwrap();
            expected.truncate(program + 1);
            for line in fixture(&format!("argv/{file}")).lines() {
                match line {
                    "<sessao>" => expected.push(SESSION.into()),
                    "<mensagem>" => {}
                    line => expected.push(line.into()),
                }
            }
            assert_eq!(
                command.argv(),
                expected,
                "{stage:?}, jail={jail}, jail_off={jail_off}"
            );
        }
    }

    #[test]
    fn codex_prepare_resume_sends_the_first_jail_notice_and_key_change() {
        let world = World::new().with_codex(Some("0.174.0"));
        let project = world.project("p", Some(&full_conf("true", ALL_ON)));
        let launch = resume_codex(Stage::Po, false, None, "NS-2");
        let argv = prepare(&project, launch, SESSION, NAME, &world.host)
            .unwrap()
            .argv();
        let id_notice = prompt::resume_id_notice(b"NS-1", b"NS-2", prompt::Holder::Ticket);
        let expected = format!(
            "{}\n\n{}\n\n{}",
            codex::RESUME_HEADER,
            expected_codex_notice(true),
            String::from_utf8_lossy(&id_notice).trim_end_matches('\n'),
        );
        assert_eq!(argv.last(), Some(&OsString::from(expected)));
        assert_eq!(argv[argv.len() - 2], SESSION);
    }

    #[test]
    fn codex_prepare_resume_refuses_invalid_ids_and_unsupported_programs_before_writing_rules() {
        for (version, session, reason) in [
            (
                Some("0.174.0"),
                "invalid",
                "Erro: a sessão do codex 'invalid' não é um UUID.",
            ),
            (None, SESSION, codex::MISSING_MESSAGE),
            (Some("0.173.9"), SESSION, "mais antiga que a mínima"),
        ] {
            let world = World::new().with_codex(version);
            let project = world.project("p", Some(&full_conf("false", "")));
            let error = prepare(
                &project,
                resume_codex(Stage::Po, false, None, "NS-1"),
                session,
                NAME,
                &world.host,
            )
            .unwrap_err();
            assert!(error.contains(reason), "{error}");
            assert!(!world.root.join("codex-home/rules").exists());
            assert!(!world.root.join("state/codex").exists());
        }
    }

    #[test]
    fn a_codex_resume_uses_the_recorded_jail_in_its_message() {
        let world = World::new().with_codex(Some("0.174.0"));
        let proj = world.project("p", Some(&full_conf("false", ALL_ON)));
        let launch = Launch::Resume {
            reads: &[],
            variant: None,
            stage: Stage::Po,
            engine: Engine::Codex,
            opened_key: Some("NS-1"),
            holder_key: HolderKey::Ticket("NS-1"),
            jail_off: false,
            last_jail: Some(true),
            message: None,
        };
        let resume = prepare(&proj, launch, SESSION, NAME, &world.host);
        assert!(resume.is_ok(), "{resume:?}");
        let argv = resume.unwrap().argv();
        assert_eq!(&argv[..2], &["codex", "resume"]);
        assert_eq!(argv[argv.len() - 2], SESSION);
        assert!(
            argv.last()
                .unwrap()
                .to_string_lossy()
                .contains(crate::codex::JAIL_OFF_NOTICE)
        );
        assert!(
            !argv
                .iter()
                .any(|arg| arg.to_string_lossy().contains("developer_instructions"))
        );
        assert!(world.root.join("codex-home/rules/nick.rules").is_file());
    }

    #[test]
    fn a_launch_out_of_the_jail_runs_claude_with_the_skeleton() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", ALL_ON)));
        let file = prompt_file(&world, b"P1\nP2\n\n\n");
        for kind in StageType::ALL {
            let command = prepare(&proj, new(kind, &file), SESSION, NAME, &world.host).unwrap();
            assert_eq!(
                command.argv(),
                expected_argv(
                    &proj,
                    false,
                    kind == StageType::Development,
                    &expected_notice(false, None),
                    &["--session-id", SESSION, "--name", NAME, "P1\nP2"]
                ),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_launch_in_the_jail_runs_ai_jail_with_the_options_then_claude() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let file = prompt_file(&world, b"P");
        for kind in [
            StageType::PoDiscussion,
            StageType::PoEpicPlan,
            StageType::Development,
        ] {
            let command = prepare(&proj, new(kind, &file), SESSION, NAME, &world.host).unwrap();
            assert_eq!(
                command.argv(),
                expected_argv(
                    &proj,
                    true,
                    kind == StageType::Development,
                    &expected_notice(true, None),
                    &["--session-id", SESSION, "--name", NAME, "P"]
                ),
                "{kind:?}"
            );
            assert_eq!(
                command.argv()[1],
                "--no-save-config",
                "the options of the nick first"
            );
        }
    }

    // ---- the suite before the Review (NS-96) ----

    fn one_check(value: &str) -> Check {
        checks::parse(value.as_bytes()).unwrap().remove(0)
    }

    /// Out of the jail, with no command.
    fn no_suite() -> Suite {
        Suite {
            checks: vec![],
            timeout: std::time::Duration::ZERO,
            invalid_timeout: false,
            jail: JailPolicy::default(),
            venv: None,
        }
    }

    #[test]
    fn a_check_out_of_the_jail_runs_the_program_of_the_project() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let suite = review_suite(&proj, &world.host).unwrap();
        let command =
            prepare_check(&proj, &one_check("cargo test --lib"), &suite, &world.host).unwrap();
        assert_eq!(command.argv(), ["cargo", "test", "--lib"]);
        assert_eq!(command.dir, proj);
        assert!(
            proj.join(".nick/.gitignore").is_file(),
            "the tree of the nick"
        );
        // Without a PTY: the cwd and the PWD at the project, no TERM.
        let built = headless_command(command, &world.host);
        assert_eq!(built.get_current_dir(), Some(proj.as_path()));
        assert!(built.get_envs().any(|(k, v)| k == "TERM" && v.is_none()));
    }

    /// With the jail, the options of any agent of the project, then `--` and the program.
    #[test]
    fn a_check_in_the_jail_runs_ai_jail_with_the_options_then_the_program() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let suite = review_suite(&proj, &world.host).unwrap();
        let command = prepare_check(&proj, &one_check("make test"), &suite, &world.host).unwrap();
        let mut expected = jail_prefix(expected_argv(&proj, true, false, "", &[]));
        expected.extend(["make".into(), "test".into()]);
        assert_eq!(command.argv(), expected);
        assert_eq!(expected[0], "ai-jail");
    }

    /// The isolation of a suite is the one it started with: the jail turned off (or on), or
    /// opened to one more host, in the middle refuses the next command.
    #[test]
    fn a_jail_changed_in_the_middle_refuses_the_next_command() {
        let world = World::new();
        let conf = |jail: &str, hosts: &str| {
            full_conf(jail, "").replace(
                "JAIL_ALLOW_HOSTS=\"\"",
                &format!("JAIL_ALLOW_HOSTS=\"{hosts}\""),
            )
        };
        let proj = world.project("p", Some(&conf("true", "a.com")));
        let write = |text: String| fs::write(proj.join(".nick/nick.conf"), text).unwrap();
        let suite = review_suite(&proj, &world.host).unwrap();
        let next = |suite: &Suite| prepare_check(&proj, &one_check("true"), suite, &world.host);
        assert!(next(&suite).is_ok());
        for (enabled, hosts) in [("false", "a.com"), ("true", "a.com b.com")] {
            write(conf(enabled, hosts));
            let err = next(&suite).unwrap_err();
            assert!(err.contains("a configuração da jail mudou"), "{err}");
        }
        write(conf("false", ""));
        let off = review_suite(&proj, &world.host).unwrap();
        write(conf("true", ""));
        assert!(next(&off).is_err());
    }

    /// A broken jail refuses the suite as it refuses an agent, before anything is written.
    #[test]
    fn a_broken_jail_refuses_the_suite() {
        let world = World::new().without_ai_jail();
        let conf = full_conf("true", "REVIEW_CHECKS=\"make test\"\n");
        let proj = world.project("p", Some(&conf));
        let expected = check(&proj, &world.host).unwrap_err();
        assert!(expected.contains("ai-jail não encontrado no PATH."));
        assert_eq!(
            prepare_check(&proj, &one_check("true"), &no_suite(), &world.host).unwrap_err(),
            expected
        );
        assert_eq!(review_suite(&proj, &world.host).unwrap_err(), expected);
        assert_eq!(snapshot(&proj).len(), 2, "only .nick/ and the config");
    }

    // ---- the virtualenv of the project (NS-109) ----

    /// Only the exact "false" turns it off.
    #[test]
    fn the_suite_has_the_venv_of_the_project_unless_the_key_is_false() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let venv = |conf: String| {
            fs::write(proj.join(".nick/nick.conf"), conf).unwrap();
            review_suite(&proj, &world.host).unwrap().venv
        };
        assert_eq!(venv(full_conf("false", "")), None, "no folder");
        make_venv(&proj.join("venv"));
        let line = |value: &str| format!("{}=\"{value}\"\n", checks::VENV_KEY);
        let absent = full_conf("false", "").replace(&line(""), "");
        assert!(!absent.contains(checks::VENV_KEY));
        assert_eq!(venv(absent), Some(Venv::Plain));
        for (value, expected) in [
            ("", Some(Venv::Plain)),
            ("true", Some(Venv::Plain)),
            ("sim", Some(Venv::Plain)),
            ("False", Some(Venv::Plain)),
            ("false", None),
        ] {
            assert_eq!(venv(full_conf("true", &line(value))), expected, "{value}");
        }
    }

    /// The environment `headless_command` changes, sorted.
    fn changes(command: AgentCommand, host: &Host) -> Vec<(String, Option<String>)> {
        let text = |os: &OsStr| os.to_str().unwrap().to_string();
        headless_command(command, host)
            .get_envs()
            .map(|(name, value)| (text(name), value.map(text)))
            .collect()
    }

    /// Out of the jail, the environment of the command itself: its `bin/` first in the PATH.
    #[test]
    fn a_venv_out_of_the_jail_is_the_environment_of_the_command() {
        let mut world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        make_venv(&proj.join(".venv"));
        let p = proj.to_str().unwrap();
        let inner = format!("{p}/.venv/bin");
        for (path, expected) in [
            (Some("/usr/bin:/bin"), format!("{inner}:/usr/bin:/bin")),
            // An empty entry would be the cwd.
            (Some(""), inner.clone()),
            (None, inner.clone()),
        ] {
            world.host.probe.path = path.map(OsString::from);
            let suite = review_suite(&proj, &world.host).unwrap();
            let command =
                prepare_check(&proj, &one_check("pytest -q"), &suite, &world.host).unwrap();
            assert_eq!(command.argv(), ["pytest", "-q"]);
            let expected = [
                ("COLORTERM", None),
                ("PATH", Some(expected.as_str())),
                ("PWD", Some(p)),
                ("PYTHONHOME", None),
                ("TERM", None),
                ("VIRTUAL_ENV", Some(&format!("{p}/.venv"))),
            ]
            .map(|(name, value)| (name.to_string(), value.map(String::from)));
            assert_eq!(changes(command, &world.host), expected, "{path:?}");
        }
    }

    /// The value of `--env <name>=` in the options of the jail, all before the `--`.
    fn jail_env(argv: &[OsString], name: &str) -> Vec<String> {
        let end = argv.iter().position(|arg| arg == "--").unwrap();
        argv[..end]
            .windows(2)
            .filter(|pair| pair[0] == "--env")
            .filter_map(|pair| pair[1].to_str().unwrap().strip_prefix(&format!("{name}=")))
            .map(String::from)
            .collect()
    }

    /// In the jail the venv is only of what runs inside: the process `ai-jail` never sees it, nor
    /// any program of the project, also when the nick was opened with the venv active.
    #[test]
    fn a_venv_in_the_jail_never_reaches_the_process_of_the_jail() {
        let mut world = World::new();
        let proj = world.project("p", Some(&full_conf("true", "")));
        make_venv(&proj.join(".venv"));
        let p = proj.to_str().unwrap().to_string();
        let inner = format!("{p}/.venv/bin");
        let system = world
            .host
            .probe
            .path
            .clone()
            .unwrap()
            .into_string()
            .unwrap();
        for (path, active) in [(system.clone(), false), (format!("{inner}:{system}"), true)] {
            world.host.probe.path = Some(path.clone().into());
            for (key, venv) in [("true", Some(Venv::Hidden)), ("false", None)] {
                let conf = format!("{ALL_ON}{}=\"{key}\"\n", checks::VENV_KEY);
                let conf = full_conf("true", &conf);
                fs::write(proj.join(".nick/nick.conf"), conf).unwrap();
                let suite = review_suite(&proj, &world.host).unwrap();
                assert_eq!(suite.venv, venv);
                let command =
                    prepare_check(&proj, &one_check("make test"), &suite, &world.host).unwrap();
                let argv = command.argv();
                assert_eq!(argv[0], "ai-jail");
                assert_eq!(argv[argv.len() - 3..], ["--", "make", "test"]);
                let (root, inside) = match venv {
                    Some(_) => (vec![format!("{p}/.venv")], vec![format!("{inner}:{path}")]),
                    // The filter took something out: the command still sees what it saw.
                    None if active => (vec![], vec![path.clone()]),
                    None => (vec![], vec![]),
                };
                assert_eq!(jail_env(&argv, "VIRTUAL_ENV"), root, "{key} {active}");
                assert_eq!(jail_env(&argv, "PATH"), inside, "{key} {active}");
                if !active && venv.is_none() {
                    let mut today = jail_prefix(expected_argv(&proj, true, false, "", &[]));
                    today.extend(["make".into(), "test".into()]);
                    assert_eq!(argv, today, "with no venv, the argv of before");
                }
                let expected = [
                    ("COLORTERM", None),
                    ("PATH", Some(system.as_str())),
                    ("PWD", Some(p.as_str())),
                    ("TERM", None),
                ]
                .map(|(name, value)| (name.to_string(), value.map(String::from)));
                assert_eq!(changes(command, &world.host), expected, "{key} {active}");
            }
        }
    }

    #[test]
    fn the_suite_of_a_project_comes_from_its_config() {
        let world = World::new();
        let conf = |extra: &str| full_conf("false", extra);
        let proj = world.project("p", Some(&conf("")));
        let minutes = |n: u64| std::time::Duration::from_secs(n * 60);
        assert_eq!(
            review_suite(&proj, &world.host).unwrap(),
            Suite {
                checks: vec![],
                timeout: minutes(30),
                invalid_timeout: false,
                jail: JailPolicy::default(),
                venv: None,
            }
        );
        let write = |text: String| fs::write(proj.join(".nick/nick.conf"), text).unwrap();
        write(full_conf(
            "true",
            "REVIEW_CHECKS=\"make test; false\"\nREVIEW_CHECKS_TIMEOUT=\"5\"\n",
        ));
        let suite = review_suite(&proj, &world.host).unwrap();
        assert_eq!(suite.checks, [one_check("make test"), one_check("false")]);
        assert_eq!((suite.timeout, suite.jail.enabled), (minutes(5), true));
        write(conf("REVIEW_CHECKS_TIMEOUT=\"x\"\n"));
        assert!(review_suite(&proj, &world.host).unwrap().invalid_timeout);
        write(conf("REVIEW_CHECKS=\"a\x07\"\n"));
        let err = review_suite(&proj, &world.host).unwrap_err();
        assert!(err.contains("caractere de controle"), "{err}");
    }

    /// The prompt as the `$(cat)` of the old script read it: the NULs dropped, then every final
    /// line break; the file must be a readable file that is not empty.
    #[test]
    fn the_prompt_is_read_as_the_command_substitution_of_bash() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let file = prompt_file(&world, b"a\0b\n\0\n\n");
        let command =
            prepare(&proj, new(StageType::Po, &file), SESSION, NAME, &world.host).unwrap();
        assert_eq!(command.argv().last().unwrap(), "ab");
        let bytes = prompt_file(&world, b"\xff\n");
        let command = prepare(
            &proj,
            new(StageType::Po, &bytes),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        assert_eq!(
            command.argv().last().unwrap().as_bytes(),
            b"\xff",
            "bytes as they are"
        );
        let empty = prompt_file(&world, b"");
        let missing = world.root.join("nao-existe.md");
        for bad in [empty.as_path(), missing.as_path(), world.root.as_path()] {
            assert_eq!(
                prepare(&proj, new(StageType::Po, bad), SESSION, NAME, &world.host)
                    .map(|c| c.argv()),
                Err(format!(
                    "Erro: o --prompt-file {} não é um arquivo legível e não vazio.",
                    bad.display()
                ))
            );
        }
        assert_eq!(
            prepare(&proj, new(StageType::Po, &file), "", NAME, &world.host).map(|c| c.argv()),
            Err("Erro: informe o --session-id <uuid> (não vazio).".to_string())
        );
        assert_eq!(
            prepare(&proj, new(StageType::Po, &file), SESSION, "", &world.host).map(|c| c.argv()),
            Err("Erro: informe o --name <nome> (não vazio).".to_string())
        );
    }

    /// The .nick/ tree is created in a launch and in a resume (C1), never when the check fails.
    #[test]
    fn the_tree_of_the_nick_is_created_by_the_launch_and_the_resume() {
        let world = World::new();
        let file = prompt_file(&world, b"P");
        let launched = world.project("a", Some(&full_conf("false", "")));
        prepare(
            &launched,
            new(StageType::Po, &file),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        let resumed = world.project("b", Some(&full_conf("false", "")));
        prepare(
            &resumed,
            resume(Stage::Po, None, HolderKey::Ticket("NS-1"), false),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        for proj in [&launched, &resumed] {
            assert_eq!(
                fs::read_to_string(proj.join(".nick/.gitignore")).unwrap(),
                "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n"
            );
            assert!(proj.join(".nick/troca").is_dir() && proj.join(".nick/docs").is_dir());
        }
        let broken = world.project("c", Some("JAIL_ENABLED=\"true\"\nJAIL_CLIPBOARD=\"xyz\"\n"));
        assert!(
            prepare(
                &broken,
                new(StageType::Po, &file),
                SESSION,
                NAME,
                &world.host
            )
            .is_err()
        );
        assert!(!broken.join(".nick/troca").exists(), "nothing created");
        // The error of the tree, with the physical path.
        let blocked = world.project("d", Some(&full_conf("false", "")));
        fs::write(blocked.join(".nick/troca"), "x").unwrap();
        assert_eq!(
            prepare(
                &blocked,
                new(StageType::Po, &file),
                SESSION,
                NAME,
                &world.host
            )
            .map(|c| c.argv()),
            Err(format!(
                "Erro: não foi possível criar a estrutura .nick/ (.gitignore, troca/ e docs/) em {}.",
                blocked.display()
            ))
        );
    }

    fn resume<'a>(
        stage: Stage,
        opened_key: Option<&'a str>,
        holder_key: HolderKey<'a>,
        jail_off: bool,
    ) -> Launch<'a> {
        Launch::Resume {
            reads: &[],
            variant: None,
            stage,
            engine: Engine::Claude,
            opened_key,
            holder_key,
            jail_off,
            last_jail: None,
            message: None,
        }
    }

    #[test]
    fn a_resume_runs_claude_in_its_conversation_with_no_prompt() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let tail = ["--resume", SESSION, "--name", NAME];
        for stage in Stage::ALL {
            let command = prepare(
                &proj,
                resume(stage, Some("NS-1"), HolderKey::Ticket("NS-1"), false),
                SESSION,
                NAME,
                &world.host,
            )
            .unwrap();
            assert_eq!(
                command.argv(),
                expected_argv(
                    &proj,
                    true,
                    stage == Stage::Development,
                    &expected_notice(true, None),
                    &tail
                ),
                "{stage:?}"
            );
        }
        // Without the opened key: no notice of a new ID.
        let command = prepare(
            &proj,
            resume(Stage::Po, None, HolderKey::Ticket("NS-2"), false),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        assert_eq!(
            command.argv(),
            expected_argv(&proj, true, false, &expected_notice(true, None), &tail)
        );
    }

    /// The ID changed after the conversation started: the notice of the ticket, or of the epic
    /// (NS-40), last, after a blank line.
    #[test]
    fn a_resume_whose_id_changed_tells_the_new_folder() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let tail = ["--resume", SESSION, "--name", NAME];
        let ticket = "O ID deste ticket mudou de NS-1 para NS-9 depois que esta conversa começou. A pasta do ticket agora é .nick/docs/NS-9/ (antes era .nick/docs/NS-1/): use o caminho novo para o plano, o review e os artefatos.";
        let command = prepare(
            &proj,
            resume(
                Stage::TechLeader,
                Some("NS-1"),
                HolderKey::Ticket("NS-9"),
                false,
            ),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        assert_eq!(
            command.argv(),
            expected_argv(
                &proj,
                false,
                false,
                &expected_notice(false, Some(ticket)),
                &tail
            )
        );
        let epic = "O ID deste épico mudou de E-1 para E-2 depois que esta conversa começou. A pasta do épico agora é .nick/docs/E-2/ (antes era .nick/docs/E-1/): use o caminho novo para o plano e os artefatos.";
        let command = prepare(
            &proj,
            resume(Stage::Po, Some("E-1"), HolderKey::Epic("E-2"), false),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        assert_eq!(
            command.argv(),
            expected_argv(
                &proj,
                false,
                false,
                &expected_notice(false, Some(epic)),
                &tail
            )
        );
    }

    /// NS-57: `--no-jail` turns the jail off only after its check with the JAIL_ENABLED of the
    /// project (a broken jail still fails); then claude runs directly, with no notice of the jail.
    #[test]
    fn a_resume_out_of_the_jail_runs_claude_after_the_check_of_the_jail() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let tail = ["--resume", SESSION, "--name", NAME];
        let command = prepare(
            &proj,
            resume(Stage::Development, None, HolderKey::Ticket("NS-1"), true),
            SESSION,
            NAME,
            &world.host,
        )
        .unwrap();
        assert_eq!(
            command.argv(),
            expected_argv(&proj, false, true, &expected_notice(false, None), &tail)
        );
        let world = world.without_ai_jail();
        let err = prepare(
            &proj,
            resume(Stage::Po, None, HolderKey::Ticket("NS-1"), true),
            SESSION,
            NAME,
            &world.host,
        )
        .map(|c| c.argv())
        .unwrap_err();
        assert!(err.contains("ai-jail não encontrado no PATH."), "{err}");
    }

    /// The IDs of a resume by the rule of the nick, before the config: the one of now and the
    /// one it was opened with (an empty one included).
    #[test]
    fn a_resume_checks_its_ids_before_the_config() {
        let world = World::new();
        let proj = world.project("p", None);
        let invalid = format!("Erro: {}", tickets::INVALID_ID_MESSAGE);
        for launch in [
            resume(Stage::Po, None, HolderKey::Ticket("a b"), false),
            resume(Stage::Po, Some(""), HolderKey::Ticket("NS-1"), false),
            resume(Stage::Po, Some("../x"), HolderKey::Epic("E-1"), false),
        ] {
            assert_eq!(
                prepare(&proj, launch, SESSION, NAME, &world.host).map(|c| c.argv()),
                Err(invalid.clone()),
                "{launch:?}"
            );
        }
        assert_eq!(
            prepare(
                &proj,
                resume(Stage::Po, None, HolderKey::Ticket(""), false),
                SESSION,
                NAME,
                &world.host
            )
            .map(|c| c.argv()),
            Err("Erro: informe o --ticket-id <id>.".to_string())
        );
        assert_eq!(
            prepare(
                &proj,
                resume(Stage::Po, None, HolderKey::Epic(""), false),
                SESSION,
                NAME,
                &world.host
            )
            .map(|c| c.argv()),
            Err("Erro: informe o --epic-id <id>.".to_string())
        );
        assert!(
            prepare(
                &proj,
                resume(Stage::Po, None, HolderKey::Ticket("NS-1"), false),
                SESSION,
                NAME,
                &world.host
            )
            .map(|c| c.argv())
            .unwrap_err()
            .starts_with("Erro: não há configuração do projeto em ")
        );
    }

    /// The command of the PTY: the program and its arguments as prepared, the cwd at the project
    /// and the terminal of the nick.
    #[test]
    fn the_pty_command_runs_the_argv_in_the_project() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("true", ALL_ON)));
        let file = prompt_file(&world, b"P");
        let command =
            prepare(&proj, new(StageType::Po, &file), SESSION, NAME, &world.host).unwrap();
        let argv = command.argv();
        let pty = pty_command(command);
        let got: Vec<OsString> = pty.get_argv().clone();
        assert_eq!(got, argv);
        assert_eq!(got[0], "ai-jail");
        assert_eq!(
            pty.get_cwd().map(OsString::from),
            Some(proj.clone().into_os_string())
        );
        assert_eq!(pty.get_env("TERM"), Some(OsStr::new("xterm-256color")));
        assert_eq!(pty.get_env("COLORTERM"), Some(OsStr::new("truecolor")));
        assert_eq!(pty.get_env("PWD"), Some(proj.as_os_str()));
    }

    /// Decision of the analyst (NS-81, paridade.md): the PWD of the agent is the physical project,
    /// as the bash in between gave it (never the PWD of the nick, another dir); the cwd too, by a
    /// link.
    #[test]
    fn the_pty_command_runs_in_the_physical_project_with_its_pwd() {
        let world = World::new();
        let proj = world.project("p", Some(&full_conf("false", "")));
        let link = world.root.join("atalho");
        std::os::unix::fs::symlink(&proj, &link).unwrap();
        let file = prompt_file(&world, b"P");
        let command =
            prepare(&link, new(StageType::Po, &file), SESSION, NAME, &world.host).unwrap();
        let pty = pty_command(command);
        assert_eq!(
            pty.get_cwd().map(OsString::from),
            Some(proj.clone().into_os_string())
        );
        assert_eq!(pty.get_env("PWD"), Some(proj.as_os_str()));
    }

    // ---- jira_url (the --jira-url of the old script, NS-53) ----

    #[test]
    fn jira_url_reads_only_the_config() {
        let world = World::new();
        let proj = world.project("p", None);
        assert_eq!(jira_url(&proj), None, "no config");
        assert!(!proj.join(".nick").exists(), "nothing created");
        let proj = world.project("p", Some("JAIL_ENABLED=\"false\"\n"));
        assert_eq!(jira_url(&proj), None, "no key");
        fs::write(
            proj.join(".nick/nick.conf"),
            "JAIL_ENABLED=\"true\"\nJAIL_CLIPBOARD=\"xyz\"\nJIRA_URL=\"https://j/browse/\"\n",
        )
        .unwrap();
        assert!(
            check(&proj, &world.host).is_err(),
            "control: the jail is broken"
        );
        assert_eq!(
            jira_url(&proj),
            Some("https://j/browse/".to_string()),
            "a broken jail never hides the links"
        );
        fs::write(
            proj.join(".nick/nick.conf"),
            b"JIRA_URL=\"https://j/\xff\"\n",
        )
        .unwrap();
        assert_eq!(jira_url(&proj), None, "not UTF-8");
        // Only the old file: None.
        let old = world.project("old", None);
        fs::write(old.join(".nick.conf"), "JIRA_URL=\"https://j/\"\n").unwrap();
        assert_eq!(jira_url(&old), None);
    }

    /// NS-82: the config of a project for the TUI, by the reading of `jira_url` (the old file,
    /// the file, its reading): its bytes, its values, the keys it lacks and the JIRA_URL.
    #[test]
    fn project_config_gives_the_bytes_the_values_and_the_missing_keys() {
        let world = World::new();
        let text = "JIRA_URL=\"https://j/browse/\"\nTDD_ENABLED=\"talvez\"\nJAIL_ENABLED=true\n";
        let proj = world.project("p", Some(text));
        let got = project_config(&proj).unwrap();
        assert_eq!(got.bytes, text.as_bytes());
        assert_eq!(
            got.values,
            [
                ("JIRA_URL", b"https://j/browse/".to_vec()),
                ("TDD_ENABLED", b"talvez".to_vec())
            ]
        );
        // JAIL_ENABLED has a malformed line: present, not missing (5.4: only missing keys count).
        let missing: Vec<&str> = config::NICK_KEYS
            .iter()
            .map(|k| k.name)
            .filter(|n| !["JIRA_URL", "TDD_ENABLED", "JAIL_ENABLED"].contains(n))
            .collect();
        assert_eq!(got.missing, missing);
        assert_eq!(got.jira_url.as_deref(), Some("https://j/browse/"));
        // The same through a link: the physical project is read.
        let link = world.root.join("atalho");
        std::os::unix::fs::symlink(&proj, &link).unwrap();
        assert_eq!(project_config(&link), Ok(got));
        // A complete file lacks nothing.
        fs::write(proj.join(".nick/nick.conf"), config::skeleton(&[])).unwrap();
        assert_eq!(project_config(&proj).unwrap().missing, Vec::<&str>::new());
        // No config, only the old file: the errors of the check, nothing created.
        let none = world.project("none", None);
        assert!(
            project_config(&none)
                .unwrap_err()
                .contains("Crie-a pelo nick")
        );
        assert!(!none.join(".nick").exists());
        fs::write(none.join(".nick.conf"), "").unwrap();
        assert!(project_config(&none).unwrap_err().contains("mv .nick.conf"));
    }

    // ---- has_conversation and link_check (NS-39, NS-50, NS-62) ----

    const SESSION: &str = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";

    /// The folder of claude for `dir`, as claude names it.
    fn claude_folder(world: &World, dir: &Path) -> PathBuf {
        let name: String = dir
            .display()
            .to_string()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        world.root.join("claude/projects").join(name)
    }

    fn continued(from: &str, to: &str) -> String {
        format!(
            "{{\"type\":\"continued-in\",\"timestamp\":\"2026-11-21T14:41:33.908Z\",\
             \"sessionId\":\"{from}\",\"continuedInSessionId\":\"{to}\"}}\n"
        )
    }

    #[test]
    fn has_conversation_follows_the_chain_in_the_folder_of_the_physical_path() {
        let world = World::new();
        let proj = world.project("meu proj", None);
        let link = world.root.join("atalho");
        std::os::unix::fs::symlink(&proj, &link).unwrap();
        assert_eq!(
            has_conversation(&link, SESSION, Engine::Claude, &world.host),
            Ok(None),
            "no config needed"
        );
        let folder = claude_folder(&world, &proj);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{SESSION}.jsonl")), "{}\n").unwrap();
        assert_eq!(
            has_conversation(&link, SESSION, Engine::Claude, &world.host),
            Ok(Some(SESSION.to_string()))
        );
        let next = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a61";
        fs::write(
            folder.join(format!("{SESSION}.jsonl")),
            continued(SESSION, next),
        )
        .unwrap();
        fs::write(folder.join(format!("{next}.jsonl")), "{}\n").unwrap();
        assert_eq!(
            has_conversation(&link, SESSION, Engine::Claude, &world.host),
            Ok(Some(next.to_string()))
        );
        assert_eq!(fs::read_dir(&proj).unwrap().count(), 0, "nothing written");
        assert_eq!(
            has_conversation(&proj, "", Engine::Claude, &world.host),
            Err(
                "Erro: informe o --has-conversation <uuid> (não vazio), sem outros argumentos."
                    .to_string()
            )
        );
    }

    /// `${CLAUDE_CONFIG_DIR:-$HOME/.claude}`: an empty one counts as missing.
    #[test]
    fn the_folder_of_claude_falls_back_to_the_home() {
        let mut world = World::new();
        let proj = world.project("p", None);
        world.host.claude_config_dir = Some(OsString::new());
        let folder = {
            let name: String = proj
                .display()
                .to_string()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            world.root.join("home/.claude/projects").join(name)
        };
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{SESSION}.jsonl")), "{}\n").unwrap();
        assert_eq!(
            has_conversation(&proj, SESSION, Engine::Claude, &world.host),
            Ok(Some(SESSION.to_string()))
        );
        world.host.claude_config_dir = None;
        assert_eq!(
            has_conversation(&proj, SESSION, Engine::Claude, &world.host),
            Ok(Some(SESSION.to_string()))
        );
        world.host.home = None;
        assert!(
            has_conversation(&proj, SESSION, Engine::Claude, &world.host)
                .unwrap_err()
                .starts_with("Erro: ")
        );
    }

    fn conversation(cwd: &Path) -> String {
        format!(
            "{{\"type\":\"mode\",\"mode\":\"normal\",\"sessionId\":\"{SESSION}\"}}\n\
             {{\"parentUuid\":null,\"type\":\"user\",\"cwd\":\"{}\",\"sessionId\":\"{SESSION}\"}}\n",
            cwd.display()
        )
    }

    #[test]
    fn link_check_gives_each_answer() {
        let world = World::new();
        let proj = world.project("meu-app", None);
        let other = world.project("meu_app", None);
        assert_eq!(
            link_check(&proj, SESSION, Engine::Claude, &world.host),
            Ok(LinkCheck::Missing)
        );
        let folder = claude_folder(&world, &proj);
        assert_eq!(
            folder,
            claude_folder(&world, &other),
            "the same folder of claude"
        );
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("{SESSION}.jsonl"));
        fs::write(&file, "{}\n").unwrap();
        assert_eq!(
            link_check(&proj, SESSION, Engine::Claude, &world.host),
            Ok(LinkCheck::UnknownCwd)
        );
        fs::write(&file, conversation(&other)).unwrap();
        assert_eq!(
            link_check(&proj, SESSION, Engine::Claude, &world.host),
            Ok(LinkCheck::OtherCwd(other.display().to_string()))
        );
        fs::write(&file, conversation(&proj)).unwrap();
        let Ok(LinkCheck::Ready { latest, age }) =
            link_check(&proj, SESSION, Engine::Claude, &world.host)
        else {
            panic!("ready");
        };
        assert_eq!(latest, SESSION);
        assert!(age < 60, "{age}");
        // A date in the future: 0.
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(future)
            .unwrap();
        assert_eq!(
            link_check(&proj, SESSION, Engine::Claude, &world.host),
            Ok(LinkCheck::Ready {
                latest: SESSION.to_string(),
                age: 0
            })
        );
        assert_eq!(fs::read_dir(&proj).unwrap().count(), 0, "nothing written");
        for bad in ["X", "", &SESSION.to_uppercase(), &format!("{SESSION}\n")] {
            assert_eq!(
                link_check(&proj, bad, Engine::Claude, &world.host),
                Err(
                    "Erro: informe o --link-check <uuid> (um UUID minúsculo), sem outros \
                     argumentos."
                        .to_string()
                ),
                "{bad:?}"
            );
        }
    }

    /// The age is the one of the last session of the chain (NS-50), whose file is the one to be
    /// resumed; a file of it that can't be stated is the error of before.
    #[test]
    fn link_check_dates_the_last_session_of_the_chain() {
        let world = World::new();
        let proj = world.project("p", None);
        let folder = claude_folder(&world, &proj);
        fs::create_dir_all(&folder).unwrap();
        let next = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a61";
        let mut first = conversation(&proj);
        first.push_str(&continued(SESSION, next));
        fs::write(folder.join(format!("{SESSION}.jsonl")), first).unwrap();
        let next_file = folder.join(format!("{next}.jsonl"));
        fs::write(&next_file, "{}\n").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(500);
        fs::File::options()
            .write(true)
            .open(&next_file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let Ok(LinkCheck::Ready { latest, age }) =
            link_check(&proj, SESSION, Engine::Claude, &world.host)
        else {
            panic!("ready");
        };
        assert_eq!(latest, next);
        assert!((500..560).contains(&age), "{age}");
    }
}
