//! NS-105: the rounds and the runs of the controlled repetition (`repetition_rounds`,
//! `repetition_runs`, migration 18). They are not consumption of the project nor of a ticket:
//! nothing here writes in `usage_sessions` nor `usage_calls`. Each write is a short transaction,
//! so the TUI and `nick repeticao` can share the database (its `busy_timeout`).

use super::Db;
use crate::agents::AgentState;
use crate::usage::QuotaSample;
use crate::variants::Variant;
use rusqlite::{OptionalExtension, Result, params};

/// A round about to start.
#[derive(Debug, Clone, PartialEq)]
pub struct NewRound<'a> {
    pub project_path: &'a str,
    pub case_name: &'a str,
    pub case_fingerprint: &'a str,
    /// `po`, `tech_leader` or `review`.
    pub kind: &'a str,
    /// `claude` or `codex`.
    pub engine: &'a str,
    pub state_sha: &'a str,
    pub base_sha: &'a str,
    pub estimate_pp: Option<f64>,
    pub run_limit: Option<i64>,
    /// UTC, `AAAA-MM-DDTHH:MM:SSZ`.
    pub started_at: &'a str,
}

/// A run about to start. Its output goes to `<output_root>/run-<id>`, a neutral name (no
/// variant) so the NS-106 can hide who made each output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRun<'a> {
    pub round_id: i64,
    /// `None`: the default.
    pub variant_id: Option<i64>,
    pub repetition: i64,
    pub output_root: &'a str,
    pub started_at: &'a str,
}

/// What a run gave: the result, the session, the consumption (`None`: no data) and the quota.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Finished {
    pub finished_at: String,
    /// The fingerprint of the final prompt (`variants::fnv1a`); empty when it was not rendered.
    pub prompt_fingerprint: String,
    /// `ok`, `failed`, `timeout` or `stopped`.
    pub result: String,
    pub reason: Option<String>,
    pub session_id: Option<String>,
    pub input: Option<i64>,
    pub cache: Option<i64>,
    pub output: Option<i64>,
    pub peak: Option<i64>,
    pub calls: Option<i64>,
    pub tokens: Option<i64>,
    pub partial: bool,
    pub quota_before: Option<f64>,
    pub quota_after: Option<f64>,
    pub quota_resets_at: Option<i64>,
    pub quota_used: Option<f64>,
}

/// The last round of a case, for the list of `nick repeticao <projeto>`.
#[derive(Debug, Clone, PartialEq)]
pub struct LastRound {
    pub started_at: String,
    /// `started_at` in seconds since the epoch.
    pub started_epoch: Option<i64>,
    /// `running` (a round whose process died, shown as `interrompida`), `done`, `stopped`,
    /// `failed`.
    pub status: String,
    pub case_fingerprint: String,
    pub run_limit: Option<i64>,
    /// Runs with `ok`.
    pub ok: i64,
    /// Runs recorded.
    pub runs: i64,
}

/// A finished run of the repetition, for the estimate and the spending of the quota.
#[derive(Debug, Clone, PartialEq)]
pub struct PastRun {
    pub case_fingerprint: String,
    pub kind: String,
    /// The fingerprint of its variant (`None`: the default).
    pub variant_fingerprint: Option<String>,
    pub result: Option<String>,
    pub quota_used: Option<f64>,
    pub quota_resets_at: Option<i64>,
    /// `finished_at` in seconds since the epoch.
    pub finished_at: Option<i64>,
}

impl Db {
    /// Records the round about to start (`running`) and gives its id. Before it, a round of the
    /// same case of the same project left `running` (its process died) becomes `stopped`, and so
    /// do its runs without a result, in the same transaction.
    pub fn repetition_start_round(&self, r: &NewRound) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE repetition_runs SET result = 'stopped', reason = 'rodada interrompida', \
                    finished_at = coalesce(finished_at, ?3) \
             WHERE result IS NULL AND round_id IN (SELECT id FROM repetition_rounds \
                   WHERE project_path = ?1 AND case_name = ?2 AND status = 'running')",
            params![r.project_path, r.case_name, r.started_at],
        )?;
        tx.execute(
            "UPDATE repetition_rounds SET status = 'stopped', finished_at = ?3 \
             WHERE project_path = ?1 AND case_name = ?2 AND status = 'running'",
            params![r.project_path, r.case_name, r.started_at],
        )?;
        let id = tx.query_row(
            "INSERT INTO repetition_rounds (project_path, case_name, case_fingerprint, type, \
             engine, state_sha, base_sha, estimate_pp, run_limit, started_at, status) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'running') RETURNING id",
            params![
                r.project_path,
                r.case_name,
                r.case_fingerprint,
                r.kind,
                r.engine,
                r.state_sha,
                r.base_sha,
                r.estimate_pp,
                r.run_limit,
                r.started_at
            ],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Ends the round `id` with `status` (`done`, `stopped` or `failed`).
    pub fn repetition_finish_round(&self, id: i64, status: &str, finished_at: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE repetition_rounds SET status = ?2, finished_at = ?3 WHERE id = ?1",
            params![id, status, finished_at],
        )?;
        Ok(())
    }

    /// Records the version of a variant of a round (the upsert of the NS-91) and gives its id.
    pub fn repetition_variant(&self, project_path: &str, v: &Variant) -> Result<i64> {
        super::variants::upsert(&self.conn, project_path, v)
    }

    /// Records the run about to start and gives its id and its output dir
    /// (`<output_root>/run-<id>`).
    pub fn repetition_start_run(&self, r: &NewRun) -> Result<(i64, String)> {
        let tx = self.conn.unchecked_transaction()?;
        let id: i64 = tx.query_row(
            "INSERT INTO repetition_runs (round_id, variant_id, repetition, prompt_fingerprint, \
             output_dir, started_at) VALUES (?1, ?2, ?3, '', '', ?4) RETURNING id",
            params![r.round_id, r.variant_id, r.repetition, r.started_at],
            |row| row.get(0),
        )?;
        let dir = format!("{}/run-{id}", r.output_root.trim_end_matches('/'));
        tx.execute(
            "UPDATE repetition_runs SET output_dir = ?2 WHERE id = ?1",
            params![id, dir],
        )?;
        tx.commit()?;
        Ok((id, dir))
    }

    /// Ends the run `id` with what it gave.
    pub fn repetition_finish_run(&self, id: i64, f: &Finished) -> Result<()> {
        self.conn.execute(
            "UPDATE repetition_runs SET finished_at = ?2, result = ?3, reason = ?4, \
             session_id = ?5, input = ?6, cache = ?7, output = ?8, peak = ?9, calls = ?10, \
             tokens = ?11, partial = ?12, quota_before = ?13, quota_after = ?14, \
             quota_resets_at = ?15, quota_used = ?16, prompt_fingerprint = ?17 WHERE id = ?1",
            params![
                id,
                f.finished_at,
                f.result,
                f.reason,
                f.session_id,
                f.input,
                f.cache,
                f.output,
                f.peak,
                f.calls,
                f.tokens,
                f.partial,
                f.quota_before,
                f.quota_after,
                f.quota_resets_at,
                f.quota_used,
                f.prompt_fingerprint
            ],
        )?;
        Ok(())
    }

    /// The last round of the case `case_name` of `project_path`.
    pub fn repetition_last_round(
        &self,
        project_path: &str,
        case_name: &str,
    ) -> Result<Option<LastRound>> {
        self.conn
            .query_row(
                "SELECT r.started_at, r.status, r.case_fingerprint, r.run_limit, \
                        (SELECT count(*) FROM repetition_runs WHERE round_id = r.id AND result = 'ok'), \
                        (SELECT count(*) FROM repetition_runs WHERE round_id = r.id), \
                        CAST(strftime('%s', r.started_at) AS INTEGER) \
                 FROM repetition_rounds r WHERE r.project_path = ?1 AND r.case_name = ?2 \
                 ORDER BY r.id DESC LIMIT 1",
                params![project_path, case_name],
                |row| {
                    Ok(LastRound {
                        started_at: row.get(0)?,
                        status: row.get(1)?,
                        case_fingerprint: row.get(2)?,
                        run_limit: row.get(3)?,
                        ok: row.get(4)?,
                        runs: row.get(5)?,
                        started_epoch: row.get(6)?,
                    })
                },
            )
            .optional()
    }

    /// Every finished run of the repetition with the engine `engine`, oldest first.
    pub fn repetition_history(&self, engine: &str) -> Result<Vec<PastRun>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.case_fingerprint, r.type, v.fingerprint, x.result, x.quota_used, \
                    x.quota_resets_at, CAST(strftime('%s', x.finished_at) AS INTEGER) \
             FROM repetition_runs x JOIN repetition_rounds r ON r.id = x.round_id \
             LEFT JOIN variants v ON v.id = x.variant_id \
             WHERE r.engine = ?1 AND x.finished_at IS NOT NULL ORDER BY x.id",
        )?;
        stmt.query_map([engine], |row| {
            Ok(PastRun {
                case_fingerprint: row.get(0)?,
                kind: row.get(1)?,
                variant_fingerprint: row.get(2)?,
                result: row.get(3)?,
                quota_used: row.get(4)?,
                quota_resets_at: row.get(5)?,
                finished_at: row.get(6)?,
            })
        })?
        .collect()
    }

    /// The samples of the quota of `engine` in the window of `window_minutes`, as
    /// `(used_percent, resets_at, sampled_at)`, the newest sampled first.
    pub fn quota_samples(
        &self,
        engine: &str,
        window_minutes: i64,
    ) -> Result<Vec<(f64, i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT used_percent, resets_at, sampled_at FROM usage_quotas \
             WHERE engine = ?1 AND window_minutes = ?2 \
             ORDER BY julianday(sampled_at) DESC, used_percent DESC",
        )?;
        stmt.query_map(params![engine, window_minutes], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect()
    }

    /// The newest sample of the quota of `engine` in the window of `window_minutes`, with its
    /// `sampled_at` in seconds since the epoch.
    pub fn last_quota(
        &self,
        engine: &str,
        window_minutes: i64,
    ) -> Result<Option<(QuotaSample, Option<i64>)>> {
        self.conn
            .query_row(
                "SELECT window_minutes, used_percent, resets_at, sampled_at, \
                        CAST(strftime('%s', sampled_at) AS INTEGER) FROM usage_quotas \
                 WHERE engine = ?1 AND window_minutes = ?2 \
                 ORDER BY julianday(sampled_at) DESC, used_percent DESC LIMIT 1",
                params![engine, window_minutes],
                |row| {
                    Ok((
                        QuotaSample {
                            window_minutes: row.get(0)?,
                            used_percent: row.get(1)?,
                            resets_at: row.get(2)?,
                            sampled_at: row.get(3)?,
                        },
                        row.get(4)?,
                    ))
                },
            )
            .optional()
    }

    /// Records the samples of the quota of a rollout (the `save_quota` of the NS-90).
    pub fn save_quota_samples(&self, engine: &str, samples: &[QuotaSample]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for q in samples {
            super::usage::save_quota(&tx, engine, q)?;
        }
        tx.commit()
    }

    /// Whether the TUI has a live Codex agent (its runs would spend the same quota). The plan
    /// said `ended_at IS NULL`; `agents` has no such column: a live agent is `state = 'active'`.
    pub fn codex_agent_active(&self) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM agents WHERE state = ?1 AND engine = 'codex')",
            [AgentState::Active.key()],
            |row| row.get(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Engine, Stage};
    use crate::db::Owner;
    use crate::db::migrations::MIGRATIONS;

    #[test]
    fn the_last_round_of_a_case_is_found_by_an_index() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let plan: Vec<String> = db
            .conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM repetition_rounds \
                 WHERE project_path = '/p' AND case_name = 'c' ORDER BY id DESC LIMIT 1",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            plan.iter().any(|step| step.starts_with("SEARCH")
                && step.contains("INDEX repetition_rounds_by_case")),
            "{plan:?}"
        );
    }

    fn round<'a>(case: &'a str, at: &'a str) -> NewRound<'a> {
        NewRound {
            project_path: "/p",
            case_name: case,
            case_fingerprint: "f1",
            kind: "review",
            engine: "codex",
            state_sha: "aaa",
            base_sha: "bbb",
            estimate_pp: Some(1.5),
            run_limit: None,
            started_at: at,
        }
    }

    fn run(round_id: i64, variant_id: Option<i64>, at: &str) -> NewRun<'_> {
        NewRun {
            round_id,
            variant_id,
            repetition: 1,
            output_root: "/s/repeticao/",
            started_at: at,
        }
    }

    fn variant() -> Variant {
        Variant {
            name: "sonnet-medio".into(),
            engine: Engine::Codex,
            stages: vec![Stage::Review],
            model: "m".into(),
            effort: String::new(),
            templates: Default::default(),
            alternate: false,
        }
    }

    fn ok(at: &str, used: f64, resets: i64) -> Finished {
        Finished {
            finished_at: at.into(),
            result: "ok".into(),
            input: Some(10),
            cache: Some(20),
            output: Some(3),
            prompt_fingerprint: "pf".into(),
            peak: Some(30),
            calls: Some(2),
            tokens: Some(33),
            quota_before: Some(10.0),
            quota_after: Some(10.0 + used),
            quota_resets_at: Some(resets),
            quota_used: Some(used),
            ..Default::default()
        }
    }

    #[test]
    fn a_round_and_its_runs_are_recorded_and_read() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let v = db.repetition_variant("/p", &variant()).unwrap();
        assert_eq!(
            db.repetition_variant("/p", &variant()).unwrap(),
            v,
            "an upsert"
        );
        let r = db
            .repetition_start_round(&round("c", "2026-12-23T10:00:00Z"))
            .unwrap();
        let (a, dir) = db
            .repetition_start_run(&run(r, None, "2026-12-23T10:00:00Z"))
            .unwrap();
        assert_eq!(dir, format!("/s/repeticao/run-{a}"));
        let (b, _) = db
            .repetition_start_run(&run(r, Some(v), "2026-12-23T10:05:00Z"))
            .unwrap();
        db.repetition_finish_run(a, &ok("2026-12-23T10:04:00Z", 1.0, 99))
            .unwrap();
        db.repetition_finish_run(
            b,
            &Finished {
                finished_at: "2026-12-23T10:09:00Z".into(),
                result: "failed".into(),
                reason: Some("o agente não gravou x".into()),
                partial: true,
                ..Default::default()
            },
        )
        .unwrap();
        db.repetition_finish_round(r, "done", "2026-12-23T10:09:00Z")
            .unwrap();
        let last = db.repetition_last_round("/p", "c").unwrap().unwrap();
        assert_eq!(
            (
                last.status.as_str(),
                last.ok,
                last.runs,
                last.started_at.as_str()
            ),
            ("done", 1, 2, "2026-12-23T10:00:00Z")
        );
        assert_eq!(db.repetition_last_round("/p", "outro").unwrap(), None);
        assert_eq!(db.repetition_last_round("/q", "c").unwrap(), None);
        let history = db.repetition_history("codex").unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].variant_fingerprint, None);
        assert_eq!(
            history[1].variant_fingerprint.as_deref(),
            Some(crate::variants::fingerprint(&variant()).as_str())
        );
        assert_eq!(history[0].quota_used, Some(1.0));
        assert_eq!(history[0].finished_at, Some(1798020240));
        assert_eq!(history[1].quota_used, None, "no data, never 0");
        assert!(db.repetition_history("claude").unwrap().is_empty());
        let (partial, tokens): (bool, Option<i64>) = db
            .conn
            .query_row(
                "SELECT partial, tokens FROM repetition_runs WHERE id = ?1",
                [b],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((partial, tokens), (true, None));
    }

    #[test]
    fn a_round_left_running_is_stopped_by_the_next_one_of_the_same_case() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let old = db
            .repetition_start_round(&round("c", "2026-12-23T10:00:00Z"))
            .unwrap();
        let other = db
            .repetition_start_round(&round("d", "2026-12-23T10:00:00Z"))
            .unwrap();
        let (orphan, _) = db
            .repetition_start_run(&run(old, None, "2026-12-23T10:00:00Z"))
            .unwrap();
        assert_eq!(
            db.repetition_last_round("/p", "c").unwrap().unwrap().status,
            "running"
        );
        let new = db
            .repetition_start_round(&round("c", "2026-12-23T11:00:00Z"))
            .unwrap();
        let status = |id: i64| -> (String, Option<String>) {
            db.conn
                .query_row(
                    "SELECT status, finished_at FROM repetition_rounds WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap()
        };
        assert_eq!(
            status(old),
            ("stopped".into(), Some("2026-12-23T11:00:00Z".into()))
        );
        assert_eq!(status(other).0, "running", "another case is not touched");
        assert_eq!(status(new).0, "running");
        let result: Option<String> = db
            .conn
            .query_row(
                "SELECT result FROM repetition_runs WHERE id = ?1",
                [orphan],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(result.as_deref(), Some("stopped"));
    }

    #[test]
    fn the_checks_refuse_a_type_a_result_and_an_engine_out_of_the_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        assert!(
            db.repetition_start_round(&NewRound {
                kind: "development",
                ..round("c", "t")
            })
            .is_err()
        );
        assert!(
            db.repetition_start_round(&NewRound {
                engine: "gpt",
                ..round("c", "t")
            })
            .is_err()
        );
        let r = db.repetition_start_round(&round("c", "t")).unwrap();
        assert!(db.repetition_finish_round(r, "lost", "t").is_err());
        let (x, _) = db.repetition_start_run(&run(r, None, "t")).unwrap();
        assert!(
            db.repetition_finish_run(
                x,
                &Finished {
                    result: "maybe".into(),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            db.repetition_start_run(&run(999, None, "t")).is_err(),
            "a missing round"
        );
    }

    #[test]
    fn removing_an_agent_or_a_project_does_not_touch_the_repetition() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let project = db.insert_project("auto_scrum", "p", "/p").unwrap().id;
        let ticket = db
            .insert_ticket(project, "NS-1", false, "t", None)
            .unwrap()
            .id;
        let agent = db
            .insert_agent(
                Owner::Ticket(ticket),
                "review",
                "codex",
                "s-1",
                "n",
                "NS-1",
                None,
            )
            .unwrap();
        assert!(db.codex_agent_active().unwrap());
        let r = db.repetition_start_round(&round("c", "t")).unwrap();
        db.repetition_start_run(&run(r, None, "t")).unwrap();
        db.delete_agent(agent.id).unwrap();
        assert!(!db.codex_agent_active().unwrap());
        db.conn
            .execute("DELETE FROM projects WHERE id = ?1", [project])
            .unwrap();
        let count = |t: &str| -> i64 {
            db.conn
                .query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(
            (count("repetition_rounds"), count("repetition_runs")),
            (1, 1)
        );
    }

    #[test]
    fn a_database_at_version_17_migrates_with_its_data() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nick.db");
        {
            let db = Db::open_with(&path, &MIGRATIONS[..17]).unwrap();
            db.insert_project("auto_scrum", "p", "/p").unwrap();
            db.conn
                .execute(
                    "INSERT INTO usage_quotas(engine,window_minutes,used_percent,resets_at,sampled_at) \
                     VALUES('codex',10080,4.0,99,'2026-12-23T10:00:00Z')",
                    [],
                )
                .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.list_projects("auto_scrum").unwrap().len(), 1);
        assert_eq!(
            db.quota_samples("codex", 10080).unwrap(),
            [(4.0, 99, "2026-12-23T10:00:00Z".to_string())]
        );
        db.repetition_start_round(&round("c", "t")).unwrap();
    }

    #[test]
    fn the_samples_of_a_rollout_are_saved_and_read_newest_first() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let sample = |used: f64, at: &str| QuotaSample {
            window_minutes: 10080,
            used_percent: used,
            resets_at: 99,
            sampled_at: at.into(),
        };
        db.save_quota_samples(
            "codex",
            &[
                sample(4.0, "2026-12-23T10:00:00Z"),
                sample(5.0, "2026-12-23T10:01:00Z"),
            ],
        )
        .unwrap();
        db.save_quota_samples("codex", &[sample(5.0, "2026-12-23T10:01:00Z")])
            .unwrap();
        assert_eq!(
            db.quota_samples("codex", 10080).unwrap(),
            [
                (5.0, 99, "2026-12-23T10:01:00Z".to_string()),
                (4.0, 99, "2026-12-23T10:00:00Z".to_string())
            ]
        );
        assert!(db.quota_samples("codex", 300).unwrap().is_empty());
        assert!(db.quota_samples("claude", 10080).unwrap().is_empty());
        let (last, epoch) = db.last_quota("codex", 10080).unwrap().unwrap();
        assert_eq!(last.sampled_at, "2026-12-23T10:01:00Z");
        assert_eq!(epoch, Some(1_798_020_060));
        assert!(db.last_quota("claude", 10080).unwrap().is_none());
    }
}
