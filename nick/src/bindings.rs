//! The one table of the keys of the panel (NS-59): the tree, the settings, the terminal of an
//! agent (only the keys the nick handles itself) and the global keys. The handling
//! (`App::handle_key` asks `command` and carries the `Command` out in `App::run`) and the help
//! (ui.rs, `help_text_for` and `terminal_help_items`) both come from `BINDINGS`, so a key can't
//! be changed in one and forgotten in the other. Each row says where it works (`context`), the
//! key on the help (`label`) and its text (`text`), what the man page of the NS-58 reads. Out of
//! the table, on purpose: the dialogs (answers to an open question), the keys the terminal of an
//! agent sends to the program (`keys::encode_key`) and the two notes of its help
//! (`TERMINAL_NOTES`). See docs/regras/tui.md and .nick/HISTORY.md, NS-59.
//! Pure: no I/O, the data `const`; `keys.rs` (the reserved shortcut, the Ctrl+Z) is only used.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::keys::{self, Shortcut};

/// Where the help is (NS-38): the kind of the selected node of the tree, or the settings. It is
/// where a key of the tree works too (NS-59: `App::place`, the one rule of both).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Module,
    Project,
    /// The node of an epic (NS-40).
    Epic,
    Ticket,
    /// A live agent of a project without the jail (NS-57: no `l`).
    LiveAgent,
    /// A live agent of a project with the jail (NS-57): in it (`l liberar jail`) or released by
    /// the operator (`l prender na jail`).
    LiveAgentInJail,
    LiveAgentReleased,
    /// An agent not live (NS-39): stopped (resumable), archived, or active in another nick.
    StoppedAgent,
    /// A stopped agent whose project the last check said has the jail on (NS-57: `Row.jail`,
    /// `l liberar jail`).
    StoppedAgentInJail,
    ArchivedAgent,
    ElsewhereAgent,
    /// The suite of a Review that did not open (NS-96): running in this nick, with a result that
    /// waits for the operator, or interrupted (the nick that ran it was closed).
    ReviewChecksRunning,
    ReviewChecksWaiting,
    ReviewChecksInterrupted,
    /// A Review agent, live or stopped, whose new round of the suite runs, waits or was interrupted
    /// (NS-96): `x` is of the suite, and the agent ends only without it.
    LiveAgentChecksRunning,
    LiveAgentChecksWaiting,
    StoppedAgentChecksRunning,
    StoppedAgentChecksWaiting,
    LiveAgentChecksInterrupted,
    StoppedAgentChecksInterrupted,
    Settings,
}

/// The places of the tree, each with every combination of the three filters in `HELP_STATES`.
pub const TREE_PLACES: [Place; 20] = [
    Place::Module,
    Place::Project,
    Place::Epic,
    Place::Ticket,
    Place::LiveAgent,
    Place::LiveAgentInJail,
    Place::LiveAgentReleased,
    Place::StoppedAgent,
    Place::StoppedAgentInJail,
    Place::ArchivedAgent,
    Place::ElsewhereAgent,
    Place::ReviewChecksRunning,
    Place::ReviewChecksWaiting,
    Place::ReviewChecksInterrupted,
    Place::LiveAgentChecksRunning,
    Place::LiveAgentChecksWaiting,
    Place::StoppedAgentChecksRunning,
    Place::StoppedAgentChecksWaiting,
    Place::LiveAgentChecksInterrupted,
    Place::StoppedAgentChecksInterrupted,
];

/// The places of the list: the tree and the settings (where `q` quits).
pub const LIST_PLACES: [Place; 21] = [
    Place::Module,
    Place::Project,
    Place::Epic,
    Place::Ticket,
    Place::LiveAgent,
    Place::LiveAgentInJail,
    Place::LiveAgentReleased,
    Place::StoppedAgent,
    Place::StoppedAgentInJail,
    Place::ArchivedAgent,
    Place::ElsewhereAgent,
    Place::ReviewChecksRunning,
    Place::ReviewChecksWaiting,
    Place::ReviewChecksInterrupted,
    Place::LiveAgentChecksRunning,
    Place::LiveAgentChecksWaiting,
    Place::StoppedAgentChecksRunning,
    Place::StoppedAgentChecksWaiting,
    Place::LiveAgentChecksInterrupted,
    Place::StoppedAgentChecksInterrupted,
    Place::Settings,
];

/// The nodes that open: the module, the projects, the epics and the tickets.
pub const NODE_PLACES: [Place; 4] = [Place::Module, Place::Project, Place::Epic, Place::Ticket];

/// The nodes below the module (`←` closes or goes up).
pub const BRANCH_PLACES: [Place; 3] = [Place::Project, Place::Epic, Place::Ticket];

/// The places of an agent.
pub const AGENT_PLACES: [Place; 7] = [
    Place::LiveAgent,
    Place::LiveAgentInJail,
    Place::LiveAgentReleased,
    Place::StoppedAgent,
    Place::StoppedAgentInJail,
    Place::ArchivedAgent,
    Place::ElsewhereAgent,
];

/// A live agent of this nick.
pub const LIVE_AGENT_PLACES: [Place; 3] = [
    Place::LiveAgent,
    Place::LiveAgentInJail,
    Place::LiveAgentReleased,
];

/// An agent not live in this nick.
pub const NOT_LIVE_AGENT_PLACES: [Place; 4] = [
    Place::StoppedAgent,
    Place::StoppedAgentInJail,
    Place::ArchivedAgent,
    Place::ElsewhereAgent,
];

/// A stopped agent (resumable, archivable).
pub const STOPPED_AGENT_PLACES: [Place; 2] = [Place::StoppedAgent, Place::StoppedAgentInJail];

/// The agents `Delete` deletes, on the help (NS-68, D9: not the one of another nick, refused).
pub const DELETABLE_AGENT_PLACES: [Place; 6] = [
    Place::LiveAgent,
    Place::LiveAgentInJail,
    Place::LiveAgentReleased,
    Place::StoppedAgent,
    Place::StoppedAgentInJail,
    Place::ArchivedAgent,
];

/// The agents whose jail `l` releases (NS-57).
pub const JAILED_AGENT_PLACES: [Place; 2] = [Place::LiveAgentInJail, Place::StoppedAgentInJail];

/// The places of the suite before a Review (NS-96): its node, and the agent of a round.
pub const CHECKS_PLACES: [Place; 9] = [
    Place::ReviewChecksRunning,
    Place::ReviewChecksWaiting,
    Place::ReviewChecksInterrupted,
    Place::LiveAgentChecksRunning,
    Place::LiveAgentChecksWaiting,
    Place::StoppedAgentChecksRunning,
    Place::StoppedAgentChecksWaiting,
    Place::LiveAgentChecksInterrupted,
    Place::StoppedAgentChecksInterrupted,
];

/// The suite running in this nick.
pub const RUNNING_CHECKS_PLACES: [Place; 3] = [
    Place::ReviewChecksRunning,
    Place::LiveAgentChecksRunning,
    Place::StoppedAgentChecksRunning,
];

/// The suite with a result that waits.
pub const WAITING_CHECKS_PLACES: [Place; 3] = [
    Place::ReviewChecksWaiting,
    Place::LiveAgentChecksWaiting,
    Place::StoppedAgentChecksWaiting,
];

/// A live agent with a round of the suite.
pub const LIVE_AGENT_CHECKS_PLACES: [Place; 3] = [
    Place::LiveAgentChecksRunning,
    Place::LiveAgentChecksWaiting,
    Place::LiveAgentChecksInterrupted,
];

/// A stopped agent with a round of the suite.
pub const STOPPED_AGENT_CHECKS_PLACES: [Place; 3] = [
    Place::StoppedAgentChecksRunning,
    Place::StoppedAgentChecksWaiting,
    Place::StoppedAgentChecksInterrupted,
];

/// The ones of them that `r` resumes; with the suite interrupted, `r` is of the suite.
pub const RESUMABLE_AGENT_CHECKS_PLACES: [Place; 2] = [
    Place::StoppedAgentChecksRunning,
    Place::StoppedAgentChecksWaiting,
];

/// The suite whose nick was closed in the middle.
pub const INTERRUPTED_CHECKS_PLACES: [Place; 3] = [
    Place::ReviewChecksInterrupted,
    Place::LiveAgentChecksInterrupted,
    Place::StoppedAgentChecksInterrupted,
];

/// The agents `s` asks for a new round (NS-96): the handler refuses the ones that are no Review.
pub const ROUND_PLACES: [Place; 5] = [
    Place::LiveAgent,
    Place::LiveAgentInJail,
    Place::LiveAgentReleased,
    Place::StoppedAgent,
    Place::StoppedAgentInJail,
];

/// Where a row works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Before everything (but the capture of the shortcut): the reserved shortcut.
    Always,
    /// The focus on the list, with or without a dialog open: the Ctrl+C.
    List,
    /// The focus on the terminal of an agent: only what the nick handles (the rest goes to the
    /// program).
    Terminal,
    /// The focus on the list, without a dialog, on a place of the tree or on the settings.
    Places(&'static [Place]),
}

/// Where a key is asked for (`command`): a `Context::Places` row works on each of its places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Always,
    List,
    Terminal,
    Place(Place),
}

impl Context {
    /// Whether a row of this context works where `query` asks.
    pub fn covers(&self, query: Query) -> bool {
        match (*self, query) {
            (Context::Always, Query::Always)
            | (Context::List, Query::List)
            | (Context::Terminal, Query::Terminal) => true,
            (Context::Places(places), Query::Place(place)) => places.contains(&place),
            _ => false,
        }
    }
}

/// A filter of the tree, whose key says what it does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// `f`: the hidden tickets, epics and archived agents.
    ShowHidden,
    /// `d`: the done tickets and epics (NS-54).
    HideDone,
    /// `v`: only the branches of the live agents; the count of them follows it on the help.
    OnlyActive,
}

/// The text of a row on the help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// Handled, but not on the help (a synonym, or a key whose handler refuses it there).
    Hidden,
    Static(&'static str),
    /// A text by a filter of the tree: (on, off).
    Filter(Filter, &'static str, &'static str),
    /// The `i` of a project (NS-94, D14): (without, with the alert of the cleanup).
    Instructions(&'static str, &'static str),
    /// The `s` (NS-96) and the `b` (NS-108) of an agent, only on the help of a Review of a ticket.
    Round(&'static str),
    /// Shown on every suite but one that passed (NS-109).
    NotPassed(&'static str),
    /// The reserved shortcut, whose label is configurable: "{shortcut} {suffix}" (the `label`
    /// of the row only names it).
    Shortcut(&'static str),
}

/// The modifiers a `KeyMatch::Code` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mods {
    /// Any: what the `match key.code` of before the NS-59 did (Ctrl+J/K move, NS-43).
    Any,
    /// None at all (`q`, the `Delete` of the NS-68).
    None,
    /// At least these (Ctrl+C: `CONTROL`; Shift+PageUp/PageDown: `SHIFT`).
    Has(KeyModifiers),
}

impl Mods {
    pub fn matches(&self, modifiers: KeyModifiers) -> bool {
        match self {
            Mods::Any => true,
            Mods::None => modifiers.is_empty(),
            Mods::Has(wanted) => modifiers.contains(*wanted),
        }
    }
}

/// The keys of a pair of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMatch {
    /// One of the codes, with the rule of the modifiers.
    Code(&'static [KeyCode], Mods),
    /// The reserved shortcut (`Shortcut::matches`, with the current shortcut of the App).
    Reserved,
    /// `keys::is_suspend_key` (NS-44).
    Suspend,
}

impl KeyMatch {
    pub fn matches(&self, key: &KeyEvent, shortcut: &Shortcut) -> bool {
        match self {
            KeyMatch::Code(codes, mods) => codes.contains(&key.code) && mods.matches(key.modifiers),
            KeyMatch::Reserved => shortcut.matches(key),
            KeyMatch::Suspend => keys::is_suspend_key(key),
        }
    }
}

/// What a key does: one variant per behavior, carried out by `App::run` (a `match` with no
/// `_`, so a variant without its arm doesn't compile). Where a key does something else on
/// another kind of node, it is another variant. The node is the selected one, and the refusals
/// by its state stay in the handler (NS-59, D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Usage,
    /// The reserved shortcut: the focus between the list and the terminal (NS-34).
    ToggleFocus,
    /// `q` and Ctrl+C: quit, asking first with agents running.
    Quit,
    /// The Ctrl+Z on the terminal, dropped with a status (NS-44).
    DropSuspend,
    ScrollPageUp,
    ScrollPageDown,
    /// PageUp/PageDown on the panel of a suite that ended (NS-96).
    PanelScroll,
    MoveUp,
    MoveDown,
    /// `→`/`Enter` on the tree (`App::tree_enter`).
    TreeEnter,
    /// `←`/`Esc` on the tree (`App::tree_back`).
    TreeBack,
    ToggleShowHidden,
    ToggleHideDone,
    ToggleOnlyActive,
    AddProject,
    OpenSettings,
    NewTicketInProject,
    NewEpic,
    RemoveProject,
    /// NS-82: the config form of the project (create, edit or update).
    ProjectConfig,
    /// NS-107, D10: manage read-only links on a project node.
    ProjectReads,
    /// NS-92: the dialog "Instruções do projeto" (the standard of the instructions).
    ProjectInstructions,
    NewTicketInEpic,
    EditEpicTitle,
    HideOrRestoreEpic,
    CompleteOrReopenEpic,
    OpenEpicAgent,
    EditEpicId,
    EditTicketTitle,
    HideOrRestoreTicket,
    OpenTicketAgent,
    ChooseTicketStage,
    EditTicketId,
    MoveTicket,
    EndAgent,
    ResumeAgent,
    ArchiveAgent,
    ToggleJail,
    DeleteAgent,
    /// NS-96: `s` on a ticket and on an agent, and the keys of the node of the suite.
    RunChecks,
    NewRound,
    FollowReview,
    /// NS-109: `a`, the agent runs the suite that did not pass.
    AgentRunsChecks,
    BackToDevelopment,
    RestartChecks,
    DropChecks,
    CaptureShortcut,
    ResetShortcut,
    ToggleClaude,
    ToggleCodex,
    NextPreferredEngine,
    AutomaticEngines,
    CloseSettings,
}

impl Command {
    /// Every variant (a test proves the list is whole).
    pub const ALL: &[Command] = &[
        Command::Usage,
        Command::ToggleFocus,
        Command::Quit,
        Command::DropSuspend,
        Command::ScrollPageUp,
        Command::ScrollPageDown,
        Command::PanelScroll,
        Command::MoveUp,
        Command::MoveDown,
        Command::TreeEnter,
        Command::TreeBack,
        Command::ToggleShowHidden,
        Command::ToggleHideDone,
        Command::ToggleOnlyActive,
        Command::AddProject,
        Command::OpenSettings,
        Command::NewTicketInProject,
        Command::NewEpic,
        Command::RemoveProject,
        Command::ProjectConfig,
        Command::ProjectReads,
        Command::ProjectInstructions,
        Command::NewTicketInEpic,
        Command::EditEpicTitle,
        Command::HideOrRestoreEpic,
        Command::CompleteOrReopenEpic,
        Command::OpenEpicAgent,
        Command::EditEpicId,
        Command::EditTicketTitle,
        Command::HideOrRestoreTicket,
        Command::OpenTicketAgent,
        Command::ChooseTicketStage,
        Command::EditTicketId,
        Command::MoveTicket,
        Command::EndAgent,
        Command::ResumeAgent,
        Command::ArchiveAgent,
        Command::ToggleJail,
        Command::DeleteAgent,
        Command::RunChecks,
        Command::NewRound,
        Command::FollowReview,
        Command::AgentRunsChecks,
        Command::BackToDevelopment,
        Command::RestartChecks,
        Command::DropChecks,
        Command::CaptureShortcut,
        Command::ResetShortcut,
        Command::ToggleClaude,
        Command::ToggleCodex,
        Command::NextPreferredEngine,
        Command::AutomaticEngines,
        Command::CloseSettings,
    ];
}

/// A row of the table: an item of the help, with the pairs key → command it stands for (a
/// "↑/↓ mover" is two commands, and `j`/`k` too).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub context: Context,
    /// The key on the help ("↑/↓", "→/Enter", "Delete", "Esc"); for a `Text::Hidden` row, only
    /// a name for the reader.
    pub label: &'static str,
    pub text: Text,
    pub keys: &'static [(KeyMatch, Command)],
}

/// The two notes of the help of the terminal that are no key of the nick: the new line of the
/// `claude` (a key sent to the program, NS-49) and the mouse of the outer terminal (NS-56).
pub const TERMINAL_NOTES: [&str; 2] = ["Alt+Enter nova linha", "Shift+clique: copiar/colar"];

/// A row on the help of `places`.
const fn shown(
    places: &'static [Place],
    label: &'static str,
    text: &'static str,
    keys: &'static [(KeyMatch, Command)],
) -> Binding {
    Binding {
        context: Context::Places(places),
        label,
        text: Text::Static(text),
        keys,
    }
}

/// A row handled on `places` but not on their help.
const fn hidden(
    places: &'static [Place],
    label: &'static str,
    keys: &'static [(KeyMatch, Command)],
) -> Binding {
    Binding {
        context: Context::Places(places),
        label,
        text: Text::Hidden,
        keys,
    }
}

/// A letter with any modifier (NS-43: the key comes lowercase, without Shift, through
/// `keys::shortcut_key`; Ctrl and Alt are kept, and don't matter, as before the NS-59).
macro_rules! letter {
    ($c:literal, $command:expr) => {
        &[(KeyMatch::Code(&[KeyCode::Char($c)], Mods::Any), $command)]
    };
}

/// `←`/`Esc` on the tree.
const BACK: &[(KeyMatch, Command)] = &[(
    KeyMatch::Code(&[KeyCode::Left, KeyCode::Esc], Mods::Any),
    Command::TreeBack,
)];

/// The results of a suite on the panel (NS-96).
const PANEL_SCROLL: &[(KeyMatch, Command)] = &[(
    KeyMatch::Code(&[KeyCode::PageUp, KeyCode::PageDown], Mods::Any),
    Command::PanelScroll,
)];

/// `→`/`Enter` on the tree.
const ENTER: &[(KeyMatch, Command)] = &[(
    KeyMatch::Code(&[KeyCode::Right, KeyCode::Enter], Mods::Any),
    Command::TreeEnter,
)];

/// `Delete` without modifiers (NS-68: a Shift+Delete doesn't delete).
const DELETE: &[(KeyMatch, Command)] = &[(
    KeyMatch::Code(&[KeyCode::Delete], Mods::None),
    Command::DeleteAgent,
)];

/// The reserved shortcut.
const RESERVED: &[(KeyMatch, Command)] = &[(KeyMatch::Reserved, Command::ToggleFocus)];

/// The table. The order of the rows is the order of the help of each place: `↑/↓`, the keys
/// of the node (where a key shared by places is at another position on each, it is a row per
/// group of places), the filters `f`, `d`, `v`, then `q`. The hidden rows (`Text::Hidden`) are
/// keys handled on a place but not on its help: a synonym (`j`/`k` and `Esc` are in the pairs
/// of their visible row) or a key whose handler refuses it there, with a message.
pub const BINDINGS: &[Binding] = &[
    // Global: the reserved shortcut before everything, and the Ctrl+C with the focus on the
    // list (a dialog open too).
    Binding {
        context: Context::Always,
        label: "atalho",
        text: Text::Hidden,
        keys: RESERVED,
    },
    Binding {
        context: Context::List,
        label: "Ctrl+C",
        text: Text::Hidden,
        keys: &[(
            KeyMatch::Code(&[KeyCode::Char('c')], Mods::Has(KeyModifiers::CONTROL)),
            Command::Quit,
        )],
    },
    // The terminal of an agent: only what the nick handles; the rest goes to the program.
    Binding {
        context: Context::Terminal,
        label: "atalho",
        text: Text::Shortcut("voltar à lista"),
        keys: RESERVED,
    },
    Binding {
        context: Context::Terminal,
        label: "Ctrl+Z",
        text: Text::Hidden,
        keys: &[(KeyMatch::Suspend, Command::DropSuspend)],
    },
    Binding {
        context: Context::Terminal,
        label: "Shift+PgUp/PgDn",
        text: Text::Hidden,
        keys: &[
            (
                KeyMatch::Code(&[KeyCode::PageUp], Mods::Has(KeyModifiers::SHIFT)),
                Command::ScrollPageUp,
            ),
            (
                KeyMatch::Code(&[KeyCode::PageDown], Mods::Has(KeyModifiers::SHIFT)),
                Command::ScrollPageDown,
            ),
        ],
    },
    // The tree.
    shown(
        &TREE_PLACES,
        "↑/↓",
        "mover",
        &[
            (
                KeyMatch::Code(&[KeyCode::Up, KeyCode::Char('k')], Mods::Any),
                Command::MoveUp,
            ),
            (
                KeyMatch::Code(&[KeyCode::Down, KeyCode::Char('j')], Mods::Any),
                Command::MoveDown,
            ),
        ],
    ),
    shown(&NODE_PLACES, "→/Enter", "abrir", ENTER),
    shown(&[Place::Module], "←", "fechar", BACK),
    shown(&BRANCH_PLACES, "←", "fechar/subir", BACK),
    shown(
        &[Place::Module],
        "a",
        "adicionar projeto",
        letter!('a', Command::AddProject),
    ),
    shown(
        &[Place::Module],
        "c",
        "configurações",
        letter!('c', Command::OpenSettings),
    ),
    shown(
        &[Place::Project],
        "a",
        "novo ticket",
        letter!('a', Command::NewTicketInProject),
    ),
    shown(
        &[Place::Project],
        "n",
        "novo épico",
        letter!('n', Command::NewEpic),
    ),
    shown(
        &[Place::Project],
        "r",
        "remover",
        letter!('r', Command::RemoveProject),
    ),
    shown(
        &[Place::Project],
        "c",
        "configuração",
        letter!('c', Command::ProjectConfig),
    ),
    shown(
        &[Place::Project],
        "l",
        "leitura na jail",
        letter!('l', Command::ProjectReads),
    ),
    // NS-94, D14: "(limpeza pendente)" when the cleanup of the instructions is due.
    Binding {
        context: Context::Places(&[Place::Project]),
        label: "i",
        text: Text::Instructions("instruções", "instruções (limpeza pendente)"),
        keys: letter!('i', Command::ProjectInstructions),
    },
    shown(
        &[Place::Epic],
        "a",
        "novo ticket",
        letter!('a', Command::NewTicketInEpic),
    ),
    shown(
        &[Place::Epic],
        "e",
        "editar título",
        letter!('e', Command::EditEpicTitle),
    ),
    shown(
        &[Place::Epic],
        "o",
        "ocultar/restaurar",
        letter!('o', Command::HideOrRestoreEpic),
    ),
    shown(
        &[Place::Epic],
        "c",
        "concluir/reabrir",
        letter!('c', Command::CompleteOrReopenEpic),
    ),
    shown(
        &[Place::Epic],
        "g",
        "abrir agente",
        letter!('g', Command::OpenEpicAgent),
    ),
    shown(
        &[Place::Epic],
        "i",
        "editar ID",
        letter!('i', Command::EditEpicId),
    ),
    // Shorter since the NS-40 (`m etapa · i ID`), to make room for `p` with the same rows.
    shown(
        &[Place::Ticket],
        "e",
        "editar título",
        letter!('e', Command::EditTicketTitle),
    ),
    shown(
        &[Place::Ticket],
        "o",
        "ocultar/restaurar",
        letter!('o', Command::HideOrRestoreTicket),
    ),
    shown(
        &[Place::Ticket],
        "g",
        "abrir agente",
        letter!('g', Command::OpenTicketAgent),
    ),
    shown(
        &[Place::Ticket],
        "m",
        "etapa",
        letter!('m', Command::ChooseTicketStage),
    ),
    shown(
        &[Place::Ticket],
        "i",
        "ID",
        letter!('i', Command::EditTicketId),
    ),
    shown(
        &[Place::Ticket],
        "p",
        "épico",
        letter!('p', Command::MoveTicket),
    ),
    shown(
        &[Place::Ticket],
        "s",
        "suíte",
        letter!('s', Command::RunChecks),
    ),
    // NS-108: the last failed suite and the last rejected round. Short: "devolver ao Dev" would
    // take one row more of every terminal in 40 columns.
    shown(
        &[Place::Ticket],
        "b",
        "devolver",
        letter!('b', Command::BackToDevelopment),
    ),
    // NS-96: the suite before a Review, on its node and on the agent of a round.
    shown(&LIVE_AGENT_CHECKS_PLACES, "Enter", "ir ao terminal", ENTER),
    hidden(&STOPPED_AGENT_CHECKS_PLACES, "Enter/→", ENTER),
    hidden(
        &[
            Place::ReviewChecksRunning,
            Place::ReviewChecksWaiting,
            Place::ReviewChecksInterrupted,
        ],
        "Enter/→",
        ENTER,
    ),
    // Cited by the panel itself, and only when the results do not fit.
    hidden(&WAITING_CHECKS_PLACES, "PgUp/PgDn", PANEL_SCROLL),
    hidden(&INTERRUPTED_CHECKS_PLACES, "PgUp/PgDn", PANEL_SCROLL),
    shown(&CHECKS_PLACES, "←", "subir", BACK),
    shown(
        &WAITING_CHECKS_PLACES,
        "g",
        "seguir para o Review",
        letter!('g', Command::FollowReview),
    ),
    shown(
        &WAITING_CHECKS_PLACES,
        "b",
        "devolver ao Dev",
        letter!('b', Command::BackToDevelopment),
    ),
    shown(
        &INTERRUPTED_CHECKS_PLACES,
        "r",
        "recomeçar a suíte",
        letter!('r', Command::RestartChecks),
    ),
    shown(
        &RESUMABLE_AGENT_CHECKS_PLACES,
        "r",
        "retomar",
        letter!('r', Command::ResumeAgent),
    ),
    shown(
        &RUNNING_CHECKS_PLACES,
        "x",
        "cancelar suíte",
        letter!('x', Command::DropChecks),
    ),
    shown(
        &WAITING_CHECKS_PLACES,
        "x",
        "descartar",
        letter!('x', Command::DropChecks),
    ),
    shown(
        &[Place::ReviewChecksInterrupted],
        "x",
        "excluir",
        letter!('x', Command::DropChecks),
    ),
    // The run of a round stays, as cancelled.
    shown(
        &[
            Place::LiveAgentChecksInterrupted,
            Place::StoppedAgentChecksInterrupted,
        ],
        "x",
        "descartar",
        letter!('x', Command::DropChecks),
    ),
    // NS-109: refused on a suite that passed.
    Binding {
        context: Context::Places(&WAITING_CHECKS_PLACES),
        label: "a",
        text: Text::NotPassed("o agente roda"),
        keys: letter!('a', Command::AgentRunsChecks),
    },
    Binding {
        context: Context::Places(&INTERRUPTED_CHECKS_PLACES),
        label: "a",
        text: Text::NotPassed("o agente roda"),
        keys: letter!('a', Command::AgentRunsChecks),
    },
    Binding {
        context: Context::Places(&LIVE_AGENT_CHECKS_PLACES),
        label: "atalho",
        text: Text::Shortcut("alternar"),
        keys: RESERVED,
    },
    // The agents. A live one: `→` goes to the terminal too; `o` is refused.
    shown(&LIVE_AGENT_PLACES, "Enter", "ir ao terminal", ENTER),
    shown(&LIVE_AGENT_PLACES, "←", "subir", BACK),
    shown(
        &LIVE_AGENT_PLACES,
        "x",
        "encerrar",
        letter!('x', Command::EndAgent),
    ),
    hidden(&LIVE_AGENT_PLACES, "o", letter!('o', Command::ArchiveAgent)),
    // One not live: `Enter`/`→` say which key to use (`App::tree_enter`).
    hidden(&NOT_LIVE_AGENT_PLACES, "Enter/→", ENTER),
    shown(
        &STOPPED_AGENT_PLACES,
        "r",
        "retomar",
        letter!('r', Command::ResumeAgent),
    ),
    shown(
        &STOPPED_AGENT_PLACES,
        "o",
        "arquivar",
        letter!('o', Command::ArchiveAgent),
    ),
    shown(
        &[Place::ArchivedAgent],
        "o",
        "desarquivar",
        letter!('o', Command::ArchiveAgent),
    ),
    // The `r` of an archived one and of one of another nick: refused, or resumed when its lock
    // is free (`App::ask_resume`); their `o` and `Delete` likewise.
    hidden(
        &[Place::ArchivedAgent, Place::ElsewhereAgent],
        "r",
        letter!('r', Command::ResumeAgent),
    ),
    hidden(
        &[Place::ElsewhereAgent],
        "o",
        letter!('o', Command::ArchiveAgent),
    ),
    // NS-57: `l` only where it works (`App::jail_toggle`, the rule of `App::place` too).
    shown(
        &JAILED_AGENT_PLACES,
        "l",
        "liberar jail",
        letter!('l', Command::ToggleJail),
    ),
    shown(
        &[Place::LiveAgentReleased],
        "l",
        "prender na jail",
        letter!('l', Command::ToggleJail),
    ),
    // NS-96: a new round of a Review.
    Binding {
        context: Context::Places(&ROUND_PLACES),
        label: "s",
        text: Text::Round("nova rodada"),
        keys: letter!('s', Command::NewRound),
    },
    // NS-108: the ticket of the Review goes back to its Development.
    Binding {
        context: Context::Places(&ROUND_PLACES),
        label: "b",
        text: Text::Round("devolver ao Dev"),
        keys: letter!('b', Command::BackToDevelopment),
    },
    // NS-68, D9: `Delete apagar` after the last action of the node, on every agent it works
    // on (not on one active in another nick: refused).
    shown(&DELETABLE_AGENT_PLACES, "Delete", "apagar", DELETE),
    hidden(&[Place::ElsewhereAgent], "Delete", DELETE),
    Binding {
        context: Context::Places(&LIVE_AGENT_PLACES),
        label: "atalho",
        text: Text::Shortcut("alternar"),
        keys: RESERVED,
    },
    shown(&NOT_LIVE_AGENT_PLACES, "←", "subir", BACK),
    // The settings.
    shown(
        &[Place::Settings],
        "t",
        "trocar atalho",
        letter!('t', Command::CaptureShortcut),
    ),
    shown(
        &[Place::Settings],
        "p",
        "atalho padrão",
        letter!('p', Command::ResetShortcut),
    ),
    shown(
        &[Place::Settings],
        "c",
        "Claude",
        letter!('c', Command::ToggleClaude),
    ),
    shown(
        &[Place::Settings],
        "x",
        "Codex",
        letter!('x', Command::ToggleCodex),
    ),
    shown(
        &[Place::Settings],
        "m",
        "preferido",
        letter!('m', Command::NextPreferredEngine),
    ),
    shown(
        &[Place::Settings],
        "a",
        "auto",
        letter!('a', Command::AutomaticEngines),
    ),
    shown(
        &[Place::Settings],
        "Esc",
        "voltar",
        &[(
            KeyMatch::Code(&[KeyCode::Esc, KeyCode::Left], Mods::Any),
            Command::CloseSettings,
        )],
    ),
    shown(&BRANCH_PLACES, "u", "uso", letter!('u', Command::Usage)),
    shown(&AGENT_PLACES, "u", "uso", letter!('u', Command::Usage)),
    shown(
        &LIVE_AGENT_CHECKS_PLACES,
        "u",
        "uso",
        letter!('u', Command::Usage),
    ),
    shown(
        &STOPPED_AGENT_CHECKS_PLACES,
        "u",
        "uso",
        letter!('u', Command::Usage),
    ),
    // The filters of the tree (`v` as the view of before, which worked without agents too),
    // then `q`.
    Binding {
        context: Context::Places(&TREE_PLACES),
        label: "f",
        text: Text::Filter(Filter::ShowHidden, "esconder ocultos", "mostrar ocultos"),
        keys: letter!('f', Command::ToggleShowHidden),
    },
    // NS-54: the filter of the done tickets and epics, off by default.
    Binding {
        context: Context::Places(&TREE_PLACES),
        label: "d",
        text: Text::Filter(
            Filter::HideDone,
            "mostrar concluídos",
            "esconder concluídos",
        ),
        keys: letter!('d', Command::ToggleHideDone),
    },
    Binding {
        context: Context::Places(&TREE_PLACES),
        label: "v",
        text: Text::Filter(Filter::OnlyActive, "mostrar tudo", "agentes ativos"),
        keys: letter!('v', Command::ToggleOnlyActive),
    },
    // The "Sair (q)" rule of the lists: `q` without modifiers (Ctrl+Q and Alt+Q don't quit).
    shown(
        &LIST_PLACES,
        "q",
        "sair",
        &[(
            KeyMatch::Code(&[KeyCode::Char('q')], Mods::None),
            Command::Quit,
        )],
    ),
];

/// The command of the first row of `query` whose key is `key` (already through
/// `keys::shortcut_key`, NS-43, when it is asked for a place), with the reserved `shortcut` of
/// now; `None` when no row has it.
pub fn command(query: Query, key: &KeyEvent, shortcut: &Shortcut) -> Option<Command> {
    BINDINGS
        .iter()
        .filter(|binding| binding.context.covers(query))
        .flat_map(|binding| binding.keys)
        .find(|(matcher, _)| matcher.matches(key, shortcut))
        .map(|(_, command)| *command)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;
    const CTRL: KeyModifiers = KeyModifiers::CONTROL;
    const ALT: KeyModifiers = KeyModifiers::ALT;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn ch(c: char) -> KeyCode {
        KeyCode::Char(c)
    }

    /// Another shortcut than the default, a function key.
    fn f7() -> Shortcut {
        Shortcut::from_key(&key(KeyCode::F(7), NONE)).unwrap()
    }

    /// Every query: the three contexts and each place.
    fn queries() -> Vec<Query> {
        let mut queries = vec![Query::Always, Query::List, Query::Terminal];
        queries.extend(LIST_PLACES.map(Query::Place));
        queries
    }

    /// The queries of a context.
    fn queries_of(context: Context) -> Vec<Query> {
        queries()
            .into_iter()
            .filter(|query| context.covers(*query))
            .collect()
    }

    /// Keys a `KeyMatch` is for, each with the shortcut to ask with: each code with the
    /// modifier its `Mods` needs (none and Ctrl for `Any`); the default shortcut and another
    /// one; Ctrl+Z and Ctrl+Shift+Z.
    fn examples(matcher: &KeyMatch) -> Vec<(KeyEvent, Shortcut)> {
        let default = Shortcut::DEFAULT;
        match matcher {
            KeyMatch::Code(codes, mods) => {
                let modifiers: &[KeyModifiers] = match mods {
                    Mods::Any => &[NONE, CTRL],
                    Mods::None => &[NONE],
                    Mods::Has(wanted) => std::slice::from_ref(wanted),
                };
                codes
                    .iter()
                    .flat_map(|code| modifiers.iter().map(|m| (key(*code, *m), default)))
                    .collect()
            }
            KeyMatch::Reserved => vec![
                (key(ch('\\'), CTRL), default),
                (key(ch('4'), CTRL), default),
                (key(KeyCode::F(7), NONE), f7()),
            ],
            KeyMatch::Suspend => vec![
                (key(ch('z'), CTRL), default),
                (key(ch('Z'), CTRL | SHIFT), default),
            ],
        }
    }

    /// The criterion of the ticket: each key of the table does its command on each of its places.
    #[test]
    fn each_key_of_the_table_does_its_command_on_its_places() {
        for binding in BINDINGS {
            for query in queries_of(binding.context) {
                for (matcher, expected) in binding.keys {
                    for (event, shortcut) in examples(matcher) {
                        assert_eq!(
                            command(query, &event, &shortcut),
                            Some(*expected),
                            "{query:?} {event:?} ({})",
                            binding.label
                        );
                    }
                }
            }
        }
    }

    /// Whether two `Mods` can take the same modifiers.
    fn mods_overlap(a: Mods, b: Mods) -> bool {
        match (a, b) {
            (Mods::Any, _) | (_, Mods::Any) => true,
            (Mods::None, Mods::None) | (Mods::Has(_), Mods::Has(_)) => true,
            (Mods::None, Mods::Has(m)) | (Mods::Has(m), Mods::None) => m.is_empty(),
        }
    }

    /// Whether some key is taken by both.
    fn overlap(a: &KeyMatch, b: &KeyMatch) -> bool {
        match (a, b) {
            (KeyMatch::Code(x, mx), KeyMatch::Code(y, my)) => {
                x.iter().any(|code| y.contains(code)) && mods_overlap(*mx, *my)
            }
            (KeyMatch::Reserved, KeyMatch::Reserved) | (KeyMatch::Suspend, KeyMatch::Suspend) => {
                true
            }
            (KeyMatch::Suspend, KeyMatch::Code(codes, mods))
            | (KeyMatch::Code(codes, mods), KeyMatch::Suspend) => {
                codes
                    .iter()
                    .any(|code| matches!(code, KeyCode::Char('z' | 'Z')))
                    && (mods.matches(CTRL) || mods.matches(CTRL | SHIFT))
            }
            _ => false,
        }
    }

    /// No key is twice on a place (the order of the table would decide in silence).
    #[test]
    fn no_key_is_twice_on_a_place() {
        for query in queries() {
            let pairs: Vec<(&str, &KeyMatch)> = BINDINGS
                .iter()
                .filter(|binding| binding.context.covers(query))
                .flat_map(|binding| binding.keys.iter().map(|(m, _)| (binding.label, m)))
                .collect();
            for (at, (label, matcher)) in pairs.iter().enumerate() {
                for (other, again) in &pairs[at + 1..] {
                    assert!(
                        !overlap(matcher, again),
                        "{query:?}: {label} {matcher:?} and {other} {again:?}"
                    );
                }
            }
        }
    }

    /// The position of a command in `Command::ALL`. A `match` with no `_`: a new variant doesn't
    /// compile here until it is listed (and then the size of `ALL` is checked).
    fn position(command: Command) -> usize {
        match command {
            Command::ToggleFocus => 0,
            Command::Quit => 1,
            Command::DropSuspend => 2,
            Command::ScrollPageUp => 3,
            Command::ScrollPageDown => 4,
            Command::MoveUp => 5,
            Command::MoveDown => 6,
            Command::TreeEnter => 7,
            Command::TreeBack => 8,
            Command::ToggleShowHidden => 9,
            Command::ToggleHideDone => 10,
            Command::ToggleOnlyActive => 11,
            Command::AddProject => 12,
            Command::OpenSettings => 13,
            Command::NewTicketInProject => 14,
            Command::NewEpic => 15,
            Command::RemoveProject => 16,
            Command::ProjectConfig => 17,
            Command::NewTicketInEpic => 18,
            Command::EditEpicTitle => 19,
            Command::HideOrRestoreEpic => 20,
            Command::CompleteOrReopenEpic => 21,
            Command::OpenEpicAgent => 22,
            Command::EditEpicId => 23,
            Command::EditTicketTitle => 24,
            Command::HideOrRestoreTicket => 25,
            Command::OpenTicketAgent => 26,
            Command::ChooseTicketStage => 27,
            Command::EditTicketId => 28,
            Command::MoveTicket => 29,
            Command::EndAgent => 30,
            Command::ResumeAgent => 31,
            Command::ArchiveAgent => 32,
            Command::ToggleJail => 33,
            Command::DeleteAgent => 34,
            Command::CaptureShortcut => 35,
            Command::ResetShortcut => 36,
            Command::CloseSettings => 37,
            Command::ToggleClaude => 38,
            Command::ToggleCodex => 39,
            Command::NextPreferredEngine => 40,
            Command::AutomaticEngines => 41,
            Command::Usage => 42,
            Command::ProjectReads => 43,
            Command::ProjectInstructions => 44,
            Command::RunChecks => 45,
            Command::NewRound => 46,
            Command::FollowReview => 47,
            Command::BackToDevelopment => 48,
            Command::RestartChecks => 49,
            Command::DropChecks => 50,
            Command::PanelScroll => 51,
            Command::AgentRunsChecks => 52,
        }
    }

    /// The number of variants of `Command` (the last `position` plus one).
    const COMMANDS: usize = 53;

    #[test]
    fn all_has_every_command_once() {
        assert_eq!(Command::ALL.len(), COMMANDS);
        let mut positions: Vec<usize> = Command::ALL.iter().map(|c| position(*c)).collect();
        positions.sort_unstable();
        assert_eq!(positions, (0..COMMANDS).collect::<Vec<_>>());
    }

    /// Every command has a key: none is left without a row.
    #[test]
    fn every_command_is_in_the_table() {
        for command in Command::ALL {
            assert!(
                BINDINGS
                    .iter()
                    .any(|binding| binding.keys.iter().any(|(_, c)| c == command)),
                "{command:?}"
            );
        }
    }

    /// A row on the help has a label; a hidden one has at least one key.
    #[test]
    fn the_rows_have_a_label_and_the_hidden_ones_a_key() {
        for binding in BINDINGS {
            assert!(!binding.label.is_empty(), "{binding:?}");
            if binding.text == Text::Hidden {
                assert!(!binding.keys.is_empty(), "{binding:?}");
            }
        }
    }

    /// The commands of a place, on the help, by their visible rows.
    fn visible_commands(place: Place) -> Vec<Command> {
        BINDINGS
            .iter()
            .filter(|b| b.context.covers(Query::Place(place)) && b.text != Text::Hidden)
            .flat_map(|b| b.keys.iter().map(|(_, c)| *c))
            .collect()
    }

    /// Every place of the tree has ↑/↓, ← and the `f`, `d`, `v`, `q` on its help; the settings
    /// have the `q`.
    #[test]
    fn every_place_of_the_tree_has_the_common_keys() {
        for place in TREE_PLACES {
            let commands = visible_commands(place);
            for common in [
                Command::MoveUp,
                Command::MoveDown,
                Command::TreeBack,
                Command::ToggleShowHidden,
                Command::ToggleHideDone,
                Command::ToggleOnlyActive,
                Command::Quit,
            ] {
                assert!(commands.contains(&common), "{place:?} {common:?}");
            }
        }
        assert!(visible_commands(Place::Settings).contains(&Command::Quit));
    }

    /// The command of `event` on `place`, with the default shortcut.
    fn at(place: Place, event: KeyEvent) -> Option<Command> {
        command(Query::Place(place), &event, &Shortcut::DEFAULT)
    }

    /// The inventory of the code of before the NS-59 (`key_tree`, `key_node`, `key_ticket_node`,
    /// `key_epic_node`, `key_settings`, `key_agent` and the start of `handle_key`): each place,
    /// key and command, and the keys that do nothing there.
    #[test]
    fn the_table_is_the_inventory_of_the_code_of_before() {
        use Command as C;
        // The common keys of the tree, with any modifier but the `q`.
        for place in TREE_PLACES {
            for m in [NONE, CTRL, ALT, SHIFT] {
                for (code, expected) in [
                    (KeyCode::Up, C::MoveUp),
                    (ch('k'), C::MoveUp),
                    (KeyCode::Down, C::MoveDown),
                    (ch('j'), C::MoveDown),
                    (KeyCode::Enter, C::TreeEnter),
                    (KeyCode::Right, C::TreeEnter),
                    (KeyCode::Left, C::TreeBack),
                    (KeyCode::Esc, C::TreeBack),
                    (ch('f'), C::ToggleShowHidden),
                    (ch('d'), C::ToggleHideDone),
                    (ch('v'), C::ToggleOnlyActive),
                ] {
                    assert_eq!(
                        at(place, key(code, m)),
                        Some(expected),
                        "{place:?} {code:?} {m:?}"
                    );
                }
            }
            assert_eq!(at(place, key(ch('q'), NONE)), Some(C::Quit), "{place:?}");
            for m in [CTRL, ALT, SHIFT] {
                assert_eq!(at(place, key(ch('q'), m)), None, "{place:?} q {m:?}");
            }
            // NS-108: on the ticket and on the agents too, which refuse the ones of no Review.
            let back = (WAITING_CHECKS_PLACES.contains(&place)
                || ROUND_PLACES.contains(&place)
                || place == Place::Ticket)
                .then_some(C::BackToDevelopment);
            assert_eq!(at(place, key(ch('b'), NONE)), back, "{place:?}");
            assert_eq!(at(place, key(KeyCode::Tab, NONE)), None, "{place:?}");
        }
        // The keys of each node, with any modifier (as the `match key.code` of before), and
        // `Delete` without one.
        let nodes: &[(Place, &[(char, Command)])] = &[
            (
                Place::Module,
                &[('a', C::AddProject), ('c', C::OpenSettings)],
            ),
            (
                Place::Project,
                &[
                    ('a', C::NewTicketInProject),
                    ('n', C::NewEpic),
                    ('r', C::RemoveProject),
                    // NS-82: the config of the project.
                    ('c', C::ProjectConfig),
                    ('l', C::ProjectReads),
                    // NS-92: the instructions of the project.
                    ('i', C::ProjectInstructions),
                ],
            ),
            (
                Place::Epic,
                &[
                    ('a', C::NewTicketInEpic),
                    ('e', C::EditEpicTitle),
                    ('o', C::HideOrRestoreEpic),
                    ('c', C::CompleteOrReopenEpic),
                    ('g', C::OpenEpicAgent),
                    ('i', C::EditEpicId),
                ],
            ),
            (
                Place::Ticket,
                &[
                    ('e', C::EditTicketTitle),
                    ('o', C::HideOrRestoreTicket),
                    ('g', C::OpenTicketAgent),
                    ('m', C::ChooseTicketStage),
                    ('i', C::EditTicketId),
                    ('p', C::MoveTicket),
                    ('s', C::RunChecks),
                    ('b', C::BackToDevelopment),
                ],
            ),
            (
                Place::LiveAgent,
                &[
                    ('s', C::NewRound),
                    ('b', C::BackToDevelopment),
                    ('x', C::EndAgent),
                    ('o', C::ArchiveAgent),
                ],
            ),
            (
                Place::LiveAgentInJail,
                &[
                    ('s', C::NewRound),
                    ('b', C::BackToDevelopment),
                    ('x', C::EndAgent),
                    ('o', C::ArchiveAgent),
                    ('l', C::ToggleJail),
                ],
            ),
            (
                Place::LiveAgentReleased,
                &[
                    ('s', C::NewRound),
                    ('b', C::BackToDevelopment),
                    ('x', C::EndAgent),
                    ('o', C::ArchiveAgent),
                    ('l', C::ToggleJail),
                ],
            ),
            (
                Place::StoppedAgent,
                &[
                    ('s', C::NewRound),
                    ('b', C::BackToDevelopment),
                    ('r', C::ResumeAgent),
                    ('o', C::ArchiveAgent),
                ],
            ),
            (
                Place::StoppedAgentInJail,
                &[
                    ('s', C::NewRound),
                    ('b', C::BackToDevelopment),
                    ('r', C::ResumeAgent),
                    ('o', C::ArchiveAgent),
                    ('l', C::ToggleJail),
                ],
            ),
            (
                Place::ArchivedAgent,
                &[('r', C::ResumeAgent), ('o', C::ArchiveAgent)],
            ),
            (
                Place::ElsewhereAgent,
                &[('r', C::ResumeAgent), ('o', C::ArchiveAgent)],
            ),
            (Place::ReviewChecksRunning, &[('x', C::DropChecks)]),
            (
                Place::ReviewChecksWaiting,
                &[
                    ('g', C::FollowReview),
                    ('a', C::AgentRunsChecks),
                    ('b', C::BackToDevelopment),
                    ('x', C::DropChecks),
                ],
            ),
            (
                Place::ReviewChecksInterrupted,
                &[
                    ('r', C::RestartChecks),
                    ('a', C::AgentRunsChecks),
                    ('x', C::DropChecks),
                ],
            ),
            (
                Place::LiveAgentChecksInterrupted,
                &[
                    ('r', C::RestartChecks),
                    ('a', C::AgentRunsChecks),
                    ('x', C::DropChecks),
                ],
            ),
            (
                Place::StoppedAgentChecksInterrupted,
                &[
                    ('r', C::RestartChecks),
                    ('a', C::AgentRunsChecks),
                    ('x', C::DropChecks),
                ],
            ),
            (Place::LiveAgentChecksRunning, &[('x', C::DropChecks)]),
            (
                Place::LiveAgentChecksWaiting,
                &[
                    ('g', C::FollowReview),
                    ('a', C::AgentRunsChecks),
                    ('b', C::BackToDevelopment),
                    ('x', C::DropChecks),
                ],
            ),
            (
                Place::StoppedAgentChecksRunning,
                &[('r', C::ResumeAgent), ('x', C::DropChecks)],
            ),
            (
                Place::StoppedAgentChecksWaiting,
                &[
                    ('g', C::FollowReview),
                    ('a', C::AgentRunsChecks),
                    ('b', C::BackToDevelopment),
                    ('r', C::ResumeAgent),
                    ('x', C::DropChecks),
                ],
            ),
        ];
        for (place, letters) in nodes {
            for c in 'a'..='z' {
                if c == 'u'
                    && !matches!(
                        place,
                        Place::Module
                            | Place::ReviewChecksRunning
                            | Place::ReviewChecksWaiting
                            | Place::ReviewChecksInterrupted
                    )
                {
                    for m in [NONE, CTRL, ALT, SHIFT] {
                        assert_eq!(at(*place, key(ch(c), m)), Some(C::Usage));
                    }
                    continue;
                }
                let expected = letters
                    .iter()
                    .find(|(letter, _)| *letter == c)
                    .map(|(_, command)| *command);
                if "jkfdvq".contains(c) {
                    continue;
                }
                for m in [NONE, CTRL, ALT, SHIFT] {
                    assert_eq!(at(*place, key(ch(c), m)), expected, "{place:?} {c} {m:?}");
                }
            }
            let delete = AGENT_PLACES.contains(place).then_some(C::DeleteAgent);
            assert_eq!(at(*place, key(KeyCode::Delete, NONE)), delete, "{place:?}");
            for m in [CTRL, ALT, SHIFT] {
                assert_eq!(at(*place, key(KeyCode::Delete, m)), None, "{place:?} {m:?}");
            }
        }
        // The reserved shortcut is on the help of a live agent (it is taken before, `Always`).
        for place in LIST_PLACES {
            let live =
                LIVE_AGENT_PLACES.contains(&place) || LIVE_AGENT_CHECKS_PLACES.contains(&place);
            let toggles = live.then_some(C::ToggleFocus);
            assert_eq!(at(place, key(ch('\\'), CTRL)), toggles, "{place:?}");
        }
        // The settings.
        for m in [NONE, CTRL, ALT, SHIFT] {
            for (code, expected) in [
                (ch('t'), Some(C::CaptureShortcut)),
                (ch('p'), Some(C::ResetShortcut)),
                (KeyCode::Esc, Some(C::CloseSettings)),
                (KeyCode::Left, Some(C::CloseSettings)),
                (KeyCode::Up, None),
                (KeyCode::Enter, None),
                (ch('f'), None),
                (ch('c'), Some(C::ToggleClaude)),
                (ch('x'), Some(C::ToggleCodex)),
                (ch('m'), Some(C::NextPreferredEngine)),
                (ch('a'), Some(C::AutomaticEngines)),
            ] {
                assert_eq!(
                    at(Place::Settings, key(code, m)),
                    expected,
                    "{code:?} {m:?}"
                );
            }
        }
        assert_eq!(at(Place::Settings, key(ch('q'), NONE)), Some(C::Quit));
        assert_eq!(at(Place::Settings, key(ch('q'), CTRL)), None);
        // The terminal: only the Ctrl+Z, the history and the shortcut.
        let terminal = |event: KeyEvent| command(Query::Terminal, &event, &Shortcut::DEFAULT);
        assert_eq!(terminal(key(ch('z'), CTRL)), Some(C::DropSuspend));
        assert_eq!(terminal(key(ch('Z'), CTRL | SHIFT)), Some(C::DropSuspend));
        assert_eq!(
            terminal(key(ch('z'), CTRL | ALT)),
            None,
            "goes to the program"
        );
        assert_eq!(terminal(key(KeyCode::PageUp, SHIFT)), Some(C::ScrollPageUp));
        assert_eq!(
            terminal(key(KeyCode::PageDown, SHIFT)),
            Some(C::ScrollPageDown)
        );
        assert_eq!(
            terminal(key(KeyCode::PageUp, SHIFT | CTRL)),
            Some(C::ScrollPageUp)
        );
        assert_eq!(terminal(key(KeyCode::PageUp, NONE)), None);
        assert_eq!(terminal(key(ch('c'), CTRL)), None, "goes to the program");
        assert_eq!(terminal(key(ch('q'), NONE)), None);
        assert_eq!(terminal(key(ch('\\'), CTRL)), Some(C::ToggleFocus));
        // The list: the Ctrl+C, with any other modifier too.
        let list = |event: KeyEvent| command(Query::List, &event, &Shortcut::DEFAULT);
        assert_eq!(list(key(ch('c'), CTRL)), Some(C::Quit));
        assert_eq!(list(key(ch('c'), CTRL | ALT)), Some(C::Quit));
        assert_eq!(list(key(ch('c'), NONE)), None);
        assert_eq!(list(key(ch('q'), NONE)), None);
        // Always: the reserved shortcut, the one of now.
        let always =
            |event: KeyEvent, shortcut: Shortcut| command(Query::Always, &event, &shortcut);
        assert_eq!(
            always(key(ch('\\'), CTRL), Shortcut::DEFAULT),
            Some(C::ToggleFocus)
        );
        assert_eq!(
            always(key(ch('4'), CTRL), Shortcut::DEFAULT),
            Some(C::ToggleFocus)
        );
        assert_eq!(always(key(KeyCode::F(7), NONE), f7()), Some(C::ToggleFocus));
        assert_eq!(always(key(ch('\\'), CTRL), f7()), None);
        assert_eq!(always(key(ch('c'), CTRL), Shortcut::DEFAULT), None);
    }

    /// The help is read from the visible rows, in their order (ui.rs proves the whole texts).
    #[test]
    fn the_visible_rows_of_a_live_agent_are_in_the_order_of_its_help() {
        let labels: Vec<&str> = BINDINGS
            .iter()
            .filter(|b| {
                b.context.covers(Query::Place(Place::LiveAgentInJail)) && b.text != Text::Hidden
            })
            .map(|b| b.label)
            .collect();
        assert_eq!(
            labels,
            [
                "↑/↓", "Enter", "←", "x", "l", "s", "b", "Delete", "atalho", "u", "f", "d", "v",
                "q"
            ]
        );
    }

    /// NS-82: `c` on the node of a project is its config (Create, Edit or Update by its state,
    /// `App::open_project_config`), on its help after `r`; no other key of the project is `c`.
    #[test]
    fn c_on_a_project_is_its_config() {
        let at = |c: char| {
            command(
                Query::Place(Place::Project),
                &key(ch(c), NONE),
                &Shortcut::DEFAULT,
            )
        };
        assert_eq!(at('c'), Some(Command::ProjectConfig));
        let labels: Vec<(&str, Text)> = BINDINGS
            .iter()
            .filter(|b| b.context.covers(Query::Place(Place::Project)) && b.text != Text::Hidden)
            .map(|b| (b.label, b.text))
            .collect();
        let at = labels.iter().position(|(l, _)| *l == "c").unwrap();
        assert_eq!(labels[at], ("c", Text::Static("configuração")));
        assert_eq!(labels[at - 1].0, "r");
        // Only on the project: the module (configurações) and the epic (concluir) keep their `c`.
        for place in TREE_PLACES {
            let got = command(Query::Place(place), &key(ch('c'), NONE), &Shortcut::DEFAULT);
            if got == Some(Command::ProjectConfig) {
                assert_eq!(place, Place::Project);
            }
        }
    }

    /// The help of the terminal: the way back is a row; the notes are no key of the nick.
    #[test]
    fn the_terminal_has_one_row_on_its_help_and_the_two_notes() {
        let visible: Vec<&Binding> = BINDINGS
            .iter()
            .filter(|b| b.context == Context::Terminal && b.text != Text::Hidden)
            .collect();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].text, Text::Shortcut("voltar à lista"));
        assert_eq!(
            TERMINAL_NOTES,
            ["Alt+Enter nova linha", "Shift+clique: copiar/colar"]
        );
    }

    /// The keys `handle_key` asks for before the ones of `query` (review NS-59, nit 1): the
    /// reserved shortcut before everything, and the Ctrl+C before the places.
    fn taken_before(query: Query, event: &KeyEvent, shortcut: &Shortcut) -> bool {
        let always = command(Query::Always, event, shortcut).is_some();
        match query {
            Query::Always => false,
            Query::List | Query::Terminal => always,
            Query::Place(_) => always || command(Query::List, event, shortcut).is_some(),
        }
    }

    /// A key of a place or of the terminal is not swallowed by a context asked for before it
    /// (`no_key_is_twice_on_a_place` only sees one query): a row whose every key is taken before
    /// would do nothing, in silence. A row partly taken is listed here on purpose: the `c` of the
    /// module, project, epic and settings takes any modifier (`Mods::Any`), and its Ctrl+C quits, as before
    /// the NS-59. The reserved shortcut of the rows "{atalho} alternar" and "{atalho} voltar à
    /// lista" is the one of `Always` (help only), so it is out.
    #[test]
    fn no_key_of_a_place_is_swallowed_by_a_context_before_it() {
        let mut partly = Vec::new();
        for query in queries() {
            for binding in BINDINGS.iter().filter(|b| b.context.covers(query)) {
                for (matcher, command) in binding.keys {
                    if *matcher == KeyMatch::Reserved {
                        continue;
                    }
                    let examples = examples(matcher);
                    let taken = examples
                        .iter()
                        .filter(|(event, shortcut)| taken_before(query, event, shortcut))
                        .count();
                    assert!(
                        taken < examples.len(),
                        "{query:?}: {} ({command:?}) is never reached",
                        binding.label
                    );
                    if taken > 0 {
                        partly.push((query, *command));
                    }
                }
            }
        }
        assert_eq!(
            partly,
            [
                (Query::Place(Place::Module), Command::OpenSettings),
                (Query::Place(Place::Project), Command::ProjectConfig),
                (Query::Place(Place::Epic), Command::CompleteOrReopenEpic),
                (Query::Place(Place::Settings), Command::ToggleClaude),
            ]
        );
    }

    /// The sets of places written by hand are the ones they say (review NS-59, nit 2).
    #[test]
    fn the_sets_of_places_are_what_they_say() {
        let mut list = TREE_PLACES.to_vec();
        list.push(Place::Settings);
        assert_eq!(LIST_PLACES.to_vec(), list);
        let deletable: Vec<Place> = AGENT_PLACES
            .into_iter()
            .filter(|place| *place != Place::ElsewhereAgent)
            .collect();
        assert_eq!(DELETABLE_AGENT_PLACES.to_vec(), deletable);
        let mut agents = LIVE_AGENT_PLACES.to_vec();
        agents.extend(NOT_LIVE_AGENT_PLACES);
        assert_eq!(agents, AGENT_PLACES.to_vec());
    }
}
