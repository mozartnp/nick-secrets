//! Integration tests of the agents (NS-33): the real `nick` binary in a PTY (tests/common), with
//! its real launcher (in the process since the NS-81) and the fake claude and ai-jail of
//! bin/tests/fixtures/bin first in the PATH, the fake EDITOR of tests/fixtures/bin, a temporary
//! HOME and XDG_STATE_HOME (never the operator's database), the logs of the prompts in the world
//! (since the NS-52 in `<XDG_STATE_HOME>/nick/logs/<name>-<id>/`, never in the checkout; a
//! NICK_PROMPT_LOGS_DIR of the environment is ignored) and a clean environment. Nothing real is
//! launched. Since the NS-35 every agent opens through the menu of the types
//! (tests/common/menu.rs), the form and the preview of the prompt (`open_agent`). Rule of the
//! NS-32: after an ESC, wait for a text that only exists in the next state.

#[path = "../src/codex/test_support.rs"]
mod codex_test_support;
mod common;
use nick::codex::index::INDEX_FILE;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use common::menu::{TYPE_LABELS, choose_engine, choose_type, open_menu, select_type};
use common::{
    DOWN, ENTER, ESC, KITTY_OFF, KITTY_ON, Keyboard, LEFT, Nick, PANEL_COL, RIGHT, TAB, World,
    assert_in_order,
};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use nick::prompt::{self, Holder};

const ALT_OFF: &str = "\x1b[?1049l";
const CURSOR_ON: &str = "\x1b[?25h";
const MOUSE_ON: &str = "\x1b[?1000h";
const MOUSE_OFF: &str = "\x1b[?1000l";
const PASTE_ON: &str = "\x1b[?2004h";
const PASTE_OFF: &str = "\x1b[?2004l";
const OFF_JAIL: &str = "FORA DA JAIL: o agente roda direto no seu shell.";

/// The logs of the fakes, under the root of the world (out of the project).
struct Logs {
    claude: PathBuf,
    env: PathBuf,
    jail: PathBuf,
    pids: PathBuf,
}

fn logs(world: &World) -> Logs {
    Logs {
        claude: world.root.join("claude.argv"),
        env: world.root.join("claude.env"),
        jail: world.root.join("jail.argv"),
        pids: world.root.join("pids"),
    }
}

/// The directory of the logs of the prompts of a world (NS-52): `<state>/nick/logs`, with a
/// directory per project (`<name>-<id>`).
fn prompt_logs(world: &World) -> PathBuf {
    world.state().join("nick/logs")
}

/// A NICK_PROMPT_LOGS_DIR in the environment of the nick (as an operator could have it): the nick
/// gives the launcher its own dir over it (NS-52), so nothing ever goes there.
fn inherited_prompt_logs(world: &World) -> PathBuf {
    world.root.join("inherited_prompt_logs")
}

/// The fake EDITOR (tests/fixtures/bin/editor).
fn fake_editor() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin/editor")
}

/// Runs the nick with the fakes first in the PATH, their logs in the world, the fake EDITOR, the
/// logs of the prompts in the world, the claude mode and `extra`.
fn spawn(world: &World, mode: &str, extra: &[(&str, &str)]) -> Nick {
    spawn_as(world, mode, extra, Keyboard::Legacy)
}

/// `spawn` on a terminal with the kitty keyboard protocol (NS-49).
fn spawn_kitty(world: &World, mode: &str, extra: &[(&str, &str)]) -> Nick {
    spawn_as(world, mode, extra, Keyboard::Kitty)
}

/// `spawn` on a terminal with the `keyboard`.
fn spawn_as(world: &World, mode: &str, extra: &[(&str, &str)], keyboard: Keyboard) -> Nick {
    let l = logs(world);
    let path = common::fake_path();
    let (claude, env, jail, pids) = (
        l.claude.display().to_string(),
        l.env.display().to_string(),
        l.jail.display().to_string(),
        l.pids.display().to_string(),
    );
    let prompts = inherited_prompt_logs(world).display().to_string();
    let editor = fake_editor().display().to_string();
    let mut all = vec![
        ("PATH", path.as_str()),
        ("FAKE_CLAUDE_MODE", mode),
        ("FAKE_CLAUDE_LOG", claude.as_str()),
        ("FAKE_CLAUDE_ENV", env.as_str()),
        ("FAKE_JAIL_LOG", jail.as_str()),
        ("FAKE_CLAUDE_PIDS", pids.as_str()),
        ("NICK_PROMPT_LOGS_DIR", prompts.as_str()),
        ("EDITOR", editor.as_str()),
    ];
    all.extend_from_slice(extra);
    match keyboard {
        Keyboard::Legacy => world.spawn(&world.root, &all),
        Keyboard::Kitty => world.spawn_kitty(&world.root, &all),
    }
}

/// A world with the project `proj` (the config `lines`) registered with the ticket NS-1.
fn world_with(lines: &[&str]) -> (World, PathBuf) {
    let world = World::new();
    let proj = world.project("proj", lines);
    world.register(&proj);
    world.ticket(&proj, "NS-1", "Primeiro");
    (world, proj)
}

/// On the tree (NS-38; before, the Tickets screen): the project `name` open and its first
/// ticket selected.
fn open_tickets(nick: &mut Nick, name: &str) {
    nick.open_project(name);
    nick.send(DOWN);
    nick.wait_for_flat("g abrir agente");
}

/// The type each stage of the NS-33/NS-34 tests (`downs` in PO, Tech Leader, Dev, Review)
/// opens with since the NS-35: the PO by its discussion (since the NS-67 its subject comes from
/// the fake EDITOR), the others by their own type.
const TYPE_OF_STAGE: [&str; 4] = [
    "PO - Conversar para definir ticket",
    "Tech Leader - Criar plano",
    "Desenvolvimento",
    "Review",
];

/// `g`, the type of the stage `downs` and its form answered (the ID comes from the ticket; the
/// long text from the fake EDITOR), then `s` on the preview: opens the agent of that stage on
/// the selected ticket (NS-35). Stops on the alert when the check fails.
fn open_agent(nick: &mut Nick, downs: usize) {
    if !open_menu(nick) {
        return;
    }
    choose_type(nick, TYPE_OF_STAGE[downs]);
    match downs {
        // NS-67: the subject of the PO discussion is in the editor; the Enter below opens it,
        // and the text saved goes on to the preview.
        0 => nick.wait_for("(vazio — Enter abre o editor)"),
        1 => {
            nick.send(TAB);
            nick.send("Título de teste");
            nick.send(TAB);
            nick.send(ENTER);
            nick.wait_for("Descrição do editor falso (2 linhas; Enter edita)");
            // The focus went back to the ID.
        }
        _ => {}
    }
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

/// The logs of the prompts of the world, of every project.
fn prompt_files(world: &World) -> Vec<PathBuf> {
    let list = |dir: &Path| -> Vec<PathBuf> {
        fs::read_dir(dir)
            .map(|dir| dir.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default()
    };
    let mut files: Vec<PathBuf> = list(&prompt_logs(world))
        .iter()
        .flat_map(|project| list(project))
        .collect();
    files.sort();
    files
}

/// The only log of a prompt of the world.
fn only_log(world: &World) -> PathBuf {
    let files = prompt_files(world);
    assert_eq!(files.len(), 1, "{files:?}");
    files[0].clone()
}

/// The output after the last time the TUI left the alternate screen: only the cursor shows.
fn assert_restored_at_the_end(raw: &str) {
    let off = raw.rfind(ALT_OFF).expect("the alternate screen was left");
    let tail = &raw[off + ALT_OFF.len()..];
    assert!(tail.starts_with(CURSOR_ON), "the cursor is shown: {tail:?}");
    for (on, off) in [(MOUSE_ON, MOUSE_OFF), (PASTE_ON, PASTE_OFF)] {
        if let Some(last_on) = raw.rfind(on) {
            assert!(
                raw.rfind(off).is_some_and(|o| o > last_on),
                "{on:?} was turned off: {raw:?}"
            );
        }
    }
}

fn alive(pid: i32) -> bool {
    kill(Pid::from_raw(pid), None).is_ok()
}

fn pids(world: &World) -> Vec<i32> {
    read(&logs(world).pids)
        .split_whitespace()
        .map(|p| p.parse().unwrap())
        .collect()
}

fn wait_dead(nick: &Nick, pid: i32) {
    nick.wait_until(&format!("the end of pid {pid}"), || !alive(pid));
}

// ---- opening an agent ----

#[test]
fn an_agent_out_of_the_jail_runs_claude_in_the_project_and_ends() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", "3"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 2);
    // The header, in the panel beside the list: wrapped there (NS-34), so read as one line.
    nick.wait_for_panel(&format!("proj · Dev · NS-1 · Primeiro · {OFF_JAIL}"));
    nick.wait_for("READY");
    // Active while it runs, with the lock held.
    let agents = world.agents();
    assert_eq!(agents.len(), 1);
    let (session_id, stage, name, state) = agents[0].clone();
    assert_eq!(
        (stage.as_str(), name.as_str(), state.as_str()),
        ("development", "proj · Dev · NS-1", "active")
    );
    let lock = world.agents_dir().join(format!("{session_id}.lock"));
    assert!(lock.is_file());
    let raw = nick.raw();
    assert!(raw.contains(MOUSE_ON) && raw.contains(PASTE_ON), "{raw:?}");
    // á and Ctrl+C reach claude as bytes (Ctrl+C does not quit the nick).
    nick.send("á");
    nick.send("\x03");
    nick.wait_for("GOT c3 a1 03");
    world.release_fake();
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    // Decision 10 of NS-38: the selection stays on the node of the agent, now ended, with the
    // focus on the tree.
    nick.wait_for_flat("↑/↓ mover · r retomar · o arquivar · Delete apagar · ← subir");
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("Dev  parado"), "the same node selected: {row}");
    // The argv: the session id of the database and the name, then the prompt (NS-35); the Dev
    // stage in auto mode (NS-35); the cwd is the project.
    let argv = read(&logs(&world).claude);
    assert!(
        argv.contains(&format!(
            "--session-id\n{session_id}\n--name\nproj · Dev · NS-1\n"
        )),
        "{argv}"
    );
    let log = only_log(&world);
    assert!(
        argv.ends_with(&format!("{}\n", read(&log).trim_end_matches('\n'))),
        "the prompt is the last argument: {argv}"
    );
    assert!(argv.contains("--permission-mode\nauto\n"), "{argv}");
    // NS-41: out of the jail too, the launcher sends one --append-system-prompt (the instruction
    // about the permission rules; its text is src/claude/'s, compared with the captured one in
    // tests/stages.rs and tests/cli.rs, so only the flag is checked).
    assert_eq!(
        argv.lines()
            .filter(|l| *l == "--append-system-prompt")
            .count(),
        1,
        "{argv}"
    );
    let env = read(&logs(&world).env);
    assert!(
        env.lines().any(|l| l == format!("PWD={}", proj.display())),
        "{env}"
    );
    assert!(!logs(&world).jail.exists(), "no ai-jail out of the jail");
    assert_eq!(world.agents()[0].3, "stopped");
    assert!(!lock.exists(), "the lock is gone");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
}

/// NS-81, D5 (decision of the analyst), end to end: the agent gets the environment of the nick
/// with `PWD=<physical project>`, never the PWD of the nick (the folder where it was opened, which
/// the TUI passes on); nothing in between adds or changes anything else: the SHLVL of the nick
/// arrives as it is (the bash in between changed it) and no NICK_BIN is added (the old nick gave
/// one to the bash). Read in the environment of the `exec` of claude (`FAKE_CLAUDE_EXEC_ENV`, /proc of the
/// fake before its own bash sets PWD and SHLVL: the `FAKE_CLAUDE_ENV` of the other tests would
/// show the PWD of the project even without the launcher setting it), with the jail off and on.
#[test]
fn the_agent_gets_the_pwd_of_the_project_and_nothing_of_the_shell_of_the_nick() {
    for jail in ["false", "true"] {
        let (world, proj) = world_with(&[&format!("JAIL_ENABLED=\"{jail}\"")]);
        let exec_env = world.root.join("claude.exec_env");
        let exec = exec_env.display().to_string();
        let elsewhere = world.dir("outro-lugar", false);
        let nick_pwd = elsewhere.display().to_string();
        let mut nick = spawn(
            &world,
            "exit",
            &[
                ("FAKE_CLAUDE_EXEC_ENV", exec.as_str()),
                ("PWD", nick_pwd.as_str()),
                ("SHLVL", "3"),
                ("NICK_TESTE_HERDADO", "sim"),
            ],
        );
        open_tickets(&mut nick, "proj");
        open_agent(&mut nick, 0);
        nick.wait_for("O agente proj · PO · NS-1 terminou.");
        let env = read(&exec_env);
        let vars: Vec<&str> = env.lines().collect();
        let physical = fs::canonicalize(&proj).unwrap();
        assert!(
            vars.contains(&format!("PWD={}", physical.display()).as_str()),
            "jail {jail}: {env}"
        );
        assert!(
            !vars
                .iter()
                .any(|v| v.starts_with("PWD=") && v.contains("outro-lugar")),
            "jail {jail}: {env}"
        );
        assert_eq!(
            vars.iter()
                .filter(|v| v.starts_with("SHLVL="))
                .collect::<Vec<_>>(),
            [&"SHLVL=3"],
            "jail {jail}: the SHLVL of the nick, as it is"
        );
        assert!(
            !vars.iter().any(|v| v.starts_with("NICK_BIN=")),
            "jail {jail}: {env}"
        );
        // Positive control: the environment of the nick does reach the agent.
        assert!(
            vars.contains(&"NICK_TESTE_HERDADO=sim"),
            "jail {jail}: {env}"
        );
        nick.send("q");
        assert_eq!(nick.wait_exit(), Some(0));
    }
}

/// NS-44: the Ctrl+Z (0x1a in raw mode) never reaches claude, which would suspend itself
/// with no shell to resume it; the status says so, and the next key still goes to claude.
#[test]
fn ctrl_z_never_reaches_claude_and_the_status_says_so() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", "1"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.send("\x1a");
    wait_flat(&nick, "O Ctrl+Z não tem efeito dentro do nick.");
    nick.keep_screen("Ctrl+Z descartado no terminal do agente");
    assert!(!nick.screen().contains("GOT"), "{}", nick.screen());
    // Had the 0x1a reached it, claude would show GOT 1a.
    nick.send("x");
    nick.wait_for("GOT 78");
    nick.keep_screen("depois do x: o claude falso recebeu só 78");
    world.release_fake();
    wait_flat(&nick, "O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn an_agent_in_the_jail_goes_through_ai_jail() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"true\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 1);
    nick.wait_for("proj · Tech Leader · NS-1 · Primeiro · na jail");
    nick.wait_for("READY");
    assert!(!nick.screen().contains("FORA DA JAIL"));
    let jail = read(&logs(&world).jail);
    let lines: Vec<&str> = jail.lines().collect();
    let dash = lines
        .iter()
        .position(|l| *l == "--")
        .expect("a -- in the argv");
    assert!(lines[..dash].contains(&"--no-inherit-env"), "{jail}");
    assert_eq!(&lines[dash + 1..dash + 3], ["claude", "--settings"]);
    assert!(jail.contains("--append-system-prompt"), "{jail}");
    // Ends the fake from outside: the end comes back to the list with the code.
    for pid in pids(&world) {
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
    nick.wait_for("O agente proj · Tech Leader · NS-1 terminou com o código");
    assert_eq!(world.agents()[0].3, "stopped");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- NS-70: a Codex agent, end to end (the fake codex of bin/tests/fixtures/bin) ----

/// `g`, the type Dev, ↓ to Codex on the step Motor, `Sessão nova`, Enter on the form (the ID comes
/// from the ticket) and `s` on the preview, which names codex.
fn open_codex_dev(nick: &mut Nick) {
    assert!(open_menu(nick), "the menu opened");
    choose_engine(nick, "Desenvolvimento");
    nick.keep_screen("NS-70: o passo Motor, Claude selecionado");
    nick.send(DOWN);
    nick.wait_for("> Codex");
    nick.keep_screen("NS-70: o passo Motor, Codex selecionado");
    nick.send(ENTER);
    nick.wait_for("Motor: Codex");
    nick.send(ENTER);
    nick.wait_until("the form of Dev", || {
        let screen = nick.screen();
        screen.contains("Tipo: Desenvolvimento") && !screen.contains("Motor: Codex")
    });
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o codex? (s/N)");
    nick.send("s");
}

#[test]
fn the_development_engine_step_shows_the_plan_and_applies_the_selected_engine() {
    let (world, project) = world_with(&["JAIL_ENABLED=\"false\""]);
    let dir = nick::docs::docs_dir(&project, "NS-1");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join(nick::docs::PLAN_FILE_NAME),
        "## Complexidade
- Arquivos afetados: 3
- Migração: aditiva
- Dependência nova: não
- Área sensível: nenhuma
- Testes na área: sim
- Pontos em aberto: 0
- Nota: 4
- Justificativa: 3 arquivos, migração aditiva, com testes
",
    )
    .unwrap();
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    select_type(&mut nick, "Desenvolvimento");
    nick.keep_when(
        "NS-71 Motor sugerido",
        "Codex selected by the plan",
        |screen| {
            let text = screen.contents();
            text.contains("> Codex (sugerido)")
                && text.contains("Sugestão: Codex, nota 4")
                && text.contains("Lida de .nick/docs/NS-1/plan.md.")
        },
    );
    nick.send(common::UP);
    nick.keep_when(
        "NS-71 Motor escolhido",
        "Claude selected by the operator",
        |screen| {
            let text = screen.contents();
            text.contains("> Claude") && text.contains("Codex (sugerido)")
        },
    );
    nick.send(ENTER);
    nick.wait_for("Motor: Claude");
    nick.send(ENTER);
    nick.wait_until("the development form", || {
        let screen = nick.screen();
        screen.contains("Tipo: Desenvolvimento") && !screen.contains("Motor: Claude")
    });
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));

    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let session = &world.agents()[0].0;
    let agent = db.agent_with_session(session).unwrap().unwrap();
    assert_eq!(agent.engine(), nick::agents::Engine::Claude);
    assert_eq!(agent.suggested_engine, Some(nick::agents::Engine::Codex));
    assert_eq!(agent.complexity_score, Some(4));
    assert_eq!(agent.complexity_status.as_deref(), Some("scored"));
}

/// The engine of each agent, in the order of the id.
fn engines(world: &World) -> Vec<String> {
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let mut stmt = db
        .connection()
        .prepare("SELECT engine FROM agents ORDER BY id")
        .unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A relative `CODEX_HOME` (review of the NS-70, finding 1): with the nick started out of the
/// project (in `world.root`), the agent is refused with the alert (its row ended, as any refusal of
/// the launcher), codex is never run and no rules are written, neither from the folder of the nick
/// nor from the one of the project.
#[test]
fn a_codex_agent_with_a_relative_codex_home_is_refused() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let codex_log = world.root.join("codex.argv");
    let mut nick = spawn(
        &world,
        "",
        &[
            ("FAKE_CODEX_LOG", codex_log.to_str().unwrap()),
            ("CODEX_HOME", "codex-home"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_codex_dev(&mut nick);
    nick.wait_for("Agente não aberto");
    nick.wait_for_flat("o CODEX_HOME é relativo ('codex-home')");
    assert!(!codex_log.exists(), "codex never runs");
    // A refusal of the launcher ends the row it opened (NS-81, `spawn_failed`), as for claude.
    let states: Vec<String> = world.agents().into_iter().map(|agent| agent.3).collect();
    assert_eq!(states, ["stopped"]);
    assert!(!world.root.join("codex-home").exists());
    assert!(!proj.join("codex-home").exists());
    // Only the tree `.nick/` of the common checks (as for any agent): no rules in the project.
    let written: Vec<PathBuf> = common::snapshot(&proj).into_keys().collect();
    assert!(
        written.iter().all(|path| path.starts_with(".nick")),
        "{written:?}"
    );
}

/// Out of the jail: the nick runs `codex` (never claude) in the project, with the mode of Dev out
/// of the jail, the marker of its session first in the prompt and the rules written into
/// `$CODEX_HOME/rules/nick.rules`; the agent is stored as Codex and its node says so; ended, `r`
/// reports the missing index without spawning another agent.
#[test]
fn a_codex_agent_out_of_the_jail_runs_codex_with_its_rules() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let codex_log = world.root.join("codex.argv");
    let codex_home = world.root.join("codex-home");
    let mut nick = spawn(
        &world,
        "",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CODEX_LOG", codex_log.to_str().unwrap()),
            ("CODEX_HOME", codex_home.to_str().unwrap()),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_codex_dev(&mut nick);
    nick.wait_for("OK-CODEX");
    world.release_fake();
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    nick.keep_screen("NS-70: o agente Codex aberto fora da jail e terminado");
    let (session_id, stage, name, state) = world.agents()[0].clone();
    assert_eq!(
        (stage.as_str(), name.as_str(), state.as_str()),
        ("development", "proj · Dev · NS-1", "stopped")
    );
    assert_eq!(engines(&world), ["codex"]);
    let argv = read(&codex_log);
    assert!(
        argv.starts_with(
            "--no-daemon\n--sandbox\nworkspace-write\n-c\napproval_policy=\"on-request\"\n--disable\napps\n-c\ndeveloper_instructions="
        ),
        "{argv}"
    );
    let marker = format!("--\n[nick-agent {session_id}]\n");
    assert!(argv.contains(&marker), "{argv}");
    assert!(!argv.contains("--session-id"), "{argv}");
    assert!(!logs(&world).claude.exists(), "no claude");
    let rules = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/codex/nick.rules");
    assert_eq!(
        read(&codex_home.join("rules/nick.rules")),
        read(&rules),
        "the rules of the binary"
    );
    // The node shows the engine; no index means there is no resume.
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("Dev  parado  Codex"), "{row}");
    nick.send("r");
    nick.wait_for_flat("não existe. Ele não pode ser retomado pelo nick.");
    assert_eq!(read(&codex_log), argv);
    nick.keep_screen("NS-85: índice ausente, retomada recusada");
    assert_eq!(world.agents()[0].3, "stopped");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// In the jail: `ai-jail <options> --map <rules of the nick>:<home>/.codex/rules -- codex
/// --sandbox danger-full-access ...`, the rules written in the state dir of the nick (mapped
/// read-only), never in the home.
#[test]
fn a_codex_agent_in_the_jail_goes_through_ai_jail_with_its_rules_mapped() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"true\""]);
    let mut nick = spawn(&world, "", &[("FAKE_HOLD", &world.hold_path())]);
    open_tickets(&mut nick, "proj");
    open_codex_dev(&mut nick);
    nick.wait_for("OK-CODEX");
    world.release_fake();
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    let jail = read(&logs(&world).jail);
    let lines: Vec<&str> = jail.lines().collect();
    let dash = lines.iter().position(|l| *l == "--").expect("a --");
    let rules_dir = world.state().join("nick/codex/rules");
    let map = format!(
        "{}:{}/.codex/rules",
        rules_dir.display(),
        world.home().display()
    );
    let at = lines[..dash]
        .iter()
        .position(|l| *l == map)
        .unwrap_or_else(|| panic!("{jail}"));
    assert_eq!(lines[at - 1], "--map");
    assert_eq!(
        &lines[dash + 1..dash + 5],
        ["codex", "--no-daemon", "--sandbox", "danger-full-access"]
    );
    let rules = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/codex/nick.rules");
    assert_eq!(read(&rules_dir.join("nick.rules")), read(&rules));
    assert!(!world.home().join(".codex").exists(), "nothing in the home");
    assert_eq!(engines(&world), ["codex"]);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

const CODEX_SESSION: &str = "01a25336-098b-76c1-8bbe-5ae48613245f";

fn keep_codex_conversation(project: &Path, home: &Path, title: &str) {
    fs::create_dir_all(home).unwrap();
    let rollout = home.join("rollout.jsonl");
    fs::write(&rollout, "").unwrap();
    codex_test_support::index(
        &home.join(INDEX_FILE),
        &[(
            CODEX_SESSION,
            project.canonicalize().unwrap().to_str().unwrap(),
            title,
            rollout.to_str().unwrap(),
        )],
    );
}

#[test]
fn codex_session_can_be_released_jailed_and_resumed_after_x() {
    let (world, project) = world_with(&["JAIL_ENABLED=\"true\""]);
    let argv = world.root.join("codex.argv");
    let order = world.root.join("order");
    let home = world.root.join("codex-home");
    let mut nick = spawn(
        &world,
        "",
        &[
            ("FAKE_CODEX_LOG", argv.to_str().unwrap()),
            ("FAKE_CODEX_MODE", "sleep"),
            ("FAKE_ORDER_LOG", order.to_str().unwrap()),
            ("CODEX_HOME", home.to_str().unwrap()),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_codex_dev(&mut nick);
    nick.wait_for_panel("READY");
    let launch = read(&argv);
    let marker = launch
        .split_once("\n--\n")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    assert_eq!(marker, nick::codex::marker(&world.agents()[0].0));
    nick.send(SHORTCUT);
    let launches = read(&order);
    nick.send("l");
    nick.wait_for_flat("não existe. Ele não pode ser retomado pelo nick.");
    nick.wait_for_panel("READY");
    assert_eq!(world.agents()[0].3, "active");
    assert_eq!(read(&order), launches);
    nick.keep_screen("NS-85: agente vivo preservado sem índice");
    keep_codex_conversation(&project, &home, marker);
    confirm_jail_toggle(
        &mut nick,
        " Liberar da jail ",
        "SEM a proteção da jail",
        "NS-85: confirmar liberação",
    );
    nick.wait_for_panel(OFF_JAIL);
    nick.wait_for_panel(&format!("RESUMED {CODEX_SESSION}"));
    assert!(read(&argv).contains(nick::codex::JAIL_OFF_NOTICE));
    assert_eq!(
        read(&order)
            .lines()
            .filter(|line| *line != "ai-jail -- true")
            .collect::<Vec<_>>(),
        ["ai-jail", "codex", "codex"]
    );
    nick.keep_screen("NS-85: retomado fora da jail");
    nick.send(SHORTCUT);
    confirm_jail_toggle(
        &mut nick,
        " Prender na jail ",
        "Ele reinicia e volta para a jail",
        "NS-85: confirmar retorno à jail",
    );
    nick.wait_for_flat("foi retomado na jail");
    nick.wait_for_panel(&format!("RESUMED {CODEX_SESSION}"));
    assert!(read(&argv).contains("Ambiente: você está rodando dentro do sandbox ai-jail"));
    assert_eq!(
        read(&order)
            .lines()
            .filter(|line| *line != "ai-jail -- true")
            .collect::<Vec<_>>(),
        ["ai-jail", "codex", "codex", "ai-jail", "codex"]
    );
    nick.send(SHORTCUT);
    nick.send("x");
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for_flat("foi encerrado.");
    nick.send("r");
    nick.wait_for_flat("foi retomado.");
    nick.wait_for_panel(&format!("RESUMED {CODEX_SESSION}"));
    let expected = include_str!("../../bin/tests/fixtures/argv/codex_resume_jail_development.txt")
        .lines()
        .filter(|line| !line.starts_with("mcp_servers."))
        .collect::<Vec<_>>();
    let mut normalized = Vec::new();
    // The project has no MCP servers, so remove their paired -c from the fixture as well.
    for (at, line) in expected.iter().enumerate() {
        if *line == "-c"
            && expected
                .get(at + 1)
                .is_some_and(|next| ["-c", "--"].contains(next))
        {
            continue;
        }
        match *line {
            "<sessao>" => normalized.push(CODEX_SESSION),
            "<mensagem>" => {}
            arg => normalized.push(arg),
        }
    }
    assert_eq!(read(&argv).lines().collect::<Vec<_>>(), normalized);
    assert!(!nick.screen().contains("MESSAGE"));
    nick.keep_screen("NS-85: retomado na jail sem mensagem");
    nick.send(SHORTCUT);
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn codex_session_can_be_linked_from_its_index() {
    let (world, project) = world_with(&["JAIL_ENABLED=\"false\""]);
    let argv = world.root.join("codex.argv");
    let home = world.root.join("codex-home");
    keep_codex_conversation(&project, &home, "Conversa externa");
    let mut nick = spawn(
        &world,
        "",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CODEX_LOG", argv.to_str().unwrap()),
            ("CODEX_HOME", home.to_str().unwrap()),
        ],
    );
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_engine(&mut nick, "Desenvolvimento");
    nick.send(DOWN);
    nick.wait_for("> Codex");
    nick.send(ENTER);
    nick.wait_for("Motor: Codex");
    nick.send(DOWN);
    nick.wait_for("> Vincular sessão existente");
    nick.send(ENTER);
    nick.wait_for("ID da sessão do codex:");
    nick.keep_screen("NS-85: campo do vínculo");
    nick.send(CODEX_SESSION);
    nick.send(ENTER);
    nick.wait_for_flat("Abrir mesmo assim? (s/N)");
    nick.keep_screen("NS-85: confirmação de vínculo recente");
    nick.send("s");
    nick.wait_for_panel(&format!("RESUMED {CODEX_SESSION}"));
    world.release_fake();
    nick.wait_for_flat("terminou.");
    assert!(read(&argv).contains("regras de permissão do nick (deny e ask)"));
    assert_eq!(engines(&world), ["codex"]);
    assert_eq!(world.agents()[0].0, CODEX_SESSION);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn each_project_runs_with_its_own_cwd_and_config() {
    let world = World::new();
    let a = world.project("alfa", &["JAIL_ENABLED=\"true\""]);
    let b = world.project("beta", &["JAIL_ENABLED=\"false\""]);
    for dir in [&a, &b] {
        world.register(dir);
        world.ticket(dir, "NS-1", "t");
    }
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "beta");
    open_agent(&mut nick, 3);
    nick.wait_for("O agente beta · Review · NS-1 terminou.");
    let env = read(&logs(&world).env);
    assert!(
        env.lines().any(|l| l == format!("PWD={}", b.display())),
        "{env}"
    );
    assert!(
        !logs(&world).jail.exists(),
        "the config of beta: no ai-jail"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_failing_check_shows_the_jail_error_and_opens_nothing() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\""]);
    // A PATH with the fake claude and the tools of the launcher, but no ai-jail at all.
    let min_bin = world.root.join("min_bin");
    fs::create_dir_all(&min_bin).unwrap();
    for tool in [
        "bash", "dirname", "basename", "uname", "mktemp", "rm", "cat", "env", "mkdir",
    ] {
        let found = std::process::Command::new("bash")
            .args(["-c", &format!("command -v {tool}")])
            .output()
            .unwrap();
        let path = String::from_utf8(found.stdout).unwrap();
        symlink(path.trim(), min_bin.join(tool)).unwrap();
    }
    symlink(common::fake_bin().join("claude"), min_bin.join("claude")).unwrap();
    let min_path = min_bin.display().to_string();
    let before = common::snapshot(&proj);
    let mut nick = spawn(&world, "", &[("PATH", &min_path)]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("Agente não aberto");
    assert_eq!(
        common::snapshot(&proj),
        before,
        "nothing written in the project"
    );
    nick.wait_for_flat("ai-jail não encontrado no PATH.");
    nick.wait_for_flat("Nada foi aberto.");
    nick.wait_for_flat(&format!("{}/.nick/nick.conf", proj.display()));
    assert_eq!(world.agents(), []);
    assert!(!logs(&world).claude.exists(), "claude never ran");
    nick.send(ENTER);
    nick.wait_for("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_config_removed_after_the_list_opened_is_refused() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    fs::remove_file(proj.join(".nick/nick.conf")).unwrap();
    nick.send("g");
    nick.wait_for("Projeto indisponível: [indisponível: sem .nick/nick.conf].");
    assert!(
        nick.flat_screen()
            .contains("O agente só abre com a pasta e o .nick/nick.conf no lugar."),
        "{}",
        nick.flat_screen()
    );
    assert!(!nick.screen().contains("Abrir agente"));
    assert_eq!(world.agents(), []);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the stages of the auto_scrum (NS-35): menu, form, editor and preview ----

/// The labels of the menu on the screen, in order (the types the check offered).
fn menu_labels(nick: &Nick) -> Vec<&'static str> {
    let screen = nick.screen();
    let mut found: Vec<(usize, &'static str)> = Vec::new();
    for (full, role, short) in TYPE_LABELS {
        let Some(label) = short else {
            continue;
        };
        if !screen.contains(&format!("Papel: {role}")) {
            continue;
        }
        for (row, line) in screen.lines().enumerate() {
            // The label alone on its row (one label is the start of another).
            let rest = line
                .find(label)
                .map(|at| line[at + label.len()..].trim_start_matches(' '));
            if rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['│', '┃'])) {
                found.push((row, full));
            }
        }
    }
    found.sort();
    found.into_iter().map(|(_, label)| label).collect()
}

#[test]
fn role_before_type_and_direct_development() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    nick.send("g");
    nick.wait_for("Qual papel você quer acionar?");
    nick.wait_for("> PO");
    nick.keep_screen("NS-88: papéis");
    nick.send(ENTER);
    nick.wait_for("> Criar ticket");
    nick.keep_screen("NS-88: tipos do PO");
    nick.send(ESC);
    nick.wait_for("> PO");
    nick.send(ESC);
    nick.wait_for("g abrir agente");
    assert!(open_menu(&mut nick));
    for role in ["> Tech Leader", "> Desenvolvimento"] {
        nick.send(DOWN);
        nick.wait_for(role);
    }
    nick.send(ENTER);
    nick.wait_for("Qual motor vai rodar o agente?");
    assert!(nick.screen().contains("Tipo: Desenvolvimento"));
    nick.send(ESC);
    nick.wait_for("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn the_menu_follows_jira_and_sentry_of_the_project() {
    for (lines, expected) in [
        (
            vec!["JAIL_ENABLED=\"false\""],
            vec![
                "PO - Criar ticket",
                "PO - Conversar para definir ticket",
                "Tech Leader - Criar plano",
                "Desenvolvimento",
                "Review",
            ],
        ),
        (
            vec![
                "JAIL_ENABLED=\"false\"",
                "JIRA_ENABLED=\"true\"",
                "SENTRY_ENABLED=\"true\"",
            ],
            vec![
                "PO - Criar ticket",
                "PO - Conversar para definir ticket",
                "PO - Criar ticket a partir do Jira",
                "PO - Criar ticket a partir do Sentry",
                "Tech Leader - Criar plano",
                "Tech Leader - Criar plano a partir do Jira",
                "Desenvolvimento",
                "Review",
            ],
        ),
    ] {
        let (world, _) = world_with(&lines);
        let mut nick = spawn(&world, "", &[]);
        open_tickets(&mut nick, "proj");
        assert!(open_menu(&mut nick));
        nick.wait_for("> PO");
        let roles = nick.screen();
        let rows = ["PO", "Tech Leader", "Desenvolvimento", "Review"].map(|role| {
            roles
                .lines()
                .position(|line| {
                    line.split('┃')
                        .nth(1)
                        .is_some_and(|text| text.trim_start_matches([' ', '>']).trim_end() == role)
                })
                .unwrap()
        });
        assert!(rows.windows(2).all(|w| w[0] < w[1]));
        nick.send(ENTER);
        nick.wait_for("> Criar ticket");
        let mut actual = menu_labels(&nick);
        nick.send(ESC);
        nick.wait_for("> PO");
        nick.send(DOWN);
        nick.wait_for("> Tech Leader");
        nick.send(ENTER);
        if expected.contains(&"Tech Leader - Criar plano a partir do Jira") {
            nick.wait_for("> Criar plano");
            actual.extend(menu_labels(&nick));
            nick.send(ESC);
            nick.wait_for("> Tech Leader");
        } else {
            nick.wait_for("Tipo: Tech Leader - Criar plano");
            actual.push("Tech Leader - Criar plano");
        }
        actual.extend(["Desenvolvimento", "Review"]);
        assert_eq!(actual, expected, "{lines:?}");
        nick.send(ESC);
        nick.wait_for("g abrir agente");
        nick.send("q");
        assert_eq!(nick.wait_exit(), Some(0));
    }
}

#[test]
fn a_po_discussion_goes_through_the_form_and_the_preview_with_the_prompt_last() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let before = common::snapshot(&proj);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "PO - Conversar para definir ticket");
    nick.wait_for("Assunto para discutir:");
    // NS-67: the subject is in the editor, and the text saved goes on to the preview with no
    // other Enter.
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.keep_screen("NS-67: o formulário do PO Conversar, com o assunto no editor");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.keep_screen("NS-67: o assunto salvo no editor leva direto à prévia");
    assert_eq!(
        common::snapshot(&proj),
        before,
        "the render writes nothing in the project"
    );
    let log = only_log(&world);
    let prompt = read(&log);
    // The two lines of the editor, whole, after the heading of the subject.
    assert!(
        prompt.contains(
            "ASSUNTO PARA DISCUTIR (ponto de partida, não é o pedido final)\n\
             Descrição do editor falso\ncom duas linhas.\n"
        ),
        "{prompt}"
    );
    // The bracketed paste: off while the editor ran on the normal terminal, on again after.
    let raw = nick.raw();
    let back = assert_in_order(
        &raw,
        0,
        &[
            PASTE_ON,
            PASTE_OFF,
            "Assunto para discutir — abrindo",
            PASTE_ON,
        ],
    );
    assert!(
        raw.rfind(PASTE_OFF).is_none_or(|off| off < back),
        "on after the editor: {raw:?}"
    );
    assert!(
        !raw.contains(MOUSE_ON),
        "no mouse outside the agent: {raw:?}"
    );
    let flat = nick.flat_screen();
    assert!(flat.contains(OFF_JAIL), "{flat}");
    assert!(
        flat.contains("Jail (ai-jail): desligada — o agente roda direto no seu shell."),
        "{flat}"
    );
    assert!(
        flat.contains(&format!("Salvo em {}", log.display())),
        "{flat}"
    );
    // The scroll: one row down, then back to the top.
    nick.wait_for("linhas 1–");
    nick.send(DOWN);
    nick.wait_for("linhas 2–");
    nick.send("\x1b[H");
    nick.wait_for("linhas 1–");
    nick.send("s");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    let argv = read(&logs(&world).claude);
    assert!(
        argv.ends_with(&format!("{}\n", prompt.trim_end_matches('\n'))),
        "the prompt is the last argument: {argv}"
    );
    assert!(!argv.contains("--permission-mode"), "{argv}");
    assert_eq!(world.agents()[0].1, "po");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-67: the PO from Jira with the link typed and its "Descrição extra" left as `extra` says
/// (None: the editor never opened; Some(mode): opened with that FAKE_EDITOR_MODE), the Enter on
/// the link, and the prompt of the preview.
fn po_jira_prompt(extra: Option<&str>) -> String {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\"", "JIRA_ENABLED=\"true\""]);
    let mode = extra.unwrap_or("");
    let mut nick = spawn(&world, "", &[("FAKE_EDITOR_MODE", mode)]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "PO - Criar ticket a partir do Jira");
    nick.wait_for("Link do ticket no Jira:");
    nick.wait_for("Descrição extra (opcional: editor vazio não envia nada):");
    nick.send("https://j/browse/NS-1");
    nick.wait_for("https://j/browse/NS-1");
    if extra.is_none() {
        nick.keep_screen("NS-67: o PO Jira com a Descrição extra no editor (opcional)");
    }
    if extra.is_some() {
        nick.send(TAB);
        nick.send(ENTER);
        nick.wait_for_raw("Descrição extra (opcional: editor vazio não envia nada) — abrindo");
        // Back in the form (the focus on the link again: the Enter below sends).
        nick.wait_for("Link do ticket no Jira:");
        if mode == "empty" {
            nick.wait_for("(vazio — Enter abre o editor)");
            nick.keep_screen("NS-67: o editor vazio no opcional: sem mensagem, foco no link");
        } else {
            nick.wait_for("Descrição do editor falso (2 linhas; Enter edita)");
            nick.keep_screen("NS-67: o texto do editor na Descrição extra");
        }
    }
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    let flat = nick.flat_screen();
    assert!(!flat.contains("obrigatório"), "no message: {flat}");
    let prompt = read(&only_log(&world));
    nick.send("n");
    nick.wait_for_flat("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    prompt
}

/// NS-67: the optional "Descrição extra" in the editor: skipped (the editor never opened) or
/// left empty in the editor, nothing is sent and the prompt has it empty, as the script with the
/// optional skipped; a text of the editor reaches the prompt whole.
#[test]
fn the_extra_description_of_po_jira_is_in_the_editor_and_optional() {
    let empty = "Descrição extra (opcional, complementa o ticket buscado): \n";
    let skipped = po_jira_prompt(None);
    assert!(skipped.contains(empty), "{skipped}");
    assert!(skipped.contains("https://j/browse/NS-1"), "{skipped}");
    let blank = po_jira_prompt(Some("empty"));
    assert_eq!(blank, skipped, "the editor left empty: the same prompt");
    let written = po_jira_prompt(Some("text"));
    assert!(
        written.contains(
            "Descrição extra (opcional, complementa o ticket buscado): \
             Descrição do editor falso\ncom duas linhas.\n"
        ),
        "{written}"
    );
}

#[test]
fn the_development_stage_opens_in_auto_mode() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 2);
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    let argv = read(&logs(&world).claude);
    assert!(argv.contains("--permission-mode\nauto\n"), "{argv}");
    let prompt = read(&only_log(&world));
    assert!(prompt.contains(".nick/docs/NS-1/plan.md"), "{prompt}");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn cancelling_on_the_preview_launches_nothing_and_keeps_the_log() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "Review");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("n");
    let log = only_log(&world);
    wait_flat(
        &nick,
        &format!(
            "Cancelado. O prompt gerado continua salvo em: {}",
            log.display()
        ),
    );
    assert!(nick.screen().contains("g abrir agente"), "back on the list");
    assert_eq!(world.agents(), []);
    assert!(!logs(&world).claude.exists(), "claude never ran");
    assert!(log.is_file(), "the log stays");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn the_long_text_comes_from_the_editor_with_the_tui_back_whole() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let editor_log = world.root.join("editor.log");
    let editor_log_s = editor_log.display().to_string();
    let mut nick = spawn(&world, "", &[("FAKE_EDITOR_LOG", &editor_log_s)]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "PO - Criar ticket");
    nick.send("Título do pedido PTY");
    nick.send(TAB);
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.send(ENTER);
    nick.wait_for("Descrição do editor falso (2 linhas; Enter edita)");
    assert!(nick.on_alternate_screen(), "the TUI is back");
    assert!(
        nick.screen().contains("Tipo: PO - Criar ticket"),
        "the form is back"
    );
    assert!(
        nick.raw().contains("Descrição do pedido — abrindo "),
        "the line of read_via_editor before the editor"
    );
    let used = read(&editor_log);
    assert_eq!(used.lines().count(), 1, "{used}");
    assert!(
        !Path::new(used.trim()).exists(),
        "the temporary file is gone: {used}"
    );
    // The focus went back to the title: Enter builds the prompt with the text of the editor.
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    let prompt = read(&only_log(&world));
    assert!(
        prompt.contains("Descrição do editor falso\ncom duas linhas.\n"),
        "{prompt}"
    );
    nick.send(ESC);
    nick.wait_for("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn an_empty_editor_leaves_the_field_empty_with_the_message() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[("FAKE_EDITOR_MODE", "empty")]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "Tech Leader - Criar plano");
    nick.send(TAB);
    nick.send("Título");
    nick.send(TAB);
    nick.send(ENTER);
    nick.wait_for("Esse campo é obrigatório, tente de novo.");
    assert!(nick.on_alternate_screen(), "the TUI is back");
    assert!(nick.screen().contains("(vazio — Enter abre o editor)"));
    assert!(prompt_files(&world).is_empty(), "no render");
    nick.send(ESC);
    nick.wait_for("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn ctrl_c_in_the_editor_only_interrupts_the_editor() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[("FAKE_EDITOR_MODE", "wait")]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "PO - Criar ticket");
    nick.send(TAB);
    nick.send(ENTER);
    nick.wait_for("EDITOR-PRONTO");
    nick.send("\x03");
    wait_flat(&nick, "ele foi interrompido.");
    assert!(nick.on_alternate_screen(), "the TUI is back");
    assert!(
        nick.screen().contains("Tipo: PO - Criar ticket"),
        "the form stays"
    );
    nick.send(ESC);
    nick.wait_for("g abrir agente");
    // Back in raw mode, Ctrl+C is a key again and quits.
    nick.send("\x03");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
}

// ---- the terminal of the agent ----

#[test]
fn a_copy_of_the_agent_reaches_the_outer_terminal() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "osc52", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("terminou.");
    assert!(
        nick.raw().contains("\x1b]52;c;b2zDoQ==\x07"),
        "{:?}",
        nick.raw()
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_paste_reaches_claude_with_a_single_end_marker() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "paste", &[("FAKE_HOLD", &world.hold_path())]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    // The outer terminal pastes "x ESC" (its own brackets around it): the ESC inside the paste
    // must not reach claude, so the pasted text can't close the bracket early.
    nick.send("\x1b[200~x\x1b\x1b[201~");
    nick.wait_for("GOT 1b 5b 32 30 30 7e 78 1b 5b 32 30 31 7e");
    world.release_fake();
    nick.wait_for("terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_flood_ends_and_the_list_comes_back() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "flood", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_resize_reaches_claude_below_the_header() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "winsize", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    // The panel beside the list (NS-34): 100 - 40 columns less the 2 of its border (NS-37),
    // and 30 rows less the 2 of the border, the header (two rows: the warning out of the jail
    // wraps at 58 columns), the status and the help (three rows since the NS-54, two before: the
    // ones the longest help needs, whatever the focus; review NS-34, P1): 30 - 2 - 2 - 1 - 3.
    nick.wait_for("SIZE 22 58");
    // At 120 columns the list takes 40 and the header fits in one row: 40 - 2 - 1 - 1 - 3.
    nick.resize(40, 120);
    nick.wait_for("SIZE 33 78");
    // Ctrl+C goes to the program (cooked in this mode: it ends it).
    nick.send("\x03");
    nick.wait_for("O agente proj · PO · NS-1 terminou");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- leaving: signals and panic ----

fn assert_signal_ends_the_agent(signal: Signal, code: u32) {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    let pids = pids(&world);
    assert_eq!(pids.len(), 2);
    assert!(pids.iter().all(|p| alive(*p)), "control: both alive");
    kill(Pid::from_raw(nick.pid()), signal).unwrap();
    assert_eq!(nick.wait_exit(), Some(code), "{signal}");
    assert_restored_at_the_end(&nick.raw());
    for pid in pids {
        wait_dead(&nick, pid);
    }
    let agents = world.agents();
    assert_eq!(agents[0].3, "stopped", "{signal}");
    assert!(
        !world
            .agents_dir()
            .join(format!("{}.lock", agents[0].0))
            .exists()
    );
}

#[test]
fn sigterm_ends_the_agent_group_and_exits_with_143() {
    assert_signal_ends_the_agent(Signal::SIGTERM, 143);
}

#[test]
fn sighup_ends_the_agent_group_and_exits_with_129() {
    assert_signal_ends_the_agent(Signal::SIGHUP, 129);
}

#[test]
fn sigterm_without_an_agent_restores_and_exits_with_143() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
    assert_restored_at_the_end(&nick.raw());
}

#[test]
fn a_panic_with_an_agent_open_ends_its_group_and_exits_with_101() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[("NICK_TEST_PANIC", "agent")]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    let pids = pids(&world);
    assert_eq!(nick.wait_exit(), Some(101));
    let raw = nick.raw();
    let off = raw.rfind(ALT_OFF).expect("restored");
    let message = raw
        .find("NICK_TEST_PANIC: panic de teste com um agente aberto")
        .unwrap_or_else(|| panic!("the panic message: {raw:?}"));
    assert!(off < message, "restored before the message");
    for pid in pids {
        wait_dead(&nick, pid);
    }
    // The database is not touched: the next opening ends the agent.
    assert_eq!(world.agents()[0].3, "active");
    let mut again = world.spawn(&world.root, &[]);
    again.wait_for(" Navegação ");
    assert_eq!(world.agents()[0].3, "stopped");
    again.send("q");
    assert_eq!(again.wait_exit(), Some(0));
}

// ---- the cleanup when the nick opens ----

#[test]
fn an_active_agent_without_its_lock_is_ended_when_the_nick_opens() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.active_agent(&proj, "NS-1", "morto");
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    assert_eq!(world.agents()[0].3, "stopped");
    assert!(!world.agents_dir().join("morto.lock").exists());
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn an_agent_whose_lock_another_nick_holds_stays_active() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.active_agent(&proj, "NS-1", "vivo");
    nick::paths::create_state_dir(&world.agents_dir()).unwrap();
    let lock = fs::File::create(world.agents_dir().join("vivo.lock")).unwrap();
    lock.lock().unwrap();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(world.agents()[0].3, "active");
    drop(lock);
    // Control: with the lock free, the next opening ends it.
    let mut again = world.spawn(&world.root, &[]);
    again.wait_for(" Navegação ");
    assert_eq!(world.agents()[0].3, "stopped");
    again.send("q");
    assert_eq!(again.wait_exit(), Some(0));
}

// ---- several agents side by side (NS-34) ----

/// The reserved shortcut by default, Ctrl+\ (0x1c in the PTY).
const SHORTCUT: &str = "\x1c";

/// A world with the projects `alfa` (in the jail) and `beta` (out of it), each with the
/// ticket NS-1, and a directory for the logs of each fake claude by project.
fn world_two() -> World {
    let world = World::new();
    let alfa = world.project("alfa", &["JAIL_ENABLED=\"true\""]);
    let beta = world.project("beta", &["JAIL_ENABLED=\"false\""]);
    for dir in [&alfa, &beta] {
        world.register(dir);
        world.ticket(dir, "NS-1", "Primeiro");
    }
    fs::create_dir_all(world.root.join("logs")).unwrap();
    world
}

/// Runs the nick of `world_two` with the fakes in the mode `sleep` (changed by project in
/// `extra`, FAKE_CLAUDE_MODE_<project>), their logs by project and `extra`.
fn spawn_two(world: &World, extra: &[(&str, &str)]) -> Nick {
    let logs = world.root.join("logs").display().to_string();
    let mut all = vec![("FAKE_CLAUDE_LOG_DIR", logs.as_str())];
    all.extend_from_slice(extra);
    spawn(world, "sleep", &all)
}

/// Waits until `text` is on the screen read as one line (a wrapped help line reads whole).
fn wait_flat(nick: &Nick, text: &str) {
    nick.wait_until(&format!("{text:?} on the screen"), || {
        nick.flat_screen().contains(text)
    });
}

/// Opens `alfa · Tech Leader · NS-1` (in the jail), back to the list by the shortcut, then
/// `beta · Dev · NS-1` (out of it), shown with the focus on its terminal; both READY.
fn open_both(nick: &mut Nick) {
    open_tickets(nick, "alfa");
    open_agent(nick, 1);
    nick.wait_for_panel("alfa · Tech Leader · NS-1 · Primeiro · na jail");
    nick.wait_for_panel("READY");
    open_beta(nick, 1);
    nick.wait_for_panel("READY");
}

/// With an agent open on the tickets of alfa, focused: back to the list, the projects, and the
/// agent of beta (`running` agents in the end).
fn open_beta(nick: &mut Nick, running: usize) {
    nick.send(SHORTCUT);
    wait_flat(nick, &format!("v agentes ativos ({running})"));
    open_tickets(nick, "beta");
    open_agent(nick, 2);
    nick.wait_for_panel(&format!("beta · Dev · NS-1 · Primeiro · {OFF_JAIL}"));
}

fn lock_of(world: &World, session_id: &str) -> PathBuf {
    world.agents_dir().join(format!("{session_id}.lock"))
}

#[test]
fn two_agents_of_two_projects_run_at_once_each_with_its_cwd_and_config() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[]);
    open_both(&mut nick);
    let pids = pids(&world);
    assert_eq!(pids.len(), 4, "two fakes and their sleeps");
    assert!(pids.iter().all(|p| alive(*p)), "both alive at once");
    for (project, name) in [
        ("alfa", "alfa · Tech Leader · NS-1"),
        ("beta", "beta · Dev · NS-1"),
    ] {
        let env = read(&world.root.join(format!("logs/{project}.env")));
        let pwd = format!("PWD={}", world.root.join(project).display());
        assert!(env.lines().any(|l| l == pwd), "{project}: {env}");
        let argv = read(&world.root.join(format!("logs/{project}.argv")));
        assert!(argv.contains(&format!("--name\n{name}\n")), "{argv}");
    }
    // Only alfa goes through the ai-jail (its config), beta runs out of it.
    let jail = read(&logs(&world).jail);
    assert!(jail.contains("alfa · Tech Leader · NS-1"), "{jail}");
    assert!(!jail.contains("beta"), "{jail}");
    let agents = world.agents();
    assert_eq!(agents.len(), 2);
    assert!(agents.iter().all(|a| a.3 == "active"));
    assert!(agents.iter().all(|a| lock_of(&world, &a.0).exists()));
    // The filter of the active agents (NS-38; before, the view) lists both, [FORA DA JAIL]
    // only on beta.
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (2)");
    nick.send("v");
    nick.wait_for("(só ativos)");
    nick.wait_for("Dev  ● vivo  [FORA DA JAIL]");
    // Only the tree: on the rows of the left, inside its border (NS-37).
    let rows = nick.tree_rows();
    let alfa = rows
        .iter()
        .find(|row| row.contains("Tech Leader  ● vivo"))
        .unwrap_or_else(|| panic!("alfa on the tree:\n{}", nick.screen()));
    assert!(!alfa.contains("FORA DA JAIL"), "{alfa}");
    let _ = PANEL_COL;
    nick.send("q");
    nick.wait_for("Há 2 agentes ativos (alfa, beta). Encerrar todos e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn the_shortcut_toggles_the_focus_and_never_reaches_claude() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", "2"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.wait_for("Ctrl+\\ voltar à lista");
    // On the list, q is the list's: it asks to quit, and claude gets nothing.
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (1)");
    nick.send("q");
    nick.wait_for("Há 1 agente ativo (proj). Encerrar e sair? (s/N)");
    nick.send("n");
    nick.wait_until("the confirmation closed", || {
        !nick.screen().contains("Há 1 agente")
    });
    // On the terminal, q is claude's; the shortcut, both ways, never reaches it.
    nick.send(SHORTCUT);
    nick.wait_for("Ctrl+\\ voltar à lista");
    nick.send("q");
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (1)");
    nick.send(SHORTCUT);
    nick.wait_for("Ctrl+\\ voltar à lista");
    nick.send("z");
    nick.wait_for("GOT 71 7a");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_hidden_agent_whose_text_changed_is_marked_until_it_is_shown() {
    let world = world_two();
    let trigger = world.root.join("trigger");
    let trigger_text = trigger.display().to_string();
    let mut nick = spawn_two(
        &world,
        &[
            ("FAKE_CLAUDE_MODE_alfa", "trigger"),
            ("FAKE_CLAUDE_TRIGGER", trigger_text.as_str()),
        ],
    );
    open_both(&mut nick);
    // alfa is hidden. A redraw of the same text (another color) does not mark it.
    fs::write(world.root.join("trigger.1"), "").unwrap();
    nick.wait_until("the redraw of alfa", || {
        world.root.join("trigger.1.done").exists()
    });
    std::thread::sleep(std::time::Duration::from_millis(500));
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (2)");
    assert!(
        !nick.flat_screen().contains("saída nova"),
        "{}",
        nick.screen()
    );
    // The branch of alfa closed (the selection goes over its agent on the way: being shown,
    // it is seen, and it is hidden again once the selection leaves it).
    nick.select("alfa");
    nick.send(LEFT);
    nick.wait_for("▸ ■ alfa");
    assert!(!nick.screen().contains("saída nova"), "{}", nick.screen());
    // New text marks it: on its closed project (NS-38: the mark goes up) and on the help.
    fs::write(world.root.join("trigger.2"), "").unwrap();
    nick.wait_for("▸ ■ alfa  ● saída nova");
    wait_flat(&nick, "v agentes ativos (2, 1 com saída nova)");
    // With the filter of the active agents, on its node, whole: in the place of `● vivo` (review
    // of the NS-38, P1).
    nick.send("v");
    nick.wait_for("(só ativos)");
    nick.wait_for("Tech Leader  ● saída nova");
    wait_flat(&nick, "v mostrar tudo (2, 1 com saída nova)");
    // Shown, it is seen: the mark goes.
    // The agent row, marked or not once shown (NS-45: the ticket row has `[Tech Leader]` now,
    // advanced by the opening).
    nick.select("Tech Leader  ●");
    nick.wait_for_panel("alfa · Tech Leader · NS-1 · Primeiro · na jail");
    nick.wait_for_panel("NOVO");
    nick.wait_until("the mark gone", || !nick.screen().contains("saída nova"));
    nick.send("q");
    nick.wait_for("Encerrar todos e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Review NS-34, P1: toggling the focus does not change the size of the terminals, so a hidden
/// claude gets no SIGWINCH (which redraws it and marks it with no new output).
#[test]
fn toggling_the_focus_neither_resizes_nor_marks_a_hidden_agent() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[("FAKE_CLAUDE_MODE_alfa", "winsize")]);
    open_tickets(&mut nick, "alfa");
    open_agent(&mut nick, 1);
    nick.wait_for_panel("SIZE");
    open_beta(&mut nick, 1);
    nick.wait_for_panel("READY");
    for _ in 0..3 {
        nick.send(SHORTCUT);
        wait_flat(&nick, "v agentes ativos (2)");
        nick.send(SHORTCUT);
        nick.wait_for("Ctrl+\\ voltar à lista");
    }
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (2)");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !nick.flat_screen().contains("saída nova"),
        "{}",
        nick.screen()
    );
    // Shown by selecting its node on the tree (NS-38).
    nick.select("Tech Leader");
    nick.wait_for_panel("alfa · Tech Leader · NS-1 · Primeiro · na jail");
    let panel = nick.panel();
    assert_eq!(
        panel.matches("SIZE").count(),
        1,
        "a single size, never resized: {panel}"
    );
    nick.send("q");
    nick.wait_for("Encerrar todos e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The symbol at `row`, `col` of the screen and whether it is cyan (`ui::FOCUS_COLOR`, the
/// border of the focused panel: SGR 36).
fn border_at(nick: &Nick, row: u16, col: u16) -> (String, bool) {
    let (symbol, color) = nick.cell(row, col);
    (symbol, color == vt100::Color::Idx(6))
}

/// Waits until the focused panel is the agent's (`on_terminal`) or the list's: its corner is
/// `┏` and cyan, the other one `┌` and without a color (NS-37).
fn wait_for_focus_border(nick: &Nick, on_terminal: bool) {
    let (focused, other) = if on_terminal {
        (common::PANEL_COL, 0)
    } else {
        (0, common::PANEL_COL)
    };
    nick.wait_until(&format!("the thick border on column {focused}"), || {
        border_at(nick, 0, focused) == ("┏".into(), true)
            && border_at(nick, 0, other) == ("┌".into(), false)
    });
}

/// NS-37: the shortcut moves the thick cyan border between the list and the panel at once.
#[test]
fn toggling_the_focus_moves_the_thick_border_at_once() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    // Without an agent too, the tree has the focus and the thick border (NS-38, decision 1;
    // before, the plain border of the NS-37).
    assert_eq!(border_at(&nick, 0, 0), ("┏".into(), true));
    assert_eq!(border_at(&nick, 0, PANEL_COL), ("┌".into(), false));
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    wait_for_focus_border(&nick, true);
    // The panel reads only the inside of the border: the header wrapped at 58 columns whole,
    // and no piece of the border (its top, its bottom or a side).
    let panel = nick.panel();
    assert!(
        panel.contains("FORA DA JAIL: o agente roda direto no seu shell."),
        "{panel}"
    );
    assert!(
        !panel.contains(['┏', '┓', '┗', '┛', '━', '┃', '│']),
        "{panel}"
    );
    nick.keep_screen("NS-37: foco no terminal");
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, false);
    nick.keep_screen("NS-37: foco na lista");
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, true);
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, false);
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-46: an open dialog takes the focus border (the one `┏` on the screen, cyan: going out has
/// a way back) from the list and the panel, and gives it back to the list when it closes.
#[test]
fn a_dialog_takes_the_focus_border_and_gives_it_back() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    wait_for_focus_border(&nick, true);
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, false);
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.wait_until("the list and the panel without the focus", || {
        border_at(&nick, 0, 0) == ("┌".into(), false)
            && border_at(&nick, 0, PANEL_COL) == ("┌".into(), false)
    });
    let corners = nick.cells_of("┏");
    assert_eq!(corners.len(), 1, "{}", nick.screen());
    let (row, col, color) = corners[0];
    assert_eq!(color, vt100::Color::Idx(6), "cyan");
    // The top of the box of the dialog, above its question.
    let (question, _) = nick
        .screen()
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("Encerrar e sair?"))
        .expect("the question");
    assert!(usize::from(row) < question, "{}", nick.screen());
    assert_eq!(border_at(&nick, row + 1, col), ("┃".into(), true));
    nick.keep_screen("NS-46: diálogo comum (ciano)");
    // Anything but `s` cancels: the list has the focus border again.
    nick.send("n");
    wait_for_focus_border(&nick, false);
    assert_eq!(nick.cells_of("┏").len(), 1, "only the list's");
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-37 (review, N2): `Nick::panel` cuts only the border of the panel. A rule and a box row the
/// program draws across its whole width (as the real claude does) stay whole, ends included.
#[test]
fn the_panel_keeps_the_rules_the_program_draws_up_to_the_border() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "rules", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    // The terminal of the agent: 100 - 40 columns less the 2 of the border.
    let width = usize::from(common::COLS - PANEL_COL - 2);
    let rule = "─".repeat(width);
    let boxed = format!("│{:<1$}│", "caixa", width - 2);
    let panel = nick.panel();
    assert!(panel.contains(&rule), "the rule whole:\n{panel}");
    assert!(panel.contains(&boxed), "the box row whole:\n{panel}");
    // And nothing of the border of the panel itself.
    assert!(!panel.contains(['┃', '┏', '┓', '┗', '┛', '━']), "{panel}");
    // Back to the list, so the q is the nick's and not the program's.
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, false);
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn only_the_copy_of_the_shown_agent_reaches_the_outer_terminal() {
    const COPY: &str = "\x1b]52;c;b2zDoQ==\x07";
    let world = world_two();
    let trigger = world.root.join("trigger");
    let trigger_text = trigger.display().to_string();
    let mut nick = spawn_two(
        &world,
        &[
            ("FAKE_CLAUDE_MODE_alfa", "osc52_on_trigger"),
            ("FAKE_CLAUDE_TRIGGER", trigger_text.as_str()),
        ],
    );
    open_both(&mut nick);
    // alfa, hidden, copies: dropped.
    fs::write(world.root.join("trigger.1"), "").unwrap();
    nick.wait_until("the copy of alfa", || {
        world.root.join("trigger.1.done").exists()
    });
    std::thread::sleep(std::time::Duration::from_millis(500));
    nick.send(SHORTCUT);
    // The text of alfa changed (COPIADO 1): it is marked.
    wait_flat(&nick, "v agentes ativos (2, 1 com saída nova)");
    nick.select("Tech Leader");
    nick.wait_for_panel("COPIADO 1");
    assert!(
        !nick.raw().contains(COPY),
        "the copy of a hidden agent was forwarded"
    );
    // Control: shown, its copy goes to the outer terminal.
    fs::write(world.root.join("trigger.2"), "").unwrap();
    nick.wait_for_panel("COPIADO 2");
    nick.wait_for_raw(COPY);
    nick.send("q");
    nick.wait_for("Encerrar todos e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_shortcut_saved_in_the_settings_works_right_away_and_at_the_next_opening() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", "1"),
        ],
    );
    nick.wait_for(" Navegação ");
    nick.send("c");
    nick.wait_for_tree("Atalho para alternar entre a lista e o terminal: Ctrl+\\ (padrão)");
    nick.send("t");
    nick.wait_for("Aperte a tecla do novo atalho. Esc cancela.");
    nick.send("\x1d");
    nick.wait_for("Aperte Ctrl+] de novo para confirmar.");
    assert_eq!(
        world.setting("reserved_shortcut"),
        None,
        "once is not saved"
    );
    nick.send("\x1d");
    nick.wait_for("Atalho salvo: Ctrl+].");
    assert_eq!(
        world.setting("reserved_shortcut").as_deref(),
        Some("ctrl+]")
    );
    nick.wait_for_tree("Atalho para alternar entre a lista e o terminal: Ctrl+]");
    assert!(!nick.screen().contains("(padrão)"));
    // Right away: Ctrl+] toggles, and Ctrl+\ goes to claude.
    nick.send(ESC);
    nick.wait_for("c configurações");
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.wait_for("Ctrl+] voltar à lista");
    nick.send("\x1d");
    wait_flat(&nick, "v agentes ativos (1)");
    nick.send("\x1d");
    nick.wait_for("Ctrl+] voltar à lista");
    nick.send(SHORTCUT);
    nick.wait_for("GOT 1c");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    // At the next opening, from the database; p goes back to the default.
    let mut again = world.spawn(&world.root, &[]);
    again.wait_for(" Navegação ");
    again.send("c");
    again.wait_for_tree("Atalho para alternar entre a lista e o terminal: Ctrl+]");
    assert!(!again.screen().contains("(padrão)"));
    again.send("p");
    again.wait_for("Atalho de volta ao padrão: Ctrl+\\.");
    again.wait_for("Ctrl+\\ (padrão)");
    assert_eq!(world.setting("reserved_shortcut"), None);
    again.send("q");
    assert_eq!(again.wait_exit(), Some(0));
}

#[test]
fn the_capture_refuses_enter_and_ctrl_c_without_saving_nor_quitting() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    nick.send("c");
    nick.wait_for("(padrão)");
    nick.send("t");
    nick.wait_for("Aperte a tecla do novo atalho.");
    nick.send(ENTER);
    nick.wait_for("O claude precisa dessa tecla (Enter). Escolha outra.");
    nick.send("\x03");
    nick.wait_for("O claude precisa dessa tecla (Ctrl+C). Escolha outra.");
    assert!(
        nick.screen().contains("Aperte a tecla do novo atalho."),
        "still capturing"
    );
    assert_eq!(world.setting("reserved_shortcut"), None);
    nick.send(ESC);
    nick.wait_for("t trocar");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(world.setting("reserved_shortcut"), None);
}

#[test]
fn an_agent_ended_from_the_view_dies_alone() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[]);
    open_both(&mut nick);
    let pids = pids(&world);
    let (alfa, beta) = (&pids[..2], &pids[2..]);
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (2)");
    // `x` on the node of the agent (NS-38; before, on the view).
    nick.select("Tech Leader");
    nick.wait_for_panel("alfa · Tech Leader · NS-1 · Primeiro · na jail");
    // n: nothing changes.
    nick.send("x");
    nick.wait_for("Encerrar o agente alfa · Tech Leader · NS-1? (s/N)");
    nick.send("n");
    nick.wait_until("the confirmation closed", || {
        !nick.screen().contains("Encerrar o agente")
    });
    assert!(pids.iter().all(|p| alive(*p)));
    assert!(world.agents().iter().all(|a| a.3 == "active"));
    // s: the group of alfa dies, its row ends, its lock goes; beta goes on.
    nick.send("x");
    nick.wait_for("Encerrar o agente alfa");
    nick.send("s");
    nick.wait_for("O agente alfa · Tech Leader · NS-1 foi encerrado.");
    for pid in alfa {
        wait_dead(&nick, *pid);
    }
    assert!(beta.iter().all(|p| alive(*p)), "beta goes on");
    let agents = world.agents();
    assert_eq!(
        (agents[0].3.as_str(), agents[1].3.as_str()),
        ("stopped", "active")
    );
    assert!(!lock_of(&world, &agents[0].0).exists());
    assert!(lock_of(&world, &agents[1].0).exists());
    // The ended one stays on its node (decision 10 of NS-38); beta is shown when selected.
    nick.wait_for("Tech Leader  parado");
    nick.select("Dev  ● vivo");
    nick.wait_for_panel("beta · Dev · NS-1");
    nick.send("q");
    nick.wait_for("Há 1 agente ativo (beta). Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
    for pid in beta {
        wait_dead(&nick, *pid);
    }
}

#[test]
fn quitting_with_two_agents_asks_and_ends_both() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[]);
    open_both(&mut nick);
    let pids = pids(&world);
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (2)");
    nick.send("q");
    nick.wait_for("Há 2 agentes ativos (alfa, beta). Encerrar todos e sair? (s/N)");
    nick.send("n");
    nick.wait_until("the confirmation closed", || {
        !nick.screen().contains("Há 2 agentes")
    });
    assert!(pids.iter().all(|p| alive(*p)), "n changes nothing");
    assert!(world.agents().iter().all(|a| a.3 == "active"));
    nick.send("q");
    nick.wait_for("Encerrar todos e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
    for pid in pids {
        wait_dead(&nick, pid);
    }
    let agents = world.agents();
    assert!(agents.iter().all(|a| a.3 == "stopped"), "{agents:?}");
    assert!(agents.iter().all(|a| !lock_of(&world, &a.0).exists()));
}

/// Review NS-34, N3: an error of the database while ending the agents on the way out is
/// printed after the terminal is restored; the locks go anyway.
#[test]
fn an_error_of_the_database_on_the_way_out_is_printed_after_the_restore() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[]);
    open_both(&mut nick);
    nick::db::Db::open(&world.db_path())
        .unwrap()
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail BEFORE UPDATE ON agents \
             BEGIN SELECT RAISE(ABORT, 'falha de teste'); END;",
        )
        .unwrap();
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (2)");
    nick.send("q");
    nick.wait_for("Encerrar todos e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
    let raw = nick.raw();
    let off = raw.rfind(ALT_OFF).expect("restored");
    let message = raw.rfind("falha de teste").expect("the error is printed");
    assert!(off < message, "after the restore: {raw:?}");
    let agents = world.agents();
    assert!(agents.iter().all(|a| !lock_of(&world, &a.0).exists()));
}

#[test]
fn sigterm_with_two_agents_ends_both_and_exits_with_143() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[]);
    open_both(&mut nick);
    let pids = pids(&world);
    assert_eq!(pids.len(), 4);
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
    assert_restored_at_the_end(&nick.raw());
    for pid in pids {
        wait_dead(&nick, pid);
    }
    let agents = world.agents();
    assert!(agents.iter().all(|a| a.3 == "stopped"), "{agents:?}");
    assert!(agents.iter().all(|a| !lock_of(&world, &a.0).exists()));
}

#[test]
fn a_panic_with_two_agents_ends_both_groups_and_exits_with_101() {
    let world = world_two();
    let mut nick = spawn_two(&world, &[("NICK_TEST_PANIC", "second_agent")]);
    open_tickets(&mut nick, "alfa");
    open_agent(&mut nick, 1);
    nick.wait_for_panel("READY");
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (1)");
    open_tickets(&mut nick, "beta");
    open_agent(&mut nick, 2);
    nick.wait_until("both fakes started", || pids(&world).len() == 4);
    let pids = pids(&world);
    assert_eq!(nick.wait_exit(), Some(101));
    assert!(
        nick.raw()
            .contains("NICK_TEST_PANIC: panic de teste com um agente aberto"),
        "{:?}",
        nick.raw()
    );
    for pid in pids {
        wait_dead(&nick, pid);
    }
}

#[test]
fn a_hidden_agent_that_floods_does_not_block_the_shown_one() {
    let world = world_two();
    let trigger = world.root.join("trigger");
    let trigger_text = trigger.display().to_string();
    let mut nick = spawn_two(
        &world,
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_MODE_alfa", "flood_on_trigger"),
            ("FAKE_CLAUDE_MODE_beta", "echo"),
            ("FAKE_CLAUDE_READ_BYTES", "2"),
            ("FAKE_CLAUDE_TRIGGER", trigger_text.as_str()),
        ],
    );
    open_both(&mut nick);
    // alfa, hidden, writes ~1 MB that nobody looks at, while beta answers.
    fs::write(world.root.join("trigger.1"), "").unwrap();
    nick.send("a");
    nick.wait_for("O agente alfa · Tech Leader · NS-1 terminou.");
    nick.send("b");
    nick.wait_for_panel("GOT 61 62");
    assert!(!nick.panel().contains("xxx"), "{}", nick.panel());
    world.release_fake();
    nick.wait_for("O agente beta · Dev · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- structure: only the launcher runs the command of an agent (NS-81) ----

/// Every .rs file under src/, with its text.
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push((
                    path.display().to_string(),
                    fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    out
}

/// Whether `name` is a file of src/claude/ (NS-81: the only place of the flags of claude).
fn in_claude(name: &str) -> bool {
    Path::new(name)
        .parent()
        .is_some_and(|dir| dir.ends_with("src/claude"))
}

/// Whether `name` is a file of src/codex/ (NS-70: the only place of the flags of codex, the pair
/// of `in_claude`).
fn in_codex(name: &str) -> bool {
    Path::new(name)
        .parent()
        .is_some_and(|dir| dir.ends_with("src/codex"))
}

/// The path of `name` under src/ (`launcher/mod.rs`, `editor.rs`).
fn src_file(name: &str) -> &str {
    name.rsplit("src/").next().unwrap_or(name)
}

/// `source` without its `#[cfg(test)]` modules other than `tests` (the `test_support` of
/// agents.rs, db/mod.rs and jail/mod.rs, run by the tests only), by their braces.
fn without_test_modules(source: &str) -> String {
    let mut out = String::new();
    let mut rest = source;
    while let Some(at) = rest.find("#[cfg(test)]\npub(crate) mod test_support {") {
        out.push_str(&rest[..at]);
        let body = &rest[at..];
        let open = body.find('{').unwrap();
        let mut depth = 0;
        let mut end = body.len();
        for (i, c) in body[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &body[end..];
    }
    out.push_str(rest);
    out
}

/// The only program the nick runs with a shell, one call: the editor of the prompt (editor.rs),
/// by `sh -c`, as git does (NS-83). Until the NS-82 (R6) bin/nick-init was run by bash too
/// (init.rs, gone with it), and until the NS-83 (R7) the editor was run by bash. A second call of
/// sh is a violation, and so is any call of bash.
const SHELL_RUNS: [&str; 1] = ["editor.rs"];

/// What a file of src/ (its path under src/, `file`, and its production code, `code`) does
/// against the rule of the NS-81 (plan 3.9): only src/launcher/ builds the command of an agent,
/// with a single `CommandBuilder::new`, of the program of the prepared command
/// (`command.program`: never named in the code, and with no default); no `Command::new`/`CommandBuilder::new` of claude or ai-jail; no `sh` but the one of
/// `SHELL_RUNS` and no `bash` at all (NS-83); no other `Command::new` (src/jail/ has its own rule,
/// `jail_launch_violations`) and no `.exec(`. Returns (the `CommandBuilder::new`, the
/// `Command::new("sh")`, the violations).
fn agent_command_violations(file: &str, code: &str) -> (usize, usize, Vec<String>) {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut violations = Vec::new();
    let builders: Vec<&str> = compact
        .match_indices("CommandBuilder::new(")
        .map(|(at, _)| &compact[at + "CommandBuilder::new(".len()..])
        .collect();
    for arg in &builders {
        if file != "launcher/mod.rs" {
            violations.push("CommandBuilder::new out of src/launcher/".to_string());
        } else if !arg.starts_with("command.program)") {
            violations.push("a CommandBuilder::new not of the prepared argv".to_string());
        }
    }
    let mut sh = 0;
    let runs = compact.replace("CommandBuilder::new(", "");
    let mut headless = 0;
    for (at, _) in runs.match_indices("Command::new(") {
        let arg = &runs[at + "Command::new(".len()..];
        if arg.starts_with("\"sh\"") && SHELL_RUNS.contains(&file) {
            sh += 1;
        } else if file == "launcher/mod.rs" && arg.starts_with("command.program)") {
            // NS-105 (decision of the analyst): `headless_command`, the sibling of `pty_command`
            // for a run without interaction of the repetition, of the prepared argv too; one.
            headless += 1;
            if headless > 1 {
                violations.push("a second Command::new of the prepared argv".to_string());
            }
        } else {
            violations.push(format!("Command::new of {}", &arg[..arg.len().min(12)]));
        }
    }
    if compact.contains(".exec(") {
        violations.push(".exec(".to_string());
    }
    (builders.len(), sh, violations)
}

/// The violations of the launch rule in src/codex/mod.rs (NS-70, plan 3.9), in its production
/// code: codex is run by the nick only to read its version before a Codex agent opens
/// (`codex::check_program`), so exactly one `Command::new`, of the path found in the PATH (never a
/// program named in the code, so never the literal `"codex"`), with `--version`; no PTY and no
/// `exec` (the agent is run by the launcher, as every other).
fn codex_launch_violations(source: &str) -> Vec<String> {
    let code = production(source);
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut violations = Vec::new();
    let runs: Vec<&str> = compact
        .match_indices("Command::new(")
        .map(|(at, _)| &compact[at + "Command::new(".len()..])
        .collect();
    if runs.len() != 1 {
        violations.push(format!("{} Command::new (1 expected)", runs.len()));
    }
    for arg in &runs {
        if arg.starts_with('"') {
            violations.push(format!("Command::new of {}", &arg[..arg.len().min(12)]));
        }
    }
    if !compact.contains(".arg(\"--version\")") {
        violations.push("no --version".into());
    }
    for forbidden in ["CommandBuilder", ".exec("] {
        if compact.contains(forbidden) {
            violations.push(forbidden.to_string());
        }
    }
    violations
}

/// The commands of git that talk to another repository or clean the objects (NS-104, D11): the
/// saved code never leaves the machine, so src/snapshot.rs never names them as a literal.
const SNAPSHOT_FORBIDDEN_GIT: [&str; 7] = [
    "\"push\"",
    "\"fetch\"",
    "\"pull\"",
    "\"clone\"",
    "\"send-pack\"",
    "\"gc\"",
    "\"remote\"",
];

/// The violations of the git rule in src/snapshot.rs (NS-104, plan 3.10), in its production code:
/// the capture runs git itself, so exactly one `Command::new`, of the program of its `Git` (whose
/// default is `"git"`: never a program named in the code); no command of git that talks to
/// another repository nor the `gc` (`SNAPSHOT_FORBIDDEN_GIT`); no PTY, no `exec`, and no flag of
/// claude or of codex.
fn snapshot_git_violations(source: &str) -> Vec<String> {
    let code = production(source);
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut violations = Vec::new();
    let runs: Vec<&str> = compact
        .match_indices("Command::new(")
        .filter(|(at, _)| !compact[..*at].ends_with("CommandBuilder::"))
        .map(|(at, _)| &compact[at + "Command::new(".len()..])
        .collect();
    if runs.len() != 1 {
        violations.push(format!("{} Command::new (1 expected)", runs.len()));
    }
    for arg in &runs {
        if !arg.starts_with("&self.git.program)") {
            violations.push(format!("Command::new of {}", &arg[..arg.len().min(12)]));
        }
    }
    for forbidden in SNAPSHOT_FORBIDDEN_GIT {
        if compact.contains(forbidden) {
            violations.push(forbidden.to_string());
        }
    }
    for forbidden in ["CommandBuilder::new", ".exec("] {
        if compact.contains(forbidden) {
            violations.push(forbidden.to_string());
        }
    }
    violations.extend(
        claude_flag_violations(&code)
            .into_iter()
            .map(str::to_string),
    );
    violations.extend(codex_flag_violations(&code).into_iter().map(str::to_string));
    violations
}

/// The positive controls of the git rule of src/snapshot.rs (NS-104, plan 3.10).
#[test]
fn the_git_rule_of_the_snapshot_sees_what_it_forbids() {
    let good = "let mut command = std::process::Command::new(&self.git.program);\n\
                command.args([\"config\", \"-z\", \"--get-regexp\", r\"^remote\\..*\\.mirror$\"]);";
    assert_eq!(snapshot_git_violations(good), Vec::<String>::new());
    for bad in [
        "Command::new(\"git\").arg(\"push\");",
        "Command::new(&self.git.program); Command::new(&self.git.program);",
        "",
        "Command::new(&self.git.program).args([\"fetch\", \"origin\"]);",
        "Command::new(&self.git.program).arg(\"pull\");",
        "Command::new(&self.git.program).arg(\"clone\");",
        "Command::new(&self.git.program).arg(\"send-pack\");",
        "Command::new(&self.git.program).arg(\"gc\");",
        "Command::new(&self.git.program).args([\"remote\", \"add\"]);",
        "Command::new(&self.git.program).exec();",
        "Command::new(&self.git.program); CommandBuilder::new(x);",
        "Command::new(&self.git.program).arg(\"--resume\");",
        "Command::new(&self.git.program).arg(\"--sandbox\");",
    ] {
        assert!(!snapshot_git_violations(bad).is_empty(), "{bad}");
    }
    // A test module is not production code.
    assert_eq!(
        snapshot_git_violations(&format!(
            "{good}\n#[cfg(test)]\nmod tests {{ fn t() {{ Command::new(\"git\").arg(\"push\"); }} }}"
        )),
        Vec::<String>::new()
    );
}

/// The commands of git that talk to another repository or clean the objects (NS-105, plan 3.3,
/// as D11 of the NS-104), never named in src/repetition/git.rs; its single `"fetch"` reads the
/// project from `file://`.
const REPETITION_FORBIDDEN_GIT: [&str; 8] = [
    "\"push\"",
    "\"pull\"",
    "\"clone\"",
    "\"send-pack\"",
    "\"gc\"",
    "\"remote\"",
    "--upload-pack",
    "\"worktree\"",
];

/// The violations of the git rule in src/repetition/git.rs (NS-105, plan 3.3), in its production
/// code: exactly one `Command::new`, of the program of its `Git` (never a program named in the
/// code); none of `REPETITION_FORBIDDEN_GIT`; at most one `"fetch"`, and only with a `file://`
/// URL (and no other scheme); no PTY, no `exec`, and no flag of claude or of codex.
fn repetition_git_violations(source: &str) -> Vec<String> {
    let code = production(source);
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut violations = Vec::new();
    let runs: Vec<&str> = compact
        .match_indices("Command::new(")
        .filter(|(at, _)| !compact[..*at].ends_with("CommandBuilder::"))
        .map(|(at, _)| &compact[at + "Command::new(".len()..])
        .collect();
    if runs.len() != 1 {
        violations.push(format!("{} Command::new (1 expected)", runs.len()));
    }
    for arg in &runs {
        if !arg.starts_with("&git.program)") {
            violations.push(format!("Command::new of {}", &arg[..arg.len().min(12)]));
        }
    }
    for forbidden in REPETITION_FORBIDDEN_GIT {
        if compact.contains(forbidden) {
            violations.push(forbidden.to_string());
        }
    }
    let fetches = compact.matches("\"fetch\"").count();
    if fetches > 1 {
        violations.push(format!("{fetches} fetch (at most 1)"));
    }
    if fetches == 1 && !compact.contains("\"file://{}\"") {
        violations.push("a fetch not from file://".into());
    }
    for scheme in ["http://", "https://", "ssh://", "git://", "git@"] {
        if compact.contains(scheme) {
            violations.push(scheme.to_string());
        }
    }
    for forbidden in ["CommandBuilder::new", ".exec("] {
        if compact.contains(forbidden) {
            violations.push(forbidden.to_string());
        }
    }
    violations.extend(
        claude_flag_violations(&code)
            .into_iter()
            .map(str::to_string),
    );
    violations.extend(codex_flag_violations(&code).into_iter().map(str::to_string));
    violations
}

/// The positive controls of the git rule of src/repetition/git.rs (NS-105, plan 3.3).
#[test]
fn the_git_rule_of_the_repetition_sees_what_it_forbids() {
    let good = "let mut command = std::process::Command::new(&git.program);\n\
                let url = format!(\"file://{}\", top.display());\n\
                run(git, &repo, &[\"fetch\", \"-q\", \"--depth=1\", &url]);";
    assert_eq!(repetition_git_violations(good), Vec::<String>::new());
    for bad in [
        "Command::new(\"git\");",
        "Command::new(&git.program); Command::new(&git.program);",
        "",
        "Command::new(&git.program).args([\"fetch\", \"origin\"]);",
        "Command::new(&git.program).args([\"fetch\", \"x\"]); format!(\"file://{}\", p); [\"fetch\"];",
        "Command::new(&git.program); format!(\"file://{}\", p); \"https://x\"; [\"fetch\"];",
        "Command::new(&git.program); format!(\"file://{}\", p); \"fetch\"; \"--upload-pack=x\"",
        "Command::new(&git.program).arg(\"push\");",
        "Command::new(&git.program).arg(\"pull\");",
        "Command::new(&git.program).arg(\"clone\");",
        "Command::new(&git.program).arg(\"gc\");",
        "Command::new(&git.program).args([\"remote\", \"add\"]);",
        "Command::new(&git.program).args([\"worktree\", \"add\"]);",
        "Command::new(&git.program).exec();",
        "Command::new(&git.program); CommandBuilder::new(x);",
        "Command::new(&git.program).arg(\"--session-id\");",
        "Command::new(&git.program).arg(\"--sandbox\");",
    ] {
        assert!(!repetition_git_violations(bad).is_empty(), "{bad}");
    }
    assert_eq!(
        repetition_git_violations(&format!(
            "{good}\n#[cfg(test)]\nmod tests {{ fn t() {{ Command::new(\"git\").arg(\"push\"); }} }}"
        )),
        Vec::<String>::new()
    );
}

/// The flags of claude (NS-81, plan 3.9): as literals, only in src/claude/ (`claude::args`).
const CLAUDE_FLAGS: [&str; 6] = [
    "--settings",
    "--permission-mode",
    "--append-system-prompt",
    "--session-id",
    "--resume",
    "--name",
];

/// The flags and the keys of the config of codex (NS-70, plan 3.9), as the start of a literal:
/// only in src/codex/ (`codex::args`). The `"-c"` and the `"-s"` alone are not here: `sh -c` is
/// run by editor.rs.
const CODEX_FLAGS: [&str; 12] = [
    "\"resume\"",
    "\"--sandbox\"",
    "\"danger-full-access\"",
    "\"workspace-write\"",
    "\"read-only\"",
    "\"approval_policy",
    "\"developer_instructions",
    "\"project_doc_fallback_filenames",
    "\"mcp_servers.",
    "\"mcp_oauth_credentials_store",
    "\"--no-daemon\"",
    "\"--disable\"",
];

/// The flags of codex (`CODEX_FLAGS`) in `code`, the production code of a file out of src/codex/.
fn codex_flag_violations(code: &str) -> Vec<&'static str> {
    CODEX_FLAGS
        .into_iter()
        .filter(|flag| code.contains(flag))
        .collect()
}

fn codex_index_references(code: &str) -> bool {
    let sql = code
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    [
        "state_5.sqlite",
        "from threads",
        "into threads",
        "update threads",
        "table threads",
    ]
    .into_iter()
    .any(|text| sql.contains(text))
}

#[test]
fn only_codex_reads_its_index_and_opens_it_read_only() {
    for (name, code) in production_sources() {
        if !in_codex(&name) {
            assert!(!codex_index_references(&code), "{name}");
        }
        if src_file(&name) == "codex/index.rs" {
            assert!(code.contains("SQLITE_OPEN_READ_ONLY"));
            for forbidden in [
                "Connection::open(",
                "SQLITE_OPEN_READ_WRITE",
                "SQLITE_OPEN_CREATE",
                ".execute(",
                ".execute_batch(",
            ] {
                assert!(!code.contains(forbidden), "{forbidden}");
            }
        }
    }
    assert!(codex_index_references(
        r#"Connection::open("state_5.sqlite")"#
    ));
    assert!(codex_index_references("SELECT id FROM     threads"));
    assert!(!codex_index_references("SELECT id FROM agents"));
}

/// The flags of claude written as a literal (`"--resume"`) in `code`, the production code of a
/// file out of src/claude/ (a SQL comment that cites one is not a literal).
fn claude_flag_violations(code: &str) -> Vec<&'static str> {
    CLAUDE_FLAGS
        .into_iter()
        .filter(|flag| code.contains(&format!("\"{flag}\"")))
        .collect()
}

/// What the production code of src/launcher/ does with the cwd of the process: reads it
/// (`current_dir()`) or changes it (`set_current_dir`). The cwd of the child (`cwd(&dir)`) is the
/// project given, never the one of the nick.
fn launcher_cwd_violations(code: &str) -> Vec<&'static str> {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    ["current_dir()", "set_current_dir("]
        .into_iter()
        .filter(|needle| compact.contains(needle))
        .collect()
}

/// The marker of a Codex agent at the start of its prompt (NS-70, decision P1 of the plan):
/// `[nick-agent <uuid>]`. Not the old bin/nick-agent: allowed in src/codex/mod.rs only, in this
/// form (decision of the analyst in the NS-70).
const CODEX_MARKER: &str = "[nick-agent ";

/// What of the old bridge is in `code` (production code of `file`, its path under src/):
/// `__bridge`, `NICK_BIN` or `nick-agent` (comments of history may cite them). In codex/mod.rs
/// the marker of a Codex agent (`CODEX_MARKER`) is not the bridge.
fn bridge_violations(file: &str, code: &str) -> Vec<&'static str> {
    let code = if file == "codex/mod.rs" {
        code.replace(CODEX_MARKER, "")
    } else {
        code.to_string()
    };
    ["__bridge", "NICK_BIN", "nick-agent"]
        .into_iter()
        .filter(|needle| code.contains(needle))
        .collect()
}

/// `source` without its whole-line comments (tests included).
fn uncommented(source: &str) -> String {
    source
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn only_the_launcher_runs_the_command_of_an_agent() {
    let (mut builders, mut sh) = (0, Vec::new());
    for (name, source) in sources() {
        let file = src_file(&name);
        let code = production(&without_test_modules(&source));
        // NS-80 (decision of the analyst): the jail checks the machine itself, running ai-jail by
        // the path found in the PATH; its own rule, narrower (`jail_launch_violations`).
        // The narrow rules also skip the `test_support` modules (the one of the jail has the
        // `write_executable` of the tests, review of the NS-70, finding 5).
        let (count, runs, violations) = if file == "jail/mod.rs" {
            (0, 0, jail_launch_violations(&without_test_modules(&source)))
        } else if file == "codex/mod.rs" {
            // NS-70: codex reads its version itself; its own rule, narrower.
            (
                0,
                0,
                codex_launch_violations(&without_test_modules(&source)),
            )
        } else if file == "snapshot.rs" {
            // NS-104: the capture of the reviewed code runs git itself; its own rule, narrower.
            (
                0,
                0,
                snapshot_git_violations(&without_test_modules(&source)),
            )
        } else if file == "repetition/git.rs" {
            // NS-105: the temporary repository of the repetition runs git itself; its own rule,
            // narrower.
            (
                0,
                0,
                repetition_git_violations(&without_test_modules(&source)),
            )
        } else {
            agent_command_violations(file, &code)
        };
        builders += count;
        sh.extend(std::iter::repeat_n(file.to_string(), runs));
        assert_eq!(violations, Vec::<String>::new(), "{name}");
        // NS-70: no flag of claude out of src/claude/ (src/codex/ included), and no flag of
        // codex out of src/codex/ (src/claude/ included).
        if !in_claude(&name) {
            assert_eq!(claude_flag_violations(&code), Vec::<&str>::new(), "{name}");
        }
        if !in_codex(&name) {
            assert_eq!(codex_flag_violations(&code), Vec::<&str>::new(), "{name}");
        }
        if file.starts_with("launcher/") {
            assert_eq!(launcher_cwd_violations(&code), Vec::<&str>::new(), "{name}");
        }
        assert_eq!(bridge_violations(file, &code), Vec::<&str>::new(), "{name}");
        // Plan 3.5: the collation is an object of its own (`newlocale`), never the one of the
        // process.
        assert!(!uncommented(&source).contains("setlocale"), "{name}");
        // The prototype of the NS-29 was removed in the NS-75 (comments may cite it); no code
        // depends on it.
        assert!(
            !uncommented(&source).contains("prototype/"),
            "{name} depends on the prototype"
        );
    }
    assert_eq!(builders, 1, "a single CommandBuilder::new in src/");
    sh.sort();
    assert_eq!(sh, ["editor.rs"], "the one run of sh");
}

/// The positive controls of the rules above: each one sees what it forbids, and only where it
/// forbids it.
#[test]
fn the_rules_of_the_launcher_see_what_they_forbid() {
    // NS-105: launcher/mod.rs runs the prepared argv without a PTY once (`headless_command`);
    // a second one, one of another program or one out of src/launcher/ is a violation.
    let headless = "let b = CommandBuilder::new(command.program); \
                    let c = std::process::Command::new(command.program);";
    assert_eq!(
        agent_command_violations("launcher/mod.rs", headless).2,
        Vec::<String>::new()
    );
    assert!(
        !agent_command_violations(
            "launcher/mod.rs",
            &format!("{headless} std::process::Command::new(command.program);")
        )
        .2
        .is_empty()
    );
    assert!(
        !agent_command_violations("launcher/mod.rs", "std::process::Command::new(\"claude\");")
            .2
            .is_empty()
    );
    assert!(
        !agent_command_violations(
            "repetition/mod.rs",
            "std::process::Command::new(command.program);"
        )
        .2
        .is_empty()
    );
    let launcher = "let mut builder = CommandBuilder::new(command.program);";
    assert_eq!(
        agent_command_violations("launcher/mod.rs", launcher),
        (1, 0, Vec::new())
    );
    // The same builder out of src/launcher/.
    assert_eq!(agent_command_violations("app.rs", launcher).2.len(), 1);
    for (file, bad) in [
        ("launcher/mod.rs", "CommandBuilder::new(\"claude\");"),
        // NS-81 review: a default program when the argv is empty (claude, out of the jail).
        (
            "launcher/mod.rs",
            "CommandBuilder::new(argv.next().unwrap_or_else(|| \"claude\".into()));",
        ),
        ("launcher/mod.rs", "CommandBuilder::new(\"ai-jail\");"),
        (
            "launcher/mod.rs",
            "Command::new(\"claude\").arg(\"--version\");",
        ),
        ("launcher/mod.rs", "c.exec();"),
        ("app.rs", "std::process::Command::new(\"ai-jail\")"),
        ("app.rs", "Command::new(\"sh\")"),
        ("app.rs", "Command::new(\"bash\")"),
        ("launcher/mod.rs", "Command::new(\"bash\")"),
        // NS-70: codex is never run by its name, nor by a PTY out of the prepared argv.
        ("launcher/mod.rs", "CommandBuilder::new(\"codex\");"),
        ("app.rs", "Command::new(\"codex\")"),
        (
            "launcher/mod.rs",
            "Command::new(&codex).arg(\"--version\");",
        ),
    ] {
        assert!(
            !agent_command_violations(file, bad).2.is_empty(),
            "{file}: {bad}"
        );
    }
    // The run of sh, only in its file; bash is no exception anywhere (NS-83), not even in the
    // file of the run of sh.
    assert!(
        !agent_command_violations("docs.rs", "Command::new(\"sh\").arg(x);")
            .2
            .is_empty()
    );
    for file in SHELL_RUNS {
        assert_eq!(
            agent_command_violations(file, "Command::new(\"sh\").arg(x);"),
            (0, 1, Vec::new())
        );
        assert!(
            !agent_command_violations(file, "Command::new(\"bash\").arg(x);")
                .2
                .is_empty(),
            "{file}: bash"
        );
    }
    // A test module is cut, not production code with test in its name.
    let support = "fn a() {}\n#[cfg(test)]\npub(crate) mod test_support {\n    fn b() { Command::new(\"bash\"); { } }\n}\nfn c() {}";
    assert_eq!(without_test_modules(support), "fn a() {}\n\nfn c() {}");
    // The flags of claude.
    for flag in CLAUDE_FLAGS {
        assert_eq!(
            claude_flag_violations(&format!("args([\"{flag}\", x])")),
            [flag]
        );
    }
    assert_eq!(
        claude_flag_violations("session_id TEXT, -- the claude --session-id, --name"),
        Vec::<&str>::new()
    );
    assert!(in_claude("/x/nick/src/claude/mod.rs"));
    for elsewhere in [
        "/x/nick/src/launch.rs",
        "/x/nick/src/claude.rs",
        "/x/src/claude/x/a.rs",
    ] {
        assert!(!in_claude(elsewhere), "{elsewhere}");
    }
    // The cwd of the launcher.
    assert_eq!(
        launcher_cwd_violations("let d = std::env::current_dir();"),
        ["current_dir()"]
    );
    assert_eq!(
        launcher_cwd_violations("std::env::set_current_dir(&p)"),
        ["set_current_dir("]
    );
    assert_eq!(
        launcher_cwd_violations("builder.cwd(&command.dir);"),
        Vec::<&str>::new()
    );
    // The bridge.
    assert_eq!(
        bridge_violations(
            "app.rs",
            "[a, ..] if a == \"__bridge\" => x, env(\"NICK_BIN\"), \"bin/nick-agent\""
        ),
        ["__bridge", "NICK_BIN", "nick-agent"]
    );
    // NS-70: the marker of a Codex agent, only in codex/mod.rs and only in its form.
    let marker = "format!(\"[nick-agent {session_id}]\")";
    assert_eq!(
        bridge_violations("codex/mod.rs", marker),
        Vec::<&str>::new()
    );
    assert_eq!(bridge_violations("launcher/mod.rs", marker), ["nick-agent"]);
    assert_eq!(
        bridge_violations("codex/mod.rs", "\"bin/nick-agent\""),
        ["nick-agent"]
    );
    // NS-70: the flags of codex, and the pair of in_claude.
    for flag in CODEX_FLAGS {
        assert_eq!(
            codex_flag_violations(&format!("args([{flag}=x\", y])")),
            [flag],
            "{flag}"
        );
    }
    assert_eq!(
        codex_flag_violations("Command::new(\"sh\").args([\"-c\", s]); // read-only"),
        Vec::<&str>::new()
    );
    assert!(in_codex("/x/nick/src/codex/mod.rs"));
    for elsewhere in [
        "/x/nick/src/claude/mod.rs",
        "/x/nick/src/codex.rs",
        "/x/src/codex/x/a.rs",
    ] {
        assert!(!in_codex(elsewhere), "{elsewhere}");
    }
    // NS-70: the rule of src/codex/mod.rs.
    let codex = "let mut c = std::process::Command::new(&found);\nc.arg(\"--version\");";
    assert_eq!(codex_launch_violations(codex), Vec::<String>::new());
    assert!(!agent_command_violations("app.rs", codex).2.is_empty());
    for bad in [
        // A second run.
        &format!("{codex}\nCommand::new(&other);"),
        // The program named in the code.
        "Command::new(\"codex\").arg(\"--version\");",
        // No --version: anything but the check.
        "Command::new(&found).arg(\"exec\");",
        // A PTY, a replacement of the process.
        &format!("{codex}\nCommandBuilder::new(&found);"),
        &format!("{codex}\nc.exec();"),
    ] {
        assert!(!codex_launch_violations(bad).is_empty(), "{bad}");
    }
    assert_eq!(
        production("// the old bin/nick-agent and its __bridge\nfn a() {}"),
        "fn a() {}"
    );
    // setlocale.
    assert!(uncommented("unsafe { setlocale(LC_COLLATE, p) }").contains("setlocale"));
    assert!(!uncommented("// never setlocale").contains("setlocale"));
    // The exception of src/jail/ is only there: the same code anywhere else is still caught.
    let jail = "let o = Command::new(path).arg(\"--version\").output();\n\
                let mut c = Command::new(&ai_jail);\nc.args(options).args([\"--\", \"true\"]);";
    assert_eq!(jail_launch_violations(jail), Vec::<String>::new());
    assert!(!agent_command_violations("app.rs", jail).2.is_empty());
    // Positive control of the rule of src/jail/.
    for bad in [
        // A third run.
        &format!("{jail}\nCommand::new(&other);"),
        // A program named in the code, not the one found in the PATH.
        "Command::new(\"ai-jail\").arg(\"--version\");\nCommand::new(&p).args([\"--\", \"true\"]);",
        // The check running anything but true.
        "Command::new(path).arg(\"--version\");\nCommand::new(&p).args([\"--\", \"claude\"]);",
        // A PTY, a replacement of the process, a permission mode.
        &format!("{jail}\nCommandBuilder::new(&p);"),
        &format!("{jail}\nc.exec();"),
        &format!("{jail}\nc.arg(\"--permission-mode\");"),
    ] {
        assert!(!jail_launch_violations(bad).is_empty(), "{bad}");
    }
    // Its tests are cut (they run fakes on purpose).
    assert_eq!(
        jail_launch_violations(&format!(
            "{jail}\n#[cfg(test)]\nmod tests {{ Command::new(\"sh\"); }}"
        )),
        Vec::<String>::new()
    );
}

/// The violations of the launch rule in src/jail/mod.rs (NS-80, decision of the analyst), in its
/// production code: the jail runs ai-jail itself to check the machine (`--version` and
/// `<options> -- true`), so exactly two `Command::new`, each of a path found in the PATH (never a
/// program named in the code), the check ending in `-- true` (never the agent), no PTY, no
/// `exec` and no `--permission-mode`.
fn jail_launch_violations(source: &str) -> Vec<String> {
    let code = production(source);
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut violations = Vec::new();
    let runs: Vec<&str> = compact
        .match_indices("Command::new(")
        .map(|(at, _)| &compact[at + "Command::new(".len()..])
        .collect();
    if runs.len() != 2 {
        violations.push(format!("{} Command::new (2 expected)", runs.len()));
    }
    for arg in &runs {
        if arg.starts_with('"') {
            violations.push(format!("Command::new of {}", &arg[..arg.len().min(12)]));
        }
    }
    if compact.matches(".args([\"--\",\"true\"])").count() != 1
        || compact.matches("\"--\"").count() != 1
    {
        violations.push("the check does not end in -- true".into());
    }
    for forbidden in ["CommandBuilder", ".exec(", "--permission-mode"] {
        if compact.contains(forbidden) {
            violations.push(forbidden.to_string());
        }
    }
    violations
}

/// The violations of the prompt rule (NS-35) in `source`, comments left out: a piece of the
/// prompt assembly (templates/, envsubst, exchange_block, build_*, *_BLOCK), the name of a
/// template, or a read of the config of the project. Until the NS-78 the prompt was built by bash
/// only; since then only by src/prompt.rs (see `is_prompt_assembly`).
fn prompt_violations(source: &str) -> Vec<String> {
    let code: String = source
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut violations = Vec::new();
    for needle in [
        "templates/",
        "envsubst",
        "exchange_block",
        "build_",
        "_BLOCK",
    ] {
        if code.contains(needle) {
            violations.push(needle.to_string());
        }
    }
    for template in [
        "po",
        "po_discussion",
        "po_jira",
        "po_sentry",
        "po_epic_plan",
        "tech_leader",
        "tech_leader_jira",
        "development",
        "review",
    ] {
        let name = format!("{template}.md");
        // The name alone (`"po.md"`, `/po.md`), not the end of another name.
        let found = code.match_indices(&name).any(|(at, _)| {
            !code[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        });
        if found {
            violations.push(name);
        }
    }
    // NS-82 (decision of the analyst): the read of the config is looked for only in the
    // production code, as the rule of the jail; the unit tests read the nick.conf they wrote.
    let compact: String = production(source)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    for read in ["read_to_string(", "fs::read("] {
        for (at, _) in compact.match_indices(read) {
            let call: String = compact[at..].chars().take(80).collect();
            if call.contains("nick.conf") || call.contains("config_file(") {
                violations.push(format!("{read} of the config"));
            }
        }
    }
    violations
}

/// The violations that are the prompt assembly itself, which src/prompt.rs does (NS-78): every
/// one but `envsubst` (never in src/, the substitution is Rust) and the read of the config (the
/// flags come by parameter: prompt.rs reads no file of the config either).
fn is_prompt_assembly(violation: &str) -> bool {
    violation != "envsubst" && !violation.ends_with(" of the config")
}

/// The read of the config src/docs.rs may do (NS-82, decision of the analyst): `update_config`
/// reads the nick.conf again, in bytes, to compare it with the one the form opened with (plan A4).
/// Only in docs.rs; the values of the config are still read only by the launcher.
fn is_config_check_of_docs(violation: &str) -> bool {
    violation == "fs::read( of the config"
}

#[test]
fn only_src_prompt_rs_builds_the_prompt_and_no_source_reads_the_config() {
    for (name, source) in sources() {
        let mut violations = prompt_violations(&source);
        // NS-78: src/prompt.rs is the one place of the prompt assembly (the templates, the blocks,
        // the substitution and the exchange block).
        if Path::new(&name).ends_with("src/prompt.rs") {
            violations.retain(|v| !is_prompt_assembly(v));
        }
        // NS-36 (decision of the user): src/docs.rs names the artifact of the ticket,
        // `.nick/docs/<ID>/review.md`, not the template of the Review; only that name is
        // exempt there, every other rule still applies to it.
        if Path::new(&name).ends_with("src/docs.rs") {
            violations.retain(|v| v != "review.md" && !is_config_check_of_docs(v));
        }
        // Until the NS-78 src/deps.rs looked envsubst up in the PATH (exempt then); no more.
        assert_eq!(violations, Vec::<String>::new(), "{name}");
    }
    // The exemptions are only of docs.rs and prompt.rs: the same names elsewhere are still caught,
    // and deps.rs has no exemption anymore.
    assert_eq!(
        prompt_violations("pub const REVIEW_FILE_NAME: &str = \"review.md\";"),
        ["review.md"]
    );
    assert_eq!(
        prompt_violations("let found = find_in_path(\"envsubst\", path);"),
        ["envsubst"]
    );
    // Positive control of the exemption of prompt.rs: the assembly of prompt.rs, anywhere else
    // (launch.rs included), is caught; in prompt.rs, envsubst and a read of the config still are.
    let assembly = "const T: &[u8] = include_bytes!(\"../auto_scrum/templates/po.md\");\n\
        let b = TDD_BLOCK_TL; let e = exchange_block(); build_blocks();";
    assert_eq!(
        prompt_violations(assembly),
        ["templates/", "exchange_block", "build_", "_BLOCK", "po.md"]
    );
    assert!(
        prompt_violations(assembly)
            .iter()
            .all(|v| is_prompt_assembly(v))
    );
    assert!(!is_prompt_assembly("envsubst"));
    assert!(!is_prompt_assembly("read_to_string( of the config"));
    // Positive control of the exemption of docs.rs (NS-82): the read of update_config is seen
    // (so exempt by the rule, not missed by the text), and the same read elsewhere is caught.
    let docs_rs =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/docs.rs")).unwrap();
    assert!(
        prompt_violations(&docs_rs).contains(&"fs::read( of the config".to_string()),
        "the check of update_config is seen"
    );
    let elsewhere = "let current = std::fs::read(crate::projects::config_file(project)).ok();";
    assert_eq!(prompt_violations(elsewhere), ["fs::read( of the config"]);
    assert!(is_config_check_of_docs(&prompt_violations(elsewhere)[0]));
    assert!(!is_config_check_of_docs("read_to_string( of the config"));
    // The read is looked for in the production code only: in a test module it is not caught.
    let tested = "fn a() {}\n#[cfg(test)]\nmod tests { fn b() { fs::read(config_file(p)); } }";
    assert_eq!(prompt_violations(tested), Vec::<String>::new());
    let launch_rs =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/launch.rs")).unwrap();
    assert_eq!(
        prompt_violations(&format!("{launch_rs}\n{assembly}")).len(),
        5,
        "launch.rs with the assembly of prompt.rs"
    );
    // Positive control: the filter sees each kind of violation, and not a comment.
    for bad in [
        "let t = root.join(\"auto_scrum/templates/\");",
        "Command::new(\"bash\").arg(\"-c\").arg(\"envsubst < x\")",
        "let s = exchange_block();",
        "build_po_blocks();",
        "let b = PO_VALIDATION_BLOCK;",
        "let t = \"po.md\";",
        "dir.join(\"tech_leader_jira.md\")",
        "fs::read_to_string(project.join(\".nick/nick.conf\"))",
        "std::fs::read_to_string( projects::config_file(&dir) )",
    ] {
        assert!(!prompt_violations(bad).is_empty(), "{bad}");
    }
    assert_eq!(
        prompt_violations("// envsubst and po.md in a comment"),
        Vec::<String>::new()
    );
    assert_eq!(
        prompt_violations("let log = \"logs/x_1.md\"; let p = \"plan.md\";"),
        Vec::<String>::new()
    );
}

// ---- structure: the jail (NS-80, in the place of the guards of lib/tests/test_jail.sh) ----

/// The options of ai-jail that only src/jail/ builds.
const JAIL_OPTIONS: [&str; 6] = [
    "--no-save-config",
    "--allow-host",
    "--forward-port",
    "--no-inherit-env",
    "--map",
    "--terminal-passthrough",
];

/// The options every level gets (the base of `jail::options`).
const JAIL_BASE_OPTIONS: [&str; 13] = [
    "--no-save-config",
    "--no-status-bar",
    "--clean",
    "--agent-state",
    "--toolchains",
    "--no-github",
    "--no-ssh",
    "--no-aws",
    "--no-kube",
    "--no-gcloud",
    "--no-docker-config",
    "--no-docker",
    "--no-inherit-env",
];

/// The options of ai-jail the nick never passes: the ones that open a credential or an authority
/// of the host (the opposite of the --no-* of the base), --no-agent-state and --no-network (which
/// drops the default list of hosts).
const JAIL_FORBIDDEN: [&str; 17] = [
    "--bootstrap",
    "--init",
    "--rw-map",
    "--overlay-map",
    "--network",
    "--no-private-home",
    "--exec",
    "--github",
    "--ssh",
    "--aws",
    "--kube",
    "--gcloud",
    "--docker-config",
    "--docker",
    "--inherit-env",
    "--no-agent-state",
    "--no-network",
];

/// How many times `token` is in `code` as a whole option: not part of a longer one (`--github` is
/// not in `--no-github`, `--docker` is not in `--docker-config`).
fn token_count(code: &str, token: &str) -> usize {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    code.match_indices(token)
        .filter(|(at, _)| {
            let before = code[..*at].chars().next_back();
            let after = code[at + token.len()..].chars().next();
            !before.is_some_and(part) && !after.is_some_and(part)
        })
        .count()
}

/// `code` without the text of the `comment: r#"..."#` of the keys (NS-82, decision of the analyst):
/// the help of the nick.conf, copied from the old keys.sh, cites the options of ai-jail it
/// explains, and builds none. The rest of src/config.rs is still checked.
fn without_key_comments(code: &str) -> String {
    let mut rest = code;
    let mut out = String::new();
    while let Some(at) = rest.find("comment: r#\"") {
        let start = at + "comment: r#\"".len();
        out.push_str(&rest[..start]);
        match rest[start..].find("\"#") {
            Some(end) => rest = &rest[start + end..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Whether `name` (a path of `sources`) is under src/jail/.
fn in_jail(name: &str) -> bool {
    Path::new(name)
        .parent()
        .is_some_and(|dir| dir.ends_with("src/jail"))
}

/// The violations of the jail rules in the production code of `name`: out of src/jail/, an option
/// of `JAIL_OPTIONS` or the allow_hosts.txt; anywhere, a forbidden option or a `.ai-jail` (the nick
/// never writes the config of ai-jail); in src/jail/, a change of process group.
fn jail_violations(name: &str, source: &str) -> Vec<String> {
    let mut code = production(source);
    if Path::new(name).ends_with("src/config.rs") {
        code = without_key_comments(&code);
    }
    let mut violations = Vec::new();
    if !in_jail(name) {
        for option in JAIL_OPTIONS {
            if token_count(&code, option) > 0 {
                violations.push(option.to_string());
            }
        }
        if code.contains("allow_hosts.txt") {
            violations.push("allow_hosts.txt".into());
        }
    }
    for option in JAIL_FORBIDDEN {
        if token_count(&code, option) > 0 {
            violations.push(option.to_string());
        }
    }
    if code.contains(".ai-jail") {
        violations.push(".ai-jail".into());
    }
    if in_jail(name) {
        for call in ["process_group", "setsid", "pre_exec"] {
            if source.contains(call) {
                violations.push(call.to_string());
            }
        }
    }
    violations
}

#[test]
fn only_src_jail_builds_an_option_of_ai_jail_and_none_is_forbidden() {
    let sources = sources();
    let jail: Vec<&(String, String)> = sources.iter().filter(|(name, _)| in_jail(name)).collect();
    assert!(
        jail.iter()
            .any(|(name, _)| name.ends_with("src/jail/mod.rs")),
        "guard: src/jail/mod.rs was read"
    );
    for (name, source) in &sources {
        assert_eq!(
            jail_violations(name, source),
            Vec::<String>::new(),
            "{name}"
        );
    }
    // In src/jail/, each option of the base once, --allow-host and --forward-port once, --map four
    // times (linked projects, the toolchains and the browsers of Playwright, read-only, and the rules of codex,
    // NS-70, `jail::codex_options`) and --env once (PLAYWRIGHT_BROWSERS_PATH), all in the
    // production code.
    let code: String = jail
        .iter()
        .map(|(_, source)| production(source))
        .collect::<Vec<_>>()
        .join("\n");
    for option in JAIL_BASE_OPTIONS {
        assert_eq!(token_count(&code, option), 1, "{option}");
    }
    for (option, count) in [
        ("--allow-host", 1),
        ("--forward-port", 1),
        ("--map", 4),
        ("--env", 1),
    ] {
        assert_eq!(token_count(&code, option), count, "{option}");
    }
    // Positive control: each kind of violation is seen, the tokens are whole options and the tests
    // of a file are cut.
    let elsewhere = "src/launch.rs";
    for (bad, violation) in [
        ("let o = [\"--allow-host\", h];", "--allow-host"),
        ("args([\"--map\", dir])", "--map"),
        ("include_str!(\"jail/allow_hosts.txt\")", "allow_hosts.txt"),
        ("args([\"--github\"])", "--github"),
        ("fs::write(dir.join(\".ai-jail\"), x)", ".ai-jail"),
    ] {
        assert_eq!(jail_violations(elsewhere, bad), [violation], "{bad}");
    }
    assert_eq!(
        jail_violations(
            "src/jail/mod.rs",
            "args([\"--map\", d]); c.process_group(0);"
        ),
        ["process_group"]
    );
    assert_eq!(
        jail_violations("src/jail/mod.rs", "args([\"--rw-map\", d]);"),
        ["--rw-map"]
    );
    assert_eq!(
        token_count("\"--no-github\", \"--docker-config\"", "--github"),
        0
    );
    assert_eq!(
        token_count("\"--no-github\", \"--docker-config\"", "--docker"),
        0
    );
    assert_eq!(token_count("\"--docker\"", "--docker"), 1);
    assert_eq!(
        jail_violations(
            elsewhere,
            "fn a() {}\n#[cfg(test)]\nmod tests { const X: &str = \"--allow-host\"; }"
        ),
        Vec::<String>::new()
    );
    // NS-82: in src/config.rs only the comment of a key is out; its code, and the comment of a
    // key in another file, are still checked.
    let key = "Key { comment: r#\"liberados (--allow-host do ai-jail)\"#, label: \"x\" }";
    assert_eq!(jail_violations("src/config.rs", key), Vec::<String>::new());
    assert_eq!(jail_violations(elsewhere, key), ["--allow-host"]);
    let code = format!("{key}\nlet o = [\"--forward-port\", p];");
    assert_eq!(jail_violations("src/config.rs", &code), ["--forward-port"]);
}

/// What of the old bin/nick-init the production code of `code` still names (NS-82): the script,
/// its variable or the lib/config/ it sourced. A comment may cite them as history (`production`
/// leaves the comments out), and the tests too.
fn init_violations(code: &str) -> Vec<&'static str> {
    ["nick-init", "NICK_INIT_BIN", "lib/config"]
        .into_iter()
        .filter(|name| code.contains(name))
        .collect()
}

/// NS-82 (R6): the config is created by the form of the nick, in Rust; nothing of the production
/// code of src/ runs, looks up or names the bin/nick-init or the lib/config/ of bash anymore.
#[test]
fn no_source_names_bin_nick_init_nor_lib_config() {
    for (name, source) in sources() {
        assert_eq!(
            init_violations(&production(&source)),
            Vec::<&str>::new(),
            "{name}"
        );
    }
    // Positive control: each name is seen in code, and not in a comment nor in the tests.
    let code = "let init = env::var_os(\"NICK_INIT_BIN\");\n\
        let bin = root.join(\"bin/nick-init\");\n\
        let lib = root.join(\"lib/config/config.sh\");";
    assert_eq!(
        init_violations(&production(code)),
        ["nick-init", "NICK_INIT_BIN", "lib/config"]
    );
    let history = "/// Until the NS-82, bin/nick-init (lib/config/) did it.\nfn a() {}\n\
        #[cfg(test)]\nmod tests { const X: &str = \"nick-init\"; }";
    assert_eq!(init_violations(&production(history)), Vec::<&str>::new());
}

#[test]
fn jail_documentation_matches_the_requirements() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    let guide = fs::read_to_string(root.join("docs/ai-jail.md")).unwrap();
    let faq = fs::read_to_string(root.join("FAQ.md")).unwrap();
    assert!(readme.contains("## Sandbox (ai-jail)"));
    assert!(readme.contains("](docs/ai-jail.md)"));
    assert!(readme.contains("](FAQ.md)"));
    assert!(guide.contains("## Requisitos"));
    assert!(guide.contains("](../FAQ.md#sandbox-ai-jail)"));
    assert!(faq.contains("## Sandbox (ai-jail)"));
    assert!(faq.contains("](docs/ai-jail.md#requisitos)"));

    for command in nick::jail::INSTALL_COMMANDS {
        assert!(guide.contains(command), "docs/ai-jail.md: {command}");
    }
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join(".cache/ms-playwright")).unwrap();
    let env = nick::jail::Env {
        home: Some(home.path().as_os_str().to_owned()),
        ..nick::jail::Env::default()
    };
    for level in ["restrito", "medio", "brando"] {
        assert!(guide.contains(&format!("\"{level}\"")), "{level}");
        let options: Vec<String> = nick::jail::options(level.as_bytes(), b"x.io", b"1", &env)
            .into_iter()
            .map(|option| option.into_string().unwrap())
            .filter(|option| option.starts_with("--"))
            .collect();
        // Guard: the base, --allow-host and --forward-port at least.
        assert!(options.len() >= JAIL_BASE_OPTIONS.len() + 2, "{options:?}");
        for option in options {
            assert!(guide.contains(&option), "{level}: {option}");
        }
    }
    let min = nick::jail::VERSION_MIN;
    let series = min.split('.').next().unwrap();
    assert!(guide.contains(&format!("{min} ou mais nova da série {series}.x")));
    // ai-jail 3.x.
    assert!(!guide.contains("trust_project_config = "));
    assert!(guide.contains("~/.config/ai-jail/projects/"));
    assert!(guide.contains("ai-jail configure claude"));
    assert!(guide.contains("~/.config/ai-jail/config.toml"));
    assert!(faq.contains("validação de binário confiável"));
}

#[test]
fn codex_documentation_matches_the_requirements() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    let guide = fs::read_to_string(root.join("docs/motores.md")).unwrap();
    assert!(readme.contains("pelo menos um motor"));
    assert!(!readme.contains("exige o [Claude Code]"));
    assert!(!readme.contains("**Codex** é opcional"));
    assert!(readme.contains("](docs/motores.md#claude)"));
    assert!(readme.contains("](docs/motores.md#codex)"));
    assert!(guide.lines().any(|line| line == "## Claude"));
    assert!(guide.lines().any(|line| line == "## Codex"));
    for reference in [
        nick::codex::VERSION_MIN,
        nick::codex::RULES_FILE_NAME,
        nick::codex::JIRA_MCP_URL,
        nick::codex::SENTRY_MCP_URL,
    ] {
        assert!(guide.contains(reference), "docs/motores.md: {reference}");
    }
}

// ---- structure: the stage of a ticket and the writes in a project (NS-36) ----

/// The production code of a source: without its `#[cfg(test)] mod tests`, private or
/// `pub(crate)` (NS-46) (the unit tests write files and call everything on purpose), and without
/// comment lines. Only those exact starts cut: another `#[cfg(test)]` (the `#[path]` of
/// projects.rs) would leave the production code after it out of the check.
fn production(source: &str) -> String {
    let end = [
        "#[cfg(test)]\nmod tests",
        "#[cfg(test)]\npub(crate) mod tests",
    ]
    .into_iter()
    .filter_map(|start| source.find(start))
    .min()
    .unwrap_or(source.len());
    source[..end]
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The violations of the stage rule (plan D2/D9 of NS-36, D5 of NS-45) in the production code of
/// the file `name` (a path ending in `src/...`): `change_ticket_stage` only in db/mod.rs (its
/// definition) and in tickets.rs (`change_stage` and `advance_on_agent_opening`); `change_stage(`
/// only in tickets.rs and, in app.rs, a single call inside the confirmation of the dialog;
/// `advance_on_agent_opening(` only in tickets.rs and, in app.rs, a single call inside
/// `open_agent` after the spawn; no write of the stage nor of its history outside src/db/.
fn stage_violations(name: &str, code: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let file = name.rsplit("src/").next().unwrap_or(name);
    if code.contains("change_ticket_stage") && !matches!(file, "db/mod.rs" | "tickets.rs") {
        violations.push("change_ticket_stage outside db/ and tickets.rs".into());
    }
    let calls: Vec<usize> = code
        .match_indices("change_stage(")
        .map(|(at, _)| at)
        .filter(|at| !code[..*at].ends_with("ticket_"))
        .collect();
    match file {
        "tickets.rs" | "db/mod.rs" => {}
        "app.rs" => {
            if calls.len() != 1 {
                violations.push(format!("{} calls of change_stage in app.rs", calls.len()));
            }
            for at in &calls {
                let before = &code[at.saturating_sub(600)..*at];
                let arm = before.rfind("Some(Dialog::ConfirmStageChange");
                let other = before.rfind("Some(Dialog::").filter(|o| Some(*o) != arm);
                if arm.is_none() || other > arm {
                    violations.push("change_stage outside the confirmation".into());
                }
            }
        }
        _ if !calls.is_empty() => violations.push(format!("change_stage in {file}")),
        _ => {}
    }
    // NS-45: the other writer, the advance on the opening of a new agent: only in tickets.rs (its
    // definition) and, in app.rs, a single call inside `fn open_agent`, after `launcher.spawn(`.
    let advances: Vec<usize> = code
        .match_indices("advance_on_agent_opening(")
        .map(|(at, _)| at)
        .collect();
    match file {
        "tickets.rs" => {}
        "app.rs" => {
            if advances.len() != 1 {
                violations.push(format!(
                    "{} calls of advance_on_agent_opening in app.rs",
                    advances.len()
                ));
            }
            for at in &advances {
                let before = &code[..*at];
                let function = before.rfind("fn ").map(|f| &before[f..]);
                match function {
                    Some(body) if body.starts_with("fn open_agent(") => {
                        if !body.contains("launcher.spawn(") {
                            violations.push("advance_on_agent_opening before the spawn".into());
                        }
                    }
                    _ => violations.push("advance_on_agent_opening outside open_agent".into()),
                }
            }
        }
        _ if !advances.is_empty() => {
            violations.push(format!("advance_on_agent_opening in {file}"));
        }
        _ => {}
    }
    if !file.starts_with("db/") {
        for needle in ["UPDATE tickets SET stage", "ticket_stage_changes"] {
            if code.contains(needle) {
                violations.push(format!("{needle} outside db/"));
            }
        }
    }
    violations
}

#[test]
fn the_stage_is_only_written_by_the_operator_or_by_opening_a_new_agent() {
    let mut app_calls = 0;
    let mut app_advances = 0;
    for (name, source) in sources() {
        let code = production(&source);
        assert_eq!(
            stage_violations(&name, &code),
            Vec::<String>::new(),
            "{name}"
        );
        if name.ends_with("src/app.rs") {
            app_calls = code.matches("tickets::change_stage(").count();
            app_advances = code.matches("advance_on_agent_opening(").count();
        }
    }
    assert_eq!(app_calls, 1, "the confirmation calls it");
    assert_eq!(app_advances, 1, "open_agent calls it (NS-45)");
    // Positive control: the filter sees each kind of violation, and not a comment nor a test.
    let confirmation = "Some(Dialog::ConfirmStageChange { ticket, to }) => {\n    if is_yes(key) \
                        { tickets::change_stage(&self.db, &ticket, to); }\n}";
    // NS-45: the advance, once, in `open_agent` after the spawn. Every app.rs of the control has
    // it, so each bad one breaks only its own rule.
    let opening = "pub fn open_agent(&mut self) {\n    if let Err(err) = launcher.spawn(&l, p) \
                   { return; }\n    tickets::advance_on_agent_opening(&self.db, id, stage);\n}";
    let good = format!("{confirmation}\n{opening}");
    assert_eq!(stage_violations("src/app.rs", &good), Vec::<String>::new());
    assert_eq!(
        stage_violations("src/app.rs", confirmation),
        ["0 calls of advance_on_agent_opening in app.rs"]
    );
    let in_resume = "pub fn resume_agent(&mut self) {\n    if let Err(err) = launcher.spawn(&l, p) \
                     { return; }\n    tickets::advance_on_agent_opening(&self.db, id, stage);\n}";
    let before_spawn = "pub fn open_agent(&mut self) {\n    \
                        tickets::advance_on_agent_opening(&self.db, id, stage);\n    \
                        launcher.spawn(&l, p);\n}";
    let in_ended = "pub fn open_agent(&mut self) { launcher.spawn(&l, p); }\n\
                    pub fn agent_ended(&mut self) { advance_on_agent_opening(&db, id, s); }";
    for bad in [
        format!("{confirmation}\n{in_resume}"),
        format!("{confirmation}\n{before_spawn}"),
        format!("{confirmation}\n{in_ended}"),
        format!("{confirmation}\n{opening}\n{opening}"),
    ] {
        assert!(!stage_violations("src/app.rs", &bad).is_empty(), "{bad}");
    }
    assert!(
        !stage_violations(
            "src/agents.rs",
            "tickets::advance_on_agent_opening(db, id, s)"
        )
        .is_empty(),
        "in another source"
    );
    assert_eq!(
        stage_violations(
            "src/tickets.rs",
            "pub fn advance_on_agent_opening(db: &Db) {}"
        ),
        Vec::<String>::new(),
        "its definition"
    );
    for (name, bad) in [
        (
            "src/app.rs",
            "pub fn agent_ended(&mut self) { tickets::change_stage(&db, &t, d); }",
        ),
        (
            "src/app.rs",
            "Some(Dialog::ConfirmHide { ticket }) => { tickets::change_stage(&db, &t, d); }",
        ),
        (
            "src/agents.rs",
            "tickets::change_stage(db, &t, TicketStage::Done)",
        ),
        (
            "src/app.rs",
            "self.db.change_ticket_stage(id, \"po\", \"done\")",
        ),
        (
            "src/agents.rs",
            "conn.execute(\"UPDATE tickets SET stage = 'done'\", [])",
        ),
        (
            "src/app.rs",
            "\"INSERT INTO ticket_stage_changes VALUES (1)\"",
        ),
    ] {
        let bad = if name == "src/app.rs" {
            format!("{bad}\n{opening}")
        } else {
            bad.to_string()
        };
        assert!(
            !stage_violations(name, &production(&bad)).is_empty(),
            "{bad}"
        );
    }
    let two = format!("{confirmation}\n{confirmation}\n{opening}");
    assert!(
        !stage_violations("src/app.rs", &two).is_empty(),
        "two calls"
    );
    assert_eq!(
        production(
            "// tickets::change_stage(db, &t, d)\n#[cfg(test)]\nmod tests { change_stage(); }"
        ),
        ""
    );
    // The tests shared with another module (NS-46: the catalog of the dialogs of app.rs) are
    // cut too; a `#[cfg(test)]` elsewhere (a `#[path]` of projects.rs) cuts nothing.
    assert_eq!(
        production("fn a() {}\n#[cfg(test)]\npub(crate) mod tests { fs::write(); }"),
        "fn a() {}"
    );
    assert_eq!(
        production("#[cfg(test)]\n#[path = \"x.rs\"]\nmod x;\nfn a() {}"),
        "#[cfg(test)]\n#[path = \"x.rs\"]\nmod x;\nfn a() {}"
    );
}

/// The calls that write in a project. The only one allowed is the rename of docs.rs.
const PROJECT_WRITES: [&str; 8] = [
    "renameat2",
    "fs::rename",
    "remove_dir",
    "remove_file",
    "create_dir",
    "fs::write",
    "File::create",
    "OpenOptions",
];

/// The uses that already existed, none of them in a project: the lock of an agent, in the
/// state dir of the nick (agents.rs, NS-33), is opened with `OpenOptions` and removed with
/// `remove_file` when it is released. (The temporary file of the editor, NS-35, is a
/// `tempfile::NamedTempFile` in the temporary dir, not one of these calls.)
/// NS-81: the log of the prompt of `launcher::render` (`mkdir -p` of its dir and the write of the
/// log), in the dir of the request (the state dir of the nick), never in a project: only in
/// launcher/prompt_log.rs, which gets the dir of the logs and never the one of a project. The
/// launcher itself (launcher/mod.rs), which gets the project in every function, writes nothing;
/// the `.nick/` tree of a project is created by docs.rs (`prepare_nick_dir`).
/// NS-70: the folder of the rules of codex (`codex::write_rules`: `mkdir -p` of the dir of the
/// rules, then a temporary file renamed over them), in `$CODEX_HOME/rules` or in the state dir of
/// the nick, never in a project.
/// NS-104: the capture of the reviewed code (snapshot.rs) writes in the `.git` of a project only
/// through git, and only objects and the refs under `refs/nick/`; its temporary index is a
/// `tempfile::TempDir` in the temporary dir, out of the project. No exception.
/// NS-105 (decision of the analyst, 2026-12-22: narrow exceptions): the controlled repetition
/// never writes in a project. repetition/git.rs prepares the shallow temporary repository of a run
/// in `<state dir of the nick>/repeticao/tmp/` (removes the `.nick/docs` and the other folders
/// of the nick of the state, a link in their place, and writes the `nick.conf` and the plan);
/// repetition/mod.rs writes the output of a run in `<state dir>/repeticao/run-<id>/` (its
/// folder, the prompt, the output, the diff, and the stdout and the stderr of the agent). The project is only read (`fetch` from
/// `file://`).
const PROJECT_WRITE_EXCEPTIONS: [(&str, &str); 12] = [
    ("agents.rs", "OpenOptions"),
    ("agents.rs", "remove_file"),
    ("launcher/prompt_log.rs", "create_dir"),
    ("launcher/prompt_log.rs", "fs::write"),
    ("codex/mod.rs", "create_dir"),
    ("repetition/git.rs", "create_dir"),
    ("repetition/git.rs", "remove_dir"),
    ("repetition/git.rs", "remove_file"),
    ("repetition/git.rs", "fs::write"),
    ("repetition/mod.rs", "create_dir"),
    ("repetition/mod.rs", "fs::write"),
    ("repetition/mod.rs", "File::create"),
];

fn project_write_violations(name: &str, code: &str) -> Vec<String> {
    let file = name.rsplit("src/").next().unwrap_or(name);
    if file == "docs.rs" {
        return Vec::new();
    }
    PROJECT_WRITES
        .into_iter()
        .filter(|needle| code.contains(needle))
        .filter(|needle| !PROJECT_WRITE_EXCEPTIONS.contains(&(file, needle)))
        .map(|needle| format!("{needle} in {file}"))
        .collect()
}

#[test]
fn no_source_but_docs_rs_writes_in_a_project() {
    let mut docs_renames = false;
    for (name, source) in sources() {
        let code = production(&source);
        assert_eq!(
            project_write_violations(&name, &code),
            Vec::<String>::new(),
            "{name}"
        );
        if name.ends_with("src/docs.rs") {
            docs_renames = code.contains("renameat2(");
        }
    }
    assert!(docs_renames, "docs.rs renames with renameat2");
    // Positive control: each call is seen outside docs.rs, the exceptions only in agents.rs and
    // in launcher/prompt_log.rs.
    for needle in PROJECT_WRITES {
        let bad = format!("let _ = std::{needle}(dir);");
        assert!(
            !project_write_violations("src/tickets.rs", &bad).is_empty(),
            "{needle}"
        );
    }
    assert!(!project_write_violations("src/app.rs", "std::fs::remove_file(p)").is_empty());
    assert_eq!(
        project_write_violations("src/agents.rs", "std::fs::remove_file(p)"),
        Vec::<String>::new()
    );
    assert_eq!(
        project_write_violations("src/docs.rs", "std::fs::rename(a, b)"),
        Vec::<String>::new()
    );
    // NS-70: codex/mod.rs creates the folder of the rules of codex only; a write of its own
    // there (not by the temporary file renamed) is still caught.
    assert_eq!(
        project_write_violations("src/codex/mod.rs", "std::fs::create_dir_all(dir);"),
        Vec::<String>::new()
    );
    assert_eq!(
        project_write_violations("src/codex/mod.rs", "std::fs::write(&path, RULES);"),
        ["fs::write in codex/mod.rs"]
    );
    // NS-105: repetition/git.rs prepares the temporary repository and repetition/mod.rs writes
    // the output of a run; any other kind of write there is still caught, and so is any write in
    // the other files of src/repetition/.
    assert_eq!(
        project_write_violations(
            "src/repetition/git.rs",
            "std::fs::remove_dir_all(&p); std::fs::remove_file(&p); std::fs::create_dir_all(&p); \
             std::fs::write(&p, b);"
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        project_write_violations(
            "src/repetition/mod.rs",
            "std::fs::create_dir_all(&p); std::fs::write(&p, b); std::fs::File::create(&p);"
        ),
        Vec::<String>::new()
    );
    for (file, bad) in [
        ("src/repetition/git.rs", "std::fs::rename(a, b)"),
        ("src/repetition/git.rs", "OpenOptions::new()"),
        ("src/repetition/mod.rs", "std::fs::remove_dir_all(&p)"),
        ("src/repetition/mod.rs", "std::fs::rename(a, b)"),
        ("src/repetition/case.rs", "std::fs::write(&p, b)"),
        ("src/repetition/quota.rs", "std::fs::create_dir_all(&p)"),
    ] {
        assert!(
            !project_write_violations(file, bad).is_empty(),
            "{file}: {bad}"
        );
    }
    // NS-81: launcher/prompt_log.rs writes the log only; any other write there is still caught,
    // and the launcher itself (mod.rs, which gets the project) writes nothing, the log included.
    assert_eq!(
        project_write_violations(
            "src/launcher/prompt_log.rs",
            "std::fs::create_dir_all(logs_dir); std::fs::write(&log, prompt);"
        ),
        Vec::<String>::new()
    );
    for bad in [
        "std::fs::remove_file(p)",
        "std::fs::rename(a, b)",
        "OpenOptions::new()",
    ] {
        assert!(
            !project_write_violations("src/launcher/prompt_log.rs", bad).is_empty(),
            "{bad}"
        );
    }
    for bad in [
        "std::fs::write(dir.join(\"x\"), b)",
        "std::fs::create_dir_all(&dir)",
        "std::fs::write(&log, &prompt)",
    ] {
        assert!(
            !project_write_violations("src/launcher/mod.rs", bad).is_empty(),
            "{bad}"
        );
    }
}

// ---- the ticket screen with agents (NS-36) ----

/// The stored stage of the ticket `key`.
fn stage_of(world: &World, key: &str) -> String {
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    db.connection()
        .query_row("SELECT stage FROM tickets WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .unwrap()
}

/// From the node of a live agent: `←` up to its ticket, its panel on the right (NS-38; before,
/// Enter opened the ticket screen).
fn open_ticket_screen(nick: &mut Nick) {
    nick.send(LEFT);
    wait_flat(nick, "p épico");
}

#[test]
fn a_live_agent_opens_from_the_ticket_screen_whatever_the_stage() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", "1"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (1)");
    open_ticket_screen(&mut nick);
    nick.wait_for("PO  ● vivo");
    nick.keep_screen("painel do ticket com o agente vivo na árvore");
    // The ticket goes to Dev.
    nick.send("m");
    nick.wait_for("Para qual etapa?");
    for label in ["> Tech Leader", "> Dev"] {
        nick.send(DOWN);
        nick.wait_for(label);
    }
    nick.send(ENTER);
    wait_flat(&nick, "Mudar a etapa do ticket NS-1 de PO para Dev? (s/N)");
    nick.send("s");
    wait_flat(&nick, "Etapa do ticket NS-1: PO → Dev.");
    assert_eq!(stage_of(&world, "NS-1"), "development");
    // Its PO agent opens from its node, with the focus on its terminal.
    nick.select("PO  ● vivo");
    nick.send(ENTER);
    nick.wait_for("Ctrl+\\ voltar à lista");
    nick.send("x");
    nick.wait_for("GOT 78");
    world.release_fake();
    wait_flat(&nick, "O agente proj · PO · NS-1 terminou.");
    nick.wait_for("PO  parado");
    assert_eq!(
        stage_of(&world, "NS-1"),
        "development",
        "the end changes no stage"
    );
    assert_eq!(world.agents()[0].3, "stopped");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn editing_the_id_with_a_live_agent_is_refused() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    fs::create_dir_all(proj.join(".nick/docs/NS-1")).unwrap();
    fs::write(proj.join(".nick/docs/NS-1/plan.md"), "# plano\n").unwrap();
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (1)");
    open_ticket_screen(&mut nick);
    let before = common::snapshot(&proj);
    nick.send("i");
    nick.wait_for("Novo ID do ticket (ex: SC-123):");
    nick.send("9");
    nick.send(ENTER);
    wait_flat(
        &nick,
        "O ticket NS-1 tem agente ativo. Encerre os agentes dele antes de editar",
    );
    nick.keep_screen("recusa de editar ID com agente ativo");
    assert_eq!(common::snapshot(&proj), before);
    assert_eq!(
        world.tickets(Some(&proj)),
        [("NS-1".into(), "Primeiro".into(), false)]
    );
    nick.send(ESC);
    wait_flat(&nick, "p épico");
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn the_dev_form_without_a_plan_warns_and_opens_anyway() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "Desenvolvimento");
    wait_flat(
        &nick,
        "Aviso: não existe .nick/docs/NS-1/plan.md. Informe outro caminho no campo do plano, \
         ou siga sem ele.",
    );
    nick.keep_screen("formulário do Dev com o aviso de plano ausente");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    assert_eq!(world.agents().len(), 1);
    assert_eq!(
        stage_of(&world, "NS-1"),
        "development",
        "opening a Dev advances the stage (NS-45)"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the tree (NS-38) ----

/// Criterion 3 of NS-38: from the module down to the terminal of a live agent only with the
/// arrows and Enter, through no other screen.
#[test]
fn from_the_module_to_the_terminal_of_a_live_agent_only_with_the_arrows_and_enter() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    // Back on the tree, every branch closed: up to the module (← on a leaf goes up; on an open
    // node it closes it).
    nick.send(SHORTCUT);
    wait_flat(&nick, "v agentes ativos (1)");
    for row in [
        "▾ NS-1",
        "▸ NS-1",
        "▾ ■ proj",
        "▸ ■ proj",
        "▾ ◆ auto_scrum",
        "▸ ◆ auto_scrum",
    ] {
        nick.send(LEFT);
        nick.wait_until(&format!("{row} selected"), || {
            nick.selected_row()
                .is_some_and(|(_, sel)| sel.contains(row))
        });
    }
    nick.keep_screen("árvore fechada no módulo");
    assert_eq!(nick.tree_rows()[1], "", "only the module on the tree");
    // → opens, ↓ goes down, → opens, ↓, →, ↓ and Enter: the terminal of the agent.
    let steps = [
        (RIGHT, "▾ ◆ auto_scrum"),
        (DOWN, "▸ ■ proj"),
        (RIGHT, "▾ ■ proj"),
        (DOWN, "▸ NS-1"),
        (RIGHT, "▾ NS-1"),
        (DOWN, "PO  ● vivo"),
    ];
    for (key, row) in steps {
        nick.send(key);
        nick.wait_until(&format!("{row:?} selected"), || {
            nick.selected_row()
                .is_some_and(|(_, sel)| sel.contains(row))
        });
    }
    nick.keep_screen("agente vivo selecionado na árvore");
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · FORA DA JAIL");
    nick.send(ENTER);
    nick.wait_for("Ctrl+\\ voltar à lista");
    wait_for_focus_border(&nick, true);
    nick.keep_screen("terminal do agente com o foco");
    nick.send(SHORTCUT);
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Decision 2 of NS-38: the shortcut from a node that is not a live agent goes to the last
/// agent shown (its node selected, the thick border on its panel), and again back to the tree
/// on the same agent.
#[test]
fn the_shortcut_from_a_ticket_goes_to_the_last_agent_and_back() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, false);
    // The ticket selected: no agent shown, its panel on the right.
    nick.send(LEFT);
    wait_flat(&nick, "p épico");
    nick.wait_for(" Ticket NS-1 ");
    nick.keep_screen("ticket selecionado com um agente vivo escondido");
    nick.send(SHORTCUT);
    nick.wait_for("Ctrl+\\ voltar à lista");
    nick.wait_for_panel("READY");
    wait_for_focus_border(&nick, true);
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("PO  ● vivo"), "the node of the agent: {row}");
    nick.send(SHORTCUT);
    wait_for_focus_border(&nick, false);
    wait_flat(&nick, "Enter ir ao terminal");
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("PO  ● vivo"), "the same agent: {row}");
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Moving the selection between the module, a project, a ticket and an agent, and the two
/// filters, resize no terminal: the claude gets no SIGWINCH (each one redraws it and marks a
/// hidden one). The fake prints a SIZE at the start and at each SIGWINCH.
#[test]
fn moving_on_the_tree_sends_no_sigwinch_to_claude() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.ticket(&world.root.join("proj"), "NS-2", "Segundo");
    let mut nick = spawn(&world, "winsize", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("SIZE 22 58");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    // The ticket, the project, the module, down again to the other ticket, the filters.
    // ← goes up from a leaf and closes an open node; → opens.
    for (key, help) in [
        (LEFT, "p épico"),
        (LEFT, "p épico"),
        (LEFT, "a novo ticket"),
        (LEFT, "a novo ticket"),
        (LEFT, "a adicionar projeto"),
        (LEFT, "a adicionar projeto"),
        (RIGHT, "a adicionar projeto"),
        (DOWN, "a novo ticket"),
        (RIGHT, "a novo ticket"),
        (DOWN, "p épico"),
        (RIGHT, "p épico"),
        (DOWN, "Enter ir ao terminal"),
        (DOWN, "p épico"),
        ("f", "f esconder ocultos"),
        ("v", "v mostrar tudo"),
        ("v", "v agentes ativos"),
        ("f", "f mostrar ocultos"),
        // The filter of the done ones (NS-54) resizes nothing either.
        ("d", "d mostrar concluídos"),
        ("d", "d esconder concluídos"),
        (DOWN, "Enter ir ao terminal"),
    ] {
        nick.send(key);
        wait_flat(&nick, help);
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    nick.wait_for_panel("SIZE 22 58");
    let panel = nick.panel();
    assert_eq!(panel.matches("SIZE").count(), 1, "never resized: {panel}");
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-63: the header of the agent has the title of its ticket between the key and the warning
/// (whole), and editing the title (`e`) shows the new one there without reopening the agent and
/// without a SIGWINCH to claude (one `SIZE` only), with the positive control of a real resize.
#[test]
fn editing_the_title_shows_it_in_the_header_and_sends_no_sigwinch_to_claude() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "winsize", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("SIZE 22 58");
    nick.wait_for_panel(&format!("proj · PO · NS-1 · Primeiro · {OFF_JAIL}"));
    nick.keep_screen("NS-63: o cabeçalho com o título do ticket, fora da jail");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.send(LEFT);
    wait_flat(&nick, "p épico");
    nick.send("e");
    nick.wait_for(" Editar título ");
    nick.send(&"\x7f".repeat("Primeiro".len()));
    // Long: counted in the size of the terminal, it would take one more row (a SIGWINCH).
    let title = "Título editado e longo o bastante para ser cortado no cabeçalho";
    nick.send(title);
    nick.send(ENTER);
    nick.wait_for_flat("Título atualizado: NS-1.");
    assert_eq!(world.tickets(Some(&proj))[0].1, title);
    nick.send(DOWN);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.wait_for_panel("proj · PO · NS-1 · Título editado e longo");
    // Only the title is cut, the warning is whole.
    nick.wait_for_panel(&format!("… · {OFF_JAIL}"));
    nick.keep_screen("NS-63: o título editado (longo, cortado) no cabeçalho, sem reabrir o agente");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let panel = nick.panel();
    assert!(
        !panel.contains("Primeiro"),
        "the old title is gone: {panel}"
    );
    assert_eq!(panel.matches("SIZE").count(), 1, "never resized: {panel}");
    // Control: a real resize does reach it.
    nick.resize(40, 120);
    nick.wait_for("SIZE 33 78");
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-63: the agent of an epic has the title of the epic in its header, and the title of the
/// epic edited (`e`) shows there too, without a SIGWINCH to claude (the opening of the agent of
/// `an_epic_from_its_creation_to_the_resume_of_its_agent`).
#[test]
fn the_agent_of_an_epic_has_the_title_of_the_epic_in_its_header() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.epic(&proj, "EPIC-1", "Plano longo", &[]);
    let mut nick = spawn(&world, "winsize", &[]);
    nick.open_project("proj");
    nick.select("EPIC-1");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "PO - Conversar para definir ticket");
    // NS-67: the subject comes from the fake EDITOR; saved, it goes on to the preview.
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
    nick.wait_for_panel("SIZE 22 58");
    nick.wait_for_panel(&format!("proj · PO · EPIC-1 · Plano longo · {OFF_JAIL}"));
    nick.keep_screen("NS-63: o cabeçalho do agente de épico com o título do épico");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.select("EPIC-1");
    nick.send("e");
    nick.wait_for(" Editar título do épico ");
    nick.send(&"\x7f".repeat("Plano longo".len()));
    nick.send("Plano novo");
    nick.send(ENTER);
    nick.wait_for_flat("Título atualizado: EPIC-1.");
    nick.send(DOWN);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.wait_for_panel(&format!("proj · PO · EPIC-1 · Plano novo · {OFF_JAIL}"));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let panel = nick.panel();
    assert!(
        !panel.contains("Plano longo"),
        "the old title is gone: {panel}"
    );
    assert_eq!(panel.matches("SIZE").count(), 1, "never resized: {panel}");
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The panel on the right of each kind of node, beside a live agent and an ended one (the
/// screens of the validation of NS-38 come from here, with `NICK_TEST_SCREENS`).
#[test]
fn each_kind_of_node_has_its_panel_and_its_help() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.ticket(&proj, "NS-2", "Segundo");
    world.hide_ticket(&proj, "NS-2");
    let mut nick = spawn(&world, "sleep", &[]);
    nick.wait_for(" Navegação ");
    nick.wait_for("Projetos: 1");
    nick.keep_screen("módulo fechado, sem agente (sempre lado a lado)");
    // An ended agent (the first) and a live one (the second), both of NS-1.
    open_tickets(&mut nick, "proj");
    nick.keep_screen("ticket selecionado, sem agente");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    nick.send(SHORTCUT);
    wait_flat(&nick, "x encerrar");
    nick.send("x");
    nick.wait_for("(s/N)");
    nick.send("s");
    wait_flat(&nick, "O agente proj · PO · NS-1 foi encerrado.");
    nick.select("NS-1");
    open_agent(&mut nick, 1);
    nick.wait_for_panel("READY");
    nick.keep_screen("agente vivo com o foco no terminal");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.keep_screen("agente vivo com o foco na árvore");
    for (label, title, help, screen) in [
        (
            "PO  parado",
            " Agente ",
            "↑/↓ mover · r retomar · o arquivar · Delete apagar · ← subir",
            "agente parado",
        ),
        ("NS-1", " Ticket NS-1 ", "p épico", "ticket com agentes"),
        ("proj", " Projeto proj ", "a novo ticket", "projeto"),
        (
            "auto_scrum",
            " auto_scrum ",
            "a adicionar projeto",
            "módulo",
        ),
    ] {
        nick.select(label);
        nick.wait_for(title);
        wait_flat(&nick, help);
        nick.keep_screen(&format!(
            "{screen} selecionado, com um agente vivo escondido"
        ));
    }
    nick.wait_for("Agentes vivos neste nick: 1");
    // The filters: the hidden ticket shows; only the live branches.
    nick.send("f");
    nick.wait_for(" Navegação (com ocultos) ");
    // The end cut at 40 columns (NS-34): `[Aberto]` is longer than the `[PO]` of before (NS-45),
    // and a row not selected that does not fit ends in `…` (NS-55).
    nick.wait_for("NS-2  [Aberto]  Segundo  [ocu…");
    nick.keep_screen("filtro de ocultos");
    nick.send("v");
    nick.wait_for(" Navegação (com ocultos) (só ativos) ");
    nick.keep_screen("filtro de ocultos e de agentes ativos");
    nick.send("f");
    nick.wait_for(" Navegação (só ativos) ");
    assert!(!nick.screen().contains("NS-2"), "{}", nick.screen());
    assert!(
        !nick.screen().contains("PO  parado"),
        "only the live agents"
    );
    nick.keep_screen("filtro de agentes ativos");
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Removing a project ends its agents (decision of the user after the NS-38): the live one of
/// this nick dies with its group, its record and its lock go, the project and its files stay
/// out of it (no file of the project is touched).
#[test]
fn removing_a_project_ends_its_live_agent() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    let group = pids(&world);
    assert!(group.iter().all(|p| alive(*p)));
    let session = world.agents()[0].0.clone();
    let before = common::snapshot(&proj);
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.select("proj");
    wait_flat(&nick, "r remover");
    nick.send("r");
    wait_flat(
        &nick,
        "O agente vivo dele neste nick será encerrado. O ticket dele será apagado do banco. O \
         agente registrado dele será apagado do banco. (s/N)",
    );
    nick.keep_screen("remover projeto com um agente vivo");
    nick.send("s");
    wait_flat(
        &nick,
        "Projeto removido do nick: proj. Nenhum arquivo foi apagado. O agente proj · PO · NS-1 \
         foi encerrado.",
    );
    for pid in group {
        wait_dead(&nick, pid);
    }
    assert_eq!(world.stored(), Vec::<PathBuf>::new());
    assert_eq!(world.agents(), []);
    assert!(!lock_of(&world, &session).exists(), "the lock is gone");
    assert_eq!(
        common::snapshot(&proj),
        before,
        "no file of the project touched"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0), "no agent left: q quits at once");
}

// ---- resuming and archiving the agents (NS-39) ----

/// The file where claude keeps the conversation `session` of a session run at `proj`: under the
/// HOME of the world (no CLAUDE_CONFIG_DIR: the environment is clean), the physical path of the
/// project with every character but A-Z, a-z and 0-9 as "-".
fn conversation_file(world: &World, proj: &Path, session: &str) -> PathBuf {
    let dir: String = fs::canonicalize(proj)
        .unwrap()
        .display()
        .to_string()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    world
        .home()
        .join(".claude/projects")
        .join(dir)
        .join(format!("{session}.jsonl"))
}

/// Writes the conversation of `session` (as claude would).
fn keep_conversation(world: &World, proj: &Path, session: &str) {
    let file = conversation_file(world, proj, session);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, "{}\n").unwrap();
}

/// Opens the PO agent (`po_discussion`) on NS-1 of `proj`, whose fake claude (mode `echo`, one
/// byte) is ended by a key: its node is left selected, stopped. Returns its session id.
fn open_and_stop(nick: &mut Nick, world: &World) -> String {
    open_tickets(nick, "proj");
    open_agent(nick, 0);
    nick.wait_for("READY");
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.wait_for_flat("r retomar");
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("PO  parado"), "{row}");
    world.agents()[0].0.clone()
}

/// The argv of a resume of `session` named `name`: no prompt after the name.
fn assert_resumed(world: &World, session: &str, name: &str) {
    let argv = read(&logs(world).claude);
    assert!(
        argv.ends_with(&format!("--resume\n{session}\n--name\n{name}\n")),
        "{argv}"
    );
    assert!(!argv.contains("--session-id"), "{argv}");
}

#[test]
fn a_stopped_agent_is_resumed_in_its_conversation() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    let session = open_and_stop(&mut nick, &world);
    nick.keep_screen("nó parado selecionado, com o painel");
    assert_eq!(world.agents()[0].3, "stopped");
    keep_conversation(&world, &proj, &session);
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat("O agente proj · PO · NS-1 foi retomado.");
    assert_resumed(&world, &session, "proj · PO · NS-1");
    assert_eq!(world.agents().len(), 1, "the same agent, no new row");
    assert_eq!(world.agents()[0].3, "active");
    assert!(world.agents_dir().join(format!("{session}.lock")).is_file());
    nick.keep_screen("agente retomado, com o foco no terminal");
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("PO  ● vivo"), "{row}");
    // It ends as any agent.
    nick.send(ENTER);
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    assert_eq!(world.agents()[0].3, "stopped");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-61, D6: rejecting a ticket with a live agent warns on the confirmation which one ends,
/// writes the stage and then ends it (record and session), saying so on the bar; `r` on it is
/// refused while the ticket is rejected, and works again after `m` takes it out.
#[test]
fn rejecting_a_ticket_with_a_live_agent_warns_and_ends_it() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    let session = world.agents()[0].0.clone();
    assert_eq!(world.agents()[0].3, "active");
    let group = pids(&world);
    assert!(!group.is_empty() && group.iter().all(|p| alive(*p)));
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    nick.select("NS-1  [PO]");
    nick.wait_for("Etapa atual: PO");
    nick.send("m");
    nick.wait_for("Para qual etapa?");
    nick.choose_in_dialog(DOWN, "Rejeitado");
    nick.send(ENTER);
    nick.wait_for("Motivo da rejeição (até 120 caracteres):");
    nick.send("duplicado do NS-2");
    nick.send(ENTER);
    nick.wait_for_flat("Rejeitar o ticket NS-1 (de PO)? Motivo: duplicado do NS-2 (s/N)");
    nick.wait_for_flat("Aviso: o agente proj · PO · NS-1 será encerrado.");
    nick.keep_screen("confirmação da rejeição com agente vivo");
    assert_eq!(world.agents()[0].3, "active", "nothing before the s");
    assert!(
        group.iter().all(|p| alive(*p)),
        "no process ended before the s"
    );
    nick.send("s");
    nick.wait_for_flat(
        "Etapa do ticket NS-1: PO → Rejeitado. O agente proj · PO · NS-1 foi encerrado.",
    );
    // The session itself ended (the loop ran terminate_all), not only its record.
    for pid in group {
        wait_dead(&nick, pid);
    }
    nick.wait_until("the agent to stop", || world.agents()[0].3 == "stopped");
    assert!(
        !world.agents_dir().join(format!("{session}.lock")).exists(),
        "its lock released"
    );
    nick.wait_for("NS-1  [✗ Rejeitado]");
    nick.keep_screen("rejeitado: agente encerrado e barra");
    // The resume is refused while it is rejected.
    keep_conversation(&world, &proj, &session);
    nick.select("PO  parado");
    nick.send("r");
    nick.wait_for_flat("ticket rejeitado: mude a etapa com m antes de abrir um agente");
    assert_eq!(world.agents()[0].3, "stopped");
    nick.keep_screen("r recusado no ticket rejeitado");
    // m → PO, and r works again.
    nick.select("NS-1  [✗ Rejeitado]");
    nick.send("m");
    nick.wait_for("> Rejeitado (atual)");
    nick.choose_in_dialog(common::UP, "PO");
    nick.send(ENTER);
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for_flat("Etapa do ticket NS-1: Rejeitado → PO.");
    nick.select("PO  parado");
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat("O agente proj · PO · NS-1 foi retomado.");
    assert_eq!(world.agents()[0].3, "active");
    nick.keep_screen("retomado depois de sair do Rejeitado");
    nick.send(SHORTCUT);
    nick.send("q");
    nick.wait_for("(s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the resume follows the session the conversation went on in (NS-50) ----

/// The record claude appends to the file of a session when it goes on with the conversation in
/// another one (the real format, claude 2.1.328).
fn continued_record(from: &str, to: &str) -> String {
    format!(
        "{{\"type\":\"continued-in\",\"timestamp\":\"2026-11-21T14:41:33.908Z\",\
         \"sessionId\":\"{from}\",\"continuedInSessionId\":\"{to}\"}}\n"
    )
}

/// The `resume_session_id` of every agent, by id.
fn resume_sessions(world: &World) -> Vec<Option<String>> {
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let mut stmt = db
        .connection()
        .prepare("SELECT resume_session_id FROM agents ORDER BY id")
        .unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_resume_follows_the_chain_of_sessions_and_the_next_one_starts_from_its_end() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    // The chain under CLAUDE_CONFIG_DIR (not the HOME of the world).
    let config = world.home().join("outra config");
    let config_env = config.display().to_string();
    let env = [
        ("FAKE_CLAUDE_READ_BYTES", "1"),
        ("CLAUDE_CONFIG_DIR", config_env.as_str()),
    ];
    let name = "proj · PO · NS-1";
    let mut nick = spawn(&world, "echo", &env);
    let session = open_and_stop(&mut nick, &world);
    let b = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a61";
    let c = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a62";
    let file = |s: &str| {
        let home_file = conversation_file(&world, &proj, s);
        config
            .join("projects")
            .join(home_file.parent().unwrap().file_name().unwrap())
            .join(format!("{s}.jsonl"))
    };
    fs::create_dir_all(file(&session).parent().unwrap()).unwrap();
    // A → B, with conversation after the record (it is followed anyway); B → C.
    fs::write(
        file(&session),
        format!(
            "{{}}\n{}{{\"type\":\"user\"}}\n",
            continued_record(&session, b)
        ),
    )
    .unwrap();
    fs::write(file(b), continued_record(b, c)).unwrap();
    fs::write(file(c), "{}\n").unwrap();
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat(&format!(
        "O agente {name} foi retomado. A conversa tinha continuado em outra sessão do claude \
         ({c}), e o nick passou a usá-la."
    ));
    nick.keep_screen("retomada que seguiu a cadeia de sessões (A → B → C)");
    assert_resumed(&world, c, name);
    assert_eq!(
        world.agents()[0].0,
        session,
        "the session of the opening stays"
    );
    assert_eq!(world.agents()[0].3, "active");
    assert_eq!(resume_sessions(&world), [Some(c.to_string())]);
    assert!(
        lock_of(&world, &session).is_file(),
        "the lock of the opening"
    );
    assert!(!lock_of(&world, c).exists());
    nick.send("z");
    nick.wait_for(&format!("O agente {name} terminou."));
    nick.wait_for_flat("Sessão na abertura");
    nick.keep_screen("painel do agente parado, com a sessão nova e a da abertura");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    // Closing and opening the nick again: the resume starts from C, without the chain (the files
    // of A and B are gone, so following it again would find nothing).
    fs::remove_file(file(&session)).unwrap();
    fs::remove_file(file(b)).unwrap();
    fs::remove_file(logs(&world).claude).unwrap();
    let mut again = spawn(&world, "echo", &env);
    open_tickets(&mut again, "proj");
    again.open_node("NS-1");
    again.select("PO  parado");
    again.send("r");
    again.wait_for("READY");
    again.wait_for_flat(&format!("O agente {name} foi retomado."));
    assert!(
        !again.flat_screen().contains("outra sessão"),
        "{}",
        again.flat_screen()
    );
    assert_resumed(&world, c, name);
    assert_eq!(resume_sessions(&world), [Some(c.to_string())]);
    again.send("z");
    again.wait_for(&format!("O agente {name} terminou."));
    again.send("q");
    assert_eq!(again.wait_exit(), Some(0));
}

/// Without the record, the resume is the one of before: `--resume <the session stored>`.
#[test]
fn a_resume_without_the_record_resumes_the_session_stored() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    let session = open_and_stop(&mut nick, &world);
    keep_conversation(&world, &proj, &session);
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat("O agente proj · PO · NS-1 foi retomado.");
    assert!(!nick.flat_screen().contains("outra sessão"));
    assert_resumed(&world, &session, "proj · PO · NS-1");
    assert_eq!(resume_sessions(&world), [None]);
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn closing_and_opening_the_nick_resumes_nothing_until_r() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    let session = world.agents()[0].0.clone();
    nick.send(SHORTCUT);
    nick.send("q");
    nick.wait_for("Encerrar e sair? (s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(world.agents()[0].3, "stopped");
    fs::remove_file(logs(&world).claude).unwrap();
    // Opening again: the node is stopped, and no claude was launched.
    let mut again = spawn(&world, "sleep", &[]);
    open_tickets(&mut again, "proj");
    again.open_node("NS-1");
    again.select("PO  parado");
    assert!(!logs(&world).claude.exists(), "opening resumes nothing");
    assert_eq!(world.agents()[0].3, "stopped");
    keep_conversation(&world, &proj, &session);
    again.send("r");
    again.wait_for("READY");
    assert_resumed(&world, &session, "proj · PO · NS-1");
    again.send(SHORTCUT);
    again.send("q");
    again.wait_for("Encerrar e sair? (s/N)");
    again.send("s");
    assert_eq!(again.wait_exit(), Some(0));
}

#[test]
fn the_resume_uses_the_config_of_now() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    let session = open_and_stop(&mut nick, &world);
    assert!(!logs(&world).jail.exists(), "opened out of the jail");
    fs::write(proj.join(".nick/nick.conf"), "JAIL_ENABLED=\"true\"\n").unwrap();
    keep_conversation(&world, &proj, &session);
    nick.send("r");
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · na jail");
    nick.wait_for("READY");
    let jail = read(&logs(&world).jail);
    assert!(jail.contains(&format!("--resume\n{session}\n")), "{jail}");
    assert_resumed(&world, &session, "proj · PO · NS-1");
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_lost_conversation_opens_nothing_and_the_agent_can_be_archived_and_back() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    let session = open_and_stop(&mut nick, &world);
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for(" Conversa não encontrada ");
    nick.wait_for_flat("não existe mais no claude");
    nick.wait_for_flat("a arquivar · n abrir novo agente nesta etapa · Esc cancelar");
    nick.keep_screen("diálogo da conversa perdida");
    assert!(!logs(&world).claude.exists(), "no PTY opened");
    nick.send("a");
    nick.wait_for_flat("O agente proj · PO · NS-1 foi arquivado.");
    assert_eq!(world.agents()[0].3, "archived");
    assert!(
        !nick.tree_rows().iter().any(|row| row.contains("PO  ")),
        "out of the tree: {}",
        nick.screen()
    );
    // The tree still answers, and the archived one shows with `f`.
    nick.send("f");
    nick.wait_for("PO  [arquivado]");
    nick.select("PO  [arquivado]");
    nick.wait_for_flat("o desarquivar");
    nick.keep_screen("agente arquivado com o filtro f, com o painel");
    nick.send("r");
    nick.wait_for_flat("está arquivado. Desarquive (o) antes de retomar.");
    nick.send("o");
    nick.wait_for_flat("O agente proj · PO · NS-1 voltou para parado.");
    assert_eq!(world.agents()[0].3, "stopped");
    keep_conversation(&world, &proj, &session);
    nick.send("r");
    nick.wait_for("READY");
    assert_resumed(&world, &session, "proj · PO · NS-1");
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn an_agent_active_in_another_nick_is_not_resumed_here() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.active_agent(&proj, "NS-1", "vivo");
    // Another nick holds its lock (the mold of
    // an_agent_whose_lock_another_nick_holds_stays_active).
    nick::paths::create_state_dir(&world.agents_dir()).unwrap();
    let lock = fs::File::create(world.agents_dir().join("vivo.lock")).unwrap();
    lock.lock().unwrap();
    keep_conversation(&world, &proj, "vivo");
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    nick.open_node("NS-1");
    nick.select("PO  ativo em outro nick");
    nick.wait_for_flat("Ativo em outro nick: feche-o lá para retomar aqui.");
    nick.keep_screen("agente ativo em outro nick, com o painel");
    nick.send("r");
    nick.wait_for_flat("O agente x está ativo em outro nick e não pode ser retomado aqui.");
    assert!(!logs(&world).claude.exists(), "nothing launched");
    assert_eq!(world.agents()[0].3, "active");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    drop(lock);
}

#[test]
fn a_resume_after_the_id_changed_tells_the_new_folder() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    let session = open_and_stop(&mut nick, &world);
    nick.select("NS-1");
    nick.send("i");
    nick.wait_for(" Editar ID ");
    nick.send("\x7f\x7f\x7f\x7f");
    nick.send("NS-9");
    nick.send(ENTER);
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for_flat("ID atualizado: NS-1 → NS-9.");
    nick.select("PO  parado");
    nick.wait_for_flat("ID na abertura: NS-1");
    nick.keep_screen("agente parado depois de editar o ID do ticket");
    keep_conversation(&world, &proj, &session);
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat("Ele foi avisado de que a pasta agora é .nick/docs/NS-9/.");
    let argv = read(&logs(&world).claude);
    assert!(argv.contains("--append-system-prompt\n"), "{argv}");
    assert!(argv.contains(".nick/docs/NS-9/"), "{argv}");
    assert_resumed(&world, &session, "proj · PO · NS-1");
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The production code of the sources of src/ (without the `mod tests` and the comments), with
/// the name of each file.
fn production_sources() -> Vec<(String, String)> {
    sources()
        .into_iter()
        .map(|(name, source)| {
            let code = source.split("#[cfg(test)]").next().unwrap_or("");
            let code: Vec<&str> = code
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            (name, code.join("\n"))
        })
        .collect()
}

/// A fixed piece of the notice of the new ID (NS-39): the text is prompt, only in src/prompt.rs
/// (in bash until the NS-78).
const ID_NOTICE_PIECE: &str = "depois que esta conversa começou";

#[test]
fn the_notice_of_the_new_id_is_only_in_src_prompt_rs() {
    for (name, code) in production_sources() {
        if Path::new(&name).ends_with("src/prompt.rs") {
            continue;
        }
        assert!(!code.contains(ID_NOTICE_PIECE), "{name}");
    }
    // Positive control: the piece is the text of the notice of prompt.rs.
    let notice = prompt::resume_id_notice(b"NS-1", b"NS-9", Holder::Ticket);
    assert!(String::from_utf8(notice).unwrap().contains(ID_NOTICE_PIECE));
}

/// `"ended"`/`'ended'` in `code`.
fn ended_literals(code: &str) -> usize {
    code.matches("\"ended\"").count() + code.matches("'ended'").count()
}

#[test]
fn no_rust_source_writes_the_state_ended() {
    for (name, code) in production_sources() {
        if name.ends_with("db/migrations.rs") {
            continue;
        }
        assert_eq!(ended_literals(&code), 0, "{name}");
    }
    // Positive controls: the migrations name it (the comment of the 3 and the UPDATE of the 6),
    // and the filter finds both quotes.
    let migrations = sources()
        .into_iter()
        .find(|(name, _)| name.ends_with("db/migrations.rs"))
        .expect("db/migrations.rs is read")
        .1;
    assert_eq!(ended_literals(&migrations), 2);
    assert_eq!(ended_literals("state = 'ended' or \"ended\""), 2);
}

// ---- the epics (NS-40) ----

/// From the node of the project `proj`, `n` and the dialog answered: the epic `key` created and
/// selected.
fn new_epic(nick: &mut Nick, title: &str, key: &str) {
    nick.select("proj");
    nick.send("n");
    nick.wait_for(" Novo épico ");
    nick.send(title);
    nick.send(TAB);
    nick.send(key);
    nick.send(ENTER);
    nick.wait_for_flat(&format!("Épico criado: {key} — {title}."));
}

#[test]
fn an_epic_from_its_creation_to_the_resume_of_its_agent() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    nick.open_project("proj");
    new_epic(&mut nick, "Plano longo", "EPIC-1");
    let (_, row) = nick.selected_row().expect("the epic selected");
    assert!(row.contains("EPIC-1  [épico]  [aberto]  Pla"), "{row}");
    nick.wait_for_flat("Agentes do épico: só PO e Tech Leader.");
    nick.keep_screen("painel do épico");
    // `g`: only the types of PO and Tech Leader.
    assert!(open_menu(&mut nick));
    let screen = nick.screen();
    assert!(screen.contains("Épico EPIC-1 — Plano longo"), "{screen}");
    assert!(
        !screen.contains("Desenvolvimento") && !screen.contains("Review"),
        "{screen}"
    );
    choose_type(&mut nick, "PO - Conversar para definir ticket");
    // NS-67: the subject comes from the fake EDITOR; saved, it goes on to the preview.
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
    nick.wait_for("READY");
    let argv = read(&logs(&world).claude);
    assert!(argv.contains("--name\nproj · PO · EPIC-1\n"), "{argv}");
    let session = world.agents()[0].0.clone();
    nick.send("z");
    nick.wait_for("O agente proj · PO · EPIC-1 terminou.");
    nick.wait_for_flat("r retomar");
    let rows = nick.tree_rows();
    let at = |label: &str| rows.iter().position(|r| r.contains(label)).unwrap();
    assert!(
        at("EPIC-1  [épico]") < at("PO  parado"),
        "the agent under the epic: {rows:?}"
    );
    assert!(
        at("PO  parado") < at("NS-1"),
        "the agents of the epic before the tickets: {rows:?}"
    );
    nick.keep_screen("árvore com o épico aberto: o agente do épico (parado) e o ticket sem épico");
    keep_conversation(&world, &proj, &session);
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat("O agente proj · PO · EPIC-1 foi retomado.");
    assert_resumed(&world, &session, "proj · PO · EPIC-1");
    nick.send("z");
    nick.wait_for("O agente proj · PO · EPIC-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn epic_plan_from_path_opens_and_resumes_as_po() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    nick.open_project("proj");
    new_epic(&mut nick, "Plano longo", "EPIC-1");
    assert!(open_menu(&mut nick));
    nick.keep_screen("NS-66 menu do épico");
    choose_type(&mut nick, "PO - Criar ou revisar plano do épico");
    nick.wait_for("Caminho de um plano existente");
    nick.send(TAB);
    nick.send(TAB);
    nick.send("fonte.md");
    nick.wait_for("fonte.md");
    nick.keep_screen("NS-66 formulário");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("\x1b[F");
    nick.wait_for("fonte.md");
    nick.keep_screen("NS-66 entrada na prévia");
    for _ in 0..12 {
        nick.send("\x1b[A");
    }
    nick.wait_for(".nick/docs/EPIC-1/po_plan.md");
    nick.keep_screen("NS-66 destino na prévia");
    nick.send("s");
    nick.wait_for("READY");
    let (session, stage, ..) = world.agents().remove(0);
    assert_eq!(stage, "po");
    nick.send("z");
    nick.wait_for("O agente proj · PO · EPIC-1 terminou.");
    keep_conversation(&world, &proj, &session);
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for("READY");
    assert_resumed(&world, &session, "proj · PO · EPIC-1");
    nick.keep_screen("NS-66 retomada");
    nick.send("z");
    nick.wait_for("O agente proj · PO · EPIC-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn moving_a_ticket_with_a_live_agent_touches_no_file_and_the_agent_goes_on() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.epic(&proj, "EPIC-1", "Plano longo", &[]);
    fs::create_dir_all(proj.join(".nick/docs/NS-1")).unwrap();
    fs::create_dir_all(proj.join(".nick/docs/EPIC-1")).unwrap();
    let mut nick = spawn(&world, "sleep", &[]);
    nick.open_project("proj");
    nick.select("NS-1");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    let pid = pids(&world)[0];
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    nick.select("NS-1");
    let before = common::snapshot(&proj);
    nick.send("p");
    nick.wait_for(" Mover ticket ");
    nick.wait_for_flat("Sem épico (atual)");
    nick.keep_screen("diálogo Mover ticket");
    nick.send(DOWN);
    nick.send(ENTER);
    nick.wait_for_flat("Ticket NS-1 movido para o épico EPIC-1.");
    assert_eq!(
        common::snapshot(&proj),
        before,
        "no file of the project touched"
    );
    assert!(alive(pid), "the agent goes on");
    assert_eq!(world.agents()[0].3, "active");
    // Reachable by the shortcut, now under the epic.
    nick.send(SHORTCUT);
    nick.wait_for_flat(&format!("{} voltar à lista", "Ctrl+\\"));
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    let rows = nick.tree_rows();
    let at = |label: &str| rows.iter().position(|r| r.contains(label)).unwrap();
    assert!(
        at("EPIC-1  [épico]") < at("NS-1") && at("NS-1") < at("PO  ● vivo"),
        "{rows:?}"
    );
    nick.keep_screen("agente na profundidade 4 (ticket dentro do épico)");
    nick.select("NS-1");
    nick.wait_for_flat("Épico: EPIC-1 — Plano longo");
    nick.keep_screen("painel do ticket com épico");
    nick.send("q");
    nick.wait_for("(s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn hiding_an_epic_is_refused_with_a_live_agent_and_then_takes_and_brings_back_the_branch() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.ticket(&proj, "NS-2", "Segundo");
    world.hide_ticket(&proj, "NS-2");
    world.epic(&proj, "EPIC-1", "Plano longo", &["NS-1", "NS-2"]);
    let before = world.tickets(Some(&proj));
    let mut nick = spawn(&world, "sleep", &[]);
    nick.open_project("proj");
    nick.open_node("EPIC-1");
    nick.select("NS-1");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    nick.select("EPIC-1");
    nick.send("o");
    nick.wait_for_flat(
        "O épico EPIC-1 tem 1 agente ativo (no épico ou nos tickets dele). Encerre-os antes de \
         ocultar.",
    );
    assert!(!nick.screen().contains("(s/N)"), "no dialog");
    nick.keep_screen("recusa de ocultar o épico com agente ativo");
    nick.select("PO  ● vivo");
    nick.send("x");
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for_flat("foi encerrado.");
    nick.select("EPIC-1");
    nick.send("o");
    nick.wait_for_flat("O ramo inteiro (2 tickets) sai da árvore e volta com f. (s/N)");
    nick.send("s");
    nick.wait_for_flat("Épico ocultado: EPIC-1.");
    nick.wait_until("the branch out of the tree", || {
        !nick
            .tree_rows()
            .iter()
            .any(|r| r.contains("[épico]") || r.contains("NS-1  [PO]"))
    });
    nick.send("f");
    // The `[oculto]` is past the 38 columns at depth 2 (the end of a row is cut, NS-34, in `…`
    // when not selected, NS-55).
    nick.wait_for(" Navegação (com ocultos) ");
    nick.wait_for_tree("EPIC-1  [épico]  [aberto]  Pl…");
    nick.keep_screen("épico oculto com f");
    nick.select("EPIC-1");
    nick.send("o");
    nick.wait_for_flat("Épico restaurado: EPIC-1.");
    assert_eq!(
        world.tickets(Some(&proj)),
        before,
        "every ticket as it was (NS-2 still hidden)"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_real_version_6_database_opens_migrated_with_the_tree_of_before() {
    let world = World::new();
    let proj = world.project("proj", &["JAIL_ENABLED=\"false\""]);
    nick::paths::create_state_dir(world.db_path().parent().unwrap()).unwrap();
    {
        let old = nick::db::Db::open_with(&world.db_path(), &nick::db::migrations::MIGRATIONS[..6])
            .unwrap();
        let canonical = fs::canonicalize(&proj).unwrap();
        let p = old
            .insert_project("auto_scrum", "proj", canonical.to_str().unwrap())
            .unwrap();
        let conn = old.connection();
        conn.execute(
            "INSERT INTO tickets (project_id, key, is_provisional, title, created_at) \
             VALUES (?1, 'NS-1', 0, 'Primeiro', '2026-11-20T10:00:00Z')",
            [p.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agents (ticket_id, stage, session_id, name, opened_at, state, opened_key) \
             VALUES (1, 'po', 's-1', 'proj · PO · NS-1', '2026-11-20T10:00:00Z', 'stopped', 'NS-1')",
            [],
        )
        .unwrap();
        let version: u32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 6);
    }
    let mut nick = spawn(&world, "sleep", &[]);
    nick.open_project("proj");
    nick.open_node("NS-1");
    nick.wait_for_tree("PO  parado");
    let rows: Vec<String> = nick
        .tree_rows()
        .into_iter()
        .filter(|r| !r.trim().is_empty())
        .collect();
    assert!(
        !rows.iter().any(|r| r.contains("[épico]")),
        "no epic: {rows:?}"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let version: u32 = db
        .connection()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 26);
    assert_eq!(world.agents()[0].3, "stopped");
}

// ---- the stage "Aberto", the colors and the advance on the opening (NS-45) ----

/// The colors of the 16 and of the 256 palettes, as `vt100` reads them from crossterm.
const WHITE: vt100::Color = vt100::Color::Idx(15);
const BLUE: vt100::Color = vt100::Color::Idx(12);
const ORANGE: vt100::Color = vt100::Color::Idx(208);
const PURPLE: vt100::Color = vt100::Color::Idx(5);

#[test]
fn opening_new_agents_advances_the_stage_and_each_stage_has_its_color() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    world.epic(&proj, "EPIC-1", "Plano longo", &[]);
    let mut nick = spawn(&world, "sleep", &[]);
    nick.open_project("proj");
    // The epic: the ID and the title in purple, `[épico]` with no color. Not selected, its end
    // is in `…` (NS-55).
    nick.wait_for_tree("EPIC-1  [épico]  [aberto]  Pl…");
    assert_eq!(nick.color_at("EPIC-1  [épico]", 0), PURPLE, "the ID");
    assert_eq!(
        nick.color_at("EPIC-1  [épico]  [aberto]  Pl…", 27),
        PURPLE,
        "the title"
    );
    assert_eq!(nick.color_at("EPIC-1  [épico]", 8), vt100::Color::Default);
    // The ticket created before: in Aberto, white.
    nick.select("NS-1");
    nick.wait_for_tree("NS-1  [Aberto]  Primeiro");
    assert_eq!(nick.color_at("NS-1  [Aberto]", 6), WHITE);
    assert_eq!(nick.color_at("NS-1  [Aberto]", 0), vt100::Color::Default);
    nick.wait_for("Etapa atual: Aberto");
    assert_eq!(nick.color_at("Etapa atual: Aberto", 13), WHITE);
    nick.keep_screen("ticket em Aberto (branco) e épico (roxo)");
    // A new PO agent: the ticket goes to PO, in blue, by the opening of the agent.
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    wait_flat(
        &nick,
        "Etapa do ticket NS-1: Aberto → PO (abertura de agente).",
    );
    nick.send(SHORTCUT);
    nick.wait_for_tree("NS-1  [PO]  Primeiro");
    assert_eq!(nick.color_at("NS-1  [PO]", 6), BLUE);
    nick.select("NS-1  [PO]");
    nick.wait_for("Aberto → PO  (abertura de");
    assert_eq!(nick.color_at("Etapa atual: PO", 13), BLUE);
    nick.keep_screen("ticket em PO (azul) depois de abrir o agente PO");
    // A new Dev agent: to Dev, in orange.
    open_agent(&mut nick, 2);
    nick.wait_for("READY");
    wait_flat(
        &nick,
        "Etapa do ticket NS-1: PO → Dev (abertura de agente).",
    );
    nick.send(SHORTCUT);
    nick.wait_for_tree("NS-1  [Dev]  Primeiro");
    assert_eq!(nick.color_at("NS-1  [Dev]", 6), ORANGE);
    nick.select("NS-1  [Dev]");
    nick.wait_for("PO → Dev  (abertura de");
    assert_eq!(nick.color_at("Etapa atual: Dev", 13), ORANGE);
    nick.keep_screen("ticket em Dev (laranja) depois de abrir o agente Dev");
    assert_eq!(stage_of(&world, "NS-1"), "development");
    // A new PO agent again: an earlier stage, nothing changes.
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    assert!(
        nick.flat_screen().contains("NS-1  [Dev]"),
        "{}",
        nick.screen()
    );
    assert_eq!(stage_of(&world, "NS-1"), "development");
    nick.send("q");
    nick.wait_for("(s/N)");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(
        stage_of(&world, "NS-1"),
        "development",
        "the way out changes nothing"
    );
}

/// A fixed piece of the notice of the new ID of an epic (NS-40): prompt, so only in
/// src/prompt.rs (in bash until the NS-78).
const EPIC_NOTICE_PIECE: &str = "A pasta do épico agora é";

#[test]
fn the_notice_of_the_new_id_of_an_epic_is_only_in_src_prompt_rs() {
    for (name, code) in production_sources() {
        if Path::new(&name).ends_with("src/prompt.rs") {
            continue;
        }
        assert!(!code.contains(EPIC_NOTICE_PIECE), "{name}");
    }
    let notice = prompt::resume_id_notice(b"E-1", b"E-2", Holder::Epic);
    assert!(
        String::from_utf8(notice)
            .unwrap()
            .contains(EPIC_NOTICE_PIECE),
        "positive control"
    );
}

/// The writes of `tickets.epic_id` and the calls of `set_ticket_epic` in `code` (NS-40).
fn epic_moves(code: &str) -> (usize, usize) {
    (
        code.matches("UPDATE tickets SET epic_id").count(),
        code.matches("set_ticket_epic(").count(),
    )
}

#[test]
fn only_move_ticket_moves_a_ticket_between_epics() {
    let mut calls = Vec::new();
    for (name, code) in production_sources() {
        let (updates, sets) = epic_moves(&code);
        if !name.contains("/db/") {
            assert_eq!(updates, 0, "{name}: no UPDATE of epic_id out of src/db/");
        }
        if sets > 0 {
            calls.push((name, sets));
        }
    }
    calls.sort();
    let calls: Vec<(String, usize)> = calls
        .into_iter()
        .map(|(name, n)| (name.rsplit("src/").next().unwrap().to_string(), n))
        .collect();
    assert_eq!(
        calls,
        [("db/mod.rs".to_string(), 1), ("epics.rs".to_string(), 1)],
        "the definition and the one call, in epics::move_ticket"
    );
    let epics = production_sources()
        .into_iter()
        .find(|(name, _)| name.ends_with("epics.rs"))
        .unwrap()
        .1;
    let start = epics.find("pub fn move_ticket").expect("move_ticket");
    assert!(
        epics[start..].contains("set_ticket_epic("),
        "inside move_ticket"
    );
    // Positive control: the filter finds both.
    assert_eq!(
        epic_moves("db.set_ticket_epic(1, None); \"UPDATE tickets SET epic_id = 1\""),
        (1, 1)
    );
}

/// The writes of a ticket that could break the rule of a done epic (NS-54, D3): a new ticket, its
/// stage and its epic.
const TICKET_WRITES: [&str; 3] = [
    "INSERT INTO tickets",
    "UPDATE tickets SET epic_id",
    "UPDATE tickets SET stage",
];

/// Each write of `TICKET_WRITES` in `code`, with the name of the function it is in (the last
/// `fn <name>` before it). The code is read with its whitespace collapsed and the `\` of the
/// string continuations taken out, and the writes in any spelling (review of the NS-54, P4): a
/// new ticket by any `... INTO tickets` (`INSERT`, `REPLACE`, `INSERT OR ...`), and the stage or
/// the epic anywhere in the `SET` list of an `UPDATE tickets` (`SET title = ?, stage = ?`).
/// `tickets_new` (a migration) and `ticket_stage_changes` are other tables.
fn ticket_writes(code: &str) -> Vec<(&'static str, String)> {
    let code = code
        .replace("\\\n", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let fn_of = |at: usize| -> String {
        code[..at]
            .rfind("fn ")
            .map(|fn_at| {
                code[fn_at + 3..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect()
            })
            .unwrap_or_default()
    };
    let table_at = |at: usize| {
        !code[at..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    };
    let mut found = Vec::new();
    for (at, needle) in code.match_indices("INTO tickets") {
        if table_at(at + needle.len()) {
            found.push((TICKET_WRITES[0], fn_of(at)));
        }
    }
    for (at, needle) in code.match_indices("UPDATE tickets SET ") {
        let set = &code[at + needle.len()..];
        let set = &set[..[" WHERE ", "\"", " RETURNING "]
            .into_iter()
            .filter_map(|end| set.find(end))
            .min()
            .unwrap_or(set.len())];
        let names: Vec<&str> = set
            .split(',')
            .filter_map(|assignment| assignment.split('=').next())
            .map(str::trim)
            .collect();
        if names.contains(&"epic_id") {
            found.push((TICKET_WRITES[1], fn_of(at)));
        }
        if names.contains(&"stage") {
            found.push((TICKET_WRITES[2], fn_of(at)));
        }
    }
    found.sort();
    found
}

/// The body of `fn <name>` in `code`, up to the next `fn` of the same indentation.
fn body_of<'a>(code: &'a str, name: &str) -> &'a str {
    let start = code
        .find(&format!("pub fn {name}("))
        .unwrap_or_else(|| panic!("fn {name}"));
    let rest = &code[start + 1..];
    let end = ["\n    pub fn ", "\n    fn ", "\n}\n"]
        .into_iter()
        .filter_map(|next| rest.find(next))
        .min()
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The only writers of a ticket that could break the rule of a done epic are the three of the
/// Db that open the epic again in the same transaction (NS-54, D3): no other nick, function nor
/// source writes a new ticket, its stage or its epic.
#[test]
fn only_the_three_writers_of_the_db_write_a_ticket_and_they_reopen_the_epic() {
    let mut db = None;
    for (name, code) in production_sources() {
        if name.ends_with("src/db/migrations.rs") {
            continue;
        }
        let writes = ticket_writes(&code);
        if name.ends_with("src/db/mod.rs") {
            db = Some(code);
            continue;
        }
        assert_eq!(writes, [], "{name}: no write of a ticket out of src/db/");
    }
    let db = db.expect("src/db/mod.rs");
    assert_eq!(
        ticket_writes(&db),
        [
            // NS-92: the one insert of `insert_ticket_reopening` and of
            // `insert_instruction_ticket` (the ticket and its mark in one transaction).
            ("INSERT INTO tickets", "insert_ticket_in".to_string()),
            ("UPDATE tickets SET epic_id", "set_ticket_epic".to_string()),
            (
                "UPDATE tickets SET stage",
                "change_ticket_stage".to_string()
            ),
        ],
        "once each, in the three writers"
    );
    for writer in ["set_ticket_epic", "change_ticket_stage"] {
        let body = body_of(&db, writer);
        assert!(body.contains("unchecked_transaction()"), "{writer}");
        assert!(body.contains("reopen_if_pending(&tx,"), "{writer}");
        assert!(body.contains("tx.commit()"), "{writer}");
    }
    // NS-92: the insert reopens the epic inside the transaction it gets, and both of its callers
    // open the transaction, insert through it and commit it.
    let insert = &db[db
        .find("\nfn insert_ticket_in(")
        .expect("fn insert_ticket_in")..];
    let insert = &insert[..insert[1..].find("\n}\n").unwrap()];
    assert!(insert.contains("tx: &rusqlite::Transaction"), "{insert}");
    assert!(insert.contains("reopen_if_pending(tx,"), "{insert}");
    // Review of the NS-92, 4: the insert of the ticket of migration takes the write lock first
    // (`BEGIN IMMEDIATE`), to read the open one in the same transaction.
    for (writer, begin) in [
        ("insert_ticket_reopening", "unchecked_transaction()"),
        (
            "insert_instruction_ticket",
            "TransactionBehavior::Immediate",
        ),
    ] {
        let body = body_of(&db, writer);
        assert!(body.contains(begin), "{writer}");
        assert!(body.contains("insert_ticket_in(&tx,"), "{writer}");
        assert!(body.contains("tx.commit()"), "{writer}");
    }
    // Positive control: a write in another function or source is found, with its function, and
    // the table of a migration is not.
    assert_eq!(
        ticket_writes("fn other() { \"INSERT INTO tickets (x) VALUES (1)\" }"),
        [("INSERT INTO tickets", "other".to_string())]
    );
    assert_eq!(
        ticket_writes(
            "pub fn hide(db: &Db) { conn.execute(\"UPDATE tickets SET stage = 'done'\") }\n\
             fn mv() { \"UPDATE tickets SET epic_id = NULL\" }"
        ),
        [
            ("UPDATE tickets SET epic_id", "mv".to_string()),
            ("UPDATE tickets SET stage", "hide".to_string()),
        ]
    );
    // Review of the NS-54, P4: other spellings of the same writes are found too.
    for (bad, kind) in [
        (
            "fn a() { \"UPDATE tickets SET title = ?2, stage = ?3 WHERE id = ?1\" }",
            "UPDATE tickets SET stage",
        ),
        (
            "fn a() { \"UPDATE tickets \\\n             SET epic_id = NULL\" }",
            "UPDATE tickets SET epic_id",
        ),
        (
            "fn a() { \"UPDATE  tickets\n SET\tstage = 'done'\" }",
            "UPDATE tickets SET stage",
        ),
        (
            "fn a() { \"REPLACE INTO tickets (id) VALUES (1)\" }",
            "INSERT INTO tickets",
        ),
        (
            "fn a() { \"INSERT OR IGNORE INTO tickets (id) VALUES (1)\" }",
            "INSERT INTO tickets",
        ),
        (
            "fn a() { \"INSERT INTO\n    tickets (id) VALUES (1)\" }",
            "INSERT INTO tickets",
        ),
    ] {
        assert_eq!(ticket_writes(bad), [(kind, "a".to_string())], "{bad}");
    }
    assert_eq!(ticket_writes("INSERT INTO tickets_new (id) SELECT id"), []);
    assert_eq!(
        ticket_writes("INSERT INTO ticket_stage_changes (ticket_id) VALUES (1)"),
        [],
        "the history is another table"
    );
    assert_eq!(
        ticket_writes("UPDATE tickets SET title = ?2"),
        [],
        "the title is no write of the rule"
    );
    assert_eq!(
        body_of(
            "    pub fn a() {\n        x();\n    }\n    pub fn b() {}\n",
            "a"
        ),
        "ub fn a() {\n        x();\n    }"
    );
}

// ---- the keyboard mode of the kitty protocol (NS-49), with the sequences of the Konsole ----

/// The Shift+Enter of the Konsole with the keyboard mode on.
const KITTY_SHIFT_ENTER: &str = "\x1b[13;2u";

/// An agent of the PO open in the echo mode of the fake claude, reading `bytes` bytes, on a
/// terminal with the `keyboard`.
fn echo_agent(keyboard: Keyboard, bytes: &str) -> (World, Nick) {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn_as(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", bytes),
        ],
        keyboard,
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    (world, nick)
}

/// Sends `keys` to the echo agent and waits for the fake claude to get exactly `bytes`, then
/// quits.
fn assert_claude_gets(keyboard: Keyboard, keys: &str, bytes: &[u8]) {
    let (world, mut nick) = echo_agent(keyboard, &bytes.len().to_string());
    nick.send(keys);
    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    nick.wait_for(&format!("GOT {}", hex.join(" ")));
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0), "{keys:?}");
}

/// NS-56: with the focus on the terminal of the agent, the help shows the Shift+clique (the
/// nick captures the mouse, so the outer terminal only selects and opens its menu with the
/// Shift), after the Alt+Enter, on the real screen at 100 columns.
#[test]
fn the_terminal_help_shows_shift_click_to_copy_and_paste() {
    let (world, mut nick) = echo_agent(Keyboard::Legacy, "1");
    nick.wait_for("Ctrl+\\ voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar");
    nick.keep_screen("o terminal do agente, com o Shift+clique (copiar e colar) na ajuda");
    nick.send("x");
    nick.wait_for("GOT 78");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn shift_enter_reaches_claude_as_alt_enter() {
    let (world, mut nick) = echo_agent(Keyboard::Kitty, "2");
    nick.wait_for("Ctrl+\\ voltar à lista · Alt+Enter nova linha");
    nick.keep_screen("modo kitty: o terminal do agente, com o Alt+Enter na ajuda");
    nick.send(KITTY_SHIFT_ENTER);
    nick.wait_for("GOT 1b 0d");
    nick.keep_screen("Shift+Enter (ESC[13;2u) chega ao claude falso como ESC CR (1b 0d)");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The Alt+Enter as it is today, with and without the keyboard mode (and in the form of the
/// kitty protocol, `ESC[13;3u`).
#[test]
fn alt_enter_still_reaches_claude_as_alt_enter() {
    assert_claude_gets(Keyboard::Kitty, "\x1b\r", &[0x1b, 0x0d]);
    assert_claude_gets(Keyboard::Kitty, "\x1b[13;3u", &[0x1b, 0x0d]);
    assert_claude_gets(Keyboard::Legacy, "\x1b\r", &[0x1b, 0x0d]);
}

#[test]
fn enter_still_sends() {
    assert_claude_gets(Keyboard::Kitty, ENTER, &[0x0d]);
}

#[test]
fn with_the_keyboard_mode_on_ctrl_c_reaches_claude() {
    assert_claude_gets(Keyboard::Kitty, "\x1b[99;5u", &[0x03]);
}

/// Review NS-49, P1, with the sequences of the Konsole (probe of 2026-11-21): Alt+Shift+a is
/// `ESC[97;4u` (the small letter) and reaches claude as `ESC A`, as in the legacy mode;
/// Alt+Shift+1 is `ESC[33;4u` (the `!` itself) and reaches it as `ESC !`.
#[test]
fn with_the_keyboard_mode_on_alt_shift_keys_reach_claude_as_before() {
    assert_claude_gets(Keyboard::Kitty, "\x1b[97;4u", b"\x1bA");
    assert_claude_gets(Keyboard::Kitty, "\x1b[33;4u", b"\x1b!");
    // The legacy forms, unchanged.
    assert_claude_gets(Keyboard::Legacy, "\x1bA", b"\x1bA");
    assert_claude_gets(Keyboard::Legacy, "\x1b!", b"\x1b!");
}

#[test]
fn with_the_keyboard_mode_on_the_default_shortcut_toggles_the_focus() {
    let (world, mut nick) = echo_agent(Keyboard::Kitty, "1");
    nick.wait_for("Ctrl+\\ voltar à lista");
    nick.send("\x1b[92;5u");
    wait_flat(&nick, "v agentes ativos (1)");
    nick.send("\x1b[92;5u");
    nick.wait_for("Ctrl+\\ voltar à lista");
    // The shortcut never reached claude: its first byte is the x.
    nick.send("x");
    nick.wait_for("GOT 78");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn with_the_keyboard_mode_on_a_shortcut_of_the_settings_toggles_the_focus() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    nick::db::Db::open(&world.db_path())
        .unwrap()
        .set_setting("reserved_shortcut", "ctrl+]")
        .unwrap();
    let mut nick = spawn_kitty(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", "1"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    nick.wait_for("Ctrl+] voltar à lista");
    nick.send("\x1b[93;5u");
    wait_flat(&nick, "v agentes ativos (1)");
    nick.send("\x1b[93;5u");
    nick.wait_for("Ctrl+] voltar à lista");
    nick.send("x");
    nick.wait_for("GOT 78");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Esc closes a dialog, and `a`, `A` (Caps Lock) and `a` with the mark of the Caps Lock
/// (`ESC[97;65u`) open the same one (NS-43), on the list.
#[test]
fn with_the_keyboard_mode_on_esc_and_the_letters_work_on_the_list() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn_kitty(&world, "echo", &[]);
    nick.wait_for(" Navegação ");
    nick.open_node("auto_scrum");
    for key in ["a", "A", "\x1b[97;65u"] {
        nick.send(key);
        nick.wait_for("Caminho da pasta do projeto:");
        nick.send(ESC);
        nick.wait_until(&format!("the dialog of {key:?} closed"), || {
            !nick.screen().contains("Caminho da pasta do projeto:")
        });
    }
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn with_the_keyboard_mode_on_ctrl_z_never_reaches_claude() {
    let (world, mut nick) = echo_agent(Keyboard::Kitty, "1");
    nick.send("\x1b[122;5u");
    wait_flat(&nick, "O Ctrl+Z não tem efeito dentro do nick.");
    assert!(!nick.screen().contains("GOT"), "{}", nick.screen());
    nick.send("x");
    nick.wait_for("GOT 78");
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Off while the editor runs on the normal terminal, on again when the form is back.
#[test]
fn with_the_keyboard_mode_on_it_is_off_during_the_editor_and_on_after() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn_kitty(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "PO - Criar ticket");
    nick.send("Título do pedido PTY");
    nick.send(TAB);
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.send(ENTER);
    nick.wait_for("Descrição do editor falso (2 linhas; Enter edita)");
    assert!(nick.on_alternate_screen(), "the TUI is back");
    let raw = nick.raw();
    assert_in_order(
        &raw,
        0,
        &[
            KITTY_ON,
            KITTY_OFF,
            "Descrição do pedido — abrindo ",
            KITTY_ON,
        ],
    );
    nick.send(ESC);
    nick.wait_for("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
}

/// The SIGTERM leaves by the same drop of the guard as the `q`: the mode is turned off.
#[test]
fn with_the_keyboard_mode_on_sigterm_turns_it_off() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn_kitty(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
    let raw = nick.raw();
    let last_on = raw.rfind(KITTY_ON).expect("the mode was on");
    assert_in_order(&raw, last_on, &[KITTY_ON, KITTY_OFF, ALT_OFF]);
    assert_restored_at_the_end(&raw);
}

// ---- the cat Nick does not get in the way (NS-51) ----

/// Criterion 5: with the cat blinking and meowing fast, a text typed on the terminal of the
/// agent reaches claude whole, and the focus stays on the terminal.
#[test]
fn the_fast_cat_neither_takes_the_focus_nor_breaks_the_typing_on_the_terminal() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    // At most 18 bytes: the `GOT` line (3 columns a byte) fits in the 58 columns of the terminal.
    let typed = "gata miando";
    let bytes = typed.len().to_string();
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", bytes.as_str()),
            ("NICK_TEST_MASCOT", "fast"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 2);
    nick.wait_for_panel("READY");
    wait_for_focus_border(&nick, true);
    let (half, rest) = typed.split_at(typed.len() / 2);
    for chunk in half.as_bytes().chunks(2) {
        nick.send(std::str::from_utf8(chunk).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    // Some blinks and meows later, the focus is still on the terminal.
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(border_at(&nick, 0, PANEL_COL), ("┏".into(), true));
    assert_eq!(border_at(&nick, 0, 0), ("┌".into(), false));
    nick.send(rest);
    let hex: String = typed.bytes().map(|b| format!(" {b:02x}")).collect();
    nick.wait_for(&format!("GOT{hex}"));
    world.release_fake();
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Criterion 5: the cat never resizes the PTY of the agent: no SIGWINCH reaches claude while
/// she blinks and meows fast.
#[test]
fn the_fast_cat_sends_no_sigwinch_to_claude() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "winsize", &[("NICK_TEST_MASCOT", "fast")]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("SIZE 22 58");
    // A few seconds of animation (a blink every 60 ms, a meow every 180 ms).
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(
        nick.panel().matches("SIZE").count(),
        1,
        "only the SIZE of the start: {}",
        nick.panel()
    );
    // Control: a real resize does reach it.
    nick.resize(40, 120);
    nick.wait_for("SIZE 33 78");
    nick.send("\x03");
    nick.wait_for("O agente proj · PO · NS-1 terminou");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the marquee of the selected node does not get in the way (NS-55) ----

/// The text of the selected row of the tree, after the `> ` and the prefix of an agent (depth
/// 3: 8 columns).
fn selected_agent_text(nick: &Nick) -> Option<String> {
    nick.selected_row()
        .map(|(_, row)| row.chars().skip(10).collect())
}

/// Waits until the marquee of the selected agent (`PO  ● vivo  [FORA DA JAIL]  <data>`: it
/// does not fit in the 28 columns of depth 3) has left its start, and keeps that screen.
fn wait_for_the_agent_scrolling(nick: &Nick) {
    nick.wait_until("the row of the agent scrolling", || {
        selected_agent_text(nick).is_some_and(|text| !text.starts_with("PO  "))
    });
}

/// Criterion 7: with the marquee of the selected agent scrolling fast, a text typed on its
/// terminal reaches claude whole, and the focus stays on the terminal.
#[test]
fn the_fast_marquee_neither_takes_the_focus_nor_breaks_the_typing_on_the_terminal() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let typed = "letreiro rola";
    let bytes = typed.len().to_string();
    let mut nick = spawn(
        &world,
        "echo",
        &[
            ("FAKE_HOLD", &world.hold_path()),
            ("FAKE_CLAUDE_READ_BYTES", bytes.as_str()),
            ("NICK_TEST_MARQUEE", "fast"),
        ],
    );
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    wait_for_focus_border(&nick, true);
    wait_for_the_agent_scrolling(&nick);
    let (half, rest) = typed.split_at(typed.len() / 2);
    for chunk in half.as_bytes().chunks(2) {
        nick.send(std::str::from_utf8(chunk).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(border_at(&nick, 0, PANEL_COL), ("┏".into(), true));
    nick.send(rest);
    let hex: String = typed.bytes().map(|b| format!(" {b:02x}")).collect();
    nick.wait_for(&format!("GOT{hex}"));
    world.release_fake();
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Criterion 7: the marquee never resizes the PTY of the agent: no SIGWINCH reaches claude
/// while the row of its node scrolls (several cycles), with the positive control of a resize.
#[test]
fn the_fast_marquee_sends_no_sigwinch_to_claude() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "winsize", &[("NICK_TEST_MARQUEE", "fast")]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("SIZE 22 58");
    wait_for_the_agent_scrolling(&nick);
    // A cycle of the fast marquee of this row is about half a second: a few of them.
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(
        nick.panel().matches("SIZE").count(),
        1,
        "only the SIZE of the start: {}",
        nick.panel()
    );
    // Control: a real resize does reach it.
    nick.resize(40, 120);
    nick.wait_for("SIZE 33 78");
    nick.send("\x03");
    nick.wait_for("O agente proj · PO · NS-1 terminou");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-52: the log of the prompt goes to `<XDG_STATE_HOME>/nick/logs/<name>-<id>/`, not to the
/// NICK_PROMPT_LOGS_DIR of the environment nor to the checkout (NS-75: the prompt has no default
/// dir of logs, and auto_scrum/logs/ no longer exists, before nor after).
#[test]
fn the_log_of_the_prompt_goes_to_the_state_dir_of_the_project() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let checkout_logs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../auto_scrum/logs");
    assert!(
        !checkout_logs.exists(),
        "no auto_scrum/logs/ in the checkout"
    );
    let mut nick = spawn(&world, "exit", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    let id = world.project_id_at(&proj);
    let log = only_log(&world);
    assert_eq!(
        log.parent(),
        Some(world.state().join(format!("nick/logs/proj-{id}")).as_path()),
        "{}",
        log.display()
    );
    // NS-67: the subject of `open_agent` comes from the fake EDITOR.
    assert!(read(&log).contains("Descrição do editor falso\ncom duas linhas."));
    assert!(
        !inherited_prompt_logs(&world).exists(),
        "the NICK_PROMPT_LOGS_DIR of the environment is not used"
    );
    assert!(
        !checkout_logs.exists(),
        "no auto_scrum/logs/ in the checkout after the agent"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- NS-52: the programs of the PATH, checked when the nick opens ----

/// A PATH of one directory with a link to every program of the PATH of the tests except
/// `without`, and only the requested fake engines (so the launcher works, but the programs
/// `without` are missing for real, even when this machine has them).
fn path_without(world: &World, without: &[&str], fake_claude: bool, fake_codex: bool) -> String {
    let bin = world.root.join("path_without");
    fs::create_dir_all(&bin).unwrap();
    if fake_codex {
        symlink(common::fake_bin().join("codex"), bin.join("codex")).unwrap();
    }
    if !without.contains(&"ai-jail") {
        symlink(common::fake_bin().join("ai-jail"), bin.join("ai-jail")).unwrap();
    }
    if fake_claude {
        symlink(common::fake_bin().join("claude"), bin.join("claude")).unwrap();
    }
    let real = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&real) {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let skip = without.iter().any(|w| name == *w)
                || name == "claude"
                || name == "codex"
                || name == "ai-jail";
            let target = bin.join(&name);
            if !skip && fs::symlink_metadata(&target).is_err() {
                symlink(entry.path(), target).unwrap();
            }
        }
    }
    bin.display().to_string()
}

#[test]
fn only_codex_opens_resumes_and_links_with_or_without_jail() {
    for jail in [false, true] {
        for link in [false, true] {
            let (world, project) = world_with(&[&format!("JAIL_ENABLED=\"{jail}\"")]);
            let path = path_without(&world, &[], false, true);
            let home = world.root.join("codex-home");
            let mut nick = spawn(
                &world,
                "",
                &[
                    ("FAKE_HOLD", &world.hold_path()),
                    ("PATH", &path),
                    ("CODEX_HOME", home.to_str().unwrap()),
                ],
            );
            nick.wait_for(" Navegação ");
            assert!(!nick.flat_screen().to_lowercase().contains("claude"));
            nick.keep_screen(&format!("NS-87 só Codex jail={jail} vínculo={link}"));
            open_tickets(&mut nick, "proj");
            assert!(open_menu(&mut nick));
            common::menu::select_type(&mut nick, "Desenvolvimento");
            nick.wait_for("> Codex");
            nick.wait_for_flat("O claude não está no PATH.");
            nick.keep_screen("NS-87 sugestão indisponível");
            nick.send(ENTER);
            nick.wait_for("Motor: Codex");
            if link {
                keep_codex_conversation(&project, &home, "externa");
                nick.send(DOWN);
                nick.wait_for("> Vincular sessão existente");
                nick.send(ENTER);
                nick.wait_for("ID da sessão do codex:");
                nick.send(CODEX_SESSION);
                nick.send(ENTER);
                nick.wait_for_flat("Abrir mesmo assim? (s/N)");
                nick.send("s");
            } else {
                nick.send(ENTER);
                nick.wait_until("Dev form", || {
                    let screen = nick.screen();
                    screen.contains("Tipo: Desenvolvimento") && !screen.contains("Motor: Codex")
                });
                nick.send(ENTER);
                nick.wait_for("Confirma o envio para o codex? (s/N)");
                nick.send("s");
                nick.wait_for("OK-CODEX");
                world.release_fake();
                nick.wait_for_flat("terminou.");
                keep_codex_conversation(
                    &project,
                    &home,
                    &nick::codex::marker(&world.agents()[0].0),
                );
                nick.send("r");
            }
            nick.wait_for_panel(&format!("RESUMED {CODEX_SESSION}"));
            world.release_fake();
            // Not the text of the bar: "terminou." may still be the one of the agent before the
            // resume, and a `q` with this one alive goes to its terminal.
            nick.wait_until("the end of the resumed agent", || {
                world.agents().iter().all(|agent| agent.3 == "stopped")
            });
            nick.wait_for_flat("terminou.");
            nick.keep_screen(&format!("NS-87 Codex retomado jail={jail} vínculo={link}"));
            assert_eq!(engines(&world), ["codex"]);
            assert_eq!(logs(&world).jail.exists(), jail);
            nick.send("q");
            assert_eq!(nick.wait_exit(), Some(0), "jail={jail} vínculo={link}");
        }
    }
}

#[test]
fn engine_settings_survive_restart_in_another_project() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let other = world.project("beta", &["JAIL_ENABLED=\"false\""]);
    world.register(&other);
    world.ticket(&other, "NS-2", "test");
    let mut nick = spawn(&world, "", &[]);
    nick.open_project("proj");
    nick.select("auto_scrum");
    nick.send("c");
    nick.wait_for_tree("Motor preferido: Claude");
    nick.send("m");
    nick.wait_for_tree("Motor preferido: Codex");
    nick.send("c");
    nick.wait_for_tree("Motores ativos: Codex");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let mut nick = spawn(&world, "", &[]);
    nick.wait_for(" Navegação ");
    nick.send("c");
    nick.wait_for_tree("Motores ativos: Codex");
    nick.wait_for_tree("Motor preferido: Codex");
    nick.keep_screen("NS-87 configurações persistidas");
    nick.send(ESC);
    open_tickets(&mut nick, "beta");
    assert!(open_menu(&mut nick));
    common::menu::select_type(&mut nick, TYPE_OF_STAGE[1]);
    nick.wait_for("> Codex");
    assert!(!nick.screen().contains("Claude"));
    nick.keep_screen("NS-87 outro projeto");
    nick.send(ESC);
    nick.wait_for_flat("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// An empty PATH (the nick needs nothing from it to open): the TUI opens with the programs missing
/// (four until the NS-78, with envsubst) on the bar, `g` is refused without calling the launcher,
/// and `q` quits with 0.
#[test]
fn with_an_empty_path_the_tui_opens_and_no_agent_opens() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let empty = world.root.join("empty_path");
    fs::create_dir_all(&empty).unwrap();
    let empty = empty.display().to_string();
    let before = common::snapshot(&proj);
    let mut nick = spawn(&world, "exit", &[("PATH", &empty)]);
    // NS-81: the requirements of the jail no longer need a bash in the PATH (they ran by bash
    // bin/nick-agent before, and an empty PATH left them unknown, with the general warning of
    // ai-jail and bwrap); now they say what is missing, with the command to install it.
    nick.wait_for_flat("Nenhum motor de agente no PATH:");
    let flat = nick.flat_screen();
    for text in [
        "instale o Claude ou o Codex (ver docs/motores.md).",
        "A jail não funciona nesta máquina",
        "[falta] ai-jail",
        "[falta] bwrap (bubblewrap)",
        "Veja o README.md.",
    ] {
        assert!(flat.contains(text), "{text}: {flat}");
    }
    // NS-78: the prompt is built by the nick binary; envsubst is no longer warned about.
    assert!(!flat.contains("envsubst"), "{flat}");
    assert!(!flat.contains("gettext"), "{flat}");
    nick.keep_screen("NS-52: PATH vazio, aviso ao abrir");
    nick.send("c");
    nick.wait_for_tree("Motor preferido: nenhum");
    nick.keep_screen("NS-87 nenhum motor no PATH");
    nick.send(ESC);
    open_tickets(&mut nick, "proj");
    nick.send("g");
    nick.wait_for_flat(
        "Não dá para abrir agentes: nenhum motor foi encontrado no PATH. Instale o Claude ou o Codex e abra o nick de novo.",
    );
    nick.keep_screen("NS-52: PATH vazio, g recusado");
    assert!(!nick.screen().contains("Qual papel você quer acionar?"));
    assert!(!nick.screen().contains("Qual tipo de conversa"));
    assert!(!nick.screen().contains("Agente não aberto"));
    assert_eq!(world.agents(), []);
    assert!(!logs(&world).claude.exists(), "claude never ran");
    assert!(prompt_files(&world).is_empty(), "no render");
    assert_eq!(common::snapshot(&proj), before, "nothing in the project");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Without ai-jail and bwrap, a project with the jail off opens its agent with the notice of the
/// jail off: the nick warns, and does not stop.
#[test]
fn without_the_jail_a_project_with_the_jail_off_opens_its_agent() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let path = path_without(&world, &["ai-jail", "bwrap"], true, false);
    let mut nick = spawn(&world, "exit", &[("PATH", &path)]);
    // NS-75: the requirements of the jail (`launcher::jail_requirements`) in the place of
    // the generic phrase of the PATH.
    nick.wait_for_flat("A jail não funciona nesta máquina (sistema detectado:");
    let flat = nick.flat_screen();
    assert!(flat.contains("[falta] ai-jail"), "{flat}");
    assert!(flat.contains("[falta] bwrap (bubblewrap)"), "{flat}");
    assert!(flat.contains("· Veja o README.md."), "{flat}");
    assert!(!flat.contains("Sem o claude"));
    assert!(!flat.to_lowercase().contains("codex"));
    nick.keep_screen("NS-75: sem ai-jail e bwrap, os requisitos da jail na barra de status");
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick), "{}", nick.screen());
    choose_type(&mut nick, TYPE_OF_STAGE[0]);
    // NS-67: the subject from the fake EDITOR; saved, it goes on to the preview.
    nick.wait_for("(vazio — Enter abre o editor)");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.wait_for_flat("Jail (ai-jail): desligada");
    nick.keep_screen("NS-52: sem ai-jail e bwrap, jail desligada abre");
    nick.send("s");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    assert!(logs(&world).claude.exists(), "the fake claude ran");
    assert!(!logs(&world).jail.exists(), "no ai-jail");
    assert_eq!(world.agents().len(), 1);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Without ai-jail and bwrap, a project with the jail on keeps the error of `jail_check`: the
/// nick never turns the jail off by itself, and nothing is launched.
#[test]
fn without_the_jail_a_project_with_the_jail_on_keeps_the_error() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\""]);
    let path = path_without(&world, &["ai-jail", "bwrap"], true, false);
    let before = common::snapshot(&proj);
    let mut nick = spawn(&world, "exit", &[("PATH", &path)]);
    nick.wait_for_flat("A jail não funciona nesta máquina (sistema detectado:");
    open_tickets(&mut nick, "proj");
    assert!(!open_menu(&mut nick), "the alert, not the menu");
    let flat = nick.flat_screen();
    assert!(flat.contains("ai-jail não encontrado no PATH."), "{flat}");
    assert!(flat.contains("Nada foi aberto."), "{flat}");
    // NS-75: the alert shows the whole stderr of the --check, which ends with the requirements
    // of the jail (jail_print_requirements): what to install, and how.
    for text in [
        "Requisitos da jail (JAIL_ENABLED=\"true\") — sistema detectado:",
        "[falta] ai-jail  →",
        "[falta] bwrap (bubblewrap)  →",
        "Depois de instalar, confira com: ai-jail --dry-run claude",
    ] {
        assert!(flat.contains(text), "{text}: {flat}");
    }
    nick.keep_screen("NS-52: sem ai-jail e bwrap, jail ligada recusa");
    assert_eq!(world.agents(), []);
    assert!(!logs(&world).claude.exists(), "claude never ran");
    assert!(prompt_files(&world).is_empty(), "no render");
    assert_eq!(common::snapshot(&proj), before);
    nick.send(ESC);
    nick.wait_for_flat("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// An ai-jail that hangs on `--version` never holds the nick on its way up (NS-75, NS-80): the
/// requirements of the jail (`launcher::jail_requirements` → `ai-jail --version`; before the
/// NS-81, through bash bin/nick-agent and the bridge) give up at the time limit, and the bar falls
/// back to the warning of the PATH (`JailState::Unknown`), never the text of a broken jail. Here
/// only bwrap is missing, so that warning is visible.
#[test]
fn an_ai_jail_that_hangs_never_holds_the_nick_on_its_way_up() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let jail_dir = world.root.join("hanging_jail");
    fs::create_dir_all(&jail_dir).unwrap();
    symlink(common::fake_bin().join("ai-jail"), jail_dir.join("ai-jail")).unwrap();
    let path = format!(
        "{}:{}",
        jail_dir.display(),
        path_without(&world, &["ai-jail", "bwrap"], true, false)
    );
    let start = std::time::Instant::now();
    let mut nick = spawn(
        &world,
        "exit",
        &[("PATH", &path), ("FAKE_JAIL_SLEEP", "30")],
    );
    nick.wait_for_flat("Faltam no PATH: bwrap.");
    let elapsed = start.elapsed();
    assert!(elapsed < std::time::Duration::from_secs(5), "{elapsed:?}");
    let flat = nick.flat_screen();
    assert!(!flat.contains("A jail não funciona"), "{flat}");
    assert!(
        flat.contains("Sem a jail, só abrem agentes os projetos com JAIL_ENABLED=\"false\"."),
        "{flat}"
    );
    nick.keep_screen("NS-80: ai-jail travado no --version, a barra no aviso do PATH");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The base of the Jira links of the NS-53 tests.
const JIRA_BASE: &str = "https://empresa.atlassian.net/jira/browse/";

/// NS-53, end to end: with a JIRA_URL in the config, the panel of the ticket shows its link (read
/// by `launcher::jira_url`), and the form of "Tech Leader - Criar plano a partir do Jira"
/// starts with it (from the `--check` of the `g`), so the preview has it without typing.
#[test]
fn the_jira_url_of_the_project_gives_the_link_of_the_panel_and_of_the_form() {
    let url_line = format!("JIRA_URL=\"{JIRA_BASE}\"");
    let (world, _) = world_with(&[
        "JAIL_ENABLED=\"false\"",
        "JIRA_ENABLED=\"true\"",
        url_line.as_str(),
    ]);
    let link = format!("{JIRA_BASE}NS-1");
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    nick.wait_for(&format!("Jira: {link}"));
    nick.keep_screen("NS-53: painel do ticket com o link do Jira");
    assert!(open_menu(&mut nick));
    choose_type(&mut nick, "Tech Leader - Criar plano a partir do Jira");
    nick.wait_for(&link);
    nick.keep_screen("NS-53: formulário do Tech Leader com o link preenchido");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    // The line of the link is below the first page: one row down at a time until it shows.
    let line = format!("Link do ticket no Jira: {link}");
    nick.wait_for("linhas 1–");
    for row in 2..=60 {
        if nick.flat_screen().contains(&line) {
            break;
        }
        nick.send(DOWN);
        nick.wait_for(&format!("linhas {row}–"));
    }
    nick.wait_for_flat(&line);
    nick.keep_screen("NS-53: prévia com o link do Jira");
    let prompt = read(&only_log(&world));
    assert!(
        prompt.contains(&format!("Link do ticket no Jira: {link}\n")),
        "{prompt}"
    );
    nick.send("n");
    nick.wait_for("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-53: the panel of an epic shows its link too, and without a JIRA_URL no panel has a line
/// `Jira:`, while the jail of the project is broken (the `--jira-url` runs no jail check).
#[test]
fn the_panel_of_an_epic_has_the_link_and_without_a_url_there_is_none() {
    let url_line = format!("JIRA_URL=\"{JIRA_BASE}\"");
    // The jail on, with an invalid clipboard level: the --check would fail, the link still shows.
    let world = World::new();
    let proj = world.project(
        "proj",
        &[
            "JAIL_ENABLED=\"true\"",
            "JAIL_CLIPBOARD=\"xyz\"",
            url_line.as_str(),
        ],
    );
    world.register(&proj);
    world.epic(&proj, "EPIC-1", "Épico", &[]);
    let mut nick = spawn(&world, "", &[]);
    nick.open_project("proj");
    nick.send(DOWN);
    nick.wait_for(&format!("Jira: {JIRA_BASE}EPIC-1"));
    nick.keep_screen("NS-53: painel do épico com o link do Jira (jail quebrada)");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    // Without a JIRA_URL: no line.
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "", &[]);
    open_tickets(&mut nick, "proj");
    nick.wait_for("Etapa atual:");
    assert!(!nick.screen().contains("Jira:"), "{}", nick.screen());
    nick.keep_screen("NS-53: painel do ticket sem JIRA_URL (sem linha Jira:)");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- NS-57: releasing and jailing an agent again (`l`) ----

/// The red of the border of the confirmation and of the warning out of the jail.
const RED: vt100::Color = vt100::Color::Idx(1);

/// The line `SIZE <rows> <columns>` of the fake (mode `winsize`) in the panel now.
fn size_line(nick: &Nick) -> String {
    let panel = nick.panel();
    let words: Vec<&str> = panel.split_whitespace().collect();
    let at = words
        .iter()
        .position(|word| *word == "SIZE")
        .unwrap_or_else(|| panic!("no SIZE in the panel:\n{panel}"));
    words[at + 1..at + 3].join(" ")
}

/// `l` on the selected agent, the confirmation `title` with a red thick border (the only `┏` on
/// the screen) and `text`, kept as `screen`, then `s`.
fn confirm_jail_toggle(nick: &mut Nick, title: &str, text: &str, screen: &str) {
    nick.send("l");
    nick.wait_for(title);
    wait_flat(nick, text);
    wait_flat(nick, "qualquer outra tecla cancela");
    let corners = nick.cells_of("┏");
    assert_eq!(corners.len(), 1, "{}", nick.screen());
    assert_eq!(corners[0].2, RED, "the red border of the jail");
    nick.keep_screen(screen);
    nick.send("s");
}

#[test]
fn l_releases_a_live_agent_and_jails_it_again_in_the_same_conversation() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\""]);
    let mut nick = spawn(&world, "winsize", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · na jail");
    nick.wait_for_panel("SIZE");
    let size = size_line(&nick);
    let session = world.agents()[0].0.clone();
    keep_conversation(&world, &proj, &session);
    nick.send(SHORTCUT);
    wait_flat(&nick, "x encerrar · l liberar jail ·");
    nick.keep_screen("NS-57: agente vivo na jail, com o l na ajuda");
    fs::remove_file(logs(&world).jail).unwrap();
    // Release: the same conversation, out of the jail, with the size of before (D11).
    confirm_jail_toggle(
        &mut nick,
        " Liberar da jail ",
        "Ele reinicia e fica SEM a proteção da jail até fechar. (s/N)",
        "NS-57: confirmação vermelha de liberar da jail",
    );
    wait_flat(
        &nick,
        "O agente proj · PO · NS-1 foi retomado fora da jail.",
    );
    nick.wait_for_panel(&format!("proj · PO · NS-1 · Primeiro · {OFF_JAIL}"));
    nick.wait_for_panel("SIZE");
    assert_eq!(size_line(&nick), size, "the same size out of the jail");
    assert_resumed(&world, &session, "proj · PO · NS-1");
    assert!(!logs(&world).jail.exists(), "--no-jail: not by the ai-jail");
    assert!(
        !read(&logs(&world).claude).contains("ai-jail"),
        "no notice of the jail"
    );
    assert_eq!(nick.color_at("FORA DA JAIL", 0), RED);
    let agents = world.agents();
    assert_eq!(agents.len(), 1, "the same agent, no new row");
    assert_eq!(agents[0].3, "active");
    nick.keep_screen("NS-57: agente liberado, FORA DA JAIL no cabeçalho");
    // Jail it again: by the ai-jail, with the same size.
    nick.send(SHORTCUT);
    wait_flat(&nick, "x encerrar · l prender na jail ·");
    nick.keep_screen("NS-57: agente liberado, com o l prender na ajuda");
    confirm_jail_toggle(
        &mut nick,
        " Prender na jail ",
        "Ele reinicia e volta para a jail do projeto. (s/N)",
        "NS-57: confirmação vermelha de prender na jail",
    );
    wait_flat(&nick, "O agente proj · PO · NS-1 foi retomado na jail.");
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · na jail");
    nick.wait_for_panel("SIZE");
    assert_eq!(size_line(&nick), size, "the same size in the jail again");
    let jail = read(&logs(&world).jail);
    assert!(jail.contains(&format!("--resume\n{session}\n")), "{jail}");
    assert!(!nick.screen().contains("FORA DA JAIL"));
    // Released again, ended by x and resumed by r: back in the jail (until it closes, D10).
    nick.send(SHORTCUT);
    wait_flat(&nick, "l liberar jail");
    confirm_jail_toggle(
        &mut nick,
        " Liberar da jail ",
        "SEM a proteção da jail",
        "NS-57: liberar de novo",
    );
    nick.wait_for_panel(OFF_JAIL);
    nick.send(SHORTCUT);
    wait_flat(&nick, "l prender na jail");
    nick.send("x");
    nick.wait_for("(s/N)");
    nick.send("s");
    wait_flat(&nick, "O agente proj · PO · NS-1 foi encerrado.");
    wait_flat(
        &nick,
        "r retomar · o arquivar · l liberar jail · Delete apagar · ← subir",
    );
    fs::remove_file(logs(&world).jail).unwrap();
    nick.send("r");
    wait_flat(&nick, "O agente proj · PO · NS-1 foi retomado.");
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · na jail");
    nick.wait_until("the resume by the ai-jail (the nick.conf)", || {
        logs(&world).jail.exists()
    });
    nick.keep_screen("NS-57: depois do x e do r, de volta na jail");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn releasing_one_agent_leaves_the_other_of_the_project_in_the_jail() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.select("NS-1");
    open_agent(&mut nick, 1);
    nick.wait_for_panel("proj · Tech Leader · NS-1 · Primeiro · na jail");
    nick.wait_for_panel("READY");
    let session = world.agents()[1].0.clone();
    keep_conversation(&world, &proj, &session);
    nick.send(SHORTCUT);
    wait_flat(&nick, "l liberar jail");
    confirm_jail_toggle(
        &mut nick,
        " Liberar da jail ",
        "SEM a proteção da jail",
        "NS-57: liberar um de dois agentes",
    );
    wait_flat(
        &nick,
        "O agente proj · Tech Leader · NS-1 foi retomado fora da jail.",
    );
    nick.wait_for_panel(&format!(
        "proj · Tech Leader · NS-1 · Primeiro · {OFF_JAIL}"
    ));
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    nick.select("PO  ● vivo");
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · na jail");
    wait_flat(&nick, "l liberar jail");
    nick.keep_screen("NS-57: o outro agente do projeto continua na jail");
    nick.send("q");
    nick.wait_for("Encerrar todos e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn without_the_jail_in_the_project_there_is_no_l() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("READY");
    nick.send(SHORTCUT);
    wait_flat(&nick, "Enter ir ao terminal");
    assert!(
        !nick.flat_screen().contains("l liberar"),
        "{}",
        nick.screen()
    );
    nick.send("l");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !nick.screen().contains("Liberar da jail"),
        "{}",
        nick.screen()
    );
    assert!(!nick.screen().contains("(s/N)"));
    nick.keep_screen("NS-57: projeto sem jail, sem l na ajuda");
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn cancelling_the_release_keeps_the_agent_running_in_the_same_process() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"true\""]);
    let mut nick = spawn(&world, "winsize", &[]);
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for_panel("SIZE");
    nick.send(SHORTCUT);
    wait_flat(&nick, "l liberar jail");
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("l");
    nick.wait_for(" Liberar da jail ");
    nick.send("n");
    nick.wait_until("the dialog closed", || {
        !nick.screen().contains("Liberar da jail")
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!logs(&world).claude.exists(), "no second launch");
    nick.wait_for_panel("proj · PO · NS-1 · Primeiro · na jail");
    assert_eq!(nick.panel().matches("SIZE").count(), 1, "the same screen");
    assert_eq!(world.agents()[0].3, "active");
    nick.send("q");
    nick.wait_for("Encerrar e sair?");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_stopped_agent_of_a_project_in_the_jail_is_resumed_out_of_it_by_l() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\""]);
    let mut nick = spawn(&world, "echo", &[("FAKE_CLAUDE_READ_BYTES", "1")]);
    let session = open_and_stop(&mut nick, &world);
    // The g of the opening told the nick that the jail of the project is on.
    wait_flat(
        &nick,
        "r retomar · o arquivar · l liberar jail · Delete apagar · ← subir",
    );
    nick.keep_screen("NS-57: agente parado, com o l na ajuda");
    keep_conversation(&world, &proj, &session);
    fs::remove_file(logs(&world).jail).unwrap();
    confirm_jail_toggle(
        &mut nick,
        " Liberar da jail ",
        "SEM a proteção da jail",
        "NS-57: liberar um agente parado",
    );
    nick.wait_for("READY");
    wait_flat(
        &nick,
        "O agente proj · PO · NS-1 foi retomado fora da jail.",
    );
    nick.wait_for_panel(&format!("proj · PO · NS-1 · Primeiro · {OFF_JAIL}"));
    assert_resumed(&world, &session, "proj · PO · NS-1");
    assert!(!logs(&world).jail.exists(), "not by the ai-jail");
    nick.send("z");
    nick.wait_for("O agente proj · PO · NS-1 terminou.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- linking a session of claude opened out of the nick (NS-62) ----

use common::menu::{LINK_CHOICE, choose_session};

/// The session of a claude opened by hand, out of the nick, and another one.
const OUTSIDE: &str = "1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e";
const OUTSIDE_TOO: &str = "2b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e";

/// Writes, as claude would, the conversation `session` of a claude opened at `cwd`, into the claude
/// folder of `folder_of` (under the HOME of the world), in the real format (D5 of the plan: the
/// first lines without cwd, the cwd after the message), changed `minutes` ago.
fn outside_conversation(world: &World, folder_of: &Path, cwd: &Path, session: &str, minutes: u64) {
    let file = conversation_file(world, folder_of, session);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let cwd = fs::canonicalize(cwd).unwrap().display().to_string();
    fs::write(
        &file,
        format!(
            "{{\"type\":\"custom-title\",\"customTitle\":\"à mão\",\"sessionId\":\"{session}\"}}\n\
             {{\"type\":\"mode\",\"mode\":\"normal\",\"sessionId\":\"{session}\"}}\n\
             {{\"parentUuid\":null,\"isSidechain\":false,\"type\":\"user\",\"message\":{{\"role\":\
             \"user\",\"content\":\"oi\"}},\"userType\":\"external\",\"cwd\":\"{cwd}\",\
             \"sessionId\":\"{session}\",\"version\":\"2.1.328\"}}\n"
        ),
    )
    .unwrap();
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(minutes * 60);
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

/// `g`, the type `label`, `Vincular sessão existente`, and `pasted` typed in the field (as a
/// paste out of the terminal arrives), then Enter.
fn link_session(nick: &mut Nick, label: &str, pasted: &str) {
    assert!(open_menu(nick), "the menu opened");
    choose_session(nick, label);
    nick.send(DOWN);
    nick.wait_for(&format!("> {LINK_CHOICE}"));
    nick.send(ENTER);
    nick.wait_for("ID da sessão do claude:");
    nick.keep_screen("NS-62: o campo do ID da sessão a vincular");
    nick.send(pasted);
    nick.send(ENTER);
}

/// NS-62, end to end: a conversation of this project changed 10 minutes ago, its id pasted with
/// spaces and a line break around it, opens without asking a new agent of Dev on that session,
/// by the resume (`--resume <id>`, the name, the auto mode of Dev), through the launcher and the
/// jail of the project; the ticket goes to Dev, the database has the new row and the lock of the
/// id is held. Then `x` and `r` resume it as any other agent.
#[test]
fn an_outside_session_is_linked_to_a_new_agent_resumed_in_the_jail() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\""]);
    outside_conversation(&world, &proj, &proj, OUTSIDE, 10);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    assert!(open_menu(&mut nick));
    choose_session(&mut nick, "Desenvolvimento");
    nick.keep_screen("NS-62: a escolha da sessão, Sessão nova selecionada");
    nick.send(ESC);
    nick.wait_for_flat("g abrir agente");
    link_session(&mut nick, "Desenvolvimento", &format!("  {OUTSIDE} \n"));
    nick.wait_for("proj · Dev · NS-1 · Primeiro · na jail");
    nick.wait_for("READY");
    nick.wait_for_flat(&format!(
        "O agente proj · Dev · NS-1 foi aberto na sessão vinculada {OUTSIDE}. Etapa do ticket \
         NS-1: Aberto → Dev (abertura de agente)."
    ));
    nick.keep_screen("NS-62: o agente vinculado aberto, com a barra");
    let argv = read(&logs(&world).claude);
    assert!(
        argv.ends_with(&format!("--resume\n{OUTSIDE}\n--name\nproj · Dev · NS-1\n")),
        "{argv}"
    );
    assert!(argv.contains("\nauto\n"), "the auto mode of Dev: {argv}");
    assert!(!argv.contains("--session-id"), "{argv}");
    let jail = read(&logs(&world).jail);
    let lines: Vec<&str> = jail.lines().collect();
    let dash = lines.iter().position(|l| *l == "--").expect("a --");
    assert!(lines[..dash].contains(&"--no-inherit-env"), "{jail}");
    assert_eq!(&lines[dash + 1..dash + 3], ["claude", "--settings"]);
    assert_eq!(stage_of(&world, "NS-1"), "development");
    assert_eq!(
        world.agents(),
        [(
            OUTSIDE.to_string(),
            "development".to_string(),
            "proj · Dev · NS-1".to_string(),
            "active".to_string()
        )]
    );
    assert!(lock_of(&world, OUTSIDE).is_file(), "the lock of the id");
    // `x` and `r`: resumed as any agent (the --has-conversation finds the file).
    nick.send(SHORTCUT);
    nick.wait_for_flat("Enter ir ao terminal");
    nick.select("Dev  ● vivo");
    nick.send("x");
    nick.wait_for("Encerrar o agente proj · Dev · NS-1? (s/N)");
    nick.send("s");
    nick.wait_for("O agente proj · Dev · NS-1 foi encerrado.");
    assert_eq!(world.agents()[0].3, "stopped");
    fs::remove_file(logs(&world).claude).unwrap();
    nick.send("r");
    nick.wait_for("READY");
    nick.wait_for_flat("O agente proj · Dev · NS-1 foi retomado.");
    assert_resumed(&world, OUTSIDE, "proj · Dev · NS-1");
    assert_eq!(world.agents().len(), 1, "the same agent");
    for pid in pids(&world) {
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
    nick.wait_for("O agente proj · Dev · NS-1 terminou com o código");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-62, D8: a conversation changed just now may be open out of the nick: the confirmation shows,
/// `n` opens nothing, and `s` (on the link again) opens it.
#[test]
fn a_recent_outside_session_asks_first_and_only_s_opens_it() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    outside_conversation(&world, &proj, &proj, OUTSIDE, 0);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    link_session(&mut nick, "Review", OUTSIDE);
    nick.wait_for_flat(&format!("A conversa {OUTSIDE} mudou há"));
    nick.wait_for_flat("Abrir mesmo assim? (s/N)");
    nick.keep_screen("NS-62: a confirmação da conversa recente");
    nick.send("n");
    nick.wait_for_flat("Cancelado. Nada foi vinculado.");
    assert_eq!(world.agents(), [], "nothing stored");
    assert!(!logs(&world).claude.exists(), "no claude");
    link_session(&mut nick, "Review", OUTSIDE);
    nick.wait_for_flat("Abrir mesmo assim? (s/N)");
    nick.send("s");
    nick.wait_for("READY");
    nick.wait_for_flat(&format!(
        "O agente proj · Review · NS-1 foi aberto na sessão vinculada {OUTSIDE}."
    ));
    assert_resumed(&world, OUTSIDE, "proj · Review · NS-1");
    assert!(
        !read(&logs(&world).claude).contains("\nauto\n"),
        "no auto out of Dev"
    );
    assert_eq!(world.agents()[0].3, "active");
    for pid in pids(&world) {
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
    nick.wait_for("O agente proj · Review · NS-1 terminou com o código");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-62, D6 and D4 in the PTY: a conversation of `meu_app`, found in the claude folder of
/// `meu-app` (the same one), is refused by its cwd; the id of an agent is refused by its name. No
/// PTY opens, the field reopens with the id, and the tree answers after it.
#[test]
fn the_link_is_refused_for_another_folder_and_for_the_session_of_an_agent() {
    let world = World::new();
    let proj = world.project("x/meu-app", &["JAIL_ENABLED=\"false\""]);
    let other = world.dir("x/meu_app", false);
    world.register(&proj);
    world.ticket(&proj, "NS-1", "Primeiro");
    outside_conversation(&world, &proj, &other, OUTSIDE, 10);
    assert_eq!(
        conversation_file(&world, &proj, OUTSIDE),
        conversation_file(&world, &other, OUTSIDE),
        "the same file for both"
    );
    world.active_agent(&proj, "NS-1", OUTSIDE_TOO);
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "meu-app");
    link_session(&mut nick, "Desenvolvimento", OUTSIDE);
    let shown = |dir: &Path| fs::canonicalize(dir).unwrap().display().to_string();
    nick.wait_for_flat(&format!(
        "A conversa {OUTSIDE} foi aberta em {}, e não em {}. O nick só vincula conversas do \
         próprio projeto.",
        shown(&other),
        shown(&proj)
    ));
    nick.wait_for("ID da sessão do claude:");
    nick.keep_screen("NS-62: a recusa da pasta de outro projeto (meu_app × meu-app)");
    nick.send(ESC);
    nick.wait_for_flat("g abrir agente");
    link_session(&mut nick, "Desenvolvimento", OUTSIDE_TOO);
    nick.wait_for_flat(&format!(
        "A sessão {OUTSIDE_TOO} já pertence ao agente x. O vínculo nunca troca a sessão de um \
         agente."
    ));
    nick.keep_screen("NS-62: a recusa da sessão de um agente");
    nick.send(ESC);
    nick.wait_for_flat("g abrir agente");
    assert!(!logs(&world).claude.exists(), "no claude");
    assert_eq!(world.agents().len(), 1, "only the agent of before");
    assert_eq!(world.agents()[0].0, OUTSIDE_TOO);
    // The tree answers: the menu opens again.
    assert!(open_menu(&mut nick));
    nick.send(ESC);
    nick.wait_for_flat("g abrir agente");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- deleting an agent (NS-68) ----

const DELETE: &str = "\x1b[3~";

/// The stage of NS-1 and every row of the history of the stages (of every ticket): what a delete
/// never changes.
fn stage_and_history(world: &World) -> (String, Vec<(String, String, String)>) {
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let mut stmt = db
        .connection()
        .prepare("SELECT from_stage, to_stage, source FROM ticket_stage_changes ORDER BY id")
        .unwrap();
    let history = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    (stage_of(world, "NS-1"), history)
}

/// The nick spawned with the fake claude in `mode` (one byte read in `echo`) and the claude
/// folder at `CLAUDE_CONFIG_DIR` (the conversation of the agent is kept there by the test).
fn spawn_with_claude_dir(world: &World, mode: &str) -> (Nick, PathBuf) {
    let config = world.home().join("claude config");
    fs::create_dir_all(config.join("projects")).unwrap();
    let config_env = config.display().to_string();
    let nick = spawn(
        world,
        mode,
        &[
            ("FAKE_CLAUDE_READ_BYTES", "1"),
            ("CLAUDE_CONFIG_DIR", config_env.as_str()),
        ],
    );
    (nick, config)
}

/// The conversation of the agent `session` of `proj`, written where claude keeps it under the
/// claude folder `config` (the folder of `conversation_file`, as in
/// `a_resume_follows_the_chain_of_sessions_and_the_next_one_starts_from_its_end`). Gives its
/// file and its content.
fn keep_conversation_in(
    world: &World,
    proj: &Path,
    config: &Path,
    session: &str,
) -> (PathBuf, String) {
    let home_file = conversation_file(world, proj, session);
    let file = config
        .join("projects")
        .join(home_file.parent().unwrap().file_name().unwrap())
        .join(format!("{session}.jsonl"));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let content = "{\"type\":\"user\"}\n".to_string();
    fs::write(&file, &content).unwrap();
    (file, content)
}

/// The rows of the tree, without the status and the help below it.
fn only_the_tree(nick: &Nick) -> Vec<String> {
    nick.tree_rows()
        .into_iter()
        .take_while(|row| !row.starts_with('━'))
        .collect()
}

/// `Delete` on the selected agent and the red first question, with `text`.
fn first_delete_question(nick: &mut Nick, text: &str, screen: &str) {
    nick.send(DELETE);
    nick.wait_for(" Apagar agente ");
    wait_flat(nick, text);
    wait_flat(nick, "s continuar · qualquer outra tecla cancela");
    let corners = nick.cells_of("┏");
    assert_eq!(corners.len(), 1, "{}", nick.screen());
    assert_eq!(corners[0].2, RED, "the red border: {}", nick.screen());
    nick.keep_screen(screen);
}

/// `s` on the first question: the red second one.
fn second_delete_question(nick: &mut Nick, screen: &str) {
    nick.send("s");
    wait_flat(nick, "Tem certeza? Isso não tem volta. (s/N)");
    wait_flat(nick, "s apagar · qualquer outra tecla cancela");
    let corners = nick.cells_of("┏");
    assert_eq!(corners.len(), 1, "{}", nick.screen());
    assert_eq!(corners[0].2, RED, "the red border: {}", nick.screen());
    nick.keep_screen(screen);
}

const FIRST_QUESTION: &str = "Apagar o agente proj · PO · NS-1? Ele sai do nick e não pode ser \
                              retomado por aqui. A conversa do claude continua em ~/.claude.";

#[test]
fn a_stopped_agent_is_deleted_after_two_confirmations() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let (mut nick, config) = spawn_with_claude_dir(&world, "echo");
    let session = open_and_stop(&mut nick, &world);
    let (conversation, content) = keep_conversation_in(&world, &proj, &config, &session);
    let claude_before = common::snapshot::snapshot(&config);
    let stage = stage_and_history(&world);
    let lock = lock_of(&world, &session);
    first_delete_question(
        &mut nick,
        FIRST_QUESTION,
        "NS-68: 1º diálogo de um agente parado",
    );
    assert!(
        !nick.flat_screen().contains("Ele está rodando"),
        "no warning of a live one"
    );
    second_delete_question(&mut nick, "NS-68: 2º diálogo");
    nick.send("s");
    wait_flat(
        &nick,
        "O agente proj · PO · NS-1 foi apagado do nick. A conversa do claude continua em \
         ~/.claude.",
    );
    nick.wait_until("the node to leave the tree", || {
        !only_the_tree(&nick)
            .iter()
            .any(|row| row.contains("PO  parado"))
    });
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("NS-1"), "its ticket selected: {row}");
    nick.keep_screen("NS-68: árvore depois de apagar o agente parado");
    assert!(world.agents().is_empty(), "{:?}", world.agents());
    assert!(!lock.exists(), "no lock left");
    assert_eq!(
        stage_and_history(&world),
        stage,
        "the stage and its history"
    );
    assert_eq!(
        common::snapshot::snapshot(&config),
        claude_before,
        "the folder of claude is not touched"
    );
    assert_eq!(
        fs::read_to_string(&conversation).unwrap(),
        content,
        "the conversation of the agent is still there"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_live_agent_is_ended_then_deleted() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let (mut nick, config) = spawn_with_claude_dir(&world, "sleep");
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 0);
    nick.wait_for("READY");
    let session = world.agents()[0].0.clone();
    let (conversation, content) = keep_conversation_in(&world, &proj, &config, &session);
    let pid = pids(&world)[0];
    // The sleep the fake claude leaves in its group: it ends with the agent.
    let sleep = pids(&world)[1];
    assert!(alive(pid));
    nick.send(SHORTCUT);
    wait_flat(&nick, "x encerrar · Delete apagar ·");
    let claude_before = common::snapshot::snapshot(&config);
    let stage = stage_and_history(&world);
    first_delete_question(
        &mut nick,
        &format!("{FIRST_QUESTION} Ele está rodando e será encerrado."),
        "NS-68: 1º diálogo de um agente vivo",
    );
    second_delete_question(&mut nick, "NS-68: 2º diálogo de um agente vivo");
    nick.send("s");
    wait_flat(
        &nick,
        "O agente proj · PO · NS-1 foi encerrado e apagado do nick. A conversa do claude \
         continua em ~/.claude.",
    );
    wait_dead(&nick, pid);
    wait_dead(&nick, sleep);
    let (_, row) = nick.selected_row().expect("a selection");
    assert!(row.contains("NS-1"), "its ticket selected: {row}");
    assert!(
        !only_the_tree(&nick).iter().any(|row| row.contains("PO  ")),
        "the node of the agent left: {:?}",
        only_the_tree(&nick)
    );
    nick.keep_screen("NS-68: árvore depois de apagar o agente vivo");
    assert!(world.agents().is_empty(), "{:?}", world.agents());
    assert!(!lock_of(&world, &session).exists(), "no lock left");
    assert_eq!(
        stage_and_history(&world),
        stage,
        "the stage and its history"
    );
    assert_eq!(common::snapshot::snapshot(&config), claude_before);
    assert_eq!(
        fs::read_to_string(&conversation).unwrap(),
        content,
        "the conversation of the agent is still there"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0), "no agent left: q quits at once");
}

#[test]
fn deleting_an_agent_is_cancelled_by_any_other_key() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let (mut nick, _) = spawn_with_claude_dir(&world, "echo");
    let session = open_and_stop(&mut nick, &world);
    let agents = world.agents();
    let tree = only_the_tree(&nick);
    // `n` on the first question.
    first_delete_question(&mut nick, FIRST_QUESTION, "NS-68: 1º diálogo, antes do n");
    nick.send("n");
    wait_flat(&nick, "Cancelado. Nada foi apagado.");
    wait_flat(&nick, "r retomar · o arquivar · Delete apagar · ← subir");
    assert_eq!(world.agents(), agents);
    assert_eq!(only_the_tree(&nick), tree);
    assert!(!lock_of(&world, &session).exists());
    // Esc on the second one.
    first_delete_question(&mut nick, FIRST_QUESTION, "NS-68: 1º diálogo, de novo");
    second_delete_question(&mut nick, "NS-68: 2º diálogo, antes do Esc");
    nick.send(ESC);
    nick.wait_until("the dialog to close", || {
        !nick.screen().contains("Tem certeza?")
    });
    wait_flat(&nick, "Cancelado. Nada foi apagado.");
    assert_eq!(world.agents(), agents);
    assert_eq!(only_the_tree(&nick), tree);
    assert!(!lock_of(&world, &session).exists());
    nick.keep_screen("NS-68: árvore depois de cancelar");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- structure: what is specific to claude lives only in src/claude/ (NS-79) ----

/// The opening of the instruction of the NS-41 (src/claude/mod.rs: `permission_notice`).
const NOTICE_OPENING: &str = "Regras de permissão: esta sessão foi aberta pelo nick";

/// The pieces only src/claude/ may hold in its production code: the instruction of the NS-41, the
/// records of the conversations (as Rust text: the `"cwd":"` in a normal or a raw string) and
/// the rules file.
const CLAUDE_ONLY: [&str; 6] = [
    NOTICE_OPENING,
    "continued-in",
    "continuedInSessionId",
    "\\\"cwd\\\":\\\"",
    "\"cwd\":\"",
    "permissions.json",
];

/// The pieces of `CLAUDE_ONLY` in `code`.
fn claude_only_violations(code: &str) -> Vec<&'static str> {
    CLAUDE_ONLY
        .into_iter()
        .filter(|piece| code.contains(piece))
        .collect()
}

/// Whether `text` has a permission rule: `Bash(` or `Read(` as a word (a `BufRead(` is not one).
fn has_rule(text: &str) -> bool {
    ["Bash(", "Read("].into_iter().any(|rule| {
        text.match_indices(rule).any(|(at, _)| {
            !text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    })
}

fn repo_file(path: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)).unwrap()
}

/// The templates of the prompt (auto_scrum/templates/*.md), with their names.
fn templates() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../auto_scrum/templates");
    let mut out: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "md"))
        .map(|path| {
            (
                path.display().to_string(),
                fs::read_to_string(&path).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn only_src_claude_holds_what_is_specific_to_claude() {
    let mut module = String::new();
    let mut checked = 0;
    for (name, source) in sources() {
        let code = production(&source);
        if name.contains("/src/claude/") {
            module.push_str(&code);
            module.push('\n');
            continue;
        }
        checked += 1;
        assert_eq!(
            claude_only_violations(&code),
            Vec::<&str>::new(),
            "{name}: only src/claude/ holds the rules, the notice and the records of claude"
        );
    }
    // Positive control across the whole module, including its submodules.
    for piece in CLAUDE_ONLY {
        if piece != "\"cwd\":\"" {
            assert!(module.contains(piece), "control: src/claude/ has {piece:?}");
        }
    }
    assert!(checked > 20, "the sources of src/ were read ({checked})");
}

/// The guard sees each piece in production code, and not in a comment nor in the unit tests.
#[test]
fn the_guard_of_src_claude_finds_each_piece() {
    for sample in [
        "const X: &str = \"Regras de permissão: esta sessão foi aberta pelo nick com\";",
        "if line.contains(b\"continued-in\") {}",
        "let k = \"continuedInSessionId\";",
        "const CWD: &[u8] = b\"\\\"cwd\\\":\\\"\";",
        "const CWD: &str = r#\"\"cwd\":\"\"#;",
        "const S: &str = include_str!(\"claude/permissions.json\");",
    ] {
        assert_eq!(
            claude_only_violations(&production(sample)).len(),
            1,
            "{sample}"
        );
    }
    assert_eq!(
        claude_only_violations(&production(
            "// a continued-in record\nfn a() {}\n#[cfg(test)]\nmod tests { \"continued-in\"; }"
        )),
        Vec::<&str>::new()
    );
}

/// NS-41: the instruction is never copied into the launcher, a template or src/prompt.rs (the
/// guard that was in lib/tests/test_claude.sh until the NS-79).
#[test]
fn the_notice_of_the_ns_41_is_not_in_the_launcher_the_templates_nor_prompt_rs() {
    let mut texts = templates();
    assert_eq!(texts.len(), 9, "the 9 templates were read");
    texts.push((
        "nick/src/launcher/mod.rs".into(),
        repo_file("nick/src/launcher/mod.rs"),
    ));
    texts.push(("nick/src/prompt.rs".into(), repo_file("nick/src/prompt.rs")));
    for (name, text) in texts {
        assert!(!text.contains(NOTICE_OPENING), "{name}");
    }
    // Positive control: the captured notice has the opening.
    assert!(repo_file("bin/tests/fixtures/argv/aviso_permissao.txt").starts_with(NOTICE_OPENING));
}

/// No permission rule (`Bash(`/`Read(`) in the production code of src/ (the launcher included, in
/// src/launcher/ since the NS-81) nor in the templates: the single source of the rules is
/// src/claude/permissions.json.
#[test]
fn no_rule_out_of_the_rules_file() {
    for (name, source) in sources() {
        assert!(!has_rule(&production(&source)), "{name}");
    }
    for (name, text) in templates() {
        assert!(!has_rule(&text), "{name}");
    }
    // Positive controls: the rules file has rules, and the check sees a word, not a BufRead(.
    assert!(has_rule(&repo_file("nick/src/claude/permissions.json")));
    assert!(has_rule("x = \"Read(~/.ssh/**)\""));
    assert!(has_rule("Bash(sudo *)"));
    assert!(!has_rule("let r = BufRead(x); MyBash(y);"));
}

#[test]
fn usage_imports_on_exit_while_navigation_stays_responsive() {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\""]);
    let config = world.home().join("claude config");
    let (history, _) = keep_conversation_in(&world, &proj, &config, "old");
    let cwd = serde_json::json!({"type":"user","cwd":proj});
    fs::write(
        history,
        format!("{cwd}\n{}", "{\"type\":\"user\"}\n".repeat(150000)),
    )
    .unwrap();
    let (mut nick, _) = spawn_with_claude_dir(&world, "echo");
    open_tickets(&mut nick, "proj");
    open_agent(&mut nick, 2);
    nick.wait_for("READY");
    let session = &world.agents()[0].0;
    let (file, _) = keep_conversation_in(&world, &proj, &config, session);
    let record = serde_json::json!({"type":"assistant","timestamp":"2026-12-21T12:00:00Z","message":{"id":"a","usage":{"output_tokens":3}}});
    fs::write(file, format!("{cwd}\n{record}\n")).unwrap();
    let quota = nick::docs::quota_path(&proj, session);
    fs::write(
        &quota,
        r#"{"rate_limits":{"seven_day":{"used_percentage":20,"resets_at":1800000000}}}"#,
    )
    .unwrap();
    nick.send("x");
    nick.wait_for("O agente proj · Dev · NS-1 terminou.");
    let db = rusqlite::Connection::open(world.db_path()).unwrap();
    nick.wait_until("usage saved",||db.query_row("SELECT count(*) FROM usage_sessions WHERE usage_agent_id IS NOT NULL AND attribution='agent'",[],|r|r.get::<_,i64>(0)).unwrap()==1);
    assert!(!quota.exists());
    assert_eq!(
        db.query_row(
            "SELECT window_minutes FROM usage_quotas WHERE engine='claude'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        10080
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the suite before a Review (NS-96) ----

/// `world_with` a suite of one script, out of the jail: `script`, in the project.
fn world_with_suite(script: &str) -> (World, PathBuf) {
    let (world, proj) = world_with(&["JAIL_ENABLED=\"false\"", "REVIEW_CHECKS=\"sh suite.sh\""]);
    fs::write(proj.join("suite.sh"), script).unwrap();
    (world, proj)
}

/// The flow of a Review up to the question of the suite.
fn ask_checks(nick: &mut Nick) {
    assert!(open_menu(nick));
    choose_session(nick, "Review");
    nick.send(ENTER);
    nick.wait_for("Rodar a suíte antes da IA?");
}

/// The form of the Review (its ID comes from the ticket) and the `s` of the preview, which
/// shows `preview`.
fn confirm_review(nick: &mut Nick, preview: &str) {
    confirm_review_of(nick, "claude", preview);
}

/// `confirm_review` of the `engine`.
fn confirm_review_of(nick: &mut Nick, engine: &str, preview: &str) {
    nick.send(ENTER);
    nick.wait_for("Tipo: Review");
    nick.send(ENTER);
    nick.wait_for(&format!("Confirma o envio para o {engine}? (s/N)"));
    if !preview.is_empty() {
        // The block is after the start of the prompt.
        for _ in 0..200 {
            if nick.screen().contains(preview) {
                break;
            }
            nick.send(DOWN);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        nick.wait_for(preview);
        nick.keep_screen(&format!("prévia do Review ({engine}): {preview}"));
    }
    nick.send("s");
}

/// The suite runs with its output on the panel, and the Review opens by itself with the summary.
#[test]
fn an_approved_suite_opens_the_review_by_itself() {
    let (world, proj) = world_with_suite(
        "echo SAIDA-DA-SUITE\nwhile [ ! -e ../go ]; do sleep 0.05; done\necho fim\n",
    );
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    ask_checks(&mut nick);
    nick.keep_screen("suite-pergunta");
    confirm_review(&mut nick, "[o resultado da suíte entra aqui]");
    nick.wait_for_panel("SAIDA-DA-SUITE");
    nick.keep_screen("suite-rodando");
    assert!(!logs(&world).claude.exists(), "no agent before the suite");
    fs::write(proj.parent().unwrap().join("go"), "").unwrap();
    nick.wait_for_flat("Review do NS-1 aberto com a suíte aprovada.");
    nick.wait_for_panel("READY");
    nick.keep_screen("suite-review-aberto");
    let prompt = read(&logs(&world).claude);
    assert!(prompt.contains("sh suite.sh — passou"), "{prompt}");
    assert!(!prompt.contains("SAIDA-DA-SUITE"), "only the summary");
    assert_eq!(
        read(&proj.join(".nick/docs/NS-1/suite/1-1.log")),
        "SAIDA-DA-SUITE\nfim\n"
    );
    nick.send("q");
    nick.wait_for("Sair do nick");
    nick.send("s");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// A failed suite opens nothing until the `g`, which sends the end of the output.
#[test]
fn a_failed_suite_waits_and_g_opens_the_review_with_it() {
    let (world, _) = world_with_suite("echo ERRO-GRAVE\nexit 3\n");
    let mut nick = spawn(&world, "sleep", &[]);
    open_tickets(&mut nick, "proj");
    ask_checks(&mut nick);
    confirm_review(&mut nick, "");
    nick.wait_for_panel("falhou, código de saída 3");
    nick.keep_screen("suite-falhou");
    assert!(world.agents().is_empty());
    nick.send("g");
    nick.wait_for_panel("READY");
    let prompt = read(&logs(&world).claude);
    assert!(prompt.contains("ERRO-GRAVE"), "{prompt}");
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
}

/// A new round of a live Review: the result goes to its terminal as one paste (the fake `paste`
/// only ends at the end marker); a terminal without the bracketed paste gets nothing, as each
/// line break would be an Enter, and the result keeps waiting.
#[test]
fn a_round_is_pasted_in_the_terminal_of_the_agent() {
    for (mode, pasted) in [("paste", true), ("sleep", false)] {
        let (world, proj) = world_with_suite("exit 0\n");
        let mut nick = spawn(&world, mode, &[]);
        open_tickets(&mut nick, "proj");
        ask_checks(&mut nick);
        nick.send(DOWN);
        nick.wait_for("> Abrir sem a suíte");
        confirm_review(&mut nick, "");
        nick.wait_for_panel("READY");
        nick.send(SHORTCUT);
        nick.wait_for_flat("s nova rodada");
        nick.send("s");
        if pasted {
            nick.wait_for("terminou.");
        } else {
            nick.wait_for_flat("não aceitou a colagem do resultado da suíte");
            nick.wait_for_flat("g seguir para o Review");
        }
        let db = nick::db::Db::open(&world.db_path()).unwrap();
        let ticket = db
            .list_tickets(world.project_id_at(&proj), true)
            .unwrap()
            .remove(0);
        let run = db.last_check_run(ticket.id).unwrap().unwrap();
        assert_eq!(run.outcome, nick::checks::RunOutcome::Passed);
        assert_eq!(run.decision.is_some(), pasted, "{mode}");
        kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
        assert_eq!(nick.wait_exit(), Some(143));
    }
}

/// Leaving the nick ends the processes of the suite, and the next opening shows it as
/// interrupted, opening nothing.
#[test]
fn leaving_the_nick_ends_the_suite() {
    for signal in [None, Some(Signal::SIGTERM)] {
        let (world, proj) = world_with_suite("sleep 300 &\necho $$ $! > ../pids\nwait\n");
        let mut nick = spawn(&world, "sleep", &[]);
        open_tickets(&mut nick, "proj");
        nick.send("s");
        let file = proj.parent().unwrap().join("pids");
        nick.wait_until("the suite", || {
            fs::read_to_string(&file).is_ok_and(|text| text.ends_with('\n'))
        });
        let pids: Vec<i32> = read(&file)
            .split_whitespace()
            .map(|pid| pid.parse().unwrap())
            .collect();
        assert_eq!(pids.len(), 2);
        match signal {
            None => nick.send("q"),
            Some(signal) => kill(Pid::from_raw(nick.pid()), signal).unwrap(),
        }
        assert_eq!(nick.wait_exit(), Some(signal.map_or(0, |_| 143)));
        for pid in pids {
            wait_dead(&nick, pid);
        }
        let mut again = spawn(&world, "sleep", &[]);
        open_tickets(&mut again, "proj");
        again.send(RIGHT);
        again.wait_for_tree("suíte interrompida");
        assert!(world.agents().is_empty());
        again.send("q");
        assert_eq!(again.wait_exit(), Some(0));
    }
}

// ---- the suite handed to the agent, and the venv of the project (NS-109) ----

/// The start of the request in the prompt of the agent.
const REQUEST: &str = "O nick não entrega o resultado da suíte neste Review:";

/// The nick on a ticket already in the Review, so no opening moves it, with the agents of the two
/// engines in `mode` and their conversations kept in the world.
fn spawn_for_review(world: &World, mode: &str) -> Nick {
    let db = rusqlite::Connection::open(world.db_path()).unwrap();
    db.execute("UPDATE tickets SET stage = 'review'", [])
        .unwrap();
    let config = world.home().join("claude config");
    fs::create_dir_all(config.join("projects")).unwrap();
    spawn(
        world,
        mode,
        &[
            ("CLAUDE_CONFIG_DIR", config.to_str().unwrap()),
            (
                "CODEX_HOME",
                world.root.join("codex-home").to_str().unwrap(),
            ),
            (
                "FAKE_CODEX_LOG",
                world.root.join("codex.argv").to_str().unwrap(),
            ),
            ("FAKE_CODEX_MODE", mode),
        ],
    )
}

/// `ask_checks` of the `engine`.
fn ask_checks_of(nick: &mut Nick, engine: &str) {
    if engine == "claude" {
        return ask_checks(nick);
    }
    assert!(open_menu(nick));
    choose_engine(nick, "Review");
    nick.send(DOWN);
    nick.wait_for("> Codex");
    nick.send(ENTER);
    nick.wait_for("Motor: Codex");
    nick.send(ENTER);
    nick.wait_for("Rodar a suíte antes da IA?");
}

fn argv_of(world: &World, engine: &str) -> String {
    match engine {
        "claude" => read(&logs(world).claude),
        _ => read(&world.root.join("codex.argv")),
    }
}

/// The changes of stage and the kinds of the requests stored.
fn changes_and_requests(world: &World) -> (i64, Vec<String>) {
    let db = rusqlite::Connection::open(world.db_path()).unwrap();
    let changes = db
        .query_row("SELECT count(*) FROM ticket_stage_changes", [], |row| {
            row.get(0)
        })
        .unwrap();
    let mut stmt = db
        .prepare("SELECT kind FROM check_requests ORDER BY id")
        .unwrap();
    let kinds = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    (changes, kinds)
}

/// A suite that failed by the environment: `a` opens the Review with the request and nothing of the
/// failure, and then resumes it, stopped, with the same request, in the two engines. The stage of
/// the ticket never moves.
fn the_agent_runs_the_suite(engine: &str) {
    let (world, proj) = world_with_suite("echo ERRO-DE-AMBIENTE\nexit 3\n");
    let mut nick = spawn_for_review(&world, "sleep");
    let (changes, _) = changes_and_requests(&world);
    let assert_asked = |argv: &str| {
        assert!(argv.contains(REQUEST), "{argv}");
        assert!(argv.contains("<comandos_da_suite>\nsh suite.sh\n</comandos_da_suite>"));
        assert!(argv.contains(".nick/docs/NS-1/suite-agente/rodada-"));
        for word in ["ERRO-DE-AMBIENTE", "FALHOU", "código de saída 3"] {
            assert!(!argv.contains(word), "{word}: {argv}");
        }
    };
    open_tickets(&mut nick, "proj");
    ask_checks_of(&mut nick, engine);
    confirm_review_of(&mut nick, engine, "");
    nick.wait_for_panel("falhou, código de saída 3");
    nick.wait_for_flat("a o agente roda");
    nick.keep_screen(&format!("NS-109: suíte que falhou, com o a ({engine})"));
    nick.send("a");
    nick.wait_for_panel("READY");
    nick.keep_screen(&format!("NS-109: Review aberto pelo a ({engine})"));
    assert_eq!(engines(&world), [engine]);
    let argv = argv_of(&world, engine);
    assert_asked(&argv);
    assert_eq!(
        changes_and_requests(&world),
        (changes, vec!["opening".to_string()])
    );

    // Stopped, and a new round that fails.
    nick.send(SHORTCUT);
    nick.wait_for_flat("x encerrar");
    nick.send("x");
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for_flat("foi encerrado.");
    let session = world.agents()[0].0.clone();
    if engine == "claude" {
        let config = world.home().join("claude config");
        keep_conversation_in(&world, &proj, &config, &session);
    } else {
        let home = world.root.join("codex-home");
        keep_codex_conversation(&proj, &home, &nick::codex::marker(&session));
    }
    nick.wait_for_flat("s nova rodada");
    nick.send("s");
    nick.wait_for_flat("a o agente roda");
    nick.send("a");
    nick.wait_for_flat("Retomar pedindo que ele rode a suíte? (s/N)");
    nick.keep_screen(&format!("NS-109: retomar com o pedido ({engine})"));
    nick.send("s");
    nick.wait_for_flat("Ele recebeu o pedido da suíte.");
    nick.wait_for_panel("READY");
    nick.wait_until("the argv of the resume", || {
        argv_of(&world, engine) != argv && argv_of(&world, engine).contains(REQUEST)
    });
    let argv = argv_of(&world, engine);
    assert!(argv.contains("[nick] Nova rodada do Review: "), "{argv}");
    assert_asked(&argv);
    assert_eq!(
        changes_and_requests(&world),
        (changes, vec!["opening".to_string(), "round".to_string()])
    );
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
}

#[test]
fn a_claude_review_is_asked_to_run_the_suite() {
    the_agent_runs_the_suite("claude");
}

#[test]
fn a_codex_review_is_asked_to_run_the_suite() {
    the_agent_runs_the_suite("codex");
}

/// "Abrir sem a suíte" and then a failed round of the live agent: the preview has the request, and
/// `a` pastes it in the terminal.
#[test]
fn a_live_review_gets_the_request_in_its_terminal() {
    for engine in ["claude", "codex"] {
        let (world, _) = world_with_suite("exit 3\n");
        let mut nick = spawn_for_review(&world, "paste");
        open_tickets(&mut nick, "proj");
        ask_checks_of(&mut nick, engine);
        nick.send(DOWN);
        nick.wait_for("> Abrir sem a suíte (o agente roda)");
        nick.keep_screen(&format!("NS-109: abrir sem a suíte ({engine})"));
        confirm_review_of(&mut nick, engine, "<comandos_da_suite>");
        nick.wait_for_panel("READY");
        nick.send(SHORTCUT);
        nick.wait_for_flat("s nova rodada");
        nick.send("s");
        nick.wait_for_flat("a o agente roda");
        nick.send("a");
        nick.wait_for("terminou.");
        let (_, requests) = changes_and_requests(&world);
        assert_eq!(requests, ["opening", "round"], "{engine}");
        kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
        assert_eq!(nick.wait_exit(), Some(143));
    }
}

/// The nick opened with the venv of the project activated, in the jail: of the programs planted in
/// the venv, only the `make` of the suite runs, and inside. They are planted with the nick already
/// open, as its start asks the ai-jail of the PATH its version.
#[test]
fn a_suite_uses_the_venv_and_runs_nothing_of_it_out_of_the_jail() {
    use std::os::unix::fs::PermissionsExt;
    let (world, proj) = world_with(&["JAIL_ENABLED=\"true\"", "REVIEW_CHECKS=\"make verify\""]);
    let bin = proj.join(".venv/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(proj.join(".venv/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    let path = format!("{}:{}", bin.display(), common::fake_path());
    let log = world.root.join("outer-paths");
    let mut nick = spawn(
        &world,
        "sleep",
        &[
            ("PATH", &path),
            ("FAKE_JAIL_PATH_LOG", log.to_str().unwrap()),
        ],
    );
    open_tickets(&mut nick, "proj");
    fs::write(&log, "").unwrap();
    let mark = |name: &str| world.root.join(format!("marca-{name}"));
    let planted = ["make", "ai-jail", "bwrap", "git"];
    for name in planted {
        let script = format!(
            "#!/bin/sh\necho \"${{FAKE_JAIL_INSIDE:-fora}} $VIRTUAL_ENV\" >> '{}'\n",
            mark(name).display()
        );
        fs::write(bin.join(name), script).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    nick.send("s");
    nick.wait_for_panel("make verify — passou");
    nick.wait_for_panel(".venv/");
    nick.keep_screen("NS-109: painel da suíte com a venv");
    let venv = proj.canonicalize().unwrap().join(".venv");
    assert_eq!(read(&mark("make")), format!("dentro {}\n", venv.display()));
    for name in &planted[1..] {
        assert!(!mark(name).exists(), "{name} ran: {}", read(&mark(name)));
    }
    let paths = read(&log);
    for probe in ["--version", "true"] {
        let prefix = format!("{probe} ");
        let mut probes = paths
            .lines()
            .filter(|line| line.starts_with(&prefix))
            .peekable();
        assert!(probes.peek().is_some(), "{paths}");
        assert!(
            probes.all(|line| !line.contains(bin.to_str().unwrap())),
            "{paths}"
        );
    }
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the way back to the Development (NS-108) ----

/// The kinds, the runs and the rounds of the deliveries stored, and the changes of stage.
type Delivered = (Vec<(i64, String, Option<i64>, Option<i64>)>, i64);

fn delivered(world: &World) -> Delivered {
    let db = rusqlite::Connection::open(world.db_path()).unwrap();
    let mut stmt = db
        .prepare(
            "SELECT u.agent_id, d.kind, d.run_id, d.review_round
             FROM development_deliveries d JOIN usage_agents u ON u.id = d.usage_agent_id
             ORDER BY d.id",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let changes = db
        .query_row("SELECT count(*) FROM ticket_stage_changes", [], |r| {
            r.get(0)
        })
        .unwrap();
    (rows, changes)
}

/// The review.md of the NS-1 with `rounds` (the result and the high problems of each one).
fn write_rounds(proj: &Path, rounds: &[(&str, i64)]) {
    let blocks: Vec<String> = rounds
        .iter()
        .zip(1..)
        .map(|((result, high), n)| {
            format!(
                "rodada: {n}\ngravada_em: 2099-01-0{n}T00:00:00.000Z\nresultado: {result}\n\
                 alta: {high}\nmédia: 0\nbaixa: 0\n"
            )
        })
        .collect();
    let dir = proj.join(".nick/docs/NS-1");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("review.md"),
        format!(
            "<!-- nick-review\n{}-->\n\n# Review\n\n- [ ] **(alta)** DEFEITO-DA-RODADA-{}\n",
            blocks.join("\n"),
            rounds.len()
        ),
    )
    .unwrap();
}

/// A Development open on the ticket, the focus back on the tree and the ticket selected.
fn with_development(nick: &mut Nick) {
    open_tickets(nick, "proj");
    open_agent(nick, 2);
    nick.wait_for_panel("READY");
    nick.send(SHORTCUT);
    nick.wait_for_flat("x encerrar");
    nick.send(LEFT);
    nick.wait_for_flat("g abrir agente");
}

#[test]
fn give_back_to_the_other_development() {
    let (world, proj) = world_with_suite("exit 1\n");
    let mut nick = spawn(&world, "paste", &[]);
    with_development(&mut nick);
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let second = db
        .insert_agent(
            nick::db::Owner::Ticket(1),
            "development",
            "codex",
            "second",
            "proj · Dev · NS-1",
            "NS-1",
            None,
        )
        .unwrap();
    db.stop_agent(second.id).unwrap();
    write_rounds(&proj, &[("reprovado", 1)]);
    let (_, changes) = delivered(&world);
    nick.send("b");
    nick.wait_for("> Retomar");
    nick.wait_for_flat("Colar no terminal de");
    nick.keep_screen("NS-110: Dev mais novo parado");
    nick.choose_in_dialog(DOWN, "Colar no terminal de");
    nick.keep_screen("NS-110: Dev anterior escolhido");
    nick.send(ENTER);
    nick.wait_for("terminou.");
    assert_eq!(
        delivered(&world),
        (vec![(1, "pasted".into(), None, Some(1))], changes)
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The whole cycle: the failed suite is pasted in the live Development, which is resumed later
/// with the rejected round alone; an approved round goes back to nobody. No stage changes.
#[test]
fn what_failed_goes_back_to_the_same_development() {
    let (world, proj) = world_with_suite("[ -e ../ok ] || { echo ERRO-GRAVE; exit 3; }\n");
    let (mut nick, config) = {
        let config = world.home().join("claude config");
        fs::create_dir_all(config.join("projects")).unwrap();
        let env = config.display().to_string();
        (
            spawn(&world, "paste", &[("CLAUDE_CONFIG_DIR", env.as_str())]),
            config,
        )
    };
    with_development(&mut nick);
    let (_, changes) = delivered(&world);
    nick.send("b");
    nick.wait_for_flat("não tem suíte com falha nem Review reprovado para devolver.");

    nick.send("s");
    nick.wait_for_tree("suíte falhou");
    nick.send("b");
    nick.wait_for("Suíte: falhou, 1 de 1");
    nick.wait_for("> Colar no terminal de");
    nick.keep_screen("NS-108: devolver a suíte ao Desenvolvimento vivo");
    nick.send(ENTER);
    // The fake ends at the end marker of the paste: nothing was typed after it.
    nick.wait_for("terminou.");
    assert_eq!(
        delivered(&world),
        (vec![(1, "pasted".into(), Some(1), None)], changes)
    );

    // It ended, and has the suite already.
    nick.send(LEFT);
    nick.wait_for_flat("g abrir agente");
    nick.send("b");
    nick.wait_for_flat("já recebeu o último resultado do NS-1.");

    // The suite passes, and the Review rejects: only the round goes.
    fs::write(proj.parent().unwrap().join("ok"), "").unwrap();
    nick.send("s");
    nick.wait_until("the second suite", || {
        let db = nick::db::Db::open(&world.db_path()).unwrap();
        let run = db.last_check_run(1).unwrap().unwrap();
        run.id == 2 && run.outcome == nick::checks::RunOutcome::Passed
    });
    write_rounds(&proj, &[("reprovado", 1)]);
    let session = world.agents()[0].0.clone();
    keep_conversation_in(&world, &proj, &config, &session);
    nick.send("b");
    nick.wait_for("Review: rodada 1, alta 1, média 0, baixa 0");
    assert!(!nick.screen().contains("Suíte: falhou, 1 de 1"));
    nick.wait_for("> Retomar");
    nick.keep_screen("NS-108: devolver o Review ao Desenvolvimento parado");
    nick.send(ENTER);
    // The dialog was the question: no second one.
    nick.wait_for_flat("Ele recebeu a devolução.");
    nick.wait_for_panel("READY");
    nick.keep_screen("NS-108: Desenvolvimento retomado com a devolução");
    nick.wait_until("the argv of the resume", || {
        read(&logs(&world).claude).contains("DEFEITO-DA-RODADA-1")
    });
    let argv = read(&logs(&world).claude);
    assert!(argv.contains("--resume"), "{argv}");
    assert!(!argv.contains("ERRO-GRAVE"), "only what is new: {argv}");
    assert_eq!(
        delivered(&world),
        (
            vec![
                (1, "pasted".into(), Some(1), None),
                (1, "resumed".into(), None, Some(1)),
            ],
            changes
        )
    );

    write_rounds(&proj, &[("reprovado", 1), ("aprovado", 0)]);
    nick.send(SHORTCUT);
    nick.wait_for_flat("x encerrar");
    nick.send(LEFT);
    nick.wait_for_flat("g abrir agente");
    nick.send("b");
    nick.wait_for_flat("O Review aprovou a última rodada do NS-1: não há o que devolver.");
    assert_eq!(delivered(&world).0.len(), 2);
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
}

/// A terminal without the bracketed paste gets nothing, and nothing is stored; the new Development
/// gets the message in its prompt.
#[test]
fn a_refused_paste_leaves_the_way_to_a_new_development() {
    let (world, _) = world_with_suite("echo ERRO-GRAVE\nexit 3\n");
    let mut nick = spawn(&world, "sleep", &[]);
    with_development(&mut nick);
    let (_, changes) = delivered(&world);
    nick.send("s");
    nick.wait_for_tree("suíte falhou");
    nick.send("b");
    nick.wait_for("> Colar no terminal de");
    nick.send(ENTER);
    nick.wait_for_flat("não aceitou a colagem");
    assert_eq!(delivered(&world), (vec![], changes));

    // Now with a big context: the new one is the suggestion.
    let db = rusqlite::Connection::open(world.db_path()).unwrap();
    db.execute_batch(
        "INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,project_path,
             attribution,status,reader_version,read_at)
         SELECT engine,'read',id,project_name,project_path,'agent','ok',2,'now' FROM usage_agents;
         INSERT INTO usage_calls(usage_session_id,engine,call_key,at,context,subagent)
         SELECT id,engine,'c','2026-12-29T10:00:00Z',298000,0 FROM usage_sessions
         WHERE session_id='read';",
    )
    .unwrap();
    nick.send("b");
    nick.wait_for("Contexto: 298.000 tokens · GRANDE (limite 100.000)");
    nick.wait_for("> Abrir um Desenvolvimento novo");
    nick.keep_screen("NS-108: devolver a um Desenvolvimento novo");
    nick.send(ENTER);
    nick.wait_for("Qual motor vai rodar o agente?");
    nick.send(ENTER);
    nick.wait_for("> Sessão nova");
    nick.send(ENTER);
    nick.wait_for("Arquivo do plano");
    nick.send(ENTER);
    nick.wait_for("Confirma o envio para o claude? (s/N)");
    nick.send("s");
    nick.wait_for_flat("A devolução foi no prompt dele.");
    nick.wait_until("the prompt of the new one", || {
        read(&logs(&world).claude).contains("ERRO-GRAVE")
    });
    nick.keep_screen("NS-108: Desenvolvimento novo aberto com a devolução");
    assert_eq!(world.agents().len(), 2);
    assert_eq!(
        delivered(&world),
        (vec![(2, "opening".into(), Some(1), None)], changes)
    );
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
}

/// The comparison of the corrections reaches the `u` of the project.
#[test]
fn the_usage_of_the_project_compares_the_corrections() {
    let (world, _) = world_with(&["JAIL_ENABLED=\"false\""]);
    let db = rusqlite::Connection::open(world.db_path()).unwrap();
    db.execute_batch(
        "UPDATE tickets SET stage='done';
         INSERT INTO usage_agents(id,ticket_id,session_id,engine,stage,project_name,project_path,
             owner_type,owner_key,name,opened_at)
         SELECT n,t.id,s,e,g,p.name,p.path,'ticket',t.key,'n','2026-01-01T00:00:00Z'
         FROM tickets t JOIN projects p ON p.id=t.project_id,
             (SELECT 91 n,'dv' s,'claude' e,'development' g
              UNION ALL SELECT 92,'rv','codex','review')
         WHERE t.key='NS-1';
         INSERT INTO usage_sessions(id,engine,session_id,usage_agent_id,project_name,project_path,
             owner_key,stage,attribution,status,reader_version,read_at)
         SELECT id,engine,session_id,id,project_name,project_path,owner_key,stage,'agent','ok',2,
             'now' FROM usage_agents;
         INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,
             cache_read,output,subagent)
         VALUES (92,'codex','r1','2026-01-01T01:00:00Z',10,0,0,0,0),
                (91,'claude','d1','2026-01-01T02:00:00Z',100,0,0,0,0);
         INSERT INTO usage_turns VALUES (92,'2026-01-01T01:00:00Z','prompt');
         INSERT INTO review_rounds VALUES (92,'2026-01-01T01:00:00Z','rejected',1,0,0,'ok',1,'n');
         INSERT INTO development_deliveries(usage_agent_id,kind,has_checks,review_round,review_at,
             delivered_at)
         VALUES (91,'pasted',0,1,'2026-01-01T01:30:00Z','2026-01-01T01:40:00Z');",
    )
    .unwrap();
    let mut nick = spawn(&world, "sleep", &[]);
    nick.wait_for_flat("proj");
    nick.open_project("proj");
    nick.send("u");
    nick.wait_for("Correções devolvidas ao Dev · Claude");
    nick.send("\x1b[F"); // End
    nick.wait_for("com entrega · 1 tickets");
    nick.wait_for("ticket 110 · correções 100");
    nick.keep_screen("NS-108: a comparação no u do projeto");
    kill(Pid::from_raw(nick.pid()), Signal::SIGTERM).unwrap();
    assert_eq!(nick.wait_exit(), Some(143));
}
