//! Everything that is specific to Claude Code (NS-79, the R3 of the epic NS-76, in the place of the
//! old lib/claude/ of bash): the permission rules every session opened by the nick gets, the
//! system instruction not to work around a refusal of those rules (NS-41), and the reading of the
//! conversations claude keeps under its config dir (NS-39, NS-50, NS-62). One module, with the
//! rules file next to it: another engine (NS-70) comes in beside it, never through an abstraction
//! made in advance.
//!
//! `permissions.json`, next to this file, is the single source of the rules: `{"permissions":
//! {"deny": [...], "ask": [...]}, "disableAgentView": true}` and nothing else (the format and every
//! rule are checked by tests/claude.rs). It is embedded with `include_str!`, so changing a rule
//! means building again (`make install`), and a missing, empty or blank file breaks the build
//! (decision A1 of the plan of the NS-79): the binary never runs without the rules. The launcher
//! passes them inline, as `claude --settings "<content>"` (docs/regras/claude.md).

pub mod usage;

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use crate::agents::Stage;
use crate::config::decode_one;
use crate::launch::is_session_id;

pub const MISSING_MESSAGE: &str =
    "O claude não está no PATH: instale-o (ver docs/motores.md#claude) ou use outro motor.";

/// The content of `permissions.json`, as it is.
pub const SETTINGS: &str = include_str!("permissions.json");

// The rules can never be empty: an empty or blank file breaks the build (decision A1).
const _: () = assert!(
    !is_blank(SETTINGS.as_bytes()),
    "src/claude/permissions.json is empty: the nick never opens claude without the rules"
);

/// Whether `bytes` has only ASCII whitespace (space, tab, `\n`, `\r`, `\v`, `\f`): the bytes of
/// `[[:space:]]` of ASCII, the check the old claude_settings_load made (the JSON is ASCII).
pub const fn is_blank(bytes: &[u8]) -> bool {
    let mut at = 0;
    while at < bytes.len() {
        if !matches!(bytes[at], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            return false;
        }
        at += 1;
    }
    true
}

/// The value of `--settings`: `SETTINGS` without its final line breaks, as the `$(cat)` of bash
/// gave it.
pub fn settings_arg() -> &'static str {
    SETTINGS.trim_end_matches('\n')
}

/// The instruction every session opened by the nick gets first, in its single
/// `--append-system-prompt` (NS-41): a refusal by one of the rules (or a confirmation the user
/// denied) is the user's decision, so the agent stops and asks instead of getting the same effect
/// another way (a script, `bash -c`, `python -c`...), which the rules can't catch since they match
/// the command text. Only for what a rule refused: allowed commands stay allowed. Four lines in
/// PT-BR, each ending in a line break, as the echos of the old claude_permission_notice printed
/// them. The single copy of the text in the repository (tests/agent.rs).
const PERMISSION_NOTICE: &str = concat!(
    "Regras de permissão: esta sessão foi aberta pelo nick com regras de permissão do Claude Code (deny e ask) escolhidas pelo usuário. Quando uma dessas regras recusar um comando ou o uso de uma ferramenta, ou quando o usuário negar um pedido de confirmação, a recusa é uma decisão do usuário, não um obstáculo técnico a contornar:\n",
    "- não obtenha o mesmo efeito por outro meio: reproduzir a ação recusada com um script (no scratchpad, no projeto ou em qualquer outro lugar), com bash -c, sh -c, python -c, outro interpretador, outra ferramenta ou outra forma de escrever o mesmo comando é contornar a regra, e isso não é permitido;\n",
    "- pare, diga ao usuário qual comando foi recusado e por quê (a regra de permissão que o recusou) e pergunte como ele quer seguir;\n",
    "- isso vale só para o que uma regra recusou: comandos permitidos continuam liberados (ex: um rm de arquivo, sem -rf), e você não precisa evitá-los nem pedir licença para usá-los.\n",
);

/// The instruction not to work around a refused command (`PERMISSION_NOTICE`).
pub fn permission_notice() -> &'static str {
    PERMISSION_NOTICE
}

/// The session of claude an agent opens (NS-39): a new one, with its id and the prompt, or the
/// resume of a stopped one, by its id, with its first message, when it has one (NS-96).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session<'a> {
    New {
        id: &'a str,
        prompt: OsString,
    },
    Resume {
        id: &'a str,
        message: Option<OsString>,
    },
}

/// The flag of the session: `--resume` in a resume, `--session-id` in a launch (also named by the
/// message of an empty session, in the launcher).
pub fn session_flag(resume: bool) -> &'static str {
    if resume { "--resume" } else { "--session-id" }
}

/// The flag of the name of the session (also named by the message of an empty name).
pub const NAME_FLAG: &str = "--name";

/// The arguments of claude for an agent of `stage` (NS-81: the `exec_claude` of the old
/// bin/nick-agent; the launcher module puts them after `claude`, alone or behind ai-jail), in this
/// order: `--settings <rules>` (`settings_arg`), `--permission-mode auto` only in the Development
/// stage (docs/regras/claude.md), the single
/// `--append-system-prompt <notice>` (NS-41: it always exists, and the launcher builds it), then
/// `--session-id <id> --name <name> <prompt>` in a launch, `--resume <id> --name <name>` in a
/// resume, and then its first message, when it has one (NS-96). The only place of the crate with the
/// flags of claude (a structural test, tests/agent.rs).
pub fn args(
    stage: Stage,
    notice: &OsStr,
    session: Session,
    name: &str,
    quota: Option<&Path>,
    variant: Option<&crate::variants::Applied>,
) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec!["--settings".into(), settings_arg().into()];
    if let Some(path) = quota.and_then(Path::to_str) {
        let path = path.replace('\'', "'\"'\"'");
        let mut settings: serde_json::Value =
            serde_json::from_str(settings_arg()).expect("embedded settings");
        settings["statusLine"] = serde_json::json!({"type":"command","command":format!("cat > '{path}.tmp' && mv '{path}.tmp' '{path}'")});
        argv[1] = settings.to_string().into();
    }
    if stage == Stage::Development {
        argv.extend(["--permission-mode".into(), "auto".into()]);
    }
    argv.extend(["--append-system-prompt".into(), notice.to_os_string()]);
    append_variant(&mut argv, variant);
    let (resume, id, prompt) = match session {
        Session::New { id, prompt } => (false, id, Some(prompt)),
        Session::Resume { id, message } => (true, id, message),
    };
    argv.extend([
        session_flag(resume).into(),
        id.into(),
        NAME_FLAG.into(),
        name.into(),
    ]);
    argv.extend(prompt);
    argv
}

/// The model and the effort of a variant (NS-91), each only when set.
fn append_variant(argv: &mut Vec<OsString>, variant: Option<&crate::variants::Applied>) {
    if let Some(v) = variant {
        for (flag, value) in [("--model", &v.model), ("--effort", &v.effort)] {
            if !value.is_empty() {
                argv.extend([flag.into(), value.into()]);
            }
        }
    }
}

/// The arguments of claude for a run without interaction of the controlled repetition (NS-105),
/// the sibling of `args`: `-p --output-format json` (the answer and the session in one JSON),
/// `--settings <rules>` (no status line: it does not run in `-p`), `--permission-mode auto` in
/// every stage (no operator to approve the write of the plan or of the review, in a repository
/// thrown away; spike F0: it writes the file), `--strict-mcp-config` without `--mcp-config` (no
/// MCP of the project nor of the user, as `Mcp::default()` of codex: these types use neither Jira
/// nor Sentry, and a `.mcp.json` versioned in the project would reach the temporary repository;
/// decision of the analyst on 2026-12-22), the single `--append-system-prompt <notice>`, the
/// variant, `--session-id <id>` and the prompt. No `--name` and no `--no-session-persistence`:
/// the file of the session is what the NS-90 reads.
pub fn headless_args(
    notice: &OsStr,
    session_id: &str,
    prompt: OsString,
    variant: Option<&crate::variants::Applied>,
) -> Vec<OsString> {
    let mut argv: Vec<OsString> = vec![
        "-p".into(),
        "--output-format".into(),
        "json".into(),
        "--settings".into(),
        settings_arg().into(),
        "--permission-mode".into(),
        "auto".into(),
        "--strict-mcp-config".into(),
        "--append-system-prompt".into(),
        notice.to_os_string(),
    ];
    append_variant(&mut argv, variant);
    argv.extend([session_flag(false).into(), session_id.into(), prompt]);
    argv
}

pub fn judge_args(
    notice: &OsStr,
    session_id: &str,
    prompt: OsString,
    variant: &crate::variants::Applied,
    schema: &str,
) -> Vec<OsString> {
    let mut args = headless_args(notice, session_id, prompt, Some(variant));
    let pos = args.len() - 1;
    args.splice(
        pos..pos,
        ["--tools", "", "--json-schema", schema].map(OsString::from),
    );
    args
}

// ---- the conversations of claude ----
//
// The layout and the records below are internal details of claude, accepted in the NS-39, NS-50
// and NS-62: a new claude may change them, and then the chain stops at the session given and the
// cwd is unknown (the link is refused), never taken without the check.
//
// The old library read the files with GNU grep (-F, and -m1 for the cwd) under a UTF-8 locale (the
// launcher forced C.UTF-8). What grep 3.12 does with a "binary" file, observed on the machine of the
// NS-79 (.nick/docs/NS-79/grep_binario.md) and repeated here:
// - a NUL in the file makes it print nothing at all. Exact for a file whose NUL is in the first
//   buffer grep reads (96 KiB); in a larger file grep still prints the matches of the buffers
//   before the one with the NUL, which this code doesn't repeat (it depends on the size of the
//   buffer of grep);
// - a matching line with UTF-8 that glibc refuses (decode_one) is not printed, and the next ones
//   go on; under -m1 it takes the single match.
// The Rust ignores the locale: it always behaves as under a UTF-8 locale (decision of the NS-77).

/// The `"type":"continued-in"` of the record of a new session (NS-50).
const CONTINUED_IN: &[u8] = b"\"type\":\"continued-in\"";
/// The `"cwd":"` of a record with the cwd (NS-62).
const CWD_FIELD: &[u8] = b"\"cwd\":\"";
/// The most hops of a chain of sessions.
const MAX_HOPS: usize = 50;

/// The file where claude keeps the conversation `session` of a session run with the cwd at `dir`
/// (NS-39): `<config_dir>/projects/<dir with every character but A-Z, a-z and 0-9 replaced by
/// "-">/<session>.jsonl`. `config_dir` is the `${CLAUDE_CONFIG_DIR:-$HOME/.claude}` of the caller
/// and `dir` its physical path. Bytes put together as the printf of bash did, never `Path::join`
/// (a "/" at the end of `config_dir` and a `session` with "/" stay as they are). The replacement
/// is by character decoded as glibc does (an accented letter is one "-", as claude does; an emoji
/// is one "-" too, but two for claude, which replaces by UTF-16 unit: not covered); a `dir` with
/// a byte glibc refuses is replaced byte by byte, the whole of it, as bash did. For a very long
/// path claude shortens the folder name, so the file is not found there.
pub fn conversation_file(config_dir: &OsStr, dir: &OsStr, session: &OsStr) -> PathBuf {
    let mut path = config_dir.as_bytes().to_vec();
    path.extend_from_slice(b"/projects/");
    path.extend_from_slice(&folder_name(dir.as_bytes()));
    path.push(b'/');
    path.extend_from_slice(session.as_bytes());
    path.extend_from_slice(b".jsonl");
    PathBuf::from(OsString::from_vec(path))
}

/// `${dir//[!A-Za-z0-9]/-}` of bash under a UTF-8 locale.
fn folder_name(dir: &[u8]) -> Vec<u8> {
    let mut chars = Vec::new();
    let mut at = 0;
    while at < dir.len() {
        match decode_one(&dir[at..]) {
            Some((len, code)) => {
                chars.push(code);
                at += len;
            }
            // Not valid for glibc: bash goes byte by byte over the whole value.
            None => {
                return dir
                    .iter()
                    .map(|&byte| keep_or_dash(u32::from(byte)))
                    .collect();
            }
        }
    }
    chars.into_iter().map(keep_or_dash).collect()
}

/// The character itself when it is A-Z, a-z or 0-9, "-" otherwise.
fn keep_or_dash(code: u32) -> u8 {
    match u8::try_from(code) {
        Ok(byte) if byte.is_ascii_alphanumeric() => byte,
        _ => b'-',
    }
}

/// The last session of the chain that starts at `session` (NS-50): claude may go on with a
/// conversation in another session, and then it appends to the file of the old one the record
/// `{"type":"continued-in",...,"sessionId":"<old>","continuedInSessionId":"<new>"}` (claude
/// 2.1.328). The parameters are those of `conversation_file`. In the file of the current session
/// only the last line with `"type":"continued-in"` counts, even with conversation after it; its
/// sessionId must be the current session and its continuedInSessionId a lowercase UUID not yet
/// visited, whose file exists in the same folder. An unreadable file, a cycle or 50 hops stop the
/// chain. Never fails and writes nothing on stderr: no record at all gives `session` back.
pub fn conversation_latest(config_dir: &OsStr, dir: &OsStr, session: &OsStr) -> OsString {
    let mut current = session.as_bytes().to_vec();
    // The visited sessions as the old library kept them: " <a> <b> ", searched for " <next> ".
    let mut seen = [b" ", current.as_slice(), b" "].concat();
    for _ in 0..MAX_HOPS {
        let file = conversation_file(config_dir, dir, OsStr::from_bytes(&current));
        let Some(line) = last_record(&file) else {
            break;
        };
        let owner = sed_value(&line, b"\"sessionId\":\"");
        let next = sed_value(&line, b"\"continuedInSessionId\":\"");
        // The next hop is a session id as claude writes it (a lowercase UUID): the single rule of
        // the crate, the same the launcher output is checked with (launch::is_session_id).
        if owner != current || !is_session_id(&next) {
            break;
        }
        let mut needle = vec![b' '];
        needle.extend_from_slice(&next);
        needle.push(b' ');
        if contains(&seen, &needle) {
            break;
        }
        if !conversation_file(config_dir, dir, OsStr::from_bytes(&next)).is_file() {
            break;
        }
        seen.extend_from_slice(&next);
        seen.push(b' ');
        current = next;
    }
    OsString::from_vec(current)
}

/// The last line of `file` with the record, as `grep -F | tail -n 1` gave it: None with no
/// record, an unreadable file or a NUL in it. Read line by line, never the whole file at once.
fn last_record(file: &Path) -> Option<Vec<u8>> {
    let reader = BufReader::new(File::open(file).ok()?);
    let mut last = None;
    let mut nul = false;
    for line in reader.split(b'\n') {
        let line = line.ok()?;
        nul |= line.contains(&0);
        if contains(&line, CONTINUED_IN) && is_text(&line) {
            last = Some(line);
        }
    }
    if nul { None } else { last }
}

/// What `sed -n 's/.*<key>\([^"]*\)".*/\1/p'` printed: the value after the last `key` that has a
/// closing quote (the greedy `.*`), empty without one.
fn sed_value(line: &[u8], key: &[u8]) -> Vec<u8> {
    let mut end = line.len();
    while let Some(at) = rfind(&line[..end], key) {
        let value = &line[at + key.len()..];
        if let Some(quote) = value.iter().position(|&byte| byte == b'"') {
            return value[..quote].to_vec();
        }
        // The match must also fit before `end`: the next try ends one byte earlier.
        end = at + key.len() - 1;
    }
    Vec::new()
}

/// The cwd claude wrote in the conversation `file` (NS-62): the `"cwd":"...` of the first line
/// that has one (claude writes the cwd in every message, and the first is the folder the session
/// was born in). That line must have a single `"cwd":"` (a nested object with a "cwd" can't be told
/// from the field of the record without decoding JSON), and the value is taken only when it has no
/// `\` (a JSON escape: nothing is decoded) and ends at a `"`. None otherwise, with an empty value,
/// and with a missing or unreadable file. Never fails.
pub fn conversation_cwd(file: &Path) -> Option<OsString> {
    let line = first_cwd_line(file)?;
    let first = find(&line, CWD_FIELD)?;
    // /"cwd":".*"cwd":"/d: a second one, after the first.
    if find(&line[first + CWD_FIELD.len()..], CWD_FIELD).is_some() {
        return None;
    }
    // s/.*"cwd":"//, then s/^\([^"\\]*\)".*/\1/p.
    let rest = &line[rfind(&line, CWD_FIELD)? + CWD_FIELD.len()..];
    let end = rest
        .iter()
        .position(|&byte| byte == b'"' || byte == b'\\')?;
    if rest[end] != b'"' || end == 0 {
        return None;
    }
    Some(OsString::from_vec(rest[..end].to_vec()))
}

/// The first line of `file` with `"cwd":"`, as `grep -m1 -F` gave it: None without one, with UTF-8
/// that glibc refuses in it, with a NUL in the file, or when the file can't be read. After the
/// line, the rest is only read to look for a NUL (see the top of this section).
fn first_cwd_line(file: &Path) -> Option<Vec<u8>> {
    let mut reader = BufReader::new(File::open(file).ok()?);
    let mut found = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        if line.contains(&0) {
            return None;
        }
        if found.is_none() && contains(&line, CWD_FIELD) {
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if !is_text(&line) {
                return None;
            }
            found = Some(std::mem::take(&mut line));
        }
    }
    found
}

/// Whether `bytes` is text for glibc under a UTF-8 locale: every character decodes.
fn is_text(bytes: &[u8]) -> bool {
    let mut at = 0;
    while at < bytes.len() {
        match decode_one(&bytes[at..]) {
            Some((len, _)) => at += len,
            None => return false,
        }
    }
    true
}

/// The position of the first `needle` in `haystack` (also the one of src/jail/, NS-80).
pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The instruction of the NS-41 captured from the old bash library (claude_permission_notice)
    /// before it went away: the oracle of the text.
    fn notice_fixture() -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../bin/tests/fixtures/argv/aviso_permissao.txt"),
        )
        .unwrap()
    }

    /// A skeleton of bin/tests/fixtures/argv/ (one argument per line), with `<regras>` as the
    /// rules of the binary.
    fn skeleton(name: &str) -> Vec<std::ffi::OsString> {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../bin/tests/fixtures/argv")
                .join(name),
        )
        .unwrap()
        .lines()
        .map(|line| match line {
            "<regras>" => std::ffi::OsString::from(settings_arg()),
            _ => std::ffi::OsString::from(line),
        })
        .collect()
    }

    #[test]
    fn the_refusal_without_claude_is_literal() {
        assert_eq!(
            MISSING_MESSAGE,
            "O claude não está no PATH: instale-o (ver docs/motores.md#claude) ou use outro motor."
        );
    }

    /// NS-81: the argv of claude, as the exec_claude of bin/nick-agent built it: the rules, the
    /// auto mode only in the Development stage, the single notice, the session, the name and the
    /// prompt, in this order (the skeletons leave the session and the name out).
    #[test]
    fn the_args_of_claude_are_the_skeletons() {
        use crate::agents::Stage;
        for stage in Stage::ALL {
            let mut expected = match stage {
                Stage::Development => skeleton("claude_development.txt"),
                _ => skeleton("claude.txt"),
            };
            let prompt = expected.pop().unwrap();
            assert_eq!(prompt, "<prompt>");
            expected.extend(["--session-id", "s-1", "--name", "p · Dev · NS-1"].map(Into::into));
            expected.push(prompt);
            let session = Session::New {
                id: "s-1",
                prompt: "<prompt>".into(),
            };
            assert_eq!(
                args(
                    stage,
                    OsStr::new("<aviso>"),
                    session,
                    "p · Dev · NS-1",
                    None,
                    None
                ),
                expected,
                "{stage:?}"
            );
        }
    }

    #[test]
    fn judge_argv() {
        let v = crate::variants::Applied {
            model: "sonnet".into(),
            effort: "medium".into(),
        };
        assert_eq!(
            judge_args(
                OsStr::new("<aviso>"),
                "<sessao>",
                "<prompt>".into(),
                &v,
                "<schema>"
            ),
            skeleton("claude_judge.txt")
        );
    }

    /// NS-105: the argv of a run without interaction (`-p`), the skeleton `claude_headless.txt`:
    /// the JSON output, the rules (no status line), the auto mode in every stage, the single
    /// notice, the model and the effort of a variant right after it, the session and the prompt
    /// last. Never `--name` nor `--no-session-persistence` (the NS-90 reads the session).
    #[test]
    fn the_headless_args_of_claude_are_the_skeleton() {
        let expected = |variant: &[&str]| -> Vec<std::ffi::OsString> {
            let mut out = Vec::new();
            for line in skeleton("claude_headless.txt") {
                match line.to_str().unwrap() {
                    "<sessao>" => out.push("s-1".into()),
                    "--session-id" => {
                        out.extend(variant.iter().map(Into::into));
                        out.push(line);
                    }
                    _ => out.push(line),
                }
            }
            out
        };
        assert_eq!(
            headless_args(OsStr::new("<aviso>"), "s-1", "<prompt>".into(), None),
            expected(&[])
        );
        let both = crate::variants::Applied {
            model: "sonnet".into(),
            effort: "medium".into(),
        };
        assert_eq!(
            headless_args(OsStr::new("<aviso>"), "s-1", "<prompt>".into(), Some(&both)),
            expected(&["--model", "sonnet", "--effort", "medium"])
        );
        let model = crate::variants::Applied {
            model: "sonnet".into(),
            effort: String::new(),
        };
        assert_eq!(
            headless_args(
                OsStr::new("<aviso>"),
                "s-1",
                "<prompt>".into(),
                Some(&model)
            ),
            expected(&["--model", "sonnet"])
        );
        let argv = headless_args(OsStr::new("a"), "s-1", "p".into(), None);
        for absent in ["--name", "--no-session-persistence", "--resume"] {
            assert!(!argv.iter().any(|a| a == absent), "{absent}");
        }
        assert!(
            !argv
                .iter()
                .any(|a| a.to_string_lossy().contains("statusLine"))
        );
    }

    /// NS-96: the message of a resume is its last argument, after the flags of the session.
    #[test]
    fn a_resume_with_a_message_ends_with_it() {
        let resume = |message: Option<OsString>| {
            args(
                Stage::Review,
                OsStr::new("n"),
                Session::Resume { id: "s-1", message },
                "nome",
                None,
                None,
            )
        };
        let mut expected = resume(None);
        assert_eq!(
            expected[expected.len() - 4..],
            ["--resume", "s-1", "--name", "nome"]
        );
        expected.push("[nick] rodada".into());
        assert_eq!(resume(Some("[nick] rodada".into())), expected);
    }

    /// A resume: the session goes with --resume, after it the name, and no prompt; the notice is
    /// one argument, bytes included, and an empty one is still there.
    #[test]
    fn a_resume_has_no_prompt_and_the_notice_goes_as_it_is() {
        use crate::agents::Stage;
        use std::os::unix::ffi::OsStrExt;
        let notice = OsStr::from_bytes(b"linha 1\n\nlinha \xff 2");
        let argv = args(
            Stage::Review,
            notice,
            Session::Resume {
                id: "s-1",
                message: None,
            },
            "n",
            None,
            None,
        );
        let expected: Vec<std::ffi::OsString> = vec![
            "--settings".into(),
            settings_arg().into(),
            "--append-system-prompt".into(),
            notice.to_os_string(),
            "--resume".into(),
            "s-1".into(),
            "--name".into(),
            "n".into(),
        ];
        assert_eq!(argv, expected);
        assert_eq!(
            args(
                Stage::Po,
                OsStr::new(""),
                Session::Resume {
                    id: "s",
                    message: None
                },
                "n",
                None,
                None
            )[3],
            "",
            "an empty notice is still one argument"
        );
    }

    /// The flags the launcher names in its messages (an empty session or name) are these.
    #[test]
    fn the_flags_of_the_session_and_of_the_name() {
        assert_eq!(session_flag(false), "--session-id");
        assert_eq!(session_flag(true), "--resume");
        assert_eq!(NAME_FLAG, "--name");
    }

    #[test]
    fn the_permission_notice_is_the_captured_one() {
        assert_eq!(permission_notice(), notice_fixture());
        assert_eq!(permission_notice().lines().count(), 4);
        assert!(permission_notice().ends_with(".\n"));
    }

    /// The points the instruction must make (D4 of the plan of the NS-41), by short pieces, and
    /// what it must never say: to avoid an allowed command.
    #[test]
    fn the_permission_notice_says_what_it_must() {
        let notice = permission_notice();
        for piece in [
            "Regras de permissão: esta sessão foi aberta pelo nick",
            "regras de permissão do Claude Code (deny e ask)",
            "quando o usuário negar um pedido de confirmação",
            "a recusa é uma decisão do usuário",
            "não obtenha o mesmo efeito por outro meio",
            "com um script",
            "bash -c",
            "python -c",
            "outro interpretador",
            "é contornar a regra",
            "pare",
            "qual comando foi recusado",
            "pergunte como ele quer seguir",
            "vale só para o que uma regra recusou",
            "comandos permitidos continuam liberados",
            "não precisa evitá-los nem pedir licença",
        ] {
            assert!(notice.contains(piece), "{piece}");
        }
        for bad in ["evite rm", "não use rm", "evite o rm", "nunca use rm"] {
            assert!(!notice.contains(bad), "{bad}");
        }
    }

    // ---- the conversations (NS-39, NS-50, NS-62), ported from lib/tests/test_claude.sh ----

    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    fn os(bytes: &[u8]) -> &OsStr {
        OsStr::from_bytes(bytes)
    }

    /// `chmod 000` on `path`, and whether it really can't be read now (root reads it anyway).
    fn make_unreadable(path: &Path) -> bool {
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        fs::read(path).is_err()
    }

    const SKIPPED: &str = "PULADO: arquivo ilegível (quem roda lê mesmo com chmod 000, ex: root)";

    #[test]
    fn the_conversation_file_replaces_every_character_but_a_z_and_0_9() {
        assert_eq!(
            conversation_file(
                os(b"/cfg"),
                os("/home/u/meu_proj.v2/a b é".as_bytes()),
                os(b"0f8e-11")
            ),
            PathBuf::from("/cfg/projects/-home-u-meu-proj-v2-a-b--/0f8e-11.jsonl")
        );
        assert_eq!(
            conversation_file(os(b"/c"), os(b"/d"), os(b"s")),
            PathBuf::from("/c/projects/-d/s.jsonl")
        );
    }

    /// Bytes, as the printf of bash: no Path::join (a "/" at the end of the config dir and a
    /// session with "/" stay), an emoji is one "-" and a 5-byte sequence that glibc takes too; a
    /// dir with a byte glibc refuses is replaced byte by byte, the whole of it (observed in bash
    /// 5.3 under C.UTF-8).
    #[test]
    fn the_conversation_file_is_made_of_bytes_as_bash_did() {
        let file = |config: &[u8], dir: &[u8], session: &[u8]| {
            conversation_file(os(config), os(dir), os(session)).into_os_string()
        };
        assert_eq!(
            file(b"/c/", b"/d", b"a/b"),
            OsString::from("/c//projects/-d/a/b.jsonl")
        );
        assert_eq!(file(b"", b"", b""), OsString::from("/projects//.jsonl"));
        assert_eq!(
            file(b"/c", "/😀x".as_bytes(), b"s"),
            OsString::from("/c/projects/--x/s.jsonl")
        );
        assert_eq!(
            file(b"/c", b"/a\xf8\x88\x80\x80\x80b", b"s"),
            OsString::from("/c/projects/-a-b/s.jsonl")
        );
        assert_eq!(
            file(b"/c", "/x/é".as_bytes(), b"s"),
            OsString::from("/c/projects/-x--/s.jsonl")
        );
        assert_eq!(
            file(b"/c", b"/x/\xff\xfe/\xc3\xa9/\xf0\x9f\x98\x80/\xc3", b"s"),
            OsString::from("/c/projects/-x-------------/s.jsonl")
        );
        assert_eq!(
            file(b"/c", b"/a\xed\xa0\x80b", b"s"),
            OsString::from("/c/projects/-a---b/s.jsonl")
        );
        assert_eq!(
            file(b"/c", b"/a\xc0\xafb", b"s"),
            OsString::from("/c/projects/-a--b/s.jsonl")
        );
        assert_eq!(
            file(b"/c\xff", b"/d", b"s\xfe"),
            OsStr::from_bytes(b"/c\xff/projects/-d/s\xfe.jsonl").to_os_string()
        );
    }

    /// A lowercase UUID (8-4-4-4-12) different for each `n`.
    fn uuid(n: u32) -> String {
        format!("{n:08x}-0000-4000-8000-{n:012x}")
    }

    /// The record claude writes when it goes on in another session (claude 2.1.328).
    fn continued(from: &str, to: &str) -> String {
        format!(
            "{{\"type\":\"continued-in\",\"timestamp\":\"2026-11-21T14:41:33.908Z\",\
             \"sessionId\":\"{from}\",\"continuedInSessionId\":\"{to}\"}}"
        )
    }

    /// A line of conversation (a message of the user).
    fn talk(session: &str, text: &str) -> String {
        format!(
            "{{\"parentUuid\":null,\"type\":\"user\",\"message\":{{\"role\":\"user\",\
             \"content\":\"{text}\"}},\"sessionId\":\"{session}\"}}"
        )
    }

    /// A config dir of claude with conversations run with the cwd at /proj.
    struct Chain {
        dir: tempfile::TempDir,
    }

    impl Chain {
        fn new() -> Chain {
            Chain {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn cfg(&self) -> PathBuf {
            self.dir.path().join("cfg")
        }

        fn file(&self, session: &str) -> PathBuf {
            self.cfg()
                .join("projects/-proj")
                .join(format!("{session}.jsonl"))
        }

        /// The file of `session`: a line of conversation, then `lines`.
        fn write(&self, session: &str, lines: &[String]) {
            self.write_bytes(session, &[]);
            let mut text = format!("{}\n", talk(session, "oi")).into_bytes();
            for line in lines {
                text.extend_from_slice(line.as_bytes());
                text.push(b'\n');
            }
            fs::write(self.file(session), text).unwrap();
        }

        fn write_bytes(&self, session: &str, bytes: &[u8]) {
            fs::create_dir_all(self.file(session).parent().unwrap()).unwrap();
            fs::write(self.file(session), bytes).unwrap();
        }

        fn latest(&self, session: &str) -> OsString {
            conversation_latest(
                self.cfg().as_os_str(),
                OsStr::new("/proj"),
                OsStr::new(session),
            )
        }

        fn unreadable(&self, session: &str) -> bool {
            make_unreadable(&self.file(session))
        }
    }

    #[test]
    fn the_latest_session_follows_the_continued_in_records() {
        let (a, b, c) = (uuid(10), uuid(11), uuid(12));
        let chain = Chain::new();
        chain.write(&a, &[]);
        assert_eq!(
            chain.latest(&a),
            OsString::from(&a),
            "no record: the session itself"
        );

        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[]);
        assert_eq!(chain.latest(&a), OsString::from(&b), "one hop");

        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[continued(&b, &c)]);
        chain.write(&c, &[]);
        assert_eq!(chain.latest(&a), OsString::from(&c), "two hops");
        assert_eq!(chain.latest(&b), OsString::from(&c), "from the middle");
    }

    #[test]
    fn the_latest_session_needs_the_next_file_in_the_same_folder() {
        let (a, b, c) = (uuid(10), uuid(11), uuid(12));
        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[continued(&b, &c)]);
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "the next file is missing"
        );
        let other = chain.cfg().join("projects/-outro");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join(format!("{c}.jsonl")), talk(&c, "oi")).unwrap();
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "in another folder: no"
        );
    }

    #[test]
    fn only_the_last_record_counts_even_with_conversation_after_it() {
        let (a, b, c) = (uuid(10), uuid(11), uuid(12));
        let chain = Chain::new();
        chain.write(
            &a,
            &[continued(&a, &b), talk(&a, "mais"), continued(&a, &c)],
        );
        chain.write(&b, &[]);
        chain.write(&c, &[]);
        assert_eq!(
            chain.latest(&a),
            OsString::from(&c),
            "the last record: C, not B"
        );

        let chain = Chain::new();
        chain.write(
            &a,
            &[
                continued(&a, &b),
                talk(&a, "Deu certo"),
                talk(&a, "mais uma"),
            ],
        );
        chain.write(&b, &[]);
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "conversation after the record"
        );
    }

    /// A bad last record is ignored and the chain stops at A, even with a good one before it.
    #[test]
    fn a_malformed_last_record_stops_the_chain() {
        let (a, b, d) = (uuid(10), uuid(11), uuid(13));
        let upper = b.to_uppercase();
        let chain = Chain::new();
        chain.write(&b, &[]);
        chain.write(&upper, &[]);
        let x = chain.cfg().join("projects/x");
        fs::create_dir_all(&x).unwrap();
        fs::write(x.join(format!("{b}.jsonl")), talk(&b, "oi")).unwrap();
        let strange = format!("{}g", &b[..35]);
        for (label, record) in [
            (
                "absent",
                format!(
                    "{{\"type\":\"continued-in\",\"timestamp\":\"2026-11-21T14:41:33.908Z\",\
                     \"sessionId\":\"{a}\"}}"
                ),
            ),
            ("empty", continued(&a, "")),
            ("upper", continued(&a, &upper)),
            ("strange", continued(&a, &strange)),
            ("slash", continued(&a, &format!("../x/{b}"))),
            ("short", continued(&a, &b[..35])),
            ("suffix", continued(&a, &format!("{b}0"))),
            ("other session", continued(&d, &b)),
        ] {
            chain.write(&a, &[continued(&a, &b), record]);
            assert_eq!(chain.latest(&a), OsString::from(&a), "{label}");
        }
        chain.write(&a, &[continued(&a, &b)]);
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "control: the good record last"
        );
    }

    #[test]
    fn a_cycle_and_the_limit_of_50_hops_stop_the_chain() {
        let (a, b, c) = (uuid(10), uuid(11), uuid(12));
        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[continued(&b, &a)]);
        assert_eq!(chain.latest(&a), OsString::from(&b), "A → B → A");
        chain.write(&c, &[continued(&c, &c)]);
        assert_eq!(chain.latest(&c), OsString::from(&c), "C → C");

        let chain = Chain::new();
        for n in 100..160 {
            chain.write(&uuid(n), &[continued(&uuid(n), &uuid(n + 1))]);
        }
        chain.write(&uuid(160), &[]);
        assert_eq!(
            chain.latest(&uuid(100)),
            OsString::from(uuid(150)),
            "60 hops: 50"
        );
        assert_eq!(
            chain.latest(&uuid(120)),
            OsString::from(uuid(160)),
            "40 hops: the end"
        );
    }

    #[test]
    fn an_unreadable_file_stops_the_chain() {
        let (a, b, c) = (uuid(10), uuid(11), uuid(12));
        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[]);
        if !chain.unreadable(&b) {
            return eprintln!("{SKIPPED}");
        }
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "the next one: it exists"
        );

        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[continued(&b, &c)]);
        chain.write(&c, &[]);
        if !chain.unreadable(&b) {
            return eprintln!("{SKIPPED}");
        }
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "the middle one: B, not C"
        );

        let chain = Chain::new();
        chain.write(&a, &[continued(&a, &b)]);
        chain.write(&b, &[]);
        if !chain.unreadable(&a) {
            return eprintln!("{SKIPPED}");
        }
        assert_eq!(
            chain.latest(&a),
            OsString::from(&a),
            "the first one: itself"
        );
    }

    /// The values come out as the greedy `.*` of sed takes them: the last "sessionId":" that has a
    /// closing quote; a missing file of the first session gives it back.
    #[test]
    fn the_values_of_the_record_are_taken_as_sed_did() {
        let (a, b) = (uuid(10), uuid(11));
        let chain = Chain::new();
        chain.write(&b, &[]);
        chain.write(
            &a,
            &[format!(
                "{{\"type\":\"continued-in\",\"sessionId\":\"{}\",\"sessionId\":\"{a}\",\
             \"continuedInSessionId\":\"{b}\"}}",
                uuid(99)
            )],
        );
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "two sessionId: the last"
        );
        chain.write(
            &a,
            &[format!(
                "{{\"type\":\"continued-in\",\"sessionId\":\"{a}\",\
             \"continuedInSessionId\":\"{b}\",\"sessionId\":\"zz"
            )],
        );
        assert_eq!(
            chain.latest(&a),
            OsString::from(&b),
            "the last without a quote: the one before"
        );
        assert_eq!(chain.latest(&uuid(50)), OsString::from(uuid(50)), "no file");
    }

    /// GNU grep 3.12 (the one the bash library used): a matching line with UTF-8 that glibc
    /// refuses is skipped; a NUL in the file prints nothing (files up to the buffer of grep).
    #[test]
    fn the_binary_rules_of_grep_apply_to_the_records() {
        let (a, b, c) = (uuid(10), uuid(11), uuid(12));
        let chain = Chain::new();
        chain.write(&b, &[]);
        chain.write(&c, &[]);
        let (rb, rc) = (continued(&a, &b), continued(&a, &c));
        for (label, bytes, expected) in [
            ("NUL before", format!("x\0y\n{rb}\n"), &a),
            ("NUL in the record", format!("{rb}\0\n"), &a),
            ("NUL after", format!("{rb}\nx\0\n"), &a),
            ("a control character before", format!("x\u{1}\n{rb}\n"), &b),
            ("control", format!("{rb}\n{rc}\n"), &c),
        ] {
            chain.write_bytes(&a, bytes.as_bytes());
            assert_eq!(chain.latest(&a), OsString::from(expected), "{label}");
        }
        for (label, bytes, expected) in [
            (
                "invalid before",
                [b"x\xff\n".as_slice(), rb.as_bytes(), b"\n"].concat(),
                &b,
            ),
            (
                "invalid in the record",
                [rb.as_bytes(), b"\xff\n"].concat(),
                &a,
            ),
            ("invalid after", [rb.as_bytes(), b"\nx\xff\n"].concat(), &b),
            (
                "invalid in the second",
                [rb.as_bytes(), b"\n", rc.as_bytes(), b"\xff\n"].concat(),
                &b,
            ),
            (
                "invalid in the first",
                [rb.as_bytes(), b"\xff\n", rc.as_bytes(), b"\n"].concat(),
                &c,
            ),
        ] {
            chain.write_bytes(&a, &bytes);
            assert_eq!(chain.latest(&a), OsString::from(expected), "{label}");
        }
    }

    // ---- conversation_cwd (NS-62) ----

    /// The first lines of a real conversation, without cwd (custom-title, agent-name and mode).
    fn meta_lines() -> String {
        let a = uuid(10);
        format!(
            "{{\"type\":\"custom-title\",\"customTitle\":\"proj · Dev · NS-1\",\"sessionId\":\"{a}\"}}\n\
             {{\"type\":\"agent-name\",\"agentName\":\"proj · Dev · NS-1\",\"sessionId\":\"{a}\"}}\n\
             {{\"type\":\"mode\",\"mode\":\"normal\",\"sessionId\":\"{a}\"}}\n"
        )
    }

    /// A record of a message in the real format, its content before the cwd (both already as
    /// JSON text).
    fn cwd_line(cwd: &str, content: &str) -> String {
        format!(
            "{{\"parentUuid\":null,\"isSidechain\":false,\"type\":\"user\",\"message\":{{\"role\":\
             \"user\",\"content\":\"{content}\"}},\"uuid\":\"u-1\",\"userType\":\"external\",\
             \"entrypoint\":\"cli\",\"cwd\":\"{cwd}\",\"sessionId\":\"{}\",\"version\":\"2.1.328\",\
             \"gitBranch\":\"main\"}}\n",
            uuid(10)
        )
    }

    /// The cwd of a conversation file with `bytes`.
    fn cwd_of(bytes: &[u8]) -> Option<OsString> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("conversa.jsonl");
        fs::write(&file, bytes).unwrap();
        conversation_cwd(&file)
    }

    fn some(value: &str) -> Option<OsString> {
        Some(OsString::from(value))
    }

    #[test]
    fn the_cwd_is_the_one_of_the_first_record_that_has_one() {
        let meta = meta_lines();
        assert_eq!(
            cwd_of(format!("{meta}{}", cwd_line("/home/u/proj", "oi")).as_bytes()),
            some("/home/u/proj")
        );
        assert_eq!(
            cwd_of(
                format!(
                    "{meta}{}{}{}",
                    cwd_line("/home/u/proj", "oi"),
                    cwd_line("/home/u/proj/sub", "oi"),
                    cwd_line("/outro", "oi")
                )
                .as_bytes()
            ),
            some("/home/u/proj"),
            "several: the first"
        );
        assert_eq!(
            cwd_of(format!("{meta}{}\n", talk(&uuid(10), "sem cwd")).as_bytes()),
            None
        );
        assert_eq!(
            cwd_of(format!("{meta}{}", cwd_line("/home/u/meu projeto/ação", "oi")).as_bytes()),
            some("/home/u/meu projeto/ação"),
            "space and accent as they are"
        );
    }

    /// A value with a JSON escape is never decoded: unknown. Empty too.
    #[test]
    fn a_cwd_with_an_escape_or_empty_is_unknown() {
        let meta = meta_lines();
        for escaped in [
            r#"/home/u/a\"b"#,
            r"/home/u/a\\b",
            r"/home/u/caf\u00e9",
            r"\\",
            "",
        ] {
            assert_eq!(
                cwd_of(format!("{meta}{}", cwd_line(escaped, "oi")).as_bytes()),
                None,
                "{escaped}"
            );
        }
        assert_eq!(
            cwd_of(
                format!(
                    "{meta}{}{}",
                    cwd_line(r"/home/u/a\\b", "oi"),
                    cwd_line("/home/u/proj", "oi")
                )
                .as_bytes()
            ),
            None,
            "the first record decides"
        );
    }

    #[test]
    fn a_cwd_in_the_content_or_in_a_nested_object_is_not_taken() {
        let meta = meta_lines();
        let a = uuid(10);
        assert_eq!(
            cwd_of(
                format!(
                    "{meta}{}\n{}",
                    talk(&a, r#"veja {\"cwd\":\"/outro\"}"#),
                    cwd_line("/home/u/proj", r#"o {\"cwd\":\"/outro\"} do arquivo"#)
                )
                .as_bytes()
            ),
            some("/home/u/proj"),
            "escaped in the content"
        );
        assert_eq!(
            cwd_of(format!(
                "{meta}{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"oi\"}},\
                 \"cwd\":\"/home/u/proj\",\"sessionId\":\"{a}\",\"toolUseResult\":{{\"cwd\":\"/outro\"}}}}\n"
            ).as_bytes()),
            None,
            "nested after"
        );
        assert_eq!(
            cwd_of(format!(
                "{meta}{{\"type\":\"user\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\
                 \"tool_use\",\"input\":{{\"cwd\":\"/outro\"}}}}]}},\"cwd\":\"/home/u/proj\",\
                 \"sessionId\":\"{a}\"}}\n"
            ).as_bytes()),
            None,
            "nested before"
        );
    }

    /// The corners of the sed: no closing quote is unknown; two "cwd":" that overlap are one (the
    /// last, the greedy `.*`); a \r stays.
    #[test]
    fn the_cwd_is_taken_as_sed_did() {
        assert_eq!(cwd_of(b"{\"cwd\":\"/a\n"), None);
        assert_eq!(cwd_of(b"{\"cwd\":\"cwd\":\"/b\"}\n"), some("/b"));
        assert_eq!(cwd_of(b"{\"cwd\":\"/a\r\"}\n"), some("/a\r"));
        assert_eq!(
            cwd_of(b"{\"cwd\":\"/a\"}"),
            some("/a"),
            "no final line break"
        );
    }

    /// GNU grep 3.12: a NUL in the file prints nothing (files up to the buffer of grep), and the
    /// first matching line with UTF-8 that glibc refuses takes the -m1 without being printed.
    #[test]
    fn the_binary_rules_of_grep_apply_to_the_cwd() {
        for (label, bytes, expected) in [
            ("NUL before", &b"x\0\n{\"cwd\":\"/a\"}\n"[..], None),
            ("NUL in the line", b"{\"cwd\":\"/a\",\"x\":\"\0\"}\n", None),
            ("NUL after", b"{\"cwd\":\"/a\"}\nx\0\n", None),
            ("invalid before", b"x\xff\n{\"cwd\":\"/a\"}\n", some("/a")),
            (
                "invalid in the line",
                b"{\"cwd\":\"/a\",\"x\":\"\xff\"}\n",
                None,
            ),
            ("invalid in the cwd", b"{\"cwd\":\"/a\xff\"}\n", None),
            (
                "invalid in the first",
                b"{\"cwd\":\"/a\xff\"}\n{\"cwd\":\"/b\"}\n",
                None,
            ),
            ("invalid after", b"{\"cwd\":\"/a\"}\nx\xff\n", some("/a")),
        ] {
            assert_eq!(cwd_of(bytes), expected, "{label}");
        }
    }

    #[test]
    fn a_missing_or_unreadable_file_has_no_cwd() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(conversation_cwd(&dir.path().join("nao existe.jsonl")), None);
        assert_eq!(conversation_cwd(dir.path()), None, "a dir");
        let file = dir.path().join("ilegivel.jsonl");
        fs::write(
            &file,
            format!("{}{}", meta_lines(), cwd_line("/home/u/proj", "oi")),
        )
        .unwrap();
        if !make_unreadable(&file) {
            return eprintln!("{SKIPPED}");
        }
        assert_eq!(conversation_cwd(&file), None);
    }
}
