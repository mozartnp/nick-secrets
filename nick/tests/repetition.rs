//! NS-105: the controlled repetition, against the disk (the pure rules are in the unit tests of
//! src/repetition/).

#[path = "common/git.rs"]
mod common_git;

use common_git::{git, isolated};
use nick::repetition::{case, git as rgit};
use std::{
    fs,
    path::{Path, PathBuf},
};

const VARIANT: &str =
    "ENGINE=\"codex\"\nSTAGES=\"review\"\nMODEL=\"m\"\nEFFORT=\"\"\nALTERNATE=\"false\"\n";

fn write_case(project: &Path, name: &str, files: &[(&str, &str)]) {
    let dir = project.join(case::CASES_DIR).join(name);
    fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        fs::write(dir.join(file), text).unwrap();
    }
}

fn review_conf(variants: &str) -> String {
    format!(
        "TYPE=\"review\"\nENGINE=\"codex\"\nSTATE=\"refs/nick/review/NS-1/1\"\nBASE=\"\"\n\
         JIRA_ID=\"NS-1\"\nTITLE=\"\"\nVARIANTS=\"{variants}\"\nREPETITIONS=\"2\"\n\
         TIMEOUT_MINUTES=\"10\"\n"
    )
}

fn review_files(variants: &str) -> Vec<(&'static str, String)> {
    vec![
        (case::CONF_FILE, review_conf(variants)),
        (case::CRITERIA_FILE, "- acha o defeito do prazo".into()),
        (case::DEFECTS_FILE, "- [x] (alta) prazo\n".into()),
        (case::PLAN_FILE, "# plano\n".into()),
    ]
}

fn write_review(project: &Path, name: &str, variants: &str) {
    let files = review_files(variants);
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, b.as_str())).collect();
    write_case(project, name, &files);
}

fn write_variant(project: &Path, name: &str, conf: &str) {
    let dir = project.join(".nick/variants").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("variant.conf"), conf).unwrap();
}

#[test]
fn a_case_is_loaded_with_its_variants() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    write_variant(p, "sonnet-medio", VARIANT);
    write_review(p, "ns1-r1", "sonnet-medio");
    let (c, variants) = case::load(p, "ns1-r1").unwrap();
    assert_eq!(c.name, "ns1-r1");
    assert_eq!(variants.len(), 1);
    assert_eq!(variants[0].name, "sonnet-medio");
    assert_eq!(c.defects, ["(alta) prazo"]);
}

#[test]
fn a_missing_variant_or_case_is_a_problem() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    write_review(p, "ns1-r1", "nao-existe");
    assert_eq!(
        case::load(p, "ns1-r1").unwrap_err(),
        ["caso.conf: a variante nao-existe não existe ou é inválida."]
    );
    assert_eq!(
        case::load(p, "outro").unwrap_err(),
        [format!(
            "O caso outro não existe em {}.",
            p.join(case::CASES_DIR).display()
        )]
    );
    assert_eq!(
        case::load(p, "../x").unwrap_err(),
        ["Nome do caso inválido: '../x'."]
    );
}

#[test]
fn the_list_is_in_order_of_name_with_the_problems_of_each_case() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    assert!(case::list(p).unwrap().is_empty(), "no folder: no case");
    write_review(p, "b-caso", "");
    let mut bad = review_conf("");
    bad = bad.replace("REPETITIONS=\"2\"", "REPETITIONS=\"20\"");
    write_case(p, "a-caso", &[(case::CONF_FILE, &bad)]);
    // A file at the top of the folder is not a case.
    fs::write(p.join(case::CASES_DIR).join("LEIA.md"), "x").unwrap();
    let all = case::list(p).unwrap();
    let names: Vec<_> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["a-caso", "b-caso"]);
    let problems = all[0].1.as_ref().unwrap_err();
    assert!(
        problems.contains(&"caso.conf: REPETITIONS precisa ser de 2 a 10.".to_string()),
        "{problems:?}"
    );
    assert!(all[1].1.is_ok());
}

#[test]
fn an_unknown_file_is_ignored_and_out_of_the_fingerprint() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    write_review(p, "c", "");
    let before = case::load(p, "c").unwrap().0.fingerprint;
    fs::write(p.join(case::CASES_DIR).join("c/notas.txt"), "x").unwrap();
    assert_eq!(case::load(p, "c").unwrap().0.fingerprint, before);
}

#[test]
fn a_file_too_large_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    write_review(p, "c", "");
    let big = "x".repeat(case::MAX_FILE_BYTES as usize + 1);
    fs::write(p.join(case::CASES_DIR).join("c").join(case::PLAN_FILE), big).unwrap();
    assert_eq!(
        case::load(p, "c").unwrap_err(),
        ["plan.md: o arquivo passa de 1 MiB."]
    );
}

// ---- F3: the temporary repository (real git) ----

fn repetition_git() -> rgit::Git {
    rgit::Git {
        env: isolated(),
        ..rgit::Git::default()
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

const NICK_CONF: &str = "JAIL_ENABLED=\"false\"\n";
const REVIEW: &str = "<!-- nick-review\nrodada: 1\ngravada_em: 2026-12-22T10:00:00Z\n\
    resultado: reprovado\nalta: 1\nmédia: 0\nbaixa: 0\n-->\n# Review\n\n- (alta) Falta o prazo\n";

/// A project with a commit (the `.nick/` tree, a tracked `nick.conf`, code) in a dir named with a
/// space, and the dir of the state of the nick beside it.
fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("meu projeto");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    write(&root, "src/main.rs", "fn main() {}\n");
    write(&root, "README.md", "# p\n");
    nick::docs::prepare_nick_dir(&root).unwrap();
    write(&root, ".nick/nick.conf", NICK_CONF);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "primeiro"]);
    let state = base.join("estado");
    (tmp, root, state)
}

/// What must not change in the real project: its status, stash, refs, worktrees and every file.
fn footprint(root: &Path) -> Vec<String> {
    let mut out = vec![
        git(
            root,
            &[
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignored",
            ],
        ),
        git(root, &["stash", "list"]),
        git(root, &["for-each-ref"]),
        git(root, &["worktree", "list", "--porcelain"]),
    ];
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let m = fs::symlink_metadata(&path).unwrap();
            out.push(format!(
                "{} {} {:?}",
                path.display(),
                m.len(),
                m.modified().unwrap()
            ));
            if m.is_dir() && !path.ends_with(".git/objects") {
                walk(&path, out);
            }
        }
    }
    walk(root, &mut out);
    out
}

fn status(repo: &Path) -> String {
    git(repo, &["status", "--porcelain=v1", "--untracked-files=all"])
}

#[test]
fn a_ref_of_the_ns104_gives_the_parent_as_head_and_the_changes_in_the_tree() {
    let (_tmp, root, state) = project();
    let first = git(&root, &["rev-parse", "HEAD"]).trim().to_string();
    write(&root, "src/main.rs", "fn main() { novo() }\n");
    write(&root, "src/novo.rs", "fn novo() {}\n");
    write(&root, &nick::docs::review_path("NS-1"), REVIEW);
    write(&root, &nick::docs::plan_path("NS-1"), "# plano real\n");
    let g = nick::snapshot::Git {
        env: isolated(),
        ..nick::snapshot::Git::default()
    };
    let round = nick::snapshot::Round {
        number: 1,
        at: "2026-12-22T10:00:00Z",
        declared: [1, 0, 0],
    };
    let outcome = nick::snapshot::capture_with(&g, &root, "NS-1", round, REVIEW.as_bytes());
    assert!(
        matches!(outcome, nick::snapshot::Outcome::Saved { .. }),
        "{outcome:?}"
    );
    write(&root, ".nick/nick.conf", "JAIL_ENABLED=\"true\"\n");
    let before = footprint(&root);
    let rg = repetition_git();
    let resolved = rgit::resolve(&rg, &root, "refs/nick/review/NS-1/1", "").unwrap();
    assert_eq!(resolved.base, first);
    assert_eq!(resolved.toplevel, root);
    let extra = rgit::Extra {
        nick_conf: fs::read(root.join(".nick/nick.conf")).unwrap(),
        plan: Some(("NS-1".into(), b"# plano do caso\n".to_vec())),
    };
    let temp = rgit::prepare(&rg, &state.join("repeticao/tmp"), &resolved, &extra).unwrap();
    let repo = temp.repo.clone();
    assert!(repo.starts_with(state.join("repeticao/tmp")));
    assert_eq!(
        git(&repo, &["rev-parse", "HEAD"]).trim(),
        first,
        "HEAD at the BASE"
    );
    assert_eq!(
        fs::read_to_string(repo.join("src/main.rs")).unwrap(),
        "fn main() { novo() }\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join("src/novo.rs")).unwrap(),
        "fn novo() {}\n"
    );
    let st = status(&repo);
    assert!(st.contains(" M src/main.rs"), "{st}");
    assert!(st.contains("?? src/novo.rs"), "{st}");
    assert!(
        st.contains(" M .nick/nick.conf"),
        "the nick.conf of now: {st}"
    );
    assert_eq!(
        fs::read_to_string(repo.join(".nick/nick.conf")).unwrap(),
        "JAIL_ENABLED=\"true\"\n"
    );
    assert!(
        !repo.join(nick::docs::review_path("NS-1")).exists(),
        "no review.md"
    );
    assert!(
        !repo.join(".nick/docs/NS-1/defeitos-rodada-1.md").exists(),
        "no defects"
    );
    assert_eq!(
        fs::read_to_string(repo.join(nick::docs::plan_path("NS-1"))).unwrap(),
        "# plano do caso\n",
        "the plan of the case, not the real one"
    );
    let diff = String::from_utf8(rgit::diff(&rg, &repo, &resolved.base).unwrap()).unwrap();
    assert!(diff.contains("+fn main() { novo() }"), "{diff}");
    assert!(diff.contains("+fn novo() {}"), "untracked too: {diff}");
    let dir = temp.path().to_path_buf();
    drop(temp);
    assert!(!dir.exists(), "the temporary dir is removed");
    assert_eq!(footprint(&root), before, "the real project is the same");
}

#[test]
fn a_plain_commit_with_an_empty_base_gives_a_clean_tree() {
    let (_tmp, root, state) = project();
    let first = git(&root, &["rev-parse", "HEAD"]).trim().to_string();
    write(&root, "src/main.rs", "fn main() { 2 }\n");
    git(&root, &["commit", "-qam", "segundo"]);
    write(&root, "trabalho.txt", "em andamento\n");
    let before = footprint(&root);
    let rg = repetition_git();
    let resolved = rgit::resolve(&rg, &root, &first, "").unwrap();
    assert_eq!(
        (resolved.state.as_str(), resolved.base.as_str()),
        (first.as_str(), first.as_str())
    );
    let extra = rgit::Extra {
        nick_conf: NICK_CONF.into(),
        plan: None,
    };
    let temp = rgit::prepare(&rg, &state, &resolved, &extra).unwrap();
    assert_eq!(status(&temp.repo), "", "a clean tree");
    assert_eq!(git(&temp.repo, &["rev-parse", "HEAD"]).trim(), first);
    assert_eq!(
        fs::read_to_string(temp.repo.join("src/main.rs")).unwrap(),
        "fn main() {}\n",
        "the commit asked, not the HEAD of the project"
    );
    assert!(!temp.repo.join("trabalho.txt").exists());
    assert_eq!(rgit::diff(&rg, &temp.repo, &first).unwrap(), b"");
    drop(temp);
    assert_eq!(footprint(&root), before);
    assert_eq!(fs::read_dir(&state).unwrap().count(), 0);
}

#[test]
fn a_base_given_is_used_and_the_errors_are_clear() {
    let (_tmp, root, state) = project();
    let first = git(&root, &["rev-parse", "HEAD"]).trim().to_string();
    write(&root, "src/main.rs", "fn main() { 2 }\n");
    git(&root, &["commit", "-qam", "segundo"]);
    let rg = repetition_git();
    let r = rgit::resolve(&rg, &root, "HEAD", &first).unwrap();
    assert_eq!(r.base, first);
    assert_ne!(r.state, first);
    assert_eq!(
        rgit::resolve(&rg, &root, "refs/nick/review/NS-104/1", "").unwrap_err(),
        "A ref refs/nick/review/NS-104/1 não existe no projeto."
    );
    assert_eq!(
        rgit::resolve(
            &rg,
            &root,
            "HEAD",
            "0123456789abcdef0123456789abcdef01234567"
        )
        .unwrap_err(),
        "O commit 0123456789abcdef0123456789abcdef01234567 não existe no projeto."
    );
    let tree = git(&root, &["rev-parse", "HEAD^{tree}"]).trim().to_string();
    assert_eq!(
        rgit::resolve(&rg, &root, &tree, "").unwrap_err(),
        format!("O commit {tree} não existe no projeto."),
        "a tree is no commit"
    );
    let plain = state.join("sem-git");
    fs::create_dir_all(&plain).unwrap();
    assert_eq!(
        rgit::resolve(&rg, &plain, "HEAD", "").unwrap_err(),
        format!("{} não é um repositório git.", plain.display())
    );
    // A ref of the NS-104 saved with no commit in the project has no parent.
    let orphan = git(&root, &["commit-tree", &tree, "-m", "sem pai"])
        .trim()
        .to_string();
    git(&root, &["update-ref", "refs/nick/review/NS-9/1", &orphan]);
    assert_eq!(
        rgit::resolve(&rg, &root, "refs/nick/review/NS-9/1", "").unwrap_err(),
        "O estado refs/nick/review/NS-9/1 não tem pai (um repositório sem commit quando foi \
         guardado): informe o BASE."
    );
    // The temporary dir is removed when the preparation fails in the middle.
    let bad = rgit::Resolved {
        state: "0123456789abcdef0123456789abcdef01234567".into(),
        ..r
    };
    assert!(rgit::prepare(&rg, &state.join("tmp"), &bad, &rgit::Extra::default()).is_err());
    assert_eq!(fs::read_dir(state.join("tmp")).unwrap().count(), 0);
}

#[test]
fn a_link_in_the_state_never_takes_a_write_out_of_the_temporary_dir() {
    let (_tmp, root, state) = project();
    let outside = state.join("fora");
    fs::create_dir_all(outside.join("docs")).unwrap();
    fs::write(outside.join("docs/x"), "intacto").unwrap();
    // The state has .nick/docs and .nick/nick.conf as links to dirs out of the repository.
    fs::remove_file(root.join(".nick/nick.conf")).unwrap();
    std::os::unix::fs::symlink(outside.join("conf"), root.join(".nick/nick.conf")).unwrap();
    fs::remove_dir_all(root.join(".nick/docs")).unwrap();
    std::os::unix::fs::symlink(outside.join("docs"), root.join(".nick/docs")).unwrap();
    git(&root, &["add", "-f", ".nick/nick.conf", ".nick/docs"]);
    git(&root, &["commit", "-qm", "links"]);
    let rg = repetition_git();
    let resolved = rgit::resolve(&rg, &root, "HEAD", "").unwrap();
    let extra = rgit::Extra {
        nick_conf: NICK_CONF.into(),
        plan: Some(("NS-1".into(), b"p".to_vec())),
    };
    let temp = rgit::prepare(&rg, &state.join("tmp"), &resolved, &extra).unwrap();
    assert_eq!(
        fs::read_to_string(outside.join("docs/x")).unwrap(),
        "intacto"
    );
    assert!(
        !outside.join("conf").exists(),
        "nothing written through the link"
    );
    assert!(!outside.join("docs/NS-1").exists());
    assert!(
        !fs::symlink_metadata(temp.repo.join(".nick/nick.conf"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(temp.repo.join(".nick/nick.conf")).unwrap(),
        NICK_CONF
    );
}

#[test]
fn a_nick_dir_that_is_a_link_in_the_state_never_takes_the_cleanup_out() {
    let (_tmp, root, state) = project();
    let outside = state.join("fora");
    for dir in git_removed_dirs() {
        fs::create_dir_all(outside.join(dir)).unwrap();
        fs::write(outside.join(dir).join("sentinela"), "intacto").unwrap();
    }
    // The state has .nick itself as a link to a dir out of the repository.
    git(&root, &["rm", "-rq", "--cached", ".nick"]);
    fs::remove_dir_all(root.join(".nick")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join(".nick")).unwrap();
    git(&root, &["add", "-f", ".nick"]);
    git(&root, &["commit", "-qm", "link"]);
    let rg = repetition_git();
    let resolved = rgit::resolve(&rg, &root, "HEAD", "").unwrap();
    let extra = rgit::Extra {
        nick_conf: NICK_CONF.into(),
        plan: Some(("NS-1".into(), b"p".to_vec())),
    };
    let temp = rgit::prepare(&rg, &state.join("tmp"), &resolved, &extra).unwrap();
    for dir in git_removed_dirs() {
        assert_eq!(
            fs::read_to_string(outside.join(dir).join("sentinela")).unwrap(),
            "intacto",
            "{dir} out of the checkout"
        );
    }
    assert!(
        !outside.join("nick.conf").exists(),
        "nothing written through the link"
    );
    let nick = fs::symlink_metadata(temp.repo.join(".nick")).unwrap();
    assert!(nick.is_dir() && !nick.file_type().is_symlink());
    assert_eq!(
        fs::read_to_string(temp.repo.join(".nick/nick.conf")).unwrap(),
        NICK_CONF
    );
}

/// The folders under `.nick/` that `git::prepare` removes, relative to `.nick/`.
fn git_removed_dirs() -> Vec<&'static str> {
    rgit::REMOVED
        .iter()
        .map(|r| r.strip_prefix(".nick/").unwrap())
        .collect()
}

// ---- F5: the run without interaction and its measurement (fake agents) ----

use nick::{
    launcher::Host,
    repetition::{self, RunResult, Runner},
};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Writes an executable by a `sh` child (never this process: a file this process holds open for
/// writing could be inherited by the fork of another test thread, and running it would fail with
/// ETXTBSY), as `jail::test_support::write_executable`.
fn write_executable(path: &Path, text: &str) {
    use std::io::Write;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

/// The fake claude of the repetition: the argv to `$FAKE_DIR/claude.argv`; by `$FAKE_WRITE`
/// (a path relative to the cwd) the output of the agent; a change in `src/main.rs`; the session
/// file of the NS-90 (one call: input 2, cache write 4, cache read 6, output 1) unless
/// `$FAKE_NO_SESSION`; the JSON of `-p` on stdout. With `$FAKE_SLEEP`, a child `sleep` (its pid
/// in `$FAKE_DIR/child.pid`) and a sleep of its own.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
printf '%s\n' "$@" > "$FAKE_DIR/claude.argv"
sid=""; prev=""
for a in "$@"; do [ "$prev" = "--session-id" ] && sid="$a"; prev="$a"; done
if [ -n "$FAKE_LOCK" ]; then : > .git/index.lock; fi
if [ -n "$FAKE_CONF_LOG" ]; then
  cat .nick/nick.conf >> "$FAKE_CONF_LOG"
  sed -i 's/^STACK_DESCRIPTION=""/STACK_DESCRIPTION="mudou no meio"/' "$FAKE_EDIT_CONF"
fi
if [ -n "$FAKE_SLEEP" ]; then sleep 300 & echo $! > "$FAKE_DIR/child.pid"; sleep 300; fi
if [ -n "$FAKE_WRITE" ]; then mkdir -p "$(dirname "$FAKE_WRITE")"; printf 'saida do agente\n' > "$FAKE_WRITE"; fi
if [ -n "$FAKE_LINK" ]; then mkdir -p "$(dirname "$FAKE_LINK")"; ln -s "$FAKE_LINK_TO" "$FAKE_LINK"; fi
if [ -n "$FAKE_FIFO" ]; then mkdir -p "$(dirname "$FAKE_FIFO")"; mkfifo "$FAKE_FIFO"; fi
printf 'mudou\n' >> src/main.rs
if [ -z "$FAKE_NO_SESSION" ]; then
  folder=$(pwd -P | sed 's/[^A-Za-z0-9]/-/g')
  mkdir -p "$CLAUDE_CONFIG_DIR/projects/$folder"
  printf '{"type":"assistant","timestamp":"2026-12-23T10:00:00.000Z","cwd":"%s","message":{"id":"m1","model":"m","usage":{"input_tokens":2,"cache_creation_input_tokens":4,"cache_read_input_tokens":6,"output_tokens":1}}}\n' "$(pwd -P)" > "$CLAUDE_CONFIG_DIR/projects/$folder/$sid.jsonl"
fi
printf '{"type":"result","subtype":"success","is_error":false,"result":"texto do PO","session_id":"%s"}\n' "$sid"
"#;

/// The fake codex: `--version`; the argv; `$FAKE_WRITE`; the rollout of the NS-90
/// (`tests/ns90.jsonl`) at `$FAKE_DIR/rollout.jsonl`; on stdout, like the `--json` of the spike
/// F0, `thread.started`, a commentary, a command and the final answer.
const FAKE_CODEX: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "codex-cli 0.179.0"; exit 0; fi
printf '%s\n' "$@" > "$FAKE_DIR/codex.argv"
if [ -n "$FAKE_WRITE" ]; then mkdir -p "$(dirname "$FAKE_WRITE")"; printf 'saida do agente\n' > "$FAKE_WRITE"; fi
cp "$FAKE_ROLLOUT" "$FAKE_DIR/rollout.jsonl"
echo '{"type":"thread.started","thread_id":"01a29dd3-0000-7000-8000-000000000001"}'
echo '{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"Vou escrever.","phase":"commentary"}}'
echo '{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"ls","aggregated_output":"x","exit_code":0,"status":"completed"}}'
echo '{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"texto do PO no codex\n","phase":"final_answer"}}'
echo '{"type":"turn.completed"}'
"#;

const THREAD: &str = "01a29dd3-0000-7000-8000-000000000001";

/// A world for the runs: a project with a case, the state dir of the nick, the folders of claude
/// and codex, and the fakes first in the PATH of the command.
struct Lab {
    reads: Vec<nick::jail::ReadLink>,
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    state: PathBuf,
    host: Host,
}

fn full_conf(jail: &str) -> String {
    let mut conf = String::new();
    for key in nick::config::NICK_KEYS {
        let value = if key.name == "JAIL_ENABLED" { jail } else { "" };
        conf.push_str(&format!("{}=\"{value}\"\n", key.name));
    }
    conf
}

impl Lab {
    fn new(jail: &str) -> Lab {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let project = root.join("projeto");
        fs::create_dir_all(&project).unwrap();
        git(&project, &["init", "-q"]);
        write(&project, "src/main.rs", "fn main() {}\n");
        nick::docs::prepare_nick_dir(&project).unwrap();
        write(&project, ".nick/nick.conf", &full_conf(jail));
        git(&project, &["add", "-A"]);
        git(&project, &["commit", "-qm", "primeiro"]);
        let fakes = root.join("fakes");
        let bwrap = root.join("bwrap");
        for dir in [
            &fakes,
            &bwrap,
            &root.join("home"),
            &root.join("claude"),
            &root.join("codex"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        std::os::unix::fs::symlink("/bin/true", bwrap.join("bwrap")).unwrap();
        write_executable(&fakes.join("claude"), FAKE_CLAUDE);
        write_executable(&fakes.join("codex"), FAKE_CODEX);
        let repo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin/tests/fixtures/bin");
        std::os::unix::fs::symlink(repo_bin.join("ai-jail"), fakes.join("ai-jail")).unwrap();
        let index =
            rusqlite::Connection::open(root.join("codex").join(nick::codex::index::INDEX_FILE))
                .unwrap();
        index
            .execute_batch("CREATE TABLE threads(id TEXT,title TEXT,rollout_path TEXT,cwd TEXT)")
            .unwrap();
        index
            .execute(
                "INSERT INTO threads VALUES (?1, 'x', ?2, '/tmp')",
                [
                    THREAD,
                    &root.join("fakes-out/rollout.jsonl").display().to_string(),
                ],
            )
            .unwrap();
        let path = format!("{}:{}:/usr/bin:/bin", fakes.display(), bwrap.display());
        let host = Host {
            jail: nick::jail::Env {
                home: Some(root.join("home").into_os_string()),
                playwright_browsers_path: None,
                tmpdir: Some(root.join("home").into_os_string()),
            },
            probe: nick::jail::Probe {
                path: Some(path.into()),
                os_release: root.join("os-release"),
            },
            claude_config_dir: Some(root.join("claude").into_os_string()),
            home: Some(root.join("home").into_os_string()),
            codex_home: Some(root.join("codex").into_os_string()),
            codex_rules_dir: Some(root.join("state/codex/rules")),
        };
        fs::create_dir_all(root.join("fakes-out")).unwrap();
        Lab {
            reads: vec![],
            project,
            state: root.join("state"),
            host,
            root,
            _tmp: tmp,
        }
    }

    /// The env of the fakes (by the PATH of the command, the same process env).
    fn fake_env(&self, write: &str) -> Vec<(String, String)> {
        vec![
            (
                "FAKE_DIR".into(),
                self.root.join("fakes-out").display().to_string(),
            ),
            ("FAKE_WRITE".into(), write.into()),
            (
                "FAKE_ROLLOUT".into(),
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/ns90.jsonl")
                    .display()
                    .to_string(),
            ),
            (
                "CLAUDE_CONFIG_DIR".into(),
                self.root.join("claude").display().to_string(),
            ),
        ]
    }

    fn case(
        &self,
        name: &str,
        files: &[(&str, &str)],
    ) -> (case::Case, Vec<nick::variants::Variant>) {
        write_case(&self.project, name, files);
        case::load(&self.project, name).unwrap()
    }

    fn case_files(&self, name: &str, files: &[(&str, &str)]) {
        write_case(&self.project, name, files);
    }

    fn out(&self, name: &str) -> PathBuf {
        self.state.join("repeticao").join(name)
    }
}

fn conf_of(kind: &str, engine: &str, jira: &str, title: &str, variants: &str) -> String {
    format!(
        "TYPE=\"{kind}\"\nENGINE=\"{engine}\"\nSTATE=\"HEAD\"\nBASE=\"\"\nJIRA_ID=\"{jira}\"\n\
         TITLE=\"{title}\"\nVARIANTS=\"{variants}\"\nREPETITIONS=\"2\"\nTIMEOUT_MINUTES=\"5\"\n"
    )
}

fn run(
    lab: &Lab,
    c: &case::Case,
    variant: Option<&nick::variants::Variant>,
    env: &[(String, String)],
    out: &Path,
    timeout: Duration,
) -> repetition::Ran {
    let g = repetition_git();
    let resolved = rgit::resolve(&g, &lab.project, &c.state, &c.base).unwrap();
    let cancel = AtomicBool::new(false);
    let runner = Runner {
        reads: &lab.reads,
        host: &lab.host,
        git: &g,
        state_dir: &lab.state,
        cancel: &cancel,
        env: env.to_vec(),
    };
    let nick_conf = nick::launcher::config_bytes(&lab.project).unwrap();
    repetition::run_once(
        &runner,
        c,
        variant,
        &resolved,
        &nick_conf,
        "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60",
        out,
        timeout,
    )
}

#[test]
fn the_block_without_questions_is_fixed() {
    assert_eq!(
        nick::prompt::NO_QUESTIONS_BLOCK,
        "## Execução sem interação (repetição controlada do nick)\n\n\
         Esta conversa roda sem operador: ninguém vai responder perguntas. Não pergunte nada. Quando o\n\
         prompt mandar perguntar, use as respostas abaixo; se faltar uma resposta, decida pelo mais\n\
         razoável, siga em frente e liste as suposições no fim da saída, numa seção \"Suposições\".\n\n\
         ### Respostas às perguntas prováveis\n\n"
    );
    assert_eq!(
        nick::prompt::without_questions("P\n\n", Some("r1\n")),
        format!("P\n\n{}r1\n", nick::prompt::NO_QUESTIONS_BLOCK)
    );
    assert_eq!(
        nick::prompt::without_questions("P", None),
        format!("P\n\n{}(nenhuma)\n", nick::prompt::NO_QUESTIONS_BLOCK)
    );
    assert_eq!(
        nick::prompt::without_questions("P", Some(" \n")),
        format!("P\n\n{}(nenhuma)\n", nick::prompt::NO_QUESTIONS_BLOCK)
    );
}

#[test]
fn a_tech_leader_run_of_claude_keeps_the_plan_the_prompt_the_diff_and_the_consumption() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "tl",
        &[
            (
                case::CONF_FILE,
                &conf_of("tech_leader", "claude", "NS-1", "Tarefa", ""),
            ),
            (case::DESCRIPTION_FILE, "Contexto da tarefa"),
            (case::ANSWERS_FILE, "Use a lib X."),
            (case::CRITERIA_FILE, "- CRITERIO-SECRETO"),
        ],
    );
    let out = lab.out("run-1");
    let before = footprint(&lab.project);
    let ran = run(
        &lab,
        &c,
        None,
        &lab.fake_env(".nick/docs/NS-1/plan.md"),
        &out,
        Duration::from_secs(60),
    );
    assert_eq!(ran.result, RunResult::Ok, "{ran:?}");
    assert_eq!(
        fs::read_to_string(out.join("saida.md")).unwrap(),
        "saida do agente\n"
    );
    let prompt = fs::read_to_string(out.join("prompt.md")).unwrap();
    assert!(prompt.contains("Contexto da tarefa"), "{prompt}");
    assert!(prompt.ends_with(&format!(
        "{}Use a lib X.\n",
        nick::prompt::NO_QUESTIONS_BLOCK
    )));
    assert!(
        !prompt.contains("CRITERIO-SECRETO"),
        "the criteria never go to the agent"
    );
    assert_eq!(
        ran.prompt_fingerprint,
        nick::repetition::prompt_fingerprint(&prompt)
    );
    let argv = fs::read_to_string(lab.root.join("fakes-out/claude.argv")).unwrap();
    assert!(argv.starts_with("-p\n--output-format\njson\n"), "{argv}");
    assert!(
        argv.contains(&prompt),
        "the prompt of prompt.md is the one sent"
    );
    let diff = fs::read_to_string(out.join("alteracoes.diff")).unwrap();
    assert!(diff.contains("+mudou"), "{diff}");
    assert!(
        fs::read_to_string(out.join("stdout.json"))
            .unwrap()
            .contains("texto do PO")
    );
    assert!(out.join("stderr.txt").is_file());
    let m = &ran.measure;
    assert_eq!(
        m.session_id.as_deref(),
        Some("0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60")
    );
    let t = m.totals.as_ref().expect("consumption read");
    assert_eq!(
        (t.input, t.cache, t.output, t.peak, t.calls, t.partial),
        (Some(6), Some(6), Some(1), Some(12), 1, false)
    );
    assert_eq!(
        fs::read_dir(lab.state.join("repeticao/tmp"))
            .unwrap()
            .count(),
        0,
        "the temporary repository is gone"
    );
    assert_eq!(
        footprint(&lab.project),
        before,
        "the real project is the same"
    );
}

#[test]
fn a_review_run_never_sees_the_defects_and_a_missing_output_fails() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "r",
        &[
            (
                case::CONF_FILE,
                &conf_of("review", "claude", "NS-1", "", ""),
            ),
            (case::CRITERIA_FILE, "- acha o prazo"),
            (case::DEFECTS_FILE, "- [x] (alta) DEFEITO-SECRETO\n"),
            (case::PLAN_FILE, "# PLANO-DO-CASO\n"),
        ],
    );
    let out = lab.out("run-2");
    let ran = run(
        &lab,
        &c,
        None,
        &lab.fake_env(".nick/docs/NS-1/review.md"),
        &out,
        Duration::from_secs(60),
    );
    assert_eq!(ran.result, RunResult::Ok, "{ran:?}");
    let prompt = fs::read_to_string(out.join("prompt.md")).unwrap();
    assert!(!prompt.contains("DEFEITO-SECRETO"));
    assert!(prompt.ends_with(&format!("{}(nenhuma)\n", nick::prompt::NO_QUESTIONS_BLOCK)));
    let out = lab.out("run-3");
    let ran = run(
        &lab,
        &c,
        None,
        &lab.fake_env(""),
        &out,
        Duration::from_secs(60),
    );
    assert_eq!(
        ran.result,
        RunResult::Failed("o agente não gravou .nick/docs/NS-1/review.md".into())
    );
    assert!(
        out.join("alteracoes.diff").is_file(),
        "the diff is kept even so"
    );
}

#[test]
fn the_output_is_read_without_following_a_link_nor_a_special_file() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "tl",
        &[
            (
                case::CONF_FILE,
                &conf_of("tech_leader", "claude", "NS-1", "Tarefa", ""),
            ),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
    // Out of the temporary repository, readable by the nick: what a link would copy.
    let outside = lab.root.join("fora");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("segredo"), "SEGREDO-DE-FORA").unwrap();
    fs::write(outside.join("plan.md"), "SEGREDO-DE-FORA").unwrap();
    let plan = ".nick/docs/NS-1/plan.md";
    let cases: [(&str, Vec<(&str, String)>); 3] = [
        (
            "a link as the plan",
            vec![
                ("FAKE_LINK", plan.to_string()),
                (
                    "FAKE_LINK_TO",
                    outside.join("segredo").display().to_string(),
                ),
            ],
        ),
        (
            "a link as the folder of the ticket",
            vec![
                ("FAKE_LINK", ".nick/docs/NS-1".to_string()),
                ("FAKE_LINK_TO", outside.display().to_string()),
            ],
        ),
        ("a fifo as the plan", vec![("FAKE_FIFO", plan.to_string())]),
    ];
    for (i, (what, more)) in cases.into_iter().enumerate() {
        let out = lab.out(&format!("run-{}", i + 1));
        let mut env = lab.fake_env("");
        env.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
        let started = std::time::Instant::now();
        let ran = run(&lab, &c, None, &env, &out, Duration::from_secs(60));
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{what}: the read does not hang"
        );
        match &ran.result {
            RunResult::Failed(reason) => {
                assert!(
                    reason.contains(plan) || reason.contains("NS-1"),
                    "{what}: {reason}"
                )
            }
            other => panic!("{what}: {other:?}"),
        }
        assert!(!out.join("saida.md").exists(), "{what}");
        for entry in fs::read_dir(&out).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let text = fs::read_to_string(&path).unwrap_or_default();
                assert!(
                    !text.contains("SEGREDO-DE-FORA"),
                    "{what}: {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn a_po_run_of_each_engine_keeps_the_text_of_the_po() {
    for engine in ["claude", "codex"] {
        let lab = Lab::new("false");
        let (c, _) = lab.case(
            "po",
            &[
                (case::CONF_FILE, &conf_of("po", engine, "", "Pedido", "")),
                (case::DESCRIPTION_FILE, "descrição"),
                (case::ANSWERS_FILE, "r"),
                (case::CRITERIA_FILE, "- c"),
            ],
        );
        let out = lab.out("run-1");
        let ran = run(
            &lab,
            &c,
            None,
            &lab.fake_env(""),
            &out,
            Duration::from_secs(60),
        );
        assert_eq!(ran.result, RunResult::Ok, "{engine}: {ran:?}");
        let text = fs::read_to_string(out.join("saida.md")).unwrap();
        if engine == "claude" {
            assert_eq!(text, "texto do PO");
        } else {
            assert_eq!(text, "texto do PO no codex\n");
            assert!(out.join("stdout.jsonl").is_file());
            assert_eq!(ran.measure.session_id.as_deref(), Some(THREAD));
            let t = ran.measure.totals.as_ref().expect("the rollout read");
            assert!(
                t.calls > 0 && t.input.is_some() && t.output.is_some(),
                "{t:?}"
            );
            assert!(
                !ran.measure.quotas.is_empty(),
                "the samples of the quota of the rollout"
            );
            let argv = fs::read_to_string(lab.root.join("fakes-out/codex.argv")).unwrap();
            assert!(argv.starts_with("exec\n--json\n"), "{argv}");
            assert!(
                !argv.contains("--output-last-message"),
                "codex writes no file out of its cwd: {argv}"
            );
        }
    }
}

#[test]
fn a_missing_session_file_is_no_data_never_zero() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "po",
        &[
            (case::CONF_FILE, &conf_of("po", "claude", "", "Pedido", "")),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
    let mut env = lab.fake_env("");
    env.push(("FAKE_NO_SESSION".into(), "1".into()));
    let ran = run(
        &lab,
        &c,
        None,
        &env,
        &lab.out("run-1"),
        Duration::from_secs(60),
    );
    assert_eq!(ran.result, RunResult::Ok);
    assert!(ran.measure.totals.is_none(), "{:?}", ran.measure.totals);
}

#[test]
fn a_failed_diff_keeps_the_result_and_the_measure_of_the_agent() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "tl",
        &[
            (
                case::CONF_FILE,
                &conf_of("tech_leader", "claude", "NS-1", "Tarefa", ""),
            ),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
    // The agent leaves the index locked (as after an interruption): `git add -N` fails.
    let mut env = lab.fake_env(".nick/docs/NS-1/plan.md");
    env.push(("FAKE_LOCK".into(), "1".into()));
    let out = lab.out("run-1");
    let ran = run(&lab, &c, None, &env, &out, Duration::from_secs(60));
    match &ran.result {
        RunResult::Failed(reason) => assert!(reason.contains("diff"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(ran.measure.totals.is_some(), "the measure is kept: {ran:?}");
    assert_eq!(
        fs::read_to_string(out.join("saida.md")).unwrap(),
        "saida do agente\n",
        "the output is kept"
    );
    // Past the time limit, the result stays a timeout; the diff failure is a warning of its own.
    env.push(("FAKE_SLEEP".into(), "1".into()));
    let out = lab.out("run-2");
    let ran = run(&lab, &c, None, &env, &out, Duration::from_secs(2));
    assert_eq!(ran.result, RunResult::Timeout, "{ran:?}");
    assert!(
        ran.warnings.iter().any(|w| w.contains("diff")),
        "{:?}",
        ran.warnings
    );
}

#[test]
fn past_the_time_limit_the_whole_group_dies_and_the_temporary_repository_goes() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "po",
        &[
            (case::CONF_FILE, &conf_of("po", "claude", "", "Pedido", "")),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
    let mut env = lab.fake_env("");
    env.push(("FAKE_SLEEP".into(), "1".into()));
    let start = std::time::Instant::now();
    let ran = run(
        &lab,
        &c,
        None,
        &env,
        &lab.out("run-1"),
        Duration::from_secs(2),
    );
    assert_eq!(ran.result, RunResult::Timeout);
    assert!(start.elapsed() < Duration::from_secs(30));
    let pid: i32 = fs::read_to_string(lab.root.join("fakes-out/child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let gone = || {
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None)
            == Err(nix::errno::Errno::ESRCH)
            || fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
    };
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !gone() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone(), "the child of the agent survived");
    assert_eq!(
        fs::read_dir(lab.state.join("repeticao/tmp"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn the_prompt_is_the_same_for_the_default_and_a_variant_without_a_template() {
    let lab = Lab::new("false");
    for (name, template) in [
        ("sem-template", None),
        ("com-template", Some("Outro template {{TITLE}}\n")),
    ] {
        let dir = lab.project.join(".nick/variants").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("variant.conf"),
            "ENGINE=\"claude\"\nSTAGES=\"po\"\nMODEL=\"m2\"\nEFFORT=\"\"\nALTERNATE=\"false\"\n",
        )
        .unwrap();
        if let Some(t) = template {
            fs::write(dir.join("po.md"), t).unwrap();
        }
    }
    let (c, variants) = lab.case(
        "po",
        &[
            (
                case::CONF_FILE,
                &conf_of("po", "claude", "", "Pedido", "sem-template,com-template"),
            ),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
    let env = lab.fake_env("");
    let default = run(
        &lab,
        &c,
        None,
        &env,
        &lab.out("run-1"),
        Duration::from_secs(60),
    );
    let plain = run(
        &lab,
        &c,
        Some(&variants[0]),
        &env,
        &lab.out("run-2"),
        Duration::from_secs(60),
    );
    let argv = fs::read_to_string(lab.root.join("fakes-out/claude.argv")).unwrap();
    assert!(argv.contains("--model\nm2\n"), "the variant runs: {argv}");
    let templated = run(
        &lab,
        &c,
        Some(&variants[1]),
        &env,
        &lab.out("run-3"),
        Duration::from_secs(60),
    );
    assert_eq!(default.prompt_fingerprint, plain.prompt_fingerprint);
    assert_eq!(
        fs::read(lab.out("run-1/prompt.md")).unwrap(),
        fs::read(lab.out("run-2/prompt.md")).unwrap(),
        "byte by byte"
    );
    assert_ne!(default.prompt_fingerprint, templated.prompt_fingerprint);
}

#[test]
fn a_run_in_the_jail_goes_through_ai_jail() {
    let mut lab = Lab::new("true");
    let db = nick::db::Db::open(&lab.root.join("links.db")).unwrap();
    let add = |name, path: &Path| {
        db.insert_project("auto_scrum", name, path.to_str().unwrap())
            .unwrap()
    };
    let origin = add("project", &lab.project);
    for other in [
        add("infra", &lab.root.join("fakes-out")),
        add("gone", &lab.root.join("gone")),
    ] {
        db.insert_project_read(origin.id, other.id).unwrap();
    }
    lab.reads = nick::projects::reads_for_path(&db, &lab.project).unwrap();
    let (c, _) = lab.case(
        "po",
        &[
            (case::CONF_FILE, &conf_of("po", "codex", "", "Pedido", "")),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
    let mut env = lab.fake_env("");
    let log = lab.root.join("fakes-out/jail.argv");
    env.push(("FAKE_JAIL_LOG".into(), log.display().to_string()));
    let ran = run(
        &lab,
        &c,
        None,
        &env,
        &lab.out("run-1"),
        Duration::from_secs(60),
    );
    assert_eq!(ran.result, RunResult::Ok, "{ran:?}");
    let jail = fs::read_to_string(&log).unwrap();
    assert!(jail.contains(&format!(
        "--map\n{}\n",
        lab.root.join("fakes-out").display()
    )));
    assert!(ran.warnings.iter().any(|s| s.contains("gone")));
    assert!(
        jail.contains("--\ncodex\nexec\n--json\n--sandbox\ndanger-full-access\n"),
        "{jail}"
    );
}

#[test]
fn the_collection_of_the_tui_imports_no_session_of_the_temporary_dir() {
    let lab = Lab::new("false");
    let db = nick::db::Db::open(&lab.root.join("nick.db")).unwrap();
    db.insert_project("auto_scrum", "projeto", &lab.project.display().to_string())
        .unwrap();
    let tmp = lab.state.join("repeticao/tmp/run-x/repo");
    fs::create_dir_all(&tmp).unwrap();
    let root = lab.root.join("claude");
    let file = nick::claude::conversation_file(root.as_os_str(), tmp.as_os_str(), "s1".as_ref());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        &file,
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{}\",\"timestamp\":\"2026-12-23T10:00:00.000Z\",\"message\":{{\"id\":\"m\",\"usage\":{{\"input_tokens\":1,\"cache_creation_input_tokens\":1,\"cache_read_input_tokens\":1,\"output_tokens\":1}}}}}}\n",
            tmp.display()
        ),
    )
    .unwrap();
    let index =
        rusqlite::Connection::open(lab.root.join("codex").join(nick::codex::index::INDEX_FILE))
            .unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ns90.jsonl"),
        lab.root.join("r.jsonl"),
    )
    .unwrap();
    index
        .execute(
            "INSERT INTO threads VALUES ('t2', 'x', ?1, ?2)",
            [
                lab.root.join("r.jsonl").display().to_string(),
                tmp.display().to_string(),
            ],
        )
        .unwrap();
    let mut imports = 0;
    let ok = db.collection().unwrap().run(&lab.host, |_| imports += 1);
    assert!(ok);
    assert_eq!(imports, 0);
    // Control: the same sessions import once the folder is of a project.
    db.insert_project("auto_scrum", "repo", &tmp.display().to_string())
        .unwrap();
    let mut imports = 0;
    assert!(db.collection().unwrap().run(&lab.host, |_| imports += 1));
    assert_eq!(imports, 2, "the control sees both sessions");
}

// ---- F7: the round and the list (terminal and clock injected) ----

use nick::db::Db;
use nick::db::repetition::{Finished, NewRound, NewRun};
use nick::repetition::round::{self, Clock, Session, Terminal};
use std::collections::VecDeque;

/// 2026-12-23T12:00:00Z.
const NOW: i64 = 1_798_027_200;
/// The weekly window of the rollout of `tests/ns90.jsonl` (8,0% at 2026-12-21T14:55:18Z).
const WINDOW: i64 = 1_798_463_094;

/// What a `Script` runs at each question.
type Hook<'a> = Box<dyn FnMut(&str) + 'a>;

/// A terminal with the answers given in order; `None` after them (the end of stdin).
#[derive(Default)]
struct Script<'a> {
    answers: VecDeque<&'static str>,
    out: String,
    /// Run when a question is asked, before its answer (the world changing while the terminal
    /// waits).
    hook: Option<Hook<'a>>,
}

impl Terminal for Script<'_> {
    fn print(&mut self, text: &str) {
        self.out.push_str(text);
    }
    fn fail(&mut self, text: &str) {
        self.out.push_str("ERRO: ");
        self.out.push_str(text);
    }
    fn ask(&mut self, question: &str) -> Option<String> {
        self.out.push_str(question);
        if let Some(hook) = self.hook.as_mut() {
            hook(question);
        }
        let answer = self.answers.pop_front()?;
        self.out.push_str(answer);
        self.out.push('\n');
        Some(answer.to_string())
    }
}

/// The clock of the tests: `NOW`, and the local time in UTC.
struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> i64 {
        NOW
    }
    fn stamp(&self, secs: i64) -> String {
        let iso = round::iso_utc(secs);
        format!(
            "{}{}{}_{}{}{}",
            &iso[0..4],
            &iso[5..7],
            &iso[8..10],
            &iso[11..13],
            &iso[14..16],
            &iso[17..19]
        )
    }
}

fn po_case(lab: &Lab, engine: &str) {
    lab.case(
        "po",
        &[
            (case::CONF_FILE, &conf_of("po", engine, "", "Pedido", "")),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "- c"),
        ],
    );
}

/// A round of `case` with `answers`, its exit code and what the terminal showed.
fn round_of(
    lab: &Lab,
    db: &Db,
    answers: &[&'static str],
    env: Vec<(String, String)>,
    cancel: &AtomicBool,
) -> (i32, String) {
    round_with(lab, db, answers, env, cancel, None)
}

/// `round_of` with a `hook` run at each question.
fn round_with<'a>(
    lab: &Lab,
    db: &'a Db,
    answers: &[&'static str],
    env: Vec<(String, String)>,
    cancel: &AtomicBool,
    hook: Option<Hook<'a>>,
) -> (i32, String) {
    let g = repetition_git();
    let mut terminal = Script {
        answers: answers.iter().copied().collect(),
        out: String::new(),
        hook,
    };
    let mut session = Session {
        db,
        runner: Runner {
            reads: &[],
            host: &lab.host,
            git: &g,
            state_dir: &lab.state,
            cancel,
            env,
        },
        terminal: &mut terminal,
        clock: &Fixed,
        interactive: true,
    };
    let code = round::run_round(&mut session, &lab.project, "po");
    (code, terminal.out)
}

/// A past run of codex of another project: `used` pp of the window `WINDOW`.
fn past_run(db: &Db, result: &str, used: f64) {
    past_run_at(db, result, used, "2026-12-01T10:05:00Z");
}

/// `past_run` finished at `at`.
fn past_run_at(db: &Db, result: &str, used: f64, at: &str) {
    let round = db
        .repetition_start_round(&NewRound {
            project_path: "/outro",
            case_name: "x",
            case_fingerprint: "f",
            kind: "po",
            engine: "codex",
            state_sha: "a",
            base_sha: "a",
            estimate_pp: None,
            run_limit: None,
            started_at: "2026-12-01T10:00:00Z",
        })
        .unwrap();
    let (run, _) = db
        .repetition_start_run(&NewRun {
            round_id: round,
            variant_id: None,
            repetition: 1,
            output_root: "/x",
            started_at: "2026-12-01T10:00:00Z",
        })
        .unwrap();
    db.repetition_finish_run(
        run,
        &Finished {
            finished_at: at.into(),
            result: result.into(),
            quota_used: Some(used),
            quota_resets_at: Some(WINDOW),
            ..Finished::default()
        },
    )
    .unwrap();
    db.repetition_finish_round(round, "done", "2026-12-01T10:05:00Z")
        .unwrap();
}

/// The weekly sample of `usage_quotas` before the round: `used` % of `WINDOW`, before the one of
/// the rollout.
fn sample_before(db: &Db, used: f64) {
    db.save_quota_samples(
        "codex",
        &[nick::usage::QuotaSample {
            window_minutes: 10080,
            used_percent: used,
            resets_at: WINDOW,
            sampled_at: "2026-12-21T10:00:00Z".into(),
        }],
    )
    .unwrap();
}

fn rows(db: &Db, sql: &str) -> Vec<String> {
    let mut stmt = db.connection().prepare(sql).unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_round_in_the_jail_shows_the_jail_line_without_the_warning() {
    let lab = Lab::new("true");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &["1", "s"], lab.fake_env(""), &cancel);
    assert_eq!(code, 0, "{out}");
    let line = out
        .lines()
        .find(|line| line.contains("Jail (ai-jail): ativa"))
        .unwrap_or_else(|| panic!("no jail line: {out}"));
    assert!(line.starts_with("⚠️ Jail (ai-jail): ativa | "), "{out}");
    assert!(!out.contains("A jail está desligada"), "{out}");
    assert!(out.contains("[1/1] padrão #1 … ok"), "{out}");
}

#[test]
fn a_claude_round_asks_the_most_runs_and_records_the_limit() {
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &["9", "1", "s"], lab.fake_env(""), &cancel);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("Caso: po (po · Claude) · estado "), "{out}");
    assert!(
        out.contains("Participam: padrão · 2 repetições cada · 2 execuções\n"),
        "{out}"
    );
    assert!(out.contains(
        "A cota do Claude não pode ser lida numa execução sem interação (não há status line).\n"
    ));
    let jail_off = "Participam: padrão · 2 repetições cada · 2 execuções\n\
                    Jail (ai-jail): desligada — o agente roda direto no seu shell.\n\
                    A jail está desligada: o agente roda sem operador e sem sandbox do nick.\n";
    assert!(out.contains(jail_off), "{out}");
    assert!(
        out.find(jail_off).unwrap() < out.find("Confirmar a rodada?").unwrap(),
        "{out}"
    );
    assert_eq!(
        out.matches("Quantas execuções, no máximo, nesta rodada? (0 cancela) [2] ")
            .count(),
        2,
        "9 is asked again: {out}"
    );
    assert!(out.contains("Confirmar a rodada? [s/N] s\n"), "{out}");
    assert!(out.contains("[1/1] padrão #1 … ok · 13 tokens\n"), "{out}");
    assert!(!out.contains("[2/"), "the limit of the operator: {out}");
    assert!(
        out.contains(&format!(
            "Rodada concluída: 1 de 1 execuções ok. Saída: {}/run-1.\n",
            lab.state.join("repeticao").display()
        )),
        "{out}"
    );
    assert_eq!(
        rows(
            &db,
            "SELECT status || ' ' || run_limit FROM repetition_rounds"
        ),
        ["done 1"]
    );
    assert_eq!(
        rows(
            &db,
            "SELECT result || ' ' || input || ' ' || tokens || ' ' || output_dir FROM repetition_runs"
        ),
        [format!(
            "ok 6 13 {}/run-1",
            lab.state.join("repeticao").display()
        )]
    );
    assert!(lab.out("run-1").join("saida.md").is_file());
    assert_eq!(
        rows(&db, "SELECT session_id FROM usage_sessions"),
        Vec::<String>::new()
    );
}

#[test]
fn no_empty_or_zero_cancels_without_writing() {
    for answers in [&["", "n"][..], &["", ""], &["0"], &[]] {
        let lab = Lab::new("false");
        po_case(&lab, "claude");
        let db = Db::open(&lab.root.join("nick.db")).unwrap();
        let cancel = AtomicBool::new(false);
        let (code, out) = round_of(&lab, &db, answers, lab.fake_env(""), &cancel);
        assert_eq!(code, 0, "{answers:?}: {out}");
        assert!(out.ends_with("Rodada cancelada.\n"), "{answers:?}: {out}");
        assert_eq!(
            rows(&db, "SELECT status FROM repetition_rounds"),
            Vec::<String>::new()
        );
        assert!(
            !lab.root.join("fakes-out/claude.argv").exists(),
            "no agent ran"
        );
    }
}

#[test]
fn a_codex_round_past_the_weekly_limit_is_refused_without_asking() {
    let lab = Lab::new("false");
    po_case(&lab, "codex");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    past_run(&db, "failed", 16.0);
    past_run(&db, "ok", 3.3);
    sample_before(&db, 7.0);
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &["s"], lab.fake_env(""), &cancel);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "Cota semanal do Codex: repetição já usou 19,3 pp nesta janela (limite 20 pp)\n\
         Cota de hoje: repetição já usou 0,0 pp (limite 10 pp)\n\
         Estimativa desta rodada: 6,6 pp (3,3 pp por execução, mediana de 1 execução anterior)\n"
        ),
        "{out}"
    );
    assert!(out.ends_with(
        "ERRO: Esta rodada passaria do limite semanal do Codex (20 pp): já usados 19,3 pp, estimativa \
         6,6 pp. Não cabe nenhuma execução.\n"
    ), "{out}");
    assert!(!out.contains("Confirmar"), "{out}");
    assert_eq!(
        rows(&db, "SELECT case_name FROM repetition_rounds"),
        ["x", "x"]
    );
}

#[test]
fn a_codex_round_measures_the_quota_and_stops_before_the_limit() {
    let lab = Lab::new("false");
    po_case(&lab, "codex");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    past_run(&db, "failed", 17.5);
    past_run(&db, "ok", 0.5);
    sample_before(&db, 5.0);
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &["s"], lab.fake_env(""), &cancel);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("[1/2] padrão #1 … ok · "), "{out}");
    assert!(out.contains(" · 3,0 pp\n"), "8,0 less 5,0: {out}");
    // The estimate of run 2 is the median of now: the 3,0 pp of run 1 of this case (item 5 of
    // the review), no longer the 0,5 pp of another case.
    assert!(
        out.contains(
            "A rodada parou antes da execução 2: ela passaria do limite semanal do Codex (20 pp): \
         já usados 21,0 pp, estimativa 3,0 pp.\n"
        ),
        "{out}"
    );
    assert!(!out.contains("[2/2]"), "{out}");
    let round = "SELECT status FROM repetition_rounds WHERE case_name = 'po'";
    assert_eq!(rows(&db, round), ["stopped"]);
    assert_eq!(
        rows(
            &db,
            "SELECT quota_before || ' ' || quota_after || ' ' || quota_used || ' ' || quota_resets_at \
                   FROM repetition_runs WHERE output_dir LIKE '%run-%' AND quota_before IS NOT NULL"
        ),
        [format!("5.0 8.0 3.0 {WINDOW}")]
    );
    let (last, _) = db.last_quota("codex", 10080).unwrap().unwrap();
    assert_eq!(
        last.used_percent, 8.0,
        "the samples of the rollout are saved"
    );
}

#[test]
fn the_next_run_is_held_by_the_estimate_of_now() {
    let lab = Lab::new("false");
    po_case(&lab, "codex");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    past_run_at(&db, "failed", 6.0, "2026-12-23T08:00:00Z");
    past_run(&db, "ok", 1.0);
    sample_before(&db, 5.0);
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &["s"], lab.fake_env(""), &cancel);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("[1/2] padrão #1 … ok · "), "{out}");
    // The first run spent 3,0 pp: the estimate is now its median, not the 1,0 pp of before.
    assert!(
        out.contains(
            "A rodada parou antes da execução 2: ela passaria do limite diário do Codex (10 pp): \
             já usados 9,0 pp, estimativa 3,0 pp.\n"
        ),
        "{out}"
    );
    assert!(!out.contains("[2/2]"), "{out}");
}

#[test]
fn what_is_spent_while_the_terminal_waits_is_checked_before_the_first_run() {
    let lab = Lab::new("false");
    po_case(&lab, "codex");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    past_run_at(&db, "failed", 6.0, "2026-12-23T08:00:00Z");
    past_run(&db, "ok", 1.0);
    sample_before(&db, 5.0);
    let cancel = AtomicBool::new(false);
    let hook = |question: &str| {
        if question.starts_with("Confirmar") {
            // Another round spends while this one waits for the operator.
            past_run_at(&db, "failed", 4.0, "2026-12-23T11:00:00Z");
        }
    };
    let (code, out) = round_with(
        &lab,
        &db,
        &["s"],
        lab.fake_env(""),
        &cancel,
        Some(Box::new(hook)),
    );
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(
            "A rodada parou antes da execução 1: ela passaria do limite diário do Codex (10 pp): \
             já usados 10,0 pp, estimativa 1,0 pp.\n"
        ),
        "{out}"
    );
    assert!(!out.contains("[1/2]"), "{out}");
}

#[test]
fn the_config_confirmed_is_the_one_of_every_run() {
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let conf = lab.project.join(".nick/nick.conf");
    let before = fs::read_to_string(&conf).unwrap();
    let log = lab.root.join("fakes-out/confs");
    let mut env = lab.fake_env("");
    env.push(("FAKE_CONF_LOG".into(), log.display().to_string()));
    env.push(("FAKE_EDIT_CONF".into(), conf.display().to_string()));
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &["2", "s"], env, &cancel);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("[2/2] padrão #2 … ok"), "{out}");
    assert!(
        fs::read_to_string(&conf).unwrap().contains("mudou no meio"),
        "the project changed during the round"
    );
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        format!("{before}{before}"),
        "both runs got the config of the confirmation"
    );
    let prompts = rows(&db, "SELECT prompt_fingerprint FROM repetition_runs");
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0], prompts[1], "the same prompt");
}

#[test]
fn a_database_that_refuses_a_write_stops_the_round_with_1() {
    for (engine, trigger, answers) in [
        (
            "claude",
            "CREATE TRIGGER no BEFORE UPDATE ON repetition_runs \
             BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
            &["2", "s"][..],
        ),
        (
            "codex",
            "CREATE TRIGGER no BEFORE INSERT ON usage_quotas \
             BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
            &["2", "s"][..],
        ),
    ] {
        let lab = Lab::new("false");
        po_case(&lab, engine);
        let db = Db::open(&lab.root.join("nick.db")).unwrap();
        db.connection().execute_batch(trigger).unwrap();
        let cancel = AtomicBool::new(false);
        let (code, out) = round_of(&lab, &db, answers, lab.fake_env(""), &cancel);
        assert_eq!(code, 1, "{engine}: {out}");
        assert!(out.contains("disco cheio"), "{engine}: {out}");
        assert!(
            !out.contains("[2/2]"),
            "{engine}: no agent after the failure: {out}"
        );
        assert!(!out.contains("Rodada concluída"), "{engine}: {out}");
        assert_eq!(
            rows(&db, "SELECT status FROM repetition_rounds"),
            ["failed"],
            "{engine}"
        );
    }
}

#[test]
fn a_codex_round_without_an_estimate_asks_the_operator() {
    for spent in [0., 16., 21.] {
        let lab = Lab::new("false");
        po_case(&lab, "codex");
        let db = Db::open(&lab.root.join("nick.db")).unwrap();
        past_run(&db, "failed", spent);
        sample_before(&db, 5.0);
        let cancel = AtomicBool::new(false);
        let (code, out) = round_of(&lab, &db, &["2", "s"], lab.fake_env(""), &cancel);
        assert_eq!(code, 0, "{out}");
        assert!(
            out.contains(
                "Não há estimativa de consumo deste caso (é a primeira rodada do tipo).\n"
            ),
            "{out}"
        );
        assert!(out.contains("[2/2] padrão #2 … ok"), "{out}");
    }
}

#[test]
fn ctrl_c_kills_the_run_marks_it_stopped_and_exits_with_130() {
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let cancel = AtomicBool::new(false);
    let mut env = lab.fake_env("");
    env.push(("FAKE_SLEEP".into(), "1".into()));
    let (code, out) = std::thread::scope(|s| {
        s.spawn(|| {
            let pid = lab.root.join("fakes-out/child.pid");
            let until = std::time::Instant::now() + Duration::from_secs(20);
            while !pid.exists() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        round_of(&lab, &db, &["", "s"], env, &cancel)
    });
    assert_eq!(code, 130, "{out}");
    assert!(out.contains("[1/2] padrão #1 … interrompida"), "{out}");
    assert!(
        out.contains("Rodada interrompida pelo operador (Ctrl+C)."),
        "{out}"
    );
    assert_eq!(
        rows(&db, "SELECT status FROM repetition_rounds"),
        ["stopped"]
    );
    assert_eq!(rows(&db, "SELECT result FROM repetition_runs"), ["stopped"]);
    assert_eq!(
        fs::read_dir(lab.state.join("repeticao/tmp"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn without_a_terminal_the_round_is_refused() {
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let g = repetition_git();
    let cancel = AtomicBool::new(false);
    let mut terminal = Script::default();
    let mut session = Session {
        db: &db,
        runner: Runner {
            reads: &[],
            host: &lab.host,
            git: &g,
            state_dir: &lab.state,
            cancel: &cancel,
            env: Vec::new(),
        },
        terminal: &mut terminal,
        clock: &Fixed,
        interactive: false,
    };
    assert_eq!(round::run_round(&mut session, &lab.project, "po"), 1);
    assert_eq!(
        terminal.out,
        "ERRO: A repetição pede confirmação: rode num terminal.\n"
    );
}

#[test]
fn an_invalid_case_lists_its_problems_and_exits_with_1() {
    let lab = Lab::new("false");
    lab.case_files(
        "po",
        &[(
            case::CONF_FILE,
            &conf_of("po", "claude", "", "", "").replace("\"2\"", "\"1\""),
        )],
    );
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let cancel = AtomicBool::new(false);
    let (code, out) = round_of(&lab, &db, &[], lab.fake_env(""), &cancel);
    assert_eq!(code, 1);
    assert!(
        out.starts_with("ERRO: O caso po tem problemas:\n- "),
        "{out}"
    );
    assert!(
        out.contains("- caso.conf: REPETITIONS precisa ser de 2 a 10.\n"),
        "{out}"
    );
}

#[test]
fn the_list_shows_each_case_and_its_last_round() {
    let lab = Lab::new("false");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let list = |db: &Db| {
        let mut terminal = Script::default();
        let code = round::list(db, &lab.project, &mut terminal, &Fixed);
        (code, terminal.out)
    };
    let (code, out) = list(&db);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        format!(
            "Nenhum caso em {}/.nick/repeticao/.\nComo criar um caso: docs/repeticao.md, no repositório do nick.\n",
            lab.project.display()
        )
    );
    po_case(&lab, "claude");
    lab.case_files("ruim", &[(case::CONF_FILE, "TYPE=\"x\"\n")]);
    let (_, out) = list(&db);
    assert!(out.starts_with("po  po · Claude · 1 participante × 2 · nenhuma rodada\nruim  inválido: caso.conf: falta a chave"), "{out}");
    let cancel = AtomicBool::new(false);
    round_of(&lab, &db, &["", "s"], lab.fake_env(""), &cancel);
    let (_, out) = list(&db);
    assert!(out.starts_with("po  po · Claude · 1 participante × 2 · última rodada 2026-12-23 12:00 (concluída, 2/2)\n"), "{out}");
    let summary = round_of(&lab, &db, &["", "s"], lab.fake_env(""), &cancel).1;
    assert!(
        summary.contains(&format!(
            "Saídas: {0}/run-3 a {0}/run-4.\n",
            lab.state.join("repeticao").display()
        )),
        "{summary}"
    );
    // A round left running (its process died) is shown as interrupted.
    let project = lab.project.display().to_string();
    db.repetition_start_round(&NewRound {
        project_path: &project,
        case_name: "po",
        case_fingerprint: "f",
        kind: "po",
        engine: "claude",
        state_sha: "a",
        base_sha: "a",
        estimate_pp: None,
        run_limit: None,
        started_at: "2026-12-23T13:00:00Z",
    })
    .unwrap();
    let (_, out) = list(&db);
    assert!(out.starts_with("po  po · Claude · 1 participante × 2 · última rodada 2026-12-23 13:00 (interrompida, 0/0) · o caso mudou depois\n"), "{out}");
}

#[test]
fn judge_sees_one_output_and_tools_invalidate_only_the_judgment() {
    for tools in [false, true] {
        let lab = Lab::new("false");
        po_case(&lab, "claude");
        write(
            &lab.project,
            ".nick/repeticao/juiz.conf",
            "ENGINE=\"codex\"\nMODEL=\"judge\"\nEFFORT=\"medium\"\n",
        );
        let fake = r#"#!/bin/sh
[ "$1" = "--version" ] && { echo "codex-cli 0.179.0"; exit; }
printf '%s\n' "$@" > "$FAKE_DIR/judge.argv"
[ ! -e .nick/nick.conf ] && [ ! -e .git ] && [ -e schema.json ] || exit 5
echo '{"criterios":[{"n":1,"atende":true,"motivo":"privado"}],"achados":[]}' > resposta.json
echo '{"type":"thread.started","thread_id":"01a29dd3-0000-7000-8000-000000000001"}'
if [ -n "$TOOL" ]; then echo '{"type":"item.started","item":{"type":"command_execution"}}'; fi
echo '{"type":"turn.completed"}'
"#;
        write_executable(&lab.root.join("fakes/codex"), fake);
        let db = Db::open(&lab.root.join("nick.db")).unwrap();
        let mut env = lab.fake_env("");
        if tools {
            env.push(("TOOL".into(), "yes".into()));
        }
        let (code, out) = round_of(&lab, &db, &["2", "s"], env, &AtomicBool::new(false));
        assert_eq!(code, 0, "{out}");
        assert_eq!(
            rows(&db, "SELECT result FROM repetition_runs"),
            ["ok", "ok"]
        );
        assert_eq!(
            rows(&db, "SELECT result FROM repetition_judgments"),
            [if tools { "failed" } else { "ok" }; 2],
            "{out}"
        );
        assert!(!out.contains("privado"));
        assert_eq!(out.contains("juiz ok"), !tools);
        let argv = fs::read_to_string(lab.root.join("fakes-out/judge.argv")).unwrap();
        for flag in [
            "read-only",
            "--disable\nshell_tool",
            "--disable\nunified_exec",
            "--ignore-user-config",
            "--output-schema",
            "texto do PO",
        ] {
            assert!(argv.contains(flag), "{argv}");
        }
        assert!(
            lab.state
                .join("repeticao/run-1/juiz/resposta.json")
                .exists()
        );
        assert_eq!(
            fs::read_dir(repetition::tmp_root(&lab.state))
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn claude_judges_only_successes_and_respects_interrupts() {
    for mode in ["invalid-conf", "ok", "bad", "failed", "interrupt"] {
        let lab = Lab::new("false");
        po_case(&lab, "claude");
        let conf = "ENGINE=\"claude\"\nMODEL=\"judge\"\nEFFORT=\"medium\"\n";
        write(
            &lab.project,
            ".nick/repeticao/juiz.conf",
            if mode == "invalid-conf" { "" } else { conf },
        );
        let db = Db::open(&lab.root.join("nick.db")).unwrap();
        let fake = r#"#!/bin/sh
case "$*" in
 *--json-schema*)
    if [ "$MODE" = interrupt ]; then touch "$FAKE_DIR/started"; sleep 30; fi
    if [ "$MODE" = bad ]; then echo '{}'; exit; fi
    echo '{"structured_output":{"criterios":[{"n":1,"atende":true,"motivo":"privado"}],"achados":[]}}'
    exit;;
esac
[ "$MODE" = failed ] && exit 1
echo '{"result":"texto do PO"}'
"#;
        write_executable(&lab.root.join("fakes/claude"), fake);
        let cancel = AtomicBool::new(false);
        let mut env = lab.fake_env("");
        env.push(("MODE".into(), mode.into()));
        let (code, out) = std::thread::scope(|scope| {
            if mode == "interrupt" {
                scope.spawn(|| {
                    for _ in 0..500 {
                        if lab.root.join("fakes-out/started").exists() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                });
            }
            round_of(&lab, &db, &["2", "s"], env, &cancel)
        });
        assert_eq!(
            code,
            match mode {
                "interrupt" => 130,
                "invalid-conf" => 1,
                _ => 0,
            },
            "{mode} {out}"
        );
        let expected = match mode {
            "ok" => vec!["ok"; 2],
            "interrupt" => vec!["stopped"],
            "bad" => vec!["failed"; 2],
            _ => vec![],
        };
        assert_eq!(
            rows(&db, "SELECT result FROM repetition_judgments"),
            expected,
            "{mode} {out}"
        );
        assert!(!out.contains("privado"));
    }
}
#[test]
fn codex_guard_counts_judgments_before_confirmation() {
    for engine in ["codex", "claude"] {
        let lab = Lab::new("false");
        po_case(&lab, engine);
        write(
            &lab.project,
            ".nick/repeticao/juiz.conf",
            "ENGINE=\"codex\"\nMODEL=\"judge\"\nEFFORT=\"medium\"\n",
        );
        let db = Db::open(&lab.root.join("nick.db")).unwrap();
        let judge = repetition::judge::load(&lab.project).unwrap().unwrap();
        let id = db.repetition_judge("/outro", &judge).unwrap();
        past_run(&db, "ok", 1.);
        sample_before(&db, 7.);
        db.repetition_start_judgment(1, id, "dir", "t").unwrap();
        db.repetition_finish_judgment(
            1,
            &Finished {
                finished_at: "2026-12-01T10:05:00Z".into(),
                result: "ok".into(),
                quota_used: Some(7.),
                quota_resets_at: Some(WINDOW),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        let (code, out) = round_of(&lab, &db, &[], lab.fake_env(""), &AtomicBool::new(false));
        assert_eq!(code, 1, "{out}");
        assert!(
            out.contains("Cabe 1 execução.") && !out.contains("Confirmar"),
            "{out}"
        );
    }
}

#[test]
fn blind_editor_pauses_and_resumes_without_disclosing_runs() {
    use nick::editor::{EditorOutcome, EditorRunner};
    #[derive(Default)]
    struct Editor {
        forms: Vec<String>,
    }
    impl EditorRunner for Editor {
        fn edit(&mut self, label: &str, text: &str) -> EditorOutcome {
            self.forms.push(format!("{label}\n{text}"));
            match self.forms.len() {
                1 => EditorOutcome::Text(text.replace("[ ]", "[?]")),
                3 => EditorOutcome::Empty,
                _ => EditorOutcome::Text(text.replace("[?]", "[x]").replace("[ ]", "[x]")),
            }
        }
    }
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(
        round_of(&lab, &db, &["2", "s"], lab.fake_env(""), &cancel).0,
        0
    );
    let mut editor = Editor::default();
    let mut term = Script::default();
    for expected in [1, 2] {
        assert_eq!(
            repetition::evaluate::evaluate(
                &db,
                &lab.project,
                "po",
                &mut term,
                &Fixed,
                true,
                &mut editor
            ),
            0
        );
        assert_eq!(
            rows(
                &db,
                "SELECT CAST(count(*) AS TEXT) FROM repetition_evaluations"
            ),
            [expected.to_string()]
        );
    }
    assert_eq!(editor.forms.len(), 4);
    assert!(term.out.contains("Avaliação pausada: 1 de 2"));
    assert!(editor.forms[1].contains("critério 1"));
    assert!(editor.forms[3].contains("Saída B"));
    let full = format!("{}{}", term.out, editor.forms.join(""));
    for forbidden in [
        "run-",
        "padrão",
        "13 tokens",
        "juiz",
        "claude",
        lab.state.to_str().unwrap(),
    ] {
        assert!(!full.contains(forbidden), "{full}");
    }
}

#[test]
fn results_prefer_complete_human_rounds_and_keep_judges_separate() {
    use repetition::judge::{Mark, parse};
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let key = lab.project.to_str().unwrap();
    let case = case::load(&lab.project, "po").unwrap().0;
    let variant=nick::variants::parse("trial",b"ENGINE=\"claude\"\nMODEL=\"abc\"\nEFFORT=\"medium\"\nSTAGES=\"po\"\nALTERNATE=\"false\"\n",Default::default()).unwrap();
    let v = db.repetition_variant(key, &variant).unwrap();
    let mark = Mark {
        item: "criterion",
        number: 1,
        value: "met",
        reason: None,
        defect: None,
    };
    for template in ["a", "b", "c"] {
        let j = parse(
            b"ENGINE=\"claude\"\nMODEL=\"judge\"\nEFFORT=\"high\"\n",
            template,
        )
        .unwrap();
        let id = db.repetition_judge(key, &j).unwrap();
        let r = db
            .repetition_start_snapshot(
                &NewRound {
                    project_path: key,
                    case_name: "po",
                    case_fingerprint: &case.fingerprint,
                    kind: "po",
                    engine: "claude",
                    state_sha: "a",
                    base_sha: "a",
                    estimate_pp: None,
                    run_limit: None,
                    started_at: "now",
                },
                Some(id),
                &["c".into()],
                &[],
            )
            .unwrap();
        for variant_id in [None, Some(v)] {
            let (x, _) = db
                .repetition_start_run(&NewRun {
                    round_id: r,
                    variant_id,
                    repetition: 1,
                    output_root: "/s",
                    started_at: "now",
                })
                .unwrap();
            let f = Finished {
                finished_at: "now".into(),
                result: "ok".into(),
                ..Default::default()
            };
            db.repetition_finish_run(x, &f).unwrap();
            db.repetition_start_judgment(x, id, "dir", "now").unwrap();
            db.repetition_finish_judgment(
                x,
                &f,
                &[Mark {
                    value: "unmet",
                    ..mark.clone()
                }],
            )
            .unwrap();
            if template != "c" || variant_id.is_none() {
                db.repetition_save_evaluation(x, std::slice::from_ref(&mark), "now", "")
                    .unwrap();
            }
        }
        db.repetition_finish_round(r, "done", "now").unwrap();
        db.repetition_assign_labels(r, |_| 0).unwrap();
    }
    let mut term = Script {
        answers: ["a", "nota", ""].into(),
        ..Default::default()
    };
    assert_eq!(
        repetition::result::show(&db, &lab.project, "po", &mut term, &Fixed, true),
        0
    );
    let out = term.out;
    assert_eq!(out.matches("Resultado ·").count(), 3, "{out}");
    assert_eq!(
        out.matches("Avaliação exclusivamente automática").count(),
        1,
        "{out}"
    );
    assert_eq!(out.matches("juiz pouco calibrado").count(), 2, "{out}");
    for expected in [
        "Amostra pequena",
        "sem dados",
        "juiz pouco calibrado",
        "critério 1",
        "Concordância juiz × analista: indisponível",
        "trial",
        "testar mais",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    assert_eq!(
        rows(&db, "SELECT decision||' '||note FROM repetition_decisions"),
        ["adopt nota"]
    );
}

#[test]
fn automatic_results_require_complete_judgments_and_preserve_blind_evaluation() {
    let lab = Lab::new("false");
    po_case(&lab, "claude");
    let key = lab.project.to_str().unwrap();
    let db = Db::open(&lab.root.join("nick.db")).unwrap();
    let judge = repetition::judge::parse(
        b"ENGINE=\"claude\"\nMODEL=\"judge\"\nEFFORT=\"medium\"\n",
        "fixed",
    )
    .unwrap();
    let id = db.repetition_judge(key, &judge).unwrap();
    let v=nick::variants::parse("trial",b"ENGINE=\"claude\"\nMODEL=\"abc\"\nEFFORT=\"medium\"\nSTAGES=\"po\"\nALTERNATE=\"false\"\n",Default::default()).unwrap();
    let variant = db.repetition_variant(key, &v).unwrap();
    let show = || {
        let mut term = Script::default();
        assert_eq!(
            repetition::result::show(&db, &lab.project, "po", &mut term, &Fixed, false),
            0
        );
        term.out
    };
    for n in 0..7 {
        let r = db
            .repetition_start_snapshot(
                &NewRound {
                    project_path: key,
                    case_name: "po",
                    case_fingerprint: "same",
                    kind: "po",
                    engine: "claude",
                    state_sha: "a",
                    base_sha: "a",
                    estimate_pp: None,
                    run_limit: None,
                    started_at: "now",
                },
                Some(id),
                &["c".into()],
                &[],
            )
            .unwrap();
        for variant_id in [None, Some(variant)] {
            let (x, _) = db
                .repetition_start_run(&NewRun {
                    round_id: r,
                    variant_id,
                    repetition: 1,
                    output_root: "/s",
                    started_at: "now",
                })
                .unwrap();
            let mut f = Finished {
                finished_at: "now".into(),
                result: "ok".into(),
                tokens: Some(if variant_id.is_some() {
                    50_000
                } else {
                    100_000
                }),
                ..Default::default()
            };
            db.repetition_finish_run(x, &f).unwrap();
            db.repetition_start_judgment(x, id, "dir", "now").unwrap();
            if n == 0 && variant_id.is_some() {
                f.result = "failed".into();
            }
            let m = repetition::judge::Mark {
                item: "criterion",
                number: 1,
                value: if variant_id.is_some() { "unmet" } else { "met" },
                reason: None,
                defect: None,
            };
            db.repetition_finish_judgment(x, &f, &[m]).unwrap();
        }
        if n == 1 {
            assert!(!show().contains("trial"));
        }
        db.repetition_finish_round(r, "done", "now").unwrap();
        if n == 0 {
            assert!(!show().contains("trial"));
        }
    }
    let out = show();
    for expected in [
        "Avaliação exclusivamente automática",
        "Concordância juiz × analista: indisponível",
        "trial · 6 saídas · 50,0 mil tokens",
        "PO · Claude",
        "Sugestão: rejeitar",
        "Menos critérios atendidos",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    let mut term = Script {
        answers: ["t", "observação"].into(),
        ..Default::default()
    };
    assert_eq!(
        repetition::result::show(&db, &lab.project, "po", &mut term, &Fixed, true),
        0
    );
    assert_eq!(
        rows(
            &db,
            "SELECT decision||' '||suggestion||' '||runs_variant||' '||runs_default||' '||note FROM repetition_decisions"
        ),
        ["more reject 6 6 observação"]
    );
    assert!(
        rows(&db, "SELECT reason FROM repetition_decisions")[0]
            .starts_with("Avaliação exclusivamente automática")
    );
    assert_eq!(db.repetition_progress(key, "po").unwrap(), (0, 14));
    assert_eq!(db.repetition_pending(key, "po").unwrap().len(), 7);
    assert!(
        db.repetition_results(key, "po")
            .unwrap()
            .iter()
            .all(|r| r.runs.iter().all(|x| x.analyst.is_empty()))
    );
    let mark = repetition::judge::Mark {
        item: "criterion",
        number: 1,
        value: "met",
        reason: None,
        defect: None,
    };
    for x in 3..=14 {
        db.repetition_save_evaluation(x, std::slice::from_ref(&mark), "now", "")
            .unwrap();
    }
    let human = show();
    assert!(!human.contains("exclusivamente automática"), "{human}");
    assert!(human.contains("Sugestão: adotar"), "{human}");
    assert!(human.contains("aguarda"), "{human}");
}
