//! Everything that is specific to the Codex CLI (NS-70, the second engine of the epic NS-65, beside
//! src/claude/ and never through an abstraction made in advance: the launcher chooses by a `match`
//! on the `Engine`). The two engines are alike in little: claude takes its rules inline
//! (`--settings`), a session id and a name; codex takes its rules from a file, its settings by
//! `-c`, and no id (the nick marks the prompt instead, decision P1 of the plan of the NS-70).
//!
//! `nick.rules`, next to this file, is the translation of src/claude/permissions.json (the single
//! source of the rules) into the execpolicy of codex (`prefix_rule`, Starlark): each rule cites, in
//! its `justification`, the rules of the permissions.json it translates (tests/codex.rs checks it
//! both ways). It is embedded with `include_str!`, so a missing, empty or blank file breaks the
//! build, as the rules of claude (decision A1 of the NS-79). Codex reads rules only from the
//! `rules/` folder of a config layer, never from the command line, so the launcher writes them
//! (`write_rules`) on every opening of a Codex agent: in a folder of the nick mapped read-only over
//! `~/.codex/rules` with the jail (`jail::codex_options`), or into `rules_target` without it.

pub mod index;

pub mod usage;

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use crate::agents::Stage;
use crate::jail::RunVersion;

/// The content of `nick.rules`, as it is.
pub const RULES: &str = include_str!("nick.rules");

// The rules can never be empty: an empty or blank file breaks the build (decision A1 of the NS-79).
const _: () = assert!(
    !crate::claude::is_blank(RULES.as_bytes()),
    "src/codex/nick.rules is empty: the nick never opens codex without the rules"
);

/// The program of a Codex agent, looked up in the PATH (the only place of the crate with its
/// name: the launcher takes it from here).
pub const PROGRAM: &str = "codex";

/// The name of the file of the rules in the `rules/` folder of codex. Only this file is ever
/// written there: the other files of the folder are the user's.
pub const RULES_FILE_NAME: &str = "nick.rules";

/// The oldest codex the nick supports: the one of the spike NS-69 and of the proofs of the NS-70
/// (codex updates itself, and the rules, the `-c` keys and the sessions are internal details that
/// may change). Only a minimum, with no ceiling of a series (the ticket asks only the minimum).
pub const VERSION_MIN: &str = "0.174.0";

/// The endpoints of the remote MCP servers of a project (the same hosts of `jail::mcp_hosts`).
pub const JIRA_MCP_URL: &str = "https://mcp.atlassian.com/v2/mcp";
pub const SENTRY_MCP_URL: &str = "https://mcp.sentry.dev/mcp";

/// The refusal of a Codex agent when codex is not in the PATH.
pub const MISSING_MESSAGE: &str =
    "O codex não está no PATH: instale-o (ver docs/motores.md#codex) ou use outro motor.";

/// The name of the rules in the notice of the NS-41 for codex: the rules are the nick's (the
/// translation of the ones of Claude Code), so the notice names neither engine.
const NEUTRAL_RULES: &str = "regras de permissão do nick (deny e ask)";
/// What the notice of claude says in its place.
const CLAUDE_RULES: &str = "regras de permissão do Claude Code (deny e ask)";

/// The instruction of the NS-41 for a Codex agent: the text of `claude::permission_notice`, the
/// single copy of it in the repository, with the name of the rules swapped for a neutral one
/// (`NEUTRAL_RULES`), exactly once.
pub fn permission_notice() -> String {
    crate::claude::permission_notice().replacen(CLAUDE_RULES, NEUTRAL_RULES, 1)
}

/// `text` as a basic string of TOML (`"..."`), the value of a `-c key=value` of codex: `\` and `"`
/// escaped, a line break as `\n`, a tab as `\t` and every other control character (U+0000 to
/// U+001F and U+007F) as `\uXXXX`. A literal string (`'''...'''`, the one of the spike) can't hold
/// every text: the notice of the jail has paths of the machine, which may have `'''`.
pub fn toml_basic_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\u{0}'..='\u{1f}' | '\u{7f}' => out.push_str(&format!("\\u{:04X}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The marker of a Codex agent in the first line of its prompt (decision P1 of the NS-70): codex
/// does not let the nick choose the id of its session, so the id the nick generated for the agent
/// goes in the prompt, where the index of codex (`threads.title` in `state_5.sqlite`) and the
/// first message of the rollout keep it, for the NS-85 to find the session.
pub fn marker(session_id: &str) -> String {
    format!("[nick-agent {session_id}]")
}

/// The MCP servers of a project (`JIRA_ENABLED` and `SENTRY_ENABLED` equal to `"true"`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mcp {
    pub jira: bool,
    pub sentry: bool,
}

/// The arguments of codex for an agent of `stage` (the launcher puts them after `codex`, alone or
/// behind ai-jail), in this order:
/// 1. `--no-daemon`, then the mode: `--sandbox <mode>` and `-c approval_policy="on-request"`
///    (explicit, so a `"never"` in the `config.toml` of the user, which turns every ask into a
///    refusal, does not win; `"untrusted"` is refused by codex 0.174.0);
/// 2. `--disable apps` to disable the ChatGPT account connectors, then `-c developer_instructions=<instructions>`, as a basic string of TOML;
/// 3. `-c project_doc_fallback_filenames=["CLAUDE.md"]` (the `CLAUDE.md` of the project, when it
///    has no `AGENTS.md`);
/// 4. `-c mcp_oauth_credentials_store="file"` and the MCP servers of the project;
/// 5. `--`, then the prompt, with the marker of the session (`marker`) as its first line: a prompt
///    that starts with `-` is never read as an option.
///
/// The only place of the crate with the flags of codex (a structural test, tests/agent.rs).
pub fn args(
    stage: Stage,
    jail_on: bool,
    instructions: &[u8],
    session_id: &str,
    prompt: &[u8],
    mcp: Mcp,
    variant: Option<&crate::variants::Applied>,
) -> Vec<OsString> {
    let mut argv = mode_args(stage, jail_on);
    instructions_args(&mut argv, instructions);
    append_project_args(&mut argv, mcp);
    append_variant(&mut argv, variant);
    let mut first = format!("{}\n", marker(session_id)).into_bytes();
    first.extend_from_slice(prompt);
    argv.extend(["--".into(), OsString::from_vec(first)]);
    argv
}

/// `-c developer_instructions=<instructions>`, as a basic string of TOML.
fn instructions_args(argv: &mut Vec<OsString>, instructions: &[u8]) {
    argv.extend([
        "-c".into(),
        format!(
            "developer_instructions={}",
            toml_basic_string(&String::from_utf8_lossy(instructions))
        )
        .into(),
    ]);
}

/// The arguments of `codex exec` for a run without interaction of the controlled repetition
/// (NS-105), the sibling of `args`, in this order: `exec --json` (the events, `thread.started`
/// with the id of the session among them), the sandbox (`danger-full-access` in the jail, whose
/// bwrap does not start inside ai-jail; `workspace-write` out of it, so the agent writes its plan
/// or review in the repository thrown away), `-c approval_policy="never"` (no operator to approve;
/// an ask of the rules becomes a refusal), `--disable apps`, the instructions, the options of the
/// project and its MCPs (`mcp`), the variant and `--` with the prompt, without the marker of
/// `args` (codex gives the id). No `--output-last-message`: the last message is the
/// `agent_message` of the `--json`, so codex writes no file out of its cwd (with the jail, a file
/// out of it is not mounted; review of the NS-105, item 3). No `--no-daemon` (`codex exec`
/// has no such flag, spike F0) and no `--ephemeral`: the rollout is what the NS-90 reads.
pub fn exec_args(
    jail_on: bool,
    instructions: &[u8],
    prompt: &[u8],
    variant: Option<&crate::variants::Applied>,
    mcp: Mcp,
) -> Vec<OsString> {
    let sandbox = if jail_on {
        "danger-full-access"
    } else {
        "workspace-write"
    };
    let mut argv: Vec<OsString> = vec![
        "exec".into(),
        "--json".into(),
        "--sandbox".into(),
        sandbox.into(),
        "-c".into(),
        "approval_policy=\"never\"".into(),
        "--disable".into(),
        "apps".into(),
    ];
    instructions_args(&mut argv, instructions);
    append_project_args(&mut argv, mcp);
    append_variant(&mut argv, variant);
    argv.extend(["--".into(), OsString::from_vec(prompt.to_vec())]);
    argv
}

pub fn judge_args(
    instructions: &[u8],
    prompt: &[u8],
    variant: &crate::variants::Applied,
) -> Vec<OsString> {
    let mut args = vec![
        "exec",
        "--json",
        "--sandbox",
        "read-only",
        "--ignore-user-config",
        "--skip-git-repo-check",
        "-c",
        "approval_policy=\"never\"",
        "--disable",
        "apps",
        "--disable",
        "shell_tool",
        "--disable",
        "unified_exec",
        "--output-schema",
        "schema.json",
        "-o",
        "resposta.json",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    instructions_args(&mut args, instructions);
    append_variant(&mut args, Some(variant));
    args.extend(["--".into(), OsString::from_vec(prompt.to_vec())]);
    args
}

fn mode_args(stage: Stage, jail_on: bool) -> Vec<OsString> {
    let development = stage == Stage::Development;
    // Spike NS-69, step 2, and manual proof 12 of the NS-70: the sandbox of codex (bwrap) does not
    // start inside the one of ai-jail (even `ls` fails in `read-only`), so with the jail the
    // boundary is ai-jail and codex runs with full access, in every stage. Out of the jail, outside
    // the Development stage, `read-only` reads freely and asks before each write.
    let sandbox = match (jail_on, development) {
        (true, _) => "danger-full-access",
        (false, true) => "workspace-write",
        (false, false) => "read-only",
    };
    // Manual proof 7 of the NS-70: the `-c` overrides already keep codex off its shared
    // background server (it warns "Running without the shared background server" on every
    // start); `--no-daemon` says so and drops the warning.
    // Review of the NS-70, finding 2: without the override, the `approval_policy` of the
    // `config.toml` of the user is the one in effect.
    vec![
        "--no-daemon".into(),
        "--sandbox".into(),
        sandbox.into(),
        "-c".into(),
        "approval_policy=\"on-request\"".into(),
        "--disable".into(),
        "apps".into(),
    ]
}

fn append_project_args(argv: &mut Vec<OsString>, mcp: Mcp) {
    let mut config = |value: String| argv.extend(["-c".into(), value.into()]);
    config("project_doc_fallback_filenames=[\"CLAUDE.md\"]".into());
    config("mcp_oauth_credentials_store=\"file\"".into());
    if mcp.jira {
        config(format!("mcp_servers.jira.url=\"{JIRA_MCP_URL}\""));
    }
    if mcp.sentry {
        config(format!("mcp_servers.sentry.url=\"{SENTRY_MCP_URL}\""));
    }
}

pub fn resume_args(
    stage: Stage,
    jail_on: bool,
    session: &str,
    message: Option<&[u8]>,
    mcp: Mcp,
    variant: Option<&crate::variants::Applied>,
) -> Vec<OsString> {
    let mut argv = vec!["resume".into()];
    argv.extend(mode_args(stage, jail_on));
    append_project_args(&mut argv, mcp);
    append_variant(&mut argv, variant);
    argv.extend(["--".into(), session.into()]);
    if let Some(message) = message {
        argv.push(OsString::from_vec(message.to_vec()));
    }
    argv
}

pub const RESUME_HEADER: &str = "[nick] Aviso na retomada desta conversa. Leia, responda só \"ok\" e aguarde a próxima instrução do usuário.";
/// `RESUME_HEADER` when the operator already has a message for this resume (NS-96).
pub const RESUME_HEADER_WITH_MESSAGE: &str = "[nick] Aviso na retomada desta conversa. Leia o aviso e, depois, siga a mensagem do operador no fim.";
pub const JAIL_OFF_NOTICE: &str = "A jail do nick (ai-jail) está desligada nesta retomada. O aviso de jail anterior deixa de valer até o operador prender o agente de novo. As regras de permissão do nick e o sandbox do próprio codex continuam valendo.";

pub fn resume_message(
    last_jail: Option<bool>,
    jail_on: bool,
    jail_notice: &[u8],
    read_notice: Option<&[u8]>,
    id_notice: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let mut message = RESUME_HEADER.as_bytes().to_vec();
    let mut append = |part: &[u8]| {
        message.extend_from_slice(b"\n\n");
        message.extend_from_slice(&crate::jail::command_substitution(part.to_vec()));
    };
    if last_jail.is_none() {
        append(permission_notice().as_bytes());
    }
    if last_jail != Some(jail_on) {
        match (last_jail, jail_on) {
            (_, true) => append(jail_notice),
            (Some(true), false) => append(JAIL_OFF_NOTICE.as_bytes()),
            _ => {}
        }
    }
    if last_jail == Some(true)
        && jail_on
        && let Some(line) = read_notice
    {
        append(line);
    }
    if let Some(id_notice) = id_notice {
        append(id_notice);
    }
    (message.len() > RESUME_HEADER.len()).then_some(message)
}

/// The `notices` of a resume (`resume_message`) followed by the `message` of the operator
/// (NS-96): the header no longer asks to only answer and wait. Without notices, the message goes
/// alone.
pub fn resume_message_with(notices: Option<Vec<u8>>, message: &[u8]) -> Vec<u8> {
    let Some(notices) = notices else {
        return message.to_vec();
    };
    let parts = notices
        .strip_prefix(RESUME_HEADER.as_bytes())
        .unwrap_or(&notices);
    [
        RESUME_HEADER_WITH_MESSAGE.as_bytes(),
        parts,
        b"\n\n",
        message,
    ]
    .concat()
}

/// Where the rules go without the jail: `${CODEX_HOME:-$HOME/.codex}/rules/nick.rules` (an empty
/// value counts as missing, as the `CLAUDE_CONFIG_DIR` of claude). Without both, or with a
/// relative `CODEX_HOME`, an error.
pub fn rules_target(codex_home: Option<&OsStr>, home: Option<&OsStr>) -> Result<PathBuf, String> {
    Ok(home_dir(codex_home, home)?
        .join("rules")
        .join(RULES_FILE_NAME))
}

/// The configuration home selected by Codex and used by the launcher.
pub fn home_dir(codex_home: Option<&OsStr>, home: Option<&OsStr>) -> Result<PathBuf, String> {
    let dir = match (codex_home.filter(|dir| !dir.is_empty()), home) {
        // Review of the NS-70, finding 1: codex resolves a relative `CODEX_HOME` from its own
        // folder (the project), not from where the nick was started.
        (Some(dir), _) if Path::new(dir).is_relative() => {
            return Err(format!(
                "Erro: o CODEX_HOME é relativo ('{}'): o nick não sabe em que pasta o codex vai \
                 procurar as regras. Use um caminho absoluto no CODEX_HOME.",
                dir.to_string_lossy()
            ));
        }
        (Some(dir), _) => PathBuf::from(dir),
        (None, Some(home)) if !home.is_empty() => Path::new(home).join(".codex"),
        _ => {
            return Err(
                "Erro: não sei onde fica a pasta do codex: nem o CODEX_HOME nem o HOME \
                        estão definidos."
                    .to_string(),
            );
        }
    };
    Ok(dir)
}

/// Writes `RULES` into `path`, creating its folder when missing, only when the file has another
/// content (an equal one is not touched: its mtime stays). The write is atomic: a temporary file
/// in the same folder, renamed over `path`. Nothing else of the folder is touched. A failure is
/// the message for the alert "Agente não aberto", with the path.
pub fn write_rules(path: &Path) -> Result<(), String> {
    use std::io::Write;
    if std::fs::read(path).is_ok_and(|bytes| bytes == RULES.as_bytes()) {
        return Ok(());
    }
    let failed = |err: &dyn std::fmt::Display| {
        format!(
            "Erro: não consegui gravar as regras do codex em {}: {err}.",
            path.display()
        )
    };
    let dir = path
        .parent()
        .ok_or_else(|| failed(&"o caminho não tem pasta"))?;
    std::fs::create_dir_all(dir).map_err(|err| failed(&err))?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|err| failed(&err))?;
    temp.write_all(RULES.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|err| failed(&err))?;
    temp.persist(path).map_err(|err| failed(&err.error))?;
    Ok(())
}

/// The X.Y.Z version in `output`, the stdout of `codex --version` (`codex-cli 0.174.0`, one final
/// line break allowed), with the rules of `jail::version_of` (no leading zero, no suffix, at most 9
/// digits a part). None otherwise.
pub fn version_of(output: &[u8]) -> Option<Vec<u8>> {
    let text = output.strip_suffix(b"\n").unwrap_or(output);
    let version = text.strip_prefix(b"codex-cli ")?;
    crate::jail::parts_of(version)?;
    Some(version.to_vec())
}

/// Whether the version in `output` (`version_of`) is `VERSION_MIN` or later, compared as numbers.
pub fn version_supported(output: &[u8]) -> bool {
    let found = version_of(output).and_then(|version| crate::jail::parts_of(&version));
    match (found, crate::jail::parts_of(VERSION_MIN.as_bytes())) {
        (Some(found), Some(min)) => found >= min,
        _ => false,
    }
}

/// The checks of codex before a Codex agent opens: found in `path` (the PATH, the rule of
/// `deps::which_in_path`), and its `--version` (run by `run`: the launcher gives the one with the
/// time limit) answering a supported version. The refusal says what to do.
pub fn check_program(path: Option<&OsStr>, run: &RunVersion) -> Result<(), String> {
    let Some(found) = crate::deps::which_in_path(PROGRAM, path) else {
        return Err(MISSING_MESSAGE.to_string());
    };
    let mut command = std::process::Command::new(&found);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let shown = found.display();
    let output = match run(command) {
        None => {
            return Err(format!(
                "Erro: o codex em {shown} não respondeu ao --version a tempo. Confira a \
                 instalação (ver docs/motores.md#codex) ou use outro motor."
            ));
        }
        Some(Err(err)) => {
            return Err(format!(
                "Erro: não consegui rodar o codex em {shown}: {err}. Confira a instalação (ver \
                 docs/motores.md#codex) ou use outro motor."
            ));
        }
        Some(Ok(output)) => output,
    };
    let stdout = crate::jail::command_substitution(output.stdout);
    if output.status.success() && version_supported(&stdout) {
        return Ok(());
    }
    match version_of(&stdout).filter(|_| output.status.success()) {
        Some(version) => Err(format!(
            "Erro: o codex em {shown} é a versão {}, mais antiga que a mínima do nick \
             ({VERSION_MIN}). Atualize-o (codex update) ou use outro motor.",
            String::from_utf8_lossy(&version)
        )),
        None => Err(format!(
            "Erro: não consegui ler a versão do codex em {shown} (o codex --version respondeu \
             \"{}\"). O nick precisa do codex {VERSION_MIN} ou mais novo (ver docs/motores.md#codex).",
            String::from_utf8_lossy(&stdout)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    /// A file of bin/tests/fixtures/argv/.
    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../bin/tests/fixtures/argv")
                .join(name),
        )
        .unwrap()
    }

    // ---- the notice of the NS-41 ----

    /// The notice of codex is the captured one (the fixture), the one of claude with the name of
    /// the rules swapped.
    #[test]
    fn the_permission_notice_of_codex_is_the_fixture() {
        assert_eq!(permission_notice(), fixture("aviso_permissao_codex.txt"));
        assert!(!permission_notice().contains("Claude"));
        assert!(permission_notice().contains(NEUTRAL_RULES));
    }

    /// The swap happens exactly once: if the text of claude is rewritten without the name, this
    /// fails, instead of codex getting the name of claude.
    #[test]
    fn the_name_of_the_rules_is_swapped_exactly_once() {
        let claude = crate::claude::permission_notice();
        assert_eq!(claude.matches(CLAUDE_RULES).count(), 1);
        assert_eq!(permission_notice().matches(NEUTRAL_RULES).count(), 1);
        assert_eq!(
            permission_notice().replace(NEUTRAL_RULES, CLAUDE_RULES),
            claude,
            "nothing else changes"
        );
    }

    // ---- the TOML of the -c ----

    #[test]
    fn a_basic_string_of_toml_escapes_what_it_must() {
        for (text, expected) in [
            ("", "\"\""),
            ("olá ✓", "\"olá ✓\""),
            ("a \"b\" c", "\"a \\\"b\\\" c\""),
            ("C:\\x \\\\", "\"C:\\\\x \\\\\\\\\""),
            ("'''x'''", "\"'''x'''\""),
            ("um\ndois\n", "\"um\\ndois\\n\""),
            ("a\tb\rc", "\"a\\tb\\u000Dc\""),
            ("\u{1}\u{1f}\u{7f}", "\"\\u0001\\u001F\\u007F\""),
            ("\u{80}", "\"\u{80}\""),
        ] {
            assert_eq!(toml_basic_string(text), expected, "{text:?}");
        }
    }

    // ---- the version ----

    #[test]
    fn the_version_is_read_from_the_output_of_version() {
        let version = |output: &[u8]| {
            version_of(output)
                .map(|v| String::from_utf8(v).unwrap())
                .unwrap_or_default()
        };
        for (output, expected, supported) in [
            ("codex-cli 0.174.0", "0.174.0", true),
            ("codex-cli 0.174.0\n", "0.174.0", true),
            ("codex-cli 0.174.1", "0.174.1", true),
            ("codex-cli 0.175.0", "0.175.0", true),
            ("codex-cli 0.1000.0", "0.1000.0", true),
            ("codex-cli 1.0.0", "1.0.0", true),
            ("codex-cli 0.173.9", "0.173.9", false),
            ("codex-cli 0.99.0", "0.99.0", false),
            ("codex-cli 0.0.0", "0.0.0", false),
            ("", "", false),
            ("codex-cli", "", false),
            ("codex-cli ", "", false),
            ("codex 0.174.0", "", false),
            ("0.174.0", "", false),
            ("codex-cli 0.174", "", false),
            ("codex-cli 0.174.0-alpha.1", "", false),
            ("codex-cli 0.0174.0", "", false),
            ("codex-cli 0.174.0.1", "", false),
            ("codex-cli 0.174.0\n\n", "", false),
            ("codex-cli 0.174.0\ncodex-cli 0.174.0", "", false),
            ("codex-cli  0.174.0", "", false),
            ("Codex-cli 0.174.0", "", false),
            ("codex-cli 0.1234567890.0", "", false),
        ] {
            assert_eq!(version(output.as_bytes()), expected, "{output:?}");
            assert_eq!(
                version_supported(output.as_bytes()),
                supported,
                "{output:?}"
            );
        }
        assert_eq!(VERSION_MIN, "0.174.0");
        assert!(version_supported(
            format!("codex-cli {VERSION_MIN}").as_bytes()
        ));
    }

    /// An output of `--version` as `run` gives it, with the exit code `code`.
    fn output(code: i32, stdout: &str) -> Option<std::io::Result<std::process::Output>> {
        use std::os::unix::process::ExitStatusExt;
        Some(Ok(std::process::Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
        }))
    }

    /// A PATH with an executable `codex` (never run: `run` answers for it), and its path.
    fn path_with_codex() -> (tempfile::TempDir, OsString, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let codex = tmp.path().join("codex");
        std::fs::write(&codex, "").unwrap();
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = tmp.path().as_os_str().to_os_string();
        (tmp, path, codex)
    }

    /// The `--version` is asked of the path found, with the stdin at /dev/null and the stderr
    /// dropped (never the terminal of the TUI), and its answer decides.
    #[test]
    fn the_program_is_checked_by_its_path_and_its_version() {
        let (_tmp, path, codex) = path_with_codex();
        let asked = std::cell::RefCell::new(Vec::new());
        let run = |answer: Option<std::io::Result<std::process::Output>>| {
            let asked = &asked;
            let answer = std::cell::RefCell::new(answer);
            move |command: std::process::Command| {
                asked.borrow_mut().push((
                    command.get_program().to_os_string(),
                    command
                        .get_args()
                        .map(OsStr::to_os_string)
                        .collect::<Vec<_>>(),
                ));
                answer.borrow_mut().take()
            }
        };
        assert_eq!(
            check_program(Some(&path), &run(output(0, "codex-cli 0.174.0\n"))),
            Ok(())
        );
        assert_eq!(
            asked.borrow()[0],
            (
                codex.clone().into_os_string(),
                vec![OsString::from("--version")]
            )
        );
        let refused = |answer| check_program(Some(&path), &run(answer)).unwrap_err();
        let old = refused(output(0, "codex-cli 0.173.9\n"));
        assert!(
            old.contains("0.173.9") && old.contains(VERSION_MIN),
            "{old}"
        );
        let unreadable = refused(output(0, "versão estranha\n"));
        assert!(
            unreadable.contains("versão estranha") && unreadable.contains(VERSION_MIN),
            "{unreadable}"
        );
        let failed = refused(output(1, "codex-cli 0.174.0\n"));
        assert!(failed.contains(VERSION_MIN), "{failed}");
        let late = refused(None);
        assert!(late.contains("não respondeu"), "{late}");
        let gone = refused(Some(Err(std::io::Error::from(
            std::io::ErrorKind::PermissionDenied,
        ))));
        assert!(gone.contains(&codex.display().to_string()), "{gone}");
        // Not in the PATH: nothing is run.
        let before = asked.borrow().len();
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(
            check_program(Some(empty.path().as_os_str()), &run(None)),
            Err(MISSING_MESSAGE.to_string())
        );
        assert_eq!(
            check_program(None, &run(None)),
            Err(MISSING_MESSAGE.to_string())
        );
        assert_eq!(asked.borrow().len(), before, "no run without codex");
    }

    // ---- where the rules go, and their write ----

    #[test]
    fn the_target_of_the_rules_is_codex_home_or_the_home() {
        let os = |s: &str| Some(OsString::from(s));
        let target = |codex_home: Option<OsString>, home: Option<OsString>| {
            rules_target(codex_home.as_deref(), home.as_deref())
        };
        assert_eq!(
            target(os("/c"), os("/h")),
            Ok(PathBuf::from("/c/rules/nick.rules"))
        );
        assert_eq!(
            target(os(""), os("/h")),
            Ok(PathBuf::from("/h/.codex/rules/nick.rules")),
            "an empty CODEX_HOME counts as missing"
        );
        assert_eq!(
            target(None, os("/h")),
            Ok(PathBuf::from("/h/.codex/rules/nick.rules"))
        );
        assert!(target(None, None).is_err());
        assert!(target(os(""), None).is_err());
    }

    /// A relative `CODEX_HOME` is refused (review of the NS-70, finding 1): codex resolves it from
    /// its own folder (the project), the nick from where it was started, so the rules would go to
    /// a folder that codex does not read.
    #[test]
    fn a_relative_codex_home_is_refused() {
        for relative in ["codex-home", "./c", "../c"] {
            let err = rules_target(Some(OsStr::new(relative)), Some(OsStr::new("/h"))).unwrap_err();
            assert!(
                err.contains("CODEX_HOME") && err.contains(relative) && err.contains("absoluto"),
                "{err}"
            );
        }
    }

    fn mtime(path: &Path) -> std::time::SystemTime {
        std::fs::metadata(path).unwrap().modified().unwrap()
    }

    /// A time well in the past, so a rewrite is seen in the mtime.
    fn age(path: &Path) {
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(past)
            .unwrap();
    }

    #[test]
    fn the_rules_are_written_only_when_they_differ_and_nothing_else_is_touched() {
        let tmp = tempfile::tempdir().unwrap();
        let rules = tmp.path().join("home/.codex/rules");
        let file = rules.join(RULES_FILE_NAME);
        // Created with its folder.
        write_rules(&file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), RULES);
        // The user's rules beside it are never touched.
        let mine = rules.join("minhas.rules");
        std::fs::write(&mine, "# minhas\n").unwrap();
        // Equal: not rewritten (its mtime stays).
        age(&file);
        let before = mtime(&file);
        write_rules(&file).unwrap();
        assert_eq!(mtime(&file), before, "an equal file is not written");
        // Changed by hand: written again.
        std::fs::write(&file, "# mudado\n").unwrap();
        age(&file);
        write_rules(&file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), RULES);
        assert_ne!(mtime(&file), before);
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "# minhas\n");
        // Only the two files: no temporary one left.
        let mut names: Vec<_> = std::fs::read_dir(&rules)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["minhas.rules", "nick.rules"]);
    }

    #[test]
    fn a_failing_write_of_the_rules_says_where() {
        let tmp = tempfile::tempdir().unwrap();
        let blocker = tmp.path().join("arquivo");
        std::fs::write(&blocker, "x").unwrap();
        let file = blocker.join("rules/nick.rules");
        let err = write_rules(&file).unwrap_err();
        assert!(err.contains(&file.display().to_string()), "{err}");
        assert!(
            err.starts_with("Erro: não consegui gravar as regras do codex"),
            "{err}"
        );
    }

    // ---- the arguments ----

    const SESSION: &str = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";

    /// A skeleton of bin/tests/fixtures/argv/ (one argument per line): `<aviso>` is the TOML of
    /// `notice`, `<prompt>` the marker and `prompt`.
    fn skeleton(name: &str, notice: &str, prompt: &str) -> Vec<OsString> {
        fixture(name)
            .lines()
            .map(|line| {
                let line = line.replace("<aviso>", &toml_basic_string(notice));
                match line.as_str() {
                    "<prompt>" => OsString::from(format!("[nick-agent {SESSION}]\n{prompt}")),
                    _ => OsString::from(line),
                }
            })
            .collect()
    }

    /// The four modes (Development or not, with the jail or not), against the skeletons, with the
    /// MCPs of the case: off out of the jail, both on in it.
    #[test]
    fn the_args_of_codex_are_the_skeletons() {
        let notice = "aviso \"um\"\n\nda jail";
        for stage in Stage::ALL {
            for jail_on in [false, true] {
                let name = match (stage == Stage::Development, jail_on) {
                    (false, false) => "codex.txt",
                    (true, false) => "codex_development.txt",
                    (false, true) => "codex_jail.txt",
                    (true, true) => "codex_jail_development.txt",
                };
                let mcp = Mcp {
                    jira: jail_on,
                    sentry: jail_on,
                };
                assert_eq!(
                    args(
                        stage,
                        jail_on,
                        notice.as_bytes(),
                        SESSION,
                        b"-P1\nP2",
                        mcp,
                        None
                    ),
                    skeleton(name, notice, "-P1\nP2"),
                    "{stage:?} {jail_on}"
                );
            }
        }
    }

    /// NS-105: the argv of a run without interaction (`codex exec`), the skeletons
    /// `codex_exec.txt` and `codex_exec_jail.txt`: the JSON events, the sandbox (full access in
    /// the jail, `workspace-write` out of it: the agent writes its plan), `approval_policy="never"`
    /// (no operator to approve), the apps off, the notice, the options of the project without MCP,
    /// the variant and the prompt last after `--` (no file of the last message), without the
    /// marker (the id of the session comes from `thread.started`). No `--no-daemon` (`exec` has no
    /// such flag, spike F0) nor `--ephemeral` (the NS-90 reads the rollout).
    #[test]
    fn the_exec_args_of_codex_are_the_skeletons() {
        let notice = "aviso \"um\"\n\nda jail";
        for jail_on in [false, true] {
            let name = if jail_on {
                "codex_exec_jail.txt"
            } else {
                "codex_exec.txt"
            };
            let expected = |variant: &[&str]| -> Vec<OsString> {
                let mut argv = Vec::new();
                for line in fixture(name).lines() {
                    let line = line.replace("<aviso>", &toml_basic_string(notice));
                    match line.as_str() {
                        "<prompt>" => argv.push(OsString::from("-P1\nP2")),
                        "--" => {
                            argv.extend(variant.iter().map(OsString::from));
                            argv.push(line.into());
                        }
                        _ => argv.push(line.into()),
                    }
                }
                argv
            };
            assert_eq!(
                exec_args(jail_on, notice.as_bytes(), b"-P1\nP2", None, Mcp::default()),
                expected(&[]),
                "{jail_on}"
            );
            let v = crate::variants::Applied {
                model: "gpt-x".into(),
                effort: "high".into(),
            };
            assert_eq!(
                exec_args(
                    jail_on,
                    notice.as_bytes(),
                    b"-P1\nP2",
                    Some(&v),
                    Mcp::default()
                ),
                expected(&[
                    "-c",
                    "model=\"gpt-x\"",
                    "-c",
                    "model_reasoning_effort=\"high\""
                ]),
                "{jail_on}"
            );
            let argv = exec_args(jail_on, b"a", b"p", None, Mcp::default());
            assert_eq!(argv.iter().filter(|a| *a == "--").count(), 1);
            assert_eq!(
                argv.iter()
                    .filter(|a| a.to_string_lossy().contains("approval_policy"))
                    .count(),
                1
            );
            for absent in [
                "--no-daemon",
                "--ephemeral",
                "resume",
                "--output-last-message",
            ] {
                assert!(!argv.iter().any(|a| a == absent), "{absent}");
            }
            assert!(
                !argv
                    .iter()
                    .any(|a| a.to_string_lossy().contains("[nick-agent"))
            );
        }
        let mcp = exec_args(
            false,
            b"a",
            b"p",
            None,
            Mcp {
                jira: true,
                sentry: true,
            },
        );
        assert_eq!(
            mcp.iter()
                .filter(|a| a.to_string_lossy().starts_with("mcp_servers."))
                .count(),
            2,
            "the MCPs of the project, when the caller gives them"
        );
    }

    /// Each MCP of the project, alone, and none: in the order Jira, Sentry, before the `--`.
    #[test]
    fn each_mcp_server_goes_only_when_the_project_uses_it() {
        let servers = |mcp: Mcp| -> Vec<String> {
            args(Stage::Po, false, b"a", SESSION, b"p", mcp, None)
                .into_iter()
                .map(|arg| arg.into_string().unwrap())
                .filter(|arg| arg.starts_with("mcp_servers."))
                .collect()
        };
        let jira = format!("mcp_servers.jira.url=\"{JIRA_MCP_URL}\"");
        let sentry = format!("mcp_servers.sentry.url=\"{SENTRY_MCP_URL}\"");
        assert_eq!(servers(Mcp::default()), Vec::<String>::new());
        assert_eq!(
            servers(Mcp {
                jira: true,
                sentry: false
            }),
            [jira.as_str()]
        );
        assert_eq!(
            servers(Mcp {
                jira: false,
                sentry: true
            }),
            [sentry.as_str()]
        );
        assert_eq!(
            servers(Mcp {
                jira: true,
                sentry: true
            }),
            [jira, sentry]
        );
    }

    /// No mode ever turns the approvals off (`approval_policy="never"` makes every ask a refusal,
    /// spike NS-69, step 7), and the prompt is the last argument, after a single `--`.
    #[test]
    fn no_argv_says_never_and_the_prompt_comes_last_after_the_separator() {
        for stage in Stage::ALL {
            for jail_on in [false, true] {
                let argv = args(stage, jail_on, b"a", SESSION, b"-p", Mcp::default(), None);
                assert!(
                    !argv
                        .iter()
                        .any(|arg| arg.to_string_lossy().contains("never")),
                    "{argv:?}"
                );
                assert_eq!(argv.iter().filter(|arg| *arg == "--").count(), 1);
                assert_eq!(argv[argv.len() - 2], "--");
                assert_eq!(
                    argv.last().unwrap(),
                    &OsString::from(format!("{}\n-p", marker(SESSION)))
                );
            }
        }
    }

    /// Every argv sets `approval_policy="on-request"` right after the mode, so the asks of the
    /// rules stay asks even when the `config.toml` of the user says `"never"` (an override of the
    /// command line wins over the file; review of the NS-70, finding 2). Never `"untrusted"`, which
    /// codex 0.174.0 refuses at start (the agent dies with code 1; manual proof 12 of the NS-70).
    #[test]
    fn every_argv_asks_on_request_right_after_the_mode() {
        for stage in Stage::ALL {
            for jail_on in [false, true] {
                let argv = args(stage, jail_on, b"a", SESSION, b"p", Mcp::default(), None);
                assert_eq!(
                    &argv[3..5],
                    ["-c", "approval_policy=\"on-request\""],
                    "{stage:?} {jail_on}: {argv:?}"
                );
                assert_eq!(
                    argv.iter()
                        .filter(|arg| arg.to_string_lossy().contains("approval_policy"))
                        .count(),
                    1,
                    "{stage:?} {jail_on}: {argv:?}"
                );
            }
        }
    }

    /// The bytes of the prompt are kept as they are; the notice, which a TOML string can't hold
    /// unless it is UTF-8, has an invalid byte replaced (U+FFFD).
    #[test]
    fn the_prompt_keeps_its_bytes_and_the_notice_is_text() {
        let argv = args(
            Stage::Po,
            false,
            b"x\xff",
            SESSION,
            b"p\xff",
            Mcp::default(),
            None,
        );
        let mut prompt = format!("{}\n", marker(SESSION)).into_bytes();
        prompt.extend_from_slice(b"p\xff");
        assert_eq!(argv.last().unwrap().as_bytes(), prompt.as_slice());
        assert!(argv.contains(&OsString::from("developer_instructions=\"x\u{fffd}\"")));
    }

    #[test]
    fn the_marker_is_the_id_of_the_agent_in_brackets() {
        assert_eq!(marker(SESSION), format!("[nick-agent {SESSION}]"));
    }
}

#[cfg(test)]
mod resume_tests {
    use super::*;

    #[test]
    fn resume_argv_matches_the_four_skeletons() {
        let fixtures = [
            (
                Stage::Po,
                false,
                include_str!("../../../bin/tests/fixtures/argv/codex_resume.txt"),
            ),
            (
                Stage::Development,
                false,
                include_str!("../../../bin/tests/fixtures/argv/codex_resume_development.txt"),
            ),
            (
                Stage::Po,
                true,
                include_str!("../../../bin/tests/fixtures/argv/codex_resume_jail.txt"),
            ),
            (
                Stage::Development,
                true,
                include_str!("../../../bin/tests/fixtures/argv/codex_resume_jail_development.txt"),
            ),
        ];
        for (stage, jail, fixture) in fixtures {
            let mcp = Mcp {
                jira: jail,
                sentry: jail,
            };
            let argv = resume_args(stage, jail, "session", Some(b"-message"), mcp, None);
            let expected: Vec<OsString> = fixture
                .lines()
                .map(|line| {
                    match line {
                        "<sessao>" => "session",
                        "<mensagem>" => "-message",
                        line => line,
                    }
                    .into()
                })
                .collect();
            assert_eq!(argv, expected);
            assert_eq!(
                resume_args(stage, jail, "session", None, mcp, None),
                &expected[..expected.len() - 1]
            );
            assert_eq!(argv.iter().filter(|arg| *arg == "--").count(), 1);
            assert!(
                !argv
                    .iter()
                    .any(|arg| arg.to_string_lossy().contains("never"))
            );
        }
    }

    #[test]
    fn read_notice_on_resume() {
        assert_eq!(
            resume_message(Some(true), false, b"full linked", Some(b"linked"), None),
            resume_message(Some(true), false, b"", None, None)
        );
        for last in [Some(true), Some(false), None] {
            let msg = resume_message(last, true, b"full linked", Some(b"linked"), None).unwrap();
            let s = String::from_utf8(msg).unwrap();
            assert_eq!(s.matches("linked").count(), 1);
            assert_eq!(s.contains("full"), last != Some(true));
        }
    }

    #[test]
    fn resume_preserves_the_message_bytes_after_the_session() {
        let session = "01a25336-098b-76c1-8bbe-5ae48613245f";
        let message = b"-aviso\n\xff";
        let argv = resume_args(
            Stage::Development,
            false,
            session,
            Some(message),
            Mcp::default(),
            None,
        );
        assert_eq!(
            argv.first().map(OsString::as_os_str),
            Some(OsStr::new("resume"))
        );
        assert!(argv.ends_with(&[
            "--".into(),
            session.into(),
            OsString::from_vec(message.to_vec())
        ]));
        assert!(
            !argv
                .iter()
                .any(|arg| arg.to_string_lossy().contains("developer_instructions"))
        );
    }
}

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
mod message_tests {
    use super::*;

    #[test]
    fn notices_describe_only_the_changes_and_put_the_key_change_last() {
        let permission = permission_notice();
        let permission = permission.trim_end_matches('\n');
        for (last, now, parts) in [
            (None, false, vec![permission]),
            (None, true, vec![permission, "jail"]),
            (Some(false), true, vec!["jail"]),
            (Some(true), false, vec![JAIL_OFF_NOTICE]),
            (Some(false), false, vec![]),
            (Some(true), true, vec![]),
        ] {
            for id_notice in [None, Some("chave")] {
                let mut expected = parts.clone();
                expected.extend(id_notice);
                let expected = (!expected.is_empty()).then(|| {
                    expected.insert(0, RESUME_HEADER);
                    expected.join("\n\n").into_bytes()
                });
                assert_eq!(
                    resume_message(last, now, b"jail\n", None, id_notice.map(str::as_bytes)),
                    expected
                );
            }
        }
    }

    /// NS-96: with a message of the operator, the notices don't ask to wait, and the message is
    /// the last part; without notices, it goes alone.
    #[test]
    fn the_message_of_the_operator_closes_the_notices() {
        let notices = resume_message(Some(true), false, b"jail\n", None, Some(b"chave"));
        let with = resume_message_with(notices, b"[nick] rodada");
        assert_eq!(
            String::from_utf8(with).unwrap(),
            [
                RESUME_HEADER_WITH_MESSAGE,
                JAIL_OFF_NOTICE,
                "chave",
                "[nick] rodada"
            ]
            .join("\n\n")
        );
        assert!(!RESUME_HEADER_WITH_MESSAGE.contains("aguarde"));
        assert_eq!(
            resume_message_with(None, b"[nick] rodada"),
            b"[nick] rodada"
        );
    }
}

fn append_variant(argv: &mut Vec<OsString>, variant: Option<&crate::variants::Applied>) {
    if let Some(v) = variant {
        for (key, value) in [("model", &v.model), ("model_reasoning_effort", &v.effort)] {
            if !value.is_empty() {
                argv.extend([
                    "-c".into(),
                    format!("{key}={}", toml_basic_string(value)).into(),
                ]);
            }
        }
    }
}
