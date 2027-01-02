//! The state of the TUI and its transitions by key, with no terminal I/O: `handle_key` takes a key
//! and returns an `Action`, which the loop (main.rs) carries out. The config of a project is
//! created and edited by the config form (`Dialog::Config`, NS-82: the old bin/nick-init ran by the
//! "Criar configuração" button until then), in the process: the writes are docs.rs's. The
//! navigation is a tree (NS-38, the model in tree.rs): Module > Project > Ticket > Agent, the keys
//! of the selected node and its panel on the right; "Configurações" is the only other screen. The
//! rules of the tickets are in tickets.rs, and none of them touches a file of the project. From a
//! ticket, `g` opens an agent (NS-33) by the flow of the auto_scrum stages (NS-35): the check of
//! the launcher (`Action::CheckAgent`), the menu of the stage types its flags offer, the form of
//! the type (stages.rs; the long text in `$EDITOR`, `Action::EditDescription`), the prompt built by
//! the launcher (`Action::RenderPrompt`; by prompt.rs through the bridge since the NS-78), its
//! preview with the `(s/N)` confirmation, and `Action::OpenAgent`, which the loop hands to
//! `open_agent` with the real `AgentLauncher` (launch.rs). Several agents run at once (NS-34): the
//! tree stays on the left, and the agent selected on it is shown on the right (NS-38); the reserved
//! shortcut (`keys::Shortcut`, kept in the database) toggles the focus between them; with the focus
//! on the terminal every other key goes to the program (`Action::Send`). A stopped agent (NS-39) is
//! resumed in its own conversation by `r` on its node (`Action::CheckResume`: the check, whether
//! claude still keeps the conversation, then `resume_agent`), and archived or unarchived by `o`.
//! The screen texts are in PT-BR, and drawing is ui.rs's job.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

use crate::agents::{self, Agent, AgentState, Engine, Holder, OpenAgent, Owner};
use crate::bindings::{self, Command, Place, Query};
use crate::checks::RunOutcome;
use crate::complexity::{self, Assessment};
use crate::config;
use crate::db::{
    Db, Epic, SETTING_ACTIVE_ENGINES, SETTING_PREFERRED_ENGINE, SETTING_RESERVED_SHORTCUT,
    SETTING_TREE_HIDE_DONE, SETTING_TREE_SHOW_HIDDEN, SessionSwap, StageChangeRow,
};
use crate::deps::Deps;
use crate::docs::{self, Artifacts};
use crate::editor::{EditorOutcome, EditorRunner};
use crate::epics;
use crate::keys::{self, Shortcut, TermModes};
use crate::launch::{
    self, AgentLauncher, HolderKey, Launch, LinkCheck, Precheck, RenderRequest, Rendered,
    SpawnError,
};
use crate::launcher::ProjectConfig;
use crate::marquee::Marquee;
use crate::mascot::{Mascot, Palette, SystemDice};
use crate::modules::ModuleKind;
use crate::paths::{self, printable};
use crate::projects::{self, Availability, Check, Project};
use crate::stages::{self, Input, Rule, StageType};
use crate::suggestion::{self, Suggestion};
use crate::tickets::{self, Ticket, TicketStage};
use crate::tree::{LiveAgent, NodeId, Tree, TreeData, Visible};

mod giveback;
mod suite;

pub use giveback::{GiveBack, Handed, Recipient, RecipientState, StaleChoice};
pub use suite::{CheckNode, Handover, LiveCheck, ReviewChecks, SuiteReader};

/// What the column on the left shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// "Configurações": the reserved shortcut (NS-34), opened by `c` on the module node; the
    /// right panel keeps showing the selected node.
    Settings,
    /// The tree Module > Project > Ticket > Agent (NS-38), with the panel of the selected node
    /// on the right.
    Tree,
}

/// Where the keys go while an agent runs (NS-34): the list on the left or the terminal of the
/// shown agent on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Terminal,
}

/// The buttons of the missing-config alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    CreateConfig,
    Cancel,
}

/// The buttons of the dialog "Instruções do projeto" (NS-92), in the order they show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstructionsButton {
    /// Some file of the skeleton, or the line of the `.gitignore`, is missing.
    CreateMissing,
    /// No ticket of the instructions open: "Criar ticket de migração" or, NS-94, "Criar ticket de
    /// limpeza", by `InstructionsView::ticket_kind`.
    CreateTicket,
    Close,
}

/// What the dialog "Instruções do projeto" shows (NS-92), read when it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionsView {
    pub project: Project,
    pub report: crate::instructions::Report,
    /// The key of the ticket of migration open in the project.
    pub open_ticket: Option<String>,
    /// The kind of `open_ticket` (review of the NS-94, 2: its line says it); `Migration` when
    /// there is none.
    pub open_kind: crate::tickets::InstructionKind,
    pub last: Option<crate::db::InstructionCleanup>,
    /// NS-94, D14: why the cleanup is due (`Row::instructions_alert`), read when it opened.
    pub alert: Option<String>,
    /// NS-94, D13: the consumption of the ticket of the last cleanup, as the panel says it.
    pub consumption: Option<String>,
    pub focus: InstructionsButton,
}

impl InstructionsView {
    /// Only the buttons that make sense in the state (D1, D2): "Criar o que falta" when something
    /// is missing, the button of the ticket when no ticket of the instructions is open (with one,
    /// the dialog shows its ID; NS-94, D10: of migration or of cleanup), and Fechar.
    pub fn buttons(&self) -> Vec<InstructionsButton> {
        let mut buttons = Vec::new();
        if !crate::instructions::missing(&self.report).is_empty() {
            buttons.push(InstructionsButton::CreateMissing);
        }
        if self.open_ticket.is_none() {
            buttons.push(InstructionsButton::CreateTicket);
        }
        buttons.push(InstructionsButton::Close);
        buttons
    }

    /// The kind of the ticket of the button (NS-94, D10): of migration while the check fails and
    /// no cleanup was ever recorded; of cleanup otherwise.
    pub fn ticket_kind(&self) -> crate::tickets::InstructionKind {
        if self.last.is_none() && !crate::instructions::check(&self.report).is_empty() {
            crate::tickets::InstructionKind::Migration
        } else {
            crate::tickets::InstructionKind::Cleanup
        }
    }
}

/// What the dialog "Novo ticket" creates (NS-40): a ticket, in an epic or not (`a` on the node of
/// the project or of the epic), or an epic (`n` on the node of the project). The same two fields
/// and the same typing for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewItem {
    Ticket { epic_id: Option<i64> },
    Epic,
}

/// The fields of the new ticket dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketField {
    Title,
    JiraId,
}

/// What the config form does on Salvar (NS-82).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigMode {
    /// A project with no nick.conf: the defaults, and Salvar creates the tree and the file
    /// (`docs::create_config`).
    Create,
    /// A nick.conf with every key: the values of now, and Salvar writes only the fields changed.
    Edit,
    /// The Edit of a nick.conf without some key of the registry: Salvar always appends them.
    Update,
}

/// The config form of a project (NS-82): a field per key of `config::NICK_KEYS`, in its order,
/// then `[ Salvar ]` and `[ Cancelar ]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigForm {
    /// The project: the canonical path of `projects::check` (the button of the alert) or the one
    /// of the registry (the key on its node).
    pub dir: PathBuf,
    /// The project registered; None when Salvar registers it (the button of the alert).
    pub project_id: Option<i64>,
    pub mode: ConfigMode,
    /// The value of each field, as typed (a toggle is "true" or "false").
    pub values: Vec<String>,
    /// The values the form opened with: a field is changed when it differs.
    pub initial: Vec<String>,
    /// The keys missing from the file (`ConfigMode::Update`), shown in yellow (NS-103).
    pub missing: Vec<&'static str>,
    /// The bytes of the file when the form opened (Edit and Update): Salvar refuses a file that
    /// changed meanwhile.
    pub expected: Vec<u8>,
    /// The field in focus (`0..len`), `len` for Salvar and `len + 1` for Cancelar.
    pub focus: usize,
    /// Why the last Salvar wrote nothing (a refused answer, a failure).
    pub note: Option<String>,
}

impl ConfigForm {
    /// A form of `mode` for `dir` with `values` (one per key).
    pub fn new(
        dir: PathBuf,
        project_id: Option<i64>,
        mode: ConfigMode,
        values: Vec<String>,
        missing: Vec<&'static str>,
        expected: Vec<u8>,
    ) -> ConfigForm {
        ConfigForm {
            dir,
            project_id,
            mode,
            initial: values.clone(),
            values,
            missing,
            expected,
            focus: 0,
            note: None,
        }
    }

    /// Salvar.
    pub fn save_index(&self) -> usize {
        config::NICK_KEYS.len()
    }

    /// The key of the field in focus (None on a button).
    pub fn focused_key(&self) -> Option<&'static config::Key> {
        config::NICK_KEYS.get(self.focus)
    }
}

/// The value a field shows for the value of a key in the file (NS-82): a text as it is; a toggle
/// as its effective value ("true" only with "true", or with anything but "false" in the
/// TDD_ENABLED, which is on by default), so `""` or an invalid one is never marked changed.
fn field_value(key: &config::Key, value: Option<&[u8]>) -> String {
    let Some(value) = value else {
        return key.default.to_string();
    };
    if !config::is_toggle(key.name) {
        return String::from_utf8_lossy(value).into_owned();
    }
    let on = match value {
        b"true" => true,
        b"false" => false,
        _ => key.default == "true",
    };
    on.to_string()
}

/// A dialog over the list. While one is open, `q` does not quit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// NS-107, D10: other projects of the module and whether this project can read each one.
    ProjectReads {
        project: Project,
        choices: Vec<(Project, bool)>,
        index: usize,
    },
    /// NS-107, D10: red confirmation before granting access to another project and its secrets.
    ConfirmProjectRead { project: Project, other: Project },
    /// NS-92, D1: the state of the instructions of a project and its buttons (`i` on the project,
    /// and right after its config is created).
    ProjectInstructions(Box<InstructionsView>),
    /// NS-92, D1: the `(s/N)` of "Criar o que falta", with exactly what will be created
    /// (`labels`, one per item).
    ConfirmAdoptInstructions {
        project: Project,
        items: Vec<crate::instructions::Item>,
        labels: Vec<String>,
    },
    /// NS-92, D2: the `(s/N)` of "Criar ticket de migração".
    ConfirmMigrationTicket {
        project: Project,
        kind: crate::tickets::InstructionKind,
    },
    /// Consumption of the selected node, scrolled by wrapped lines.
    Usage { scroll: usize },
    /// The text field of a new project's path.
    AddPath { input: String },
    /// The directory has no `.nick/nick.conf` (plan D6). Until the NS-82 it had the note of why
    /// the last run of bin/nick-init did not register it; the form has its own now.
    NeedsConfig { dir: PathBuf, focus: Button },
    /// The config form of a project (NS-82).
    Config(Box<ConfigForm>),
    /// The `(s/N)` confirmation of a removal, with how many tickets and agent records go with
    /// the project, and how many of its agents this nick runs (they are ended first, NS-38).
    /// Since the NS-40 also how many epics go with it.
    ConfirmRemove {
        project: Project,
        tickets: i64,
        agents: i64,
        live: i64,
        epics: i64,
    },
    /// A new ticket of the project `project_id` (the node where `a` opened it, review of the
    /// NS-38, P5): the title (required) and the Jira ID (optional; empty generates a
    /// provisional one). Since the NS-40 `item` says whether it is a ticket (and in which epic)
    /// or an epic.
    NewTicket {
        project_id: i64,
        item: NewItem,
        title: String,
        jira_id: String,
        focus: TicketField,
    },
    /// The title of a ticket (its ID is not editable).
    EditTitle { ticket: Ticket, input: String },
    /// The `(s/N)` confirmation of hiding a ticket.
    ConfirmHide { ticket: Ticket },
    /// The title of an epic (NS-40).
    EditEpicTitle { epic: Epic, input: String },
    /// The `(s/N)` confirmation of hiding an epic and its branch of `tickets` tickets (NS-40).
    ConfirmHideEpic { epic: Epic, tickets: usize },
    /// "Editar ID" of an epic (NS-40), starting with the current one.
    EditEpicId { epic: Epic, input: String },
    /// The `(s/N)` confirmation of the new ID of an epic; `moves` when its folder exists now.
    ConfirmEditEpicId {
        epic: Epic,
        new: String,
        moves: bool,
    },
    /// "Mover ticket" (`p`, NS-40): `Sem épico` (None) and the visible epics of its project,
    /// `index` selected.
    MoveTicket {
        ticket: Ticket,
        choices: Vec<Option<Epic>>,
        index: usize,
    },
    /// All types available for the ticket or epic (`holder`). The selected role is at
    /// `index` in `stages::roles(&types)`.
    ChooseRole {
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        types: Vec<StageType>,
        index: usize,
    },
    /// Types of one role for the ticket or epic (`holder`), with `types[index]` selected.
    /// `back: Some(i)` restores role i on Esc. A lost conversation has no role menu (`None`).
    ChooseType {
        back: Option<usize>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        types: Vec<StageType>,
        index: usize,
    },
    /// NS-70 (decision P2 of the plan): after the type `kind`, the engine of the agent, among
    /// active `engines` (`index` selected). `codex_dir`: the project has a
    /// `.codex/` folder; `sibling`: the ticket or the epic already has an agent of the stage of
    /// `kind`, of any engine and state. Both read when the step opens (the ui reads no disk),
    /// for its warnings.
    ChooseEngine {
        engines: Vec<Engine>,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        index: usize,
        codex_dir: bool,
        sibling: bool,
    },
    /// NS-91: after `Sessão nova`, the draw among the default and the `candidates` (the variants
    /// in test for the stage and the engine, by name). `drawn` 0 is the default, `n` the
    /// candidate `n - 1`; `index` 0 uses the drawn one, 1 refuses it. Enter opens `form` with the
    /// choice, Esc closes without recording anything.
    VariantDraw {
        form: Box<Dialog>,
        candidates: Vec<crate::variants::Variant>,
        drawn: usize,
        index: usize,
    },
    /// NS-62: after the type `kind` (NS-70: and the `engine`), the session of the agent: `Sessão
    /// nova` (index 0, the default: the form, as before) or `Vincular sessão existente` (index 1:
    /// the ID field for a session opened out of the nick).
    ChooseSession {
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        engine: Engine,
        index: usize,
    },
    /// NS-62: the id of the session to link (`input`, one line); a refusal stays on the
    /// bar with the field open (the mold of `EditId`).
    LinkSession {
        engine: Engine,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        input: String,
    },
    /// NS-62, D8: the `(s/N)` confirmation of linking `session` (its chain goes to `latest`) whose
    /// file changed `age` seconds ago, less than `LINK_RECENT_SECS`: it may be open in the engine
    /// out of the nick.
    ConfirmLinkInUse {
        engine: Engine,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        session: String,
        latest: String,
        age: u64,
    },
    /// The form of `kind`: one value per field (stages.rs), `focus` the field being answered.
    /// NS-70: `engine`, the one of the step Motor, carried to the opening.
    StageForm {
        variant: crate::variants::Choice,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        engine: Engine,
        values: Vec<String>,
        focus: usize,
        /// Dev and Review (NS-36): the plan field is empty, the ID is valid and
        /// `.nick/docs/<ID>/plan.md` does not exist, computed at the opening and at each key
        /// (the ui reads no disk). Only a warning: it blocks nothing.
        plan_missing: bool,
    },
    /// The prompt bash built, before the launch: the `(s/N)` confirmation, with the prompt
    /// scrolled `scroll` lines down.
    ConfirmPrompt {
        variant: crate::variants::Choice,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        engine: Engine,
        rendered: Rendered,
        scroll: usize,
    },
    /// NS-96: whether to run the `suite` before the Review of `form` (0, the default) or open it
    /// without the suite, which the agent runs (1).
    AskChecks {
        form: Box<Dialog>,
        suite: crate::checks::Suite,
        index: usize,
    },
    /// NS-96: the `(s/N)` of resuming the stopped Review `agent` with the result of the `run`, or
    /// asking it to run the suite (NS-109).
    ConfirmResumeChecks {
        run: i64,
        agent: i64,
        handover: Handover,
        name: String,
    },
    /// NS-96: the `(s/N)` of cancelling the suite of the ticket `key` (`running`) or discarding
    /// its result; `round` when it is of an agent, which stays as it is.
    ConfirmDropChecks {
        run: i64,
        key: String,
        running: bool,
        round: bool,
    },
    /// NS-108: the `(s/N)` of giving back a round older than the last request to the Review.
    ConfirmStaleGiveBack {
        view: Box<GiveBack>,
        choice: StaleChoice,
    },
    /// The selected Development, or the new one after the list.
    GiveBack { view: Box<GiveBack>, index: usize },
    /// Why no agent was opened (the launcher is missing, or its check failed).
    AgentError { message: String },
    /// The `(s/N)` confirmation of ending the agent `id` (`x` on its node, NS-38).
    ConfirmEndAgent { id: i64, name: String },
    /// The `(s/N)` confirmation of releasing the agent `id` from the jail (`release`) or jailing
    /// it again (`l` on its node, NS-57): it restarts in the same conversation, out of the jail
    /// or back in the jail of the project, until it closes.
    ConfirmJailToggle {
        id: i64,
        name: String,
        release: bool,
    },
    /// The conversation of `agent` is no longer in claude (NS-39): nothing was opened. `a`
    /// archives it (the dialog is the question), `n` opens the menu of a new agent of its stage
    /// for its ticket or epic (`holder`) with the `precheck` of the resume, Esc closes it.
    ConversationLost {
        project: PathBuf,
        agent: Agent,
        holder: Holder,
        precheck: Precheck,
    },
    /// The `(s/N)` confirmation of archiving a stopped agent (`o` on its node, NS-39).
    ConfirmArchive { agent: Agent },
    /// The first `(s/N)` of deleting `agent` from the nick (`Delete` on its node, NS-68); `live`
    /// when it runs in this nick (only for the warning that it is ended first).
    ConfirmDeleteAgent { agent: Agent, live: bool },
    /// The second `(s/N)` of deleting `agent` (NS-68): its `s` deletes it, by the state of now.
    ConfirmDeleteAgentAgain { agent: Agent, live: bool },
    /// The `(s/N)` confirmation of quitting with agents running (they are all ended).
    ConfirmQuit,
    /// The capture of a new reserved shortcut: `first` is the key pressed once, which must be
    /// pressed again to be saved.
    CaptureShortcut { first: Option<Shortcut> },
    /// "Mudar etapa" (NS-36): the stages of `TicketStage::ALL`, `index` selected.
    ChooseTicketStage { ticket: Ticket, index: usize },
    /// The reason of rejecting the ticket (NS-61, D4), between "Mudar etapa" and the
    /// confirmation: a refusal stays on the bar with the field open (the mold of `EditId`).
    RejectReason { ticket: Ticket, input: String },
    /// The `(s/N)` confirmation of changing the stage of the ticket to `to`; to Rejeitado (NS-61),
    /// with the `reason` (trimmed) and the `live` agents of the ticket in this nick (id and name),
    /// which the rejection ends.
    ConfirmStageChange {
        ticket: Ticket,
        to: TicketStage,
        reason: Option<String>,
        live: Vec<(i64, String)>,
    },
    /// "Editar ID" (NS-36): the new ID, starting with the current one.
    EditId { ticket: Ticket, input: String },
    /// The `(s/N)` confirmation of the new ID; `moves` when `.nick/docs/<old>/` exists now.
    ConfirmEditId {
        ticket: Ticket,
        new: String,
        moves: bool,
    },
}

impl Dialog {
    /// Whether the dialog has a text field, which gets the keys as they were typed: the others
    /// get them through `keys::shortcut_key`, where a capital letter is the small one (NS-43).
    /// No `_`: a new dialog must say whether it takes text.
    pub fn takes_text(&self) -> bool {
        match self {
            Dialog::AddPath { .. }
            | Dialog::Config(_)
            | Dialog::NewTicket { .. }
            | Dialog::EditTitle { .. }
            | Dialog::EditEpicTitle { .. }
            | Dialog::EditEpicId { .. }
            | Dialog::EditId { .. }
            | Dialog::RejectReason { .. }
            | Dialog::LinkSession { .. }
            | Dialog::StageForm { .. } => true,
            Dialog::NeedsConfig { .. }
            | Dialog::ConfirmRemove { .. }
            | Dialog::ConfirmHide { .. }
            | Dialog::ConfirmHideEpic { .. }
            | Dialog::ConfirmEditEpicId { .. }
            | Dialog::ProjectReads { .. }
            | Dialog::MoveTicket { .. }
            | Dialog::ChooseRole { .. }
            | Dialog::ChooseType { .. }
            | Dialog::ChooseEngine { .. }
            | Dialog::VariantDraw { .. }
            | Dialog::ChooseSession { .. }
            | Dialog::ConfirmLinkInUse { .. }
            | Dialog::Usage { .. }
            | Dialog::ConfirmPrompt { .. }
            | Dialog::AgentError { .. }
            | Dialog::ConfirmEndAgent { .. }
            | Dialog::ConfirmProjectRead { .. }
            | Dialog::ProjectInstructions(_)
            | Dialog::ConfirmAdoptInstructions { .. }
            | Dialog::ConfirmMigrationTicket { .. }
            | Dialog::ConfirmJailToggle { .. }
            | Dialog::ConversationLost { .. }
            | Dialog::ConfirmArchive { .. }
            | Dialog::AskChecks { .. }
            | Dialog::ConfirmResumeChecks { .. }
            | Dialog::ConfirmDropChecks { .. }
            | Dialog::GiveBack { .. }
            | Dialog::ConfirmStaleGiveBack { .. }
            | Dialog::ConfirmDeleteAgent { .. }
            | Dialog::ConfirmDeleteAgentAgain { .. }
            | Dialog::ConfirmQuit
            | Dialog::ChooseTicketStage { .. }
            | Dialog::ConfirmStageChange { .. }
            | Dialog::ConfirmEditId { .. } => false,
            // Taken by `App::handle_key` before the shortcuts: it never gets here.
            Dialog::CaptureShortcut { .. } => false,
        }
    }

    /// The one-line text field in focus, the one a paste goes into (NS-67, D2): the field of
    /// the dialogs of one field, the focused one of the new ticket (as `key_new_ticket`) and of
    /// the form, only when it is a line (`Input::Line`: an editor field is not typed into).
    /// `None` for every other dialog. No `_`: a new dialog must decide.
    pub fn text_field_mut(&mut self) -> Option<&mut String> {
        match self {
            Dialog::AddPath { input }
            | Dialog::EditTitle { input, .. }
            | Dialog::EditEpicTitle { input, .. }
            | Dialog::EditEpicId { input, .. }
            | Dialog::EditId { input, .. }
            | Dialog::RejectReason { input, .. }
            | Dialog::LinkSession { input, .. } => Some(input),
            Dialog::NewTicket {
                title,
                jira_id,
                focus,
                ..
            } => Some(match focus {
                TicketField::Title => title,
                TicketField::JiraId => jira_id,
            }),
            Dialog::Config(form) => {
                let key = form.focused_key()?;
                if config::is_toggle(key.name) {
                    return None;
                }
                form.values.get_mut(form.focus)
            }
            Dialog::StageForm {
                kind,
                values,
                focus,
                ..
            } => kind
                .fields()
                .get(*focus)
                .filter(|field| field.input == Input::Line)
                .and_then(|_| values.get_mut(*focus)),
            Dialog::NeedsConfig { .. }
            | Dialog::ConfirmRemove { .. }
            | Dialog::ConfirmHide { .. }
            | Dialog::ConfirmHideEpic { .. }
            | Dialog::ConfirmEditEpicId { .. }
            | Dialog::ProjectReads { .. }
            | Dialog::MoveTicket { .. }
            | Dialog::ChooseRole { .. }
            | Dialog::ChooseType { .. }
            | Dialog::ChooseEngine { .. }
            | Dialog::VariantDraw { .. }
            | Dialog::ChooseSession { .. }
            | Dialog::ConfirmLinkInUse { .. }
            | Dialog::Usage { .. }
            | Dialog::ConfirmPrompt { .. }
            | Dialog::AgentError { .. }
            | Dialog::ConfirmEndAgent { .. }
            | Dialog::ConfirmProjectRead { .. }
            | Dialog::ProjectInstructions(_)
            | Dialog::ConfirmAdoptInstructions { .. }
            | Dialog::ConfirmMigrationTicket { .. }
            | Dialog::ConfirmJailToggle { .. }
            | Dialog::ConversationLost { .. }
            | Dialog::ConfirmArchive { .. }
            | Dialog::AskChecks { .. }
            | Dialog::ConfirmResumeChecks { .. }
            | Dialog::ConfirmDropChecks { .. }
            | Dialog::GiveBack { .. }
            | Dialog::ConfirmStaleGiveBack { .. }
            | Dialog::ConfirmDeleteAgent { .. }
            | Dialog::ConfirmDeleteAgentAgain { .. }
            | Dialog::ConfirmQuit
            | Dialog::CaptureShortcut { .. }
            | Dialog::ChooseTicketStage { .. }
            | Dialog::ConfirmStageChange { .. }
            | Dialog::ConfirmEditId { .. } => None,
        }
    }

    /// Whether the action the dialog confirms has no way back (NS-46): its border is red
    /// (`ui::IRREVERSIBLE_COLOR`). Exhaustive, without `_`: a new dialog must decide.
    pub fn irreversible(&self) -> bool {
        match self {
            // Deletes the project from the database with its tickets, epics, agents and history.
            Dialog::ConfirmRemove { .. } => true,
            // Deletes the row of the agent from the database (NS-68): it can't be resumed by the
            // nick any more (its conversation stays in claude).
            Dialog::ConfirmDeleteAgent { .. } | Dialog::ConfirmDeleteAgentAgain { .. } => true,
            // Hiding, archiving, editing an ID, ending an agent (resumable, NS-39), rejecting a
            // ticket (it leaves Rejeitado by `m`, and its ended agents resume then: NS-61),
            // releasing or jailing an agent (NS-57: red by `touches_jail`), linking a session
            // (NS-62: a new agent, which is archived like any other), dropping a suite (NS-96: it
            // runs again) and quitting have a way
            // back; the others are forms, choices and alerts.
            Dialog::AddPath { .. }
            | Dialog::NeedsConfig { .. }
            | Dialog::Config(_)
            | Dialog::NewTicket { .. }
            | Dialog::EditTitle { .. }
            | Dialog::ConfirmHide { .. }
            | Dialog::EditEpicTitle { .. }
            | Dialog::ConfirmHideEpic { .. }
            | Dialog::EditEpicId { .. }
            | Dialog::ConfirmEditEpicId { .. }
            | Dialog::ProjectReads { .. }
            | Dialog::MoveTicket { .. }
            | Dialog::ChooseRole { .. }
            | Dialog::ChooseType { .. }
            | Dialog::ChooseEngine { .. }
            | Dialog::VariantDraw { .. }
            | Dialog::ChooseSession { .. }
            | Dialog::LinkSession { .. }
            | Dialog::ConfirmLinkInUse { .. }
            | Dialog::StageForm { .. }
            | Dialog::Usage { .. }
            | Dialog::ConfirmPrompt { .. }
            | Dialog::AgentError { .. }
            | Dialog::ConfirmEndAgent { .. }
            | Dialog::ConfirmProjectRead { .. }
            | Dialog::ProjectInstructions(_)
            | Dialog::ConfirmAdoptInstructions { .. }
            | Dialog::ConfirmMigrationTicket { .. }
            | Dialog::ConfirmJailToggle { .. }
            | Dialog::ConversationLost { .. }
            | Dialog::ConfirmArchive { .. }
            | Dialog::AskChecks { .. }
            | Dialog::ConfirmResumeChecks { .. }
            | Dialog::ConfirmDropChecks { .. }
            | Dialog::GiveBack { .. }
            | Dialog::ConfirmStaleGiveBack { .. }
            | Dialog::ConfirmQuit
            | Dialog::CaptureShortcut { .. }
            | Dialog::ChooseTicketStage { .. }
            | Dialog::RejectReason { .. }
            | Dialog::ConfirmStageChange { .. }
            | Dialog::EditId { .. }
            | Dialog::ConfirmEditId { .. } => false,
        }
    }

    /// Whether the action the dialog confirms changes the jail of an agent (NS-57, D4): its
    /// border is red too (`ui::IRREVERSIBLE_COLOR`), though it has a way back, so the operator
    /// never takes a release for a common confirmation. Exhaustive, without `_`: a new dialog
    /// must decide.
    pub fn touches_jail(&self) -> bool {
        match self {
            Dialog::ConfirmProjectRead { .. } | Dialog::ConfirmJailToggle { .. } => true,
            Dialog::ProjectInstructions(_)
            | Dialog::ConfirmAdoptInstructions { .. }
            | Dialog::ConfirmMigrationTicket { .. }
            | Dialog::AddPath { .. }
            | Dialog::NeedsConfig { .. }
            | Dialog::Config(_)
            | Dialog::ConfirmRemove { .. }
            | Dialog::NewTicket { .. }
            | Dialog::EditTitle { .. }
            | Dialog::ConfirmHide { .. }
            | Dialog::EditEpicTitle { .. }
            | Dialog::ConfirmHideEpic { .. }
            | Dialog::EditEpicId { .. }
            | Dialog::ConfirmEditEpicId { .. }
            | Dialog::ProjectReads { .. }
            | Dialog::MoveTicket { .. }
            | Dialog::ChooseRole { .. }
            | Dialog::ChooseType { .. }
            | Dialog::ChooseEngine { .. }
            | Dialog::VariantDraw { .. }
            | Dialog::ChooseSession { .. }
            | Dialog::LinkSession { .. }
            | Dialog::ConfirmLinkInUse { .. }
            | Dialog::StageForm { .. }
            | Dialog::Usage { .. }
            | Dialog::ConfirmPrompt { .. }
            | Dialog::AgentError { .. }
            | Dialog::ConfirmEndAgent { .. }
            | Dialog::ConversationLost { .. }
            | Dialog::ConfirmArchive { .. }
            | Dialog::AskChecks { .. }
            | Dialog::ConfirmResumeChecks { .. }
            | Dialog::ConfirmDropChecks { .. }
            | Dialog::GiveBack { .. }
            | Dialog::ConfirmStaleGiveBack { .. }
            | Dialog::ConfirmDeleteAgent { .. }
            | Dialog::ConfirmDeleteAgentAgain { .. }
            | Dialog::ConfirmQuit
            | Dialog::CaptureShortcut { .. }
            | Dialog::ChooseTicketStage { .. }
            | Dialog::RejectReason { .. }
            | Dialog::ConfirmStageChange { .. }
            | Dialog::EditId { .. }
            | Dialog::ConfirmEditId { .. } => false,
        }
    }
}

/// The jail of a resume (NS-57): the one of the config of now (`r`), off for this opening (the
/// operator released the agent with `l`: `--no-jail`), or back in the jail of the config after
/// a release (`l` again). Only the launcher's argv differs between `Off` and the other two; the
/// three differ in the message of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeJail {
    AsConfig,
    Off,
    BackIn,
}

/// The fields of the step Motor (`Dialog::ChooseEngine`, NS-70), for its key handler.
struct ChooseEngineStep {
    engines: Vec<Engine>,
    suggestion: Option<Suggestion>,
    project: PathBuf,
    holder: Holder,
    precheck: Precheck,
    kind: StageType,
    index: usize,
    codex_dir: bool,
    sibling: bool,
}

/// What the form and the preview of a new agent carry from the steps before (NS-70: the engine
/// joined them), for their key handlers.
#[derive(Clone)]
struct FormOf {
    variant: crate::variants::Choice,
    suggestion: Option<Suggestion>,
    project: PathBuf,
    holder: Holder,
    precheck: Precheck,
    kind: StageType,
    engine: Engine,
}

/// How `App::open_agent` opens a new agent (NS-62, D9): the one function that opens a new agent,
/// so the advance of the stage (NS-45) has a single call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening<'a> {
    /// The flow of the NS-35: the type and the prompt confirmed on the preview, in a new session.
    /// NS-70: of the `engine` of the step Motor.
    Prompt {
        variant: &'a crate::variants::Choice,
        suggestion: Option<&'a Suggestion>,
        kind: StageType,
        engine: Engine,
        log: &'a Path,
        /// NS-96: what this Review gets of the suite.
        checks: Option<ReviewChecks>,
    },
    /// NS-62: the stage of the type chosen, the session pasted (the `session_id`, the key of the
    /// lock) and the last session of its chain (`--link-check`), opened by the resume.
    Linked {
        engine: Engine,
        suggestion: Option<&'a Suggestion>,
        stage: agents::Stage,
        session: &'a str,
        latest: &'a str,
    },
}

/// NS-62, D8: a conversation whose file changed less than this many seconds ago may be open in a
/// claude out of the nick, so the link asks first (`Dialog::ConfirmLinkInUse`).
pub const LINK_RECENT_SECS: u64 = 120;

/// NS-62, D11: the refusal of an id pasted to link that is not a lowercase UUID.
pub const INVALID_LINK_ID_MESSAGE: &str =
    "O ID da sessão não é um UUID válido (ex: 1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e).";

/// What the loop must do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    /// Check the launcher before the menu of the types (`g` on a ticket or an epic); the loop
    /// calls `check_agent`.
    CheckAgent {
        project: PathBuf,
        holder: Holder,
    },
    /// Open the editor on the focused field of the form; the loop calls `edit_description`.
    EditDescription,
    /// Build the prompt of the form (its answers passed the rules); the loop calls
    /// `render_prompt`.
    RenderPrompt,
    /// Open an agent of `kind` for the ticket or the epic `holder`, with the cwd at `project` (the
    /// path in the database) and the prompt of `log` (confirmed on the preview); the loop calls
    /// `open_agent`.
    OpenAgent {
        variant: crate::variants::Choice,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        kind: StageType,
        /// NS-70: the engine of the step Motor.
        engine: Engine,
        log: PathBuf,
        precheck: Precheck,
        /// NS-96: what this Review gets of the suite.
        checks: Option<ReviewChecks>,
    },
    /// NS-62: check, by the launcher, the `session` pasted to link
    /// to a new agent of the stage of `kind` for `holder`; the loop calls `check_link`.
    CheckLink {
        engine: Engine,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        kind: StageType,
        session: String,
        precheck: Precheck,
    },
    /// NS-62: open the agent linked to `session` (its chain goes to `latest`), confirmed on the
    /// warning of a recent conversation; the loop calls `open_agent` with `Opening::Linked`.
    OpenLinked {
        engine: Engine,
        suggestion: Option<Suggestion>,
        project: PathBuf,
        holder: Holder,
        kind: StageType,
        session: String,
        latest: String,
        precheck: Precheck,
    },
    /// Write these bytes to the agent's terminal.
    Send(Vec<u8>),
    /// Scroll the agent's history one page up (into the history) or down.
    ScrollPageUp,
    ScrollPageDown,
    /// Scroll the agent's history by lines (positive: up, into the history).
    ScrollLines(i32),
    /// End the agent with this id (confirmed on its node): the loop terminates its
    /// session and calls `agent_ended_by_operator`.
    EndAgent(i64),
    /// Delete the live agent with this id (confirmed twice on its node, NS-68): the loop
    /// terminates its session as for `EndAgent` and calls `delete_agent_after_end`.
    DeleteAgent(i64),
    /// Release the live agent `id` from the jail (`release`) or jail it again (confirmed on its
    /// node, NS-57): the loop terminates its session as for `EndAgent`, calls
    /// `agent_stopped_for_jail` and carries out the `CheckResume` it gives.
    ToggleJail {
        id: i64,
        release: bool,
    },
    /// Discover the session of a live Codex agent before asking to restart it.
    CheckJailToggle(i64),
    /// Quit, ending every agent (confirmed): the loop terminates every session and calls
    /// `end_all_records`.
    QuitEndingAgents,
    /// Remove `project`, whose live `agents` this nick runs (confirmed, NS-38): the loop
    /// terminates their sessions and calls `remove_project_ending_agents`.
    RemoveProject {
        project: Project,
        agents: Vec<i64>,
    },
    /// Resume the stopped `agent`, with the cwd at `project` (`r` on its node, NS-39), with the
    /// `jail` of the resume (NS-57: released or jailed again by `l`): the loop calls
    /// `check_resume`.
    CheckResume {
        project: PathBuf,
        agent: Agent,
        jail: ResumeJail,
    },
    /// NS-96: the Review confirmed before the suite of `run` opens with its result, or with the
    /// request to run it (NS-109): the loop calls `open_review`. `front`: the operator asked for it
    /// now, and it takes the focus.
    OpenReview {
        run: i64,
        handover: Handover,
        front: bool,
    },
    /// NS-96: paste `text`, the message of `run`, in the terminal of the live `agent`, with no
    /// Enter: the loop writes it and calls `round_pasted`.
    PasteChecks {
        run: i64,
        agent: i64,
        text: String,
        handover: Handover,
        front: bool,
    },
    /// NS-108: paste `text`, what goes back, in the terminal of the live agent of `handed`, with no
    /// Enter: the loop writes it and calls `give_back_pasted`.
    PasteGiveBack {
        handed: Handed,
        text: String,
    },
    /// The ticket was rejected (its stage already written, NS-61, D6) and these live `agents` of it
    /// run in this nick: the loop terminates their sessions and calls `end_agents_of_rejected`
    /// with the `message` of the change.
    EndRejectedAgents {
        agents: Vec<i64>,
        message: String,
    },
}

/// The status when the terminal of an agent drops a Ctrl+Z (NS-44). Short on purpose: it fits
/// one row of the status bar, so it doesn't change the height of the panel (a second row would
/// resize every PTY, NS-34).
const CTRL_Z_IGNORED: &str = "O Ctrl+Z não tem efeito dentro do nick.";

/// Lines scrolled by one step of the mouse wheel, when the wheel scrolls the history.
pub const WHEEL_LINES: i32 = 3;

/// What the agent's program asked of its terminal, read from its screen by the loop before each
/// input event: how keys, pastes and the mouse are encoded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentTerm {
    pub modes: TermModes,
    pub bracketed_paste: bool,
    pub mouse_mode: MouseProtocolMode,
    pub mouse_encoding: MouseProtocolEncoding,
}

/// An agent being run: its record (the active row and the lock) and what the screen shows.
#[derive(Debug)]
pub struct RunningAgent {
    record: OpenAgent,
    /// The `id` of its row: its events and its session in the loop carry it.
    pub id: i64,
    /// The `claude --name`.
    pub name: String,
    /// The name of its project.
    pub project: String,
    /// Where it is in the tree (NS-38): its ticket or epic (NS-40) and their project.
    pub owner: Owner,
    pub project_id: i64,
    /// Whether it runs in the jail: the effective one (NS-57), the `jail=` of the check unless the
    /// operator released it (`l`), the one the header, the tree and the marquee show. Only in
    /// memory: every running agent is of this process (NS-34, not a column).
    pub jail: bool,
    /// The jail of its project (the `jail=` of the check of this opening, NS-57): whether `l`
    /// can release it (or jail it again).
    pub project_jail: bool,
    /// What the check wrote on stderr, shown when the agent ends.
    warning: Option<String>,
    /// The text of its screen when it stopped being shown (`hidden_output`).
    seen_text: String,
    /// Marked: its text changed while hidden ("● saída nova").
    pub unseen: bool,
}

/// The selected ticket (NS-36; the panel on the right since the NS-38), read again after every
/// action: the artifacts come from the disk each time, with no cache. Its agents are on the
/// tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketDetail {
    pub ticket: Ticket,
    /// The history of its stage, oldest first.
    pub changes: Vec<StageChangeRow>,
    pub artifacts: Artifacts,
    /// Its link in the Jira (NS-53: `tickets::jira_link` of the JIRA_URL of its project and its
    /// key); None without a JIRA_URL or with a provisional key.
    pub jira_link: Option<String>,
    /// NS-96: its last suite before a Review.
    pub last_check: Option<crate::checks::Run>,
}

/// The selected epic (NS-40), read again after every action, as the `TicketDetail`: the artifacts
/// come from the disk each time; the count of its tickets from the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpicDetail {
    pub epic: Epic,
    pub artifacts: Artifacts,
    /// Its link in the Jira, as the one of the `TicketDetail` (NS-53).
    pub jira_link: Option<String>,
    /// Its tickets, the hidden ones included, and how many of them are hidden.
    pub tickets: usize,
    pub hidden_tickets: usize,
}

/// A project of the list with its availability, computed when the list is refreshed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub project: Project,
    pub availability: Availability,
    /// The JIRA_URL of its config (NS-53), from `launcher::project_config` (the reader of
    /// `with_config_reader`) or from the last `--check` of a `g`; None when empty, unknown or
    /// when the project is not available. Read only when the project enters the list or becomes
    /// available (decision of the user in the NS-53: the refresh runs after every key, and a
    /// bash per project per key would slow the tree down); kept from the row of before otherwise.
    pub jira_url: Option<String>,
    /// The jail of its config (NS-57), from the last successful `--check` of this nick in the
    /// project (`g` or `r`), kept as the `jira_url`; None when unknown (no check yet, or the
    /// project not available). There is no reader on the list: a stopped agent has the `l` only
    /// when this is `Some(true)`.
    pub jail: Option<bool>,
    /// The keys of the registry its config lacks (NS-82: the red warning to update it), read with
    /// the `jira_url`, at the same moments; empty when unknown or when the project is not
    /// available.
    pub missing: Vec<&'static str>,
    /// NS-94, D14: why the cleanup of its instructions is due (`instructions::alert_text`), shown
    /// in red; None when it is not, or when the project is not available. Computed when the
    /// config is read, after a Done (or a way out of Done) of a ticket of the instructions, after
    /// the writes of the dialog and when it opens; never at each key (decision of the NS-53).
    pub instructions_alert: Option<String>,
}

/// Reads the config of a project (NS-53, NS-82): the project dir, as `launcher::project_config`.
/// The TUI never reads a nick.conf itself.
pub type ConfigReader = Box<dyn FnMut(&Path) -> Result<ProjectConfig, String>>;

/// What the rows of the longest help depend on: the width, the number of running agents and the
/// shortcut.
pub(crate) type HelpKey = (u16, usize, Shortcut);

/// The state of the TUI.
pub struct App {
    usage_schedule: crate::usage::Schedule,
    usage_failed: bool,
    limits_warned: bool,
    /// NS-91: the warnings of invalid variants already shown, so each one shows once.
    variants_warned: HashSet<String>,
    /// NS-94: the day of the alert of the instructions (`YYYY-MM-DD`, UTC) given by a test;
    /// None in real use, the clock of the machine.
    today: Option<String>,
    /// NS-94, D7: the limits of the alert of each project, by its path, from the last reading
    /// of its config (`read_config`): the config is never read again for the alert.
    limits: HashMap<PathBuf, crate::instructions::Limits>,
    /// NS-104: the failed captures (project, ticket, round) already on the bar, so each one
    /// shows once in a run of the nick (the collection runs every 60 s).
    snapshot_warned: HashSet<(PathBuf, String, usize)>,
    usage_warning_pending: bool,
    usage_node: Option<NodeId>,
    pub(crate) importing: bool,
    pub usage: crate::usage::Report,
    draw: Option<Box<dyn FnMut(usize) -> usize>>,
    db: Db,
    home: Option<PathBuf>,
    cwd: Option<PathBuf>,
    pub(crate) screen: Screen,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) status: Option<String>,
    /// The projects of the module, with their availability.
    pub(crate) rows: Vec<Row>,
    /// Reads the config of a project (NS-53, NS-82); the one of `new` reads nothing (an error).
    config_reader: ConfigReader,
    /// Where the locks of the agents live (agents.rs); None until `with_agents`.
    pub(crate) agents_dir: Option<PathBuf>,
    /// The state directory the prompt logs go under (NS-52: `paths::prompt_logs_dir`); None
    /// until `with_prompt_logs`.
    pub(crate) prompt_logs: Option<PathBuf>,
    /// Global choices for new agents, loaded before the startup warnings.
    pub engines: crate::engines::EngineSettings,
    /// Programs detected on startup. All present until `with_deps`.
    pub(crate) deps: Deps,
    /// The agents running, in the order they were opened.
    pub(crate) agents: Vec<RunningAgent>,
    /// The id of the agent shown on the right, if any.
    pub(crate) shown: Option<i64>,
    pub(crate) focus: Focus,
    /// What the shown agent's program asked of its terminal.
    pub(crate) agent_term: AgentTerm,
    /// The reserved shortcut in use, and whether the database has a row for it (no row: the
    /// default).
    pub(crate) shortcut: Shortcut,
    pub(crate) shortcut_stored: bool,
    /// The rows the longest help takes, counted when what they depend on changes
    /// (`ui::keep_help_rows`): the drawing only reads them, and counting costs more than drawing.
    pub(crate) help_reserve: Option<(HelpKey, usize)>,
    /// The window of the preview of the prompt: the rows shown at a time (a page) and the
    /// largest scroll (its end). The loop computes it from the screen (`ui::prompt_window`) and
    /// sets it before each key, so the App does not know the drawing.
    pub(crate) prompt_window: (usize, usize),
    /// The first row of the results of a suite on the panel (NS-96): 0 on another node.
    pub(crate) panel_scroll: usize,
    /// The detail of the selected ticket (NS-36; the panel on the right since the NS-38).
    pub(crate) ticket_detail: Option<TicketDetail>,
    /// The tree (NS-38): the open branches and the filters.
    pub(crate) tree: Tree,
    /// The selected node.
    pub(crate) selected: NodeId,
    /// The tickets of every project of the module (the hidden ones too), by project id.
    pub(crate) tickets: HashMap<i64, Vec<Ticket>>,
    /// The epics of every project of the module (the hidden ones too), by project id (NS-40).
    pub(crate) epics: HashMap<i64, Vec<Epic>>,
    /// The detail of the selected epic (NS-40).
    pub(crate) epic_detail: Option<EpicDetail>,
    pub(crate) run_settings: HashMap<i64, crate::variants::Applied>,
    /// NS-91: the `Variante:` label of each agent with a draw, by agent id.
    pub(crate) variant_labels: HashMap<i64, String>,
    /// The agents (of every stage and state) of the tickets and epics of the open projects and of
    /// the projects with a live agent, by owner.
    pub(crate) owner_agents: HashMap<Owner, Vec<Agent>>,
    /// The visible rows of the tree, computed after every change of the tree.
    pub(crate) visible: Vec<Visible>,
    /// The last agent shown (decision 2 of NS-38): where the shortcut goes from another node.
    pub(crate) last_shown: Option<i64>,
    /// The cat Nick at the bottom of the column on the left (NS-51), and whether the terminal
    /// shows her in truecolor (else in the 256 palette). Only `tick_mascot` moves her.
    mascot: Mascot,
    truecolor: bool,
    /// The colors of the cat for `truecolor`, resolved once (review NS-51, problem 1).
    palette: Palette,
    /// The marquee of the selected node on the tree (NS-55). Only `tick_marquee` moves it.
    marquee: Marquee,
    /// The suites before a Review (NS-96, app/suite.rs).
    suite: suite::State,
    giveback: giveback::State,
}

impl App {
    /// A new TUI on the tree, with the module selected and every branch closed. `home` expands `~`
    /// and `cwd` resolves a relative path typed by the operator.
    pub fn new(db: Db, home: Option<PathBuf>, cwd: Option<PathBuf>) -> App {
        let mut app = App {
            draw: None,
            usage_schedule: Default::default(),
            usage_failed: false,
            limits_warned: false,
            variants_warned: HashSet::new(),
            today: None,
            limits: HashMap::new(),
            snapshot_warned: HashSet::new(),
            usage_warning_pending: false,
            usage_node: None,
            importing: false,
            usage: Default::default(),
            db,
            home,
            cwd,
            screen: Screen::Tree,
            dialog: None,
            status: None,
            rows: Vec::new(),
            config_reader: Box::new(|_| Err(String::new())),
            agents_dir: None,
            prompt_logs: None,
            engines: Default::default(),
            deps: Deps::default(),
            agents: Vec::new(),
            shown: None,
            focus: Focus::List,
            agent_term: AgentTerm::default(),
            shortcut: Shortcut::DEFAULT,
            shortcut_stored: false,
            help_reserve: None,
            prompt_window: (0, 0),
            panel_scroll: 0,
            ticket_detail: None,
            tree: Tree::default(),
            selected: NodeId::Module(ModuleKind::ALL[0]),
            tickets: HashMap::new(),
            epics: HashMap::new(),
            epic_detail: None,
            run_settings: HashMap::new(),
            variant_labels: HashMap::new(),
            owner_agents: HashMap::new(),
            visible: Vec::new(),
            last_shown: None,
            mascot: Mascot::new(Instant::now(), SystemDice::new()),
            truecolor: false,
            palette: Palette::new(false),
            marquee: Marquee::new(Instant::now()),
            suite: suite::State::default(),
            giveback: giveback::State::default(),
        };
        app.refresh_tree();
        app
    }

    /// The cat Nick (NS-51).
    pub fn mascot(&self) -> &Mascot {
        &self.mascot
    }

    /// Replaces the cat (the loop, by the test hook NICK_TEST_MASCOT).
    pub fn set_mascot(&mut self, mascot: Mascot) {
        self.mascot = mascot;
    }

    /// Moves the clock of the cat to `now`. True when she shows another frame (a redraw). It
    /// touches nothing else: not the focus, the selection, the dialog, the status nor the agents.
    pub fn tick_mascot(&mut self, now: Instant) -> bool {
        self.mascot.tick(now)
    }

    /// When the cat changes next (None: never).
    pub fn mascot_wake(&self) -> Option<Instant> {
        self.mascot.next_wake()
    }

    /// Replaces the marquee (the loop, by the test hook NICK_TEST_MARQUEE).
    pub fn set_marquee(&mut self, marquee: Marquee) {
        self.marquee = marquee;
    }

    /// Moves the clock of the marquee to `now`, on the selected node with `overflow` columns
    /// that do not fit (`ui::marquee_overflow`, NS-55). True when its offset changed (a redraw).
    /// It touches nothing else: not the focus, the selection, the dialog, the status nor the
    /// agents.
    pub fn tick_marquee(&mut self, now: Instant, overflow: usize) -> bool {
        self.marquee.tick(now, self.selected, overflow)
    }

    /// The offset of the marquee to draw on `node` with `overflow` (0 on any other node).
    pub fn marquee_offset(&self, node: NodeId, overflow: usize) -> usize {
        self.marquee.offset_for(node, overflow)
    }

    fn sample_quota(&self, agent: &RunningAgent, ended: bool) -> bool {
        let record = &agent.record.agent;
        if record.engine() != crate::agents::Engine::Claude {
            return true;
        }
        let Some(row) = self.project_row(agent.project_id) else {
            return false;
        };
        let project = &row.project.path;
        let session = record.effective_session();
        if session.contains('/') {
            return false;
        }
        let saved = self
            .db
            .record_claude_quota(&crate::docs::quota_path(project, session))
            .is_ok();
        if ended {
            crate::docs::clear_quota(project, session)
        }
        saved
    }
    pub fn start_usage(&mut self, now: Instant) -> Option<crate::usage::Collection> {
        if !self.usage_schedule.start(now, !self.agents.is_empty()) {
            return None;
        }
        if self
            .agents
            .iter()
            .any(|agent| !self.sample_quota(agent, false))
        {
            self.warn_usage();
        }
        match self.db.collection() {
            Ok(job) => {
                self.importing = job.initial();
                Some(job)
            }
            Err(_) => {
                self.finish_usage(false);
                None
            }
        }
    }
    pub fn finish_usage(&mut self, ok: bool) {
        self.importing = false;
        self.usage_schedule.finish();
        if !ok {
            self.warn_usage()
        }
        self.refresh_usage();
    }
    fn warn_usage(&mut self) {
        if !self.usage_failed {
            self.append_status("Falha ao coletar consumo.");
            self.usage_failed = true;
        }
    }
    pub fn save_review(&mut self, item: crate::usage::ReviewImport) {
        if self
            .db
            .save_review(&item.path, &item.key, &item.summary, item.mtime)
            .is_err()
        {
            self.warn_usage()
        }
    }
    /// NS-104, plan 3.9: what the capture of the code of the rejected `round` of `key` in
    /// `project` gave, appended to the bar (the collection, trigger (a)).
    pub fn report_snapshot(
        &mut self,
        project: &Path,
        key: &str,
        round: usize,
        outcome: &crate::snapshot::Outcome,
    ) {
        if let Some(message) = self.snapshot_message(project, key, round, outcome) {
            self.append_status(&message);
        }
    }

    /// The text of the bar for what a capture gave (plan 3.9), shared by both triggers. `NotGit`
    /// and `Failed` have one once per project, ticket and round in a run of the nick (it marks
    /// them as shown); `AlreadySaved` has none. It never touches the bar itself.
    fn snapshot_message(
        &mut self,
        project: &Path,
        key: &str,
        round: usize,
        outcome: &crate::snapshot::Outcome,
    ) -> Option<String> {
        use crate::snapshot::Outcome;
        /// The names of the files left out that the bar shows.
        const SKIPPED_SHOWN: usize = 3;
        let message = match outcome {
            Outcome::AlreadySaved => return None,
            Outcome::Saved {
                reference,
                skipped,
                mirrors,
            } => {
                let mut message =
                    format!("Código revisado de {key} (rodada {round}) guardado em {reference}.");
                if !skipped.is_empty() {
                    message.push_str(&format!(
                        " Ficaram de fora por parecerem segredo: {}",
                        skipped[..skipped.len().min(SKIPPED_SHOWN)].join(", ")
                    ));
                    if skipped.len() > SKIPPED_SHOWN {
                        message.push_str(&format!(" e mais {}", skipped.len() - SKIPPED_SHOWN));
                    }
                    message.push('.');
                }
                for mirror in mirrors {
                    message.push_str(&format!(
                        " Atenção: o remoto {mirror} é espelho, e um push para ele leva as refs \
                         do nick."
                    ));
                }
                message
            }
            Outcome::NotGit | Outcome::Failed(_) => {
                if !self
                    .snapshot_warned
                    .insert((project.to_path_buf(), key.to_string(), round))
                {
                    return None;
                }
                match outcome {
                    Outcome::Failed(error) => format!(
                        "Não foi possível guardar o código revisado de {key} (rodada {round}): {}.",
                        error.trim_end_matches('.')
                    ),
                    _ => format!(
                        "{} não é um repositório git: o código revisado de {key} não foi guardado.",
                        project.display()
                    ),
                }
            }
        };
        Some(message)
    }

    /// The message of the capture (`snapshot_before_development`) put before whatever the
    /// opening left on the bar (NS-104, plan 3.8).
    fn put_first(&mut self, snapshot: Option<String>) {
        if let Some(message) = snapshot {
            self.status = Some(match self.status.take() {
                Some(status) => format!("{message} {status}"),
                None => message,
            });
        }
    }

    /// NS-104, trigger (b), D8: before a Development of a ticket starts, the code of its last
    /// round when rejected and not saved yet (`snapshot::capture_last`), unless a Development
    /// opened after the round (D7; a failing database skips it too). Synchronous, so the ref
    /// exists before the PTY starts. The message for the bar (`snapshot_message`), which the
    /// opening puts first (`put_first`).
    fn snapshot_before_development(&mut self, project: &Path, holder: &Holder) -> Option<String> {
        let Ok(Some((docs::ReviewSummary::Rounds(rounds), _))) =
            docs::review_summary(project, &holder.key)
        else {
            return None;
        };
        if rounds.last().is_none_or(|round| round.approved) {
            return None;
        }
        let path = self
            .project_of_holder(holder)?
            .path
            .to_string_lossy()
            .into_owned();
        let last = self.db.last_development(&path, &holder.key).ok()?;
        let (round, outcome) =
            crate::snapshot::capture_last(project, &holder.key, &rounds, last.as_deref())?;
        self.snapshot_message(project, &holder.key, round, &outcome)
    }

    pub fn save_usage(&mut self, item: &crate::usage::Import) {
        if self.db.save_usage(item).is_err() {
            self.warn_usage()
        }
    }
    fn refresh_usage(&mut self) {
        self.usage_node = Some(self.selected);
        self.usage = self
            .db
            .usage_report(self.selected, None)
            .unwrap_or_default();
        if self.usage.invalid_limits && !self.limits_warned {
            self.limits_warned = true;
            self.append_status("ALERT_FACTOR ou ALERT_MIN_TICKETS inválido. Usando o padrão para o valor inválido.");
        }
    }

    /// When the cat, the marquee or a running suite changes next, the nearest (None: never): where
    /// the idle loop wakes.
    pub fn next_wake(&self) -> Option<Instant> {
        [
            self.mascot.next_wake(),
            self.marquee.next_wake(),
            self.usage_schedule.wake,
            self.checks_wake(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Whether the terminal has truecolor (COLORTERM, read by the loop).
    pub fn truecolor(&self) -> bool {
        self.truecolor
    }

    /// Sets whether the terminal has truecolor, and resolves the colors of the cat for it.
    pub fn set_truecolor(&mut self, truecolor: bool) {
        self.truecolor = truecolor;
        self.palette = Palette::new(truecolor);
    }

    /// The colors of the cat on this terminal.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// The window of the preview of the prompt (rows shown, largest scroll), set by the loop
    /// before each key while the preview is open.
    pub fn set_prompt_window(&mut self, rows: usize, max: usize) {
        self.prompt_window = (rows, max);
    }

    /// The preview of the prompt, when it is open: the check and the prompt bash built.
    pub fn prompt_preview(&self) -> Option<(&Precheck, &Rendered, Engine)> {
        match &self.dialog {
            Some(Dialog::ConfirmPrompt {
                precheck,
                rendered,
                engine,
                ..
            }) => Some((precheck, rendered, *engine)),
            _ => None,
        }
    }

    /// The agents: `agents_dir` is the directory of
    /// their locks (in the state directory).
    pub fn with_agents(mut self, agents_dir: PathBuf) -> App {
        self.agents_dir = Some(agents_dir);
        self.read_all_configs();
        self
    }

    /// The reader of the config of a project (NS-53, NS-82; the `main.rs` gives
    /// `launcher::project_config`). The available projects are read now, and then each one when it
    /// enters the list or becomes available, and after a Salvar of its config form.
    pub fn with_config_reader(mut self, reader: ConfigReader) -> App {
        self.config_reader = reader;
        self.read_all_configs();
        self
    }

    /// The JIRA_URL and the missing keys of the config of the project at `path` by the reader
    /// (NS-53, NS-82): none of them when it can't be read (the real error shows up in the check
    /// of the `g`).
    fn read_config(&mut self, path: &Path) -> (Option<String>, Vec<&'static str>) {
        match (self.config_reader)(path) {
            Ok(config) => {
                // NS-94, D7: the limits of the alert come in the same reading.
                let limits = crate::instructions::Limits::parse(&config.bytes);
                self.limits.insert(path.to_path_buf(), limits);
                (config.jira_url, config.missing)
            }
            Err(_) => {
                self.limits.remove(path);
                (None, Vec::new())
            }
        }
    }

    /// Reads again the config of every available project (when the reader or the launcher
    /// changes), and the details that show it.
    fn read_all_configs(&mut self) {
        for index in 0..self.rows.len() {
            self.read_row_config(index);
        }
        self.read_ticket_detail();
        self.read_epic_detail();
    }

    /// Reads again the config of the row `index` (none when the project is not available), and
    /// the alert of its instructions (NS-94, D14).
    fn read_row_config(&mut self, index: usize) {
        let row = &self.rows[index];
        let (url, missing) = if row.availability == Availability::Available {
            let path = row.project.path.clone();
            self.read_config(&path)
        } else {
            (None, Vec::new())
        };
        self.rows[index].jira_url = url;
        self.rows[index].missing = missing;
        let project = self.rows[index].project.clone();
        self.rows[index].instructions_alert = self.instructions_alert(&project);
    }

    /// NS-94: the day of the alert of the instructions given (`YYYY-MM-DD`), for the tests.
    #[cfg(test)]
    pub fn with_today(mut self, today: &str) -> App {
        self.today = Some(today.to_string());
        self
    }

    /// The day of the alert of the instructions: the one given, or today by the clock (UTC).
    fn today(&self) -> String {
        self.today.clone().unwrap_or_else(|| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let text = crate::usage::utc_text(i64::try_from(now).unwrap_or(i64::MAX));
            text.get(..10).unwrap_or(&text).to_string()
        })
    }

    /// The alert of the instructions of `project` now (NS-94, D8, D14): read without the
    /// references (no walk of the project); None when the project is not available.
    fn instructions_alert(&mut self, project: &Project) -> Option<String> {
        if projects::availability(&project.path) != Availability::Available {
            return None;
        }
        let report = crate::instructions::inspect_with(
            &project.path,
            crate::instructions::Scope::WithoutReferences,
        );
        // Review 2 of the NS-94: an error of the database is said, never "nunca foi feita".
        match self.db.last_instruction_cleanup(project.id) {
            Ok(last) => self.alert_of(project, &report, last.as_ref()),
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                None
            }
        }
    }

    /// The alert of `project` from a `report` and its `last` cleanup already read (`alert` is
    /// pure), with the limits of the last reading of its config.
    fn alert_of(
        &self,
        project: &Project,
        report: &crate::instructions::Report,
        last: Option<&crate::db::InstructionCleanup>,
    ) -> Option<String> {
        // NS-94, D7: the limits of the last reading of its config, the defaults without one.
        let limits = self.limits.get(&project.path).copied().unwrap_or_default();
        crate::instructions::alert(report, last, &self.today(), &limits)
            .map(|reasons| crate::instructions::alert_text(&reasons, &limits))
    }

    /// Computes again the alert of the instructions of the project `project_id` (NS-94, D14).
    fn refresh_instructions_alert(&mut self, project_id: i64) {
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| row.project.id == project_id)
        {
            let project = self.rows[index].project.clone();
            self.rows[index].instructions_alert = self.instructions_alert(&project);
        }
    }

    /// Reads again the config of the project `project_id` (after a Salvar of its form, NS-82),
    /// and the details that show its JIRA_URL.
    fn read_config_of(&mut self, project_id: Option<i64>) {
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| Some(row.project.id) == project_id)
        {
            self.read_row_config(index);
        }
        self.read_ticket_detail();
        self.read_epic_detail();
    }

    /// The prompt logs (NS-52): under `<state_dir>/logs/<name>-<id>` of the project of the
    /// ticket or the epic, never in the checkout nor in the prefix of an installation.
    pub fn with_prompt_logs(mut self, state_dir: PathBuf) -> App {
        self.prompt_logs = Some(state_dir);
        self
    }

    /// The dir of the prompt logs of the project of `holder` (`with_prompt_logs`); a project
    /// gone from the list is named by its id alone (`projeto-<id>`).
    fn prompt_logs_of(&self, holder: &Holder) -> Option<PathBuf> {
        let state_dir = self.prompt_logs.as_deref()?;
        let name = self
            .project_of_holder(holder)
            .map_or("", |project| project.name.as_str());
        Some(paths::prompt_logs_dir(state_dir, name, holder.project_id))
    }

    /// The programs found in the PATH when the nick opened (NS-52).
    pub fn with_deps(mut self, deps: Deps) -> App {
        self.deps = deps;
        self
    }

    /// The screen on now.
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The agents running, in the order they were opened.
    pub fn agents(&self) -> &[RunningAgent] {
        &self.agents
    }

    /// The running agent `id`, if any.
    pub fn agent(&self, id: i64) -> Option<&RunningAgent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// The id of the agent shown on the right: not while the panel has its suite (NS-96), when
    /// its output counts as hidden.
    pub fn shown(&self) -> Option<i64> {
        self.shown.filter(|id| !self.suite_covers(*id))
    }

    /// The agent shown on the right.
    pub fn shown_agent(&self) -> Option<&RunningAgent> {
        self.shown().and_then(|id| self.agent(id))
    }

    /// Where the keys go.
    pub fn focus(&self) -> Focus {
        self.focus
    }

    /// The reserved shortcut in use.
    pub fn shortcut(&self) -> Shortcut {
        self.shortcut
    }

    /// Reads the reserved shortcut of the database (when the nick opens). A value that is not
    /// a valid shortcut today falls back to the default; the message for the status bar says
    /// so, or is the error of the database.
    pub fn load_shortcut(&mut self) -> Option<String> {
        match self.db.get_setting(SETTING_RESERVED_SHORTCUT) {
            Err(err) => Some(projects::db_error_message(&err)),
            Ok(None) => None,
            Ok(Some(value)) => {
                let valid = Shortcut::from_db(&value)
                    .filter(|shortcut| keys::shortcut_refusal(shortcut).is_none());
                match valid {
                    Some(shortcut) => {
                        self.shortcut = shortcut;
                        self.shortcut_stored = true;
                        None
                    }
                    None => Some(format!(
                        "O atalho gravado no banco ({}) não é válido. Usando o padrão {}.",
                        printable(&value),
                        Shortcut::DEFAULT.label()
                    )),
                }
            }
        }
    }

    /// Reads the filters of the tree remembered in the database (NS-54, D6; when the nick opens):
    /// the hidden ones (`f`) and the done ones (`d`); the `v` is not remembered. `"1"` turns one
    /// on; no row is the default (off); any other value falls back to the default, and the
    /// message for the status bar says so (both joined, in the order of the help), or is the
    /// error of the database.
    pub fn load_filters(&mut self) -> Option<String> {
        let mut messages = Vec::new();
        for key in [SETTING_TREE_SHOW_HIDDEN, SETTING_TREE_HIDE_DONE] {
            let on = match self.db.get_setting(key) {
                Err(err) => return Some(projects::db_error_message(&err)),
                Ok(None) => false,
                Ok(Some(value)) if value == "1" => true,
                Ok(Some(value)) => {
                    messages.push(invalid_setting_message(key, &value));
                    false
                }
            };
            if key == SETTING_TREE_SHOW_HIDDEN {
                self.tree.show_hidden = on;
            } else {
                self.tree.hide_done = on;
            }
        }
        (!messages.is_empty()).then(|| messages.join(" "))
    }

    pub fn load_engines(&mut self) -> Option<String> {
        let mut messages = Vec::new();
        self.engines = Default::default();
        for key in [SETTING_ACTIVE_ENGINES, SETTING_PREFERRED_ENGINE] {
            let value = match self.db.get_setting(key) {
                Err(err) => return Some(projects::db_error_message(&err)),
                Ok(None) => continue,
                Ok(Some(value)) => value,
            };
            let valid = if key == SETTING_ACTIVE_ENGINES {
                self.engines.chosen = crate::engines::parse(&value);
                self.engines.chosen.is_some()
            } else {
                self.engines.preferred = Engine::from_key(&value);
                self.engines.preferred.is_some()
            };
            if !valid {
                messages.push(invalid_setting_message(key, &value));
            }
        }
        (!messages.is_empty()).then(|| messages.join(" "))
    }

    fn toggle_engine(&mut self, engine: Engine) {
        match self.engines.toggled(engine, &self.deps) {
            Ok(next) => self.store_engines(Some(next)),
            Err(message) => self.status = Some(message.into()),
        }
    }

    fn store_engines(&mut self, chosen: Option<Vec<Engine>>) {
        let result = match &chosen {
            Some(set) => self
                .db
                .set_setting(SETTING_ACTIVE_ENGINES, &crate::engines::encode(set)),
            None => self.db.delete_setting(SETTING_ACTIVE_ENGINES),
        };
        match result {
            Ok(()) => {
                self.engines.chosen = chosen;
                self.status = self.deps.engine_warning(&self.engines);
            }
            Err(err) => self.status = Some(projects::db_error_message(&err)),
        }
    }

    fn next_preferred(&mut self) {
        let current = self.engines.preferred(&self.deps);
        let Some(next) = self
            .engines
            .active(&self.deps)
            .into_iter()
            .find(|&e| e != current)
        else {
            self.status = Some("Ative dois motores para trocar o preferido.".into());
            return;
        };
        match self.db.set_setting(SETTING_PREFERRED_ENGINE, next.key()) {
            Ok(()) => {
                self.engines.preferred = Some(next);
                self.status = self.deps.engine_warning(&self.engines);
            }
            Err(err) => self.status = Some(projects::db_error_message(&err)),
        }
    }

    /// Stores a filter of the tree (NS-54, D6): `"1"` when on, out of the default; back to the
    /// default deletes the row (the rule of the migration 4). An error of the database goes to
    /// the bar; the filter changed on the screen anyway.
    fn store_filter(&mut self, key: &str, on: bool) {
        let stored = if on {
            self.db.set_setting(key, "1")
        } else {
            self.db.delete_setting(key)
        };
        if let Err(err) = stored {
            self.status = Some(projects::db_error_message(&err));
        }
    }

    /// Sets what the agent's program asked of its terminal (the loop reads it from the screen).
    pub fn set_agent_term(&mut self, term: AgentTerm) {
        self.agent_term = term;
    }

    /// A message for the status bar (e.g. an error of the cleanup when the nick opens).
    pub fn set_status(&mut self, message: String) {
        self.status = Some(message);
    }

    /// The module whose projects are on the tree (the only one today: `ModuleKind::ALL`).
    pub fn module(&self) -> ModuleKind {
        ModuleKind::ALL[0]
    }

    /// The transition of a key.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::None;
        }
        // The capture of a new shortcut takes every key, the current shortcut and Ctrl+C
        // included (Ctrl+C is refused there, and does not quit).
        if let Some(Dialog::CaptureShortcut { first }) = self.dialog {
            self.dialog = None;
            return self.key_capture(key, first);
        }
        // The keys of the table (NS-59, `bindings::BINDINGS`), in the order of before. The
        // reserved shortcut toggles the focus before anything else and never reaches the
        // program (`Command::ToggleFocus`).
        if let Some(command) = bindings::command(Query::Always, &key, &self.shortcut) {
            return self.run(command, key);
        }
        // With the focus on the terminal every other key is the program's, Ctrl+C included,
        // but the few the nick handles itself: the Ctrl+Z dropped (NS-44) and the history.
        if self.focus == Focus::Terminal {
            if let Some(command) = bindings::command(Query::Terminal, &key, &self.shortcut) {
                return self.run(command, key);
            }
            return keys::encode_key(&key, self.agent_term.modes)
                .map_or(Action::None, Action::Send);
        }
        // Ctrl+C quits from anywhere: raw mode delivers it as a key, and the operator can't
        // be stuck. With agents running, it asks first.
        if let Some(command) = bindings::command(Query::List, &key, &self.shortcut) {
            return self.run(command, key);
        }
        // The shortcuts don't tell a capital letter from the small one (NS-43); a text field
        // gets the key as it was typed.
        let key = if self.dialog.as_ref().is_some_and(Dialog::takes_text) {
            key
        } else {
            keys::shortcut_key(key)
        };
        let action = match self.dialog.take() {
            Some(Dialog::Usage { scroll }) => {
                if key.code != KeyCode::Esc {
                    self.dialog = Some(Dialog::Usage {
                        scroll: self.scroll_page(key, scroll),
                    });
                }
                Action::None
            }
            Some(Dialog::AddPath { input }) => self.key_add_path(key, input),
            Some(Dialog::NeedsConfig { dir, focus }) => self.key_needs_config(key, dir, focus),
            Some(Dialog::Config(form)) => self.key_config(key, *form),
            Some(Dialog::ConfirmRemove { project, .. }) => self.key_confirm_remove(key, project),
            Some(Dialog::NewTicket {
                project_id,
                item,
                title,
                jira_id,
                focus,
            }) => self.key_new_ticket(key, project_id, item, title, jira_id, focus),
            Some(Dialog::EditTitle { ticket, input }) => self.key_edit_title(key, ticket, input),
            Some(Dialog::ConfirmHide { ticket }) => self.key_confirm_hide(key, ticket),
            Some(Dialog::EditEpicTitle { epic, input }) => {
                self.key_edit_epic_title(key, epic, input)
            }
            Some(Dialog::ConfirmHideEpic { epic, .. }) => {
                // Only s/S confirm; the conditioned UPDATE runs again (decision 8 of NS-40).
                if is_yes(key) {
                    self.status = Some(match epics::hide(&self.db, &epic) {
                        Ok(message) | Err(message) => message,
                    });
                }
                Action::None
            }
            Some(Dialog::EditEpicId { epic, input }) => self.key_edit_epic_id(key, epic, input),
            Some(Dialog::ConfirmEditEpicId { epic, new, .. }) => {
                self.confirm_edit_id(key, &epic, epic.project_id, &new, epics::edit_id)
            }
            Some(Dialog::ProjectReads {
                project,
                choices,
                index,
            }) => self.key_project_reads(key, project, choices, index),
            Some(Dialog::ProjectInstructions(view)) => self.key_project_instructions(key, *view),
            Some(Dialog::ConfirmAdoptInstructions { project, items, .. }) => {
                if is_yes(key) {
                    let mut message = match docs::adopt_instructions(&project.path, &items) {
                        Ok(message) | Err(message) => message,
                    };
                    // Piloto do NS-92: read again right away, so a rule out of `.nick/` that
                    // still ignores the history shows in the same action, not on the next `i`.
                    let report = crate::instructions::inspect(&project.path);
                    if let Some(warning) = crate::instructions::history_warning(&report) {
                        message = format!("{message} {warning}");
                    }
                    self.status = Some(message);
                } else {
                    self.status = None;
                }
                self.show_instructions(project);
                Action::None
            }
            Some(Dialog::ConfirmMigrationTicket { project, kind }) => {
                if is_yes(key) {
                    self.create_instruction_ticket(&project, kind);
                } else {
                    self.status = None;
                    self.show_instructions(project);
                }
                Action::None
            }
            Some(Dialog::ConfirmProjectRead { project, other }) => {
                if matches!(key.code, KeyCode::Char('s' | 'S')) {
                    self.status = Some(match self.db.insert_project_read(project.id, other.id) {
                        Ok(()) => format!(
                            "Projeto {} ligado à leitura na jail de {}. Vale na próxima abertura ou retomada.",
                            printable(&other.name),
                            printable(&project.name)
                        ),
                        Err(e) => projects::db_error_message(&e),
                    });
                }
                self.show_reads(project, Some(other.id));
                Action::None
            }
            Some(Dialog::MoveTicket {
                ticket,
                choices,
                index,
            }) => self.key_move_ticket(key, ticket, choices, index),
            Some(Dialog::ChooseRole {
                project,
                holder,
                precheck,
                types,
                index,
            }) => self.key_choose_role(key, project, holder, precheck, types, index),
            Some(Dialog::ChooseType {
                back,
                project,
                holder,
                precheck,
                types,
                index,
            }) => self.key_choose_type(key, project, holder, precheck, types, index, back),
            Some(Dialog::ChooseEngine {
                engines,
                suggestion,
                project,
                holder,
                precheck,
                kind,
                index,
                codex_dir,
                sibling,
            }) => self.key_choose_engine(
                key,
                ChooseEngineStep {
                    engines,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    index,
                    codex_dir,
                    sibling,
                },
            ),
            Some(Dialog::VariantDraw {
                mut form,
                candidates,
                drawn,
                mut index,
            }) => {
                match key.code {
                    KeyCode::Esc => {
                        self.status = None;
                        return Action::None;
                    }
                    KeyCode::Up | KeyCode::Char('k') => index = 0,
                    KeyCode::Down | KeyCode::Char('j') if drawn > 0 => index = 1,
                    KeyCode::Enter => {
                        use crate::variants::Choice;
                        if let Dialog::StageForm { variant, .. } = form.as_mut() {
                            *variant = if drawn == 0 {
                                Choice::Default
                            } else if index == 0 {
                                Choice::Accepted(candidates[drawn - 1].clone())
                            } else {
                                Choice::Refused(candidates[drawn - 1].clone())
                            };
                        }
                        self.open_form(*form);
                        return Action::None;
                    }
                    _ => {}
                }
                self.dialog = Some(Dialog::VariantDraw {
                    form,
                    candidates,
                    drawn,
                    index,
                });
                Action::None
            }
            Some(Dialog::ChooseSession {
                suggestion,
                project,
                holder,
                precheck,
                kind,
                engine,
                index,
            }) => self.key_choose_session(
                key, project, holder, precheck, kind, engine, suggestion, index,
            ),
            Some(Dialog::LinkSession {
                engine,
                suggestion,
                project,
                holder,
                precheck,
                kind,
                input,
            }) => self.key_link_session(
                key, project, holder, precheck, kind, engine, suggestion, input,
            ),
            Some(Dialog::ConfirmLinkInUse {
                engine,
                suggestion,
                project,
                holder,
                precheck,
                kind,
                session,
                latest,
                ..
            }) => {
                // Only s/S open; any other key cancels, writing nothing.
                if is_yes(key) {
                    return Action::OpenLinked {
                        engine,
                        suggestion,
                        project,
                        holder,
                        kind,
                        session,
                        latest,
                        precheck,
                    };
                }
                self.status = Some("Cancelado. Nada foi vinculado.".into());
                Action::None
            }
            Some(Dialog::StageForm {
                variant,
                suggestion,
                project,
                holder,
                precheck,
                kind,
                engine,
                values,
                focus,
                ..
            }) => self.key_stage_form(
                key,
                FormOf {
                    variant,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    engine,
                },
                values,
                focus,
            ),
            Some(Dialog::ConfirmPrompt {
                variant,
                suggestion,
                project,
                holder,
                precheck,
                kind,
                engine,
                rendered,
                scroll,
            }) => self.key_confirm_prompt(
                key,
                FormOf {
                    variant,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    engine,
                },
                rendered,
                scroll,
            ),
            Some(Dialog::AskChecks { form, suite, index }) => {
                self.key_ask_checks(key, form, suite, index)
            }
            Some(Dialog::ConfirmResumeChecks {
                run,
                agent,
                handover,
                ..
            }) => {
                // Anything else keeps the result waiting on the node.
                if is_yes(key) {
                    self.confirm_resume_checks(run, agent, handover)
                } else {
                    Action::None
                }
            }
            Some(Dialog::ConfirmDropChecks { run, .. }) => {
                if is_yes(key) {
                    self.confirm_drop_checks(run);
                }
                Action::None
            }
            Some(Dialog::ConfirmStaleGiveBack { view, choice }) => {
                self.key_stale_give_back(key, view, choice)
            }
            Some(Dialog::GiveBack { view, index }) => self.key_give_back(key, view, index),
            Some(Dialog::AgentError { message }) => self.key_agent_error(key, message),
            Some(Dialog::ConfirmEndAgent { id, .. }) => confirmed(key, Action::EndAgent(id)),
            Some(Dialog::ConfirmJailToggle { id, name, release }) => {
                // Only s/S confirm; any other key cancels. Review NS-57, P1: the `s` does what
                // the box promised only when the rule of now (`jail_toggle`) still gives the
                // same `release`: the agent may have ended, or its project changed, with the
                // box open, and a "prender" confirmed must never become a release.
                if !is_yes(key) {
                    Action::None
                } else if self.jail_toggle(id) != Some(release) {
                    self.status = Some(format!(
                        "O estado do agente {} mudou enquanto a confirmação estava aberta. Nada \
                         foi feito; aperte l de novo.",
                        printable(&name)
                    ));
                    Action::None
                } else if self.agent(id).is_some() {
                    Action::ToggleJail { id, release }
                } else {
                    // A stopped one is only released (`jail_toggle` gives it only `true`).
                    self.ask_resume_with(id, ResumeJail::Off)
                }
            }
            Some(Dialog::ConversationLost {
                project,
                agent,
                holder,
                precheck,
            }) => self.key_conversation_lost(key, project, agent, holder, precheck),
            Some(Dialog::ConfirmArchive { agent }) => {
                // Only s/S confirm; any other key cancels.
                if is_yes(key) {
                    self.status = Some(match agents::archive(&self.db, &agent) {
                        Ok(message) | Err(message) => message,
                    });
                }
                Action::None
            }
            Some(Dialog::ConfirmDeleteAgent { agent, live }) => {
                // Only s/S go on to the second question; any other key cancels.
                if is_yes(key) {
                    self.dialog = Some(Dialog::ConfirmDeleteAgentAgain { agent, live });
                } else {
                    self.status = Some(DELETE_CANCELLED.into());
                }
                Action::None
            }
            Some(Dialog::ConfirmDeleteAgentAgain { agent, .. }) => {
                if is_yes(key) {
                    self.confirm_delete(&agent)
                } else {
                    self.status = Some(DELETE_CANCELLED.into());
                    Action::None
                }
            }
            Some(Dialog::ConfirmQuit) => confirmed(key, Action::QuitEndingAgents),
            // Taken before the dialogs (above).
            Some(Dialog::CaptureShortcut { .. }) => Action::None,
            Some(Dialog::ChooseTicketStage { ticket, index }) => {
                self.key_choose_ticket_stage(key, ticket, index)
            }
            Some(Dialog::ConfirmStageChange {
                ticket, to, reason, ..
            }) => {
                // Only s/S confirm; any other key cancels. The only call of change_stage: the
                // nick never changes the stage alone (plan D9 of NS-36). A rejection checks again
                // the agents of another nick, and ends the live ones here only after the write
                // (NS-61, D6).
                if !is_yes(key) || self.rejection_refused(&ticket, to) {
                    return Action::None;
                }
                match tickets::change_stage(&self.db, &ticket, to, reason.as_deref()) {
                    Ok(message) => {
                        // NS-92, D3: a ticket of migration of the instructions, checked on its
                        // Done; a common one keeps the message of today.
                        let message = match self.project_row(ticket.project_id).and_then(|row| {
                            tickets::instructions_after_stage(
                                &self.db,
                                &row.project.path,
                                &ticket,
                                to,
                            )
                        }) {
                            Some(extra) => {
                                // NS-94, D14: recorded or annulled, the alert is read again.
                                self.refresh_instructions_alert(ticket.project_id);
                                format!("{message} {extra}")
                            }
                            None => message,
                        };
                        self.stage_changed(&ticket, to, message)
                    }
                    Err(message) => {
                        self.status = Some(message);
                        Action::None
                    }
                }
            }
            Some(Dialog::RejectReason { ticket, input }) => {
                self.key_reject_reason(key, ticket, input)
            }
            Some(Dialog::EditId { ticket, input }) => self.key_edit_id(key, ticket, input),
            Some(Dialog::ConfirmEditId { ticket, new, .. }) => {
                self.key_confirm_edit_id(key, ticket, new)
            }
            // The keys of the place (the tree or the settings): nothing when it has none.
            None => match bindings::command(Query::Place(self.place()), &key, &self.shortcut) {
                Some(command) => self.run(command, key),
                None => Action::None,
            },
        };
        // The tree is read again after every action on it (plan D9 of NS-31): not while a
        // dialog stays open (typing a path is not an action, and each refresh reads the disk),
        // but when it closes, whatever closed it.
        if self.dialog.is_none() && self.screen == Screen::Tree {
            self.refresh_tree();
        }
        // NS-108: a flow given up, at any step, takes its message with it.
        if self.dialog.is_none() && action == Action::None {
            self.drop_give_back();
        }
        action
    }

    /// The reserved shortcut: from the terminal back to the list; from the list to the terminal
    /// of the shown agent, but not with a dialog open (it is a pending question) nor without
    /// an agent shown.
    /// On the tree (decision 2 of NS-38): a live agent selected gets the focus; from another
    /// node, the last agent shown, when still live, is selected (its branches opened), shown and
    /// focused; without a live agent, nothing.
    fn toggle_focus(&mut self) {
        match self.focus {
            Focus::Terminal => self.focus = Focus::List,
            Focus::List if self.dialog.is_some() => {}
            Focus::List => {
                let target = match self.selected {
                    NodeId::Agent(id) if self.agent(id).is_some() => Some(id),
                    _ => self.last_shown.filter(|id| self.agent(*id).is_some()),
                };
                if let Some(id) = target {
                    if self.selected != NodeId::Agent(id) {
                        self.reveal_and_select(NodeId::Agent(id));
                        self.refresh_tree();
                    }
                    self.show(id);
                    self.focus = Focus::Terminal;
                }
            }
        }
    }

    /// `q` on a list or Ctrl+C with the focus on it: quits right away without agents (as
    /// before the NS-34), or asks to end them all.
    fn quit(&mut self) -> Action {
        if self.agents.is_empty() {
            return Action::Quit;
        }
        self.dialog = Some(Dialog::ConfirmQuit);
        Action::None
    }

    /// The live agents, as the tree sees them.
    fn live(&self) -> Vec<LiveAgent> {
        self.agents
            .iter()
            .map(|agent| LiveAgent {
                id: agent.id,
                owner: agent.owner,
                project_id: agent.project_id,
                epic_id: self.epic_of_owner(agent.owner),
                unseen: agent.unseen,
            })
            .collect()
    }

    fn tree_data<'a>(&'a self, live: &'a [LiveAgent]) -> TreeData<'a> {
        TreeData {
            module: self.module(),
            projects: &self.rows,
            tickets: &self.tickets,
            epics: &self.epics,
            agents: &self.owner_agents,
            live,
            checks: &self.suite.tree,
        }
    }

    /// The visible rows of the tree, in order.
    pub fn visible(&self) -> &[Visible] {
        &self.visible
    }

    /// The selected node of the tree.
    pub fn selected(&self) -> NodeId {
        self.selected
    }

    /// The project `id` of the module, with its availability.
    pub fn project_row(&self, id: i64) -> Option<&Row> {
        self.rows.iter().find(|row| row.project.id == id)
    }

    /// The projects of the module, with their availability.
    pub fn project_rows(&self) -> &[Row] {
        &self.rows
    }

    /// The tickets of the project `id` (the hidden ones too).
    pub fn project_tickets(&self, id: i64) -> &[Ticket] {
        self.tickets.get(&id).map_or(&[][..], Vec::as_slice)
    }

    /// The ticket `id`, of any project.
    pub fn ticket(&self, id: i64) -> Option<&Ticket> {
        self.tickets
            .values()
            .flatten()
            .find(|ticket| ticket.id == id)
    }

    /// The epics of the project `id` (the hidden ones too).
    pub fn project_epics(&self, id: i64) -> &[Epic] {
        self.epics.get(&id).map_or(&[][..], Vec::as_slice)
    }

    /// The epic `id`, of any project.
    pub fn epic(&self, id: i64) -> Option<&Epic> {
        self.epics.values().flatten().find(|epic| epic.id == id)
    }

    /// The title of the ticket or the epic of `agent` (NS-63), as the tree has it now: read at
    /// each drawing, never kept in the agent, so a title edited (`e`, here or in another nick)
    /// shows at the next `refresh_tree`. None when the tree does not have it (the header is then
    /// the one without a title).
    pub fn agent_title(&self, agent: &RunningAgent) -> Option<&str> {
        match agent.owner {
            Owner::Ticket(id) => self.ticket(id).map(|ticket| ticket.title.as_str()),
            Owner::Epic(id) => self.epic(id).map(|epic| epic.title.as_str()),
        }
    }

    /// The epic of the branch of `owner` (NS-40): the epic itself, or the epic of the ticket.
    pub fn epic_of_owner(&self, owner: Owner) -> Option<i64> {
        match owner {
            Owner::Epic(id) => Some(id),
            Owner::Ticket(id) => self.ticket(id).and_then(|ticket| ticket.epic_id),
        }
    }

    /// The tickets of the epic `id` (the hidden ones too).
    pub fn epic_tickets(&self, id: i64) -> Vec<&Ticket> {
        self.tickets
            .values()
            .flatten()
            .filter(|ticket| ticket.epic_id == Some(id))
            .collect()
    }

    /// The project of the ticket or epic `owner`.
    fn project_id_of_owner(&self, owner: Owner) -> Option<i64> {
        match owner {
            Owner::Ticket(id) => self.ticket(id).map(|ticket| ticket.project_id),
            Owner::Epic(id) => self.epic(id).map(|epic| epic.project_id),
        }
    }

    /// The record of the agent `id` (of every state), when its owner's agents were read.
    pub fn agent_record(&self, id: i64) -> Option<&Agent> {
        self.owner_agents
            .values()
            .flatten()
            .find(|agent| agent.id == id)
    }

    /// The filters of the tree: the hidden tickets (`f`) and only the active agents (`v`).
    pub fn filters(&self) -> (bool, bool) {
        (self.tree.show_hidden, self.tree.only_active)
    }

    /// The filter of the done tickets and epics (`d`, NS-54).
    pub fn hide_done(&self) -> bool {
        self.tree.hide_done
    }

    /// The project of the selected node (a project, or the project of a ticket or an agent).
    pub fn selected_project(&self) -> Option<&Project> {
        let project = match self.selected {
            NodeId::Module(_) => return None,
            NodeId::Project(id) => id,
            NodeId::Epic(id) => self.epic(id)?.project_id,
            NodeId::Ticket(id) => self.ticket(id)?.project_id,
            NodeId::Agent(id) => {
                let owner = match self.agent(id) {
                    Some(agent) => agent.owner,
                    None => self.agent_record(id)?.owner,
                };
                self.project_id_of_owner(owner)?
            }
            NodeId::ReviewChecks(run) => {
                let ticket = self.check_node(run)?.run.ticket_id;
                self.ticket(ticket)?.project_id
            }
        };
        self.project_row(project).map(|row| &row.project)
    }

    /// The project of the ticket or the epic `holder` (NS-40).
    fn project_of_holder(&self, holder: &Holder) -> Option<&Project> {
        self.project_row(holder.project_id).map(|row| &row.project)
    }

    /// Computes the visible rows again (after the tree or its data changed).
    pub(crate) fn relayout(&mut self) {
        let live = self.live();
        self.visible = self.tree.visible(&self.tree_data(&live));
    }

    /// Opens every ancestor of `id` and selects it (a new node, or the agent of the shortcut).
    pub(crate) fn reveal_and_select(&mut self, id: NodeId) {
        let live = self.live();
        let mut tree = std::mem::take(&mut self.tree);
        tree.reveal(id, &self.tree_data(&live));
        self.tree = tree;
        self.select(id);
    }

    /// Selects `id`. "Shown" follows the selection (decision 5 of NS-38): a live agent of this
    /// nick is shown on the right; any other node leaves every agent hidden.
    pub(crate) fn select(&mut self, id: NodeId) {
        if self.selected != id {
            self.panel_scroll = 0;
        }
        self.selected = id;
        self.refresh_usage();
        match id {
            NodeId::Agent(agent) if self.agent(agent).is_some() => self.show(agent),
            _ => {
                if self.shown.take().is_some() {
                    self.agent_term = AgentTerm::default();
                }
                if self.focus == Focus::Terminal {
                    self.focus = Focus::List;
                }
            }
        }
    }

    /// Reads the tree again: the projects with their availability (from the disk, as the
    /// Projects screen did), the tickets of every project and the agents of the tickets of the
    /// open projects and of the projects with a live agent (from the database), and the detail
    /// of the selected ticket. An open project that became unavailable is closed (decision 11),
    /// unless a live agent of this nick is below it (decision 7: it stays reachable).
    /// The selection stays on its node, or goes to the next sibling, the previous one or the
    /// parent when its node is gone (decision 9).
    pub(crate) fn refresh_tree(&mut self) {
        match self.db.run_settings() {
            Ok(settings) => self.run_settings = settings,
            Err(e) => self.status = Some(projects::db_error_message(&e)),
        }
        match self.db.variant_labels() {
            Ok(labels) => self.variant_labels = labels,
            Err(e) => self.status = Some(projects::db_error_message(&e)),
        }
        self.refresh();
        let live_projects: HashSet<i64> = self.agents.iter().map(|a| a.project_id).collect();
        // One with a live agent stays open: the agent stays reachable (decision 7).
        let unavailable: Vec<i64> = self
            .rows
            .iter()
            .filter(|row| row.availability != Availability::Available)
            .map(|row| row.project.id)
            .filter(|id| !live_projects.contains(id))
            .collect();
        for id in unavailable {
            self.tree.close(NodeId::Project(id));
        }
        let mut tickets = HashMap::new();
        let mut epics = HashMap::new();
        let mut agents = HashMap::new();
        let mut open = HashSet::new();
        let mut error = None;
        for row in &self.rows {
            let id = row.project.id;
            // One query of epics per project, as the tickets (P2 of the review of the NS-38).
            match self.db.list_epics(id, true) {
                Ok(list) => {
                    epics.insert(id, list);
                }
                Err(err) => error = Some(err),
            }
            match self.db.list_tickets(id, true) {
                Ok(list) => {
                    // One query per open project (or with a live agent), not one per ticket:
                    // this runs after every key (review of the NS-38, P2). The database gives
                    // them by id (the order they were opened); the order on the screen is
                    // tree.rs's (NS-64: the newest first), as for the tickets and the epics.
                    if self.tree.is_open(NodeId::Project(id)) || live_projects.contains(&id) {
                        open.insert(id);
                        match self.db.list_project_agents(id) {
                            Ok(found) => {
                                for ticket in &list {
                                    agents.insert(Owner::Ticket(ticket.id), Vec::new());
                                }
                                for epic in epics.get(&id).map_or(&[][..], Vec::as_slice) {
                                    agents.insert(Owner::Epic(epic.id), Vec::new());
                                }
                                for agent in found {
                                    agents
                                        .entry(agent.owner)
                                        .or_insert_with(Vec::new)
                                        .push(agent);
                                }
                            }
                            Err(err) => error = Some(err),
                        }
                    }
                    tickets.insert(id, list);
                }
                Err(err) => error = Some(err),
            }
        }
        if let Some(err) = error {
            self.status = Some(projects::db_error_message(&err));
        }
        // The selected ticket gone from the database (another nick removed it): say so.
        if let NodeId::Ticket(id) = self.selected
            && let Some(old) = self.ticket(id)
            && !tickets.values().flatten().any(|t: &Ticket| t.id == id)
        {
            self.status = Some(tickets::gone_message(old));
        }
        // The selected epic gone from the database: say so too (NS-40).
        if let NodeId::Epic(id) = self.selected
            && let Some(old) = self.epic(id)
            && !epics.values().flatten().any(|e: &Epic| e.id == id)
        {
            self.status = Some(epics::gone_message(old));
        }
        self.tickets = tickets;
        self.epics = epics;
        self.owner_agents = agents;
        self.read_checks(&open);
        let before = std::mem::take(&mut self.visible);
        self.relayout();
        let selected = Tree::reselect(&before, &self.visible, self.selected);
        if selected != self.selected {
            self.select(selected);
        }
        if self.usage_node != Some(self.selected) {
            self.refresh_usage();
        }
        self.read_ticket_detail();
        self.read_epic_detail();
        self.ask_version();
        // The caller has now set the final status, including any agent exit message.
        if std::mem::take(&mut self.usage_warning_pending) {
            self.warn_usage();
        }
    }

    /// The detail of the selected epic (NS-40): the row from the database, its artifacts from the
    /// disk, and the count of its tickets from the tree; None on another node.
    fn read_epic_detail(&mut self) {
        let NodeId::Epic(id) = self.selected else {
            self.epic_detail = None;
            return;
        };
        let Some((path, jira_url)) = self
            .epic(id)
            .and_then(|epic| self.project_row(epic.project_id))
            .map(|row| (row.project.path.clone(), row.jira_url.clone()))
        else {
            self.epic_detail = None;
            return;
        };
        match self.db.get_epic(id) {
            Ok(Some(epic)) => {
                let tickets = self.epic_tickets(id);
                let hidden_tickets = tickets.iter().filter(|t| t.hidden_at.is_some()).count();
                self.epic_detail = Some(EpicDetail {
                    jira_link: tickets::jira_link(
                        jira_url.as_deref(),
                        &epic.key,
                        epic.is_provisional,
                    ),
                    artifacts: docs::artifacts(&path, &epic.key),
                    tickets: tickets.len(),
                    hidden_tickets,
                    epic,
                });
            }
            Ok(None) => self.epic_detail = None,
            Err(err) => self.status = Some(projects::db_error_message(&err)),
        }
    }

    /// The detail of the selected ticket (its history from the database, its artifacts from
    /// the disk); None on another node. Only reads: nothing here writes the stage.
    fn read_ticket_detail(&mut self) {
        let NodeId::Ticket(id) = self.selected else {
            self.ticket_detail = None;
            return;
        };
        let Some((path, jira_url)) = self
            .ticket(id)
            .and_then(|ticket| self.project_row(ticket.project_id))
            .map(|row| (row.project.path.clone(), row.jira_url.clone()))
        else {
            self.ticket_detail = None;
            return;
        };
        let read = || -> rusqlite::Result<Option<TicketDetail>> {
            let Some(ticket) = self.db.get_ticket(id)? else {
                return Ok(None);
            };
            Ok(Some(TicketDetail {
                changes: self.db.list_stage_changes(id)?,
                artifacts: docs::artifacts(&path, &ticket.key),
                jira_link: tickets::jira_link(
                    jira_url.as_deref(),
                    &ticket.key,
                    ticket.is_provisional,
                ),
                last_check: self.db.last_check_run(id)?,
                ticket,
            }))
        };
        match read() {
            Ok(detail) => self.ticket_detail = detail,
            Err(err) => self.status = Some(projects::db_error_message(&err)),
        }
    }

    /// Where the keys are now (NS-59; the help's place since the NS-38): the settings, or the
    /// kind of the selected node of the tree. A node of an agent by its state, and by
    /// `jail_toggle` (NS-57), the rule of the `l` itself, so the help and the key always agree;
    /// one without a record, or active in another nick, is `ElsewhereAgent`.
    pub(crate) fn place(&self) -> Place {
        if self.screen == Screen::Settings {
            return Place::Settings;
        }
        let checks = |run: i64| match self.check_node(run).map(|node| node.run.outcome) {
            _ if self.live_check(run).is_some() => Place::ReviewChecksRunning,
            Some(RunOutcome::Running) | None => Place::ReviewChecksInterrupted,
            Some(_) => Place::ReviewChecksWaiting,
        };
        match self.selected {
            NodeId::Module(_) => Place::Module,
            NodeId::Project(_) => Place::Project,
            NodeId::Epic(_) => Place::Epic,
            NodeId::Ticket(_) => Place::Ticket,
            NodeId::ReviewChecks(run) => checks(run),
            // NS-96: a live or stopped agent with a round of the suite.
            NodeId::Agent(id) if let Some(place) = self.round_place(id) => place,
            NodeId::Agent(id) if self.agent(id).is_some() => match self.jail_toggle(id) {
                None => Place::LiveAgent,
                Some(true) => Place::LiveAgentInJail,
                Some(false) => Place::LiveAgentReleased,
            },
            NodeId::Agent(id) => {
                match self
                    .agent_record(id)
                    .and_then(|agent| AgentState::from_key(&agent.state))
                {
                    Some(AgentState::Stopped) if self.jail_toggle(id).is_some() => {
                        Place::StoppedAgentInJail
                    }
                    Some(AgentState::Stopped) => Place::StoppedAgent,
                    Some(AgentState::Archived) => Place::ArchivedAgent,
                    _ => Place::ElsewhereAgent,
                }
            }
        }
    }

    /// The index of the selected row.
    fn selected_row(&self) -> Option<usize> {
        self.visible.iter().position(|row| row.id == self.selected)
    }

    /// `→`/`Enter`: a live agent gets the focus on its terminal; another agent says why not; an
    /// unavailable project says why it does not open (read from the disk now); a closed node
    /// opens, and an open one goes down to its first child.
    fn tree_enter(&mut self) {
        match self.selected {
            NodeId::Agent(id) => {
                if self.agent(id).is_some() {
                    self.show(id);
                    self.focus = Focus::Terminal;
                    self.status = None;
                } else if let Some(agent) = self.agent_record(id) {
                    // Which key, by the state (NS-39); an active one of another nick: as before.
                    // NS-96: with its suite interrupted, `r` is of the suite.
                    let interrupted =
                        self.round_place(id) == Some(Place::StoppedAgentChecksInterrupted);
                    self.status = Some(match AgentState::from_key(&agent.state) {
                        Some(AgentState::Stopped) if interrupted => format!(
                            "A suíte da nova rodada do agente {} foi interrompida: r recomeça a \
                             suíte, x descarta.",
                            agent.name
                        ),
                        Some(AgentState::Stopped) => format!(
                            "O agente {} está parado. Pressione r para retomar.",
                            agent.name
                        ),
                        Some(AgentState::Archived) => format!(
                            "O agente {} está arquivado. Pressione o para desarquivar.",
                            agent.name
                        ),
                        _ => format!("O agente {} não está rodando neste nick.", agent.name),
                    });
                }
                return;
            }
            NodeId::Project(id)
                if !self.tree.only_active && !self.agents.iter().any(|a| a.project_id == id) =>
            {
                let Some(row) = self.project_row(id) else {
                    return;
                };
                if let Some(mark) =
                    projects::unavailable_text(projects::availability(&row.project.path))
                {
                    self.status = Some(format!(
                        "Projeto indisponível: {mark}. Os tickets só abrem com a pasta e o \
                         .nick/nick.conf no lugar."
                    ));
                    return;
                }
                if !self.tree.is_open(self.selected) {
                    // Available now, maybe not at the last refresh.
                    self.tree.open(self.selected);
                    self.status = None;
                    return;
                }
            }
            _ => {}
        }
        let Some(at) = self.selected_row() else {
            return;
        };
        let row = self.visible[at];
        if !row.expandable {
            return;
        }
        if !row.open {
            self.tree.open(row.id);
            self.status = None;
        } else if let Some(child) = self.visible.get(at + 1).filter(|c| c.depth > row.depth) {
            self.select(child.id);
        }
    }

    /// `←`/`Esc`: an open node closes (not under the filter `v`, which shows every branch
    /// open); a closed one or a leaf goes up to its parent.
    fn tree_back(&mut self) {
        self.status = None;
        if let Some(row) = self.selected_row().map(|at| self.visible[at])
            && row.open
            && !self.tree.only_active
        {
            self.tree.close(row.id);
            return;
        }
        let live = self.live();
        if let Some(parent) = self.tree.parent(self.selected, &self.tree_data(&live)) {
            self.select(parent);
        }
    }

    /// Carries out the `command` of a key (NS-59): the table `bindings::BINDINGS` says which
    /// command a key is where; the node is the selected one, and each handler keeps its
    /// refusals by the state of the node, with their messages. A `match` with no `_`: a command
    /// without its arm doesn't compile. `key` is for the reserved shortcut only.
    fn run(&mut self, command: Command, key: KeyEvent) -> Action {
        match command {
            // Only a press counts (holding the shortcut must not blink the focus).
            Command::ToggleFocus => {
                if key.kind == KeyEventKind::Press {
                    self.toggle_focus();
                }
            }
            Command::Usage => {
                self.refresh_usage();
                self.dialog = Some(Dialog::Usage { scroll: 0 });
            }
            Command::Quit => return self.quit(),
            // The Ctrl+Z on the terminal (`keys::is_suspend_key`, NS-44), with a status.
            Command::DropSuspend => self.status = Some(CTRL_Z_IGNORED.into()),
            Command::ScrollPageUp => return Action::ScrollPageUp,
            Command::ScrollPageDown => return Action::ScrollPageDown,
            Command::PanelScroll => self.panel_scroll = self.scroll_page(key, self.panel_scroll),
            // The tree. No relayout here: the refresh after the key computes the rows, and
            // `reselect` needs the ones of before the key (a filter may take the selected node
            // away).
            Command::MoveUp => {
                if let Some(at) = self.selected_row().filter(|at| *at > 0) {
                    self.select(self.visible[at - 1].id);
                }
            }
            Command::MoveDown => {
                if let Some(row) = self.selected_row().and_then(|at| self.visible.get(at + 1)) {
                    self.select(row.id);
                }
            }
            Command::TreeEnter => self.tree_enter(),
            Command::TreeBack => self.tree_back(),
            Command::ToggleShowHidden => {
                self.tree.show_hidden = !self.tree.show_hidden;
                self.store_filter(SETTING_TREE_SHOW_HIDDEN, self.tree.show_hidden);
            }
            // The done tickets and epics (NS-54, D5); remembered, as the `f` (D6).
            Command::ToggleHideDone => {
                self.tree.hide_done = !self.tree.hide_done;
                self.store_filter(SETTING_TREE_HIDE_DONE, self.tree.hide_done);
            }
            Command::ToggleOnlyActive => {
                self.tree.only_active = !self.tree.only_active;
                self.status = None;
            }
            // The keys of the nodes (NS-38): the same dialogs and messages as the screens of
            // before.
            Command::AddProject => {
                self.dialog = Some(Dialog::AddPath {
                    input: String::new(),
                });
            }
            Command::OpenSettings => {
                self.screen = Screen::Settings;
                self.status = None;
            }
            Command::NewTicketInProject => {
                if let NodeId::Project(project_id) = self.selected {
                    self.new_item(project_id, NewItem::Ticket { epic_id: None });
                }
            }
            Command::NewEpic => {
                if let NodeId::Project(project_id) = self.selected {
                    self.new_item(project_id, NewItem::Epic);
                }
            }
            Command::RemoveProject => {
                if let NodeId::Project(id) = self.selected
                    && let Some(project) = self.project_row(id).map(|row| row.project.clone())
                {
                    self.ask_removal(project);
                }
            }
            Command::ProjectConfig => {
                if let NodeId::Project(id) = self.selected
                    && let Some(project) = self.project_row(id).map(|row| row.project.clone())
                {
                    self.open_project_config(project);
                }
            }
            Command::NewTicketInEpic => {
                if let Some(epic) = self.selected_epic() {
                    self.new_ticket_in_epic(epic);
                }
            }
            Command::EditEpicTitle => {
                if let Some(epic) = self.selected_epic() {
                    self.dialog = Some(Dialog::EditEpicTitle {
                        input: epic.title.clone(),
                        epic,
                    });
                }
            }
            Command::HideOrRestoreEpic => {
                if let Some(epic) = self.selected_epic() {
                    self.hide_or_restore_epic(epic);
                }
            }
            Command::CompleteOrReopenEpic => {
                if let Some(epic) = self.selected_epic() {
                    self.complete_or_reopen_epic(epic);
                }
            }
            Command::OpenEpicAgent => {
                if let Some(epic) = self.selected_epic() {
                    return self.choose_stage(Some((&epic).into()));
                }
            }
            Command::EditEpicId => {
                if let Some(epic) = self.selected_epic() {
                    self.status = self.edit_id_refusal(epic.project_id);
                    if self.status.is_none() {
                        self.dialog = Some(Dialog::EditEpicId {
                            input: epic.key.clone(),
                            epic,
                        });
                    }
                }
            }
            Command::EditTicketTitle => {
                if let Some(ticket) = self.selected_ticket() {
                    self.dialog = Some(Dialog::EditTitle {
                        input: ticket.title.clone(),
                        ticket,
                    });
                }
            }
            Command::HideOrRestoreTicket => {
                if let Some(ticket) = self.selected_ticket() {
                    if ticket.hidden_at.is_some() {
                        // Restoring hides nothing and is undone with `o`: no confirmation.
                        self.status = Some(match tickets::restore(&self.db, &ticket) {
                            Ok(message) | Err(message) => message,
                        });
                    } else {
                        self.dialog = Some(Dialog::ConfirmHide { ticket });
                    }
                }
            }
            Command::OpenTicketAgent => {
                if let Some(ticket) = self.selected_ticket() {
                    return self.choose_stage(Some((&ticket).into()));
                }
            }
            Command::ChooseTicketStage => {
                if let Some(ticket) = self.selected_ticket() {
                    let index = TicketStage::ALL
                        .iter()
                        .position(|stage| stage.key() == ticket.stage)
                        .unwrap_or(0);
                    self.status = None;
                    self.dialog = Some(Dialog::ChooseTicketStage { ticket, index });
                }
            }
            Command::EditTicketId => {
                if let Some(ticket) = self.selected_ticket() {
                    self.status = self
                        .edit_id_refusal(ticket.project_id)
                        .or_else(|| self.suite_refusal(None, Some(ticket.id)));
                    if self.status.is_none() {
                        self.dialog = Some(Dialog::EditId {
                            input: ticket.key.clone(),
                            ticket,
                        });
                    }
                }
            }
            Command::ProjectReads => {
                if let Some(project) = self.selected_project().cloned() {
                    self.status = None;
                    self.show_reads(project, None);
                }
            }
            Command::ProjectInstructions => {
                if let Some(project) = self.selected_project().cloned() {
                    self.status = None;
                    self.show_instructions(project);
                }
            }
            Command::MoveTicket => {
                if let Some(ticket) = self.selected_ticket() {
                    self.ask_move(ticket);
                }
            }
            Command::EndAgent => {
                if let NodeId::Agent(id) = self.selected
                    && let Some(agent) = self.agent(id)
                {
                    self.dialog = Some(Dialog::ConfirmEndAgent {
                        id,
                        name: agent.name.clone(),
                    });
                }
            }
            Command::ResumeAgent => {
                if let NodeId::Agent(id) = self.selected
                    && self.agent(id).is_none()
                {
                    return self.ask_resume(id);
                }
            }
            Command::ArchiveAgent => {
                if let NodeId::Agent(id) = self.selected {
                    self.archive_key(id);
                }
            }
            Command::ToggleJail => {
                if let NodeId::Agent(id) = self.selected {
                    return self.jail_key(id);
                }
            }
            Command::DeleteAgent => {
                if let NodeId::Agent(id) = self.selected {
                    self.delete_key(id);
                }
            }
            // NS-96: the suite before a Review.
            Command::RunChecks => {
                if let Some(ticket) = self.selected_ticket() {
                    self.run_checks_key(&ticket);
                }
            }
            Command::NewRound => {
                if let NodeId::Agent(id) = self.selected {
                    self.new_round_key(id);
                }
            }
            Command::FollowReview => return self.follow_review_key(),
            Command::AgentRunsChecks => return self.agent_runs_checks_key(),
            Command::BackToDevelopment => self.back_to_development_key(),
            Command::RestartChecks => self.restart_checks_key(),
            Command::DropChecks => self.drop_checks_key(),
            // The settings.
            Command::CaptureShortcut => {
                self.status = None;
                self.dialog = Some(Dialog::CaptureShortcut { first: None });
            }
            Command::ResetShortcut => match self.db.delete_setting(SETTING_RESERVED_SHORTCUT) {
                Ok(()) => {
                    self.shortcut = Shortcut::DEFAULT;
                    self.shortcut_stored = false;
                    self.status = Some(format!(
                        "Atalho de volta ao padrão: {}.",
                        Shortcut::DEFAULT.label()
                    ));
                }
                Err(err) => self.status = Some(projects::db_error_message(&err)),
            },
            Command::ToggleClaude => self.toggle_engine(Engine::Claude),
            Command::ToggleCodex => self.toggle_engine(Engine::Codex),
            Command::NextPreferredEngine => self.next_preferred(),
            Command::AutomaticEngines => self.store_engines(None),
            Command::CloseSettings => {
                self.screen = Screen::Tree;
                self.status = None;
            }
        }
        Action::None
    }

    /// The ticket of the selected node, for its keys: `e` the title, `o` hide (asking) or
    /// restore, `g` an agent, `m` the stage, `i` the ID, `p` the epic. None on another node or
    /// when it is gone.
    fn selected_ticket(&self) -> Option<Ticket> {
        match self.selected {
            NodeId::Ticket(id) => self.ticket(id).cloned(),
            _ => None,
        }
    }

    /// The epic of the selected node, for its keys (NS-40): `a` a ticket in it (not in a hidden
    /// one), `e` the title, `o` hide its branch (asking, and refused with an active agent in it)
    /// or restore it, `c` complete or reopen it (NS-54), `g` an agent of PO or Tech Leader, `i`
    /// the ID. No `m`, `p` nor `r`: an epic has no stage. None on another node or when it is
    /// gone.
    fn selected_epic(&self) -> Option<Epic> {
        match self.selected {
            NodeId::Epic(id) => self.epic(id).cloned(),
            _ => None,
        }
    }

    /// `a` on an epic: a ticket in it, not in a hidden one.
    fn new_ticket_in_epic(&mut self, epic: Epic) {
        if epic.hidden_at.is_some() {
            self.status = Some(format!(
                "O épico {} está oculto. Restaure-o (o) para criar um ticket.",
                epic.key
            ));
        } else {
            self.status = None;
            self.new_item(
                epic.project_id,
                NewItem::Ticket {
                    epic_id: Some(epic.id),
                },
            );
        }
    }

    /// `o` on an epic: restores a hidden one; hides a visible one asking, refused with an
    /// active agent in its branch.
    fn hide_or_restore_epic(&mut self, epic: Epic) {
        if epic.hidden_at.is_some() {
            // Restoring hides nothing and is undone with `o`: no confirmation.
            self.status = Some(match epics::restore(&self.db, &epic) {
                Ok(message) | Err(message) => message,
            });
            return;
        }
        // The refusal with the count right at the key, with no dialog; the confirmation
        // runs the conditioned UPDATE again.
        match self.db.count_active_agents_of_epic_branch(epic.id) {
            Ok(0) => {
                self.status = None;
                let tickets = self.epic_tickets(epic.id).len();
                self.dialog = Some(Dialog::ConfirmHideEpic { epic, tickets });
            }
            Ok(active) => self.status = Some(epics::active_message(&epic, active)),
            Err(err) => self.status = Some(projects::db_error_message(&err)),
        }
    }

    /// `c` on an epic: complete or reopen it (NS-54, D4), with no confirmation: the same key
    /// undoes it.
    fn complete_or_reopen_epic(&mut self, epic: Epic) {
        let done = if epic.done_at.is_none() {
            epics::complete(&self.db, &epic, self.tree.hides_done())
        } else {
            epics::reopen(&self.db, &epic)
        };
        self.status = Some(match done {
            Ok(message) | Err(message) => message,
        });
    }

    /// `r` on the node of an agent not live (NS-39): refused when archived, when another live
    /// nick holds its lock (early, before the `--check`: the guarantee is `agents::resume`'s), or
    /// when its project is unavailable now (the refusal of `g`); otherwise the loop runs the
    /// check of the resume (`Action::CheckResume`). A hidden ticket does not refuse it: the
    /// resume goes on a conversation that already exists (decision of the user in the NS-39). A
    /// rejected one does, read from the database before the `--check` (decision of the user in
    /// the NS-61, D7).
    fn ask_resume(&mut self, id: i64) -> Action {
        self.ask_resume_with(id, ResumeJail::AsConfig)
    }

    /// `ask_resume` with the `jail` of the resume (NS-57: `l` releases or jails again), with
    /// every refusal of the `r`.
    fn ask_resume_with(&mut self, id: i64, jail: ResumeJail) -> Action {
        self.clear_resume_message();
        let Some(cached) = self.agent_record(id).cloned() else {
            return Action::None;
        };
        // The row of now, and not the one the tree read (another nick may have resumed it
        // meanwhile: review of the NS-39, point 2).
        let agent = match self.db.get_agent(id) {
            Ok(Some(agent)) => agent,
            Ok(None) => {
                self.status = Some(agents::gone_message(&cached.name));
                return Action::None;
            }
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                return Action::None;
            }
        };
        let Some(state) = AgentState::from_key(&agent.state) else {
            self.status = Some(unknown_state_message(&agent));
            return Action::None;
        };
        if state == AgentState::Archived {
            self.status = Some(format!(
                "O agente {} está arquivado. Desarquive (o) antes de retomar.",
                agent.name
            ));
            return Action::None;
        }
        if state == AgentState::Active
            && self
                .agents_dir
                .as_deref()
                .is_some_and(|dir| agents::held_elsewhere(dir, &agent.session_id))
        {
            self.status = Some(agents::elsewhere_message(&agent));
            return Action::None;
        }
        if self.rejected_now(agent.owner) {
            return Action::None;
        }
        let Some(project) = self
            .project_id_of_owner(agent.owner)
            .and_then(|id| self.project_row(id))
            .map(|row| row.project.clone())
        else {
            return Action::None;
        };
        if let Some(mark) = projects::unavailable_text(projects::availability(&project.path)) {
            self.status = Some(format!(
                "Projeto indisponível: {mark}. O agente só abre com a pasta e o \
                 .nick/nick.conf no lugar."
            ));
            return Action::None;
        }
        self.status = None;
        Action::CheckResume {
            project: project.path,
            agent,
            jail,
        }
    }

    /// Whether `l` works on the agent `id` (NS-57, D6), and then the `release` of its
    /// confirmation: a live one of a project with the jail on (to release it, or to jail it again
    /// when released); a stopped one when the last check of its project said the jail is on
    /// (`Row.jail`), always to release it (it follows the config again since it closed). None
    /// otherwise: a project without the jail, the jail unknown, archived, active in another nick.
    /// The help shows `l` by the same rule (ui.rs).
    pub(crate) fn jail_toggle(&self, id: i64) -> Option<bool> {
        if let Some(agent) = self.agent(id) {
            return agent.project_jail.then_some(agent.jail);
        }
        let agent = self.agent_record(id)?;
        let stopped = AgentState::from_key(&agent.state) == Some(AgentState::Stopped);
        let jail = self
            .project_id_of_owner(agent.owner)
            .and_then(|id| self.project_row(id))
            .and_then(|row| row.jail);
        (stopped && jail == Some(true)).then_some(true)
    }

    /// `l` on the node of an agent (NS-57): the red `(s/N)` confirmation when `jail_toggle` allows
    /// it; nothing otherwise, not even a status (the help has no `l` then).
    fn jail_key(&mut self, id: i64) -> Action {
        if self.jail_toggle(id).is_none() {
            return Action::None;
        }
        if self.agent(id).is_some_and(|running| {
            let agent = &running.record.agent;
            agent.engine() == Engine::Codex && agent.resume_session_id.is_none()
        }) {
            return Action::CheckJailToggle(id);
        }
        self.confirm_jail_toggle(id);
        Action::None
    }

    pub fn check_jail_toggle(&mut self, id: i64, launcher: &mut dyn AgentLauncher) {
        let Some(running) = self.agent(id) else {
            return;
        };
        let agent = running.record.agent.clone();
        let Some(project) = self.project_row(running.project_id) else {
            return;
        };
        match self.ensure_codex_session(&project.project.path, &agent, launcher) {
            Ok(_) => self.confirm_jail_toggle(id),
            Err(message) => self.status = Some(message),
        }
    }

    fn confirm_jail_toggle(&mut self, id: i64) {
        let Some(release) = self.jail_toggle(id) else {
            return;
        };
        let Some(name) = self
            .agent(id)
            .map(|agent| agent.name.clone())
            .or_else(|| self.agent_record(id).map(|agent| agent.name.clone()))
        else {
            return;
        };
        self.dialog = Some(Dialog::ConfirmJailToggle { id, name, release });
    }

    /// `o` on the node of an agent (NS-39): a stopped one asks `(s/N)` and is archived; an
    /// archived one goes back to stopped at once (as restoring a ticket); a live one, or an
    /// active one of another nick, is refused.
    fn archive_key(&mut self, id: i64) {
        let Some(agent) = self.agent_record(id).cloned() else {
            return;
        };
        match AgentState::from_key(&agent.state) {
            Some(AgentState::Stopped) if self.agent(id).is_none() => {
                self.status = None;
                self.dialog = Some(Dialog::ConfirmArchive { agent });
            }
            Some(AgentState::Archived) => {
                self.status = Some(match agents::unarchive(&self.db, &agent) {
                    Ok(message) | Err(message) => message,
                });
            }
            None => self.status = Some(unknown_state_message(&agent)),
            Some(_) => self.status = Some("Um agente ativo não pode ser arquivado.".into()),
        }
    }

    /// `Delete` on the node of an agent (NS-68, D1): a live, stopped or archived one asks the
    /// first of the two red `(s/N)`; an active one whose lock another live nick holds, or one in
    /// a state this nick does not know, is refused without a dialog. An active one whose lock is
    /// free (its nick died) is as a stopped one (the criterion of the `r`).
    fn delete_key(&mut self, id: i64) {
        let Some(agent) = self.agent_record(id).cloned() else {
            return;
        };
        let live = self.agent(id).is_some();
        if !live {
            match AgentState::from_key(&agent.state) {
                None => {
                    self.status = Some(unknown_state_message(&agent));
                    return;
                }
                Some(AgentState::Active)
                    if self
                        .agents_dir
                        .as_deref()
                        .is_some_and(|dir| agents::held_elsewhere(dir, &agent.session_id)) =>
                {
                    self.status = Some(agents::delete_elsewhere_message(&agent));
                    return;
                }
                Some(_) => {}
            }
        }
        self.status = None;
        self.dialog = Some(Dialog::ConfirmDeleteAgent { agent, live });
    }

    /// The `s` of the second question of deleting `agent` (NS-68, D4): by the state of now, not
    /// the one of the dialog. The row is read again: gone, or in a state this nick does not
    /// know, nothing is deleted; live in this nick now, the loop ends it first
    /// (`Action::DeleteAgent`); otherwise it is deleted at once (another nick holding its lock
    /// is refused by `agents::delete`).
    fn confirm_delete(&mut self, agent: &Agent) -> Action {
        if self.agent(agent.id).is_some() {
            return Action::DeleteAgent(agent.id);
        }
        self.delete_now(agent.id, &agent.name, false);
        Action::None
    }

    /// The live agent `id` was ended to be deleted (`Action::DeleteAgent`, NS-68, its session
    /// already terminated by the loop): its record ends as by `agent_ended_by_operator`
    /// (`stopped`, the lock released) and then it is deleted. When the end fails, the agent is
    /// stopped, resumable, and nothing is deleted.
    pub fn delete_agent_after_end(&mut self, id: i64) {
        let Some((name, _, ended)) = self.end_running(id) else {
            return;
        };
        if let Err(err) = ended {
            self.status = Some(format!("O agente {name} foi encerrado. {err}"));
            self.refresh_tree();
            return;
        }
        self.delete_now(id, &name, true);
        self.refresh_tree();
    }

    /// Deletes the agent `id` from the nick (NS-68, D5): its row read again, and only that row
    /// decides (review of the NS-68, N2), the lock taken before the DELETE (`agents::delete`), the
    /// selection on its ticket or epic (D7). `name` is for the message when it is gone; `ended`
    /// when it was ended for it, for the message. The tree is read again by the caller.
    fn delete_now(&mut self, id: i64, name: &str, ended: bool) {
        let now = match self.db.get_agent(id) {
            Ok(Some(now)) => now,
            Ok(None) => {
                self.status = Some(agents::gone_message(name));
                return;
            }
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                return;
            }
        };
        if AgentState::from_key(&now.state).is_none() {
            self.status = Some(unknown_state_message(&now));
            return;
        }
        let Some(agents_dir) = self.agents_dir.as_deref() else {
            self.status = Some(NO_LOCKS_DIR_MESSAGE.into());
            return;
        };
        if let Err(message) = agents::delete(&self.db, agents_dir, &now) {
            self.status = Some(message);
            return;
        }
        let what = if ended {
            "foi encerrado e apagado"
        } else {
            "foi apagado"
        };
        // NS-70: the conversation stays in the folder of its engine.
        let kept = match now.engine() {
            Engine::Claude => "A conversa do claude continua em ~/.claude.",
            Engine::Codex => "A conversa do codex continua em ~/.codex.",
        };
        self.status = Some(format!("O agente {} {what} do nick. {kept}", now.name));
        self.select(now.owner.into());
    }

    /// NS-92, D1: opens the dialog "Instruções do projeto" of `project`, its state read now (the
    /// disk and the database), the focus on its first button. The bar keeps what it says.
    fn show_instructions(&mut self, project: Project) {
        // Review 2 of the NS-94, 1: the kind of the ticket open in the same reading, its error
        // said as the others (`None`: a kind this nick does not know, shown as a migration).
        let read = self
            .db
            .open_instruction_ticket(project.id)
            .and_then(|open| {
                let kind = match &open {
                    Some(ticket) => self.db.instruction_kind(ticket.id)?,
                    None => None,
                };
                Ok((open, kind, self.db.last_instruction_cleanup(project.id)?))
            });
        let (open, open_kind, last) = match read {
            Ok(read) => read,
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                return;
            }
        };
        // NS-94, D14: the dialog opened (also after its writes) reads the alert again, from the
        // same reading (review of the NS-94, 5: one `inspect`).
        let report = crate::instructions::inspect(&project.path);
        let alert = if projects::availability(&project.path) == Availability::Available {
            self.alert_of(&project, &report, last.as_ref())
        } else {
            None
        };
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.project.id == project.id)
        {
            row.instructions_alert = alert.clone();
        }
        let open_kind = open_kind.unwrap_or(crate::tickets::InstructionKind::Migration);
        let consumption = last.as_ref().and_then(|last| {
            crate::usage::consumption_of(self.db.usage_report(NodeId::Ticket(last.ticket_id), None))
        });
        let mut view = InstructionsView {
            report,
            project,
            open_ticket: open.map(|ticket| ticket.key),
            open_kind,
            last,
            alert,
            consumption,
            focus: InstructionsButton::Close,
        };
        view.focus = view.buttons()[0];
        self.dialog = Some(Dialog::ProjectInstructions(Box::new(view)));
    }

    /// NS-92: the keys of the dialog "Instruções do projeto": ←/→/Tab choose a button, Enter
    /// presses it (each action asks first), Esc closes writing nothing.
    fn key_project_instructions(&mut self, key: KeyEvent, mut view: InstructionsView) -> Action {
        let buttons = view.buttons();
        let at = buttons.iter().position(|b| *b == view.focus).unwrap_or(0);
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Right | KeyCode::Tab => view.focus = buttons[(at + 1) % buttons.len()],
            KeyCode::Left | KeyCode::BackTab => {
                view.focus = buttons[(at + buttons.len() - 1) % buttons.len()];
            }
            KeyCode::Enter => match view.focus {
                InstructionsButton::Close => {
                    self.status = None;
                    return Action::None;
                }
                InstructionsButton::CreateMissing => {
                    let items = crate::instructions::missing(&view.report);
                    let labels = items.iter().map(|item| item.label(&view.report)).collect();
                    self.dialog = Some(Dialog::ConfirmAdoptInstructions {
                        project: view.project,
                        items,
                        labels,
                    });
                    return Action::None;
                }
                InstructionsButton::CreateTicket => {
                    self.dialog = Some(Dialog::ConfirmMigrationTicket {
                        kind: view.ticket_kind(),
                        project: view.project,
                    });
                    return Action::None;
                }
            },
            _ => {}
        }
        self.dialog = Some(Dialog::ProjectInstructions(Box::new(view)));
        Action::None
    }

    /// NS-92, D2: the `s` of "Criar ticket de migração" (NS-94: or "de limpeza", by `kind`):
    /// refused when the project has one open now (another nick may have created it after the
    /// dialog opened); otherwise the ticket, marked with the "before" and the validation measured
    /// now (NS-94, D12: also in `validacao-antes.txt`, a failure to write it only a note),
    /// selected on the tree as a new ticket is. The refusal when the project already has an open
    /// one is read inside the transaction of the insert (`Db::insert_instruction_ticket`), so two
    /// nicks never create two.
    fn create_instruction_ticket(&mut self, project: &Project, kind: tickets::InstructionKind) {
        let report = crate::instructions::inspect(&project.path);
        let before = crate::instructions::fingerprint(&report);
        let (check, _) = crate::instructions::validation_text(&report);
        match tickets::create_instruction_ticket(
            &self.db,
            project.id,
            kind,
            &before.to_json(),
            &check,
        ) {
            Ok(ticket) => {
                let mut status = format!(
                    "{} Validação antes: {}.",
                    tickets::created_message(&ticket),
                    crate::instructions::validation_counts(&report)
                );
                if let Err(note) = docs::write_validation(
                    &project.path,
                    &ticket.key,
                    docs::Validation::Before,
                    &check,
                ) {
                    status.push(' ');
                    status.push_str(&note);
                }
                self.status = Some(status);
                self.tree.open(NodeId::Module(self.module()));
                self.tree.open(NodeId::Project(project.id));
                self.selected = NodeId::Ticket(ticket.id);
            }
            Err(message) => self.status = Some(message),
        }
    }

    /// NS-107, D10: reload the choices, preserving the selection after confirmation.
    fn show_reads(&mut self, project: Project, selected: Option<i64>) {
        let choices = self.db.list_projects(self.module().key()).and_then(|all| {
            let linked = self.db.list_project_reads(project.id)?;
            Ok(all
                .into_iter()
                .filter(|p| p.id != project.id)
                .map(|p| {
                    let on = linked.iter().any(|l| l.id == p.id);
                    (p, on)
                })
                .collect::<Vec<_>>())
        });
        match choices {
            Err(e) => self.status = Some(projects::db_error_message(&e)),
            Ok(c) if c.is_empty() => {
                self.status = Some("Não há outro projeto cadastrado no módulo.".into())
            }
            Ok(choices) => {
                let index = choices
                    .iter()
                    .position(|(p, _)| Some(p.id) == selected)
                    .unwrap_or(0);
                self.dialog = Some(Dialog::ProjectReads {
                    project,
                    choices,
                    index,
                });
            }
        }
    }

    /// NS-107, D10: unlink immediately, but check and confirm each new grant.
    fn key_project_reads(
        &mut self,
        key: KeyEvent,
        project: Project,
        mut choices: Vec<(Project, bool)>,
        mut index: usize,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Up | KeyCode::Char('k') => index = index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => index = (index + 1).min(choices.len() - 1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                let (other, on) = &mut choices[index];
                if *on {
                    self.status = Some(match self.db.delete_project_read(project.id, other.id) {
                        Ok(()) => {
                            *on = false;
                            format!(
                                "Projeto {} desligado da leitura na jail de {}.",
                                printable(&other.name),
                                printable(&project.name)
                            )
                        }
                        Err(e) => projects::db_error_message(&e),
                    });
                } else if let Some(reason) =
                    crate::jail::read_check(&project.path, self.home.as_deref())(&other.path)
                {
                    self.status = Some(format!("O projeto {} {reason}.", printable(&other.name)));
                } else {
                    self.status = None;
                    self.dialog = Some(Dialog::ConfirmProjectRead {
                        project,
                        other: other.clone(),
                    });
                    return Action::None;
                }
            }
            _ => {}
        }
        self.dialog = Some(Dialog::ProjectReads {
            project,
            choices,
            index,
        });
        Action::None
    }

    /// Opens the dialog "Novo ticket" of the project for `item` (a ticket, in an epic or not, or
    /// an epic: NS-40).
    fn new_item(&mut self, project_id: i64, item: NewItem) {
        self.dialog = Some(Dialog::NewTicket {
            project_id,
            item,
            title: String::new(),
            jira_id: String::new(),
            focus: TicketField::Title,
        });
    }

    /// `p` on a ticket (NS-40): the list `Sem épico` and the visible epics of its project, the
    /// current place selected; without any epic to offer, why.
    fn ask_move(&mut self, ticket: Ticket) {
        let visible: Vec<Epic> = self
            .project_epics(ticket.project_id)
            .iter()
            .filter(|epic| epic.hidden_at.is_none())
            .cloned()
            .collect();
        if visible.is_empty() && ticket.epic_id.is_none() {
            self.status = Some("O projeto não tem épicos. Crie um com n no nó do projeto.".into());
            return;
        }
        let mut choices = vec![None];
        choices.extend(visible.into_iter().map(Some));
        let index = choices
            .iter()
            .position(|choice| choice.as_ref().map(|e| e.id) == ticket.epic_id)
            .unwrap_or(0);
        self.status = None;
        self.dialog = Some(Dialog::MoveTicket {
            ticket,
            choices,
            index,
        });
    }

    /// The list of "Mover ticket": Enter moves to the selected place (no `(s/N)`: moving is undone
    /// the same way and touches no file); the current place is refused with the list open.
    fn key_move_ticket(
        &mut self,
        key: KeyEvent,
        ticket: Ticket,
        choices: Vec<Option<Epic>>,
        mut index: usize,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Up | KeyCode::Char('k') => index = index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                index = (index + 1).min(choices.len().saturating_sub(1));
            }
            KeyCode::Enter => {
                let to = choices.get(index).cloned().flatten();
                match epics::move_ticket(&self.db, &ticket, to.as_ref()) {
                    Ok(message) => {
                        self.status = Some(message);
                        // The ticket stays selected, in its new place.
                        if let Some(epic) = &to {
                            self.tree.open(NodeId::Epic(epic.id));
                        }
                        return Action::None;
                    }
                    Err(message) => self.status = Some(message),
                }
            }
            _ => {}
        }
        self.dialog = Some(Dialog::MoveTicket {
            ticket,
            choices,
            index,
        });
        Action::None
    }

    fn key_edit_epic_title(&mut self, key: KeyEvent, epic: Epic, input: String) -> Action {
        self.key_text_field(
            key,
            epic,
            input,
            |app, epic, input| {
                app.status = Some(epics::rename(&app.db, epic, input)?);
                Ok(None)
            },
            |epic, input| Dialog::EditEpicTitle { epic, input },
        )
    }

    /// The field of the new ID of an epic: the rules of `key_edit_id`, the same handler.
    fn key_edit_epic_id(&mut self, key: KeyEvent, epic: Epic, input: String) -> Action {
        self.key_text_field(
            key,
            epic,
            input,
            |app, epic, input| {
                let new = epics::check_new_id(&app.db, epic, input)?;
                app.status = None;
                Ok(Some(Dialog::ConfirmEditEpicId {
                    moves: app.has_docs(epic.project_id, &epic.key),
                    epic: epic.clone(),
                    new,
                }))
            },
            |epic, input| Dialog::EditEpicId { epic, input },
        )
    }

    /// The one-line field of the dialogs of a title and of an ID, of a ticket or of an epic
    /// (review of the NS-40, P2.1: one handler for both): Esc closes it, Enter runs `enter` (Ok:
    /// the dialog that follows, or none; Err: the refusal on the bar with the field open), and
    /// any other key types in it (`reopen` puts the dialog back with the text).
    fn key_text_field<T>(
        &mut self,
        key: KeyEvent,
        item: T,
        mut input: String,
        enter: fn(&mut App, &T, &str) -> Result<Option<Dialog>, String>,
        reopen: fn(T, String) -> Dialog,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Enter => match enter(self, &item, &input) {
                Ok(next) => {
                    self.dialog = next;
                    return Action::None;
                }
                Err(message) => self.status = Some(message),
            },
            _ => {
                edit_text(&mut input, key);
            }
        }
        self.dialog = Some(reopen(item, input));
        Action::None
    }

    /// Only s/S apply the new ID of a ticket or of an epic (`edit` runs every check again: the
    /// state may have changed); any other key cancels, renaming nothing.
    fn confirm_edit_id<T>(
        &mut self,
        key: KeyEvent,
        item: &T,
        project_id: i64,
        new: &str,
        edit: fn(&Db, &Path, &T, &str) -> Result<String, String>,
    ) -> Action {
        if is_yes(key)
            && let Some(row) = self.project_row(project_id)
        {
            let path = row.project.path.clone();
            self.status = Some(match edit(&self.db, &path, item, new) {
                Ok(message) | Err(message) => message,
            });
        }
        Action::None
    }

    /// The refusal of "Editar ID" (`i`) of a ticket or an epic when its project is unavailable
    /// now (read from the disk at the key); None when the ID can be edited.
    fn edit_id_refusal(&self, project_id: i64) -> Option<String> {
        let row = self.project_row(project_id)?;
        let mark = projects::unavailable_text(projects::availability(&row.project.path))?;
        Some(format!(
            "Projeto indisponível: {mark}. O ID só é editado com a pasta e o .nick/nick.conf no \
             lugar."
        ))
    }

    /// Whether `.nick/docs/<key>/` exists now in the project `project_id`.
    fn has_docs(&self, project_id: i64, key: &str) -> bool {
        self.project_row(project_id)
            .is_some_and(|row| docs::has_dir(&row.project.path, key))
    }

    /// Why no agent, nor the suite of a Review (NS-96), starts for `holder` now: hidden,
    /// rejected, or its project unavailable (read from the disk at the key).
    fn agent_refusal(&self, holder: &Holder) -> Option<String> {
        if let Some(refusal) = self.hidden_refusal(holder) {
            return Some(refusal);
        }
        if holder.rejected {
            return Some(tickets::REJECTED_AGENT_MESSAGE.into());
        }
        let project = self.project_of_holder(holder)?;
        let mark = projects::unavailable_text(projects::availability(&project.path))?;
        Some(format!(
            "Projeto indisponível: {mark}. O agente só abre com a pasta e o .nick/nick.conf no \
             lugar."
        ))
    }

    /// The refusal of a new agent of `holder` (`g`, or `n` on a lost conversation) when it is
    /// hidden, or is a ticket of a hidden epic (decision 9 of NS-40); None when it can have one.
    fn hidden_refusal(&self, holder: &Holder) -> Option<String> {
        if holder.hidden {
            return Some(format!(
                "O {} {} está oculto. Restaure-o (o) para abrir um agente.",
                holder.noun(),
                holder.key
            ));
        }
        let Owner::Ticket(id) = holder.owner else {
            return None;
        };
        let epic = self.ticket(id)?.epic_id.and_then(|epic| self.epic(epic))?;
        epic.hidden_at
            .is_some()
            .then(|| epics::hidden_message(epic))
    }

    /// NS-61, D7: whether the ticket of `owner`, read from the database now, is rejected; then the
    /// bar says `tickets::REJECTED_AGENT_MESSAGE`, and no agent opens nor resumes. A database
    /// error refuses too, with its message; a ticket gone does not (the steps after say so); an
    /// epic never (its rejected tickets do not touch its agents). The last defense of the resume
    /// (`ask_resume`) and of the opening (`open_agent`): another nick may have rejected it during
    /// the flow.
    fn rejected_now(&mut self, owner: Owner) -> bool {
        let Owner::Ticket(id) = owner else {
            return false;
        };
        match self.db.get_ticket(id) {
            Ok(Some(ticket)) if tickets::is_rejected(&ticket) => {
                self.status = Some(tickets::REJECTED_AGENT_MESSAGE.into());
                true
            }
            Ok(_) => false,
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                true
            }
        }
    }

    /// Shows the agent `id` on the right: being shown counts as seen, so its mark goes. The
    /// loop keeps the text of the one that stopped being shown (`left_shown`).
    fn show(&mut self, id: i64) {
        if self.shown != Some(id) {
            self.agent_term = AgentTerm::default();
        }
        self.shown = Some(id);
        self.last_shown = Some(id);
        self.mark_seen();
    }

    /// The agent on the screen has no new output to tell.
    fn mark_seen(&mut self) {
        let shown = self.shown();
        if let Some(agent) = self.agents.iter_mut().find(|a| Some(a.id) == shown)
            && agent.unseen
        {
            agent.unseen = false;
            self.relayout();
        }
    }

    /// The agent `id` stopped being shown, with `text` on its screen (vt100 `contents`).
    pub fn left_shown(&mut self, id: i64, text: String) {
        if let Some(agent) = self.agents.iter_mut().find(|agent| agent.id == id) {
            agent.seen_text = text;
        }
    }

    /// Whether an output of the agent `id` needs its text for `hidden_output`: only a hidden
    /// agent not marked yet (a marked one costs nothing until it is seen).
    pub fn wants_hidden_text(&self, id: i64) -> bool {
        self.shown() != Some(id) && self.agent(id).is_some_and(|agent| !agent.unseen)
    }

    /// The rule of the "saída nova" mark (NS-34): an output of the hidden agent `id` whose
    /// visible `text` differs from the text it had when it stopped being shown marks it. A
    /// redraw of the same text (colors, cursor) does not. Returns true when the mark changed.
    pub fn hidden_output(&mut self, id: i64, text: &str) -> bool {
        if !self.wants_hidden_text(id) {
            return false;
        }
        let Some(agent) = self.agents.iter_mut().find(|agent| agent.id == id) else {
            return false;
        };
        if agent.seen_text == text {
            return false;
        }
        agent.unseen = true;
        // The mark goes up to the closed ancestors on the tree right away (NS-38).
        self.relayout();
        true
    }

    /// A key in the capture of a new shortcut: Esc cancels; a refused key says why and starts
    /// over; a valid key once becomes `first`, and the same key again (in the canonical form)
    /// is saved. The second press proves that the terminal delivers that key to the nick.
    fn key_capture(&mut self, key: KeyEvent, first: Option<Shortcut>) -> Action {
        if key.kind == KeyEventKind::Repeat {
            self.dialog = Some(Dialog::CaptureShortcut { first });
            return Action::None;
        }
        if key.code == KeyCode::Esc {
            self.status = None;
            return Action::None;
        }
        match keys::shortcut_of_key(&key) {
            Err(message) => {
                self.status = Some(message);
                self.dialog = Some(Dialog::CaptureShortcut { first: None });
            }
            Ok(shortcut) if first == Some(shortcut) => {
                match self
                    .db
                    .set_setting(SETTING_RESERVED_SHORTCUT, &shortcut.to_db())
                {
                    Ok(()) => {
                        self.shortcut = shortcut;
                        self.shortcut_stored = true;
                        self.status = Some(format!("Atalho salvo: {}.", shortcut.label()));
                    }
                    Err(err) => self.status = Some(projects::db_error_message(&err)),
                }
            }
            Ok(shortcut) => {
                self.status = None;
                self.dialog = Some(Dialog::CaptureShortcut {
                    first: Some(shortcut),
                });
            }
        }
        Action::None
    }

    fn key_new_ticket(
        &mut self,
        key: KeyEvent,
        project_id: i64,
        item: NewItem,
        mut title: String,
        mut jira_id: String,
        mut focus: TicketField,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Enter => {
                // The project where `a` opened the dialog, not the selection now (a refresh by
                // the end of an agent may have moved it). One gone from the database fails in
                // `create`, which says why, with the dialog open.
                let created = match item {
                    NewItem::Ticket { epic_id } => tickets::create_in_reopening(
                        &self.db, project_id, epic_id, &title, &jira_id,
                    )
                    .map(|(ticket, reopened)| {
                        (
                            epics::with_reopened(
                                tickets::created_message(&ticket),
                                reopened.as_deref(),
                                &ticket.key,
                            ),
                            NodeId::Ticket(ticket.id),
                            epic_id,
                        )
                    }),
                    NewItem::Epic => epics::create(&self.db, project_id, &title, &jira_id)
                        .map(|epic| (epics::created_message(&epic), NodeId::Epic(epic.id), None)),
                };
                match created {
                    Ok((message, node, epic_id)) => {
                        self.status = Some(message);
                        // Select the new node, its branch open: the refresh after the dialog
                        // closes reads it.
                        self.tree.open(NodeId::Module(self.module()));
                        self.tree.open(NodeId::Project(project_id));
                        if let Some(epic) = epic_id {
                            self.tree.open(NodeId::Epic(epic));
                        }
                        self.selected = node;
                        return Action::None;
                    }
                    Err(message) => self.status = Some(message),
                }
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                focus = match focus {
                    TicketField::Title => TicketField::JiraId,
                    TicketField::JiraId => TicketField::Title,
                };
            }
            _ => {
                let field = match focus {
                    TicketField::Title => &mut title,
                    TicketField::JiraId => &mut jira_id,
                };
                edit_text(field, key);
            }
        }
        self.dialog = Some(Dialog::NewTicket {
            project_id,
            item,
            title,
            jira_id,
            focus,
        });
        Action::None
    }

    fn key_edit_title(&mut self, key: KeyEvent, ticket: Ticket, input: String) -> Action {
        self.key_text_field(
            key,
            ticket,
            input,
            |app, ticket, input| {
                app.status = Some(tickets::rename(&app.db, ticket, input)?);
                Ok(None)
            },
            |ticket, input| Dialog::EditTitle { ticket, input },
        )
    }

    fn key_confirm_hide(&mut self, key: KeyEvent, ticket: Ticket) -> Action {
        // Only s/S confirm, as in the removal; any other key cancels.
        if is_yes(key) {
            self.status = Some(match tickets::hide(&self.db, &ticket) {
                Ok(message) | Err(message) => message,
            });
        }
        Action::None
    }

    /// `g` on the node of a ticket or of an epic (NS-38, NS-40): the check of the launcher
    /// (`Action::CheckAgent`), then the menu, only for a visible ticket or epic (and not a ticket
    /// of a hidden epic) of a project available now (read from the disk at the key, like the
    /// Enter on a project). An epic is read again first: another nick may have hidden it.
    fn choose_stage(&mut self, holder: Option<Holder>) -> Action {
        let Some(mut holder) = holder else {
            return Action::None;
        };
        if let Owner::Epic(id) = holder.owner {
            match self.db.get_epic(id) {
                Ok(Some(epic)) => holder = (&epic).into(),
                Ok(None) => {
                    if let Some(epic) = self.epic(id) {
                        self.status = Some(epics::gone_message(epic));
                    }
                    return Action::None;
                }
                Err(err) => {
                    self.status = Some(projects::db_error_message(&err));
                    return Action::None;
                }
            }
        }
        if let Some(refusal) = self.agent_refusal(&holder) {
            self.status = Some(refusal);
            return Action::None;
        }
        let Some(project) = self.project_of_holder(&holder).map(|p| p.path.clone()) else {
            return Action::None;
        };
        self.suite.flow = suite::FlowChecks::Ask;
        self.drop_give_back();
        Action::CheckAgent { project, holder }
    }

    /// The check before the menu (plan D7 of NS-35): the launcher must be a file, and its
    /// `--check` must pass (a failure becomes the alert, with `Nada foi aberto.` on top, and
    /// nothing is stored nor launched). Then the menu of the types the flags of the project offer
    /// (`StageType::menu`; of an epic, only PO and Tech Leader: `StageType::epic_menu`, NS-40).
    pub fn check_agent(
        &mut self,
        project: &Path,
        holder: &Holder,
        launcher: &mut dyn AgentLauncher,
    ) {
        if !self.can_open_agent() {
            return;
        }
        match launcher.check(project) {
            Ok(precheck) => {
                // The JIRA_URL of now (NS-53): the panels follow it from here.
                if let Some(row) = self
                    .rows
                    .iter_mut()
                    .find(|r| r.project.id == holder.project_id)
                {
                    row.jira_url = precheck.jira_url.clone();
                    // NS-57: the jail of the project, for the `l` of its stopped agents.
                    row.jail = Some(precheck.jail);
                }
                let types = types_of(holder.owner, &precheck);
                // NS-96: with a result, or a suite handed over, to give, the type is the Review.
                if matches!(
                    self.suite.flow,
                    suite::FlowChecks::Attached { .. }
                        | suite::FlowChecks::ByAgent { run: Some(_), .. }
                ) && types.contains(&StageType::Review)
                {
                    self.open_engine_step(
                        project.to_path_buf(),
                        holder.clone(),
                        precheck,
                        StageType::Review,
                    );
                    return;
                }
                // NS-108: what goes back is for a Development.
                if self.has_give_back_flow() && types.contains(&StageType::Development) {
                    self.open_engine_step(
                        project.to_path_buf(),
                        holder.clone(),
                        precheck,
                        StageType::Development,
                    );
                    return;
                }
                self.open_type_menu(project.to_path_buf(), holder.clone(), precheck, types);
            }
            Err(message) => self.agent_failed(&message),
        }
    }

    fn can_open_agent(&mut self) -> bool {
        if !self.engines.usable(&self.deps).is_empty() {
            return true;
        }
        self.status = Some(if !self.deps.claude && !self.deps.codex {
            "Não dá para abrir agentes: nenhum motor foi encontrado no PATH. Instale o Claude ou o Codex e abra o nick de novo.".into()
        } else {
            let (missing, disabled) = if self.deps.claude {
                (Engine::Codex, Engine::Claude)
            } else {
                (Engine::Claude, Engine::Codex)
            };
            format!(
                "Não dá para abrir agentes: o {} não está no PATH, e o {} está desativado nas Configurações.",
                missing.key(),
                disabled.label()
            )
        });
        false
    }

    fn program_found(&mut self, engine: Engine) -> bool {
        if self.deps.has(engine) {
            return true;
        }
        self.status = Some(
            match engine {
                Engine::Claude => crate::claude::MISSING_MESSAGE,
                Engine::Codex => crate::codex::MISSING_MESSAGE,
            }
            .into(),
        );
        false
    }

    /// `Action::CheckResume` (NS-39): the `--check` (a failure is the alert "Agente não aberto",
    /// as for `g`), then whether claude still keeps the conversation (`--has-conversation`, out of
    /// the PTY): a missing one opens the warning of the lost conversation and nothing is opened;
    /// a found one is resumed (`resume_agent`), with the jail and the warning of this check, and
    /// the session the conversation went on in (NS-50). The check asks by the effective session
    /// of the agent (`Agent::effective_session`). NS-57: the check gives the jail of the project
    /// to its row (`Row.jail`), and `jail` is the one of this resume.
    pub fn check_resume(
        &mut self,
        project: &Path,
        agent: &Agent,
        jail: ResumeJail,
        launcher: &mut dyn AgentLauncher,
    ) {
        if !self.program_found(agent.engine()) {
            return;
        }
        let precheck = match launcher.check(project) {
            Ok(precheck) => precheck,
            Err(message) => return self.agent_failed(&message),
        };
        if let Some(id) = self.project_id_of_owner(agent.owner)
            && let Some(row) = self.rows.iter_mut().find(|r| r.project.id == id)
        {
            row.jail = Some(precheck.jail);
        }
        let discovered;
        let agent = if agent.engine() == Engine::Codex && agent.resume_session_id.is_none() {
            match self.ensure_codex_session(project, agent, launcher) {
                Ok(agent) => {
                    discovered = agent;
                    &discovered
                }
                Err(message) => {
                    self.status = Some(message);
                    return;
                }
            }
        } else {
            agent
        };
        match launcher.has_conversation(project, agent.effective_session(), agent.engine()) {
            Err(message) => self.agent_failed(&message),
            Ok(Some(latest)) => {
                self.resume_agent(project, agent, &latest, precheck, jail, launcher);
            }
            Ok(None) => {
                if let Some(holder) = self.holder_of_agent(agent) {
                    self.dialog = Some(Dialog::ConversationLost {
                        project: project.to_path_buf(),
                        agent: agent.clone(),
                        holder,
                        precheck,
                    });
                }
            }
        }
        // This runs from the loop, not from `handle_key`: a resume refused (the row changed
        // after the key) reads the tree again, so the node shows the state the bar talks about
        // (review of the NS-39, point 4). A resumed one was read by `start_running`.
        if self.agent(agent.id).is_none() && self.dialog.is_none() {
            self.refresh_tree();
        }
    }

    fn ensure_codex_session(
        &self,
        project: &Path,
        agent: &Agent,
        launcher: &mut dyn AgentLauncher,
    ) -> Result<Agent, String> {
        use crate::codex::index::Lookup;
        use crate::db::CodexSessionSet;

        let reread = || {
            self.db
                .get_agent(agent.id)
                .map_err(|err| projects::db_error_message(&err))?
                .ok_or_else(|| agents::gone_message(&agent.name))
        };
        let current = reread()?;
        if current.resume_session_id.is_some() {
            return Ok(current);
        }
        let lookup = launcher
            .codex_session(project, &agent.session_id)
            .map_err(|error| agents::codex_session_missing(agent, &printable(&error)))?;
        let reason = match lookup.result {
            Lookup::Found(session) => {
                match self
                    .db
                    .set_codex_session(agent.id, &session)
                    .map_err(|err| projects::db_error_message(&err))?
                {
                    CodexSessionSet::Set | CodexSessionSet::AlreadySet => return reread(),
                    CodexSessionSet::Gone => return Err(agents::gone_message(&agent.name)),
                    CodexSessionSet::Taken => {
                        let owner = self
                            .db
                            .agent_with_session(&session)
                            .map_err(|err| projects::db_error_message(&err))?;
                        return Err(agents::codex_session_taken(agent, &session, owner.as_ref()));
                    }
                }
            }
            Lookup::NoIndex => format!(
                "o índice do codex ({}) não existe",
                printable(&lookup.path.display().to_string())
            ),
            Lookup::Unreadable(error) => format!(
                "não consegui ler o índice do codex ({}): o formato pode ter mudado numa versão nova do codex",
                printable(&error),
            ),
            Lookup::NotFound => format!(
                "nenhuma sessão do índice do codex tem o marcador {} nesta pasta",
                printable(&crate::codex::marker(&agent.session_id)),
            ),
            Lookup::Ambiguous(count) => {
                format!("{count} sessões do codex têm o marcador do agente")
            }
        };
        Err(agents::codex_session_missing(agent, &reason))
    }

    /// Discover the session after the PTY stopped so Codex has had time to index its prompt.
    pub fn record_codex_session(&mut self, id: i64, launcher: &mut dyn AgentLauncher) {
        let agent = match self.db.get_agent(id) {
            Ok(Some(agent))
                if agent.engine() == Engine::Codex && agent.resume_session_id.is_none() =>
            {
                agent
            }
            Ok(_) => return,
            Err(err) => {
                self.append_status(&projects::db_error_message(&err));
                return;
            }
        };
        let owner_project = match agent.owner {
            Owner::Ticket(id) => self
                .db
                .get_ticket(id)
                .map(|row| row.map(|ticket| ticket.project_id)),
            Owner::Epic(id) => self
                .db
                .get_epic(id)
                .map(|row| row.map(|epic| epic.project_id)),
        };
        let project_id = match owner_project {
            Ok(Some(id)) => id,
            Ok(None) => return,
            Err(error) => {
                self.append_status(&projects::db_error_message(&error));
                return;
            }
        };
        let Some(project) = self.project_row(project_id) else {
            return;
        };
        if let Err(message) = self.ensure_codex_session(&project.project.path, &agent, launcher) {
            self.append_status(&message);
        }
    }

    /// NS-107, D6: show skipped mounts now and again when the newly started agent ends.
    fn launch_warnings(&mut self, warnings: Vec<String>) {
        for warning in warnings {
            self.append_status(&warning);
            if let Some(agent) = self.agents.last_mut() {
                match &mut agent.warning {
                    Some(w) => {
                        w.push('\n');
                        w.push_str(&warning)
                    }
                    None => agent.warning = Some(warning),
                }
            }
        }
    }

    fn append_status(&mut self, message: &str) {
        match &mut self.status {
            Some(status) => {
                status.push(' ');
                status.push_str(message);
            }
            None => self.status = Some(message.to_string()),
        }
    }

    /// The ticket or the epic of `agent` (NS-40: by its owner), read from the database now; when
    /// it is gone (or the database fails), the status bar says why and there is none.
    fn holder_of_agent(&mut self, agent: &Agent) -> Option<Holder> {
        let read = match agent.owner {
            Owner::Ticket(id) => self.db.get_ticket(id).map(|t| t.as_ref().map(Holder::from)),
            Owner::Epic(id) => self.db.get_epic(id).map(|e| e.as_ref().map(Holder::from)),
        };
        match read {
            Ok(Some(holder)) => Some(holder),
            Ok(None) => {
                self.status = Some(agents::gone_message(&agent.name));
                None
            }
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                None
            }
        }
    }

    /// Resumes `agent` in its own conversation (NS-39), with the cwd at `project` and the jail
    /// and the warning of `check` (not run again: the launch repeats the checks in bash, with the
    /// config of now). Its lock is taken and its row goes back to `active` (`agents::resume`),
    /// then the PTY starts with `Launch::Resume`: its stage, the ticket key it was opened with
    /// (`agents::opened_key`) and the key of its ticket now, so the launcher tells it when the
    /// folder of the ticket changed. Its name is the one stored. A failing start stops it again
    /// and releases the lock, as `open_agent`; a started one runs as an opened one
    /// (`start_running`). NS-50: `latest` is the session the conversation went on in; the resume
    /// stores it (the lock stays the one of the session of the opening) and the PTY resumes the
    /// effective session of the row read again. The bar says when it changed, or when another
    /// agent has it already. NS-57: `jail` is the jail of this resume (`Off`: `--no-jail`, and the
    /// agent runs released); the bar says when it was released or jailed again.
    pub fn resume_agent(
        &mut self,
        project: &Path,
        agent: &Agent,
        latest: &str,
        check: Precheck,
        jail: ResumeJail,
        launcher: &mut dyn AgentLauncher,
    ) {
        let Some(stage) = agents::Stage::from_key(&agent.stage) else {
            self.status = Some(format!(
                "O agente {} tem uma etapa que este nick não conhece ({}).",
                agent.name,
                printable(&agent.stage)
            ));
            return;
        };
        let Some(holder) = self.holder_of_agent(agent) else {
            return;
        };
        // NS-61, D7: the ticket read now (`holder_of_agent`); rejected, nothing is resumed.
        if holder.rejected {
            self.status = Some(tickets::REJECTED_AGENT_MESSAGE.into());
            return;
        }
        let Some(agents_dir) = self.agents_dir.as_deref() else {
            self.status = Some(NO_LOCKS_DIR_MESSAGE.into());
            return;
        };
        let (applied, label) = match self.db.agent_choice(agent.id) {
            Ok(choice) => choice,
            Err(e) => {
                self.status = Some(projects::db_error_message(&e));
                return;
            }
        };
        let applied = match crate::stage_models::project(project, stage, agent.engine(), applied) {
            Ok(run) => run,
            Err(message) => {
                self.status = Some(message);
                return;
            }
        };
        let (record, swap) = match agents::resume(&self.db, agents_dir, agent, latest) {
            Ok(resumed) => resumed,
            Err(message) => {
                self.status = Some(message);
                return;
            }
        };
        let opened = agents::opened_key(&record.agent);
        let reads = match projects::read_links(&self.db, holder.project_id) {
            Ok(r) => r,
            Err(e) => {
                self.spawn_failed(record, SpawnError::Refused(projects::db_error_message(&e)));
                return;
            }
        };
        let with = self.resume_message(agent.id);
        let launch = Launch::Resume {
            reads: &reads,
            variant: applied.as_ref(),
            stage,
            engine: record.agent.engine(),
            opened_key: opened.as_deref(),
            holder_key: holder_key(&holder),
            jail_off: jail == ResumeJail::Off,
            last_jail: record.agent.last_jail,
            message: with.as_ref().map(|with| with.message.as_bytes()),
        };
        let id = record.agent.id;
        let name = record.agent.name.clone();
        let session_id = record.agent.effective_session().to_string();
        let warnings =
            match launcher.spawn(project, id, &session_id, &name, label.as_deref(), launch) {
                Ok(w) => w,
                Err(err) => {
                    self.spawn_failed(record, err);
                    return;
                }
            };
        // Review NS-57, P2: the message of the jail it runs in now (the check of this resume),
        // not the one asked: back in a project whose jail is off now, it runs out of it.
        let project_jail = check.jail;
        let jail_write = self.start_running(
            record,
            name.clone(),
            &holder,
            check,
            jail == ResumeJail::Off,
            None,
            applied.as_ref(),
        );
        let mut message = match jail {
            ResumeJail::AsConfig => format!("O agente {name} foi retomado."),
            ResumeJail::Off => format!("O agente {name} foi retomado fora da jail."),
            ResumeJail::BackIn if project_jail => format!("O agente {name} foi retomado na jail."),
            ResumeJail::BackIn => format!(
                "O agente {name} foi retomado fora da jail: a jail do projeto está desligada \
                 agora."
            ),
        };
        match swap {
            SessionSwap::Same => {}
            SessionSwap::Swapped => message.push_str(&format!(
                " A conversa tinha continuado em outra sessão do claude ({}), e o nick passou a \
                 usá-la.",
                printable(latest)
            )),
            SessionSwap::Taken => message.push_str(&format!(
                " A conversa continuou na sessão {} do claude, mas outro agente deste nick já usa \
                 essa sessão: a retomada seguiu pela sessão guardada.",
                printable(latest)
            )),
        }
        if opened.as_deref().is_some_and(|key| key != holder.key) {
            message.push_str(&format!(
                " Ele foi avisado de que a pasta agora é {}.",
                docs::dir_text(&holder.key)
            ));
        }
        self.status = Some(message);
        self.launch_warnings(warnings);
        if let Err(err) = jail_write {
            self.append_status(&projects::db_error_message(&err));
        }
        if let Some(with) = with {
            self.resumed_with(&with);
        }
    }

    /// The keys of the warning of a lost conversation (NS-39): `a` archives (no second
    /// question), `n` opens the menu "Abrir agente" of the types of the stage of the agent that
    /// the flags offer, with the precheck of the resume (no second `--check`; a hidden ticket or
    /// epic is refused as by `g`), Esc closes writing nothing; any other key keeps it.
    fn key_conversation_lost(
        &mut self,
        key: KeyEvent,
        project: PathBuf,
        agent: Agent,
        holder: Holder,
        precheck: Precheck,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Char('a') => {
                self.status = Some(match agents::archive(&self.db, &agent) {
                    Ok(message) | Err(message) => message,
                });
            }
            KeyCode::Char('n') if let Some(refusal) = self.hidden_refusal(&holder) => {
                self.status = Some(refusal);
            }
            KeyCode::Char('n') if holder.rejected => {
                self.status = Some(tickets::REJECTED_AGENT_MESSAGE.into());
            }
            KeyCode::Char('n') => {
                if !self.can_open_agent() {
                    return Action::None;
                }
                let types: Vec<StageType> = types_of(holder.owner, &precheck)
                    .into_iter()
                    .filter(|kind| kind.stage().key() == agent.stage)
                    .collect();
                if types.is_empty() {
                    self.status = Some(format!(
                        "Nenhum tipo de agente da etapa {} está disponível neste projeto.",
                        printable(&tickets::stage_label(&agent.stage))
                    ));
                } else {
                    self.status = None;
                    self.suite.flow = suite::FlowChecks::Ask;
                    self.drop_give_back();
                    self.open_type_menu(project, holder, precheck, types);
                }
            }
            _ => {
                self.dialog = Some(Dialog::ConversationLost {
                    project,
                    agent,
                    holder,
                    precheck,
                });
            }
        }
        Action::None
    }

    /// The launch of `record` failed: its row is ended and its lock released (`agents::end`).
    /// NS-81, C3: a refusal of the launcher (`SpawnError::Refused`, after the check) is the alert
    /// "Agente não aberto", as a failed check; a failure of the PTY stays on the bar. An error of
    /// the database follows the message, in either.
    fn spawn_failed(&mut self, record: agents::OpenAgent, err: SpawnError) {
        let ended = agents::end(&self.db, record).err();
        match err {
            SpawnError::Refused(message) => {
                let message = match ended {
                    Some(db) => format!("{message}\n\n{db}"),
                    None => message,
                };
                self.agent_failed(&message);
            }
            SpawnError::Pty(err) => {
                let mut message = format!("Não consegui abrir o agente: {err}.");
                if let Some(db) = ended {
                    message = format!("{message} {db}");
                }
                self.status = Some(message);
            }
        }
    }

    /// The alert of an agent not opened (a failing check, render or launch: NS-81, C3), with
    /// `Nada foi aberto.` first: the error of the jail is long, and a short terminal cuts the end
    /// of the alert.
    fn agent_failed(&mut self, message: &str) {
        self.dialog = Some(Dialog::AgentError {
            message: format!("Nada foi aberto.\n\n{message}"),
        });
    }

    fn open_engine_step(
        &mut self,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
    ) -> Action {
        // NS-70: the engine first (then the session, NS-62; `Sessão nova` is the form
        // of before). Its warnings are read now: the ui reads no disk.
        let codex_dir = project.join(".codex").is_dir();
        // An error of the database stops here, on the bar (review of the NS-70,
        // finding 6): read as "no agent", the warning would be lost without a word.
        let sibling = match self.db.has_agent_of_stage(holder.owner, kind.stage().key()) {
            Ok(sibling) => sibling,
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                return Action::None;
            }
        };
        let suggestion = match kind {
            StageType::Development => {
                let assessment = if holder.provisional {
                    Assessment::NoPlan
                } else {
                    docs::read_plan(&project, &holder.key)
                        .map_or(Assessment::NoPlan, |plan| complexity::parse(&plan))
                };
                Some(complexity::suggest(assessment))
            }
            StageType::Review => {
                match self
                    .db
                    .last_engine_of_stage(holder.owner, agents::Stage::Development.key())
                {
                    Ok(last) => Some(suggestion::for_review(
                        last,
                        self.engines.preferred(&self.deps),
                    )),
                    Err(err) => {
                        self.status = Some(projects::db_error_message(&err));
                        return Action::None;
                    }
                }
            }
            _ => None,
        };
        let engines = self.engines.active(&self.deps);
        let target = self
            .engines
            .target(suggestion.as_ref().map(|s| s.engine), &self.deps);
        let selected = self.engines.preselect(target, &self.deps);
        let index = engines
            .iter()
            .position(|&e| Some(e) == selected)
            .unwrap_or(0);
        self.dialog = Some(Dialog::ChooseEngine {
            engines,
            suggestion,
            project,
            holder,
            precheck,
            kind,
            index,
            codex_dir,
            sibling,
        });
        Action::None
    }

    fn open_type_menu(
        &mut self,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        types: Vec<StageType>,
    ) {
        if stages::roles(&types).len() == 1 {
            self.open_role(project, holder, precheck, types, None);
        } else {
            self.dialog = Some(Dialog::ChooseRole {
                project,
                holder,
                precheck,
                types,
                index: 0,
            });
        }
    }

    fn open_role(
        &mut self,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        types: Vec<StageType>,
        back: Option<usize>,
    ) -> Action {
        if let [kind] = types.as_slice() {
            return self.open_engine_step(project, holder, precheck, *kind);
        }
        self.dialog = Some(Dialog::ChooseType {
            project,
            holder,
            precheck,
            types,
            index: 0,
            back,
        });
        Action::None
    }

    fn key_choose_role(
        &mut self,
        key: KeyEvent,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        types: Vec<StageType>,
        mut index: usize,
    ) -> Action {
        let roles = stages::roles(&types);
        match key.code {
            KeyCode::Esc => return Action::None,
            KeyCode::Enter => {
                if let Some(&role) = roles.get(index) {
                    return self.open_role(
                        project,
                        holder,
                        precheck,
                        stages::types_of_role(&types, role),
                        Some(index),
                    );
                }
            }
            KeyCode::Up | KeyCode::Char('k') => index = index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                index = (index + 1).min(roles.len().saturating_sub(1))
            }
            _ => {}
        }
        self.dialog = Some(Dialog::ChooseRole {
            project,
            holder,
            precheck,
            types,
            index,
        });
        Action::None
    }

    #[allow(clippy::too_many_arguments)]
    fn key_choose_type(
        &mut self,
        key: KeyEvent,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        types: Vec<StageType>,
        mut index: usize,
        back: Option<usize>,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                if let Some(index) = back {
                    let types = types_of(holder.owner, &precheck);
                    self.dialog = Some(Dialog::ChooseRole {
                        project,
                        holder,
                        precheck,
                        types,
                        index,
                    });
                }
                return Action::None;
            }
            KeyCode::Enter => {
                if let Some(kind) = types.get(index).copied() {
                    return self.open_engine_step(project, holder, precheck, kind);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => index = index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                index = (index + 1).min(types.len().saturating_sub(1));
            }
            _ => {}
        }
        self.dialog = Some(Dialog::ChooseType {
            back,
            project,
            holder,
            precheck,
            types,
            index,
        });
        Action::None
    }

    /// The choice of the session after the type (NS-62, D1): `Sessão nova` (0) opens the form
    /// exactly as the Enter on the type opened it before (the same values, `plan_missing` and
    /// link of the check of this `g`); `Vincular sessão existente` (1) opens the empty field of the
    /// id; Esc closes it writing nothing.
    /// NS-92: writes the standard and the templates of quality of the stacks of the project
    /// (its STACK_DESCRIPTION, by the reader, and its files) to the folder of the ticket of
    /// migration `key`: the line of the bar, with the stacks chosen and the warnings of the
    /// choice, or the error.
    fn write_migration_files(&mut self, project: &Path, key: &str) -> String {
        let description = (self.config_reader)(project)
            .ok()
            .and_then(|config| {
                config
                    .values
                    .into_iter()
                    .find(|(name, _)| *name == "STACK_DESCRIPTION")
            })
            .map(|(_, value)| String::from_utf8_lossy(&value).into_owned())
            .unwrap_or_default();
        let selection = crate::stacks::select(project, &description);
        if let Err(err) =
            docs::write_migration_standard(project, key, &crate::stacks::document(&selection))
        {
            return err;
        }
        let names = if selection.stacks.is_empty() {
            "nenhuma".to_string()
        } else {
            selection.stacks.join(", ")
        };
        let mut line = format!(
            "Modelos de qualidade em {}: {names}.",
            docs::migration_quality_path(key)
        );
        for warning in crate::stacks::warnings(&selection) {
            line.push(' ');
            line.push_str(&warning);
        }
        line
    }

    #[allow(clippy::too_many_arguments)]
    fn key_choose_session(
        &mut self,
        key: KeyEvent,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        engine: Engine,
        suggestion: Option<Suggestion>,
        mut index: usize,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Enter if index == 0 => {
                self.status = None;
                // The link from the check of this `g` (NS-53), never from the row.
                let link = tickets::jira_link(
                    precheck.jira_url.as_deref(),
                    &holder.key,
                    holder.provisional,
                );
                let mut values = kind.initial_values(&holder.key, link.as_deref());
                // NS-92: the ticket of migration comes with its brief for the Tech Leader (NS-94:
                // the brief of its kind, migration or cleanup).
                if let Owner::Ticket(id) = holder.owner {
                    match self.db.instruction_kind(id) {
                        // The standard the brief points to, from this nick (piloto do siga).
                        Ok(Some(instruction)) => {
                            if tickets::fill_migration_form(
                                kind,
                                &mut values,
                                &holder.title,
                                &instruction.brief(),
                            ) {
                                self.status =
                                    Some(self.write_migration_files(&project, &holder.key));
                            }
                        }
                        Ok(None) => {}
                        Err(err) => self.status = Some(projects::db_error_message(&err)),
                    }
                }
                let (definitions, warnings) = crate::variants::load_all(&project);
                let fresh: Vec<_> = warnings
                    .into_iter()
                    .filter(|w| {
                        self.variants_warned
                            .insert(format!("{}\0{w}", project.display()))
                    })
                    .collect();
                if !fresh.is_empty() {
                    self.status = Some(fresh.join(" · "));
                }
                let candidates: Vec<_> =
                    crate::variants::candidates(&definitions, kind.stage(), engine)
                        .into_iter()
                        .cloned()
                        .collect();
                let form = Dialog::StageForm {
                    variant: Default::default(),
                    suggestion,
                    plan_missing: plan_missing(&project, kind, &values),
                    values,
                    project,
                    holder,
                    precheck,
                    kind,
                    engine,
                    focus: 0,
                };
                if candidates.is_empty() {
                    self.open_form(form);
                } else {
                    let n = candidates.len() + 1;
                    let drawn = if let Some(draw) = &mut self.draw {
                        draw(n)
                    } else {
                        match self.db.random_below(n) {
                            Ok(i) => i,
                            Err(e) => {
                                self.status = Some(projects::db_error_message(&e));
                                return Action::None;
                            }
                        }
                    };
                    self.dialog = Some(Dialog::VariantDraw {
                        form: Box::new(form),
                        candidates,
                        drawn,
                        index: 0,
                    });
                }
                return Action::None;
            }
            KeyCode::Enter => {
                self.status = None;
                // NS-108: a linked session has no prompt to take the message.
                if self.has_give_back_flow() {
                    self.drop_give_back();
                    self.status = Some("A sessão vinculada não recebe a devolução.".into());
                }
                self.dialog = Some(Dialog::LinkSession {
                    engine,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    input: String::new(),
                });
                return Action::None;
            }
            KeyCode::Up | KeyCode::Char('k') => index = 0,
            KeyCode::Down | KeyCode::Char('j') => index = 1,
            _ => {}
        }
        self.dialog = Some(Dialog::ChooseSession {
            suggestion,
            project,
            holder,
            precheck,
            kind,
            engine,
            index,
        });
        Action::None
    }

    /// The step Motor (NS-70, decision P2 of the plan), after the type: ↑/↓ choose among
    /// the active engines. A missing program leaves the step open.
    fn key_choose_engine(&mut self, key: KeyEvent, mut step: ChooseEngineStep) -> Action {
        let last = step.engines.len() - 1;
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Enter => {
                let engine = step.engines[step.index.min(last)];
                if self.program_found(engine) {
                    self.status = None;
                    self.dialog = Some(Dialog::ChooseSession {
                        suggestion: step.suggestion,
                        project: step.project,
                        holder: step.holder,
                        precheck: step.precheck,
                        kind: step.kind,
                        engine,
                        index: 0,
                    });
                    return Action::None;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => step.index = step.index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => step.index = (step.index + 1).min(last),
            _ => {}
        }
        self.dialog = Some(Dialog::ChooseEngine {
            engines: step.engines,
            suggestion: step.suggestion,
            project: step.project,
            holder: step.holder,
            precheck: step.precheck,
            kind: step.kind,
            index: step.index,
            codex_dir: step.codex_dir,
            sibling: step.sibling,
        });
        Action::None
    }

    /// The field of the session to link (NS-62): Enter trims the pasted text at the ends (D3:
    /// `stages::trim_read`, nothing else is normalized) and refuses, with the field open and the
    /// text kept, an id that is not a lowercase UUID (`launch::is_session_id`) or that is already
    /// the session of an agent, of any project and state (D4, `Db::agent_with_session`, named).
    /// Then the check of the launcher (`Action::CheckLink`). Esc closes it writing nothing.
    #[allow(clippy::too_many_arguments)]
    fn key_link_session(
        &mut self,
        key: KeyEvent,
        project: PathBuf,
        holder: Holder,
        precheck: Precheck,
        kind: StageType,
        engine: Engine,
        suggestion: Option<Suggestion>,
        mut input: String,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Enter => {
                let session = stages::trim_read(&input).to_string();
                if !launch::is_session_id(session.as_bytes()) {
                    self.status = Some(INVALID_LINK_ID_MESSAGE.into());
                } else {
                    match self.db.agent_with_session(&session) {
                        Ok(Some(agent)) => {
                            self.status = Some(agents::owned_message(&session, Some(&agent)));
                        }
                        Ok(None) => {
                            self.status = None;
                            return Action::CheckLink {
                                engine,
                                suggestion,
                                project,
                                holder,
                                kind,
                                session,
                                precheck,
                            };
                        }
                        Err(err) => self.status = Some(projects::db_error_message(&err)),
                    }
                }
            }
            _ => {
                edit_text(&mut input, key);
            }
        }
        self.dialog = Some(Dialog::LinkSession {
            engine,
            suggestion,
            project,
            holder,
            precheck,
            kind,
            input,
        });
        Action::None
    }

    /// `Action::CheckLink` (NS-62), from the loop, in the mold of `check_resume`: claude and the
    /// launcher must be found, then `--link-check` (out of the PTY; a failure is the alert "Agente
    /// não aberto"). A conversation missing from the claude folder of the project, whose cwd can't
    /// be read or is another folder is refused on the bar, with the field reopened with the id.
    /// A ready one changed less than `LINK_RECENT_SECS` ago asks first
    /// (`Dialog::ConfirmLinkInUse`); otherwise it opens by `open_agent` with `Opening::Linked`
    /// (the stage of `kind`: a resume has no prompt, and the type is not stored).
    #[allow(clippy::too_many_arguments)]
    pub fn check_link(
        &mut self,
        project: &Path,
        holder: &Holder,
        kind: StageType,
        engine: Engine,
        session: &str,
        precheck: Precheck,
        suggestion: Option<Suggestion>,
        launcher: &mut dyn AgentLauncher,
    ) {
        if !self.program_found(engine) {
            return;
        }
        let shown = || printable(&project.display().to_string());
        let (location, format) = match engine {
            Engine::Claude => ("na pasta do claude deste projeto", "arquivo do claude"),
            Engine::Codex => ("no índice do codex deste projeto", "índice do codex"),
        };
        let refusal = match launcher.link_check(project, session, engine) {
            Err(message) => return self.agent_failed(&message),
            Ok(LinkCheck::Missing) => format!(
                "Não achei a conversa {} {location}. Confira o ID e se a \
                 conversa foi aberta em {}.",
                printable(session),
                shown()
            ),
            Ok(LinkCheck::UnknownCwd) => format!(
                "Não consegui ler a pasta (cwd) gravada na conversa {}: o formato do {format} pode ter mudado. Nada foi vinculado.",
                printable(session)
            ),
            Ok(LinkCheck::OtherCwd(cwd)) => format!(
                "A conversa {} foi aberta em {}, e não em {}. O nick só vincula conversas do \
                 próprio projeto.",
                printable(session),
                printable(&cwd),
                shown()
            ),
            Ok(LinkCheck::Ready { latest, age }) if age < LINK_RECENT_SECS => {
                self.dialog = Some(Dialog::ConfirmLinkInUse {
                    engine,
                    suggestion,
                    project: project.to_path_buf(),
                    holder: holder.clone(),
                    precheck,
                    kind,
                    session: session.to_string(),
                    latest,
                    age,
                });
                return;
            }
            Ok(LinkCheck::Ready { latest, .. }) => {
                let opening = Opening::Linked {
                    engine,
                    suggestion: suggestion.as_ref(),
                    stage: kind.stage(),
                    session,
                    latest: &latest,
                };
                self.open_agent(project, holder, opening, precheck, launcher);
                // From the loop, not from `handle_key`: a link refused at the opening reads
                // the tree again, as `check_resume` does.
                if self.dialog.is_none() && self.focus == Focus::List {
                    self.refresh_tree();
                }
                return;
            }
        };
        self.status = Some(refusal);
        self.dialog = Some(Dialog::LinkSession {
            engine,
            suggestion,
            project: project.to_path_buf(),
            holder: holder.clone(),
            precheck,
            kind,
            input: session.to_string(),
        });
    }

    fn key_stage_form(
        &mut self,
        key: KeyEvent,
        of: FormOf,
        mut values: Vec<String>,
        mut focus: usize,
    ) -> Action {
        let kind = of.kind;
        let fields = kind.fields();
        let count = fields.len();
        let mut action = Action::None;
        match key.code {
            KeyCode::Esc => {
                // Nothing was written: the log only exists after --render.
                self.status = None;
                return Action::None;
            }
            KeyCode::Tab | KeyCode::Down => focus = (focus + 1) % count,
            KeyCode::BackTab | KeyCode::Up => focus = (focus + count - 1) % count,
            KeyCode::Enter if fields[focus].input == Input::Editor => {
                action = Action::EditDescription;
            }
            KeyCode::Enter => action = submit_form(kind, &values, &mut focus, &mut self.status),
            // An editor field is not typed into: Enter opens the editor.
            _ if fields[focus].input == Input::Line => {
                edit_text(&mut values[focus], key);
            }
            _ => {}
        }
        self.dialog = Some(Dialog::StageForm {
            variant: of.variant,
            suggestion: of.suggestion,
            plan_missing: plan_missing(&of.project, kind, &values),
            project: of.project,
            holder: of.holder,
            precheck: of.precheck,
            kind,
            engine: of.engine,
            values,
            focus,
        });
        action
    }

    /// `Action::EditDescription`: the editor on the focused field of the form, with its current
    /// text (plan D8 of NS-35). A text fills the field and the focus goes to the next one; an
    /// empty file (or one with only line breaks) leaves it empty: on a required field with the
    /// message of `read_via_editor`, and the operator decides (Enter opens it again, Esc gives
    /// up: unlike the script, no loop); on an optional one (NS-67, D6) with no message, the focus
    /// going on as with a text. `AnyOf` behaves like an optional field here; the group is
    /// checked on submission. An editor that does not open says why. A form with no line field
    /// (the PO discussion, NS-67, D7) has no Enter to send it: a text saved goes on to the send
    /// (`submit_form`, the action of the Enter on a line field), which the loop carries out.
    pub fn edit_description(&mut self, runner: &mut dyn EditorRunner) -> Action {
        let Some(Dialog::StageForm {
            kind,
            values,
            focus,
            ..
        }) = self.dialog.as_mut()
        else {
            return Action::None;
        };
        let kind = *kind;
        let fields = kind.fields();
        let Some(field) = fields.get(*focus).filter(|f| f.input == Input::Editor) else {
            return Action::None;
        };
        let label = stages::field_label(field, "");
        match runner.edit(&label, &values[*focus]) {
            EditorOutcome::Text(text) if !text.is_empty() => {
                values[*focus] = text;
                self.status = None;
                if fields.iter().all(|f| f.input != Input::Line) {
                    return submit_form(kind, values, focus, &mut self.status);
                }
                *focus = (*focus + 1) % fields.len();
            }
            EditorOutcome::Text(_) | EditorOutcome::Empty
                if matches!(field.rule, Rule::Optional | Rule::AnyOf) =>
            {
                values[*focus].clear();
                *focus = (*focus + 1) % fields.len();
                self.status = None;
            }
            EditorOutcome::Text(_) | EditorOutcome::Empty => {
                values[*focus].clear();
                self.status = Some("Esse campo é obrigatório, tente de novo.".into());
            }
            EditorOutcome::Failed { editor, error } => {
                self.status = Some(format!("Não consegui abrir o editor {editor}: {error}."));
            }
        }
        Action::None
    }

    /// `Action::RenderPrompt`: `launcher::render` with the answers of the form (the prompt is
    /// built by the launcher, into its log: by prompt.rs). A failure
    /// becomes the alert, with `Nada foi aberto.` on top; a success opens the preview. From a
    /// preview whose result changed (NS-96), the same prompt with the result of now.
    pub fn render_prompt(&mut self, launcher: &mut dyn AgentLauncher) {
        let (variant, suggestion, project, holder, precheck, kind, engine, answers) =
            match self.dialog.clone() {
                Some(Dialog::StageForm {
                    variant,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    engine,
                    values,
                    ..
                }) => {
                    let answers = match stages::render_args(kind, &values) {
                        Ok(answers) => answers,
                        Err(refusal) => {
                            self.status = Some(refusal.message);
                            return;
                        }
                    };
                    (
                        variant, suggestion, project, holder, precheck, kind, engine, answers,
                    )
                }
                Some(Dialog::ConfirmPrompt {
                    variant,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    engine,
                    ..
                }) if let Some(shown) = self
                    .preview_again()
                    .or_else(|| self.give_back_preview_again()) =>
                {
                    (
                        variant,
                        suggestion,
                        project,
                        holder,
                        precheck,
                        kind,
                        engine,
                        shown.answers,
                    )
                }
                _ => return,
            };
        // NS-96: the result of the suite, or where it will be.
        let checks = match self.flow_summary(kind) {
            Ok(checks) => checks,
            Err(message) => return self.agent_failed(&message),
        };
        let request = RenderRequest {
            template: variant
                .selected()
                .and_then(|v| v.templates.get(&kind).cloned()),
            kind,
            answers,
            logs_dir: self.prompt_logs_of(&holder),
            checks,
            giveback: self.flow_give_back(kind),
        };
        self.keep_request(&request);
        match launcher.render(&project, &request) {
            Ok(rendered) => {
                self.give_back_previewed(request, &rendered.prompt);
                self.dialog = Some(Dialog::ConfirmPrompt {
                    variant,
                    suggestion,
                    project,
                    holder,
                    precheck,
                    kind,
                    engine,
                    rendered,
                    scroll: 0,
                });
            }
            Err(message) => self.agent_failed(&message),
        }
    }

    fn scroll_page(&self, key: KeyEvent, scroll: usize) -> usize {
        let (rows, max) = self.prompt_window;
        let page = rows.max(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => scroll + 1,
            KeyCode::PageUp => scroll.saturating_sub(page),
            KeyCode::PageDown => scroll + page,
            KeyCode::Home => 0,
            KeyCode::End => max,
            _ => scroll,
        }
        .min(max)
    }

    fn key_confirm_prompt(
        &mut self,
        key: KeyEvent,
        of: FormOf,
        rendered: Rendered,
        mut scroll: usize,
    ) -> Action {
        if is_yes(key) {
            // NS-96: what opens is what the preview showed; a result that changed is shown first.
            const SUITE_CHANGED: &str = "O que a prévia mostrava da suíte mudou (o código ou os \
                                         comandos?): confira de novo e confirme.";
            let outdated = match self.preview_outdated(of.kind, &of.project) {
                Ok(false) => self.give_back_outdated(of.kind),
                Ok(true) => Ok(Some(SUITE_CHANGED.into())),
                Err(message) => Err(message),
            };
            match outdated {
                Ok(None) => {}
                Ok(Some(message)) => {
                    self.status = Some(message);
                    self.dialog = Some(Dialog::ConfirmPrompt {
                        variant: of.variant,
                        suggestion: of.suggestion,
                        project: of.project,
                        holder: of.holder,
                        precheck: of.precheck,
                        kind: of.kind,
                        engine: of.engine,
                        rendered,
                        scroll: 0,
                    });
                    return Action::RenderPrompt;
                }
                Err(message) => {
                    self.agent_failed(&message);
                    return Action::None;
                }
            }
            // NS-96: the Review waits for its suite, or gets the result of one.
            let given = |run, handover: Handover| ReviewChecks {
                run,
                handover,
                delivered: handover.is_in(&rendered.prompt),
                front: true,
            };
            let checks = match self.take_flow(of.kind) {
                suite::FlowChecks::Run {
                    suite,
                    request: Some(request),
                } => {
                    self.open_after_checks(of, &suite, *request);
                    return Action::None;
                }
                suite::FlowChecks::Attached { run, .. } => Some(given(Some(run), Handover::Result)),
                suite::FlowChecks::ByAgent { run, .. } => Some(given(run, Handover::Request)),
                suite::FlowChecks::Ask | suite::FlowChecks::Run { request: None, .. } => None,
            };
            self.confirm_give_back_flow(&rendered.prompt);
            return Action::OpenAgent {
                checks,
                variant: of.variant,
                suggestion: of.suggestion,
                project: of.project,
                holder: of.holder,
                kind: of.kind,
                engine: of.engine,
                log: rendered.log,
                precheck: of.precheck,
            };
        }
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('n')) {
            // The text of the old menu: the log stays where --render wrote it.
            self.status = Some(format!(
                "Cancelado. O prompt gerado continua salvo em: {}",
                rendered.log.display()
            ));
            return Action::None;
        }
        scroll = self.scroll_page(key, scroll);
        self.dialog = Some(Dialog::ConfirmPrompt {
            variant: of.variant,
            suggestion: of.suggestion,
            project: of.project,
            holder: of.holder,
            precheck: of.precheck,
            kind: of.kind,
            engine: of.engine,
            rendered,
            scroll,
        });
        Action::None
    }

    fn key_agent_error(&mut self, key: KeyEvent, message: String) -> Action {
        if !matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
            self.dialog = Some(Dialog::AgentError { message });
        }
        Action::None
    }

    /// Opens a new agent for `holder` with the cwd at `project`, and the jail and the warning of
    /// `precheck` (plan D9 of NS-33, D7 of NS-35): the check is not run again (the launch repeats
    /// the checks in bash). With `Opening::Prompt` it is of the type `kind`, with the prompt of
    /// `log` (confirmed on the preview): it generates the session ID and the name (the stage of the
    /// type and the ID of the ticket), takes the lock and stores the `active` row (agents.rs), and
    /// only then starts the PTY (`Launch::New`). NS-62, D9: with `Opening::Linked` the session is
    /// the one pasted, with no new ID: `agents::link` takes its lock and stores the new row only
    /// when no agent has the session nor the last one of its chain, and the PTY resumes the
    /// effective session of the row (`Launch::Resume`, with the key of now as the key of the
    /// opening: no notice of a new ID). A failing start ends the row and releases the lock. The
    /// agent joins the running ones, its node is selected (its branches open), and it is shown
    /// with the focus on its terminal. An agent of a ticket, once started, advances the stage of
    /// the ticket to its own when it is a later one (`tickets::advance_on_agent_opening`, NS-45),
    /// with the message on the bar (after the one of the link).
    pub fn open_agent(
        &mut self,
        project: &Path,
        holder: &Holder,
        opening: Opening,
        check: Precheck,
        launcher: &mut dyn AgentLauncher,
    ) {
        let stage = match opening {
            Opening::Prompt { kind, .. } => kind.stage(),
            Opening::Linked { stage, .. } => stage,
        };
        // NS-108: taken whatever happens, so no later agent gets it.
        let give_back = self.take_give_back_opening(holder.owner, stage);
        // NS-61, D7: the ticket read now; rejected meanwhile, nothing is stored nor launched.
        if self.rejected_now(holder.owner) {
            return;
        }
        // NS-104, D8 (b): the code of a rejected round, saved before the PTY starts; its message
        // goes before every other of the opening, at each way out (`put_first`). It never keeps
        // the agent from opening (D10).
        let snapshot = match holder.owner {
            Owner::Ticket(_) if stage == agents::Stage::Development => {
                self.snapshot_before_development(project, holder)
            }
            _ => None,
        };
        let project_name = self
            .project_of_holder(holder)
            .map_or("", |p| p.name.as_str());
        let name = agents::agent_name(project_name, stage, &holder.key);
        // A new session for a prompt; the pasted one for a link (NS-62: no ID is generated).
        let session_id = match opening {
            Opening::Prompt { .. } => match self.db.random_session_id() {
                Ok(id) => id,
                Err(err) => {
                    self.status = Some(projects::db_error_message(&err));
                    return self.put_first(snapshot);
                }
            },
            Opening::Linked { session, .. } => session.to_string(),
        };
        let Some(agents_dir) = self.agents_dir.as_deref() else {
            self.status = Some(NO_LOCKS_DIR_MESSAGE.into());
            return self.put_first(snapshot);
        };
        let (engine, variant, label) = match opening {
            Opening::Prompt {
                engine, variant, ..
            } => (engine, variant.applied(), variant.label()),
            Opening::Linked { engine, .. } => (engine, None, None),
        };
        let applied = match crate::stage_models::project(project, stage, engine, variant) {
            Ok(run) => run,
            Err(message) => {
                self.status = Some(message);
                return self.put_first(snapshot);
            }
        };
        let opened = match opening {
            Opening::Prompt {
                engine,
                suggestion,
                variant,
                ..
            } => agents::open(
                &self.db,
                agents_dir,
                holder.owner,
                stage,
                engine,
                &session_id,
                &name,
                &holder.key,
                suggestion,
                variant,
            ),
            Opening::Linked {
                engine,
                latest,
                suggestion,
                ..
            } => agents::link(
                &self.db,
                agents_dir,
                holder.owner,
                stage,
                engine,
                &session_id,
                latest,
                &name,
                &holder.key,
                suggestion,
            ),
        };
        let record = match opened {
            Ok(record) => record,
            Err(message) => {
                self.status = Some(message);
                return self.put_first(snapshot);
            }
        };
        let id = record.agent.id;
        // The session the PTY runs: the new one, or the effective one of the linked row (the last
        // of its chain, NS-50).
        let session_id = record.agent.effective_session().to_string();
        let reads = match projects::read_links(&self.db, holder.project_id) {
            Ok(r) => r,
            Err(e) => {
                self.spawn_failed(record, SpawnError::Refused(projects::db_error_message(&e)));
                return self.put_first(snapshot);
            }
        };
        let launch = match opening {
            Opening::Prompt {
                kind, engine, log, ..
            } => Launch::New {
                reads: &reads,
                variant: applied.as_ref(),
                kind,
                engine,
                prompt_file: log,
            },
            Opening::Linked { engine, .. } => Launch::Resume {
                reads: &reads,
                variant: applied.as_ref(),
                stage,
                engine,
                opened_key: Some(&holder.key),
                holder_key: holder_key(holder),
                jail_off: false,
                last_jail: None,
                message: None,
            },
        };
        let warnings =
            match launcher.spawn(project, id, &session_id, &name, label.as_deref(), launch) {
                Ok(w) => w,
                Err(err) => {
                    self.spawn_failed(record, err);
                    return self.put_first(snapshot);
                }
            };
        // A new agent of a later stage moves its ticket to it (NS-45, plan D4), before the
        // `start_running`, which reads the tree again and clears the bar. A failing advance ends
        // no agent: it already runs, and only the bar says so.
        let advance = match holder.owner {
            Owner::Ticket(ticket_id) => {
                tickets::advance_on_agent_opening(&self.db, ticket_id, stage)
            }
            Owner::Epic(_) => Ok(None),
        };
        // NS-96: the run is of this agent before the tree is read again.
        let checks = match opening {
            Opening::Prompt { checks, .. } => checks,
            Opening::Linked { .. } => None,
        };
        let linked = checks.map_or(Ok(()), |checks| self.review_opened(checks, id));
        let behind = checks
            .filter(|checks| !checks.front)
            .and_then(|checks| checks.run);
        let jail_write = self.start_running(
            record,
            name.clone(),
            holder,
            check,
            false,
            behind,
            applied.as_ref(),
        );
        let advance = match advance {
            Ok(message) => message,
            Err(message) => Some(message),
        };
        self.status = match opening {
            Opening::Prompt { .. } => advance,
            // NS-62, D11: the link, then the advance (NS-45) and the chain (the mold of NS-50).
            Opening::Linked {
                session, latest, ..
            } => {
                let mut message = format!(
                    "O agente {name} foi aberto na sessão vinculada {}.",
                    printable(session)
                );
                if let Some(advance) = advance {
                    message.push(' ');
                    message.push_str(&advance);
                }
                if latest != session {
                    message.push_str(&format!(
                        " A conversa tinha continuado em outra sessão do claude ({}), e o nick \
                         passou a usá-la.",
                        printable(latest)
                    ));
                }
                Some(message)
            }
        };
        self.launch_warnings(warnings);
        let jail_write = jail_write.map_err(|err| projects::db_error_message(&err));
        for message in [linked, jail_write].into_iter().filter_map(Result::err) {
            self.append_status(&message);
        }
        if let Some(pending) = give_back {
            self.give_back_opened(id, &name, pending);
            self.refresh_tree();
        }
        self.put_first(snapshot);
    }

    /// An agent whose PTY started (opened, or resumed: NS-39) joins the running ones, with the
    /// jail and the warning of its `check`; its node is selected (its branches open: reading
    /// only; the stage changes only in `open_agent`, NS-45), and it is shown with the focus on its
    /// terminal. NS-57: `jail_off` (the operator released it) turns its effective jail off; the
    /// jail of its project stays the one of the check. NS-96: `behind`, the run of the suite after
    /// which it opened by itself: the focus stays where it is, and so does the selection, but the
    /// one on the node of that suite, which is now the one of the agent.
    #[allow(clippy::too_many_arguments)]
    fn start_running(
        &mut self,
        record: OpenAgent,
        name: String,
        holder: &Holder,
        check: Precheck,
        jail_off: bool,
        behind: Option<i64>,
        run: Option<&crate::variants::Applied>,
    ) -> rusqlite::Result<()> {
        let id = record.agent.id;
        let jail = check.jail && !jail_off;
        let jail_write = if record.agent.engine() == Engine::Codex {
            self.db.set_last_jail(id, jail)
        } else {
            Ok(())
        };
        let settings_write = self.db.save_run_settings(id, run);
        let project = self
            .project_of_holder(holder)
            .map_or(String::new(), |p| p.name.clone());
        self.agents.push(RunningAgent {
            record,
            id,
            name,
            project,
            owner: holder.owner,
            project_id: holder.project_id,
            jail,
            project_jail: check.jail,
            warning: check.warning,
            seen_text: String::new(),
            unseen: false,
        });
        self.status = None;
        if behind.is_none_or(|run| self.selected == NodeId::ReviewChecks(run)) {
            self.reveal_and_select(NodeId::Agent(id));
        }
        self.refresh_tree();
        if behind.is_none() {
            self.show(id);
            self.focus = Focus::Terminal;
        }
        jail_write.and(settings_write)
    }

    /// Takes the agent `id` out of the running ones. When it was the shown one, the agent
    /// opened most recently is shown (or none) and the focus goes to the list; otherwise the
    /// focus and the shown agent stay.
    fn take_agent(&mut self, id: i64) -> Option<RunningAgent> {
        let index = self.agents.iter().position(|agent| agent.id == id)?;
        let agent = self.agents.remove(index);
        if !self.sample_quota(&agent, true) {
            self.usage_warning_pending = true;
        }
        self.usage_schedule.request();
        if self.shown == Some(id) {
            self.shown = None;
            self.focus = Focus::List;
            self.agent_term = AgentTerm::default();
        }
        // The selection stays on its node, now an ended agent (decision 10 of NS-38); the
        // shortcut goes to the live agent opened most recently.
        if self.last_shown == Some(id) {
            self.last_shown = self.agents.last().map(|agent| agent.id);
        }
        if self.agents.is_empty() {
            self.focus = Focus::List;
        }
        Some(agent)
    }

    /// The program of the agent `id` ended with `code`: the row becomes `stopped` and the lock
    /// goes (agents.rs), it leaves the running ones (`take_agent`), and the status says so
    /// (plus the warning of the check, when there was one). The screen on the left stays, with
    /// the tickets read again.
    pub fn agent_ended(&mut self, id: i64, code: u32) {
        let Some((name, warning, ended)) = self.end_running(id) else {
            return;
        };
        let mut message = if code == 0 {
            format!("O agente {name} terminou.")
        } else {
            format!("O agente {name} terminou com o código {code}.")
        };
        if let Some(warning) = &warning {
            let joined: Vec<&str> = warning.split_whitespace().collect();
            message = format!("{message} Aviso da verificação: {}", joined.join(" "));
        }
        if let Err(err) = ended {
            message = format!("{message} {err}");
        }
        self.status = Some(message);
        self.refresh_tree();
    }

    /// The end of the record of the running agent `id`, common to the end of its claude, the `x`
    /// and the stop for the jail (review NS-57, P3): it leaves the running ones (`take_agent`)
    /// and its row becomes `stopped` with the lock released (`agents::end`). Gives its name, the
    /// warning of its check and the result of `agents::end`, for each caller's message; None when
    /// it was not running.
    fn end_running(&mut self, id: i64) -> Option<(String, Option<String>, Result<(), String>)> {
        let agent = self.take_agent(id)?;
        let ended = agents::end(&self.db, agent.record);
        Some((agent.name, agent.warning, ended))
    }

    /// The operator ended the agent `id` (`Action::EndAgent`, its session already terminated
    /// by the loop): as `agent_ended`, with the message of an end by the operator.
    pub fn agent_ended_by_operator(&mut self, id: i64) {
        let Some((name, _, ended)) = self.end_running(id) else {
            return;
        };
        let mut message = format!("O agente {name} foi encerrado.");
        if let Err(err) = ended {
            message = format!("{message} {err}");
        }
        self.status = Some(message);
        self.refresh_tree();
    }

    /// The live agent `id` was stopped to release it from the jail or to jail it again
    /// (`Action::ToggleJail`, NS-57, its session already terminated by the loop): its record ends
    /// as by `agent_ended_by_operator` (`stopped`, the lock released), without its message, and
    /// the resume is asked at once (`ask_resume_with`: every refusal of the `r`), out of the jail
    /// when `release`, back in the jail of the config otherwise. The loop carries out the
    /// `CheckResume`.
    pub fn agent_stopped_for_jail(&mut self, id: i64, release: bool) -> Action {
        let Some((_, _, ended)) = self.end_running(id) else {
            return Action::None;
        };
        if let Err(err) = ended {
            self.status = Some(err);
            self.refresh_tree();
            return Action::None;
        }
        self.status = None;
        self.refresh_tree();
        let jail = if release {
            ResumeJail::Off
        } else {
            ResumeJail::BackIn
        };
        self.ask_resume_with(id, jail)
    }

    /// Ends the records of every running agent (the nick is leaving, its sessions already
    /// terminated): each row becomes `stopped` and each lock goes, one by one, even after an
    /// error, so no lock is left held. Returns the first error of the database, if any.
    pub fn end_all_records(&mut self) -> Result<(), String> {
        self.shown = None;
        self.focus = Focus::List;
        let mut first = Ok(());
        for agent in std::mem::take(&mut self.agents) {
            self.sample_quota(&agent, true);
            let ended = agents::end(&self.db, agent.record);
            if first.is_ok() {
                first = ended;
            }
        }
        first
    }

    /// Whether the input goes to the shown agent's program: the focus is on its terminal. The
    /// one rule of the focus: the help and the borders of the panels (NS-37) follow it too.
    pub fn on_terminal(&self) -> bool {
        self.focus == Focus::Terminal && self.shown.is_some()
    }

    /// A paste (the bracketed paste of the outer terminal is on the whole time the TUI is,
    /// NS-67): with the focus on the terminal it goes to the program (bracketed and cleaned when
    /// the program asked for it); in the one-line field in focus of a dialog
    /// (`Dialog::text_field_mut`) it is typed as one line (`paste_line`), with what the typing
    /// recomputes after it; anywhere else (the tree, a confirmation, a choice, an editor field)
    /// it is dropped with no message, on purpose: a paste is never taken as keys.
    pub fn handle_paste(&mut self, text: &str) -> Action {
        if self.on_terminal() {
            return Action::Send(keys::encode_paste(text, self.agent_term.bracketed_paste));
        }
        let Some(dialog) = self.dialog.as_mut() else {
            return Action::None;
        };
        let Some(field) = dialog.text_field_mut() else {
            return Action::None;
        };
        paste_line(field, text);
        if let Dialog::StageForm {
            project,
            kind,
            values,
            plan_missing: missing,
            ..
        } = dialog
        {
            *missing = plan_missing(project, *kind, values);
        }
        Action::None
    }

    /// A mouse event over `area` (the agent's terminal on the screen), with the focus on the
    /// terminal: to the program when it asked for the mouse; otherwise the wheel scrolls the
    /// history and the rest is ignored. On the list the mouse is the outer terminal's (it is
    /// not captured there).
    pub fn handle_mouse(&mut self, event: &MouseEvent, area: Rect) -> Action {
        if !self.on_terminal() {
            return Action::None;
        }
        let term = self.agent_term;
        if term.mouse_mode != MouseProtocolMode::None {
            return keys::encode_mouse(event, term.mouse_mode, term.mouse_encoding, area)
                .map_or(Action::None, Action::Send);
        }
        // The wheel over the list (beside the terminal since the NS-34) scrolls nothing.
        if !area.contains(ratatui::layout::Position::new(event.column, event.row)) {
            return Action::None;
        }
        match event.kind {
            MouseEventKind::ScrollUp => Action::ScrollLines(WHEEL_LINES),
            MouseEventKind::ScrollDown => Action::ScrollLines(-WHEEL_LINES),
            _ => Action::None,
        }
    }

    fn key_choose_ticket_stage(
        &mut self,
        key: KeyEvent,
        ticket: Ticket,
        mut index: usize,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Up | KeyCode::Char('k') => index = index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                index = (index + 1).min(TicketStage::ALL.len() - 1);
            }
            KeyCode::Enter => {
                let to = TicketStage::ALL[index];
                if to.key() == ticket.stage {
                    self.status = Some(tickets::same_stage_message(&ticket, to));
                } else if to == TicketStage::Rejected {
                    // NS-61, D4: the refusal of an agent of another nick first, then the reason.
                    if !self.rejection_refused(&ticket, to) {
                        self.status = None;
                        self.dialog = Some(Dialog::RejectReason {
                            ticket,
                            input: String::new(),
                        });
                        return Action::None;
                    }
                } else {
                    self.status = None;
                    self.dialog = Some(Dialog::ConfirmStageChange {
                        ticket,
                        to,
                        reason: None,
                        live: Vec::new(),
                    });
                    return Action::None;
                }
            }
            _ => {}
        }
        self.dialog = Some(Dialog::ChooseTicketStage { ticket, index });
        Action::None
    }

    /// The field of the reason of a rejection (NS-61, D4): Enter checks it
    /// (`tickets::check_reject_reason`; a refusal stays on the bar with the field open), then the
    /// confirmation, with the reason trimmed and the live agents of the ticket it will end.
    fn key_reject_reason(&mut self, key: KeyEvent, ticket: Ticket, input: String) -> Action {
        self.key_text_field(
            key,
            ticket,
            input,
            |app, ticket, input| {
                let reason = tickets::check_reject_reason(input)?;
                app.status = None;
                Ok(Some(Dialog::ConfirmStageChange {
                    live: app
                        .live_of(Owner::Ticket(ticket.id))
                        .into_iter()
                        .map(|agent| (agent.id, agent.name.clone()))
                        .collect(),
                    ticket: ticket.clone(),
                    to: TicketStage::Rejected,
                    reason: Some(reason),
                }))
            },
            |ticket, input| Dialog::RejectReason { ticket, input },
        )
    }

    /// The live agents of `owner` in this nick, in the order they were opened.
    fn live_of(&self, owner: Owner) -> Vec<&RunningAgent> {
        self.agents.iter().filter(|a| a.owner == owner).collect()
    }

    /// NS-61, D6: whether rejecting the ticket (`to` is Rejeitado) is refused because it has an
    /// `active` agent of another nick (this nick can't end it: the mold of `removal_refusal`),
    /// read from the database now; then the bar says why. A database error refuses too. Any other
    /// stage is never refused here.
    fn rejection_refused(&mut self, ticket: &Ticket, to: TicketStage) -> bool {
        if to != TicketStage::Rejected {
            return false;
        }
        let refusal = match self.db.list_ticket_agents(ticket.id) {
            Ok(agents) => self.active_elsewhere(&agents).then(|| {
                format!(
                    "O ticket {} tem agente ativo em outro nick. Encerre os agentes dele lá antes \
                     de rejeitar o ticket.",
                    ticket.key
                )
            }),
            Err(err) => Some(projects::db_error_message(&err)),
        };
        let refused = refusal.is_some();
        if refused {
            self.status = refusal;
        }
        refused
    }

    /// After the stage of `ticket` was written (`message`): a rejection with live agents of it in
    /// this nick asks the loop to end them (`Action::EndRejectedAgents`, NS-61, D6); otherwise the
    /// message goes to the bar.
    fn stage_changed(&mut self, ticket: &Ticket, to: TicketStage, message: String) -> Action {
        let live: Vec<i64> = match to {
            TicketStage::Rejected => self
                .live_of(Owner::Ticket(ticket.id))
                .into_iter()
                .map(|agent| agent.id)
                .collect(),
            _ => Vec::new(),
        };
        if live.is_empty() {
            self.status = Some(message);
            return Action::None;
        }
        Action::EndRejectedAgents {
            agents: live,
            message,
        }
    }

    /// `Action::EndRejectedAgents` (NS-61, D6; the sessions of `ended` already terminated by the
    /// loop): their records end and their locks go, as when the operator ends one (`x`), and the
    /// bar says the change of the stage (`message`) and that they were ended.
    pub fn end_agents_of_rejected(&mut self, ended: &[i64], message: String) {
        let ended = self.end_records(ended);
        self.status = Some(format!("{message}{ended}"));
        self.refresh_tree();
    }

    /// The field of the new ID: Enter runs the checks 1 to 5 of plan D5 of NS-36, renaming
    /// nothing (a refusal stays on the bar with the field open, as in `EditTitle`); then the
    /// confirmation, which says whether the folder will be renamed.
    fn key_edit_id(&mut self, key: KeyEvent, ticket: Ticket, input: String) -> Action {
        self.key_text_field(
            key,
            ticket,
            input,
            |app, ticket, input| {
                let new = tickets::check_new_id(&app.db, ticket, input)?;
                app.status = None;
                Ok(Some(Dialog::ConfirmEditId {
                    moves: app.has_docs(ticket.project_id, &ticket.key),
                    ticket: ticket.clone(),
                    new,
                }))
            },
            |ticket, input| Dialog::EditId { ticket, input },
        )
    }

    /// Only s/S apply the new ID (`tickets::edit_id` runs every check again: the state may have
    /// changed); any other key cancels, renaming nothing.
    fn key_confirm_edit_id(&mut self, key: KeyEvent, ticket: Ticket, new: String) -> Action {
        self.confirm_edit_id(key, &ticket, ticket.project_id, &new, tickets::edit_id)
    }

    fn key_add_path(&mut self, key: KeyEvent, mut input: String) -> Action {
        match key.code {
            KeyCode::Esc => {
                // The operator gave up: a refusal of this field means nothing any more.
                self.status = None;
                return Action::None;
            }
            KeyCode::Enter => {
                let checked = projects::check(
                    &self.db,
                    self.module(),
                    &input,
                    self.home.as_deref(),
                    self.cwd.as_deref(),
                );
                match checked {
                    Ok(Check::Ready(dir)) => {
                        match projects::register(&self.db, self.module(), &dir) {
                            Ok(project) => self.registered(&project),
                            Err(message) => {
                                self.status = Some(message);
                                self.dialog = Some(Dialog::AddPath { input });
                            }
                        }
                    }
                    Ok(Check::NeedsConfig(dir)) => {
                        self.status = None;
                        self.dialog = Some(Dialog::NeedsConfig {
                            dir,
                            focus: Button::Cancel,
                        });
                    }
                    Err(message) => {
                        self.status = Some(message);
                        self.dialog = Some(Dialog::AddPath { input });
                    }
                }
                return Action::None;
            }
            _ => {
                edit_text(&mut input, key);
            }
        }
        self.dialog = Some(Dialog::AddPath { input });
        Action::None
    }

    fn key_needs_config(&mut self, key: KeyEvent, dir: PathBuf, mut focus: Button) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                focus = match focus {
                    Button::CreateConfig => Button::Cancel,
                    Button::Cancel => Button::CreateConfig,
                };
            }
            KeyCode::Enter => match focus {
                Button::Cancel => {
                    self.status = None;
                    return Action::None;
                }
                Button::CreateConfig => {
                    // NS-82 (A2): the form, in the TUI; Salvar creates and registers.
                    self.open_create_form(dir, None);
                    return Action::None;
                }
            },
            _ => {}
        }
        self.dialog = Some(Dialog::NeedsConfig { dir, focus });
        Action::None
    }

    /// `r` on a project: the confirmation with what goes with it (its tickets, its agent
    /// records and its agents live in this nick), or the refusal when an agent of it is active
    /// in another nick, which this one can't end (the safe side, as "Editar ID" of NS-36).
    fn ask_removal(&mut self, project: Project) {
        let counted = self.db.count_tickets(project.id).and_then(|tickets| {
            Ok((
                tickets,
                self.db.list_project_agents(project.id)?,
                self.db.count_epics(project.id)?,
            ))
        });
        let (tickets, agents, epics) = match counted {
            Ok(counted) => counted,
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                return;
            }
        };
        let refusal = self
            .removal_refusal(&project, &agents)
            .or_else(|| self.suite_refusal(Some(project.id), None));
        if let Some(refusal) = refusal {
            self.status = Some(refusal);
            return;
        }
        let live = agents.iter().filter(|a| self.agent(a.id).is_some()).count();
        self.dialog = Some(Dialog::ConfirmRemove {
            project,
            tickets,
            agents: i64::try_from(agents.len()).unwrap_or(i64::MAX),
            live: i64::try_from(live).unwrap_or(i64::MAX),
            epics,
        });
    }

    /// Whether one of `agents` is active in another nick: `active` in the database, with no
    /// session in this one (this nick can't end it). The rule of the removal of a project (NS-38)
    /// and of the rejection of a ticket (NS-61).
    fn active_elsewhere(&self, agents: &[Agent]) -> bool {
        agents
            .iter()
            .any(|a| a.state == agents::AgentState::Active.key() && self.agent(a.id).is_none())
    }

    /// The refusal of removing `project` when one of its `agents` is active in another nick.
    fn removal_refusal(&self, project: &Project, agents: &[Agent]) -> Option<String> {
        self.active_elsewhere(agents).then(|| {
            format!(
                "O projeto {} tem agente ativo em outro nick. Encerre os agentes dele lá antes \
                     de remover o projeto.",
                project.name
            )
        })
    }

    fn key_confirm_remove(&mut self, key: KeyEvent, project: Project) -> Action {
        // Only s/S confirm (the "sim" of the auto_scrum confirmations); any other key cancels.
        if !is_yes(key) {
            return Action::None;
        }
        // Checked again: another nick may have opened an agent of it meanwhile.
        match self.db.list_project_agents(project.id) {
            Ok(agents) => {
                if let Some(refusal) = self.removal_refusal(&project, &agents) {
                    self.status = Some(refusal);
                    return Action::None;
                }
            }
            Err(err) => {
                self.status = Some(projects::db_error_message(&err));
                return Action::None;
            }
        }
        let live: Vec<i64> = self
            .agents
            .iter()
            .filter(|agent| agent.project_id == project.id)
            .map(|agent| agent.id)
            .collect();
        if !live.is_empty() {
            return Action::RemoveProject {
                project,
                agents: live,
            };
        }
        self.status = Some(match projects::remove(&self.db, &project) {
            Ok(message) | Err(message) => message,
        });
        Action::None
    }

    /// `Action::RemoveProject` (the sessions of `ended` already terminated by the loop): their
    /// records end and their locks go, as when the operator ends one (`x`), then the project is
    /// removed (its tickets and agents leave the database with it, by the cascade).
    pub fn remove_project_ending_agents(&mut self, project: &Project, ended: &[i64]) {
        let ended = self.end_records(ended);
        let message = match projects::remove(&self.db, project) {
            Ok(message) | Err(message) => message,
        };
        self.status = Some(format!("{message}{ended}"));
        self.refresh_tree();
    }

    /// Ends the records of the live agents `ended` (their sessions already terminated by the
    /// loop) and releases their locks, as when the operator ends one (`x`), and gives what the bar
    /// says of them after the message of the action: ` O agente <nome> foi encerrado.` or ` Os <N>
    /// agentes vivos dele foram encerrados.`, and the first error, if any (empty when none was
    /// live). Used by the removal of a project (NS-38) and by the rejection of a ticket (NS-61).
    fn end_records(&mut self, ended: &[i64]) -> String {
        let mut names = Vec::new();
        let mut error = None;
        for id in ended {
            if let Some(agent) = self.take_agent(*id) {
                names.push(agent.name.clone());
                if let Err(err) = agents::end(&self.db, agent.record) {
                    error.get_or_insert(err);
                }
            }
        }
        let mut said = match names.as_slice() {
            [] => String::new(),
            [name] => format!(" O agente {name} foi encerrado."),
            _ => format!(" Os {} agentes vivos dele foram encerrados.", names.len()),
        };
        if let Some(err) = error {
            said = format!("{said} {err}");
        }
        said
    }

    /// After a registration: the status message and the new project selected.
    fn registered(&mut self, project: &Project) {
        self.status = Some(projects::registered_message(project));
        self.tree.open(NodeId::Module(self.module()));
        self.selected = NodeId::Project(project.id);
        self.refresh_tree();
    }

    /// Reads the projects of the module again and computes their availability. The JIRA_URL of
    /// an available project (NS-53) is kept from the row of before when it was available then
    /// too, and read (`read_config`, with the missing keys of NS-82) when it enters the list or
    /// becomes available.
    fn refresh(&mut self) {
        match self.db.list_projects(self.module().key()) {
            Ok(list) => {
                let before = std::mem::take(&mut self.rows);
                let mut rows = Vec::with_capacity(list.len());
                for project in list {
                    let availability = projects::availability(&project.path);
                    let old = before.iter().find(|row| {
                        row.project.id == project.id
                            && row.project.path == project.path
                            && row.availability == Availability::Available
                    });
                    let (jira_url, jail, missing, instructions_alert) =
                        if availability != Availability::Available {
                            (None, None, Vec::new(), None)
                        } else if let Some(old) = old {
                            (
                                old.jira_url.clone(),
                                old.jail,
                                old.missing.clone(),
                                old.instructions_alert.clone(),
                            )
                        } else {
                            // NS-57: the jail has no reader; it waits for a check.
                            let (jira_url, missing) = self.read_config(&project.path);
                            let alert = self.instructions_alert(&project);
                            (jira_url, None, missing, alert)
                        };
                    rows.push(Row {
                        availability,
                        jira_url,
                        jail,
                        missing,
                        instructions_alert,
                        project,
                    });
                }
                self.rows = rows;
            }
            Err(err) => {
                self.rows.clear();
                self.status = Some(projects::db_error_message(&err));
            }
        }
    }

    /// `c` on the node of a project (NS-82, 5.4), by its state now: without its folder, the
    /// refusal; without its nick.conf, the create form; with it, the edit form (the update when
    /// keys are missing) with the values read by the reader (`launcher::project_config`), never
    /// by the TUI itself.
    fn open_project_config(&mut self, project: Project) {
        let availability = projects::availability(&project.path);
        if availability == Availability::DirMissing {
            let mark = projects::unavailable_text(availability).unwrap_or_default();
            self.status = Some(format!(
                "Projeto indisponível: {mark}. A configuração só é criada ou editada com a pasta \
                 do projeto no lugar."
            ));
            return;
        }
        if availability == Availability::ConfigMissing {
            self.open_create_form(project.path, Some(project.id));
            return;
        }
        let read = match (self.config_reader)(&project.path) {
            Ok(read) => read,
            Err(message) => {
                self.status = Some(message);
                return;
            }
        };
        let values = config::NICK_KEYS
            .iter()
            .map(|key| {
                let value = read
                    .values
                    .iter()
                    .find(|(name, _)| *name == key.name)
                    .map(|(_, value)| value.as_slice());
                field_value(key, value)
            })
            .collect();
        let mode = if read.missing.is_empty() {
            ConfigMode::Edit
        } else {
            ConfigMode::Update
        };
        // The row is up to date with what the form shows.
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| row.project.id == project.id)
        {
            self.rows[index].missing = read.missing.clone();
            self.rows[index].jira_url = read.jira_url.clone();
        }
        self.status = None;
        self.dialog = Some(Dialog::Config(Box::new(ConfigForm::new(
            project.path,
            Some(project.id),
            mode,
            values,
            read.missing,
            read.bytes,
        ))));
    }

    /// The create form of the config of `dir` (NS-82): the defaults of the registry. `project_id`
    /// is the project registered (the key on its node), or None when Salvar registers it.
    fn open_create_form(&mut self, dir: PathBuf, project_id: Option<i64>) {
        let values = config::NICK_KEYS
            .iter()
            .map(|key| key.default.to_string())
            .collect();
        self.status = None;
        self.dialog = Some(Dialog::Config(Box::new(ConfigForm::new(
            dir,
            project_id,
            ConfigMode::Create,
            values,
            Vec::new(),
            Vec::new(),
        ))));
    }

    /// A key on the config form (NS-82).
    fn key_config(&mut self, key: KeyEvent, mut form: ConfigForm) -> Action {
        let len = config::NICK_KEYS.len();
        let total = len + 2;
        let toggle = form
            .focused_key()
            .is_some_and(|key| config::is_toggle(key.name));
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Up | KeyCode::BackTab => form.focus = (form.focus + total - 1) % total,
            KeyCode::Down | KeyCode::Tab => form.focus = (form.focus + 1) % total,
            KeyCode::Enter if form.focus < len => form.focus += 1,
            KeyCode::Enter if form.focus == len => return self.save_config(form),
            KeyCode::Enter => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Left | KeyCode::Right if form.focus >= len => {
                form.focus = if form.focus == len { len + 1 } else { len };
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if toggle => {
                let value = &mut form.values[form.focus];
                *value = (value != "true").to_string();
            }
            _ if form.focus < len && !toggle => {
                edit_text(&mut form.values[form.focus], key);
            }
            _ => {}
        }
        self.dialog = Some(Dialog::Config(Box::new(form)));
        Action::None
    }

    /// Salvar checks all text fields on creation and changed fields on edit (NS-82).
    /// Always validate STAGE_MODELS and STAGE_EFFORTS because the file may have been edited
    /// by hand. Create the file and register the project or update only the changed lines.
    /// On failure the form stays open with an explanation and nothing is written.
    fn save_config(&mut self, mut form: ConfigForm) -> Action {
        let original = config::load(config::CWD_FILE_NAME.as_bytes(), &form.expected);
        let mut answers: Vec<String> = Vec::with_capacity(form.values.len());
        for (i, key) in config::NICK_KEYS.iter().enumerate() {
            let value = &form.values[i];
            let unchanged = form.mode != ConfigMode::Create && *value == form.initial[i];
            let raw = if unchanged {
                original
                    .values
                    .iter()
                    .find(|(name, _)| *name == key.name)
                    .map_or(value.as_bytes(), |(_, raw)| raw.as_slice())
            } else {
                value.as_bytes()
            };
            if matches!(
                key.name,
                crate::stage_models::MODELS_KEY | crate::stage_models::EFFORTS_KEY
            ) && let Err(message) = crate::stage_models::parse(key.name, raw)
            {
                form.note = Some(message);
                form.focus = i;
                self.dialog = Some(Dialog::Config(Box::new(form)));
                return Action::None;
            }
            let checked = config::is_toggle(key.name) || unchanged;
            if checked {
                answers.push(value.clone());
                continue;
            }
            match config::answer(value) {
                Ok(answer) => answers.push(answer),
                Err(refusal) => {
                    form.note = Some(refusal.to_string());
                    form.focus = i;
                    self.dialog = Some(Dialog::Config(Box::new(form)));
                    return Action::None;
                }
            }
        }
        match form.mode {
            ConfigMode::Create => self.save_created_config(form, &answers),
            ConfigMode::Edit | ConfigMode::Update => self.save_updated_config(form, &answers),
        }
        Action::None
    }

    /// Salvar of the create form, with the answers checked (D3, D5).
    fn save_created_config(&mut self, mut form: ConfigForm, answers: &[String]) {
        let values: Vec<(&str, &str)> = config::NICK_KEYS
            .iter()
            .zip(answers)
            .map(|(key, value)| (key.name, value.as_str()))
            .collect();
        let created = match docs::create_config(&form.dir, &values) {
            Ok(created) => created,
            Err(docs::CreateConfigError::Exists(message)) => {
                // D3: the file appeared after the form opened; nothing written nor completed. The
                // project is registered all the same (review NS-82, P1, decision of the analyst:
                // as after the `N` of the old bin/nick-init), or its row read again.
                self.config_found(form.project_id, &form.dir, message);
                return;
            }
            Err(docs::CreateConfigError::Failed(message)) => {
                let nothing = if form.project_id.is_none() {
                    "Nada foi cadastrado."
                } else {
                    "Nada foi alterado."
                };
                form.note = Some(format!("{message} {nothing}"));
                self.dialog = Some(Dialog::Config(Box::new(form)));
                return;
            }
        };
        let mut message = format!(
            "Projeto criado em {} — edite antes de usar.",
            projects::config_file(&form.dir).display()
        );
        if let Some(warning) = created.legacy {
            message = format!("{message} {warning}");
        }
        // NS-92, D1: the standard of the instructions is offered to the new project.
        if let Some(project) = self.config_found(form.project_id, &form.dir, message) {
            self.show_instructions(project);
        }
    }

    /// After the create form found the config of `dir` in place (created by it, or already there,
    /// D3): `message` on the bar, after the one of the registration when the project was not
    /// registered (`project_id` None), or with the tree read again when it was.
    /// The project, when it is registered (NS-92: for the dialog of the instructions).
    fn config_found(
        &mut self,
        project_id: Option<i64>,
        dir: &Path,
        message: String,
    ) -> Option<Project> {
        match project_id {
            Some(id) => {
                self.status = Some(message);
                self.refresh_tree();
                self.project_row(id).map(|row| row.project.clone())
            }
            None => match projects::register(&self.db, self.module(), dir) {
                Ok(project) => {
                    self.registered(&project);
                    let registered = self.status.take().unwrap_or_default();
                    self.status = Some(format!("{registered} {message}"));
                    Some(project)
                }
                Err(error) => {
                    self.status = Some(format!("{message} {error}"));
                    None
                }
            },
        }
    }

    /// Salvar of the edit (or update) form, with the answers checked (A4, 5.3).
    fn save_updated_config(&mut self, mut form: ConfigForm, answers: &[String]) {
        let changes: Vec<(&str, &str)> = config::NICK_KEYS
            .iter()
            .zip(answers)
            .zip(&form.initial)
            .filter(|((_, answer), initial)| answer != initial)
            .map(|((key, answer), _)| (key.name, answer.as_str()))
            .collect();
        let add_missing = form.mode == ConfigMode::Update;
        match docs::update_config(&form.dir, &form.expected, &changes, add_missing) {
            Ok(docs::UpdatedConfig::Saved) => {
                self.status = Some(format!(
                    "Configuração salva em {}.",
                    projects::config_file(&form.dir).display()
                ));
                self.read_config_of(form.project_id);
            }
            Ok(docs::UpdatedConfig::Unchanged) => {
                self.status = Some(docs::unchanged_config_message(&form.dir));
            }
            Err(message) => {
                form.note = Some(message);
                self.dialog = Some(Dialog::Config(Box::new(form)));
            }
        }
    }
}

/// The key of the ticket or of the epic an agent is launched for (`Launch::Resume`, NS-40): used
/// by the resume and by the link of an outside session (NS-62).
fn holder_key(holder: &Holder) -> HolderKey<'_> {
    match holder.owner {
        Owner::Ticket(_) => HolderKey::Ticket(&holder.key),
        Owner::Epic(_) => HolderKey::Epic(&holder.key),
    }
}

/// Select the owner’s menu both for a new agent and after a lost conversation.
fn types_of(owner: Owner, precheck: &Precheck) -> Vec<StageType> {
    match owner {
        Owner::Ticket(_) => StageType::menu(precheck.jira, precheck.sentry),
        Owner::Epic(_) => StageType::epic_menu(precheck.jira, precheck.sentry),
    }
}

/// Whether the form of `kind` warns that the plan is missing (plan D7 of NS-36): only the plan
/// field of Dev and Review, empty, with a valid ID typed, and `.nick/docs/<ID>/plan.md` not
/// there now (one `stat`). A path typed in the plan field is not checked (the script does not
/// check it either); an empty or invalid ID is the validation's job.
fn plan_missing(project: &Path, kind: StageType, values: &[String]) -> bool {
    let fields = kind.fields();
    let value = |rule: Rule| {
        fields
            .iter()
            .position(|field| field.rule == rule)
            .and_then(|i| values.get(i))
            .map(|v| stages::trim_read(v))
    };
    let (Some(plan), Some(id)) = (value(Rule::Plan), value(Rule::JiraId)) else {
        return false;
    };
    plan.is_empty() && tickets::jira_id_valid(id) && !docs::artifacts(project, id).plan
}

/// The send of the form of `kind` (the Enter on a line field and, NS-67, the text saved in the
/// editor of a form with no line field): the answers pass (`stages::render_args`) →
/// `Action::RenderPrompt`, with the bar cleared; a refusal → its message on the bar and the focus
/// on its field, and nothing to do.
fn submit_form(
    kind: StageType,
    values: &[String],
    focus: &mut usize,
    status: &mut Option<String>,
) -> Action {
    match stages::render_args(kind, values) {
        Ok(_) => {
            *status = None;
            Action::RenderPrompt
        }
        Err(refusal) => {
            *status = Some(refusal.message);
            *focus = refusal.field;
            Action::None
        }
    }
}

/// The typing of a one-line text field: Backspace erases the last character, and a character
/// without Ctrl/Alt is appended. Returns true when the key changed the text.
fn edit_text(text: &mut String, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Backspace => text.pop().is_some(),
        KeyCode::Char(c)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            text.push(c);
            true
        }
        _ => false,
    }
}

/// A paste into a one-line text field (NS-67, D3), the sibling of `edit_text`: each line break
/// (`\n`, `\r`, and `\r\n` counted as one) and each tab becomes one space, any other control
/// character (`char::is_control`: C0, DEL, C1, the ESC included, as `keys::encode_paste` drops
/// inside the brackets) is dropped, and the result is appended at the end of `text`, where the
/// cursor of the fields always is. Nothing is trimmed: the send trims, as for typed text.
fn paste_line(text: &mut String, pasted: &str) {
    let mut chars = pasted.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                text.push(' ');
            }
            '\n' | '\t' => text.push(' '),
            c if c.is_control() => {}
            c => text.push(c),
        }
    }
}

fn invalid_setting_message(key: &str, value: &str) -> String {
    format!(
        "A configuração {key} gravada no banco ({}) não é válida. Usando o padrão.",
        printable(value)
    )
}

/// The refusal of acting on an agent in a state this nick does not know (the column has no
/// CHECK; review of the NS-39, point 6): nothing is done on it.
fn unknown_state_message(agent: &Agent) -> String {
    format!(
        "O agente {} está num estado que este nick não conhece ({}).",
        agent.name,
        printable(&agent.state)
    )
}

/// Any key but `s` on either question of deleting an agent (NS-68, D3).
const DELETE_CANCELLED: &str = "Cancelado. Nada foi apagado.";

/// Without the directory of the locks no agent is opened, resumed or deleted (the one text of it:
/// review of the NS-68, N4).
const NO_LOCKS_DIR_MESSAGE: &str = "Não consegui abrir o agente: sem a pasta das travas.";

/// `s`: the "sim" of the `(s/N)` confirmations (of auto_scrum too); any other key is no. The key
/// comes through `keys::shortcut_key`, so `S` (Caps Lock or Shift) is `s` (NS-43).
fn is_yes(key: KeyEvent) -> bool {
    key.code == KeyCode::Char('s')
}

/// The answer of an `(s/N)` confirmation: only s/S give `action`; any other key cancels.
fn confirmed(key: KeyEvent, action: Action) -> Action {
    if is_yes(key) { action } else { Action::None }
}

#[cfg(test)]
pub(crate) mod tests {
    /// The ticket of an agent owned by a ticket (the tests of before the NS-40 have only those).
    fn owner_ticket(owner: Owner) -> i64 {
        match owner {
            Owner::Ticket(id) => id,
            Owner::Epic(id) => panic!("the agent is of the epic {id}"),
        }
    }

    use super::*;
    use std::fs;

    struct Fixture {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        app: App,
    }

    #[test]
    fn review_new_ticket_drops_previous_usage() {
        let (mut f, dir) = with_tickets("proj");
        f.new_ticket("Um", "NS-1");
        let c = f.app.db.connection();
        c.execute("INSERT INTO usage_sessions(engine,session_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at) VALUES('codex','s','proj',?,'NS-1','po','name','ok',1,'t')",[dir.to_str().unwrap()]).unwrap();
        c.execute("INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,subagent) VALUES(1,'codex','c','t',777,0)",[]).unwrap();
        f.app.refresh_usage();
        assert_eq!(f.app.usage.motors["codex"].total.input, Some(777));
        f.new_ticket("Dois", "NS-2");
        assert_eq!(f.selected_key().as_deref(), Some("NS-2"));
        assert!(f.app.usage.motors.is_empty());
    }

    #[test]
    fn review_quota_failure_survives_end_message() {
        for operator in [true, false] {
            let (mut f, _) = two_running();
            let a = &f.app.agents[0];
            let id = a.id;
            let dir = &f.app.project_row(a.project_id).unwrap().project.path;
            let path = docs::quota_path(dir, a.record.agent.effective_session());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(
                path,
                r#"{"rate_limits":{"five_hour":{"used_percentage":20,"resets_at":123}}}"#,
            )
            .unwrap();
            f.app.db.connection().execute_batch("CREATE TRIGGER fail_quota BEFORE INSERT ON usage_quotas BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
            if operator {
                f.app.agent_ended_by_operator(id)
            } else {
                f.app.agent_ended(id, 0)
            }
            let message = f.status().unwrap();
            assert!(message.contains(if operator {
                "foi encerrado"
            } else {
                "terminou"
            }));
            assert!(message.contains("Falha ao coletar consumo"), "{message}");
            f.app.finish_usage(false);
            assert_eq!(
                f.status()
                    .unwrap()
                    .matches("Falha ao coletar consumo")
                    .count(),
                1
            );
        }
    }

    #[test]
    fn invalid_limits_warn_once() {
        let mut f = fixture();
        let p = f.root.join("cwd");
        fs::create_dir_all(p.join(".nick")).unwrap();
        fs::write(p.join(config::CWD_FILE_NAME), "ALERT_FACTOR=\"0\"").unwrap();
        f.app
            .db
            .insert_project("auto_scrum", "p", p.to_str().unwrap())
            .unwrap();
        f.app.db.connection().execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'t','t')").unwrap();
        f.app.select(NodeId::Ticket(1));
        f.app.refresh_usage();
        assert!(
            f.app
                .status
                .as_deref()
                .unwrap_or_default()
                .contains("ALERT_FACTOR")
        );
        f.app.status = None;
        f.app.refresh_usage();
        assert!(f.app.status.is_none());
    }
    #[test]
    fn usage_key_scroll_and_close() {
        let mut f = fixture();
        f.ch('u');
        assert!(f.app.dialog.is_none());
        for node in [
            NodeId::Project(1),
            NodeId::Epic(1),
            NodeId::Ticket(1),
            NodeId::Agent(1),
        ] {
            f.app.select(node);
            f.ch('u');
            assert!(matches!(f.app.dialog, Some(Dialog::Usage { scroll: 0 })));
            f.app.set_prompt_window(4, 7);
            f.key(KeyCode::PageDown);
            assert!(matches!(f.app.dialog, Some(Dialog::Usage { scroll: 4 })));
            f.key(KeyCode::Esc);
            assert!(f.app.dialog.is_none());
        }
    }
    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let db = Db::open(&root.join("nick.db")).unwrap();
        fs::create_dir_all(root.join("cwd")).unwrap();
        let app = App::new(db, Some(root.join("home")), Some(root.join("cwd")));
        Fixture {
            _tmp: tmp,
            root,
            app,
        }
    }

    impl Fixture {
        fn dir(&self, rel: &str, config: bool) -> PathBuf {
            let dir = self.root.join(rel);
            fs::create_dir_all(&dir).unwrap();
            if config {
                fs::create_dir_all(dir.join(".nick")).unwrap();
                fs::write(projects::config_file(&dir), "").unwrap();
            }
            dir
        }

        fn key(&mut self, code: KeyCode) -> Action {
            self.app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
        }

        fn ch(&mut self, c: char) -> Action {
            self.key(KeyCode::Char(c))
        }

        fn type_text(&mut self, text: &str) {
            for c in text.chars() {
                assert_eq!(self.ch(c), Action::None);
            }
        }

        fn ctrl_c(&mut self) -> Action {
            self.app
                .handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
        }

        /// Selects the module on the tree and types `path` in the add field, then Enter.
        fn add(&mut self, path: &str) -> Action {
            self.app
                .select(crate::tree::NodeId::Module(ModuleKind::AutoScrum));
            self.app.relayout();
            self.ch('a');
            self.type_text(path);
            self.key(KeyCode::Enter)
        }

        fn names(&self) -> Vec<String> {
            self.app
                .rows
                .iter()
                .map(|r| r.project.name.clone())
                .collect()
        }

        fn stored(&self) -> Vec<PathBuf> {
            self.app
                .db
                .list_projects("auto_scrum")
                .unwrap()
                .into_iter()
                .map(|p| p.path)
                .collect()
        }

        fn status(&self) -> Option<&str> {
            self.app.status.as_deref()
        }
    }

    // ---- navigation and quitting ----

    #[test]
    fn q_and_capital_q_quit_on_both_lists() {
        for c in ['q', 'Q'] {
            let mut f = fixture();
            assert_eq!(f.ch(c), Action::Quit);
            let mut f = fixture();
            f.key(KeyCode::Enter);
            assert_eq!(f.ch(c), Action::Quit);
            let mut f = fixture();
            let shifted = KeyEvent::new(KeyCode::Char('Q'), KeyModifiers::SHIFT);
            assert_eq!(f.app.handle_key(shifted), Action::Quit);
        }
    }

    #[test]
    fn q_does_not_quit_in_the_text_field_and_is_typed() {
        let mut f = fixture();
        f.key(KeyCode::Enter);
        f.ch('a');
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.ch('Q'), Action::None);
        assert_eq!(f.app.dialog, Some(Dialog::AddPath { input: "qQ".into() }));
    }

    #[test]
    fn q_does_not_quit_in_the_alert() {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.add(bare.to_str().unwrap());
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.ch('Q'), Action::None);
        assert!(matches!(f.app.dialog, Some(Dialog::NeedsConfig { .. })));
    }

    #[test]
    fn q_does_not_quit_in_the_removal_confirmation_it_cancels() {
        let mut f = fixture();
        let p = f.dir("p", true);
        f.add(p.to_str().unwrap());
        f.ch('r');
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.stored(), [p]);
    }

    #[test]
    fn ctrl_c_quits_on_every_screen_and_dialog() {
        let mut f = fixture();
        assert_eq!(f.ctrl_c(), Action::Quit);
        f.key(KeyCode::Enter);
        assert_eq!(f.ctrl_c(), Action::Quit);
        f.ch('a');
        assert_eq!(f.ctrl_c(), Action::Quit);
        let bare = f.dir("bare", false);
        f.type_text(bare.to_str().unwrap());
        f.key(KeyCode::Enter);
        assert!(matches!(f.app.dialog, Some(Dialog::NeedsConfig { .. })));
        assert_eq!(f.ctrl_c(), Action::Quit);
        f.key(KeyCode::Esc);
        let p = f.dir("p", true);
        f.add(p.to_str().unwrap());
        f.ch('r');
        assert!(matches!(f.app.dialog, Some(Dialog::ConfirmRemove { .. })));
        assert_eq!(f.ctrl_c(), Action::Quit);
    }

    // ---- adding ----

    #[test]
    fn adding_a_valid_directory_registers_it_and_selects_it() {
        let mut f = fixture();
        let a = f.dir("cwd/alfa", true);
        let b = f.dir("beta", true);
        assert_eq!(f.add(b.to_str().unwrap()), Action::None);
        assert_eq!(
            f.status(),
            Some(format!("Projeto cadastrado: beta ({}).", b.display()).as_str())
        );
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.add("alfa"), Action::None, "relative to the cwd");
        assert_eq!(f.names(), ["alfa", "beta"]);
        assert_eq!(
            f.app.selected,
            crate::tree::NodeId::Project(f.pid("cwd/alfa")),
            "the new one is selected"
        );
        assert_eq!(f.stored(), [a, b]);
    }

    #[test]
    fn backspace_edits_and_esc_cancels_the_text_field() {
        let mut f = fixture();
        f.key(KeyCode::Enter);
        f.ch('a');
        f.type_text("abc");
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("A pasta abc não existe."));
        f.key(KeyCode::Backspace);
        assert_eq!(f.app.dialog, Some(Dialog::AddPath { input: "ab".into() }));
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        assert_eq!(f.status(), None, "the refusal goes away with the field");
    }

    #[test]
    fn each_refusal_shows_its_message_and_keeps_the_field_open() {
        let mut f = fixture();
        let file = f.root.join("file.txt");
        fs::write(&file, "").unwrap();
        let p = f.dir("p", true);
        f.add(p.to_str().unwrap());
        let file_text = file.to_str().unwrap().to_string();
        let cases = [
            ("", "Informe o caminho da pasta do projeto.".to_string()),
            ("nada", "A pasta nada não existe.".to_string()),
            (file_text.as_str(), format!("{file_text} não é uma pasta.")),
            (
                p.to_str().unwrap(),
                format!("Esse projeto já está cadastrado: {}.", p.display()),
            ),
        ];
        for (input, message) in cases {
            f.add(input);
            assert_eq!(f.status(), Some(message.as_str()), "input {input:?}");
            assert_eq!(
                f.app.dialog,
                Some(Dialog::AddPath {
                    input: input.into()
                }),
                "the field stays open with the text"
            );
            f.key(KeyCode::Esc);
        }
        assert_eq!(f.stored(), [p]);
    }

    // ---- the missing-config alert ----

    #[test]
    fn a_directory_without_config_opens_the_alert_on_cancel_and_stores_nothing() {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.key(KeyCode::Enter);
        f.ch('a');
        f.type_text(bare.to_str().unwrap());
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::NeedsConfig {
                dir: bare.clone(),
                focus: Button::Cancel,
            })
        );
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        assert!(!projects::config_file(&bare).exists());
    }

    #[test]
    fn esc_and_cancel_close_the_alert_without_the_form() {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.add(bare.to_str().unwrap());
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        f.add(bare.to_str().unwrap());
        assert_eq!(
            f.key(KeyCode::Enter),
            Action::None,
            "focus starts on Cancelar"
        );
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
    }

    #[test]
    fn an_old_refusal_does_not_stay_under_the_alert_nor_after_it() {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.add("nada");
        assert_eq!(f.status(), Some("A pasta nada não existe."));
        for _ in 0.."nada".len() {
            f.key(KeyCode::Backspace);
        }
        f.type_text(bare.to_str().unwrap());
        f.key(KeyCode::Enter);
        assert!(matches!(f.app.dialog, Some(Dialog::NeedsConfig { .. })));
        assert_eq!(f.status(), None, "the alert opens without the old refusal");
        // Esc and the focused "Cancelar" leave nothing on the status bar either.
        f.app.status = Some("x".into());
        f.key(KeyCode::Esc);
        assert_eq!(f.status(), None);
        f.add(bare.to_str().unwrap());
        f.app.status = Some("x".into());
        f.key(KeyCode::Enter);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), None);
    }

    #[test]
    fn left_right_tab_toggle_the_focus() {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.add(bare.to_str().unwrap());
        let focus = |f: &Fixture| match &f.app.dialog {
            Some(Dialog::NeedsConfig { focus, .. }) => *focus,
            other => panic!("{other:?}"),
        };
        for (key, expected) in [
            (KeyCode::Left, Button::CreateConfig),
            (KeyCode::Right, Button::Cancel),
            (KeyCode::Tab, Button::CreateConfig),
            (KeyCode::Tab, Button::Cancel),
            (KeyCode::BackTab, Button::CreateConfig),
        ] {
            assert_eq!(f.key(key), Action::None);
            assert_eq!(focus(&f), expected, "after {key:?}");
        }
    }

    #[test]
    fn only_the_create_button_opens_the_form() {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.add(bare.to_str().unwrap());
        // Every other key of the alert changes nothing.
        for key in [
            KeyCode::Char('s'),
            KeyCode::Char('c'),
            KeyCode::Char(' '),
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Backspace,
        ] {
            assert_eq!(f.key(key), Action::None, "{key:?}");
            assert!(matches!(f.app.dialog, Some(Dialog::NeedsConfig { .. })));
        }
        f.key(KeyCode::Left);
        // NS-82 (A2): the form, in the TUI, with nothing written yet.
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        let form = f.config_form();
        assert_eq!(form.mode, ConfigMode::Create);
        assert_eq!(form.dir, bare);
        assert_eq!(form.project_id, None);
        assert_eq!(form.focus, 0);
        assert_eq!(form.note, None);
        let defaults: Vec<&str> = config::NICK_KEYS.iter().map(|k| k.default).collect();
        assert_eq!(form.values, defaults);
        assert!(
            !bare.join(".nick").exists(),
            "nothing created before Salvar"
        );
    }

    /// The fields of the config form (NS-82).
    fn key_index(name: &str) -> usize {
        config::NICK_KEYS
            .iter()
            .position(|k| k.name == name)
            .unwrap()
    }

    /// The fixture on the create form of `bare` (a dir with no config).
    fn create_form() -> (Fixture, PathBuf) {
        let mut f = fixture();
        let bare = f.dir("bare", false);
        f.add(bare.to_str().unwrap());
        f.key(KeyCode::Left);
        f.key(KeyCode::Enter);
        (f, bare)
    }

    impl Fixture {
        fn config_form(&self) -> &ConfigForm {
            match &self.app.dialog {
                Some(Dialog::Config(form)) => form,
                other => panic!("not in the config form: {other:?}"),
            }
        }

        /// Moves the focus of the form down to the field of `name`.
        fn focus_field(&mut self, name: &str) {
            let wanted = key_index(name);
            for _ in 0..=config::NICK_KEYS.len() + 2 {
                if self.config_form().focus == wanted {
                    return;
                }
                self.key(KeyCode::Down);
            }
            panic!("{name} never got the focus");
        }

        /// Moves the focus of the form to `[ Salvar ]` and presses Enter.
        fn save_form(&mut self) -> Action {
            let save = config::NICK_KEYS.len();
            while self.config_form().focus != save {
                self.key(KeyCode::Down);
            }
            self.key(KeyCode::Enter)
        }
    }

    /// ↑/↓ and Tab/Shift+Tab move the focus around the fields and the two buttons; Enter on a
    /// field goes to the next one.
    #[test]
    fn the_focus_of_the_form_moves_over_the_fields_and_the_buttons() {
        let (mut f, _) = create_form();
        let n = config::NICK_KEYS.len();
        f.key(KeyCode::Up);
        assert_eq!(
            f.config_form().focus,
            n + 1,
            "↑ from the first field: Cancelar"
        );
        f.key(KeyCode::Up);
        assert_eq!(f.config_form().focus, n, "Salvar");
        f.key(KeyCode::Tab);
        f.key(KeyCode::Tab);
        assert_eq!(f.config_form().focus, 0, "Tab wraps around");
        f.key(KeyCode::BackTab);
        assert_eq!(f.config_form().focus, n + 1);
        f.key(KeyCode::Down);
        assert_eq!(f.config_form().focus, 0);
        for expected in 1..=n {
            assert_eq!(f.key(KeyCode::Enter), Action::None);
            assert_eq!(
                f.config_form().focus,
                expected,
                "Enter on a field goes to the next one"
            );
        }
        // Left/Right on the buttons go between them.
        f.key(KeyCode::Right);
        assert_eq!(f.config_form().focus, n + 1);
        f.key(KeyCode::Left);
        assert_eq!(f.config_form().focus, n);
    }

    /// A text field takes the typing and the paste; a toggle takes Space and ←/→, and no
    /// typing (nor a paste). `q` is typed, never quits.
    #[test]
    fn the_fields_take_typing_paste_and_toggles() {
        let (mut f, _) = create_form();
        f.focus_field("JIRA_URL");
        f.type_text("https://q/");
        f.key(KeyCode::Backspace);
        f.app.handle_paste("x\ny");
        assert_eq!(
            f.config_form().values[key_index("JIRA_URL")],
            "https://qx y"
        );
        f.focus_field("TDD_ENABLED");
        assert_eq!(f.config_form().values[key_index("TDD_ENABLED")], "true");
        f.key(KeyCode::Char(' '));
        assert_eq!(f.config_form().values[key_index("TDD_ENABLED")], "false");
        f.key(KeyCode::Left);
        assert_eq!(f.config_form().values[key_index("TDD_ENABLED")], "true");
        f.key(KeyCode::Right);
        assert_eq!(f.config_form().values[key_index("TDD_ENABLED")], "false");
        assert_eq!(f.ch('q'), Action::None);
        f.app.handle_paste("abc");
        assert_eq!(f.config_form().values[key_index("TDD_ENABLED")], "false");
        assert!(f.app.dialog.as_ref().unwrap().takes_text());
    }

    /// D4: a refused answer keeps the form open with the note and the focus on its field, and
    /// writes nothing; the next Salvar, fixed, goes through.
    #[test]
    fn a_refused_answer_keeps_the_form_with_the_note() {
        let (mut f, bare) = create_form();
        f.focus_field("JAIL_ALLOW_HOSTS");
        f.type_text("a\"b");
        assert_eq!(f.save_form(), Action::None);
        let form = f.config_form();
        assert_eq!(form.note.as_deref(), Some(config::ANSWER_REFUSAL));
        assert_eq!(form.focus, key_index("JAIL_ALLOW_HOSTS"));
        assert!(!bare.join(".nick").exists(), "nothing written");
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        f.key(KeyCode::Backspace);
        f.key(KeyCode::Backspace);
        f.save_form();
        // NS-92, D1: created, the dialog of the instructions opens.
        assert!(matches!(f.app.dialog, Some(Dialog::ProjectInstructions(_))));
        assert_eq!(f.stored(), [bare]);
    }

    /// Salvar creates the tree and the nick.conf in the process (no suspension, no init) and
    /// registers the project, with the message of D5; the answers trimmed.
    #[test]
    fn save_creates_the_config_and_registers_the_project() {
        let (mut f, bare) = create_form();
        f.focus_field("JIRA_URL");
        f.type_text("  https://j/browse/ \t");
        f.focus_field("JAIL_ENABLED");
        f.key(KeyCode::Char(' '));
        assert_eq!(f.save_form(), Action::None);
        // NS-92, D1: created, the dialog of the instructions opens.
        assert!(matches!(f.app.dialog, Some(Dialog::ProjectInstructions(_))));
        let file = bare.join(".nick/nick.conf");
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "Projeto cadastrado: bare ({}). Projeto criado em {} — edite antes de usar.",
                    bare.display(),
                    file.display()
                )
                .as_str()
            )
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            config::skeleton(&[("JIRA_URL", "https://j/browse/"), ("JAIL_ENABLED", "true")])
        );
        assert!(bare.join(".nick/troca").is_dir());
        assert_eq!(f.stored(), std::slice::from_ref(&bare));
        assert_eq!(f.app.rows[0].availability, Availability::Available);
        assert_eq!(f.app.selected, NodeId::Project(f.pid("bare")));
    }

    #[test]
    fn save_with_the_old_file_ends_the_message_with_its_warning() {
        let (mut f, bare) = create_form();
        fs::write(bare.join(".nick.conf"), "x").unwrap();
        f.save_form();
        let file = bare.join(".nick/nick.conf");
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "Projeto cadastrado: bare ({b}). Projeto criado em {c} — edite antes de usar. \
                     Aviso: o arquivo antigo {b}/.nick.conf não foi lido nem alterado — copie os \
                     valores dele para {c} e apague o antigo.",
                    b = bare.display(),
                    c = file.display()
                )
                .as_str()
            )
        );
        assert_eq!(fs::read_to_string(bare.join(".nick.conf")).unwrap(), "x");
    }

    /// D3: a nick.conf that appeared after the form opened is never touched nor completed: the
    /// form closes with the note, and nothing is registered.
    #[test]
    fn a_config_that_appeared_meanwhile_is_not_touched() {
        let (mut f, bare) = create_form();
        fs::create_dir_all(bare.join(".nick")).unwrap();
        fs::write(bare.join(".nick/nick.conf"), "JIRA_URL=\"x\"\n").unwrap();
        f.save_form();
        assert_eq!(f.app.dialog, None);
        // Review NS-82, P1 (decision of the analyst): the project is registered, as after the `N`
        // of the old bin/nick-init; the file is not touched (D3).
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "Projeto cadastrado: bare ({}). Já existe {}. Nada foi alterado.",
                    bare.display(),
                    bare.join(".nick/nick.conf").display()
                )
                .as_str()
            )
        );
        assert_eq!(
            fs::read_to_string(bare.join(".nick/nick.conf")).unwrap(),
            "JIRA_URL=\"x\"\n"
        );
        assert!(!bare.join(".nick/troca").exists(), "not completed");
        assert_eq!(f.stored(), std::slice::from_ref(&bare));
        assert_eq!(f.app.selected, NodeId::Project(f.pid("bare")));
    }

    /// A failure of the tree or of the write stays in the note of the form, with "Nada foi
    /// cadastrado.", and nothing is registered.
    #[test]
    fn a_failure_of_the_creation_stays_in_the_note() {
        let (mut f, bare) = create_form();
        fs::create_dir_all(bare.join(".nick")).unwrap();
        fs::write(bare.join(".nick/troca"), "arquivo").unwrap();
        f.save_form();
        assert_eq!(
            f.config_form().note.as_deref(),
            Some(
                format!(
                    "Erro: não foi possível criar a estrutura .nick/ (.gitignore, troca/ e docs/) \
                     em {}. Nada foi cadastrado.",
                    bare.display()
                )
                .as_str()
            )
        );
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        let (mut f, bare) = create_form();
        fs::create_dir_all(bare.join(".nick/nick.conf")).unwrap();
        f.save_form();
        assert_eq!(
            f.config_form().note.as_deref(),
            Some(
                format!(
                    "Erro: não foi possível gravar {}. Nada foi cadastrado.",
                    bare.join(".nick/nick.conf").display()
                )
                .as_str()
            )
        );
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        // Esc closes it, writing nothing more.
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
    }

    /// Esc, and Enter on Cancelar, close the form writing nothing.
    #[test]
    fn esc_and_cancel_write_nothing() {
        for cancel in [KeyCode::Esc, KeyCode::Enter] {
            let (mut f, bare) = create_form();
            f.focus_field("JIRA_URL");
            f.type_text("https://x/");
            f.app.status = Some("velha".into());
            if cancel == KeyCode::Enter {
                while f.config_form().focus != config::NICK_KEYS.len() + 1 {
                    f.key(KeyCode::Up);
                }
            }
            assert_eq!(f.key(cancel), Action::None);
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.status(), None);
            assert!(!bare.join(".nick").exists());
            assert_eq!(f.stored(), Vec::<PathBuf>::new());
        }
    }

    // ---- the key of the config of a project (NS-82) ----

    /// A fixture with the reader of the `main.rs` (`launcher::project_config`) and the project
    /// `proj` registered with `text` in its nick.conf, selected on the tree.
    fn with_config(text: &str) -> (Fixture, PathBuf) {
        let f = fixture();
        let Fixture { _tmp, root, app } = f;
        let mut f = Fixture {
            _tmp,
            root,
            app: app.with_config_reader(Box::new(crate::launcher::project_config)),
        };
        let p = f.dir("proj", true);
        fs::write(projects::config_file(&p), text).unwrap();
        f.add(p.to_str().unwrap());
        assert_eq!(f.app.selected, NodeId::Project(f.pid("proj")));
        f.app.status = None;
        (f, p)
    }

    /// DirMissing: the refusal on the bar, in the mold of the others of a project not available.
    #[test]
    fn c_on_a_project_without_its_folder_is_refused() {
        let (mut f, p) = with_config(&config::skeleton(&[]));
        fs::remove_dir_all(&p).unwrap();
        f.app.refresh_tree();
        assert_eq!(f.ch('c'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                "Projeto indisponível: [indisponível: pasta não encontrada]. A configuração só é \
                 criada ou editada com a pasta do projeto no lugar."
            )
        );
        assert!(!p.exists(), "nothing created");
    }

    /// ConfigMissing: the create form of the project registered; Salvar says only "Projeto
    /// criado ..." and the project becomes available.
    #[test]
    fn c_on_a_project_without_its_config_creates_it() {
        let (mut f, p) = with_config(&config::skeleton(&[]));
        fs::remove_file(projects::config_file(&p)).unwrap();
        f.app.refresh_tree();
        assert_eq!(f.app.rows[0].availability, Availability::ConfigMissing);
        f.ch('C');
        let form = f.config_form();
        assert_eq!(form.mode, ConfigMode::Create);
        assert_eq!(form.project_id, Some(f.pid("proj")));
        f.focus_field("JIRA_URL");
        f.type_text("https://j/browse/");
        f.save_form();
        // NS-92, D1: created, the dialog of the instructions opens, for the project registered.
        assert!(matches!(
            &f.app.dialog,
            Some(Dialog::ProjectInstructions(view)) if view.project.path == p
        ));
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "Projeto criado em {} — edite antes de usar.",
                    projects::config_file(&p).display()
                )
                .as_str()
            )
        );
        assert_eq!(
            fs::read_to_string(projects::config_file(&p)).unwrap(),
            include_str!("../tests/fixtures/config/nick.conf.jira_url")
        );
        assert_eq!(f.app.rows[0].availability, Availability::Available);
        assert_eq!(f.app.rows[0].jira_url.as_deref(), Some("https://j/browse/"));
        assert_eq!(f.stored(), [p], "registered once");
        // A failure in a project registered says "Nada foi alterado.".
        let (mut f, p) = with_config("");
        fs::remove_file(projects::config_file(&p)).unwrap();
        fs::write(p.join(".nick/troca"), "arquivo").unwrap();
        f.app.refresh_tree();
        f.ch('c');
        f.save_form();
        assert_eq!(
            f.config_form().note.as_deref(),
            Some(
                format!(
                    "Erro: não foi possível criar a estrutura .nick/ (.gitignore, troca/ e docs/) \
                     em {}. Nada foi alterado.",
                    p.display()
                )
                .as_str()
            )
        );
    }

    /// Available: the Edit, with the value of now of each key (the last accepted line); a toggle
    /// shows its effective value, never marked changed.
    #[test]
    fn c_on_a_project_with_its_config_opens_the_edit() {
        let text = config::skeleton(&[("JIRA_URL", "https://a/"), ("TDD_ENABLED", "")])
            .replace("SENTRY_ENABLED=\"false\"", "SENTRY_ENABLED=\"talvez\"")
            + "JIRA_URL=\"https://b/\"\n";
        let (mut f, _) = with_config(&text);
        assert_eq!(f.ch('c'), Action::None);
        let form = f.config_form();
        assert_eq!(form.mode, ConfigMode::Edit);
        assert_eq!(form.expected, text.as_bytes());
        assert_eq!(form.missing, Vec::<&str>::new());
        assert_eq!(form.values[key_index("JIRA_URL")], "https://b/");
        assert_eq!(
            form.values[key_index("TDD_ENABLED")],
            "true",
            "\"\" keeps TDD on"
        );
        assert_eq!(
            form.values[key_index("SENTRY_ENABLED")],
            "false",
            "invalid is off"
        );
        assert_eq!(form.values, form.initial);
    }

    /// Salvar writes only the lines of the fields changed (A4).
    #[test]
    fn the_edit_saves_only_the_changed_fields() {
        let text = format!("# do time\r\n{}", config::skeleton(&[("TDD_ENABLED", "")]));
        let (mut f, p) = with_config(&text);
        f.ch('c');
        f.focus_field("JIRA_URL");
        f.type_text("https://n/");
        f.focus_field("JAIL_ENABLED");
        f.key(KeyCode::Char(' '));
        f.save_form();
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "Configuração salva em {}.",
                    projects::config_file(&p).display()
                )
                .as_str()
            )
        );
        assert_eq!(
            fs::read(projects::config_file(&p)).unwrap(),
            config::update(
                text.as_bytes(),
                &[("JIRA_URL", "https://n/"), ("JAIL_ENABLED", "true")],
                false
            )
        );
        // The row is read again: the JIRA_URL of the links.
        assert_eq!(f.app.rows[0].jira_url.as_deref(), Some("https://n/"));
    }

    /// The file changed since the form opened: nothing written, the note; nothing changed:
    /// `Nada mudou`, nothing written.
    #[test]
    fn the_edit_refuses_a_changed_file_and_says_when_nothing_changed() {
        let text = config::skeleton(&[]);
        let (mut f, p) = with_config(&text);
        f.ch('c');
        f.focus_field("JIRA_URL");
        f.type_text("https://n/");
        let changed = format!("{text}# outro\n");
        fs::write(projects::config_file(&p), &changed).unwrap();
        f.save_form();
        assert_eq!(
            f.config_form().note.as_deref(),
            Some(
                format!(
                    "O {} mudou desde que o formulário abriu. Nada foi gravado: abra de novo.",
                    projects::config_file(&p).display()
                )
                .as_str()
            )
        );
        assert_eq!(
            fs::read_to_string(projects::config_file(&p)).unwrap(),
            changed
        );
        f.key(KeyCode::Esc);
        // Opened again: nothing changed, nothing written.
        f.ch('c');
        f.focus_field("TDD_ENABLED");
        f.key(KeyCode::Char(' '));
        f.key(KeyCode::Char(' '));
        f.save_form();
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(format!("Nada mudou em {}.", projects::config_file(&p).display()).as_str())
        );
        assert_eq!(
            fs::read_to_string(projects::config_file(&p)).unwrap(),
            changed
        );
    }

    /// A refused answer in the edit: nothing written, the note, the focus on its field.
    #[test]
    fn the_edit_refuses_a_bad_answer() {
        let text = config::skeleton(&[]);
        let (mut f, p) = with_config(&text);
        f.ch('c');
        f.focus_field("STACK_DESCRIPTION");
        f.type_text("a\u{7}b");
        f.save_form();
        assert_eq!(
            f.config_form().note.as_deref(),
            Some(config::ANSWER_REFUSAL)
        );
        assert_eq!(f.config_form().focus, key_index("STACK_DESCRIPTION"));
        assert_eq!(fs::read_to_string(projects::config_file(&p)).unwrap(), text);
    }

    /// A config without some key: the row lacks it (the red warning), the key opens the Update
    /// with the missing keys, and Salvar appends them, even with no field changed; the warning
    /// goes. An invalid value or a malformed line is no missing key.
    #[test]
    fn the_update_appends_the_missing_keys_and_the_warning_goes() {
        let text = "STACK_DESCRIPTION=\"x\"\nTDD_ENABLED=talvez\nJAIL_ENABLED=\"sim\"\n";
        let (mut f, p) = with_config(text);
        let missing: Vec<&str> = config::NICK_KEYS
            .iter()
            .map(|k| k.name)
            .filter(|n| !["STACK_DESCRIPTION", "TDD_ENABLED", "JAIL_ENABLED"].contains(n))
            .collect();
        assert_eq!(f.app.rows[0].missing, missing);
        f.ch('c');
        assert_eq!(f.config_form().mode, ConfigMode::Update);
        assert_eq!(f.config_form().missing, missing);
        f.focus_field("JIRA_URL");
        f.type_text("https://u/");
        f.save_form();
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            fs::read(projects::config_file(&p)).unwrap(),
            config::update(text.as_bytes(), &[("JIRA_URL", "https://u/")], true)
        );
        assert_eq!(
            f.app.rows[0].missing,
            Vec::<&str>::new(),
            "the warning goes"
        );
        // With no field changed, Salvar still appends.
        let (mut f, p) = with_config("JIRA_URL=\"a\"\n");
        f.ch('c');
        f.save_form();
        let saved = fs::read(projects::config_file(&p)).unwrap();
        assert_eq!(saved, config::update(b"JIRA_URL=\"a\"\n", &[], true));
        assert!(config::locate(&saved).missing.is_empty());
    }

    // ---- removing ----

    fn with_one_project() -> (Fixture, PathBuf) {
        let mut f = fixture();
        let p = f.dir("proj", true);
        f.add(p.to_str().unwrap());
        (f, p)
    }

    #[test]
    fn project_reads_refuse_the_real_home_behind_a_symlink() {
        let (mut f, _) = with_one_project();
        let real = f.dir("private", true);
        let alias = f.root.join("alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        f.app.home = Some(alias);
        f.app
            .db
            .insert_project("auto_scrum", "private", real.to_str().unwrap())
            .unwrap();
        f.ch('l');
        f.key(KeyCode::Enter);
        assert!(matches!(f.app.dialog, Some(Dialog::ProjectReads { .. })));
        assert!(f.status().unwrap().contains("HOME"));
    }

    #[test]
    fn project_reads_dialog() {
        let (mut f, p) = with_one_project();
        let a = f.app.selected_project().unwrap().id;
        f.ch('l');
        assert!(f.app.dialog.is_none());
        assert!(f.app.status.as_deref().unwrap().contains("Não há outro"));
        let b = f
            .app
            .db
            .insert_project("auto_scrum", "B", "/other")
            .unwrap();
        f.app
            .db
            .insert_project("auto_scrum", "C", p.join("sub").to_str().unwrap())
            .unwrap();
        f.ch('l');
        f.key(KeyCode::Enter);
        assert!(f.app.dialog.as_ref().unwrap().touches_jail());
        f.ch('n');
        assert!(f.app.db.list_project_reads(a).unwrap().is_empty());
        f.ch(' ');
        f.ch('s');
        assert_eq!(f.app.db.list_project_reads(a).unwrap(), [b]);
        assert!(matches!(
            &f.app.dialog,
            Some(Dialog::ProjectReads { choices, .. }) if choices.len() == 2 && choices[0].1
        ));
        f.key(KeyCode::Enter);
        f.ch('j');
        f.key(KeyCode::Enter);
        assert!(f.app.status.as_deref().unwrap().contains("dentro"));
        assert!(f.app.db.list_project_reads(a).unwrap().is_empty());
        f.key(KeyCode::Esc);
        assert!(f.app.dialog.is_none());
    }

    #[test]
    fn r_asks_for_confirmation_with_the_project() {
        let (mut f, p) = with_one_project();
        assert_eq!(f.ch('r'), Action::None);
        match &f.app.dialog {
            Some(Dialog::ConfirmRemove { project, .. }) => assert_eq!(project.path, p),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn s_and_capital_s_remove() {
        for c in ['s', 'S'] {
            let (mut f, _) = with_one_project();
            f.ch('r');
            assert_eq!(f.ch(c), Action::None);
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.stored(), Vec::<PathBuf>::new());
            assert_eq!(f.names(), Vec::<String>::new());
            assert_eq!(
                f.status(),
                Some("Projeto removido do nick: proj. Nenhum arquivo foi apagado.")
            );
        }
    }

    #[test]
    fn n_enter_and_any_other_key_cancel_the_removal() {
        for key in [
            KeyCode::Char('n'),
            KeyCode::Char('N'),
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Char('x'),
            KeyCode::Char('y'),
        ] {
            let (mut f, p) = with_one_project();
            f.ch('r');
            assert_eq!(f.key(key), Action::None, "{key:?}");
            assert_eq!(f.app.dialog, None, "{key:?}");
            assert_eq!(f.stored(), std::slice::from_ref(&p), "{key:?}");
        }
    }

    #[test]
    fn r_on_an_empty_list_does_nothing() {
        let mut f = fixture();
        f.key(KeyCode::Enter);
        assert_eq!(f.ch('r'), Action::None);
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn removing_the_last_row_keeps_the_selection_in_range() {
        let mut f = fixture();
        let a = f.dir("a", true);
        let b = f.dir("b", true);
        f.add(a.to_str().unwrap());
        f.add(b.to_str().unwrap());
        let node = |f: &Fixture, rel| crate::tree::NodeId::Project(f.pid(rel));
        assert_eq!(f.app.selected, node(&f, "b"));
        f.ch('r');
        f.ch('s');
        assert_eq!(f.app.selected, node(&f, "a"));
        assert_eq!(f.names(), ["a"]);
    }

    // ---- availability ----

    #[test]
    fn availability_is_computed_again_after_each_key() {
        let (mut f, p) = with_one_project();
        assert_eq!(f.app.rows[0].availability, Availability::Available);
        fs::remove_file(projects::config_file(&p)).unwrap();
        f.key(KeyCode::Down);
        assert_eq!(f.app.rows[0].availability, Availability::ConfigMissing);
        fs::remove_dir_all(&p).unwrap();
        f.key(KeyCode::Esc);
        f.key(KeyCode::Enter);
        assert_eq!(f.app.rows[0].availability, Availability::DirMissing);
    }

    /// Typing in a dialog is not an action on the list (plan D9): no query and no disk check
    /// per key (review NS-31, P3; a stuck network mount would freeze every key). Closing it is.
    #[test]
    fn typing_in_a_dialog_does_not_refresh_the_list() {
        let (mut f, p) = with_one_project();
        fs::remove_file(projects::config_file(&p)).unwrap();
        f.ch('a');
        f.type_text("abc");
        f.key(KeyCode::Backspace);
        assert_eq!(
            f.app.rows[0].availability,
            Availability::Available,
            "not recomputed while typing"
        );
        f.key(KeyCode::Esc);
        assert_eq!(f.app.rows[0].availability, Availability::ConfigMissing);
        // The same in the removal confirmation: the answer closes it and refreshes.
        fs::remove_dir_all(&p).unwrap();
        f.ch('r');
        assert_eq!(f.app.rows[0].availability, Availability::ConfigMissing);
        f.ch('n');
        assert_eq!(f.app.rows[0].availability, Availability::DirMissing);
    }

    // ---- tickets (NS-32) ----

    /// Registers `rel` (with config) and opens its node on the tree (selected).
    fn with_tickets(rel: &str) -> (Fixture, PathBuf) {
        let mut f = fixture();
        let p = f.dir(rel, true);
        f.add(p.to_str().unwrap());
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        let id = f.app.selected_project().expect("the project selected").id;
        assert!(
            f.app.tree.is_open(crate::tree::NodeId::Project(id)),
            "{:?}",
            f.status()
        );
        (f, p)
    }

    impl Fixture {
        /// The tickets of the project of the selected node on the tree, in order.
        fn visible_tickets(&self) -> Vec<&crate::tickets::Ticket> {
            let project = self.app.selected_project().map(|p| p.id);
            self.app
                .visible()
                .iter()
                .filter_map(|row| match row.id {
                    crate::tree::NodeId::Ticket(id) => self.app.ticket(id),
                    _ => None,
                })
                .filter(|t| Some(t.project_id) == project)
                .collect()
        }

        /// The keys of the tickets of the project of the selected node, as the tree lists them.
        fn keys(&self) -> Vec<String> {
            self.visible_tickets()
                .iter()
                .map(|t| t.key.clone())
                .collect()
        }

        /// The key of the selected ticket.
        fn selected_key(&self) -> Option<String> {
            match self.app.selected {
                crate::tree::NodeId::Ticket(id) => self.app.ticket(id).map(|t| t.key.clone()),
                _ => None,
            }
        }

        /// Selects the project of the selected node (where `a` creates a ticket).
        fn on_project(&mut self) {
            if let Some(id) = self.app.selected_project().map(|p| p.id) {
                self.app.select(crate::tree::NodeId::Project(id));
            }
        }

        /// From an agent node, selects its ticket (where `g`, `m`, `i` act).
        fn on_ticket(&mut self) {
            if let crate::tree::NodeId::Agent(id) = self.app.selected {
                let owner = match self.app.agent(id) {
                    Some(agent) => agent.owner,
                    None => self.app.agent_record(id).expect("read").owner,
                };
                self.app.select(owner.into());
            }
        }

        /// Selects the ticket `key` of the project of the selected node.
        fn select_key(&mut self, key: &str) {
            let id = self
                .visible_tickets()
                .iter()
                .find(|t| t.key == key)
                .unwrap_or_else(|| panic!("{key} not listed"))
                .id;
            self.app.select(crate::tree::NodeId::Ticket(id));
        }

        fn all_tickets(&self) -> Vec<crate::tickets::Ticket> {
            let id = self.app.selected_project().expect("a project selected").id;
            self.app.db.list_tickets(id, true).unwrap()
        }

        /// Creates a ticket through the dialog, on the node of the project of the selected
        /// node: `a`, the title, Tab, the ID, Enter.
        fn new_ticket(&mut self, title: &str, jira: &str) -> Action {
            self.on_project();
            self.ch('a');
            self.type_text(title);
            self.key(KeyCode::Tab);
            self.type_text(jira);
            self.key(KeyCode::Enter)
        }
    }

    #[test]
    fn enter_and_right_open_the_tickets_of_an_available_project() {
        for open in [KeyCode::Enter, KeyCode::Right] {
            let mut f = fixture();
            let p = f.dir("proj", true);
            f.add(p.to_str().unwrap());
            f.app.status = Some("x".into());
            assert_eq!(f.key(open), Action::None);
            let id = f.pid("proj");
            assert!(f.app.tree.is_open(crate::tree::NodeId::Project(id)));
            assert_eq!(f.app.selected_project().unwrap().path, p);
            assert_eq!(f.keys(), Vec::<String>::new());
            assert!(!f.app.tree.show_hidden);
            assert_eq!(f.status(), None);
        }
    }

    #[test]
    fn enter_on_an_empty_projects_list_does_nothing() {
        let mut f = fixture();
        f.key(KeyCode::Enter);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.rows(), [MODULE], "a module without projects is a leaf");
    }

    #[test]
    fn esc_and_left_go_back_to_the_projects_with_it_selected() {
        for back in [KeyCode::Esc, KeyCode::Left] {
            let mut f = fixture();
            let a = f.dir("a", true);
            let b = f.dir("b", true);
            f.add(a.to_str().unwrap());
            f.add(b.to_str().unwrap());
            let node = crate::tree::NodeId::Project(f.pid("b"));
            assert_eq!(f.app.selected, node);
            f.key(KeyCode::Enter);
            f.ch('f');
            assert!(f.app.tree.show_hidden);
            assert_eq!(f.key(back), Action::None);
            assert_eq!(f.app.selected, node, "b is still selected");
            assert!(!f.app.tree.is_open(node), "and closed");
            // Decision 8 of NS-38: the filters are global, they stay on.
            assert!(f.app.tree.show_hidden, "the filter stays on");
        }
    }

    #[test]
    fn a_opens_the_new_ticket_dialog_on_the_title() {
        let (mut f, _) = with_tickets("proj");
        assert_eq!(f.ch('a'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::NewTicket {
                project_id: f.pid("proj"),
                item: NewItem::Ticket { epic_id: None },
                title: String::new(),
                jira_id: String::new(),
                focus: TicketField::Title,
            })
        );
    }

    #[test]
    fn tab_shift_tab_up_down_switch_the_field_and_typing_goes_to_it() {
        let (mut f, _) = with_tickets("proj");
        f.ch('a');
        f.type_text("Tq");
        f.key(KeyCode::Tab);
        f.type_text("NS-1");
        f.key(KeyCode::BackTab);
        f.type_text("x");
        f.key(KeyCode::Down);
        f.key(KeyCode::Backspace);
        f.key(KeyCode::Up);
        let alt = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT);
        f.app.handle_key(alt);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::NewTicket {
                project_id: f.pid("proj"),
                item: NewItem::Ticket { epic_id: None },
                title: "Tqx".into(),
                jira_id: "NS-".into(),
                focus: TicketField::Title,
            })
        );
    }

    #[test]
    fn enter_creates_from_either_field_and_selects_the_new_ticket() {
        let (mut f, _) = with_tickets("proj");
        assert_eq!(f.new_ticket("Primeiro", "NS-1"), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some("Ticket criado: NS-1 — Primeiro."));
        // Enter on the title field also confirms.
        f.on_project();
        f.ch('a');
        f.type_text("Segundo");
        f.key(KeyCode::Enter);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.keys().len(), 2);
        let second = f.visible_tickets()[1].clone();
        assert_eq!(
            f.selected_key().as_deref(),
            Some(second.key.as_str()),
            "the new one is selected"
        );
        assert!(second.is_provisional);
        assert_eq!(
            f.status(),
            Some(format!("Ticket criado com o ID provisório {}: Segundo.", second.key).as_str())
        );
    }

    #[test]
    fn esc_cancels_the_new_ticket_and_stores_nothing() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("fica", "NS-1");
        f.ch('a');
        f.type_text("abandonado");
        f.key(KeyCode::Tab);
        f.type_text("NS-2");
        f.app.status = Some("x".into());
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), None);
        assert_eq!(f.all_tickets().len(), 1);
    }

    #[test]
    fn refusals_keep_the_dialog_with_what_was_typed() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("a", "NS-1");
        let cases = [
            ("   ", "NS-2", "Informe o título do ticket."),
            ("b", "a/b", crate::tickets::INVALID_ID_MESSAGE),
            (
                "b",
                "NS-1",
                "Já existe um ticket com o ID NS-1 neste projeto.",
            ),
        ];
        for (title, jira, message) in cases {
            f.new_ticket(title, jira);
            assert_eq!(f.status(), Some(message), "{title:?} {jira:?}");
            assert_eq!(
                f.app.dialog,
                Some(Dialog::NewTicket {
                    project_id: f.pid("proj"),
                    item: NewItem::Ticket { epic_id: None },
                    title: title.into(),
                    jira_id: jira.into(),
                    focus: TicketField::JiraId,
                })
            );
            f.key(KeyCode::Esc);
        }
        assert_eq!(f.all_tickets().len(), 1);
    }

    #[test]
    fn e_edits_the_title_prefilled_and_validates_it() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("Velho", "NS-1");
        let ticket = f.visible_tickets()[0].clone();
        assert_eq!(f.ch('e'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::EditTitle {
                ticket: ticket.clone(),
                input: "Velho".into(),
            })
        );
        for _ in 0.."Velho".len() {
            f.key(KeyCode::Backspace);
        }
        f.type_text(" ");
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Informe o título do ticket."));
        assert_eq!(
            f.app.dialog,
            Some(Dialog::EditTitle {
                ticket: ticket.clone(),
                input: " ".into(),
            })
        );
        f.type_text("Novo q");
        f.key(KeyCode::Enter);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some("Título atualizado: NS-1."));
        assert_eq!(f.visible_tickets()[0].title, "Novo q");
        assert_eq!(f.visible_tickets()[0].key, "NS-1");
        // Esc cancels without saving.
        f.ch('e');
        f.type_text("zzz");
        f.key(KeyCode::Esc);
        assert_eq!(f.visible_tickets()[0].title, "Novo q");
    }

    #[test]
    fn e_and_o_on_an_empty_list_do_nothing() {
        let (mut f, _) = with_tickets("proj");
        for c in ['e', 'o'] {
            assert_eq!(f.ch(c), Action::None);
            assert_eq!(f.app.dialog, None);
        }
    }

    #[test]
    fn o_asks_and_only_s_hides() {
        for (key, hidden) in [
            (KeyCode::Char('s'), true),
            (KeyCode::Char('S'), true),
            (KeyCode::Char('n'), false),
            (KeyCode::Enter, false),
            (KeyCode::Esc, false),
            (KeyCode::Char('q'), false),
        ] {
            let (mut f, _) = with_tickets("proj");
            f.new_ticket("t", "NS-1");
            let ticket = f.visible_tickets()[0].clone();
            assert_eq!(f.ch('o'), Action::None);
            assert_eq!(f.app.dialog, Some(Dialog::ConfirmHide { ticket }));
            assert_eq!(f.key(key), Action::None, "{key:?}");
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.all_tickets()[0].hidden_at.is_some(), hidden, "{key:?}");
            assert_eq!(f.keys().is_empty(), hidden, "{key:?}");
            if hidden {
                assert_eq!(
                    f.status(),
                    Some(
                        "Ticket ocultado: NS-1. Ele continua no banco e pode ser restaurado \
                         (f mostra os ocultos)."
                    )
                );
            }
        }
    }

    #[test]
    fn f_shows_the_hidden_ones_and_o_restores_without_asking() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("a", "NS-1");
        f.new_ticket("b", "NS-2");
        f.select_key("NS-1");
        f.ch('o');
        f.ch('s');
        assert_eq!(f.keys(), ["NS-2"]);
        assert_eq!(f.ch('f'), Action::None);
        assert!(f.app.tree.show_hidden);
        assert_eq!(f.keys(), ["NS-2", "NS-1"]);
        f.select_key("NS-1");
        assert_eq!(f.ch('o'), Action::None);
        assert_eq!(f.app.dialog, None, "no confirmation to restore");
        assert_eq!(f.status(), Some("Ticket restaurado: NS-1."));
        assert!(f.all_tickets().iter().all(|t| t.hidden_at.is_none()));
        assert_eq!(f.ch('f'), Action::None);
        assert!(!f.app.tree.show_hidden);
        assert_eq!(f.keys(), ["NS-2", "NS-1"]);
    }

    #[test]
    fn up_down_move_within_the_tickets() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("a", "A");
        f.new_ticket("b", "B");
        let key = |f: &Fixture| f.selected_key();
        assert_eq!(key(&f).as_deref(), Some("B"));
        f.key(KeyCode::Down);
        assert_eq!(key(&f).as_deref(), Some("B"), "stops at the last row");
        f.key(KeyCode::Up);
        assert_eq!(key(&f).as_deref(), Some("A"));
        // On the tree, up from the first ticket is its project (NS-38).
        f.ch('k');
        assert_eq!(f.app.selected, crate::tree::NodeId::Project(f.pid("proj")));
        f.ch('j');
        f.ch('j');
        assert_eq!(key(&f).as_deref(), Some("B"));
    }

    #[test]
    fn hiding_the_last_ticket_keeps_the_selection_in_range() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("a", "A");
        f.new_ticket("b", "B");
        f.ch('o');
        f.ch('s');
        assert_eq!(f.selected_key().as_deref(), Some("A"));
        assert_eq!(f.keys(), ["A"]);
    }

    #[test]
    fn q_quits_the_tickets_list_but_not_its_dialogs() {
        for c in ['q', 'Q'] {
            let (mut f, _) = with_tickets("proj");
            assert_eq!(f.ch(c), Action::Quit);
        }
        let (mut f, _) = with_tickets("proj");
        f.ch('a');
        assert_eq!(f.ch('q'), Action::None);
        f.key(KeyCode::Tab);
        assert_eq!(f.ch('Q'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::NewTicket {
                project_id: f.pid("proj"),
                item: NewItem::Ticket { epic_id: None },
                title: "q".into(),
                jira_id: "Q".into(),
                focus: TicketField::JiraId,
            })
        );
        f.key(KeyCode::Enter);
        f.ch('e');
        assert_eq!(f.ch('q'), Action::None);
        assert!(matches!(f.app.dialog, Some(Dialog::EditTitle { .. })));
        f.key(KeyCode::Esc);
        f.ch('o');
        assert_eq!(f.ch('q'), Action::None, "it cancels the confirmation");
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn ctrl_c_quits_from_the_tickets_and_every_dialog() {
        let (mut f, _) = with_tickets("proj");
        assert_eq!(f.ctrl_c(), Action::Quit);
        f.ch('a');
        assert_eq!(f.ctrl_c(), Action::Quit);
        f.type_text("t");
        f.key(KeyCode::Enter);
        f.ch('e');
        assert_eq!(f.ctrl_c(), Action::Quit);
        f.key(KeyCode::Esc);
        f.ch('o');
        assert_eq!(f.ctrl_c(), Action::Quit);
    }

    #[test]
    fn the_tickets_of_a_project_do_not_show_in_another() {
        let mut f = fixture();
        let a = f.dir("a", true);
        let b = f.dir("b", true);
        f.add(a.to_str().unwrap());
        f.add(b.to_str().unwrap());
        f.app.select(crate::tree::NodeId::Project(f.pid("a")));
        f.key(KeyCode::Enter);
        f.new_ticket("de a", "NS-1");
        f.app.select(crate::tree::NodeId::Project(f.pid("b")));
        f.key(KeyCode::Enter);
        assert_eq!(f.app.selected_project().unwrap().path, b);
        assert_eq!(f.keys(), Vec::<String>::new());
        f.new_ticket("de b", "NS-1");
        assert_eq!(
            f.status(),
            Some("Ticket criado: NS-1 — de b."),
            "same ID is fine"
        );
        assert_eq!(f.visible_tickets()[0].title, "de b");
    }

    #[test]
    fn the_removal_confirmation_counts_the_tickets_and_removes_them() {
        let (mut f, _) = with_tickets("proj");
        f.new_ticket("a", "NS-1");
        f.new_ticket("b", "NS-2");
        f.ch('o');
        f.ch('s');
        let id = f.app.selected_project().unwrap().id;
        f.app.select(crate::tree::NodeId::Project(id));
        f.ch('r');
        match &f.app.dialog {
            Some(Dialog::ConfirmRemove { tickets, .. }) => assert_eq!(*tickets, 2),
            other => panic!("{other:?}"),
        }
        f.ch('s');
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        assert_eq!(f.app.db.count_tickets(id).unwrap(), 0);
        // Without tickets, the count is 0.
        let (mut f, _) = with_one_project();
        f.ch('r');
        match &f.app.dialog {
            Some(Dialog::ConfirmRemove { tickets, .. }) => assert_eq!(*tickets, 0),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn key_releases_are_ignored() {
        let mut f = fixture();
        let mut release = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert_eq!(f.app.handle_key(release), Action::None);
    }

    // ---- agents (NS-33; the flow of the stages, NS-35) ----

    use crate::agents::{self, Stage};
    use crate::deps::Deps;
    use crate::editor::{EditorOutcome, EditorRunner};
    use crate::launch::{AgentLauncher, LinkCheck, Precheck, RenderRequest, Rendered, SpawnError};
    use crate::stages::StageType;

    /// A fake launcher: records the calls and returns the scripted results. `ids` are the
    /// agent ids of the spawns (NS-34), and `kinds` the type and the prompt file of each spawn
    /// (NS-35), apart so `spawns` keeps the shape of the NS-33.
    struct FakeLauncher {
        variants: Vec<Option<crate::variants::Applied>>,
        /// The projects checked.
        checks: Vec<PathBuf>,
        renders: Vec<(PathBuf, RenderRequest)>,
        /// The project, the session and the name of each spawn.
        spawns: Vec<(PathBuf, String, String)>,
        ids: Vec<i64>,
        kinds: Vec<(StageType, PathBuf)>,
        /// NS-70: the engine of each launch, new or resumed, in order.
        engines: Vec<agents::Engine>,
        /// The resumes (NS-39): the stage, the key at the opening and the key of now.
        resumes: Vec<(Stage, Option<String>, String)>,
        /// Whether each resume named an epic (`--epic-id`, NS-40) and not a ticket.
        resume_epics: Vec<bool>,
        /// The `jail_off` of each resume (NS-57: `--no-jail`).
        jail_offs: Vec<bool>,
        /// The message of each resume (NS-96: a new round of the suite).
        messages: Vec<Option<String>>,
        resume_jails: Vec<Option<bool>>,
        codex_checks: Vec<String>,
        codex_lookup: crate::codex::index::Lookup,
        /// The sessions whose conversation was asked for (NS-39).
        conversations: Vec<String>,
        conversation_engines: Vec<Engine>,
        check: Result<Precheck, String>,
        render: Result<Rendered, String>,
        /// Whether the prompt has the block of what came back, with the body asked for.
        renders_giveback: bool,
        conversation: Result<bool, String>,
        /// The session the conversation went on in (NS-50), when found; None: the session asked.
        latest: Option<String>,
        /// The sessions whose link was checked (NS-62: `--link-check`).
        link_checks: Vec<String>,
        link_engines: Vec<Engine>,
        /// The answer of `link_check` (NS-62).
        link: Result<LinkCheck, String>,
        reads: Vec<Vec<crate::jail::ReadLink>>,
        spawn: Result<Vec<String>, SpawnError>,
        /// NS-104: the round (key, number) whose saved ref is looked for at each spawn, and what
        /// `snapshot::saved` said then.
        probe: Option<(String, usize)>,
        probed: Vec<Option<bool>>,
    }

    /// The log of the fake render.
    const LOG: &str = "/logs/po_discussion_20261119_120000.md";

    /// A rendered prompt of `rows` lines (`linha 1`, `linha 2`, ...).
    fn rendered(rows: usize) -> Rendered {
        Rendered {
            log: PathBuf::from(LOG),
            prompt: (1..=rows).map(|i| format!("linha {i}\n")).collect(),
            status: "Jail (ai-jail): desligada — o agente roda direto no seu shell.".into(),
            warning: None,
        }
    }

    impl FakeLauncher {
        fn new(jail: bool) -> FakeLauncher {
            FakeLauncher {
                variants: vec![],
                checks: Vec::new(),
                renders: Vec::new(),
                spawns: Vec::new(),
                ids: Vec::new(),
                kinds: Vec::new(),
                engines: Vec::new(),
                resumes: Vec::new(),
                resume_epics: Vec::new(),
                jail_offs: Vec::new(),
                messages: Vec::new(),
                resume_jails: Vec::new(),
                codex_checks: Vec::new(),
                codex_lookup: crate::codex::index::Lookup::NotFound,
                conversations: Vec::new(),
                conversation_engines: Vec::new(),
                check: Ok(Precheck {
                    jail,
                    jira: false,
                    sentry: false,
                    jira_url: None,
                    warning: None,
                }),
                render: Ok(rendered(3)),
                renders_giveback: false,
                conversation: Ok(true),
                latest: None,
                link_checks: Vec::new(),
                link_engines: Vec::new(),
                link: Ok(LinkCheck::Missing),
                reads: vec![],
                spawn: Ok(vec![]),
                probe: None,
                probed: Vec::new(),
            }
        }
    }

    impl AgentLauncher for FakeLauncher {
        fn check(&mut self, project: &Path) -> Result<Precheck, String> {
            self.checks.push(project.to_path_buf());
            self.check.clone()
        }

        fn render(&mut self, project: &Path, request: &RenderRequest) -> Result<Rendered, String> {
            self.renders.push((project.to_path_buf(), request.clone()));
            let mut rendered = self.render.clone()?;
            if self.renders_giveback {
                rendered.prompt = prompt_with_giveback(request.giveback.as_deref());
            }
            Ok(rendered)
        }

        fn has_conversation(
            &mut self,
            _: &Path,
            session_id: &str,
            engine: Engine,
        ) -> Result<Option<String>, String> {
            self.conversations.push(session_id.to_string());
            self.conversation_engines.push(engine);
            let found = self.conversation.clone()?;
            Ok(found.then(|| {
                self.latest
                    .clone()
                    .unwrap_or_else(|| session_id.to_string())
            }))
        }

        fn link_check(
            &mut self,
            _: &Path,
            session_id: &str,
            engine: Engine,
        ) -> Result<LinkCheck, String> {
            self.link_checks.push(session_id.to_string());
            self.link_engines.push(engine);
            self.link.clone()
        }

        fn codex_session(
            &mut self,
            _: &Path,
            session: &str,
        ) -> Result<launch::CodexLookup, String> {
            self.codex_checks.push(session.to_owned());
            Ok(launch::CodexLookup {
                path: PathBuf::from(crate::codex::index::INDEX_FILE),
                result: self.codex_lookup.clone(),
            })
        }

        fn spawn(
            &mut self,
            project: &Path,
            agent_id: i64,
            session_id: &str,
            name: &str,
            _label: Option<&str>,
            launch: Launch,
        ) -> Result<Vec<String>, SpawnError> {
            self.reads.push(launch.reads().to_vec());
            self.ids.push(agent_id);
            if let Some((key, round)) = &self.probe {
                self.probed
                    .push(crate::snapshot::saved(project, key, *round));
            }
            self.variants.push(launch.variant().cloned());
            match launch {
                Launch::New {
                    reads: _,
                    variant: _,
                    kind,
                    engine,
                    prompt_file,
                } => {
                    self.engines.push(engine);
                    self.kinds.push((kind, prompt_file.to_path_buf()));
                }
                Launch::Resume {
                    reads: _,
                    variant: _,
                    stage,
                    engine,
                    opened_key,
                    holder_key:
                        holder @ (HolderKey::Ticket(ticket_key) | HolderKey::Epic(ticket_key)),
                    jail_off,
                    last_jail,
                    message,
                } => {
                    self.engines.push(engine);
                    self.jail_offs.push(jail_off);
                    self.messages
                        .push(message.map(|m| String::from_utf8(m.to_vec()).unwrap()));
                    self.resume_jails.push(last_jail);
                    self.resume_epics.push(matches!(holder, HolderKey::Epic(_)));
                    self.resumes.push((
                        stage,
                        opened_key.map(str::to_string),
                        ticket_key.to_string(),
                    ));
                }
            }
            self.spawns.push((
                project.to_path_buf(),
                session_id.to_string(),
                name.to_string(),
            ));
            self.spawn.clone()
        }
    }

    /// A fake editor: records (label, text) of each call and returns the next outcome.
    struct FakeEditor {
        calls: Vec<(String, String)>,
        outcomes: Vec<EditorOutcome>,
    }

    impl FakeEditor {
        fn new(outcomes: Vec<EditorOutcome>) -> FakeEditor {
            FakeEditor {
                calls: Vec::new(),
                outcomes,
            }
        }
    }

    impl EditorRunner for FakeEditor {
        fn edit(&mut self, label: &str, text: &str) -> EditorOutcome {
            self.calls.push((label.to_string(), text.to_string()));
            self.outcomes.remove(0)
        }
    }

    /// A project `proj` with the tickets NS-1 and NS-2 open, and the agents wired: the locks
    /// under <root>/state/agents.
    fn with_agents() -> (Fixture, PathBuf) {
        let (mut f, p) = with_tickets("proj");
        f.new_ticket("Primeiro", "NS-1");
        f.new_ticket("Segundo", "NS-2");
        f.app.agents_dir = Some(f.root.join("state/agents"));
        f.app.prompt_logs = Some(f.root.join("state"));
        f.select(f.tnode("NS-1"));
        assert_eq!(f.keys(), ["NS-2", "NS-1"]);
        (f, p)
    }

    fn write_complexity_plan(project: &Path, score: &str) {
        let dir = docs::docs_dir(project, "NS-1");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(docs::PLAN_FILE_NAME), format!(
            "## Complexidade\n- Arquivos afetados: 3\n- Migração: aditiva\n- Dependência nova: não\n- Área sensível: nenhuma\n- Testes na área: sim\n- Pontos em aberto: 0\n- Nota: {score}\n- Justificativa: três arquivos\n"
        )).unwrap();
    }

    #[test]
    fn development_suggests_an_engine_from_the_default_plan() {
        use crate::complexity::Assessment;

        for (kind, plan, codex, expected, index) in [
            (
                StageType::Development,
                Some("4"),
                true,
                Some((Engine::Codex, Some("scored"))),
                1,
            ),
            (
                StageType::Development,
                Some("7"),
                true,
                Some((Engine::Claude, Some("scored"))),
                0,
            ),
            (
                StageType::Development,
                Some("4"),
                false,
                Some((Engine::Codex, Some("scored"))),
                0,
            ),
            (
                StageType::Development,
                Some("11"),
                true,
                Some((Engine::Claude, Some("invalid"))),
                0,
            ),
            (
                StageType::Development,
                Some(""),
                true,
                Some((Engine::Claude, Some("missing"))),
                0,
            ),
            (
                StageType::Development,
                None,
                true,
                Some((Engine::Claude, Some("no_plan"))),
                0,
            ),
            (
                StageType::Review,
                Some("4"),
                true,
                Some((Engine::Claude, None)),
                0,
            ),
            (StageType::TechLeader, Some("4"), true, None, 0),
            (StageType::PoDiscussion, Some("4"), true, None, 0),
        ] {
            let (mut f, project) = with_agents();
            f.app.deps.codex = codex;
            if let Some("") = plan {
                let dir = docs::docs_dir(&project, "NS-1");
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join(docs::PLAN_FILE_NAME), "# Plano").unwrap();
            } else if let Some(score) = plan {
                write_complexity_plan(&project, score);
            }
            f.g(&mut FakeLauncher::new(false));
            f.choose_type_for_agent(kind);
            let Some(Dialog::ChooseEngine {
                suggestion,
                index: selected,
                ..
            }) = f.app.dialog
            else {
                panic!("expected the engine step");
            };
            assert_eq!(selected, index);
            assert_eq!(
                suggestion
                    .as_ref()
                    .map(|s| (s.engine, s.complexity_columns().0)),
                expected
            );
            if let Some(Suggestion {
                reason:
                    suggestion::Reason::Complexity(Assessment::Scored {
                        score,
                        justification,
                    }),
                ..
            }) = suggestion
            {
                assert_eq!(score.to_string(), plan.unwrap());
                assert_eq!(justification, "três arquivos");
            }
        }
    }

    fn insert_review_test_dev(f: &Fixture, engine: Engine, session: &str) -> Agent {
        f.app
            .db
            .insert_agent(
                Owner::Ticket(f.tnode_id("NS-1")),
                Stage::Development.key(),
                engine.key(),
                session,
                "Dev",
                "NS-1",
                None,
            )
            .unwrap()
    }

    #[test]
    fn review_suggests_the_opposite_of_the_latest_dev() {
        use Engine::{Claude, Codex};

        for (devs, codex, engine, reason, index) in [
            (&[][..], true, Claude, suggestion::Reason::NoDev, 0),
            (
                &[(Claude, false)][..],
                true,
                Codex,
                suggestion::Reason::OppositeOfDev(Claude),
                1,
            ),
            (
                &[(Codex, false)][..],
                true,
                Claude,
                suggestion::Reason::OppositeOfDev(Codex),
                0,
            ),
            (
                &[(Claude, false), (Codex, true)][..],
                true,
                Claude,
                suggestion::Reason::OppositeOfDev(Codex),
                0,
            ),
            (
                &[(Claude, false)][..],
                false,
                Codex,
                suggestion::Reason::OppositeOfDev(Claude),
                0,
            ),
        ] {
            let (mut f, _) = with_agents();
            for (i, &(dev, stopped)) in devs.iter().enumerate() {
                let agent = insert_review_test_dev(&f, dev, &format!("dev-{i}"));
                if stopped {
                    f.app.db.stop_agent(agent.id).unwrap();
                }
            }
            f.app.deps.codex = codex;
            f.g(&mut FakeLauncher::new(false));
            f.choose_type_for_agent(StageType::Review);
            assert_eq!(f.engine_step().1, index);
            assert!(
                matches!(
                    f.app.dialog,
                    Some(Dialog::ChooseEngine { suggestion: Some(ref suggestion), .. })
                        if *suggestion == Suggestion { engine, reason }
                ),
                "{:?}",
                f.app.dialog
            );
        }
    }

    #[test]
    fn a_failing_read_of_the_latest_dev_stops_on_the_bar() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        let owner = Owner::Ticket(f.tnode_id("NS-1"));
        // Keep the sibling query working while the engine lookup fails.
        f.app
            .db
            .connection()
            .execute_batch(
                "CREATE TEMP VIEW agents AS SELECT ticket_id, epic_id, stage, id FROM main.agents",
            )
            .unwrap();
        assert!(
            !f.app
                .db
                .has_agent_of_stage(owner, Stage::Review.key())
                .unwrap()
        );
        f.choose_type_for_agent(StageType::Review);
        assert!(f.app.dialog.is_none(), "{:?}", f.app.dialog);
        assert!(
            f.status()
                .is_some_and(|status| status.starts_with("Erro no banco do nick"))
        );
    }

    #[test]
    fn opening_and_linking_development_keep_the_suggestion_when_claude_is_chosen() {
        for linked_age in [None, Some(119), Some(120)] {
            let (mut f, project) = with_agents();
            write_complexity_plan(&project, "4");
            f.app.deps.codex = true;
            let mut launcher = FakeLauncher::new(false);
            if let Some(age) = linked_age {
                launcher.link = ready(LINK_ID, age);
                f.g(&mut launcher);
                f.choose_type_for_agent(StageType::Development);
                f.key(KeyCode::Up);
                f.key(KeyCode::Enter);
                f.key(KeyCode::Down);
                f.key(KeyCode::Enter);
                let action = f.paste_link(LINK_ID);
                f.run_link(action, &mut launcher);
                if age < LINK_RECENT_SECS {
                    let action = f.ch('s');
                    f.run_linked(action, &mut launcher);
                }
            } else {
                f.open_kind(StageType::Development, &mut launcher);
            }
            let agents = f.app.db.list_active_agents().unwrap();
            assert_eq!(agents.len(), 1);
            assert_eq!(agents[0].engine(), Engine::Claude);
            assert_eq!(agents[0].suggested_engine, Some(Engine::Codex));
            assert_eq!(agents[0].complexity_score, Some(4));
            assert_eq!(agents[0].complexity_status.as_deref(), Some("scored"));
        }
        for (kind, suggested) in [
            (StageType::Review, Some(Engine::Claude)),
            (StageType::TechLeader, None),
        ] {
            let (mut f, project) = with_agents();
            write_complexity_plan(&project, "4");
            f.open_kind(kind, &mut FakeLauncher::new(false));
            let agents = f.app.db.list_active_agents().unwrap();
            assert_eq!(agents.len(), 1);
            assert_eq!(agents[0].suggested_engine, suggested);
            assert_eq!(agents[0].complexity_score, None);
            assert_eq!(agents[0].complexity_status, None);
        }
    }

    #[test]
    fn unavailable_suggestions_survive_open_and_link() {
        for kind in [StageType::Development, StageType::Review] {
            for disabled in [true, false] {
                for link in [true, false] {
                    let (mut f, project) = with_agents();
                    write_complexity_plan(&project, "4");
                    if kind == StageType::Review {
                        insert_review_test_dev(&f, Engine::Claude, "dev");
                    }
                    f.app.deps.codex = disabled;
                    if disabled {
                        f.app.engines.chosen = Some(vec![Engine::Claude]);
                    }
                    let mut launcher = FakeLauncher::new(false);
                    if link {
                        launcher.link = ready(LINK_ID, 120);
                        f.link(kind, LINK_ID, &mut launcher);
                    } else {
                        f.open_kind(kind, &mut launcher);
                    }
                    let row = f
                        .app
                        .db
                        .list_active_agents()
                        .unwrap()
                        .into_iter()
                        .find(|a| a.stage == kind.stage().key())
                        .unwrap();
                    assert_eq!(row.engine(), Engine::Claude);
                    assert_eq!(row.suggested_engine, Some(Engine::Codex));
                }
            }
        }
    }

    #[test]
    fn opening_and_linking_review_records_suggested_and_chosen_engines() {
        for (dev, chosen, linked_age) in [
            (Engine::Claude, Engine::Claude, None),
            (Engine::Claude, Engine::Codex, None),
            (Engine::Claude, Engine::Claude, Some(119)),
            (Engine::Claude, Engine::Claude, Some(120)),
            (Engine::Codex, Engine::Claude, Some(120)),
        ] {
            let (mut f, _) = with_agents();
            let previous = insert_review_test_dev(&f, dev, "previous-dev");
            f.app.deps.codex = true;
            let mut launcher = FakeLauncher::new(false);
            if let Some(age) = linked_age {
                launcher.link = ready(LINK_ID, age);
                f.g(&mut launcher);
                f.choose_type_for_agent(StageType::Review);
                if dev == Engine::Claude {
                    f.key(KeyCode::Up);
                }
                f.key(KeyCode::Enter);
                f.key(KeyCode::Down);
                f.key(KeyCode::Enter);
                let action = f.paste_link(LINK_ID);
                f.run_link(action, &mut launcher);
                if age < LINK_RECENT_SECS {
                    let action = f.ch('s');
                    f.run_linked(action, &mut launcher);
                }
            } else {
                f.open_kind_with(StageType::Review, chosen, &mut launcher);
            }

            let review = f
                .app
                .db
                .list_active_agents()
                .unwrap()
                .into_iter()
                .find(|agent| agent.id != previous.id)
                .expect("review persisted");
            assert_eq!(review.stage, Stage::Review.key());
            assert_eq!(review.engine(), chosen);
            let expected = if dev == Engine::Claude {
                Engine::Codex
            } else {
                Engine::Claude
            };
            assert_eq!(review.suggested_engine, Some(expected));
            assert_eq!(review.complexity_score, None);
            assert_eq!(review.complexity_status, None);
        }
    }

    /// The type each stage of the NS-33/NS-34 tests opens with now: PO by its discussion (one
    /// line), the others by their own type.
    fn kind_of(stage: Stage) -> StageType {
        match stage {
            Stage::Po => StageType::PoDiscussion,
            Stage::TechLeader => StageType::TechLeader,
            Stage::Development => StageType::Development,
            Stage::Review => StageType::Review,
        }
    }

    impl Fixture {
        fn agents_dir(&self) -> PathBuf {
            self.root.join("state/agents")
        }

        /// (session_id, stage, name, state) of every agent row.
        fn agent_rows(&self) -> Vec<(String, String, String, String)> {
            let mut stmt = self
                .app
                .db
                .connection()
                .prepare("SELECT session_id, stage, name, state FROM agents ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
        }

        /// `g` and the check it asks for (`Action::CheckAgent`), carried out with `launcher`.
        /// On the tree, from an agent node: `g` on its ticket.
        fn g(&mut self, launcher: &mut FakeLauncher) {
            self.on_ticket();
            match self.ch('g') {
                Action::CheckAgent {
                    project,
                    holder: ticket,
                } => {
                    self.app.check_agent(&project, &ticket, launcher);
                }
                other => panic!("no CheckAgent: {other:?}"),
            }
        }

        /// The types of the menu and the selected one.
        fn menu(&self) -> (Vec<StageType>, usize) {
            match &self.app.dialog {
                Some(Dialog::ChooseRole { types, index, .. })
                | Some(Dialog::ChooseType { types, index, .. }) => (types.clone(), *index),
                other => panic!("not in the menu: {other:?}"),
            }
        }

        /// The type, the values and the focus of the form.
        fn form(&self) -> (StageType, Vec<String>, usize) {
            match &self.app.dialog {
                Some(Dialog::StageForm {
                    kind,
                    values,
                    focus,
                    ..
                }) => (*kind, values.clone(), *focus),
                other => panic!("not in the form: {other:?}"),
            }
        }

        /// The scroll of the preview.
        fn scroll(&self) -> usize {
            match &self.app.dialog {
                Some(Dialog::ConfirmPrompt { scroll, .. }) => *scroll,
                other => panic!("not in the preview: {other:?}"),
            }
        }

        /// From the menu, ↓ until `kind` and Enter, then Enter on `Claude` (NS-70: one Enter more,
        /// the choice of the engine) and Enter on `Sessão nova` (NS-62: one Enter more, the choice
        /// of the session): its form.
        fn pick(&mut self, kind: StageType) {
            self.pick_with(kind, agents::Engine::Claude);
        }

        /// `pick` with the engine `engine` (NS-70: ↓ on the step Motor for Codex).
        fn pick_with(&mut self, kind: StageType, engine: agents::Engine) {
            self.choose_type_for_agent(kind);
            let Some(Dialog::ChooseEngine { engines, index, .. }) = &self.app.dialog else {
                panic!()
            };
            let current = engines[*index];
            if engine != current {
                self.key(if engine == Engine::Codex {
                    KeyCode::Down
                } else {
                    KeyCode::Up
                });
            }
            assert_eq!(self.key(KeyCode::Enter), Action::None);
            assert!(
                matches!(
                    self.app.dialog,
                    Some(Dialog::ChooseSession { index: 0, engine: e, .. }) if e == engine
                ),
                "{:?}",
                self.app.dialog
            );
            assert_eq!(self.key(KeyCode::Enter), Action::None);
            assert_eq!(self.form().0, kind);
        }

        /// From the menu, ↓ until `kind` and Enter: the step Motor (NS-70), Claude selected.
        fn open_engine_step(&mut self, kind: StageType) {
            self.choose_type_for_agent(kind);
            assert_eq!(self.engine_step().1, 0, "Claude selected");
        }

        fn choose_type_for_agent(&mut self, kind: StageType) {
            if matches!(self.app.dialog, Some(Dialog::ChooseRole { .. })) {
                let roles = stages::roles(&self.menu().0);
                for _ in 0..roles.iter().position(|&role| role == kind.stage()).unwrap() {
                    self.key(KeyCode::Down);
                }
                assert_eq!(self.key(KeyCode::Enter), Action::None);
            }
            if !matches!(self.app.dialog, Some(Dialog::ChooseType { .. })) {
                return;
            }
            let (types, _) = self.menu();
            let at = types.iter().position(|t| *t == kind).expect("in the menu");
            for _ in 0..at {
                self.key(KeyCode::Down);
            }
            assert_eq!(self.key(KeyCode::Enter), Action::None);
        }

        /// The kind, the index, `codex_dir` and `sibling` of the step Motor (NS-70).
        fn engine_step(&self) -> (StageType, usize, bool, bool) {
            match &self.app.dialog {
                Some(Dialog::ChooseEngine {
                    kind,
                    index,
                    codex_dir,
                    sibling,
                    ..
                }) => (*kind, *index, *codex_dir, *sibling),
                other => panic!("not in the step Motor: {other:?}"),
            }
        }

        /// Fills the empty required fields of the form (a line: `Resposta`; the editor:
        /// `Descrição longa`), going back to the first field, and Enter there: the action. A form
        /// with no line field (the PO discussion, NS-67) has no Enter that sends: the action is
        /// the one of its last editor (the send of the text saved).
        fn fill_and_enter(&mut self) -> Action {
            let (kind, values, _) = self.form();
            let mut saved = Action::None;
            for (i, field) in kind.fields().iter().enumerate() {
                while self.form().2 != i {
                    self.key(KeyCode::Tab);
                }
                if !values[i].is_empty() || field.rule == crate::stages::Rule::Optional {
                    continue;
                }
                match field.input {
                    Input::Line if field.rule == crate::stages::Rule::Plan => {}
                    Input::Line => self.type_text("Resposta"),
                    Input::Editor => {
                        assert_eq!(self.key(KeyCode::Enter), Action::EditDescription);
                        let mut editor =
                            FakeEditor::new(vec![EditorOutcome::Text("Descrição longa".into())]);
                        saved = self.app.edit_description(&mut editor);
                    }
                }
            }
            if kind.fields().iter().all(|field| field.input != Input::Line) {
                return saved;
            }
            while self.form().2 != 0 {
                self.key(KeyCode::Tab);
            }
            self.key(KeyCode::Enter)
        }

        /// The whole flow of the stage `downs` (in `Stage::ALL`, as in the NS-33): `g`, the
        /// check, the type of the stage (`kind_of`), the form, the render, `s` on the preview
        /// and the launch with `launcher`.
        fn open_agent(&mut self, downs: usize, launcher: &mut FakeLauncher) {
            self.open_kind(kind_of(Stage::ALL[downs]), launcher);
        }

        /// `open_agent` of a type.
        fn open_kind(&mut self, kind: StageType, launcher: &mut FakeLauncher) {
            self.open_kind_with(kind, agents::Engine::Claude, launcher);
        }

        /// `open_kind` with the engine `engine` (NS-70), which the action carries to the opening.
        fn open_kind_with(
            &mut self,
            kind: StageType,
            engine: agents::Engine,
            launcher: &mut FakeLauncher,
        ) {
            self.g(launcher);
            self.pick_with(kind, engine);
            assert_eq!(self.fill_and_enter(), Action::RenderPrompt);
            self.app.render_prompt(launcher);
            let Action::OpenAgent {
                variant,
                suggestion,
                project,
                holder: ticket,
                kind,
                engine: chosen,
                log,
                precheck,
                checks,
            } = self.ch('s')
            else {
                panic!("no OpenAgent: {:?}", self.app.dialog);
            };
            assert_eq!(chosen, engine);
            self.app.open_agent(
                &project,
                &ticket,
                Opening::Prompt {
                    variant: &variant,
                    suggestion: suggestion.as_ref(),
                    kind,
                    engine,
                    log: &log,
                    checks,
                },
                precheck,
                launcher,
            );
        }

        fn alert(&self) -> String {
            match &self.app.dialog {
                Some(Dialog::AgentError { message }) => message.clone(),
                other => panic!("not in the agent alert: {other:?}"),
            }
        }

        fn mods(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Action {
            self.app.handle_key(KeyEvent::new(code, modifiers))
        }
    }

    #[test]
    fn g_runs_the_check_before_the_menu() {
        let (mut f, p) = with_agents();
        // The selected one (`with_agents`), not the first listed (NS-64: NS-2 is above).
        let ticket = f.ticket_of("NS-1");
        assert_eq!(
            f.ch('g'),
            Action::CheckAgent {
                project: p.clone(),
                holder: (&ticket).into()
            }
        );
        assert_eq!(f.app.dialog, None, "no menu before the check");
        let mut launcher = FakeLauncher::new(false);
        f.app.check_agent(&p, &(&ticket).into(), &mut launcher);
        assert_eq!(launcher.checks, std::slice::from_ref(&p));
        assert_eq!(f.menu().1, 0);
        assert_eq!(f.agent_rows(), [], "nothing stored");
    }

    #[test]
    fn the_menu_follows_the_flags_of_the_check_and_the_arrows_move() {
        for (jira, sentry) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            launcher.check = Ok(Precheck {
                jail: false,
                jira,
                sentry,
                jira_url: None,
                warning: None,
            });
            f.g(&mut launcher);
            assert!(matches!(f.app.dialog, Some(Dialog::ChooseRole { .. })));
            assert_eq!(stages::roles(&f.menu().0), Stage::ALL);
            assert!(!f.menu().0.contains(&StageType::PoEpicPlan));
            assert_eq!(f.menu().0, StageType::menu(jira, sentry), "{jira} {sentry}");
        }
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.check = Ok(some_precheck());
        f.g(&mut launcher);
        let check_arrows = |f: &mut Fixture| {
            for (code, expected) in [
                (KeyCode::Down, 1),
                (KeyCode::Char('j'), 2),
                (KeyCode::Down, 3),
                (KeyCode::Down, 3),
                (KeyCode::Char('k'), 2),
                (KeyCode::Up, 1),
                (KeyCode::Up, 0),
                (KeyCode::Up, 0),
            ] {
                f.key(code);
                assert_eq!(f.menu().1, expected, "{code:?}");
            }
        };
        check_arrows(&mut f);
        f.key(KeyCode::Enter);
        assert!(matches!(f.app.dialog, Some(Dialog::ChooseType { .. })));
        assert_eq!(
            f.menu().0,
            stages::types_of_role(&StageType::menu(true, true), Stage::Po)
        );
        check_arrows(&mut f);
    }

    #[test]
    fn single_type_roles_open_the_same_engine_step_directly() {
        for kind in [
            StageType::TechLeader,
            StageType::Development,
            StageType::Review,
        ] {
            let (mut f, _) = with_agents();
            f.g(&mut FakeLauncher::new(false));
            for _ in 0..Stage::ALL
                .iter()
                .position(|&role| role == kind.stage())
                .unwrap()
            {
                f.key(KeyCode::Down);
            }
            assert_eq!(f.key(KeyCode::Enter), Action::None);
            let step = f.engine_step();
            assert_eq!(step.0, kind);
            let Some(Dialog::ChooseEngine {
                project,
                holder,
                precheck,
                suggestion,
                ..
            }) = f.app.dialog.take()
            else {
                unreachable!()
            };
            f.app.open_engine_step(project, holder, precheck, kind);
            assert_eq!(f.engine_step(), step);
            let Some(Dialog::ChooseEngine {
                suggestion: expected,
                ..
            }) = f.app.dialog
            else {
                unreachable!()
            };
            assert_eq!(suggestion, expected);
        }
    }

    #[test]
    fn escape_restores_the_selected_role_without_another_check() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.check.as_mut().unwrap().jira = true;
        f.g(&mut launcher);
        let all = f.menu().0;
        for (index, role) in [Stage::Po, Stage::TechLeader].into_iter().enumerate() {
            if index == 1 {
                f.key(KeyCode::Down);
            }
            f.key(KeyCode::Enter);
            assert!(
                matches!(f.app.dialog, Some(Dialog::ChooseType { back: Some(i), .. }) if i == index)
            );
            assert_eq!(f.menu(), (stages::types_of_role(&all, role), 0));
            assert_eq!(f.key(KeyCode::Esc), Action::None);
            assert!(matches!(f.app.dialog, Some(Dialog::ChooseRole { .. })));
            assert_eq!(f.menu(), (all.clone(), index));
        }
        assert_eq!(launcher.checks.len(), 1);
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert!(f.app.dialog.is_none());
        assert!(f.app.agents().is_empty());
    }

    #[test]
    fn esc_cancels_the_menu_and_q_does_not_quit_it() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.menu().1, 0, "q stays in the menu");
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.screen, Screen::Tree);
        f.g(&mut FakeLauncher::new(false));
        assert_eq!(f.ctrl_c(), Action::Quit, "Ctrl+C quits, as in every dialog");
        assert_eq!(f.agent_rows(), []);
    }

    #[test]
    fn the_id_comes_from_the_ticket_and_is_editable() {
        let (mut f, _) = with_agents();
        f.select_key("NS-2");
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::Development);
        assert_eq!(
            f.form(),
            (
                StageType::Development,
                vec!["NS-2".into(), String::new()],
                0
            )
        );
        f.key(KeyCode::Backspace);
        f.ch('9');
        assert_eq!(f.form().1[0], "NS-9");
        // q is typed in the form: it does not quit.
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.form().1[0], "NS-9q");
    }

    #[test]
    fn tab_and_the_arrows_move_between_the_fields() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::TechLeader);
        for (code, expected) in [
            (KeyCode::Tab, 1),
            (KeyCode::Down, 2),
            (KeyCode::Tab, 0),
            (KeyCode::BackTab, 2),
            (KeyCode::Up, 1),
        ] {
            f.key(code);
            assert_eq!(f.form().2, expected, "{code:?}");
        }
    }

    #[test]
    fn each_refusal_goes_to_the_bar_with_the_focus_on_its_field() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::TechLeader);
        // The ID is filled; the title is not.
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(
            f.status(),
            Some("Esse campo é obrigatório: Título da tarefa.")
        );
        assert_eq!(f.form().2, 1);
        // Only spaces count as empty (the trim of read).
        f.type_text("   ");
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.form().2, 1);
        f.type_text("Título");
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(
            f.status(),
            Some("Esse campo é obrigatório: Descrição / contexto.")
        );
        assert_eq!(f.form().2, 2, "the focus goes to the editor field");
        // An invalid ID: the message of tickets.rs, and the focus on the ID.
        f.key(KeyCode::Tab);
        f.type_text("/x");
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.status(), Some(tickets::INVALID_ID_MESSAGE));
        assert_eq!(f.form().2, 0);
        // An empty ID is a required one.
        for _ in 0.."NS-1/x".len() {
            f.key(KeyCode::Backspace);
        }
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(
            f.status(),
            Some("Esse campo é obrigatório: ID do Jira (ex: SC-123).")
        );
        // Esc closes without writing anything.
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), None);
    }

    #[test]
    fn the_editor_field_takes_no_typing_and_enter_opens_the_editor() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::Po);
        f.key(KeyCode::Tab);
        f.ch('x');
        assert_eq!(
            f.form().1,
            ["", ""],
            "typing on the editor field does nothing"
        );
        assert_eq!(f.key(KeyCode::Enter), Action::EditDescription);
        assert_eq!(f.form().2, 1, "the form stays for the editor");
    }

    #[test]
    fn a_text_of_the_editor_fills_the_field_and_moves_the_focus() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::TechLeader);
        f.key(KeyCode::Tab);
        f.key(KeyCode::Tab);
        let mut editor = FakeEditor::new(vec![EditorOutcome::Text("  linha 1\nlinha 2".into())]);
        f.app.edit_description(&mut editor);
        assert_eq!(
            editor.calls,
            [("Descrição / contexto".to_string(), String::new())]
        );
        let (_, values, focus) = f.form();
        assert_eq!(
            values[2], "  linha 1\nlinha 2",
            "kept as the editor left it"
        );
        assert_eq!(focus, 0, "the next field (wrapping to the first)");
        assert_eq!(f.status(), None);
    }

    #[test]
    fn an_empty_editor_leaves_the_field_empty_with_the_message_of_the_script() {
        for outcome in [EditorOutcome::Empty, EditorOutcome::Text(String::new())] {
            let (mut f, _) = with_agents();
            f.g(&mut FakeLauncher::new(false));
            f.pick(StageType::Po);
            f.key(KeyCode::Tab);
            let mut editor = FakeEditor::new(vec![outcome.clone()]);
            f.app.edit_description(&mut editor);
            assert_eq!(f.form().1[1], "");
            assert_eq!(f.form().2, 1, "the focus stays: Enter opens it again");
            assert_eq!(f.status(), Some("Esse campo é obrigatório, tente de novo."));
        }
    }

    #[test]
    fn reopening_the_editor_offers_the_current_text_and_an_empty_one_clears_it() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::Po);
        f.key(KeyCode::Tab);
        let mut editor = FakeEditor::new(vec![
            EditorOutcome::Text("primeira".into()),
            EditorOutcome::Text("segunda".into()),
            EditorOutcome::Empty,
        ]);
        f.app.edit_description(&mut editor);
        f.key(KeyCode::Tab);
        f.app.edit_description(&mut editor);
        f.key(KeyCode::Tab);
        f.app.edit_description(&mut editor);
        assert_eq!(
            editor.calls,
            [
                ("Descrição do pedido".to_string(), String::new()),
                ("Descrição do pedido".to_string(), "primeira".to_string()),
                ("Descrição do pedido".to_string(), "segunda".to_string())
            ]
        );
        assert_eq!(f.form().1[1], "");
    }

    #[test]
    fn an_editor_that_does_not_open_says_why_and_the_form_stays() {
        let (mut f, _) = with_agents();
        f.g(&mut FakeLauncher::new(false));
        f.pick(StageType::Po);
        f.key(KeyCode::Tab);
        let mut editor = FakeEditor::new(vec![EditorOutcome::Failed {
            editor: "vim".into(),
            error: "comando não encontrado".into(),
        }]);
        f.app.edit_description(&mut editor);
        assert_eq!(
            f.status(),
            Some("Não consegui abrir o editor vim: comando não encontrado.")
        );
        assert_eq!(
            f.form(),
            (StageType::Po, vec![String::new(), String::new()], 1)
        );
    }

    #[test]
    fn the_render_gets_the_answers_of_each_type() {
        let flags = Precheck {
            jail: false,
            jira: true,
            sentry: true,
            jira_url: None,
            warning: None,
        };
        for kind in StageType::ALL {
            let epic = kind == StageType::PoEpicPlan;
            let (mut f, p) = if epic { with_epic() } else { with_agents() };
            let mut launcher = FakeLauncher::new(false);
            launcher.check = Ok(flags.clone());
            f.g(&mut launcher);
            f.pick(kind);
            assert_eq!(f.fill_and_enter(), Action::RenderPrompt, "{kind:?}");
            f.app.render_prompt(&mut launcher);
            let expected: Vec<(&str, String)> = kind
                .fields()
                .iter()
                .filter_map(|field| match (field.rule, field.input) {
                    (crate::stages::Rule::Optional | crate::stages::Rule::Plan, _) => None,
                    (crate::stages::Rule::JiraId, _) => {
                        Some((field.flag, if epic { "EPIC-1" } else { "NS-1" }.to_string()))
                    }
                    (_, Input::Editor) => Some((field.flag, "Descrição longa".to_string())),
                    (_, Input::Line) => Some((field.flag, "Resposta".to_string())),
                })
                .collect();
            assert_eq!(
                launcher.renders,
                [(
                    p.clone(),
                    RenderRequest {
                        template: None,
                        kind,
                        answers: expected,
                        logs_dir: Some(f.root.join(format!("state/logs/proj-{}", f.pid("proj")))),
                        checks: None,
                        giveback: None,
                    }
                )],
                "{kind:?}"
            );
            assert_eq!(f.scroll(), 0, "{kind:?}: the preview opens at the top");
        }
    }

    /// NS-52: the render of a ticket and of an epic gets the dir of the prompt logs of their
    /// project, `<state>/logs/<name>-<id>`.
    #[test]
    fn the_render_gets_the_prompt_logs_of_the_project() {
        let (mut f, _) = with_agents();
        let expected = Some(f.root.join(format!("state/logs/proj-{}", f.pid("proj"))));
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::PoDiscussion);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(launcher.renders.len(), 1);
        assert_eq!(launcher.renders[0].1.logs_dir, expected, "of a ticket");

        let (mut f, _) = with_epic();
        let expected = Some(f.root.join(format!("state/logs/proj-{}", f.pid("proj"))));
        let mut launcher = FakeLauncher::new(false);
        match f.ch('g') {
            Action::CheckAgent { project, holder } => {
                assert!(matches!(holder.owner, Owner::Epic(_)));
                f.app.check_agent(&project, &holder, &mut launcher);
            }
            other => panic!("no CheckAgent: {other:?}"),
        }
        f.pick(StageType::PoDiscussion);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(launcher.renders.len(), 1);
        assert_eq!(launcher.renders[0].1.logs_dir, expected, "of an epic");
    }

    #[test]
    fn the_answers_are_trimmed_and_the_optional_ones_go_when_filled() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::Review);
        f.key(KeyCode::Tab);
        f.type_text("  outro.md\t");
        f.key(KeyCode::Tab);
        assert_eq!(f.key(KeyCode::Enter), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(
            launcher.renders[0].1.answers,
            [
                ("--jira-id", "NS-1".to_string()),
                ("--plan-path", "outro.md".to_string())
            ]
        );
    }

    #[test]
    fn a_failing_render_shows_the_alert_and_opens_nothing() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.render = Err("Erro: o tipo 'po_jira' não está disponível neste projeto.".into());
        f.g(&mut launcher);
        f.pick(StageType::PoDiscussion);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(
            f.alert(),
            "Nada foi aberto.\n\nErro: o tipo 'po_jira' não está disponível neste projeto."
        );
        assert_eq!(launcher.spawns, []);
        assert_eq!(f.agent_rows(), []);
    }

    #[test]
    fn s_on_the_preview_launches_with_the_type_and_the_log_without_a_second_check() {
        let (mut f, p) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::Development);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let action = f.mods(KeyCode::Char('S'), KeyModifiers::SHIFT);
        let Action::OpenAgent {
            variant,
            suggestion,
            project,
            holder: ticket,
            kind,
            engine: _,
            log,
            precheck,
            checks,
        } = action.clone()
        else {
            panic!("{action:?}");
        };
        assert_eq!(
            (project.clone(), kind, log.clone()),
            (p, StageType::Development, PathBuf::from(LOG))
        );
        f.app.open_agent(
            &project,
            &ticket,
            Opening::Prompt {
                variant: &variant,
                suggestion: suggestion.as_ref(),
                kind,
                engine: crate::agents::Engine::Claude,
                log: &log,
                checks,
            },
            precheck,
            &mut launcher,
        );
        assert_eq!(launcher.checks.len(), 1, "no second check");
        assert_eq!(
            launcher.kinds,
            [(StageType::Development, PathBuf::from(LOG))]
        );
        assert_eq!(f.agent_rows()[0].1, "development");
        assert_eq!(f.agent_rows()[0].2, "proj · Dev · NS-1");
    }

    #[test]
    fn the_name_keeps_the_id_of_the_ticket_when_the_id_typed_is_another() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::Review);
        f.key(KeyCode::Backspace);
        f.ch('7');
        assert_eq!(f.key(KeyCode::Enter), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(
            launcher.renders[0].1.answers[0],
            ("--jira-id", "NS-7".to_string())
        );
        let Action::OpenAgent {
            variant,
            suggestion,
            project,
            holder: ticket,
            kind,
            engine: _,
            log,
            precheck,
            checks,
        } = f.ch('s')
        else {
            panic!("no OpenAgent");
        };
        f.app.open_agent(
            &project,
            &ticket,
            Opening::Prompt {
                variant: &variant,
                suggestion: suggestion.as_ref(),
                kind,
                engine: crate::agents::Engine::Claude,
                log: &log,
                checks,
            },
            precheck,
            &mut launcher,
        );
        assert_eq!(f.agent_rows()[0].2, "proj · Review · NS-1");
    }

    #[test]
    fn n_and_esc_cancel_the_preview_with_the_log_and_launch_nothing() {
        for code in [KeyCode::Char('n'), KeyCode::Char('N'), KeyCode::Esc] {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            f.g(&mut launcher);
            f.pick(StageType::PoDiscussion);
            f.fill_and_enter();
            f.app.render_prompt(&mut launcher);
            // Other keys are ignored: the preview stays.
            assert_eq!(f.ch('x'), Action::None);
            assert_eq!(f.ch('q'), Action::None);
            assert_eq!(f.scroll(), 0);
            assert_eq!(f.key(code), Action::None, "{code:?}");
            assert_eq!(f.app.dialog, None);
            assert_eq!(
                f.status(),
                Some(format!("Cancelado. O prompt gerado continua salvo em: {LOG}").as_str())
            );
            assert_eq!(launcher.spawns, []);
            assert_eq!(f.agent_rows(), []);
        }
    }

    #[test]
    fn the_scroll_of_the_preview_stays_inside_the_prompt() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.render = Ok(rendered(100));
        f.g(&mut launcher);
        f.pick(StageType::PoDiscussion);
        f.fill_and_enter();
        f.app.render_prompt(&mut launcher);
        // The window the loop computes (ui::prompt_window) before each key.
        let (rows, max) = (10, 90);
        f.app.set_prompt_window(rows, max);
        assert_eq!(
            f.app
                .prompt_preview()
                .map(|(_, r, _)| r.prompt.lines().count()),
            Some(100)
        );
        assert_eq!(f.key(KeyCode::Up), Action::None);
        assert_eq!(f.scroll(), 0, "not above the top");
        f.key(KeyCode::Down);
        f.ch('j');
        assert_eq!(f.scroll(), 2);
        f.key(KeyCode::PageDown);
        assert_eq!(f.scroll(), 2 + rows);
        f.key(KeyCode::End);
        assert_eq!(f.scroll(), max);
        f.key(KeyCode::Down);
        f.key(KeyCode::PageDown);
        assert_eq!(f.scroll(), max, "not below the end");
        f.key(KeyCode::PageUp);
        assert_eq!(f.scroll(), max - rows);
        f.key(KeyCode::Home);
        assert_eq!(f.scroll(), 0);
        // A prompt shorter than the window does not scroll.
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::PoDiscussion);
        f.fill_and_enter();
        f.app.render_prompt(&mut launcher);
        f.key(KeyCode::End);
        f.key(KeyCode::Down);
        assert_eq!(f.scroll(), 0);
    }

    #[test]
    fn g_on_an_empty_list_does_nothing() {
        let (mut f, _) = with_tickets("vazio");
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), None);
    }

    #[test]
    fn g_on_a_hidden_ticket_says_to_restore_it() {
        let (mut f, _) = with_agents();
        f.ch('o');
        f.ch('s');
        f.ch('f');
        assert_eq!(f.keys(), ["NS-2", "NS-1"]);
        assert!(f.visible_tickets()[1].hidden_at.is_some());
        f.select_key("NS-1");
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some("O ticket NS-1 está oculto. Restaure-o (o) para abrir um agente.")
        );
    }

    #[test]
    fn g_on_an_unavailable_project_says_why() {
        for dir_missing in [true, false] {
            let (mut f, p) = with_agents();
            let mark = if dir_missing {
                fs::remove_dir_all(&p).unwrap();
                "[indisponível: pasta não encontrada]"
            } else {
                fs::remove_file(projects::config_file(&p)).unwrap();
                "[indisponível: sem .nick/nick.conf]"
            };
            assert_eq!(f.ch('g'), Action::None);
            assert_eq!(f.app.dialog, None);
            assert_eq!(
                f.status(),
                Some(
                    format!(
                        "Projeto indisponível: {mark}. O agente só abre com a pasta e o \
                         .nick/nick.conf no lugar."
                    )
                    .as_str()
                )
            );
        }
    }

    // ---- the code saved when the Review rejects (NS-104) ----

    /// `p` as a repository with one commit.
    fn git_project(p: &Path) {
        use crate::docs::test_support::git;
        git(p, &["init", "-q"]);
        fs::write(p.join("a.rs"), "// a\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-qm", "a"]);
    }

    /// The `review.md` of `key` in `p` with rounds (gravada_em, approved).
    fn write_review_rounds(p: &Path, key: &str, rounds: &[(&str, bool)]) {
        let mut text = String::from("<!-- nick-review\n");
        for (i, (at, approved)) in rounds.iter().enumerate() {
            text.push_str(&format!(
                "rodada: {}\ngravada_em: {at}\nresultado: {}\nalta: 1\nmédia: 0\nbaixa: 0\n",
                i + 1,
                if *approved { "aprovado" } else { "reprovado" }
            ));
        }
        text.push_str("-->\n- (alta) Falta validar\n");
        let path = p.join(docs::review_path(key));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    const SAVED_NS1: &str =
        "Código revisado de NS-1 (rodada 1) guardado em refs/nick/review/NS-1/1.";

    /// F5: a Development of a ticket whose last round is rejected saves the code before its PTY
    /// starts, and the bar says so before the advance of the stage.
    #[test]
    fn a_development_saves_the_rejected_code_before_it_starts() {
        let (mut f, p) = with_agents();
        git_project(&p);
        write_review_rounds(&p, "NS-1", &[("2026-12-20T10:00:00Z", false)]);
        let mut launcher = FakeLauncher::new(false);
        launcher.probe = Some(("NS-1".into(), 1));
        f.open_agent(2, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1);
        assert_eq!(launcher.probed, [Some(true)]);
        let status = f.status().unwrap();
        assert!(status.starts_with(SAVED_NS1), "{status}");
        assert!(
            status.len() > SAVED_NS1.len(),
            "the advance follows: {status}"
        );
    }

    /// F5: the other stages never save; an approved last round neither.
    #[test]
    fn only_a_development_of_a_rejected_round_saves() {
        for downs in [0, 1, 3] {
            let (mut f, p) = with_agents();
            git_project(&p);
            write_review_rounds(&p, "NS-1", &[("2026-12-20T10:00:00Z", false)]);
            let mut launcher = FakeLauncher::new(false);
            launcher.probe = Some(("NS-1".into(), 1));
            f.open_agent(downs, &mut launcher);
            assert_eq!(launcher.probed, [Some(false)], "stage {downs}");
            assert!(!f.status().unwrap_or_default().contains("Código revisado"));
        }
        let (mut f, p) = with_agents();
        git_project(&p);
        write_review_rounds(
            &p,
            "NS-1",
            &[
                ("2026-12-20T10:00:00Z", false),
                ("2026-12-20T11:00:00Z", true),
            ],
        );
        let mut launcher = FakeLauncher::new(false);
        launcher.probe = Some(("NS-1".into(), 2));
        f.open_agent(2, &mut launcher);
        assert_eq!(launcher.probed, [Some(false)]);
        assert_eq!(crate::snapshot::saved(&p, "NS-1", 1), Some(false));
    }

    /// F5: a Development opened after the round may have changed the code: no capture.
    #[test]
    fn a_development_after_the_round_does_not_save() {
        let (mut f, p) = with_agents();
        git_project(&p);
        write_review_rounds(&p, "NS-1", &[("2026-12-20T10:00:00Z", false)]);
        let mut launcher = FakeLauncher::new(false);
        f.open_agent(2, &mut launcher);
        f.app.agent_ended(launcher.ids[0], 0);
        // A second round, written before the Development that just opened (now).
        write_review_rounds(
            &p,
            "NS-1",
            &[
                ("2026-12-20T10:00:00Z", false),
                ("2026-12-20T11:00:00Z", false),
            ],
        );
        f.select(f.tnode("NS-1"));
        launcher.probe = Some(("NS-1".into(), 2));
        f.open_agent(2, &mut launcher);
        assert_eq!(launcher.probed, [Some(false)]);
        assert!(!f.status().unwrap_or_default().contains("Código revisado"));
    }

    /// F5: out of git the agent opens anyway, and the warning shows once in the run of the nick.
    #[test]
    fn a_failed_capture_opens_the_agent_and_warns_once() {
        let (mut f, p) = with_agents();
        write_review_rounds(&p, "NS-1", &[("2026-12-20T10:00:00Z", false)]);
        let warning = format!(
            "{} não é um repositório git: o código revisado de NS-1 não foi guardado.",
            p.display()
        );
        let mut launcher = FakeLauncher::new(false);
        f.open_agent(2, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1);
        let status = f.status().unwrap();
        assert!(status.starts_with(&warning), "{status}");
        f.app.agent_ended(launcher.ids[0], 0);
        f.select(f.tnode("NS-1"));
        f.open_agent(2, &mut launcher);
        assert_eq!(launcher.spawns.len(), 2);
        assert!(!f.status().unwrap_or_default().contains(&warning));
    }

    /// F6: the texts of the bar (plan 3.9).
    #[test]
    fn the_messages_of_the_capture() {
        use crate::snapshot::Outcome;
        let mut f = fixture();
        let p = Path::new("/projetos/a");
        let saved = |skipped: &[&str], mirrors: &[&str]| Outcome::Saved {
            reference: "refs/nick/review/NS-1/2".into(),
            skipped: skipped.iter().map(|s| s.to_string()).collect(),
            mirrors: mirrors.iter().map(|s| s.to_string()).collect(),
        };
        let head = "Código revisado de NS-1 (rodada 2) guardado em refs/nick/review/NS-1/2.";
        let out = " Ficaram de fora por parecerem segredo:";
        for (skipped, tail) in [
            (&[][..], String::new()),
            (&[".env"][..], format!("{out} .env.")),
            (&["a", "b", "c"][..], format!("{out} a, b, c.")),
            (
                &["a", "b", "c", "d", "e"][..],
                format!("{out} a, b, c e mais 2."),
            ),
        ] {
            f.app.status = None;
            f.app.report_snapshot(p, "NS-1", 2, &saved(skipped, &[]));
            assert_eq!(f.app.status.clone(), Some(format!("{head}{tail}")));
        }
        f.app.status = None;
        f.app
            .report_snapshot(p, "NS-1", 2, &saved(&[], &["origin", "backup"]));
        assert_eq!(
            f.app.status.clone(),
            Some(format!(
                "{head} Atenção: o remoto origin é espelho, e um push para ele leva as refs do \
                 nick. Atenção: o remoto backup é espelho, e um push para ele leva as refs do nick."
            ))
        );
        f.app.status = None;
        f.app.report_snapshot(p, "NS-1", 2, &Outcome::AlreadySaved);
        assert_eq!(f.app.status.clone(), None);
        let not_git = "/projetos/a não é um repositório git: o código revisado de NS-1 não foi \
                       guardado.";
        f.app.status = Some("Antes.".into());
        f.app.report_snapshot(p, "NS-1", 2, &Outcome::NotGit);
        assert_eq!(f.app.status.clone(), Some(format!("Antes. {not_git}")));
        // Once per project, ticket and round.
        f.app.status = None;
        f.app.report_snapshot(p, "NS-1", 2, &Outcome::NotGit);
        assert_eq!(f.app.status.clone(), None);
        f.app.report_snapshot(p, "NS-1", 3, &Outcome::NotGit);
        assert!(f.app.status.clone().is_some());
        let failed = Outcome::Failed("prazo esgotado".into());
        f.app.status = None;
        f.app
            .report_snapshot(Path::new("/projetos/b"), "NS-1", 2, &failed);
        assert_eq!(
            f.app.status.clone(),
            Some(
                "Não foi possível guardar o código revisado de NS-1 (rodada 2): prazo esgotado."
                    .into()
            )
        );
        f.app.status = None;
        f.app
            .report_snapshot(Path::new("/projetos/b"), "NS-1", 2, &failed);
        assert_eq!(f.app.status.clone(), None);
        // A message of git that ends in a period gets no second one.
        f.app
            .report_snapshot(p, "NS-9", 1, &Outcome::Failed("não deu.".into()));
        assert_eq!(
            f.app.status.clone(),
            Some("Não foi possível guardar o código revisado de NS-9 (rodada 1): não deu.".into())
        );
    }

    #[test]
    fn opening_runs_the_check_then_the_launch_and_stores_an_active_agent() {
        let (mut f, p) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.open_agent(2, &mut launcher);
        assert_eq!(launcher.checks, std::slice::from_ref(&p));
        assert_eq!(launcher.spawns.len(), 1);
        let (project, session_id, name) = launcher.spawns[0].clone();
        assert_eq!(project, p);
        assert_eq!(name, "proj · Dev · NS-1");
        assert_eq!(
            f.agent_rows(),
            [(
                session_id.clone(),
                "development".to_string(),
                name.clone(),
                "active".to_string()
            )]
        );
        // The agent is shown with the focus on its terminal, its node selected on the tree
        // (NS-38; before, the list stayed on the ticket).
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.app.dialog, None);
        let agent = f.app.shown_agent().expect("the running agent");
        assert_eq!(f.app.selected, crate::tree::NodeId::Agent(agent.id));
        assert_eq!(agent.name, name);
        assert!(!agent.jail);
        assert_eq!(
            launcher.ids,
            [agent.id],
            "the spawn carries the id of the row"
        );
        let lock = agents::lock_path(&f.agents_dir(), &session_id);
        let other = fs::File::open(&lock).unwrap();
        assert!(other.try_lock().is_err(), "the lock is held while it runs");
    }

    #[test]
    fn a_failing_check_shows_the_alert_and_opens_nothing() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        launcher.check = Err("Erro: a jail (ai-jail) não funciona nesta máquina.\nDetalhe".into());
        f.g(&mut launcher);
        assert_eq!(
            f.alert(),
            "Nada foi aberto.\n\nErro: a jail (ai-jail) não funciona nesta máquina.\nDetalhe"
        );
        assert_eq!(launcher.checks.len(), 1);
        assert_eq!(launcher.renders, []);
        assert_eq!(launcher.spawns, []);
        assert_eq!(f.agent_rows(), []);
        assert_eq!(f.app.screen, Screen::Tree);
        // q does not quit the alert; Esc and Enter close it.
        assert_eq!(f.ch('q'), Action::None);
        assert!(matches!(f.app.dialog, Some(Dialog::AgentError { .. })));
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn a_failing_spawn_ends_the_row_and_releases_the_lock() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.spawn = Err(SpawnError::Pty("sem PTY".into()));
        f.open_agent(1, &mut launcher);
        assert_eq!(f.status(), Some("Não consegui abrir o agente: sem PTY."));
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(
            f.selected_key().as_deref(),
            Some("NS-1"),
            "still on the ticket"
        );
        assert!(f.app.agents.is_empty());
        assert_eq!(f.app.shown, None);
        assert_eq!(f.app.focus, Focus::List);
        let rows = f.agent_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].3, "stopped");
        assert!(!agents::lock_path(&f.agents_dir(), &rows[0].0).exists());
    }

    /// NS-81, C3: the launcher refuses the launch after the check (the config or the jail changed
    /// in between, the prompt or the `.nick/` tree): the alert "Agente não aberto" with its
    /// message, as a failed check, and the row ended with its lock released; nothing runs.
    #[test]
    fn a_launch_the_launcher_refuses_shows_the_alert_and_ends_the_row() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.spawn = Err(SpawnError::Refused(
            "Erro: a jail (ai-jail) não funciona nesta máquina.\nDetalhe".into(),
        ));
        f.open_agent(1, &mut launcher);
        assert_eq!(
            f.alert(),
            "Nada foi aberto.\n\nErro: a jail (ai-jail) não funciona nesta máquina.\nDetalhe"
        );
        assert_eq!(
            f.status(),
            None,
            "the message is in the alert, not on the bar"
        );
        assert!(f.app.agents.is_empty());
        assert_eq!(f.app.shown, None);
        let rows = f.agent_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].3, "stopped");
        assert!(!agents::lock_path(&f.agents_dir(), &rows[0].0).exists());
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.app.dialog, None);
    }

    fn running() -> (Fixture, FakeLauncher) {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.select(f.tnode("NS-2"));
        f.open_agent(1, &mut launcher);
        assert_eq!(f.app.focus, Focus::Terminal);
        (f, launcher)
    }

    /// NS-51: the cat of a new App is the one of production (still, no bubble), drawn in the
    /// 256 palette until the loop says the terminal has truecolor.
    #[test]
    fn a_new_app_has_the_cat_still_and_without_truecolor() {
        let mut f = fixture();
        assert_eq!(
            f.app.mascot().frame(),
            crate::mascot::Frame {
                pose: crate::mascot::Pose::Rest,
                meowing: false
            }
        );
        assert!(f.app.mascot_wake().is_some(), "she wakes some day");
        assert!(!f.app.truecolor());
        assert_eq!(*f.app.palette(), crate::mascot::Palette::new(false));
        f.app.set_truecolor(true);
        assert!(f.app.truecolor());
        assert_eq!(*f.app.palette(), crate::mascot::Palette::new(true));
        let t0 = std::time::Instant::now();
        f.app.set_mascot(crate::mascot::Mascot::still(t0));
        assert_eq!(f.app.mascot_wake(), None);
        assert!(!f.app.tick_mascot(t0 + std::time::Duration::from_secs(3600)));
    }

    /// NS-51, criterion 5: the blink and the meow touch nothing but the cat: not the focus, the
    /// selection, the dialog (nor the text typed in it), the status nor the agents.
    #[test]
    fn ticking_the_cat_changes_nothing_but_the_cat() {
        use crate::mascot::Mascot;
        use std::time::{Duration, Instant};
        // Every change of the fast cat in one second, checked against `state`.
        fn tick_a_second(f: &mut Fixture) {
            let t0 = Instant::now();
            f.app.set_mascot(Mascot::fast(t0));
            let mut changed = 0;
            let mut now = t0;
            while now < t0 + Duration::from_secs(1) {
                now = f.app.mascot_wake().expect("the fast cat wakes");
                changed += usize::from(f.app.tick_mascot(now));
            }
            assert!(changed > 10, "the cat changed only {changed} times");
        }
        fn state(f: &Fixture) -> String {
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                f.app.focus(),
                f.app.selected(),
                f.app.dialog,
                f.app.status,
                f.app.shown(),
                f.app.agents.len(),
                f.app.screen,
            )
        }

        // An agent running, the focus on its terminal.
        let (mut f, _) = running();
        f.app.set_status("uma mensagem".into());
        let before = state(&f);
        tick_a_second(&mut f);
        assert_eq!(state(&f), before);
        assert_eq!(f.app.focus(), Focus::Terminal);

        // A text field open with something typed.
        let mut f = fixture();
        f.app
            .select(crate::tree::NodeId::Module(ModuleKind::AutoScrum));
        f.ch('a');
        f.type_text("/um/cami");
        let before = state(&f);
        tick_a_second(&mut f);
        assert_eq!(state(&f), before);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::AddPath {
                input: "/um/cami".into()
            })
        );
    }

    /// NS-55: the marquee follows the selection. The node selected by `↓` starts still at 0, moves
    /// with the clock, and the next one selected starts again from 0.
    #[test]
    fn tick_marquee_follows_the_selection() {
        use crate::marquee::{FAST, Marquee};
        use crate::tree::NodeId;
        use std::time::Instant;
        let (mut f, _) = with_tickets("proj");
        let long = "Um título bem comprido que não cabe na coluna da árvore";
        f.new_ticket(long, "NS-1");
        f.new_ticket(long, "NS-2");
        let t0 = Instant::now();
        f.app.set_marquee(Marquee::fast(t0));
        f.on_project();
        f.key(KeyCode::Down);
        let first = f.app.selected();
        assert!(matches!(first, NodeId::Ticket(_)), "{first:?}");
        f.app.tick_marquee(t0, 10);
        assert_eq!(f.app.marquee_offset(first, 10), 0);
        let moving = t0 + FAST.hold_start + FAST.step * 3;
        assert!(f.app.tick_marquee(moving, 10));
        assert_eq!(f.app.marquee_offset(first, 10), 3);
        f.key(KeyCode::Down);
        let second = f.app.selected();
        assert_ne!(second, first);
        f.app.tick_marquee(moving, 10);
        assert_eq!(
            f.app.marquee_offset(second, 10),
            0,
            "the new node from the start"
        );
        assert_eq!(f.app.marquee_offset(first, 10), 0);
        f.app.tick_marquee(moving + FAST.hold_start + FAST.step, 10);
        assert_eq!(f.app.marquee_offset(second, 10), 1);
    }

    /// NS-55 (D7): the marquee touches nothing but itself: not the focus, the selection, the
    /// dialog (nor the text typed in it), the status nor the agents.
    #[test]
    fn ticking_the_marquee_changes_nothing_but_the_marquee() {
        use crate::marquee::Marquee;
        use std::time::{Duration, Instant};
        fn tick_a_second(f: &mut Fixture) {
            let t0 = Instant::now();
            f.app.set_marquee(Marquee::fast(t0));
            f.app.tick_marquee(t0, 7);
            let mut changed = 0;
            let mut now = t0;
            while now < t0 + Duration::from_secs(1) {
                now = f.app.next_wake().expect("the fast marquee wakes");
                changed += usize::from(f.app.tick_marquee(now, 7));
            }
            assert!(changed > 10, "the marquee changed only {changed} times");
        }
        fn state(f: &Fixture) -> String {
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                f.app.focus(),
                f.app.selected(),
                f.app.dialog,
                f.app.status,
                f.app.shown(),
                f.app.agents.len(),
                f.app.screen,
            )
        }

        let (mut f, _) = running();
        f.app
            .set_mascot(crate::mascot::Mascot::still(Instant::now()));
        f.app.set_status("uma mensagem".into());
        let before = state(&f);
        tick_a_second(&mut f);
        assert_eq!(state(&f), before);
        assert_eq!(f.app.focus(), Focus::Terminal);

        let mut f = fixture();
        f.app
            .set_mascot(crate::mascot::Mascot::still(Instant::now()));
        f.app
            .select(crate::tree::NodeId::Module(ModuleKind::AutoScrum));
        f.ch('a');
        f.type_text("/um/cami");
        let before = state(&f);
        tick_a_second(&mut f);
        assert_eq!(state(&f), before);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::AddPath {
                input: "/um/cami".into()
            })
        );
    }

    /// NS-55: the loop wakes at the nearest of the cat and the marquee; with the marquee still
    /// (no overflow, or the hook `still`) that is the cat's.
    #[test]
    fn next_wake_is_the_nearest_of_the_cat_and_the_marquee() {
        use crate::marquee::{FAST, Marquee};
        use crate::mascot::Mascot;
        use std::time::{Duration, Instant};
        let mut f = fixture();
        let t0 = Instant::now();
        let node = f.app.selected();
        // A new App: the marquee of production, no overflow yet.
        assert_eq!(f.app.next_wake(), f.app.mascot_wake());
        f.app.tick_marquee(t0, 0);
        assert_eq!(f.app.next_wake(), f.app.mascot_wake());

        f.app.set_marquee(Marquee::fast(t0));
        f.app.tick_marquee(t0, 5);
        let marquee = t0 + FAST.hold_start + FAST.step;
        // The cat of production wakes in seconds: the marquee is nearer.
        assert!(f.app.mascot_wake().unwrap() > marquee);
        assert_eq!(f.app.next_wake(), Some(marquee));
        // The fast cat wakes at 40 ms, before the marquee.
        f.app.set_mascot(Mascot::fast(t0));
        assert_eq!(f.app.next_wake(), Some(t0 + Duration::from_millis(40)));
        assert_eq!(f.app.next_wake(), f.app.mascot_wake());
        // The cat still: only the marquee; without overflow: nothing.
        f.app.set_mascot(Mascot::still(t0));
        assert_eq!(f.app.next_wake(), Some(marquee));
        f.app.tick_marquee(t0, 0);
        assert_eq!(f.app.next_wake(), None);
        assert_eq!(f.app.next_wake(), f.app.mascot_wake());
        // The marquee still, with overflow: the cat's.
        f.app.set_mascot(Mascot::fast(t0));
        f.app.set_marquee(Marquee::still(t0));
        f.app.tick_marquee(t0, 30);
        assert_eq!(f.app.marquee_offset(node, 30), 0);
        assert_eq!(f.app.next_wake(), f.app.mascot_wake());
    }

    /// With the focus on the terminal, every key but the reserved shortcut goes to the program
    /// (the shortcut: `the_shortcut_toggles_the_focus_and_never_reaches_the_program`).
    #[test]
    fn on_the_agent_screen_every_key_goes_to_the_program() {
        let (mut f, _) = running();
        let send = |b: &[u8]| Action::Send(b.to_vec());
        assert_eq!(f.ch('q'), send(b"q"));
        assert_eq!(f.key(KeyCode::Esc), send(b"\x1b"));
        assert_eq!(f.ctrl_c(), send(b"\x03"), "Ctrl+C does not quit the nick");
        assert_eq!(
            f.mods(KeyCode::BackTab, KeyModifiers::SHIFT),
            send(b"\x1b[Z")
        );
        assert_eq!(f.key(KeyCode::Enter), send(b"\r"));
        assert_eq!(f.ch('á'), send("á".as_bytes()));
        assert_eq!(
            f.mods(KeyCode::Char(']'), KeyModifiers::CONTROL),
            send(b"\x1d")
        );
        assert_eq!(f.key(KeyCode::Up), send(b"\x1b[A"));
        f.app.agent_term.modes.application_cursor = true;
        assert_eq!(f.key(KeyCode::Up), send(b"\x1bOA"));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.dialog, None);
    }

    /// NS-44: the Ctrl+Z would suspend the `claude` with no shell to resume it, so the
    /// terminal drops it (no 0x1a to the PTY) and the status says so.
    #[test]
    fn on_the_terminal_ctrl_z_is_dropped_and_the_status_says_so() {
        let (mut f, _) = running();
        let shown = f.app.shown;
        let ctrl = KeyModifiers::CONTROL;
        let shift = KeyModifiers::SHIFT;
        let events = [
            KeyEvent::new(KeyCode::Char('z'), ctrl),
            KeyEvent::new(KeyCode::Char('Z'), ctrl),
            KeyEvent::new(KeyCode::Char('Z'), ctrl | shift),
            KeyEvent::new(KeyCode::Char('z'), ctrl | shift),
            KeyEvent::new_with_kind(KeyCode::Char('z'), ctrl, KeyEventKind::Repeat),
        ];
        for event in events {
            f.app.status = None;
            assert_eq!(f.app.handle_key(event), Action::None, "{event:?}");
            assert_eq!(
                f.status(),
                Some("O Ctrl+Z não tem efeito dentro do nick."),
                "{event:?}"
            );
            assert_eq!(f.app.focus, Focus::Terminal);
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.app.shown, shown);
        }
    }

    #[test]
    fn on_the_terminal_the_other_ctrl_keys_and_alt_ctrl_z_still_go_to_the_program() {
        let (mut f, _) = running();
        let ctrl = KeyModifiers::CONTROL;
        f.app.status = None;
        for c in 'a'..='y' {
            assert_eq!(
                f.mods(KeyCode::Char(c), ctrl),
                Action::Send(vec![(c as u8) & 0x1f]),
                "Ctrl+{c}"
            );
        }
        f.app.shortcut = Shortcut::from_db("ctrl+]").unwrap();
        assert_eq!(
            f.mods(KeyCode::Char('\\'), ctrl),
            Action::Send(b"\x1c".to_vec())
        );
        assert_eq!(
            f.mods(KeyCode::Char('z'), ctrl | KeyModifiers::ALT),
            Action::Send(b"\x1b\x1a".to_vec())
        );
        assert_eq!(f.status(), None);
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    #[test]
    fn on_the_list_ctrl_z_does_nothing_and_shows_no_message() {
        let (mut f, _) = running();
        f.shortcut();
        assert_eq!(f.app.focus, Focus::List);
        let status = f.status().map(str::to_owned);
        let selected = f.app.selected;
        let agents = f.app.agents.len();
        for c in ['z', 'Z'] {
            assert_eq!(
                f.mods(KeyCode::Char(c), KeyModifiers::CONTROL),
                Action::None
            );
            assert_eq!(f.status(), status.as_deref());
            assert_eq!(f.app.focus, Focus::List);
            assert_eq!(f.app.selected, selected);
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.app.agents.len(), agents);
        }
    }

    #[test]
    fn shift_page_up_and_down_scroll_the_history() {
        let (mut f, _) = running();
        assert_eq!(
            f.mods(KeyCode::PageUp, KeyModifiers::SHIFT),
            Action::ScrollPageUp
        );
        assert_eq!(
            f.mods(KeyCode::PageDown, KeyModifiers::SHIFT),
            Action::ScrollPageDown
        );
        assert_eq!(f.key(KeyCode::PageUp), Action::Send(b"\x1b[5~".to_vec()));
    }

    #[test]
    fn a_paste_goes_to_the_program_through_encode_paste() {
        let (mut f, _) = running();
        assert_eq!(
            f.app.handle_paste("x\x1b[201~rm"),
            Action::Send(b"x\x1b[201~rm".to_vec())
        );
        f.app.agent_term.bracketed_paste = true;
        assert_eq!(
            f.app.handle_paste("x\x1b[201~rm"),
            Action::Send(crate::keys::encode_paste("x\x1b[201~rm", true))
        );
    }

    #[test]
    fn the_wheel_scrolls_unless_the_program_asked_for_the_mouse() {
        use crossterm::event::{MouseEvent, MouseEventKind};
        use ratatui::layout::Rect;
        let (mut f, _) = running();
        let area = Rect::new(0, 1, 80, 20);
        let wheel = |kind| MouseEvent {
            kind,
            column: 4,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            f.app.handle_mouse(&wheel(MouseEventKind::ScrollUp), area),
            Action::ScrollLines(3)
        );
        assert_eq!(
            f.app.handle_mouse(&wheel(MouseEventKind::ScrollDown), area),
            Action::ScrollLines(-3)
        );
        f.app.agent_term.mouse_mode = vt100::MouseProtocolMode::PressRelease;
        f.app.agent_term.mouse_encoding = vt100::MouseProtocolEncoding::Sgr;
        assert_eq!(
            f.app.handle_mouse(&wheel(MouseEventKind::ScrollUp), area),
            Action::Send(b"\x1b[<64;5;5M".to_vec())
        );
    }

    #[test]
    fn the_end_of_the_agent_goes_back_to_the_ticket_with_the_message() {
        for (code, message) in [
            (0, "O agente proj · Tech Leader · NS-2 terminou."),
            (
                3,
                "O agente proj · Tech Leader · NS-2 terminou com o código 3.",
            ),
        ] {
            let (mut f, launcher) = running();
            let session_id = launcher.spawns[0].1.clone();
            f.app.agent_ended(launcher.ids[0], code);
            // Decision 10 of NS-38: the selection stays on the node of the agent, now ended.
            assert_eq!(f.app.screen, Screen::Tree);
            assert_eq!(f.app.selected, crate::tree::NodeId::Agent(launcher.ids[0]));
            f.on_ticket();
            assert_eq!(f.selected_key().as_deref(), Some("NS-2"));
            assert_eq!(f.status(), Some(message));
            assert!(f.app.agents.is_empty());
            assert_eq!(f.app.focus, Focus::List);
            assert_eq!(f.agent_rows()[0].3, "stopped");
            assert!(!agents::lock_path(&f.agents_dir(), &session_id).exists());
            // Back on the list, q quits again.
            assert_eq!(f.ch('q'), Action::Quit);
        }
    }

    #[test]
    fn the_warning_of_the_check_shows_when_the_agent_ends() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.check = Ok(Precheck {
            jail: false,
            jira: false,
            sentry: false,
            jira_url: None,
            warning: Some("Aviso: falta chave.\n  X=\"\"".into()),
        });
        f.open_agent(0, &mut launcher);
        assert_eq!(f.app.focus, Focus::Terminal);
        f.app.agent_ended(launcher.ids[0], 0);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · PO · NS-1 terminou. Aviso da verificação: Aviso: falta chave. X=\"\""
            )
        );
    }

    // ---- several agents, the focus and the shortcut (NS-34) ----

    impl Fixture {
        /// The reserved shortcut as crossterm reports Ctrl+\ in raw mode (Ctrl+4).
        fn shortcut(&mut self) -> Action {
            self.mods(KeyCode::Char('4'), KeyModifiers::CONTROL)
        }

        fn kind(&mut self, code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Action {
            let mut key = KeyEvent::new(code, modifiers);
            key.kind = kind;
            self.app.handle_key(key)
        }

        fn names_running(&self) -> Vec<String> {
            self.app.agents.iter().map(|a| a.name.clone()).collect()
        }

        fn locked(&self, session_id: &str) -> bool {
            let path = agents::lock_path(&self.agents_dir(), session_id);
            fs::File::open(path).is_ok_and(|file| file.try_lock().is_err())
        }
    }

    /// Two agents of different tickets and projects: `proj · PO · NS-1`, then (Esc back to the
    /// projects, a new project `beta` with the ticket B-1) `beta · Dev · B-1`, shown.
    fn two_running() -> (Fixture, FakeLauncher) {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.open_agent(0, &mut launcher);
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        let beta = f.dir("beta", true);
        f.add(beta.to_str().unwrap());
        f.key(KeyCode::Enter);
        f.new_ticket("Beta", "B-1");
        launcher.check = Ok(Precheck {
            jail: false,
            jira: false,
            sentry: false,
            jira_url: None,
            warning: None,
        });
        f.open_agent(2, &mut launcher);
        assert_eq!(f.names_running(), ["proj · PO · NS-1", "beta · Dev · B-1"]);
        (f, launcher)
    }

    #[test]
    fn two_agents_of_different_projects_run_at_once_and_the_last_is_shown() {
        let (f, launcher) = two_running();
        assert_eq!(f.app.agents.len(), 2);
        assert_eq!(f.app.shown, Some(launcher.ids[1]));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(
            f.app.selected,
            crate::tree::NodeId::Agent(launcher.ids[1]),
            "the node of the last one is selected (NS-38)"
        );
        assert_eq!(f.app.agents[1].owner, Owner::Ticket(f.tnode_id("B-1")));
        assert_eq!(launcher.spawns[0].0, f.root.join("proj"));
        assert_eq!(launcher.spawns[1].0, f.root.join("beta"));
        let rows = f.agent_rows();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.3 == "active"));
        assert!(
            f.locked(&rows[0].0) && f.locked(&rows[1].0),
            "two locks held"
        );
        assert!(f.app.agents[0].jail && !f.app.agents[1].jail);
        assert_eq!(f.app.agents[0].project, "proj");
        assert_eq!(f.app.agents[1].project, "beta");
    }

    #[test]
    fn the_shortcut_toggles_the_focus_and_never_reaches_the_program() {
        let (mut f, _) = running();
        // Ctrl+4 (raw mode) and Ctrl+\ (kitty) are the same key.
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(
            f.mods(KeyCode::Char('\\'), KeyModifiers::CONTROL),
            Action::None
        );
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.agents.len(), 1, "the agent goes on");
        // On the terminal, Ctrl+C, Esc, q and Ctrl+] are the program's.
        let send = |b: &[u8]| Action::Send(b.to_vec());
        assert_eq!(f.ctrl_c(), send(b"\x03"));
        assert_eq!(f.key(KeyCode::Esc), send(b"\x1b"));
        assert_eq!(f.ch('q'), send(b"q"));
        assert_eq!(
            f.mods(KeyCode::Char(']'), KeyModifiers::CONTROL),
            send(b"\x1d")
        );
    }

    #[test]
    fn another_shortcut_takes_the_place_of_ctrl_backslash() {
        let (mut f, _) = running();
        f.app.shortcut = Shortcut::from_db("ctrl+]").unwrap();
        assert_eq!(
            f.shortcut(),
            Action::Send(b"\x1c".to_vec()),
            "Ctrl+\\ is the program's"
        );
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(
            f.mods(KeyCode::Char('5'), KeyModifiers::CONTROL),
            Action::None
        );
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(
            f.mods(KeyCode::Char(']'), KeyModifiers::CONTROL),
            Action::None
        );
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    #[test]
    fn with_the_focus_on_the_list_the_keys_are_the_list_s() {
        let (mut f, _) = running();
        f.shortcut();
        assert_eq!(f.key(KeyCode::Up), Action::None);
        assert_eq!(
            f.selected_key().as_deref(),
            Some("NS-2"),
            "the arrows move on the tree"
        );
        f.on_project();
        assert_eq!(f.ch('a'), Action::None);
        assert!(matches!(f.app.dialog, Some(Dialog::NewTicket { .. })));
        f.key(KeyCode::Esc);
        // Nothing goes to the program: a paste and the mouse neither.
        assert_eq!(f.app.handle_paste("x"), Action::None);
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 50,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            f.app.handle_mouse(&wheel, Rect::new(40, 1, 60, 20)),
            Action::None
        );
        // The shortcut takes the focus back to the terminal of the last shown agent.
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.handle_paste("x"), Action::Send(b"x".to_vec()));
    }

    #[test]
    fn without_an_agent_the_shortcut_does_nothing() {
        let (mut f, _) = with_agents();
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.ch('q'), Action::Quit, "q still quits the list");
    }

    #[test]
    fn with_a_dialog_open_the_shortcut_is_ignored() {
        let (mut f, _) = running();
        f.shortcut();
        f.g(&mut FakeLauncher::new(false));
        assert!(matches!(f.app.dialog, Some(Dialog::ChooseRole { .. })));
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(
            f.app.focus,
            Focus::List,
            "a pending question stays in front"
        );
        assert!(matches!(f.app.dialog, Some(Dialog::ChooseRole { .. })));
    }

    #[test]
    fn a_repeat_of_the_shortcut_does_not_toggle_and_a_release_is_ignored() {
        let (mut f, _) = running();
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(
            f.kind(KeyCode::Char('4'), ctrl, KeyEventKind::Repeat),
            Action::None
        );
        assert_eq!(
            f.app.focus,
            Focus::Terminal,
            "holding it does not blink the focus"
        );
        assert_eq!(
            f.kind(KeyCode::Char('4'), ctrl, KeyEventKind::Release),
            Action::None
        );
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(
            f.kind(KeyCode::Char('4'), ctrl, KeyEventKind::Press),
            Action::None
        );
        assert_eq!(f.app.focus, Focus::List);
        // Another key held on the terminal is still the program's.
        f.shortcut();
        assert_eq!(
            f.kind(KeyCode::Char('a'), KeyModifiers::NONE, KeyEventKind::Repeat),
            Action::Send(b"a".to_vec())
        );
    }

    #[test]
    fn the_end_of_a_hidden_agent_keeps_the_focus_and_the_shown_one() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        f.app.agent_ended(first, 3);
        assert_eq!(
            f.status(),
            Some("O agente proj · PO · NS-1 terminou com o código 3.")
        );
        assert_eq!(f.app.shown, Some(second));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.names_running(), ["beta · Dev · B-1"]);
    }

    #[test]
    fn the_mark_of_new_output_compares_the_visible_text() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        // The loop kept the text of the first when it stopped being shown.
        f.app.left_shown(first, "tela antiga".into());
        assert!(f.app.wants_hidden_text(first));
        assert!(
            !f.app.hidden_output(first, "tela antiga"),
            "the same text: no mark"
        );
        assert!(!f.app.agents[0].unseen);
        assert!(f.app.hidden_output(first, "tela nova"), "the mark changed");
        assert!(f.app.agents[0].unseen);
        assert!(
            !f.app.wants_hidden_text(first),
            "marked: nothing to compare"
        );
        assert!(!f.app.hidden_output(first, "outra"), "true once only");
        // The shown one is never marked.
        assert!(!f.app.wants_hidden_text(second));
        assert!(!f.app.hidden_output(second, "qualquer coisa"));
        assert!(!f.app.agents[1].unseen);
        // Being shown clears it (selected on the tree, NS-38).
        f.shortcut();
        f.ch('v');
        f.select(crate::tree::NodeId::Agent(first));
        assert_eq!(f.app.shown, Some(first));
        assert!(!f.app.agents[0].unseen);
    }

    // ---- "Agentes ativos", ending and quitting (NS-34) ----

    #[test]
    fn v_works_without_agents_and_is_typed_in_a_text_field() {
        let mut f = fixture();
        assert_eq!(f.ch('v'), Action::None);
        assert!(f.app.tree.only_active, "the filter of the tree (NS-38)");
        assert_eq!(f.rows(), [MODULE]);
        assert!(f.app.agents.is_empty());
        f.ch('v');
        assert!(!f.app.tree.only_active);
        f.ch('a');
        f.ch('v');
        assert_eq!(f.app.dialog, Some(Dialog::AddPath { input: "v".into() }));
        assert!(!f.app.tree.only_active);
    }

    #[test]
    fn x_asks_and_only_s_ends_the_agent() {
        for (key, ends) in [
            (KeyCode::Char('s'), true),
            (KeyCode::Char('S'), true),
            (KeyCode::Char('n'), false),
            (KeyCode::Enter, false),
            (KeyCode::Esc, false),
            (KeyCode::Char('q'), false),
        ] {
            let (mut f, launcher) = two_running();
            let first = launcher.ids[0];
            f.shortcut();
            f.ch('v');
            f.select(crate::tree::NodeId::Agent(first));
            assert_eq!(f.ch('x'), Action::None);
            assert_eq!(
                f.app.dialog,
                Some(Dialog::ConfirmEndAgent {
                    id: first,
                    name: "proj · PO · NS-1".into()
                })
            );
            let expected = if ends {
                Action::EndAgent(first)
            } else {
                Action::None
            };
            assert_eq!(f.key(key), expected, "{key:?}");
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.app.agents.len(), 2, "the loop ends it: {key:?}");
        }
    }

    #[test]
    fn an_agent_ended_by_the_operator_leaves_with_its_record() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        f.shortcut();
        f.app.agent_ended_by_operator(second);
        assert_eq!(f.status(), Some("O agente beta · Dev · B-1 foi encerrado."));
        assert_eq!(f.names_running(), ["proj · PO · NS-1"]);
        // Decision 10 of NS-38: the selection stays on the node; the shortcut goes to the other.
        assert_eq!(f.app.shown, None);
        assert_eq!(f.app.selected, crate::tree::NodeId::Agent(second));
        assert_eq!(f.app.last_shown, Some(first));
        assert_eq!(f.app.focus, Focus::List);
        let rows = f.agent_rows();
        assert_eq!(
            (rows[0].3.as_str(), rows[1].3.as_str()),
            ("active", "stopped")
        );
        assert!(!agents::lock_path(&f.agents_dir(), &rows[1].0).exists());
        assert!(f.locked(&rows[0].0), "the other one goes on");
    }

    #[test]
    fn quitting_with_agents_asks_first_and_without_them_does_not() {
        let mut f = fixture();
        assert_eq!(f.ch('q'), Action::Quit);
        assert_eq!(f.ctrl_c(), Action::Quit);
        for quit in ['q', 'Q', 'c'] {
            let (mut f, _) = two_running();
            f.shortcut();
            let action = if quit == 'c' { f.ctrl_c() } else { f.ch(quit) };
            assert_eq!(action, Action::None, "{quit}");
            assert_eq!(f.app.dialog, Some(Dialog::ConfirmQuit));
            assert_eq!(f.ch('s'), Action::QuitEndingAgents);
        }
        for key in [
            KeyCode::Char('n'),
            KeyCode::Enter,
            KeyCode::Char('x'),
            KeyCode::Esc,
        ] {
            let (mut f, _) = two_running();
            f.shortcut();
            f.ch('q');
            assert_eq!(f.key(key), Action::None, "{key:?}");
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.app.agents.len(), 2);
            assert!(f.agent_rows().iter().all(|r| r.3 == "active"));
        }
        // With the filter of the active agents too.
        let (mut f, _) = two_running();
        f.shortcut();
        f.ch('v');
        f.ch('q');
        assert_eq!(f.app.dialog, Some(Dialog::ConfirmQuit));
    }

    #[test]
    fn end_all_records_goes_on_after_an_error() {
        let (mut f, launcher) = two_running();
        let first = launcher.ids[0];
        f.app
            .db
            .connection()
            .execute_batch(&format!(
                "CREATE TEMP TRIGGER fail BEFORE UPDATE ON agents WHEN old.id = {first} \
                 BEGIN SELECT RAISE(ABORT, 'falha de teste'); END;"
            ))
            .unwrap();
        let err = f.app.end_all_records().unwrap_err();
        assert!(err.contains("falha de teste"), "{err}");
        let rows = f.agent_rows();
        assert_eq!(
            (rows[0].3.as_str(), rows[1].3.as_str()),
            ("active", "stopped")
        );
        for row in &rows {
            assert!(
                !agents::lock_path(&f.agents_dir(), &row.0).exists(),
                "{row:?}"
            );
        }
        assert!(f.app.agents.is_empty());
        assert_eq!((f.app.shown, f.app.focus), (None, Focus::List));
    }

    // ---- the settings and the capture of the shortcut (NS-34) ----

    impl Fixture {
        fn stored_shortcut(&self) -> Option<String> {
            self.app.db.get_setting(SETTING_RESERVED_SHORTCUT).unwrap()
        }

        fn first(&self) -> Option<Shortcut> {
            match &self.app.dialog {
                Some(Dialog::CaptureShortcut { first }) => *first,
                other => panic!("not in the capture: {other:?}"),
            }
        }
    }

    #[test]
    fn c_opens_the_settings_only_on_the_modules() {
        let mut f = fixture();
        assert_eq!(f.ch('c'), Action::None);
        assert_eq!(f.app.screen, Screen::Settings);
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.screen, Screen::Tree, "back to the tree (NS-38)");
        assert_eq!(f.app.selected, MODULE);
        f.ch('c');
        f.key(KeyCode::Left);
        assert_eq!(f.app.screen, Screen::Tree);
        let (mut f, _) = with_one_project();
        f.ch('c');
        assert_eq!(f.app.screen, Screen::Tree, "not on a project");
        let mut f = fixture();
        f.ch('c');
        assert_eq!(f.ch('q'), Action::Quit, "q quits the settings");
    }

    #[test]
    fn the_new_shortcut_is_saved_only_when_pressed_twice() {
        let mut f = fixture();
        f.ch('c');
        assert!(!f.app.shortcut_stored);
        assert_eq!(f.ch('t'), Action::None);
        assert_eq!(f.first(), None);
        let ctrl_q = |f: &mut Fixture| f.mods(KeyCode::Char('q'), KeyModifiers::CONTROL);
        let ctrl_bracket = |f: &mut Fixture| f.mods(KeyCode::Char('5'), KeyModifiers::CONTROL);
        ctrl_q(&mut f);
        assert_eq!(f.first(), Shortcut::from_db("ctrl+q"));
        assert_eq!(f.stored_shortcut(), None, "once is not saved");
        // Another valid key becomes the new first.
        ctrl_bracket(&mut f);
        assert_eq!(f.first(), Shortcut::from_db("ctrl+]"));
        assert_eq!(f.stored_shortcut(), None);
        // The same key again (Ctrl+5 and Ctrl+] are one), saved.
        assert_eq!(
            f.mods(KeyCode::Char(']'), KeyModifiers::CONTROL),
            Action::None
        );
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.stored_shortcut().as_deref(), Some("ctrl+]"));
        assert_eq!(f.status(), Some("Atalho salvo: Ctrl+]."));
        assert_eq!(f.app.shortcut, Shortcut::from_db("ctrl+]").unwrap());
        assert!(f.app.shortcut_stored);
    }

    #[test]
    fn a_refused_key_says_why_and_starts_the_capture_over() {
        let mut f = fixture();
        f.ch('c');
        f.ch('t');
        f.mods(KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(f.first().is_some());
        for (code, modifiers, message) in [
            (
                KeyCode::Enter,
                KeyModifiers::NONE,
                "O claude precisa dessa tecla (Enter). Escolha outra.",
            ),
            (
                KeyCode::Char('c'),
                KeyModifiers::CONTROL,
                "O claude precisa dessa tecla (Ctrl+C). Escolha outra.",
            ),
            (
                KeyCode::Char('a'),
                KeyModifiers::NONE,
                "Use uma tecla com Ctrl ou Alt (ou uma tecla de função, F1–F12).",
            ),
            (
                KeyCode::PageUp,
                KeyModifiers::SHIFT,
                "O nick usa essa tecla para rolar o histórico. Escolha outra.",
            ),
        ] {
            assert_eq!(
                f.mods(code, modifiers),
                Action::None,
                "Ctrl+C does not quit"
            );
            assert_eq!(f.status(), Some(message));
            assert_eq!(f.first(), None, "the capture stays open, from the start");
        }
        assert_eq!(f.stored_shortcut(), None);
        // q is refused too, and does not quit.
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.first(), None);
    }

    #[test]
    fn esc_cancels_the_capture_without_saving() {
        let mut f = fixture();
        f.ch('c');
        f.ch('t');
        f.mods(KeyCode::Char('q'), KeyModifiers::CONTROL);
        f.app.status = Some("x".into());
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.screen, Screen::Settings);
        assert_eq!(f.status(), None);
        assert_eq!(f.stored_shortcut(), None);
        assert_eq!(f.app.shortcut, Shortcut::DEFAULT);
    }

    #[test]
    fn the_current_shortcut_can_be_chosen_again_in_the_capture() {
        let (mut f, _) = running();
        f.shortcut();
        f.select(MODULE);
        f.ch('c');
        f.ch('t');
        // The shortcut is captured, not taken as the toggle.
        f.shortcut();
        assert_eq!(f.first(), Some(Shortcut::DEFAULT));
        assert_eq!(f.app.focus, Focus::List);
        f.shortcut();
        assert_eq!(f.stored_shortcut().as_deref(), Some("ctrl+\\"));
    }

    #[test]
    fn a_saved_shortcut_works_right_away_and_p_goes_back_to_the_default() {
        let (mut f, _) = running();
        f.shortcut();
        f.select(MODULE);
        f.ch('c');
        f.ch('t');
        f.mods(KeyCode::F(7), KeyModifiers::NONE);
        f.mods(KeyCode::F(7), KeyModifiers::NONE);
        assert_eq!(f.stored_shortcut().as_deref(), Some("f7"));
        // The new one toggles, the old one is the program's.
        assert_eq!(f.mods(KeyCode::F(7), KeyModifiers::NONE), Action::None);
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.shortcut(), Action::Send(b"\x1c".to_vec()));
        assert_eq!(f.mods(KeyCode::F(7), KeyModifiers::NONE), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        // p: the row is deleted, and Ctrl+\ is the shortcut again.
        assert_eq!(f.ch('p'), Action::None);
        assert_eq!(f.stored_shortcut(), None);
        assert_eq!(f.status(), Some("Atalho de volta ao padrão: Ctrl+\\."));
        assert!(!f.app.shortcut_stored);
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::Terminal);
        // p on the default says the same.
        f.shortcut();
        f.app.status = None;
        f.ch('p');
        assert_eq!(f.status(), Some("Atalho de volta ao padrão: Ctrl+\\."));
    }

    #[test]
    fn the_shortcut_of_the_database_is_used_when_the_nick_opens() {
        let mut f = fixture();
        assert_eq!(f.app.load_shortcut(), None, "no row: the default");
        assert_eq!(f.app.shortcut, Shortcut::DEFAULT);
        assert!(!f.app.shortcut_stored);
        f.app
            .db
            .set_setting(SETTING_RESERVED_SHORTCUT, "ctrl+]")
            .unwrap();
        assert_eq!(f.app.load_shortcut(), None);
        assert_eq!(f.app.shortcut, Shortcut::from_db("ctrl+]").unwrap());
        assert!(f.app.shortcut_stored);
    }

    #[test]
    fn an_invalid_shortcut_of_the_database_falls_back_to_the_default() {
        // Not a shortcut at all, and one that would be refused today.
        for value in ["banana\x1b[2J", "ctrl+c"] {
            let mut f = fixture();
            f.app
                .db
                .set_setting(SETTING_RESERVED_SHORTCUT, value)
                .unwrap();
            assert_eq!(
                f.app.load_shortcut(),
                Some(format!(
                    "O atalho gravado no banco ({}) não é válido. Usando o padrão Ctrl+\\.",
                    printable(value)
                ))
            );
            assert_eq!(f.app.shortcut, Shortcut::DEFAULT);
        }
    }

    /// Review NS-34, N2: the wheel scrolls the history only over the terminal, not over the
    /// list beside it.
    #[test]
    fn the_wheel_over_the_list_scrolls_nothing() {
        let (mut f, _) = running();
        let area = Rect::new(40, 1, 60, 20);
        let wheel = |column, row| MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(f.app.handle_mouse(&wheel(10, 5), area), Action::None);
        assert_eq!(f.app.handle_mouse(&wheel(50, 0), area), Action::None);
        assert_eq!(
            f.app.handle_mouse(&wheel(50, 5), area),
            Action::ScrollLines(WHEEL_LINES)
        );
    }

    // ---- the ticket screen, its stage and editing its ID (NS-36) ----

    use crate::docs::Artifacts;
    use crate::tickets::TicketStage;

    impl Fixture {
        fn detail(&self) -> &TicketDetail {
            self.app
                .ticket_detail
                .as_ref()
                .expect("on the ticket screen")
        }

        /// The stored stage of the ticket `key` of the open project.
        fn stage_of(&self, key: &str) -> String {
            self.all_tickets()
                .into_iter()
                .find(|t| t.key == key)
                .unwrap()
                .stage
        }

        fn history_of(&self, key: &str) -> Vec<(String, String)> {
            self.sourced_history_of(key)
                .into_iter()
                .map(|(from, to, _)| (from, to))
                .collect()
        }

        /// From the ticket screen: `m`, ↓/↑ until `to`, Enter (the confirmation).
        fn choose_ticket_stage(&mut self, to: TicketStage) {
            assert_eq!(self.ch('m'), Action::None);
            let Some(Dialog::ChooseTicketStage { index, .. }) = self.app.dialog else {
                panic!("not in the stage dialog: {:?}", self.app.dialog);
            };
            let at = TicketStage::ALL.iter().position(|s| *s == to).unwrap();
            for _ in index..at {
                self.key(KeyCode::Down);
            }
            for _ in at..index {
                self.key(KeyCode::Up);
            }
            assert_eq!(self.key(KeyCode::Enter), Action::None);
        }

        /// Whether the open form shows the warning of the missing plan.
        fn plan_missing(&self) -> bool {
            match &self.app.dialog {
                Some(Dialog::StageForm { plan_missing, .. }) => *plan_missing,
                other => panic!("not in the form: {other:?}"),
            }
        }
    }

    /// Replaces `enter_and_right_open_the_ticket_and_esc_and_left_go_back_with_the_same_selection`
    /// (NS-38: no ticket screen; the selected ticket shows on the right).
    #[test]
    fn selecting_a_ticket_reads_its_detail_and_another_node_drops_it() {
        let (mut f, _) = with_agents();
        assert_eq!(f.detail().ticket.key, "NS-1");
        // NS-2 is above (NS-64).
        f.key(KeyCode::Up);
        assert_eq!(f.detail().ticket.key, "NS-2");
        f.key(KeyCode::Left);
        assert_eq!(f.app.ticket_detail, None, "the project selected");
        // A hidden one, with the filter on, too.
        f.select_key("NS-1");
        f.ch('o');
        f.ch('s');
        f.ch('f');
        f.select_key("NS-1");
        f.key(KeyCode::Char('z'));
        assert_eq!(f.detail().ticket.key, "NS-1");
        assert!(f.detail().ticket.hidden_at.is_some());
    }

    #[test]
    fn the_ticket_screen_shows_the_history_the_agents_and_the_artifacts_read_now() {
        let (mut f, p) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.open_agent(0, &mut launcher);
        f.shortcut();
        f.open_agent(2, &mut launcher);
        f.shortcut();
        f.app.agent_ended(launcher.ids[1], 0);
        f.on_ticket();
        f.key(KeyCode::Char('z'));
        let detail = f.detail();
        assert_eq!(detail.ticket.key, "NS-1");
        // The openings of PO and of Dev advanced the stage (NS-45).
        assert_eq!(
            detail
                .changes
                .iter()
                .map(|c| (c.to_stage.as_str(), c.source.as_str()))
                .collect::<Vec<_>>(),
            [("po", "agent_opening"), ("development", "agent_opening")]
        );
        // The agents of the ticket are on the tree now (NS-38), every stage and state.
        let id = detail.ticket.id;
        assert_eq!(
            f.app.owner_agents[&Owner::Ticket(id)]
                .iter()
                .map(|a| (a.name.as_str(), a.state.as_str()))
                .collect::<Vec<_>>(),
            [
                ("proj · PO · NS-1", "active"),
                ("proj · Dev · NS-1", "stopped")
            ]
        );
        assert!(f.rows().contains(&NodeId::Agent(launcher.ids[1])));
        assert_eq!(f.detail().artifacts, Artifacts::default());
        // Created with the ticket selected: the next refresh reads it.
        let docs = p.join(".nick/docs/NS-1");
        fs::create_dir_all(&docs).unwrap();
        fs::write(docs.join("plan.md"), "# plano\n").unwrap();
        f.key(KeyCode::Char('z'));
        assert_eq!(
            f.detail().artifacts,
            Artifacts {
                plan: true,
                review: false
            }
        );
        f.choose_ticket_stage(TicketStage::Review);
        f.ch('s');
        assert_eq!(f.detail().changes.len(), 3);
        assert_eq!(f.detail().changes[2].source, "operator");
        assert_eq!(f.detail().ticket.stage, "review");
    }

    #[test]
    fn a_ticket_gone_from_the_database_goes_back_to_the_list() {
        let (mut f, _) = with_agents();
        let id = f.detail().ticket.id;
        f.app
            .db
            .connection()
            .execute("DELETE FROM tickets WHERE id = ?1", [id])
            .unwrap();
        f.key(KeyCode::Char('z'));
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.status(), Some("O ticket NS-1 não existe mais no banco."));
        assert_eq!(f.keys(), ["NS-2"]);
        assert_eq!(f.detail().ticket.key, "NS-2", "the next one selected");
    }

    #[test]
    fn enter_on_a_live_agent_shows_it_whatever_the_stage_and_on_an_ended_one_says_so() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.open_agent(0, &mut launcher);
        f.shortcut();
        f.open_agent(1, &mut launcher);
        f.shortcut();
        f.app.agent_ended(launcher.ids[1], 0);
        f.on_ticket();
        // The ticket goes to Dev; its live PO agent still opens.
        f.choose_ticket_stage(TicketStage::Development);
        f.ch('s');
        assert_eq!(f.stage_of("NS-1"), "development");
        f.select(NodeId::Agent(launcher.ids[0]));
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.app.shown, Some(launcher.ids[0]));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.selected, NodeId::Agent(launcher.ids[0]));
        f.shortcut();
        // The newest agent is above (NS-64).
        f.key(KeyCode::Up);
        assert_eq!(f.app.selected, NodeId::Agent(launcher.ids[1]));
        assert_eq!(f.key(KeyCode::Right), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        // NS-39 (decision 3): a stopped one says which key resumes it.
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-1 está parado. Pressione r para retomar.")
        );
        // An active one of another nick does not open either.
        f.app
            .db
            .insert_agent(
                Owner::Ticket(f.tnode_id("NS-1")),
                "review",
                "claude",
                "outro",
                "proj · Review · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        // A first key reads it (the refresh comes after the key), the next one reaches it.
        // It is the newest: above (NS-64).
        f.key(KeyCode::Char('z'));
        f.key(KeyCode::Up);
        let other = f.app.owner_agents[&Owner::Ticket(f.tnode_id("NS-1"))][2].id;
        assert_eq!(f.app.selected, NodeId::Agent(other));
        f.key(KeyCode::Enter);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(
            f.status(),
            Some("O agente proj · Review · NS-1 não está rodando neste nick.")
        );
    }

    #[test]
    fn m_lists_the_seven_stages_and_only_s_changes_the_stage() {
        let (mut f, _) = with_agents();
        f.key(KeyCode::Enter);
        assert_eq!(f.ch('m'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage {
                ticket: f.detail().ticket.clone(),
                index: 0
            })
        );
        // Enter on the current one refuses, with the dialog open.
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("O ticket NS-1 já está em Aberto."));
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { .. })
        ));
        for _ in 0..9 {
            f.key(KeyCode::Down);
        }
        // NS-61: Rejeitado is the last one; the indexes of before did not change.
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { index: 6, .. })
        ));
        f.key(KeyCode::Up);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { index: 5, .. })
        ));
        f.key(KeyCode::Enter);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmStageChange {
                ticket: f.detail().ticket.clone(),
                to: TicketStage::Done,
                reason: None,
                live: Vec::new(),
            })
        );
        // Any other key cancels, nothing stored.
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.stage_of("NS-1"), "open");
        f.choose_ticket_stage(TicketStage::Done);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.stage_of("NS-1"), "open");
        // s stores it, with its history; S too, and backwards.
        f.choose_ticket_stage(TicketStage::Done);
        f.ch('s');
        assert_eq!(
            f.status(),
            Some("Etapa do ticket NS-1: Aberto → Concluído.")
        );
        assert_eq!(f.stage_of("NS-1"), "done");
        f.choose_ticket_stage(TicketStage::Review);
        f.ch('S');
        assert_eq!(f.stage_of("NS-1"), "review");
        assert_eq!(
            f.history_of("NS-1"),
            [
                ("open".to_string(), "done".to_string()),
                ("done".to_string(), "review".to_string())
            ]
        );
        // The dialog starts on the current stage; Esc cancels it.
        f.ch('m');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { index: 4, .. })
        ));
        f.key(KeyCode::Esc);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.screen, Screen::Tree);
        // Done stays on the list.
        f.choose_ticket_stage(TicketStage::Done);
        f.ch('s');
        f.key(KeyCode::Esc);
        assert_eq!(f.keys(), ["NS-2", "NS-1"]);
    }

    impl Fixture {
        /// The history of the ticket `key` with the source of each change (NS-45).
        fn sourced_history_of(&self, key: &str) -> Vec<(String, String, String)> {
            let id = self
                .all_tickets()
                .into_iter()
                .find(|t| t.key == key)
                .unwrap()
                .id;
            self.app
                .db
                .list_stage_changes(id)
                .unwrap()
                .into_iter()
                .map(|c| (c.from_stage, c.to_stage, c.source))
                .collect()
        }

        /// The stage of the ticket `key` as the tree has it (read again by `refresh_tree`).
        fn tree_stage_of(&self, key: &str) -> String {
            self.app
                .tickets
                .values()
                .flatten()
                .find(|t| t.key == key)
                .unwrap_or_else(|| panic!("no ticket {key}"))
                .stage
                .clone()
        }

        /// From any node of the ticket `key`: the operator moves it to `to` (`m`, `s`).
        fn operator_moves(&mut self, key: &str, to: TicketStage) {
            self.select(self.tnode(key));
            self.choose_ticket_stage(to);
            self.ch('s');
            assert_eq!(self.stage_of(key), to.key());
        }
    }

    fn triple(from: &str, to: &str, source: &str) -> (String, String, String) {
        (from.into(), to.into(), source.into())
    }

    /// Replaces `the_stage_never_changes_alone_and_done_closes_no_agent` (NS-45, plan D4): a new
    /// agent of a later stage moves the ticket to it, with the source `agent_opening`, the message
    /// on the bar and the tree read with the new stage; and moving to Done still ends and hides no
    /// agent.
    #[test]
    fn opening_a_new_agent_of_a_later_stage_advances_the_ticket() {
        let (mut f, _) = with_agents();
        assert_eq!(f.stage_of("NS-1"), "open", "born in Aberto");
        let mut launcher = FakeLauncher::new(true);
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        assert_eq!(f.stage_of("NS-1"), "po");
        assert_eq!(f.tree_stage_of("NS-1"), "po", "the tree has the new stage");
        assert_eq!(
            f.sourced_history_of("NS-1"),
            [triple("open", "po", "agent_opening")]
        );
        assert_eq!(
            f.status(),
            Some("Etapa do ticket NS-1: Aberto → PO (abertura de agente).")
        );
        assert_eq!(f.app.focus, Focus::Terminal, "the agent shown, as always");
        assert_eq!(f.app.shown(), Some(launcher.ids[0]));
        // Skipping a stage: PO → Dev.
        f.shortcut();
        f.open_kind(StageType::Development, &mut launcher);
        assert_eq!(f.stage_of("NS-1"), "development");
        assert_eq!(f.tree_stage_of("NS-1"), "development");
        assert_eq!(
            f.status(),
            Some("Etapa do ticket NS-1: PO → Dev (abertura de agente).")
        );
        assert_eq!(
            f.sourced_history_of("NS-1"),
            [
                triple("open", "po", "agent_opening"),
                triple("po", "development", "agent_opening")
            ]
        );
        assert_eq!(f.stage_of("NS-2"), "open", "only that ticket");
        // Every type of a stage advances by its stage (PO by Jira too).
        f.shortcut();
        f.select(f.tnode("NS-2"));
        if let Ok(check) = launcher.check.as_mut() {
            check.jira = true;
        }
        f.open_kind(StageType::PoJira, &mut launcher);
        assert_eq!(f.stage_of("NS-2"), "po");
        // Done does not end nor hide the live agent of the ticket.
        f.shortcut();
        let before = f.names_running();
        f.operator_moves("NS-1", TicketStage::Done);
        assert_eq!(f.names_running(), before);
        assert_eq!(f.agent_rows()[1].3, "active");
    }

    /// NS-45, plan D4: nothing but a new agent of a later stage changes the stage, one case per
    /// item of the ticket.
    #[test]
    fn the_stage_does_not_change_in_the_other_cases() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.operator_moves("NS-1", TicketStage::Development);
        let history = f.sourced_history_of("NS-1");
        assert_eq!(history, [triple("open", "development", "operator")]);
        // A new agent of an earlier stage, then of the same one.
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        assert_eq!(f.status(), None, "no message of the stage");
        f.shortcut();
        f.open_kind(StageType::Development, &mut launcher);
        assert_eq!(f.stage_of("NS-1"), "development");
        // Switching the focus to an existing agent: the shortcut, and Enter on a live one.
        f.shortcut();
        f.shortcut();
        assert_eq!(f.app.focus, Focus::Terminal);
        f.shortcut();
        f.select(NodeId::Agent(launcher.ids[0]));
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.app.shown(), Some(launcher.ids[0]));
        assert_eq!(f.stage_of("NS-1"), "development");
        // The end of an agent, its end by the operator and the way out.
        f.app.agent_ended(launcher.ids[0], 0);
        f.app.agent_ended_by_operator(launcher.ids[1]);
        f.select(f.tnode("NS-1"));
        f.open_kind(StageType::Review, &mut launcher);
        f.operator_moves("NS-1", TicketStage::Done);
        let history = f.sourced_history_of("NS-1");
        assert_eq!(
            history,
            [
                triple("open", "development", "operator"),
                triple("development", "review", "agent_opening"),
                triple("review", "done", "operator")
            ]
        );
        f.app.end_all_records().unwrap();
        assert_eq!(f.sourced_history_of("NS-1"), history);
        // A ticket in Concluído: a new agent of any stage leaves it there.
        f.select(f.tnode("NS-1"));
        f.open_kind(StageType::Review, &mut launcher);
        f.shortcut();
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        assert_eq!(f.stage_of("NS-1"), "done");
        assert_eq!(f.sourced_history_of("NS-1"), history);
        // A failing spawn: the agent did not open, the stage stays.
        f.shortcut();
        f.select(f.tnode("NS-2"));
        launcher.spawn = Err(SpawnError::Pty("sem PTY".into()));
        f.open_kind(StageType::Review, &mut launcher);
        assert_eq!(f.status(), Some("Não consegui abrir o agente: sem PTY."));
        assert_eq!(f.stage_of("NS-2"), "open");
        // A failing `agents::open` (the folder of the locks can't be made).
        launcher.spawn = Ok(vec![]);
        let file = f.root.join("not-a-dir");
        fs::write(&file, "").unwrap();
        f.app.agents_dir = Some(file.join("agents"));
        let spawns = launcher.spawns.len();
        f.open_kind(StageType::Review, &mut launcher);
        assert_eq!(launcher.spawns.len(), spawns, "no spawn");
        assert_eq!(f.stage_of("NS-2"), "open");
        assert_eq!(f.sourced_history_of("NS-2"), []);
    }

    /// NS-45: the resume of a stopped agent (NS-39) does not change the stage.
    #[test]
    fn resuming_an_agent_does_not_change_the_stage() {
        let (mut f, mut launcher, id) = stopped_agent();
        assert_eq!(f.stage_of("NS-2"), "tech_leader", "its opening advanced it");
        f.operator_moves("NS-2", TicketStage::Open);
        let history = f.sourced_history_of("NS-2");
        f.select(Fixture::anode(id));
        assert!(f.r(&mut launcher));
        assert_eq!(f.state_of(id), "active");
        assert_eq!(f.stage_of("NS-2"), "open");
        assert_eq!(f.sourced_history_of("NS-2"), history);
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado.")
        );
    }

    /// NS-45: an agent of an epic changes the stage of no ticket (the epic has none).
    #[test]
    fn an_agent_of_an_epic_changes_no_stage() {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(true);
        f.open_kind(StageType::TechLeader, &mut launcher);
        assert_eq!(launcher.ids.len(), 1, "it opened");
        assert_eq!(f.status(), None);
        for key in ["NS-1", "NS-2"] {
            let t = f.app.db.get_ticket(f.tnode_id(key)).unwrap().unwrap();
            assert_eq!(t.stage, "open", "{key}");
            assert_eq!(f.app.db.list_stage_changes(t.id).unwrap(), [], "{key}");
        }
    }

    /// NS-45: the manual change (NS-36) goes to Aberto from any stage, by the operator.
    #[test]
    fn the_operator_moves_the_ticket_to_open_from_any_stage() {
        let (mut f, _) = with_agents();
        // The six of before (NS-61: out of Rejeitado, with its reason, in
        // `rejecting_by_m_asks_the_reason_then_the_confirmation`).
        for stage in TicketStage::ALL
            .into_iter()
            .skip(1)
            .filter(|s| *s != TicketStage::Rejected)
        {
            f.operator_moves("NS-1", stage);
            f.choose_ticket_stage(TicketStage::Open);
            f.ch('s');
            assert_eq!(
                f.status(),
                Some(format!("Etapa do ticket NS-1: {} → Aberto.", stage.label()).as_str())
            );
            assert_eq!(f.stage_of("NS-1"), "open");
        }
        let history = f.sourced_history_of("NS-1");
        assert_eq!(history.len(), 10);
        assert!(history.iter().all(|(_, _, source)| source == "operator"));
    }

    /// Adapted from `g_and_v_work_from_the_ticket_screen` (NS-38: `v` is the filter of the
    /// tree, `the_filter_v_shows_the_branches_of_the_live_agents_and_the_mark_goes_up`).
    #[test]
    fn g_works_from_the_ticket_node_with_its_refusals() {
        let (mut f, p) = with_agents();
        let ticket = f.detail().ticket.clone();
        assert_eq!(
            f.ch('g'),
            Action::CheckAgent {
                project: p.clone(),
                holder: (&ticket).into()
            }
        );
        let mut launcher = FakeLauncher::new(true);
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(
            f.app.owner_agents[&Owner::Ticket(f.tnode_id("NS-1"))].len(),
            1,
            "the new agent is on the tree"
        );
        f.shortcut();
        // The refusals of the g of the list: a hidden ticket.
        f.select(f.tnode("NS-2"));
        f.ch('o');
        f.ch('s');
        f.ch('f');
        f.select(f.tnode("NS-2"));
        assert_eq!(f.detail().ticket.key, "NS-2");
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(
            f.status(),
            Some("O ticket NS-2 está oculto. Restaure-o (o) para abrir um agente.")
        );
    }

    #[test]
    fn q_quits_the_ticket_screen_but_not_its_dialogs() {
        let (mut f, _) = with_agents();
        f.key(KeyCode::Enter);
        f.ch('i');
        assert_eq!(f.ch('q'), Action::None, "typed in the ID");
        f.key(KeyCode::Esc);
        f.ch('m');
        assert_eq!(f.ch('q'), Action::None);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { .. })
        ));
        f.key(KeyCode::Esc);
        assert_eq!(f.ch('q'), Action::Quit);
    }

    #[test]
    fn i_refusals_stay_on_the_bar_with_the_dialog_open() {
        let (mut f, p) = with_agents();
        f.key(KeyCode::Enter);
        let ticket = f.detail().ticket.clone();
        assert_eq!(f.ch('i'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::EditId {
                ticket: ticket.clone(),
                input: "NS-1".into()
            })
        );
        for (typed, message) in [
            ("", "O ID não mudou."),
            ("\u{8}\u{8}\u{8}\u{8}", "Informe o novo ID do ticket."),
            ("a b", tickets::INVALID_ID_MESSAGE),
            (
                "\u{8}\u{8}\u{8}NS-2",
                "Já existe um ticket com o ID NS-2 neste projeto.",
            ),
        ] {
            for c in typed.chars() {
                if c == '\u{8}' {
                    f.key(KeyCode::Backspace);
                } else {
                    f.ch(c);
                }
            }
            f.key(KeyCode::Enter);
            assert_eq!(f.status(), Some(message), "{typed:?}");
            assert!(matches!(f.app.dialog, Some(Dialog::EditId { .. })));
        }
        f.key(KeyCode::Esc);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), None);
        // An active agent (of this nick or not) is refused at Enter too.
        f.app
            .db
            .insert_agent(
                Owner::Ticket(ticket.id),
                "po",
                "claude",
                "outro",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        f.ch('i');
        f.ch('9');
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some(
                "O ticket NS-1 tem agente ativo. Encerre os agentes dele antes de editar o ID: o \
                 prompt deles cita a pasta .nick/docs/NS-1/."
            )
        );
        f.key(KeyCode::Esc);
        // An unavailable project is refused when the dialog would open.
        fs::remove_file(p.join(".nick/nick.conf")).unwrap();
        f.ch('i');
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                "Projeto indisponível: [indisponível: sem .nick/nick.conf]. O ID só é editado \
                 com a pasta e o .nick/nick.conf no lugar."
            )
        );
        let keys: Vec<String> = f.all_tickets().into_iter().map(|t| t.key).collect();
        assert_eq!(keys, ["NS-1", "NS-2"]);
    }

    #[test]
    fn i_confirms_with_and_without_the_folder_and_only_s_applies() {
        let (mut f, p) = with_agents();
        f.key(KeyCode::Enter);
        let ticket = f.detail().ticket.clone();
        f.ch('i');
        f.ch('0');
        f.key(KeyCode::Enter);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmEditId {
                ticket: ticket.clone(),
                new: "NS-10".into(),
                moves: false
            })
        );
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.keys(), ["NS-2", "NS-1"]);
        // With the folder: it says so, and another key cancels without renaming.
        let docs = p.join(".nick/docs/NS-1");
        fs::create_dir_all(&docs).unwrap();
        fs::write(docs.join("plan.md"), "# plano\n").unwrap();
        f.ch('i');
        f.ch('0');
        f.key(KeyCode::Enter);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmEditId {
                ticket: ticket.clone(),
                new: "NS-10".into(),
                moves: true
            })
        );
        f.key(KeyCode::Enter);
        assert!(docs.join("plan.md").is_file());
        f.ch('i');
        f.ch('0');
        f.key(KeyCode::Enter);
        f.ch('s');
        assert_eq!(
            f.status(),
            Some("ID atualizado: NS-1 → NS-10. A pasta .nick/docs/NS-1/ virou .nick/docs/NS-10/.")
        );
        assert!(!docs.exists());
        assert!(p.join(".nick/docs/NS-10/plan.md").is_file());
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.detail().ticket.key, "NS-10");
        assert!(f.detail().artifacts.plan);
        assert_eq!(f.keys(), ["NS-10", "NS-2"]);
    }

    #[test]
    fn the_form_of_dev_and_review_warns_of_a_missing_plan_without_blocking() {
        for kind in [StageType::Development, StageType::Review] {
            let (mut f, p) = with_agents();
            let mut launcher = FakeLauncher::new(true);
            f.g(&mut launcher);
            f.pick(kind);
            assert!(f.plan_missing(), "no plan: warned at the opening");
            // Enter still renders.
            assert_eq!(f.key(KeyCode::Enter), Action::RenderPrompt);
            f.key(KeyCode::Esc);
            let docs = p.join(".nick/docs/NS-1");
            fs::create_dir_all(&docs).unwrap();
            fs::write(docs.join("plan.md"), "# plano\n").unwrap();
            f.g(&mut launcher);
            f.pick(kind);
            assert!(!f.plan_missing(), "with the plan");
            // The warning follows the ID typed.
            f.key(KeyCode::Backspace);
            assert!(f.plan_missing(), "NS- has no plan");
            f.ch('1');
            assert!(!f.plan_missing());
            f.ch('x');
            assert!(f.plan_missing());
            // An invalid or empty ID: no warning (the validation refuses it).
            f.ch(' ');
            f.ch('b');
            assert!(!f.plan_missing(), "invalid ID");
            for _ in 0.."NS-1x b".len() {
                f.key(KeyCode::Backspace);
            }
            assert_eq!(f.form().1[0], "");
            assert!(!f.plan_missing(), "empty ID");
            f.type_text("NS-2");
            assert!(f.plan_missing());
            // A path typed in the plan field: no warning, no check.
            f.key(KeyCode::Tab);
            f.type_text("outro/plano.md");
            assert!(!f.plan_missing(), "a path typed");
            assert_eq!(f.key(KeyCode::Enter), Action::RenderPrompt);
            f.key(KeyCode::Esc);
            fs::remove_dir_all(p.join(".nick/docs")).unwrap();
        }
        // The other types never warn.
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.g(&mut launcher);
        f.pick(StageType::TechLeader);
        assert!(!f.plan_missing());
    }

    // ---- the tree (NS-38) ----

    use crate::tree::NodeId;

    const MODULE: NodeId = NodeId::Module(ModuleKind::AutoScrum);

    impl Fixture {
        /// The visible nodes of the tree, in order.
        fn rows(&self) -> Vec<NodeId> {
            self.app.visible().iter().map(|row| row.id).collect()
        }

        /// Selects `id` with its branches open, as the helpers of navigation of the tests do.
        fn select(&mut self, id: NodeId) {
            self.app.reveal_and_select(id);
            self.app.refresh_tree();
            assert_eq!(self.app.selected, id, "{id:?} not on the tree");
        }

        /// The id of the project at `rel`.
        fn pid(&self, rel: &str) -> i64 {
            let path = self.root.join(rel);
            self.app
                .rows
                .iter()
                .find(|row| row.project.path == path)
                .expect("registered")
                .project
                .id
        }

        /// The node of the ticket `key` (of any project; the first one).
        fn tnode(&self, key: &str) -> NodeId {
            let ticket = self
                .app
                .tickets
                .values()
                .flatten()
                .find(|t| t.key == key)
                .unwrap_or_else(|| panic!("no ticket {key}"));
            NodeId::Ticket(ticket.id)
        }
    }

    #[test]
    fn the_tree_starts_on_the_module_closed() {
        let mut f = fixture();
        assert_eq!(f.app.screen, Screen::Tree);
        assert_eq!(f.app.selected, MODULE);
        assert_eq!(f.rows(), [MODULE]);
        assert_eq!(f.app.dialog, None);
        // Registered before the nick opened: still closed, the module selected.
        let p = f.dir("p", true);
        f.add(p.to_str().unwrap());
        let db = Db::open(&f.root.join("nick.db")).unwrap();
        let app = App::new(db, None, None);
        assert_eq!(app.selected, MODULE);
        assert_eq!(app.visible().len(), 1);
        assert!(app.visible()[0].expandable && !app.visible()[0].open);
    }

    /// The tree of a module with the projects `a` (tickets A-1, A-2) and `b` (B-1), every
    /// branch closed and the module selected.
    fn two_projects() -> Fixture {
        let (mut f, _) = with_tickets("a");
        f.new_ticket("um", "A-1");
        f.new_ticket("dois", "A-2");
        let b = f.dir("b", true);
        f.add(b.to_str().unwrap());
        f.key(KeyCode::Enter);
        f.new_ticket("três", "B-1");
        f.app.tree = Tree::default();
        f.app.selected = MODULE;
        f.app.refresh_tree();
        assert_eq!(f.rows(), [MODULE]);
        f
    }

    #[test]
    fn right_and_enter_open_a_closed_node_and_go_down_on_an_open_one() {
        for open in [KeyCode::Right, KeyCode::Enter] {
            let mut f = two_projects();
            let (a, b) = (NodeId::Project(f.pid("a")), NodeId::Project(f.pid("b")));
            f.app.status = Some("x".into());
            assert_eq!(f.key(open), Action::None);
            assert_eq!(f.rows(), [MODULE, a, b], "{open:?}");
            assert_eq!(f.app.selected, MODULE, "opening does not move");
            assert_eq!(f.status(), None);
            f.key(open);
            assert_eq!(f.app.selected, a, "down to the first child");
            f.key(open);
            let (a1, a2) = (f.tnode("A-1"), f.tnode("A-2"));
            // By key, decreasing (NS-64).
            assert_eq!(f.rows(), [MODULE, a, a2, a1, b]);
            f.key(open);
            assert_eq!(f.app.selected, a2);
            // A ticket without agents is a leaf: nothing happens.
            f.key(open);
            assert_eq!(f.app.selected, a2);
            assert_eq!(f.rows(), [MODULE, a, a2, a1, b]);
        }
    }

    #[test]
    fn up_down_k_j_move_on_the_visible_rows_and_stop_at_the_ends() {
        let mut f = two_projects();
        f.key(KeyCode::Enter);
        let (a, b) = (NodeId::Project(f.pid("a")), NodeId::Project(f.pid("b")));
        f.key(KeyCode::Down);
        assert_eq!(f.app.selected, a);
        f.ch('j');
        assert_eq!(f.app.selected, b);
        f.key(KeyCode::Down);
        assert_eq!(f.app.selected, b, "stops at the last");
        f.ch('k');
        f.key(KeyCode::Up);
        assert_eq!(f.app.selected, MODULE);
        f.key(KeyCode::Up);
        assert_eq!(f.app.selected, MODULE, "stops at the first");
    }

    #[test]
    fn left_and_esc_close_an_open_node_and_go_up_from_a_closed_one() {
        for back in [KeyCode::Left, KeyCode::Esc] {
            let mut f = two_projects();
            let a = NodeId::Project(f.pid("a"));
            let a1 = f.tnode("A-1");
            f.select(a1);
            f.app.status = Some("x".into());
            assert_eq!(f.key(back), Action::None);
            assert_eq!(f.app.selected, a, "a leaf goes up");
            assert_eq!(f.status(), None);
            f.key(back);
            assert_eq!(f.app.selected, a, "an open node closes");
            assert!(!f.rows().contains(&a1));
            f.key(back);
            assert_eq!(f.app.selected, MODULE);
            f.key(back);
            assert_eq!(f.rows(), [MODULE]);
            assert_eq!(f.key(back), Action::None, "the root stays");
            assert_eq!(f.app.selected, MODULE);
        }
    }

    #[test]
    fn an_unavailable_project_does_not_open_and_says_why_on_the_tree() {
        for dir_missing in [true, false] {
            let (mut f, p) = with_one_project();
            let node = NodeId::Project(f.pid("proj"));
            assert_eq!(f.app.selected, node);
            let mark = if dir_missing {
                fs::remove_dir_all(&p).unwrap();
                "[indisponível: pasta não encontrada]"
            } else {
                fs::remove_file(projects::config_file(&p)).unwrap();
                "[indisponível: sem .nick/nick.conf]"
            };
            for open in [KeyCode::Enter, KeyCode::Right] {
                assert_eq!(f.key(open), Action::None);
                assert_eq!(f.rows(), [MODULE, node], "{mark}");
                assert_eq!(
                    f.status(),
                    Some(
                        format!(
                            "Projeto indisponível: {mark}. Os tickets só abrem com a pasta \
                             e o .nick/nick.conf no lugar."
                        )
                        .as_str()
                    )
                );
            }
        }
    }

    #[test]
    fn an_open_project_that_becomes_unavailable_is_closed() {
        let (mut f, p) = with_tickets("proj");
        f.new_ticket("t", "NS-1");
        let node = NodeId::Project(f.pid("proj"));
        assert!(f.rows().contains(&f.tnode("NS-1")));
        fs::remove_file(projects::config_file(&p)).unwrap();
        f.key(KeyCode::Down);
        assert_eq!(f.rows(), [MODULE, node]);
        assert_eq!(f.app.selected, node, "the selection goes up to the project");
        fs::write(projects::config_file(&p), "").unwrap();
        f.key(KeyCode::Down);
        assert_eq!(f.rows(), [MODULE, node], "it stays closed");
    }

    #[test]
    fn the_selection_survives_a_refresh_by_identity() {
        let mut f = two_projects();
        let b1 = f.tnode("B-1");
        f.select(b1);
        // Another nick creates a ticket in `a` (above B-1): B-1 stays selected.
        f.select(f.tnode("A-1"));
        f.select(b1);
        let a = f.pid("a");
        crate::tickets::create(&f.app.db, a, "de fora", "A-0").unwrap();
        f.key(KeyCode::Char('z'));
        assert_eq!(f.app.selected, b1);
        // The selected ticket hidden: the next sibling, else the previous, else the parent.
        // The list of `a` is A-2, A-1, A-0 (by key, decreasing: NS-64).
        f.select(f.tnode("A-1"));
        f.ch('o');
        f.ch('s');
        assert_eq!(f.app.selected, f.tnode("A-0"), "the next one");
        assert_eq!(f.keys(), ["A-2", "A-0"]);
        f.ch('o');
        f.ch('s');
        assert_eq!(f.app.selected, f.tnode("A-2"), "the last: the previous one");
        f.ch('o');
        f.ch('s');
        assert_eq!(f.app.selected, NodeId::Project(a), "none left: the parent");
    }

    impl Fixture {
        fn tnode_id(&self, key: &str) -> i64 {
            match self.tnode(key) {
                NodeId::Ticket(id) => id,
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn typing_in_a_dialog_does_not_refresh_the_tree() {
        let (mut f, p) = with_one_project();
        f.select(MODULE);
        fs::remove_file(projects::config_file(&p)).unwrap();
        f.ch('a');
        f.type_text("abc");
        f.key(KeyCode::Backspace);
        assert_eq!(
            f.app.rows[0].availability,
            Availability::Available,
            "not recomputed while typing"
        );
        f.key(KeyCode::Esc);
        assert_eq!(f.app.rows[0].availability, Availability::ConfigMissing);
        // The same in the removal confirmation: the answer closes it and refreshes.
        fs::remove_dir_all(&p).unwrap();
        f.app.select(NodeId::Project(f.pid("proj")));
        f.ch('r');
        assert_eq!(f.app.rows[0].availability, Availability::ConfigMissing);
        f.ch('n');
        assert_eq!(f.app.rows[0].availability, Availability::DirMissing);
    }

    #[test]
    fn the_keys_of_a_node_do_nothing_on_another() {
        let mut f = two_projects();
        // On the module: no ticket key, no removal; `x` only on a live agent.
        for c in ['e', 'o', 'g', 'm', 'i', 'r', 'x'] {
            assert_eq!(f.ch(c), Action::None, "{c}");
            assert_eq!(f.app.dialog, None, "{c}");
        }
        // On a project: no `c`, no ticket key (NS-92: `i` is the instructions of the project).
        f.select(NodeId::Project(f.pid("a")));
        for c in ['c', 'e', 'o', 'g', 'm', 'x'] {
            assert_eq!(f.ch(c), Action::None, "{c}");
            assert_eq!(f.app.dialog, None, "{c}");
            assert_eq!(f.app.screen, Screen::Tree);
        }
        // On a ticket: no `a`, `r` nor `c`.
        f.select(f.tnode("A-1"));
        for c in ['a', 'r', 'c', 'x'] {
            assert_eq!(f.ch(c), Action::None, "{c}");
            assert_eq!(f.app.dialog, None, "{c}");
            assert_eq!(f.app.screen, Screen::Tree);
        }
    }

    // ---- focus and the shown agent on the tree (NS-38) ----

    impl Fixture {
        /// The node of the running agent `id`.
        fn anode(id: i64) -> NodeId {
            NodeId::Agent(id)
        }
    }

    #[test]
    fn open_agent_selects_the_new_agent_with_the_focus_on_the_terminal() {
        let (f, launcher) = running();
        let id = launcher.ids[0];
        assert_eq!(f.app.selected, Fixture::anode(id));
        assert_eq!(f.app.shown, Some(id));
        assert_eq!(f.app.last_shown, Some(id));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert!(f.rows().contains(&Fixture::anode(id)), "its branch is open");
        assert_eq!(f.app.agents[0].owner, Owner::Ticket(f.tnode_id("NS-2")));
        assert_eq!(f.app.agents[0].project_id, f.pid("proj"));
    }

    #[test]
    fn moving_to_a_live_agent_shows_it_and_to_another_node_hides_it() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        f.shortcut();
        assert_eq!(f.app.focus, Focus::List);
        // Up from the second agent: its ticket; every agent hidden.
        f.key(KeyCode::Up);
        assert_eq!(f.app.selected, f.tnode("B-1"));
        assert_eq!(f.app.shown, None);
        assert!(f.app.wants_hidden_text(second), "it can be marked now");
        assert_eq!(f.app.last_shown, Some(second));
        assert!(f.app.hidden_output(first, "algo novo"));
        // To the first agent: shown, its mark gone, the focus still on the tree.
        f.select(Fixture::anode(first));
        assert_eq!(f.app.shown, Some(first));
        assert!(!f.app.agents[0].unseen);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.last_shown, Some(first));
    }

    #[test]
    fn enter_on_a_live_agent_focuses_it_and_on_another_says_why() {
        let (mut f, launcher) = running();
        let id = launcher.ids[0];
        f.shortcut();
        assert_eq!(f.app.focus, Focus::List);
        f.app.status = Some("x".into());
        for open in [KeyCode::Enter, KeyCode::Right] {
            assert_eq!(f.key(open), Action::None);
            assert_eq!(f.app.focus, Focus::Terminal);
            assert_eq!(f.status(), None);
            f.shortcut();
        }
        f.app.agent_ended(id, 0);
        f.app.status = None;
        assert_eq!(f.app.selected, Fixture::anode(id));
        f.key(KeyCode::Enter);
        assert_eq!(f.app.focus, Focus::List);
        // NS-39 (decision 3): a stopped one says which key resumes it.
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 está parado. Pressione r para retomar.")
        );
    }

    #[test]
    fn the_shortcut_from_another_node_goes_to_the_last_shown_and_back() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        f.shortcut();
        // The first agent shown last, then the module selected and every branch closed.
        f.select(Fixture::anode(first));
        f.select(MODULE);
        f.key(KeyCode::Esc);
        assert_eq!(f.rows(), [MODULE]);
        assert_eq!(f.app.shown, None);
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.selected, Fixture::anode(first), "the last shown");
        assert!(
            f.rows().contains(&Fixture::anode(first)),
            "its branches open"
        );
        assert_eq!(f.app.shown, Some(first));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.selected, Fixture::anode(first), "the same agent");
        // On a live agent the shortcut takes that one.
        f.select(Fixture::anode(second));
        f.shortcut();
        assert_eq!(f.app.shown, Some(second));
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    #[test]
    fn the_shortcut_does_nothing_without_a_live_agent_nor_with_a_dialog() {
        let (mut f, launcher) = running();
        let id = launcher.ids[0];
        f.shortcut();
        f.select(f.tnode("NS-1"));
        f.ch('m');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { .. })
        ));
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.selected, f.tnode("NS-1"));
        f.key(KeyCode::Esc);
        f.app.agent_ended(id, 0);
        assert_eq!(f.app.last_shown, None);
        assert_eq!(f.shortcut(), Action::None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.selected, f.tnode("NS-1"));
    }

    /// Replaces `the_end_of_the_shown_agent_shows_the_most_recent_one_on_the_list` (decision
    /// 10 of NS-38): the selection stays on the node, now an ended agent.
    #[test]
    fn the_end_of_the_shown_agent_keeps_the_selection_on_its_node() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        f.app.agent_ended(second, 0);
        assert_eq!(f.status(), Some("O agente beta · Dev · B-1 terminou."));
        assert_eq!(f.app.selected, Fixture::anode(second));
        assert!(
            f.rows().contains(&Fixture::anode(second)),
            "an ended agent now"
        );
        assert_eq!(f.app.shown, None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(
            f.app.last_shown,
            Some(first),
            "the live one opened most recently"
        );
        assert_eq!(f.agent_rows()[1].3, "stopped");
        assert!(!agents::lock_path(&f.agents_dir(), &launcher.spawns[1].1).exists());
        assert_eq!(f.agent_rows()[0].3, "active");
        // The last one: nothing to go to.
        f.app.agent_ended(first, 0);
        assert_eq!(f.app.shown, None);
        assert_eq!(f.app.last_shown, None);
        assert!(f.app.agents.is_empty());
        // An end that is not of a running agent changes nothing.
        f.app.status = None;
        f.app.agent_ended(first, 0);
        assert_eq!(f.status(), None);
    }

    #[test]
    fn x_on_a_live_agent_asks_and_only_s_ends_it() {
        let (mut f, launcher) = running();
        let id = launcher.ids[0];
        f.shortcut();
        assert_eq!(f.ch('x'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmEndAgent {
                id,
                name: "proj · Tech Leader · NS-2".into()
            })
        );
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.dialog, None);
        f.ch('x');
        assert_eq!(f.ch('s'), Action::EndAgent(id));
        f.app.agent_ended_by_operator(id);
        assert_eq!(f.app.selected, Fixture::anode(id));
        f.app.status = None;
        assert_eq!(f.ch('x'), Action::None, "an ended agent is not asked");
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn the_filter_v_shows_the_branches_of_the_live_agents_and_the_mark_goes_up() {
        let (mut f, launcher) = two_running();
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        let (proj, beta) = (
            NodeId::Project(f.pid("proj")),
            NodeId::Project(f.pid("beta")),
        );
        f.shortcut();
        f.select(MODULE);
        f.key(KeyCode::Right);
        // Every branch closed, but the module open: the projects.
        f.app.tree.close(proj);
        f.app.tree.close(beta);
        f.app.refresh_tree();
        // The mark goes up at once: no key, no refresh (the loop only redraws).
        assert!(f.app.hidden_output(first, "algo novo"));
        let row = |f: &Fixture, id| *f.app.visible().iter().find(|r| r.id == id).unwrap();
        assert!(
            row(&f, proj).unseen_below,
            "the mark goes up to the closed project"
        );
        assert!(!row(&f, beta).unseen_below);
        assert!(!row(&f, MODULE).unseen_below, "the module is open");
        f.app.status = Some("x".into());
        assert_eq!(f.ch('v'), Action::None);
        assert_eq!(f.status(), None);
        assert_eq!(
            f.rows(),
            [
                MODULE,
                beta,
                f.tnode("B-1"),
                Fixture::anode(second),
                proj,
                f.tnode("NS-1"),
                Fixture::anode(first),
            ],
            "only the live branches, open (the projects by name)"
        );
        // Shown, the mark goes.
        f.select(Fixture::anode(first));
        assert!(!f.app.agents[0].unseen);
        f.ch('v');
        assert!(!f.app.tree.only_active);
        assert_eq!(f.app.selected, Fixture::anode(first));
        // Without live agents the filter shows only the module.
        f.app.agent_ended(first, 0);
        f.app.agent_ended(second, 0);
        f.ch('v');
        assert_eq!(f.rows(), [MODULE]);
        assert_eq!(f.app.selected, MODULE);
    }

    #[test]
    fn the_filters_are_global_and_q_quits_on_every_node() {
        let mut f = two_projects();
        f.ch('f');
        f.ch('v');
        assert_eq!(f.app.filters(), (true, true));
        f.ch('f');
        f.ch('v');
        assert_eq!(f.app.filters(), (false, false));
        for node in [MODULE, NodeId::Project(f.pid("a")), f.tnode("A-1")] {
            f.select(node);
            assert_eq!(f.ch('q'), Action::Quit, "{node:?}");
            assert_eq!(f.ctrl_c(), Action::Quit, "{node:?}");
        }
    }

    /// Decisions 7 and 11 of NS-38 together: an unavailable project with a live agent of this
    /// nick stays open and opens, so the agent stays reachable on the tree and by the shortcut;
    /// without it, the refusal of before.
    #[test]
    fn an_unavailable_project_with_a_live_agent_stays_reachable() {
        let (mut f, launcher) = running();
        let id = launcher.ids[0];
        let proj = NodeId::Project(f.pid("proj"));
        f.shortcut();
        fs::remove_file(projects::config_file(&f.root.join("proj"))).unwrap();
        f.key(KeyCode::Char('z'));
        assert_eq!(f.app.selected, NodeId::Agent(id), "it stays selected");
        f.select(proj);
        f.key(KeyCode::Left);
        assert!(!f.app.tree.is_open(proj));
        f.app.status = None;
        f.key(KeyCode::Enter);
        assert!(f.app.tree.is_open(proj), "it opens");
        assert_eq!(f.status(), None);
        f.select(MODULE);
        f.shortcut();
        assert_eq!(f.app.selected, NodeId::Agent(id));
        assert_eq!(f.app.focus, Focus::Terminal);
        // Once the agent ends, it is closed and refused, as any unavailable project.
        f.app.agent_ended(id, 0);
        assert!(!f.app.tree.is_open(proj));
        f.select(proj);
        f.key(KeyCode::Enter);
        assert!(f.status().unwrap().starts_with("Projeto indisponível: "));
    }

    /// A filter that takes the selected node away: the next sibling still there, by the rows
    /// before the key (decision 9 of NS-38).
    #[test]
    fn a_filter_that_takes_the_selection_away_goes_to_the_next_sibling() {
        let (mut f, _) = running();
        f.shortcut();
        f.select(f.tnode("NS-1"));
        f.ch('v');
        assert_eq!(f.app.selected, f.tnode("NS-2"), "NS-1 has no live agent");
        f.ch('v');
        f.select(f.tnode("NS-1"));
        f.ch('o');
        f.ch('s');
        f.ch('f');
        f.select(f.tnode("NS-1"));
        f.ch('f');
        assert_eq!(f.app.selected, f.tnode("NS-2"), "hidden again");
    }

    // ---- removing a project with its agents (NS-38, decision of the user) ----

    /// The confirmation of the removal of `proj` (its node selected): the counts it shows.
    fn removal(f: &mut Fixture) -> (i64, i64, i64) {
        f.app.select(NodeId::Project(f.pid("proj")));
        assert_eq!(f.ch('r'), Action::None);
        match &f.app.dialog {
            Some(Dialog::ConfirmRemove {
                tickets,
                agents,
                live,
                ..
            }) => (*tickets, *agents, *live),
            other => panic!("not in the removal: {other:?} {:?}", f.status()),
        }
    }

    #[test]
    fn the_removal_counts_the_agents_and_ends_the_live_ones_through_the_loop() {
        let (mut f, launcher) = running();
        let id = launcher.ids[0];
        f.shortcut();
        let project = f.app.project_row(f.pid("proj")).unwrap().project.clone();
        assert_eq!(removal(&mut f), (2, 1, 1));
        // n cancels: nothing ends.
        f.ch('n');
        assert_eq!(f.app.agents.len(), 1);
        removal(&mut f);
        assert_eq!(
            f.ch('s'),
            Action::RemoveProject {
                project: project.clone(),
                agents: vec![id],
            }
        );
        assert_eq!(f.stored().len(), 1, "the loop ends the agents first");
        // The loop terminated the session: the record ends, the lock goes, then the removal.
        f.app.remove_project_ending_agents(&project, &[id]);
        assert_eq!(
            f.status(),
            Some(
                "Projeto removido do nick: proj. Nenhum arquivo foi apagado. O agente proj · \
                 Tech Leader · NS-2 foi encerrado."
            )
        );
        assert!(f.app.agents.is_empty());
        assert_eq!(f.app.shown, None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.last_shown, None);
        assert!(!agents::lock_path(&f.agents_dir(), &launcher.spawns[0].1).exists());
        assert_eq!(f.stored(), Vec::<PathBuf>::new());
        assert_eq!(f.agent_rows(), [], "its agents left the database with it");
        assert_eq!(f.app.selected, MODULE);
    }

    #[test]
    fn the_removal_without_a_live_agent_counts_the_ended_ones_and_removes_at_once() {
        let (mut f, launcher) = running();
        f.app.agent_ended(launcher.ids[0], 0);
        let mut other = FakeLauncher::new(true);
        f.select(f.tnode("NS-1"));
        f.open_agent(0, &mut other);
        f.app.agent_ended(other.ids[0], 0);
        assert_eq!(removal(&mut f), (2, 2, 0));
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some("Projeto removido do nick: proj. Nenhum arquivo foi apagado.")
        );
        assert_eq!(f.agent_rows(), []);
    }

    /// An agent active in another nick: this one can't end it, so the removal is refused (the
    /// safe side, as "Editar ID" of NS-36), when it would open and again on the `s`.
    #[test]
    fn the_removal_is_refused_with_an_agent_active_in_another_nick() {
        let refusal = "O projeto proj tem agente ativo em outro nick. Encerre os agentes dele lá \
                       antes de remover o projeto.";
        let (mut f, _) = with_agents();
        let ticket = f.tnode_id("NS-1");
        f.app
            .db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                "outro",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        f.app.select(NodeId::Project(f.pid("proj")));
        assert_eq!(f.ch('r'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some(refusal));
        // Opened before the other nick opened its agent: refused on the s.
        let (mut f, _) = with_agents();
        removal(&mut f);
        let ticket = f.tnode_id("NS-1");
        f.app
            .db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                "outro",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(f.status(), Some(refusal));
        assert_eq!(f.stored().len(), 1, "nothing removed");
    }

    /// Review of the NS-38, P5: the new ticket goes to the project where `a` opened the dialog,
    /// even if the selection moved meanwhile (a refresh by the end of an agent can move it);
    /// a project gone from the database says why, and stores nothing.
    #[test]
    fn the_new_ticket_goes_to_the_project_where_the_dialog_opened() {
        let mut f = two_projects();
        let (a, b) = (f.pid("a"), f.pid("b"));
        f.app.select(NodeId::Project(a));
        f.ch('a');
        f.type_text("do a");
        f.app.select(NodeId::Project(b));
        f.key(KeyCode::Enter);
        let of = |f: &Fixture, id| f.app.db.list_tickets(id, true).unwrap();
        assert!(
            of(&f, a).iter().any(|t| t.title == "do a"),
            "{:?}",
            f.status()
        );
        assert!(!of(&f, b).iter().any(|t| t.title == "do a"));
        // The project removed by another nick while the dialog is open.
        f.app.select(NodeId::Project(b));
        f.ch('a');
        f.type_text("perdido");
        f.app.db.delete_project(b).unwrap();
        f.key(KeyCode::Enter);
        assert!(
            f.status()
                .is_some_and(|s| s.starts_with("Erro no banco do nick")),
            "{:?}",
            f.status()
        );
        assert!(
            matches!(f.app.dialog, Some(Dialog::NewTicket { .. })),
            "it stays open"
        );
    }

    // ---- NS-39: resuming and archiving the agents ----

    #[test]
    fn project_reads_only_go_to_agents_of_the_source() {
        let mut f = two_projects();
        f.app.agents_dir = Some(f.root.join("state/agents"));
        f.app.prompt_logs = Some(f.root.join("state"));
        f.app
            .db
            .insert_project_read(f.pid("a"), f.pid("b"))
            .unwrap();
        let mut launcher = FakeLauncher::new(true);
        for key in ["A-1", "B-1"] {
            f.app.reveal_and_select(f.tnode(key));
            f.open_agent(1, &mut launcher);
            f.app.agent_ended(*launcher.ids.last().unwrap(), 0);
        }
        assert_eq!(launcher.reads[0][0].name, "b");
        assert!(launcher.reads[1].is_empty());
    }

    #[test]
    fn project_reads_reach_launch_and_resume() {
        let (mut f, p) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        let a = f.pid("proj");
        let b = f
            .app
            .db
            .insert_project("auto_scrum", "infra", "/infra")
            .unwrap();
        f.app.db.insert_project_read(a, b.id).unwrap();
        assert!(projects::read_links(&f.app.db, b.id).unwrap().is_empty());
        assert_eq!(
            projects::reads_for_path(&f.app.db, &p).unwrap()[0].name,
            "infra"
        );
        launcher.spawn = Ok(vec!["aviso de montagem".into()]);
        f.select(f.tnode("NS-2"));
        f.open_agent(1, &mut launcher);
        let id = launcher.ids[0];
        for i in 0..2 {
            if i == 1 {
                assert!(f.r(&mut launcher));
            }
            assert_eq!(launcher.reads[i][0].name, "infra");
            assert!(
                f.app
                    .status
                    .as_deref()
                    .unwrap()
                    .contains("aviso de montagem")
            );
            f.app.agent_ended(id, 0);
            assert!(
                f.app
                    .status
                    .as_deref()
                    .unwrap()
                    .contains("aviso de montagem")
            );
        }
    }

    /// The Tech Leader agent of NS-2 (`running`), ended: stopped, its node selected.
    fn stopped_agent() -> (Fixture, FakeLauncher, i64) {
        let (mut f, launcher) = running();
        let id = launcher.ids[0];
        f.app.agent_ended(id, 0);
        assert_eq!(f.app.selected, Fixture::anode(id));
        f.app.status = None;
        (f, launcher, id)
    }

    const TL_NAME: &str = "proj · Tech Leader · NS-2";

    impl Fixture {
        /// `r` on the selected node and, when it asks for it (`Action::CheckResume`), the check
        /// of the resume carried out with `launcher`, as the loop does.
        fn r(&mut self, launcher: &mut FakeLauncher) -> bool {
            match self.ch('r') {
                Action::CheckResume {
                    project,
                    agent,
                    jail,
                } => {
                    self.app.check_resume(&project, &agent, jail, launcher);
                    true
                }
                Action::None => false,
                other => panic!("unexpected {other:?}"),
            }
        }

        /// The state of the agent `id` in the database.
        fn state_of(&self, id: i64) -> String {
            self.app
                .db
                .get_agent(id)
                .unwrap()
                .expect("in the database")
                .state
        }

        fn session_of(&self, id: i64) -> String {
            self.app.db.get_agent(id).unwrap().unwrap().session_id
        }

        /// An agent row of the ticket `key`, inserted as another nick would (active), its node
        /// selected (the ticket opened).
        fn foreign_agent(&mut self, key: &str, session: &str) -> i64 {
            let ticket = self.tnode_id(key);
            let agent = self
                .app
                .db
                .insert_agent(
                    Owner::Ticket(ticket),
                    "review",
                    "claude",
                    session,
                    "proj · Review · NS-1",
                    key,
                    None,
                )
                .unwrap();
            self.app.tree.open(NodeId::Ticket(ticket));
            self.app.refresh_tree();
            self.select(Fixture::anode(agent.id));
            agent.id
        }
    }

    #[test]
    fn r_on_a_stopped_agent_checks_finds_the_conversation_and_resumes_it() {
        let (mut f, mut launcher, id) = stopped_agent();
        let p = f.app.selected_project().unwrap().path.clone();
        let agent = f.app.agent_record(id).unwrap().clone();
        assert_eq!(
            f.ch('r'),
            Action::CheckResume {
                project: p.clone(),
                agent: agent.clone(),
                jail: ResumeJail::AsConfig,
            }
        );
        assert_eq!(
            launcher.checks.len(),
            1,
            "no check before the loop carries it out"
        );
        f.app
            .check_resume(&p, &agent, ResumeJail::AsConfig, &mut launcher);
        assert_eq!(launcher.checks.len(), 2, "the check of the resume");
        assert_eq!(
            launcher.conversations,
            std::slice::from_ref(&agent.session_id)
        );
        assert_eq!(launcher.conversation_engines, [Engine::Claude]);
        assert_eq!(
            launcher.resumes,
            [(
                Stage::TechLeader,
                Some("NS-2".to_string()),
                "NS-2".to_string()
            )]
        );
        assert_eq!(launcher.ids, [id, id], "the same row, the same session");
        assert_eq!(launcher.spawns[1].1, agent.session_id);
        assert_eq!(launcher.spawns[1].2, TL_NAME, "the name stored");
        assert_eq!(f.state_of(id), "active");
        assert!(f.app.agent(id).is_some(), "running again");
        assert_eq!(f.app.selected, Fixture::anode(id));
        assert_eq!(f.app.shown(), Some(id));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado.")
        );
        assert!(
            f.agents_dir()
                .join(format!("{}.lock", agent.session_id))
                .exists()
        );
        // Its end stops it again, as any agent.
        f.app.agent_ended(id, 0);
        assert_eq!(f.state_of(id), "stopped");
    }

    // ---- NS-57: the jail of the project known from each check, and the released agent ----

    impl Fixture {
        /// The `Row.jail` of the only project.
        fn row_jail(&self) -> Option<bool> {
            self.app.rows[0].jail
        }
    }

    #[test]
    fn every_check_of_g_keeps_the_jail_of_the_project() {
        let (mut f, _) = with_agents();
        assert_eq!(f.row_jail(), None, "unknown before any check");
        f.g(&mut FakeLauncher::new(true));
        assert_eq!(f.row_jail(), Some(true));
        f.key(KeyCode::Esc);
        f.g(&mut FakeLauncher::new(false));
        assert_eq!(f.row_jail(), Some(false));
        f.key(KeyCode::Esc);
        // A failing check says nothing about the jail: the value stays.
        let mut failing = FakeLauncher::new(true);
        failing.check = Err("Erro: jail quebrada".into());
        f.g(&mut failing);
        assert_eq!(f.row_jail(), Some(false));
    }

    #[test]
    fn the_check_of_a_resume_keeps_the_jail_of_the_project() {
        for jail in [true, false] {
            let (mut f, _, _) = stopped_agent();
            f.app.rows[0].jail = None;
            assert!(f.r(&mut FakeLauncher::new(jail)));
            assert_eq!(f.row_jail(), Some(jail));
        }
    }

    #[test]
    fn the_refresh_keeps_the_jail_while_the_project_stays_available() {
        let (mut f, p) = with_agents();
        f.g(&mut FakeLauncher::new(true));
        f.key(KeyCode::Esc);
        for _ in 0..3 {
            f.key(KeyCode::Down);
            f.key(KeyCode::Up);
        }
        assert_eq!(f.row_jail(), Some(true), "kept by the refresh of each key");
        // Unavailable: unknown; available again: still unknown, until the next check (no
        // reader of the jail on the list: the --jira-url does not change).
        fs::remove_file(projects::config_file(&p)).unwrap();
        f.key(KeyCode::Down);
        assert_eq!(f.row_jail(), None);
        fs::write(projects::config_file(&p), "").unwrap();
        f.key(KeyCode::Up);
        assert_eq!(f.row_jail(), None);
    }

    #[test]
    fn a_resume_out_of_the_jail_runs_released_and_says_so() {
        let (mut f, mut launcher, id) = stopped_agent();
        let p = f.app.selected_project().unwrap().path.clone();
        let agent = f.app.agent_record(id).unwrap().clone();
        f.app
            .check_resume(&p, &agent, ResumeJail::Off, &mut launcher);
        assert_eq!(launcher.jail_offs, [true], "--no-jail");
        let running = f.app.agent(id).expect("running again");
        assert!(!running.jail, "the effective jail: off");
        assert!(running.project_jail, "the jail of the project: on");
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado fora da jail.")
        );
        assert_eq!(f.row_jail(), Some(true));
        // Back in the jail: the resume follows the config, with the message of the toggle.
        f.app.agent_ended(id, 0);
        f.app
            .check_resume(&p, &agent, ResumeJail::BackIn, &mut launcher);
        assert_eq!(launcher.jail_offs, [true, false]);
        let running = f.app.agent(id).unwrap();
        assert!(running.jail && running.project_jail);
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado na jail.")
        );
        // A plain resume: the message of before.
        f.app.agent_ended(id, 0);
        f.app
            .check_resume(&p, &agent, ResumeJail::AsConfig, &mut launcher);
        assert_eq!(launcher.jail_offs, [true, false, false]);
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado.")
        );
        // Review NS-57, P2: back in the jail of a project whose jail is off now (the nick.conf
        // changed): it runs out of the jail, and the bar says so.
        f.app.agent_ended(id, 0);
        f.app.check_resume(
            &p,
            &agent,
            ResumeJail::BackIn,
            &mut FakeLauncher::new(false),
        );
        assert!(!f.app.agent(id).unwrap().jail);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 foi retomado fora da jail: a jail do projeto \
                 está desligada agora."
            )
        );
        // In a project without the jail, both are off.
        f.app.agent_ended(id, 0);
        f.app.check_resume(
            &p,
            &agent,
            ResumeJail::AsConfig,
            &mut FakeLauncher::new(false),
        );
        let running = f.app.agent(id).unwrap();
        assert!(!running.jail && !running.project_jail);
    }

    #[test]
    fn an_opened_agent_runs_with_the_jail_of_its_check() {
        let (f, _) = running();
        let agent = &f.app.agents()[0];
        assert!(agent.jail && agent.project_jail);
    }

    // ---- NS-57: the key `l` (the table of the D6) ----

    impl Fixture {
        /// The action of `s` on the confirmation the `l` opened, checking its `release`.
        fn l_then_s(&mut self, release: bool) -> Action {
            assert_eq!(self.ch('l'), Action::None);
            assert!(
                matches!(
                    self.app.dialog,
                    Some(Dialog::ConfirmJailToggle { release: r, .. }) if r == release
                ),
                "{:?}",
                self.app.dialog
            );
            self.ch('s')
        }
    }

    #[test]
    fn l_on_a_live_agent_in_the_jail_asks_to_release_it() {
        let mut f = live_agent();
        let id = f.app.agents()[0].id;
        assert_eq!(f.l_then_s(true), Action::ToggleJail { id, release: true });
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn l_on_a_released_live_agent_asks_to_jail_it_again() {
        let mut f = live_agent();
        let id = f.app.agents()[0].id;
        f.app.agents[0].jail = false;
        assert_eq!(f.l_then_s(false), Action::ToggleJail { id, release: false });
    }

    #[test]
    fn l_on_a_live_agent_of_a_project_without_the_jail_does_nothing() {
        let mut f = live_agent();
        f.app.agents[0].jail = false;
        f.app.agents[0].project_jail = false;
        f.app.status = Some("antes".into());
        assert_eq!(f.ch('l'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some("antes"), "no status either");
    }

    #[test]
    fn l_on_a_stopped_agent_of_a_project_in_the_jail_asks_to_release_and_resumes_off() {
        let (mut f, _, id) = stopped_agent();
        assert_eq!(f.row_jail(), Some(true), "known from the g of the opening");
        let p = f.app.selected_project().unwrap().path.clone();
        let agent = f.app.agent_record(id).unwrap().clone();
        assert_eq!(
            f.l_then_s(true),
            Action::CheckResume {
                project: p,
                agent,
                jail: ResumeJail::Off,
            }
        );
    }

    #[test]
    fn l_on_a_stopped_agent_without_the_jail_known_on_does_nothing() {
        for jail in [None, Some(false)] {
            let (mut f, _, _) = stopped_agent();
            f.app.rows[0].jail = jail;
            assert_eq!(f.ch('l'), Action::None, "{jail:?}");
            assert_eq!(f.app.dialog, None, "{jail:?}");
        }
    }

    #[test]
    fn l_on_an_archived_or_a_foreign_agent_does_nothing() {
        let (mut f, _, id) = stopped_agent();
        f.ch('o');
        f.ch('s');
        assert_eq!(f.state_of(id), "archived");
        f.ch('f');
        f.select(Fixture::anode(id));
        assert_eq!(f.ch('l'), Action::None);
        assert_eq!(f.app.dialog, None);
        let foreign = f.foreign_agent("NS-1", "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a69");
        assert_eq!(f.app.selected, Fixture::anode(foreign));
        assert_eq!(f.ch('l'), Action::None);
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn any_key_but_s_cancels_the_toggle_and_nothing_changes() {
        for key in [
            KeyCode::Char('n'),
            KeyCode::Esc,
            KeyCode::Char('l'),
            KeyCode::Enter,
        ] {
            let mut f = live_agent();
            let id = f.app.agents()[0].id;
            assert_eq!(f.ch('l'), Action::None);
            assert_eq!(f.key(key), Action::None, "{key:?}");
            assert_eq!(f.app.dialog, None, "{key:?}");
            assert!(f.app.agent(id).is_some_and(|a| a.jail), "{key:?}");
            assert_eq!(f.state_of(id), "active", "{key:?}");
        }
        let (mut f, _, id) = stopped_agent();
        assert_eq!(f.ch('l'), Action::None);
        assert_eq!(f.ch('n'), Action::None, "no CheckResume");
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.state_of(id), "stopped");
    }

    /// Review NS-57, P1: the `s` does what the box promised, by the rule of now. A released
    /// agent whose claude ends with "prender" open is never resumed out of the jail.
    #[test]
    fn s_never_releases_an_agent_the_box_offered_to_jail_again() {
        let mut f = live_agent();
        let id = f.app.agents()[0].id;
        f.app.agents[0].jail = false;
        assert_eq!(f.ch('l'), Action::None);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmJailToggle { release: false, .. })
        ));
        // Its claude ends with the box open (the loop handles the Exited in any state).
        f.app.agent_ended(id, 0);
        assert_eq!(f.state_of(id), "stopped");
        assert_eq!(f.ch('s'), Action::None, "no CheckResume, above all not Off");
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                "O estado do agente proj · Tech Leader · NS-2 mudou enquanto a confirmação estava \
                 aberta. Nada foi feito; aperte l de novo."
            )
        );
    }

    /// Review NS-57, P1: a stopped one whose project the check said, with the box open, has the
    /// jail off any more is not resumed by the `s` either.
    #[test]
    fn s_rechecks_the_jail_of_a_stopped_agent() {
        let (mut f, _, id) = stopped_agent();
        assert_eq!(f.ch('l'), Action::None);
        f.app.rows[0].jail = Some(false);
        assert_eq!(f.ch('s'), Action::None);
        assert!(f.status().is_some_and(|s| s.contains("Nada foi feito")));
        assert_eq!(f.state_of(id), "stopped");
        // A live one in the jail that ends with "liberar" open: the box and the rule of now
        // agree (a stopped one of a project in the jail is released), so it is resumed off.
        let mut f = live_agent();
        let id = f.app.agents()[0].id;
        assert_eq!(f.ch('l'), Action::None);
        f.app.agent_ended(id, 0);
        assert!(matches!(
            f.ch('s'),
            Action::CheckResume {
                jail: ResumeJail::Off,
                ..
            }
        ));
    }

    #[test]
    fn the_stop_for_the_jail_ends_the_agent_as_x_and_asks_for_the_resume() {
        for (release, jail) in [(true, ResumeJail::Off), (false, ResumeJail::BackIn)] {
            let (mut f, _) = running();
            let id = f.app.agents()[0].id;
            let session = f.session_of(id);
            f.app.status = None;
            let p = f.app.selected_project().unwrap().path.clone();
            let action = f.app.agent_stopped_for_jail(id, release);
            let agent = f.app.agent_record(id).unwrap().clone();
            assert_eq!(
                action,
                Action::CheckResume {
                    project: p,
                    agent,
                    jail
                },
                "{release}"
            );
            assert!(f.app.agent(id).is_none(), "out of the running ones");
            assert_eq!(f.state_of(id), "stopped");
            assert!(!agents::lock_path(&f.agents_dir(), &session).exists());
            assert_eq!(f.status(), None, "no \"foi encerrado\"");
        }
    }

    #[test]
    fn a_toggle_releases_only_that_agent() {
        let (mut f, mut launcher) = running();
        f.shortcut();
        f.open_agent(0, &mut launcher);
        let (first, second) = (launcher.ids[0], launcher.ids[1]);
        assert_ne!(first, second);
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.app.agent_stopped_for_jail(first, true)
        else {
            panic!("no CheckResume");
        };
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert_eq!(launcher.jail_offs, [true]);
        assert!(!f.app.agent(first).unwrap().jail, "released");
        assert!(
            f.app.agent(second).unwrap().jail,
            "the other one stays in the jail"
        );
    }

    #[test]
    fn a_conversation_lost_during_the_toggle_opens_nothing() {
        let (mut f, mut launcher) = running();
        let id = launcher.ids[0];
        let spawns = launcher.spawns.len();
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.app.agent_stopped_for_jail(id, true)
        else {
            panic!("no CheckResume");
        };
        launcher.conversation = Ok(false);
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConversationLost { .. })
        ));
        assert_eq!(launcher.spawns.len(), spawns, "nothing opened");
        assert!(f.app.agent(id).is_none());
        assert_eq!(f.state_of(id), "stopped");
    }

    // ---- NS-50: the resume follows the session the conversation went on in ----

    /// The B session of the tests of the NS-50: where claude went on with the conversation.
    const SESSION_B: &str = "0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a61";

    fn resume_session_of(f: &Fixture, id: i64) -> Option<String> {
        f.app.db.get_agent(id).unwrap().unwrap().resume_session_id
    }

    #[test]
    fn a_resume_follows_the_latest_session_and_stores_it() {
        let (mut f, mut launcher, id) = stopped_agent();
        let opening = f.session_of(id);
        launcher.latest = Some(SESSION_B.to_string());
        assert!(f.r(&mut launcher));
        assert_eq!(
            launcher.conversations,
            std::slice::from_ref(&opening),
            "the effective session is asked: the one of the opening"
        );
        assert_eq!(launcher.spawns[1].1, SESSION_B, "--resume <B>");
        assert_eq!(resume_session_of(&f, id).as_deref(), Some(SESSION_B));
        assert_eq!(
            f.session_of(id),
            opening,
            "the session of the opening stays"
        );
        assert_eq!(f.state_of(id), "active");
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "O agente {TL_NAME} foi retomado. A conversa tinha continuado em outra sessão \
                     do claude ({SESSION_B}), e o nick passou a usá-la."
                )
                .as_str()
            )
        );
        assert!(
            f.agents_dir().join(format!("{opening}.lock")).exists(),
            "the lock of the opening"
        );
        assert!(!f.agents_dir().join(format!("{SESSION_B}.lock")).exists());
        // The next resume starts from B, and the bar is the one of before, byte by byte.
        f.app.agent_ended(id, 0);
        f.app.status = None;
        launcher.latest = None;
        assert!(f.r(&mut launcher));
        assert_eq!(launcher.conversations[1], SESSION_B);
        assert_eq!(launcher.spawns[2].1, SESSION_B);
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado.")
        );
        assert_eq!(resume_session_of(&f, id).as_deref(), Some(SESSION_B));
    }

    #[test]
    fn a_latest_session_another_agent_has_is_not_taken_and_the_bar_says_so() {
        let (mut f, mut launcher, id) = stopped_agent();
        let opening = f.session_of(id);
        let ticket = owner_ticket(f.app.agent_record(id).unwrap().owner);
        let other = f
            .app
            .db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                "outra",
                "outro",
                "NS-2",
                None,
            )
            .unwrap();
        f.app.db.resume_agent(other.id, SESSION_B).unwrap();
        launcher.latest = Some(SESSION_B.to_string());
        assert!(f.r(&mut launcher));
        assert_eq!(
            launcher.spawns[1].1, opening,
            "--resume <the session stored>"
        );
        assert_eq!(resume_session_of(&f, id), None);
        assert_eq!(f.state_of(id), "active");
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "O agente {TL_NAME} foi retomado. A conversa continuou na sessão {SESSION_B} \
                     do claude, mas outro agente deste nick já usa essa sessão: a retomada \
                     seguiu pela sessão guardada."
                )
                .as_str()
            )
        );
    }

    #[test]
    fn the_swap_comes_before_the_warning_of_the_folder() {
        let (mut f, mut launcher, id) = stopped_agent();
        let ticket = owner_ticket(f.app.agent_record(id).unwrap().owner);
        let t = f.app.db.get_ticket(ticket).unwrap().unwrap();
        let p = f.app.selected_project().unwrap().path.clone();
        tickets::edit_id(&f.app.db, &p, &t, "NS-9").unwrap();
        f.app.refresh_tree();
        launcher.latest = Some(SESSION_B.to_string());
        assert!(f.r(&mut launcher));
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "O agente {TL_NAME} foi retomado. A conversa tinha continuado em outra sessão \
                     do claude ({SESSION_B}), e o nick passou a usá-la. Ele foi avisado de que a \
                     pasta agora é .nick/docs/NS-9/."
                )
                .as_str()
            )
        );
    }

    /// The ids of the bar go through `printable` (a control character from the launcher would
    /// reach the terminal).
    #[test]
    fn the_session_in_the_bar_is_printable() {
        let (mut f, mut launcher, id) = stopped_agent();
        launcher.latest = Some("b\x1b[2J".to_string());
        assert!(f.r(&mut launcher));
        assert!(!f.status().unwrap().contains('\x1b'), "{:?}", f.status());
        assert_eq!(f.state_of(id), "active");
    }

    #[test]
    fn a_failing_check_or_conversation_check_shows_the_alert_and_changes_nothing() {
        let (mut f, mut launcher, id) = stopped_agent();
        launcher.check = Err("Erro: a jail falhou.".into());
        assert!(f.r(&mut launcher));
        assert_eq!(f.alert(), "Nada foi aberto.\n\nErro: a jail falhou.");
        assert!(
            launcher.conversations.is_empty(),
            "no conversation check after a failure"
        );
        assert_eq!(launcher.resumes, []);
        assert_eq!(f.state_of(id), "stopped");
        f.key(KeyCode::Esc);
        launcher.check = FakeLauncher::new(true).check;
        launcher.conversation = Err("Erro: x".into());
        assert!(f.r(&mut launcher));
        assert_eq!(f.alert(), "Nada foi aberto.\n\nErro: x");
        assert_eq!(launcher.resumes, []);
        assert_eq!(f.state_of(id), "stopped");
    }

    fn lost(f: &Fixture) -> (Agent, Precheck) {
        match &f.app.dialog {
            Some(Dialog::ConversationLost {
                agent, precheck, ..
            }) => (agent.clone(), precheck.clone()),
            other => panic!("not in the lost conversation: {other:?}"),
        }
    }

    #[test]
    fn a_lost_conversation_opens_the_warning_and_esc_writes_nothing() {
        let (mut f, mut launcher, id) = stopped_agent();
        launcher.conversation = Ok(false);
        assert!(f.r(&mut launcher));
        assert_eq!(lost(&f).0.id, id);
        assert_eq!(launcher.resumes, [], "no PTY");
        assert_eq!(launcher.ids, [id], "only the first opening");
        assert_eq!(f.state_of(id), "stopped");
        // The reserved shortcut is ignored with the dialog open (NS-34).
        f.shortcut();
        assert_eq!(f.app.focus, Focus::List);
        assert!(f.app.dialog.is_some());
        // Another key keeps it; Esc closes it writing nothing.
        f.ch('x');
        assert!(f.app.dialog.is_some());
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.state_of(id), "stopped");
        assert_eq!(f.app.selected, Fixture::anode(id));
    }

    #[test]
    fn a_on_the_lost_conversation_archives_without_asking_again() {
        let (mut f, mut launcher, id) = stopped_agent();
        let ticket = owner_ticket(f.app.agent_record(id).unwrap().owner);
        launcher.conversation = Ok(false);
        f.r(&mut launcher);
        assert_eq!(f.ch('a'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.state_of(id), "archived");
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi arquivado.")
        );
        assert!(!f.rows().contains(&Fixture::anode(id)), "out of the tree");
        assert_eq!(
            f.app.selected,
            NodeId::Ticket(ticket),
            "the selection goes up"
        );
    }

    #[test]
    fn n_on_the_lost_conversation_opens_the_menu_of_its_stage_without_a_second_check() {
        let (mut f, mut launcher, id) = stopped_agent();
        launcher.conversation = Ok(false);
        launcher.check = Ok(Precheck {
            jail: true,
            jira: true,
            sentry: true,
            jira_url: None,
            warning: None,
        });
        f.r(&mut launcher);
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(
            f.menu(),
            (vec![StageType::TechLeader, StageType::TechLeaderJira], 0)
        );
        assert_eq!(launcher.checks.len(), 2, "the check of the resume only");
        // From there, the flow of `g`: the form, the preview and a new agent.
        f.pick(StageType::TechLeader);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let Action::OpenAgent {
            variant,
            suggestion,
            project,
            holder: ticket,
            kind,
            engine: _,
            log,
            precheck,
            checks,
        } = f.ch('s')
        else {
            panic!("no OpenAgent");
        };
        assert_eq!(ticket.key, "NS-2");
        f.app.open_agent(
            &project,
            &ticket,
            Opening::Prompt {
                variant: &variant,
                suggestion: suggestion.as_ref(),
                kind,
                engine: crate::agents::Engine::Claude,
                log: &log,
                checks,
            },
            precheck,
            &mut launcher,
        );
        assert_eq!(launcher.checks.len(), 2, "no other check");
        assert_eq!(f.app.agents().len(), 1);
        assert_ne!(f.app.agents()[0].id, id, "a new agent");
        assert_eq!(f.state_of(id), "stopped", "the old one stays");
    }

    #[test]
    fn the_menu_of_the_lost_conversation_follows_the_stage_and_the_flags() {
        let cases = [
            (
                0,
                true,
                true,
                vec![
                    StageType::Po,
                    StageType::PoDiscussion,
                    StageType::PoJira,
                    StageType::PoSentry,
                ],
            ),
            (
                0,
                false,
                false,
                vec![StageType::Po, StageType::PoDiscussion],
            ),
            (
                0,
                false,
                true,
                vec![StageType::Po, StageType::PoDiscussion, StageType::PoSentry],
            ),
            (2, true, true, vec![StageType::Development]),
            (3, true, true, vec![StageType::Review]),
        ];
        for (downs, jira, sentry, expected) in cases {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            f.open_agent(downs, &mut launcher);
            let id = launcher.ids[0];
            f.app.agent_ended(id, 0);
            launcher.conversation = Ok(false);
            launcher.check = Ok(Precheck {
                jail: false,
                jira,
                sentry,
                jira_url: None,
                warning: None,
            });
            f.r(&mut launcher);
            f.ch('n');
            if expected.len() == 1 {
                assert_eq!(f.engine_step().0, expected[0]);
                continue;
            }
            assert!(matches!(
                f.app.dialog,
                Some(Dialog::ChooseType { back: None, .. })
            ));
            assert_eq!(
                f.menu().0,
                expected,
                "stage {downs}, jira {jira}, sentry {sentry}"
            );
            assert_eq!(f.key(KeyCode::Esc), Action::None);
            assert!(f.app.dialog.is_none());
        }
    }

    #[test]
    fn n_on_the_lost_conversation_of_a_hidden_ticket_says_to_restore_it() {
        let (mut f, mut launcher, id) = stopped_agent();
        let ticket = owner_ticket(f.app.agent_record(id).unwrap().owner);
        let t = f.app.db.get_ticket(ticket).unwrap().unwrap();
        tickets::hide(&f.app.db, &t).unwrap();
        f.ch('f');
        f.select(Fixture::anode(id));
        launcher.conversation = Ok(false);
        assert!(
            f.r(&mut launcher),
            "r works on the agent of a hidden ticket"
        );
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some("O ticket NS-2 está oculto. Restaure-o (o) para abrir um agente.")
        );
    }

    #[test]
    fn the_agent_of_a_hidden_ticket_is_resumed() {
        let (mut f, mut launcher, id) = stopped_agent();
        let ticket = owner_ticket(f.app.agent_record(id).unwrap().owner);
        let t = f.app.db.get_ticket(ticket).unwrap().unwrap();
        tickets::hide(&f.app.db, &t).unwrap();
        f.ch('f');
        f.select(Fixture::anode(id));
        assert!(f.r(&mut launcher));
        assert_eq!(f.state_of(id), "active");
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    #[test]
    fn an_agent_active_in_another_nick_is_refused_without_the_check() {
        let (mut f, _) = with_agents();
        let id = f.foreign_agent("NS-1", "outro-1");
        let lock = f.agents_dir().join("outro-1.lock");
        let mut child = agents::test_support::hold_lock(&lock);
        let mut launcher = FakeLauncher::new(false);
        assert!(!f.r(&mut launcher), "refused at the key");
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Review · NS-1 está ativo em outro nick e não pode ser retomado aqui."
            )
        );
        assert!(launcher.checks.is_empty(), "no check");
        assert_eq!(f.state_of(id), "active");
        // `o` refuses it too.
        f.ch('o');
        assert_eq!(f.status(), Some("Um agente ativo não pode ser arquivado."));
        assert_eq!(f.state_of(id), "active");
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn an_active_agent_whose_lock_is_free_is_resumed() {
        let (mut f, _) = with_agents();
        let id = f.foreign_agent("NS-1", "outro-1");
        let mut launcher = FakeLauncher::new(false);
        assert!(f.r(&mut launcher));
        assert_eq!(
            launcher.resumes,
            [(Stage::Review, Some("NS-1".to_string()), "NS-1".to_string())]
        );
        assert_eq!(f.state_of(id), "active");
        assert!(f.app.agent(id).is_some());
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    #[test]
    fn a_resume_after_the_id_changed_tells_the_agent_the_new_folder() {
        let (mut f, mut launcher, id) = stopped_agent();
        let ticket = owner_ticket(f.app.agent_record(id).unwrap().owner);
        let t = f.app.db.get_ticket(ticket).unwrap().unwrap();
        let p = f.app.selected_project().unwrap().path.clone();
        tickets::edit_id(&f.app.db, &p, &t, "NS-9").unwrap();
        f.app.refresh_tree();
        assert!(f.r(&mut launcher));
        assert_eq!(
            launcher.resumes,
            [(
                Stage::TechLeader,
                Some("NS-2".to_string()),
                "NS-9".to_string()
            )]
        );
        assert_eq!(launcher.spawns[1].2, TL_NAME, "the name does not change");
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 foi retomado. Ele foi avisado de que a \
                 pasta agora é .nick/docs/NS-9/."
            )
        );
    }

    #[test]
    fn an_agent_of_before_the_ns39_takes_its_key_from_the_name() {
        let (mut f, mut launcher, id) = stopped_agent();
        f.app
            .db
            .connection()
            .execute("UPDATE agents SET opened_key = NULL WHERE id = ?1", [id])
            .unwrap();
        f.app.refresh_tree();
        assert!(f.r(&mut launcher));
        assert_eq!(
            launcher.resumes,
            [(
                Stage::TechLeader,
                Some("NS-2".to_string()),
                "NS-2".to_string()
            )]
        );
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi retomado.")
        );
    }

    #[test]
    fn a_failing_spawn_on_resume_stops_the_agent_again_and_releases_the_lock() {
        let (mut f, mut launcher, id) = stopped_agent();
        launcher.spawn = Err(SpawnError::Pty("sem pty".into()));
        assert!(f.r(&mut launcher));
        assert_eq!(f.status(), Some("Não consegui abrir o agente: sem pty."));
        assert_eq!(f.state_of(id), "stopped");
        assert!(f.app.agent(id).is_none());
        let session = f.session_of(id);
        assert!(!f.agents_dir().join(format!("{session}.lock")).exists());
    }

    /// NS-81, C3: the same in a resume.
    #[test]
    fn a_resume_the_launcher_refuses_shows_the_alert_and_stops_the_agent_again() {
        let (mut f, mut launcher, id) = stopped_agent();
        launcher.spawn = Err(SpawnError::Refused("Erro: o ID mudou.".into()));
        assert!(f.r(&mut launcher));
        assert_eq!(f.alert(), "Nada foi aberto.\n\nErro: o ID mudou.");
        assert_eq!(f.state_of(id), "stopped");
        assert!(f.app.agent(id).is_none());
        let session = f.session_of(id);
        assert!(!f.agents_dir().join(format!("{session}.lock")).exists());
    }

    #[test]
    fn r_on_an_archived_agent_and_on_an_unavailable_project_says_why() {
        let (mut f, mut launcher, id) = stopped_agent();
        f.ch('o');
        f.ch('s');
        assert_eq!(f.state_of(id), "archived");
        f.ch('f');
        f.select(Fixture::anode(id));
        assert!(!f.r(&mut launcher));
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 está arquivado. Desarquive (o) antes de retomar."
            )
        );
        f.ch('o');
        assert_eq!(f.state_of(id), "stopped");
        let p = f.app.selected_project().unwrap().path.clone();
        fs::remove_file(projects::config_file(&p)).unwrap();
        assert!(!f.r(&mut launcher));
        assert_eq!(
            f.status(),
            Some(
                "Projeto indisponível: [indisponível: sem .nick/nick.conf]. O agente só abre com \
                 a pasta e o .nick/nick.conf no lugar."
            )
        );
        assert_eq!(launcher.checks.len(), 1, "no check");
    }

    #[test]
    fn o_archives_a_stopped_agent_asking_and_the_selection_goes_to_the_sibling() {
        let (mut f, mut launcher, first) = stopped_agent();
        // A second agent of the same ticket, ended too.
        f.on_ticket();
        f.open_kind(StageType::TechLeader, &mut launcher);
        let second = launcher.ids[1];
        f.app.agent_ended(second, 0);
        f.select(Fixture::anode(first));
        assert_eq!(f.ch('o'), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmArchive {
                agent: f.app.agent_record(first).unwrap().clone()
            })
        );
        f.ch('n');
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.state_of(first), "stopped", "any other key cancels");
        f.ch('o');
        f.ch('s');
        assert_eq!(f.state_of(first), "archived");
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 foi arquivado.")
        );
        assert_eq!(f.app.selected, Fixture::anode(second), "the next sibling");
        assert!(!f.rows().contains(&Fixture::anode(first)));
        // With `f`, the archived one is back on the tree; `o` unarchives it without asking.
        f.ch('f');
        assert!(f.rows().contains(&Fixture::anode(first)));
        f.select(Fixture::anode(first));
        assert_eq!(f.ch('o'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.state_of(first), "stopped");
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 voltou para parado.")
        );
    }

    #[test]
    fn o_on_a_live_agent_is_refused() {
        let (mut f, _launcher) = running();
        let id = f.app.agents()[0].id;
        f.shortcut();
        assert_eq!(f.app.selected, Fixture::anode(id));
        assert_eq!(f.ch('o'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some("Um agente ativo não pode ser arquivado."));
        assert_eq!(f.state_of(id), "active");
    }

    #[test]
    fn enter_on_a_stopped_or_an_archived_agent_says_which_key() {
        let (mut f, _launcher, id) = stopped_agent();
        for open in [KeyCode::Enter, KeyCode::Right] {
            f.key(open);
            assert_eq!(
                f.status(),
                Some("O agente proj · Tech Leader · NS-2 está parado. Pressione r para retomar.")
            );
        }
        f.ch('o');
        f.ch('s');
        f.ch('f');
        f.select(Fixture::anode(id));
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 está arquivado. Pressione o para desarquivar."
            )
        );
        assert_eq!(f.app.focus, Focus::List);
    }

    /// Opening the nick resumes nothing: the stopped agents stay stopped, and nothing reaches a
    /// launcher (the App runs none by itself: only `Action::CheckResume` does, from `r`).
    #[test]
    fn opening_the_app_with_stopped_agents_resumes_none() {
        let (f, _launcher, id) = stopped_agent();
        let agents_dir = f.agents_dir();
        // The nick closes (its App goes) and opens again on the same database.
        let Fixture { _tmp, root, app } = f;
        drop(app);
        let db = Db::open(&root.join("nick.db")).unwrap();
        assert_eq!(agents::cleanup(&db, &agents_dir), Ok(0));
        let mut app = App::new(db, None, None).with_agents(agents_dir);
        assert!(app.agents().is_empty());
        // Every node of the tree, opened and walked: no action asks for a launch.
        for _ in 0..12 {
            for code in [KeyCode::Enter, KeyCode::Down] {
                let action = app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
                assert_eq!(action, Action::None);
            }
        }
        assert!(app.agents().is_empty());
        assert_eq!(app.db.get_agent(id).unwrap().unwrap().state, "stopped");
    }

    /// Review of the NS-39, point 2: the node still says stopped (the tree was read before),
    /// but another nick resumed it meanwhile: `r` reads the row again and refuses before the
    /// check.
    #[test]
    fn r_reads_the_row_again_and_refuses_one_another_nick_resumed_meanwhile() {
        let (mut f, mut launcher, id) = stopped_agent();
        assert_eq!(
            f.app.agent_record(id).unwrap().state,
            "stopped",
            "the tree of before"
        );
        f.app
            .db
            .connection()
            .execute("UPDATE agents SET state = 'active' WHERE id = ?1", [id])
            .unwrap();
        let session = f.session_of(id);
        let mut child =
            agents::test_support::hold_lock(&f.agents_dir().join(format!("{session}.lock")));
        assert!(!f.r(&mut launcher), "refused at the key");
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 está ativo em outro nick e não pode ser \
                 retomado aqui."
            )
        );
        assert_eq!(launcher.checks.len(), 1, "no check of the resume");
        assert_eq!(f.state_of(id), "active");
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// Review of the NS-39, point 4: a resume refused in the loop (the row changed after the
    /// key) reads the tree again, so the node shows the state the bar talks about.
    #[test]
    fn a_resume_refused_in_the_loop_reads_the_tree_again() {
        let (mut f, mut launcher, id) = stopped_agent();
        let p = f.app.selected_project().unwrap().path.clone();
        let agent = f.app.agent_record(id).unwrap().clone();
        f.app.db.archive_agent(id).unwrap();
        f.app
            .check_resume(&p, &agent, ResumeJail::AsConfig, &mut launcher);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 está arquivado. Desarquive (o) antes de retomar."
            )
        );
        assert_eq!(
            f.app.agent_record(id).unwrap().state,
            "archived",
            "read again"
        );
        assert!(
            !f.rows().contains(&Fixture::anode(id)),
            "out of the tree without f"
        );
    }

    /// Review of the NS-39, point 6: a state this nick does not know is not offered as
    /// stopped: `r` and `o` say so, and nothing is run.
    #[test]
    fn an_agent_in_an_unknown_state_is_neither_resumed_nor_archived() {
        let (mut f, mut launcher, id) = stopped_agent();
        f.app
            .db
            .connection()
            .execute("UPDATE agents SET state = 'futuro' WHERE id = ?1", [id])
            .unwrap();
        f.app.refresh_tree();
        let message = "O agente proj · Tech Leader · NS-2 está num estado que este nick não conhece (futuro).";
        assert!(!f.r(&mut launcher));
        assert_eq!(f.status(), Some(message));
        assert_eq!(launcher.checks.len(), 1, "no check");
        assert_eq!(f.ch('o'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some(message));
        assert_eq!(f.state_of(id), "futuro");
    }

    // ---- the epics (NS-40) ----

    impl Fixture {
        /// Creates an epic by the dialog on the node of the project of the selection: `n`, the
        /// title, Tab, the ID, Enter.
        fn new_epic(&mut self, title: &str, jira: &str) -> Action {
            self.on_project();
            self.ch('n');
            self.type_text(title);
            self.key(KeyCode::Tab);
            self.type_text(jira);
            self.key(KeyCode::Enter)
        }

        /// The epic `key` of the selected project.
        fn epic_of(&self, key: &str) -> Epic {
            let project = self.app.selected_project().expect("a project").id;
            self.app
                .project_epics(project)
                .iter()
                .find(|e| e.key == key)
                .cloned()
                .unwrap_or_else(|| panic!("no epic {key}"))
        }

        fn epic_node(&self, key: &str) -> NodeId {
            NodeId::Epic(self.epic_of(key).id)
        }

        fn ticket_of(&self, key: &str) -> Ticket {
            self.app
                .tickets
                .values()
                .flatten()
                .find(|t| t.key == key)
                .cloned()
                .unwrap_or_else(|| panic!("no ticket {key}"))
        }
    }

    /// `proj` with the tickets NS-1 and NS-2, the agents on (`with_agents`) and the epic EPIC-1
    /// selected.
    fn with_epic() -> (Fixture, PathBuf) {
        let (mut f, p) = with_agents();
        assert_eq!(f.new_epic("Plano longo", "EPIC-1"), Action::None);
        (f, p)
    }

    #[test]
    fn n_on_the_project_creates_an_epic_and_selects_it() {
        let (mut f, _) = with_tickets("proj");
        f.ch('n');
        assert_eq!(
            f.app.dialog,
            Some(Dialog::NewTicket {
                project_id: f.pid("proj"),
                item: NewItem::Epic,
                title: String::new(),
                jira_id: String::new(),
                focus: TicketField::Title,
            })
        );
        // Esc writes nothing.
        f.key(KeyCode::Esc);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.project_epics(f.pid("proj")), []);
        // The refusals keep the dialog open.
        f.ch('n');
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Informe o título do épico."));
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::NewTicket {
                item: NewItem::Epic,
                ..
            })
        ));
        f.key(KeyCode::Esc);
        f.new_ticket("t", "NS-1");
        assert_eq!(f.new_epic("e", "NS-1"), Action::None);
        assert_eq!(
            f.status(),
            Some("Já existe um ticket com o ID NS-1 neste projeto.")
        );
        assert!(f.app.dialog.is_some());
        f.key(KeyCode::Esc);
        assert_eq!(f.new_epic("Migrar", "EPIC-1"), Action::None);
        assert_eq!(f.status(), Some("Épico criado: EPIC-1 — Migrar."));
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.selected, f.epic_node("EPIC-1"));
        // The epics before the tickets without epic.
        let at = |id: NodeId| f.rows().iter().position(|r| *r == id).unwrap();
        assert!(at(f.epic_node("EPIC-1")) < at(f.tnode("NS-1")));
        // A provisional one.
        f.new_epic("Sem ID", "");
        let message = f.status().unwrap().to_string();
        assert!(
            message.starts_with("Épico criado com o ID provisório "),
            "{message}"
        );
    }

    #[test]
    fn a_on_the_epic_creates_a_ticket_in_it_and_selects_it_with_the_branch_open() {
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        f.ch('a');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::NewTicket { item: NewItem::Ticket { epic_id: Some(id) }, .. }) if id == epic.id
        ));
        f.type_text("Dentro");
        f.key(KeyCode::Tab);
        f.type_text("NS-5");
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.status(), Some("Ticket criado: NS-5 — Dentro."));
        let ticket = f.ticket_of("NS-5");
        assert_eq!(ticket.epic_id, Some(epic.id));
        assert_eq!(f.app.selected, NodeId::Ticket(ticket.id));
        assert!(f.app.tree.is_open(NodeId::Epic(epic.id)));
        let depth = f
            .app
            .visible()
            .iter()
            .find(|r| r.id == f.app.selected)
            .unwrap()
            .depth;
        assert_eq!(depth, 3, "under the epic");
        // In a hidden epic, refused.
        f.app.select(NodeId::Epic(epic.id));
        epics::hide(&f.app.db, &epic).unwrap();
        f.ch('f');
        f.app.refresh_tree();
        f.app.select(NodeId::Epic(epic.id));
        f.ch('a');
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some("O épico EPIC-1 está oculto. Restaure-o (o) para criar um ticket.")
        );
    }

    #[test]
    fn e_and_i_on_the_epic_with_their_refusals() {
        let (mut f, p) = with_epic();
        let node = f.epic_node("EPIC-1");
        f.ch('e');
        assert!(matches!(f.app.dialog, Some(Dialog::EditEpicTitle { .. })));
        for _ in 0.."Plano longo".len() {
            f.key(KeyCode::Backspace);
        }
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Informe o título do épico."));
        f.type_text("Novo");
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Título atualizado: EPIC-1."));
        assert_eq!(f.epic_of("EPIC-1").title, "Novo");
        // `i`: the ID of a ticket is refused; then a new one renames the folder.
        f.app.select(node);
        f.ch('i');
        let erase = |f: &mut Fixture| {
            for _ in 0..10 {
                f.key(KeyCode::Backspace);
            }
        };
        erase(&mut f);
        f.type_text("NS-1");
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some("Já existe um ticket com o ID NS-1 neste projeto.")
        );
        assert!(matches!(f.app.dialog, Some(Dialog::EditEpicId { .. })));
        erase(&mut f);
        f.type_text("EPIC-2");
        fs::create_dir_all(p.join(".nick/docs/EPIC-1")).unwrap();
        f.key(KeyCode::Enter);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmEditEpicId { moves: true, .. })
        ));
        f.ch('s');
        assert_eq!(
            f.status(),
            Some(
                "ID atualizado: EPIC-1 → EPIC-2. A pasta .nick/docs/EPIC-1/ virou .nick/docs/EPIC-2/."
            )
        );
        assert!(p.join(".nick/docs/EPIC-2").is_dir());
        // A ticket with the ID of the epic (the other way).
        f.app.select(f.tnode("NS-1"));
        f.ch('i');
        erase(&mut f);
        f.type_text("EPIC-2");
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some("Já existe um épico com o ID EPIC-2 neste projeto.")
        );
        f.key(KeyCode::Esc);
        // The project unavailable: `i` refused at the key.
        f.app.select(f.epic_node("EPIC-2"));
        fs::remove_file(p.join(".nick/nick.conf")).unwrap();
        f.ch('i');
        assert_eq!(f.app.dialog, None);
        assert!(
            f.status().unwrap().starts_with("Projeto indisponível: "),
            "{:?}",
            f.status()
        );
    }

    #[test]
    fn i_on_the_epic_is_refused_with_an_active_agent_of_the_epic() {
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        let dir = f.agents_dir();
        let _agent = agents::open(
            &f.app.db,
            &dir,
            Owner::Epic(epic.id),
            Stage::Po,
            agents::Engine::Claude,
            "s-other",
            "n",
            "EPIC-1",
            None,
            &crate::variants::Choice::Outside,
        )
        .unwrap();
        f.app.select(NodeId::Epic(epic.id));
        f.ch('i');
        f.key(KeyCode::Backspace);
        f.type_text("9");
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some(
                "O épico EPIC-1 tem agente ativo. Encerre os agentes dele antes de editar o ID: o \
                 prompt deles cita a pasta .nick/docs/EPIC-1/."
            )
        );
    }

    #[test]
    fn o_on_the_epic_asks_hides_the_branch_and_restores_it() {
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        f.ch('a');
        f.type_text("Dentro");
        f.key(KeyCode::Tab);
        f.type_text("NS-5");
        f.key(KeyCode::Enter);
        f.app.select(NodeId::Epic(epic.id));
        f.ch('o');
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmHideEpic {
                epic: f.app.db.get_epic(epic.id).unwrap().unwrap(),
                tickets: 1
            })
        );
        f.ch('n');
        assert!(
            f.app
                .db
                .get_epic(epic.id)
                .unwrap()
                .unwrap()
                .hidden_at
                .is_none(),
            "only s"
        );
        f.ch('o');
        f.ch('s');
        assert_eq!(
            f.status(),
            Some(
                "Épico ocultado: EPIC-1. O ramo inteiro continua no banco e pode ser restaurado \
                 (f mostra os ocultos)."
            )
        );
        assert!(!f.rows().contains(&NodeId::Epic(epic.id)));
        assert!(
            !f.rows().contains(&f.tnode("NS-5")),
            "its tickets go with it"
        );
        assert_eq!(
            f.app.selected,
            f.tnode("NS-2"),
            "the next sibling (NS-64: NS-2 before NS-1)"
        );
        assert!(
            f.ticket_of("NS-5").hidden_at.is_none(),
            "the ticket is not hidden"
        );
        // `f` shows it, and `o` restores it at once.
        f.ch('f');
        f.app.select(NodeId::Epic(epic.id));
        f.ch('o');
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some("Épico restaurado: EPIC-1."));
        f.ch('f');
        assert!(f.rows().contains(&NodeId::Epic(epic.id)));
    }

    #[test]
    fn o_on_the_epic_with_active_agents_is_refused_with_the_count_and_no_dialog() {
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        let ticket = f.ticket_of("NS-1");
        epics::move_ticket(&f.app.db, &ticket, Some(&epic)).unwrap();
        let dir = f.agents_dir();
        let _a = agents::open(
            &f.app.db,
            &dir,
            Owner::Ticket(ticket.id),
            Stage::Po,
            agents::Engine::Claude,
            "s-a",
            "n",
            "NS-1",
            None,
            &crate::variants::Choice::Outside,
        )
        .unwrap();
        let _b = agents::open(
            &f.app.db,
            &dir,
            Owner::Epic(epic.id),
            Stage::Po,
            agents::Engine::Claude,
            "s-b",
            "n",
            "EPIC-1",
            None,
            &crate::variants::Choice::Outside,
        )
        .unwrap();
        f.app.refresh_tree();
        f.app.select(NodeId::Epic(epic.id));
        f.ch('o');
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                "O épico EPIC-1 tem 2 agentes ativos (no épico ou nos tickets dele). Encerre-os \
                 antes de ocultar."
            )
        );
    }

    #[test]
    fn g_on_the_epic_offers_only_po_and_tech_leader_and_opens_an_epic_agent() {
        let (mut f, p) = with_epic();
        let epic = f.epic_of("EPIC-1");
        for (jira, sentry, count) in [(false, false, 4), (true, true, 7)] {
            let mut launcher = FakeLauncher::new(true);
            if let Ok(check) = launcher.check.as_mut() {
                check.jira = jira;
                check.sentry = sentry;
            }
            f.app.select(NodeId::Epic(epic.id));
            f.g(&mut launcher);
            let (types, _) = f.menu();
            assert!(matches!(f.app.dialog, Some(Dialog::ChooseRole { .. })));
            assert_eq!(stages::roles(&types), [Stage::Po, Stage::TechLeader]);
            assert_eq!(types, StageType::epic_menu(jira, sentry));
            assert_eq!(types.len(), count);
            assert!(
                types
                    .iter()
                    .all(|t| matches!(t.stage(), Stage::Po | Stage::TechLeader))
            );
            f.key(KeyCode::Esc);
        }
        let mut launcher = FakeLauncher::new(true);
        f.app.select(NodeId::Epic(epic.id));
        f.g(&mut launcher);
        f.pick(StageType::TechLeader);
        assert_eq!(
            f.form().1[0],
            "EPIC-1",
            "the form of the TL with the ID of the epic"
        );
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        assert_eq!(launcher.renders.len(), 0);
        f.app.render_prompt(&mut launcher);
        assert_eq!(
            launcher.renders[0].1.answers[0],
            ("--jira-id", "EPIC-1".to_string())
        );
        let Action::OpenAgent {
            variant,
            suggestion,
            project,
            holder,
            kind,
            engine: _,
            log,
            precheck,
            checks,
        } = f.ch('s')
        else {
            panic!("no OpenAgent");
        };
        assert_eq!(project, p);
        assert_eq!(holder, Holder::from(&epic));
        f.app.open_agent(
            &project,
            &holder,
            Opening::Prompt {
                variant: &variant,
                suggestion: suggestion.as_ref(),
                kind,
                engine: crate::agents::Engine::Claude,
                log: &log,
                checks,
            },
            precheck,
            &mut launcher,
        );
        let id = launcher.ids[0];
        let row = f.app.db.get_agent(id).unwrap().unwrap();
        assert_eq!(row.owner, Owner::Epic(epic.id));
        assert_eq!(row.name, "proj · Tech Leader · EPIC-1");
        assert_eq!(row.opened_key.as_deref(), Some("EPIC-1"));
        assert_eq!(launcher.spawns[0].2, "proj · Tech Leader · EPIC-1");
        assert_eq!(f.app.selected, NodeId::Agent(id));
        assert_eq!(f.app.focus, Focus::Terminal);
        let at = |id: NodeId| f.app.visible().iter().find(|r| r.id == id).unwrap().depth;
        assert_eq!(at(NodeId::Agent(id)), 3, "under the epic");
        assert_eq!(f.app.agents[0].owner, Owner::Epic(epic.id));
    }

    /// NS-63, D3: the title of the header of an agent is the one of its ticket or epic as the
    /// tree has it now (renamed, the new one), and None when the tree does not have its owner.
    #[test]
    fn the_title_of_an_agent_is_the_one_of_its_ticket_or_epic_now() {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(true);
        let epic = f.epic_of("EPIC-1");
        f.app.select(NodeId::Epic(epic.id));
        f.open_kind(StageType::TechLeader, &mut launcher);
        let ticket = f.ticket_of("NS-1");
        f.app.select(NodeId::Ticket(ticket.id));
        f.open_kind(StageType::Development, &mut launcher);
        let of = |f: &Fixture, owner: Owner| {
            let agent = f.app.agents.iter().find(|a| a.owner == owner).unwrap();
            f.app.agent_title(agent).map(str::to_string)
        };
        assert_eq!(of(&f, Owner::Epic(epic.id)).as_deref(), Some("Plano longo"));
        assert_eq!(
            of(&f, Owner::Ticket(ticket.id)).as_deref(),
            Some("Primeiro")
        );
        tickets::rename(&f.app.db, &ticket, "Primeiro renomeado").unwrap();
        epics::rename(&f.app.db, &epic, "Plano renomeado").unwrap();
        f.app.refresh_tree();
        assert_eq!(
            of(&f, Owner::Ticket(ticket.id)).as_deref(),
            Some("Primeiro renomeado")
        );
        assert_eq!(
            of(&f, Owner::Epic(epic.id)).as_deref(),
            Some("Plano renomeado")
        );
        // The owner not in the tree: no title.
        f.app.tickets.clear();
        f.app.epics.clear();
        assert_eq!(of(&f, Owner::Ticket(ticket.id)), None);
        assert_eq!(of(&f, Owner::Epic(epic.id)), None);
    }

    #[test]
    fn g_on_a_hidden_epic_and_on_a_ticket_of_one_is_refused() {
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        let ticket = f.ticket_of("NS-1");
        epics::move_ticket(&f.app.db, &ticket, Some(&epic)).unwrap();
        epics::hide(&f.app.db, &epic).unwrap();
        f.ch('f');
        f.app.refresh_tree();
        let message = "O épico EPIC-1 está oculto. Restaure-o (o) para abrir um agente.";
        f.app.select(NodeId::Epic(epic.id));
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(f.status(), Some(message));
        f.app.select(NodeId::Ticket(ticket.id));
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(f.status(), Some(message));
        // Another nick hid the epic after this one read the tree: `g` reads it again.
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        epics::hide(&f.app.db, &epic).unwrap();
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(f.status(), Some(message));
    }

    #[test]
    fn p_on_a_ticket_moves_it_with_the_list_and_touches_no_file() {
        let (mut f, p) = with_epic();
        f.new_epic("Outro", "EPIC-2");
        f.new_epic("Escondido", "EPIC-3");
        let hidden = f.epic_of("EPIC-3");
        epics::hide(&f.app.db, &hidden).unwrap();
        f.app.refresh_tree();
        fs::create_dir_all(p.join(".nick/docs/NS-1")).unwrap();
        fs::create_dir_all(p.join(".nick/docs/EPIC-1")).unwrap();
        let before = crate::projects::snapshot::snapshot(&p);
        f.app.select(f.tnode("NS-1"));
        f.ch('p');
        let Some(Dialog::MoveTicket { choices, index, .. }) = f.app.dialog.clone() else {
            panic!("no list: {:?}", f.app.dialog);
        };
        let keys: Vec<Option<String>> = choices
            .iter()
            .map(|c| c.as_ref().map(|e| e.key.clone()))
            .collect();
        assert_eq!(
            keys,
            [None, Some("EPIC-1".into()), Some("EPIC-2".into())],
            "Sem épico first, then the visible epics"
        );
        assert_eq!(index, 0, "the current place");
        // Enter on the current place: refused, the list stays.
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("O ticket NS-1 já está aí."));
        assert!(f.app.dialog.is_some());
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some("Ticket NS-1 movido para o épico EPIC-1."));
        assert_eq!(f.ticket_of("NS-1").epic_id, Some(f.epic_of("EPIC-1").id));
        assert_eq!(f.app.selected, f.tnode("NS-1"), "it stays selected");
        // Now in EPIC-1: the list starts there; out of the epic.
        f.ch('p');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::MoveTicket { index: 1, .. })
        ));
        f.key(KeyCode::Up);
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Ticket NS-1 tirado do épico EPIC-1."));
        assert_eq!(
            crate::projects::snapshot::snapshot(&p),
            before,
            "no file touched"
        );
    }

    #[test]
    fn p_without_epics_says_how_to_create_one() {
        let (mut f, _) = with_agents();
        f.app.select(f.tnode("NS-1"));
        f.ch('p');
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some("O projeto não tem épicos. Crie um com n no nó do projeto.")
        );
    }

    // ---- NS-87: availability of agent engines ----

    /// The deps with claude missing (the rest present).
    fn no_claude() -> Deps {
        Deps {
            claude: false,
            ..Deps::default()
        }
    }

    #[test]
    fn new_agents_require_a_usable_engine() {
        for epic in [false, true] {
            let (mut f, _) = if epic { with_epic() } else { with_agents() };
            f.app.deps = Deps {
                codex: false,
                ..no_claude()
            };
            let mut launcher = FakeLauncher::new(false);
            if !epic {
                f.on_ticket();
            }
            match f.ch('g') {
                Action::CheckAgent { project, holder } => {
                    assert_eq!(matches!(holder.owner, Owner::Epic(_)), epic);
                    f.app.check_agent(&project, &holder, &mut launcher);
                }
                other => panic!("no CheckAgent: {other:?}"),
            }
            assert_eq!(
                f.status(),
                Some(
                    "Não dá para abrir agentes: nenhum motor foi encontrado no PATH. Instale o Claude ou o Codex e abra o nick de novo."
                )
            );
            assert_eq!(f.app.dialog, None, "epic: {epic}");
            assert!(launcher.checks.is_empty(), "epic: {epic}");
            assert!(launcher.renders.is_empty() && launcher.spawns.is_empty());
            f.app.deps = no_claude();
            f.app.engines.chosen = Some(vec![Engine::Claude]);
            let Action::CheckAgent { project, holder } = f.ch('g') else {
                panic!()
            };
            f.app.check_agent(&project, &holder, &mut launcher);
            assert!(launcher.checks.is_empty());
            assert_eq!(
                f.status(),
                Some(
                    "Não dá para abrir agentes: o claude não está no PATH, e o Codex está desativado nas Configurações."
                )
            );
            f.app.engines.chosen = None;
            f.app.status = None;
            match f.ch('g') {
                Action::CheckAgent { project, holder } => {
                    f.app.check_agent(&project, &holder, &mut launcher);
                }
                other => panic!("no CheckAgent: {other:?}"),
            }
            assert_eq!(launcher.checks.len(), 1, "epic: {epic}");
            assert!(matches!(f.app.dialog, Some(Dialog::ChooseRole { .. })));
            f.choose_type_for_agent(StageType::TechLeader);
            for code in [KeyCode::Down, KeyCode::Up] {
                f.key(code);
                assert_eq!(f.engine_step().1, 0);
            }
            f.key(KeyCode::Enter);
            assert!(matches!(
                f.app.dialog,
                Some(Dialog::ChooseSession {
                    engine: Engine::Codex,
                    ..
                })
            ));
        }
    }

    /// `r` without claude, of an agent of a ticket and of an epic: the refusal and no call to the
    /// launcher (neither the check nor the conversation); with claude, the resume of today.
    #[test]
    fn without_claude_a_resume_is_refused_before_the_launcher() {
        for epic in [false, true] {
            let (mut f, mut launcher, id) = if epic {
                stopped_epic_agent()
            } else {
                stopped_agent()
            };
            f.app.engines.chosen = Some(vec![Engine::Codex]);
            let checks = launcher.checks.len();
            f.app.deps = no_claude();
            assert!(f.r(&mut launcher), "epic: {epic}");
            assert_eq!(
                f.status(),
                Some(crate::claude::MISSING_MESSAGE),
                "epic: {epic}"
            );
            assert_eq!(launcher.checks.len(), checks, "epic: {epic}");
            assert!(launcher.conversations.is_empty(), "epic: {epic}");
            assert!(launcher.resumes.is_empty(), "epic: {epic}");
            assert_eq!(f.state_of(id), "stopped");
            f.app.deps = Deps::default();
            f.select(NodeId::Agent(id));
            assert!(f.r(&mut launcher));
            assert_eq!(launcher.resumes.len(), 1, "epic: {epic}");
            assert_eq!(f.state_of(id), "active");
        }
    }

    /// An agent of the epic EPIC-1 (Tech Leader), opened and ended: stopped, its node selected.
    fn stopped_epic_agent() -> (Fixture, FakeLauncher, i64) {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(true);
        f.open_kind(StageType::TechLeader, &mut launcher);
        let id = launcher.ids[0];
        f.app.agent_ended(id, 0);
        assert_eq!(f.app.selected, NodeId::Agent(id));
        f.app.status = None;
        (f, launcher, id)
    }

    #[test]
    fn an_epic_agent_is_stopped_resumed_with_its_epic_and_archived() {
        let (mut f, mut launcher, id) = stopped_epic_agent();
        assert_eq!(f.state_of(id), "stopped");
        assert!(f.r(&mut launcher));
        assert_eq!(f.state_of(id), "active");
        assert_eq!(
            launcher.resumes,
            [(
                Stage::TechLeader,
                Some("EPIC-1".to_string()),
                "EPIC-1".to_string()
            )]
        );
        assert_eq!(launcher.resume_epics, [true], "--epic-id, not --ticket-id");
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · EPIC-1 foi retomado.")
        );
        assert_eq!(f.app.focus, Focus::Terminal);
        // `x` ends it again, and `o` archives it.
        f.shortcut();
        assert_eq!(f.ch('x'), Action::None);
        assert_eq!(f.ch('s'), Action::EndAgent(id));
        f.app.agent_ended_by_operator(id);
        assert_eq!(f.state_of(id), "stopped");
        f.ch('o');
        f.ch('s');
        assert_eq!(f.state_of(id), "archived");
    }

    #[test]
    fn lost_conversation_uses_only_active_engines_for_a_new_agent() {
        for installed in [true, false] {
            let (mut f, mut launcher, _) = stopped_epic_agent();
            f.app.engines.chosen = Some(vec![Engine::Codex]);
            f.app.deps.codex = installed;
            launcher.conversation = Ok(false);
            f.r(&mut launcher);
            f.ch('n');
            if installed {
                f.choose_type_for_agent(StageType::TechLeader);
                f.key(KeyCode::Enter);
                assert!(matches!(
                    f.app.dialog,
                    Some(Dialog::ChooseSession {
                        engine: Engine::Codex,
                        ..
                    })
                ));
            } else {
                assert!(f.app.dialog.is_none());
                assert_eq!(
                    f.status(),
                    Some(
                        "Não dá para abrir agentes: o codex não está no PATH, e o Claude está desativado nas Configurações."
                    )
                );
            }
        }
    }

    #[test]
    fn preferred_engine_without_suggestion_or_previous_dev() {
        for kind in [
            StageType::PoDiscussion,
            StageType::TechLeader,
            StageType::Review,
        ] {
            let (mut f, _) = with_agents();
            f.app.engines.preferred = Some(Engine::Codex);
            f.g(&mut FakeLauncher::new(false));
            f.choose_type_for_agent(kind);
            assert_eq!(f.engine_step().1, 1);
            if kind == StageType::Review {
                assert!(matches!(
                    f.app.dialog,
                    Some(Dialog::ChooseEngine {
                        suggestion: Some(Suggestion {
                            engine: Engine::Codex,
                            reason: suggestion::Reason::NoDev
                        }),
                        ..
                    })
                ));
            }
        }
    }

    #[test]
    fn lost_epic_po_offers_the_epic_plan() {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(true);
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        f.app.agent_ended(launcher.ids[0], 0);
        launcher.conversation = Ok(false);
        f.r(&mut launcher);
        f.ch('n');
        assert!(f.menu().0.contains(&StageType::PoEpicPlan));
    }

    #[test]
    fn epic_plan_focus_and_pasted_path() {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::PoEpicPlan);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.form().2, 1);
        assert_eq!(f.app.status.as_deref(), Some(stages::ANY_OF_MESSAGE));
        assert_eq!(f.key(KeyCode::Enter), Action::EditDescription);
        f.app
            .edit_description(&mut FakeEditor::new(vec![EditorOutcome::Empty]));
        assert_eq!(f.app.status, None);
        assert_eq!(f.form().2, 2);
        f.app.handle_paste("fonte.md");
        assert_eq!(f.form().1[2], "fonte.md");
        assert!(!f.plan_missing());
        assert_eq!(f.key(KeyCode::Enter), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(
            launcher.renders[0].1.answers,
            [
                ("--jira-id", "EPIC-1".into()),
                ("--plan-path", "fonte.md".into())
            ]
        );
    }

    #[test]
    fn the_lost_conversation_of_an_epic_agent_offers_only_the_types_of_its_stage() {
        let (mut f, mut launcher, _) = stopped_epic_agent();
        launcher.conversation = Ok(false);
        if let Ok(check) = launcher.check.as_mut() {
            check.jira = true;
        }
        f.r(&mut launcher);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConversationLost { .. })
        ));
        f.ch('n');
        let (types, _) = f.menu();
        assert_eq!(types, [StageType::TechLeader, StageType::TechLeaderJira]);
    }

    #[test]
    fn a_resume_after_the_id_of_the_epic_changed_tells_the_new_folder() {
        let (mut f, mut launcher, id) = stopped_epic_agent();
        let epic = f.app.db.list_epics(f.pid("proj"), true).unwrap()[0].clone();
        let p = f.root.join("proj");
        epics::edit_id(&f.app.db, &p, &epic, "EPIC-9").unwrap();
        f.app.refresh_tree();
        f.app.select(NodeId::Agent(id));
        assert!(f.r(&mut launcher));
        assert_eq!(
            launcher.resumes,
            [(
                Stage::TechLeader,
                Some("EPIC-1".to_string()),
                "EPIC-9".to_string()
            )]
        );
        assert_eq!(launcher.resume_epics, [true]);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · EPIC-1 foi retomado. Ele foi avisado de que a pasta \
                 agora é .nick/docs/EPIC-9/."
            )
        );
    }

    #[test]
    fn the_removal_of_a_project_counts_its_epics_and_their_agents() {
        let (mut f, _) = with_epic();
        let (mut launcher, epic) = (FakeLauncher::new(true), f.epic_of("EPIC-1"));
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        let id = launcher.ids[0];
        f.app.agent_ended(id, 0);
        f.app.select(NodeId::Project(epic.project_id));
        f.ch('r');
        assert!(
            matches!(
                f.app.dialog,
                Some(Dialog::ConfirmRemove {
                    epics: 1,
                    agents: 1,
                    tickets: 2,
                    ..
                })
            ),
            "{:?}",
            f.app.dialog
        );
        // Without epics: 0, and the text of before (ui.rs).
        let (mut f, _) = with_agents();
        f.on_project();
        f.ch('r');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmRemove { epics: 0, .. })
        ));
    }

    // ---- the capital letters on the shortcuts (NS-43) ----

    /// One dialog of each variant (`Dialog::takes_text`), with the values of a fixture with a
    /// project, a ticket, an epic and a stopped agent.
    pub(crate) fn one_of_each_dialog() -> Vec<Dialog> {
        let (mut f, _, id) = stopped_agent();
        assert_eq!(f.new_epic("Plano longo", "EPIC-1"), Action::None);
        let project = f.app.rows[0].project.clone();
        let path = project.path.clone();
        let ticket = f.ticket_of("NS-1");
        let epic = f.epic_of("EPIC-1");
        let agent = f.app.agent_record(id).expect("the stopped agent").clone();
        let holder: Holder = (&ticket).into();
        let precheck = Precheck {
            jail: false,
            jira: false,
            sentry: false,
            jira_url: None,
            warning: None,
        };
        let kind = StageType::PoDiscussion;
        vec![
            Dialog::AddPath {
                input: String::new(),
            },
            Dialog::NeedsConfig {
                dir: path.clone(),
                focus: Button::CreateConfig,
            },
            // NS-82: the config form (here the create one, with the defaults).
            Dialog::Config(Box::new(ConfigForm::new(
                path.clone(),
                Some(project.id),
                ConfigMode::Create,
                config::NICK_KEYS
                    .iter()
                    .map(|key| key.default.to_string())
                    .collect(),
                Vec::new(),
                Vec::new(),
            ))),
            Dialog::ProjectReads {
                project: project.clone(),
                choices: vec![(project.clone(), false)],
                index: 0,
            },
            Dialog::ConfirmProjectRead {
                project: project.clone(),
                other: project.clone(),
            },
            // NS-92: the instructions of the project and their two confirmations.
            Dialog::ProjectInstructions(Box::new(InstructionsView {
                project: project.clone(),
                report: crate::instructions::inspect(&path),
                open_ticket: None,
                open_kind: crate::tickets::InstructionKind::Migration,
                last: None,
                alert: None,
                consumption: None,
                focus: InstructionsButton::CreateMissing,
            })),
            Dialog::ConfirmAdoptInstructions {
                project: project.clone(),
                items: vec![crate::instructions::Item::History],
                labels: vec!["criar .nick/HISTORY.md".into()],
            },
            Dialog::ConfirmMigrationTicket {
                project: project.clone(),
                kind: crate::tickets::InstructionKind::Migration,
            },
            Dialog::ConfirmRemove {
                project,
                tickets: 2,
                agents: 1,
                live: 0,
                epics: 1,
            },
            Dialog::NewTicket {
                project_id: ticket.project_id,
                item: NewItem::Epic,
                title: String::new(),
                jira_id: String::new(),
                focus: TicketField::Title,
            },
            Dialog::EditTitle {
                ticket: ticket.clone(),
                input: String::new(),
            },
            Dialog::ConfirmHide {
                ticket: ticket.clone(),
            },
            Dialog::EditEpicTitle {
                epic: epic.clone(),
                input: String::new(),
            },
            Dialog::ConfirmHideEpic {
                epic: epic.clone(),
                tickets: 0,
            },
            Dialog::EditEpicId {
                epic: epic.clone(),
                input: String::new(),
            },
            Dialog::ConfirmEditEpicId {
                epic: epic.clone(),
                new: "EPIC-2".into(),
                moves: false,
            },
            Dialog::MoveTicket {
                ticket: ticket.clone(),
                choices: vec![None, Some(epic)],
                index: 0,
            },
            Dialog::ChooseRole {
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                types: StageType::menu(false, false),
                index: 0,
            },
            Dialog::ChooseType {
                back: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                types: vec![kind],
                index: 0,
            },
            Dialog::ChooseEngine {
                engines: Engine::ALL.to_vec(),
                suggestion: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                kind,
                index: 1,
                codex_dir: true,
                sibling: true,
            },
            Dialog::ChooseSession {
                suggestion: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                kind,
                engine: crate::agents::Engine::Claude,
                index: 0,
            },
            Dialog::LinkSession {
                engine: Engine::Claude,
                suggestion: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                kind,
                input: String::new(),
            },
            Dialog::ConfirmLinkInUse {
                engine: Engine::Claude,
                suggestion: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                kind,
                session: LINK_ID.into(),
                latest: LINK_ID.into(),
                age: 30,
            },
            Dialog::StageForm {
                variant: Default::default(),
                suggestion: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                kind,
                engine: crate::agents::Engine::Claude,
                values: kind.initial_values(&holder.key, None),
                focus: 0,
                plan_missing: false,
            },
            Dialog::ConfirmPrompt {
                variant: Default::default(),
                suggestion: None,
                project: path.clone(),
                holder: holder.clone(),
                precheck: precheck.clone(),
                kind,
                engine: crate::agents::Engine::Claude,
                rendered: rendered(1),
                scroll: 0,
            },
            Dialog::AgentError {
                message: "Nada foi aberto.".into(),
            },
            Dialog::ConfirmEndAgent {
                id,
                name: agent.name.clone(),
            },
            Dialog::ConfirmJailToggle {
                id,
                name: agent.name.clone(),
                release: true,
            },
            Dialog::ConversationLost {
                project: path,
                agent: agent.clone(),
                holder,
                precheck,
            },
            Dialog::ConfirmArchive {
                agent: agent.clone(),
            },
            Dialog::ConfirmDeleteAgent {
                agent: agent.clone(),
                live: true,
            },
            Dialog::ConfirmDeleteAgentAgain { agent, live: false },
            Dialog::Usage { scroll: 0 },
            Dialog::ConfirmQuit,
            Dialog::CaptureShortcut { first: None },
            Dialog::ChooseTicketStage {
                ticket: ticket.clone(),
                index: 0,
            },
            Dialog::ConfirmStageChange {
                ticket: ticket.clone(),
                to: TicketStage::Done,
                reason: None,
                live: Vec::new(),
            },
            Dialog::RejectReason {
                ticket: ticket.clone(),
                input: String::new(),
            },
            Dialog::EditId {
                ticket: ticket.clone(),
                input: String::new(),
            },
            Dialog::ConfirmEditId {
                ticket,
                new: "NS-10".into(),
                moves: false,
            },
        ]
    }

    /// The name of the variant of a dialog (`AddPath`, `ConfirmQuit`, ...).
    pub(crate) fn variant(dialog: &Dialog) -> String {
        format!("{dialog:?}")
            .split([' ', '{', '('])
            .next()
            .unwrap_or_default()
            .to_string()
    }

    #[test]
    fn only_the_ten_dialogs_with_a_text_field_take_text() {
        let dialogs = one_of_each_dialog();
        let text: Vec<String> = dialogs
            .iter()
            .filter(|dialog| dialog.takes_text())
            .map(variant)
            .collect();
        assert_eq!(
            text,
            [
                "AddPath",
                "Config",
                "NewTicket",
                "EditTitle",
                "EditEpicTitle",
                "EditEpicId",
                "LinkSession",
                "StageForm",
                "RejectReason",
                "EditId"
            ]
        );
        // Each of the 40 variants appears once, including Usage since NS-90 and the three of the
        // instructions since NS-92.
        let mut names: Vec<String> = dialogs.iter().map(variant).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 40);
        assert_eq!(dialogs.len(), 40);
    }

    /// NS-46; NS-68: deleting an agent (its two confirmations) has no way back either.
    #[test]
    fn only_the_removal_of_a_project_and_the_deletion_of_an_agent_are_irreversible() {
        let dialogs = one_of_each_dialog();
        let irreversible: Vec<String> = dialogs
            .iter()
            .filter(|dialog| dialog.irreversible())
            .map(variant)
            .collect();
        assert_eq!(
            irreversible,
            [
                "ConfirmRemove",
                "ConfirmDeleteAgent",
                "ConfirmDeleteAgentAgain"
            ]
        );
        // Each of the 40 variants appears once, including Usage since NS-90 and the three of the
        // instructions since NS-92.
        let mut names: Vec<String> = dialogs.iter().map(variant).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 40);
        assert_eq!(dialogs.len(), 40);
    }

    /// NS-57, D4: the border of the dialog that releases or jails an agent is red too, by a rule
    /// of its own (it has a way back: `irreversible` stays only the removal's).
    #[test]
    fn access_confirmations_touch_the_jail() {
        let dialogs = one_of_each_dialog();
        let jail: Vec<String> = dialogs
            .iter()
            .filter(|dialog| dialog.touches_jail())
            .map(variant)
            .collect();
        assert_eq!(jail, ["ConfirmProjectRead", "ConfirmJailToggle"]);
        assert!(
            dialogs
                .iter()
                .filter(|dialog| dialog.touches_jail())
                .all(|dialog| !dialog.irreversible() && !dialog.takes_text())
        );
    }

    /// A letter as the terminal sends it: Caps Lock gives the capital without modifiers, Shift
    /// the capital with `SHIFT`.
    fn letter(c: char, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), modifiers)
    }

    impl Fixture {
        /// `text` as the terminal sends it with Shift: each capital letter with `SHIFT`.
        fn type_shifted(&mut self, text: &str) {
            for c in text.chars() {
                let modifiers = if c.is_uppercase() {
                    KeyModifiers::SHIFT
                } else {
                    KeyModifiers::NONE
                };
                assert_eq!(self.mods(KeyCode::Char(c), modifiers), Action::None, "{c}");
            }
        }

        /// `text` without what differs between two fixtures built the same way: the temporary
        /// folder, the timestamps and the session ids.
        fn scrub(&self, text: String) -> String {
            let mut volatile = Vec::new();
            let conn = self.app.db.connection();
            for sql in [
                "SELECT created_at FROM projects",
                "SELECT created_at FROM tickets",
                "SELECT hidden_at FROM tickets",
                "SELECT created_at FROM epics",
                "SELECT hidden_at FROM epics",
                "SELECT session_id FROM agents",
                "SELECT opened_at FROM agents",
            ] {
                let mut stmt = conn.prepare(sql).unwrap();
                let values = stmt
                    .query_map([], |row| row.get::<_, Option<String>>(0))
                    .unwrap()
                    .map(Result::unwrap);
                volatile.extend(values.flatten());
            }
            let mut text = text.replace(self.root.to_str().unwrap(), "<root>");
            for value in volatile {
                text = text.replace(&value, "<v>");
            }
            text
        }

        /// What the keys of the panel change, as text (`scrub`): the dialog, the bar, the
        /// screen, the selection, the focus and the filters of the tree.
        fn state(&self) -> String {
            let app = &self.app;
            self.scrub(format!(
                "{:?} | {:?} | {:?} | {:?} | {:?} | hidden {} | active {} | engines {:?}",
                app.dialog,
                app.status,
                app.screen,
                app.selected,
                app.focus,
                app.tree.show_hidden,
                app.tree.only_active,
                app.engines
            ))
        }

        /// The action of `key` and the `state` after it.
        fn outcome(&mut self, key: KeyEvent) -> String {
            let action = self.app.handle_key(key);
            format!("{} | {}", self.scrub(format!("{action:?}")), self.state())
        }

        /// The text field being typed in.
        fn field(&self) -> String {
            match &self.app.dialog {
                Some(
                    Dialog::AddPath { input }
                    | Dialog::EditTitle { input, .. }
                    | Dialog::EditEpicTitle { input, .. }
                    | Dialog::EditEpicId { input, .. }
                    | Dialog::EditId { input, .. }
                    | Dialog::RejectReason { input, .. }
                    | Dialog::LinkSession { input, .. },
                ) => input.clone(),
                Some(Dialog::NewTicket {
                    title,
                    jira_id,
                    focus,
                    ..
                }) => match focus {
                    TicketField::Title => title.clone(),
                    TicketField::JiraId => jira_id.clone(),
                },
                Some(Dialog::StageForm { values, focus, .. }) => values[*focus].clone(),
                other => panic!("not in a text field: {other:?}"),
            }
        }
    }

    /// On fixtures built by `setup` (the focus on the list), the capital of `small` with Caps
    /// Lock (no modifier) and with Shift does what `small` does, and `small` does something (the
    /// action or the state changes): two keys that do nothing don't pass. Returns the outcome.
    fn assert_capital_does_the_same(setup: fn() -> Fixture, small: char) -> String {
        let capital = small.to_ascii_uppercase();
        let mut f = setup();
        assert_eq!(f.app.focus, Focus::List, "the keys are the list's");
        let before = format!("{:?} | {}", Action::None, f.state());
        let expected = f.outcome(letter(small, KeyModifiers::NONE));
        assert_ne!(expected, before, "{small} does nothing here");
        for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
            let mut f = setup();
            assert_eq!(
                f.outcome(letter(capital, modifiers)),
                expected,
                "{capital} with {modifiers:?}"
            );
        }
        expected
    }

    /// An agent running (`running`), the focus back on the list and its node selected.
    fn live_agent() -> Fixture {
        let (mut f, launcher) = running();
        f.shortcut();
        f.select(Fixture::anode(launcher.ids[0]));
        f
    }

    #[test]
    fn capital_letters_do_on_the_tree_what_the_small_ones_do() {
        let module: fn() -> Fixture = fixture;
        // NS-2 selected, between the project and NS-1 (NS-64: by key, decreasing); no agent
        // running.
        let global: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.select_key("NS-2");
            f
        };
        let project: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.on_project();
            f
        };
        let epic: fn() -> Fixture = || with_epic().0;
        let ticket: fn() -> Fixture = || {
            let (mut f, _) = with_epic();
            f.select_key("NS-1");
            f
        };
        let stopped: fn() -> Fixture = || stopped_agent().0;
        for (setup, letters) in [
            (global, "jkfvq"),
            (module, "ac"),
            (project, "anr"),
            (epic, "aeogi"),
            (ticket, "eogpmi"),
            (live_agent as fn() -> Fixture, "x"),
            (stopped, "ro"),
        ] {
            for small in letters.chars() {
                assert_capital_does_the_same(setup, small);
            }
        }
        // Some of the outcomes, so the comparison is not of two wrong ones.
        let mut f = global();
        assert_eq!(f.ch('Q'), Action::Quit);
        let mut f = module();
        f.ch('A');
        assert_eq!(
            f.app.dialog,
            Some(Dialog::AddPath {
                input: String::new()
            })
        );
        let mut f = global();
        f.mods(KeyCode::Char('J'), KeyModifiers::SHIFT);
        assert_eq!(f.selected_key().as_deref(), Some("NS-1"));
    }

    #[test]
    fn capital_letters_do_on_the_lists_of_choice_and_the_settings_what_the_small_ones_do() {
        // Each list with its second item selected, so j and k both move.
        let menu: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.g(&mut FakeLauncher::new(false));
            f.key(KeyCode::Down);
            f
        };
        let stage: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.ch('m');
            f.key(KeyCode::Down);
            assert!(matches!(
                f.app.dialog,
                Some(Dialog::ChooseTicketStage { index: 1, .. })
            ));
            f
        };
        let mover: fn() -> Fixture = || {
            let (mut f, _) = with_epic();
            assert_eq!(f.new_epic("Outro plano", "EPIC-2"), Action::None);
            f.select_key("NS-1");
            f.ch('p');
            f.key(KeyCode::Down);
            assert!(matches!(
                f.app.dialog,
                Some(Dialog::MoveTicket { index: 1, .. })
            ));
            f
        };
        let preview: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            launcher.render = Ok(rendered(100));
            f.g(&mut launcher);
            f.pick(StageType::PoDiscussion);
            f.fill_and_enter();
            f.app.render_prompt(&mut launcher);
            f.app.set_prompt_window(10, 90);
            f.key(KeyCode::Down);
            assert_eq!(f.scroll(), 1);
            f
        };
        let settings: fn() -> Fixture = || {
            let mut f = fixture();
            f.ch('c');
            assert_eq!(f.app.screen, Screen::Settings);
            f
        };
        let lost: fn() -> Fixture = || {
            let (mut f, mut launcher, _) = stopped_agent();
            launcher.conversation = Ok(false);
            assert!(f.r(&mut launcher));
            assert!(matches!(
                f.app.dialog,
                Some(Dialog::ConversationLost { .. })
            ));
            f
        };
        for (setup, letters) in [
            (menu, "jk"),
            (stage, "jk"),
            (mover, "jk"),
            (preview, "jksn"),
            (settings, "tpcxm"),
            (
                || {
                    let mut f = fixture();
                    f.ch('c');
                    f.ch('x');
                    f
                },
                "a",
            ),
            (lost, "an"),
        ] {
            for small in letters.chars() {
                assert_capital_does_the_same(setup, small);
            }
        }
        let mut f = menu();
        f.ch('J');
        assert_eq!(f.menu().1, 2);
        let mut f = preview();
        f.ch('K');
        assert_eq!(f.scroll(), 0);
        assert!(matches!(f.ch('S'), Action::OpenAgent { .. }));
    }

    #[test]
    fn capital_s_confirms_and_capital_n_cancels_every_confirmation() {
        let hide: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.ch('o');
            f
        };
        let hide_epic: fn() -> Fixture = || {
            let (mut f, _) = with_epic();
            f.ch('o');
            f
        };
        let remove: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.on_project();
            f.ch('r');
            f
        };
        let end_agent: fn() -> Fixture = || {
            let mut f = live_agent();
            f.ch('x');
            f
        };
        let archive: fn() -> Fixture = || {
            let mut f = stopped_agent().0;
            f.ch('o');
            f
        };
        let stage_change: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.choose_ticket_stage(TicketStage::Done);
            f
        };
        let edit_id: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.ch('i');
            f.ch('0');
            f.key(KeyCode::Enter);
            f
        };
        let edit_epic_id: fn() -> Fixture = || {
            let (mut f, _) = with_epic();
            f.ch('i');
            f.ch('0');
            f.key(KeyCode::Enter);
            f
        };
        let quit: fn() -> Fixture = || {
            let mut f = live_agent();
            f.ch('q');
            f
        };
        for (setup, dialog) in [
            (hide, "ConfirmHide"),
            (hide_epic, "ConfirmHideEpic"),
            (remove, "ConfirmRemove"),
            (end_agent, "ConfirmEndAgent"),
            (archive, "ConfirmArchive"),
            (stage_change, "ConfirmStageChange"),
            (edit_id, "ConfirmEditId"),
            (edit_epic_id, "ConfirmEditEpicId"),
            (quit, "ConfirmQuit"),
        ] {
            let f = setup();
            assert_eq!(f.app.dialog.as_ref().map(variant).as_deref(), Some(dialog));
            let yes = assert_capital_does_the_same(setup, 's');
            let no = assert_capital_does_the_same(setup, 'n');
            assert_ne!(yes, no, "{dialog}: s confirms, n cancels");
        }
    }

    /// The text of the tests of the text fields, with the letters of the shortcuts of the
    /// confirmations (`S`, `N`), of quitting (`Q`) and of the lists (`J`, `K`).
    const SHOUT: &str = "TÍTULO EM MAIÚSCULAS QSNJK";

    #[test]
    fn capital_letters_are_typed_as_they_are_in_the_text_fields() {
        let add_path: fn() -> Fixture = || {
            let mut f = fixture();
            f.ch('a');
            f
        };
        let title: fn() -> Fixture = || {
            let (mut f, _) = with_tickets("proj");
            f.ch('a');
            f
        };
        let jira_id: fn() -> Fixture = || {
            let (mut f, _) = with_tickets("proj");
            f.ch('a');
            f.key(KeyCode::Tab);
            f
        };
        let edit_title: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.ch('e');
            f
        };
        let epic_title: fn() -> Fixture = || {
            let (mut f, _) = with_epic();
            f.ch('e');
            f
        };
        let epic_id: fn() -> Fixture = || {
            let (mut f, _) = with_epic();
            f.ch('i');
            f
        };
        let edit_id: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.ch('i');
            f
        };
        let form_line: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.g(&mut FakeLauncher::new(false));
            // NS-67: the PO discussion has no line field any more; the PO has its title.
            f.pick(StageType::Po);
            let line = StageType::Po
                .fields()
                .iter()
                .position(|field| field.input == Input::Line)
                .expect("a line field");
            while f.form().2 != line {
                f.key(KeyCode::Tab);
            }
            f
        };
        // NS-61: the reason of a rejection.
        let reason: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.choose_ticket_stage(TicketStage::Rejected);
            f
        };
        // NS-62: the id of the session to link.
        let link: fn() -> Fixture = || {
            let (mut f, _) = with_agents();
            f.open_link_field(StageType::Development, &mut FakeLauncher::new(false));
            f
        };
        let typings: [fn(&mut Fixture, &str); 2] = [Fixture::type_text, Fixture::type_shifted];
        for (setup, dialog) in [
            (add_path, "AddPath"),
            (title, "NewTicket"),
            (jira_id, "NewTicket"),
            (edit_title, "EditTitle"),
            (epic_title, "EditEpicTitle"),
            (epic_id, "EditEpicId"),
            (edit_id, "EditId"),
            (form_line, "StageForm"),
            (reason, "RejectReason"),
            (link, "LinkSession"),
        ] {
            for typing in typings {
                let mut f = setup();
                let before = f.field();
                // Each key returns Action::None: no Q quits.
                typing(&mut f, SHOUT);
                assert_eq!(f.field(), format!("{before}{SHOUT}"), "{dialog}");
                assert_eq!(
                    f.app.dialog.as_ref().map(variant).as_deref(),
                    Some(dialog),
                    "no S confirms nor N cancels"
                );
            }
        }
        // The title and the ID typed in capitals are stored so.
        for typing in typings {
            let (mut f, _) = with_tickets("proj");
            f.ch('a');
            typing(&mut f, SHOUT);
            f.key(KeyCode::Tab);
            typing(&mut f, "NS-99");
            assert_eq!(f.key(KeyCode::Enter), Action::None);
            assert_eq!(f.app.dialog, None);
            let stored: Vec<(String, String)> = f
                .all_tickets()
                .into_iter()
                .map(|t| (t.key, t.title))
                .collect();
            assert_eq!(stored, [("NS-99".to_string(), SHOUT.to_string())]);
        }
    }

    #[test]
    fn ctrl_or_alt_with_a_capital_s_does_not_confirm_and_with_a_small_s_still_does() {
        let ctrl_shift = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        let alt_shift = KeyModifiers::ALT | KeyModifiers::SHIFT;
        for (key, hides) in [
            (letter('S', ctrl_shift), false),
            (letter('S', alt_shift), false),
            (letter('s', KeyModifiers::CONTROL), true),
            (letter('s', KeyModifiers::ALT), true),
        ] {
            let (mut f, _) = with_agents();
            f.ch('o');
            assert!(matches!(f.app.dialog, Some(Dialog::ConfirmHide { .. })));
            assert_eq!(f.app.handle_key(key), Action::None, "{key:?}");
            assert_eq!(f.app.dialog, None, "any key closes it");
            let hidden = f
                .all_tickets()
                .iter()
                .any(|t| t.key == "NS-1" && t.hidden_at.is_some());
            assert_eq!(hidden, hides, "{key:?}");
        }
    }

    #[test]
    fn on_the_terminal_the_capital_letters_go_to_the_program_as_they_are() {
        let (mut f, _) = running();
        assert_eq!(
            f.mods(KeyCode::Char('J'), KeyModifiers::SHIFT),
            Action::Send(b"J".to_vec())
        );
        assert_eq!(f.ch('Q'), Action::Send(b"Q".to_vec()));
        assert_eq!(f.ch('S'), Action::Send(b"S".to_vec()));
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn the_capture_of_the_shortcut_gets_the_capital_letters_as_they_are() {
        let mut f = fixture();
        f.ch('c');
        f.ch('t');
        // A letter alone is refused, as before, with Caps Lock and with Shift.
        for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
            assert_eq!(f.mods(KeyCode::Char('J'), modifiers), Action::None);
            assert_eq!(
                f.status(),
                Some("Use uma tecla com Ctrl ou Alt (ou uma tecla de função, F1–F12).")
            );
            assert_eq!(f.first(), None);
        }
        // With Alt and Caps Lock the capital is Alt+Shift+J, not Alt+J.
        f.mods(KeyCode::Char('J'), KeyModifiers::ALT);
        assert_eq!(f.first(), Shortcut::from_db("alt+shift+j"));
        f.mods(KeyCode::Char('j'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(f.stored_shortcut().as_deref(), Some("alt+shift+j"));
    }

    // ---- the Jira link (NS-53) ----

    use std::cell::RefCell;
    use std::rc::Rc;

    /// The base the fake readers give.
    const BASE: &str = "https://j/browse/";

    /// A reader that records the project of each call and gives `url`.
    fn recording_reader(
        calls: &Rc<RefCell<Vec<PathBuf>>>,
        url: Option<&'static str>,
    ) -> ConfigReader {
        let calls = Rc::clone(calls);
        Box::new(move |project| {
            calls.borrow_mut().push(project.to_path_buf());
            Ok(ProjectConfig {
                bytes: Vec::new(),
                values: Vec::new(),
                missing: Vec::new(),
                jira_url: url.map(str::to_string),
            })
        })
    }

    /// The fixture with `reader` installed by `with_config_reader`, as the `main.rs` does.
    fn with_reader(f: Fixture, reader: ConfigReader) -> Fixture {
        let Fixture { _tmp, root, app } = f;
        Fixture {
            _tmp,
            root,
            app: app.with_config_reader(reader),
        }
    }

    /// `with_tickets("proj")` with a reader that gives `url`.
    fn with_jira_url(url: Option<&'static str>) -> (Fixture, PathBuf) {
        let (f, p) = with_tickets("proj");
        let calls = Rc::new(RefCell::new(Vec::new()));
        (with_reader(f, recording_reader(&calls, url)), p)
    }

    impl Fixture {
        fn jira_url_of(&self, rel: &str) -> Option<String> {
            let path = self.root.join(rel);
            self.app
                .rows
                .iter()
                .find(|row| row.project.path == path)
                .expect("registered")
                .jira_url
                .clone()
        }

        fn epic_detail(&self) -> &EpicDetail {
            self.app.epic_detail.as_ref().expect("on an epic")
        }

        /// `i` on the selected node, the old ID erased, `new` typed, Enter and `s`.
        fn edit_id_to(&mut self, new: &str) {
            self.ch('i');
            for _ in 0..60 {
                self.key(KeyCode::Backspace);
            }
            self.type_text(new);
            self.key(KeyCode::Enter);
            self.ch('s');
            assert!(
                self.status()
                    .is_some_and(|s| s.starts_with("ID atualizado:")),
                "{:?}",
                self.status()
            );
        }
    }

    #[test]
    fn the_reader_of_new_reads_nothing() {
        // The config has a JIRA_URL: the real reader would find it, the one of `new` gives None
        // without reading anything.
        let mut f = fixture();
        let p = f.dir("proj", true);
        fs::write(projects::config_file(&p), "JIRA_URL=\"https://real/\"\n").unwrap();
        f.add(p.to_str().unwrap());
        f.key(KeyCode::Down);
        assert_eq!(f.jira_url_of("proj"), None);
    }

    #[test]
    fn the_reader_runs_once_per_project_when_it_becomes_available() {
        let mut f = fixture();
        let a = f.dir("a", true);
        let b = f.dir("b", true);
        f.add(a.to_str().unwrap());
        f.add(b.to_str().unwrap());
        fs::remove_file(projects::config_file(&b)).unwrap();
        // The refresh that sees b unavailable.
        f.key(KeyCode::Down);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let mut f = with_reader(f, recording_reader(&calls, Some(BASE)));
        // Only the available project, at once.
        assert_eq!(*calls.borrow(), std::slice::from_ref(&a));
        assert_eq!(f.jira_url_of("a").as_deref(), Some(BASE));
        assert_eq!(f.jira_url_of("b"), None, "unavailable: never read");
        // The refresh after each key keeps the value, without reading again.
        for _ in 0..3 {
            f.key(KeyCode::Down);
            f.key(KeyCode::Up);
        }
        assert_eq!(*calls.borrow(), std::slice::from_ref(&a));
        assert_eq!(f.jira_url_of("a").as_deref(), Some(BASE));
        // b becomes available: read once.
        fs::write(projects::config_file(&b), "").unwrap();
        f.key(KeyCode::Down);
        f.key(KeyCode::Up);
        assert_eq!(*calls.borrow(), [a.clone(), b.clone()]);
        assert_eq!(f.jira_url_of("b").as_deref(), Some(BASE));
        // a becomes unavailable (no value) and then available again (read again).
        fs::remove_file(projects::config_file(&a)).unwrap();
        f.key(KeyCode::Down);
        assert_eq!(f.jira_url_of("a"), None);
        assert_eq!(calls.borrow().len(), 2);
        fs::write(projects::config_file(&a), "").unwrap();
        f.key(KeyCode::Up);
        assert_eq!(*calls.borrow(), [a.clone(), b.clone(), a.clone()]);
    }

    #[test]
    fn the_reader_gets_the_dir_of_the_project() {
        let mut f = fixture();
        let p = f.dir("proj", true);
        f.add(p.to_str().unwrap());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&seen);
        let _f = with_reader(
            f,
            Box::new(move |project| {
                record.borrow_mut().push(project.to_path_buf());
                Err(String::new())
            }),
        );
        assert_eq!(*seen.borrow(), [p]);
    }

    #[test]
    fn the_ticket_has_a_link_only_with_a_jira_url_and_a_real_id() {
        let (mut f, _) = with_jira_url(Some(BASE));
        f.new_ticket("Real", "NS-1");
        assert_eq!(
            f.detail().jira_link.as_deref(),
            Some("https://j/browse/NS-1")
        );
        f.new_ticket("Provisório", "");
        assert!(f.detail().ticket.is_provisional);
        assert_eq!(f.detail().jira_link, None, "provisional: no link");
        let (mut f, _) = with_jira_url(None);
        f.new_ticket("Real", "NS-1");
        assert_eq!(f.detail().jira_link, None, "no JIRA_URL: no link");
    }

    #[test]
    fn the_epic_has_a_link_only_with_a_jira_url_and_a_real_id() {
        let (mut f, _) = with_jira_url(Some(BASE));
        f.new_epic("Épico", "EPIC-1");
        f.app.select(f.epic_node("EPIC-1"));
        f.app.refresh_tree();
        assert_eq!(
            f.epic_detail().jira_link.as_deref(),
            Some("https://j/browse/EPIC-1")
        );
        f.new_epic("Provisório", "");
        let provisional = f
            .app
            .project_epics(f.app.selected_project().unwrap().id)
            .iter()
            .find(|e| e.is_provisional)
            .unwrap()
            .id;
        f.app.select(NodeId::Epic(provisional));
        f.app.refresh_tree();
        assert_eq!(f.epic_detail().jira_link, None, "provisional: no link");
        let (mut f, _) = with_jira_url(None);
        f.new_epic("Épico", "EPIC-1");
        f.app.select(f.epic_node("EPIC-1"));
        f.app.refresh_tree();
        assert_eq!(f.epic_detail().jira_link, None, "no JIRA_URL: no link");
    }

    #[test]
    fn after_editing_the_id_the_link_uses_the_new_one() {
        let (mut f, _) = with_jira_url(Some(BASE));
        f.new_ticket("Real", "NS-1");
        f.edit_id_to("NS-10");
        assert_eq!(f.detail().ticket.key, "NS-10");
        assert_eq!(
            f.detail().jira_link.as_deref(),
            Some("https://j/browse/NS-10")
        );
        // A provisional one that got an ID gets a link.
        f.new_ticket("Provisório", "");
        assert_eq!(f.detail().jira_link, None);
        f.edit_id_to("NS-20");
        assert_eq!(
            f.detail().jira_link.as_deref(),
            Some("https://j/browse/NS-20")
        );
    }

    #[test]
    fn after_editing_the_id_of_an_epic_the_link_uses_the_new_one() {
        let (mut f, _) = with_jira_url(Some(BASE));
        f.new_epic("Épico", "EPIC-1");
        f.app.select(f.epic_node("EPIC-1"));
        f.app.refresh_tree();
        f.edit_id_to("EPIC-2");
        assert_eq!(
            f.epic_detail().jira_link.as_deref(),
            Some("https://j/browse/EPIC-2")
        );
        f.new_epic("Provisório", "");
        let provisional = f
            .app
            .project_epics(f.app.selected_project().unwrap().id)
            .iter()
            .find(|e| e.is_provisional)
            .unwrap()
            .id;
        f.app.select(NodeId::Epic(provisional));
        f.app.refresh_tree();
        assert_eq!(f.epic_detail().jira_link, None);
        f.edit_id_to("EPIC-3");
        assert_eq!(
            f.epic_detail().jira_link.as_deref(),
            Some("https://j/browse/EPIC-3")
        );
    }

    /// A launcher whose check offers Jira and gives `url` as the JIRA_URL.
    fn jira_launcher(url: Option<&str>) -> FakeLauncher {
        let mut launcher = FakeLauncher::new(false);
        launcher.check = Ok(Precheck {
            jail: false,
            jira: true,
            sentry: false,
            jira_url: url.map(str::to_string),
            warning: None,
        });
        launcher
    }

    #[test]
    fn the_link_field_starts_with_the_link_of_the_check() {
        for kind in [StageType::TechLeaderJira, StageType::PoJira] {
            let (mut f, _) = with_agents();
            f.app.rows[0].jira_url = Some("https://antes/".into());
            let mut launcher = jira_launcher(Some("https://check/"));
            f.select_key("NS-1");
            f.g(&mut launcher);
            // The check of the g updates the row.
            assert_eq!(f.jira_url_of("proj").as_deref(), Some("https://check/"));
            // Then the row changes (another g, a refresh): the form still takes the value of
            // the check of this g, never the one of the row.
            f.app.rows[0].jira_url = Some("https://row/".into());
            f.pick(kind);
            assert_eq!(f.form().1, ["https://check/NS-1", ""], "{kind:?}");
        }
    }

    #[test]
    fn the_link_field_starts_empty_without_a_url_or_with_a_provisional_id() {
        let (mut f, _) = with_agents();
        let mut launcher = jira_launcher(None);
        f.select_key("NS-1");
        f.g(&mut launcher);
        f.pick(StageType::TechLeaderJira);
        assert_eq!(f.form().1, ["", ""], "no JIRA_URL");
        assert_eq!(f.jira_url_of("proj"), None);
        f.key(KeyCode::Esc);
        f.new_ticket("Provisório", "");
        let mut launcher = jira_launcher(Some(BASE));
        f.g(&mut launcher);
        f.pick(StageType::PoJira);
        assert_eq!(f.form().1, ["", ""], "provisional ID");
    }

    #[test]
    fn the_id_field_still_starts_with_the_key() {
        let (mut f, _) = with_agents();
        for (kind, expected) in [
            (StageType::TechLeader, vec!["NS-1", "", ""]),
            (StageType::Development, vec!["NS-1", ""]),
            (StageType::Review, vec!["NS-1", ""]),
        ] {
            let mut launcher = jira_launcher(Some(BASE));
            f.select_key("NS-1");
            f.g(&mut launcher);
            f.pick(kind);
            assert_eq!(f.form().1, expected, "{kind:?}");
            f.key(KeyCode::Esc);
        }
        // Even a provisional key (NS-35), with no link.
        f.new_ticket("Provisório", "");
        let key = f.selected_key().unwrap();
        let mut launcher = jira_launcher(Some(BASE));
        f.g(&mut launcher);
        f.pick(StageType::TechLeader);
        assert_eq!(f.form().1, [key.as_str(), "", ""]);
    }

    #[test]
    fn the_link_field_is_editable_and_its_value_goes_to_the_render() {
        // As it came.
        let (mut f, _) = with_agents();
        let mut launcher = jira_launcher(Some(BASE));
        f.select_key("NS-1");
        f.g(&mut launcher);
        f.pick(StageType::TechLeaderJira);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let answers = &launcher.renders.last().unwrap().1.answers;
        assert_eq!(answers[0], ("--jira-link", "https://j/browse/NS-1".into()));
        // Erased and typed again.
        let (mut f, _) = with_agents();
        let mut launcher = jira_launcher(Some(BASE));
        f.select_key("NS-1");
        f.g(&mut launcher);
        f.pick(StageType::TechLeaderJira);
        assert_eq!(f.form().2, 0, "the focus on the link");
        for _ in 0..40 {
            f.key(KeyCode::Backspace);
        }
        assert_eq!(f.form().1[0], "");
        // Erased, it is required again.
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some("Esse campo é obrigatório: Link do ticket no Jira.")
        );
        f.type_text("https://outro/X-9");
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let answers = &launcher.renders.last().unwrap().1.answers;
        assert_eq!(answers[0], ("--jira-link", "https://outro/X-9".into()));
    }

    #[test]
    fn the_link_field_of_an_epic_starts_with_its_link() {
        let (mut f, _) = with_agents();
        f.new_epic("Épico", "EPIC-1");
        f.app.select(f.epic_node("EPIC-1"));
        f.app.refresh_tree();
        let mut launcher = jira_launcher(Some(BASE));
        f.g(&mut launcher);
        f.pick(StageType::TechLeaderJira);
        assert_eq!(f.form().1, ["https://j/browse/EPIC-1", ""]);
    }

    // ---- completing and reopening an epic, and the filter of the done ones (NS-54) ----

    impl Fixture {
        /// Puts the ticket `key` in `to` by the database (the stage flow has its own tests).
        fn put_stage(&mut self, key: &str, to: TicketStage) {
            let ticket = self
                .app
                .db
                .get_ticket(self.ticket_of(key).id)
                .unwrap()
                .unwrap();
            tickets::change_stage(&self.app.db, &ticket, to, None).unwrap();
            self.app.refresh_tree();
        }

        /// The epic `key` as stored.
        fn stored_epic(&self, key: &str) -> Epic {
            let id = self
                .app
                .epics
                .values()
                .flatten()
                .find(|e| e.key == key)
                .unwrap_or_else(|| panic!("no epic {key}"))
                .id;
            self.app.db.get_epic(id).unwrap().unwrap()
        }

        /// `a` on the selected epic: a ticket in it.
        fn ticket_in_epic(&mut self, title: &str, jira: &str) -> Action {
            self.ch('a');
            self.type_text(title);
            self.key(KeyCode::Tab);
            self.type_text(jira);
            self.key(KeyCode::Enter)
        }

        fn setting(&self, key: &str) -> Option<String> {
            self.app.db.get_setting(key).unwrap()
        }
    }

    /// `with_epic` with the tickets NS-5 and NS-6 in EPIC-1, both done, and the epic selected.
    fn with_done_tickets_in_epic() -> (Fixture, PathBuf) {
        let (mut f, p) = with_epic();
        let epic = f.epic_node("EPIC-1");
        for key in ["NS-5", "NS-6"] {
            f.select(epic);
            assert_eq!(f.ticket_in_epic("t", key), Action::None);
            f.put_stage(key, TicketStage::Done);
        }
        f.select(epic);
        (f, p)
    }

    #[test]
    fn c_on_an_epic_refuses_an_empty_one_and_counts_the_tickets_not_done() {
        let (mut f, _) = with_epic();
        let epic = f.epic_node("EPIC-1");
        assert_eq!(f.ch('c'), Action::None);
        assert_eq!(
            f.status(),
            Some("O épico EPIC-1 não tem tickets e não pode ser concluído.")
        );
        assert_eq!(f.app.dialog, None, "no confirmation");
        f.ticket_in_epic("t", "NS-5");
        f.select(epic);
        f.ch('c');
        assert_eq!(
            f.status(),
            Some("O épico EPIC-1 ainda tem 1 ticket não concluído.")
        );
        f.ticket_in_epic("t", "NS-6");
        let hidden = f.ticket_of("NS-6");
        tickets::hide(&f.app.db, &hidden).unwrap();
        f.select(epic);
        f.ch('c');
        assert_eq!(
            f.status(),
            Some(
                "O épico EPIC-1 ainda tem 2 tickets não concluídos (1 oculto; f mostra os ocultos)."
            ),
            "the hidden one counts, and the bar says it is hidden"
        );
        assert_eq!(f.stored_epic("EPIC-1").done_at, None);
    }

    #[test]
    fn c_completes_an_epic_with_every_ticket_done_and_c_again_reopens_it() {
        let (mut f, _) = with_done_tickets_in_epic();
        let epic = f.epic_node("EPIC-1");
        assert_eq!(f.ch('c'), Action::None);
        assert_eq!(f.status(), Some("Épico concluído: EPIC-1."));
        assert_eq!(f.app.dialog, None, "no confirmation");
        assert!(f.stored_epic("EPIC-1").done_at.is_some());
        assert_eq!(f.app.selected, epic, "it stays on the tree");
        assert!(
            f.app.epic(epic_id(epic)).unwrap().done_at.is_some(),
            "read again"
        );
        // The capital letter too (NS-43), and back.
        assert_eq!(f.ch('C'), Action::None);
        assert_eq!(f.status(), Some("Épico reaberto: EPIC-1."));
        assert_eq!(f.stored_epic("EPIC-1").done_at, None);
        f.ch('c');
        assert!(f.stored_epic("EPIC-1").done_at.is_some());
    }

    fn epic_id(node: NodeId) -> i64 {
        match node {
            NodeId::Epic(id) => id,
            other => panic!("not an epic: {other:?}"),
        }
    }

    #[test]
    fn c_with_the_filter_of_the_done_ones_says_the_epic_leaves_the_tree() {
        let (mut f, _) = with_done_tickets_in_epic();
        let epic = f.epic_node("EPIC-1");
        f.ch('d');
        // The done tickets went; the epic, still open, stays.
        f.select(epic);
        f.ch('c');
        assert_eq!(
            f.status(),
            Some("Épico concluído: EPIC-1. Ele sai da árvore (d mostra os concluídos).")
        );
        assert!(!f.rows().contains(&epic));
        assert_ne!(f.app.selected, epic, "the selection left it");
        f.ch('d');
        assert!(f.rows().contains(&epic), "d shows it again");
    }

    /// Review of the NS-54, P1: with the `v` on, the filter of the done ones does not apply (an
    /// epic with a live agent stays on the tree), so the message does not say it leaves.
    #[test]
    fn c_with_the_filters_d_and_v_does_not_say_the_epic_leaves_the_tree() {
        let (mut f, _) = with_done_tickets_in_epic();
        let epic = f.epic_node("EPIC-1");
        let mut launcher = FakeLauncher::new(false);
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        f.shortcut();
        f.ch('d');
        f.ch('v');
        assert!(f.app.tree.hide_done && f.app.tree.only_active);
        f.select(epic);
        f.ch('c');
        assert_eq!(f.status(), Some("Épico concluído: EPIC-1."));
        assert!(f.stored_epic("EPIC-1").done_at.is_some());
        assert!(
            f.rows().contains(&epic),
            "the v shows the branch of its live agent"
        );
        assert_eq!(f.app.selected, epic);
    }

    #[test]
    fn d_toggles_the_filter_and_stores_it_and_f_is_stored_too_and_v_is_not() {
        let (mut f, _) = with_done_tickets_in_epic();
        assert!(!f.app.tree.hide_done, "everything shows by default");
        assert!(f.rows().contains(&f.tnode("NS-5")));
        f.ch('d');
        assert!(f.app.tree.hide_done);
        assert!(!f.rows().contains(&f.tnode("NS-5")));
        assert_eq!(f.setting(SETTING_TREE_HIDE_DONE).as_deref(), Some("1"));
        f.ch('D');
        assert!(!f.app.tree.hide_done);
        assert_eq!(
            f.setting(SETTING_TREE_HIDE_DONE),
            None,
            "the default: no row"
        );
        f.ch('f');
        assert_eq!(f.setting(SETTING_TREE_SHOW_HIDDEN).as_deref(), Some("1"));
        f.ch('f');
        assert_eq!(f.setting(SETTING_TREE_SHOW_HIDDEN), None);
        f.ch('v');
        assert!(f.app.tree.only_active);
        let rows: i64 = f
            .app
            .db
            .connection()
            .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0, "the v is not stored");
    }

    #[test]
    fn a_failing_store_of_a_filter_changes_it_anyway_and_says_why() {
        let (mut f, _) = with_tickets("proj");
        f.app
            .db
            .connection()
            .execute_batch("DROP TABLE settings;")
            .unwrap();
        f.ch('d');
        assert!(f.app.tree.hide_done);
        let message = f.status().unwrap().to_string();
        assert!(message.contains("no such table: settings"), "{message}");
        f.app.status = None;
        f.ch('f');
        assert!(f.app.tree.show_hidden);
        assert!(f.status().unwrap().contains("no such table: settings"));
    }

    #[test]
    fn engine_settings_persist_and_fail_safely() {
        let mut f = fixture();
        let a = &mut f.app;
        assert_eq!(a.load_engines(), None);
        assert_eq!(a.engines.chosen, None);
        a.next_preferred();
        a.toggle_engine(Engine::Codex);
        assert_eq!(a.engines.preferred(&a.deps), Engine::Claude);
        a.toggle_engine(Engine::Claude);
        assert_eq!(
            a.status.as_deref(),
            Some("Pelo menos um motor precisa ficar ativo.")
        );
        a.next_preferred();
        assert!(a.status.is_some());
        let mut again = App::new(Db::open(&f.root.join("nick.db")).unwrap(), None, None);
        assert_eq!(again.load_engines(), None);
        assert_eq!(again.engines.chosen, Some(vec![Engine::Claude]));
        assert_eq!(again.engines.preferred, Some(Engine::Codex));
        a.deps.codex = false;
        a.toggle_engine(Engine::Codex);
        assert!(
            a.status
                .as_ref()
                .unwrap()
                .contains("codex não está no PATH")
        );
        assert_eq!(a.engines.preferred(&a.deps), Engine::Codex);
        a.store_engines(None);
        assert_eq!(a.db.get_setting("active_engines").unwrap(), None);
        assert_eq!(a.engines.chosen, None);
        assert_eq!(a.engines.preferred, Some(Engine::Codex));
        for key in ["active_engines", "preferred_engine"] {
            a.db.set_setting(key, "bad").unwrap();
            assert_eq!(
                a.load_engines(),
                Some(format!(
                    "A configuração {key} gravada no banco (bad) não é válida. Usando o padrão."
                ))
            );
            a.db.delete_setting(key).unwrap();
        }
        assert_eq!(a.engines.preferred, None);
        assert_eq!(a.engines.chosen, None);
        a.toggle_engine(Engine::Codex);
        a.db.connection()
            .execute_batch("DROP TABLE settings")
            .unwrap();
        for change in [
            App::next_preferred as fn(&mut App),
            |a| a.store_engines(None),
            |a| a.toggle_engine(Engine::Claude),
        ] {
            a.status = None;
            change(a);
            assert!(a.status.as_ref().unwrap().contains("no such table"));
            assert_eq!(a.engines.chosen, Some(Engine::ALL.to_vec()));
            assert_eq!(a.engines.preferred, None);
        }
        assert!(a.load_engines().unwrap().contains("no such table"));
    }

    #[test]
    fn load_filters_reads_the_stored_ones_and_falls_back_on_an_invalid_value() {
        let mut f = fixture();
        assert_eq!(f.app.load_filters(), None, "no row: the default");
        assert!(!f.app.tree.show_hidden && !f.app.tree.hide_done);
        f.app.db.set_setting(SETTING_TREE_SHOW_HIDDEN, "1").unwrap();
        f.app.db.set_setting(SETTING_TREE_HIDE_DONE, "1").unwrap();
        assert_eq!(f.app.load_filters(), None);
        assert!(f.app.tree.show_hidden && f.app.tree.hide_done);
        let mut f = fixture();
        f.app
            .db
            .set_setting(SETTING_TREE_HIDE_DONE, "sim\x1b[2J")
            .unwrap();
        assert_eq!(
            f.app.load_filters(),
            Some(
                "A configuração tree_hide_done gravada no banco (sim?[2J) não é válida. Usando \
                 o padrão."
                    .into()
            )
        );
        assert!(!f.app.tree.hide_done);
        f.app.db.set_setting(SETTING_TREE_SHOW_HIDDEN, "0").unwrap();
        assert_eq!(
            f.app.load_filters(),
            Some(
                "A configuração tree_show_hidden gravada no banco (0) não é válida. Usando o \
                 padrão. A configuração tree_hide_done gravada no banco (sim?[2J) não é válida. \
                 Usando o padrão."
                    .into()
            ),
            "both, in the order of the help"
        );
        assert!(!f.app.tree.show_hidden);
        f.app
            .db
            .connection()
            .execute_batch("DROP TABLE settings;")
            .unwrap();
        let message = f.app.load_filters().unwrap();
        assert!(message.contains("no such table: settings"), "{message}");
    }

    #[test]
    fn the_filters_come_back_in_a_new_app_on_the_same_database() {
        let (mut f, _) = with_done_tickets_in_epic();
        f.ch('d');
        f.ch('f');
        let db = Db::open(&f.root.join("nick.db")).unwrap();
        let mut again = App::new(db, None, None);
        assert_eq!(again.load_filters(), None);
        assert!(again.tree.hide_done && again.tree.show_hidden);
        assert!(!again.tree.only_active, "the v is not remembered");
    }

    #[test]
    fn with_v_the_live_agent_of_a_done_ticket_stays_reachable() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.select(f.tnode("NS-1"));
        f.open_agent(0, &mut launcher);
        let agent = Fixture::anode(launcher.ids[0]);
        f.shortcut();
        f.put_stage("NS-1", TicketStage::Done);
        f.select(agent);
        f.ch('d');
        assert!(
            !f.rows().contains(&agent),
            "the live agent does not hold it"
        );
        assert!(!f.rows().contains(&f.tnode("NS-1")));
        assert_ne!(f.app.selected, agent);
        f.ch('v');
        assert!(f.rows().contains(&f.tnode("NS-1")) && f.rows().contains(&agent));
        assert!(f.app.tree.hide_done, "still on, it does not apply with v");
    }

    #[test]
    fn a_new_ticket_in_a_done_epic_reopens_it_with_the_notice_on_the_bar() {
        let (mut f, _) = with_done_tickets_in_epic();
        f.ch('c');
        assert_eq!(f.ticket_in_epic("Login", "NS-9"), Action::None);
        assert_eq!(
            f.status(),
            Some(
                "Ticket criado: NS-9 — Login. O épico EPIC-1 foi reaberto: o ticket NS-9 não está \
                 concluído."
            )
        );
        assert_eq!(f.stored_epic("EPIC-1").done_at, None);
        assert_eq!(f.app.selected, f.tnode("NS-9"));
    }

    #[test]
    fn p_into_a_done_epic_reopens_it_with_the_notice_on_the_bar() {
        let (mut f, _) = with_done_tickets_in_epic();
        f.ch('c');
        f.select(f.tnode("NS-1"));
        f.ch('p');
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        assert_eq!(
            f.status(),
            Some(
                "Ticket NS-1 movido para o épico EPIC-1. O épico EPIC-1 foi reaberto: o ticket \
                 NS-1 não está concluído."
            )
        );
        assert_eq!(f.stored_epic("EPIC-1").done_at, None);
    }

    #[test]
    fn m_out_of_done_in_a_done_epic_reopens_it_with_the_notice_on_the_bar() {
        let (mut f, _) = with_done_tickets_in_epic();
        f.ch('c');
        f.select(f.tnode("NS-5"));
        f.choose_ticket_stage(TicketStage::Review);
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some(
                "Etapa do ticket NS-5: Concluído → Review. O épico EPIC-1 foi reaberto: o ticket \
                 NS-5 não está concluído."
            )
        );
        assert_eq!(f.stored_epic("EPIC-1").done_at, None);
        // Without a done epic, the message of before.
        f.choose_ticket_stage(TicketStage::Development);
        f.ch('s');
        assert_eq!(f.status(), Some("Etapa do ticket NS-5: Review → Dev."));
    }

    // ---- NS-61: no agent of a rejected ticket ----

    impl Fixture {
        /// Rejects the ticket `key` in the database, as another nick (or the operator before)
        /// would, and reads the tree again.
        fn reject_in_db(&mut self, key: &str) {
            let ticket = self.app.db.get_ticket(self.tnode_id(key)).unwrap().unwrap();
            tickets::change_stage(
                &self.app.db,
                &ticket,
                TicketStage::Rejected,
                Some("não vale"),
            )
            .unwrap();
            self.app.refresh_tree();
        }

        /// Moves the ticket `key` in the database (out of Rejeitado, say), and reads the tree
        /// again.
        fn stage_in_db(&mut self, key: &str, to: TicketStage) {
            let ticket = self.app.db.get_ticket(self.tnode_id(key)).unwrap().unwrap();
            tickets::change_stage(&self.app.db, &ticket, to, None).unwrap();
            self.app.refresh_tree();
        }

        /// How many lock files the state directory has.
        fn lock_files(&self) -> usize {
            fs::read_dir(self.agents_dir()).map_or(0, |dir| {
                dir.filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .path()
                        .extension()
                        .is_some_and(|x| x == "lock")
                })
                .count()
            })
        }
    }

    #[test]
    fn the_holder_of_a_rejected_ticket_says_so_and_of_an_epic_never() {
        let (mut f, _) = with_epic();
        let ticket = f.app.db.get_ticket(f.tnode_id("NS-1")).unwrap().unwrap();
        assert!(!Holder::from(&ticket).rejected);
        f.reject_in_db("NS-1");
        let ticket = f.app.db.get_ticket(f.tnode_id("NS-1")).unwrap().unwrap();
        assert!(Holder::from(&ticket).rejected);
        assert!(!Holder::from(&f.epic_of("EPIC-1")).rejected);
    }

    #[test]
    fn g_on_a_rejected_ticket_is_refused_with_no_check() {
        let (mut f, _) = with_agents();
        f.reject_in_db("NS-1");
        f.select(f.tnode("NS-1"));
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
        assert_eq!(
            tickets::REJECTED_AGENT_MESSAGE,
            "ticket rejeitado: mude a etapa com m antes de abrir um agente"
        );
        assert_eq!(f.app.dialog, None);
        // The other ticket still opens.
        f.select(f.tnode("NS-2"));
        assert!(matches!(f.ch('g'), Action::CheckAgent { .. }));
    }

    #[test]
    fn r_on_a_stopped_agent_of_a_rejected_ticket_is_refused_before_the_check() {
        let (mut f, mut launcher, id) = stopped_agent();
        let checks = launcher.checks.len();
        f.reject_in_db("NS-2");
        f.select(Fixture::anode(id));
        assert!(!f.r(&mut launcher), "no CheckResume");
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
        assert_eq!(launcher.checks.len(), checks, "no --check");
        assert_eq!(launcher.conversations, Vec::<String>::new());
        assert_eq!(f.state_of(id), "stopped");
    }

    #[test]
    fn n_on_the_lost_conversation_of_a_ticket_rejected_meanwhile_is_refused() {
        let (mut f, mut launcher, id) = stopped_agent();
        let Action::CheckResume { project, agent, .. } = f.ch('r') else {
            panic!("no CheckResume");
        };
        // Another nick rejects it during the check of the resume.
        f.reject_in_db("NS-2");
        launcher.conversation = Ok(false);
        f.app
            .check_resume(&project, &agent, ResumeJail::AsConfig, &mut launcher);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConversationLost { .. })
        ));
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
        assert_eq!(f.state_of(id), "stopped");
    }

    #[test]
    fn a_resume_of_a_ticket_rejected_meanwhile_is_refused_and_takes_no_lock() {
        let (mut f, mut launcher, id) = stopped_agent();
        let spawns = launcher.spawns.len();
        let Action::CheckResume { project, agent, .. } = f.ch('r') else {
            panic!("no CheckResume");
        };
        f.reject_in_db("NS-2");
        f.app
            .check_resume(&project, &agent, ResumeJail::AsConfig, &mut launcher);
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
        assert_eq!(launcher.resumes, [], "nothing resumed");
        assert_eq!(launcher.spawns.len(), spawns);
        assert_eq!(f.state_of(id), "stopped");
        assert!(!agents::lock_path(&f.agents_dir(), &f.session_of(id)).exists());
        assert!(f.app.agent(id).is_none());
    }

    #[test]
    fn an_opening_of_a_ticket_rejected_meanwhile_is_refused_and_stores_nothing() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.select(f.tnode("NS-1"));
        f.g(&mut launcher);
        f.pick(StageType::PoDiscussion);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let Action::OpenAgent {
            variant,
            suggestion,
            project,
            holder,
            kind,
            engine: _,
            log,
            precheck,
            checks,
        } = f.ch('s')
        else {
            panic!("no OpenAgent");
        };
        // Another nick rejects it between the preview and the launch.
        f.reject_in_db("NS-1");
        f.app.open_agent(
            &project,
            &holder,
            Opening::Prompt {
                variant: &variant,
                suggestion: suggestion.as_ref(),
                kind,
                engine: crate::agents::Engine::Claude,
                log: &log,
                checks,
            },
            precheck,
            &mut launcher,
        );
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
        assert_eq!(f.agent_rows(), [], "no row");
        assert_eq!(launcher.spawns, [], "no spawn");
        assert_eq!(f.lock_files(), 0, "no lock");
        assert_eq!(f.stage_of("NS-1"), "rejected", "no advance");
    }

    #[test]
    fn out_of_rejected_by_m_an_agent_opens_and_resumes_again() {
        let (mut f, mut launcher, id) = stopped_agent();
        f.reject_in_db("NS-2");
        f.select(Fixture::anode(id));
        assert!(!f.r(&mut launcher));
        f.stage_in_db("NS-2", TicketStage::TechLeader);
        f.select(Fixture::anode(id));
        assert!(f.r(&mut launcher), "r works again");
        assert_eq!(f.state_of(id), "active");
        assert_eq!(launcher.resumes.len(), 1);
        f.shortcut();
        f.reject_in_db("NS-1");
        f.select(f.tnode("NS-1"));
        assert_eq!(f.ch('g'), Action::None);
        f.stage_in_db("NS-1", TicketStage::Open);
        f.select(f.tnode("NS-1"));
        assert!(
            matches!(f.ch('g'), Action::CheckAgent { .. }),
            "g works again"
        );
    }

    #[test]
    fn an_agent_of_an_epic_opens_with_a_rejected_ticket_in_the_epic() {
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        f.app
            .db
            .set_ticket_epic(f.tnode_id("NS-1"), Some(epic.id))
            .unwrap();
        f.reject_in_db("NS-1");
        f.select(NodeId::Epic(epic.id));
        let mut launcher = FakeLauncher::new(true);
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1, "it opened");
        assert_eq!(f.agent_rows().len(), 1);
        assert_eq!(f.stage_of("NS-1"), "rejected");
    }

    // ---- NS-61: rejecting by m, with the reason and the confirmation ----

    impl Fixture {
        /// The history of the ticket `key` with the reason of each change (NS-61).
        fn reasons_of(&self, key: &str) -> Vec<(String, String, Option<String>)> {
            let id = self.tnode_id(key);
            self.app
                .db
                .list_stage_changes(id)
                .unwrap()
                .into_iter()
                .map(|c| (c.from_stage, c.to_stage, c.reason))
                .collect()
        }

        /// From the node of the ticket `key`: `m`, Rejeitado, the reason typed and Enter (the
        /// confirmation, when the reason passes).
        fn ask_rejection(&mut self, key: &str, reason: &str) {
            self.select(self.tnode(key));
            self.choose_ticket_stage(TicketStage::Rejected);
            assert!(
                matches!(self.app.dialog, Some(Dialog::RejectReason { .. })),
                "{:?}",
                self.app.dialog
            );
            self.type_text(reason);
            assert_eq!(self.key(KeyCode::Enter), Action::None);
        }
    }

    #[test]
    fn rejecting_by_m_asks_the_reason_then_the_confirmation() {
        let (mut f, _) = with_agents();
        f.select(f.tnode("NS-1"));
        let ticket = f.detail().ticket.clone();
        f.choose_ticket_stage(TicketStage::Rejected);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::RejectReason {
                ticket: ticket.clone(),
                input: String::new()
            })
        );
        // Esc in the field changes nothing.
        f.key(KeyCode::Esc);
        assert_eq!(f.app.dialog, None);
        // An empty reason, only blanks, and a long one: refused with the field open.
        f.choose_ticket_stage(TicketStage::Rejected);
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Informe o motivo da rejeição."));
        assert!(matches!(f.app.dialog, Some(Dialog::RejectReason { .. })));
        f.type_text("   ");
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("Informe o motivo da rejeição."));
        f.key(KeyCode::Esc);
        f.ask_rejection("NS-1", &"x".repeat(121));
        assert_eq!(
            f.status(),
            Some("O motivo tem 121 caracteres; o limite é 120.")
        );
        assert_eq!(
            f.app.dialog,
            Some(Dialog::RejectReason {
                ticket: ticket.clone(),
                input: "x".repeat(121)
            }),
            "open, with what was typed"
        );
        f.key(KeyCode::Esc);
        assert_eq!(f.stage_of("NS-1"), "open");
        // The confirmation, with the reason trimmed; any key but s cancels.
        f.ask_rejection("NS-1", "  fora do escopo  ");
        assert_eq!(f.status(), None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmStageChange {
                ticket: ticket.clone(),
                to: TicketStage::Rejected,
                reason: Some("fora do escopo".into()),
                live: Vec::new(),
            })
        );
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.dialog, None);
        f.ask_rejection("NS-1", "fora do escopo");
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.stage_of("NS-1"), "open");
        assert_eq!(f.reasons_of("NS-1"), []);
        // s stores it, with the reason in the history.
        f.ask_rejection("NS-1", "  fora do escopo  ");
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some("Etapa do ticket NS-1: Aberto → Rejeitado.")
        );
        assert_eq!(f.stage_of("NS-1"), "rejected");
        assert_eq!(
            f.reasons_of("NS-1"),
            [(
                "open".into(),
                "rejected".into(),
                Some("fora do escopo".into())
            )]
        );
        // m starts on Rejeitado; Enter on it is the same stage.
        f.ch('m');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { index: 6, .. })
        ));
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some("O ticket NS-1 já está em Rejeitado."));
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseTicketStage { .. })
        ));
        f.key(KeyCode::Esc);
        // Out of Rejeitado by m, to any stage, with no reason.
        f.choose_ticket_stage(TicketStage::Development);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmStageChange {
                ticket: f.detail().ticket.clone(),
                to: TicketStage::Development,
                reason: None,
                live: Vec::new(),
            })
        );
        f.ch('s');
        assert_eq!(f.status(), Some("Etapa do ticket NS-1: Rejeitado → Dev."));
        assert_eq!(
            f.reasons_of("NS-1")[1],
            ("rejected".into(), "development".into(), None)
        );
        // And back to Aberto, from Rejeitado.
        f.ask_rejection("NS-1", "de novo");
        f.ch('s');
        f.choose_ticket_stage(TicketStage::Open);
        f.ch('s');
        assert_eq!(
            f.status(),
            Some("Etapa do ticket NS-1: Rejeitado → Aberto.")
        );
        assert_eq!(f.reasons_of("NS-1").len(), 4);
    }

    // ---- NS-92: the dialog "Instruções do projeto" ----

    fn instructions_view(f: &Fixture) -> InstructionsView {
        match &f.app.dialog {
            Some(Dialog::ProjectInstructions(view)) => (**view).clone(),
            other => panic!("not in the dialog of the instructions: {other:?}"),
        }
    }

    /// From the node of the project: `i`.
    fn open_instructions(f: &mut Fixture) -> InstructionsView {
        f.on_project();
        assert_eq!(f.ch('i'), Action::None);
        instructions_view(f)
    }

    /// Moves the focus of the dialog to `button` and presses Enter.
    fn press_instructions(f: &mut Fixture, button: InstructionsButton) {
        let buttons = instructions_view(f).buttons();
        assert!(buttons.contains(&button), "{button:?} not in {buttons:?}");
        while instructions_view(f).focus != button {
            f.key(KeyCode::Tab);
        }
        assert_eq!(f.key(KeyCode::Enter), Action::None);
    }

    /// Piloto do NS-92: right after "Criar o que falta", the instructions are read again; when a
    /// rule out of `.nick/` (here, `.nick/` in the `.gitignore` of the root) still ignores the
    /// history, the same action says so, with the rule, to fix by hand.
    #[test]
    fn create_missing_warns_at_once_when_git_still_ignores_the_history() {
        let (mut f, p) = with_tickets("proj");
        docs::test_support::git(&p, &["init", "-q"]);
        fs::write(p.join(".gitignore"), ".nick/\n").unwrap();
        open_instructions(&mut f);
        press_instructions(&mut f, InstructionsButton::CreateMissing);
        f.ch('s');
        let status = f.status().unwrap().to_string();
        assert!(status.starts_with("Instruções do projeto: "), "{status}");
        assert!(
            status.ends_with(
                "O .nick/.gitignore tem a linha !HISTORY.md, mas o git ainda ignora o histórico \
                 pela regra .gitignore:1:.nick/: ajuste à mão."
            ),
            "{status}"
        );
        assert!(matches!(f.app.dialog, Some(Dialog::ProjectInstructions(_))));
        // Without the conflict, the message of before, nothing added.
        let (mut f, p) = with_tickets("proj");
        docs::test_support::git(&p, &["init", "-q"]);
        open_instructions(&mut f);
        press_instructions(&mut f, InstructionsButton::CreateMissing);
        f.ch('s');
        assert!(
            !f.status().unwrap().contains("ajuste à mão"),
            "{:?}",
            f.status()
        );
    }

    #[test]
    fn i_on_the_project_opens_the_instructions_and_esc_writes_nothing() {
        let (mut f, p) = with_tickets("proj");
        let before = crate::projects::snapshot::snapshot(&p);
        let view = open_instructions(&mut f);
        assert_eq!(view.project.path, p);
        assert_eq!(view.report, crate::instructions::inspect(&p));
        assert_eq!((view.open_ticket.clone(), view.last.clone()), (None, None));
        assert_eq!(
            view.buttons(),
            [
                InstructionsButton::CreateMissing,
                InstructionsButton::CreateTicket,
                InstructionsButton::Close
            ]
        );
        assert_eq!(view.focus, InstructionsButton::CreateMissing);
        // Tab and the arrows go round the buttons; Esc closes, writing nothing.
        f.key(KeyCode::Tab);
        assert_eq!(
            instructions_view(&f).focus,
            InstructionsButton::CreateTicket
        );
        f.key(KeyCode::Right);
        assert_eq!(instructions_view(&f).focus, InstructionsButton::Close);
        f.key(KeyCode::Right);
        assert_eq!(
            instructions_view(&f).focus,
            InstructionsButton::CreateMissing
        );
        f.key(KeyCode::Left);
        assert_eq!(instructions_view(&f).focus, InstructionsButton::Close);
        f.key(KeyCode::BackTab);
        assert_eq!(
            instructions_view(&f).focus,
            InstructionsButton::CreateTicket
        );
        f.key(KeyCode::Esc);
        assert_eq!(f.app.dialog, None);
        assert_eq!(crate::projects::snapshot::snapshot(&p), before);
        // Fechar closes too, writing nothing; `i` is only of the project node.
        open_instructions(&mut f);
        press_instructions(&mut f, InstructionsButton::Close);
        assert_eq!(f.app.dialog, None);
        assert_eq!(crate::projects::snapshot::snapshot(&p), before);
        f.new_ticket("Um", "NS-1");
        f.select(f.tnode("NS-1"));
        f.ch('i');
        assert!(
            !matches!(f.app.dialog, Some(Dialog::ProjectInstructions(_))),
            "{:?}",
            f.app.dialog
        );
    }

    #[test]
    fn create_missing_asks_first_and_creates_only_what_is_missing() {
        let (mut f, p) = with_tickets("proj");
        fs::write(p.join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
        open_instructions(&mut f);
        press_instructions(&mut f, InstructionsButton::CreateMissing);
        let report = crate::instructions::inspect(&p);
        let items = crate::instructions::missing(&report);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmAdoptInstructions {
                project: instructions_view_project(&f),
                labels: items.iter().map(|item| item.label(&report)).collect(),
                items: items.clone(),
            })
        );
        // Any key but s goes back to the dialog, writing nothing.
        let before = crate::projects::snapshot::snapshot(&p);
        f.ch('n');
        instructions_view(&f);
        assert_eq!(crate::projects::snapshot::snapshot(&p), before);
        press_instructions(&mut f, InstructionsButton::CreateMissing);
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some(
                "Instruções do projeto: AGENTS.md criado; QUALITY.md criado; .nick/HISTORY.md \
                 criado; .nick/.gitignore criado com a linha !HISTORY.md."
            )
        );
        assert_eq!(
            fs::read_to_string(p.join("CLAUDE.md")).unwrap(),
            "@AGENTS.md\n"
        );
        // The dialog again, read now: in day, the ticket of cleanup and Fechar (NS-94, D10).
        let view = instructions_view(&f);
        assert_eq!(view.report, crate::instructions::inspect(&p));
        assert_eq!(
            view.buttons(),
            [InstructionsButton::CreateTicket, InstructionsButton::Close]
        );
    }

    /// The project of the dialog of the confirmation (or of the instructions).
    fn instructions_view_project(f: &Fixture) -> Project {
        f.app.selected_project().unwrap().clone()
    }

    #[test]
    fn the_ticket_of_migration_is_created_marked_with_its_before_and_focused() {
        let (mut f, p) = with_tickets("proj");
        fs::write(p.join("CLAUDE.md"), "regra própria\n").unwrap();
        let view = open_instructions(&mut f);
        // A CLAUDE.md of its own: no AGENTS.md offered (decision of 2026-12-22).
        assert_eq!(
            crate::instructions::missing(&view.report),
            [
                crate::instructions::Item::Quality,
                crate::instructions::Item::History,
                crate::instructions::Item::HistoryLine
            ]
        );
        press_instructions(&mut f, InstructionsButton::CreateTicket);
        let project = instructions_view_project(&f);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmMigrationTicket {
                project: project.clone(),
                kind: crate::tickets::InstructionKind::Migration,
            })
        );
        // n creates nothing, back to the dialog.
        f.ch('n');
        instructions_view(&f);
        assert_eq!(f.app.db.open_instruction_ticket(project.id).unwrap(), None);
        press_instructions(&mut f, InstructionsButton::CreateTicket);
        let before = crate::instructions::fingerprint(&crate::instructions::inspect(&p));
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(f.app.dialog, None);
        let ticket = f
            .app
            .db
            .open_instruction_ticket(project.id)
            .unwrap()
            .unwrap();
        assert_eq!(ticket.title, tickets::INSTRUCTION_TICKET_TITLE);
        // NS-94, D12: the bar has the counts of the validation before.
        assert_eq!(
            f.status().unwrap(),
            format!(
                "{} Validação antes: 5 falhas, 0 avisos.",
                tickets::created_message(&ticket)
            )
        );
        assert_eq!(f.app.selected, NodeId::Ticket(ticket.id), "focused");
        let stored: String = f
            .app
            .db
            .connection()
            .query_row(
                "SELECT before FROM instruction_cleanups WHERE ticket_id = ?1",
                [ticket.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, before.to_json());
        // With it open: its ID in place of the button, never a second one.
        let view = open_instructions(&mut f);
        assert_eq!(view.open_ticket.as_deref(), Some(ticket.key.as_str()));
        assert_eq!(
            view.buttons(),
            [InstructionsButton::CreateMissing, InstructionsButton::Close]
        );
        // A confirmation open when another nick created one: refused, nothing created.
        f.app.dialog = Some(Dialog::ConfirmMigrationTicket {
            project: project.clone(),
            kind: crate::tickets::InstructionKind::Migration,
        });
        f.ch('s');
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "O projeto já tem o ticket de migração {} aberto. Nada foi criado.",
                    ticket.key
                )
                .as_str()
            )
        );
        assert_eq!(f.app.db.list_tickets(project.id, true).unwrap().len(), 1);
    }

    /// Done, the ticket is no longer open: the button comes back while the check fails, and the
    /// last cleanup shows.
    #[test]
    fn the_dialog_shows_the_last_cleanup_and_offers_a_new_ticket_after_done() {
        let (mut f, p, key) = with_instruction_ticket();
        adopt_all(&p);
        move_to(&mut f, &key, TicketStage::Done);
        let view = open_instructions(&mut f);
        assert_eq!(view.open_ticket, None);
        assert_eq!(
            view.last.as_ref().map(|c| c.ticket_key.as_str()),
            Some(key.as_str())
        );
        // NS-94, D10: the next one is a ticket of cleanup.
        assert_eq!(
            view.buttons(),
            [InstructionsButton::CreateTicket, InstructionsButton::Close]
        );
        assert_eq!(view.ticket_kind(), tickets::InstructionKind::Cleanup);
        f.key(KeyCode::Esc);
        fs::write(p.join("CLAUDE.md"), "regra nova\n").unwrap();
        let view = open_instructions(&mut f);
        assert_eq!(
            view.buttons(),
            [InstructionsButton::CreateTicket, InstructionsButton::Close]
        );
    }

    // ---- NS-94: the ticket of cleanup ----

    /// A project that follows the standard and has no cleanup: the button is of cleanup (D10);
    /// the ticket is created with its kind, the check before goes to the database and to
    /// `validacao-antes.txt`, and the bar has the counts (D12).
    #[test]
    fn the_ticket_of_cleanup_is_created_with_the_check_before() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        let view = open_instructions(&mut f);
        assert!(crate::instructions::check(&view.report).is_empty());
        assert_eq!(view.ticket_kind(), tickets::InstructionKind::Cleanup);
        assert_eq!(
            view.buttons(),
            [InstructionsButton::CreateTicket, InstructionsButton::Close]
        );
        press_instructions(&mut f, InstructionsButton::CreateTicket);
        let project = instructions_view_project(&f);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmMigrationTicket {
                project: project.clone(),
                kind: tickets::InstructionKind::Cleanup,
            })
        );
        let (text, _) = crate::instructions::validation_text(&crate::instructions::inspect(&p));
        assert_eq!(f.ch('s'), Action::None);
        let ticket = f
            .app
            .db
            .open_instruction_ticket(project.id)
            .unwrap()
            .unwrap();
        assert_eq!(ticket.title, tickets::CLEANUP_TICKET_TITLE);
        assert_eq!(
            f.app.db.instruction_kind(ticket.id).unwrap(),
            Some(tickets::InstructionKind::Cleanup)
        );
        assert_eq!(
            f.status().unwrap(),
            format!(
                "{} Validação antes: 0 falhas, 0 avisos.",
                tickets::created_message(&ticket)
            )
        );
        let stored: Option<String> = f
            .app
            .db
            .connection()
            .query_row(
                "SELECT before_check FROM instruction_cleanups WHERE ticket_id = ?1",
                [ticket.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored.as_deref(), Some(text.as_str()));
        let file = p.join(format!(".nick/docs/{}/validacao-antes.txt", ticket.key));
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        // With it open, no second ticket of any kind.
        let view = open_instructions(&mut f);
        assert_eq!(view.buttons(), [InstructionsButton::Close]);
        // Its ID edited: the folder goes with the validation.
        f.key(KeyCode::Esc);
        f.select(f.tnode(&ticket.key));
        f.ch('i');
        for _ in 0..ticket.key.len() {
            f.key(KeyCode::Backspace);
        }
        for c in "NS-7".chars() {
            f.ch(c);
        }
        f.key(KeyCode::Enter);
        f.ch('s');
        assert!(!file.exists());
        assert_eq!(
            fs::read_to_string(p.join(".nick/docs/NS-7/validacao-antes.txt")).unwrap(),
            text
        );
    }

    /// A failure to write the `.txt` is a note on the bar: the ticket is created all the same.
    #[test]
    fn a_failure_to_write_the_check_before_is_a_note() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        fs::write(p.join(".nick/docs"), "não é pasta").unwrap();
        open_instructions(&mut f);
        press_instructions(&mut f, InstructionsButton::CreateTicket);
        f.ch('s');
        let project = instructions_view_project(&f);
        let ticket = f
            .app
            .db
            .open_instruction_ticket(project.id)
            .unwrap()
            .unwrap();
        let status = f.status().unwrap().to_string();
        let expected = format!(
            "{} Validação antes: 0 falhas, 0 avisos. Não consegui gravar \
             .nick/docs/{}/validacao-antes.txt: ",
            tickets::created_message(&ticket),
            ticket.key
        );
        assert!(status.starts_with(&expected), "{status}");
    }

    /// The Tech Leader of a ticket of cleanup opens with the brief of the cleanup, and the nick
    /// writes the standard and the templates of quality to the folder of the ticket.
    #[test]
    fn the_form_of_the_tech_leader_of_a_cleanup_comes_with_its_brief() {
        let (mut f, p) = with_agents();
        let ticket = f.ticket_of("NS-1");
        f.app
            .db
            .connection()
            .execute(
                "INSERT INTO instruction_cleanups (ticket_id, project_id, created_at, before, \
                 kind) VALUES (?1, ?2, '2026-12-23T00:00:00Z', '{}', 'cleanup')",
                [ticket.id, ticket.project_id],
            )
            .unwrap();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.open_session_choice(StageType::TechLeader);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        let Some(Dialog::StageForm { values, .. }) = &f.app.dialog else {
            panic!("{:?}", f.app.dialog)
        };
        assert_eq!(values[1], ticket.title);
        assert_eq!(values[2], tickets::InstructionKind::Cleanup.brief());
        assert_eq!(
            fs::read_to_string(p.join(".nick/docs/NS-1/instrucoes.md")).unwrap(),
            crate::instructions::STANDARD_TEMPLATE
        );
        assert!(p.join(".nick/docs/NS-1/qualidade.md").is_file());
    }

    /// After the config of a new project is created, the dialog opens (D1); Esc writes nothing.
    #[test]
    fn the_dialog_opens_after_the_config_is_created() {
        let (mut f, bare) = create_form();
        f.save_form();
        let view = instructions_view(&f);
        assert_eq!(view.project.path, bare);
        assert!(f.status().unwrap().contains("Projeto criado em"));
        let before = crate::projects::snapshot::snapshot(&bare);
        f.key(KeyCode::Esc);
        assert_eq!(f.app.dialog, None);
        assert_eq!(crate::projects::snapshot::snapshot(&bare), before);
    }

    // ---- NS-92: the Done of a ticket of migration of the instructions ----

    /// A project with a ticket of migration (marked, before `{}`: nothing of the standard then)
    /// and a common one, `NS-1`; the marked one selected.
    fn with_instruction_ticket() -> (Fixture, PathBuf, String) {
        let (mut f, p) = with_tickets("proj");
        f.new_ticket("Comum", "NS-1");
        let project = f.app.selected_project().unwrap().id;
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project,
            tickets::InstructionKind::Migration,
            "{}",
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        f.select(f.tnode(&ticket.key));
        (f, p, ticket.key)
    }

    /// The project follows the standard (the four files and the line).
    fn adopt_all(p: &Path) {
        use crate::instructions::Item;
        docs::adopt_instructions(
            p,
            &[
                Item::Agents,
                Item::Claude,
                Item::Quality,
                Item::History,
                Item::HistoryLine,
            ],
        )
        .unwrap();
    }

    fn move_to(f: &mut Fixture, key: &str, to: TicketStage) {
        f.select(f.tnode(key));
        f.choose_ticket_stage(to);
        assert!(
            matches!(f.app.dialog, Some(Dialog::ConfirmStageChange { .. })),
            "{:?}",
            f.app.dialog
        );
        f.ch('s');
    }

    #[test]
    fn the_done_of_a_marked_ticket_that_passes_the_check_records_the_cleanup() {
        let (mut f, p, key) = with_instruction_ticket();
        adopt_all(&p);
        move_to(&mut f, &key, TicketStage::Done);
        let after = crate::instructions::fingerprint(&crate::instructions::inspect(&p));
        // NS-94, D13: the reduction and the consumption (none collected in the test).
        assert_eq!(
            f.status().unwrap(),
            format!(
                "Etapa do ticket {key}: Aberto → Concluído. Limpeza das instruções registrada: \
                 0,0 KiB → {}; consumo ainda sem dados.",
                crate::instructions::kib(after.total())
            )
        );
        let project = f.app.selected_project().unwrap().id;
        let record = f.app.db.last_instruction_cleanup(project).unwrap().unwrap();
        assert_eq!((record.ticket_key, record.before), (key, "{}".to_string()));
        assert_eq!(
            crate::instructions::Snapshot::from_json(&record.after),
            Some(after)
        );
    }

    #[test]
    fn the_done_of_a_marked_ticket_that_fails_the_check_records_nothing_and_says_why() {
        let (mut f, _p, key) = with_instruction_ticket();
        move_to(&mut f, &key, TicketStage::Done);
        assert_eq!(
            f.status().unwrap(),
            format!(
                "Etapa do ticket {key}: Aberto → Concluído. Limpeza das instruções não \
                 registrada: Falta o AGENTS.md na raiz do projeto (e mais 3)."
            )
        );
        assert_eq!(f.stage_of(&key), "done", "the operator decides: it is done");
        let project = f.app.selected_project().unwrap().id;
        assert_eq!(f.app.db.last_instruction_cleanup(project).unwrap(), None);
    }

    #[test]
    fn leaving_done_annuls_the_record_and_rejected_records_nothing() {
        let (mut f, p, key) = with_instruction_ticket();
        adopt_all(&p);
        move_to(&mut f, &key, TicketStage::Done);
        let project = f.app.selected_project().unwrap().id;
        assert!(
            f.app
                .db
                .last_instruction_cleanup(project)
                .unwrap()
                .is_some()
        );
        move_to(&mut f, &key, TicketStage::Development);
        assert_eq!(
            f.status().unwrap(),
            format!(
                "Etapa do ticket {key}: Concluído → Dev. Limpeza das instruções anulada: o \
                 ticket saiu de Concluído."
            )
        );
        assert_eq!(f.app.db.last_instruction_cleanup(project).unwrap(), None);
        // Rejected never records, even with the check passing.
        f.ask_rejection(&key, "não precisa");
        f.ch('s');
        assert_eq!(
            f.status().unwrap(),
            format!("Etapa do ticket {key}: Dev → Rejeitado.")
        );
        assert_eq!(f.app.db.last_instruction_cleanup(project).unwrap(), None);
        // A Done without record left: nothing to annul, the message of today.
        let (mut f, _p, key) = with_instruction_ticket();
        move_to(&mut f, &key, TicketStage::Done);
        move_to(&mut f, &key, TicketStage::Review);
        assert_eq!(
            f.status().unwrap(),
            format!("Etapa do ticket {key}: Concluído → Review.")
        );
    }

    /// NS-94: a ticket of cleanup with no change in the files and the validation passing: the
    /// cleanup is recorded with the check after, in the database and in `validacao-depois.txt`,
    /// and the alert "never done" goes away.
    #[test]
    fn the_done_of_a_cleanup_with_no_change_records_it_with_the_check_after() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        let project = f.app.selected_project().unwrap().clone();
        let report = crate::instructions::inspect(&p);
        let limits = crate::instructions::Limits::default();
        assert_eq!(
            crate::instructions::alert(&report, None, "2026-12-24", &limits),
            Some(vec![crate::instructions::Reason::Never])
        );
        let before = crate::instructions::fingerprint(&report);
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project.id,
            tickets::InstructionKind::Cleanup,
            &before.to_json(),
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        move_to(&mut f, &ticket.key, TicketStage::Done);
        let (text, _) = crate::instructions::validation_text(&report);
        let total = crate::instructions::kib(before.total());
        assert_eq!(
            f.status().unwrap(),
            format!(
                "Etapa do ticket {}: Aberto → Concluído. Limpeza das instruções registrada: \
                 {total} → {total} (0%); consumo ainda sem dados.",
                ticket.key
            )
        );
        let record = f
            .app
            .db
            .last_instruction_cleanup(project.id)
            .unwrap()
            .unwrap();
        assert_eq!(record.after_check.as_deref(), Some(text.as_str()));
        assert_eq!(
            fs::read_to_string(p.join(format!(".nick/docs/{}/validacao-depois.txt", ticket.key)))
                .unwrap(),
            text
        );
        assert_eq!(
            crate::instructions::alert(&report, Some(&record), "2026-12-24", &limits),
            None
        );
    }

    /// NS-94: the validation failing, nothing recorded and the message of the NS-92 stays; no
    /// `validacao-depois.txt`.
    #[test]
    fn the_done_of_a_cleanup_that_fails_records_nothing() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        let project = f.app.selected_project().unwrap().clone();
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project.id,
            tickets::InstructionKind::Cleanup,
            "{}",
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        fs::remove_file(p.join("QUALITY.md")).unwrap();
        move_to(&mut f, &ticket.key, TicketStage::Done);
        assert_eq!(
            f.status().unwrap(),
            format!(
                "Etapa do ticket {}: Aberto → Concluído. Limpeza das instruções não \
                 registrada: Falta o QUALITY.md na raiz do projeto.",
                ticket.key
            )
        );
        assert_eq!(f.app.db.last_instruction_cleanup(project.id).unwrap(), None);
        assert!(
            !p.join(format!(".nick/docs/{}/validacao-depois.txt", ticket.key))
                .exists()
        );
    }

    // ---- NS-94, passo 7: o alerta no painel, na ajuda e no diálogo ----

    fn instructions_alert_of(f: &Fixture) -> Option<String> {
        let id = f.app.selected_project().unwrap().id;
        f.app.project_row(id).unwrap().instructions_alert.clone()
    }

    /// Adopts the standard and finishes a ticket of cleanup on it (the cleanup recorded today).
    fn clean_once(f: &mut Fixture, p: &Path) -> Ticket {
        adopt_all(p);
        let project = f.app.selected_project().unwrap().clone();
        let before = crate::instructions::fingerprint(&crate::instructions::inspect(p));
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project.id,
            tickets::InstructionKind::Cleanup,
            &before.to_json(),
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        move_to(f, &ticket.key, TicketStage::Done);
        assert!(
            f.status()
                .unwrap()
                .contains("Limpeza das instruções registrada"),
            "{:?}",
            f.status()
        );
        ticket
    }

    /// Review of the NS-94, 2: the dialog knows the kind of the ticket open, from the database.
    #[test]
    fn the_dialog_knows_the_kind_of_the_ticket_open() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        let project = f.app.selected_project().unwrap().clone();
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project.id,
            tickets::InstructionKind::Cleanup,
            "{}",
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        let view = open_instructions(&mut f);
        assert_eq!(view.open_ticket.as_deref(), Some(ticket.key.as_str()));
        assert_eq!(view.open_kind, tickets::InstructionKind::Cleanup);
    }

    /// Review 2 of the NS-94, 1: an error of the database reading the kind of the ticket open is
    /// said on the bar, as the other readings of the dialog; never a guessed kind.
    #[test]
    fn an_error_reading_the_kind_of_the_ticket_open_is_said() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        let project = f.app.selected_project().unwrap().clone();
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project.id,
            tickets::InstructionKind::Cleanup,
            "{}",
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        f.app
            .db
            .connection()
            .execute_batch(&format!(
                "PRAGMA ignore_check_constraints = ON; \
                 UPDATE instruction_cleanups SET kind = X'00' WHERE ticket_id = {}; \
                 PRAGMA ignore_check_constraints = OFF;",
                ticket.id
            ))
            .unwrap();
        let err = f.app.db.instruction_kind(ticket.id).unwrap_err();
        f.on_project();
        assert_eq!(f.ch('i'), Action::None);
        assert!(
            !matches!(f.app.dialog, Some(Dialog::ProjectInstructions(_))),
            "{:?}",
            f.app.dialog
        );
        assert_eq!(f.status(), Some(projects::db_error_message(&err).as_str()));
    }

    /// Review 2 of the NS-94: an error reading the last cleanup for the alert is said on the bar,
    /// never taken as "nunca foi feita".
    #[test]
    fn an_error_reading_the_last_cleanup_for_the_alert_is_said() {
        let (mut f, p) = with_tickets("proj");
        let ticket = clean_once(&mut f, &p);
        f.app
            .db
            .connection()
            .execute_batch(&format!(
                "PRAGMA ignore_check_constraints = ON; \
                 UPDATE instruction_cleanups SET kind = X'00' WHERE ticket_id = {}; \
                 PRAGMA ignore_check_constraints = OFF;",
                ticket.id
            ))
            .unwrap();
        let project = f.app.selected_project().unwrap().id;
        let err = f.app.db.last_instruction_cleanup(project).unwrap_err();
        f.app.read_all_configs();
        assert_eq!(instructions_alert_of(&f), None);
        assert_eq!(f.status(), Some(projects::db_error_message(&err).as_str()));
    }

    /// Review 2 of the NS-94: an error reading the consumption is said at the Done and in the
    /// dialog, never taken as "sem dados".
    #[test]
    fn an_error_reading_the_consumption_is_said() {
        let (mut f, p) = with_tickets("proj");
        adopt_all(&p);
        let project = f.app.selected_project().unwrap().clone();
        let ticket = tickets::create_instruction_ticket(
            &f.app.db,
            project.id,
            tickets::InstructionKind::Cleanup,
            "{}",
            "",
        )
        .unwrap();
        f.app.refresh_tree();
        f.app
            .db
            .connection()
            .execute_batch("DROP TABLE usage_calls;")
            .unwrap();
        let err = f
            .app
            .db
            .usage_report(NodeId::Ticket(ticket.id), None)
            .unwrap_err();
        let read = format!(
            "não lido ({})",
            projects::db_error_message(&err).trim_end_matches('.')
        );
        move_to(&mut f, &ticket.key, TicketStage::Done);
        let status = f.status().unwrap().to_string();
        assert!(status.ends_with(&format!("; consumo {read}.")), "{status}");
        let view = open_instructions(&mut f);
        assert_eq!(view.consumption, Some(read));
    }

    /// A project that never had a cleanup has the alert on its row (D8), read with its config.
    #[test]
    fn a_project_never_cleaned_has_the_alert_on_its_row() {
        let (f, _p) = with_tickets("proj");
        assert_eq!(
            instructions_alert_of(&f).as_deref(),
            Some("Limpeza das instruções nunca foi feita.")
        );
    }

    /// The Done of a cleanup puts the alert out; it is never read at each key (NS-53): the days
    /// passing show only when the dialog opens.
    #[test]
    fn the_alert_is_read_at_the_done_and_at_the_dialog_never_at_each_key() {
        let (mut f, p) = with_tickets("proj");
        f.app.today = Some("2026-12-24".into());
        clean_once(&mut f, &p);
        assert_eq!(instructions_alert_of(&f), None);
        let today = &crate::usage::utc_text(
            i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            )
            .unwrap(),
        )[..10];
        let later = crate::usage::utc_text(
            crate::instructions::days_between("1970-01-01", today).unwrap() * 86_400 + 100 * 86_400,
        );
        f.app.today = Some(later[..10].to_string());
        f.on_project();
        f.key(KeyCode::Down);
        f.key(KeyCode::Up);
        assert_eq!(instructions_alert_of(&f), None, "never at each key");
        let view = open_instructions(&mut f);
        let alert = Some("Faz 100 dias desde a última limpeza (limite: 90).".to_string());
        assert_eq!(view.alert, alert);
        assert_eq!(instructions_alert_of(&f), alert);
        assert_eq!(view.consumption, None);
    }

    /// The limits come from the same reading of the config (D7): the reader runs once.
    #[test]
    fn the_limits_of_the_alert_come_from_the_reading_of_the_config() {
        let (mut f, p) = with_tickets("proj");
        clean_once(&mut f, &p);
        let reads = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = reads.clone();
        f.app.config_reader = Box::new(move |_| {
            counter.set(counter.get() + 1);
            Ok(ProjectConfig {
                bytes: b"INSTRUCTIONS_CLEANUP_GROWTH=\"1\"\nINSTRUCTIONS_CLEANUP_DAYS=\"x\"\n"
                    .to_vec(),
                values: Vec::new(),
                missing: Vec::new(),
                jira_url: None,
            })
        });
        fs::write(p.join("ABOUT.md"), "a".repeat(9_000)).unwrap();
        f.app.read_all_configs();
        assert_eq!(reads.get(), 1);
        let alert = instructions_alert_of(&f).unwrap();
        assert!(
            alert.starts_with("As instruções cresceram ")
                && alert.ends_with(
                    "% desde a última limpeza (limite: 1%). Limite inválido no nick.conf; usando \
                     o padrão."
                ),
            "{alert}"
        );
    }

    /// A common ticket keeps the message of today, even in a project that follows the standard.
    #[test]
    fn a_common_ticket_keeps_the_message_of_today() {
        let (mut f, p, _) = with_instruction_ticket();
        adopt_all(&p);
        move_to(&mut f, "NS-1", TicketStage::Done);
        assert_eq!(
            f.status(),
            Some("Etapa do ticket NS-1: Aberto → Concluído.")
        );
        move_to(&mut f, "NS-1", TicketStage::Po);
        assert_eq!(f.status(), Some("Etapa do ticket NS-1: Concluído → PO."));
        let project = f.app.selected_project().unwrap().id;
        assert_eq!(f.app.db.last_instruction_cleanup(project).unwrap(), None);
    }

    #[test]
    fn rejecting_is_refused_with_an_agent_active_in_another_nick_at_the_choice_and_at_the_s() {
        let (mut f, _) = with_agents();
        let refusal = "O ticket NS-1 tem agente ativo em outro nick. Encerre os agentes dele lá \
                       antes de rejeitar o ticket.";
        let other = f.foreign_agent("NS-1", "s-other");
        f.select(f.tnode("NS-1"));
        f.choose_ticket_stage(TicketStage::Rejected);
        assert_eq!(f.status(), Some(refusal));
        assert!(
            matches!(f.app.dialog, Some(Dialog::ChooseTicketStage { .. })),
            "the dialog of the stages stays open"
        );
        f.key(KeyCode::Esc);
        // A stopped agent does not matter.
        f.app.db.stop_agent(other).unwrap();
        f.ask_rejection("NS-1", "não vale");
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmStageChange { .. })
        ));
        // Another nick opens one meanwhile: refused at the s, nothing stored.
        f.app
            .db
            .insert_agent(
                Owner::Ticket(f.tnode_id("NS-1")),
                "po",
                "claude",
                "s-other-2",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(f.status(), Some(refusal));
        assert_eq!(f.stage_of("NS-1"), "open");
        assert_eq!(f.reasons_of("NS-1"), []);
        // The other stages do not check it.
        f.choose_ticket_stage(TicketStage::Po);
        f.ch('s');
        assert_eq!(f.stage_of("NS-1"), "po");
    }

    #[test]
    fn rejecting_with_live_agents_warns_writes_first_and_then_ends_them() {
        let (mut f, mut launcher) = running();
        let first = launcher.ids[0];
        f.shortcut();
        f.ask_rejection("NS-2", "não vale");
        let ticket = f.app.db.get_ticket(f.tnode_id("NS-2")).unwrap().unwrap();
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmStageChange {
                ticket,
                to: TicketStage::Rejected,
                reason: Some("não vale".into()),
                live: vec![(first, TL_NAME.into())],
            })
        );
        let message = "Etapa do ticket NS-2: Tech Leader → Rejeitado.";
        assert_eq!(
            f.ch('s'),
            Action::EndRejectedAgents {
                agents: vec![first],
                message: message.into(),
            }
        );
        // The stage is written before the loop ends the agent.
        assert_eq!(f.stage_of("NS-2"), "rejected");
        assert!(
            f.app.agent(first).is_some(),
            "still live until the loop ends it"
        );
        let session = f.session_of(first);
        f.app.end_agents_of_rejected(&[first], message.into());
        assert_eq!(
            f.status(),
            Some(
                "Etapa do ticket NS-2: Tech Leader → Rejeitado. O agente proj · Tech Leader · \
                 NS-2 foi encerrado."
            )
        );
        assert!(f.app.agent(first).is_none());
        assert_eq!(f.state_of(first), "stopped");
        assert!(!agents::lock_path(&f.agents_dir(), &session).exists());
        // The resume is refused while it is rejected.
        f.select(Fixture::anode(first));
        assert!(!f.r(&mut launcher));
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
    }

    #[test]
    fn rejecting_with_two_live_agents_ends_both_and_says_how_many() {
        let (mut f, mut launcher) = running();
        f.shortcut();
        f.select(f.tnode("NS-2"));
        f.open_kind(StageType::Review, &mut launcher);
        let ids = launcher.ids.clone();
        assert_eq!(ids.len(), 2);
        f.shortcut();
        f.ask_rejection("NS-2", "não vale");
        let Some(Dialog::ConfirmStageChange { live, .. }) = &f.app.dialog else {
            panic!("{:?}", f.app.dialog);
        };
        assert_eq!(
            live.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            ids,
            "both, in the order they were opened"
        );
        let Action::EndRejectedAgents { agents, message } = f.ch('s') else {
            panic!("no EndRejectedAgents");
        };
        assert_eq!(agents, ids);
        f.app.end_agents_of_rejected(&agents, message);
        assert_eq!(
            f.status(),
            Some(
                "Etapa do ticket NS-2: Review → Rejeitado. Os 2 agentes vivos dele foram encerrados."
            )
        );
        assert!(ids.iter().all(|id| f.app.agent(*id).is_none()));
    }

    #[test]
    fn a_failing_write_of_the_rejection_ends_no_agent() {
        let (mut f, launcher) = running();
        let first = launcher.ids[0];
        f.shortcut();
        f.ask_rejection("NS-2", "não vale");
        // Another nick moves the stage between the dialog and the s.
        f.stage_in_db("NS-2", TicketStage::Development);
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some("A etapa do ticket NS-2 mudou em outro nick. Nada foi gravado.")
        );
        assert!(f.app.agent(first).is_some(), "still live");
        assert_eq!(f.stage_of("NS-2"), "development");
    }

    #[test]
    fn another_stage_with_a_live_agent_ends_nothing() {
        let (mut f, launcher) = running();
        let first = launcher.ids[0];
        f.shortcut();
        f.select(f.tnode("NS-2"));
        f.choose_ticket_stage(TicketStage::Done);
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(f.stage_of("NS-2"), "done");
        assert!(f.app.agent(first).is_some());
    }

    // ---- NS-62: link a session of claude opened out of the nick ----

    /// A session pasted by the operator, and the last session of its chain when it moved.
    const LINK_ID: &str = "1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e";
    const LINK_LATEST: &str = "1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5f";

    /// A ready answer of `--link-check`, of `latest` changed `age` seconds ago.
    fn ready(latest: &str, age: u64) -> Result<LinkCheck, String> {
        Ok(LinkCheck::Ready {
            latest: latest.to_string(),
            age,
        })
    }

    impl Fixture {
        /// The type and the selected line of the choice of the session.
        fn session_choice(&self) -> (StageType, usize) {
            match &self.app.dialog {
                Some(Dialog::ChooseSession { kind, index, .. }) => (*kind, *index),
                other => panic!("not in the choice of the session: {other:?}"),
            }
        }

        /// The text of the field of the session to link.
        fn link_input(&self) -> String {
            match &self.app.dialog {
                Some(Dialog::LinkSession { input, .. }) => input.clone(),
                other => panic!("not in the field of the link: {other:?}"),
            }
        }

        /// From the menu, ↓ until `kind` and Enter, then Enter on `Claude` (NS-70: the step
        /// Motor): the choice of the session, `Sessão nova` selected.
        fn open_session_choice(&mut self, kind: StageType) {
            self.open_engine_step(kind);
            assert_eq!(self.key(KeyCode::Enter), Action::None);
            assert_eq!(self.session_choice(), (kind, 0));
        }

        /// `g`, the type `kind`, `Vincular sessão existente`: the empty field.
        fn open_link_field(&mut self, kind: StageType, launcher: &mut FakeLauncher) {
            self.g(launcher);
            self.open_session_choice(kind);
            self.key(KeyCode::Down);
            assert_eq!(self.key(KeyCode::Enter), Action::None);
            assert_eq!(self.link_input(), "");
        }

        /// Pastes `pasted` in the field (since the NS-67 a paste arrives whole, `handle_paste`:
        /// one line, each line break and tab a space) and Enter: the action.
        fn paste_link(&mut self, pasted: &str) -> Action {
            assert_eq!(self.app.handle_paste(pasted), Action::None);
            self.key(KeyCode::Enter)
        }

        /// `Action::CheckLink` carried out with `launcher`, as the loop does.
        fn run_link(&mut self, action: Action, launcher: &mut FakeLauncher) {
            let Action::CheckLink {
                engine,
                suggestion,
                project,
                holder,
                kind,
                session,
                precheck,
            } = action
            else {
                panic!("no CheckLink: {action:?} {:?}", self.app.dialog);
            };
            self.app.check_link(
                &project, &holder, kind, engine, &session, precheck, suggestion, launcher,
            );
        }

        /// The whole link of `session` with the type `kind`, up to the check of the launcher.
        fn link(&mut self, kind: StageType, session: &str, launcher: &mut FakeLauncher) {
            self.open_link_field(kind, launcher);
            let action = self.paste_link(session);
            self.run_link(action, launcher);
        }

        /// `Action::OpenLinked` carried out with `launcher`, as the loop does.
        fn run_linked(&mut self, action: Action, launcher: &mut FakeLauncher) {
            let Action::OpenLinked {
                engine,
                suggestion,
                project,
                holder,
                kind,
                session,
                latest,
                precheck,
            } = action
            else {
                panic!("no OpenLinked: {action:?}");
            };
            let opening = Opening::Linked {
                engine,
                suggestion: suggestion.as_ref(),
                stage: kind.stage(),
                session: &session,
                latest: &latest,
            };
            self.app
                .open_agent(&project, &holder, opening, precheck, launcher);
        }
    }

    #[test]
    fn enter_on_a_type_opens_the_choice_of_the_session_with_a_new_one_selected() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.key(KeyCode::Down);
        let kind = StageType::TechLeader;
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        // NS-70: the step Motor between them, Enter on Claude.
        assert_eq!(f.engine_step().0, kind);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.session_choice(), (kind, 0), "Sessão nova selected");
        for (code, expected) in [
            (KeyCode::Down, 1),
            (KeyCode::Down, 1),
            (KeyCode::Up, 0),
            (KeyCode::Up, 0),
            (KeyCode::Char('j'), 1),
            (KeyCode::Char('k'), 0),
        ] {
            f.key(code);
            assert_eq!(f.session_choice(), (kind, expected), "{code:?}");
        }
        // q does not quit it, and Esc closes it writing nothing.
        assert_eq!(f.ch('q'), Action::None);
        assert_eq!(f.session_choice(), (kind, 0));
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.agent_rows(), [], "nothing stored");
        assert!(launcher.renders.is_empty() && launcher.link_checks.is_empty());
    }

    /// `Sessão nova` opens the form exactly as the Enter on the type opened it before the NS-62:
    /// NS-92: the form of the Tech Leader of the ticket of migration comes with its title and
    /// the brief of the migration (editable); a common ticket and the other stages stay as
    /// before.
    #[test]
    fn the_form_of_the_tech_leader_of_a_migration_comes_filled() {
        for kind in [
            StageType::TechLeader,
            StageType::TechLeaderJira,
            StageType::Development,
        ] {
            for marked in [true, false] {
                let (mut f, p) = with_agents();
                let ticket = f.ticket_of("NS-1");
                if marked {
                    f.app
                        .db
                        .connection()
                        .execute(
                            "INSERT INTO instruction_cleanups (ticket_id, project_id, created_at, \
                             before) VALUES (?1, ?2, '2026-12-23T00:00:00Z', '{}')",
                            [ticket.id, ticket.project_id],
                        )
                        .unwrap();
                }
                fs::write(p.join("run.sh"), "").unwrap();
                f.app.config_reader = Box::new(|_| {
                    Ok(ProjectConfig {
                        bytes: Vec::new(),
                        values: vec![("STACK_DESCRIPTION", b"Django e PostgreSQL".to_vec())],
                        missing: Vec::new(),
                        jira_url: None,
                    })
                });
                let mut launcher = FakeLauncher::new(false);
                launcher.check = Ok(Precheck {
                    jail: false,
                    jira: true,
                    sentry: false,
                    jira_url: Some("https://x.atlassian.net".into()),
                    warning: None,
                });
                f.g(&mut launcher);
                f.open_session_choice(kind);
                assert_eq!(f.key(KeyCode::Enter), Action::None);
                let Some(Dialog::StageForm { values, .. }) = &f.app.dialog else {
                    panic!("{kind:?}: {:?}", f.app.dialog)
                };
                let link = tickets::jira_link(Some("https://x.atlassian.net"), "NS-1", false);
                let mut expected = kind.initial_values("NS-1", link.as_deref());
                if marked {
                    match kind {
                        StageType::TechLeader => {
                            expected[1] = ticket.title.clone();
                            expected[2] = tickets::migration_brief();
                        }
                        StageType::TechLeaderJira => {
                            expected[1] = tickets::migration_brief();
                        }
                        _ => {}
                    }
                }
                assert_eq!(values, &expected, "{kind:?} marked={marked}");
                // The standard goes to the folder of the ticket with the brief of the Tech
                // Leader, from this nick (piloto do siga): only for a marked ticket.
                let standard = p.join(".nick/docs/NS-1/instrucoes.md");
                let tech_leader = matches!(kind, StageType::TechLeader | StageType::TechLeaderJira);
                assert_eq!(
                    fs::read_to_string(&standard).ok().as_deref(),
                    (marked && tech_leader).then_some(crate::instructions::STANDARD_TEMPLATE),
                    "{kind:?} marked={marked}"
                );
                // With it, the templates of quality of the stacks of the project (STACK_DESCRIPTION
                // and files), and the warnings of the choice on the bar.
                let quality = fs::read_to_string(p.join(".nick/docs/NS-1/qualidade.md")).ok();
                let selection = crate::stacks::select(&p, "Django e PostgreSQL");
                assert_eq!(
                    quality,
                    (marked && tech_leader).then(|| crate::stacks::document(&selection)),
                    "{kind:?} marked={marked}"
                );
                if marked && tech_leader {
                    assert!(quality.unwrap().contains("## Django"));
                    assert_eq!(
                        f.status(),
                        Some(
                            "Modelos de qualidade em .nick/docs/NS-1/qualidade.md: python, \
                             django, bash, sql, postgresql. A STACK_DESCRIPTION não cita bash, \
                             achada nos arquivos do projeto."
                        ),
                        "{kind:?}"
                    );
                }
            }
        }
    }

    /// the same values (the link of the check of this `g`), the same `plan_missing`.
    #[test]
    fn a_new_session_opens_the_form_of_before() {
        for kind in [StageType::PoJira, StageType::Development, StageType::Review] {
            let (mut f, p) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            launcher.check = Ok(Precheck {
                jail: false,
                jira: true,
                sentry: false,
                jira_url: Some("https://x.atlassian.net".into()),
                warning: None,
            });
            f.g(&mut launcher);
            let precheck = launcher.check.clone().unwrap();
            // The selected one (`with_agents`), not the first listed (NS-64: NS-2 is above).
            let ticket = f.ticket_of("NS-1");
            let holder: Holder = (&ticket).into();
            f.open_session_choice(kind);
            assert_eq!(f.key(KeyCode::Enter), Action::None);
            let link = tickets::jira_link(precheck.jira_url.as_deref(), &holder.key, false);
            let values = kind.initial_values(&holder.key, link.as_deref());
            assert_eq!(
                f.app.dialog,
                Some(Dialog::StageForm {
                    variant: Default::default(),
                    suggestion: match kind {
                        StageType::Development => Some(complexity::suggest(Assessment::NoPlan)),
                        StageType::Review => Some(Suggestion {
                            engine: Engine::Claude,
                            reason: suggestion::Reason::NoDev,
                        }),
                        _ => None,
                    },
                    plan_missing: plan_missing(&p, kind, &values),
                    values,
                    project: p.clone(),
                    holder,
                    precheck,
                    kind,
                    engine: crate::agents::Engine::Claude,
                    focus: 0,
                }),
                "{kind:?}"
            );
        }
        // And the rest of the flow of before: a new agent opened by the prompt.
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        assert_eq!(launcher.kinds.len(), 1, "a new agent, by its prompt");
        assert!(launcher.resumes.is_empty() && launcher.link_checks.is_empty());
    }

    /// The epic and the `n` of a lost conversation (NS-39) open the same menu, so they go
    /// through the choice of the session too.
    #[test]
    fn the_menu_of_an_epic_and_of_a_lost_conversation_go_through_the_choice() {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(false);
        match f.ch('g') {
            Action::CheckAgent { project, holder } => {
                f.app.check_agent(&project, &holder, &mut launcher)
            }
            other => panic!("no CheckAgent: {other:?}"),
        }
        f.open_session_choice(StageType::TechLeader);
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        assert_eq!(f.link_input(), "");
        let (mut f, mut launcher, _) = stopped_agent();
        launcher.conversation = Ok(false);
        f.r(&mut launcher);
        assert_eq!(f.ch('n'), Action::None);
        f.open_session_choice(StageType::TechLeader);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.form().0, StageType::TechLeader, "Sessão nova: the form");
    }

    #[test]
    fn an_id_that_is_not_a_lowercase_uuid_is_refused_with_the_field_open() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.open_link_field(StageType::Development, &mut launcher);
        let upper = LINK_ID.to_uppercase();
        let spaced = format!("{} {}", &LINK_ID[..8], &LINK_ID[9..]);
        for pasted in ["", "   ", &upper, &LINK_ID[..35], &spaced, "../x", "x"] {
            assert_eq!(f.paste_link(pasted), Action::None, "{pasted:?}");
            assert_eq!(
                f.status(),
                Some(
                    "O ID da sessão não é um UUID válido (ex: 1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e)."
                ),
                "{pasted:?}"
            );
            assert_eq!(f.link_input(), pasted, "the text is kept");
            for _ in 0..pasted.chars().count() {
                f.key(KeyCode::Backspace);
            }
        }
        assert!(
            launcher.link_checks.is_empty(),
            "the launcher is never asked"
        );
        // Spaces, a tab and a line break at the ends are trimmed, as a paste brings them.
        let action = f.paste_link(&format!(" \t{LINK_ID} \n"));
        assert!(
            matches!(&action, Action::CheckLink { session, kind, .. }
                if session == LINK_ID && *kind == StageType::Development),
            "{action:?}"
        );
        assert_eq!(f.app.dialog, None);
        // Esc closes the field writing nothing.
        f.open_link_field(StageType::Development, &mut launcher);
        f.type_text("abc");
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.status(), None);
        assert_eq!(f.agent_rows(), []);
    }

    /// D4: an id that is the `session_id` or the `resume_session_id` of any agent, of this or
    /// of another project, in any state, is refused on the Enter with the name of its owner;
    /// nothing is asked of the launcher nor written.
    #[test]
    fn an_id_that_belongs_to_an_agent_is_refused_with_its_name() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        // An agent of this nick, running (opened by the prompt).
        f.open_kind(StageType::PoDiscussion, &mut launcher);
        let own = crate::db::test_support::all_agents(&f.app.db)[0].clone();
        f.shortcut();
        // Agents of another project: one archived, and one whose resume went on in a session.
        let other = f
            .app
            .db
            .insert_project("auto_scrum", "outro", "/outro")
            .unwrap();
        let t = f
            .app
            .db
            .insert_ticket(other.id, "O-1", false, "t", None)
            .unwrap();
        let archived = f
            .app
            .db
            .insert_agent(
                Owner::Ticket(t.id),
                "po",
                "claude",
                LINK_LATEST,
                "outro · PO · O-1",
                "O-1",
                None,
            )
            .unwrap();
        f.app.db.stop_agent(archived.id).unwrap();
        f.app.db.archive_agent(archived.id).unwrap();
        let swapped_session = "2b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e";
        let swapped = f
            .app
            .db
            .insert_agent(
                Owner::Ticket(t.id),
                "review",
                "claude",
                "s-x",
                "outro · Review · O-1",
                "O-1",
                None,
            )
            .unwrap();
        f.app.db.resume_agent(swapped.id, swapped_session).unwrap();
        f.app.db.stop_agent(swapped.id).unwrap();
        let before = crate::db::test_support::all_agents(&f.app.db);
        for (session, name) in [
            (own.session_id.as_str(), own.name.as_str()),
            (LINK_LATEST, "outro · PO · O-1"),
            (swapped_session, "outro · Review · O-1"),
        ] {
            f.select(f.tnode("NS-2"));
            f.open_link_field(StageType::Development, &mut launcher);
            assert_eq!(f.paste_link(session), Action::None, "{session}");
            assert_eq!(
                f.status().map(str::to_string),
                Some(format!(
                    "A sessão {session} já pertence ao agente {name}. O vínculo nunca troca a \
                     sessão de um agente."
                ))
            );
            assert_eq!(
                f.link_input(),
                session,
                "the field stays open with the text"
            );
            f.key(KeyCode::Esc);
        }
        assert!(
            launcher.link_checks.is_empty(),
            "the launcher is never asked"
        );
        assert_eq!(
            crate::db::test_support::all_agents(&f.app.db),
            before,
            "no agent changed"
        );
    }

    #[test]
    fn a_conversation_missing_or_of_another_folder_is_refused_and_the_field_reopens() {
        let (mut f, p) = with_agents();
        let shown = p.display().to_string();
        let cases = [
            (
                Ok(LinkCheck::Missing),
                format!(
                    "Não achei a conversa {LINK_ID} na pasta do claude deste projeto. Confira o \
                     ID e se a conversa foi aberta em {shown}."
                ),
            ),
            (
                Ok(LinkCheck::UnknownCwd),
                format!(
                    "Não consegui ler a pasta (cwd) gravada na conversa {LINK_ID}: o formato do \
                     arquivo do claude pode ter mudado. Nada foi vinculado."
                ),
            ),
            (
                Ok(LinkCheck::OtherCwd("/x/meu_app\x1b[2J".into())),
                format!(
                    "A conversa {LINK_ID} foi aberta em /x/meu_app?[2J, e não em {shown}. O nick \
                     só vincula conversas do próprio projeto."
                ),
            ),
        ];
        for (answer, message) in cases {
            let mut launcher = FakeLauncher::new(false);
            launcher.link = answer;
            f.link(StageType::Development, LINK_ID, &mut launcher);
            assert_eq!(launcher.link_checks, [LINK_ID]);
            assert_eq!(launcher.link_engines, [Engine::Claude]);
            assert_eq!(f.status().map(str::to_string), Some(message));
            assert_eq!(f.link_input(), LINK_ID, "the field reopens with the id");
            assert!(launcher.spawns.is_empty(), "no PTY");
            assert_eq!(f.agent_rows(), [], "nothing stored");
            assert_eq!(f.lock_files(), 0);
            f.key(KeyCode::Esc);
        }
    }

    #[test]
    fn a_failing_link_check_is_the_alert_of_an_agent_not_opened() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.link = Err("Erro: x".into());
        f.link(StageType::Development, LINK_ID, &mut launcher);
        assert_eq!(f.alert(), "Nada foi aberto.\n\nErro: x");
        assert!(launcher.spawns.is_empty());
        assert_eq!(f.agent_rows(), []);
        // Without claude in the PATH, the refusal before any call.
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.open_link_field(StageType::Development, &mut launcher);
        let action = f.paste_link(LINK_ID);
        f.app.deps = no_claude();
        f.run_link(action, &mut launcher);
        assert_eq!(f.status(), Some(crate::claude::MISSING_MESSAGE));
        assert!(launcher.link_checks.is_empty());
    }

    /// D8: a file changed less than 120 s ago asks first (119 asks, 120 does not); only s/S open,
    /// and any other key cancels writing nothing.
    #[test]
    fn a_conversation_changed_less_than_two_minutes_ago_asks_first() {
        for key in [
            KeyCode::Char('n'),
            KeyCode::Esc,
            KeyCode::Char('x'),
            KeyCode::Enter,
        ] {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            launcher.link = ready(LINK_ID, 119);
            f.link(StageType::Development, LINK_ID, &mut launcher);
            assert!(
                matches!(&f.app.dialog, Some(Dialog::ConfirmLinkInUse { session, latest, age, .. })
                    if session == LINK_ID && latest == LINK_ID && *age == 119),
                "{:?}",
                f.app.dialog
            );
            assert_eq!(f.key(key), Action::None, "{key:?}");
            assert_eq!(
                f.status(),
                Some("Cancelado. Nada foi vinculado."),
                "{key:?}"
            );
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.agent_rows(), [], "{key:?}: nothing stored");
            assert!(launcher.spawns.is_empty());
        }
        for yes in ['s', 'S'] {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            launcher.link = ready(LINK_ID, 119);
            f.link(StageType::Development, LINK_ID, &mut launcher);
            let action = f.ch(yes);
            assert!(
                matches!(&action, Action::OpenLinked { session, latest, .. }
                if session == LINK_ID && latest == LINK_ID),
                "{action:?}"
            );
            f.run_linked(action, &mut launcher);
            assert_eq!(launcher.spawns.len(), 1, "{yes}: opened");
            assert_eq!(f.agent_rows()[0].0, LINK_ID);
        }
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.link = ready(LINK_ID, 120);
        f.link(StageType::Development, LINK_ID, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1, "120 s: opened without asking");
        assert_eq!(LINK_RECENT_SECS, 120);
    }

    /// The link accepted: a new agent, `active`, with the pasted session (the key of the lock)
    /// and the key of the ticket, opened by the resume (`Launch::Resume`, the same key: no notice
    /// of a new ID) on the effective session; the stage advances as in the NS-45.
    #[test]
    fn an_accepted_link_creates_a_new_agent_and_resumes_its_session() {
        let (mut f, p) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        launcher.link = ready(LINK_ID, 600);
        fs::write(
            projects::config_file(&p),
            "STAGE_MODELS=\"development:claude=new\"\n",
        )
        .unwrap();
        assert_eq!(f.stage_of("NS-1"), "open");
        f.link(StageType::Development, LINK_ID, &mut launcher);
        assert_eq!(
            launcher.variants.last().unwrap().as_ref().unwrap().model,
            "new"
        );
        let rows = crate::db::test_support::all_agents(&f.app.db);
        assert_eq!(rows.len(), 1);
        let agent = &rows[0];
        assert_eq!(agent.session_id, LINK_ID);
        assert_eq!(agent.resume_session_id, None);
        assert_eq!(agent.state, "active");
        assert_eq!(agent.stage, "development");
        assert_eq!(agent.name, "proj · Dev · NS-1");
        assert_eq!(agent.opened_key.as_deref(), Some("NS-1"));
        assert_eq!(
            launcher.spawns,
            [(
                p.clone(),
                LINK_ID.to_string(),
                "proj · Dev · NS-1".to_string()
            )]
        );
        assert_eq!(
            launcher.resumes,
            [(Stage::Development, Some("NS-1".into()), "NS-1".into())]
        );
        assert_eq!(launcher.resume_epics, [false]);
        assert_eq!(launcher.jail_offs, [false]);
        assert!(launcher.kinds.is_empty(), "not a new launch");
        assert!(launcher.conversations.is_empty(), "no --has-conversation");
        assert_eq!(launcher.checks.len(), 1, "the check of the g only");
        assert!(launcher.renders.is_empty(), "no prompt");
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Dev · NS-1 foi aberto na sessão vinculada \
                 1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e. Etapa do ticket NS-1: Aberto → Dev \
                 (abertura de agente)."
            )
        );
        assert_eq!(f.stage_of("NS-1"), "development");
        assert_eq!(f.app.focus, Focus::Terminal, "shown, as an opened one");
        assert_eq!(f.app.shown(), Some(agent.id));
        assert!(f.app.agent(agent.id).unwrap().jail, "the jail of the check");
        assert!(
            agents::lock_path(&f.agents_dir(), LINK_ID).exists(),
            "the lock"
        );
        // The same stage does not change it again.
        let first = crate::db::test_support::all_agents(&f.app.db);
        f.shortcut();
        let mut launcher = FakeLauncher::new(true);
        launcher.link = ready(LINK_LATEST, 600);
        f.select(f.tnode("NS-1"));
        let other = "3b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e";
        f.link(StageType::Development, other, &mut launcher);
        assert_eq!(
            f.status().map(str::to_string),
            Some(format!(
                "O agente proj · Dev · NS-1 foi aberto na sessão vinculada {other}. A conversa \
                 tinha continuado em outra sessão do claude ({LINK_LATEST}), e o nick passou a \
                 usá-la."
            ))
        );
        // The chain: the session of the resume is the last one, and the PTY resumes it.
        let rows = crate::db::test_support::all_agents(&f.app.db);
        assert_eq!(rows[1].session_id, other);
        assert_eq!(rows[1].resume_session_id.as_deref(), Some(LINK_LATEST));
        assert_eq!(launcher.spawns[0].1, LINK_LATEST);
        assert!(
            agents::lock_path(&f.agents_dir(), other).exists(),
            "the lock of the id"
        );
        assert_eq!(rows[0], first[0], "the first agent did not change");
    }

    #[test]
    fn a_link_of_an_epic_does_not_advance_and_names_the_epic() {
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(false);
        launcher.link = ready(LINK_ID, 600);
        match f.ch('g') {
            Action::CheckAgent { project, holder } => {
                f.app.check_agent(&project, &holder, &mut launcher)
            }
            other => panic!("no CheckAgent: {other:?}"),
        }
        f.open_session_choice(StageType::TechLeader);
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        let action = f.paste_link(LINK_ID);
        f.run_link(action, &mut launcher);
        assert_eq!(launcher.resume_epics, [true]);
        assert_eq!(
            launcher.resumes,
            [(Stage::TechLeader, Some("EPIC-1".into()), "EPIC-1".into())]
        );
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · EPIC-1 foi aberto na sessão vinculada \
                 1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e."
            )
        );
        assert_eq!(f.stage_of("NS-1"), "open");
        assert_eq!(f.stage_of("NS-2"), "open");
    }

    #[test]
    fn a_link_of_a_ticket_rejected_meanwhile_is_refused_and_stores_nothing() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.link = ready(LINK_ID, 600);
        f.open_link_field(StageType::Development, &mut launcher);
        let action = f.paste_link(LINK_ID);
        f.reject_in_db("NS-1");
        f.run_link(action, &mut launcher);
        assert_eq!(f.status(), Some(tickets::REJECTED_AGENT_MESSAGE));
        assert_eq!(f.agent_rows(), []);
        assert!(launcher.spawns.is_empty());
        assert_eq!(f.lock_files(), 0);
    }

    /// D4 (b): another nick links the same session between the Enter of the field and the
    /// opening: the INSERT refuses it, with the name, and no PTY opens; no agent changes.
    #[test]
    fn a_session_linked_by_another_nick_meanwhile_is_refused_at_the_insert() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.link = ready(LINK_LATEST, 600);
        f.open_link_field(StageType::Development, &mut launcher);
        let action = f.paste_link(LINK_ID);
        let ticket = f.ticket_of("NS-2").id;
        f.app
            .db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                LINK_LATEST,
                "proj · PO · NS-2",
                "NS-2",
                None,
            )
            .unwrap();
        let before = crate::db::test_support::all_agents(&f.app.db);
        f.run_link(action, &mut launcher);
        assert_eq!(
            f.status().map(str::to_string),
            Some(format!(
                "A sessão {LINK_LATEST} já pertence ao agente proj · PO · NS-2. O vínculo nunca \
                 troca a sessão de um agente."
            ))
        );
        assert!(launcher.spawns.is_empty(), "no PTY");
        assert_eq!(
            crate::db::test_support::all_agents(&f.app.db),
            before,
            "no agent changed, none added"
        );
        assert_eq!(f.lock_files(), 0, "the lock was let go");
    }

    #[test]
    fn a_failing_spawn_of_a_link_stops_the_new_agent_and_releases_its_lock() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        launcher.link = ready(LINK_ID, 600);
        launcher.spawn = Err(SpawnError::Pty("sem pty".into()));
        f.link(StageType::Development, LINK_ID, &mut launcher);
        assert_eq!(f.status(), Some("Não consegui abrir o agente: sem pty."));
        let rows = crate::db::test_support::all_agents(&f.app.db);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, "stopped", "resumable with r");
        assert_eq!(rows[0].session_id, LINK_ID);
        assert_eq!(f.lock_files(), 0, "the lock was released");
        assert!(f.app.agents().is_empty());
        assert_eq!(f.stage_of("NS-1"), "open", "no advance");
    }

    // ---- the selection follows a node whose key changes (NS-64, D6) ----

    impl Fixture {
        /// The position of `id` among the visible rows.
        fn row_of(&self, id: NodeId) -> usize {
            self.rows()
                .iter()
                .position(|&row| row == id)
                .unwrap_or_else(|| panic!("{id:?} not on the tree"))
        }
    }

    #[test]
    fn the_selection_follows_a_ticket_from_a_jira_key_to_another() {
        let (mut f, _) = with_tickets("proj");
        for key in ["NS-1", "NS-5", "NS-9"] {
            f.new_ticket("t", key);
        }
        let node = f.tnode("NS-1");
        f.select(node);
        assert_eq!(f.keys(), ["NS-9", "NS-5", "NS-1"]);
        let before = f.row_of(node);
        f.edit_id_to("NS-10");
        assert_eq!(f.app.selected, node, "the same node");
        assert_eq!(f.keys(), ["NS-10", "NS-9", "NS-5"]);
        assert_eq!(f.visible_tickets()[0].id, f.tnode_id("NS-10"));
        assert_eq!(f.row_of(node), before - 2, "the first ticket now");
    }

    #[test]
    fn the_selection_follows_a_provisional_ticket_that_gets_a_jira_key() {
        let (mut f, _) = with_tickets("proj");
        for key in ["NS-1", "NS-3", "NS-9"] {
            f.new_ticket("t", key);
        }
        f.new_ticket("Provisório", "");
        let ticket = f.detail().ticket.clone();
        assert!(ticket.is_provisional);
        let node = NodeId::Ticket(ticket.id);
        assert_eq!(f.app.selected, node);
        assert_eq!(f.keys(), ["NS-9", "NS-3", "NS-1", ticket.key.as_str()]);
        let before = f.row_of(node);
        f.edit_id_to("NS-5");
        assert_eq!(f.app.selected, node, "the same node");
        assert!(!f.ticket_of("NS-5").is_provisional);
        assert_eq!(f.keys(), ["NS-9", "NS-5", "NS-3", "NS-1"]);
        assert_eq!(f.row_of(node), before - 2, "in the middle of the Jira ones");
    }

    #[test]
    fn the_selection_follows_an_epic_whose_key_takes_it_to_the_top() {
        let (mut f, _) = with_tickets("proj");
        f.new_epic("a", "EPIC-5");
        f.new_epic("b", "EPIC-2");
        let (top, node) = (f.epic_node("EPIC-5"), f.epic_node("EPIC-2"));
        f.select(node);
        assert!(f.row_of(top) < f.row_of(node), "EPIC-2 below EPIC-5");
        f.edit_id_to("EPIC-9");
        assert_eq!(f.app.selected, node, "the same node");
        assert_eq!(f.epic_node("EPIC-9"), node);
        assert!(f.row_of(node) < f.row_of(top), "EPIC-9 on top");
    }

    // ---- NS-67: a paste in a one-line field ----

    /// D3: each line break (`\r\n` counted as one) and each tab becomes one space, the other
    /// control characters are dropped, and the result is appended, with nothing trimmed.
    #[test]
    fn a_paste_becomes_one_line_appended_to_the_field() {
        let pasted = |field: &str, text: &str| {
            let mut field = field.to_string();
            paste_line(&mut field, text);
            field
        };
        assert_eq!(pasted("", "a\nb"), "a b");
        assert_eq!(pasted("", "a\r\nb"), "a b", "one space for \\r\\n");
        assert_eq!(pasted("", "a\rb"), "a b");
        assert_eq!(pasted("", "a\tb"), "a b");
        assert_eq!(pasted("", "a\n\nb"), "a  b", "one space per break");
        assert_eq!(pasted("", "a\r\n\r\nb"), "a  b");
        assert_eq!(pasted("", "a\x1b[201~b"), "a[201~b", "the ESC is dropped");
        assert_eq!(
            pasted("", "a\x7f\u{9b}\x00b"),
            "ab",
            "DEL, C1 and NUL dropped"
        );
        assert_eq!(pasted("", "ação"), "ação");
        assert_eq!(pasted("ab", "cd"), "abcd", "appended at the end");
        assert_eq!(pasted("ab", ""), "ab", "an empty paste changes nothing");
        assert_eq!(pasted("", " a \n"), " a  ", "no trim");
    }

    /// Every row of every table of the database, to see that a paste changed nothing.
    fn db_dump(f: &Fixture) -> Vec<String> {
        let conn = f.app.db.connection();
        let mut tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        tables.retain(|t| !t.starts_with("sqlite_"));
        let mut dump = Vec::new();
        for table in tables {
            let mut stmt = conn
                .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))
                .unwrap();
            let columns = stmt.column_count();
            let rows: Vec<String> = stmt
                .query_map([], |row| {
                    Ok((0..columns)
                        .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            dump.extend(rows.into_iter().map(|row| format!("{table}: {row}")));
        }
        dump
    }

    /// The precheck of the dialogs built by hand.
    fn some_precheck() -> Precheck {
        Precheck {
            jail: true,
            jira: true,
            sentry: true,
            jira_url: None,
            warning: None,
        }
    }

    /// A project `proj` with the ticket NS-1, the epic EPIC-1 and a stopped agent of NS-1 (a
    /// row of another nick), on the tree: every kind of node.
    fn with_every_node() -> (Fixture, PathBuf, i64) {
        let (mut f, p) = with_agents();
        f.new_epic("Épico", "EPIC-1");
        let agent = f.foreign_agent("NS-1", "3f2a1b4c-5d6e-4f70-8a9b-0c1d2e3f4a5b");
        (f, p, agent)
    }

    /// Each dialog with a one-line field, with `text` in it, the focus on it (the form of the
    /// Tech Leader on its title; the new ticket on each field).
    fn one_line_dialogs(f: &Fixture, p: &Path, text: &str) -> Vec<Dialog> {
        let ticket = f.ticket_of("NS-1");
        let epic = f.epic_of("EPIC-1");
        let t = text.to_string();
        vec![
            Dialog::AddPath { input: t.clone() },
            Dialog::NewTicket {
                project_id: ticket.project_id,
                item: NewItem::Ticket { epic_id: None },
                title: t.clone(),
                jira_id: "NS-7".into(),
                focus: TicketField::Title,
            },
            Dialog::NewTicket {
                project_id: ticket.project_id,
                item: NewItem::Epic,
                title: "Título".into(),
                jira_id: t.clone(),
                focus: TicketField::JiraId,
            },
            Dialog::EditTitle {
                ticket: ticket.clone(),
                input: t.clone(),
            },
            Dialog::EditEpicTitle {
                epic: epic.clone(),
                input: t.clone(),
            },
            Dialog::EditEpicId {
                epic: epic.clone(),
                input: t.clone(),
            },
            Dialog::EditId {
                ticket: ticket.clone(),
                input: t.clone(),
            },
            Dialog::RejectReason {
                ticket: ticket.clone(),
                input: t.clone(),
            },
            Dialog::LinkSession {
                engine: Engine::Claude,
                suggestion: None,
                project: p.to_path_buf(),
                holder: (&ticket).into(),
                precheck: some_precheck(),
                kind: StageType::Review,
                input: t.clone(),
            },
            Dialog::StageForm {
                variant: Default::default(),
                suggestion: None,
                project: p.to_path_buf(),
                holder: (&ticket).into(),
                precheck: some_precheck(),
                kind: StageType::TechLeader,
                engine: crate::agents::Engine::Claude,
                values: vec!["NS-1".into(), t.clone(), "descrição".into()],
                focus: 1,
                plan_missing: false,
            },
        ]
    }

    /// Every dialog with no text field in focus: the confirmations, the choices, the alerts,
    /// the capture of the shortcut, and the forms with the focus on an editor field.
    fn dialogs_without_a_line(f: &Fixture, p: &Path, agent: i64) -> Vec<Dialog> {
        let ticket = f.ticket_of("NS-1");
        let epic = f.epic_of("EPIC-1");
        let project = f.app.selected_project().unwrap().clone();
        let stored = f.app.db.get_agent(agent).unwrap().unwrap();
        let holder: Holder = (&ticket).into();
        let form = |kind: StageType, values: Vec<&str>, focus: usize| Dialog::StageForm {
            variant: Default::default(),
            suggestion: None,
            project: p.to_path_buf(),
            holder: holder.clone(),
            precheck: some_precheck(),
            kind,
            engine: crate::agents::Engine::Claude,
            values: values.into_iter().map(str::to_string).collect(),
            focus,
            plan_missing: false,
        };
        vec![
            Dialog::NeedsConfig {
                dir: p.to_path_buf(),
                focus: Button::Cancel,
            },
            Dialog::ProjectReads {
                project: project.clone(),
                choices: vec![(project.clone(), false)],
                index: 0,
            },
            Dialog::ConfirmProjectRead {
                project: project.clone(),
                other: project.clone(),
            },
            // NS-92: the instructions of the project and their two confirmations.
            Dialog::ProjectInstructions(Box::new(InstructionsView {
                project: project.clone(),
                report: crate::instructions::inspect(p),
                open_ticket: Some("NS-9".into()),
                open_kind: crate::tickets::InstructionKind::Migration,
                last: None,
                alert: None,
                consumption: None,
                focus: InstructionsButton::Close,
            })),
            Dialog::ConfirmAdoptInstructions {
                project: project.clone(),
                items: vec![crate::instructions::Item::History],
                labels: vec!["criar .nick/HISTORY.md".into()],
            },
            Dialog::ConfirmMigrationTicket {
                project: project.clone(),
                kind: crate::tickets::InstructionKind::Migration,
            },
            Dialog::ConfirmRemove {
                project,
                tickets: 1,
                agents: 1,
                live: 0,
                epics: 1,
            },
            Dialog::ConfirmHide {
                ticket: ticket.clone(),
            },
            Dialog::ConfirmHideEpic {
                epic: epic.clone(),
                tickets: 0,
            },
            Dialog::ConfirmEditEpicId {
                epic: epic.clone(),
                new: "EPIC-2".into(),
                moves: false,
            },
            Dialog::MoveTicket {
                ticket: ticket.clone(),
                choices: vec![None, Some(epic.clone())],
                index: 0,
            },
            Dialog::ChooseRole {
                project: p.to_path_buf(),
                holder: holder.clone(),
                precheck: some_precheck(),
                types: StageType::menu(true, true),
                index: 0,
            },
            Dialog::ChooseType {
                back: None,
                project: p.to_path_buf(),
                holder: holder.clone(),
                precheck: some_precheck(),
                types: StageType::menu(true, true),
                index: 0,
            },
            Dialog::ChooseSession {
                suggestion: None,
                project: p.to_path_buf(),
                holder: holder.clone(),
                precheck: some_precheck(),
                kind: StageType::Review,
                engine: crate::agents::Engine::Claude,
                index: 0,
            },
            Dialog::ConfirmLinkInUse {
                engine: Engine::Claude,
                suggestion: None,
                project: p.to_path_buf(),
                holder: holder.clone(),
                precheck: some_precheck(),
                kind: StageType::Review,
                session: LINK_ID.into(),
                latest: LINK_ID.into(),
                age: 1,
            },
            form(StageType::Po, vec!["Título", ""], 1),
            form(StageType::PoDiscussion, vec![""], 0),
            form(StageType::PoJira, vec!["https://j/1", ""], 1),
            form(StageType::PoSentry, vec!["https://s/1", ""], 1),
            form(StageType::TechLeader, vec!["NS-1", "Título", ""], 2),
            form(StageType::TechLeaderJira, vec!["https://j/1", ""], 1),
            Dialog::ConfirmPrompt {
                variant: Default::default(),
                suggestion: None,
                project: p.to_path_buf(),
                holder: holder.clone(),
                precheck: some_precheck(),
                kind: StageType::Review,
                engine: crate::agents::Engine::Claude,
                rendered: rendered(3),
                scroll: 0,
            },
            Dialog::AgentError {
                message: "falhou".into(),
            },
            Dialog::ConfirmEndAgent {
                id: agent,
                name: stored.name.clone(),
            },
            Dialog::ConfirmJailToggle {
                id: agent,
                name: stored.name.clone(),
                release: true,
            },
            Dialog::ConversationLost {
                project: p.to_path_buf(),
                agent: stored.clone(),
                holder: holder.clone(),
                precheck: some_precheck(),
            },
            Dialog::ConfirmArchive {
                agent: stored.clone(),
            },
            Dialog::Usage { scroll: 0 },
            Dialog::ConfirmQuit,
            Dialog::CaptureShortcut { first: None },
            Dialog::ChooseTicketStage {
                ticket: ticket.clone(),
                index: 0,
            },
            Dialog::ConfirmStageChange {
                ticket: ticket.clone(),
                to: TicketStage::Rejected,
                reason: Some("motivo".into()),
                live: Vec::new(),
            },
            Dialog::ConfirmEditId {
                ticket,
                new: "NS-9".into(),
                moves: false,
            },
        ]
    }

    /// A paste with the shortcuts of the tree and of the confirmations, and line breaks.
    const SHORTCUT_PASTE: &str = "x\no\nr\nm\ns\nq\n\r\n";

    /// D2: in each dialog with a one-line field in focus, the paste goes into that field, as one
    /// line, appended; the dialog stays open, no action, nothing in the database changes.
    #[test]
    fn a_paste_goes_into_the_one_line_field_in_focus() {
        let (mut f, p, _) = with_every_node();
        let before = one_line_dialogs(&f, &p, "ab");
        let after = one_line_dialogs(&f, &p, "abx r m s");
        assert_eq!(before.len(), after.len());
        for (dialog, expected) in before.into_iter().zip(after) {
            let db = db_dump(&f);
            f.app.status = None;
            f.app.dialog = Some(dialog.clone());
            assert_eq!(f.app.handle_paste("x\nr m\ns"), Action::None, "{dialog:?}");
            assert_eq!(f.app.dialog, Some(expected), "{dialog:?}");
            assert_eq!(db_dump(&f), db, "{dialog:?}: the database is the same");
            assert_eq!(f.status(), None, "{dialog:?}: no message");
        }
    }

    /// D2: the paste after typing, in the real form of the Tech Leader (its title): joined to
    /// the typed text, as one line.
    #[test]
    fn a_paste_after_typing_joins_the_text_in_the_form() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::TechLeader);
        f.key(KeyCode::Tab);
        f.type_text("Tí");
        assert_eq!(f.app.handle_paste("tulo\r\ncolado\n"), Action::None);
        assert_eq!(
            f.form(),
            (
                StageType::TechLeader,
                vec!["NS-1".into(), "Título colado ".into(), String::new()],
                1
            )
        );
    }

    /// D2: a paste in the ID of the form of Dev and Review updates the warning of the missing
    /// plan, as the typing does.
    #[test]
    fn a_paste_in_the_id_updates_the_warning_of_the_plan() {
        for kind in [StageType::Development, StageType::Review] {
            let (mut f, p) = with_agents();
            let docs = p.join(".nick/docs/NS-1");
            fs::create_dir_all(&docs).unwrap();
            fs::write(docs.join("plan.md"), "# plano\n").unwrap();
            f.g(&mut FakeLauncher::new(true));
            f.pick(kind);
            assert!(!f.plan_missing(), "with the plan");
            f.key(KeyCode::Backspace);
            assert!(f.plan_missing(), "NS- has no plan");
            assert_eq!(f.app.handle_paste("1"), Action::None);
            assert_eq!(f.form().1[0], "NS-1");
            assert!(!f.plan_missing(), "{kind:?}: the paste completed the ID");
            assert_eq!(f.app.handle_paste("0"), Action::None);
            assert!(f.plan_missing(), "{kind:?}: NS-10 has no plan");
        }
    }

    /// D2: with the focus on an editor field (or on no text field), the paste is ignored with
    /// no message: the dialog, the focus, the selection and the database stay.
    #[test]
    fn a_paste_without_a_one_line_field_changes_nothing() {
        let (mut f, p, agent) = with_every_node();
        for dialog in dialogs_without_a_line(&f, &p, agent) {
            let db = db_dump(&f);
            let (focus, selected) = (f.app.focus, f.app.selected);
            f.app.status = None;
            f.app.dialog = Some(dialog.clone());
            assert_eq!(
                f.app.handle_paste(SHORTCUT_PASTE),
                Action::None,
                "{dialog:?}"
            );
            assert_eq!(f.app.dialog, Some(dialog.clone()), "{dialog:?}");
            assert_eq!(
                (f.app.focus, f.app.selected),
                (focus, selected),
                "{dialog:?}"
            );
            assert_eq!(db_dump(&f), db, "{dialog:?}: the database is the same");
            assert_eq!(f.status(), None, "{dialog:?}: no message");
        }
    }

    /// Step 3 of the plan: on the tree with no dialog, on each kind of node, a paste with the
    /// shortcuts is never taken as keys.
    #[test]
    fn a_paste_on_the_tree_is_never_a_shortcut() {
        let (mut f, _, agent) = with_every_node();
        let ticket = f.tnode("NS-1");
        let epic = f.epic_node("EPIC-1");
        let project = NodeId::Project(f.app.selected_project().unwrap().id);
        let nodes = [
            NodeId::Module(ModuleKind::AutoScrum),
            project,
            epic,
            ticket,
            Fixture::anode(agent),
        ];
        for node in nodes {
            f.app.dialog = None;
            f.select(node);
            assert_eq!(f.app.selected, node);
            let db = db_dump(&f);
            let (focus, screen, status) = (f.app.focus, f.app.screen, f.app.status.clone());
            assert_eq!(f.app.handle_paste(SHORTCUT_PASTE), Action::None, "{node:?}");
            assert_eq!(f.app.dialog, None, "{node:?}: no dialog opened");
            assert_eq!(
                (
                    f.app.focus,
                    f.app.selected,
                    f.app.screen,
                    f.app.status.clone()
                ),
                (focus, node, screen, status),
                "{node:?}"
            );
            assert_eq!(db_dump(&f), db, "{node:?}: the database is the same");
        }
        // Positive control: a key of the paste typed does act (`m` on the ticket opens "Mudar
        // etapa").
        f.select(ticket);
        assert_eq!(f.ch('m'), Action::None);
        assert!(
            matches!(f.app.dialog, Some(Dialog::ChooseTicketStage { .. })),
            "the typed `m` opens a dialog: {:?}",
            f.app.dialog
        );
    }

    /// D2: every dialog that takes text has a field for the paste (but the form with the focus
    /// on an editor field), and every one that does not has none.
    #[test]
    fn the_field_of_the_paste_follows_takes_text() {
        let (f, p, agent) = with_every_node();
        for mut dialog in one_line_dialogs(&f, &p, "ab") {
            assert!(dialog.takes_text(), "{dialog:?}");
            assert_eq!(
                dialog.text_field_mut().map(|s| s.clone()),
                Some("ab".to_string())
            );
        }
        for mut dialog in dialogs_without_a_line(&f, &p, agent) {
            let editor_form = matches!(dialog, Dialog::StageForm { .. });
            assert_eq!(dialog.takes_text(), editor_form, "{dialog:?}");
            let name = format!("{dialog:?}");
            assert_eq!(dialog.text_field_mut(), None, "{name}");
        }
    }

    // ---- NS-67: the long fields in the editor ----

    /// D6: an optional editor field (PO Jira, PO Sentry, Tech Leader Jira) left empty in the
    /// editor is empty with no message, and the focus goes on as with a text; a text is kept.
    #[test]
    fn an_empty_editor_on_an_optional_field_sends_nothing_and_says_nothing() {
        let flags = Precheck {
            jail: false,
            jira: true,
            sentry: true,
            jira_url: None,
            warning: None,
        };
        for kind in [
            StageType::PoJira,
            StageType::PoSentry,
            StageType::TechLeaderJira,
        ] {
            for outcome in [EditorOutcome::Empty, EditorOutcome::Text(String::new())] {
                let (mut f, _) = with_agents();
                let mut launcher = FakeLauncher::new(false);
                launcher.check = Ok(flags.clone());
                f.g(&mut launcher);
                f.pick(kind);
                f.type_text("https://j/1");
                f.key(KeyCode::Tab);
                assert_eq!(f.key(KeyCode::Enter), Action::EditDescription, "{kind:?}");
                let mut editor =
                    FakeEditor::new(vec![EditorOutcome::Text("velho".into()), outcome]);
                // A text first, then the empty editor clears it.
                assert_eq!(f.app.edit_description(&mut editor), Action::None);
                assert_eq!(f.form().1[1], "velho");
                assert_eq!(f.form().2, 0, "{kind:?}: the focus goes on");
                f.key(KeyCode::Tab);
                assert_eq!(f.app.edit_description(&mut editor), Action::None);
                let label = kind.fields()[1].label;
                assert!(label.ends_with("(opcional: editor vazio não envia nada)"));
                assert_eq!(
                    editor.calls,
                    [
                        (label.to_string(), String::new()),
                        (label.to_string(), "velho".to_string())
                    ]
                );
                assert_eq!(
                    f.form(),
                    (kind, vec!["https://j/1".into(), String::new()], 0),
                    "{kind:?}: empty, and the focus goes on"
                );
                assert_eq!(f.status(), None, "{kind:?}: no message");
                // Enter on the link sends without the optional field.
                assert_eq!(f.key(KeyCode::Enter), Action::RenderPrompt, "{kind:?}");
            }
        }
    }

    /// D7: the form of the PO discussion has only its subject, in the editor: a text saved goes
    /// on to the send, as the Enter on a line field does.
    #[test]
    fn the_subject_saved_in_the_editor_goes_on_to_the_send() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.pick(StageType::PoDiscussion);
        assert_eq!(f.form(), (StageType::PoDiscussion, vec![String::new()], 0));
        f.ch('x');
        assert_eq!(f.form().1, [""], "the subject is not typed into");
        assert_eq!(f.key(KeyCode::Enter), Action::EditDescription);
        let mut editor = FakeEditor::new(vec![EditorOutcome::Text("a\nb".into())]);
        assert_eq!(f.app.edit_description(&mut editor), Action::RenderPrompt);
        assert_eq!(
            editor.calls,
            [("Assunto para discutir".to_string(), String::new())]
        );
        assert_eq!(f.form(), (StageType::PoDiscussion, vec!["a\nb".into()], 0));
        assert_eq!(f.status(), None);
        // The loop carries the action out: the preview, with the subject as it is.
        f.app.render_prompt(&mut launcher);
        assert!(matches!(f.app.dialog, Some(Dialog::ConfirmPrompt { .. })));
        assert_eq!(
            launcher.renders[0].1.answers,
            [("--title", "a\nb".to_string())]
        );
    }

    /// D7 with what the send refuses: an empty editor, a subject of only blanks and an editor
    /// that does not open stay in the form, with the message, and send nothing.
    #[test]
    fn an_empty_or_blank_subject_is_refused_and_not_sent() {
        let cases = [
            (
                EditorOutcome::Empty,
                "Esse campo é obrigatório, tente de novo.",
                "",
            ),
            (
                EditorOutcome::Text(String::new()),
                "Esse campo é obrigatório, tente de novo.",
                "",
            ),
            (
                EditorOutcome::Text("  \n\t".into()),
                "Esse campo é obrigatório: Assunto para discutir.",
                "  \n\t",
            ),
            (
                EditorOutcome::Failed {
                    editor: "vim".into(),
                    error: "comando não encontrado".into(),
                },
                "Não consegui abrir o editor vim: comando não encontrado.",
                "",
            ),
        ];
        for (outcome, message, kept) in cases {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            f.g(&mut launcher);
            f.pick(StageType::PoDiscussion);
            assert_eq!(f.key(KeyCode::Enter), Action::EditDescription);
            let mut editor = FakeEditor::new(vec![outcome.clone()]);
            assert_eq!(
                f.app.edit_description(&mut editor),
                Action::None,
                "{outcome:?}"
            );
            assert_eq!(f.status(), Some(message), "{outcome:?}");
            assert_eq!(
                f.form(),
                (StageType::PoDiscussion, vec![kept.to_string()], 0),
                "{outcome:?}"
            );
            assert!(launcher.renders.is_empty(), "{outcome:?}: nothing rendered");
        }
    }

    /// D7 only for a form with no line field: in the other forms the text of the editor still
    /// only moves the focus, and the Enter on a line field sends.
    #[test]
    fn a_text_of_the_editor_does_not_send_a_form_with_a_line() {
        for (kind, at) in [
            (StageType::Po, 1),
            (StageType::TechLeader, 2),
            (StageType::PoJira, 1),
        ] {
            let flags = Precheck {
                jail: false,
                jira: true,
                sentry: true,
                jira_url: None,
                warning: None,
            };
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            launcher.check = Ok(flags);
            f.g(&mut launcher);
            f.pick(kind);
            while f.form().2 != at {
                f.key(KeyCode::Tab);
            }
            let mut editor = FakeEditor::new(vec![EditorOutcome::Text("texto".into())]);
            assert_eq!(
                f.app.edit_description(&mut editor),
                Action::None,
                "{kind:?}"
            );
            assert_eq!(f.form().2, 0, "{kind:?}: the next field");
        }
    }

    // ---- NS-70: the engine of an agent ----

    /// The Tech Leader agent of NS-2, of Codex, opened (with the jail: `FakeLauncher::new(true)`)
    /// and ended: stopped, its node selected.
    fn stopped_codex_agent() -> (Fixture, FakeLauncher, i64) {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.select(f.tnode("NS-2"));
        f.open_kind_with(StageType::TechLeader, agents::Engine::Codex, &mut launcher);
        let id = launcher.ids[0];
        f.app.agent_ended(id, 0);
        assert_eq!(f.app.selected, Fixture::anode(id));
        f.app.status = None;
        (f, launcher, id)
    }

    /// After the type, the step Motor (decision P2 of the plan): Claude selected, ↑/↓ move between
    /// the two, Enter on Claude goes to the session with Claude; Esc closes it, writing nothing.
    #[test]
    fn the_step_motor_comes_after_the_type_with_claude_selected() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.open_engine_step(StageType::Development);
        assert_eq!(f.engine_step(), (StageType::Development, 0, false, false));
        f.key(KeyCode::Up);
        assert_eq!(f.engine_step().1, 0);
        f.key(KeyCode::Down);
        assert_eq!(f.engine_step().1, 1);
        f.key(KeyCode::Char('j'));
        assert_eq!(f.engine_step().1, 1, "two engines");
        f.key(KeyCode::Char('k'));
        assert_eq!(f.engine_step().1, 0);
        assert_eq!(f.key(KeyCode::Esc), Action::None);
        assert_eq!(f.app.dialog, None);
        assert!(f.agent_rows().is_empty());
        // The menu of an epic has it too.
        let (mut f, _) = with_epic();
        let mut launcher = FakeLauncher::new(false);
        f.select(NodeId::Epic(f.epic_of("EPIC-1").id));
        match f.ch('g') {
            Action::CheckAgent { project, holder } => {
                f.app.check_agent(&project, &holder, &mut launcher);
            }
            other => panic!("no CheckAgent: {other:?}"),
        }
        f.open_engine_step(StageType::PoDiscussion);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseSession {
                engine: agents::Engine::Claude,
                ..
            })
        ));
    }

    #[test]
    fn missing_preferred_claude_falls_back_to_codex_and_refuses_enter_on_claude() {
        let (mut f, _) = with_agents();
        f.app.deps = no_claude();
        f.app.engines.chosen = Some(Engine::ALL.to_vec());
        f.g(&mut FakeLauncher::new(false));
        f.choose_type_for_agent(StageType::TechLeader);
        assert_eq!(f.engine_step().1, 1);
        f.key(KeyCode::Up);
        f.key(KeyCode::Enter);
        assert_eq!(f.status(), Some(crate::claude::MISSING_MESSAGE));
        assert_eq!(f.engine_step().1, 0);
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseSession {
                engine: Engine::Codex,
                ..
            })
        ));
    }

    #[test]
    fn codex_without_codex_in_the_path_is_refused_on_the_step_motor() {
        let (mut f, _) = with_agents();
        f.app.engines.chosen = Some(Engine::ALL.to_vec());
        f.app.deps.codex = false;
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.open_engine_step(StageType::Review);
        f.key(KeyCode::Down);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.status(), Some(crate::codex::MISSING_MESSAGE));
        assert_eq!(f.engine_step().1, 1, "open, on Codex");
        f.key(KeyCode::Up);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ChooseSession {
                engine: agents::Engine::Claude,
                ..
            })
        ));
        assert_eq!(f.status(), None);
    }

    /// The step knows, read when it opens (the ui reads no disk), whether the project has a
    /// `.codex/` folder and whether the ticket already has an agent of the stage of the type (of
    /// any engine and state).
    #[test]
    fn the_step_motor_knows_the_codex_folder_and_an_agent_of_the_same_stage() {
        let (mut f, launcher, id) = stopped_agent();
        let project = launcher.spawns[0].0.clone();
        let mut launcher = FakeLauncher::new(false);
        f.select(f.tnode("NS-2"));
        f.g(&mut launcher);
        f.open_engine_step(StageType::TechLeader);
        assert_eq!(f.engine_step(), (StageType::TechLeader, 0, false, true));
        f.key(KeyCode::Esc);
        // Archived, it still counts; another stage does not.
        f.app.db.archive_agent(id).unwrap();
        fs::create_dir_all(project.join(".codex")).unwrap();
        f.select(f.tnode("NS-2"));
        f.g(&mut launcher);
        f.open_engine_step(StageType::TechLeader);
        assert_eq!(f.engine_step(), (StageType::TechLeader, 0, true, true));
        f.key(KeyCode::Esc);
        f.g(&mut launcher);
        f.open_engine_step(StageType::Development);
        assert_eq!(f.engine_step(), (StageType::Development, 0, true, false));
        // Another ticket: no agent of its own.
        f.key(KeyCode::Esc);
        f.select(f.tnode("NS-1"));
        f.g(&mut launcher);
        f.open_engine_step(StageType::TechLeader);
        assert!(!f.engine_step().3);
    }

    /// A failing read of the warning of the same stage (review of the NS-70, finding 6) is an
    /// error of the database on the bar, as any other, and the step Motor does not open: before,
    /// it read as "no agent", and the warning was lost without a word.
    #[test]
    fn a_failing_read_of_the_same_stage_stops_on_the_bar() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.select(f.tnode("NS-2"));
        f.g(&mut launcher);
        f.app
            .db
            .connection()
            .execute_batch("ALTER TABLE agents RENAME TO agents_gone")
            .unwrap();
        f.choose_type_for_agent(StageType::TechLeader);
        assert!(f.app.dialog.is_none(), "{:?}", f.app.dialog);
        assert!(
            f.status()
                .is_some_and(|s| s.starts_with("Erro no banco do nick")),
            "{:?}",
            f.status()
        );
    }

    /// The whole flow with Codex: the form and the preview of always, then the agent stored with
    /// its engine and launched with it (`Launch::New`); its session is a new UUID of the nick
    /// (decision P1), as with Claude.
    #[test]
    fn a_codex_agent_opens_with_its_engine_stored_and_launched() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.open_kind_with(StageType::Development, agents::Engine::Codex, &mut launcher);
        assert_eq!(launcher.engines, [agents::Engine::Codex]);
        let agent = f.app.db.get_agent(launcher.ids[0]).unwrap().unwrap();
        assert_eq!(agent.engine(), agents::Engine::Codex);
        assert_eq!(agent.stage, "development");
        assert!(launch::is_session_id(agent.session_id.as_bytes()));
        assert_eq!(launcher.spawns[0].1, agent.session_id);
        assert_eq!(f.app.focus, Focus::Terminal);
        // Claude, as before.
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.open_kind(StageType::Development, &mut launcher);
        assert_eq!(launcher.engines, [agents::Engine::Claude]);
        let agent = f.app.db.get_agent(launcher.ids[0]).unwrap().unwrap();
        assert_eq!(agent.engine(), agents::Engine::Claude);
    }

    #[test]
    fn codex_link_opens_the_session_field_and_resumes_an_old_conversation() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(false);
        f.g(&mut launcher);
        f.open_engine_step(StageType::Development);
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        f.key(KeyCode::Down);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.status(), None);
        assert!(matches!(f.app.dialog, Some(Dialog::LinkSession { .. })));
        assert!(launcher.link_checks.is_empty());
        launcher.link = Ok(LinkCheck::Ready {
            latest: CODEX_SESSION.into(),
            age: LINK_RECENT_SECS,
        });
        let action = f.paste_link(CODEX_SESSION);
        f.run_link(action, &mut launcher);
        assert_eq!(launcher.engines, [Engine::Codex]);
        assert_eq!(launcher.resume_jails, [None]);
        let agent = f.app.db.get_agent(launcher.ids[0]).unwrap().unwrap();
        assert_eq!(agent.session_id, CODEX_SESSION);
        assert_eq!(agent.resume_session_id.as_deref(), Some(CODEX_SESSION));
    }

    #[test]
    fn codex_link_refusals_keep_the_id_in_the_field() {
        for (result, reason) in [
            (LinkCheck::Missing, "no índice do codex deste projeto"),
            (LinkCheck::UnknownCwd, "formato do índice do codex"),
            (LinkCheck::OtherCwd("/outro".into()), "foi aberta em /outro"),
        ] {
            let (mut f, _) = with_agents();
            let mut launcher = FakeLauncher::new(false);
            f.g(&mut launcher);
            f.open_engine_step(StageType::Development);
            f.key(KeyCode::Down);
            f.key(KeyCode::Enter);
            f.key(KeyCode::Down);
            f.key(KeyCode::Enter);
            launcher.link = Ok(result);
            let action = f.paste_link(CODEX_SESSION);
            f.run_link(action, &mut launcher);
            assert!(f.status().unwrap().contains(reason));
            assert!(matches!(
                &f.app.dialog,
                Some(Dialog::LinkSession { engine: Engine::Codex, input, .. }) if input == CODEX_SESSION
            ));
            assert_eq!(launcher.link_checks, [CODEX_SESSION]);
            assert_eq!(launcher.link_engines, [Engine::Codex]);
            assert!(launcher.spawns.is_empty());
        }
    }

    const CODEX_SESSION: &str = "01a25336-098b-76c1-8bbe-5ae48613245f";

    #[test]
    fn a_stopped_codex_agent_resumes_its_discovered_session() {
        let (mut f, mut launcher, id) = stopped_codex_agent();
        let saved = f.app.db.get_agent(id).unwrap().unwrap();
        assert_eq!(saved.last_jail, Some(true));
        launcher.codex_lookup = crate::codex::index::Lookup::Found(CODEX_SESSION.into());
        assert!(f.r(&mut launcher));
        assert_eq!(launcher.codex_checks, [saved.session_id]);
        assert_eq!(launcher.conversations, [CODEX_SESSION]);
        assert_eq!(launcher.conversation_engines, [Engine::Codex]);
        assert_eq!(launcher.engines, [Engine::Codex, Engine::Codex]);
        assert_eq!(launcher.spawns[1].1, CODEX_SESSION);
        assert_eq!(launcher.resume_jails, [Some(true)]);
        assert_eq!(
            f.app.db.get_agent(id).unwrap().unwrap().effective_session(),
            CODEX_SESSION
        );
    }

    #[test]
    fn codex_lookup_failures_keep_the_agent_stopped_and_retryable() {
        use crate::codex::index::Lookup;
        let (mut f, mut launcher, id) = stopped_codex_agent();
        for (lookup, reason) in [
            (
                Lookup::NotFound,
                "nenhuma sessão do índice do codex tem o marcador",
            ),
            (Lookup::NoIndex, "não existe"),
            (
                Lookup::Unreadable("coluna ausente".into()),
                "coluna ausente",
            ),
            (Lookup::Ambiguous(2), "2 sessões do codex têm o marcador"),
        ] {
            launcher.codex_lookup = lookup;
            assert!(f.r(&mut launcher));
            assert!(f.status().unwrap().contains(reason));
            assert!(f.status().unwrap().ends_with("com codex resume."));
            assert_eq!(f.state_of(id), "stopped");
            assert_eq!(
                f.app.db.get_agent(id).unwrap().unwrap().resume_session_id,
                None
            );
            assert!(launcher.conversations.is_empty());
            assert_eq!(launcher.spawns.len(), 1);
        }
        assert_eq!(launcher.codex_checks.len(), 4);
    }

    #[test]
    fn codex_end_records_the_session_or_appends_the_refusal_to_the_bar() {
        let (mut f, mut launcher, id) = stopped_codex_agent();
        f.app.status = Some("Agente encerrado.".into());
        f.app.record_codex_session(id, &mut launcher);
        assert!(
            f.status()
                .unwrap()
                .starts_with("Agente encerrado. Não achei")
        );
        launcher.codex_lookup = crate::codex::index::Lookup::Found(CODEX_SESSION.into());
        f.app.status = Some("Agente encerrado.".into());
        f.app.record_codex_session(id, &mut launcher);
        assert_eq!(f.status(), Some("Agente encerrado."));
        assert_eq!(
            f.app.db.get_agent(id).unwrap().unwrap().effective_session(),
            CODEX_SESSION
        );

        let (mut f, mut launcher, id) = stopped_agent();
        f.app.record_codex_session(id, &mut launcher);
        assert!(launcher.codex_checks.is_empty());
    }

    #[test]
    fn codex_refuses_a_discovered_session_that_belongs_to_another_agent() {
        let (mut f, mut launcher, id) = stopped_codex_agent();
        let agent = f.app.db.get_agent(id).unwrap().unwrap();
        f.app
            .db
            .insert_agent(
                agent.owner,
                "po",
                "claude",
                CODEX_SESSION,
                "Dono da sessão",
                "NS-2",
                None,
            )
            .unwrap();
        launcher.codex_lookup = crate::codex::index::Lookup::Found(CODEX_SESSION.into());
        assert!(f.r(&mut launcher));
        assert!(f.status().unwrap().starts_with(&format!(
            "A sessão {CODEX_SESSION} do codex já pertence ao agente Dono da sessão."
        )));
        assert!(launcher.conversations.is_empty());
        assert_eq!(launcher.spawns.len(), 1);
    }

    #[test]
    fn codex_resume_uses_its_program_and_reports_a_lost_conversation() {
        let (mut f, mut launcher, id) = stopped_codex_agent();
        f.app.db.set_codex_session(id, CODEX_SESSION).unwrap();
        f.app.deps.codex = false;
        assert!(f.r(&mut launcher));
        assert_eq!(f.status(), Some(crate::codex::MISSING_MESSAGE));
        assert!(launcher.conversations.is_empty());
        f.app.deps.codex = true;
        f.app.deps.claude = false;
        launcher.conversation = Ok(false);
        assert!(f.r(&mut launcher));
        assert!(
            matches!(f.app.dialog, Some(Dialog::ConversationLost { agent, .. }) if agent.engine() == Engine::Codex)
        );
        assert_eq!(launcher.conversations, [CODEX_SESSION]);
        assert_eq!(launcher.conversation_engines, [Engine::Codex]);
        assert!(launcher.codex_checks.is_empty());
    }

    #[test]
    fn l_keeps_a_live_codex_agent_when_its_session_is_missing() {
        let (mut f, _) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        f.open_kind_with(StageType::Development, Engine::Codex, &mut launcher);
        let id = launcher.ids[0];
        f.shortcut();
        assert_eq!(f.ch('l'), Action::CheckJailToggle(id));
        f.app.check_jail_toggle(id, &mut launcher);
        assert!(f.status().unwrap().contains("Ele não pode ser retomado"));
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.state_of(id), "active");
        assert_eq!(launcher.spawns.len(), 1);
        assert!(f.app.agent(id).is_some());
    }

    #[test]
    fn l_on_a_codex_agent_confirms_and_restarts_with_the_requested_jail() {
        let (mut f, mut launcher, id) = stopped_codex_agent();
        f.app.db.set_codex_session(id, CODEX_SESSION).unwrap();
        f.ch('l');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmJailToggle { release: true, .. })
        ));
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.ch('s')
        else {
            panic!("no resume")
        };
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert_eq!(
            f.app.db.get_agent(id).unwrap().unwrap().last_jail,
            Some(false)
        );
        f.shortcut();
        f.ch('l');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmJailToggle { release: false, .. })
        ));
        assert!(matches!(
            f.ch('s'),
            Action::ToggleJail { release: false, .. }
        ));
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.app.agent_stopped_for_jail(id, false)
        else {
            panic!("no resume")
        };
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert_eq!(
            f.app.db.get_agent(id).unwrap().unwrap().last_jail,
            Some(true)
        );
        assert_eq!(launcher.jail_offs, [true, false]);
    }

    /// A Codex agent is deleted as any other (NS-68), and the bar cites the folder of codex.
    #[test]
    fn delete_of_a_codex_agent_cites_the_folder_of_codex() {
        let (mut f, _, id) = stopped_codex_agent();
        first_dialog(&mut f, id, false);
        f.ch('s');
        f.ch('s');
        assert_eq!(f.app.db.get_agent(id).unwrap(), None);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 foi apagado do nick. A conversa do codex \
                 continua em ~/.codex."
            )
        );
    }

    // ---- NS-68: deleting an agent ----

    const DELETED: &str = "O agente proj · Tech Leader · NS-2 foi apagado do nick. A conversa do \
                           claude continua em ~/.claude.";
    const CANCELLED: &str = "Cancelado. Nada foi apagado.";

    impl Fixture {
        fn del(&mut self) -> Action {
            self.key(KeyCode::Delete)
        }

        /// Every agent row, the ticket NS-2 and its history: what a cancel leaves as it was.
        fn snapshot(&self) -> (Vec<Agent>, Ticket, Vec<crate::db::StageChangeRow>) {
            let ticket = self.ticket_of("NS-2");
            (
                crate::db::test_support::all_agents(&self.app.db),
                self.app.db.get_ticket(ticket.id).unwrap().unwrap(),
                self.app.db.list_stage_changes(ticket.id).unwrap(),
            )
        }

        fn lock_of(&self, id: i64) -> PathBuf {
            self.agents_dir()
                .join(format!("{}.lock", self.session_of(id)))
        }
    }

    /// `Delete` on the selected agent: the first dialog, with `live`.
    fn first_dialog(f: &mut Fixture, id: i64, live: bool) {
        assert_eq!(f.del(), Action::None);
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmDeleteAgent {
                agent: f.app.agent_record(id).unwrap().clone(),
                live
            })
        );
    }

    #[test]
    fn delete_on_a_stopped_an_archived_or_a_live_agent_opens_the_first_dialog() {
        let (mut f, _, id) = stopped_agent();
        f.app.status = Some("antes".into());
        first_dialog(&mut f, id, false);
        assert_eq!(f.status(), None);
        f.app.dialog = None;
        f.app.db.archive_agent(id).unwrap();
        f.ch('f');
        f.select(Fixture::anode(id));
        first_dialog(&mut f, id, false);
        let mut f = live_agent();
        let id = f.app.agents[0].id;
        first_dialog(&mut f, id, true);
    }

    #[test]
    fn delete_on_an_agent_active_in_another_nick_or_unknown_is_refused_without_a_dialog() {
        let (mut f, _) = with_agents();
        let id = f.foreign_agent("NS-1", "outro-1");
        let mut child = agents::test_support::hold_lock(&f.agents_dir().join("outro-1.lock"));
        assert_eq!(f.del(), Action::None);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Review · NS-1 está ativo em outro nick e não pode ser apagado \
                 aqui."
            )
        );
        assert_eq!(f.state_of(id), "active");
        // Its lock free now (its nick died): as a stopped one (the criterion of the `r`).
        first_dialog(&mut f, id, false);
        f.app.dialog = None;
        f.app
            .db
            .connection()
            .execute("UPDATE agents SET state = 'future' WHERE id = ?1", [id])
            .unwrap();
        f.app.refresh_tree();
        assert_eq!(f.del(), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Review · NS-1 está num estado que este nick não conhece (future)."
            )
        );
        assert_eq!(f.state_of(id), "future");
    }

    #[test]
    fn delete_with_a_modifier_or_on_another_node_does_nothing() {
        let (mut f, _, id) = stopped_agent();
        for modifiers in [
            KeyModifiers::SHIFT,
            KeyModifiers::CONTROL,
            KeyModifiers::ALT,
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        ] {
            f.app.status = Some("antes".into());
            assert_eq!(f.mods(KeyCode::Delete, modifiers), Action::None);
            assert_eq!(f.app.dialog, None, "{modifiers:?}");
            assert_eq!(f.status(), Some("antes"), "{modifiers:?}");
        }
        assert_eq!(f.state_of(id), "stopped");
        let (mut f, _) = with_epic();
        let project = NodeId::Project(f.app.rows[0].project.id);
        let nodes = [MODULE, project, f.tnode("NS-1"), f.epic_node("EPIC-1")];
        for node in nodes {
            f.select(node);
            f.app.status = Some("antes".into());
            let before = f.snapshot();
            assert_eq!(f.del(), Action::None);
            assert_eq!(f.app.dialog, None, "{node:?}");
            assert_eq!(f.status(), Some("antes"), "{node:?}");
            assert_eq!(f.snapshot(), before);
        }
    }

    #[test]
    fn delete_on_the_terminal_of_a_live_agent_goes_to_claude() {
        let (mut f, _) = running();
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.del(), Action::Send(b"\x1b[3~".to_vec()));
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn s_on_the_first_dialog_opens_the_second_and_any_other_key_cancels() {
        for yes in ['s', 'S'] {
            let (mut f, _, id) = stopped_agent();
            first_dialog(&mut f, id, false);
            assert_eq!(f.ch(yes), Action::None);
            assert_eq!(
                f.app.dialog,
                Some(Dialog::ConfirmDeleteAgentAgain {
                    agent: f.app.agent_record(id).unwrap().clone(),
                    live: false
                }),
                "{yes}"
            );
        }
        for code in [
            KeyCode::Char('n'),
            KeyCode::Esc,
            KeyCode::Enter,
            KeyCode::Char('x'),
            KeyCode::Delete,
        ] {
            let (mut f, _, id) = stopped_agent();
            let before = f.snapshot();
            first_dialog(&mut f, id, false);
            assert_eq!(f.key(code), Action::None);
            assert_eq!(f.app.dialog, None, "{code:?}");
            assert_eq!(f.status(), Some(CANCELLED), "{code:?}");
            assert_eq!(f.snapshot(), before, "{code:?}");
            assert_eq!(f.app.selected, Fixture::anode(id), "{code:?}");
            // And on the second one.
            first_dialog(&mut f, id, false);
            f.ch('s');
            assert_eq!(f.key(code), Action::None);
            assert_eq!(f.app.dialog, None, "{code:?}");
            assert_eq!(f.status(), Some(CANCELLED), "{code:?}");
            assert_eq!(f.snapshot(), before, "{code:?}");
            assert!(!f.lock_of(id).exists(), "{code:?}: no lock left");
            assert_eq!(f.app.selected, Fixture::anode(id), "{code:?}");
        }
    }

    #[test]
    fn s_s_deletes_a_stopped_agent_and_selects_its_ticket() {
        for yes in ['s', 'S'] {
            let (mut f, _, id) = stopped_agent();
            let (agents, ticket, history) = f.snapshot();
            let lock = f.lock_of(id);
            first_dialog(&mut f, id, false);
            f.ch(yes);
            assert_eq!(f.ch(yes), Action::None, "deleted at once, not by the loop");
            assert_eq!(f.app.dialog, None);
            assert_eq!(f.app.db.get_agent(id).unwrap(), None);
            let others: Vec<Agent> = agents.into_iter().filter(|a| a.id != id).collect();
            assert_eq!(f.snapshot(), (others, ticket.clone(), history.clone()));
            assert!(!lock.exists(), "no lock left");
            assert_eq!(f.status(), Some(DELETED));
            assert_eq!(f.app.selected, NodeId::Ticket(ticket.id), "its ticket");
            assert!(
                !f.rows().contains(&Fixture::anode(id)),
                "gone from the tree"
            );
        }
    }

    #[test]
    fn s_s_deletes_an_archived_agent_and_one_of_an_epic_selects_the_epic() {
        let (mut f, _, id) = stopped_agent();
        f.app.db.archive_agent(id).unwrap();
        f.ch('f');
        f.select(Fixture::anode(id));
        first_dialog(&mut f, id, false);
        f.ch('s');
        f.ch('s');
        assert_eq!(f.app.db.get_agent(id).unwrap(), None);
        assert_eq!(f.status(), Some(DELETED));
        assert_eq!(f.app.selected, f.tnode("NS-2"));
        // An agent of an epic.
        let (mut f, _) = with_epic();
        let epic = f.epic_of("EPIC-1");
        let agent = f
            .app
            .db
            .insert_agent(
                Owner::Epic(epic.id),
                "po",
                "claude",
                "e-1",
                "proj · PO · EPIC-1",
                "EPIC-1",
                None,
            )
            .unwrap();
        f.app.db.stop_agent(agent.id).unwrap();
        f.app.refresh_tree();
        f.select(Fixture::anode(agent.id));
        first_dialog(&mut f, agent.id, false);
        f.ch('s');
        f.ch('s');
        assert_eq!(f.app.db.get_agent(agent.id).unwrap(), None);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · PO · EPIC-1 foi apagado do nick. A conversa do claude continua \
                 em ~/.claude."
            )
        );
        assert_eq!(f.app.selected, NodeId::Epic(epic.id), "its epic");
        assert_eq!(f.app.db.get_epic(epic.id).unwrap(), Some(epic));
    }

    #[test]
    fn s_s_on_a_live_agent_ends_it_by_the_loop_then_deletes_it() {
        let mut f = live_agent();
        let id = f.app.agents[0].id;
        assert_eq!(f.app.shown(), Some(id));
        let (agents, ticket, history) = f.snapshot();
        let lock = f.lock_of(id);
        assert!(lock.exists());
        first_dialog(&mut f, id, true);
        f.ch('s');
        assert_eq!(
            f.app.dialog,
            Some(Dialog::ConfirmDeleteAgentAgain {
                agent: f.app.agent_record(id).unwrap().clone(),
                live: true
            })
        );
        assert_eq!(f.ch('s'), Action::DeleteAgent(id));
        assert_eq!(
            f.state_of(id),
            "active",
            "nothing deleted before the loop ends it"
        );
        // As the loop does, after terminating its session.
        f.app.delete_agent_after_end(id);
        assert!(f.app.agents.is_empty(), "no longer running");
        assert_eq!(f.app.shown(), None);
        assert_eq!(f.app.focus, Focus::List);
        assert_eq!(f.app.db.get_agent(id).unwrap(), None);
        let others: Vec<Agent> = agents.into_iter().filter(|a| a.id != id).collect();
        assert_eq!(f.snapshot(), (others, ticket.clone(), history));
        assert!(!lock.exists(), "no lock left");
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 foi encerrado e apagado do nick. A conversa \
                 do claude continua em ~/.claude."
            )
        );
        assert_eq!(f.app.selected, NodeId::Ticket(ticket.id));
    }

    /// D4: the last `s` reads the state of now, not the one of the dialog.
    #[test]
    fn the_last_s_acts_by_the_state_of_now() {
        // It ended alone with the box open: deleted at once, without the loop.
        let mut f = live_agent();
        let id = f.app.agents[0].id;
        first_dialog(&mut f, id, true);
        f.ch('s');
        f.app.agent_ended(id, 0);
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(f.app.db.get_agent(id).unwrap(), None);
        assert_eq!(f.status(), Some(DELETED));
        // Another nick took it with the box open: refused.
        let (mut f, _, id) = stopped_agent();
        first_dialog(&mut f, id, false);
        f.ch('s');
        let before = f.snapshot();
        let mut child = agents::test_support::hold_lock(&f.lock_of(id));
        assert_eq!(f.ch('s'), Action::None);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 está ativo em outro nick e não pode ser \
                 apagado aqui."
            )
        );
        assert_eq!(f.snapshot(), before);
        // Gone with the box open.
        let (mut f, _, id) = stopped_agent();
        first_dialog(&mut f, id, false);
        f.ch('s');
        f.app
            .db
            .connection()
            .execute("DELETE FROM agents WHERE id = ?1", [id])
            .unwrap();
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some("O agente proj · Tech Leader · NS-2 não existe mais no banco.")
        );
        // A state of now this nick does not know.
        let (mut f, _, id) = stopped_agent();
        first_dialog(&mut f, id, false);
        f.ch('s');
        f.app
            .db
            .connection()
            .execute("UPDATE agents SET state = 'future' WHERE id = ?1", [id])
            .unwrap();
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some(
                "O agente proj · Tech Leader · NS-2 está num estado que este nick não conhece \
                 (future)."
            )
        );
        assert_eq!(f.state_of(id), "future");
    }

    /// D5: a nick without the directory of the locks (only in tests) deletes nothing.
    #[test]
    fn without_the_directory_of_the_locks_nothing_is_deleted() {
        let (mut f, _, id) = stopped_agent();
        first_dialog(&mut f, id, false);
        f.ch('s');
        f.app.agents_dir = None;
        let before = f.snapshot();
        assert_eq!(f.ch('s'), Action::None);
        assert_eq!(
            f.status(),
            Some("Não consegui abrir o agente: sem a pasta das travas.")
        );
        assert_eq!(f.snapshot(), before);
    }

    /// D7: the owner hidden by the filters after the delete (a hidden ticket that only stayed on
    /// the tree for its live agent, decision 7 of NS-38): the rule of `select`/`refresh` for a
    /// node that left the tree (decision 9 of NS-38).
    #[test]
    fn a_hidden_owner_follows_the_rule_of_a_node_that_left_the_tree() {
        let mut f = live_agent();
        let id = f.app.agents[0].id;
        let ticket = f.ticket_of("NS-2");
        tickets::hide(&f.app.db, &ticket).unwrap();
        f.app.refresh_tree();
        assert!(
            f.rows().contains(&NodeId::Ticket(ticket.id)),
            "kept by its live agent"
        );
        first_dialog(&mut f, id, true);
        f.ch('s');
        assert_eq!(f.ch('s'), Action::DeleteAgent(id));
        f.app.delete_agent_after_end(id);
        assert_eq!(f.app.db.get_agent(id).unwrap(), None);
        assert!(!f.rows().contains(&NodeId::Ticket(ticket.id)), "hidden now");
        assert_eq!(f.app.selected, f.tnode("NS-1"), "the next sibling");
    }

    // ---- NS-59: the snapshot of every key on every place ----

    /// A place of the snapshot: its name and how to build it.
    type SnapshotPlace = (&'static str, fn() -> Fixture);

    /// The places of the snapshot (NS-59, D10): a name and a fixture built fresh for each key,
    /// on each kind of node of the tree, the settings, the terminal of an agent and two dialogs.
    fn snapshot_places() -> Vec<SnapshotPlace> {
        vec![
            ("modulo", fixture),
            ("projeto", || {
                let (mut f, _) = with_agents();
                f.on_project();
                f
            }),
            ("epico", || with_epic().0),
            ("ticket", || {
                let (mut f, _) = with_epic();
                f.select_key("NS-1");
                f
            }),
            ("agente_vivo_na_jail", || {
                let f = live_agent();
                let id = f.app.agents[0].id;
                assert_eq!(f.app.jail_toggle(id), Some(true));
                f
            }),
            ("agente_vivo_liberado", || {
                let mut f = live_agent();
                f.app.agents[0].jail = false;
                let id = f.app.agents[0].id;
                assert_eq!(f.app.jail_toggle(id), Some(false));
                f
            }),
            ("agente_vivo_sem_jail", || {
                let mut f = live_agent();
                f.app.agents[0].project_jail = false;
                let id = f.app.agents[0].id;
                assert_eq!(f.app.jail_toggle(id), None);
                f
            }),
            ("agente_parado", || {
                let (mut f, _, id) = stopped_agent();
                f.app.rows[0].jail = None;
                assert_eq!(f.app.jail_toggle(id), None);
                f
            }),
            ("agente_parado_na_jail", || {
                let (f, _, id) = stopped_agent();
                assert_eq!(f.app.jail_toggle(id), Some(true));
                f
            }),
            ("agente_arquivado", || {
                let (mut f, _, id) = stopped_agent();
                let agent = f.app.agent_record(id).unwrap().clone();
                agents::archive(&f.app.db, &agent).unwrap();
                // The archived ones are on the tree with the hidden ones (`f`).
                f.ch('f');
                f.select(Fixture::anode(id));
                assert_eq!(f.state_of(id), "archived");
                f
            }),
            ("agente_de_outro_nick", || with_every_node().0),
            ("suite_rodando", || {
                let (mut f, mut launcher) = with_suite("make test");
                let run = f.review_after_suite(&mut launcher);
                assert_eq!(f.app.selected(), NodeId::ReviewChecks(run));
                f
            }),
            ("suite_que_falhou", || {
                let (mut f, mut launcher) = with_suite("make test");
                let run = f.review_after_suite(&mut launcher);
                assert_eq!(f.suite_ends(run, CheckOutcome::Failed), Action::None);
                f
            }),
            ("configuracoes", || {
                let mut f = fixture();
                f.ch('c');
                assert_eq!(f.app.screen, Screen::Settings);
                f
            }),
            ("terminal", || {
                let (f, _) = running();
                assert!(f.app.on_terminal());
                f
            }),
            ("dialogo_texto", || {
                let mut f = fixture();
                f.ch('a');
                assert!(matches!(f.app.dialog, Some(Dialog::AddPath { .. })));
                f
            }),
            ("dialogo_confirmacao", || {
                let (mut f, _) = with_agents();
                f.select_key("NS-1");
                f.ch('o');
                assert!(matches!(f.app.dialog, Some(Dialog::ConfirmHide { .. })));
                f
            }),
        ]
    }

    /// The keys of the snapshot (NS-59, D10): the letters, the arrows and the named keys, each
    /// with no modifier, Ctrl, Alt and Shift; the capitals with Shift (as the terminal sends
    /// them); Ctrl+\ (the reserved shortcut) and Ctrl+Z.
    fn snapshot_keys() -> Vec<KeyEvent> {
        let mut codes: Vec<KeyCode> = ('a'..='z').map(KeyCode::Char).collect();
        codes.extend([
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Insert,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::F(1),
            KeyCode::F(12),
        ]);
        let mut keys = Vec::new();
        for code in codes {
            for modifiers in [
                KeyModifiers::NONE,
                KeyModifiers::CONTROL,
                KeyModifiers::ALT,
                KeyModifiers::SHIFT,
            ] {
                keys.push(KeyEvent::new(code, modifiers));
            }
        }
        keys.extend(('A'..='Z').map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT)));
        keys.push(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        keys.push(KeyEvent::new(KeyCode::Char('Z'), KeyModifiers::CONTROL));
        keys
    }

    /// Every row of every table of the database as text, for the snapshot: `db_dump` shows a
    /// text as its bytes, which `Fixture::scrub` can't reach (the temporary folder, the ids),
    /// and a moment (`*_at`) as `<t>`.
    fn snapshot_db(f: &Fixture) -> String {
        use rusqlite::types::ValueRef;
        let conn = f.app.db.connection();
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' \
                 AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut dump = Vec::new();
        for table in tables {
            let mut stmt = conn
                .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))
                .unwrap();
            // The moments (`*_at`, RFC 3339) differ from one run to another.
            let moments: Vec<bool> = stmt
                .column_names()
                .map(|name| name.ends_with("_at"))
                .collect();
            let rows: Vec<String> = stmt
                .query_map([], |row| {
                    Ok((0..moments.len())
                        .map(|i| match row.get_ref(i).unwrap() {
                            ValueRef::Null => "NULL".to_string(),
                            _ if moments[i] => "<t>".to_string(),
                            ValueRef::Integer(n) => n.to_string(),
                            ValueRef::Real(x) => x.to_string(),
                            ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                            ValueRef::Blob(b) => format!("{b:?}"),
                        })
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            dump.extend(rows.into_iter().map(|row| format!("{table}: {row}")));
        }
        dump.join(" ; ")
    }

    /// NS-59, D10: what every key does on every place, written to the file of the variable
    /// `NICK_KEYS_SNAPSHOT`, one line per case: the place, the key, the action and the state
    /// after it (`Fixture::outcome`), the filter of the done ones and the whole database
    /// (`snapshot_db`), all `scrub`bed. Run before and after a change of the keys, the two files
    /// must be the same (docs/regras/tui.md; .nick/HISTORY.md, NS-59).
    #[test]
    #[ignore = "NS-59: retrato das teclas; rode com --ignored"]
    fn snapshot_of_every_key_on_every_place() {
        let Some(path) = std::env::var_os("NICK_KEYS_SNAPSHOT") else {
            panic!(
                "defina NICK_KEYS_SNAPSHOT com o arquivo do retrato: \
                 NICK_KEYS_SNAPSHOT=/caminho/teclas.txt cargo test --lib \
                 snapshot_of_every_key_on_every_place -- --ignored"
            );
        };
        let mut lines = Vec::new();
        for (place, setup) in snapshot_places() {
            for key in snapshot_keys() {
                let mut f = setup();
                let outcome = f.outcome(key);
                let dump = f.scrub(snapshot_db(&f));
                lines.push(format!(
                    "{place} | {:?} {:?} | {outcome} | hide_done {} | {dump}",
                    key.code, key.modifiers, f.app.tree.hide_done
                ));
            }
        }
        lines.push(String::new());
        fs::write(path, lines.join("\n")).unwrap();
    }
    #[test]
    fn stage_settings_refuse_before_open_or_resume() {
        let (mut f, p) = with_agents();
        let mut launcher = FakeLauncher::new(true);
        let set = |v: &str| {
            fs::write(
                projects::config_file(&p),
                format!("STAGE_EFFORTS=\"{v}\"\n"),
            )
            .unwrap()
        };
        set("review:claude=ultra");
        f.open_kind(StageType::Development, &mut launcher);
        assert!(
            launcher.ids.is_empty() && crate::db::test_support::all_agents(&f.app.db).is_empty()
        );
        assert!(f.status().unwrap().contains("STAGE_EFFORTS"));
        set("development:claude=high");
        f.open_kind(StageType::Development, &mut launcher);
        assert_eq!(launcher.variants[0].as_ref().unwrap().effort, "high");
        let id = launcher.ids[0];
        assert_eq!(f.app.run_settings[&id].effort, "high");
        f.app.agent_ended(id, 0);
        for value in ["bad", "development:claude=low", ""] {
            set(value);
            let agent = f.app.db.get_agent(id).unwrap().unwrap();
            f.app
                .check_resume(&p, &agent, ResumeJail::AsConfig, &mut launcher);
            if value == "bad" {
                assert_eq!(launcher.ids.len(), 1);
                assert_eq!(f.app.db.get_agent(id).unwrap().unwrap().state, "stopped");
                continue;
            }
            assert_eq!(
                launcher
                    .variants
                    .last()
                    .unwrap()
                    .as_ref()
                    .map(|a| a.effort.as_str()),
                (!value.is_empty()).then_some("low")
            );
            assert_eq!(
                f.app.run_settings[&id].effort,
                if value.is_empty() { "" } else { "low" }
            );
            f.app.agent_ended(id, 0);
        }
    }
    #[test]
    fn stage_settings_write_error_keeps_agent() {
        let (mut f, _) = with_agents();
        f.app
            .db
            .connection()
            .execute_batch(
                "CREATE TRIGGER fail BEFORE UPDATE OF run_model ON usage_agents
                 BEGIN SELECT RAISE(ABORT,'run failure'); END;",
            )
            .unwrap();
        f.open_kind(StageType::PoDiscussion, &mut FakeLauncher::new(true));
        assert_eq!(f.app.agents.len(), 1);
        assert!(f.status().unwrap().contains("run failure"));
    }
    #[test]
    fn stage_settings_invalid_bytes_in_form() {
        let (mut f, p) = with_config("");
        fs::write(
            projects::config_file(&p),
            b"STAGE_MODELS=\"review:codex=\xff\"\n",
        )
        .unwrap();
        f.ch('c');
        let Some(Dialog::Config(form)) = f.app.dialog.take() else {
            panic!()
        };
        f.app.save_config(*form);
        assert!(f.config_form().note.as_ref().unwrap().contains("codex=?"));
    }
    #[test]
    fn stage_settings_checked_even_when_unchanged() {
        for key in ["STAGE_MODELS", "STAGE_EFFORTS"] {
            let (mut f, _) = with_config(&format!("{key}=\"bad\"\n"));
            f.ch('c');
            let Some(Dialog::Config(form)) = f.app.dialog.take() else {
                panic!()
            };
            f.app.save_config(*form);
            assert!(f.config_form().note.as_ref().unwrap().contains(key));
        }
    }
    #[test]
    fn variants_after_new_session() {
        for mode in [
            "outside", "accept", "partial", "default", "refuse", "link", "cancel", "invalid",
        ] {
            let accepted = matches!(mode, "accept" | "partial");
            let (mut f, p) = with_agents();
            let mut launcher = FakeLauncher::new(true);
            fs::write(
                projects::config_file(&p),
                "STAGE_MODELS=\"po:claude=other\"\nSTAGE_EFFORTS=\"po:claude=high\"\n",
            )
            .unwrap();
            let dir = p.join(".nick/variants/fast");
            if mode != "outside" {
                std::fs::create_dir_all(&dir).unwrap();
                let effort = if mode == "partial" { "" } else { "low" };
                let conf = if mode == "invalid" {
                    String::new()
                } else {
                    format!(
                        "ENGINE=\"claude\"\nSTAGES=\"po\"\nMODEL=\"abc\"\nEFFORT=\"{effort}\"\nALTERNATE=\"true\"\n"
                    )
                };
                std::fs::write(dir.join("variant.conf"), conf).unwrap();
                std::fs::write(
                    dir.join(format!("{}.md", StageType::PoDiscussion.key())),
                    "special",
                )
                .unwrap();
            }
            f.app.draw = Some(Box::new(move |n| {
                assert_eq!(n, 2);
                assert!(!matches!(mode, "outside" | "link" | "invalid"));
                usize::from(mode != "default")
            }));
            f.g(&mut launcher);
            f.open_engine_step(StageType::PoDiscussion);
            f.key(KeyCode::Enter);
            if mode == "link" {
                f.key(KeyCode::Down);
                f.key(KeyCode::Enter);
                assert!(matches!(f.app.dialog, Some(Dialog::LinkSession { .. })));
                continue;
            }
            f.key(KeyCode::Enter);
            if mode == "invalid" {
                assert!(f.status().is_some());
                // The same warning does not show again on the next opening.
                f.app.dialog = None;
                f.app.status = None;
                f.g(&mut launcher);
                f.open_engine_step(StageType::PoDiscussion);
                f.key(KeyCode::Enter);
                f.key(KeyCode::Enter);
                assert!(f.status().is_none(), "{:?}", f.status());
                assert!(matches!(f.app.dialog, Some(Dialog::StageForm { .. })));
            }
            if !matches!(mode, "outside" | "invalid") {
                assert!(matches!(f.app.dialog, Some(Dialog::VariantDraw { .. })));
                if mode == "cancel" {
                    f.key(KeyCode::Esc);
                    assert!(f.app.dialog.is_none());
                    assert!(launcher.spawns.is_empty());
                    continue;
                }
                if mode == "refuse" {
                    f.ch('j');
                }
                f.key(KeyCode::Enter);
            }
            assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
            f.app.render_prompt(&mut launcher);
            assert_eq!(
                launcher.renders[0].1.template.as_deref(),
                accepted.then_some(b"special".as_slice())
            );
            let Action::OpenAgent {
                variant,
                suggestion,
                project,
                holder,
                kind,
                engine,
                log,
                precheck,
                checks,
            } = f.ch('s')
            else {
                panic!()
            };
            f.app.open_agent(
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
            let id = launcher.ids[0];
            let (applied, label) = f.app.db.agent_choice(id).unwrap();
            assert_eq!(variant.label(), label);
            let actual = launcher.variants[0].as_ref().unwrap();
            assert_eq!(actual.model, if accepted { "abc" } else { "other" });
            assert_eq!(actual.effort, if mode == "accept" { "low" } else { "high" });
            assert_eq!(applied.is_some(), accepted);
            assert_eq!(
                label.as_deref(),
                match mode {
                    "accept" | "partial" => Some("fast"),
                    "default" => Some("padrão (sorteado)"),
                    "refuse" => Some("padrão (recusou fast)"),
                    _ => None,
                }
            );
            if accepted {
                std::fs::rename(&dir, p.join("removed")).unwrap();
                for release in [true, false] {
                    let effort = if release { "medium" } else { "max" };
                    fs::write(
                        projects::config_file(&p),
                        format!("STAGE_EFFORTS=\"po:claude={effort}\"\n"),
                    )
                    .unwrap();
                    let Action::CheckResume {
                        project,
                        agent,
                        jail,
                    } = f.app.agent_stopped_for_jail(id, release)
                    else {
                        panic!()
                    };
                    f.app.check_resume(&project, &agent, jail, &mut launcher);
                    let resumed = launcher.variants.last().unwrap().as_ref().unwrap();
                    assert_eq!(resumed.model, "abc");
                    assert_eq!(
                        resumed.effort,
                        if mode == "partial" { effort } else { "low" }
                    );
                }
                assert_eq!(launcher.variants.len(), 3);
            }
        }
    }

    // ---- the suite before a Review (NS-96) ----

    use crate::checks::{self, CheckOutcome, Purpose};
    use crate::prompt::ReviewSuite;

    /// The summary the last render got.
    fn last_summary(launcher: &FakeLauncher) -> String {
        match &launcher.renders.last().unwrap().1.checks {
            Some(ReviewSuite::Result(summary)) => summary.clone(),
            other => panic!("no result: {other:?}"),
        }
    }

    /// The reader of a suite of `commands`, out of the jail.
    fn suite_of(commands: &'static str) -> SuiteReader {
        Box::new(move |_| {
            Ok(checks::Suite {
                checks: checks::parse(commands.as_bytes())?,
                timeout: std::time::Duration::from_secs(60),
                invalid_timeout: false,
                jail: checks::JailPolicy::default(),
                venv: None,
            })
        })
    }

    /// `with_agents` in a project whose suite is `commands`.
    fn with_suite(commands: &'static str) -> (Fixture, FakeLauncher) {
        let (mut f, _) = with_agents();
        f.app = f.app.with_suite_reader(suite_of(commands));
        let mut launcher = FakeLauncher::new(false);
        // What the render gives a Review with a result: a prompt with its block.
        launcher.render = Ok(Rendered {
            prompt: crate::prompt::checks_round_message(
                &ReviewSuite::Result("resumo".into()),
                "NS-1",
            ),
            ..rendered(1)
        });
        (f, launcher)
    }

    impl Fixture {
        /// `g`, the Review and its engine, up to the question of the suite.
        fn ask_checks(&mut self, launcher: &mut FakeLauncher) {
            self.g(launcher);
            self.choose_type_for_agent(StageType::Review);
            self.key(KeyCode::Enter);
            self.key(KeyCode::Enter);
        }

        /// The whole flow of a Review that waits for its suite: the run started.
        fn review_after_suite(&mut self, launcher: &mut FakeLauncher) -> i64 {
            self.ask_checks(launcher);
            assert!(matches!(
                self.app.dialog,
                Some(Dialog::AskChecks { index: 0, .. })
            ));
            self.key(KeyCode::Enter);
            assert_eq!(self.fill_and_enter(), Action::RenderPrompt);
            self.app.render_prompt(launcher);
            assert_eq!(self.ch('s'), Action::None);
            self.started()
        }

        /// The run of the next job, as the loop takes it.
        fn started(&mut self) -> i64 {
            self.app
                .take_check_job()
                .unwrap_or_else(|| panic!("no job: {:?}", self.app.status))
                .run
        }

        /// The end of the run `run`, with a single command ended as `outcome`.
        fn suite_ends(&mut self, run: i64, outcome: CheckOutcome) -> Action {
            self.finish_suite(run, outcome, None)
        }

        fn logged_failure(&mut self, run: i64) {
            use std::io::Write;
            let (mut file, path) =
                docs::create_check_log(&self.project_path(), "NS-1", run, 1).unwrap();
            writeln!(
                file,
                "{}ERR_PNPM\n{}FAIL middle\n{}footer",
                "ok\n".repeat(20),
                "ok\n".repeat(20),
                "ok\n".repeat(60)
            )
            .unwrap();
            assert_eq!(
                self.finish_suite(run, CheckOutcome::Failed, Some(path)),
                Action::None
            );
        }

        fn finish_suite(
            &mut self,
            run: i64,
            outcome: CheckOutcome,
            output_path: Option<String>,
        ) -> Action {
            self.app
                .check_event(checks::Event::Started { run, position: 1 });
            let step = self.app.check_event(checks::Event::Step {
                run,
                result: checks::CheckResult {
                    position: 1,
                    command: "make test".into(),
                    outcome,
                    exit_code: Some(i32::from(outcome != CheckOutcome::Passed)),
                    duration: Some(std::time::Duration::from_secs(1)),
                    logged: output_path.is_some(),
                    truncated: false,
                },
                output_path,
            });
            assert_eq!(step, Action::None);
            self.app.check_event(checks::Event::Done {
                run,
                outcome: checks::outcome_of(&[outcome], None),
                duration: std::time::Duration::from_secs(1),
                after: checks::After::Same,
                error: None,
            })
        }

        fn check_run(&self, run: i64) -> Option<checks::Run> {
            self.app.db.check_run(run).unwrap()
        }

        /// The ticket of `NS-1`, read now.
        fn stage_of_ns1(&self) -> String {
            self.ticket_of("NS-1").stage
        }

        fn deliveries(&self) -> Vec<(i64, String)> {
            let mut stmt = self
                .app
                .db
                .connection()
                .prepare("SELECT run_id, kind FROM check_deliveries ORDER BY rowid")
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        }

        /// A live Review of NS-1 opened without the suite, with the focus back on the list.
        fn live_review(&mut self, launcher: &mut FakeLauncher) -> i64 {
            self.ask_checks(launcher);
            self.key(KeyCode::Down);
            self.key(KeyCode::Enter);
            assert_eq!(self.fill_and_enter(), Action::RenderPrompt);
            self.app.render_prompt(launcher);
            let Action::OpenAgent {
                variant,
                suggestion,
                project,
                holder,
                kind,
                engine,
                log,
                precheck,
                checks,
            } = self.ch('s')
            else {
                panic!("no OpenAgent: {:?}", self.app.dialog);
            };
            // NS-109: without the suite, the agent is asked to run it.
            let checks = checks.expect("the request");
            assert_eq!((checks.run, checks.handover), (None, Handover::Request));
            let checks = Some(checks);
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
                launcher,
            );
            assert_eq!(self.shortcut(), Action::None);
            assert_eq!(self.app.focus, Focus::List);
            self.app.agents.last().unwrap().id
        }
    }

    /// Without a suite, the flow of a Review is the one of before; and only a Review asks.
    #[test]
    fn the_suite_is_only_asked_for_a_review_of_a_project_with_one() {
        let (mut f, mut launcher) = with_suite(" ; ");
        f.ask_checks(&mut launcher);
        assert_eq!(f.form().0, StageType::Review);
        let (mut f, mut launcher) = with_suite("make test");
        f.g(&mut launcher);
        f.pick(StageType::Development);
        assert_eq!(f.form().0, StageType::Development);
    }

    #[test]
    fn a_suite_that_cannot_be_read_opens_nothing() {
        let (mut f, mut launcher) = with_suite("make test");
        f.app = f
            .app
            .with_suite_reader(Box::new(|_| Err("config com erro".into())));
        f.ask_checks(&mut launcher);
        assert_eq!(f.alert(), "Nada foi aberto.\n\nconfig com erro");
    }

    /// The approved suite opens the Review by itself, once, with the summary in the prompt.
    #[test]
    fn an_approved_suite_opens_the_review_with_its_summary() {
        let (mut f, mut launcher) = with_suite("make test");
        let stage = f.stage_of_ns1();
        let run = f.review_after_suite(&mut launcher);
        assert_eq!(f.app.selected, NodeId::ReviewChecks(run));
        assert_eq!(f.app.place(), Place::ReviewChecksRunning);
        assert!(launcher.spawns.is_empty(), "nothing before the suite");
        assert_eq!(f.stage_of_ns1(), stage);
        let preview = &launcher.renders.last().unwrap().1;
        assert_eq!(preview.checks, Some(ReviewSuite::Pending));

        let action = f.suite_ends(run, CheckOutcome::Passed);
        assert_eq!(
            action,
            Action::OpenReview {
                run,
                handover: Handover::Result,
                front: false
            }
        );
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        let summary = last_summary(&launcher);
        assert!(summary.contains("1. make test — passou"), "{summary}");
        assert_eq!(launcher.spawns.len(), 1);
        let agent = f.app.agents[0].id;
        assert_eq!(f.app.selected, NodeId::Agent(agent), "the node goes on");
        assert_eq!(f.app.focus, Focus::List, "the focus does not move");
        let status = f.status().unwrap();
        assert!(
            status.starts_with("Review do NS-1 aberto com a suíte aprovada."),
            "{status}"
        );
        let stored = f.check_run(run).unwrap();
        assert_eq!(stored.agent_id, Some(agent));
        assert_eq!(stored.decision, Some(checks::Decision::Review));
        assert_eq!(f.deliveries(), [(run, "opening".to_string())]);
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1, "never twice");
    }

    /// A template without the block gives the Review nothing: no delivery is recorded.
    #[test]
    fn a_prompt_without_the_block_is_no_delivery() {
        let (mut f, mut launcher) = with_suite("make test");
        launcher.render = Ok(rendered(3));
        let run = f.review_after_suite(&mut launcher);
        f.suite_ends(run, CheckOutcome::Passed);
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        assert_eq!(f.check_run(run).unwrap().agent_id, Some(f.app.agents[0].id));
        assert!(f.deliveries().is_empty());
    }

    /// The Review that opens by itself takes nothing from the operator: the dialog, the
    /// selection and the focus stay.
    #[test]
    fn a_review_opened_by_itself_keeps_what_the_operator_is_doing() {
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.select(f.tnode("NS-2"));
        f.ch('e');
        let dialog = f.app.dialog.clone();
        assert!(dialog.is_some());
        f.suite_ends(run, CheckOutcome::Passed);
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        assert_eq!(f.app.agents.len(), 1);
        assert_eq!(f.app.dialog, dialog);
        assert_eq!(f.app.selected, f.tnode("NS-2"));
        assert_eq!((f.app.focus, f.app.shown), (Focus::List, None));
    }

    /// A Review that fails to open by itself keeps its node, says why, and `g` tries again.
    #[test]
    fn a_review_that_does_not_open_waits_on_its_node() {
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.select(f.tnode("NS-2"));
        f.ch('e');
        let dialog = f.app.dialog.clone();
        f.suite_ends(run, CheckOutcome::Passed);
        launcher.spawn = Err(SpawnError::Refused("a jail falhou".into()));
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        assert_eq!(f.app.dialog, dialog, "no alert over the dialog");
        assert!(f.status().unwrap().contains("a jail falhou"));
        assert!(
            f.app
                .check_open_error(run)
                .unwrap()
                .contains("a jail falhou")
        );
        assert_eq!(f.check_run(run).unwrap().decision, None);

        f.key(KeyCode::Esc);
        f.select(NodeId::ReviewChecks(run));
        launcher.spawn = Ok(vec![]);
        assert_eq!(
            f.ch('g'),
            Action::OpenReview {
                run,
                handover: Handover::Result,
                front: true
            }
        );
        f.app
            .open_review(run, Handover::Result, true, &mut launcher);
        assert_eq!(f.app.focus, Focus::Terminal, "asked for now");
    }

    /// A failed suite opens nothing; `b` only asks, and its Esc keeps the suite waiting.
    #[test]
    fn a_failed_suite_waits_for_the_choice() {
        for outcome in [
            CheckOutcome::Failed,
            CheckOutcome::TimedOut,
            CheckOutcome::NotStarted,
        ] {
            let (mut f, mut launcher) = with_suite("make test");
            let stage = f.stage_of_ns1();
            let run = f.review_after_suite(&mut launcher);
            assert_eq!(f.suite_ends(run, outcome), Action::None, "{outcome:?}");
            assert_eq!(f.app.place(), Place::ReviewChecksWaiting);
            assert!(launcher.spawns.is_empty());
            // NS-108: `b` asks where it goes, and only the delivery decides the run.
            f.ch('b');
            assert!(matches!(f.app.dialog, Some(Dialog::GiveBack { .. })));
            f.key(KeyCode::Esc);
            assert_eq!(f.app.selected, NodeId::ReviewChecks(run));
            assert_eq!(f.app.place(), Place::ReviewChecksWaiting);
            assert_eq!(f.check_run(run).unwrap().decision, None);
            assert_eq!(f.stage_of_ns1(), stage, "the stage never changes");
            assert!(f.app.agents.is_empty());
        }
    }

    #[test]
    fn failure_excerpts_reach_review_and_development_but_never_a_request() {
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.logged_failure(run);
        assert!(matches!(f.ch('g'), Action::OpenReview { .. }));
        f.app
            .open_review(run, Handover::Result, true, &mut launcher);
        let summary = last_summary(&launcher);
        assert!(summary.contains("FAIL middle") && summary.contains("footer"));
        assert!(!summary.contains("ERR_PNPM"));

        let (mut f, mut launcher) = with_givebacks();
        f.live_dev(&mut launcher);
        f.select(f.tnode("NS-1"));
        f.ch('s');
        let run = f.started();
        f.logged_failure(run);
        let dev_summary = f.app.checks_summary(run).unwrap();
        f.select(NodeId::ReviewChecks(run));
        f.ch('b');
        let (_, text) = f.paste_give_back();
        assert!(text.contains(&dev_summary), "{text}");
        assert_eq!(
            dev_summary.split_once("Comandos:").unwrap().1,
            summary.split_once("Comandos:").unwrap().1
        );

        let (mut f, mut launcher) = with_suite("make test");
        f.live_review(&mut launcher);
        f.ch('s');
        let run = f.started();
        f.logged_failure(run);
        let round_summary = f.app.checks_summary(run).unwrap();
        let Action::PasteChecks { text, .. } = f.ch('g') else {
            panic!()
        };
        assert!(text.contains(&round_summary), "{text}");
        assert_eq!(
            round_summary.split_once("Comandos:").unwrap().1,
            summary.split_once("Comandos:").unwrap().1
        );

        let (mut f, mut launcher) = with_agent_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.logged_failure(run);
        assert!(matches!(
            f.ch('a'),
            Action::OpenReview {
                handover: Handover::Request,
                ..
            }
        ));
        f.app
            .open_review(run, Handover::Request, true, &mut launcher);
        assert_eq!(last_request(&launcher), Some(asks_for("make test")));
    }

    #[test]
    fn changing_project_signals_refreshes_the_preview_and_keeps_default_signals() {
        let (mut f, mut launcher) = with_suite("make test");
        f.select(f.tnode("NS-1"));
        f.ch('s');
        let run = f.started();
        f.logged_failure(run);
        f.select(NodeId::ReviewChecks(run));
        f.g(&mut launcher);
        f.key(KeyCode::Enter);
        f.key(KeyCode::Enter);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert!(!last_summary(&launcher).contains("ERR_PNPM"));
        fs::write(
            f.project_path().join(config::CWD_FILE_NAME),
            "REVIEW_CHECKS_SIGNALS=\"ERR_\"",
        )
        .unwrap();
        assert_eq!(f.ch('s'), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let text = last_summary(&launcher);
        assert!(text.contains("ERR_PNPM") && text.contains("FAIL middle"));
        assert!(matches!(
            f.ch('s'),
            Action::OpenAgent {
                checks: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn g_on_a_failed_suite_opens_the_review_with_the_result() {
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.suite_ends(run, CheckOutcome::Failed);
        assert_eq!(
            f.ch('g'),
            Action::OpenReview {
                run,
                handover: Handover::Result,
                front: true
            }
        );
        f.app
            .open_review(run, Handover::Result, true, &mut launcher);
        let summary = last_summary(&launcher);
        assert!(summary.contains("falhou, código de saída 1"), "{summary}");
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    /// `x` before the agent: nothing is left of the run, and a late event changes nothing.
    #[test]
    fn cancelling_the_suite_leaves_nothing() {
        let (mut f, mut launcher) = with_suite("make test");
        f.ask_checks(&mut launcher);
        f.key(KeyCode::Enter);
        f.fill_and_enter();
        f.app.render_prompt(&mut launcher);
        f.ch('s');
        let job = f.app.take_check_job().unwrap();
        let project = job.project.clone();
        let log = |run| project.join(docs::check_log_path("NS-1", run, 1));
        for run in [job.run, job.run + 1] {
            docs::create_check_log(&project, "NS-1", run, 1).unwrap();
        }
        f.ch('x');
        f.ch('n');
        assert!(!job.cancel.load(std::sync::atomic::Ordering::SeqCst));
        f.ch('x');
        f.ch('s');
        assert!(job.cancel.load(std::sync::atomic::Ordering::SeqCst));
        // It passed at the last moment: cancelled all the same.
        assert_eq!(f.suite_ends(job.run, CheckOutcome::Passed), Action::None);
        assert_eq!(f.check_run(job.run), None);
        assert!(!log(job.run).exists(), "its logs too");
        assert!(log(job.run + 1).exists(), "only its own");
        assert_eq!(f.app.selected, f.tnode("NS-1"));
        assert_eq!(
            f.status(),
            Some("Suíte do NS-1 cancelada. Nada foi aberto.")
        );
        assert_eq!(f.suite_ends(job.run, CheckOutcome::Passed), Action::None);
        assert!(f.app.agents.is_empty() && launcher.spawns.is_empty());
    }

    /// The nick closed while the suite ran: the next one shows it as interrupted, opens nothing,
    /// and `r` runs only the suite again.
    #[test]
    fn an_interrupted_suite_restarts_alone() {
        let (mut f, mut launcher) = with_suite("make test");
        let old = f.review_after_suite(&mut launcher);
        f.app.suite = suite::State::default();
        f.app = f.app.with_suite_reader(suite_of("make test"));
        f.app.refresh_tree();
        assert_eq!(f.app.place(), Place::ReviewChecksInterrupted);
        assert_eq!(f.ch('g'), Action::None);
        f.ch('r');
        let run = f.started();
        assert_eq!(f.check_run(old), None, "the old one is gone");
        assert_eq!(f.app.selected, NodeId::ReviewChecks(run));
        assert_eq!(f.check_run(run).unwrap().purpose, Purpose::Standalone);
        assert_eq!(f.suite_ends(run, CheckOutcome::Passed), Action::None);
        assert_eq!(f.app.place(), Place::ReviewChecksWaiting);

        // `g`: the flow of the Review with the result, without the question of the suite.
        let Action::CheckAgent { project, holder } = f.ch('g') else {
            panic!("no CheckAgent");
        };
        f.app.check_agent(&project, &holder, &mut launcher);
        f.key(KeyCode::Enter);
        f.key(KeyCode::Enter);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let summary = last_summary(&launcher);
        assert!(summary.contains("make test — passou"), "{summary}");
        let action = f.ch('s');
        assert!(
            matches!(
                action,
                Action::OpenAgent {
                    checks: Some(ReviewChecks {
                        run: Some(r),
                        handover: Handover::Result,
                        delivered: true,
                        front: true,
                    }),
                    ..
                } if r == run
            ),
            "{action:?}"
        );
    }

    #[test]
    fn a_project_runs_one_suite_at_a_time() {
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.select(f.tnode("NS-2"));
        f.ch('s');
        assert!(f.app.take_check_job().is_none());
        assert_eq!(
            f.status(),
            Some("Já há uma suíte rodando neste projeto (NS-1).")
        );
        // On the ticket of the suite, `s` and `g` go to its node.
        f.select(f.tnode("NS-1"));
        f.ch('s');
        assert_eq!(f.app.selected, NodeId::ReviewChecks(run));
        f.select(f.tnode("NS-1"));
        f.ask_checks(&mut launcher);
        assert_eq!(f.app.dialog, None);
        assert_eq!(f.app.selected, NodeId::ReviewChecks(run));
        // Neither the folder of its logs nor its project goes away meanwhile.
        f.select(f.tnode("NS-1"));
        f.ch('i');
        assert_eq!(f.app.dialog, None);
        assert!(
            f.status()
                .unwrap()
                .contains("Há uma suíte rodando no ticket NS-1")
        );
        f.on_project();
        f.ch('r');
        assert_eq!(f.app.dialog, None);
    }

    #[test]
    fn s_without_a_suite_says_where_to_set_it() {
        let (mut f, _) = with_suite("");
        f.select(f.tnode("NS-1"));
        f.ch('s');
        assert_eq!(
            f.status(),
            Some("Defina REVIEW_CHECKS na configuração do projeto (c).")
        );
        assert!(f.app.take_check_job().is_none());
    }

    /// The suite of a live Review: an approved one is pasted without the focus moving.
    #[test]
    fn a_round_of_a_live_review_is_pasted_in_its_terminal() {
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.select(f.tnode("NS-1"));
        f.ch('s');
        let run = f.started();
        assert_eq!(
            f.app.selected,
            NodeId::Agent(agent),
            "the node is the agent"
        );
        assert_eq!(f.app.place(), Place::LiveAgentChecksRunning);
        assert_eq!(f.check_run(run).unwrap().purpose, Purpose::Round);
        f.select(f.tnode("NS-2"));
        let action = f.suite_ends(run, CheckOutcome::Passed);
        let Action::PasteChecks {
            run: r,
            agent: a,
            text,
            handover: Handover::Result,
            front: false,
        } = action
        else {
            panic!("{action:?}");
        };
        assert_eq!((r, a), (run, agent));
        assert!(text.contains("Nova rodada do Review") && text.contains("make test — passou"));

        // The terminal refused it: the result keeps waiting, and `g` tries again.
        f.app
            .round_pasted(run, agent, Handover::Result, false, false);
        assert_eq!(f.check_run(run).unwrap().decision, None);
        f.select(NodeId::Agent(agent));
        assert_eq!(f.app.place(), Place::LiveAgentChecksWaiting);
        assert!(matches!(f.ch('g'), Action::PasteChecks { front: true, .. }));
        f.select(f.tnode("NS-2"));
        f.app
            .round_pasted(run, agent, Handover::Result, true, false);
        assert_eq!(f.app.selected, f.tnode("NS-2"));
        assert_eq!(f.app.focus, Focus::List);
        assert!(f.status().unwrap().contains("confira e aperte Enter"));
        assert_eq!(f.deliveries(), [(run, "round".to_string())]);
        assert_eq!(f.app.agent_checks(agent), None);
    }

    #[test]
    fn g_after_a_failed_round_goes_to_the_terminal() {
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.ch('s');
        let run = f.started();
        assert_eq!(f.suite_ends(run, CheckOutcome::Failed), Action::None);
        assert!(matches!(f.ch('g'), Action::PasteChecks { front: true, .. }));
        f.app.round_pasted(run, agent, Handover::Result, true, true);
        assert_eq!(f.app.focus, Focus::Terminal);
    }

    /// `x` during a round: the agent stays, with its history and no message.
    #[test]
    fn cancelling_a_round_keeps_the_agent() {
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.ch('s');
        let run = f.started();
        f.ch('x');
        f.ch('s');
        assert_eq!(f.suite_ends(run, CheckOutcome::Cancelled), Action::None);
        assert!(f.app.agent(agent).is_some());
        assert_eq!(f.app.selected, NodeId::Agent(agent));
        assert_eq!(
            f.check_run(run).unwrap().outcome,
            checks::RunOutcome::Cancelled
        );
        assert!(f.deliveries().is_empty());
        assert_eq!(f.app.place(), Place::LiveAgent);
    }

    /// A stopped Review is resumed with the result only after the `s` of its question.
    #[test]
    fn a_round_of_a_stopped_review_is_resumed_with_the_result() {
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.app.agent_ended(agent, 0);
        f.app.refresh_tree();
        f.select(NodeId::Agent(agent));
        f.ch('s');
        let run = f.started();
        assert_eq!(f.app.place(), Place::StoppedAgentChecksRunning);
        assert_eq!(f.suite_ends(run, CheckOutcome::Passed), Action::None);
        assert_eq!(f.app.place(), Place::StoppedAgentChecksWaiting);
        f.key(KeyCode::Enter);
        assert!(f.status().unwrap().contains("Pressione r para retomar"));
        f.ch('g');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmResumeChecks { .. })
        ));
        assert_eq!(f.ch('n'), Action::None);
        assert_eq!(f.app.place(), Place::StoppedAgentChecksWaiting);

        f.ch('g');
        let Action::CheckResume {
            project,
            agent: record,
            jail,
        } = f.ch('s')
        else {
            panic!("no CheckResume: {:?}", f.app.status);
        };
        f.app.check_resume(&project, &record, jail, &mut launcher);
        let message = launcher.messages.last().unwrap().clone().unwrap();
        assert!(message.contains("make test — passou"), "{message}");
        assert_eq!(f.deliveries(), [(run, "round".to_string())]);
        assert_eq!(
            f.check_run(run).unwrap().decision,
            Some(checks::Decision::Review)
        );

        // A common resume carries no message.
        f.app.agent_ended(agent, 0);
        f.app.refresh_tree();
        f.select(NodeId::Agent(agent));
        let Action::CheckResume {
            project,
            agent: record,
            jail,
        } = f.ch('r')
        else {
            panic!("no CheckResume");
        };
        f.app.check_resume(&project, &record, jail, &mut launcher);
        assert_eq!(launcher.messages.last(), Some(&None));
    }

    /// The nick closed during a round: its agent keeps the interrupted suite, and `r` runs only
    /// it again, for the same agent.
    #[test]
    fn an_interrupted_round_restarts_on_its_agent() {
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.app.agent_ended(agent, 0);
        f.app.refresh_tree();
        f.select(NodeId::Agent(agent));
        f.ch('s');
        let old = f.started();
        f.app.suite = suite::State::default();
        f.app = f.app.with_suite_reader(suite_of("make test"));
        f.app.refresh_tree();
        assert_eq!(
            f.app.agent_checks(agent).map(|node| node.run.outcome),
            Some(checks::RunOutcome::Running)
        );
        // Active in another nick, the suite is running there: nothing of it here.
        let state = |f: &Fixture, state: &str| {
            let sql = "UPDATE agents SET state = ?1 WHERE id = ?2";
            let db = f.app.db.connection();
            db.execute(sql, rusqlite::params![state, agent]).unwrap();
        };
        state(&f, "active");
        f.app.refresh_tree();
        assert_eq!(f.app.agent_checks(agent), None);
        assert_eq!(f.app.place(), Place::ElsewhereAgent);
        state(&f, "stopped");
        f.app.refresh_tree();
        assert_eq!(f.app.place(), Place::StoppedAgentChecksInterrupted);
        // `r` is of the suite here: the bar never says it resumes the conversation.
        for code in [KeyCode::Enter, KeyCode::Right] {
            f.key(code);
            let said = f.status().unwrap_or_default();
            assert!(said.contains("r recomeça a suíte"), "{said}");
            assert!(!said.contains("retomar"), "{said}");
        }
        f.ch('r');
        assert_eq!(f.app.dialog, None);
        let run = f.started();
        assert_ne!(run, old);
        assert_eq!(
            f.check_run(old).unwrap().outcome,
            checks::RunOutcome::Cancelled
        );
        let stored = f.check_run(run).unwrap();
        assert_eq!(
            (stored.agent_id, stored.purpose),
            (Some(agent), Purpose::Round)
        );
        f.suite_ends(run, CheckOutcome::Failed);
        assert_eq!(f.app.place(), Place::StoppedAgentChecksWaiting);
    }

    /// The code changed while the preview was open: it is shown again, with the result marked,
    /// before anything opens.
    #[test]
    fn a_change_during_the_preview_is_shown_before_the_review_opens() {
        let (mut f, mut launcher) = with_suite("make test");
        let project = f.root.join("proj");
        docs::test_support::git(&project, &["init", "-q", "-b", "NS-1"]);
        f.select(f.tnode("NS-1"));
        f.ch('s');
        let run = f.started();
        f.suite_ends(run, CheckOutcome::Passed);
        f.g(&mut launcher);
        f.key(KeyCode::Enter);
        f.key(KeyCode::Enter);
        assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        fs::write(project.join("novo.txt"), "1").unwrap();
        assert_eq!(f.ch('s'), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert!(matches!(f.app.dialog, Some(Dialog::ConfirmPrompt { .. })));
        let shown = last_summary(&launcher);
        assert!(shown.starts_with("Resultado DESATUALIZADO"), "{shown}");
        assert!(f.check_run(run).unwrap().stale);
        assert!(matches!(
            f.ch('s'),
            Action::OpenAgent {
                checks: Some(_),
                ..
            }
        ));
    }

    /// The isolation, or the commands, changed between the question and the confirmation: nothing
    /// runs with what the operator did not see.
    #[test]
    fn a_suite_changed_after_the_question_does_not_run() {
        let jail = checks::JailPolicy {
            enabled: true,
            ..checks::JailPolicy::default()
        };
        for (checks, jail) in [
            ("make test", jail),
            ("make outro", checks::JailPolicy::default()),
        ] {
            let (mut f, mut launcher) = with_suite("make test");
            f.ask_checks(&mut launcher);
            f.key(KeyCode::Enter);
            assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
            f.app.render_prompt(&mut launcher);
            f.app = f.app.with_suite_reader(Box::new(move |_| {
                Ok(checks::Suite {
                    checks: checks::parse(checks.as_bytes())?,
                    timeout: std::time::Duration::from_secs(60),
                    invalid_timeout: false,
                    jail: jail.clone(),
                    venv: None,
                })
            }));
            assert_eq!(f.ch('s'), Action::None);
            assert!(f.app.take_check_job().is_none());
            let Some(Dialog::AgentError { message }) = &f.app.dialog else {
                panic!("no alert: {:?}", f.app.dialog);
            };
            assert!(message.contains("mudou depois da pergunta"), "{message}");
        }
    }

    /// The code changed after the Review got the result: the panel of the ticket says so, by a
    /// comparison out of the loop, asked when it shows up.
    #[test]
    fn a_result_already_given_gets_old_on_the_panel() {
        let (mut f, mut launcher) = with_suite("make test");
        let project = f.root.join("proj");
        docs::test_support::git(&project, &["init", "-q", "-b", "NS-1"]);
        let run = f.review_after_suite(&mut launcher);
        f.suite_ends(run, CheckOutcome::Passed);
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        fs::write(project.join("novo.txt"), "1").unwrap();
        if let Some(job) = f.app.take_version_job() {
            f.app.check_event(job.answer(false));
        }
        f.app.suite.version_forgotten();
        f.select(f.tnode("NS-1"));
        let job = f.app.take_version_job().expect("a comparison");
        assert_eq!(job.run, run);
        f.app.suite.version_forgotten();
        f.app.refresh_tree();
        assert_eq!(f.app.take_version_job(), None, "one at a time");
        f.app.check_event(job.answer(false));
        let job = f.app.take_version_job().expect("forgotten above");
        f.app.check_event(job.answer(false));
        assert_eq!(f.app.take_version_job(), None, "compared a moment ago");
        let changed = checks::version_changed(&job, &crate::snapshot::Git::default());
        assert!(changed);
        f.app.suite.version_forgotten();
        f.app.refresh_tree();
        let job = f.app.take_version_job().expect("aged");
        f.app.check_event(job.answer(changed));
        let shown = f.app.ticket_detail.as_ref().unwrap();
        assert!(shown.last_check.as_ref().unwrap().stale);
        assert_eq!(f.app.take_version_job(), None, "already old");
    }

    /// A run dropped gives its id to the next one: the answer of its comparison, late, and the
    /// moment of it are of no other run.
    #[test]
    fn a_late_version_of_a_dropped_run_is_not_of_the_next_one() {
        let (mut f, _) = with_suite("make test");
        let project = f.root.join("proj");
        docs::test_support::git(&project, &["init", "-q", "-b", "NS-1"]);
        let suite = |f: &mut Fixture| {
            f.select(f.tnode("NS-1"));
            f.ch('s');
            let run = f.started();
            f.suite_ends(run, CheckOutcome::Failed);
            run
        };
        let old = suite(&mut f);
        let late = f.app.take_version_job().expect("a comparison");
        f.ch('x');
        f.ch('s');
        let run = suite(&mut f);
        assert_eq!(run, old, "the id is used again");
        let job = f.app.take_version_job().expect("one of its own");
        f.app.check_event(late.answer(true));
        assert!(!f.check_run(run).unwrap().stale);
        assert_eq!(f.app.take_version_job(), None, "still one at a time");
        f.app.check_event(job.answer(true));
        assert!(f.check_run(run).unwrap().stale);
    }

    /// The database refused the record of a result already given: `g` only records it, with
    /// nothing pasted nor opened twice.
    #[test]
    fn a_delivery_not_stored_is_only_stored_again() {
        let block = "CREATE TRIGGER t BEFORE INSERT ON check_deliveries \
                     BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;";
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.ch('s');
        let run = f.started();
        f.suite_ends(run, CheckOutcome::Passed);
        f.app.db.connection().execute_batch(block).unwrap();
        f.app
            .round_pasted(run, agent, Handover::Result, true, false);
        assert!(f.deliveries().is_empty());
        assert_eq!(f.check_run(run).unwrap().decision, None);
        f.app
            .db
            .connection()
            .execute_batch("DROP TRIGGER t;")
            .unwrap();
        assert_eq!(f.ch('g'), Action::None, "not pasted again");
        assert_eq!(f.deliveries(), [(run, "round".to_string())]);

        // An opening: the run is not linked without its delivery.
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.suite_ends(run, CheckOutcome::Passed);
        f.app.db.connection().execute_batch(block).unwrap();
        f.app
            .open_review(run, Handover::Result, false, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1);
        assert_eq!(f.check_run(run).unwrap().agent_id, None);
        f.app
            .db
            .connection()
            .execute_batch("DROP TRIGGER t;")
            .unwrap();
        f.app.refresh_tree();
        f.select(NodeId::ReviewChecks(run));
        assert_eq!(f.ch('g'), Action::None);
        assert_eq!(launcher.spawns.len(), 1, "not opened again");
        assert_eq!(f.deliveries(), [(run, "opening".to_string())]);
        assert_eq!(f.check_run(run).unwrap().agent_id, Some(f.app.agents[0].id));
    }

    #[test]
    fn only_a_review_has_a_new_round() {
        let (mut f, mut launcher) = with_suite("make test");
        f.open_agent(2, &mut launcher);
        f.shortcut();
        f.ch('s');
        assert_eq!(
            f.status(),
            Some("A nova rodada com a suíte é só para agentes de Review.")
        );
        assert!(f.app.take_check_job().is_none());
        assert!(!f.app.on_review_agent());
    }

    /// The code changed after the suite: the summary says so and the run is marked.
    #[test]
    fn a_result_of_changed_code_goes_as_stale() {
        let (mut f, mut launcher) = with_suite("make test");
        let project = f.root.join("proj");
        docs::test_support::git(&project, &["init", "-q", "-b", "NS-1"]);
        fs::write(project.join("a.txt"), "1").unwrap();
        let run = f.review_after_suite(&mut launcher);
        assert!(f.check_run(run).unwrap().tree.is_some());
        f.suite_ends(run, CheckOutcome::Failed);
        fs::write(project.join("a.txt"), "2").unwrap();
        f.ch('g');
        f.app
            .open_review(run, Handover::Result, true, &mut launcher);
        let summary = last_summary(&launcher);
        assert!(summary.starts_with("Resultado DESATUALIZADO"), "{summary}");
        assert!(f.check_run(run).unwrap().stale);
    }

    /// A result the database refused is never a pass.
    #[test]
    fn a_result_not_stored_never_opens_the_review() {
        let (mut f, mut launcher) = with_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.app
            .db
            .connection()
            .execute_batch(
                "CREATE TRIGGER t BEFORE INSERT ON check_results \
                 BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
            )
            .unwrap();
        assert_eq!(f.suite_ends(run, CheckOutcome::Passed), Action::None);
        let stored = f.check_run(run).unwrap();
        assert_eq!(stored.outcome, checks::RunOutcome::Error);
        assert!(f.app.agents.is_empty());
    }

    /// The running suite wakes the loop once a second, and an ended one no more.
    #[test]
    fn a_running_suite_is_drawn_once_a_second() {
        let (mut f, mut launcher) = with_suite("make test");
        let now = Instant::now();
        assert!(!f.app.tick_checks(now));
        let run = f.review_after_suite(&mut launcher);
        assert!(f.app.tick_checks(now));
        assert!(!f.app.tick_checks(now));
        assert!(f.app.next_wake().unwrap() <= now + std::time::Duration::from_secs(1));
        assert!(f.app.tick_checks(now + std::time::Duration::from_secs(1)));
        f.suite_ends(run, CheckOutcome::Failed);
        assert!(!f.app.tick_checks(now + std::time::Duration::from_secs(9)));
    }

    // ---- the suite handed to the agent (NS-109) ----

    /// `with_suite`, with prompts that ask the agent for the suite.
    fn with_agent_suite(commands: &'static str) -> (Fixture, FakeLauncher) {
        let (f, mut launcher) = with_suite(commands);
        launcher.render = Ok(Rendered {
            prompt: crate::prompt::checks_round_message(&asks_for(commands), "NS-1"),
            ..rendered(1)
        });
        (f, launcher)
    }

    /// The request of the single command `command`.
    fn asks_for(command: &str) -> ReviewSuite {
        ReviewSuite::ByAgent {
            commands: vec![command.into()],
        }
    }

    fn last_request(launcher: &FakeLauncher) -> Option<ReviewSuite> {
        launcher.renders.last().unwrap().1.checks.clone()
    }

    impl Fixture {
        /// The kinds of the requests stored, in order.
        fn requests(&self) -> Vec<String> {
            let db = self.app.db.connection();
            let mut stmt = db
                .prepare("SELECT kind FROM check_requests ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        }

        /// A run of `s` on NS-1, ended as `outcome` with its node waiting.
        fn suite_apart(&mut self, outcome: CheckOutcome) -> i64 {
            self.select(self.tnode("NS-1"));
            self.ch('s');
            let run = self.started();
            assert_eq!(self.suite_ends(run, outcome), Action::None);
            self.select(NodeId::ReviewChecks(run));
            run
        }

        /// The run `run` was handed to `agent`: it waits for nobody.
        fn assert_handed(&self, run: i64, agent: i64) {
            let stored = self.check_run(run).unwrap();
            assert!(stored.by_agent);
            assert_eq!(stored.agent_id, Some(agent));
            assert_eq!(stored.decision, Some(checks::Decision::Review));
            assert!(self.deliveries().is_empty(), "no result was given");
        }
    }

    /// `a` on a suite that did not pass: the Review already confirmed opens with the commands the
    /// config has now, and nothing of the failure.
    #[test]
    fn the_agent_runs_the_suite_that_did_not_pass() {
        for outcome in [
            CheckOutcome::Failed,
            CheckOutcome::TimedOut,
            CheckOutcome::NotStarted,
        ] {
            let (mut f, mut launcher) = with_agent_suite("make novo");
            f.app = f.app.with_suite_reader(suite_of("make velho"));
            let run = f.review_after_suite(&mut launcher);
            f.suite_ends(run, outcome);
            f.app = f.app.with_suite_reader(suite_of("make novo"));
            let expected = Action::OpenReview {
                run,
                handover: Handover::Request,
                front: true,
            };
            assert_eq!(f.ch('a'), expected);
            assert!(launcher.spawns.is_empty() && f.requests().is_empty());
            f.app
                .open_review(run, Handover::Request, true, &mut launcher);
            assert_eq!(last_request(&launcher), Some(asks_for("make novo")));
            assert_eq!(launcher.spawns.len(), 1);
            assert_eq!(f.app.focus, Focus::Terminal);
            f.assert_handed(run, f.app.agents[0].id);
            assert_eq!(f.requests(), ["opening"]);
        }
    }

    #[test]
    fn a_suite_that_passed_is_not_for_the_agent() {
        let (mut f, mut launcher) = with_agent_suite("make test");
        let refused = Some("A suíte passou: g segue para o Review com o resultado.");
        let run = f.suite_apart(CheckOutcome::Passed);
        assert_eq!(f.ch('a'), Action::None);
        assert_eq!(f.status(), refused);
        assert_eq!(f.app.place(), Place::ReviewChecksWaiting);
        assert_eq!(f.check_run(run).unwrap().decision, None);

        f.ch('x');
        f.ch('s');
        let agent = f.live_review(&mut launcher);
        let asked = f.requests();
        f.ch('s');
        let run = f.started();
        f.suite_ends(run, CheckOutcome::Passed);
        f.app
            .round_pasted(run, agent, Handover::Result, false, false);
        assert_eq!(f.ch('a'), Action::None);
        assert_eq!(f.status(), refused);
        assert_eq!(f.requests(), asked);
    }

    /// With no Review confirmed (a suite apart, or the nick closed in the middle), `a` goes through
    /// the flow of the Review, whose preview has the request; Esc keeps the node waiting, and the
    /// request never goes to an agent opened later.
    #[test]
    fn a_without_a_confirmed_review_goes_through_its_preview() {
        for interrupted in [false, true] {
            let (mut f, mut launcher) = with_agent_suite("make test");
            let run = if interrupted {
                let run = f.review_after_suite(&mut launcher);
                f.app.suite = suite::State::default();
                f.app = f.app.with_suite_reader(suite_of("make test"));
                f.app.refresh_tree();
                assert_eq!(f.app.place(), Place::ReviewChecksInterrupted);
                run
            } else {
                f.suite_apart(CheckOutcome::Failed)
            };
            let place = f.app.place();
            let preview = |f: &mut Fixture, launcher: &mut FakeLauncher| {
                f.select(NodeId::ReviewChecks(run));
                let Action::CheckAgent { project, holder } = f.ch('a') else {
                    panic!("no CheckAgent: {:?}", f.app.status);
                };
                f.app.check_agent(&project, &holder, launcher);
                f.key(KeyCode::Enter);
                f.key(KeyCode::Enter);
                assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
                f.app.render_prompt(launcher);
                assert_eq!(last_request(launcher), Some(asks_for("make test")));
            };
            preview(&mut f, &mut launcher);
            f.key(KeyCode::Esc);
            assert_eq!(f.app.place(), place, "still waiting");
            assert!(f.requests().is_empty() && f.app.agents.is_empty());

            // The next agent, a Dev, has nothing of the suite.
            f.select(f.tnode("NS-2"));
            f.g(&mut launcher);
            f.choose_type_for_agent(StageType::Development);
            f.key(KeyCode::Enter);
            f.key(KeyCode::Enter);
            assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
            f.app.render_prompt(&mut launcher);
            assert_eq!(last_request(&launcher), None);
            assert!(matches!(f.ch('s'), Action::OpenAgent { checks: None, .. }));

            preview(&mut f, &mut launcher);
            let action = f.ch('s');
            let Action::OpenAgent {
                checks: Some(checks),
                ..
            } = action
            else {
                panic!("no request: {action:?}");
            };
            assert_eq!(
                checks,
                ReviewChecks {
                    run: Some(run),
                    handover: Handover::Request,
                    delivered: true,
                    front: true,
                }
            );
        }
    }

    /// A live Review: the request is pasted; one the terminal refused is not stored.
    #[test]
    fn a_live_review_is_asked_for_the_suite_in_its_terminal() {
        let (mut f, mut launcher) = with_suite("make test");
        let agent = f.live_review(&mut launcher);
        f.ch('s');
        let run = f.started();
        f.suite_ends(run, CheckOutcome::Failed);
        for pasted in [false, true] {
            let Action::PasteChecks {
                text,
                handover: Handover::Request,
                front: true,
                ..
            } = f.ch('a')
            else {
                panic!("nothing to paste: {:?}", f.app.status);
            };
            assert_eq!(
                text,
                crate::prompt::checks_round_message(&asks_for("make test"), "NS-1")
            );
            f.app
                .round_pasted(run, agent, Handover::Request, pasted, true);
            let status = f.status().unwrap().to_string();
            if pasted {
                assert!(status.starts_with("Pedido da suíte colado"), "{status}");
            } else {
                assert!(status.contains("No nó dele, a tenta de novo"), "{status}");
                assert_eq!(f.app.place(), Place::LiveAgentChecksWaiting);
                assert!(f.requests().is_empty());
            }
        }
        f.assert_handed(run, agent);
        assert_eq!(f.requests(), ["round"]);
        assert_eq!(f.app.focus, Focus::Terminal);
        assert_eq!(f.app.agent_checks(agent), None);
    }

    /// A stopped Review, with its round failed or interrupted, is resumed with the request only
    /// after the `s`.
    #[test]
    fn a_stopped_review_is_resumed_with_the_request() {
        for interrupted in [false, true] {
            let (mut f, mut launcher) = with_suite("make test");
            let agent = f.live_review(&mut launcher);
            f.app.agent_ended(agent, 0);
            f.app.refresh_tree();
            f.select(NodeId::Agent(agent));
            f.ch('s');
            let run = f.started();
            if interrupted {
                f.app.suite = suite::State::default();
                f.app = f.app.with_suite_reader(suite_of("make test"));
                f.app.refresh_tree();
            } else {
                f.suite_ends(run, CheckOutcome::Failed);
            }
            let place = f.app.place();
            for answer in ['n', 's'] {
                f.ch('a');
                assert!(matches!(
                    f.app.dialog,
                    Some(Dialog::ConfirmResumeChecks {
                        handover: Handover::Request,
                        ..
                    })
                ));
                if answer == 'n' {
                    assert_eq!(f.ch('n'), Action::None);
                    assert_eq!(f.app.place(), place);
                }
            }
            let Action::CheckResume {
                project,
                agent: record,
                jail,
            } = f.ch('s')
            else {
                panic!("no CheckResume: {:?}", f.app.status);
            };
            assert!(f.requests().is_empty(), "not resumed yet");
            f.app.check_resume(&project, &record, jail, &mut launcher);
            let message = launcher.messages.last().unwrap().clone().unwrap();
            assert_eq!(
                message,
                crate::prompt::checks_round_message(&asks_for("make test"), "NS-1")
            );
            assert!(
                f.status()
                    .unwrap()
                    .contains("Ele recebeu o pedido da suíte.")
            );
            f.assert_handed(run, agent);
            assert_eq!(f.requests(), ["round"]);
        }
    }

    /// The suite taken out of the config, or a config that can't be read: nothing opens nor is
    /// stored, and the node goes on waiting.
    #[test]
    fn a_without_commands_opens_nothing() {
        type Reader = fn() -> SuiteReader;
        let readers: [(Reader, &str); 2] = [
            (|| suite_of(""), "Defina REVIEW_CHECKS"),
            (
                || Box::new(|_| Err("config com erro".into())),
                "config com erro",
            ),
        ];
        for (reader, said) in readers {
            // Confirmed before.
            let (mut f, mut launcher) = with_agent_suite("make test");
            let run = f.review_after_suite(&mut launcher);
            f.suite_ends(run, CheckOutcome::Failed);
            f.app = f.app.with_suite_reader(reader());
            f.ch('a');
            f.app
                .open_review(run, Handover::Request, true, &mut launcher);
            assert!(launcher.spawns.is_empty());
            let status = f.status().unwrap();
            assert!(status.contains(said) && status.contains("a tenta de novo"));
            assert_eq!(f.app.place(), Place::ReviewChecksWaiting);
            assert_eq!(f.check_run(run).unwrap().decision, None);

            // Apart, and in the terminal of a live agent.
            let (mut f, _) = with_agent_suite("make test");
            let run = f.suite_apart(CheckOutcome::Failed);
            f.app = f.app.with_suite_reader(reader());
            assert_eq!(f.ch('a'), Action::None);
            assert!(f.status().unwrap().contains(said));
            assert_eq!(f.check_run(run).unwrap().decision, None);

            let (mut f, mut launcher) = with_suite("make test");
            f.live_review(&mut launcher);
            f.ch('s');
            let run = f.started();
            f.suite_ends(run, CheckOutcome::Failed);
            f.app = f.app.with_suite_reader(reader());
            assert_eq!(f.ch('a'), Action::None);
            assert!(f.status().unwrap().contains(said));
            assert_eq!(f.app.place(), Place::LiveAgentChecksWaiting);
            assert!(!f.check_run(run).unwrap().by_agent);
        }
    }

    /// The template of a variant may not have the block: the run was handed over all the same, but
    /// no request is stored.
    #[test]
    fn a_prompt_without_the_request_is_no_request() {
        let (mut f, mut launcher) = with_suite("make test");
        launcher.render = Ok(rendered(3));
        let run = f.review_after_suite(&mut launcher);
        f.suite_ends(run, CheckOutcome::Failed);
        f.ch('a');
        f.app
            .open_review(run, Handover::Request, true, &mut launcher);
        f.assert_handed(run, f.app.agents[0].id);
        assert!(f.requests().is_empty());
    }

    /// "Abrir sem a suíte": the request, stored with no run; commands changed after the preview are
    /// shown before anything opens.
    #[test]
    fn a_review_without_the_suite_asks_the_agent_for_it() {
        let (mut f, mut launcher) = with_agent_suite("make test");
        f.live_review(&mut launcher);
        assert_eq!(last_request(&launcher), Some(asks_for("make test")));
        assert_eq!(f.requests(), ["opening"]);
        assert!(f.deliveries().is_empty());

        let (mut f, mut launcher) = with_agent_suite("make test");
        f.ask_checks(&mut launcher);
        f.key(KeyCode::Down);
        f.key(KeyCode::Enter);
        f.fill_and_enter();
        f.app.render_prompt(&mut launcher);
        f.app = f.app.with_suite_reader(suite_of("make outro"));
        assert_eq!(f.ch('s'), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        assert_eq!(last_request(&launcher), Some(asks_for("make outro")));
        assert!(matches!(
            f.ch('s'),
            Action::OpenAgent {
                checks: Some(_),
                ..
            }
        ));
    }

    /// The database refused the record: with a run, `a` stores it again and nothing opens twice;
    /// with none, the bar says it.
    #[test]
    fn a_request_not_stored_is_only_stored_again() {
        let block = "CREATE TRIGGER t BEFORE INSERT ON check_requests \
                     BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;";
        let sql = |f: &Fixture, sql: &str| f.app.db.connection().execute_batch(sql).unwrap();
        let (mut f, mut launcher) = with_agent_suite("make test");
        let run = f.review_after_suite(&mut launcher);
        f.suite_ends(run, CheckOutcome::Failed);
        sql(&f, block);
        f.ch('a');
        f.app
            .open_review(run, Handover::Request, true, &mut launcher);
        assert_eq!(launcher.spawns.len(), 1);
        assert!(!f.check_run(run).unwrap().by_agent, "all or nothing");
        sql(&f, "DROP TRIGGER t;");
        f.app.focus = Focus::List;
        f.app.refresh_tree();
        f.select(NodeId::ReviewChecks(run));
        assert_eq!(f.ch('a'), Action::None);
        assert_eq!(launcher.spawns.len(), 1, "not opened again");
        f.assert_handed(run, f.app.agents[0].id);
        assert_eq!(f.requests(), ["opening"]);

        let (mut f, mut launcher) = with_agent_suite("make test");
        sql(&f, block);
        f.live_review(&mut launcher);
        assert_eq!(launcher.spawns.len(), 1);
        let status = f.status().unwrap();
        assert!(
            status.contains("O Review abriu sem o registro do pedido da suíte."),
            "{status}"
        );
    }

    /// With the nick opened in the activated venv, a `git` planted there is never run: not when
    /// the suite starts nor when its result is given.
    #[test]
    fn no_git_of_the_project_is_run_for_a_suite() {
        use std::os::unix::fs::PermissionsExt;
        let (mut f, mut launcher) = with_suite("make test");
        let project = f.root.join("proj");
        docs::test_support::git(&project, &["init", "-q", "-b", "NS-1"]);
        let bin = project.join(".venv/bin");
        fs::create_dir_all(&bin).unwrap();
        let mark = f.root.join("marca");
        let planted = format!("#!/bin/sh\necho git >>'{}'\nexit 1\n", mark.display());
        fs::write(bin.join("git"), planted).unwrap();
        fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
        let system = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&system)))
            .unwrap();
        f.app = f.app.with_suite_path(Some(path));
        let run = f.review_after_suite(&mut launcher);
        assert!(f.check_run(run).unwrap().tree.is_some(), "the real git ran");
        f.suite_ends(run, CheckOutcome::Failed);
        f.ch('g');
        f.app
            .open_review(run, Handover::Result, true, &mut launcher);
        assert!(!last_summary(&launcher).starts_with("Resultado DESATUALIZADO"));
        assert!(!mark.exists(), "{}", fs::read_to_string(&mark).unwrap());
    }

    // ---- what goes back to the Development (NS-108) ----

    /// A round of the past, rejected or approved.
    const ROUND_AT: &str = "2026-12-20T10:00:00Z";

    /// The rows of `development_deliveries`: agent, kind, run, round, context.
    type GivenRow = (Option<i64>, String, Option<i64>, Option<i64>, Option<i64>);

    impl Fixture {
        fn project_path(&self) -> PathBuf {
            self.app.rows[0].project.path.clone()
        }

        fn given(&self) -> Vec<GivenRow> {
            let db = self.app.db.connection();
            let mut stmt = db
                .prepare(
                    "SELECT u.agent_id, d.kind, d.run_id, d.review_round, d.context \
                     FROM development_deliveries d JOIN usage_agents u ON u.id = d.usage_agent_id \
                     ORDER BY d.id",
                )
                .unwrap();
            stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
        }

        /// The last request to the Review goes to before every round of the tests.
        fn reviews_are_old(&self) {
            self.app
                .db
                .connection()
                .execute_batch(
                    "UPDATE usage_agents SET opened_at='2026-01-01T00:00:00Z' WHERE stage='review'",
                )
                .unwrap();
        }

        /// A live Development of NS-1, with the selection back on the ticket.
        fn live_dev(&mut self, launcher: &mut FakeLauncher) -> i64 {
            self.select(self.tnode("NS-1"));
            self.open_agent(2, launcher);
            let id = *launcher.ids.last().unwrap();
            self.app.focus = Focus::List;
            self.select(self.tnode("NS-1"));
            id
        }

        /// The size of the context of `agent`, as the collection stores it.
        fn context(&self, agent: i64, tokens: i64) {
            self.app
                .db
                .connection()
                .execute_batch(&format!(
                    "INSERT OR IGNORE INTO usage_sessions(engine,session_id,usage_agent_id,\
                     project_name,project_path,attribution,status,reader_version,read_at) \
                     SELECT 'claude','c{agent}',id,'p','/p','agent','ok',2,'t' FROM usage_agents \
                     WHERE agent_id={agent}; \
                     INSERT INTO usage_calls(usage_session_id,engine,call_key,at,context,subagent) \
                     SELECT id,'claude','k'||(SELECT count(*) FROM usage_calls),\
                     strftime('%Y-%m-%dT%H:%M:%SZ','now','+'||(SELECT count(*) FROM usage_calls)\
                     ||' seconds'),{tokens},0 FROM usage_sessions WHERE session_id='c{agent}';"
                ))
                .unwrap();
        }

        /// The dialog of the way back, and its option.
        fn give_back(&self) -> (&GiveBack, usize) {
            match &self.app.dialog {
                Some(Dialog::GiveBack { view, index }) => (view, *index),
                other => panic!("no way back: {other:?} {:?}", self.app.status),
            }
        }

        fn paste_give_back(&mut self) -> (Handed, String) {
            match self.key(KeyCode::Enter) {
                Action::PasteGiveBack { handed, text } => (handed, text),
                other => panic!("{other:?} {:?} {:?}", self.app.dialog, self.app.status),
            }
        }
    }

    /// `with_suite`, whose render has the block of what came back.
    fn with_givebacks() -> (Fixture, FakeLauncher) {
        let (f, mut launcher) = with_suite("make test");
        launcher.render = Ok(rendered(1));
        (f, launcher)
    }

    /// The prompt of a Development with the block of `body`.
    fn prompt_with_giveback(body: Option<&str>) -> String {
        let answers = crate::prompt::Answers {
            giveback: body.map(String::from),
            ..Default::default()
        };
        let prompt = crate::prompt::render(StageType::Development, &answers, &Default::default());
        String::from_utf8(prompt).unwrap()
    }

    /// F6: a failed suite and a rejected round go together to the terminal of the live agent, with
    /// no Enter; only the delivery is stored, and it is not given again.
    #[test]
    fn the_suite_and_the_round_are_pasted_in_the_live_development() {
        let (mut f, mut launcher) = with_givebacks();
        let p = f.project_path();
        git_project(&p);
        let dev = f.live_dev(&mut launcher);
        let changes = f.stage_of_ns1();
        let run = f.suite_apart(CheckOutcome::Failed);
        write_review_rounds(
            &p,
            "NS-1",
            &[(ROUND_AT, true), ("2099-01-01T00:00:00Z", false)],
        );
        f.context(dev, 40_000);
        f.ch('b');
        let (view, index) = f.give_back();
        assert_eq!(index, 0);
        let agent = &view.agents[0];
        assert_eq!(
            (agent.id, agent.state == RecipientState::Live, agent.context),
            (dev, true, Some(40_000))
        );
        assert_eq!(view.suite.as_deref(), Some("falhou, 1 de 1"));
        assert_eq!(view.content(0).unwrap().review.as_ref().unwrap().number, 2);
        assert_eq!(f.check_run(run).unwrap().decision, None);

        let (handed, text) = f.paste_give_back();
        assert!(
            text.starts_with("[nick] O NS-1 voltou para correção."),
            "{text}"
        );
        assert!(text.contains("- (alta) Falta validar"), "{text}");
        assert!(text.contains("make test — falhou"), "{text}");
        assert!(f.given().is_empty(), "not before the terminal takes it");
        // The code of the round is saved before the paste.
        assert_eq!(crate::snapshot::saved(&p, "NS-1", 2), Some(true));

        f.app.give_back_pasted(handed, true);
        assert_eq!(
            f.given(),
            [(Some(dev), "pasted".into(), Some(run), Some(2), Some(40_000))]
        );
        assert_eq!(
            f.check_run(run).unwrap().decision,
            Some(checks::Decision::Development)
        );
        assert_eq!(
            (f.app.selected, f.app.focus),
            (NodeId::Agent(dev), Focus::Terminal)
        );
        assert_eq!(f.app.check_node(run), None, "the node is gone");
        let status = f.status().unwrap();
        assert!(
            status.starts_with("Código revisado de NS-1 (rodada 2)"),
            "{status}"
        );
        assert!(status.contains("confira e aperte Enter"), "{status}");
        assert_eq!(f.stage_of_ns1(), changes);

        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some("O agente proj · Dev · NS-1 já recebeu o último resultado do NS-1.")
        );
    }

    /// F6: a terminal that did not take the message leaves everything as it was.
    #[test]
    fn a_refused_paste_stores_nothing() {
        let (mut f, mut launcher) = with_givebacks();
        f.live_dev(&mut launcher);
        let run = f.suite_apart(CheckOutcome::TimedOut);
        f.ch('b');
        let (handed, _) = f.paste_give_back();
        f.app.give_back_pasted(handed, false);
        assert!(f.given().is_empty());
        assert_eq!(f.check_run(run).unwrap().decision, None);
        assert_eq!(f.app.place(), Place::ReviewChecksWaiting);
        assert!(f.status().unwrap().contains("não aceitou a colagem"));
        assert_eq!(f.app.focus, Focus::List);
        f.ch('b');
        assert_eq!(f.give_back().1, 0, "and it can be tried again");
    }

    /// F6: a message given whose record the database refused is only recorded by the next `b`.
    #[test]
    fn a_delivery_not_recorded_is_only_recorded_again() {
        let (mut f, mut launcher) = with_givebacks();
        let dev = f.live_dev(&mut launcher);
        let run = f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        let (handed, _) = f.paste_give_back();
        let sql = |f: &Fixture, sql: &str| f.app.db.connection().execute_batch(sql).unwrap();
        sql(
            &f,
            "CREATE TEMP TRIGGER no BEFORE INSERT ON development_deliveries \
             BEGIN SELECT RAISE(ABORT, 'cheio'); END",
        );
        f.app.give_back_pasted(handed, true);
        assert!(f.status().unwrap().contains("cheio"));
        assert!(f.given().is_empty());
        sql(&f, "DROP TRIGGER no");
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert_eq!(f.app.dialog, None, "nothing is pasted again");
        assert!(
            f.status()
                .unwrap()
                .contains("agora a entrega está registrada")
        );
        assert_eq!(f.given().len(), 1);
        assert_eq!((f.given()[0].0, f.given()[0].2), (Some(dev), Some(run)));
    }

    /// F6: from the agent of the Review too, to the last Development that is not archived; with
    /// only archived ones, to a new one.
    #[test]
    fn the_way_back_from_a_review_goes_to_the_last_development() {
        let (mut f, _) = with_givebacks();
        let NodeId::Ticket(ticket) = f.tnode("NS-1") else {
            panic!("a ticket");
        };
        // Before the Review exists: with one, the suite would be a new round of it.
        f.suite_apart(CheckOutcome::Failed);
        let ids = ["development", "development", "review"].map(|stage| {
            let session = format!(
                "{stage}-{}",
                f.app.db.list_ticket_agents(ticket).unwrap().len()
            );
            let owner = Owner::Ticket(ticket);
            let agent = f
                .app
                .db
                .insert_agent(owner, stage, "claude", &session, &session, "NS-1", None)
                .unwrap();
            f.app.db.stop_agent(agent.id).unwrap();
            agent.id
        });
        let archive = |f: &Fixture, id: i64| {
            f.app
                .db
                .connection()
                .execute("UPDATE agents SET state='archived' WHERE id=?1", [id])
                .unwrap();
        };
        for expected in [Some(ids[1]), Some(ids[0]), None] {
            f.app.refresh_tree();
            f.select(NodeId::Agent(ids[2]));
            f.ch('b');
            let agent = f.give_back().0.agents.first().map(|agent| agent.id);
            assert_eq!(agent, expected);
            f.key(KeyCode::Esc);
            if let Some(id) = expected {
                archive(&f, id);
            }
        }
    }

    /// F6: the record can't be stored any more when its agent was deleted: `b` goes on with what
    /// waits, instead of refusing for ever.
    #[test]
    fn the_record_of_a_deleted_agent_is_given_up() {
        let (mut f, mut launcher) = with_givebacks();
        let dev = f.live_dev(&mut launcher);
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        let (handed, _) = f.paste_give_back();
        let sql = |f: &Fixture, sql: &str| f.app.db.connection().execute_batch(sql).unwrap();
        sql(
            &f,
            "CREATE TEMP TRIGGER no BEFORE INSERT ON development_deliveries \
             BEGIN SELECT RAISE(ABORT, 'cheio'); END",
        );
        f.app.give_back_pasted(handed, true);
        sql(&f, "DROP TRIGGER no");
        f.app.agent_ended(dev, 0);
        sql(&f, "DELETE FROM agents");
        f.app.refresh_tree();
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert!(
            matches!(&f.app.dialog, Some(Dialog::GiveBack { view, .. }) if view.agents.is_empty()),
            "{:?}",
            f.app.dialog
        );
    }

    /// F6: the first option, but the new agent when the context is above the limit: never at it,
    /// nor without data. The limit is the one of the config, or the default with a warning; 0 never
    /// suggests it.
    #[test]
    fn a_big_context_suggests_a_new_development() {
        for (config, tokens, index, limit, invalid) in [
            ("", None, 0, 100_000, false),
            ("", Some(100_000), 0, 100_000, false),
            ("", Some(100_001), 1, 100_000, false),
            ("CONTEXT_LIMIT=\"50000\"\n", Some(50_001), 1, 50_000, false),
            ("CONTEXT_LIMIT=\"grande\"\n", Some(50_001), 0, 100_000, true),
            ("CONTEXT_LIMIT=\"0\"\n", Some(900_000), 0, 0, false),
        ] {
            let (mut f, mut launcher) = with_givebacks();
            fs::write(projects::config_file(&f.project_path()), config).unwrap();
            let dev = f.live_dev(&mut launcher);
            f.suite_apart(CheckOutcome::Failed);
            if let Some(tokens) = tokens {
                // The peak does not count: only the last call.
                f.context(dev, 900_000);
                f.context(dev, tokens);
            }
            f.ch('b');
            let (view, at) = f.give_back();
            assert_eq!((at, view.limit), (index, limit), "{config} {tokens:?}");
            assert_eq!(view.invalid_limit, invalid);
        }
    }

    /// F6: what waits changed with the dialog open: nothing goes, and the operator sees the new.
    #[test]
    fn what_changed_under_the_dialog_is_shown_first() {
        let (mut f, mut launcher) = with_givebacks();
        f.live_dev(&mut launcher);
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        assert_eq!(f.give_back().0.content(0).unwrap().review, None);
        let p = f.project_path();
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert!(f.give_back().0.content(0).unwrap().review.is_some());
        assert!(f.status().unwrap().contains("mudou"));
        // Approved meanwhile: there is nothing to give any more.
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", true)]);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.app.dialog, None);
        assert_eq!(
            f.status(),
            Some("O Review aprovou a última rodada do NS-1: não há o que devolver.")
        );
    }

    #[test]
    fn give_back_asks_only_for_the_agent_taking_the_stale_round() {
        let (mut f, mut l) = with_givebacks();
        let old = f.live_dev(&mut l);
        let new = f.live_dev(&mut l);
        write_review_rounds(&f.project_path(), "NS-1", &[(ROUND_AT, false)]);
        f.ch('b');
        let (handed, _) = f.paste_give_back();
        assert_eq!(handed.agent(), new);
        f.app.give_back_pasted(handed, true);
        f.app.focus = Focus::List;
        f.live_review(&mut l);
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('s');
        let run = f.started();
        f.suite_ends(run, CheckOutcome::Failed);
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert_eq!(f.paste_give_back().0.agent(), new);
        f.ch('b');
        f.ch('j');
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmStaleGiveBack { .. })
        ));
        assert!(matches!(f.ch('s'), Action::PasteGiveBack { handed, .. } if handed.agent() == old));
    }

    #[test]
    fn give_back_keeps_the_choice_through_a_stale_question() {
        let (mut f, mut launcher) = with_givebacks();
        let old = f.live_dev(&mut launcher);
        let new = f.live_dev(&mut launcher);
        write_review_rounds(&f.project_path(), "NS-1", &[(ROUND_AT, false)]);
        f.ch('b');
        f.ch('j');
        f.app
            .db
            .insert_agent(
                Owner::Ticket(f.tnode_id("NS-1")),
                "review",
                "claude",
                "later",
                "Review",
                "NS-1",
                None,
            )
            .unwrap();
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmStaleGiveBack { .. })
        ));
        f.ch('s');
        assert_eq!(f.give_back().1, 1);
        assert_eq!(f.paste_give_back().0.agent(), old);
        f.ch('b');
        f.ch('s');
        f.ch('j');
        f.ch('j');
        f.context(new, 100_001);
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        f.ch('s');
        assert_eq!(f.give_back().1, 2);
    }

    #[test]
    fn give_back_saves_the_round_only_once() {
        use crate::docs::test_support::git;
        let (mut f, mut l) = with_givebacks();
        let p = f.project_path();
        git_project(&p);
        let a = f.live_dev(&mut l);
        let b = f.live_dev(&mut l);
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
        let reference = crate::snapshot::reference("NS-1", 1);
        let saved = || git(&p, &["rev-parse", &reference]);
        f.ch('b');
        let (first, _) = f.paste_give_back();
        assert_eq!(first.agent(), b);
        let before = saved();
        f.app.give_back_pasted(first, true);
        fs::write(p.join("a.rs"), "changed").unwrap();
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('b');
        f.ch('j');
        let (second, _) = f.paste_give_back();
        assert_eq!(second.agent(), a);
        assert_eq!(saved(), before);
        f.app.give_back_pasted(second, true);
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert!(f.status().unwrap().contains("já recebeu"));
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        assert_eq!(f.give_back().1, 1);
        f.key(KeyCode::Esc);
        f.app.agent_ended(a, 0);
        agents::archive(&f.app.db, &f.app.db.get_agent(a).unwrap().unwrap()).unwrap();
        f.ch('b');
        assert_eq!(f.give_back().0.last_receiver, Some(b));
    }

    /// F6: a Review asked for after the round asks `(s/N)` first; any other key cancels.
    #[test]
    fn a_stale_round_asks_first() {
        let (mut f, mut launcher) = with_givebacks();
        f.live_dev(&mut launcher);
        let p = f.project_path();
        write_review_rounds(&p, "NS-1", &[(ROUND_AT, false)]);
        let review = f.live_review(&mut launcher);
        f.select(NodeId::Agent(review));
        f.ch('b');
        assert!(matches!(
            f.app.dialog,
            Some(Dialog::ConfirmStaleGiveBack { .. })
        ));
        f.ch('n');
        assert_eq!(f.app.dialog, None);
        f.ch('b');
        f.ch('s');
        assert_eq!(
            f.give_back()
                .0
                .content(0)
                .unwrap()
                .review
                .as_ref()
                .unwrap()
                .number,
            1
        );
        f.key(KeyCode::Esc);
        f.reviews_are_old();
        f.ch('b');
        f.give_back();
    }

    /// Review 1: the old Development already has the round, so only the new one would get it out of
    /// date: the option asks `(s/N)`, and the `s` goes on with it.
    #[test]
    fn a_stale_round_asks_before_a_new_development_too() {
        let (mut f, mut launcher) = with_givebacks();
        f.live_dev(&mut launcher);
        write_review_rounds(&f.project_path(), "NS-1", &[(ROUND_AT, false)]);
        f.ch('b');
        let (handed, _) = f.paste_give_back();
        f.app.give_back_pasted(handed, true);
        f.app.focus = Focus::List;
        f.live_review(&mut launcher);

        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        // The suite of a ticket with a Review has no node of its own.
        f.ch('s');
        let run = f.started();
        f.suite_ends(run, CheckOutcome::Failed);
        f.select(f.tnode("NS-1"));
        for answer in ['n', 's'] {
            f.ch('b');
            let view = f.give_back().0;
            assert!(!view.content(0).unwrap().stale_review && view.fresh.stale_review);
            f.key(KeyCode::Down);
            assert_eq!(f.key(KeyCode::Enter), Action::None);
            assert!(
                matches!(f.app.dialog, Some(Dialog::ConfirmStaleGiveBack { .. })),
                "{:?}",
                f.app.dialog
            );
            let action = f.ch(answer);
            assert_eq!(f.app.dialog, None);
            assert_eq!(
                matches!(action, Action::CheckAgent { .. }),
                answer == 's',
                "{action:?}"
            );
            assert_eq!(f.app.has_give_back_flow(), answer == 's');
        }
    }

    /// Review 1: a Review asked for while the preview is open changes no text of it, and is still
    /// told before the opening; the choices of the flow are kept.
    #[test]
    fn a_round_gone_stale_under_the_preview_is_told() {
        let (mut f, mut launcher) = with_givebacks();
        f.live_review(&mut launcher);
        f.reviews_are_old();
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        write_review_rounds(&f.project_path(), "NS-1", &[(ROUND_AT, false)]);
        f.ch('b');
        launcher.renders_giveback = true;
        f.new_development(&mut launcher);
        f.app
            .db
            .connection()
            .execute_batch(
                "UPDATE usage_agents SET opened_at='2026-12-21T00:00:00Z' WHERE stage='review'",
            )
            .unwrap();
        assert_eq!(f.ch('s'), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let status = f.status().unwrap();
        assert!(status.contains("mais novo que a rodada 1"), "{status}");
        f.confirm_development(&mut launcher);
        assert_eq!(f.given()[0].3, Some(1));
    }

    /// Review 2: with a history past 4 KiB the last round still counts, rejected or approved.
    #[test]
    fn a_long_history_of_rounds_is_read_to_its_end() {
        for approved in [false, true] {
            let (mut f, _) = with_givebacks();
            f.suite_apart(CheckOutcome::Failed);
            let mut rounds = vec![(ROUND_AT, false); 60];
            rounds.push(("2099-01-01T00:00:00Z", approved));
            write_review_rounds(&f.project_path(), "NS-1", &rounds);
            f.select(f.tnode("NS-1"));
            f.ch('b');
            if approved {
                assert_eq!(f.app.dialog, None);
                assert!(f.status().unwrap().contains("aprovou a última rodada"));
            } else {
                let view = f.give_back().0;
                assert!(!view.content(0).unwrap().unreadable);
                assert_eq!(view.content(0).unwrap().review.as_ref().unwrap().number, 61);
            }
        }
    }

    /// Review 5: a report that can't be read whole is unreadable, never a round with no defect.
    #[test]
    fn a_report_too_big_is_unreadable() {
        let (mut f, _) = with_givebacks();
        let p = f.project_path();
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
        let file = p.join(docs::review_path("NS-1"));
        let mut text = fs::read(&file).unwrap();
        text.resize(1024 * 1024 + 1, b'x');
        fs::write(&file, text).unwrap();
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert!(f.status().unwrap().contains("Não consegui ler as rodadas"));
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        let pending = &f.give_back().0.content(0).unwrap();
        assert!(pending.unreadable && pending.review.is_none());
    }

    /// Review 6: the rounds of a report too big are still read, so an approval closes a suite that
    /// failed before it, and only that one.
    #[test]
    fn an_approval_in_a_report_too_big_closes_what_came_before() {
        for (at, closed) in [("2099-01-01T00:00:00Z", true), (ROUND_AT, false)] {
            let (mut f, _) = with_givebacks();
            let p = f.project_path();
            write_review_rounds(&p, "NS-1", &[(at, true)]);
            let file = p.join(docs::review_path("NS-1"));
            let mut text = fs::read(&file).unwrap();
            text.resize(1024 * 1024 + 1, b'x');
            fs::write(&file, text).unwrap();
            let run = f.suite_apart(CheckOutcome::Failed);
            f.ch('b');
            if closed {
                assert_eq!(f.app.dialog, None, "{at}");
                assert!(f.status().unwrap().contains("aprovou a última rodada"));
            } else {
                let pending = &f.give_back().0.content(0).unwrap();
                assert_eq!((pending.run, &pending.review), (Some(run), &None));
                assert!(!pending.unreadable, "the approval was read");
            }
        }
    }

    /// The refusals, each with its text.
    #[test]
    fn the_way_back_says_why_not() {
        let (mut f, mut launcher) = with_givebacks();
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert_eq!(
            f.status(),
            Some("O NS-1 não tem suíte com falha nem Review reprovado para devolver.")
        );
        let p = f.project_path();
        let review = p.join(docs::review_path("NS-1"));
        fs::create_dir_all(review.parent().unwrap()).unwrap();
        fs::write(&review, "sem bloco").unwrap();
        f.ch('b');
        assert_eq!(
            f.status(),
            Some(
                format!(
                    "Não consegui ler as rodadas de {}.",
                    docs::review_path("NS-1")
                )
                .as_str()
            )
        );
        // With a suite, it goes alone, and the dialog says the review could not be read.
        let run = f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        let view = f.give_back().0;
        assert!(view.content(0).unwrap().unreadable && view.content(0).unwrap().run == Some(run));
        assert!(view.agents.is_empty());
        f.key(KeyCode::Esc);

        // A suite of the ticket that runs.
        f.ch('x');
        f.ch('s');
        f.select(f.tnode("NS-1"));
        f.ch('s');
        f.started();
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert!(
            f.status()
                .unwrap()
                .contains("Há uma suíte rodando no ticket NS-1")
        );

        // On an agent that is no Review.
        let (mut f, _) = {
            let (mut f, mut l) = with_givebacks();
            let dev = f.live_dev(&mut l);
            f.select(NodeId::Agent(dev));
            (f, l)
        };
        f.ch('b');
        assert_eq!(
            f.status(),
            Some("Devolver ao Dev é no ticket ou no agente de Review.")
        );
        let _ = &mut launcher;
    }

    /// NS-109: a suite the operator handed to the agent of the Review never goes back, nor an
    /// older failure behind it.
    #[test]
    fn a_suite_handed_to_the_agent_never_goes_back() {
        let (mut f, mut launcher) = with_givebacks();
        f.live_dev(&mut launcher);
        f.suite_apart(CheckOutcome::Failed);
        f.app
            .db
            .connection()
            .execute_batch("UPDATE check_runs SET decision='review', by_agent_at='t'")
            .unwrap();
        f.app.refresh_tree();
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert!(f.status().unwrap().contains("não tem suíte com falha"));
    }

    // F7

    /// A stopped agent is resumed with the message as its first one, once.
    #[test]
    fn the_stopped_development_is_resumed_with_the_message() {
        let (mut f, mut launcher) = with_givebacks();
        let p = f.project_path();
        git_project(&p);
        let dev = f.live_dev(&mut launcher);
        f.app.agent_ended(dev, 0);
        f.app.refresh_tree();
        let run = f.suite_apart(CheckOutcome::Failed);
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
        f.ch('b');
        assert_eq!(f.give_back().0.agents[0].state, RecipientState::Stopped);
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.key(KeyCode::Enter)
        else {
            panic!("{:?}", f.app.status);
        };
        assert!(f.given().is_empty());
        fs::write(
            projects::config_file(&p),
            "STAGE_MODELS=\"development:claude=new\"\n",
        )
        .unwrap();
        launcher.probe = Some(("NS-1".into(), 1));
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert_eq!(
            launcher.variants.last().unwrap().as_ref().unwrap().model,
            "new"
        );
        assert_eq!(launcher.probed, [Some(true)], "the code is saved before");
        let message = launcher.messages.last().unwrap().clone().unwrap();
        assert!(message.starts_with("[nick] O NS-1 voltou para correção."));
        assert_eq!(
            f.given(),
            [(Some(dev), "resumed".into(), Some(run), Some(1), None)]
        );
        let status = f.status().unwrap();
        assert!(status.starts_with("Código revisado de NS-1"), "{status}");
        assert!(status.contains("Ele recebeu a devolução."), "{status}");

        // A common resume carries nothing.
        f.app.agent_ended(dev, 0);
        f.app.refresh_tree();
        f.select(NodeId::Agent(dev));
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.ch('r')
        else {
            panic!("no CheckResume");
        };
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert_eq!(launcher.messages.last(), Some(&None));
        assert_eq!(f.given().len(), 1);
    }

    /// A resume that does not happen stores nothing, and `b` is still there.
    #[test]
    fn a_resume_that_fails_stores_nothing() {
        for case in ["check", "conversation", "lost", "spawn"] {
            let (mut f, mut launcher) = with_givebacks();
            let dev = f.live_dev(&mut launcher);
            f.app.agent_ended(dev, 0);
            f.app.refresh_tree();
            let run = f.suite_apart(CheckOutcome::Failed);
            f.ch('b');
            let Action::CheckResume {
                project,
                agent,
                jail,
            } = f.key(KeyCode::Enter)
            else {
                panic!("{case}: {:?}", f.app.status);
            };
            match case {
                "check" => launcher.check = Err("x".into()),
                "conversation" => launcher.conversation = Err("x".into()),
                "lost" => launcher.conversation = Ok(false),
                _ => launcher.spawn = Err(SpawnError::Refused("x".into())),
            }
            f.app.check_resume(&project, &agent, jail, &mut launcher);
            assert!(f.given().is_empty(), "{case}");
            assert_eq!(f.check_run(run).unwrap().decision, None, "{case}");
            f.app.dialog = None;
            f.app.refresh_tree();
            f.select(f.tnode("NS-1"));
            f.ch('b');
            f.give_back();
        }
    }

    /// Codex too: its message is the one of the resume.
    #[test]
    fn a_stopped_codex_development_gets_the_message() {
        let (mut f, mut launcher) = with_givebacks();
        let dev = f.live_dev(&mut launcher);
        f.app.agent_ended(dev, 0);
        f.app
            .db
            .connection()
            .execute_batch("UPDATE agents SET engine='codex', resume_session_id='thread'")
            .unwrap();
        f.app.refresh_tree();
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        let Action::CheckResume {
            project,
            agent,
            jail,
        } = f.key(KeyCode::Enter)
        else {
            panic!("{:?}", f.app.status);
        };
        f.app.check_resume(&project, &agent, jail, &mut launcher);
        assert_eq!(launcher.engines.last(), Some(&Engine::Codex));
        assert!(launcher.messages.last().unwrap().is_some());
        assert_eq!(f.given()[0].1, "resumed");
    }

    // F8

    impl Fixture {
        /// The Enter on "Abrir um Desenvolvimento novo", up to its preview.
        fn new_development(&mut self, launcher: &mut FakeLauncher) {
            let action = self.key(KeyCode::Enter);
            let Action::CheckAgent { project, holder } = action else {
                panic!("{action:?} {:?}", self.app.status);
            };
            self.app.check_agent(&project, &holder, launcher);
            assert!(
                matches!(
                    self.app.dialog,
                    Some(Dialog::ChooseEngine {
                        kind: StageType::Development,
                        ..
                    })
                ),
                "straight to the engine: {:?}",
                self.app.dialog
            );
            self.key(KeyCode::Enter);
            self.key(KeyCode::Enter);
            assert_eq!(self.fill_and_enter(), Action::RenderPrompt);
            self.app.render_prompt(launcher);
        }

        /// The `s` of the preview, and the opening.
        fn confirm_development(&mut self, launcher: &mut FakeLauncher) -> i64 {
            let Action::OpenAgent {
                variant,
                suggestion,
                project,
                holder,
                kind,
                engine,
                log,
                precheck,
                checks,
            } = self.ch('s')
            else {
                panic!("no OpenAgent: {:?} {:?}", self.app.dialog, self.app.status);
            };
            assert_eq!(kind, StageType::Development);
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
                launcher,
            );
            *launcher.ids.last().unwrap()
        }
    }

    /// Without a Development, or with only archived ones, a new one opens with the message in its
    /// prompt, which the preview shows.
    #[test]
    fn a_new_development_opens_with_the_message() {
        for archived in [false, true] {
            let (mut f, mut launcher) = with_givebacks();
            let p = f.project_path();
            git_project(&p);
            if archived {
                let dev = f.live_dev(&mut launcher);
                f.app.agent_ended(dev, 0);
                let agent = f.app.db.get_agent(dev).unwrap().unwrap();
                agents::archive(&f.app.db, &agent).unwrap();
                f.app.refresh_tree();
            }
            let run = f.suite_apart(CheckOutcome::Failed);
            write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
            f.ch('b');
            assert!(f.give_back().0.agents.is_empty());
            launcher.renders_giveback = true;
            f.new_development(&mut launcher);
            let body = launcher.renders.last().unwrap().1.giveback.clone().unwrap();
            assert!(body.contains("- (alta) Falta validar") && body.contains("make test — falhou"));
            assert!(f.given().is_empty(), "nothing before it opens");
            launcher.probe = Some(("NS-1".into(), 1));
            let id = f.confirm_development(&mut launcher);
            assert_eq!(launcher.probed, [Some(true)]);
            assert_eq!(
                f.given(),
                [(Some(id), "opening".into(), Some(run), Some(1), None)]
            );
            assert_eq!(
                f.check_run(run).unwrap().decision,
                Some(checks::Decision::Development)
            );
        }
    }

    /// The new agent gets all that is valid now, what the old one had included; the old one is
    /// not touched.
    #[test]
    fn a_new_development_gets_what_the_old_one_had_too() {
        let (mut f, mut launcher) = with_givebacks();
        let p = f.project_path();
        let old = f.live_dev(&mut launcher);
        let run = f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        let (handed, _) = f.paste_give_back();
        f.app.give_back_pasted(handed, true);
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
        f.ch('b');
        let view = f.give_back().0;
        assert_eq!(
            (view.content(0).unwrap().run, view.fresh.run),
            (None, Some(run))
        );
        f.key(KeyCode::Down);
        launcher.renders_giveback = true;
        f.new_development(&mut launcher);
        let new = f.confirm_development(&mut launcher);
        assert_ne!(new, old);
        assert!(f.app.agent(old).is_some(), "still running");
        assert_eq!(
            f.given().last().unwrap(),
            &(Some(new), "opening".into(), Some(run), Some(1), None)
        );
        f.app.focus = Focus::List;
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert_eq!(f.give_back().0.last_receiver, Some(new));
        assert_eq!(f.give_back().1, 0);
        assert!(f.give_back().0.content(0).is_none());
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.give_back().1, 0);
        assert!(f.status().unwrap().contains("já recebeu"));
        f.ch('k');
        assert!(f.status().unwrap().contains("já recebeu"));
        f.ch('j');
        assert_eq!(f.give_back().1, 1);
        assert!(f.give_back().0.content(1).is_some());
        assert_eq!(f.status(), None);
        f.key(KeyCode::Esc);
        write_review_rounds(
            &p,
            "NS-1",
            &[
                ("2099-01-01T00:00:00Z", false),
                ("2099-01-02T00:00:00Z", false),
            ],
        );
        f.ch('b');
        f.ch('j');
        let (handed, text) = f.paste_give_back();
        assert!(!text.contains("make test"));
        f.app.give_back_pasted(handed, true);
        assert_eq!(
            f.given()[2],
            (Some(old), "pasted".into(), None, Some(2), None)
        );
    }

    #[test]
    fn give_back_keeps_the_selected_id() {
        let (mut f, mut l) = with_givebacks();
        let a = f.live_dev(&mut l);
        let b = f.live_dev(&mut l);
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        assert_eq!(
            f.give_back()
                .0
                .agents
                .iter()
                .map(|a| a.id)
                .collect::<Vec<_>>(),
            [b, a]
        );
        for (key, expected) in [('k', 0), ('j', 1), ('j', 2), ('j', 2), ('k', 1)] {
            f.ch(key);
            assert_eq!(f.give_back().1, expected);
        }
        let ticket = f.tnode_id("NS-1");
        let c = f
            .app
            .db
            .insert_agent(
                Owner::Ticket(ticket),
                "development",
                "claude",
                "third",
                "third",
                "NS-1",
                None,
            )
            .unwrap();
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.give_back().1, 2);
        f.context(a, 500);
        let (handed, _) = f.paste_give_back();
        assert_eq!(handed.agent(), a);
        f.app.give_back_pasted(handed, true);
        f.app.focus = Focus::List;
        let d = f.live_dev(&mut l);
        f.context(d, 200000);
        f.ch('b');
        assert_eq!(f.give_back().1, 3);
        assert!(f.give_back().0.content(3).is_none());
        assert!(f.give_back().0.content(2).is_some());
        f.key(KeyCode::Esc);
        f.context(a, 200000);
        f.ch('b');
        assert_eq!(f.give_back().1, 4);
        f.key(KeyCode::Up);
        f.app.agent_ended(a, 0);
        agents::archive(&f.app.db, &f.app.db.get_agent(a).unwrap().unwrap()).unwrap();
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.give_back().1, 3);
        assert_eq!(f.give_back().0.agents[1].id, c.id);
    }

    #[test]
    fn give_back_skips_a_locked_development() {
        let (mut f, mut l) = with_givebacks();
        f.suite_apart(CheckOutcome::Failed);
        let ticket = f.tnode_id("NS-1");
        let insert = |f: &Fixture, session: &str| {
            f.app
                .db
                .insert_agent(
                    Owner::Ticket(ticket),
                    "development",
                    "claude",
                    session,
                    session,
                    "NS-1",
                    None,
                )
                .unwrap()
        };
        insert(&f, "locked");
        let mut child = agents::test_support::hold_lock(&f.agents_dir().join("locked.lock"));
        f.select(f.tnode("NS-1"));
        f.ch('b');
        assert!(f.status().unwrap().contains("outro nick"));
        let local = f.live_dev(&mut l);
        f.ch('b');
        f.ch('j');
        assert_eq!(f.key(KeyCode::Enter), Action::None);
        assert_eq!(f.give_back().1, 1);
        assert!(f.status().unwrap().contains("outro nick"));
        f.ch('k');
        assert_eq!(f.paste_give_back().0.agent(), local);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn give_back_resumes_the_older_agent() {
        let (mut f, mut l) = with_givebacks();
        let old = f.live_dev(&mut l);
        f.app.agent_ended(old, 0);
        f.live_dev(&mut l);
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        f.ch('j');
        assert!(
            matches!(f.key(KeyCode::Enter),Action::CheckResume { agent, .. } if agent.id == old)
        );
    }

    /// A template without the variable gives nothing: the preview says so and nothing is stored.
    #[test]
    fn a_template_without_the_block_gives_nothing() {
        // Review 3: nor one with the first words of the block written in it.
        for prompt in [String::new(), prompt_with_giveback(Some(""))] {
            let (mut f, mut launcher) = with_givebacks();
            launcher.render = Ok(Rendered {
                prompt,
                ..rendered(1)
            });
            let run = f.suite_apart(CheckOutcome::Failed);
            f.ch('b');
            f.new_development(&mut launcher);
            assert!(f.status().unwrap().contains("a devolução não vai"));
            f.confirm_development(&mut launcher);
            assert!(f.given().is_empty());
            assert_eq!(f.check_run(run).unwrap().decision, None);
        }
    }

    /// Given up at any step, the message never reaches a Development opened afterwards.
    #[test]
    fn a_message_given_up_never_reaches_another_agent() {
        // How many of the steps (engine, session, form, preview) are passed before the Esc.
        for steps in 0..4 {
            let (mut f, mut launcher) = with_givebacks();
            f.suite_apart(CheckOutcome::Failed);
            f.ch('b');
            launcher.renders_giveback = true;
            let Action::CheckAgent { project, holder } = f.key(KeyCode::Enter) else {
                panic!("{:?}", f.app.status);
            };
            f.app.check_agent(&project, &holder, &mut launcher);
            for step in 0..steps {
                if step == 2 {
                    assert_eq!(f.fill_and_enter(), Action::RenderPrompt);
                    f.app.render_prompt(&mut launcher);
                } else {
                    f.key(KeyCode::Enter);
                }
            }
            f.key(KeyCode::Esc);
            assert_eq!(f.app.dialog, None, "{steps}");
            assert!(!f.app.has_give_back_flow(), "{steps}");
            f.select(f.tnode("NS-1"));
            f.open_agent(2, &mut launcher);
            assert_eq!(launcher.renders.last().unwrap().1.giveback, None, "{steps}");
            assert!(f.given().is_empty(), "{steps}");
        }
    }

    /// What the preview showed changed: it is shown again before anything opens.
    #[test]
    fn a_preview_whose_message_changed_is_shown_again() {
        let (mut f, mut launcher) = with_givebacks();
        f.suite_apart(CheckOutcome::Failed);
        f.ch('b');
        launcher.renders_giveback = true;
        f.new_development(&mut launcher);
        let p = f.project_path();
        write_review_rounds(&p, "NS-1", &[("2099-01-01T00:00:00Z", false)]);
        assert_eq!(f.ch('s'), Action::RenderPrompt);
        f.app.render_prompt(&mut launcher);
        let body = launcher.renders.last().unwrap().1.giveback.clone().unwrap();
        assert!(body.contains("Falta validar"));
        f.confirm_development(&mut launcher);
        assert_eq!(f.given()[0].3, Some(1));
    }
}
