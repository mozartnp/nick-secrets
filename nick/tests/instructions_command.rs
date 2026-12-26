//! Integration test of `nick instructions validate [<projeto>]` (NS-94, D1): the check of the
//! instructions of a project, out of the TUI and with no AI, that writes nothing (not in the
//! project, not in the state dir), with the exit code 0 (passed), 1 (failed) or 2 (usage).

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use nick::instructions::{
    AGENTS_TEMPLATE, CLAUDE_TEMPLATE, HISTORY_TEMPLATE, QUALITY_TEMPLATE, inspect, validation_text,
};

const USAGE: &str = "Uso: nick\nUso: nick repeticao <projeto> [<caso> [avaliar|resultado]]\n\
                     Uso: nick instructions validate [<projeto>]\n";

struct Env {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    state: PathBuf,
    project: PathBuf,
}

/// A project that follows the standard, and an empty HOME and state dir.
fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let (home, state, project) = (root.join("home"), root.join("state"), root.join("p"));
    for dir in [&home, &state, &project.join(".nick")] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(project.join("AGENTS.md"), AGENTS_TEMPLATE).unwrap();
    fs::write(project.join("CLAUDE.md"), CLAUDE_TEMPLATE).unwrap();
    fs::write(project.join("QUALITY.md"), QUALITY_TEMPLATE).unwrap();
    fs::write(project.join(".nick/HISTORY.md"), HISTORY_TEMPLATE).unwrap();
    fs::write(
        project.join(".nick/.gitignore"),
        "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n",
    )
    .unwrap();
    Env {
        _tmp: tmp,
        home,
        state,
        project,
    }
}

fn nick(env: &Env, cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nick"))
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &env.home)
        .env("XDG_STATE_HOME", &env.state)
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_project_that_follows_the_standard_passes_with_0() {
    let env = env();
    let project = env.project.to_str().unwrap();
    let out = nick(&env, &env.home, &["instructions", "validate", project]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stdout(&out), "Resultado: passou (0 avisos).\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn a_project_with_failures_fails_with_1_and_the_lines() {
    let env = env();
    fs::remove_file(env.project.join(".nick/HISTORY.md")).unwrap();
    fs::write(env.project.join("CLAUDE.md"), "@AGENTS.md\nregra própria\n").unwrap();
    let out = nick(
        &env,
        &env.home,
        &["instructions", "validate", env.project.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(
        text.starts_with("FALHA: O CLAUDE.md deve ter só a linha @AGENTS.md"),
        "{text}"
    );
    assert!(
        text.contains("FALHA: Falta o .nick/HISTORY.md.\n"),
        "{text}"
    );
    assert!(
        text.ends_with("Resultado: falhou (2 falhas, 0 avisos).\n"),
        "{text}"
    );
}

#[test]
fn without_a_project_it_validates_the_cwd() {
    let env = env();
    fs::remove_file(env.project.join("QUALITY.md")).unwrap();
    let out = nick(&env, &env.project, &["instructions", "validate"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        stdout(&out),
        "FALHA: Falta o QUALITY.md na raiz do projeto.\nResultado: falhou (1 falha, 0 avisos).\n"
    );
}

/// The text of the command is the one of `validation_text` (the dialog and the Done use it too).
#[test]
fn the_output_is_the_validation_text() {
    let env = env();
    fs::write(
        env.project.join("AGENTS.md"),
        format!("{AGENTS_TEMPLATE}`sumiu/x.md`\n"),
    )
    .unwrap();
    fs::create_dir_all(env.project.join("docs/regras")).unwrap();
    fs::write(env.project.join("docs/regras/x.md"), "a".repeat(9_000)).unwrap();
    let out = nick(&env, &env.project, &["instructions", "validate"]);
    let (text, code) = validation_text(&inspect(&env.project));
    assert_eq!(
        (stdout(&out), out.status.code()),
        (text, Some(i32::from(code)))
    );
}

#[test]
fn errors_of_usage_exit_with_2_and_the_message_on_stderr() {
    let env = env();
    let missing = env.home.join("nao-existe");
    let file = env.project.join("AGENTS.md");
    for (args, error) in [
        (
            vec!["instructions"],
            "Erro: falta a ação do comando instructions (validate).".to_string(),
        ),
        (
            vec!["instructions", "other"],
            "Erro: argumento desconhecido: 'other'".to_string(),
        ),
        (
            vec!["instructions", "validate", ".", "extra"],
            "Erro: argumento desconhecido: 'extra'".to_string(),
        ),
        (
            vec!["instructions", "validate", missing.to_str().unwrap()],
            format!("Erro: o projeto {} não existe.", missing.display()),
        ),
        (
            vec!["instructions", "validate", file.to_str().unwrap()],
            format!("Erro: o projeto {} não é uma pasta.", file.display()),
        ),
    ] {
        let out = nick(&env, &env.project, &args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("{error}\n{USAGE}"),
            "{args:?}"
        );
    }
}

/// The other arguments keep their output (the unknown argument byte for byte).
#[test]
fn version_repeticao_and_an_unknown_argument_keep_their_output() {
    let env = env();
    let out = nick(&env, &env.home, &["--help"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "Erro: argumento desconhecido: '--help'\nUso: nick\n\
         Uso: nick repeticao <projeto> [<caso> [avaliar|resultado]]\n"
    );
    let out = nick(&env, &env.home, &["--version"]);
    assert_eq!(stdout(&out), format!("nick {}\n", nick::version::long()));
    let out = nick(&env, &env.home, &["repeticao"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("Erro: falta o <projeto>"));
}

/// Nothing written: the tree of the project the same (path, size, mtime, content), a project
/// only for reading checked, and nothing created in the HOME nor in the state dir.
#[test]
fn the_command_writes_nothing() {
    let env = env();
    fs::create_dir_all(env.project.join("docs/regras")).unwrap();
    fs::write(env.project.join("docs/regras/x.md"), "`lib.rs`\n").unwrap();
    let before = common::snapshot(&env.project);
    let out = nick(
        &env,
        &env.home,
        &["instructions", "validate", env.project.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert_eq!(common::snapshot(&env.project), before);
    assert_eq!(fs::read_dir(&env.home).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&env.state).unwrap().count(), 0);

    let read_only = |mode: u32| {
        for dir in [
            &env.project,
            &env.project.join(".nick"),
            &env.project.join("docs/regras"),
        ] {
            fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    read_only(0o555);
    let out = nick(&env, &env.project, &["instructions", "validate"]);
    read_only(0o755);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert!(stdout(&out).contains("`lib.rs` não existe."));
    assert_eq!(common::snapshot(&env.project), before);
}
