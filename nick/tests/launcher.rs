//! The log of `launcher::render` (NS-81) against the prompts captured from the bash oracle
//! (bin/tests/fixtures/prompts/test_nick_agent_*, NS-78): the matrix of the differential of the
//! old bin/tests/test_nick_agent.sh (`diff_matrix`), each type the project offers, with the answers
//! of `render_args` there, byte for byte. The same check the bash suite made on the log of
//! `bin/nick-agent --render`, which left with it (NS-81).
//!
//! The `Host` comes from the environment of the process (`Host::from_process`), so the matrix runs
//! in a child run of this test with an environment of its own: the fakes of bin/tests/fixtures/bin
//! first in the PATH (the fake ai-jail of the jail on), a bwrap that is /bin/true, an empty HOME
//! and none of the keys of the jail of whoever runs the suite.

use std::fs;
use std::path::{Path, PathBuf};

use nick::launch::RenderRequest;
use nick::launcher::{Host, render};
use nick::stages::StageType;

const CHILD: &str = "NICK_TEST_LAUNCHER_RENDER_CHILD";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The description of the editor of the old bin/tests/test_nick_agent.sh (EDITOR_DESCRIPTION).
const EDITOR: &str = "Descrição longa de teste\ncom duas linhas.";

/// The answers of `render_args` of the old bin/tests/test_nick_agent.sh.
fn answers(kind: StageType) -> Vec<(&'static str, String)> {
    let pairs: Vec<(&'static str, &str)> = match kind {
        StageType::Po => vec![("--title", "Título de teste"), ("--description", EDITOR)],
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
            ("--description", EDITOR),
        ],
        StageType::TechLeaderJira => vec![
            ("--jira-link", "https://jira.example.com/browse/SC-2"),
            ("--description", "contexto extra"),
        ],
        StageType::Development => vec![("--jira-id", "SC-1")],
        StageType::Review => vec![("--jira-id", "SC-2"), ("--plan-path", "outro/plano.md")],
    };
    pairs.into_iter().map(|(f, v)| (f, v.to_string())).collect()
}

/// `diff_matrix` of the old bin/tests/test_nick_agent.sh: the name, the jail and the keys of the case.
const MATRIX: [(&str, bool, &str); 7] = [
    ("tudo_desligado", false, "TDD_ENABLED=\"false\"\n"),
    (
        "tudo_ligado",
        true,
        "JIRA_ENABLED=\"true\"\nSENTRY_ENABLED=\"true\"\nPRODUCTION_ENABLED=\"true\"\nTDD_ENABLED=\"true\"\nPERMISSION_ENABLED=\"true\"\nSTACK_DESCRIPTION=\"Bash e Rust\"\nJIRA_URL=\"https://j/browse/\"\n",
    ),
    (
        "so_jira",
        false,
        "JIRA_ENABLED=\"true\"\nTDD_ENABLED=\"false\"\n",
    ),
    (
        "so_sentry",
        false,
        "SENTRY_ENABLED=\"true\"\nTDD_ENABLED=\"false\"\n",
    ),
    (
        "so_production",
        false,
        "PRODUCTION_ENABLED=\"true\"\nTDD_ENABLED=\"false\"\n",
    ),
    ("so_tdd", false, "TDD_ENABLED=\"true\"\n"),
    (
        "so_permission",
        false,
        "PERMISSION_ENABLED=\"true\"\nTDD_ENABLED=\"false\"\n",
    ),
];

/// The matrix, run in this process (the child): one line per failure, and the count of cases.
fn run_matrix(root: &Path) -> (usize, Vec<String>) {
    let host = Host::from_process();
    let mut failures = Vec::new();
    let mut cases = 0;
    for (name, jail, keys) in MATRIX {
        let conf = format!(
            "{keys}JAIL_ENABLED=\"{jail}\"\nJAIL_CLIPBOARD=\"brando\"\nJAIL_ALLOW_HOSTS=\"docs.example.com\"\nJAIL_FORWARD_PORTS=\"5050 54320\"\n"
        );
        let jira = keys.contains("JIRA_ENABLED=\"true\"");
        let sentry = keys.contains("SENTRY_ENABLED=\"true\"");
        for kind in StageType::menu(jira, sentry) {
            cases += 1;
            let label = format!("{name}/{}", kind.key());
            let proj = root.join(format!("{name}_{}", kind.key()));
            fs::create_dir_all(proj.join(".nick")).unwrap();
            fs::write(proj.join(".nick/nick.conf"), &conf).unwrap();
            let logs = root.join(format!("logs_{name}_{}", kind.key()));
            let request = RenderRequest {
                template: None,
                kind,
                answers: answers(kind),
                logs_dir: Some(logs),
                checks: None,
                giveback: None,
            };
            let captured = repo()
                .join("bin/tests/fixtures/prompts")
                .join(format!("test_nick_agent_{name}"))
                .join(format!("{}.md", kind.key()));
            match render(&proj, &request, &host) {
                Err(err) => failures.push(format!("{label}: {err}")),
                Ok(rendered) => {
                    if kind == StageType::Review && matches!(name, "tudo_ligado" | "tudo_desligado")
                    {
                        stage_argv(&proj, &rendered.log, &host);
                    }
                    let log = fs::read(&rendered.log).unwrap();
                    if log != fs::read(&captured).unwrap() {
                        failures.push(format!("{label}: o log difere de {}", captured.display()));
                    }
                    let on = rendered.status.contains("ativa");
                    if on != jail {
                        failures.push(format!("{label}: status {}", rendered.status));
                    }
                }
            }
        }
    }
    (cases, failures)
}

#[test]
fn the_log_of_render_is_the_captured_prompt_of_the_matrix() {
    if let Some(out) = std::env::var_os(CHILD) {
        let root = tempfile::tempdir().unwrap();
        let (cases, failures) = run_matrix(&fs::canonicalize(root.path()).unwrap());
        fs::write(out, format!("{cases}\n{}", failures.join("\n"))).unwrap();
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink("/bin/true", bin.join("bwrap")).unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let out = tmp.path().join("out");
    let path = format!(
        "{}:{}:/usr/bin:/bin",
        repo().join("bin/tests/fixtures/bin").display(),
        bin.display()
    );
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_log_of_render_is_the_captured_prompt_of_the_matrix",
            "--test-threads=1",
        ])
        .env_clear()
        .env(CHILD, &out)
        .env("PATH", path)
        .env("HOME", &home)
        .env("TMPDIR", tmp.path())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let report = fs::read_to_string(&out).unwrap();
    let (cases, failures) = report.split_once('\n').unwrap();
    assert_eq!(failures, "", "falhas:\n{failures}");
    assert_eq!(cases, "41", "the 41 prompts of the matrix");
}

fn stage_argv(project: &Path, log: &Path, host: &Host) {
    use nick::{
        agents::{Engine, Stage},
        launch::{HolderKey, Launch},
        launcher::prepare,
        stage_models,
    };
    for engine in Engine::ALL {
        for resume in [false, true] {
            let argv = |variant| {
                let launch = if resume {
                    Launch::Resume {
                        reads: &[],
                        variant,
                        stage: Stage::Review,
                        engine,
                        opened_key: None,
                        holder_key: HolderKey::Ticket("NS-1"),
                        jail_off: false,
                        last_jail: None,
                        message: None,
                    }
                } else {
                    Launch::New {
                        reads: &[],
                        variant,
                        kind: StageType::Review,
                        engine,
                        prompt_file: log,
                    }
                };
                prepare(
                    project,
                    launch,
                    "11111111-1111-4111-8111-111111111111",
                    "test",
                    host,
                )
                .unwrap()
                .argv()
            };
            let run = stage_models::project(project, Stage::Review, engine, None).unwrap();
            assert!(run.is_none());
            assert_eq!(argv(run.as_ref()), argv(None));
            let settings = stage_models::applied(
                b"review:claude=abc;review:codex=abc",
                b"review:claude=high;review:codex=high",
                Stage::Review,
                engine,
                None,
            )
            .unwrap();
            let args = argv(Some(&settings));
            let pairs = match engine {
                Engine::Claude => [("--model", "abc"), ("--effort", "high")],
                Engine::Codex => [
                    ("-c", "model=\"abc\""),
                    ("-c", "model_reasoning_effort=\"high\""),
                ],
            };
            for (key, value) in pairs {
                assert!(args.windows(2).any(|w| w[0] == key && w[1] == value));
            }
        }
    }
}
