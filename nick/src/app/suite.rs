//! The suite before a Review on the TUI (NS-96, docs/regras/suite.md): what this nick is running,
//! the results that wait for the operator, the Reviews still to open and the keys of the node. The
//! loop runs each `Job` in a thread (`checks::execute`) and gives its events back; only this
//! thread writes in the database.

use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::checks::{
    self, After, CheckResult, Decision, Delivery, JailPolicy, Job, Purpose, Run, RunOutcome, Suite,
    Tail, Venv, VersionJob,
};
use crate::prompt::{self, ReviewSuite};
use crate::snapshot::{self, Git, VersionError};

/// Why there is no suite to run nor to ask for.
fn no_suite_message() -> String {
    format!(
        "Defina {} na configuração do projeto (c).",
        checks::CHECKS_KEY
    )
}

/// The texts of the commands of `suite`.
fn commands_of(suite: &Suite) -> Vec<String> {
    suite
        .checks
        .iter()
        .map(|check| check.text.clone())
        .collect()
}

/// Reads the suite of a project (`launcher::review_suite`).
pub type SuiteReader = Box<dyn FnMut(&Path) -> Result<Suite, String>>;

/// How often the time and the output of a running suite are drawn again.
const REDRAW: Duration = Duration::from_secs(1);

/// How long the version of the run on the panel, compared with the code, is good for.
const VERSION_AGE: Duration = Duration::from_secs(30);

/// A suite this nick runs now.
pub struct LiveCheck {
    pub run: i64,
    pub ticket: i64,
    pub project: i64,
    /// The commands, and the position (from 1) of the one running now.
    pub commands: Vec<String>,
    pub position: usize,
    pub jail: bool,
    pub venv: Option<Venv>,
    pub timeout: Duration,
    pub started: Instant,
    pub tail: Arc<Mutex<Tail>>,
    cancel: Arc<AtomicBool>,
    /// The operator cancelled it: whatever its end, it is dropped.
    dropped: bool,
    /// A result could not be stored: the run is never a pass.
    unstored: Option<String>,
}

/// A run on the tree: running here, interrupted, or with a result that waits for the operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckNode {
    pub run: Run,
    pub results: Vec<CheckResult>,
}

/// The Review that opens when its suite ends (the prompt already confirmed). Only in memory: with
/// the nick closed, the result stays and `g` asks for the Review again.
struct PendingReview {
    of: FormOf,
    request: RenderRequest,
    /// Why its opening failed.
    error: Option<String>,
}

/// The suite in the flow of opening an agent in progress; every flow starts from `Ask`
/// (`choose_stage`).
#[derive(Default)]
pub(super) enum FlowChecks {
    /// Not asked yet.
    #[default]
    Ask,
    /// The agent runs the `commands` itself (NS-109): "Abrir sem a suíte" (`run: None`), or the
    /// `run` the operator handed over (`a`). The request of the preview is kept to compare its
    /// commands with the ones of the confirmation.
    ByAgent {
        run: Option<i64>,
        commands: Vec<String>,
        request: Option<Box<RenderRequest>>,
    },
    /// Run the `suite` the question showed after the preview, whose request is kept to build the
    /// prompt again.
    Run {
        suite: Suite,
        request: Option<Box<RenderRequest>>,
    },
    /// The result of the `run` goes to the Review; the request of the preview is kept to compare
    /// what it showed with the result at the confirmation.
    Attached {
        run: i64,
        request: Option<Box<RenderRequest>>,
    },
}

/// What a Review gets of the suite, in its prompt, its terminal or its resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handover {
    /// The result of the run the nick has.
    Result,
    /// The request to run the suite itself (NS-109).
    Request,
}

impl Handover {
    /// Whether `prompt` has it (the template of a variant may not).
    pub(super) fn is_in(self, prompt: &str) -> bool {
        match self {
            Handover::Result => prompt::has_checks_block(prompt),
            Handover::Request => prompt::has_agent_checks_block(prompt),
        }
    }

    /// The key that tries it again, on the node of the run.
    fn key(self) -> char {
        match self {
            Handover::Result => 'g',
            Handover::Request => 'a',
        }
    }

    /// For the messages: `este resultado`, `o resultado da suíte`.
    fn noun(self) -> &'static str {
        match self {
            Handover::Result => "resultado",
            Handover::Request => "pedido",
        }
    }
}

/// What a new Review gets of the suite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewChecks {
    /// The run it comes from; `None` for a request without any ("Abrir sem a suíte").
    pub run: Option<i64>,
    pub handover: Handover,
    /// Whether the prompt has it (`Handover::is_in`).
    pub delivered: bool,
    /// Whether the operator asked for the opening now: it takes the focus. Otherwise the suite
    /// ended by itself, and nothing of what the operator is doing changes.
    pub front: bool,
}

/// The message of the run `run` to give to `agent` when it resumes.
pub(super) struct ResumeWith {
    pub run: i64,
    pub agent: i64,
    pub handover: Handover,
    pub message: String,
}

/// What the Review `agent` already has of a run, as it opened or in a new round, whose record the
/// database refused: only the record is tried again (`g`, `a`, `b`, `x`), never the delivery.
#[derive(Clone, Copy)]
struct Given {
    agent: i64,
    kind: Delivery,
    handover: Handover,
    /// Whether its text has it.
    delivered: bool,
}

/// The state of the suite in the App.
pub(super) struct State {
    reader: SuiteReader,
    /// The PATH of the nick, for the git of the suite (`git`).
    path: Option<OsString>,
    live: Vec<LiveCheck>,
    /// The runs on the tree, by id.
    nodes: HashMap<i64, CheckNode>,
    /// The ones without an agent, by ticket, the newest first: a node of their own.
    pub(super) tree: HashMap<i64, Vec<i64>>,
    pending: HashMap<i64, PendingReview>,
    /// To start by the loop.
    jobs: Vec<Job>,
    pub(super) flow: FlowChecks,
    resume: Option<ResumeWith>,
    wake: Option<Instant>,
    /// By run.
    given: HashMap<i64, Given>,
    version: VersionCheck,
}

/// The comparison of the run on the panel with the code of now, one at a time.
#[derive(Default)]
struct VersionCheck {
    job: Option<VersionJob>,
    /// The serial of the last comparison, and whether its answer is still to come.
    serial: u64,
    running: bool,
    /// The last run compared, and when.
    seen: Option<(i64, Instant)>,
}

impl Default for State {
    fn default() -> State {
        State {
            // Until `with_suite_reader`: no suite.
            reader: Box::new(|_| {
                Ok(Suite {
                    checks: Vec::new(),
                    timeout: Duration::ZERO,
                    invalid_timeout: false,
                    jail: JailPolicy::default(),
                    venv: None,
                })
            }),
            path: None,
            live: Vec::new(),
            nodes: HashMap::new(),
            tree: HashMap::new(),
            pending: HashMap::new(),
            jobs: Vec::new(),
            flow: FlowChecks::Ask,
            resume: None,
            wake: None,
            given: HashMap::new(),
            version: VersionCheck::default(),
        }
    }
}

#[cfg(test)]
impl State {
    /// The next version is compared at once, whatever its age.
    pub(super) fn version_forgotten(&mut self) {
        self.version.seen = None;
    }
}

fn db_error(err: rusqlite::Error) -> String {
    projects::db_error_message(&err)
}

impl App {
    /// The reader of the suite of a project (the `main.rs` gives `launcher::review_suite`).
    pub fn with_suite_reader(mut self, reader: SuiteReader) -> App {
        self.suite.reader = reader;
        self
    }

    /// The PATH of the nick (only `main.rs` reads the environment).
    pub fn with_suite_path(mut self, path: Option<OsString>) -> App {
        self.suite.path = path;
        self
    }

    /// The git of the suite of `project`, which never runs a program of it (NS-109).
    fn suite_git(&self, project: &Path) -> Git {
        Git::default().outside(self.suite.path.as_deref(), project)
    }

    /// The suite `run`, when this nick runs it now.
    pub fn live_check(&self, run: i64) -> Option<&LiveCheck> {
        self.suite.live.iter().find(|live| live.run == run)
    }

    /// The run `run` of the tree.
    pub fn check_node(&self, run: i64) -> Option<&CheckNode> {
        self.suite.nodes.get(&run)
    }

    /// The round of the agent `agent` that runs, was interrupted or waits for the operator. One
    /// not ended of an agent active in another nick is running there: not of this nick.
    pub fn agent_checks(&self, agent: i64) -> Option<&CheckNode> {
        let node = self
            .suite
            .nodes
            .values()
            .find(|node| node.run.agent_id == Some(agent))?;
        let elsewhere = node.run.outcome == RunOutcome::Running
            && self.live_check(node.run.id).is_none()
            && self.agent(agent).is_none()
            && self
                .agent_record(agent)
                .is_some_and(|record| record.state == AgentState::Active.key());
        (!elsewhere).then_some(node)
    }

    /// The place of the keys of the agent `agent` with a round of the suite, live or stopped.
    pub(super) fn round_place(&self, agent: i64) -> Option<Place> {
        let run = &self.agent_checks(agent)?.run;
        let (live, stopped) = if self.live_check(run.id).is_some() {
            (
                Place::LiveAgentChecksRunning,
                Place::StoppedAgentChecksRunning,
            )
        } else if run.outcome == RunOutcome::Running {
            (
                Place::LiveAgentChecksInterrupted,
                Place::StoppedAgentChecksInterrupted,
            )
        } else {
            (
                Place::LiveAgentChecksWaiting,
                Place::StoppedAgentChecksWaiting,
            )
        };
        if self.agent(agent).is_some() {
            return Some(live);
        }
        (self.agent_record(agent)?.state == AgentState::Stopped.key()).then_some(stopped)
    }

    /// Whether the panel has the suite of the agent selected, in the place of its terminal or of
    /// its data: while the round runs or waits, with the focus on the tree. The focus on the
    /// terminal shows it, so no key reaches a program that is not on the screen.
    pub(super) fn suite_covers(&self, agent: i64) -> bool {
        self.focus == Focus::List
            && self.selected == NodeId::Agent(agent)
            && self.round_place(agent).is_some()
    }

    /// The run on the panel: of its own node, or the round of the agent.
    pub fn checks_panel(&self) -> Option<&CheckNode> {
        match self.selected {
            NodeId::ReviewChecks(run) => self.check_node(run),
            NodeId::Agent(agent) => self.round_panel(agent),
            NodeId::Module(_) | NodeId::Project(_) | NodeId::Epic(_) | NodeId::Ticket(_) => None,
        }
    }

    /// The round to show on the panel of the agent `agent` (`suite_covers`).
    pub fn round_panel(&self, agent: i64) -> Option<&CheckNode> {
        self.agent_checks(agent)
            .filter(|_| self.suite_covers(agent))
    }

    /// Why the Review of the run `run` did not open.
    pub fn check_open_error(&self, run: i64) -> Option<&str> {
        self.suite.pending.get(&run)?.error.as_deref()
    }

    /// Whether the selected node is an agent that can have a new round: a Review of a ticket.
    pub fn on_review_agent(&self) -> bool {
        let NodeId::Agent(id) = self.selected else {
            return false;
        };
        self.agent_record(id).is_some_and(is_review)
    }

    /// The run of the selected node: its own, or the round of the agent.
    fn selected_run(&self) -> Option<i64> {
        match self.selected {
            NodeId::ReviewChecks(run) => Some(run),
            NodeId::Agent(id) => self.agent_checks(id).map(|node| node.run.id),
            NodeId::Module(_) | NodeId::Project(_) | NodeId::Epic(_) | NodeId::Ticket(_) => None,
        }
    }

    /// Reads the runs of the tree: the ones that wait in the projects of `open`, and the ones
    /// this nick runs.
    pub(super) fn read_checks(&mut self, open: &HashSet<i64>) {
        match self.checks_of(open) {
            Ok(nodes) => {
                let mut tree: HashMap<i64, Vec<i64>> = HashMap::new();
                for node in nodes.values().filter(|node| node.run.agent_id.is_none()) {
                    tree.entry(node.run.ticket_id)
                        .or_default()
                        .push(node.run.id);
                }
                for runs in tree.values_mut() {
                    runs.sort_unstable_by_key(|run| std::cmp::Reverse(*run));
                }
                self.suite.nodes = nodes;
                self.suite.tree = tree;
                // The terminal is back on the panel when the round of its agent goes.
                self.mark_seen();
            }
            Err(err) => self.status = Some(db_error(err)),
        }
    }

    fn checks_of(&self, open: &HashSet<i64>) -> rusqlite::Result<HashMap<i64, CheckNode>> {
        let projects: Vec<i64> = open.iter().copied().collect();
        let live: Vec<i64> = self.suite.live.iter().map(|live| live.run).collect();
        let runs = self.db.tree_check_runs(&projects, &live)?;
        Ok(runs
            .into_iter()
            .map(|(run, results)| (run.id, CheckNode { run, results }))
            .collect())
    }

    // ---- running ----

    /// Starts the suite of the ticket `holder`: the run stored and the job left to the loop
    /// (`take_check_job`). `Err`: why not, and nothing was stored. With `shown`, the suite the
    /// operator confirmed: another one, or with another jail, does not run.
    fn start_checks(
        &mut self,
        holder: &Holder,
        agent: Option<i64>,
        purpose: Purpose,
        shown: Option<&Suite>,
    ) -> Result<i64, String> {
        let Owner::Ticket(ticket) = holder.owner else {
            return Err("A suíte só roda num ticket.".into());
        };
        if self.rejected_now(holder.owner) {
            return Err(self.status.take().unwrap_or_default());
        }
        if let Some(refusal) = self.suite_in_project(holder.project_id) {
            return Err(refusal);
        }
        let Some(path) = self.project_of_holder(holder).map(|p| p.path.clone()) else {
            return Err("O projeto deste ticket não está mais no nick.".into());
        };
        let suite = (self.suite.reader)(&path)?;
        if suite.checks.is_empty() {
            return Err(no_suite_message());
        }
        if shown.is_some_and(|shown| *shown != suite) {
            return Err(
                "A configuração da suíte, da venv ou da jail mudou depois da pergunta. Nenhum comando \
                 rodou: peça o Review de novo."
                    .into(),
            );
        }
        let (version, error) = match snapshot::code_version(&self.suite_git(&path), &path) {
            Ok(version) => (Some(version), None),
            Err(VersionError::NotGit) => (None, None),
            Err(VersionError::Failed(message)) => (None, Some(message)),
        };
        let run = self
            .db
            .insert_check_run(
                ticket,
                agent,
                purpose,
                version.as_ref(),
                error.as_deref(),
                suite.venv,
            )
            .map_err(db_error)?;
        // The id may be the one of a run dropped before: what was compared of it is not of this.
        self.suite.version = VersionCheck {
            serial: self.suite.version.serial + 1,
            ..VersionCheck::default()
        };
        self.panel_scroll = 0;
        let cancel = Arc::new(AtomicBool::new(false));
        let tail = Arc::new(Mutex::new(Tail::default()));
        self.status = Some(if suite.invalid_timeout {
            format!(
                "Suíte do {} rodando. {} inválido: usando {} minutos.",
                holder.key,
                checks::TIMEOUT_KEY,
                checks::DEFAULT_TIMEOUT_MINUTES
            )
        } else {
            format!("Suíte do {} rodando.", holder.key)
        });
        self.suite.live.push(LiveCheck {
            run: run.id,
            ticket,
            project: holder.project_id,
            commands: commands_of(&suite),
            position: 1,
            jail: suite.jail.enabled,
            venv: suite.venv,
            timeout: suite.timeout,
            started: Instant::now(),
            tail: Arc::clone(&tail),
            cancel: Arc::clone(&cancel),
            dropped: false,
            unstored: None,
        });
        self.suite.jobs.push(Job {
            run: run.id,
            project: path,
            key: holder.key.clone(),
            suite,
            tree: version.map(|version| version.tree),
            cancel,
            tail,
        });
        Ok(run.id)
    }

    /// The refusal of a second suite in the project `project`.
    fn suite_in_project(&self, project: i64) -> Option<String> {
        let live = self.suite.live.iter().find(|l| l.project == project)?;
        Some(format!(
            "Já há uma suíte rodando neste projeto ({}).",
            self.ticket_key(live.ticket)
        ))
    }

    /// The refusal of removing the project `project`, or of editing the ID of the ticket
    /// `ticket`, with its suite running: the logs would go to a folder that is gone.
    pub(super) fn suite_refusal(
        &self,
        project: Option<i64>,
        ticket: Option<i64>,
    ) -> Option<String> {
        self.suite
            .live
            .iter()
            .find(|live| Some(live.project) == project || Some(live.ticket) == ticket)
            .map(|live| {
                format!(
                    "Há uma suíte rodando no ticket {}. Cancele-a (x no nó dela) ou espere \
                     terminar.",
                    self.ticket_key(live.ticket)
                )
            })
    }

    fn ticket_key(&self, id: i64) -> &str {
        self.ticket(id).map_or("?", |ticket| ticket.key.as_str())
    }

    /// The next suite for the loop to run in a thread.
    pub fn take_check_job(&mut self) -> Option<Job> {
        self.suite.jobs.pop()
    }

    /// Cancels every suite running (the nick is leaving): their runs stay `running`, which the
    /// next opening shows as interrupted.
    pub fn stop_checks(&mut self) {
        for live in &self.suite.live {
            live.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Whether the running suites are to be drawn again (the time, the output), at most once a
    /// second.
    pub fn tick_checks(&mut self, now: Instant) -> bool {
        if self.suite.live.is_empty() {
            self.suite.wake = None;
            return false;
        }
        let due = self.suite.wake.is_none_or(|wake| now >= wake);
        if due {
            self.suite.wake = Some(now + REDRAW);
        }
        due
    }

    pub(super) fn checks_wake(&self) -> Option<Instant> {
        self.suite.wake
    }

    /// An event of a suite: stored, and what follows its end.
    pub fn check_event(&mut self, event: checks::Event) -> Action {
        match event {
            checks::Event::Started { run, position } => {
                if let Some(live) = self.live_mut(run) {
                    live.position = position;
                }
                Action::None
            }
            checks::Event::Step {
                run,
                result,
                output_path,
            } => {
                let stored = self
                    .db
                    .insert_check_result(run, &result, output_path.as_deref());
                if let Err(err) = stored
                    && let Some(live) = self.live_mut(run)
                {
                    live.unstored = Some(db_error(err));
                }
                self.refresh_tree();
                Action::None
            }
            checks::Event::Done {
                run,
                outcome,
                duration,
                after,
                error,
            } => {
                let action = self.check_done(run, outcome, duration, after, error);
                self.refresh_tree();
                action
            }
            checks::Event::Version {
                run,
                serial,
                changed,
            } => {
                let version = &mut self.suite.version;
                if !version.running || version.serial != serial {
                    return Action::None;
                }
                version.running = false;
                if changed && let Err(err) = self.db.mark_check_run_stale(run) {
                    self.status = Some(db_error(err));
                }
                self.refresh_tree();
                Action::None
            }
        }
    }

    fn live_mut(&mut self, run: i64) -> Option<&mut LiveCheck> {
        self.suite.live.iter_mut().find(|live| live.run == run)
    }

    /// The end of the run `id`: an approved one goes to its Review by itself; any other waits on
    /// its node.
    fn check_done(
        &mut self,
        id: i64,
        outcome: RunOutcome,
        duration: Duration,
        after: After,
        error: Option<String>,
    ) -> Action {
        let Some(at) = self.suite.live.iter().position(|live| live.run == id) else {
            return Action::None;
        };
        let live = self.suite.live.remove(at);
        let (outcome, error) = match live.unstored {
            Some(message) => (RunOutcome::Error, Some(message)),
            None if live.dropped => (RunOutcome::Cancelled, error),
            None => (outcome, error),
        };
        if let Err(err) = self
            .db
            .finish_check_run(id, outcome, duration, after, error.as_deref())
        {
            self.status = Some(db_error(err));
            return Action::None;
        }
        if live.dropped {
            self.drop_checks(id);
            return Action::None;
        }
        let run = match self.db.check_run(id) {
            Ok(Some(run)) => run,
            Ok(None) => return Action::None,
            Err(err) => {
                self.status = Some(db_error(err));
                return Action::None;
            }
        };
        let key = self.ticket_key(live.ticket).to_string();
        let passed = outcome == RunOutcome::Passed;
        match run.agent_id {
            None if passed && self.suite.pending.contains_key(&id) => {
                return Action::OpenReview {
                    run: id,
                    handover: Handover::Result,
                    front: false,
                };
            }
            Some(agent) if passed && self.agent(agent).is_some() => {
                return self.paste_round(id, agent, Handover::Result, false);
            }
            None | Some(_) => {}
        }
        self.status = Some(format!(
            "Suíte do {key} {}: escolha no nó dela (g segue para o Review, b devolve ao Dev).",
            checks::state_label(outcome, false)
        ));
        Action::None
    }

    // ---- the result ----

    /// The version of the run on the panel is compared with the code of now when it shows up, and
    /// again as it ages: a run already given to a Review gets old too. Out of the drawing, in a
    /// thread (`take_version_job`).
    pub(super) fn ask_version(&mut self) {
        if self.suite.version.running {
            return;
        }
        let run = match self.selected {
            NodeId::Ticket(_) => self
                .ticket_detail
                .as_ref()
                .and_then(|detail| detail.last_check.as_ref()),
            NodeId::ReviewChecks(run) => self.check_node(run).map(|node| &node.run),
            NodeId::Agent(agent) => self.agent_checks(agent).map(|node| &node.run),
            NodeId::Module(_) | NodeId::Project(_) | NodeId::Epic(_) => None,
        };
        let Some(run) = run.filter(|run| !run.stale && run.outcome != RunOutcome::Running) else {
            return;
        };
        let now = Instant::now();
        let recent = self
            .suite
            .version
            .seen
            .is_some_and(|(id, at)| id == run.id && now.duration_since(at) < VERSION_AGE);
        let project = self
            .ticket(run.ticket_id)
            .and_then(|ticket| self.project_row(ticket.project_id));
        let (false, Some(tree), Some(row)) = (recent, &run.tree, project) else {
            return;
        };
        let serial = self.suite.version.serial + 1;
        let job = VersionJob {
            run: run.id,
            serial,
            project: row.project.path.clone(),
            tree: tree.clone(),
        };
        self.suite.version = VersionCheck {
            seen: Some((job.run, now)),
            job: Some(job),
            serial,
            running: true,
        };
    }

    /// The next version for the loop to compare in a thread.
    pub fn take_version_job(&mut self) -> Option<VersionJob> {
        self.suite.version.job.take()
    }

    /// The summary of the run `id` for a Review, with its version compared with the code of now
    /// (a changed one marks it stale).
    pub(super) fn checks_summary(&mut self, id: i64) -> Result<String, String> {
        let gone = || "O resultado desta suíte não está mais no nick.".to_string();
        let run = self.db.check_run(id).map_err(db_error)?.ok_or_else(gone)?;
        let results = self.db.check_results(id).map_err(db_error)?;
        let ticket = self.ticket(run.ticket_id).ok_or_else(gone)?;
        let project = self.project_row(ticket.project_id).ok_or_else(gone)?;
        let path = &project.project.path;
        let freshness =
            checks::freshness(&run, &snapshot::code_version(&self.suite_git(path), path));
        if freshness == checks::Freshness::Stale && !run.stale {
            self.db.mark_check_run_stale(id).map_err(db_error)?;
        }
        Ok(checks::project_summary(
            path,
            &run,
            &results,
            &ticket.key,
            freshness,
        ))
    }

    /// The commands of the suite of `project`, as the config has them now, to ask an agent for.
    /// `Err`: why there is nothing to ask.
    fn commands_now(&mut self, project: &Path) -> Result<Vec<String>, String> {
        let suite = (self.suite.reader)(project)?;
        if suite.checks.is_empty() {
            return Err(no_suite_message());
        }
        Ok(commands_of(&suite))
    }

    /// The `commands_now` of the project of the ticket `ticket`.
    fn ticket_commands_now(&mut self, ticket: i64) -> Result<Vec<String>, String> {
        let project = self
            .ticket(ticket)
            .and_then(|ticket| self.project_row(ticket.project_id))
            .map(|row| row.project.path.clone())
            .ok_or("O projeto deste ticket não está mais no nick.")?;
        self.commands_now(&project)
    }

    /// What goes to the Review for the run `run`: its result, or the request.
    fn handover_text(&mut self, run: i64, handover: Handover) -> Result<ReviewSuite, String> {
        match handover {
            Handover::Result => self.checks_summary(run).map(ReviewSuite::Result),
            Handover::Request => {
                let ticket = self
                    .check_node(run)
                    .map(|node| node.run.ticket_id)
                    .ok_or("Esta suíte não está mais no nick.")?;
                let commands = self.ticket_commands_now(ticket)?;
                Ok(ReviewSuite::ByAgent { commands })
            }
        }
    }

    /// The Review `agent` opened with `checks`: the run, when there is one, is of it, and what it
    /// received is stored. `Err`: what the bar says.
    pub(super) fn review_opened(&mut self, checks: ReviewChecks, agent: i64) -> Result<(), String> {
        let given = Given {
            agent,
            kind: Delivery::Opening,
            handover: checks.handover,
            delivered: checks.delivered,
        };
        match checks.run {
            Some(run) => self.record_given(run, given).map_err(db_error),
            // Nothing to try again on: only the comparison of the suite misses this Review.
            None => self
                .db
                .record_request(None, agent, given.kind, given.delivered)
                .map_err(|err| {
                    format!(
                        "O Review abriu sem o registro do pedido da suíte. {}",
                        db_error(err)
                    )
                }),
        }
    }

    fn round_delivered(
        &mut self,
        run: i64,
        agent: i64,
        handover: Handover,
    ) -> rusqlite::Result<()> {
        let given = Given {
            agent,
            kind: Delivery::Round,
            handover,
            delivered: true,
        };
        self.record_given(run, given)
    }

    /// Stores what the Review got, whole or not at all; one not stored is kept to try again
    /// (`record_again`).
    fn record_given(&mut self, run: i64, given: Given) -> rusqlite::Result<()> {
        let Given {
            agent,
            kind,
            handover,
            delivered,
        } = given;
        let stored = match (handover, kind) {
            (Handover::Result, Delivery::Opening) => self.db.record_opening(run, agent, delivered),
            (Handover::Result, Delivery::Round) => self.db.record_round(run, agent),
            (Handover::Request, _) => self.db.record_request(Some(run), agent, kind, delivered),
        };
        if stored.is_ok() {
            self.suite.given.remove(&run);
        } else {
            self.suite.given.insert(run, given);
        }
        stored
    }

    /// Whether the Review already has what it was given of the run `run`, only not recorded:
    /// records it, with nothing pasted, opened or decided again.
    fn record_again(&mut self, run: i64) -> bool {
        let Some(given) = self.suite.given.get(&run).copied() else {
            return false;
        };
        let noun = given.handover.noun();
        self.status = Some(match self.record_given(run, given) {
            Ok(()) => format!("O Review já tinha este {noun}: agora a entrega está registrada."),
            Err(err) => format!(
                "O Review já tem este {noun}, mas o registro falhou de novo. {}",
                db_error(err)
            ),
        });
        true
    }

    /// `Action::OpenReview`: the Review of the run `id`, already confirmed, opens with the result,
    /// or the request, in its prompt. When it does not open, the node keeps waiting and says why.
    pub fn open_review(
        &mut self,
        id: i64,
        handover: Handover,
        front: bool,
        launcher: &mut dyn AgentLauncher,
    ) {
        let Some(pending) = self.suite.pending.remove(&id) else {
            return;
        };
        // The dialog the operator has open is never lost for an opening by itself.
        let dialog = self.dialog.take();
        let before = self.agents.len();
        let failure = match self.handover_text(id, handover) {
            Ok(suite) => {
                let request = RenderRequest {
                    checks: Some(suite),
                    ..pending.request.clone()
                };
                match launcher.render(&pending.of.project, &request) {
                    Ok(rendered) => {
                        let of = &pending.of;
                        self.status = None;
                        self.open_agent(
                            &of.project,
                            &of.holder,
                            Opening::Prompt {
                                variant: &of.variant,
                                suggestion: of.suggestion.as_ref(),
                                kind: of.kind,
                                engine: of.engine,
                                log: &rendered.log,
                                checks: Some(ReviewChecks {
                                    run: Some(id),
                                    handover,
                                    delivered: handover.is_in(&rendered.prompt),
                                    front,
                                }),
                            },
                            of.precheck.clone(),
                            launcher,
                        );
                        None
                    }
                    Err(message) => Some(message),
                }
            }
            Err(message) => Some(message),
        };
        let key = pending.of.holder.key.clone();
        if self.agents.len() > before {
            let how = match handover {
                Handover::Result if front => "com o resultado da suíte",
                Handover::Result => "com a suíte aprovada",
                Handover::Request => "com o pedido de rodar a suíte",
            };
            let said = self
                .status
                .take()
                .map_or(String::new(), |s| format!(" {s}"));
            self.status = Some(format!("Review do {key} aberto {how}.{said}"));
        } else {
            let message = failure.unwrap_or_else(|| match self.dialog.take() {
                Some(Dialog::AgentError { message }) => message,
                _ => self.status.take().unwrap_or_default(),
            });
            let line = one_line(&message);
            self.status = Some(format!(
                "O Review do {key} não abriu. No nó da suíte, {} tenta de novo. {line}",
                handover.key()
            ));
            self.suite.pending.insert(
                id,
                PendingReview {
                    error: Some(line),
                    ..pending
                },
            );
        }
        self.dialog = dialog;
        self.refresh_tree();
    }

    /// The message of a new round, with what goes for the run `run`.
    fn round_message(&mut self, run: i64, handover: Handover) -> Result<String, String> {
        let suite = self.handover_text(run, handover)?;
        let ticket = self.check_node(run).map_or(0, |node| node.run.ticket_id);
        Ok(prompt::checks_round_message(
            &suite,
            self.ticket_key(ticket),
        ))
    }

    /// The message of the run `run` to paste in the terminal of the live `agent`, without the
    /// Enter: the loop writes it and calls `round_pasted`.
    fn paste_round(&mut self, run: i64, agent: i64, handover: Handover, front: bool) -> Action {
        match self.round_message(run, handover) {
            Ok(text) => Action::PasteChecks {
                run,
                agent,
                text,
                handover,
                front,
            },
            Err(message) => {
                self.status = Some(one_line(&message));
                Action::None
            }
        }
    }

    /// `Action::PasteChecks` was carried out: `pasted` when the terminal of `agent` took it. The
    /// focus and the selection change only when the operator asked for it now (`front`).
    pub fn round_pasted(
        &mut self,
        run: i64,
        agent: i64,
        handover: Handover,
        pasted: bool,
        front: bool,
    ) {
        let name = self
            .agent(agent)
            .map_or("?", |a| a.name.as_str())
            .to_string();
        if !pasted {
            self.status = Some(format!(
                "O terminal de {name} não aceitou a colagem do {} da suíte. No nó dele, {} \
                 tenta de novo.",
                handover.noun(),
                handover.key()
            ));
            return;
        }
        let what = match handover {
            Handover::Result => "Resultado",
            Handover::Request => "Pedido",
        };
        self.status = Some(format!(
            "{what} da suíte colado no terminal de {name}: confira e aperte Enter."
        ));
        if let Err(err) = self.round_delivered(run, agent, handover) {
            self.append_status(&db_error(err));
        }
        if front {
            self.reveal_and_select(NodeId::Agent(agent));
            self.show(agent);
            self.focus = Focus::Terminal;
        }
        self.refresh_tree();
    }

    /// The message a resume of `agent` carries, taken once.
    pub(super) fn resume_message(&mut self, agent: i64) -> Option<ResumeWith> {
        self.suite
            .resume
            .take()
            .filter(|resume| resume.agent == agent)
    }

    /// No resume carries a message, but the one asked with it (`confirm_resume_checks`).
    pub(super) fn clear_resume_message(&mut self) {
        self.suite.resume = None;
    }

    /// The agent resumed `with` a message of the suite, for the bar.
    pub(super) fn round_resumed(&mut self, with: &ResumeWith) {
        self.append_status(&format!("Ele recebeu o {} da suíte.", with.handover.noun()));
        if let Err(err) = self.round_delivered(with.run, with.agent, with.handover) {
            self.append_status(&db_error(err));
        }
        self.refresh_tree();
    }

    /// The `s` of "Retomar com o resultado da suíte?", or with the request.
    pub(super) fn confirm_resume_checks(
        &mut self,
        run: i64,
        agent: i64,
        handover: Handover,
    ) -> Action {
        let message = match self.round_message(run, handover) {
            Ok(message) => message,
            Err(message) => {
                self.status = Some(one_line(&message));
                return Action::None;
            }
        };
        let action = self.ask_resume_with(agent, ResumeJail::AsConfig);
        if matches!(action, Action::CheckResume { .. }) {
            self.suite.resume = Some(ResumeWith {
                run,
                agent,
                handover,
                message,
            });
        }
        action
    }

    // ---- the flow of opening a Review ----

    /// The form of a new session: of a Review of a ticket in a project with a suite, first
    /// whether to run it.
    pub(super) fn open_form(&mut self, form: Dialog) {
        if let Dialog::StageForm {
            kind: StageType::Review,
            project,
            holder,
            ..
        } = &form
            && let Owner::Ticket(ticket) = holder.owner
            && matches!(self.suite.flow, FlowChecks::Ask)
        {
            let suite = match (self.suite.reader)(project) {
                Ok(suite) => suite,
                Err(message) => return self.agent_failed(&message),
            };
            if !suite.checks.is_empty() {
                if self.select_waiting(ticket) {
                    return;
                }
                self.dialog = Some(Dialog::AskChecks {
                    suite,
                    form: Box::new(form),
                    index: 0,
                });
                return;
            }
        }
        self.dialog = Some(form);
    }

    /// Selects the suite of the ticket `ticket` that runs or waits, when it has one: there is no
    /// second one.
    fn select_waiting(&mut self, ticket: i64) -> bool {
        let Some(run) = self.suite.tree.get(&ticket).and_then(|runs| runs.first()) else {
            return false;
        };
        let run = *run;
        self.reveal_and_select(NodeId::ReviewChecks(run));
        self.status = Some(format!(
            "O ticket {} já tem uma suíte neste nó: siga com ela ou descarte (x).",
            self.ticket_key(ticket)
        ));
        true
    }

    pub(super) fn key_ask_checks(
        &mut self,
        key: KeyEvent,
        form: Box<Dialog>,
        suite: Suite,
        mut index: usize,
    ) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Up | KeyCode::Char('k') => index = 0,
            KeyCode::Down | KeyCode::Char('j') => index = 1,
            KeyCode::Enter => {
                let busy = match form.as_ref() {
                    Dialog::StageForm { holder, .. } if index == 0 => {
                        self.suite_in_project(holder.project_id)
                    }
                    _ => None,
                };
                if busy.is_none() {
                    self.suite.flow = if index == 0 {
                        FlowChecks::Run {
                            suite,
                            request: None,
                        }
                    } else {
                        FlowChecks::ByAgent {
                            run: None,
                            commands: commands_of(&suite),
                            request: None,
                        }
                    };
                    self.dialog = Some(*form);
                    return Action::None;
                }
                self.status = busy;
            }
            _ => {}
        }
        self.dialog = Some(Dialog::AskChecks { form, suite, index });
        Action::None
    }

    /// What the preview of the flow in progress, of an agent of `kind`, shows of the suite.
    pub(super) fn flow_summary(&mut self, kind: StageType) -> Result<Option<ReviewSuite>, String> {
        if kind != StageType::Review {
            return Ok(None);
        }
        match &self.suite.flow {
            FlowChecks::Ask => Ok(None),
            FlowChecks::Run { .. } => Ok(Some(ReviewSuite::Pending)),
            FlowChecks::ByAgent { commands, .. } => Ok(Some(ReviewSuite::ByAgent {
                commands: commands.clone(),
            })),
            FlowChecks::Attached { run, .. } => {
                let run = *run;
                self.checks_summary(run)
                    .map(|summary| Some(ReviewSuite::Result(summary)))
            }
        }
    }

    /// Keeps the request of the preview: with the suite, the prompt is built again after it; with
    /// a result, or the commands for the agent, when they are no longer the ones it showed.
    pub(super) fn keep_request(&mut self, shown: &RenderRequest) {
        match &mut self.suite.flow {
            FlowChecks::Run { request, .. }
            | FlowChecks::ByAgent { request, .. }
            | FlowChecks::Attached { request, .. } => {
                *request = Some(Box::new(shown.clone()));
            }
            FlowChecks::Ask => {}
        }
    }

    /// The request to build again the preview on the screen, whose result changed.
    pub(super) fn preview_again(&self) -> Option<RenderRequest> {
        match &self.suite.flow {
            FlowChecks::Attached { request, .. } | FlowChecks::ByAgent { request, .. } => {
                request.as_deref().cloned()
            }
            FlowChecks::Ask | FlowChecks::Run { .. } => None,
        }
    }

    /// Whether what the flow in progress, of an agent of `kind` in `project`, has of the suite is
    /// no longer what its preview showed (the code or the commands changed): the operator sees it
    /// before anything opens.
    pub(super) fn preview_outdated(
        &mut self,
        kind: StageType,
        project: &Path,
    ) -> Result<bool, String> {
        if kind != StageType::Review {
            return Ok(false);
        }
        let shown = match &self.suite.flow {
            FlowChecks::Attached {
                request: Some(request),
                ..
            } => request.checks.clone(),
            FlowChecks::ByAgent { .. } => {
                let now = self.commands_now(project)?;
                let FlowChecks::ByAgent { commands, .. } = &mut self.suite.flow else {
                    return Ok(false);
                };
                let changed = *commands != now;
                *commands = now;
                return Ok(changed);
            }
            FlowChecks::Attached { request: None, .. }
            | FlowChecks::Ask
            | FlowChecks::Run { .. } => return Ok(false),
        };
        Ok(self.flow_summary(kind)? != shown)
    }

    /// The suite of the flow confirmed on the preview of an agent of `kind`.
    pub(super) fn take_flow(&mut self, kind: StageType) -> FlowChecks {
        let flow = std::mem::take(&mut self.suite.flow);
        if kind == StageType::Review {
            flow
        } else {
            FlowChecks::Ask
        }
    }

    /// The Review confirmed on the preview waits for its suite, which starts now.
    pub(super) fn open_after_checks(&mut self, of: FormOf, suite: &Suite, request: RenderRequest) {
        match self.start_checks(&of.holder, None, Purpose::Opening, Some(suite)) {
            Ok(run) => {
                self.suite.pending.insert(
                    run,
                    PendingReview {
                        of,
                        request,
                        error: None,
                    },
                );
                self.select_new_run(run);
            }
            Err(message) => self.agent_failed(&message),
        }
    }

    /// Selects the node of the run `run`, just started.
    fn select_new_run(&mut self, run: i64) {
        self.refresh_tree();
        self.reveal_and_select(NodeId::ReviewChecks(run));
        self.relayout();
    }

    // ---- the keys of the nodes ----

    /// `s` on a ticket: a new round of its last Review agent, or a suite of its own.
    pub(super) fn run_checks_key(&mut self, ticket: &Ticket) {
        let review = match self.db.list_ticket_agents(ticket.id) {
            Ok(agents) => agents
                .into_iter()
                .filter(|a| is_review(a) && a.state != AgentState::Archived.key())
                .max_by_key(|agent| agent.id),
            Err(err) => {
                self.status = Some(db_error(err));
                return;
            }
        };
        if let Some(agent) = review {
            self.reveal_and_select(NodeId::Agent(agent.id));
            self.refresh_tree();
            if self.agent_checks(agent.id).is_none() {
                self.new_round_key(agent.id);
            }
            return;
        }
        if self.select_waiting(ticket.id) {
            return;
        }
        self.start_on(&ticket.into(), None);
    }

    /// `s` on an agent: a new round, only of a Review of a ticket. Whether it started.
    pub(super) fn new_round_key(&mut self, id: i64) -> bool {
        let Some(agent) = self.agent_record(id).cloned() else {
            return false;
        };
        if !is_review(&agent) {
            self.status = Some("A nova rodada com a suíte é só para agentes de Review.".into());
            return false;
        }
        // Its terminal is in the other nick: the result would have nowhere to go.
        if agent.state == AgentState::Active.key() && self.agent(id).is_none() {
            self.status = Some(agents::elsewhere_message(&agent));
            return false;
        }
        self.holder_of_agent(&agent)
            .is_some_and(|holder| self.start_on(&holder, Some(id)))
    }

    /// Whether the suite started.
    fn start_on(&mut self, holder: &Holder, agent: Option<i64>) -> bool {
        if let Some(refusal) = self.agent_refusal(holder) {
            self.status = Some(refusal);
            return false;
        }
        let purpose = match agent {
            Some(_) => Purpose::Round,
            None => Purpose::Standalone,
        };
        match self.start_checks(holder, agent, purpose, None) {
            Ok(run) => {
                if agent.is_none() {
                    self.select_new_run(run);
                }
                true
            }
            Err(message) => {
                self.status = Some(one_line(&message));
                false
            }
        }
    }

    /// `g` on a result that waits: the Review gets it. A Review confirmed before the suite opens;
    /// without one (the nick was closed, or `s` on the ticket), the flow of a Review starts with
    /// the result; a round goes to its agent.
    pub(super) fn follow_review_key(&mut self) -> Action {
        self.hand_over(Handover::Result)
    }

    /// Whether the suite of the selected node, or of its round, passed.
    pub fn selected_suite_passed(&self) -> bool {
        self.selected_run()
            .and_then(|run| self.check_node(run))
            .is_some_and(|node| node.run.outcome == RunOutcome::Passed)
    }

    /// `a` on a suite that did not pass (NS-109): the Review goes on, asked to run it itself.
    pub(super) fn agent_runs_checks_key(&mut self) -> Action {
        if self.selected_suite_passed() {
            self.status = Some("A suíte passou: g segue para o Review com o resultado.".into());
            return Action::None;
        }
        self.hand_over(Handover::Request)
    }

    /// Gives the selected run to its Review: its result, or the request to run the suite.
    fn hand_over(&mut self, handover: Handover) -> Action {
        let Some(node) = self.selected_run().and_then(|run| self.check_node(run)) else {
            return Action::None;
        };
        let run = node.run.id;
        let (ticket, agent) = (node.run.ticket_id, node.run.agent_id);
        if self.record_again(run) {
            return Action::None;
        }
        if let Some(agent) = agent {
            if self.agent(agent).is_some() {
                return self.paste_round(run, agent, handover, true);
            }
            if let Some(record) = self.agent_record(agent) {
                self.dialog = Some(Dialog::ConfirmResumeChecks {
                    run,
                    agent,
                    handover,
                    name: record.name.clone(),
                });
            }
            return Action::None;
        }
        // The answers of the form have the ID of the ticket: with another one, they are asked
        // again.
        let same = self
            .suite
            .pending
            .get(&run)
            .is_some_and(|pending| pending.of.holder.key == self.ticket_key(ticket));
        if same {
            return Action::OpenReview {
                run,
                handover,
                front: true,
            };
        }
        let flow = match handover {
            Handover::Result => FlowChecks::Attached { run, request: None },
            Handover::Request => match self.ticket_commands_now(ticket) {
                Ok(commands) => FlowChecks::ByAgent {
                    run: Some(run),
                    commands,
                    request: None,
                },
                Err(message) => {
                    self.status = Some(one_line(&message));
                    return Action::None;
                }
            },
        };
        self.suite.pending.remove(&run);
        let action = self.choose_stage(self.ticket(ticket).map(Holder::from));
        if matches!(action, Action::CheckAgent { .. }) {
            self.suite.flow = flow;
        }
        action
    }

    /// `b` on a result that waits: it goes back to the developer. Only recorded; the stage of
    /// the ticket does not change.
    pub(super) fn back_to_development_key(&mut self) {
        let Some(node) = self.selected_run().and_then(|run| self.check_node(run)) else {
            return;
        };
        let (run, agent, ticket) = (node.run.id, node.run.agent_id, node.run.ticket_id);
        if self.record_again(run) {
            return;
        }
        if let Err(err) = self.db.decide_check_run(run, Decision::Development) {
            self.status = Some(db_error(err));
            return;
        }
        self.suite.pending.remove(&run);
        let key = self.ticket_key(ticket).to_string();
        let what = match agent {
            None => format!("Review do {key} não aberto"),
            Some(_) => format!("O Review do {key} não recebeu o resultado"),
        };
        self.status = Some(format!(
            "{what}: a suíte foi devolvida ao Dev. Logs em {}.",
            docs::check_logs_text(&key)
        ));
        if agent.is_none() {
            self.select(NodeId::Ticket(ticket));
        }
    }

    /// `r` on an interrupted suite: only the suite starts again, in the place of the old one; the
    /// one of a round, for the same agent.
    pub(super) fn restart_checks_key(&mut self) {
        let Some(node) = self.selected_run().and_then(|run| self.check_node(run)) else {
            return;
        };
        let (old, ticket, agent) = (node.run.id, node.run.ticket_id, node.run.agent_id);
        if let Some(agent) = agent {
            if self.new_round_key(agent)
                && let Err(err) = self.db.cancel_check_run(old)
            {
                self.append_status(&db_error(err));
            }
            return;
        }
        let Some(holder) = self.ticket(ticket).map(Holder::from) else {
            return;
        };
        if self.start_on(&holder, None)
            && let Err(message) = self.delete_run(old, &holder.key, holder.project_id)
        {
            self.append_status(&message);
        }
    }

    /// `x` on a suite: asks before cancelling or discarding it.
    pub(super) fn drop_checks_key(&mut self) {
        if let Some(node) = self.selected_run().and_then(|run| self.check_node(run)) {
            self.dialog = Some(Dialog::ConfirmDropChecks {
                run: node.run.id,
                key: self.ticket_key(node.run.ticket_id).to_string(),
                running: self.live_check(node.run.id).is_some(),
                round: node.run.agent_id.is_some(),
            });
        }
    }

    /// The `s` of the confirmation: a running one is stopped, and dropped when it ends.
    pub(super) fn confirm_drop_checks(&mut self, id: i64) {
        let Some(live) = self.live_mut(id) else {
            return self.drop_checks(id);
        };
        live.dropped = true;
        live.cancel.store(true, Ordering::SeqCst);
        self.status = Some("Cancelando a suíte.".into());
    }

    /// Drops the run `id`, which no Review got: before the agent, the run, its results and its
    /// logs are deleted; a round stays as cancelled, and its agent is not touched.
    fn drop_checks(&mut self, id: i64) {
        if self.record_again(id) {
            return;
        }
        let run = match self.db.check_run(id) {
            Ok(Some(run)) if run.decision.is_none() => run,
            Ok(_) => {
                self.status =
                    Some("O resultado desta suíte já foi usado. Nada foi cancelado.".into());
                return;
            }
            Err(err) => {
                self.status = Some(db_error(err));
                return;
            }
        };
        let Some(ticket) = self.ticket(run.ticket_id) else {
            return;
        };
        let (key, project, ticket) = (ticket.key.clone(), ticket.project_id, ticket.id);
        let dropped = match run.agent_id {
            Some(_) => self
                .db
                .cancel_check_run(id)
                .map(|()| format!("Suíte do {key} cancelada. O agente continua como estava."))
                .map_err(db_error),
            None => self
                .delete_run(id, &key, project)
                .map(|()| format!("Suíte do {key} cancelada. Nada foi aberto.")),
        };
        if self.selected == NodeId::ReviewChecks(id) && dropped.is_ok() {
            self.select(NodeId::Ticket(ticket));
        }
        self.status = Some(dropped.unwrap_or_else(|message| message));
    }

    /// Deletes the run `id` of the ticket `key`, with its results and its logs.
    fn delete_run(&mut self, id: i64, key: &str, project: i64) -> Result<(), String> {
        self.db.delete_check_run(id).map_err(db_error)?;
        self.suite.pending.remove(&id);
        match self.project_row(project) {
            Some(row) => docs::remove_check_logs(&row.project.path, key, id),
            None => Ok(()),
        }
    }
}

/// `message` in one line, for the bar.
fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `agent` is a Review of a ticket.
fn is_review(agent: &Agent) -> bool {
    agent.stage == agents::Stage::Review.key() && matches!(agent.owner, Owner::Ticket(_))
}
