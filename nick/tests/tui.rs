//! Integration tests of the TUI: the real `nick` binary in a PTY (tests/common), with a
//! temporary HOME and XDG_STATE_HOME (never the operator's database). Until the NS-82 the
//! NICK_INIT_BIN pointed at a fake bin/nick-init; the config is created by the form now.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use std::time::{Duration, Instant};

use common::{
    DOWN, ENTER, ESC, KITTY_OFF, KITTY_ON, KITTY_QUERY, LEFT, TAB, UP, World, assert_in_order,
};
use nick::mascot::MASCOT_ROWS;

const ALT_ON: &str = "\x1b[?1049h";
const ALT_OFF: &str = "\x1b[?1049l";
const CURSOR_ON: &str = "\x1b[?25h";
/// The bracketed paste of the outer terminal (on the whole time the TUI is, NS-67) and the
/// mouse capture (only on the terminal of an agent).
const PASTE_ON: &str = "\x1b[?2004h";
const PASTE_OFF: &str = "\x1b[?2004l";
const MOUSE_ON: &str = "\x1b[?1000h";
/// A paste as the outer terminal sends it with the bracketed paste on.
fn bracketed(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}

/// Opens the module on the tree (NS-38; before, the Projects screen), the module selected.
fn open_projects(nick: &mut common::Nick) {
    nick.wait_for(" Navegação ");
    nick.open_node("auto_scrum");
    nick.wait_for_flat("a adicionar projeto");
}

/// On the module (where `a` adds a project), types `path` in the add field and confirms.
fn add(nick: &mut common::Nick, path: &Path) {
    nick.select("auto_scrum");
    nick.wait_for_flat("a adicionar projeto");
    nick.send("a");
    nick.wait_for("Caminho da pasta do projeto:");
    nick.send(path.to_str().unwrap());
    nick.wait_for(path.file_name().unwrap().to_str().unwrap());
    nick.send(ENTER);
}

/// The output after the last time the TUI left the alternate screen: only cursor shows.
fn assert_restored_at_the_end(raw: &str) {
    let off = raw.rfind(ALT_OFF).expect("the alternate screen was left");
    assert!(
        raw.rfind(ALT_ON).is_none_or(|on| on < off),
        "nothing re-entered it: {raw:?}"
    );
    let tail = &raw[off + ALT_OFF.len()..];
    assert!(tail.starts_with(CURSOR_ON), "the cursor is shown: {tail:?}");
    // NS-67: the bracketed paste, on the whole time, is off at the end.
    if let Some(last_on) = raw.rfind(PASTE_ON) {
        assert!(
            raw.rfind(PASTE_OFF).is_some_and(|o| o > last_on),
            "the bracketed paste was turned off: {raw:?}"
        );
    }
}

// ---- any cwd, and where the database lives ----

#[test]
fn it_shows_the_same_list_from_any_cwd() {
    let world = World::new();
    let alfa = world.dir("alfa", true);
    let beta = world.dir("beta", true);
    world.register(&alfa);
    world.register(&beta);
    let elsewhere = world.dir("elsewhere", false);
    let mut screens = Vec::new();
    for cwd in [Path::new("/"), elsewhere.as_path(), alfa.as_path()] {
        let mut nick = world.spawn(cwd, &[]);
        open_projects(&mut nick);
        nick.wait_for("beta");
        screens.push(nick.screen());
        nick.send("q");
        assert_eq!(nick.wait_exit(), Some(0), "cwd {}", cwd.display());
    }
    // The tree shows the names (NS-38); the path is in the panel of the project.
    assert!(screens[0].contains("▸ ■ alfa"), "{}", screens[0]);
    assert!(screens[0].contains("▸ ■ beta"));
    let _ = (&alfa, &beta);
    assert_eq!(screens[0], screens[1]);
    assert_eq!(screens[0], screens[2]);
}

#[test]
fn the_database_is_born_in_xdg_state_home() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert!(world.db_path().is_file());
    assert!(!world.home().join(".local").exists());
}

#[test]
fn without_xdg_state_home_the_database_is_born_in_home() {
    let world = World::new();
    let env: Vec<(String, String)> = world
        .env()
        .into_iter()
        .filter(|(k, _)| k != "XDG_STATE_HOME")
        .collect();
    let mut nick = common::Nick::spawn(&world.root, &env);
    nick.wait_for(" Navegação ");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let dir = world.home().join(".local/state/nick");
    assert!(dir.join("nick.db").is_file());
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(!world.state().exists());
}

#[test]
fn without_home_it_does_not_open_and_exits_with_1() {
    let world = World::new();
    let mut nick = common::Nick::spawn(&world.root, &[]);
    assert_eq!(nick.wait_exit(), Some(1));
    let raw = nick.raw();
    assert!(
        raw.contains(
            "Erro: não sei onde guardar o banco do nick (HOME e XDG_STATE_HOME não definidos)."
        ),
        "{raw:?}"
    );
    assert!(!raw.contains(ALT_ON), "the TUI never opened");
}

// ---- leaving: q, error, panic ----

#[test]
fn q_exits_with_0_and_restores_the_terminal() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let raw = nick.raw();
    assert!(raw.contains(ALT_ON));
    assert_restored_at_the_end(&raw);
}

// ---- NS-67: the bracketed paste outside the agent ----

/// D1: the bracketed paste is on from the opening, before any agent, without the mouse, and off
/// on the way out.
#[test]
fn the_bracketed_paste_is_on_from_the_opening_and_off_at_the_end() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    nick.wait_for_raw(PASTE_ON);
    let raw = nick.raw();
    assert_in_order(&raw, 0, &[ALT_ON, PASTE_ON]);
    assert!(
        !raw.contains(MOUSE_ON),
        "no mouse outside the agent: {raw:?}"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let raw = nick.raw();
    assert!(
        raw.rfind(PASTE_OFF).unwrap() > raw.rfind(PASTE_ON).unwrap(),
        "off at the end: {raw:?}"
    );
    assert!(!raw.contains(MOUSE_ON), "{raw:?}");
    assert_restored_at_the_end(&raw);
}

/// D2 end to end: a paste with the shortcuts (`x`, `o`, `r`, `m`, `s`, `q`) and line breaks on
/// a ticket of the tree does nothing (no dialog, nothing hidden, no quit); in the field of a
/// new project it becomes one line and the dialog stays open.
#[test]
fn a_paste_on_the_tree_does_nothing_and_in_a_field_is_one_line() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    world.ticket(&proj, "NS-1", "Primeiro");
    world.ticket(&proj, "NS-2", "Segundo");
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.select("NS-1");
    nick.wait_for_flat("e editar título");
    let (tickets, stored) = (world.tickets(None), world.stored());
    let (rows, selected) = (nick.tree_rows(), nick.selected_row());
    nick.send(&bracketed("x\no\nr\nm\ns\nq\n\r\n"));
    // `e` after the paste: its dialog shows that the paste opened nothing (an `m`, an `o` or a
    // `q` taken as keys would be on screen, or would have quit) and was handled.
    nick.send("e");
    nick.wait_for("Editar título");
    nick.wait_for("ID: NS-1");
    nick.keep_screen("NS-67: depois da colagem com x o r m s q na árvore, o e abre o título");
    assert_eq!(world.tickets(None), tickets, "nothing hidden or changed");
    assert_eq!(world.stored(), stored);
    nick.send(ESC);
    nick.wait_for_flat("e editar título");
    assert_eq!(nick.tree_rows(), rows);
    assert_eq!(nick.selected_row(), selected);
    // The field of a new project: one line, the dialog open.
    nick.select("auto_scrum");
    nick.wait_for_flat("a adicionar projeto");
    nick.send("a");
    nick.wait_for("Caminho da pasta do projeto:");
    nick.send(&bracketed("/tmp\n/outro"));
    nick.wait_for("/tmp /outro");
    nick.keep_screen("NS-67: a colagem de duas linhas no campo do caminho vira uma linha");
    assert!(nick.screen().contains("Caminho da pasta do projeto:"));
    assert_eq!(world.stored(), stored, "nothing added");
    nick.send(ESC);
    nick.wait_for_flat("a adicionar projeto");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
}

#[test]
fn ctrl_c_exits_from_the_text_field() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.send("a");
    nick.wait_for("Caminho da pasta do projeto:");
    nick.send("q");
    nick.send("\x03");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
}

#[test]
fn an_unreadable_database_exits_with_1_and_a_message() {
    let world = World::new();
    fs::create_dir_all(world.db_path()).unwrap();
    let mut nick = world.spawn(&world.root, &[]);
    assert_eq!(nick.wait_exit(), Some(1));
    let raw = nick.raw();
    assert!(
        raw.contains(&format!(
            "Erro: não consegui abrir o banco do nick {}: ",
            world.db_path().display()
        )),
        "{raw:?}"
    );
    assert!(!raw.contains(ALT_ON), "the TUI never opened");
}

#[test]
fn an_error_inside_the_tui_restores_the_terminal_and_exits_with_1() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[("NICK_TEST_PANIC", "error")]);
    assert_eq!(nick.wait_exit(), Some(1));
    let raw = nick.raw();
    let on = raw.find(ALT_ON).expect("the TUI opened");
    let off = raw.rfind(ALT_OFF).expect("the alternate screen was left");
    let message = raw
        .find("nick: NICK_TEST_PANIC: erro de teste")
        .unwrap_or_else(|| panic!("the error message: {raw:?}"));
    assert!(
        on < off && off < message,
        "restored before the message: {raw:?}"
    );
    assert!(raw[off..].contains(CURSOR_ON));
}

fn assert_clean_panic(trigger: &str) {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[("NICK_TEST_PANIC", trigger)]);
    let code = nick.wait_exit();
    let raw = nick.raw();
    assert_eq!(code, Some(101), "exits with 101 ({trigger}): {raw:?}");
    let off = raw.rfind(ALT_OFF).expect("the alternate screen was left");
    let message = raw
        .find("NICK_TEST_PANIC: panic de teste")
        .unwrap_or_else(|| panic!("the panic message: {raw:?}"));
    assert!(off < message, "restored before the panic message: {raw:?}");
    assert!(raw[off..message].contains(CURSOR_ON), "{raw:?}");
}

#[test]
fn a_panic_in_the_main_thread_restores_and_exits_with_101() {
    assert_clean_panic("main");
}

#[test]
fn a_panic_in_a_secondary_thread_restores_and_exits_with_101() {
    assert_clean_panic("thread");
}

// ---- the keyboard mode of the kitty protocol (NS-49) ----

#[test]
fn without_keyboard_enhancement_the_nick_sends_no_keyboard_mode() {
    let world = World::new();
    let start = Instant::now();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    let opened = start.elapsed();
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let raw = nick.raw();
    assert!(raw.contains(KITTY_QUERY), "the nick asked: {raw:?}");
    assert!(!raw.contains(KITTY_ON), "{raw:?}");
    assert!(!raw.contains(KITTY_OFF), "{raw:?}");
    assert!(
        opened < Duration::from_millis(1500),
        "the opening did not wait for the query: {opened:?}"
    );
}

#[test]
fn with_keyboard_enhancement_the_mode_is_on_and_off_on_quit() {
    let world = World::new();
    let mut nick = world.spawn_kitty(&world.root, &[]);
    nick.wait_for(" Navegação ");
    nick.wait_for_raw(KITTY_ON);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    let raw = nick.raw();
    let last_on = raw.rfind(KITTY_ON).unwrap();
    assert_in_order(&raw, last_on, &[KITTY_ON, KITTY_OFF, ALT_OFF]);
    assert_eq!(raw.matches(KITTY_ON).count(), 1, "{raw:?}");
    assert_eq!(raw.matches(KITTY_OFF).count(), 1, "a single pop: {raw:?}");
    assert_restored_at_the_end(&raw);
}

#[test]
fn with_keyboard_enhancement_an_error_turns_the_mode_off_before_the_message() {
    let world = World::new();
    let mut nick = world.spawn_kitty(&world.root, &[("NICK_TEST_PANIC", "error")]);
    assert_eq!(nick.wait_exit(), Some(1));
    let raw = nick.raw();
    assert_in_order(
        &raw,
        0,
        &[KITTY_ON, KITTY_OFF, "nick: NICK_TEST_PANIC: erro de teste"],
    );
}

fn assert_panic_turns_the_mode_off(trigger: &str) {
    let world = World::new();
    let mut nick = world.spawn_kitty(&world.root, &[("NICK_TEST_PANIC", trigger)]);
    assert_eq!(nick.wait_exit(), Some(101), "{trigger}");
    let raw = nick.raw();
    assert_in_order(
        &raw,
        0,
        &[KITTY_ON, KITTY_OFF, "NICK_TEST_PANIC: panic de teste"],
    );
}

#[test]
fn with_keyboard_enhancement_a_panic_in_the_main_thread_turns_the_mode_off() {
    assert_panic_turns_the_mode_off("main");
}

#[test]
fn with_keyboard_enhancement_a_panic_in_a_secondary_thread_turns_the_mode_off() {
    assert_panic_turns_the_mode_off("thread");
}

// ---- adding through the TUI ----

#[test]
fn a_directory_with_config_is_registered() {
    let world = World::new();
    let proj = world.dir("meu", true);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.wait_for("Nenhum projeto cadastrado. Pressione a para adicionar.");
    add(&mut nick, &proj);
    nick.wait_for(&format!("Projeto cadastrado: meu ({}).", proj.display()));
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(world.stored(), [proj]);
}

/// Opens the alert for a directory without config and presses "Criar configuração".
fn press_create(nick: &mut common::Nick, dir: &Path) {
    open_projects(nick);
    add(nick, dir);
    nick.wait_for("Esta pasta não tem a configuração do nick.");
    nick.send(LEFT);
    nick.wait_for("Cancelar");
    nick.send(ENTER);
}

/// The index of the field of `name` in the form (the order of the registry).
fn field(name: &str) -> usize {
    nick::config::NICK_KEYS
        .iter()
        .position(|key| key.name == name)
        .unwrap()
}

/// In the form with the focus on its first field: goes to the field of `name`, types `text` and
/// goes to Salvar (↓ past the last field) and presses it.
fn fill_and_save(nick: &mut common::Nick, name: &str, text: &str) {
    nick.send(&DOWN.repeat(field(name)));
    nick.send(text);
    nick.wait_for(text);
    let to_save = nick::config::NICK_KEYS.len() - field(name);
    nick.send(&DOWN.repeat(to_save));
    nick.send(ENTER);
}

/// NS-82: "Criar configuração" opens the form; Salvar writes the files of the old bin/nick-init
/// (the nick.conf equal to the one captured from it, with the JIRA_URL typed) and registers.
#[test]
fn the_form_creates_the_config_and_registers_the_project() {
    let world = World::new();
    let bare = world.dir("bare", false);
    let mut nick = world.spawn(&world.root, &[]);
    press_create(&mut nick, &bare);
    nick.wait_for(" Criar configuração ");
    nick.wait_for("Estrutura do nick em .nick/:");
    assert!(nick.on_alternate_screen(), "the form is in the TUI");
    nick.keep_screen("NS-82: o formulário de criação da configuração");
    fill_and_save(&mut nick, "JIRA_URL", "https://j/browse/");
    nick.wait_for_flat(&format!("Projeto cadastrado: bare ({}).", bare.display()));
    assert!(
        nick.flat_screen().contains(&format!(
            "Projeto criado em {} — edite antes de usar.",
            bare.join(".nick/nick.conf").display()
        )),
        "{}",
        nick.screen()
    );
    assert_eq!(
        fs::read_to_string(bare.join(".nick/nick.conf")).unwrap(),
        include_str!("fixtures/config/nick.conf.jira_url")
    );
    assert_eq!(
        fs::read_to_string(bare.join(".nick/.gitignore")).unwrap(),
        "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n"
    );
    assert!(bare.join(".nick/troca").is_dir());
    assert!(bare.join(".nick/docs").is_dir());
    assert_eq!(world.stored(), std::slice::from_ref(&bare));
    // NS-92, D1: the standard of the instructions is offered to the new project; Esc writes
    // nothing.
    nick.wait_for(" Instruções do projeto ");
    nick.wait_for("[ Criar o que falta ]");
    nick.keep_screen("NS-92: o diálogo das instruções logo depois de criar a configuração");
    nick.send(ESC);
    nick.wait_screen("the dialog closed", |screen| {
        !screen.contents().contains("Instruções do projeto")
    });
    assert!(!bare.join("AGENTS.md").exists());
    assert!(!bare.join(".nick/HISTORY.md").exists());
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_restored_at_the_end(&nick.raw());
}

/// NS-82: `c` on a project with its config opens the edit; Salvar changes only the line of the
/// field changed.
#[test]
fn c_on_a_project_edits_one_key() {
    let world = World::new();
    let before = nick::config::skeleton(&[]);
    let proj = world.dir("proj", false);
    fs::create_dir_all(proj.join(".nick")).unwrap();
    fs::write(proj.join(".nick/nick.conf"), &before).unwrap();
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("proj");
    nick.wait_for_flat("c configuração");
    nick.send("c");
    nick.wait_for(" Editar configuração ");
    fill_and_save(&mut nick, "JIRA_URL", "https://e/browse/");
    nick.wait_for_flat("Configuração salva em");
    assert_eq!(
        fs::read(proj.join(".nick/nick.conf")).unwrap(),
        nick::config::update(
            before.as_bytes(),
            &[("JIRA_URL", "https://e/browse/")],
            false
        )
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-94: a project that follows the standard and was never cleaned: the alert in red with its
/// reason on the panel, the help and the dialog; "Criar ticket de limpeza" creates the ticket of
/// cleanup with the check before in its folder.
#[test]
fn a_project_never_cleaned_offers_the_ticket_of_cleanup() {
    use nick::instructions::Item;
    let world = World::new();
    let proj = world.dir("siga", false);
    fs::create_dir_all(proj.join(".nick")).unwrap();
    fs::write(proj.join(".nick/nick.conf"), nick::config::skeleton(&[])).unwrap();
    nick::docs::adopt_instructions(
        &proj,
        &[
            Item::Agents,
            Item::Claude,
            Item::Quality,
            Item::History,
            Item::HistoryLine,
        ],
    )
    .unwrap();
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("siga");
    nick.wait_for_flat(
        "Limpeza das instruções pendente: Limpeza das instruções nunca foi feita. Tecla i.",
    );
    nick.wait_for_flat("i instruções (limpeza pendente)");
    nick.keep_screen("NS-94: projeto nunca limpo, alerta no painel e na ajuda");
    nick.send("i");
    nick.wait_for(" Instruções do projeto ");
    nick.wait_for_flat("Padrão em dia.");
    nick.wait_for_flat("Limpeza das instruções pendente: Limpeza das instruções nunca foi feita.");
    nick.wait_for_flat("Validação: 0 falhas, 0 avisos.");
    nick.wait_for("[ Criar ticket de limpeza ]   [ Fechar ]");
    nick.keep_screen("NS-94: diálogo com o alerta e o botão da limpeza");
    nick.send(ENTER);
    nick.wait_for_flat("Criar o ticket de limpeza das instruções de siga?");
    nick.keep_screen("NS-94: confirmação do ticket de limpeza");
    nick.send("s");
    nick.wait_for_flat("Validação antes: 0 falhas, 0 avisos.");
    nick.wait_for_flat("Limpar as instruções do projeto");
    nick.keep_screen("NS-94: ticket de limpeza criado");
    let checks: Vec<_> = fs::read_dir(proj.join(".nick/docs"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("validacao-antes.txt"))
        .filter(|path| path.is_file())
        .collect();
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(
        fs::read_to_string(&checks[0]).unwrap(),
        "Resultado: passou (0 avisos).\n"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-92: `i` on a project with only a CLAUDE.md of its own (the case of the siga): the state,
/// "Criar o que falta" (the CLAUDE.md untouched, no AGENTS.md) and "Criar ticket de migração",
/// whose ID the dialog shows afterwards in place of the button.
#[test]
fn i_on_a_project_offers_the_standard_of_the_instructions() {
    let world = World::new();
    let proj = world.dir("siga", false);
    fs::create_dir_all(proj.join(".nick")).unwrap();
    fs::write(proj.join(".nick/nick.conf"), nick::config::skeleton(&[])).unwrap();
    fs::write(
        proj.join(".nick/.gitignore"),
        "*\n!.gitignore\n!nick.conf\n",
    )
    .unwrap();
    let claude = "regra própria\n".repeat(5_000);
    fs::write(proj.join("CLAUDE.md"), &claude).unwrap();
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("siga");
    nick.wait_for_flat("i instruções");
    nick.send("i");
    nick.wait_for(" Instruções do projeto ");
    nick.wait_for_flat("Migração pendente: Falta o AGENTS.md na raiz do projeto.");
    nick.wait_for_flat("✗ CLAUDE.md: 73,2 KiB, não é só a linha @AGENTS.md");
    nick.wait_for("[ Criar o que falta ]   [ Criar ticket de migração ]   [ Fechar ]");
    nick.keep_screen("NS-92: tecla i num projeto só com CLAUDE.md próprio");
    // Criar o que falta: the confirmation lists exactly what is created.
    nick.send(ENTER);
    nick.wait_for("Criar no projeto siga:");
    nick.wait_for("- criar QUALITY.md (o modelo do padrão)");
    nick.wait_for("- criar .nick/HISTORY.md");
    nick.wait_for("- acrescentar a linha !HISTORY.md ao .nick/.gitignore");
    nick.keep_screen("NS-92: confirmação de Criar o que falta");
    nick.send("s");
    nick.wait_for_flat("Instruções do projeto: QUALITY.md criado; .nick/HISTORY.md criado;");
    nick.wait_for("[ Criar ticket de migração ]   [ Fechar ]");
    assert_eq!(fs::read_to_string(proj.join("CLAUDE.md")).unwrap(), claude);
    assert!(!proj.join("AGENTS.md").exists());
    assert!(proj.join(".nick/HISTORY.md").is_file());
    assert!(proj.join("QUALITY.md").is_file());
    assert!(
        !proj.join("docs").exists(),
        "the standard goes to the folder of the ticket"
    );
    assert_eq!(
        fs::read_to_string(proj.join(".nick/.gitignore")).unwrap(),
        "*\n!.gitignore\n!nick.conf\n!HISTORY.md\n"
    );
    nick.keep_screen("NS-92: depois de Criar o que falta");
    // Criar ticket de migração (focused now: the first button).
    nick.send(ENTER);
    nick.wait_for_flat("Criar o ticket de migração das instruções de siga?");
    nick.keep_screen("NS-92: confirmação do ticket de migração");
    nick.send("s");
    nick.wait_for_flat("Ticket criado com o ID provisório");
    nick.wait_for_flat("Migrar as instruções do projeto para o padrão AGENTS.md");
    nick.keep_screen("NS-92: ticket de migração criado e selecionado");
    // Back on the project: the ID of the ticket open, no button to create another.
    nick.select("siga");
    nick.wait_for_flat("i instruções");
    nick.send("i");
    nick.wait_for("Ticket de migração aberto:");
    nick.wait_for("[ Fechar ]");
    assert!(
        !nick.flat_screen().contains("[ Criar ticket de migração ]"),
        "{}",
        nick.screen()
    );
    nick.keep_screen("NS-92: diálogo com o ticket de migração aberto");
    nick.send(ESC);
    nick.wait_screen("the dialog closed", |screen| {
        !screen.contents().contains("Ticket de migração aberto")
    });
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-82: a nick.conf without some keys is red on the node of the project; `c` opens the update,
/// Salvar appends the keys and the red goes.
#[test]
fn a_config_without_keys_is_red_and_the_update_solves_it() {
    let world = World::new();
    let before = "STACK_DESCRIPTION=\"x\"\n";
    let proj = world.dir("proj", false);
    fs::create_dir_all(proj.join(".nick")).unwrap();
    fs::write(proj.join(".nick/nick.conf"), before).unwrap();
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.wait_for("atualizar configuração");
    nick.select("proj");
    nick.wait_for_flat("Configuração desatualizada: faltam");
    nick.keep_screen("NS-82: projeto com nick.conf sem chaves, em vermelho");
    nick.send("c");
    nick.wait_for(" Atualizar configuração ");
    nick.keep_screen("NS-82: o formulário de atualização com as chaves que faltam");
    // Salvar with no field changed: ↑ twice from the first field (Cancelar, then Salvar).
    nick.send(UP);
    nick.send(UP);
    nick.send(ENTER);
    nick.wait_for_flat("Configuração salva em");
    nick.wait_screen("the red is gone", |screen| {
        !screen.contents().contains("atualizar configuração")
    });
    assert_eq!(
        fs::read(proj.join(".nick/nick.conf")).unwrap(),
        nick::config::update(before.as_bytes(), &[], true)
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// The config is only written by Salvar: Esc on the alert and its Cancelar create nothing.
#[test]
fn the_config_is_only_created_from_the_form() {
    let world = World::new();
    let bare = world.dir("bare", false);
    fs::write(bare.join("README.md"), "# bare\n").unwrap();
    fs::create_dir_all(bare.join("src")).unwrap();
    fs::write(bare.join("src/main.rs"), "fn main() {}\n").unwrap();
    let before = common::snapshot(&bare);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    add(&mut nick, &bare);
    nick.wait_for("Esta pasta não tem a configuração do nick.");
    nick.send(ESC);
    // The help of the module, and not a text of the tree (visible behind the alert): an ESC
    // sent together with the next key would be read as Alt+key (NS-32).
    nick.wait_for_flat("a adicionar projeto");
    // Again, now leaving through the focused "Cancelar".
    add(&mut nick, &bare);
    nick.wait_for("Esta pasta não tem a configuração do nick.");
    nick.send(ENTER);
    nick.wait_for("Nenhum projeto cadastrado");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(
        common::snapshot(&bare),
        before,
        "no file created in the project"
    );
    assert_eq!(world.stored(), Vec::<std::path::PathBuf>::new());
}

// ---- removing and availability ----

#[test]
fn removing_keeps_every_file_of_the_project() {
    let world = World::new();
    let proj = world.dir("proj", true);
    fs::write(proj.join("dado.txt"), "importante\n").unwrap();
    world.register(&proj);
    let before = common::snapshot(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("proj");
    nick.send("r");
    nick.wait_for("(s/N)");
    nick.send("n");
    nick.wait_for_flat("r remover");
    assert_eq!(world.stored(), std::slice::from_ref(&proj));
    nick.send("r");
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for("Projeto removido do nick: proj. Nenhum arquivo foi apagado.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(world.stored(), Vec::<std::path::PathBuf>::new());
    assert_eq!(common::snapshot(&proj), before);
}

/// NS-46: the removal of a project has no way back, so its dialog has the focus border in red
/// (`ui::IRREVERSIBLE_COLOR`, SGR 31: `Idx(1)`), the only `┏` on the screen; cancelling keeps
/// the project.
#[test]
fn the_removal_dialog_has_the_red_focus_border() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("proj");
    nick.send("r");
    nick.wait_for("(s/N)");
    nick.wait_until("the list without the focus", || {
        nick.cell(0, 0) == ("┌".into(), vt100::Color::Default)
    });
    let corners = nick.cells_of("┏");
    assert_eq!(corners.len(), 1, "{}", nick.screen());
    let (row, col, color) = corners[0];
    assert_eq!(color, vt100::Color::Idx(1), "red");
    assert_eq!(nick.cell(row + 1, col), ("┃".into(), vt100::Color::Idx(1)));
    assert!(
        nick.cells_of("━")
            .iter()
            .all(|(_, _, c)| *c == vt100::Color::Idx(1))
    );
    nick.keep_screen("NS-46: Remover projeto (vermelho)");
    nick.send("n");
    nick.wait_for_flat("r remover");
    nick.wait_until("the list with the focus again", || {
        nick.cell(0, 0) == ("┏".into(), vt100::Color::Idx(6))
    });
    assert_eq!(world.stored(), std::slice::from_ref(&proj));
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_project_whose_directory_is_gone_is_marked_unavailable() {
    let world = World::new();
    let gone = world.dir("gone", true);
    let noconf = world.dir("noconf", true);
    world.register(&gone);
    world.register(&noconf);
    fs::remove_dir_all(&gone).unwrap();
    fs::remove_file(noconf.join(".nick/nick.conf")).unwrap();
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    // On the tree, the end of the row is cut at 40 columns (NS-34), in `…` when not selected
    // (NS-55); the panel says it whole.
    nick.wait_for("■ gone  [indisponível: pasta nã…");
    nick.wait_for("■ noconf  [indisponível: sem .n…");
    nick.select("gone");
    nick.wait_for("Situação: [indisponível: pasta não encontrada]");
    nick.select("noconf");
    nick.wait_for("Situação: [indisponível: sem .nick/nick.conf]");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- tickets (NS-32) ----

/// Opens the project `name` on the tree (NS-38; before, its Tickets screen), selected.
fn open_tickets(nick: &mut common::Nick, name: &str) {
    nick.open_project(name);
    nick.wait_for_flat("a novo ticket");
}

/// Goes up the tree (`←` on a leaf) until the project is selected (its help: `a novo ticket`).
fn on_project(nick: &mut common::Nick) {
    for _ in 0..3 {
        if nick.flat_screen().contains("a novo ticket") {
            return;
        }
        let (_, row) = nick.selected_row().expect("a selection");
        nick.send(LEFT);
        nick.wait_until("the selection to go up", || {
            nick.selected_row().is_some_and(|(_, now)| now != row)
        });
    }
    nick.wait_for_flat("a novo ticket");
}

/// Creates a ticket through the dialog, on the project of the selection (empty `jira`
/// generates a provisional ID).
fn new_ticket(nick: &mut common::Nick, title: &str, jira: &str) {
    on_project(nick);
    nick.send("a");
    nick.wait_for("ID do Jira (opcional; vazio gera um ID provisório):");
    nick.send(title);
    nick.wait_for(title);
    nick.send(TAB);
    nick.send(jira);
    nick.send(ENTER);
    nick.wait_for("Ticket criado");
}

/// The whole flow through the keys: create with and without an ID, edit the title, hide,
/// show the hidden ones, restore. The project's files are left exactly as they were, and no
/// `.nick/docs/<ID>/` is created (plan D8).
#[test]
fn the_ticket_flow_works_and_touches_no_file_of_the_project() {
    let world = World::new();
    let proj = world.dir("proj", true);
    fs::create_dir_all(proj.join(".nick/docs/NS-0")).unwrap();
    fs::write(proj.join(".nick/docs/NS-0/plan.md"), "# plano\n").unwrap();
    fs::write(proj.join("README.md"), "# proj\n").unwrap();
    world.register(&proj);
    let before = common::snapshot(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.wait_for("Nenhum ticket neste projeto. Pressione a para criar.");

    new_ticket(&mut nick, "Corrigir o login", "NS-7");
    nick.wait_for("Ticket criado: NS-7 — Corrigir o login.");
    nick.wait_for("NS-7  [Aberto]  Corrigir o log");

    new_ticket(&mut nick, "Sem ID ainda", "");
    nick.wait_for("Ticket criado com o ID provisório");
    nick.wait_for("[provisório]");
    let stored = world.tickets(Some(&proj));
    assert_eq!(stored.len(), 2);
    let provisional = stored[1].0.clone();
    assert_eq!(provisional.len(), 8);
    // On the tree the end of the row is cut at 40 columns (NS-34); the panel of the selected
    // ticket has the marks.
    assert!(
        nick.screen()
            .contains(&format!("{provisional}  [Aberto]  Sem ID")),
        "{}",
        nick.screen()
    );
    nick.wait_for(&format!("{provisional}  Sem ID ainda  [provisório]"));

    // A blank title is refused and the dialog keeps what was typed.
    on_project(&mut nick);
    nick.send("a");
    nick.wait_for("Novo ticket");
    nick.send("   ");
    nick.send(TAB);
    nick.send("NS-9");
    nick.send(ENTER);
    nick.wait_for("Informe o título do ticket.");
    assert!(nick.screen().contains("NS-9"));
    nick.send(ESC);
    nick.wait_for_flat("a novo ticket");

    // Edit the title of NS-7 (the first one).
    nick.select("NS-7");
    nick.send("e");
    nick.wait_for("Editar título");
    nick.wait_for("ID: NS-7");
    nick.send("\x7f\x7f\x7f\x7f\x7f");
    nick.send("senha");
    nick.send(ENTER);
    nick.wait_for("Título atualizado: NS-7.");
    // What shows of the title both selected (`...o sen`, the start of its marquee) and not
    // (`...o se…`, NS-55): the end of the row is cut at 40 columns (NS-34).
    nick.wait_for("NS-7  [Aberto]  Corrigir o se");

    // Hide it: `n` cancels, `s` confirms and it leaves the list.
    nick.send("o");
    nick.wait_for("(s/N)");
    nick.send("n");
    nick.wait_for_flat("f mostrar ocultos");
    assert!(nick.screen().contains("NS-7  [Aberto]  Corrigir o se"));
    nick.send("o");
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for("Ticket ocultado: NS-7.");
    assert!(
        !nick.screen().contains("Corrigir o se"),
        "{}",
        nick.screen()
    );

    // The filter shows it as [oculto], and `o` restores it.
    nick.send("f");
    nick.wait_for("(com ocultos)");
    nick.wait_for("NS-7  [Aberto]  Corrigir o se");
    nick.wait_for_flat("f esconder ocultos");
    nick.send("\x1b[A");
    nick.send("o");
    nick.wait_for("Ticket restaurado: NS-7.");
    nick.send("f");
    nick.wait_for_flat("f mostrar ocultos");
    assert!(nick.screen().contains("NS-7  [Aberto]  Corrigir o se"));
    assert!(!nick.screen().contains("[oculto]"));

    // Up to the project, with it still there.
    nick.send(ESC);
    nick.wait_for_flat("a novo ticket");
    assert!(nick.screen().contains("NS-7  [Aberto]  Corrigir o se"));
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));

    assert_eq!(
        world.tickets(Some(&proj)),
        [
            ("NS-7".into(), "Corrigir o senha".into(), false),
            (provisional.clone(), "Sem ID ainda".into(), false),
        ]
    );
    assert_eq!(
        common::snapshot(&proj),
        before,
        "no file of the project touched"
    );
    assert!(!proj.join(".nick/docs/NS-7").exists());
    assert!(!proj.join(".nick/docs").join(&provisional).exists());
}

#[test]
fn an_unavailable_project_does_not_open_its_tickets() {
    let world = World::new();
    let noconf = world.dir("noconf", true);
    world.register(&noconf);
    world.ticket(&noconf, "NS-1", "Escondido atrás da indisponibilidade");
    fs::remove_file(noconf.join(".nick/nick.conf")).unwrap();
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("noconf");
    nick.send(ENTER);
    // The message is longer than the screen: it wraps in the status bar, nothing is cut.
    nick.wait_for("Projeto indisponível: [indisponível: sem .nick/nick.conf].");
    let screen = nick.screen();
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let n = lines
        .iter()
        .position(|line| line.starts_with("Projeto indisponível:"))
        .unwrap();
    assert_eq!(
        format!("{} {}", lines[n], lines[n + 1]),
        "Projeto indisponível: [indisponível: sem .nick/nick.conf]. Os tickets só abrem com a \
         pasta e o .nick/nick.conf no lugar.",
        "{screen}"
    );
    assert!(nick.screen().contains("▸ ■ noconf") || nick.screen().contains("  ■ noconf"));
    assert!(
        !nick.screen().contains("Escondido"),
        "closed: its tickets are not listed"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn the_tickets_of_a_project_do_not_show_in_another() {
    let world = World::new();
    let alfa = world.dir("alfa", true);
    let beta = world.dir("beta", true);
    world.register(&alfa);
    world.register(&beta);
    world.ticket(&alfa, "NS-1", "Só do alfa");
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "alfa");
    nick.wait_for("NS-1  [Aberto]  Só do alfa");
    // alfa closed (←), beta open: its tickets are the only ones on the tree.
    nick.send(LEFT);
    nick.wait_until("alfa closed", || !nick.screen().contains("Só do alfa"));
    open_tickets(&mut nick, "beta");
    nick.wait_for("Nenhum ticket neste projeto.");
    assert!(!nick.screen().contains("Só do alfa"));
    // The same ID in another project is accepted.
    new_ticket(&mut nick, "Só do beta", "NS-1");
    nick.wait_for("Ticket criado: NS-1 — Só do beta.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(
        world.tickets(Some(&alfa)),
        [("NS-1".into(), "Só do alfa".into(), false)]
    );
    assert_eq!(
        world.tickets(Some(&beta)),
        [("NS-1".into(), "Só do beta".into(), false)]
    );
}

#[test]
fn removing_a_project_with_tickets_deletes_them_and_no_other() {
    let world = World::new();
    let alfa = world.dir("alfa", true);
    let beta = world.dir("beta", true);
    world.register(&alfa);
    world.register(&beta);
    world.ticket(&alfa, "A-1", "um");
    world.ticket(&alfa, "A-2", "dois");
    world.ticket(&beta, "B-1", "do beta");
    // A-2 hidden: it goes too.
    world.hide_ticket(&alfa, "A-2");
    let before = common::snapshot(&alfa);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.select("alfa");
    nick.send("r");
    nick.wait_for("(s/N)");
    let flat = nick.flat_screen();
    assert!(
        flat.contains("Os 2 tickets dele (inclusive os ocultos) serão apagados do banco. (s/N)"),
        "{flat}"
    );
    nick.send("s");
    nick.wait_for("Projeto removido do nick: alfa. Nenhum arquivo foi apagado.");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
    assert_eq!(world.stored(), [beta]);
    assert_eq!(
        world.tickets(None),
        [("B-1".into(), "do beta".into(), false)]
    );
    assert_eq!(common::snapshot(&alfa), before);
}

// ---- the stage of the ticket and editing its ID (NS-36) ----

/// The stored stage of the ticket `key` (any project).
fn stage_of(world: &World, key: &str) -> String {
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    db.connection()
        .query_row("SELECT stage FROM tickets WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .unwrap()
}

/// On the node of a ticket: `m`, ↓ from the current stage until `label` (each ↓ waits), Enter,
/// the confirmation and `s`.
fn change_stage(nick: &mut common::Nick, label: &str) {
    nick.send("m");
    nick.wait_for("Para qual etapa?");
    nick.keep_screen("diálogo de mudar etapa");
    nick.choose_in_dialog(DOWN, label);
    nick.send(ENTER);
    nick.wait_for("(s/N)");
    nick.keep_screen("confirmação da mudança de etapa");
    nick.send("s");
    nick.wait_for("Etapa do ticket");
}

#[test]
fn the_operator_changes_the_stage_and_done_stays_on_the_list() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    new_ticket(&mut nick, "Corrigir o login", "NS-7");
    nick.wait_for("NS-7  [Aberto]  Corrigir o");
    // NS-45: a new ticket is born in Aberto, in white.
    assert_eq!(nick.color_at("NS-7  [Aberto]", 6), vt100::Color::Idx(15));
    nick.keep_screen("árvore com a etapa do ticket");
    // The new ticket is selected: its panel on the right (NS-38; before, Enter opened it).
    nick.wait_for_flat("p épico");
    nick.wait_for("Etapa atual: Aberto");
    nick.wait_for("Nenhuma mudança: o ticket começou em Aberto.");
    nick.keep_screen("painel do ticket sem histórico");
    change_stage(&mut nick, "Review");
    nick.wait_for("Etapa do ticket NS-7: Aberto → Review.");
    nick.wait_for("Etapa atual: Review");
    nick.wait_for("UTC  Aberto → Review  (operador)");
    assert_eq!(stage_of(&world, "NS-7"), "review");
    nick.wait_for("NS-7  [Review]  Corrigir o");
    assert_eq!(nick.color_at("NS-7  [Review]", 6), vt100::Color::Idx(208));
    assert_eq!(
        nick.color_at("Etapa atual: Review", 13),
        vt100::Color::Idx(208)
    );
    change_stage(&mut nick, "Concluído");
    nick.wait_for("Etapa do ticket NS-7: Review → Concluído.");
    nick.wait_for("UTC  Review → Concluído");
    nick.keep_screen("painel do ticket com histórico");
    // ← up to the project: the done ticket stays on the tree.
    nick.send(ESC);
    nick.wait_for_flat("a novo ticket");
    nick.wait_for("NS-7  [✓ Concluído]  Corrigir");
    assert_eq!(
        nick.color_at("NS-7  [✓ Concluído]", 6),
        vt100::Color::Idx(2)
    );
    nick.keep_screen("árvore com um ticket concluído");
    assert_eq!(stage_of(&world, "NS-7"), "done");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// NS-61: `m` → Rejeitado, the reason (an empty one refused with the field open), `s`; the gray
/// mark on the tree and on the panel, the reason in the history, the refusal of `g`, the filter
/// `d` taking it and bringing it back, and `m` out of Rejeitado to Dev.
#[test]
fn a_ticket_is_rejected_with_a_reason_and_leaves_rejected_by_m() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    new_ticket(&mut nick, "Corrigir o login", "NS-7");
    nick.wait_for("NS-7  [Aberto]  Corrigir o");
    nick.send("m");
    nick.wait_for("Para qual etapa?");
    nick.choose_in_dialog(DOWN, "Rejeitado");
    nick.keep_screen("diálogo de mudar etapa com Rejeitado");
    nick.send(ENTER);
    nick.wait_for("Motivo da rejeição (até 120 caracteres):");
    // An empty reason: refused, the field stays open.
    nick.send(ENTER);
    nick.wait_for("Informe o motivo da rejeição.");
    assert!(nick.screen().contains("Motivo da rejeição"), "still open");
    nick.keep_screen("motivo vazio recusado");
    nick.send("fora do escopo");
    nick.wait_for("fora do escopo");
    nick.keep_screen("campo do motivo");
    nick.send(ENTER);
    nick.wait_for_flat("Rejeitar o ticket NS-7 (de Aberto)? Motivo: fora do escopo (s/N)");
    nick.wait_for_flat("s rejeitar · qualquer outra tecla cancela");
    nick.keep_screen("confirmação da rejeição");
    nick.send("s");
    nick.wait_for("Etapa do ticket NS-7: Aberto → Rejeitado.");
    assert_eq!(stage_of(&world, "NS-7"), "rejected");
    nick.wait_for("NS-7  [✗ Rejeitado]  Corrig");
    for offset in [0, 6, 22] {
        assert_eq!(
            nick.color_at("NS-7  [✗ Rejeitado]  Corrig", offset),
            vt100::Color::Idx(8),
            "the whole label gray, column {offset}"
        );
    }
    nick.wait_for("Etapa atual: [✗ Rejeitado]");
    assert_eq!(
        nick.color_at("Etapa atual: [✗ Rejeitado]", 13),
        vt100::Color::Idx(8)
    );
    nick.wait_for("UTC  Aberto → Rejeitado  (operador)");
    nick.wait_for("    Motivo: fora do escopo");
    nick.keep_screen("ticket rejeitado: árvore cinza, painel e motivo no histórico");
    // No agent of a rejected ticket.
    nick.send("g");
    nick.wait_for_flat("ticket rejeitado: mude a etapa com m antes de abrir um agente");
    nick.keep_screen("g recusado no ticket rejeitado");
    // The filter d takes it, and brings it back.
    nick.send("d");
    nick.wait_for_flat("d mostrar concluídos");
    nick.wait_until("the rejected ticket to leave the tree", || {
        !nick.tree_rows().iter().any(|row| row.contains("NS-7"))
    });
    nick.keep_screen("d esconde o rejeitado");
    nick.send("d");
    nick.wait_for_flat("d esconder concluídos");
    nick.wait_for("NS-7  [✗ Rejeitado]");
    nick.select("NS-7");
    // Out of Rejeitado by m, to Dev, with no reason (the dialog starts on Rejeitado, the last).
    nick.send("m");
    nick.wait_for("> Rejeitado (atual)");
    nick.choose_in_dialog(UP, "Dev");
    nick.send(ENTER);
    nick.wait_for_flat("Mudar a etapa do ticket NS-7 de Rejeitado para Dev? (s/N)");
    nick.send("s");
    nick.wait_for("Etapa do ticket NS-7: Rejeitado → Dev.");
    nick.wait_for("NS-7  [Dev]  Corrigir o");
    assert_eq!(nick.color_at("NS-7  [Dev]", 6), vt100::Color::Idx(208));
    assert_eq!(
        nick.color_at("NS-7  [Dev]", 0),
        vt100::Color::Default,
        "the ID"
    );
    nick.wait_for("UTC  Aberto → Rejeitado  (operador)");
    nick.wait_for("UTC  Rejeitado → Dev  (operador)");
    nick.keep_screen("saiu do Rejeitado pelo m");
    assert_eq!(stage_of(&world, "NS-7"), "development");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn the_ticket_screen_reads_the_plan_from_the_disk() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    world.ticket(&proj, "NS-7", "Com plano");
    let docs = proj.join(".nick/docs/NS-7");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("plan.md"), "# plano\n").unwrap();
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.select("NS-7");
    nick.wait_for("Plano (existe):  .nick/docs/NS-7/plan.md");
    nick.wait_for("Review (não existe):  .nick/docs/NS-7/review.md");
    nick.keep_screen("painel do ticket com o plano");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// `snapshot` with `.nick/docs/<old>` moved to `.nick/docs/<new>`, without the mtime of
/// `.nick/docs` (renaming an entry changes its parent's mtime, nothing else).
fn renamed(
    snap: std::collections::BTreeMap<std::path::PathBuf, common::snapshot::Entry>,
    old: &str,
    new: &str,
) -> std::collections::BTreeMap<std::path::PathBuf, common::snapshot::Entry> {
    let from = Path::new(".nick/docs").join(old);
    let to = Path::new(".nick/docs").join(new);
    snap.into_iter()
        .map(|(k, mut v)| {
            if k == Path::new(".nick/docs") {
                v.modified = std::time::UNIX_EPOCH;
            }
            match k.strip_prefix(&from) {
                Ok(rest) => (to.join(rest), v),
                Err(_) => (k, v),
            }
        })
        .collect()
}

/// On the node of a ticket: `i`, the current ID erased, `new` typed, Enter.
fn type_new_id(nick: &mut common::Nick, current: &str, new: &str) {
    nick.send("i");
    nick.wait_for("Novo ID do ticket (ex: SC-123):");
    nick.send(&"\x7f".repeat(current.chars().count()));
    nick.send(new);
    nick.send(ENTER);
    nick.wait_for("Trocar o ID");
}

#[test]
fn editing_the_id_renames_only_the_docs_folder() {
    let world = World::new();
    let proj = world.dir("proj", true);
    fs::write(proj.join("README.md"), "# proj\n").unwrap();
    world.register(&proj);
    world.ticket(&proj, "", "Sem ID");
    let uuid = world.tickets(Some(&proj))[0].0.clone();
    let docs = proj.join(".nick/docs").join(&uuid);
    fs::create_dir_all(docs.join("prints")).unwrap();
    fs::write(docs.join("plan.md"), "# plano\n").unwrap();
    fs::write(docs.join("prints/tela.txt"), "tela\n").unwrap();
    let before = common::snapshot(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.select(&uuid);
    nick.wait_for_flat("p épico");
    nick.send("i");
    nick.wait_for("Novo ID do ticket (ex: SC-123):");
    nick.keep_screen("diálogo de editar ID");
    nick.send(ESC);
    nick.wait_for_flat("p épico");
    type_new_id(&mut nick, &uuid, "NS-99");
    let flat = nick.flat_screen();
    assert!(
        flat.contains(&format!(
            "Trocar o ID {uuid} por NS-99? A pasta .nick/docs/{uuid}/ será renomeada para \
             .nick/docs/NS-99/. A branch do git, o ticket no Jira e os agentes já registrados \
             não mudam. (s/N)"
        )),
        "{flat}"
    );
    nick.keep_screen("confirmação de editar ID com a pasta");
    nick.send("s");
    nick.wait_for(&format!("ID atualizado: {uuid} → NS-99."));
    nick.wait_for(" Ticket NS-99 ");
    nick.keep_screen("painel do ticket depois de editar o ID");
    assert_eq!(
        renamed(common::snapshot(&proj), "", ""),
        renamed(before, &uuid, "NS-99"),
        "only the name of the folder changed"
    );
    assert_eq!(
        world.tickets(Some(&proj)),
        [("NS-99".into(), "Sem ID".into(), false)]
    );
    nick.send(ESC);
    nick.wait_for_flat("a novo ticket");
    assert!(!nick.screen().contains("[provisório]"));
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn editing_the_id_onto_an_existing_folder_is_refused_and_changes_nothing() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    world.ticket(&proj, "NS-1", "Um");
    fs::create_dir_all(proj.join(".nick/docs/NS-1")).unwrap();
    fs::write(proj.join(".nick/docs/NS-1/plan.md"), "# plano\n").unwrap();
    fs::create_dir_all(proj.join(".nick/docs/NS-99")).unwrap();
    let before = common::snapshot(&proj);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.select("NS-1");
    nick.wait_for_flat("p épico");
    type_new_id(&mut nick, "NS-1", "NS-99");
    nick.send("s");
    nick.wait_for("Já existe a pasta .nick/docs/NS-99/ no projeto. Nada foi mudado.");
    nick.keep_screen("recusa de editar ID com o destino existente");
    assert_eq!(common::snapshot(&proj), before);
    assert_eq!(
        world.tickets(Some(&proj)),
        [("NS-1".into(), "Um".into(), false)]
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the capital letters on the shortcuts (NS-43) ----

/// With Caps Lock on the terminal sends the capital letter: `A` adds the project and creates the
/// ticket, the path and the title keep their capitals, and `Q` quits.
#[test]
fn capital_letters_work_as_shortcuts_and_are_typed_as_they_are() {
    let world = World::new();
    let proj = world.dir("Meu", true);
    let mut nick = world.spawn(&world.root, &[]);
    open_projects(&mut nick);
    nick.send("A");
    nick.wait_for("Caminho da pasta do projeto:");
    nick.send(proj.to_str().unwrap());
    nick.wait_for("Meu");
    nick.keep_screen("NS-43: caminho com maiúscula, aberto pelo A");
    nick.send(ENTER);
    nick.wait_for(&format!("Projeto cadastrado: Meu ({}).", proj.display()));
    assert_eq!(world.stored(), std::slice::from_ref(&proj));

    open_tickets(&mut nick, "Meu");
    nick.send("A");
    nick.wait_for("ID do Jira (opcional; vazio gera um ID provisório):");
    nick.send("TICKET MAIÚSCULO");
    nick.wait_for("TICKET MAIÚSCULO");
    nick.keep_screen("NS-43: título em maiúsculas, aberto pelo A");
    nick.send(ENTER);
    nick.wait_for("Ticket criado com o ID provisório");
    nick.keep_screen("NS-43: ticket criado com o título em maiúsculas");
    let stored = world.tickets(Some(&proj));
    assert_eq!(stored.len(), 1);
    assert_eq!(
        (stored[0].1.as_str(), stored[0].2),
        ("TICKET MAIÚSCULO", false)
    );

    nick.send("Q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the cat Nick at the bottom of the column on the left (NS-51) ----

/// The row of the bottom border of the column on the left (None while it is not drawn).
fn column_bottom(nick: &common::Nick) -> Option<u16> {
    (0..nick.size().rows)
        .rev()
        .find(|row| ["┗", "└"].contains(&nick.cell(*row, 0).0.as_str()))
}

/// Waits for the cat on the last `MASCOT_ROWS` rows inside the column, against its left border,
/// and returns the row of her top.
fn wait_for_cat(nick: &common::Nick) -> u16 {
    nick.wait_until("the cat at the bottom of the column", || {
        column_bottom(nick).is_some_and(|bottom| {
            nick.cat_rows() == (bottom - MASCOT_ROWS..bottom).collect::<Vec<_>>()
        })
    });
    let top = column_bottom(nick).unwrap() - MASCOT_ROWS;
    for row in top..top + MASCOT_ROWS {
        assert!(
            ["┃", "│"].contains(&nick.cell(row, 0).0.as_str()),
            "the border at the row {row}"
        );
    }
    top
}

/// The cell of the eye on the left: `▀` with the blue of the eyes (`E`) on top (her cell row 4,
/// column 2), or the pupil (`K`) blinking.
fn eye(nick: &common::Nick, top: u16) -> (String, vt100::Color) {
    nick.cell(top + 4, 1 + 2)
}

/// Criterion 2: the cat at the bottom of the column, inside the border, on the tree and on the
/// settings; without COLORTERM (the env of the PTY is clean), in the 256 palette.
#[test]
fn the_cat_is_at_the_bottom_of_the_column_on_the_tree_and_on_the_settings() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    let top = wait_for_cat(&nick);
    assert_eq!(eye(&nick, top), ("▀".into(), vt100::Color::Idx(74)));
    assert_eq!(nick.cell(top, 2).0, "▀", "the tip of the ear");
    assert!(!nick.screen().contains("Miau!"), "still: no bubble");
    nick.keep_screen("NS-51 parada (árvore, paleta de 256)");
    nick.send("c");
    nick.wait_for(" Configurações ");
    let top = wait_for_cat(&nick);
    assert_eq!(eye(&nick, top), ("▀".into(), vt100::Color::Idx(74)));
    nick.keep_when("NS-51 parada (Configurações)", "the settings", |screen| {
        screen.contents().contains(" Configurações ")
    });
    nick.send(ESC);
    nick.wait_for(" Navegação ");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Criterion 6: with COLORTERM=truecolor (or 24bit), the exact RGB of the approved art.
#[test]
fn with_truecolor_the_cat_has_the_exact_colors() {
    let world = World::new();
    for colorterm in ["truecolor", "24bit"] {
        let mut nick = world.spawn(&world.root, &[("COLORTERM", colorterm)]);
        nick.wait_for(" Navegação ");
        let top = wait_for_cat(&nick);
        assert_eq!(
            eye(&nick, top),
            ("▀".into(), vt100::Color::Rgb(110, 170, 225)),
            "{colorterm}"
        );
        nick.keep_when(
            &format!("NS-51 parada (truecolor, COLORTERM={colorterm})"),
            "the cat",
            |screen| !common::cat_rows(screen).is_empty(),
        );
        nick.send("q");
        assert_eq!(nick.wait_exit(), Some(0));
    }
}

/// Criterion 3: a window too short hides the cat, and a tall one brings her back.
#[test]
fn a_short_window_hides_the_cat_and_a_tall_one_brings_her_back() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    wait_for_cat(&nick);
    // 19 rows: 1 of the status, 2 of the help and 2 of the border leave 14 inside.
    nick.resize(19, common::COLS);
    nick.wait_until("the column of 19 rows", || column_bottom(&nick) == Some(15));
    nick.wait_until("the cat gone", || nick.cat_rows().is_empty());
    nick.keep_when("NS-51 sumida (janela de 19 linhas)", "no cat", |screen| {
        common::cat_rows(screen).is_empty()
    });
    // 20 rows: 15 inside, the least she needs.
    nick.resize(20, common::COLS);
    nick.wait_until("the column of 20 rows", || column_bottom(&nick) == Some(16));
    wait_for_cat(&nick);
    nick.resize(common::ROWS, common::COLS);
    wait_for_cat(&nick);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Criterion 4, in the real binary: with NICK_TEST_MASCOT=fast she blinks and the "Miau!" shows
/// up on her right and goes away.
#[test]
fn the_fast_cat_blinks_and_meows_and_the_bubble_goes_away() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[("NICK_TEST_MASCOT", "fast")]);
    nick.wait_for(" Navegação ");
    let top = wait_for_cat(&nick);
    let eye_color = |screen: &vt100::Screen| screen.cell(top + 4, 3).map(|cell| cell.fgcolor());
    nick.keep_when("NS-51 piscando", "a blink", |screen| {
        eye_color(screen) == Some(vt100::Color::Idx(233))
    });
    nick.keep_when("NS-51 de olhos abertos", "the eyes open again", |screen| {
        eye_color(screen) == Some(vt100::Color::Idx(74))
    });
    nick.keep_when("NS-51 miando", "the bubble", |screen| {
        screen.contents().contains("│Miau!          │")
    });
    let row = nick
        .screen()
        .lines()
        .nth(usize::from(top + 5))
        .unwrap()
        .to_string();
    assert!(
        row.contains("│Miau!          │"),
        "on the row of the cat: {row:?}"
    );
    nick.wait_until("the bubble gone", || !nick.screen().contains("Miau!"));
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Criterion 5: the fast cat does not break the typing in a text field.
#[test]
fn the_fast_cat_does_not_break_the_typing_in_a_text_field() {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    world.ticket(&proj, "NS-7", "Título");
    let mut nick = world.spawn(&world.root, &[("NICK_TEST_MASCOT", "fast")]);
    nick.open_project("proj");
    nick.select("NS-7");
    nick.send("e");
    nick.wait_for("Editar título");
    let typed = " com a gata piscando e miando sem parar";
    for chunk in typed.as_bytes().chunks(3) {
        nick.send(std::str::from_utf8(chunk).unwrap());
        std::thread::sleep(Duration::from_millis(25));
    }
    nick.wait_for_flat(&format!("Título{typed}"));
    nick.send(ENTER);
    nick.wait_for("Título atualizado: NS-7.");
    assert_eq!(
        world.tickets(Some(&proj))[0].1,
        format!("Título{typed}"),
        "the whole text reached the database"
    );
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- completing an epic and the filter of the done ones, remembered (NS-54) ----

/// `proj` with the ticket NS-1, done, in the epic EPIC-1 (title `P`), and NS-2 out of any epic; the
/// epic done too when `complete`.
fn with_a_done_ticket_in_an_epic(complete: bool) -> (World, std::path::PathBuf) {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    world.ticket(&proj, "NS-1", "Pronto");
    world.ticket(&proj, "NS-2", "Fora");
    world.epic(&proj, "EPIC-1", "P", &["NS-1"]);
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    let ticket = db
        .connection()
        .query_row("SELECT id FROM tickets WHERE key = 'NS-1'", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    let ticket = db.get_ticket(ticket).unwrap().unwrap();
    nick::tickets::change_stage(&db, &ticket, nick::tickets::TicketStage::Done, None).unwrap();
    if complete {
        let epic = db.list_epics(ticket.project_id, true).unwrap().remove(0);
        nick::epics::complete(&db, &epic, false).unwrap();
    }
    (world, proj)
}

fn epic_done_at(world: &World) -> Option<String> {
    let db = nick::db::Db::open(&world.db_path()).unwrap();
    db.connection()
        .query_row(
            "SELECT done_at FROM epics WHERE key = 'EPIC-1'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_done_epic_and_the_filter_d_are_remembered_when_the_nick_opens_again() {
    let (world, _) = with_a_done_ticket_in_an_epic(false);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.select("EPIC-1  [épico]");
    nick.wait_for_flat("c concluir/reabrir");
    nick.wait_for("Estado: aberto");
    nick.send("c");
    nick.wait_for("Épico concluído: EPIC-1.");
    nick.wait_for_tree("EPIC-1  [épico]  [concluído]");
    nick.wait_for("Estado: concluído em ");
    assert!(epic_done_at(&world).is_some());
    nick.keep_screen("épico concluído na árvore e no painel");
    // d: the done epic leaves the tree with its branch; NS-2 (open) stays.
    nick.send("d");
    nick.wait_for_flat("d mostrar concluídos");
    nick.wait_until("the done epic to leave the tree", || {
        !nick
            .tree_rows()
            .iter()
            .any(|row| row.contains("EPIC-1  [épico]"))
    });
    assert!(nick.tree_rows().iter().any(|row| row.contains("NS-2")));
    nick.keep_screen("filtro d ligado: o épico concluído sai da árvore");
    assert_eq!(world.setting("tree_hide_done").as_deref(), Some("1"));
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));

    // The nick again: the filter is still on, and the epic still out.
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.wait_for_flat("d mostrar concluídos");
    nick.wait_for_tree("NS-2");
    assert!(
        !nick
            .tree_rows()
            .iter()
            .any(|row| row.contains("EPIC-1  [épico]")),
        "{:?}",
        nick.tree_rows()
    );
    nick.keep_screen("nick aberto de novo com o filtro d lembrado");
    // d again: everything shows, and the row goes (the default).
    nick.send("d");
    nick.wait_for_flat("d esconder concluídos");
    nick.wait_for_tree("EPIC-1  [épico]  [concluído]");
    assert_eq!(world.setting("tree_hide_done"), None);
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn a_ticket_leaving_done_in_a_done_epic_reopens_it_with_the_notice_on_the_bar() {
    let (world, _) = with_a_done_ticket_in_an_epic(true);
    let mut nick = world.spawn(&world.root, &[]);
    open_tickets(&mut nick, "proj");
    nick.open_node("EPIC-1  [épico]");
    nick.wait_for_tree("EPIC-1  [épico]  [concluído]");
    nick.select("NS-1  [✓ Concluído]");
    nick.wait_for_flat("p épico");
    // `m`, ↑ from Concluído (the last stage) to Review, Enter and `s`.
    nick.send("m");
    nick.wait_for("Para qual etapa?");
    nick.choose_in_dialog(common::UP, "Review");
    nick.send(ENTER);
    nick.wait_for("(s/N)");
    nick.send("s");
    nick.wait_for_flat(
        "Etapa do ticket NS-1: Concluído → Review. O épico EPIC-1 foi reaberto: o ticket NS-1 \
         não está concluído.",
    );
    nick.keep_screen("aviso de reabertura do épico na barra de status");
    assert_eq!(stage_of(&world, "NS-1"), "review");
    assert_eq!(epic_done_at(&world), None);
    // Open again: `[aberto]` in the place of `[concluído]`.
    nick.wait_for_tree("EPIC-1  [épico]  [aberto]");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

// ---- the marquee of the selected node (NS-55) ----

/// The long titles of the marquee: accents (precomposed and combining), a cat and wide
/// characters in NS-1, plain text in NS-2.
const LONG_1: &str = "Título com ação, a\u{0303}, 🐈 e 漢字 que não cabe na coluna";
const LONG_2: &str = "Outro título comprido para ver as reticências no fim";

/// `proj` with the tickets NS-1 and NS-2 of long titles.
fn with_long_titles() -> World {
    let world = World::new();
    let proj = world.dir("proj", true);
    world.register(&proj);
    world.ticket(&proj, "NS-1", LONG_1);
    world.ticket(&proj, "NS-2", LONG_2);
    world
}

/// The tree: the module (0), proj (1), NS-2 (2) and NS-1 (3) (by key, decreasing: NS-64), as
/// `common::tree_rows_of` reads it. The text of a ticket row comes after the highlight symbol (or
/// its blanks) and the 6 columns of its prefix.
const NS1: usize = 3;
const NS2: usize = 2;
fn ticket_text(screen: &vt100::Screen, index: usize) -> String {
    common::tree_rows_of(screen)
        .get(index)
        .map(|row| row.chars().skip(8).collect())
        .unwrap_or_default()
}

/// Whether the row `index` is the selected one on `screen`.
fn on(screen: &vt100::Screen, index: usize) -> bool {
    common::selected_row_of(screen).is_some_and(|(at, _)| at == index)
}

/// The column of the text of NS-2 (plain text: one column a `char`) where the window shown on
/// `screen` starts.
fn ns2_offset(screen: &vt100::Screen) -> Option<usize> {
    let full: Vec<char> = format!("NS-2  [Aberto]  {LONG_2}").chars().collect();
    let shown: Vec<char> = ticket_text(screen, NS2).chars().collect();
    (0..full.len()).find(|&i| full[i..].starts_with(&shown))
}

/// Criteria 1, 2 and 5, in the real binary with NICK_TEST_MARQUEE=fast: the selected row shows
/// the start, then the text moved, then its end; the row not selected ends in `…`; going to
/// another node and back starts the marquee again.
#[test]
fn the_selected_long_row_scrolls_and_the_others_end_in_an_ellipsis() {
    let world = with_long_titles();
    let mut nick = world.spawn(&world.root, &[("NICK_TEST_MARQUEE", "fast")]);
    nick.open_project("proj");
    nick.select("NS-1");
    let start = "NS-1  [Aberto]  Título com aç";
    let text = |screen: &vt100::Screen| ticket_text(screen, NS1);
    nick.keep_when("NS-55 letreiro no começo", "the start of NS-1", |screen| {
        on(screen, NS1) && text(screen).starts_with(start)
    });
    nick.keep_when("NS-55 letreiro no meio", "NS-1 moved", |screen| {
        on(screen, NS1) && !text(screen).starts_with("NS-1") && !text(screen).ends_with("coluna")
    });
    let screen = nick.keep_when("NS-55 letreiro no fim", "the end of NS-1", |screen| {
        on(screen, NS1) && text(screen).ends_with("não cabe na coluna")
    });
    // Never a `…` on the selected row; the one not selected ends in it, at the border.
    assert!(!text(&screen).contains('…'), "{}", screen.contents());
    let other = ticket_text(&screen, NS2);
    assert!(other.starts_with("NS-2  [Aberto]  Outro"), "{other:?}");
    assert!(other.ends_with('…'), "{other:?}");
    assert_eq!(
        other.chars().count(),
        30,
        "the 30 columns of the room: {other:?}"
    );
    nick.keep_screen("NS-55 nó não selecionado com reticências");
    // The start again after leaving a node and coming back. NS-2 (38 columns too wide: 60 ms
    // still, then 20 ms a column) is left once it has moved at least 10 columns, and back on it
    // its first screen must start before where it was. Without the start again, it would go on
    // from there (or later); with it, it would take 260 ms of delay to reach the 10 columns, so
    // a slow test thread does not fail it (review NS-55, P2). NS-2 is above NS-1 (NS-64).
    nick.send(UP);
    let moved = nick.wait_screen("NS-2 moved 10 columns", |screen| {
        on(screen, NS2) && ns2_offset(screen).is_some_and(|at| (10..30).contains(&at))
    });
    let before = ns2_offset(&moved).unwrap();
    nick.send(DOWN);
    nick.wait_screen("NS-1 selected", |screen| on(screen, NS1));
    nick.send(UP);
    let back = nick.wait_screen("NS-2 selected again", |screen| on(screen, NS2));
    let after = ns2_offset(&back).expect("a window of NS-2");
    assert!(
        after < before,
        "back on NS-2 it starts again: at {after}, left at {before}\n{}",
        back.contents()
    );
    assert!(text(&back).ends_with('…'), "NS-1 not selected");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

/// Criterion 9: by default (`Nick::spawn`, NICK_TEST_MARQUEE=still) the selected row does not
/// move between two readings, and still shows its start; the `…` of the others does not depend
/// on the clock.
#[test]
fn with_the_still_marquee_the_selected_row_does_not_move() {
    let world = with_long_titles();
    let mut nick = world.spawn(&world.root, &[]);
    nick.open_project("proj");
    nick.select("NS-1");
    let first = nick.tree_rows();
    std::thread::sleep(Duration::from_millis(2500));
    let second = nick.tree_rows();
    assert_eq!(first[NS1], second[NS1]);
    assert!(
        second[NS1].starts_with(">       NS-1  [Aberto]  Título com aç"),
        "{second:?}"
    );
    assert!(second[NS2].ends_with('…'), "{second:?}");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}

#[test]
fn only_whole_frames_at_every_byte() {
    use common::frames::complete_len;
    let mut output = Vec::new();
    for part in [
        "shell",
        ALT_ON,
        "ação\x1b[?25l",
        "\rnovo\x1b[?25h\x1b[2;12H",
        ALT_OFF,
        "editor",
        ALT_ON,
        "fim\x1b[?25l",
    ] {
        let start = output.len();
        for byte in part.bytes() {
            output.push(byte);
            let expected = if part == ALT_ON
                || part == "shell"
                || part == "editor"
                || output.len() == start + part.len()
            {
                output.len()
            } else {
                start
            };
            assert_eq!(
                complete_len(&output),
                expected,
                "{part:?} at {}",
                output.len() - start
            );
        }
    }
}

#[test]
fn real_navigation_ends_at_a_frame_boundary() {
    let world = World::new();
    let mut nick = world.spawn(&world.root, &[]);
    nick.wait_for(" Navegação ");
    let wait_for_boundary = |nick: &common::Nick, cursor: &str| {
        nick.wait_until("a complete frame with the expected cursor", || {
            let raw = nick.raw();
            let Some((_, tail)) = raw.rsplit_once(cursor) else {
                return false;
            };
            let expected = if cursor == CURSOR_ON {
                tail.starts_with("\x1b[") && tail.ends_with('H') && !tail[2..].contains('\x1b')
            } else {
                tail.is_empty()
            };
            expected && common::frames::complete_len(raw.as_bytes()) == raw.len()
        });
    };
    wait_for_boundary(&nick, "\x1b[?25l");
    nick.keep_screen("NS-113 navegação");
    open_projects(&mut nick);
    nick.send("a");
    nick.wait_for("Caminho da pasta do projeto:");
    wait_for_boundary(&nick, CURSOR_ON);
    nick.keep_screen("NS-113 formulário");
    nick.send(ESC);
    nick.wait_for_flat("a adicionar projeto");
    nick.send("q");
    assert_eq!(nick.wait_exit(), Some(0));
}
