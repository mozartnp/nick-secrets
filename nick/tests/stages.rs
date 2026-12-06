//! The differential of the stages (NS-35): for the 8 types, the answers built the way the App
//! builds them (stages.rs, from raw values with spaces around them) and sent by the real
//! `launch::run_render` give the same log as `render_prompt` of auto_scrum/prompt.sh with the
//! answers as the read of the old menu left them, byte for byte, and the real `AgentSession::spawn`
//! with that log gives the argv of claude of before (a literal skeleton), but for `--session-id
//! <uuid> --name <name>`. Until the NS-75 the oracle was the old command-line script of the
//! auto_scrum, run side by side; it left the repository (ABOUT.md). It covers the mapping field →
//! argument that the bash differential (bin/tests/test_nick_agent.sh) does not see. The fake claude
//! of bin/tests/fixtures/bin records the argv; nothing real is launched, and the logs go to a
//! temporary dir (NICK_PROMPT_LOGS_DIR). Since the NS-40 it covers the epic too: the 6 types of PO
//! and Tech Leader with the ID of an epic, as the App fills it; since the NS-53, the two types with
//! the Jira link filled by the App.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use nick::agent_session::{AgentEvent, AgentSession};
use nick::launch::{self, Launch, RenderRequest};
use nick::stages::{self, Input, Rule, StageType};

/// The tests of this binary change and read the environment: one at a time.
static ENV: Mutex<()> = Mutex::new(());

const SESSION_ID: &str = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60";
const NAME: &str = "proj · Etapa · NS-1";
/// The text the App keeps from the editor (the file without the final line breaks, as
/// `$(cat ...)` and editor.rs take it), with spaces at the ends that nobody trims.
const EDITOR_VALUE: &str = "  Descrição longa de teste\ncom duas linhas.  ";

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel)
}

/// The fields the nick takes in the editor but the script still reads with `read` (NS-67: the
/// subject of the PO discussion and the optional extras, until the cleanup of the script), by
/// type and flag. Their sample is one line with no spaces at the ends, the only value `read` and
/// the editor give alike: a text of several lines has no parity with the script.
const READ_BY_THE_SCRIPT: [(StageType, &str, &str); 4] = [
    (StageType::PoDiscussion, "--title", "Assunto de paridade"),
    (StageType::PoJira, "--description", "extra do jira"),
    (StageType::PoSentry, "--description", "extra do sentry"),
    (
        StageType::TechLeaderJira,
        "--description",
        "contexto do jira",
    ),
];

/// The sample of a field of `kind` that the script reads with `read` and the nick in the editor.
fn read_by_the_script(kind: StageType, flag: &str) -> Option<&'static str> {
    READ_BY_THE_SCRIPT
        .iter()
        .find(|(k, f, _)| *k == kind && *f == flag)
        .map(|(_, _, value)| *value)
}

/// Whether the script reads the field with `read` (a line on its stdin): the line fields of the
/// nick and the ones of `READ_BY_THE_SCRIPT`.
fn script_reads(kind: StageType, field: &stages::Field) -> bool {
    field.input == Input::Line || read_by_the_script(kind, field.flag).is_some()
}

/// The raw answers of `kind`, as typed (spaces and tabs around them, which the read of the script
/// and the trim of the App take away, and a no-break space, which both keep), one per field; the
/// editor ones as the editor gives them (`READ_BY_THE_SCRIPT`: one line, read alike by both).
fn raw_values(kind: StageType) -> Vec<String> {
    kind.fields()
        .iter()
        .map(|field| match (field.input, field.rule) {
            (Input::Editor, _) => read_by_the_script(kind, field.flag)
                .unwrap_or(EDITOR_VALUE)
                .to_string(),
            (_, Rule::JiraId) => " NS-1\t".to_string(),
            (_, Rule::Plan) => match kind {
                StageType::Review => "  outro/plano.md ".to_string(),
                _ => String::new(),
            },
            // No line field is optional since the NS-67 (the extras went to the editor): blank,
            // skipped by both, if one comes back.
            (_, Rule::Optional) => "   ".to_string(),
            // A no-break space at the start: read keeps it (it is not in the IFS), and so does
            // the trim of the App; str::trim would take it.
            (_, Rule::Required | Rule::Text) => format!(" \u{a0}resposta de {} \t", field.flag),
        })
        .collect()
}

/// The variable of prompt.sh each flag of the answers fills.
fn variable_of(flag: &str) -> &'static str {
    match flag {
        "--title" => "TITLE",
        "--description" => "DESCRIPTION",
        "--jira-id" => "JIRA_ID",
        "--jira-link" => "JIRA_LINK",
        "--sentry-link" => "SENTRY_LINK",
        "--plan-path" => "PLAN_PATH",
        other => panic!("a flag with no variable: {other}"),
    }
}

/// The oracle of the log (NS-75, in the place of `main()` of the removed script): the fixture
/// bin/tests/fixtures/render_oracle.sh, the same of bin/tests/test_nick_agent.sh, with the cwd at
/// `project` and the answers of `values` as the read of the old menu left them (a line answer
/// without the spaces, tabs and line breaks at its ends; the editor text as it is), writing the
/// prompt into `root`. It loads the config by the bridge (with this nick, ORACLE_NICK_BIN), fills the default plan of before and
/// runs `render_prompt` of prompt.sh: never the code of the App nor the one of the launcher.
fn oracle_log(project: &Path, kind: StageType, values: &[String], root: &Path) -> PathBuf {
    let log = root.join(format!("oracle_{}.md", kind.key()));
    let mut command = Command::new("bash");
    command
        .arg(repo("bin/tests/fixtures/render_oracle.sh"))
        .arg(kind.key())
        .arg(&log)
        .current_dir(project)
        .env_remove("NICK_PROMPT_LOGS_DIR")
        .env("ORACLE_NICK_BIN", env!("CARGO_BIN_EXE_nick"))
        .stdin(Stdio::null());
    for (field, value) in kind.fields().iter().zip(values) {
        let answer = if script_reads(kind, field) {
            value.trim_matches([' ', '\t', '\n'])
        } else {
            value.as_str()
        };
        command.env(format!("ORACLE_{}", variable_of(field.flag)), answer);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}: the oracle failed: {}",
        kind.key(),
        String::from_utf8_lossy(&output.stderr)
    );
    log
}

/// The argv of claude of before, but for `--session-id <uuid> --name <name>`, with the jail off:
/// the literal skeleton (captured from the removed script,
/// .nick/docs/NS-75/literais_capturados.txt) of bin/tests/fixtures/argv/, the same files of
/// bin/tests/test_nick_agent.sh, one argument per line, with its markers replaced — `<regras>`
/// (lib/claude/permissions.json), `<aviso>` (`claude_permission_notice` of lib/claude/) and
/// `<prompt>` (the log, without its final line breaks, as the `$(cat)` of the launcher).
fn expected_argv(kind: StageType, log: &Path) -> String {
    let file = if kind == StageType::Development {
        "bin/tests/fixtures/argv/claude_development.txt"
    } else {
        "bin/tests/fixtures/argv/claude.txt"
    };
    let skeleton = fs::read_to_string(repo(file)).unwrap();
    assert!(skeleton.contains("<prompt>"), "{file}: {skeleton:?}");
    let rules = fs::read_to_string(repo("lib/claude/permissions.json")).unwrap();
    let notice = Command::new("bash")
        .arg("-c")
        .arg("source \"$1\"; claude_permission_notice")
        .arg("notice")
        .arg(repo("lib/claude/claude.sh"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(notice.status.success());
    let notice = String::from_utf8(notice.stdout).unwrap();
    let prompt = fs::read_to_string(log).unwrap();
    skeleton
        .lines()
        .map(|arg| match arg {
            "<regras>" => rules.trim_end_matches('\n').to_string(),
            "<aviso>" => notice.trim_end_matches('\n').to_string(),
            "<prompt>" => prompt.trim_end_matches('\n').to_string(),
            literal => literal.to_string(),
        })
        .map(|arg| arg + "\n")
        .collect()
}

/// `argv` without the 4 lines `--session-id <uuid> --name <name>`.
fn without_session(argv: &str) -> String {
    argv.replacen(
        &format!("--session-id\n{SESSION_ID}\n--name\n{NAME}\n"),
        "",
        1,
    )
}

#[test]
fn the_app_and_the_script_build_the_same_prompt_and_argv_for_every_type() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // NS-77: the launcher reads the config through this nick (NICK_BIN, launch.rs).
    launch::set_nick_bin(env!("CARGO_BIN_EXE_nick").into());
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let project = root.join("proj");
    fs::create_dir_all(project.join(".nick")).unwrap();
    fs::write(
        project.join(".nick/nick.conf"),
        [
            "STACK_DESCRIPTION=\"Bash e Rust\"",
            "JIRA_ENABLED=\"true\"",
            "SENTRY_ENABLED=\"true\"",
            "PRODUCTION_ENABLED=\"true\"",
            "PERMISSION_ENABLED=\"true\"",
            "TDD_ENABLED=\"true\"",
            "JAIL_ENABLED=\"false\"",
            "",
        ]
        .join("\n"),
    )
    .unwrap();
    let agent_argv = root.join("agent.argv");
    let path = format!(
        "{}:{}",
        repo("bin/tests/fixtures/bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    // SAFETY: the other test of this binary waits for the lock of ENV (taken above), and this
    // one has no thread of its own yet: the launcher (run by run_render and by the PTY of
    // AgentSession) inherits the fake claude in the PATH, its log and the dir of the logs of the
    // prompts.
    unsafe {
        std::env::set_var("PATH", &path);
        std::env::set_var("FAKE_CLAUDE_LOG", &agent_argv);
        std::env::remove_var("FAKE_CLAUDE_MODE");
        std::env::set_var("NICK_PROMPT_LOGS_DIR", root.join("agent_logs"));
    }
    for kind in StageType::ALL {
        let values = raw_values(kind);
        let answers = stages::render_args(kind, &values).expect("the answers pass");
        let rendered = launch::run_render(
            &nick::resources::Resources::checkout().launcher(),
            &project,
            &RenderRequest {
                kind,
                answers,
                logs_dir: None,
            },
        )
        .unwrap_or_else(|err| panic!("{}: {err}", kind.key()));
        let oracle = oracle_log(&project, kind, &values, &root);
        assert_eq!(
            fs::read(&rendered.log).unwrap(),
            fs::read(&oracle).unwrap(),
            "{}: the log of the shell is the one of render_prompt, byte for byte",
            kind.key()
        );
        // A guard of the sample: the answers reached the prompt, trimmed (and the editor text
        // as it is; NS-67: the extra of the PO Jira and the subject of the discussion too).
        if kind == StageType::PoJira {
            assert!(
                rendered
                    .prompt
                    .contains("(opcional, complementa o ticket buscado): extra do jira\n"),
                "{}",
                rendered.prompt
            );
        }
        if kind == StageType::PoDiscussion {
            assert!(
                rendered.prompt.contains("\nAssunto de paridade\n"),
                "{}",
                rendered.prompt
            );
        }
        if kind == StageType::Po {
            assert!(
                rendered.prompt.contains(EDITOR_VALUE),
                "{}",
                rendered.prompt
            );
            assert!(rendered.prompt.contains("\u{a0}resposta de --title"));
        }
        let _ = fs::remove_file(&agent_argv);
        let (tx, rx) = mpsc::channel::<AgentEvent>();
        let mut session = AgentSession::spawn(
            &nick::resources::Resources::checkout().launcher(),
            &project,
            1,
            SESSION_ID,
            NAME,
            Launch::New {
                kind,
                prompt_file: &rendered.log,
            },
            (24, 80),
            tx,
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        while session.exit_code().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(session.exit_code(), Some(0), "{}", kind.key());
        session.wait();
        drop(rx);
        let agent = fs::read_to_string(&agent_argv).unwrap();
        assert!(
            agent.contains(&format!("--session-id\n{SESSION_ID}\n--name\n{NAME}\n")),
            "{}: {agent}",
            kind.key()
        );
        assert_eq!(
            without_session(&agent),
            expected_argv(kind, &rendered.log),
            "{}: the argv of claude is the one of before, but for --session-id/--name",
            kind.key()
        );
        let auto = "--permission-mode\nauto\n";
        assert_eq!(
            agent.contains(auto),
            kind == StageType::Development,
            "{}: auto mode only in the Development stage",
            kind.key()
        );
    }
    assert_eq!(
        fs::read_dir(root.join("agent_logs")).unwrap().count(),
        StageType::ALL.len(),
        "one log per type, in the dir of the test"
    );
    // The epic (NS-40): for the 6 types of PO and Tech Leader, the answers the App builds from
    // `initial_values("EPIC-1")` (the ID of the epic in the field of the Jira ID, as the App fills
    // it) give the log of render_prompt with `EPIC-1` typed, byte for byte.
    let epic_root = root.join("epic");
    fs::create_dir_all(&epic_root).unwrap();
    for kind in StageType::epic_menu(true, true) {
        let initial = kind.initial_values("EPIC-1", None);
        let values: Vec<String> = raw_values(kind)
            .into_iter()
            .zip(kind.fields())
            .zip(initial)
            .map(|((raw, field), initial)| match field.rule {
                Rule::JiraId => initial,
                _ => raw,
            })
            .collect();
        let answers = stages::render_args(kind, &values).expect("the answers pass");
        let rendered = launch::run_render(
            &nick::resources::Resources::checkout().launcher(),
            &project,
            &RenderRequest {
                kind,
                answers,
                logs_dir: None,
            },
        )
        .unwrap_or_else(|err| panic!("{} of an epic: {err}", kind.key()));
        let oracle = oracle_log(&project, kind, &values, &epic_root);
        assert_eq!(
            fs::read(&rendered.log).unwrap(),
            fs::read(&oracle).unwrap(),
            "{} of an epic: the log of the shell is the one of render_prompt, byte for byte",
            kind.key()
        );
        if kind == StageType::TechLeader {
            assert!(
                rendered.prompt.contains(".nick/docs/EPIC-1/plan.md"),
                "the plan of the epic in its folder: {}",
                rendered.prompt
            );
        }
    }
    // The Jira link (NS-53): with a JIRA_URL in the config (which no template uses), for the two
    // types with the link, the answers the App builds from `initial_values` with the link of
    // `tickets::jira_link`, not edited, give the log of render_prompt with the same link typed,
    // byte for byte.
    let base = "https://empresa.atlassian.net/jira/browse/";
    let conf = fs::read_to_string(project.join(".nick/nick.conf")).unwrap();
    fs::write(
        project.join(".nick/nick.conf"),
        format!("{conf}JIRA_URL=\"{base}\"\n"),
    )
    .unwrap();
    let link_root = root.join("link");
    fs::create_dir_all(&link_root).unwrap();
    for kind in [StageType::PoJira, StageType::TechLeaderJira] {
        let link = nick::tickets::jira_link(Some(base), "NS-1", false);
        assert_eq!(
            link.as_deref(),
            Some("https://empresa.atlassian.net/jira/browse/NS-1")
        );
        let initial = kind.initial_values("NS-1", link.as_deref());
        let values: Vec<String> = raw_values(kind)
            .into_iter()
            .zip(kind.fields())
            .zip(initial)
            .map(|((raw, field), initial)| {
                if field.flag == "--jira-link" {
                    initial
                } else {
                    raw
                }
            })
            .collect();
        assert_eq!(values[0], "https://empresa.atlassian.net/jira/browse/NS-1");
        let answers = stages::render_args(kind, &values).expect("the answers pass");
        let rendered = launch::run_render(
            &nick::resources::Resources::checkout().launcher(),
            &project,
            &RenderRequest {
                kind,
                answers,
                logs_dir: None,
            },
        )
        .unwrap_or_else(|err| panic!("{} with the link: {err}", kind.key()));
        let oracle = oracle_log(&project, kind, &values, &link_root);
        assert_eq!(
            fs::read(&rendered.log).unwrap(),
            fs::read(&oracle).unwrap(),
            "{} with the link: the log of the shell is the one of render_prompt, byte for byte",
            kind.key()
        );
        assert!(
            rendered
                .prompt
                .contains("https://empresa.atlassian.net/jira/browse/NS-1"),
            "the link reached the prompt: {}",
            rendered.prompt
        );
    }
}

/// The menu of an epic is only of the nick (NS-40): the menu of the stages with Jira and Sentry
/// on has the 8 types (the literal list of the old menu, the `ALL_TYPES` of
/// bin/tests/test_nick_agent.sh; until the NS-75 its `choose_type` ran for real here), while
/// `epic_menu` has only the 6 of PO and Tech Leader.
#[test]
fn the_menu_of_an_epic_is_only_of_the_nick() {
    let script: Vec<String> = [
        "po",
        "po_discussion",
        "po_jira",
        "po_sentry",
        "tech_leader",
        "tech_leader_jira",
        "development",
        "review",
    ]
    .iter()
    .map(|key| key.to_string())
    .collect();
    let all: Vec<String> = StageType::menu(true, true)
        .iter()
        .map(|kind| kind.key().to_string())
        .collect();
    assert_eq!(script, all, "the 8 types of before, in their order");
    assert_eq!(script.len(), 8);
    let epic: Vec<&str> = StageType::epic_menu(true, true)
        .iter()
        .map(|kind| kind.key())
        .collect();
    assert_eq!(
        epic,
        [
            "po",
            "po_discussion",
            "po_jira",
            "po_sentry",
            "tech_leader",
            "tech_leader_jira"
        ]
    );
    assert!(
        script.iter().any(|key| key == "development"),
        "the script offers Dev"
    );
    assert!(!epic.contains(&"development") && !epic.contains(&"review"));
}
