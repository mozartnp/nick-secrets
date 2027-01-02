//! Entry point of `nick`: the command line, the state directory and the database (before the
//! TUI: an error there is printed on the normal terminal), the cleanup of the agents left by a
//! dead nick, the panic hook, and the loop of the TUI. Only this file reads the environment
//! (HOME, XDG_STATE_HOME, EDITOR, COLORTERM, PATH and the test hooks NICK_TEST_PANIC,
//! NICK_TEST_MASCOT and NICK_TEST_MARQUEE), but the launcher (NS-81), whose `launcher::Host` takes,
//! once, here, what the old bin/nick-agent inherited: HOME, CLAUDE_CONFIG_DIR,
//! PLAYWRIGHT_BROWSERS_PATH, TMPDIR and PATH (`jail::Env`, `jail::Probe`); and the collation of the
//! warnings of an old plan, read from LC_ALL, LC_COLLATE or LANG by `newlocale` (prompt.rs).
//!
//! The loop is driven by a channel (finding of NS-29): an input thread reads the terminal
//! (paused by its gate while the editor of a prompt runs), a signal thread turns SIGTERM and SIGHUP
//! into events, and the threads of each agent send its output, its copies (OSC 52) and its end,
//! with the id of the agent (NS-34: several run at once). The main thread blocks on the channel
//! and redraws only after something changed, at most once a frame; with nothing to draw it
//! waits on the channel only until the next change of the cat Nick (NS-51: a blink, the
//! bubble), and then redraws too.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event};
use nick::agent_session::{self, AgentEvent, AgentSession, SessionEvent};
use nick::agents;
use nick::app::{Action, AgentTerm, App, Focus, Opening};
use nick::db::Db;
use nick::deps::{Deps, JailState};
use nick::editor::TerminalEditorRunner;
use nick::keys::TermModes;
use nick::launch::TerminalAgentLauncher;
use nick::launcher::{self, Host};
use nick::marquee::Marquee;
use nick::mascot::Mascot;
use nick::paths::{self, DB_FILE_NAME};
use nick::snapshot::Git;
use nick::terminal::{self, InputGate, TerminalGuard};
use nick::ui;
use ratatui::layout::Rect;
use signal_hook::consts::{SIGHUP, SIGTERM};
use signal_hook::iterator::Signals;

/// The shortest time between two redraws.
const FRAME: Duration = Duration::from_millis(16);
/// How long the input thread waits for an event before looking at its gate again.
const INPUT_POLL: Duration = Duration::from_millis(100);
/// How long the way out waits for the suites it cancelled (NS-96).
const CHECKS_GRACE: Duration = Duration::from_secs(2);

/// What reaches the main loop.
enum LoopEvent {
    Review(nick::usage::ReviewImport),
    /// NS-104: the code of a rejected round saved (or not) by the collection.
    Snapshot(nick::usage::SnapshotReport),
    Usage(Box<nick::usage::Import>),
    UsageDone(bool),
    Input(Event),
    Agent(AgentEvent),
    /// NS-96: the suite before a Review.
    Checks(nick::checks::Event),
    /// SIGTERM or SIGHUP (closing the window).
    Signal(i32),
}

impl From<AgentEvent> for LoopEvent {
    fn from(event: AgentEvent) -> LoopEvent {
        LoopEvent::Agent(event)
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = handle_args(&args) {
        return code;
    }

    let home = std::env::var_os("HOME");
    let state_dir = match paths::state_dir(
        std::env::var_os("XDG_STATE_HOME").as_deref(),
        home.as_deref(),
    ) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(err) = paths::create_state_dir(&state_dir) {
        eprintln!(
            "Erro: não consegui criar a pasta do banco do nick {}: {err}.",
            state_dir.display()
        );
        return ExitCode::FAILURE;
    }
    let db = match Db::open(&state_dir.join(DB_FILE_NAME)) {
        Ok(db) => db,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    // The agents whose nick died (even by kill -9) are ended before the TUI; one whose lock
    // another live nick holds stays active (agents.rs). An error here goes to the status bar.
    let agents_dir = agents::agents_dir(&state_dir);
    // The programs of the PATH (NS-52), checked once: a missing one never stops the nick. The
    // jail is also judged by its requirements (NS-75; NS-81: `launcher::jail_requirements`, once,
    // with a time limit): the status bar then says what to install or update, and how.
    let deps = Deps::check(std::env::var_os("PATH").as_deref());
    let jail = JailState::from_requirements(launcher::jail_requirements());
    let cleanup = agents::cleanup(&db, &agents_dir);
    // What the launcher reads from the environment (NS-81: the jail, the claude folder), taken
    // once here.
    let host = Host::from_process();
    let mut app = App::new(
        db,
        home.filter(|home| !home.is_empty()).map(PathBuf::from),
        std::env::current_dir().ok(),
    )
    .with_agents(agents_dir)
    // The config of each project (NS-53: the JIRA_URL; NS-82: the missing keys and the values of
    // the config form), by the launcher (`launcher::project_config`): the TUI never reads the
    // config itself.
    .with_config_reader(Box::new(launcher::project_config))
    .with_prompt_logs(state_dir.clone())
    // NS-96: the suite of a project, by the launcher too (the config and the jail).
    .with_suite_reader({
        let host = host.clone();
        Box::new(move |project| launcher::review_suite(project, &host))
    })
    .with_suite_path(host.probe.path.clone())
    .with_deps(deps);
    // The reserved shortcut of the database (NS-34): an invalid one, or an error, falls back
    // to the default with a message. The status has a single line: every message is joined
    // (the cleanup, the shortcut, the filters of the tree remembered (NS-54) and the programs
    // missing from the PATH, NS-52).
    let shortcut = app.load_shortcut();
    let filters = app.load_filters();
    let messages: Vec<String> = cleanup
        .err()
        .into_iter()
        .chain(shortcut)
        .chain(filters)
        .chain(app.load_engines())
        .chain(deps.warning(&jail, &app.engines))
        .collect();
    if !messages.is_empty() {
        app.set_status(messages.join(" "));
    }
    // The cat Nick (NS-51): in truecolor by COLORTERM, else in the 256 palette.
    app.set_truecolor(terminal::is_truecolor(
        std::env::var_os("COLORTERM").as_deref(),
    ));
    mascot_hook(&mut app);
    marquee_hook(&mut app);

    // The editor of the long texts of the stage forms (NS-35): ${EDITOR:-nano}.
    let editor = std::env::var_os("EDITOR");
    terminal::install_panic_hook();
    match run(app, editor, host) {
        Ok(None) => ExitCode::SUCCESS,
        // Ended by a signal: 128 + the signal, like a shell reports it (143, 129).
        Ok(Some(signal)) => ExitCode::from(u8::try_from(128 + signal).unwrap_or(1)),
        Err(err) => {
            eprintln!("nick: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `--version` alone prints the version and the commit (NS-52); any other argument is refused with
/// the usage, in the pattern of the old bin/nick-init (NS-81: the hidden `__bridge` of the old
/// bin/nick-agent is gone with it; NS-82: the bin/nick-init too, with no command line in its
/// place). Returns the exit code when the program must end here.
fn handle_args(args: &[OsString]) -> Option<ExitCode> {
    match args {
        [] => None,
        [only] if only == "--version" => {
            println!("nick {}", nick::version::long());
            Some(ExitCode::SUCCESS)
        }
        [first, rest @ ..] if first == "repeticao" => Some(repetition(rest)),
        [first, rest @ ..] if first == "instructions" => Some(instructions_command(rest)),
        _ => {
            let unknown = args
                .iter()
                .find(|arg| *arg != "--version")
                .unwrap_or_else(|| &args[1]);
            eprintln!(
                "Erro: argumento desconhecido: '{}'",
                unknown.to_string_lossy()
            );
            print_usage(&[]);
            Some(ExitCode::FAILURE)
        }
    }
}

/// The usage on stderr: `Uso: nick`, the usage of the `repeticao` and the `extra` lines (review
/// of the NS-94, 6: the same lines for every error of usage).
fn print_usage(extra: &[&str]) {
    eprintln!("Uso: nick");
    eprintln!("{}", nick::repetition::round::USAGE);
    for line in extra {
        eprintln!("{line}");
    }
}

/// The exit code of an error of usage of `nick instructions` (NS-94, D1): 1 is "failed".
const USAGE_ERROR: u8 = 2;

/// `nick instructions validate [<projeto>]` (NS-94, D1, the second exception to the "no command
/// line", docs/regras/rust.md): the check of the instructions of the project (the cwd without
/// one), with no database, no state dir and no write; the text of `validation_text` on stdout
/// and its code, or the error of usage on stderr with `USAGE_ERROR`.
fn instructions_command(args: &[OsString]) -> ExitCode {
    use nick::instructions;
    let usage = |error: String| {
        eprintln!("{error}");
        print_usage(&[instructions::USAGE]);
        ExitCode::from(USAGE_ERROR)
    };
    let (action, rest) = match args {
        [] => return usage("Erro: falta a ação do comando instructions (validate).".into()),
        [action, rest @ ..] => (action, rest),
    };
    let unknown = |arg: &OsString| {
        usage(format!(
            "Erro: argumento desconhecido: '{}'",
            arg.to_string_lossy()
        ))
    };
    if action != "validate" {
        return unknown(action);
    }
    let project = match rest {
        [] => match std::env::current_dir() {
            Ok(cwd) => cwd,
            Err(err) => return usage(format!("Erro: não consegui ler a pasta atual: {err}.")),
        },
        [project] => PathBuf::from(project),
        [_, extra, ..] => return unknown(extra),
    };
    match std::fs::metadata(&project) {
        Err(_) => usage(format!("Erro: o projeto {} não existe.", project.display())),
        Ok(meta) if !meta.is_dir() => usage(format!(
            "Erro: o projeto {} não é uma pasta.",
            project.display()
        )),
        Ok(_) => {
            let (text, code) = instructions::validation_text(&instructions::inspect(&project));
            print!("{text}");
            ExitCode::from(code)
        }
    }
}

/// `nick repeticao <projeto> [<caso> [avaliar|resultado]]`
/// (NS-105, the exception to the "no command line" of the
/// NS-82, docs/regras/rust.md): only the dispatch here, with the database of the state dir and the `Host`
/// of the TUI; the list and the round are in nick::repetition::round.
fn repetition(args: &[OsString]) -> ExitCode {
    use nick::repetition::{self, round};
    use std::io::IsTerminal;
    let usage = || {
        eprintln!("Uso: nick");
        eprintln!("{}", round::USAGE);
        ExitCode::FAILURE
    };
    let (project, case) = match args {
        [] => {
            eprintln!("Erro: falta o <projeto> da repetição.");
            return usage();
        }
        [project] => (project, None),
        [project, case] => (project, Some(case)),
        [project, case, action] if action == "avaliar" || action == "resultado" => {
            (project, Some(case))
        }
        [_, _, extra, ..] => {
            eprintln!(
                "Erro: argumento desconhecido: '{}'",
                extra.to_string_lossy()
            );
            return usage();
        }
    };
    let home = std::env::var_os("HOME");
    let state_dir = match paths::state_dir(
        std::env::var_os("XDG_STATE_HOME").as_deref(),
        home.as_deref(),
    ) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(err) = paths::create_state_dir(&state_dir) {
        eprintln!(
            "Erro: não consegui criar a pasta do banco do nick {}: {err}.",
            state_dir.display()
        );
        return ExitCode::FAILURE;
    }
    let db = match Db::open(&state_dir.join(DB_FILE_NAME)) {
        Ok(db) => db,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let host = Host::from_process();
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut terminal = round::StdTerminal {
        cancel: cancel.clone(),
    };
    let project = std::path::Path::new(project);
    let code = match case {
        None => round::list(&db, project, &mut terminal, &round::SystemClock),
        Some(case) => {
            let git = repetition::git::Git::default();
            let reads = match nick::projects::reads_for_path(&db, project) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("{}", nick::projects::db_error_message(&e));
                    return ExitCode::FAILURE;
                }
            };
            let mut session = round::Session {
                db: &db,
                runner: repetition::Runner {
                    reads: &reads,
                    host: &host,
                    git: &git,
                    state_dir: &state_dir,
                    cancel: &cancel,
                    env: Vec::new(),
                },
                terminal: &mut terminal,
                clock: &round::SystemClock,
                interactive: std::io::stdin().is_terminal(),
            };
            let name = case.to_string_lossy();
            match args.get(2).and_then(|s| s.to_str()) {
                Some("avaliar") => repetition::evaluate::evaluate(
                    &db,
                    project,
                    &name,
                    session.terminal,
                    session.clock,
                    session.interactive,
                    &mut repetition::evaluate::Editor(nick::editor::editor_of(
                        std::env::var_os("EDITOR").as_deref(),
                    )),
                ),
                Some("resultado") => repetition::result::show(
                    &db,
                    project,
                    &name,
                    session.terminal,
                    session.clock,
                    session.interactive,
                ),
                _ => round::run_round(&mut session, project, &name),
            }
        }
    };
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// The input thread: reads the terminal while its gate is open, polling so a closed gate is
/// seen within `INPUT_POLL`. It ends when the loop is gone.
fn spawn_input(tx: Sender<LoopEvent>, gate: Arc<InputGate>) {
    thread::spawn(move || {
        loop {
            gate.enter();
            let event = match event::poll(INPUT_POLL) {
                Ok(true) => event::read().ok(),
                Ok(false) => None,
                Err(_) => {
                    gate.leave();
                    return;
                }
            };
            gate.leave();
            if let Some(event) = event
                && tx.send(LoopEvent::Input(event)).is_err()
            {
                return;
            }
        }
    });
}

/// The signal thread: SIGTERM and SIGHUP become events. Not SIGINT: in raw mode Ctrl+C is a
/// key, and while the editor of a prompt runs its own handler is its only owner (editor.rs; the
/// old bin/nick-init too, until the NS-82).
fn spawn_signals(tx: Sender<LoopEvent>) -> io::Result<()> {
    let mut signals = Signals::new([SIGTERM, SIGHUP])?;
    thread::spawn(move || {
        for signal in signals.forever() {
            if tx.send(LoopEvent::Signal(signal)).is_err() {
                return;
            }
        }
    });
    Ok(())
}

/// The loop of the TUI. Returns the signal that ended it, if any.
fn run(app: App, editor: Option<OsString>, host: Host) -> io::Result<Option<i32>> {
    // `enter` asks the terminal about the kitty keyboard protocol and reads the answer
    // (NS-49): it must come before `spawn_input`, or the input thread would take the bytes.
    let mut guard = TerminalGuard::enter()?;
    let (tx, rx) = mpsc::channel::<LoopEvent>();
    let gate = Arc::new(InputGate::default());
    spawn_input(tx.clone(), Arc::clone(&gate));
    spawn_signals(tx.clone())?;
    test_hook()?;
    let mut shell = Shell {
        app,
        sessions: Vec::new(),
        sizes: HashMap::new(),
        tx,
        shown: None,
        mouse_mode: false,
        exit_error: None,
        editor,
        host,
        checks: Vec::new(),
    };
    let result = shell.event_loop(&mut guard, &gate, &rx);
    shell.stop_checks();
    // The error of the database when the agents were ended on the way out goes to the normal
    // terminal, after it is restored (a row may be left active; its lock is gone, so the cleanup
    // of the next opening ends it).
    drop(guard);
    if let Some(error) = shell.exit_error {
        eprintln!("{error}");
    }
    result
}

/// The state of the loop: the TUI and the terminal of each running agent.
struct Shell {
    app: App,
    /// The terminal of each running agent, by the id of its row, in the order they opened.
    sessions: Vec<(i64, AgentSession)>,
    /// The size (rows, columns) last given to each session.
    sizes: HashMap<i64, (u16, u16)>,
    tx: Sender<LoopEvent>,
    /// The shown agent the loop knows of (to see when it changes).
    shown: Option<i64>,
    /// Whether the mouse capture is on (with the focus on a terminal). The bracketed paste is
    /// not here: it is on the whole time the TUI is (NS-67, `TerminalGuard`).
    mouse_mode: bool,
    /// The error of the database when every agent was ended on the way out (`end_all`).
    exit_error: Option<String>,
    /// The value of EDITOR (the editor of the long texts of the stage forms).
    editor: Option<OsString>,
    /// The environment the launcher reads (NS-81).
    host: Host,
    /// The threads of the suites (NS-96), to wait for on the way out.
    checks: Vec<thread::JoinHandle<()>>,
}

/// Draw first even under continuous input, then service one queued event before another
/// animation tick can make a frame due. The shell itself keeps a sender alive.
fn draw_frame(
    rx: &Receiver<LoopEvent>,
    draw: impl FnOnce() -> io::Result<()>,
) -> io::Result<Option<LoopEvent>> {
    draw()?;
    Ok(rx.try_recv().ok())
}

impl Shell {
    fn event_loop(
        &mut self,
        guard: &mut TerminalGuard,
        gate: &InputGate,
        rx: &Receiver<LoopEvent>,
    ) -> io::Result<Option<i32>> {
        let mut dirty = true;
        let mut last_draw = Instant::now() - FRAME;
        loop {
            if let Some(job) = self.app.start_usage(Instant::now()) {
                let tx = self.tx.clone();
                let host = self.host.clone();
                if thread::Builder::new()
                    .name("usage".into())
                    .spawn(move || {
                        let ok = job.run_with_reviews(
                            &host,
                            |item| {
                                let _ = tx.send(LoopEvent::Usage(Box::new(item)));
                            },
                            |review| {
                                let _ = tx.send(LoopEvent::Review(review));
                            },
                            |report| {
                                let _ = tx.send(LoopEvent::Snapshot(report));
                            },
                        );
                        let _ = tx.send(LoopEvent::UsageDone(ok));
                    })
                    .is_err()
                {
                    self.app.finish_usage(false);
                }
            }
            self.start_checks();
            dirty |= self.app.tick_checks(Instant::now());
            // The cat Nick (NS-51) and the marquee of the selected node (NS-55) only redraw:
            // no PTY changes size, no mode of the outer terminal changes, so no
            // `after_change`. The marquee follows the selection here, before any draw: a key
            // that selects another node marks `dirty`, so its first frame starts from 0.
            dirty |= self.app.tick_mascot(Instant::now());
            let area = self.frame_area(guard)?;
            let overflow = ui::marquee_overflow(&self.app, area);
            dirty |= self.app.tick_marquee(Instant::now(), overflow);
            let event = if dirty && !terminal::panicking() {
                let wait = (last_draw + FRAME).saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    let pending = draw_frame(rx, || self.draw(guard))?;
                    last_draw = Instant::now();
                    dirty = false;
                    let Some(event) = pending else { continue };
                    event
                } else {
                    match rx.recv_timeout(wait) {
                        Ok(event) => event,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => return Ok(None),
                    }
                }
            } else {
                match terminal::idle_wait(self.app.next_wake(), Instant::now()) {
                    Some(wait) => match rx.recv_timeout(wait) {
                        Ok(event) => event,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => return Ok(None),
                    },
                    None => match rx.recv() {
                        Ok(event) => event,
                        Err(_) => return Ok(None),
                    },
                }
            };
            // A panic in another thread: its hook restores the terminal, ends the agents and
            // exits; this thread must neither draw nor write anything meanwhile.
            while terminal::panicking() {
                thread::park();
            }
            match event {
                LoopEvent::Review(item) => self.app.save_review(item),
                LoopEvent::Snapshot(report) => {
                    self.app.report_snapshot(
                        std::path::Path::new(&report.path),
                        &report.key,
                        report.round,
                        &report.outcome,
                    );
                    dirty = true;
                }
                LoopEvent::Checks(event) => {
                    let action = self.app.check_event(event);
                    if self.carry_out(action, guard, gate)? {
                        return Ok(None);
                    }
                    self.after_change(guard)?;
                    dirty = true;
                }
                LoopEvent::Usage(item) => self.app.save_usage(&item),
                LoopEvent::UsageDone(ok) => {
                    self.app.finish_usage(ok);
                    dirty = true;
                }
                // An event of a session already ended (NS-57, D8: maybe one with the id of an
                // agent resumed since then) changes nothing.
                LoopEvent::Agent(event)
                    if agent_session::event_session(&self.sessions, &event).is_none() => {}
                LoopEvent::Signal(signal) => {
                    self.end_by_signal();
                    return Ok(Some(signal));
                }
                LoopEvent::Agent(AgentEvent {
                    agent,
                    event: SessionEvent::Output,
                    ..
                }) => {
                    // The shown one redraws; a hidden one only when its mark changes (N agents
                    // at work would redraw for nothing), and only a hidden one not marked yet
                    // reads its text at all.
                    if Some(agent) == self.app.shown() {
                        dirty = true;
                    } else if self.app.wants_hidden_text(agent)
                        && let Some(session) = self.session(agent)
                    {
                        let text = session.with_screen(|screen| screen.contents());
                        if self.app.hidden_output(agent, &text) {
                            dirty = true;
                            self.after_change(guard)?;
                        }
                    }
                }
                // A copy (OSC 52) of the shown agent goes to the outer terminal, which does it;
                // written between two frames, never inside one. A hidden agent must not change
                // the clipboard without the operator noticing: its copy is dropped.
                LoopEvent::Agent(AgentEvent {
                    agent,
                    event: SessionEvent::Clipboard(bytes),
                    ..
                }) => {
                    if Some(agent) == self.app.shown() {
                        let mut stdout = io::stdout();
                        stdout.write_all(&bytes)?;
                        stdout.flush()?;
                    }
                }
                LoopEvent::Agent(AgentEvent {
                    agent,
                    event: SessionEvent::Exited(code),
                    ..
                }) => {
                    self.agent_exited(guard, gate, agent, code)?;
                    self.after_change(guard)?;
                    dirty = true;
                }
                LoopEvent::Input(Event::Resize(..)) => {
                    self.after_change(guard)?;
                    dirty = true;
                }
                LoopEvent::Input(input) => {
                    self.read_agent_term();
                    // The window of the preview of the prompt depends on the screen: the App
                    // gets it from the same count the drawing uses.
                    let area = self.frame_area(guard)?;
                    if let Some((rows, max)) = ui::prompt_window(&self.app, area) {
                        self.app.set_prompt_window(rows, max);
                    }
                    let is_mouse = matches!(input, Event::Mouse(_));
                    let action = match input {
                        Event::Key(key) => self.app.handle_key(key),
                        Event::Mouse(mouse) => {
                            let area = ui::layout(&self.app, self.frame_area(guard)?).terminal;
                            self.app.handle_mouse(&mouse, area)
                        }
                        Event::Paste(text) => self.app.handle_paste(&text),
                        _ => Action::None,
                    };
                    // With the mouse captured, every move is an event: redraw only on effect.
                    dirty |= !is_mouse || action != Action::None;
                    if self.carry_out(action, guard, gate)? {
                        return Ok(None);
                    }
                    if !is_mouse {
                        self.after_change(guard)?;
                    }
                }
            }
        }
    }

    /// Starts the suites the App asked for (NS-96) and the comparison of the version of a run, each
    /// in a thread that sends its events.
    fn start_checks(&mut self) {
        if let Some(job) = self.app.take_version_job() {
            let tx = self.tx.clone();
            let failed = job.answer(false);
            let git = Git::default().outside(self.host.probe.path.as_deref(), &job.project);
            let started = thread::Builder::new()
                .name("checks-version".into())
                .spawn(move || {
                    let changed = nick::checks::version_changed(&job, &git);
                    let _ = tx.send(LoopEvent::Checks(job.answer(changed)));
                });
            // Not compared: the result is, when a Review gets it.
            if started.is_err() {
                let _ = self.tx.send(LoopEvent::Checks(failed));
            }
        }
        while let Some(job) = self.app.take_check_job() {
            let run = job.run;
            let tx = self.tx.clone();
            let host = self.host.clone();
            let started = thread::Builder::new().name("checks".into()).spawn(move || {
                nick::checks::execute(&job, &host, &Git::default(), &|event| {
                    let _ = tx.send(LoopEvent::Checks(event));
                });
            });
            self.checks.retain(|thread| !thread.is_finished());
            match started {
                Ok(thread) => self.checks.push(thread),
                Err(err) => {
                    let _ = self.tx.send(LoopEvent::Checks(nick::checks::Event::Done {
                        run,
                        outcome: nick::checks::RunOutcome::Error,
                        duration: Duration::ZERO,
                        after: nick::checks::After::Unknown,
                        error: Some(format!("não consegui iniciar a suíte: {err}")),
                    }));
                }
            }
        }
    }

    /// Cancels the running suites on the way out and waits a little for the end of their
    /// processes; their runs stay as interrupted (NS-96).
    fn stop_checks(&mut self) {
        self.app.stop_checks();
        let deadline = Instant::now() + CHECKS_GRACE;
        while self.checks.iter().any(|thread| !thread.is_finished()) && Instant::now() < deadline {
            thread::sleep(FRAME);
        }
    }

    /// A launcher for the runs outside the PTY (`--check` and `--render`): the size of a PTY is
    /// never asked.
    fn offline_launcher(&self) -> TerminalAgentLauncher<LoopEvent> {
        TerminalAgentLauncher::new(
            self.tx.clone(),
            Box::new(|_, _, _| (0, 0)),
            self.host.clone(),
        )
    }

    /// The session of the agent `id`.
    fn session(&self, id: i64) -> Option<&AgentSession> {
        self.sessions
            .iter()
            .find(|(agent, _)| *agent == id)
            .map(|(_, session)| session)
    }

    /// The session of the shown agent.
    fn shown_session(&mut self) -> Option<&mut AgentSession> {
        let shown = self.app.shown()?;
        self.sessions
            .iter_mut()
            .find(|(agent, _)| *agent == shown)
            .map(|(_, session)| session)
    }

    fn frame_area(&self, guard: &mut TerminalGuard) -> io::Result<Rect> {
        Ok(guard.terminal().size()?.into())
    }

    /// After anything that may have changed the state of the app: when the shown agent
    /// changed, the text of the one that stopped being shown is kept (the rule of the mark);
    /// the mouse capture of the outer terminal follows the focus (the bracketed paste is on the
    /// whole time, NS-67); and every session whose area changed (a resize, the status or the
    /// help taking another number of rows, the list getting split) gets its new size, from the
    /// same `layout` the drawing uses.
    fn after_change(&mut self, guard: &mut TerminalGuard) -> io::Result<()> {
        let shown = self.app.shown();
        if shown != self.shown {
            if let Some(previous) = self.shown
                && let Some(session) = self.session(previous)
            {
                let text = session.with_screen(|screen| screen.contents());
                self.app.left_shown(previous, text);
            }
            self.shown = shown;
        }
        let mouse = self.app.focus() == Focus::Terminal && shown.is_some();
        if mouse != self.mouse_mode {
            if mouse {
                terminal::enter_mouse_mode()?;
            } else {
                terminal::leave_mouse_mode()?;
            }
            self.mouse_mode = mouse;
        }
        let frame = self.frame_area(guard)?;
        ui::keep_help_rows(&mut self.app, frame.width);
        for (id, session) in &mut self.sessions {
            let Some(agent) = self.app.agent(*id) else {
                continue;
            };
            let area = ui::agent_area(&self.app, frame, agent);
            let size = (area.height, area.width);
            if self.sizes.get(id) != Some(&size) {
                let _ = session.resize(size.0, size.1);
                self.sizes.insert(*id, size);
            }
        }
        Ok(())
    }

    fn draw(&mut self, guard: &mut TerminalGuard) -> io::Result<()> {
        let app = &self.app;
        let session = app.shown().and_then(|id| self.session(id));
        guard.terminal().draw(|frame| match session {
            Some(session) => {
                session.with_screen(|screen| ui::draw_with_terminal(frame, app, Some(screen)));
            }
            None => ui::draw(frame, app),
        })?;
        Ok(())
    }

    /// Tells the app what the shown agent's program asked of its terminal, before an input
    /// event.
    fn read_agent_term(&mut self) {
        if let Some(session) = self.app.shown().and_then(|id| self.session(id)) {
            let term = session.with_screen(|screen| AgentTerm {
                modes: TermModes {
                    application_cursor: screen.application_cursor(),
                },
                bracketed_paste: screen.bracketed_paste(),
                mouse_mode: screen.mouse_protocol_mode(),
                mouse_encoding: screen.mouse_protocol_encoding(),
            });
            self.app.set_agent_term(term);
        }
    }

    /// The launcher of a PTY that is born with its size: the panel the new agent will have (the
    /// same count as `ui::layout`), less its header, known at the spawn (review NS-34, P2).
    fn pty_launcher(
        &self,
        guard: &mut TerminalGuard,
    ) -> io::Result<TerminalAgentLauncher<LoopEvent>> {
        let panel = ui::new_agent_panel(&self.app, self.frame_area(guard)?);
        let size_of: nick::launch::SizeOf = Box::new(move |name, label, run| {
            let area = ui::spawn_terminal(panel, name, label, run);
            (area.height, area.width)
        });
        Ok(TerminalAgentLauncher::new(
            self.tx.clone(),
            size_of,
            self.host.clone(),
        ))
    }

    /// The session `launcher` started (an agent opened or resumed, the shown one unless the suite
    /// opened it by itself, NS-96) joins the sessions of the loop.
    fn adopt_session(&mut self, launcher: &mut TerminalAgentLauncher<LoopEvent>) {
        if let Some((id, session)) = launcher.session.take() {
            let size = session.with_screen(|screen| screen.size());
            self.sizes.insert(id, size);
            self.sessions.push((id, session));
            agent_test_hook(self.sessions.len());
        }
    }

    /// Carries out an action. Returns true to quit.
    fn carry_out(
        &mut self,
        action: Action,
        guard: &mut TerminalGuard,
        gate: &InputGate,
    ) -> io::Result<bool> {
        // A page of the history: the terminal of the agent, less one row of context.
        let page = |guard: &mut TerminalGuard| {
            guard
                .terminal()
                .size()
                .map(|size| i32::from(size.height.saturating_sub(2).max(1)))
        };
        match action {
            Action::None => {}
            Action::Quit => return Ok(true),
            Action::CheckAgent { project, holder } => {
                let mut launcher = self.offline_launcher();
                self.app.check_agent(&project, &holder, &mut launcher);
            }
            // NS-67, D7: a form with no line field goes on to the send when the text is saved
            // (`Action::RenderPrompt`, by the same path).
            Action::EditDescription => {
                let mut runner = TerminalEditorRunner::new(guard, gate, self.editor.as_deref());
                let next = self.app.edit_description(&mut runner);
                if let Some(err) = runner.error {
                    return Err(err);
                }
                return self.carry_out(next, guard, gate);
            }
            Action::RenderPrompt => {
                let mut launcher = self.offline_launcher();
                self.app.render_prompt(&mut launcher);
            }
            Action::OpenAgent {
                variant,
                suggestion,
                project,
                holder,
                kind,
                engine,
                log,
                precheck,
                checks,
            } => {
                let mut launcher = self.pty_launcher(guard)?;
                self.app.open_agent(
                    &project,
                    &holder,
                    Opening::Prompt {
                        variant: &variant,
                        suggestion: suggestion.as_ref(),
                        kind,
                        engine,
                        log: &log,
                        checks,
                    },
                    precheck,
                    &mut launcher,
                );
                self.adopt_session(&mut launcher);
            }
            Action::CheckResume {
                project,
                agent,
                jail,
            } => self.check_resume(guard, &project, &agent, jail)?,
            // NS-62: the check of the link out of the PTY, then (a conversation not recent) the
            // PTY of the linked agent, as `CheckResume`.
            Action::CheckLink {
                engine,
                suggestion,
                project,
                holder,
                kind,
                session,
                precheck,
            } => {
                let mut launcher = self.pty_launcher(guard)?;
                self.app.check_link(
                    &project,
                    &holder,
                    kind,
                    engine,
                    &session,
                    precheck,
                    suggestion,
                    &mut launcher,
                );
                self.adopt_session(&mut launcher);
            }
            // NS-62: confirmed on the warning of a recent conversation.
            Action::OpenLinked {
                engine,
                suggestion,
                project,
                holder,
                kind,
                session,
                latest,
                precheck,
            } => {
                let mut launcher = self.pty_launcher(guard)?;
                let opening = Opening::Linked {
                    engine,
                    suggestion: suggestion.as_ref(),
                    stage: kind.stage(),
                    session: &session,
                    latest: &latest,
                };
                self.app
                    .open_agent(&project, &holder, opening, precheck, &mut launcher);
                self.adopt_session(&mut launcher);
            }
            Action::Send(bytes) => {
                if let Some(session) = self.shown_session() {
                    // Any key sent goes back to the live screen.
                    session.scroll_to_bottom();
                    // A program that already ended has no reader: the input is dropped.
                    let _ = session.write(&bytes);
                }
            }
            Action::ScrollPageUp => {
                let page = page(guard)?;
                if let Some(session) = self.shown_session() {
                    session.scroll(page);
                }
            }
            Action::ScrollPageDown => {
                let page = page(guard)?;
                if let Some(session) = self.shown_session() {
                    session.scroll(-page);
                }
            }
            Action::ScrollLines(lines) => {
                if let Some(session) = self.shown_session() {
                    session.scroll(lines);
                }
            }
            Action::EndAgent(id) => {
                self.terminate_session(id);
                self.app.agent_ended_by_operator(id);
                self.record_codex_session(id);
            }
            // NS-68: the end of the `x`, then the delete.
            Action::DeleteAgent(id) => {
                self.terminate_session(id);
                self.app.delete_agent_after_end(id);
            }
            Action::CheckJailToggle(id) => {
                let mut lookup = self.lookup_launcher();
                self.app.check_jail_toggle(id, &mut lookup);
            }
            Action::ToggleJail { id, release } => {
                // NS-57: the end of the `x`, then the resume in the same conversation, out of
                // the jail or back in it. The Exited of the old session, already in the channel,
                // is of another generation: the new one with the same id ignores it (D8).
                self.terminate_session(id);
                let action = self.app.agent_stopped_for_jail(id, release);
                self.record_codex_session(id);
                if let Action::CheckResume {
                    project,
                    agent,
                    jail,
                } = action
                {
                    self.check_resume(guard, &project, &agent, jail)?;
                }
            }
            Action::QuitEndingAgents => {
                self.end_all();
                return Ok(true);
            }
            Action::RemoveProject { project, agents } => {
                // Its live agents first, then their records and the project (NS-38).
                self.terminate_sessions(&agents);
                self.app.remove_project_ending_agents(&project, &agents);
            }
            Action::OpenReview {
                run,
                handover,
                front,
            } => {
                let mut launcher = self.pty_launcher(guard)?;
                self.app.open_review(run, handover, front, &mut launcher);
                self.adopt_session(&mut launcher);
            }
            Action::PasteChecks {
                run,
                agent,
                text,
                handover,
                front,
            } => {
                let pasted = self.paste(agent, &text);
                self.app.round_pasted(run, agent, handover, pasted, front);
            }
            Action::PasteGiveBack { handed, text } => {
                let pasted = self.paste(handed.agent(), &text);
                self.app.give_back_pasted(handed, pasted);
            }
            Action::EndRejectedAgents { agents, message } => {
                // NS-61, D6: the stage is already written; the live agents of the rejected ticket
                // end as the ones of a removed project, then their records.
                self.terminate_sessions(&agents);
                self.app.end_agents_of_rejected(&agents, message);
            }
        }
        Ok(false)
    }

    /// Pastes `text` in the terminal of the live `agent`, with no Enter: whether it took it.
    /// Without the bracketed paste each line break would be an Enter: nothing is written then.
    fn paste(&mut self, agent: i64, text: &str) -> bool {
        let session = self.sessions.iter_mut().find(|(id, _)| *id == agent);
        session.is_some_and(|(_, session)| {
            session.with_screen(|screen| screen.bracketed_paste()) && {
                session.scroll_to_bottom();
                session.write(&nick::keys::encode_paste(text, true)).is_ok()
            }
        })
    }

    /// The check and the conversation out of the PTY, then the PTY of the resume (NS-39), with
    /// the `jail` of the resume (NS-57).
    fn check_resume(
        &mut self,
        guard: &mut TerminalGuard,
        project: &std::path::Path,
        agent: &nick::db::Agent,
        jail: nick::app::ResumeJail,
    ) -> io::Result<()> {
        let mut launcher = self.pty_launcher(guard)?;
        self.app.check_resume(project, agent, jail, &mut launcher);
        self.adopt_session(&mut launcher);
        Ok(())
    }

    /// Ends the session of the agent `id` (`x`, and the stop of a release, NS-57) and takes it
    /// out of `sessions` and `sizes`. Synchronous: up to TERM_GRACE when the group ignores
    /// SIGTERM (accepted). The Exited its waiter sends afterwards is of no session of the loop
    /// and is ignored (NS-57, D8: by its generation).
    fn terminate_session(&mut self, id: i64) {
        if let Some(index) = self.sessions.iter().position(|(agent, _)| *agent == id) {
            let (_, mut session) = self.sessions.remove(index);
            self.sizes.remove(&id);
            session.terminate();
        }
    }

    /// Ends the sessions of the agents `ids` that run in this nick, all their groups at once (a
    /// single grace of 2 s, as `end_all`), and takes them out of `sessions` and `sizes`. The
    /// Exited their waiters send afterwards finds no session and is ignored.
    fn terminate_sessions(&mut self, ids: &[i64]) {
        let mut sessions = Vec::new();
        for id in ids {
            if let Some(index) = self.sessions.iter().position(|(agent, _)| agent == id) {
                let (_, session) = self.sessions.remove(index);
                self.sizes.remove(id);
                sessions.push(session);
            }
        }
        agent_session::terminate_all(&mut sessions);
    }

    /// The program of the agent `id` ended (the PTY closed and the child was reaped): its
    /// record ends and it leaves the running ones, with a full redraw. An agent the operator
    /// already ended has no session any more: its end is ignored.
    fn agent_exited(
        &mut self,
        guard: &mut TerminalGuard,
        gate: &InputGate,
        id: i64,
        code: u32,
    ) -> io::Result<()> {
        let Some(index) = self.sessions.iter().position(|(agent, _)| *agent == id) else {
            return Ok(());
        };
        let (_, mut session) = self.sessions.remove(index);
        self.sizes.remove(&id);
        session.wait();
        self.app.agent_ended(id, code);
        self.record_codex_session(id);
        // The clear asks the terminal for the cursor position: the input thread is paused so
        // the answer is not read as a key.
        gate.close();
        let cleared = guard.terminal().clear();
        gate.open();
        cleared
    }

    fn lookup_launcher(&self) -> TerminalAgentLauncher<LoopEvent> {
        TerminalAgentLauncher::new(
            self.tx.clone(),
            Box::new(|_, _, _| (1, 1)),
            self.host.clone(),
        )
    }

    fn record_codex_session(&mut self, id: i64) {
        let mut lookup = self.lookup_launcher();
        self.app.record_codex_session(id, &mut lookup);
    }

    /// Ends every agent: all the process groups at once (SIGTERM, SIGKILL after a single
    /// grace of 2 s, wait), then every record (`stopped`, the locks released).
    fn end_all(&mut self) {
        let (ids, mut sessions): (Vec<_>, Vec<_>) = self.sessions.drain(..).unzip();
        agent_session::terminate_all(&mut sessions);
        self.exit_error = self.app.end_all_records().err();
        for id in ids {
            self.record_codex_session(id);
        }
    }

    /// SIGTERM/SIGHUP: every agent is ended (`end_all`), and the terminal is restored by the
    /// guard on the way out.
    fn end_by_signal(&mut self) {
        self.end_all();
    }
}

/// Test hook (tests/tui.rs), only for the tests: NICK_TEST_PANIC=main panics in the
/// main thread, =thread panics in a secondary thread while the main one is blocked on the
/// channel, and =error makes `run` return an error, all after entering the TUI.
fn test_hook() -> io::Result<()> {
    match std::env::var("NICK_TEST_PANIC").as_deref() {
        Ok("main") => panic!("NICK_TEST_PANIC: panic de teste na thread principal"),
        Ok("thread") => {
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(300));
                panic!("NICK_TEST_PANIC: panic de teste numa thread secundária");
            });
            Ok(())
        }
        Ok("error") => Err(io::Error::other("NICK_TEST_PANIC: erro de teste")),
        _ => Ok(()),
    }
}

/// Test hook (tests/common/mod.rs), only for the tests: NICK_TEST_MASCOT=still draws
/// the cat Nick still (she never blinks nor meows, and the idle loop blocks with no deadline, as
/// before the NS-51), =fast makes her blink and meow on short fixed intervals. Any other value,
/// or none, is the cat of production. It never hides her: the ticket forbids a way to turn her
/// off.
fn mascot_hook(app: &mut App) {
    match std::env::var("NICK_TEST_MASCOT").as_deref() {
        Ok("still") => app.set_mascot(Mascot::still(Instant::now())),
        Ok("fast") => app.set_mascot(Mascot::fast(Instant::now())),
        _ => {}
    }
}

/// Test hook (tests/common/mod.rs), only for the tests: NICK_TEST_MARQUEE=still keeps
/// the marquee of the selected node at its start (it never wakes the loop), =fast scrolls it on
/// short fixed times (NS-55). Any other value, or none, is the marquee of production. The `…` of
/// the rows not selected does not depend on it.
fn marquee_hook(app: &mut App) {
    match std::env::var("NICK_TEST_MARQUEE").as_deref() {
        Ok("still") => app.set_marquee(Marquee::still(Instant::now())),
        Ok("fast") => app.set_marquee(Marquee::fast(Instant::now())),
        _ => {}
    }
}

/// Test hook (tests/agent.rs): NICK_TEST_PANIC=agent panics in a secondary thread shortly
/// after an agent opens, and =second_agent after the second one (`running` agents), to prove
/// the panic hook ends the process groups of the agents.
fn agent_test_hook(running: usize) {
    let wanted = match std::env::var("NICK_TEST_PANIC").as_deref() {
        Ok("agent") => 1,
        Ok("second_agent") => 2,
        _ => return,
    };
    if running == wanted {
        thread::spawn(|| {
            thread::sleep(Duration::from_millis(500));
            panic!("NICK_TEST_PANIC: panic de teste com um agente aberto");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_due_frame_draws_and_takes_one_pending_event() {
        let (tx, rx) = mpsc::channel();
        tx.send(LoopEvent::Input(Event::Resize(120, 40))).unwrap();
        tx.send(LoopEvent::Signal(SIGTERM)).unwrap();
        let mut draws = 0;
        let pending = draw_frame(&rx, || {
            draws += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(draws, 1);
        assert!(matches!(
            pending,
            Some(LoopEvent::Input(Event::Resize(120, 40)))
        ));
        assert!(matches!(rx.try_recv(), Ok(LoopEvent::Signal(SIGTERM))));
    }
}
