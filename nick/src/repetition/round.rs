//! NS-105: `nick repeticao <projeto> [<caso> [avaliar|resultado]]`
//! (plan 3.2 and 3.8): the list of the cases of a
//! project and a round of one, with the terminal and the clock injected (the tests drive both).
//! The round asks for a confirmation (only in a terminal), holds the limits of the quota
//! (`quota.rs`) or asks the operator for the most runs, runs each run in sequence (`run_once`),
//! records it in `repetition_rounds`/`repetition_runs` and stops at the Ctrl+C (exit 130).

use super::quota::{self, Estimate, Key, Missing, Spent, WEEKLY_WINDOW};
use super::{RunResult, Runner, case, git};
use crate::agents::Engine;
use crate::db::Db;
use crate::db::repetition::{Finished, LastRound, NewRound, NewRun};
use crate::usage::QuotaSample;
use crate::variants::Variant;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The usage of the subcommand, after the one of the nick.
pub const USAGE: &str = "Uso: nick repeticao <projeto> [<caso> [avaliar|resultado]]";
/// The exit of a round stopped by the Ctrl+C (128 + SIGINT).
pub const INTERRUPTED: i32 = 130;

/// Where the round talks to the operator.
pub trait Terminal {
    /// Writes `text` as it is.
    fn print(&mut self, text: &str);
    /// Writes the error `text` (stderr in production), before an exit with 1.
    fn fail(&mut self, text: &str);
    /// Writes `question` and reads one line (without its line break); `None` at the end of the
    /// input.
    fn ask(&mut self, question: &str) -> Option<String>;
    /// Called once the round is confirmed, before its first run: from here on the Ctrl+C stops
    /// the run (it sets the `cancel` of the `Runner`) instead of ending the nick.
    fn arm_interrupt(&mut self) {}
}

/// The time of the round.
pub trait Clock {
    /// Now, in seconds since the epoch.
    fn now(&self) -> i64;
    /// `AAAAMMDD_HHMMSS` of `secs` in the local time (`launcher::local_stamp` in production).
    fn stamp(&self, secs: i64) -> String;
}

/// The terminal of the subcommand: stdout, stderr and a line of stdin; armed, the SIGINT sets
/// `cancel` (the run of the moment is stopped by the round) instead of ending the nick.
pub struct StdTerminal {
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Terminal for StdTerminal {
    fn print(&mut self, text: &str) {
        let mut out = std::io::stdout();
        let _ = out.write_all(text.as_bytes());
        let _ = out.flush();
    }

    fn fail(&mut self, text: &str) {
        let _ = std::io::stderr().write_all(text.as_bytes());
    }

    fn ask(&mut self, question: &str) -> Option<String> {
        self.print(question);
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
        }
    }

    fn arm_interrupt(&mut self) {
        let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, self.cancel.clone());
    }
}

/// The clock of the process: the system time and the local time (`launcher::local_stamp`).
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64)
    }

    fn stamp(&self, secs: i64) -> String {
        crate::launcher::local_stamp(secs)
    }
}

/// What a list or a round needs.
pub struct Session<'a> {
    pub db: &'a Db,
    pub runner: Runner<'a>,
    pub terminal: &'a mut dyn Terminal,
    pub clock: &'a dyn Clock,
    /// Whether stdin is a terminal (`std::io::IsTerminal`): the round asks for a confirmation.
    pub interactive: bool,
}

/// `AAAA-MM-DDTHH:MM:SSZ` of `secs` (the format of the dates of the database, `usage::utc_text`).
pub fn iso_utc(secs: i64) -> String {
    crate::usage::utc_text(secs)
}

/// `AAAA-MM-DD HH:MM` of a stamp `AAAAMMDD_HHMMSS`.
fn local_minute(stamp: &str) -> String {
    format!(
        "{}-{}-{} {}:{}",
        &stamp[0..4],
        &stamp[4..6],
        &stamp[6..8],
        &stamp[9..11],
        &stamp[11..13]
    )
}

/// `x` with one decimal and a comma (`quota::pp`).
pub(super) fn decimal(x: f64) -> String {
    quota::pp(x)
}

/// A count of tokens: `13`, `12,3 mil`, `1,2 mi`.
pub(super) fn tokens_text(n: impl Into<f64>) -> String {
    let n = n.into();
    if n < 1_000. {
        format!("{} tokens", quota::compact_decimal(n))
    } else if n < 1_000_000. {
        format!("{} mil tokens", decimal(n / 1e3))
    } else {
        format!("{} mi tokens", decimal(n / 1e6))
    }
}

/// The name of a participant: the variant or the default.
fn label(variant: Option<&Variant>) -> &str {
    variant.map_or("padrão", |v| v.name.as_str())
}

/// The physical path of the project, the key of its rounds in the database.
pub(super) fn project_key(project: &Path) -> String {
    std::fs::canonicalize(project)
        .unwrap_or_else(|_| project.to_path_buf())
        .display()
        .to_string()
}

/// The list of the cases of `project`, one line each, in order of name: the type, the engine,
/// the participants and the repetitions, and its last round; an invalid one with its problems.
pub fn list(db: &Db, project: &Path, terminal: &mut dyn Terminal, clock: &dyn Clock) -> i32 {
    if let Err(message) = crate::launcher::config_bytes(project) {
        terminal.fail(&format!("{message}\n"));
        return 1;
    }
    let cases = match case::list(project) {
        Ok(cases) => cases,
        Err(message) => {
            terminal.fail(&format!("{message}\n"));
            return 1;
        }
    };
    if cases.is_empty() {
        terminal.print(&format!(
            "Nenhum caso em {}/{}/.\nComo criar um caso: docs/repeticao.md, no repositório do \
             nick.\n",
            project.display(),
            case::CASES_DIR
        ));
        return 0;
    }
    let key = project_key(project);
    let mut details = String::new();
    for (name, loaded) in cases {
        let line = match loaded {
            Err(problems) => format!("{name}  inválido: {}", problems.join(" ")),
            Ok((c, variants)) => {
                let people = 1 + variants.len();
                let last = match db.repetition_last_round(&key, &name) {
                    Ok(Some(last)) => last_round(&last, &c, clock),
                    Ok(None) => "nenhuma rodada".to_string(),
                    Err(err) => format!("o banco não respondeu: {err}"),
                };
                format!(
                    "{name}  {} · {} · {people} participante{} × {} · {last}",
                    c.kind.key(),
                    c.engine.label(),
                    if people == 1 { "" } else { "s" },
                    c.repetitions
                )
            }
        };
        terminal.print(&format!("{line}\n"));
        let progress = (|| -> rusqlite::Result<String> {
            let (k, n): (i64, i64) = db.repetition_progress(&key, &name)?;
            let mut text = format!("{name} · avaliação: {k} de {n} saídas");
            if let Some(decision) = db.repetition_last_decision(&key, &name)? {
                text.push_str(&format!(
                    " · decisão: {}",
                    super::result::decision_name(&decision)
                ));
            }
            Ok(text)
        })();
        details.push_str(&format!(
            "{}\n",
            progress.unwrap_or_else(|e| format!("Erro no banco: {e}"))
        ));
    }
    terminal.print(&details);
    match super::judge::load(project) {
        Ok(None) => terminal.print("Sem juiz\n"),
        Ok(Some(j)) => terminal.print(&format!(
            "Juiz: {} · {} · {} · {}\n",
            j.engine.label(),
            j.model,
            j.effort,
            &j.fingerprint()[..7]
        )),
        Err(problems) => terminal.print(&format!("Juiz: {}\n", problems.join(" "))),
    }
    0
}

/// `última rodada <quando> (<estado>, <ok>/<execuções>)`, and whether the case changed since.
fn last_round(last: &LastRound, c: &case::Case, clock: &dyn Clock) -> String {
    let when = last.started_epoch.map_or_else(
        || last.started_at.clone(),
        |at| local_minute(&clock.stamp(at)),
    );
    let status = match last.status.as_str() {
        "done" => "concluída",
        "stopped" => "parada",
        "failed" => "falhou",
        _ => "interrompida",
    };
    let changed = if last.case_fingerprint == c.fingerprint {
        ""
    } else {
        " · o caso mudou depois"
    };
    format!(
        "última rodada {when} ({status}, {}/{}){changed}",
        last.ok, last.runs
    )
}

/// The limits of the round: what was spent and the estimate of each participant.
struct Budget {
    judge: Option<Estimate>,
    window: Option<i64>,
    spent: Spent,
    estimates: Vec<Option<Estimate>>,
}

impl Budget {
    fn cost(&self, engine: Engine, index: usize) -> f64 {
        let participant = if engine == Engine::Codex {
            self.estimates[index].map_or(0., |e| e.pp)
        } else {
            0.
        };
        participant + self.judge.map_or(0., |j| j.pp)
    }
}

/// The limits now. An error of the database is an error, never "nothing spent" (review of the
/// NS-105, item 6).
fn budget(
    session: &Session,
    c: &case::Case,
    people: &[Option<&Variant>],
    judge: Option<&super::judge::Judge>,
) -> Result<Budget, String> {
    let codex_judge = judge.filter(|j| j.engine == Engine::Codex);
    let engine = if codex_judge.is_some() {
        Engine::Codex.key()
    } else {
        c.engine.key()
    };
    let history = session
        .db
        .repetition_history(engine)
        .map_err(|e| format!("Erro: não consegui ler as execuções anteriores no banco: {e}."))?;
    let window = session
        .db
        .last_quota(engine, WEEKLY_WINDOW)
        .map_err(|e| format!("Erro: não consegui ler a cota no banco: {e}."))?
        .map(|(sample, _)| sample.resets_at);
    let day = |secs: i64| session.clock.stamp(secs)[..8].to_string();
    let spent = Spent {
        week: window.map_or(0.0, |w| quota::week_spent(&history, w)),
        day: quota::day_spent(&history, session.clock.now(), day),
    };
    let estimates = people
        .iter()
        .map(|v| {
            let fingerprint = v.map(crate::variants::fingerprint);
            quota::estimate(
                &history,
                &Key {
                    case_fingerprint: &c.fingerprint,
                    kind: c.kind.key(),
                    variant_fingerprint: fingerprint.as_deref(),
                },
            )
        })
        .collect();
    Ok(Budget {
        judge: codex_judge
            .and_then(|j| quota::judge_estimate(&history, &j.fingerprint(), &c.fingerprint)),
        window,
        spent,
        estimates,
    })
}

/// The line of the estimate of the round of `planned` runs (`of` gives the participant of each).
fn estimate_line(estimates: &[Estimate], people: &[Option<&Variant>], of: &[usize]) -> String {
    let total: f64 = of.iter().map(|&p| estimates[p].pp).sum();
    let first = estimates[0];
    let detail = if estimates.iter().all(|e| e.pp == first.pp) {
        format!(
            "{} pp por execução, mediana de {} execuç{} anterior{}",
            decimal(first.pp),
            first.runs,
            if first.runs == 1 { "ão" } else { "ões" },
            if first.runs == 1 { "" } else { "es" }
        )
    } else {
        let each: Vec<String> = estimates
            .iter()
            .zip(people)
            .map(|(e, v)| format!("{} {} pp", label(*v), decimal(e.pp)))
            .collect();
        format!("por execução: {}", each.join(", "))
    };
    format!(
        "Estimativa desta rodada: {} pp ({detail})\n",
        decimal(total)
    )
}

/// A round of the case `name` of `project` (plan 3.2): the case and its variants, the state and
/// the base, the plan interleaved (`REPETITIONS` × the default and each variant), the summary,
/// the limits or the most runs of the operator, the confirmation, then each run in sequence.
/// Gives the exit: 0 (done, stopped by a limit, cancelled), 1 (refused or invalid), 130 (Ctrl+C).
pub fn run_round(session: &mut Session, project: &Path, name: &str) -> i32 {
    if !session.interactive {
        session
            .terminal
            .fail("A repetição pede confirmação: rode num terminal.\n");
        return 1;
    }
    let (c, variants) = match case::load(project, name) {
        Ok(loaded) => loaded,
        Err(problems) => {
            let mut text = format!("O caso {name} tem problemas:\n");
            for p in problems {
                text.push_str(&format!("- {p}\n"));
            }
            session.terminal.fail(&text);
            return 1;
        }
    };
    let judge = match super::judge::load(project) {
        Ok(j) => j,
        Err(problems) => {
            session.terminal.fail(&format!(
                "O juiz tem problemas:\n- {}\n",
                problems.join("\n- ")
            ));
            return 1;
        }
    };
    // The `nick.conf` is read once: the runs get these bytes (review of the NS-105, item 4), and
    // the line of the jail shown before the confirmation is of them (read again, and refused when
    // the file changed in between).
    let nick_conf = match crate::launcher::config_bytes(project) {
        Ok(bytes) => bytes,
        Err(message) => {
            session.terminal.fail(&format!("{}\n", message.trim_end()));
            return 1;
        }
    };
    let (jail_on, jail_line) = match crate::launcher::jail_status(project, session.runner.host) {
        Ok(jail) => jail,
        Err(message) => {
            session.terminal.fail(&format!("{}\n", message.trim_end()));
            return 1;
        }
    };
    if crate::launcher::config_bytes(project).as_deref() != Ok(nick_conf.as_slice()) {
        session
            .terminal
            .fail("O nick.conf do projeto mudou enquanto a rodada era preparada. Rode de novo.\n");
        return 1;
    }
    let resolved = match git::resolve(session.runner.git, project, &c.state, &c.base) {
        Ok(resolved) => resolved,
        Err(message) => {
            session.terminal.fail(&format!("{message}\n"));
            return 1;
        }
    };
    let people: Vec<Option<&Variant>> = std::iter::once(None)
        .chain(variants.iter().map(Some))
        .collect();
    let plan: Vec<(usize, u32)> = (1..=c.repetitions)
        .flat_map(|rep| (0..people.len()).map(move |p| (p, rep)))
        .collect();
    let names: Vec<&str> = people.iter().map(|v| label(*v)).collect();
    let short = |sha: &str| sha.chars().take(7).collect::<String>();
    let mut summary = format!(
        "Caso: {name} ({} · {}) · estado {} sobre {}\nParticipam: {} · {} repetições cada · {} \
         execuções\n",
        c.kind.key(),
        c.engine.label(),
        short(&resolved.state),
        short(&resolved.base),
        names.join(", "),
        c.repetitions,
        plan.len()
    );
    summary.push_str(&jail_line);
    summary.push('\n');
    if !jail_on {
        summary.push_str(JAIL_OFF);
    }
    if let Some(j) = &judge {
        summary.push_str(&format!(
            "Juiz: {} · {} · {} · {} · até {} chamadas\n",
            j.engine.label(),
            j.model,
            j.effort,
            &j.fingerprint()[..7],
            plan.len()
        ));
    } else {
        summary.push_str("Sem juiz: crie .nick/repeticao/juiz.conf para ter a segunda avaliação (veja docs/repeticao.md).\n");
    }
    let budget = match budget(session, &c, &people, judge.as_ref()) {
        Ok(budget) => budget,
        Err(message) => {
            session.terminal.fail(&format!("{message}\n"));
            return 1;
        }
    };
    let known: Option<Vec<Estimate>> = budget.estimates.iter().copied().collect();
    let codex_judge = judge.as_ref().is_some_and(|j| j.engine == Engine::Codex);
    let codex = c.engine == Engine::Codex || codex_judge;
    if codex {
        if budget.window.is_some() {
            summary.push_str(&format!(
                "Cota semanal do Codex: repetição já usou {} pp nesta janela (limite {:.0} pp)\n",
                decimal(budget.spent.week),
                quota::WEEKLY_LIMIT_PP
            ));
        }
        summary.push_str(&format!(
            "Cota de hoje: repetição já usou {} pp (limite {:.0} pp)\n",
            decimal(budget.spent.day),
            quota::DAILY_LIMIT_PP
        ));
        if c.engine == Engine::Codex
            && let Some(known) = &known
        {
            let of: Vec<usize> = plan.iter().map(|(p, _)| *p).collect();
            summary.push_str(&estimate_line(known, &people, &of));
        }
        if session.db.codex_agent_active().unwrap_or(false) {
            summary.push_str(CODEX_ACTIVE);
        }
    }
    if let Some(j) = budget.judge {
        summary.push_str(&format!(
            "Estimativa do juiz: {} pp por chamada.\n",
            decimal(j.pp)
        ));
    }
    session.terminal.print(&summary);
    let missing =
        quota::missing(c.engine, budget.window.is_some(), known.is_some()).or_else(|| {
            judge.as_ref().and_then(|j| {
                quota::missing(j.engine, budget.window.is_some(), budget.judge.is_some())
            })
        });
    // Without a judge, the operator's limit applies throughout an unestimated round.
    let guarded = codex && (judge.is_some() || missing.is_none());
    if guarded && budget.window.is_some() {
        let each: Vec<f64> = plan
            .iter()
            .map(|(p, _)| budget.cost(c.engine, *p))
            .collect();
        if let Err(message) = quota::check(budget.spent, &each) {
            session.terminal.fail(&format!("{message}\n"));
            return 1;
        }
    }
    let limit = if let Some(missing) = missing {
        if judge.is_some() {
            session
                .terminal
                .print("Limite do operador: cada execução tem até uma chamada do juiz.\n");
        }
        let engine = if missing == Missing::Claude {
            Engine::Claude
        } else {
            Engine::Codex
        };
        match operator_limit(session, engine, missing, plan.len()) {
            Some(0) | None => return cancelled(session),
            Some(n) => Some(n),
        }
    } else {
        None
    };
    match session.terminal.ask("Confirmar a rodada? [s/N] ") {
        Some(answer) if matches!(answer.trim(), "s" | "S" | "sim" | "Sim") => {}
        _ => return cancelled(session),
    }
    let planned: Vec<(usize, u32)> = plan.into_iter().take(limit.unwrap_or(usize::MAX)).collect();
    session.terminal.arm_interrupt();
    run_planned(
        session,
        project,
        &c,
        &people,
        &resolved,
        &nick_conf,
        &planned,
        guarded,
        limit,
        &budget,
        judge.as_ref(),
    )
}

/// A round that cannot go on (an error of the database): the message, the round marked
/// `failed` (tried), and the exit code 1.
fn fail_round(terminal: &mut dyn Terminal, db: &Db, round: i64, at: &str, message: &str) -> i32 {
    terminal.fail(&format!("{message}\n"));
    if let Err(err) = db.repetition_finish_round(round, "failed", at) {
        terminal.fail(&format!(
            "Erro: não consegui marcar a rodada como falha no banco: {err}.\n"
        ));
    }
    1
}

/// The reason of a run for the database: the one of its result and its warnings.
fn reason(ran: &super::Ran) -> Option<String> {
    let all: Vec<String> = ran
        .result
        .reason()
        .into_iter()
        .chain(ran.warnings.iter().cloned())
        .collect();
    (!all.is_empty()).then(|| all.join("; "))
}

/// The warning of a round with the jail off (plan of NS-105, section 6): the agent runs with no
/// operator, `--permission-mode auto` or `approval_policy="never"`, and no sandbox of the nick.
const JAIL_OFF: &str = "A jail está desligada: o agente roda sem operador e sem sandbox do nick.\n";

/// The warning of a Codex agent active in the TUI while the round measures the quota.
const CODEX_ACTIVE: &str = "Aviso: há um agente Codex ativo na TUI; ele gasta a mesma cota, e o \
                            consumo medido desta rodada pode incluir o dele.\n";

fn cancelled(session: &mut Session) -> i32 {
    session.terminal.print("Rodada cancelada.\n");
    0
}

/// The flow without a reading of the quota: why, the last reading, and the most runs, asked
/// again until it is an integer from 0 to `planned`; `None` at the end of the input.
fn operator_limit(
    session: &mut Session,
    engine: Engine,
    missing: Missing,
    planned: usize,
) -> Option<usize> {
    let last = session
        .db
        .last_quota(engine.key(), WEEKLY_WINDOW)
        .ok()
        .flatten()
        .and_then(|(sample, at)| Some((sample.used_percent, at?)));
    let today = session.clock.stamp(session.clock.now())[..8].to_string();
    let text = quota::operator_question(
        missing,
        last,
        &today,
        |secs| session.clock.stamp(secs),
        planned,
    );
    let (lines, question) = text.split_at(text.rfind('\n').map_or(0, |at| at + 1));
    session.terminal.print(lines);
    loop {
        let answer = session.terminal.ask(question)?;
        if let Some(n) = quota::operator_limit(&answer, planned) {
            return Some(n);
        }
    }
}

/// The runs of a confirmed round, recorded as they go.
#[allow(clippy::too_many_arguments)]
fn run_planned(
    session: &mut Session,
    project: &Path,
    c: &case::Case,
    people: &[Option<&Variant>],
    resolved: &git::Resolved,
    nick_conf: &[u8],
    planned: &[(usize, u32)],
    guarded: bool,
    limit: Option<usize>,
    budget: &Budget,
    judge: Option<&super::judge::Judge>,
) -> i32 {
    let db = session.db;
    let key = project_key(project);
    let engine = c.engine.key();
    let now = || iso_utc(session.clock.now());
    let estimate_pp: Option<f64> = budget
        .estimates
        .iter()
        .copied()
        .collect::<Option<Vec<Estimate>>>()
        .filter(|_| {
            c.engine == Engine::Codex
                && !judge.is_some_and(|j| j.engine == Engine::Codex && budget.judge.is_none())
        })
        .map(|_| planned.iter().map(|(p, _)| budget.cost(c.engine, *p)).sum());
    let judge_id = match judge.map(|j| db.repetition_judge(&key, j)).transpose() {
        Ok(id) => id,
        Err(e) => {
            session
                .terminal
                .fail(&format!("Erro ao gravar o juiz: {e}.\n"));
            return 1;
        }
    };
    let terms = people
        .iter()
        .flatten()
        .flat_map(|v| [v.name.clone(), v.model.clone()])
        .collect::<Vec<_>>();
    let round = match db.repetition_start_snapshot(
        &NewRound {
            project_path: &key,
            case_name: &c.name,
            case_fingerprint: &c.fingerprint,
            kind: c.kind.key(),
            engine,
            state_sha: &resolved.state,
            base_sha: &resolved.base,
            estimate_pp,
            run_limit: limit.map(|n| n as i64),
            started_at: &now(),
        },
        judge_id,
        &case::criteria_items(&c.criteria),
        &c.defects,
    ) {
        Ok(id) => id,
        Err(err) => {
            session.terminal.fail(&format!(
                "Erro: não consegui gravar a rodada no banco: {err}.\n"
            ));
            return 1;
        }
    };
    let mut ids = Vec::new();
    for v in people.iter().skip(1).flatten() {
        match db.repetition_variant(&key, v) {
            Ok(id) => ids.push(Some(id)),
            Err(err) => {
                session.terminal.fail(&format!(
                    "Erro: não consegui gravar a variante {}: {err}.\n",
                    v.name
                ));
                if let Err(err) = db.repetition_finish_round(round, "failed", &now()) {
                    session.terminal.fail(&format!(
                        "Erro: não consegui marcar a rodada como falha no banco: {err}.\n"
                    ));
                }
                return 1;
            }
        }
    }
    let variant_ids: Vec<Option<i64>> = std::iter::once(None).chain(ids).collect();
    let output_root = super::output_root(session.runner.state_dir);
    let total = planned.len();
    let (mut ok, mut done, mut status, mut codex_seen) = (0, 0, "done", false);
    let mut dirs = Vec::new();
    for (i, &(p, rep)) in planned.iter().enumerate() {
        // Before every run, the first one too (the operator may have waited at the confirmation),
        // with what was spent now and the estimate of now (the runs of this round count in the
        // median): review of the NS-105, item 5.
        if guarded {
            let now_budget = match self::budget(session, c, people, judge) {
                Ok(now_budget) => now_budget,
                Err(message) => return fail_round(session.terminal, db, round, &now(), &message),
            };
            let estimate = now_budget.cost(c.engine, p);
            if now_budget.window.is_some()
                && let Err(message) = quota::next_fits(now_budget.spent, estimate, i + 1)
            {
                session.terminal.print(&format!("{message}\n"));
                status = "stopped";
                break;
            }
        }
        if c.engine == Engine::Codex && db.codex_agent_active().unwrap_or(false) {
            codex_seen = true;
        }
        let before: Option<QuotaSample> = match db.last_quota(engine, WEEKLY_WINDOW) {
            Ok(last) => last.map(|(sample, _)| sample),
            Err(err) => {
                let message = format!("Erro: não consegui ler a cota no banco: {err}.");
                return fail_round(session.terminal, db, round, &now(), &message);
            }
        };
        let started = now();
        let (run, dir) = match db.repetition_start_run(&NewRun {
            round_id: round,
            variant_id: variant_ids[p],
            repetition: i64::from(rep),
            output_root: &output_root.display().to_string(),
            started_at: &started,
        }) {
            Ok(run) => run,
            Err(err) => {
                let message = format!("Erro: não consegui gravar a execução no banco: {err}.");
                return fail_round(session.terminal, db, round, &now(), &message);
            }
        };
        dirs.push(dir.clone());
        let session_id = db
            .random_session_id()
            .unwrap_or_else(|_| format!("repeticao-{run}"));
        let timeout = Duration::from_secs(u64::from(c.timeout_minutes) * 60);
        let ran = super::run_once(
            &session.runner,
            c,
            people[p],
            resolved,
            nick_conf,
            &session_id,
            Path::new(&dir),
            timeout,
        );
        let used = (c.engine == Engine::Codex)
            .then(|| quota::measured(before.as_ref(), &ran.measure.quotas))
            .flatten();
        let saved = if ran.measure.quotas.is_empty() {
            Ok(())
        } else {
            db.save_quota_samples(engine, &ran.measure.quotas)
        };
        let finished = finish(&ran, used.as_ref(), now());
        let tokens = finished.tokens;
        let recorded = db.repetition_finish_run(run, &finished);
        done += 1;
        let result = match &ran.result {
            RunResult::Ok => {
                ok += 1;
                "ok".to_string()
            }
            RunResult::Failed(reason) => format!("falhou: {reason}"),
            RunResult::Timeout => "passou do prazo".to_string(),
            RunResult::Stopped => "interrompida".to_string(),
        };
        let mut line = format!(
            "[{}/{total}] {} #{rep} … {result} · {}",
            i + 1,
            label(people[p]),
            tokens.map_or_else(|| "sem dados".to_string(), |n| tokens_text(n as f64))
        );
        if let Some(u) = &used {
            line.push_str(&format!(" · {} pp", decimal(u.used)));
        }
        if let (Some(j), Some(id)) = (judge, judge_id)
            && recorded.is_ok()
            && saved.is_ok()
            && ran.result == RunResult::Ok
            && !session.runner.cancel.load(Ordering::SeqCst)
        {
            if j.engine == Engine::Codex {
                let current = match self::budget(session, c, people, judge) {
                    Ok(value) => value,
                    Err(e) => return fail_round(session.terminal, db, round, &now(), &e),
                };
                if current.window.is_some()
                    && let Err(message) =
                        quota::next_fits(current.spent, current.judge.map_or(0., |v| v.pp), i + 1)
                {
                    session.terminal.print(&format!(
                        "{line} · juiz não executado\n{}\n",
                        message.replace("antes da execução", "antes do juízo da execução")
                    ));
                    status = "stopped";
                    break;
                }
            }
            let call = (|| -> rusqlite::Result<super::Ran> {
                let before = db
                    .last_quota(j.engine.key(), WEEKLY_WINDOW)?
                    .map(|(sample, _)| sample);
                let sid = db.random_session_id()?;
                db.repetition_start_judgment(run, id, &format!("{dir}/juiz"), &now())?;
                let (judged, marks) = super::judge::run(
                    &session.runner,
                    j,
                    c,
                    &terms,
                    nick_conf,
                    &sid,
                    Path::new(&dir),
                    timeout,
                );
                let measured = quota::measured(before.as_ref(), &judged.measure.quotas);
                db.repetition_finish_judgment(
                    run,
                    &finish(&judged, measured.as_ref(), now()),
                    &marks,
                )?;
                if !judged.measure.quotas.is_empty() {
                    db.save_quota_samples(j.engine.key(), &judged.measure.quotas)?;
                }
                Ok(judged)
            })();
            match call {
                Err(e) => {
                    return fail_round(
                        session.terminal,
                        db,
                        round,
                        &now(),
                        &format!("Erro ao registrar o juízo: {e}."),
                    );
                }
                Ok(judged) => match judged.result.reason() {
                    None => line.push_str(" · juiz ok"),
                    Some(reason) => line.push_str(&format!(" · juiz falhou: {reason}")),
                },
            }
        }
        session.terminal.print(&format!("{line}\n"));
        for warning in &ran.warnings {
            session.terminal.print(&format!("  aviso: {warning}\n"));
        }
        // A run the database did not keep would not count in the limits of the next ones: the
        // round stops before another agent (review of the NS-105, item 6).
        if let Err(err) = recorded {
            let message = format!("Erro: não consegui gravar a execução no banco: {err}.");
            return fail_round(session.terminal, db, round, &now(), &message);
        }
        if let Err(err) = saved {
            let message = format!("Erro: não consegui gravar a cota medida no banco: {err}.");
            return fail_round(session.terminal, db, round, &now(), &message);
        }
        if ran.result == RunResult::Stopped || session.runner.cancel.load(Ordering::SeqCst) {
            if let Err(err) = db.repetition_finish_round(round, "stopped", &now()) {
                session.terminal.fail(&format!(
                    "Erro: não consegui marcar a rodada como parada no banco: {err}.\n"
                ));
            }
            session
                .terminal
                .print("Rodada interrompida pelo operador (Ctrl+C).\n");
            return INTERRUPTED;
        }
    }
    if let Err(err) = db.repetition_finish_round(round, status, &now()) {
        session.terminal.fail(&format!(
            "Erro: não consegui gravar o fim da rodada no banco: {err}.\n"
        ));
        return 1;
    }
    let mut end = format!(
        "Rodada {}: {ok} de {done} execuções ok.",
        if status == "done" {
            "concluída"
        } else {
            "parada"
        }
    );
    match (dirs.first(), dirs.last()) {
        (Some(first), Some(last)) if first == last => end.push_str(&format!(" Saída: {first}.")),
        (Some(first), Some(last)) => end.push_str(&format!(" Saídas: {first} a {last}.")),
        _ => {}
    }
    end.push('\n');
    if codex_seen {
        end.push_str(CODEX_ACTIVE);
    }
    session.terminal.print(&end);
    0
}

fn finish(ran: &super::Ran, used: Option<&quota::Used>, at: String) -> Finished {
    let totals = ran.measure.totals.as_ref();
    let tokens = totals.and_then(crate::quality::tokens);
    Finished {
        finished_at: at,
        prompt_fingerprint: ran.prompt_fingerprint.clone(),
        result: ran.result.key().to_string(),
        reason: reason(ran),
        session_id: ran.measure.session_id.clone(),
        input: totals.and_then(|t| t.input),
        cache: totals.and_then(|t| t.cache),
        output: totals.and_then(|t| t.output),
        peak: totals.and_then(|t| t.peak),
        calls: totals.map(|t| t.calls as i64),
        tokens,
        partial: totals.is_none_or(|t| t.partial),
        quota_before: used.map(|u| u.before),
        quota_after: used.map(|u| u.after),
        quota_resets_at: used.map(|u| u.resets_at),
        quota_used: used.map(|u| u.used),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dates_of_the_database_are_utc() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_798_027_200), "2026-12-23T12:00:00Z");
        assert_eq!(iso_utc(1_835_481_599), "2028-02-29T23:59:59Z", "a leap day");
        assert_eq!(iso_utc(-3_600), "1969-12-31T23:00:00Z");
        assert_eq!(local_minute("20261223_140205"), "2026-12-23 14:02");
    }

    #[test]
    fn the_tokens_are_short() {
        assert_eq!(tokens_text(13.5), "13,5 tokens");
        assert_eq!(tokens_text(13), "13 tokens");
        assert_eq!(tokens_text(12_345), "12,3 mil tokens");
        assert_eq!(tokens_text(1_234_567), "1,2 mi tokens");
    }
}
