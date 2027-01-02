//! NS-108: what each Development agent received back (`development_deliveries`) and what the
//! rule of `giveback.rs` reads.

use rusqlite::{OptionalExtension, Result, params};
use std::collections::BTreeMap;

use super::Db;
use super::checks::one_row;
use crate::checks::{Decision, Run, RunOutcome};
use crate::giveback::{Delivery, Received, Round, is_conclusive};

/// A message that reached a Development agent.
#[derive(Debug, Clone, Copy)]
pub struct NewDelivery<'a> {
    pub agent: i64,
    pub kind: Delivery,
    pub run: Option<i64>,
    pub review: Option<&'a Round>,
    /// The size of the context of the agent then; `None` without data or in a new agent.
    pub context: Option<i64>,
}

impl Db {
    /// The last run of the ticket `ticket` that says something about the code
    /// (`giveback::is_conclusive`).
    pub fn last_conclusive_check_run(&self, ticket: i64) -> Result<Option<Run>> {
        let conclusive: Vec<String> = RunOutcome::ALL
            .iter()
            .filter(|outcome| is_conclusive(**outcome))
            .map(|outcome| format!("'{}'", outcome.key()))
            .collect();
        let filter = format!(
            "WHERE ticket_id = ?1 AND outcome IN ({}) ORDER BY id DESC LIMIT 1",
            conclusive.join(",")
        );
        self.one_check_run(&filter, ticket)
    }

    /// When a Review of the ticket `ticket` was last asked for: the opening of an agent, a result
    /// given to one or a suite one was asked to run. A request typed in the terminal is not known.
    pub fn last_review_request(&self, ticket: i64) -> Result<Option<String>> {
        self.conn
            .query_row(
                "WITH reviews AS (SELECT id, opened_at FROM usage_agents \
                                  WHERE ticket_id = ?1 AND stage = 'review') \
                 SELECT at FROM (SELECT opened_at AS at FROM reviews \
                     UNION ALL SELECT d.delivered_at FROM check_deliveries d \
                               JOIN reviews r ON r.id = d.usage_agent_id \
                     UNION ALL SELECT q.requested_at FROM check_requests q \
                               JOIN reviews r ON r.id = q.usage_agent_id) \
                 ORDER BY julianday(at) DESC LIMIT 1",
                [ticket],
                |row| row.get(0),
            )
            .optional()
    }

    /// Receipts and last delivery ID per surviving agent of this ticket.
    pub fn development_received_by_agent(
        &self,
        ticket: i64,
    ) -> Result<BTreeMap<i64, (Received, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, d.id, d.run_id, d.review_at FROM development_deliveries d
             JOIN usage_agents u ON u.id = d.usage_agent_id
             JOIN agents a ON a.id = u.agent_id WHERE a.ticket_id = ?1",
        )?;
        let mut rows = stmt.query([ticket])?;
        let mut result = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let delivery: i64 = row.get(1)?;
            let (received, last) = result
                .entry(row.get(0)?)
                .or_insert_with(|| (Received::default(), delivery));
            *last = delivery.max(*last);
            received.runs.extend(row.get::<_, Option<i64>>(2)?);
            received.reviews.extend(row.get::<_, Option<String>>(3)?);
        }
        Ok(result)
    }

    /// Only the latest main call across sessions counts, even when its size is unknown.
    pub fn agent_contexts(&self, ticket: i64) -> Result<BTreeMap<i64, i64>> {
        let mut stmt = self.conn.prepare(
            "WITH calls AS (
                 SELECT a.id, c.context, ROW_NUMBER() OVER (
                     PARTITION BY a.id ORDER BY julianday(c.at) DESC, c.id DESC
                 ) AS position
                 FROM usage_calls c
                 JOIN usage_sessions s ON s.id = c.usage_session_id
                 JOIN usage_agents u ON u.id = s.usage_agent_id
                 JOIN agents a ON a.id = u.agent_id
                 WHERE a.ticket_id = ?1 AND c.subagent = 0
             )
             SELECT id, context FROM calls WHERE position = 1 AND context IS NOT NULL",
        )?;
        stmt.query_map([ticket], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }

    /// The message `delivery` reached its agent: it is stored with the decision of its run, unless
    /// that run was already decided.
    pub fn insert_development_delivery(&self, delivery: &NewDelivery) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        one_row(tx.execute(
            "INSERT INTO development_deliveries (usage_agent_id, kind, has_checks, run_id, \
                                                 review_round, review_at, context, delivered_at) \
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, strftime('%Y-%m-%dT%H:%M:%fZ', 'now') \
             FROM usage_agents WHERE agent_id = ?1",
            params![
                delivery.agent,
                delivery.kind.key(),
                delivery.run.is_some(),
                delivery.run,
                delivery.review.map(|round| round.number as i64),
                delivery.review.map(|round| round.at.as_str()),
                delivery.context
            ],
        )?)?;
        if let Some(run) = delivery.run {
            tx.execute(
                "UPDATE check_runs SET decision = ?2 WHERE id = ?1 AND decision IS NULL",
                params![run, Decision::Development.key()],
            )?;
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{After, Purpose};
    use crate::db::migrations::{MIGRATION_26, MIGRATIONS};
    use crate::db::{Owner, Ticket};
    use std::time::Duration;

    struct World {
        _tmp: tempfile::TempDir,
        db: Db,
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
            ticket,
        }
    }

    impl World {
        fn agent(&self, stage: &str, session: &str) -> i64 {
            let owner = Owner::Ticket(self.ticket.id);
            self.db
                .insert_agent(owner, stage, "claude", session, "n", "NS-1", None)
                .unwrap()
                .id
        }

        fn run(&self, outcome: RunOutcome) -> i64 {
            let run = self
                .db
                .insert_check_run(self.ticket.id, None, Purpose::Opening, None, None, None)
                .unwrap();
            if outcome != RunOutcome::Running {
                self.db
                    .finish_check_run(run.id, outcome, Duration::from_secs(1), After::Same, None)
                    .unwrap();
            }
            run.id
        }

        fn sql(&self, sql: &str) {
            self.db.connection().execute_batch(sql).unwrap();
        }

        fn text(&self, sql: &str) -> String {
            self.db
                .connection()
                .query_row(sql, [], |r| r.get(0))
                .unwrap()
        }

        fn give(&self, agent: i64, run: Option<i64>, review: Option<&Round>) -> Result<()> {
            self.db.insert_development_delivery(&NewDelivery {
                agent,
                kind: Delivery::Pasted,
                run,
                review,
                context: Some(10),
            })
        }
    }

    fn round(number: usize, at: &str) -> Round {
        Round {
            number,
            at: at.into(),
            severity: [1, 0, 0],
        }
    }

    const COUNT: &str = "SELECT CAST(count(*) AS TEXT) FROM development_deliveries";

    #[test]
    fn the_last_conclusive_run_of_a_ticket() {
        let w = world();
        assert_eq!(w.db.last_conclusive_check_run(w.ticket.id).unwrap(), None);
        let last = || {
            w.db.last_conclusive_check_run(w.ticket.id)
                .unwrap()
                .map(|run| run.id)
        };
        for outcome in [RunOutcome::Failed, RunOutcome::Passed, RunOutcome::TimedOut] {
            let run = w.run(outcome);
            assert_eq!(last(), Some(run));
            for other in [
                RunOutcome::Running,
                RunOutcome::Cancelled,
                RunOutcome::Error,
            ] {
                w.run(other);
                assert_eq!(last(), Some(run), "{other:?}");
            }
        }
    }

    /// The last request is the latest instant of the openings of the Reviews, of the results given
    /// to them and of the suites they were asked to run (NS-109).
    #[test]
    fn the_last_request_to_the_review() {
        let w = world();
        let last = || w.db.last_review_request(w.ticket.id).unwrap();
        w.agent("development", "dev");
        assert_eq!(last(), None);
        let review = w.agent("review", "rev");
        w.sql("UPDATE usage_agents SET opened_at='2026-12-29T10:00:00Z'");
        assert_eq!(last().as_deref(), Some("2026-12-29T10:00:00Z"));
        let run = w.run(RunOutcome::Passed);
        w.db.record_opening(run, review, true).unwrap();
        // As text, "…00.5Z" < "…00Z".
        w.sql("UPDATE check_deliveries SET delivered_at='2026-12-29T10:00:00.5Z'");
        assert_eq!(last().as_deref(), Some("2026-12-29T10:00:00.5Z"));
        w.db.record_request(None, review, crate::checks::Delivery::Round, true)
            .unwrap();
        w.sql("UPDATE check_requests SET requested_at='2026-12-29T11:00:00Z'");
        assert_eq!(last().as_deref(), Some("2026-12-29T11:00:00Z"));
        // It outlives the agent.
        w.sql("DELETE FROM agents");
        assert_eq!(last().as_deref(), Some("2026-12-29T11:00:00Z"));
    }

    #[test]
    fn a_delivery_is_of_one_agent_and_outlives_it() {
        let w = world();
        let (a, b) = (w.agent("development", "a"), w.agent("development", "b"));
        let run = w.run(RunOutcome::Failed);
        assert_eq!(
            w.db.development_received_by_agent(w.ticket.id)
                .unwrap()
                .len(),
            0
        );
        w.give(a, Some(run), Some(&round(2, "2026-12-29T10:00:00Z")))
            .unwrap();
        let received = Received {
            runs: [run].into(),
            reviews: ["2026-12-29T10:00:00Z".to_string()].into(),
        };
        assert_eq!(
            w.db.development_received_by_agent(w.ticket.id).unwrap()[&a].0,
            received
        );
        assert!(
            !w.db
                .development_received_by_agent(w.ticket.id)
                .unwrap()
                .contains_key(&b)
        );
        let decision = w.db.check_run(run).unwrap().unwrap().decision;
        assert_eq!(decision, Some(Decision::Development));

        let row = "SELECT kind||'|'||has_checks||'|'||review_round||'|'||review_at||'|'||context\
                   ||'|'||coalesce(run_id,'-') FROM development_deliveries";
        let after = |run: &str| format!("pasted|1|2|2026-12-29T10:00:00Z|10|{run}");
        assert_eq!(w.text(row), after(&run.to_string()));
        w.sql("DELETE FROM agents");
        assert_eq!(w.text(row), after(&run.to_string()), "the agent is gone");
        w.sql("DELETE FROM check_runs");
        assert_eq!(w.text(row), after("-"));
        w.sql("DELETE FROM usage_agents");
        assert_eq!(w.text(COUNT), "0");
    }

    #[test]
    fn receipts_follow_delivery_order_per_ticket() {
        let w = world();
        let a = w.agent("development", "a");
        let b = w.agent("development", "b");
        let ticket =
            w.db.insert_ticket_reopening(w.ticket.project_id, "NS-2", false, "t", None)
                .unwrap()
                .0;
        let c =
            w.db.insert_agent(
                Owner::Ticket(ticket.id),
                "development",
                "claude",
                "c",
                "n",
                "NS-2",
                None,
            )
            .unwrap()
            .id;
        for (n, id) in [a, b, a, c].into_iter().enumerate() {
            w.give(id, None, Some(&round(n, &n.to_string()))).unwrap();
        }
        let read = || w.db.development_received_by_agent(w.ticket.id).unwrap();
        let rows = read();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[&a].0.reviews, ["0".into(), "2".into()].into());
        assert_eq!(rows[&b].0.reviews, ["1".into()].into());
        assert!(rows[&a].1 > rows[&b].1);
        w.sql(&format!("DELETE FROM agents WHERE id={a}"));
        assert_eq!(read().len(), 1);
        assert!(read().contains_key(&b));
    }

    /// A run already decided keeps its decision; a delivery that cannot be stored leaves nothing.
    #[test]
    fn the_decision_is_only_written_with_the_delivery() {
        let w = world();
        let dev = w.agent("development", "dev");
        let given = w.run(RunOutcome::Failed);
        w.db.decide_check_run(given, Decision::Review).unwrap();
        w.give(dev, Some(given), None).unwrap();
        let decision = |run: i64| w.db.check_run(run).unwrap().unwrap().decision;
        assert_eq!(decision(given), Some(Decision::Review));

        let run = w.run(RunOutcome::Failed);
        assert!(w.give(999, Some(run), None).is_err(), "no such agent");
        assert!(w.give(dev, Some(999), None).is_err(), "no such run");
        assert!(w.give(dev, None, None).is_err(), "nothing given");
        assert_eq!(decision(run), None);
        assert_eq!(w.text(COUNT), "1");
    }

    /// The size of now: of the last call out of a subagent, in every session of the agent, and
    /// never the peak.
    #[test]
    fn the_context_of_an_agent_is_the_one_of_its_last_call() {
        let w = world();
        let dev = w.agent("development", "dev");
        let other = w.agent("development", "other");
        assert_eq!(
            w.db.agent_contexts(w.ticket.id).unwrap().get(&dev).copied(),
            None
        );
        w.sql(
            "INSERT INTO usage_sessions(id,engine,session_id,usage_agent_id,project_name,
             project_path,attribution,status,reader_version,read_at)
             SELECT s.n,'claude','s'||s.n,(SELECT id FROM usage_agents WHERE session_id=s.a),'p',
             '/p','agent','ok',2,'t'
             FROM (SELECT 1 n,'dev' a UNION ALL SELECT 2,'dev' UNION ALL SELECT 3,'other') s;
             INSERT INTO usage_calls(usage_session_id,engine,call_key,at,context,subagent) VALUES
             (1,'claude','a','2026-12-29T10:00:00Z',298000,0),
             (2,'claude','b','2026-12-29T10:00:00.500Z',40000,0),
             (1,'claude','c','2026-12-29T09:00:00Z',90000,0),
             (2,'claude','d','2026-12-29T11:00:00Z',7,1),
             (3,'claude','f','2026-12-29T13:00:00Z',5,0);",
        );
        assert_eq!(
            w.db.agent_contexts(w.ticket.id).unwrap().get(&dev).copied(),
            Some(40_000)
        );
        assert_eq!(w.db.agent_contexts(w.ticket.id).unwrap()[&other], 5);
        assert!(w.db.agent_contexts(w.ticket.id + 1).unwrap().is_empty());
        // A last call with no size is no data: never the size of an older one.
        w.sql(
            "INSERT INTO usage_calls(usage_session_id,engine,call_key,at,context,subagent) VALUES
             (1,'claude','g','2026-12-29T11:30:00Z',298000,0),
             (2,'claude','e','2026-12-29T12:00:00Z',NULL,0);",
        );
        assert_eq!(
            w.db.agent_contexts(w.ticket.id).unwrap().get(&dev).copied(),
            None
        );
    }

    /// F5: the last time the code may have changed for a ticket is the opening of a Development or
    /// a delivery to one, by the instant; without deliveries, the opening.
    #[test]
    fn a_delivery_counts_as_the_last_development() {
        let w = world();
        let dev = w.agent("development", "dev");
        w.agent("review", "rev");
        w.sql("UPDATE usage_agents SET opened_at='2026-12-29T10:00:00Z'");
        let last = || {
            let last = w.db.last_development("/p", "NS-1").unwrap();
            let owner = ("/p".to_string(), "NS-1".to_string());
            let collected = w.db.collection().unwrap().corrections;
            assert_eq!(collected.get(&owner), last.as_ref());
            last.unwrap()
        };
        assert_eq!(last(), "2026-12-29T10:00:00Z");
        w.give(dev, None, Some(&round(1, "t"))).unwrap();
        w.sql("UPDATE development_deliveries SET delivered_at='2026-12-29T10:00:00.5Z'");
        assert_eq!(last(), "2026-12-29T10:00:00.5Z");
        w.sql("UPDATE development_deliveries SET delivered_at='2026-12-29T09:00:00Z'");
        assert_eq!(last(), "2026-12-29T10:00:00Z");
        assert_eq!(w.db.last_development("/p", "NS-2").unwrap(), None);
    }

    /// The lists of the CHECK are the keys of the enum, and a delivery always has something.
    #[test]
    fn the_schema_refuses_what_is_no_delivery() {
        let w = world();
        w.agent("development", "dev");
        let run = w.run(RunOutcome::Failed);
        let insert =
            |kind: &str, has: i64, run: Option<i64>, round: Option<i64>, at: Option<&str>| {
                w.db.connection().execute(
                    "INSERT INTO development_deliveries
                 (usage_agent_id,kind,has_checks,run_id,review_round,review_at,delivered_at)
                 SELECT id,?1,?2,?3,?4,?5,'t' FROM usage_agents",
                    params![kind, has, run, round, at],
                )
            };
        for kind in Delivery::ALL {
            insert(kind.key(), 1, Some(run), None, None).unwrap();
        }
        let list: Vec<String> = Delivery::ALL
            .iter()
            .map(|kind| format!("'{}'", kind.key()))
            .collect();
        assert!(MIGRATION_26.contains(&format!("kind IN ({})", list.join(","))));
        insert("pasted", 0, None, Some(1), Some("t")).unwrap();
        for (kind, has, round, at) in [
            ("round", 1, None, None),
            ("pasted", 2, None, None),
            ("pasted", 0, None, None),
            ("pasted", 1, Some(1), None),
            ("pasted", 1, None, Some("t")),
        ] {
            assert!(insert(kind, has, None, round, at).is_err(), "{kind} {has}");
        }
    }

    /// The migration 26 over a database of the 25 with data: nothing there changes.
    #[test]
    fn migrations_26_and_27_are_additive_over_existing_data() {
        assert_eq!(MIGRATIONS[25], MIGRATION_26);
        for change in ["DROP ", "ALTER ", "UPDATE ", "INSERT "] {
            assert!(!MIGRATION_26.contains(change), "{change}");
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("db");
        let db = Db::open_with(&path, &MIGRATIONS[..25]).unwrap();
        db.insert_project("auto_scrum", "p", "/p").unwrap();
        let (ticket, _) = db
            .insert_ticket_reopening(1, "NS-1", false, "t", None)
            .unwrap();
        let owner = Owner::Ticket(ticket.id);
        let agent = db
            .insert_agent(owner, "development", "codex", "s", "n", "NS-1", None)
            .unwrap();
        db.connection()
            .execute_batch(
                "INSERT INTO check_runs (id, ticket_id, purpose, started_at, outcome, decision) \
                 VALUES (3, 1, 'opening', '2026-12-28T10:00:00Z', 'failed', 'development');",
            )
            .unwrap();
        let before = db.check_run(3).unwrap();
        drop(db);
        let db = Db::open_with(&path, &MIGRATIONS[..26]).unwrap();
        db.connection()
            .execute_batch(
                "INSERT INTO usage_sessions(engine,session_id,project_name,project_path,
                 attribution,status,reader_version,read_at)
                 VALUES('codex','s','p','/p','none','ok',1,'t');
                 INSERT INTO review_rounds VALUES(1,'t','approved',0,1,2,'ok',1,'n');",
            )
            .unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.check_run(3).unwrap(), before);
        assert_eq!(db.get_ticket(ticket.id).unwrap(), Some(ticket.clone()));
        assert_eq!(
            db.development_received_by_agent(ticket.id).unwrap().len(),
            0
        );
        assert_eq!(db.get_agent(agent.id).unwrap(), Some(agent));
        let conn = db.connection();
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("PRAGMA user_version"), 27);
        assert_eq!(
            count(
                "SELECT count(*) FROM usage_agents WHERE session_id='s' AND run_model IS NULL AND run_effort IS NULL"
            ),
            1
        );
        assert_eq!(
            count(
                "SELECT count(*) FROM review_rounds WHERE low=2 AND escaped IS NULL AND introduced IS NULL"
            ),
            1
        );
        assert_eq!(count("SELECT count(*) FROM pragma_foreign_key_check"), 0);
        let ok: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, "ok");
    }
}
