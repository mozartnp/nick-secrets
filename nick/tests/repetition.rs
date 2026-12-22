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
        (case::CRITERIA_FILE, "acha o defeito do prazo".into()),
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

// ---- F5: the run without interaction and its measurement (fake agents) ----

use nick::{
    agents::Engine,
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
    child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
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
if [ -n "$FAKE_SLEEP" ]; then sleep 300 & echo $! > "$FAKE_DIR/child.pid"; sleep 300; fi
if [ -n "$FAKE_WRITE" ]; then mkdir -p "$(dirname "$FAKE_WRITE")"; printf 'saida do agente\n' > "$FAKE_WRITE"; fi
printf 'mudou\n' >> src/main.rs
if [ -z "$FAKE_NO_SESSION" ]; then
  folder=$(pwd -P | sed 's/[^A-Za-z0-9]/-/g')
  mkdir -p "$CLAUDE_CONFIG_DIR/projects/$folder"
  printf '{"type":"assistant","timestamp":"2026-12-23T10:00:00.000Z","cwd":"%s","message":{"id":"m1","model":"m","usage":{"input_tokens":2,"cache_creation_input_tokens":4,"cache_read_input_tokens":6,"output_tokens":1}}}\n' "$(pwd -P)" > "$CLAUDE_CONFIG_DIR/projects/$folder/$sid.jsonl"
fi
printf '{"type":"result","subtype":"success","is_error":false,"result":"texto do PO","session_id":"%s"}\n' "$sid"
"#;

/// The fake codex: `--version`; the argv; `$FAKE_WRITE`; the last message into the file of
/// `--output-last-message`; the rollout of the NS-90 (`tests/ns90.jsonl`) at
/// `$FAKE_DIR/rollout.jsonl`; `thread.started` on stdout.
const FAKE_CODEX: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "codex-cli 0.179.0"; exit 0; fi
printf '%s\n' "$@" > "$FAKE_DIR/codex.argv"
last=""; prev=""
for a in "$@"; do [ "$prev" = "--output-last-message" ] && last="$a"; prev="$a"; done
if [ -n "$FAKE_WRITE" ]; then mkdir -p "$(dirname "$FAKE_WRITE")"; printf 'saida do agente\n' > "$FAKE_WRITE"; fi
printf 'texto do PO no codex\n' > "$last"
cp "$FAKE_ROLLOUT" "$FAKE_DIR/rollout.jsonl"
echo '{"type":"thread.started","thread_id":"01a29dd3-0000-7000-8000-000000000001"}'
echo '{"type":"turn.completed"}'
"#;

const THREAD: &str = "01a29dd3-0000-7000-8000-000000000001";

/// A world for the runs: a project with a case, the state dir of the nick, the folders of claude
/// and codex, and the fakes first in the PATH of the command.
struct Lab {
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
        for dir in [&fakes, &bwrap, &root.join("home"), &root.join("claude"), &root.join("codex")] {
            fs::create_dir_all(dir).unwrap();
        }
        std::os::unix::fs::symlink("/bin/true", bwrap.join("bwrap")).unwrap();
        write_executable(&fakes.join("claude"), FAKE_CLAUDE);
        write_executable(&fakes.join("codex"), FAKE_CODEX);
        let repo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin/tests/fixtures/bin");
        std::os::unix::fs::symlink(repo_bin.join("ai-jail"), fakes.join("ai-jail")).unwrap();
        let index = rusqlite::Connection::open(root.join("codex").join(nick::codex::index::INDEX_FILE)).unwrap();
        index
            .execute_batch("CREATE TABLE threads(id TEXT,title TEXT,rollout_path TEXT,cwd TEXT)")
            .unwrap();
        index
            .execute(
                "INSERT INTO threads VALUES (?1, 'x', ?2, '/tmp')",
                [THREAD, &root.join("fakes-out/rollout.jsonl").display().to_string()],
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
            ("FAKE_DIR".into(), self.root.join("fakes-out").display().to_string()),
            ("FAKE_WRITE".into(), write.into()),
            (
                "FAKE_ROLLOUT".into(),
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ns90.jsonl").display().to_string(),
            ),
            ("CLAUDE_CONFIG_DIR".into(), self.root.join("claude").display().to_string()),
        ]
    }

    fn case(&self, name: &str, files: &[(&str, &str)]) -> (case::Case, Vec<nick::variants::Variant>) {
        write_case(&self.project, name, files);
        case::load(&self.project, name).unwrap()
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
        host: &lab.host,
        git: &g,
        state_dir: &lab.state,
        cancel: &cancel,
        env: env.to_vec(),
    };
    repetition::run_once(&runner, &lab.project, c, variant, &resolved, "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60", out, timeout)
}

#[test]
fn the_block_without_questions_is_fixed() {
    assert_eq!(
        repetition::NO_QUESTIONS_BLOCK,
        "## Execução sem interação (repetição controlada do nick)\n\n\
         Esta conversa roda sem operador: ninguém vai responder perguntas. Não pergunte nada. Quando o\n\
         prompt mandar perguntar, use as respostas abaixo; se faltar uma resposta, decida pelo mais\n\
         razoável, siga em frente e liste as suposições no fim da saída, numa seção \"Suposições\".\n\n\
         ### Respostas às perguntas prováveis\n\n"
    );
    assert_eq!(
        repetition::final_prompt("P\n\n", Some("r1\n")),
        format!("P\n\n{}r1\n", repetition::NO_QUESTIONS_BLOCK)
    );
    assert_eq!(
        repetition::final_prompt("P", None),
        format!("P\n\n{}(nenhuma)\n", repetition::NO_QUESTIONS_BLOCK)
    );
    assert_eq!(
        repetition::final_prompt("P", Some(" \n")),
        format!("P\n\n{}(nenhuma)\n", repetition::NO_QUESTIONS_BLOCK)
    );
}

#[test]
fn a_tech_leader_run_of_claude_keeps_the_plan_the_prompt_the_diff_and_the_consumption() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "tl",
        &[
            (case::CONF_FILE, &conf_of("tech_leader", "claude", "NS-1", "Tarefa", "")),
            (case::DESCRIPTION_FILE, "Contexto da tarefa"),
            (case::ANSWERS_FILE, "Use a lib X."),
            (case::CRITERIA_FILE, "CRITERIO-SECRETO"),
        ],
    );
    let out = lab.out("run-1");
    let before = footprint(&lab.project);
    let ran = run(&lab, &c, None, &lab.fake_env(".nick/docs/NS-1/plan.md"), &out, Duration::from_secs(60));
    assert_eq!(ran.result, RunResult::Ok, "{ran:?}");
    assert_eq!(fs::read_to_string(out.join("saida.md")).unwrap(), "saida do agente\n");
    let prompt = fs::read_to_string(out.join("prompt.md")).unwrap();
    assert!(prompt.contains("Contexto da tarefa"), "{prompt}");
    assert!(prompt.ends_with(&format!("{}Use a lib X.\n", repetition::NO_QUESTIONS_BLOCK)));
    assert!(!prompt.contains("CRITERIO-SECRETO"), "the criteria never go to the agent");
    assert_eq!(ran.prompt_fingerprint, nick::repetition::prompt_fingerprint(&prompt));
    let argv = fs::read_to_string(lab.root.join("fakes-out/claude.argv")).unwrap();
    assert!(argv.starts_with("-p\n--output-format\njson\n"), "{argv}");
    assert!(argv.contains(&prompt), "the prompt of prompt.md is the one sent");
    let diff = fs::read_to_string(out.join("alteracoes.diff")).unwrap();
    assert!(diff.contains("+mudou"), "{diff}");
    assert!(fs::read_to_string(out.join("stdout.json")).unwrap().contains("texto do PO"));
    assert!(out.join("stderr.txt").is_file());
    let m = &ran.measure;
    assert_eq!(m.session_id.as_deref(), Some("0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60"));
    let t = m.totals.as_ref().expect("consumption read");
    assert_eq!((t.input, t.cache, t.output, t.peak, t.calls, t.partial), (Some(6), Some(6), Some(1), Some(12), 1, false));
    assert_eq!(fs::read_dir(lab.state.join("repeticao/tmp")).unwrap().count(), 0, "the temporary repository is gone");
    assert_eq!(footprint(&lab.project), before, "the real project is the same");
}

#[test]
fn a_review_run_never_sees_the_defects_and_a_missing_output_fails() {
    let lab = Lab::new("false");
    let (c, _) = lab.case(
        "r",
        &[
            (case::CONF_FILE, &conf_of("review", "claude", "NS-1", "", "")),
            (case::CRITERIA_FILE, "acha o prazo"),
            (case::DEFECTS_FILE, "- [x] (alta) DEFEITO-SECRETO\n"),
            (case::PLAN_FILE, "# PLANO-DO-CASO\n"),
        ],
    );
    let out = lab.out("run-2");
    let ran = run(&lab, &c, None, &lab.fake_env(".nick/docs/NS-1/review.md"), &out, Duration::from_secs(60));
    assert_eq!(ran.result, RunResult::Ok, "{ran:?}");
    let prompt = fs::read_to_string(out.join("prompt.md")).unwrap();
    assert!(!prompt.contains("DEFEITO-SECRETO"));
    assert!(prompt.ends_with(&format!("{}(nenhuma)\n", repetition::NO_QUESTIONS_BLOCK)));
    let out = lab.out("run-3");
    let ran = run(&lab, &c, None, &lab.fake_env(""), &out, Duration::from_secs(60));
    assert_eq!(
        ran.result,
        RunResult::Failed("o agente não gravou .nick/docs/NS-1/review.md".into())
    );
    assert!(out.join("alteracoes.diff").is_file(), "the diff is kept even so");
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
                (case::CRITERIA_FILE, "c"),
            ],
        );
        let out = lab.out("run-1");
        let ran = run(&lab, &c, None, &lab.fake_env(""), &out, Duration::from_secs(60));
        assert_eq!(ran.result, RunResult::Ok, "{engine}: {ran:?}");
        let text = fs::read_to_string(out.join("saida.md")).unwrap();
        if engine == "claude" {
            assert_eq!(text, "texto do PO");
        } else {
            assert_eq!(text, "texto do PO no codex\n");
            assert!(out.join("stdout.jsonl").is_file());
            assert_eq!(ran.measure.session_id.as_deref(), Some(THREAD));
            let t = ran.measure.totals.as_ref().expect("the rollout read");
            assert!(t.calls > 0 && t.input.is_some() && t.output.is_some(), "{t:?}");
            assert!(!ran.measure.quotas.is_empty(), "the samples of the quota of the rollout");
            let argv = fs::read_to_string(lab.root.join("fakes-out/codex.argv")).unwrap();
            assert!(argv.starts_with("exec\n--json\n"), "{argv}");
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
            (case::CRITERIA_FILE, "c"),
        ],
    );
    let mut env = lab.fake_env("");
    env.push(("FAKE_NO_SESSION".into(), "1".into()));
    let ran = run(&lab, &c, None, &env, &lab.out("run-1"), Duration::from_secs(60));
    assert_eq!(ran.result, RunResult::Ok);
    assert!(ran.measure.totals.is_none(), "{:?}", ran.measure.totals);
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
            (case::CRITERIA_FILE, "c"),
        ],
    );
    let mut env = lab.fake_env("");
    env.push(("FAKE_SLEEP".into(), "1".into()));
    let start = std::time::Instant::now();
    let ran = run(&lab, &c, None, &env, &lab.out("run-1"), Duration::from_secs(2));
    assert_eq!(ran.result, RunResult::Timeout);
    assert!(start.elapsed() < Duration::from_secs(30));
    let pid: i32 = fs::read_to_string(lab.root.join("fakes-out/child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let gone = || {
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None) == Err(nix::errno::Errno::ESRCH)
            || fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
    };
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !gone() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone(), "the child of the agent survived");
    assert_eq!(fs::read_dir(lab.state.join("repeticao/tmp")).unwrap().count(), 0);
}

#[test]
fn the_prompt_is_the_same_for_the_default_and_a_variant_without_a_template() {
    let lab = Lab::new("false");
    for (name, template) in [("sem-template", None), ("com-template", Some("Outro template {{TITLE}}\n"))] {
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
            (case::CONF_FILE, &conf_of("po", "claude", "", "Pedido", "sem-template,com-template")),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "c"),
        ],
    );
    let env = lab.fake_env("");
    let default = run(&lab, &c, None, &env, &lab.out("run-1"), Duration::from_secs(60));
    let plain = run(&lab, &c, Some(&variants[0]), &env, &lab.out("run-2"), Duration::from_secs(60));
    let argv = fs::read_to_string(lab.root.join("fakes-out/claude.argv")).unwrap();
    assert!(argv.contains("--model\nm2\n"), "the variant runs: {argv}");
    let templated = run(&lab, &c, Some(&variants[1]), &env, &lab.out("run-3"), Duration::from_secs(60));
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
    let lab = Lab::new("true");
    let (c, _) = lab.case(
        "po",
        &[
            (case::CONF_FILE, &conf_of("po", "codex", "", "Pedido", "")),
            (case::DESCRIPTION_FILE, "d"),
            (case::ANSWERS_FILE, "r"),
            (case::CRITERIA_FILE, "c"),
        ],
    );
    let mut env = lab.fake_env("");
    let log = lab.root.join("fakes-out/jail.argv");
    env.push(("FAKE_JAIL_LOG".into(), log.display().to_string()));
    let ran = run(&lab, &c, None, &env, &lab.out("run-1"), Duration::from_secs(60));
    assert_eq!(ran.result, RunResult::Ok, "{ran:?}");
    let jail = fs::read_to_string(&log).unwrap();
    assert!(jail.contains("--\ncodex\nexec\n--json\n--sandbox\ndanger-full-access\n"), "{jail}");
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
    let index = rusqlite::Connection::open(lab.root.join("codex").join(nick::codex::index::INDEX_FILE)).unwrap();
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ns90.jsonl"), lab.root.join("r.jsonl")).unwrap();
    index
        .execute(
            "INSERT INTO threads VALUES ('t2', 'x', ?1, ?2)",
            [lab.root.join("r.jsonl").display().to_string(), tmp.display().to_string()],
        )
        .unwrap();
    let mut imports = 0;
    let ok = db.collection().unwrap().run(&lab.host, |_| imports += 1);
    assert!(ok);
    assert_eq!(imports, 0);
}
