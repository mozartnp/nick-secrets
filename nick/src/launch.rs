//! The opening of an agent, as the TUI sees it (NS-33): the types it gives and gets, and the
//! `AgentLauncher` trait, the only way the shell checks a project, renders a prompt and opens an
//! agent, so the TUI state (app.rs) is tested with a fake one that only records the calls. The
//! real one, `TerminalAgentLauncher`, calls the launcher of the nick (`crate::launcher`, NS-81: in
//! the process, the old bin/nick-agent in Rust), which reads the config of the project, checks the
//! jail, builds the prompt and the argv of the engine and of ai-jail; the TUI never builds that command
//! itself. Before the form, the check of the project says whether the agent runs in the jail,
//! which stage types the project offers (Jira, Sentry) and the base of the Jira links (NS-53); the
//! render builds the prompt into its log (NS-35), which the TUI reads for the preview; the launch
//! runs the command of `launcher::pty_command` in the PTY of an `AgentSession`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use crate::agent_session::{AgentEvent, AgentSession};
use crate::agents::{Engine, Stage};
use crate::launcher::{self, Host};
use crate::prompt::ReviewSuite;
use crate::stages::StageType;

/// How an agent starts (NS-39): a new one, with the prompt `launcher::render` built, or the
/// resume of a stopped one in its own conversation. The launcher decides the argv and any
/// notices of the chosen engine (`launcher::prepare`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch<'a> {
    /// The type, the engine (NS-70) and the prompt file (the log of the render, NS-35).
    New {
        /// NS-107, D5: links of the holder project, before launch-time checks.
        reads: &'a [crate::jail::ReadLink],
        variant: Option<&'a crate::variants::Applied>,
        kind: StageType,
        engine: Engine,
        prompt_file: &'a Path,
    },
    /// The stage of the agent (its type is not stored), the key it was opened with, when known
    /// (`agents::opened_key`), and the key of its ticket or epic now (an agent of an epic:
    /// NS-40); when they differ, the launcher tells the agent the new folder. `jail_off` (NS-57):
    /// the jail of the project off for this opening only (the operator released the agent, with
    /// `l`), after its check. For Codex, `last_jail` determines which notice to send (NS-85).
    Resume {
        /// NS-107, D5: links of the holder project, before launch-time checks.
        reads: &'a [crate::jail::ReadLink],
        variant: Option<&'a crate::variants::Applied>,
        stage: Stage,
        engine: Engine,
        opened_key: Option<&'a str>,
        holder_key: HolderKey<'a>,
        jail_off: bool,
        last_jail: Option<bool>,
        /// NS-96: the first message of this resume (the result of the suite, in a new round).
        message: Option<&'a [u8]>,
    },
}

impl<'a> Launch<'a> {
    /// NS-107, D5: the registered links for this opening or resume.
    pub fn reads(self) -> &'a [crate::jail::ReadLink] {
        match self {
            Self::New { reads, .. } | Self::Resume { reads, .. } => reads,
        }
    }
    pub fn variant(self) -> Option<&'a crate::variants::Applied> {
        match self {
            Self::New { variant, .. } | Self::Resume { variant, .. } => variant,
        }
    }
}
/// The key now of the ticket or of the epic of a resumed agent (NS-40).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolderKey<'a> {
    Ticket(&'a str),
    Epic(&'a str),
}

/// What a successful check of a project said (`launcher::check`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Precheck {
    /// Whether the agent runs inside the jail (`JAIL_ENABLED="true"` exactly).
    pub jail: bool,
    /// Whether the project uses Jira: the types with Jira are offered.
    pub jira: bool,
    /// Whether the project uses Sentry: the type with Sentry is offered.
    pub sentry: bool,
    /// The JIRA_URL of the config (NS-53), the base of the Jira links; `None` when empty.
    pub jira_url: Option<String>,
    /// The warnings of the config, when any.
    pub warning: Option<String>,
}

/// Whether `value` is a session id as Claude and Codex write it: a lowercase UUID (8-4-4-4-12 hex digits).
/// Also the check of the session id the operator pastes to link (NS-62), before the launcher.
pub(crate) fn is_session_id(value: &[u8]) -> bool {
    value.len() == 36
        && value.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
        })
}

/// What `launcher::link_check` says of the conversation of a claude opened out of the nick
/// (NS-62), in the claude folder of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCheck {
    /// No file of the session in the claude folder of the project.
    Missing,
    /// The cwd written in the conversation can't be read without decoding.
    UnknownCwd,
    /// The conversation was opened in another folder, the one given (two projects may share a
    /// claude folder: `/x/meu_app` and `/x/meu-app`).
    OtherCwd(String),
    /// The conversation is of this project; `latest` is the last session of its chain (NS-50)
    /// and `age` how many seconds ago its file changed (0 when in the future).
    Ready { latest: String, age: u64 },
}

/// The answers of a form, for `launcher::render`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderRequest {
    pub template: Option<Vec<u8>>,
    pub kind: StageType,
    /// The answers, by their flag, in order (stages::render_args).
    pub answers: Vec<(&'static str, String)>,
    /// Where the log of the prompt goes (NS-52: `paths::prompt_logs_dir`), absolute; `None` is
    /// refused by the render (there is no default dir).
    pub logs_dir: Option<PathBuf>,
    /// What a Review is told of the suite of the project (NS-96); `None` without one.
    pub checks: Option<ReviewSuite>,
    /// What came back to a new Development (`prompt::giveback_body`, NS-108).
    pub giveback: Option<String>,
}

/// What a successful render gave: the log with the prompt, read for the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The log of the prompt (`<logs_dir>/<type>_<date>.md`), absolute.
    pub log: PathBuf,
    /// Its content: the prompt.
    pub prompt: String,
    /// The status line of the jail (`jail::status_line`, no color).
    pub status: String,
    /// The warnings of the render (of the config, of a plan in the old place), when any.
    pub warning: Option<String>,
}

/// Why the launch of an agent failed (NS-81, C3): the launcher refused it before anything ran
/// (`launcher::prepare`: the config, the jail, the prompt, the `.nick/` tree), with its message,
/// which the TUI shows as the alert "Agente não aberto", as a failed check; or the PTY could not
/// start it (the error of the system), shown on the bar as before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpawnError {
    Refused(String),
    Pty(String),
}

/// Result of searching the Codex index, with the selected path for diagnostics.
pub struct CodexLookup {
    pub path: PathBuf,
    pub result: crate::codex::index::Lookup,
}

/// Checks the project and conversations, renders a prompt and launches an agent in a PTY
/// through the nick launcher (`crate::launcher`, NS-81).
pub trait AgentLauncher {
    /// The check of the project (`launcher::check`).
    fn check(&mut self, project: &Path) -> Result<Precheck, String>;
    /// The prompt of a form (`launcher::render`).
    fn render(&mut self, project: &Path, request: &RenderRequest) -> Result<Rendered, String>;
    /// Whether the engine still keeps the conversation `session_id` of the project
    /// (`launcher::has_conversation`, NS-39): `None` when it is lost, or the last session of its
    /// chain for Claude (NS-50) or its indexed ID for Codex (NS-85).
    fn has_conversation(
        &mut self,
        project: &Path,
        session_id: &str,
        engine: Engine,
    ) -> Result<Option<String>, String>;
    /// Whether a conversation opened out of the nick can be linked to an agent of
    /// the project (`launcher::link_check`, NS-62).
    fn link_check(
        &mut self,
        project: &Path,
        session_id: &str,
        engine: Engine,
    ) -> Result<LinkCheck, String>;
    fn codex_session(&mut self, project: &Path, session_id: &str) -> Result<CodexLookup, String>;
    /// Starts the agent whose row has the id `agent_id` (its events carry it) in a PTY: a new one
    /// or a resume (NS-39), prepared by `launcher::prepare` and run by `launcher::pty_command`.
    fn spawn(
        &mut self,
        project: &Path,
        agent_id: i64,
        session_id: &str,
        name: &str,
        label: Option<&str>,
        launch: Launch,
    ) -> Result<Vec<String>, SpawnError>;
}

/// The size (rows, columns) of the PTY of an agent, from its name, label and settings (the header
/// takes rows from its terminal: ui.rs; NS-57, D11: whatever the jail).
pub type SizeOf = Box<dyn Fn(&str, Option<&str>, Option<&crate::variants::Applied>) -> (u16, u16)>;

/// The real launcher: the functions of `crate::launcher` with the environment of the nick
/// (`host`), and the launch in an `AgentSession` whose events go to `tx`, of the size `size_of`
/// gives for its header (review NS-34, P2: the PTY is born with its final size). The loop takes the
/// session from `session`.
pub struct TerminalAgentLauncher<E> {
    tx: Sender<E>,
    size_of: SizeOf,
    host: Host,
    /// The session started, with the id of its agent.
    pub session: Option<(i64, AgentSession)>,
}

impl<E> TerminalAgentLauncher<E> {
    pub fn new(tx: Sender<E>, size_of: SizeOf, host: Host) -> TerminalAgentLauncher<E> {
        TerminalAgentLauncher {
            tx,
            size_of,
            host,
            session: None,
        }
    }
}

impl<E: From<AgentEvent> + Send + 'static> AgentLauncher for TerminalAgentLauncher<E> {
    fn check(&mut self, project: &Path) -> Result<Precheck, String> {
        launcher::check(project, &self.host)
    }

    fn render(&mut self, project: &Path, request: &RenderRequest) -> Result<Rendered, String> {
        launcher::render(project, request, &self.host)
    }

    fn has_conversation(
        &mut self,
        project: &Path,
        session_id: &str,
        engine: Engine,
    ) -> Result<Option<String>, String> {
        launcher::has_conversation(project, session_id, engine, &self.host)
    }

    fn link_check(
        &mut self,
        project: &Path,
        session_id: &str,
        engine: Engine,
    ) -> Result<LinkCheck, String> {
        launcher::link_check(project, session_id, engine, &self.host)
    }

    fn codex_session(&mut self, project: &Path, session_id: &str) -> Result<CodexLookup, String> {
        launcher::codex_session(project, session_id, &self.host)
    }

    fn spawn(
        &mut self,
        project: &Path,
        agent_id: i64,
        session_id: &str,
        name: &str,
        label: Option<&str>,
        launch: Launch,
    ) -> Result<Vec<String>, SpawnError> {
        let mut command = launcher::prepare(project, launch, session_id, name, &self.host)
            .map_err(SpawnError::Refused)?;
        let warnings = std::mem::take(&mut command.warnings);
        let session = AgentSession::spawn(
            launcher::pty_command(command),
            agent_id,
            (self.size_of)(name, label, launch.variant()),
            self.tx.clone(),
        )
        .map_err(|err| SpawnError::Pty(err.to_string()))?;
        self.session = Some((agent_id, session));
        Ok(warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_id_is_a_lowercase_uuid() {
        assert!(is_session_id(b"0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60"));
        for bad in [
            &b"0F8E4C2A-9B1D-4E6F-A3C5-7D9E1B2F4A60"[..],
            b"0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a6",
            b"0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a600",
            b"0f8e4c2a_9b1d-4e6f-a3c5-7d9e1b2f4a60",
            b"0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4g60",
            b"../../../../../../../../../../etc/pw",
            b"",
        ] {
            assert!(!is_session_id(bad), "{}", String::from_utf8_lossy(bad));
        }
    }
}
