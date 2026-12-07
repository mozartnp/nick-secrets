//! The hidden subcommand `nick __bridge <piece> <operation> [args]` (NS-77, decision D1 of the
//! epic NS-76): while the launcher is bash (until the R5), each library ported to Rust is called
//! by bin/nick-agent through the binary, in the place of the bash it replaces. Temporary: it
//! goes away in the R5, with the bash side of each bridge (lib/<piece>/bridge.sh). Not shown in
//! the usage of `nick`: it is no text for the user, so a wrong use is an internal error, with the
//! code 2.
//!
//! The protocol is by lines and strict, in the style of `--check` (launch.rs: `parse_check`):
//! - `__bridge config load <file>`: what config_load did. One line `KEY=value` on stdout for
//!   each key that got a value, in the order of the registry, with its final value (bytes as
//!   they are: a value never has a line break, the reader is by line, nor a NUL, which it drops);
//!   the three warnings on stderr, byte by byte as bash wrote them; exit 0. A file that can't be
//!   read: `Erro: não consegui ler <file>: <reason>.` and exit 1.
//! - `__bridge config legacy-check <dir>`: what config_cwd_legacy_check did, with `<dir>` as the
//!   $PWD of bash (the logical path, which the message shows): nothing on stdout, the message on
//!   stderr, exit 0 or 1.
//! - `__bridge prompt ...` (NS-78): the piece of the prompt (prompt.rs), in the place of the
//!   old auto_scrum/prompt.sh of bash:
//!   - `render <type> <12 options>`: the prompt of `<type>` (one of the 8 keys of `StageType`) on
//!     stdout, as bytes, exit 0. The 12 options (`RENDER_OPTIONS`) are required, each exactly
//!     once, in any order, with a value (empty allowed): missing, repeated or extra is a usage
//!     error, so no value is ever lost in silence.
//!   - `jira-id-valid <id>`: nothing printed, exit 0 when `tickets::jira_id_valid` takes `<id>`, 1
//!     otherwise (an ID that is not UTF-8 included).
//!   - `resume-notice <old> <new> ticket|epic`: the notice and a line break on stdout, exit 0.
//!   - `logs-dir`: the dir of the prompt logs (the NICK_PROMPT_LOGS_DIR of the environment) and a
//!     line break on stdout, exit 0; when it is not absolute, the error on stderr, exit 1.
//!   - `legacy-plan <id>`: the warnings of a plan in the old place, relative to the cwd of the
//!     process, on stderr, in the collation of the locale of the environment, exit 0.
//!
//!   In `render`, `resume-notice` and `logs-dir`, a stdout that can't be written (a full disk, an
//!   I/O error) gives `Erro: não consegui escrever a saída: <reason>.` on stderr and exit 1, never
//!   a silent 0 (`write_out`).
//! - `__bridge claude ...` (NS-79): the piece of Claude Code (src/claude/), in the place of the old
//!   lib/claude/ of bash. Each operation prints on stdout, as bytes, and exits 0, or 1 when the
//!   stdout can't be written (`write_out`):
//!   - `settings`: the rules (`claude::SETTINGS`) as they are;
//!   - `permission-notice`: the instruction of the NS-41 (`claude::permission_notice`);
//!   - `conversation-file <config_dir> <dir> <session>`: the path and a line break;
//!   - `conversation-latest <config_dir> <dir> <session>`: the last session of the chain and a line
//!     break;
//!   - `conversation-cwd <file>`: the cwd and a line break, or only the line break when it is
//!     unknown.
//!
//! - `__bridge jail ...` (NS-80): the piece of the jail (src/jail/), in the place of the old
//!   lib/jail/ of bash. A stdout that can't be written gives 1 (`write_out`):
//!   - `mcp-hosts <jira> <sentry>`: the hosts of the MCPs and a line break, exit 0;
//!   - `check <enabled> <clipboard> <hosts> <ports> <conf_path> <shared>`: with the jail on and
//!     the check passing, the Landlock state and a line break on stdout, exit 0; with the jail
//!     off, nothing, exit 0; otherwise the error on stderr, exit 1. It runs the ai-jail of the
//!     PATH of the environment and reads its HOME, PLAYWRIGHT_BROWSERS_PATH and TMPDIR;
//!   - `status <enabled> <clipboard> <landlock>`: the status line, exit 0; the brando level in
//!     red only when the stdout is a terminal and NO_COLOR is unset or empty;
//!   - `notice <hosts> <ports>`: the notice to the agent, exit 0 (reads HOME and
//!     PLAYWRIGHT_BROWSERS_PATH);
//!   - `options <clipboard> <hosts> <ports>`: each option of ai-jail followed by a NUL (decision
//!     B2: a path with a line break stays one argument), exit 0 (reads HOME and
//!     PLAYWRIGHT_BROWSERS_PATH);
//!   - `requirements`: what the jail needs on this machine, exit 0 (the PATH of the environment,
//!     `uname(2)` and /etc/os-release).
//!
//! Called by `handle_args` of main.rs before anything of the TUI (no database, no state dir).

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::ExitCode;

use crate::claude;
use crate::config::{self, Legacy};
use crate::jail;
use crate::prompt::{self, Answers, Flags, Holder};
use crate::stages::StageType;
use crate::tickets;

/// The usage of the bridge, in the internal error.
const USAGE: &str = "esperado __bridge config load <arquivo>, __bridge config legacy-check \
     <diretório>, __bridge prompt render <tipo> <opções>, __bridge prompt jira-id-valid <id>, \
     __bridge prompt resume-notice <antigo> <novo> ticket|epic, __bridge prompt logs-dir, \
     __bridge prompt legacy-plan <id>, __bridge claude settings, __bridge claude \
     permission-notice, __bridge claude conversation-file <config> <diretório> <sessão>, \
     __bridge claude conversation-latest <config> <diretório> <sessão>, __bridge claude \
     conversation-cwd <arquivo>, __bridge jail mcp-hosts <jira> <sentry>, __bridge jail check \
     <enabled> <clipboard> <hosts> <portas> <conf> <shared>, __bridge jail status <enabled> \
     <clipboard> <landlock>, __bridge jail notice <hosts> <portas>, __bridge jail options \
     <clipboard> <hosts> <portas> ou __bridge jail requirements.";

/// The options of `prompt render`, all required.
const RENDER_OPTIONS: [&str; 12] = [
    "--title",
    "--description",
    "--jira-id",
    "--jira-link",
    "--sentry-link",
    "--plan-path",
    "--review-path",
    "--stack-description",
    "--sentry-enabled",
    "--permission-enabled",
    "--production-enabled",
    "--tdd-enabled",
];

/// Runs `nick __bridge <args>` (`args` without the `__bridge`) and gives the exit code.
pub fn run(args: &[OsString]) -> ExitCode {
    let args: Vec<&[u8]> = args.iter().map(|arg| arg.as_bytes()).collect();
    match args.as_slice() {
        [b"config", b"load", file] => load(OsStr::from_bytes(file)),
        [b"config", b"legacy-check", dir] => legacy_check(OsStr::from_bytes(dir)),
        [b"prompt", b"render", kind, options @ ..] => match render_input(kind, options) {
            Some((kind, answers, flags)) => write_out(&prompt::render(kind, &answers, &flags)),
            None => usage_error(),
        },
        [b"prompt", b"jira-id-valid", id] => {
            match std::str::from_utf8(id).is_ok_and(tickets::jira_id_valid) {
                true => ExitCode::SUCCESS,
                false => ExitCode::FAILURE,
            }
        }
        [b"prompt", b"resume-notice", old, new, holder] => {
            let holder = match *holder {
                b"ticket" => Holder::Ticket,
                b"epic" => Holder::Epic,
                _ => return usage_error(),
            };
            let mut notice = prompt::resume_id_notice(old, new, holder);
            notice.push(b'\n');
            write_out(&notice)
        }
        [b"prompt", b"logs-dir"] => {
            match prompt::logs_dir(std::env::var_os("NICK_PROMPT_LOGS_DIR").as_deref()) {
                Ok(dir) => write_line(dir.into_os_string()),
                Err(message) => {
                    write_err(format!("{message}\n").as_bytes());
                    ExitCode::FAILURE
                }
            }
        }
        [b"prompt", b"legacy-plan", id] => {
            prompt::use_collation_of_the_environment();
            write_err(&prompt::legacy_plan_warnings(Path::new("."), id));
            ExitCode::SUCCESS
        }
        [b"claude", b"settings"] => write_out(claude::SETTINGS.as_bytes()),
        [b"claude", b"permission-notice"] => write_out(claude::permission_notice().as_bytes()),
        [b"claude", b"conversation-file", config_dir, dir, session] => {
            let file = claude::conversation_file(
                OsStr::from_bytes(config_dir),
                OsStr::from_bytes(dir),
                OsStr::from_bytes(session),
            );
            write_line(file.into_os_string())
        }
        [b"claude", b"conversation-latest", config_dir, dir, session] => {
            write_line(claude::conversation_latest(
                OsStr::from_bytes(config_dir),
                OsStr::from_bytes(dir),
                OsStr::from_bytes(session),
            ))
        }
        [b"claude", b"conversation-cwd", file] => write_line(
            claude::conversation_cwd(Path::new(OsStr::from_bytes(file))).unwrap_or_default(),
        ),
        [b"jail", b"mcp-hosts", jira, sentry] => {
            let mut hosts = jail::mcp_hosts(jira, sentry);
            hosts.push(b'\n');
            write_out(&hosts)
        }
        [
            b"jail",
            b"check",
            enabled,
            clipboard,
            hosts,
            ports,
            conf_path,
            shared,
        ] => {
            let input = jail::CheckInput {
                enabled,
                clipboard,
                hosts,
                ports,
                conf_path,
                shared,
            };
            match jail::check(
                &input,
                &jail::Env::from_process(),
                &jail::Probe::from_process(),
            ) {
                Ok(landlock) if landlock.is_empty() => ExitCode::SUCCESS,
                Ok(landlock) => write_out(format!("{landlock}\n").as_bytes()),
                Err(message) => {
                    write_err(&message);
                    ExitCode::FAILURE
                }
            }
        }
        [b"jail", b"status", enabled, clipboard, landlock] => write_out(&jail::status_line(
            enabled,
            clipboard,
            landlock,
            status_color(),
        )),
        [b"jail", b"notice", hosts, ports] => write_out(&jail::agent_notice(
            hosts,
            ports,
            &jail::Env::from_process(),
        )),
        [b"jail", b"options", clipboard, hosts, ports] => {
            let mut out = Vec::new();
            for option in jail::options(clipboard, hosts, ports, &jail::Env::from_process()) {
                out.extend_from_slice(option.as_bytes());
                out.push(0);
            }
            write_out(&out)
        }
        [b"jail", b"requirements"] => write_out(&jail::Probe::from_process().requirements()),
        _ => usage_error(),
    }
}

/// Whether `jail status` paints the brando level red: its stdout is a terminal and NO_COLOR is
/// unset or empty (the no-color.org convention), so pipes and logs stay plain.
fn status_color() -> bool {
    use std::io::IsTerminal;
    std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
}

/// `value` and a line break, by `write_out`.
fn write_line(value: OsString) -> ExitCode {
    let mut line = value.into_vec();
    line.push(b'\n');
    write_out(&line)
}

/// A wrong use of the bridge: the internal error, exit 2.
fn usage_error() -> ExitCode {
    eprintln!("Erro: uso interno do nick: {USAGE}");
    ExitCode::from(2)
}

/// The input of `prompt render <kind> <options>`: `None` (a usage error) when the type is not one
/// of `StageType`, or when an option is unknown, repeated, without a value or missing.
fn render_input(kind: &[u8], options: &[&[u8]]) -> Option<(StageType, Answers, Flags)> {
    let kind = StageType::ALL
        .into_iter()
        .find(|k| k.key().as_bytes() == kind)?;
    if options.len() != 2 * RENDER_OPTIONS.len() {
        return None;
    }
    let mut values: [Option<Vec<u8>>; 12] = Default::default();
    for pair in options.chunks(2) {
        let index = RENDER_OPTIONS
            .iter()
            .position(|option| option.as_bytes() == pair[0])?;
        if values[index].replace(pair[1].to_vec()).is_some() {
            return None;
        }
    }
    let [
        title,
        description,
        jira_id,
        jira_link,
        sentry_link,
        plan_path,
        review_path,
        stack_description,
        sentry_enabled,
        permission_enabled,
        production_enabled,
        tdd_enabled,
    ] = values.map(Option::unwrap_or_default);
    Some((
        kind,
        Answers {
            title,
            description,
            jira_id,
            jira_link,
            sentry_link,
            plan_path,
            review_path,
        },
        Flags {
            stack_description,
            sentry_enabled,
            permission_enabled,
            production_enabled,
            tdd_enabled,
        },
    ))
}

/// `__bridge config load <file>`.
fn load(file: &OsStr) -> ExitCode {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(err) => {
            let mut message = b"Erro: n\xc3\xa3o consegui ler ".to_vec();
            message.extend_from_slice(file.as_bytes());
            message.extend_from_slice(format!(": {err}.\n").as_bytes());
            write_err(&message);
            return ExitCode::FAILURE;
        }
    };
    let loaded = config::load(file.as_bytes(), &bytes);
    let mut out = Vec::new();
    for (key, value) in &loaded.values {
        out.extend_from_slice(key.as_bytes());
        out.push(b'=');
        out.extend_from_slice(value);
        out.push(b'\n');
    }
    let _ = std::io::stdout().lock().write_all(&out);
    write_err(&loaded.warnings);
    ExitCode::SUCCESS
}

/// `__bridge config legacy-check <dir>`.
fn legacy_check(dir: &OsStr) -> ExitCode {
    match config::legacy_check(dir, Path::exists) {
        Legacy::Silent => ExitCode::SUCCESS,
        Legacy::Warning(message) => {
            write_err(&message);
            ExitCode::SUCCESS
        }
        Legacy::Error(message) => {
            write_err(&message);
            ExitCode::FAILURE
        }
    }
}

/// Writes `bytes` on stdout, as they are, and flushes: exit 0 only when every byte was written.
/// A failure (a full disk under the dir of the logs, an I/O error) prints
/// `Erro: não consegui escrever a saída: <reason>.` on stderr and exits 1, as envsubst did with
/// its "erro de escrita" (NS-78, review): the launcher then never opens an agent with an empty or
/// cut prompt.
fn write_out(bytes: &[u8]) -> ExitCode {
    let mut out = std::io::stdout().lock();
    match out.write_all(bytes).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            write_err(format!("Erro: não consegui escrever a saída: {err}.\n").as_bytes());
            ExitCode::FAILURE
        }
    }
}

/// Writes `bytes` on stderr, as they are.
fn write_err(bytes: &[u8]) {
    let _ = std::io::stderr().lock().write_all(bytes);
}
