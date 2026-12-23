//! End-to-end test of the local installer (NS-52): `make install` from a copy of the repository
//! into a temporary prefix, the copy renamed (the checkout the binary was built from is gone), and
//! the nick installed opening an agent in the PTY (tests/common), with the fake claude and ai-jail
//! of bin/tests/fixtures/bin, a temporary HOME and XDG_STATE_HOME, from a cwd of its own, even
//! with the manifest of share/nick/ gone (NS-83: the nick reads nothing of the prefix), and then
//! `make uninstall`. It runs a real release build, in a target of its
//! own under CARGO_TARGET_TMPDIR (cached between runs, out of the way of the build of
//! `cargo test`).

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::menu::{choose_type, open_menu};
use common::{DOWN, ENTER, Nick, World};

/// What `make install` needs of the repository, from its root. The templates of
/// auto_scrum/templates/ are embedded in the binary at build time (NS-78), so they are copied for
/// the build, and nothing of auto_scrum/ is installed. Since the NS-83 nothing of bin/ nor lib/
/// (gone) either: the install copies only the binary and writes the manifest.
const COPIED: [&str; 4] = ["Makefile", "install", "auto_scrum/templates", "nick"];

/// Copies `from` into `to` (a file or a directory, recursively), without any `target` dir.
fn copy(from: &Path, to: &Path) {
    let meta = fs::symlink_metadata(from).unwrap();
    if meta.is_dir() {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() == "target" {
                continue;
            }
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else if meta.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from).unwrap(), to).unwrap();
    } else {
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(from, to).unwrap();
    }
}

/// `make <args>` at `dir`, with the build in its own target and no MAKEFLAGS of an outer make.
fn make(dir: &Path, args: &[&str]) -> Output {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("install-target");
    Command::new("make")
        .args(args)
        .current_dir(dir)
        .env_remove("MAKEFLAGS")
        .env_remove("MFLAGS")
        .env_remove("MAKELEVEL")
        .env("CARGO_TARGET_DIR", target)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// From the menu, the PO discussion with its subject (NS-67: from the fake EDITOR, saved it goes
/// on to the preview), and `s` on the preview.
fn open_po_discussion(nick: &mut Nick) {
    choose_type(nick, "PO - Conversar para definir ticket");
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
}

/// The files under `dir` (relative to it), from the snapshot of tests/common.
fn files(dir: &Path) -> Vec<PathBuf> {
    common::snapshot(dir)
        .into_iter()
        .filter(|(_, entry)| entry.kind == "file")
        .map(|(path, _)| path)
        .collect()
}

#[test]
fn the_nick_installed_opens_agents_without_the_checkout() {
    let world = World::new();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let src = world.root.join("src");
    for rel in COPIED {
        copy(&repo.join(rel), &src.join(rel));
    }
    // A repository without a commit: the build says `desconhecido`.
    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&src)
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", text(&init.stderr));

    // 1. make install into a temporary prefix.
    let prefix = world.root.join("prefix");
    let prefix_arg = format!("PREFIX={}", prefix.display());
    let out = make(&src, &["install", &prefix_arg]);
    assert!(
        out.status.success(),
        "make install: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let installed = prefix.join("bin/nick");
    assert!(installed.is_file());
    // NS-83: the prefix has the binary and the manifest, nothing else (the launcher since the
    // NS-81, the config since the NS-82 and the rest are in the binary).
    assert_eq!(
        files(&prefix),
        [
            PathBuf::from("bin/nick"),
            PathBuf::from("share/nick/.nick-install")
        ],
        "the prefix has only the binary and the manifest"
    );
    // NS-83: the nick reads nothing of share/nick/: the manifest goes away until the uninstall,
    // and the nick still answers and opens an agent (steps 3 to 5).
    let manifest = prefix.join("share/nick/.nick-install");
    let manifest_bytes = fs::read(&manifest).unwrap();
    fs::remove_file(&manifest).unwrap();

    // 2. The checkout the binary came from is gone.
    let moved = world.root.join("src-movido");
    fs::rename(&src, &moved).unwrap();

    // 3. The installed binary answers, from anywhere.
    let version = Command::new(&installed)
        .arg("--version")
        .current_dir(&world.root)
        .env_clear()
        .output()
        .unwrap();
    assert_eq!(version.status.code(), Some(0));
    assert_eq!(
        text(&version.stdout),
        format!("nick {} (commit desconhecido)\n", env!("CARGO_PKG_VERSION"))
    );

    // 4. It opens an agent of a project: the prompt built by the files of the prefix, the log in
    // the state dir, the fake claude run.
    let proj = world.project("proj", &["JAIL_ENABLED=\"false\""]);
    world.register(&proj);
    world.ticket(&proj, "NS-1", "Primeiro");
    let id = world.project_id_at(&proj);
    let claude_log = world.root.join("claude.argv");
    let path = common::fake_path();
    let claude = claude_log.display().to_string();
    let elsewhere = world.dir("outro-lugar", false);
    // NS-67: the subject of the PO discussion comes from the fake EDITOR of the checkout.
    let editor = repo
        .join("nick/tests/fixtures/bin/editor")
        .display()
        .to_string();
    let env = [
        ("PATH", path.as_str()),
        ("FAKE_CLAUDE_MODE", "exit"),
        ("FAKE_CLAUDE_LOG", claude.as_str()),
        ("EDITOR", editor.as_str()),
    ];
    let mut nick = world.spawn_bin(&installed, &elsewhere, &env);
    // The version of the installed binary on the screen "Configurações".
    nick.wait_for(" Navegação ");
    nick.send("c");
    nick.wait_for_flat(&format!(
        "Versão: {} (commit desconhecido)",
        env!("CARGO_PKG_VERSION")
    ));
    nick.keep_screen("NS-52: Configurações do nick instalado, com a versão");
    nick.send(common::ESC);
    nick.wait_for(" Navegação ");
    nick.open_project("proj");
    nick.send(DOWN);
    nick.wait_for_flat("g abrir agente");
    assert!(open_menu(&mut nick), "{}", nick.screen());
    open_po_discussion(&mut nick);
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    assert!(claude_log.is_file(), "the fake claude ran");
    let logs = world.state().join(format!("nick/logs/proj-{id}"));
    let prompts = files(&logs);
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    let prompt = fs::read_to_string(logs.join(&prompts[0])).unwrap();
    // NS-67: the subject from the fake EDITOR.
    let subject = "Descrição do editor falso\ncom duas linhas.";
    assert!(prompt.contains(subject), "{prompt}");
    assert!(
        fs::read_to_string(&claude_log).unwrap().contains(subject),
        "the prompt reached claude"
    );
    assert!(
        !prefix.join("share/nick/auto_scrum").exists(),
        "nothing of auto_scrum/ in the prefix (NS-78: the prompt is built by the binary), no log"
    );
    nick.keep_screen("NS-52: nick instalado, agente aberto sem o checkout");

    // 5. The config of a new project is created by the form of the installed binary (NS-82),
    // with nothing of the prefix nor of the checkout. Until the NS-81 an agent needed the
    // lib/config/config.sh of the prefix, and until the NS-82 the button "Criar configuração" ran
    // the bin/nick-init of the prefix (this case removed it and saw the error with its path).
    let bare = world.dir("sem-config", false);
    nick.select("auto_scrum");
    nick.wait_for_flat("a adicionar projeto");
    nick.send("a");
    nick.wait_for("Caminho da pasta do projeto:");
    nick.send(bare.to_str().unwrap());
    nick.wait_for("sem-config");
    nick.send(ENTER);
    nick.wait_for("Esta pasta não tem a configuração do nick.");
    nick.send(common::LEFT);
    nick.wait_for("Cancelar");
    nick.send(ENTER);
    nick.wait_for(" Criar configuração ");
    // Salvar with the defaults: ↑ twice from the first field (Cancelar, then Salvar).
    nick.send(common::UP);
    nick.send(common::UP);
    nick.send(ENTER);
    nick.wait_for_flat(&format!(
        "Projeto cadastrado: sem-config ({}).",
        bare.display()
    ));
    assert_eq!(
        fs::read_to_string(bare.join(".nick/nick.conf")).unwrap(),
        nick::config::skeleton(&[])
    );
    assert!(!nick.flat_screen().contains("src-movido"));
    nick.keep_screen("NS-82: nick instalado cria a configuração pelo formulário");
    // NS-92, D1: the dialog of the instructions opens after the creation; Esc closes it.
    nick.wait_for(" Instruções do projeto ");
    nick.send(common::ESC);
    nick.wait_screen("the dialog closed", |screen| {
        !screen.contents().contains("Instruções do projeto")
    });
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));

    // 6. make uninstall from the moved copy: the prefix loses the nick, the state stays. The
    // manifest is back first: it is what make uninstall removes by.
    fs::write(&manifest, manifest_bytes).unwrap();
    let out = make(&moved, &["uninstall", &prefix_arg]);
    assert!(
        out.status.success(),
        "make uninstall: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert!(!installed.exists());
    assert!(!prefix.join("share/nick").exists());
    assert!(world.db_path().is_file(), "the database stays");
    assert_eq!(files(&logs), prompts, "the logs stay");
}
