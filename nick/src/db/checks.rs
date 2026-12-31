//! NS-96: the runs of the suite before a Review (`check_runs`), the result of each command
//! (`check_results`) and what each Review agent received (`check_deliveries`) or, since the
//! NS-109, was asked for (`check_requests`).

use rusqlite::{OptionalExtension, Result, Row, params, params_from_iter};
use std::collections::HashMap;
use std::time::Duration;

use super::Db;
use crate::checks::{
    After, CheckOutcome, CheckResult, Decision, Delivery, Purpose, Run, RunOutcome, Venv,
};
use crate::snapshot::CodeVersion;

/// The columns of `Run`, in the order of `run_from_row`.
const RUN_COLUMNS: &str = "id, ticket_id, agent_id, purpose, started_at, duration_ms, head, \
                           branch, tree, dirty, outcome, decision, stale_at, error, venv, by_agent_at";

/// The value of an enum kept by its key in the column `index` (the CHECK of the schema allows
/// only its keys).
fn keyed<T>(row: &Row, index: usize, from_key: fn(&str) -> Option<T>) -> Result<T> {
    let key: String = row.get(index)?;
    from_key(&key)
        .ok_or_else(|| rusqlite::Error::InvalidColumnType(index, key, rusqlite::types::Type::Text))
}

fn duration(row: &Row, index: usize) -> Result<Option<Duration>> {
    let ms: Option<i64> = row.get(index)?;
    Ok(ms
        .and_then(|ms| u64::try_from(ms).ok())
        .map(Duration::from_millis))
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

fn run_from_row(row: &Row) -> Result<Run> {
    let has =
        |index: usize| Ok::<_, rusqlite::Error>(row.get::<_, Option<String>>(index)?.is_some());
    Ok(Run {
        id: row.get(0)?,
        ticket_id: row.get(1)?,
        agent_id: row.get(2)?,
        purpose: keyed(row, 3, Purpose::from_key)?,
        started_at: row.get(4)?,
        duration: duration(row, 5)?,
        head: row.get(6)?,
        branch: row.get(7)?,
        tree: row.get(8)?,
        dirty: row.get::<_, Option<bool>>(9)?.unwrap_or(false),
        outcome: keyed(row, 10, RunOutcome::from_key)?,
        decision: has(11)?
            .then(|| keyed(row, 11, Decision::from_key))
            .transpose()?,
        stale: has(12)?,
        error: row.get(13)?,
        venv: has(14)?
            .then(|| keyed(row, 14, Venv::from_key))
            .transpose()?,
        by_agent: has(15)?,
    })
}

/// A write that has to change exactly one row: anything else is an error.
pub(super) fn one_row(changed: usize) -> Result<()> {
    match changed {
        1 => Ok(()),
        other => Err(rusqlite::Error::StatementChangedRows(other)),
    }
}

/// `?, ?, …`: the places of `count` values of an IN.
fn places(count: usize) -> String {
    vec!["?"; count].join(", ")
}

impl Db {
    /// A new run, `running`, on `version` of the code (`None`: not known; `error` says why git
    /// failed, nothing without a repository), with the virtualenv `venv`.
    pub fn insert_check_run(
        &self,
        ticket: i64,
        agent: Option<i64>,
        purpose: Purpose,
        version: Option<&CodeVersion>,
        error: Option<&str>,
        venv: Option<Venv>,
    ) -> Result<Run> {
        self.conn.query_row(
            &format!(
                "INSERT INTO check_runs \
                 (ticket_id, agent_id, purpose, started_at, head, branch, tree, dirty, outcome, \
                  error, venv) \
                 VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?4, ?5, ?6, ?7, ?8, \
                         ?9, ?10) \
                 RETURNING {RUN_COLUMNS}"
            ),
            params![
                ticket,
                agent,
                purpose.key(),
                version.and_then(|v| v.head.as_deref()),
                version.and_then(|v| v.branch.as_deref()),
                version.map(|v| v.tree.as_str()),
                version.map(|v| v.dirty),
                RunOutcome::Running.key(),
                error,
                venv.map(Venv::key)
            ],
            run_from_row,
        )
    }

    /// The result of a command of the run `run`, with the path of its log when it was created.
    pub fn insert_check_result(
        &self,
        run: i64,
        result: &CheckResult,
        output_path: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO check_results \
             (run_id, position, command, outcome, exit_code, duration_ms, output_path, truncated) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                run,
                result.position as i64,
                result.command,
                result.outcome.key(),
                result.exit_code,
                result.duration.map(millis),
                output_path,
                result.truncated
            ],
        )?;
        Ok(())
    }

    /// The end of the run `id`. `after`: changed code marks it stale; without a version after it,
    /// its version is not known any more. `error` keeps the one of the start when `None`.
    pub fn finish_check_run(
        &self,
        id: i64,
        outcome: RunOutcome,
        duration: Duration,
        after: After,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE check_runs SET outcome = ?2, duration_ms = ?3, \
             finished_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), \
             stale_at = CASE WHEN ?4 THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') END, \
             tree = CASE WHEN ?5 THEN NULL ELSE tree END, \
             error = coalesce(?6, error) WHERE id = ?1",
            params![
                id,
                outcome.key(),
                millis(duration),
                after == After::Changed,
                after == After::Unknown,
                error
            ],
        )?;
        Ok(())
    }

    /// The code changed after the run `id`: its result is stale (the first time is kept).
    pub fn mark_check_run_stale(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE check_runs SET \
             stale_at = coalesce(stale_at, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// Where the result of the run `id` went: it no longer waits.
    pub fn decide_check_run(&self, id: i64, decision: Decision) -> Result<()> {
        one_row(self.conn.execute(
            "UPDATE check_runs SET decision = ?2 WHERE id = ?1",
            params![id, decision.key()],
        )?)
    }

    /// The waiting result of the run `id`, a round, is given up: it stays as cancelled.
    pub fn cancel_check_run(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE check_runs SET outcome = ?2 WHERE id = ?1",
            params![id, RunOutcome::Cancelled.key()],
        )?;
        Ok(())
    }

    /// The Review agent `agent` opened after the run `id`: the run is of it and, when its prompt
    /// had the summary (`delivered`), so is the delivery. All or nothing.
    pub fn record_opening(&self, id: i64, agent: i64, delivered: bool) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        one_row(tx.execute(
            "UPDATE check_runs SET agent_id = ?2, decision = ?3 WHERE id = ?1",
            params![id, agent, Decision::Review.key()],
        )?)?;
        if delivered {
            self.insert_check_delivery(agent, id, Delivery::Opening)?;
        }
        tx.commit()
    }

    /// The Review agent `agent` received the summary of the run `id`, a new round: the delivery,
    /// and the result that no longer waits. All or nothing.
    pub fn record_round(&self, id: i64, agent: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.insert_check_delivery(agent, id, Delivery::Round)?;
        self.decide_check_run(id, Decision::Review)?;
        tx.commit()
    }

    /// The Review agent `agent` was asked to run the suite itself (NS-109), as it opened or in a
    /// new round (`kind`), when its text had the request (`delivered`). The handed-over run now
    /// belongs to the agent and no longer waits. All or nothing.
    pub fn record_request(
        &self,
        run: Option<i64>,
        agent: i64,
        kind: Delivery,
        delivered: bool,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(run) = run {
            one_row(tx.execute(
                "UPDATE check_runs SET agent_id = ?2, decision = ?3, \
                 by_agent_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
                params![run, agent, Decision::Review.key()],
            )?)?;
        }
        if delivered {
            one_row(tx.execute(
                "INSERT INTO check_requests (usage_agent_id, kind, requested_at) \
                 SELECT id, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now') \
                 FROM usage_agents WHERE agent_id = ?1",
                params![agent, kind.key()],
            )?)?;
        }
        tx.commit()
    }

    /// Deletes the run `id` with its results, only while its result waits and no agent has it:
    /// whether it did.
    pub fn delete_check_run(&self, id: i64) -> Result<bool> {
        let deleted = self.conn.execute(
            "DELETE FROM check_runs WHERE id = ?1 AND agent_id IS NULL AND decision IS NULL",
            [id],
        )?;
        Ok(deleted > 0)
    }

    pub fn check_run(&self, id: i64) -> Result<Option<Run>> {
        self.one_check_run("WHERE id = ?1", id)
    }

    /// The last run of the ticket `ticket`.
    pub fn last_check_run(&self, ticket: i64) -> Result<Option<Run>> {
        self.one_check_run("WHERE ticket_id = ?1 ORDER BY id DESC LIMIT 1", ticket)
    }

    /// The last run of the Review agent `agent`.
    pub fn last_check_run_of_agent(&self, agent: i64) -> Result<Option<Run>> {
        self.one_check_run("WHERE agent_id = ?1 ORDER BY id DESC LIMIT 1", agent)
    }

    pub(super) fn one_check_run(&self, filter: &str, id: i64) -> Result<Option<Run>> {
        self.conn
            .query_row(
                &format!("SELECT {RUN_COLUMNS} FROM check_runs {filter}"),
                [id],
                run_from_row,
            )
            .optional()
    }

    /// The runs on the tree, with their results, in two queries: the runs `live` and, in the
    /// projects `projects`, the ones whose result waits for the operator. These are the ones of a
    /// Review that did not open and the last round of each agent, when not cancelled; one still
    /// `running` that this nick is not running was interrupted.
    pub fn tree_check_runs(
        &self,
        projects: &[i64],
        live: &[i64],
    ) -> Result<Vec<(Run, Vec<CheckResult>)>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RUN_COLUMNS} FROM check_runs r \
             WHERE id IN ({}) \
             OR (ticket_id IN (SELECT id FROM tickets WHERE project_id IN ({})) \
                 AND decision IS NULL AND outcome <> '{}' \
                 AND CASE WHEN purpose = '{}' \
                     THEN agent_id IS NOT NULL \
                          AND NOT EXISTS (SELECT 1 FROM check_runs newer \
                                          WHERE newer.agent_id = r.agent_id AND newer.id > r.id) \
                     ELSE agent_id IS NULL END) \
             ORDER BY id",
            places(live.len()),
            places(projects.len()),
            RunOutcome::Cancelled.key(),
            Purpose::Round.key()
        ))?;
        let runs: Vec<Run> = stmt
            .query_map(params_from_iter(live.iter().chain(projects)), run_from_row)?
            .collect::<Result<_>>()?;
        let ids: Vec<i64> = runs.iter().map(|run| run.id).collect();
        let mut results = self.results_of(&ids)?;
        Ok(runs
            .into_iter()
            .map(|run| {
                let of_it = results.remove(&run.id).unwrap_or_default();
                (run, of_it)
            })
            .collect())
    }

    /// The results of the run `run`, in the order of its commands.
    pub fn check_results(&self, run: i64) -> Result<Vec<CheckResult>> {
        Ok(self.results_of(&[run])?.remove(&run).unwrap_or_default())
    }

    /// The results of each of `runs`, in the order of their commands.
    fn results_of(&self, runs: &[i64]) -> Result<HashMap<i64, Vec<CheckResult>>> {
        let mut results: HashMap<i64, Vec<CheckResult>> = HashMap::new();
        if runs.is_empty() {
            return Ok(results);
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT position, command, outcome, exit_code, duration_ms, output_path, truncated, \
             run_id FROM check_results WHERE run_id IN ({}) ORDER BY run_id, position",
            places(runs.len())
        ))?;
        let mut rows = stmt.query(params_from_iter(runs))?;
        while let Some(row) = rows.next()? {
            results.entry(row.get(7)?).or_default().push(CheckResult {
                position: usize::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                command: row.get(1)?,
                outcome: keyed(row, 2, CheckOutcome::from_key)?,
                exit_code: row.get(3)?,
                duration: duration(row, 4)?,
                logged: row.get::<_, Option<String>>(5)?.is_some(),
                truncated: row.get(6)?,
            });
        }
        Ok(results)
    }

    /// The Review agent `agent` received the summary of the run `run`. It points at the snapshot
    /// of the agent in the usage, which outlives the agent.
    fn insert_check_delivery(&self, agent: i64, run: i64, kind: Delivery) -> Result<()> {
        one_row(self.conn.execute(
            "INSERT INTO check_deliveries (usage_agent_id, run_id, kind, run_outcome, delivered_at) \
             SELECT u.id, r.id, ?3, r.outcome, strftime('%Y-%m-%dT%H:%M:%SZ', 'now') \
             FROM usage_agents u, check_runs r WHERE u.agent_id = ?1 AND r.id = ?2",
            params![agent, run, kind.key()],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::{MIGRATION_24, MIGRATION_25, MIGRATIONS};
    use crate::db::{Owner, Project, Ticket};
    use rusqlite::Connection;

    struct World {
        _tmp: tempfile::TempDir,
        db: Db,
        project: Project,
        ticket: Ticket,
    }

    fn world() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
        let ticket = db
            .insert_ticket_reopening(project.id, "NS-1", false, "t", None)
            .unwrap()
            .0;
        World {
            _tmp: tmp,
            db,
            project,
            ticket,
        }
    }

    impl World {
        fn agent(&self, session: &str) -> i64 {
            self.db
                .insert_agent(
                    Owner::Ticket(self.ticket.id),
                    "review",
                    "claude",
                    session,
                    "n",
                    "NS-1",
                    None,
                )
                .unwrap()
                .id
        }

        fn run(&self, purpose: Purpose, agent: Option<i64>) -> Run {
            self.db
                .insert_check_run(self.ticket.id, agent, purpose, Some(&version()), None, None)
                .unwrap()
        }

        fn pending(&self) -> Vec<i64> {
            self.db
                .tree_check_runs(&[self.project.id], &[])
                .unwrap()
                .iter()
                .map(|(run, _)| run.id)
                .collect()
        }

        fn finish(&self, id: i64, outcome: RunOutcome) {
            self.db
                .finish_check_run(id, outcome, Duration::from_millis(1500), After::Same, None)
                .unwrap();
        }
    }

    fn version() -> CodeVersion {
        CodeVersion {
            head: Some("c0".into()),
            branch: Some("NS-1".into()),
            tree: "t0".into(),
            dirty: true,
        }
    }

    fn result(position: usize, outcome: CheckOutcome) -> CheckResult {
        CheckResult {
            position,
            command: format!("cmd {position}"),
            outcome,
            exit_code: Some(position as i32),
            duration: Some(Duration::from_millis(20)),
            logged: true,
            truncated: position == 2,
        }
    }

    fn checks(conn: &Connection) {
        let broken: i64 = conn
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(broken, 0);
        let ok: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, "ok");
    }

    /// The migration 24 over a database of the 23 with data: nothing there changes.
    #[test]
    fn migration_24_is_additive_over_existing_data() {
        assert_eq!(MIGRATIONS[23], MIGRATION_24);
        for change in ["DROP ", "ALTER ", "UPDATE ", "INSERT "] {
            assert!(!MIGRATION_24.contains(change), "{change}");
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("db");
        let db = Db::open_with(&path, &MIGRATIONS[..23]).unwrap();
        let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
        let (ticket, _) = db
            .insert_ticket_reopening(project.id, "NS-1", false, "t", None)
            .unwrap();
        let agent = db
            .insert_agent(
                Owner::Ticket(ticket.id),
                "review",
                "codex",
                "s",
                "n",
                "NS-1",
                None,
            )
            .unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        let version: i64 = db
            .connection()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 26);
        assert_eq!(db.get_ticket(ticket.id).unwrap(), Some(ticket.clone()));
        assert_eq!(db.get_agent(agent.id).unwrap(), Some(agent));
        assert_eq!(db.last_check_run(ticket.id).unwrap(), None);
        checks(db.connection());
    }

    /// The migration 25 over a database of the 24 with runs and deliveries: what was there stays as
    /// it was, without a venv and not of an agent.
    #[test]
    fn migration_25_is_additive_over_existing_runs() {
        assert_eq!(MIGRATIONS[24], MIGRATION_25);
        for change in ["DROP ", "UPDATE ", "INSERT ", "RENAME "] {
            assert!(!MIGRATION_25.contains(change), "{change}");
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("db");
        let db = Db::open_with(&path, &MIGRATIONS[..24]).unwrap();
        let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
        let (ticket, _) = db
            .insert_ticket_reopening(project.id, "NS-1", false, "t", None)
            .unwrap();
        let agent = db
            .insert_agent(
                Owner::Ticket(ticket.id),
                "review",
                "codex",
                "s",
                "n",
                "NS-1",
                None,
            )
            .unwrap();
        db.connection()
            .execute_batch(
                "INSERT INTO check_runs (id, ticket_id, agent_id, purpose, started_at, outcome, \
                                         decision) \
                 VALUES (3, 1, 1, 'opening', '2026-12-28T10:00:00Z', 'passed', 'review'), \
                        (4, 1, 1, 'round', '2026-12-28T11:00:00Z', 'failed', NULL); \
                 INSERT INTO check_results (run_id, position, command, outcome) \
                 VALUES (3, 1, 'make test', 'passed'); \
                 INSERT INTO check_deliveries (usage_agent_id, run_id, kind, run_outcome, \
                                               delivered_at) \
                 SELECT id, 3, 'opening', 'passed', 'x' FROM usage_agents;",
            )
            .unwrap();
        let dump = |db: &Db| -> Vec<String> {
            ["check_results", "check_deliveries"]
                .iter()
                .map(|table| {
                    let sql = format!("SELECT * FROM {table}");
                    let mut stmt = db.connection().prepare(&sql).unwrap();
                    let columns = stmt.column_count();
                    let rows = stmt.query_map([], |r| {
                        (0..columns)
                            .map(|i| r.get::<_, rusqlite::types::Value>(i))
                            .collect::<Result<Vec<_>>>()
                    });
                    format!("{:?}", rows.unwrap().collect::<Vec<_>>())
                })
                .collect()
        };
        let before = dump(&db);
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(dump(&db), before);
        assert_eq!(db.get_agent(agent.id).unwrap(), Some(agent.clone()));
        let run = db.check_run(3).unwrap().unwrap();
        assert_eq!((run.venv, run.by_agent), (None, false));
        assert_eq!(run.agent_id, Some(agent.id));
        assert_eq!(run.decision, Some(Decision::Review));
        let waiting = db.tree_check_runs(&[project.id], &[]).unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!((waiting[0].0.id, waiting[0].0.venv), (4, None));
        let refused = |sql: &str| db.connection().execute(sql, []).is_err();
        assert!(refused("UPDATE check_runs SET venv = 'env'"));
        assert!(refused(
            "INSERT INTO check_requests (usage_agent_id, kind, requested_at) VALUES (1, 'x', 'x')"
        ));
        checks(db.connection());
    }

    /// The lists of the CHECKs are the keys of the enums, each key with its value back.
    #[test]
    fn the_checks_of_the_schema_are_the_keys_of_the_enums() {
        fn list(keys: Vec<&str>) -> String {
            format!("('{}')", keys.join("','"))
        }
        macro_rules! same {
            ($enum:ident, $column:literal, $times:literal) => {
                same!($enum, $column, $times, MIGRATION_24)
            };
            ($enum:ident, $column:literal, $times:literal, $migration:ident) => {
                let keys = list($enum::ALL.iter().map(|v| v.key()).collect());
                let check = format!("CHECK ({} IN {keys})", $column);
                assert_eq!($migration.matches(&check).count(), $times, "{check}");
                for value in $enum::ALL {
                    assert_eq!($enum::from_key(value.key()), Some(*value));
                }
                assert_eq!($enum::from_key("outro"), None);
            };
        }
        same!(Purpose, "purpose", 1);
        same!(RunOutcome, "outcome", 1);
        same!(CheckOutcome, "outcome", 1);
        same!(Decision, "decision", 1);
        same!(Delivery, "kind", 1);
        same!(Delivery, "kind", 1, MIGRATION_25);
        same!(Venv, "venv", 1, MIGRATION_25);
    }

    #[test]
    fn a_run_is_created_running_and_finished_with_its_results() {
        let w = world();
        let run = w.run(Purpose::Standalone, None);
        assert_eq!(run.outcome, RunOutcome::Running);
        assert_eq!(run.head.as_deref(), Some("c0"));
        assert_eq!(run.branch.as_deref(), Some("NS-1"));
        assert_eq!(run.tree.as_deref(), Some("t0"));
        assert!(run.dirty && !run.stale);
        assert_eq!((run.duration, run.decision), (None, None));
        assert_eq!(run.started_at.len(), "2026-12-28T10:00:00Z".len());
        assert!(run.started_at.ends_with('Z'));
        let results = [
            result(1, CheckOutcome::Passed),
            result(2, CheckOutcome::Failed),
        ];
        for result in &results {
            w.db.insert_check_result(run.id, result, Some("x.log"))
                .unwrap();
        }
        assert_eq!(w.db.check_results(run.id).unwrap(), results);
        w.db.finish_check_run(
            run.id,
            RunOutcome::Failed,
            Duration::from_millis(1500),
            After::Changed,
            Some("e"),
        )
        .unwrap();
        let run = w.db.last_check_run(w.ticket.id).unwrap().unwrap();
        assert_eq!(run.outcome, RunOutcome::Failed);
        assert_eq!(run.duration, Some(Duration::from_millis(1500)));
        assert!(run.stale, "the code changed during the run");
        assert_eq!(run.error.as_deref(), Some("e"));
        // Without a version of the code after it, the run has no known version any more.
        let run = w.run(Purpose::Standalone, None);
        w.db.finish_check_run(
            run.id,
            RunOutcome::Passed,
            Duration::ZERO,
            After::Unknown,
            None,
        )
        .unwrap();
        let run = w.db.last_check_run(w.ticket.id).unwrap().unwrap();
        assert_eq!((run.tree, run.stale), (None, false));
        // Without git, no version since the start.
        let run =
            w.db.insert_check_run(
                w.ticket.id,
                None,
                Purpose::Standalone,
                None,
                Some("git"),
                None,
            )
            .unwrap();
        assert_eq!((run.tree, run.error.as_deref()), (None, Some("git")));
        w.db.mark_check_run_stale(run.id).unwrap();
        assert!(w.db.check_run(run.id).unwrap().unwrap().stale);
    }

    /// The runs whose result still waits, whatever their state (one `running` that this nick does
    /// not run was interrupted): of a Review to open, and the last round of each agent, when the
    /// operator did not cancel it.
    #[test]
    fn the_pending_runs_are_the_ones_whose_result_waits() {
        let w = world();
        let agent = w.agent("s1");
        let first = w.run(Purpose::Opening, None).id;
        assert_eq!(w.pending(), [first]);
        w.finish(first, RunOutcome::Failed);
        assert_eq!(w.pending(), [first]);
        w.db.decide_check_run(first, Decision::Development).unwrap();
        assert_eq!(w.pending(), Vec::<i64>::new());
        let round = w.run(Purpose::Round, Some(agent)).id;
        assert_eq!(w.pending(), [round], "interrupted");
        w.finish(round, RunOutcome::Cancelled);
        assert_eq!(w.pending(), Vec::<i64>::new());
        let round = w.run(Purpose::Round, Some(agent)).id;
        w.finish(round, RunOutcome::TimedOut);
        assert_eq!(w.pending(), [round]);
        assert_eq!(
            w.db.last_check_run_of_agent(agent).unwrap().unwrap().id,
            round
        );
        // A newer round of the same agent takes the place of the one that waited.
        let newer = w.run(Purpose::Round, Some(agent)).id;
        assert_eq!(w.pending(), [newer]);
        w.finish(newer, RunOutcome::Passed);
        assert_eq!(w.pending(), [newer]);
        // Of another project: nothing.
        let other = w.db.insert_project("auto_scrum", "o", "/o").unwrap();
        assert!(w.db.tree_check_runs(&[other.id], &[]).unwrap().is_empty());
    }

    /// The agent that opened takes the run; deleting that agent keeps the run and the delivery,
    /// and never brings the node of the run back.
    #[test]
    fn a_linked_run_survives_its_agent_and_never_waits_again() {
        let w = world();
        let run = w.run(Purpose::Opening, None).id;
        w.finish(run, RunOutcome::Passed);
        let agent = w.agent("s1");
        w.db.record_opening(run, agent, true).unwrap();
        let linked = w.db.check_run(run).unwrap().unwrap();
        assert_eq!(
            (linked.agent_id, linked.decision),
            (Some(agent), Some(Decision::Review))
        );
        assert_eq!(w.pending(), Vec::<i64>::new());
        assert!(
            !w.db.delete_check_run(run).unwrap(),
            "of an agent: never deleted"
        );
        w.db.delete_agent(agent).unwrap();
        assert_eq!(w.db.check_run(run).unwrap().unwrap().agent_id, None);
        assert_eq!(w.pending(), Vec::<i64>::new());
        assert!(!w.db.delete_check_run(run).unwrap(), "already decided");
        let delivery: (i64, String, String) =
            w.db.connection()
                .query_row(
                    "SELECT d.run_id, d.kind, d.run_outcome FROM check_deliveries d \
                 JOIN usage_agents u ON u.id = d.usage_agent_id WHERE u.session_id = 's1'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
        assert_eq!(delivery, (run, "opening".into(), "passed".into()));
        checks(w.db.connection());
    }

    #[test]
    fn a_run_without_an_agent_is_deleted_with_its_results_and_a_project_takes_all() {
        let w = world();
        let run = w.run(Purpose::Opening, None).id;
        w.db.insert_check_result(run, &result(1, CheckOutcome::Cancelled), None)
            .unwrap();
        assert!(w.db.delete_check_run(run).unwrap());
        assert_eq!(w.db.check_run(run).unwrap(), None);
        assert!(w.db.check_results(run).unwrap().is_empty());
        assert!(!w.db.delete_check_run(run).unwrap());
        let run = w.run(Purpose::Opening, None).id;
        w.db.insert_check_result(run, &result(1, CheckOutcome::Passed), None)
            .unwrap();
        w.db.delete_project(w.project.id).unwrap();
        for table in ["check_runs", "check_results"] {
            let left: i64 =
                w.db.connection()
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                    .unwrap();
            assert_eq!(left, 0, "{table}");
        }
        checks(w.db.connection());
    }

    #[test]
    fn a_round_given_up_stays_as_cancelled_and_no_longer_waits() {
        let w = world();
        let agent = w.agent("s-1");
        let run = w.run(Purpose::Round, Some(agent));
        w.db.finish_check_run(
            run.id,
            RunOutcome::Failed,
            Duration::ZERO,
            After::Same,
            None,
        )
        .unwrap();
        assert_eq!(w.pending(), [run.id]);
        w.db.cancel_check_run(run.id).unwrap();
        assert_eq!(w.pending(), Vec::<i64>::new());
        let stored = w.db.check_run(run.id).unwrap().unwrap();
        assert_eq!(stored.outcome, RunOutcome::Cancelled);
    }

    /// The runs of the tree and their results come in two queries, however many projects and runs
    /// there are, and a live run that also waits comes once.
    #[test]
    fn the_runs_of_the_tree_take_two_queries() {
        static QUERIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let mut w = world();
        let mut projects = vec![w.project.id];
        let mut live = Vec::new();
        for i in 0..5 {
            let path = format!("/p{i}");
            let project = w.db.insert_project("auto_scrum", "p", &path).unwrap().id;
            projects.push(project);
            for j in 0..3 {
                let key = format!("X-{i}{j}");
                let ticket =
                    w.db.insert_ticket_reopening(project, &key, false, "t", None)
                        .unwrap()
                        .0;
                let run =
                    w.db.insert_check_run(ticket.id, None, Purpose::Opening, None, None, None)
                        .unwrap()
                        .id;
                for position in 1..=2 {
                    w.db.insert_check_result(run, &result(position, CheckOutcome::Passed), None)
                        .unwrap();
                }
                live.push(run);
            }
        }
        live.truncate(4);
        w.db.conn
            .trace_v2(
                rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|_: rusqlite::trace::TraceEvent<'_>| {
                    QUERIES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }),
            )
            .unwrap();
        let found = w.db.tree_check_runs(&projects, &live).unwrap();
        assert_eq!(QUERIES.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(found.len(), 15);
        assert!(found.iter().all(|(_, results)| results.len() == 2));
    }

    /// A delivery with no snapshot of the agent stores nothing: neither the link nor the decision.
    #[test]
    fn a_record_that_misses_a_part_changes_nothing() {
        let w = world();
        let agent = w.agent("s1");
        let opening = w.run(Purpose::Opening, None).id;
        let round = w.run(Purpose::Round, Some(agent)).id;
        w.db.connection()
            .execute("DELETE FROM usage_agents", [])
            .unwrap();
        assert!(w.db.record_opening(opening, agent, true).is_err());
        assert!(w.db.record_round(round, agent).is_err());
        for run in [opening, round] {
            assert_eq!(w.db.check_run(run).unwrap().unwrap().decision, None);
        }
        assert_eq!(w.db.check_run(opening).unwrap().unwrap().agent_id, None);
        // Without the summary in the prompt there is no delivery to store.
        w.db.record_opening(opening, agent, false).unwrap();
        assert!(w.db.record_round(999, agent).is_err());
    }

    impl World {
        /// Each request: its kind and the session of its agent.
        fn requests(&self) -> Vec<(String, String)> {
            let mut stmt = self
                .db
                .connection()
                .prepare(
                    "SELECT q.kind, u.session_id FROM check_requests q \
                     JOIN usage_agents u ON u.id = q.usage_agent_id ORDER BY q.id",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        }

        fn deliveries(&self) -> i64 {
            self.db
                .connection()
                .query_row("SELECT count(*) FROM check_deliveries", [], |r| r.get(0))
                .unwrap()
        }
    }

    // ---- the suite with a venv, or handed to the agent (NS-109) ----

    #[test]
    fn a_run_keeps_the_venv_it_used() {
        let w = world();
        for venv in [None, Some(Venv::Hidden), Some(Venv::Plain)] {
            let run =
                w.db.insert_check_run(w.ticket.id, None, Purpose::Standalone, None, None, venv)
                    .unwrap();
            assert_eq!(run.venv, venv);
            assert_eq!(w.db.check_run(run.id).unwrap().unwrap().venv, venv);
        }
    }

    /// The run handed to the agent no longer waits, says so, and is no delivery; the request
    /// outlives the agent.
    #[test]
    fn a_suite_handed_to_the_agent_is_a_request_and_no_delivery() {
        let w = world();
        let opening = w.run(Purpose::Opening, None).id;
        w.finish(opening, RunOutcome::Failed);
        let agent = w.agent("s1");
        w.db.record_request(Some(opening), agent, Delivery::Opening, true)
            .unwrap();
        let run = w.db.check_run(opening).unwrap().unwrap();
        assert_eq!(
            (run.agent_id, run.decision, run.by_agent, run.outcome),
            (
                Some(agent),
                Some(Decision::Review),
                true,
                RunOutcome::Failed
            )
        );
        let round = w.run(Purpose::Round, Some(agent)).id;
        assert_eq!(w.pending(), [round], "interrupted");
        w.db.record_request(Some(round), agent, Delivery::Round, true)
            .unwrap();
        assert_eq!(w.pending(), Vec::<i64>::new());
        assert!(w.db.check_run(round).unwrap().unwrap().by_agent);
        // "Abrir sem a suíte": no run at all.
        let other = w.agent("s2");
        w.db.record_request(None, other, Delivery::Opening, true)
            .unwrap();
        w.db.delete_agent(agent).unwrap();
        let expected = [("opening", "s1"), ("round", "s1"), ("opening", "s2")];
        assert_eq!(
            w.requests(),
            expected.map(|(kind, session)| (kind.to_string(), session.to_string()))
        );
        assert_eq!(w.deliveries(), 0);
        checks(w.db.connection());
    }

    /// The result and the request are told apart: only the second is of the agent.
    #[test]
    fn a_result_given_to_the_review_is_not_of_the_agent() {
        let w = world();
        let run = w.run(Purpose::Opening, None).id;
        w.finish(run, RunOutcome::Failed);
        let agent = w.agent("s1");
        w.db.record_opening(run, agent, true).unwrap();
        assert!(!w.db.check_run(run).unwrap().unwrap().by_agent);
        assert_eq!((w.deliveries(), w.requests().len()), (1, 0));
    }

    /// The decision, the mark and the request, or nothing.
    #[test]
    fn a_request_not_stored_changes_nothing() {
        let w = world();
        let agent = w.agent("s1");
        let run = w.run(Purpose::Opening, None).id;
        w.db.connection()
            .execute("DELETE FROM usage_agents", [])
            .unwrap();
        for with in [Some(run), None] {
            assert!(
                w.db.record_request(with, agent, Delivery::Opening, true)
                    .is_err()
            );
        }
        let same = w.db.check_run(run).unwrap().unwrap();
        assert_eq!(
            (same.decision, same.by_agent, same.agent_id),
            (None, false, None)
        );
        assert!(
            w.db.record_request(Some(999), agent, Delivery::Opening, false)
                .is_err()
        );
        // The template of a variant without the block: handed over, with no request.
        w.db.record_request(Some(run), agent, Delivery::Opening, false)
            .unwrap();
        assert!(w.db.check_run(run).unwrap().unwrap().by_agent);
        assert!(w.requests().is_empty());
    }
}
