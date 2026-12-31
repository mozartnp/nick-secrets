//! What goes back to the Development on the TUI (NS-108, docs/regras/devolucao.md): the `b` of a
//! ticket, of a Review and of a suite that waits, its dialogs and the three ways out — pasted in
//! the terminal of the live agent, first message of a stopped one resumed, or in the prompt of a
//! new one. A delivery is stored only when it happened, and nothing here changes the stage of the
//! ticket. The rule of what waits is in giveback.rs.

use super::suite::{Carries, ResumeWith, db_error, is_review, one_line};
use super::*;
use crate::checks::Run;
use crate::db::NewDelivery;
use crate::giveback::{self, Delivery, Input, Pending, Received, Refusal, Round};
use crate::{prompt, usage};

/// The selected index survives the stale-round question at either step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleChoice {
    BeforeDialog(usize),
    BeforeDelivery(usize),
}

/// Where the message can go: a local terminal, a resumed session or neither.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipientState {
    Live,
    Stopped,
    /// The refusal shown when another nick holds the agent.
    Elsewhere(String),
}

/// A non-archived Development and what it has yet to receive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub id: i64,
    pub name: String,
    pub engine: Engine,
    pub opened_at: String,
    pub state: RecipientState,
    pub context: Option<i64>,
    pub pending: Result<Pending, Refusal>,
}

impl Recipient {
    pub fn can_receive(&self) -> bool {
        !matches!(self.state, RecipientState::Elsewhere(_)) && self.pending.is_ok()
    }

    fn refusal(&self, key: &str) -> Option<String> {
        if let RecipientState::Elsewhere(message) = &self.state {
            return Some(message.clone());
        }
        self.pending
            .as_ref()
            .err()
            .map(|reason| refusal_text(*reason, key, Some(&self.name)))
    }

    pub fn is_big(&self, limit: i64) -> bool {
        limit > 0 && self.context.is_some_and(|tokens| tokens > limit)
    }
}

/// The options and results shown together, rechecked before delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GiveBack {
    pub ticket: i64,
    pub key: String,
    /// Newest first, by descending agent ID.
    pub agents: Vec<Recipient>,
    /// Among the listed agents, the one with the highest delivery ID, including openings.
    pub last_receiver: Option<i64>,
    /// All that is valid now, for a new agent, which received nothing.
    pub fresh: Pending,
    /// The state of the suite: `falhou, 1 de 3`.
    pub suite: Option<String>,
    /// The size a context is big above (0: none is), and whether the config has an invalid one.
    pub limit: i64,
    pub invalid_limit: bool,
}

impl GiveBack {
    /// The option after the last agent opens a new Development.
    pub fn opens_new(&self, index: usize) -> bool {
        index == self.agents.len()
    }

    pub fn selected(&self, index: usize) -> Option<&Recipient> {
        self.agents.get(index)
    }

    /// Only what the selection can receive, or `None` if delivery is blocked.
    pub fn content(&self, index: usize) -> Option<&Pending> {
        if self.opens_new(index) {
            return Some(&self.fresh);
        }
        self.selected(index)
            .filter(|agent| agent.can_receive())?
            .pending
            .as_ref()
            .ok()
    }

    fn base(&self) -> usize {
        self.agents
            .iter()
            .position(|a| Some(a.id) == self.last_receiver)
            .unwrap_or(0)
    }

    fn suggestion(&self) -> usize {
        let base = self.base();
        if self.selected(base).is_some_and(|a| a.is_big(self.limit)) {
            self.agents.len()
        } else {
            base
        }
    }

    /// Keep the new option or match by agent ID. Only a missing agent needs a new suggestion.
    fn keep_choice(&self, shown: &Self, index: usize) -> usize {
        match shown.selected(index) {
            None => self.agents.len(),
            Some(old) => self
                .agents
                .iter()
                .position(|a| a.id == old.id)
                .unwrap_or_else(|| self.suggestion()),
        }
    }

    fn all_take_stale(&self) -> bool {
        self.fresh.stale_review
            && self
                .agents
                .iter()
                .filter(|a| a.can_receive())
                .all(|a| a.pending.as_ref().is_ok_and(|p| p.stale_review))
    }

    /// Context growth matters only when it crosses the limit.
    fn asks_the_same(&self, now: &Self) -> bool {
        let normalized = |view: &Self| {
            let mut view = view.clone();
            for agent in &mut view.agents {
                agent.context = agent.is_big(view.limit).then_some(view.limit);
            }
            view
        };
        normalized(self) == normalized(now)
    }
}

/// What the ticket has now, each source read once: every receiver and the text of the message come
/// from the same version of the `review.md`.
struct Source {
    review: Option<docs::ReviewSummary>,
    defects: Vec<docs::Defect>,
    /// The last conclusive run.
    run: Option<Run>,
    /// When a Review was last asked for.
    requested_at: Option<String>,
}

impl Source {
    /// What waits for an agent that has `received`.
    fn pending(&self, received: &Received) -> Result<Pending, Refusal> {
        giveback::pending(&Input {
            review: self.review.as_ref(),
            run: self.run.as_ref(),
            received,
            requested_at: self.requested_at.as_deref(),
        })
    }
}

/// A message on its way to `agent`, stored when it gets there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handed {
    agent: i64,
    name: String,
    kind: Delivery,
    run: Option<i64>,
    review: Option<Round>,
    context: Option<i64>,
    /// What the capture of the reviewed code said, for the bar.
    snapshot: Option<String>,
}

impl Handed {
    pub fn agent(&self) -> i64 {
        self.agent
    }
}

/// The message for the new Development of the flow in progress.
struct Fresh {
    ticket: i64,
    pending: Pending,
    body: String,
    /// The request of the preview, to build it again when the message changes.
    request: Option<Box<RenderRequest>>,
}

/// The state of the way back in the App.
#[derive(Default)]
pub(super) struct State {
    /// Dropped by every new flow and by every one given up (`drop_give_back`): an agent opened
    /// afterwards never gets it.
    fresh: Option<Fresh>,
    /// What the agent confirmed on the preview gets, taken by its opening.
    opening: Option<(i64, Pending)>,
    /// The messages given whose record the database refused: only the record is tried again.
    unrecorded: Vec<Handed>,
}

fn refusal_text(refusal: Refusal, key: &str, agent: Option<&str>) -> String {
    match (refusal, agent) {
        (Refusal::Approved, _) => {
            format!("O Review aprovou a última rodada do {key}: não há o que devolver.")
        }
        (Refusal::AlreadyDelivered, Some(name)) => {
            format!("O agente {name} já recebeu o último resultado do {key}.")
        }
        (Refusal::Unreadable, _) => {
            format!("Não consegui ler as rodadas de {}.", docs::review_path(key))
        }
        // Without an agent nothing was received.
        (Refusal::Nothing, _) | (Refusal::AlreadyDelivered, None) => {
            format!("O {key} não tem suíte com falha nem Review reprovado para devolver.")
        }
    }
}

impl App {
    // ---- the key and the dialogs ----

    /// `b`: what the ticket has to give back, and to whom. Nothing is stored until the delivery.
    pub(super) fn back_to_development_key(&mut self) {
        let ticket = match self.selected {
            NodeId::Ticket(ticket) => Some(ticket),
            NodeId::ReviewChecks(run) => self.check_node(run).map(|node| node.run.ticket_id),
            NodeId::Agent(id) => match self.agent_record(id) {
                Some(agent) if is_review(agent) => match agent.owner {
                    Owner::Ticket(ticket) => Some(ticket),
                    Owner::Epic(_) => None,
                },
                _ => {
                    self.status =
                        Some("Devolver ao Dev é no ticket ou no agente de Review.".into());
                    return;
                }
            },
            NodeId::Module(_) | NodeId::Project(_) | NodeId::Epic(_) => None,
        };
        let Some(ticket) = ticket else {
            return;
        };
        if let Some(run) = self.selected_run()
            && self.record_again(run)
        {
            return;
        }
        if self.record_given_back_again() {
            return;
        }
        self.status = None;
        match self.give_back_of(ticket) {
            Ok((view, _)) => self.ask_give_back(view, None),
            Err(message) => self.status = Some(one_line(&message)),
        }
    }

    fn ask_give_back(&mut self, view: GiveBack, choice: Option<usize>) {
        let index = choice.unwrap_or_else(|| view.suggestion());
        let view = Box::new(view);
        self.dialog = Some(if view.all_take_stale() {
            Dialog::ConfirmStaleGiveBack {
                view,
                choice: StaleChoice::BeforeDialog(index),
            }
        } else {
            Dialog::GiveBack { view, index }
        });
    }

    pub(super) fn key_stale_give_back(
        &mut self,
        key: KeyEvent,
        view: Box<GiveBack>,
        choice: StaleChoice,
    ) -> Action {
        if !is_yes(key) {
            return Action::None;
        }
        match choice {
            StaleChoice::BeforeDelivery(index) => self.confirm_give_back(&view, index, true),
            StaleChoice::BeforeDialog(index) => {
                self.dialog = Some(Dialog::GiveBack { view, index });
                Action::None
            }
        }
    }

    pub(super) fn key_give_back(
        &mut self,
        key: KeyEvent,
        view: Box<GiveBack>,
        index: usize,
    ) -> Action {
        let last = view.agents.len();
        let next = match key.code {
            KeyCode::Esc => {
                self.status = None;
                return Action::None;
            }
            KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (index + 1).min(last),
            KeyCode::Enter => return self.confirm_give_back(&view, index, false),
            _ => index,
        };
        if next != index {
            self.status = None;
        }
        self.dialog = Some(Dialog::GiveBack { view, index: next });
        Action::None
    }

    /// The Enter of the dialog: what waits is read again, and goes only when it is what the
    /// operator saw. If only some recipients take a stale round, ask at delivery time.
    fn confirm_give_back(
        &mut self,
        shown: &GiveBack,
        index: usize,
        stale_accepted: bool,
    ) -> Action {
        let (view, source) = match self.give_back_of(shown.ticket) {
            Ok(read) => read,
            Err(message) => {
                self.status = Some(one_line(&message));
                return Action::None;
            }
        };
        if !shown.asks_the_same(&view) {
            let choice = view.keep_choice(shown, index);
            self.ask_give_back(view, Some(choice));
            self.status =
                Some("O que havia para devolver mudou: confira de novo antes de seguir.".into());
            return Action::None;
        }
        self.status = None;
        if let Some(message) = view.selected(index).and_then(|a| a.refusal(&view.key)) {
            self.status = Some(one_line(&message));
            self.dialog = Some(Dialog::GiveBack {
                view: Box::new(view),
                index,
            });
            return Action::None;
        }
        if !stale_accepted
            && !view.all_take_stale()
            && view.content(index).is_some_and(|p| p.stale_review)
        {
            self.dialog = Some(Dialog::ConfirmStaleGiveBack {
                view: Box::new(view),
                choice: StaleChoice::BeforeDelivery(index),
            });
            return Action::None;
        }
        let given = match view.selected(index) {
            Some(agent) => self.give_to(&view, &source, agent),
            None => self.give_to_a_new_one(&view, &source),
        };
        given.unwrap_or_else(|message| {
            self.status = Some(one_line(&message));
            Action::None
        })
    }

    // ---- what waits ----

    /// The ticket `id`, read now, with its holder and the folder of its project. `Err`: why
    /// nothing goes back.
    fn give_back_ticket(&self, id: i64) -> Result<(Ticket, Holder, PathBuf), String> {
        let gone = || "Este ticket não está mais no nick.".to_string();
        let ticket = self.db.get_ticket(id).map_err(db_error)?.ok_or_else(gone)?;
        let holder = Holder::from(&ticket);
        if let Some(refusal) = self.agent_refusal(&holder) {
            return Err(refusal);
        }
        let project = self.project_of_holder(&holder).ok_or_else(gone)?;
        let path = project.path.clone();
        Ok((ticket, holder, path))
    }

    /// What `ticket` has now, in the folder `project`.
    fn give_back_source(&self, ticket: &Ticket, project: &Path) -> Result<Source, String> {
        use std::io::ErrorKind::{InvalidInput, NotFound};
        let (review, defects) = match docs::read_review_report(project, &ticket.key) {
            Ok((review, Some(defects))) => (Some(review), defects),
            // Too big: no list to give, but an approval still closes what came before it.
            Ok((review, None)) if is_approved(&review) => (Some(review), Vec::new()),
            // No file, or no ID of a folder: no review.
            Err(err) if matches!(err.kind(), NotFound | InvalidInput) => (None, Vec::new()),
            // The dialog says that it can't be read, and it does not go.
            Ok((_, None)) | Err(_) => (Some(docs::ReviewSummary::Unreadable), Vec::new()),
        };
        let run = self
            .db
            .last_conclusive_check_run(ticket.id)
            .map_err(db_error)?;
        let requested_at = self.db.last_review_request(ticket.id).map_err(db_error)?;
        Ok(Source {
            review,
            defects,
            run,
            requested_at,
        })
    }

    fn recipient_state(&self, agent: &Agent) -> RecipientState {
        if self.agent(agent.id).is_some() {
            RecipientState::Live
        } else if agent.state == AgentState::Active.key()
            && self
                .agents_dir
                .as_deref()
                .is_some_and(|dir| agents::held_elsewhere(dir, &agent.session_id))
        {
            RecipientState::Elsewhere(agents::elsewhere_message(agent))
        } else {
            RecipientState::Stopped
        }
    }

    fn developments(&self, id: i64) -> Result<Vec<(Agent, RecipientState)>, String> {
        let mut developers: Vec<_> = self
            .db
            .list_ticket_agents(id)
            .map_err(db_error)?
            .into_iter()
            .filter(|agent| {
                agent.stage == agents::Stage::Development.key()
                    && agent.state != AgentState::Archived.key()
            })
            .map(|agent| {
                let state = self.recipient_state(&agent);
                (agent, state)
            })
            .collect();
        developers.sort_by_key(|(a, _)| std::cmp::Reverse(a.id));
        if let Some((_, RecipientState::Elsewhere(message))) = developers.first()
            && developers
                .iter()
                .all(|(_, state)| matches!(state, RecipientState::Elsewhere(_)))
        {
            return Err(message.clone());
        }
        Ok(developers)
    }

    /// The way back of the ticket `id`, as it is now, and what it was read from. `Err`: why there
    /// is none.
    fn give_back_of(&self, id: i64) -> Result<(GiveBack, Source), String> {
        let (ticket, _, project) = self.give_back_ticket(id)?;
        if let Some(refusal) = self.suite_refusal(None, Some(id)) {
            return Err(refusal);
        }
        let developers = self.developments(id)?;
        let source = self.give_back_source(&ticket, &project)?;
        let empty = Received::default();
        let fresh = source
            .pending(&empty)
            .map_err(|reason| refusal_text(reason, &ticket.key, None))?;
        let receipts = self
            .db
            .development_received_by_agent(id)
            .map_err(db_error)?;
        let contexts = self.db.agent_contexts(id).map_err(db_error)?;
        let last_receiver = developers
            .iter()
            .filter_map(|(a, _)| receipts.get(&a.id).map(|(_, delivery)| (*delivery, a.id)))
            .max()
            .map(|(_, id)| id);
        let agents = developers
            .into_iter()
            .map(|(agent, state)| Recipient {
                id: agent.id,
                engine: agent.engine(),
                name: agent.name,
                opened_at: agent.opened_at,
                state,
                context: contexts.get(&agent.id).copied(),
                pending: source.pending(
                    receipts
                        .get(&agent.id)
                        .map_or(&empty, |(received, _)| received),
                ),
            })
            .collect();
        let suite = fresh.run.map(|run| self.suite_state(run)).transpose()?;
        let (limit, invalid_limit) = usage::project_context_limit(&project);
        let view = GiveBack {
            ticket: id,
            key: ticket.key,
            agents,
            last_receiver,
            fresh,
            suite,
            limit,
            invalid_limit,
        };
        if !view.agents.iter().any(Recipient::can_receive)
            && let Some(reason) = view
                .selected(view.base())
                .and_then(|a| a.refusal(&view.key))
        {
            return Err(reason);
        }
        Ok((view, source))
    }

    /// `falhou, 1 de 3`: the state of the run `run` and how many of its commands did not pass.
    fn suite_state(&self, run: i64) -> Result<String, String> {
        let outcome = self
            .db
            .check_run(run)
            .map_err(db_error)?
            .map_or(RunOutcome::Error, |run| run.outcome);
        let results = self.db.check_results(run).map_err(db_error)?;
        let failed = results
            .iter()
            .filter(|result| result.outcome != crate::checks::CheckOutcome::Passed)
            .count();
        Ok(format!(
            "{}, {failed} de {}",
            crate::checks::state_label(outcome, false),
            results.len()
        ))
    }

    /// The text of `pending`, which comes from `source`: the same in every way out.
    fn give_back_body(
        &mut self,
        key: &str,
        source: &Source,
        pending: &Pending,
    ) -> Result<String, String> {
        let suite = match pending.run {
            Some(run) => Some(self.checks_summary(run)?),
            None => None,
        };
        let review = pending
            .review
            .as_ref()
            .map(|round| (round, &source.defects[..]));
        Ok(prompt::giveback_body(key, review, suite.as_deref()))
    }

    // ---- to the agent that exists ----

    fn give_to(
        &mut self,
        view: &GiveBack,
        source: &Source,
        agent: &Recipient,
    ) -> Result<Action, String> {
        let (_, holder, project) = self.give_back_ticket(view.ticket)?;
        let pending = agent
            .pending
            .as_ref()
            .map_err(|reason| refusal_text(*reason, &view.key, Some(&agent.name)))?;
        let body = self.give_back_body(&view.key, source, pending)?;
        let text = prompt::giveback_message(&view.key, &body);
        let mut handed = Handed {
            agent: agent.id,
            name: agent.name.clone(),
            kind: Delivery::Pasted,
            run: pending.run,
            review: pending.review.clone(),
            context: agent.context,
            snapshot: None,
        };
        if agent.state == RecipientState::Live {
            handed.snapshot = self.snapshot_before_development(&project, &holder);
            return Ok(Action::PasteGiveBack { handed, text });
        }
        let action = self.ask_resume_with(agent.id, ResumeJail::AsConfig);
        if matches!(action, Action::CheckResume { .. }) {
            handed.kind = Delivery::Resumed;
            handed.snapshot = self.snapshot_before_development(&project, &holder);
            // Said already here: the resume may still be refused.
            self.put_first(handed.snapshot.clone());
            self.resume_carrying(ResumeWith {
                agent: agent.id,
                message: text,
                carries: Carries::GiveBack(handed),
            });
        }
        Ok(action)
    }

    /// `Action::PasteGiveBack` was carried out: `pasted` when the terminal took the message, which
    /// waits there for the Enter of the operator.
    pub fn give_back_pasted(&mut self, handed: Handed, pasted: bool) {
        let snapshot = handed.snapshot.clone();
        let name = handed.name.clone();
        if pasted {
            let agent = handed.agent;
            self.status = Some(format!(
                "Devolução colada no terminal de {name}: confira e aperte Enter."
            ));
            self.record_given_back(handed);
            self.go_to_terminal(agent);
            self.refresh_tree();
        } else {
            self.status = Some(format!(
                "O terminal de {name} não aceitou a colagem. Nada foi devolvido: b tenta de novo."
            ));
        }
        self.put_first(snapshot);
    }

    /// The agent resumed with the message `handed`.
    pub(super) fn give_back_resumed(&mut self, handed: &Handed) {
        self.append_status("Ele recebeu a devolução.");
        self.record_given_back(handed.clone());
        self.put_first(handed.snapshot.clone());
        self.refresh_tree();
    }

    // ---- to a new agent ----

    /// The flow of a new Development, as `g` opens it, with the message in its prompt.
    fn give_to_a_new_one(&mut self, view: &GiveBack, source: &Source) -> Result<Action, String> {
        let (_, holder, _) = self.give_back_ticket(view.ticket)?;
        let body = self.give_back_body(&view.key, source, &view.fresh)?;
        let action = self.choose_stage(Some(holder));
        if matches!(action, Action::CheckAgent { .. }) {
            self.giveback.fresh = Some(Fresh {
                ticket: view.ticket,
                pending: view.fresh.clone(),
                body,
                request: None,
            });
        }
        Ok(action)
    }

    /// The message of the flow in progress is given up.
    pub(super) fn drop_give_back(&mut self) {
        self.giveback.fresh = None;
    }

    /// Whether the flow in progress takes a message to a new Development.
    pub(super) fn has_give_back_flow(&self) -> bool {
        self.giveback.fresh.is_some()
    }

    /// The message of the flow in progress, of an agent of `kind`.
    pub(super) fn flow_give_back(&self, kind: StageType) -> Option<String> {
        let fresh = self.giveback.fresh.as_ref()?;
        (kind == StageType::Development).then(|| fresh.body.clone())
    }

    /// The preview is on the screen: its request is kept, to build it again, and a template
    /// without the variable is told before the confirmation.
    pub(super) fn give_back_previewed(&mut self, request: RenderRequest, prompt: &str) {
        let Some(fresh) = &mut self.giveback.fresh else {
            return;
        };
        fresh.request = Some(Box::new(request));
        if !prompt::has_giveback_block(prompt, &fresh.body) {
            self.append_status(&format!(
                "Atenção: o template desta variante não tem ${{{}}}, e a devolução não vai para o \
                 agente.",
                prompt::Variable::GivebackBlockDev.name()
            ));
        }
    }

    /// The request to build again the preview on the screen, whose message changed.
    pub(super) fn give_back_preview_again(&self) -> Option<RenderRequest> {
        self.giveback.fresh.as_ref()?.request.as_deref().cloned()
    }

    /// Why the preview must be confirmed again, for the bar: its message is no longer the one it
    /// showed, or its round went out of date meanwhile. `Err`: there is nothing to give back any
    /// more.
    pub(super) fn give_back_outdated(&mut self, kind: StageType) -> Result<Option<String>, String> {
        let (StageType::Development, Some(fresh)) = (kind, &self.giveback.fresh) else {
            return Ok(None);
        };
        let (shown, known) = (fresh.body.clone(), fresh.pending.clone());
        let (ticket, _, project) = self.give_back_ticket(fresh.ticket)?;
        let source = self.give_back_source(&ticket, &project)?;
        let pending = source
            .pending(&Received::default())
            .map_err(|refusal| refusal_text(refusal, &ticket.key, None))?;
        let body = self.give_back_body(&ticket.key, &source, &pending)?;
        // Accepted before only for the same round.
        let accepted = known.stale_review && known.review == pending.review;
        let message = match &pending.review {
            Some(round) if pending.stale_review && !accepted => Some(format!(
                "Há um pedido ao Review mais novo que a rodada {}: ela pode estar desatualizada. \
                 Confirme de novo para devolver assim mesmo.",
                round.number
            )),
            _ if body != shown => Some(
                "O que a prévia mostrava da devolução mudou: confira de novo e confirme.".into(),
            ),
            _ => None,
        };
        if let Some(fresh) = &mut self.giveback.fresh {
            fresh.pending = pending;
            fresh.body = body;
        }
        Ok(message)
    }

    /// The preview, with `prompt`, was confirmed: the agent about to open gets the message, when
    /// the prompt has it.
    pub(super) fn confirm_give_back_flow(&mut self, prompt: &str) {
        self.giveback.opening = self
            .giveback
            .fresh
            .take()
            .filter(|fresh| prompt::has_giveback_block(prompt, &fresh.body))
            .map(|fresh| (fresh.ticket, fresh.pending));
    }

    /// What the agent about to open gets, taken once: `None` for any other one.
    pub(super) fn take_give_back_opening(
        &mut self,
        owner: Owner,
        stage: agents::Stage,
    ) -> Option<Pending> {
        let (ticket, pending) = self.giveback.opening.take()?;
        (owner == Owner::Ticket(ticket) && stage == agents::Stage::Development).then_some(pending)
    }

    /// The new Development `agent` started with `pending` in its prompt.
    pub(super) fn give_back_opened(&mut self, agent: i64, name: &str, pending: Pending) {
        self.append_status("A devolução foi no prompt dele.");
        self.record_given_back(Handed {
            agent,
            name: name.to_string(),
            kind: Delivery::Opening,
            run: pending.run,
            review: pending.review,
            context: None,
            snapshot: None,
        });
    }

    // ---- the record ----

    /// Stores what the agent got; one not stored is kept to try again.
    fn record_given_back(&mut self, handed: Handed) {
        let stored = self.db.insert_development_delivery(&NewDelivery {
            agent: handed.agent,
            kind: handed.kind,
            run: handed.run,
            review: handed.review.as_ref(),
            context: handed.context,
        });
        match stored {
            Ok(()) => {
                if let Some(run) = handed.run {
                    self.forget_pending_review(run);
                }
            }
            Err(err) => {
                self.append_status(&format!(
                    "O registro da devolução falhou: b tenta gravar de novo. {}",
                    db_error(err)
                ));
                self.giveback.unrecorded.push(handed);
            }
        }
    }

    /// Whether some agent already has a message that is only not recorded: records it, with
    /// nothing given again.
    fn record_given_back_again(&mut self) -> bool {
        let mut unrecorded = std::mem::take(&mut self.giveback.unrecorded);
        // The record of an agent deleted meanwhile has no place any more.
        unrecorded.retain(|handed| !matches!(self.db.get_agent(handed.agent), Ok(None)));
        let Some(name) = unrecorded.first().map(|handed| handed.name.clone()) else {
            return false;
        };
        self.status = None;
        for handed in unrecorded {
            self.record_given_back(handed);
        }
        if self.giveback.unrecorded.is_empty() {
            self.status = Some(format!(
                "O agente {name} já tinha a devolução: agora a entrega está registrada."
            ));
        }
        self.refresh_tree();
        true
    }
}

/// Whether the last round of `review` is approved.
fn is_approved(review: &docs::ReviewSummary) -> bool {
    match review {
        docs::ReviewSummary::Unreadable => false,
        docs::ReviewSummary::Rounds(rounds) => rounds.last().is_some_and(|round| round.approved),
    }
}
