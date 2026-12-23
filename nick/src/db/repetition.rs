//! NS-105: the rounds and the runs of the controlled repetition (`repetition_rounds`,
//! `repetition_runs`, migration 18). They are not consumption of the project nor of a ticket:
//! nothing here writes in `usage_sessions` nor `usage_calls`. Each write is a short transaction,
//! so the TUI and `nick repeticao` can share the database (its `busy_timeout`).

use super::Db;
use crate::agents::AgentState;
use crate::repetition::judge::{Judge, Mark};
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
    pub judge_fingerprint: Option<String>,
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
        self.start_round(r, None, None, None)
    }

    pub fn repetition_start_snapshot(
        &self,
        r: &NewRound,
        judge: Option<i64>,
        criteria: &[String],
        defects: &[String],
    ) -> Result<i64> {
        self.start_round(
            r,
            judge,
            Some(serde_json::json!(criteria).to_string()),
            Some(serde_json::json!(defects).to_string()),
        )
    }

    fn start_round(
        &self,
        r: &NewRound,
        judge: Option<i64>,
        criteria: Option<String>,
        defects: Option<String>,
    ) -> Result<i64> {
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
             engine, state_sha, base_sha, estimate_pp, run_limit, started_at, status, \
             judge_id, criteria, defects) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'running', ?11, ?12, ?13) RETURNING id",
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
                r.started_at,
                judge,
                criteria,
                defects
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
                    x.quota_resets_at, CAST(strftime('%s', x.finished_at) AS INTEGER), NULL, x.id \
             FROM repetition_runs x JOIN repetition_rounds r ON r.id = x.round_id \
             LEFT JOIN variants v ON v.id = x.variant_id \
             WHERE r.engine = ?1 AND x.finished_at IS NOT NULL \
             UNION ALL \
             SELECT r.case_fingerprint, r.type, NULL, x.result, x.quota_used, x.quota_resets_at, \
                    CAST(strftime('%s', x.finished_at) AS INTEGER), j.fingerprint, x.run_id \
             FROM repetition_judgments x JOIN repetition_judges j ON j.id = x.judge_id \
             JOIN repetition_runs u ON u.id = x.run_id JOIN repetition_rounds r ON r.id = u.round_id \
             WHERE j.engine = ?1 AND x.finished_at IS NOT NULL ORDER BY 9, 8",
        )?;
        stmt.query_map([engine], |row| {
            Ok(PastRun {
                judge_fingerprint: row.get(7)?,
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

#[derive(Debug)]
pub struct EvaluationRound {
    pub id: i64,
    pub fingerprint: String,
    pub kind: String,
    pub engine: String,
    pub started: String,
    pub status: String,
    pub criteria: Option<Vec<String>>,
    pub defects: Option<Vec<String>>,
    pub judge_fp: Option<String>,
    pub judge_name: Option<String>,
    pub runs: Vec<EvaluationRun>,
}
#[derive(Debug)]
pub struct EvaluationRun {
    pub id: i64,
    pub label: String,
    pub dir: String,
    pub variant: Option<i64>,
    pub name: Option<String>,
    pub tokens: Option<i64>,
    pub pp: Option<f64>,
    pub analyst: Vec<Mark>,
    pub judge: Vec<Mark>,
}
pub struct Decision<'a> {
    pub variant: i64,
    pub decision: &'a str,
    pub suggestion: &'a str,
    pub reason: &'a str,
    pub note: &'a str,
    pub runs: usize,
    pub defaults: usize,
    pub at: &'a str,
}

fn label(mut index: usize) -> String {
    let mut text = String::new();
    loop {
        text.insert(0, (b'A' + (index % 26) as u8) as char);
        if index < 26 {
            return text;
        }
        index = index / 26 - 1;
    }
}

fn save_marks(
    tx: &rusqlite::Transaction,
    run: i64,
    source: &str,
    marks: &[Mark],
    at: &str,
) -> Result<()> {
    let mut findings = 0;
    for m in marks {
        let valid = match (m.item, m.value) {
            ("criterion", "met" | "unmet") => true,
            ("finding", "known") => m.defect.is_some_and(|n| n > 0),
            ("finding", "unmatched") => source == "judge",
            ("finding", "false_alarm" | "real_unlisted") => source == "analyst",
            _ => false,
        };
        if !valid || m.number == 0 || (m.value == "known") != m.defect.is_some() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        findings += i64::from(m.item == "finding");
        tx.execute(
            "INSERT INTO repetition_marks(run_id, source, item, number, mark, defect, reason) \
             VALUES(?,?,?,?,?,?,?)",
            params![
                run,
                source,
                m.item,
                m.number as i64,
                m.value,
                m.defect.map(|n| n as i64),
                m.reason
            ],
        )?;
    }
    tx.execute(
        "INSERT INTO repetition_evaluations(run_id, source, finished_at, findings) \
             VALUES(?,?,?,?)",
        params![run, source, at, findings],
    )?;
    Ok(())
}
impl Db {
    pub fn repetition_judge(&self, project: &str, j: &Judge) -> Result<i64> {
        self.conn.query_row(
            "INSERT INTO repetition_judges(project_path, fingerprint, engine, model, effort, \
             template) VALUES(?,?,?,?,?,?) ON CONFLICT(project_path, fingerprint) DO UPDATE SET \
             fingerprint=excluded.fingerprint RETURNING id",
            params![
                project,
                j.fingerprint(),
                j.engine.key(),
                j.model,
                j.effort,
                j.template
            ],
            |r| r.get(0),
        )
    }

    pub fn repetition_start_judgment(
        &self,
        run: i64,
        judge: i64,
        dir: &str,
        at: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO repetition_judgments(run_id, judge_id, output_dir, started_at) \
             VALUES(?,?,?,?)",
            params![run, judge, dir, at],
        )?;
        Ok(())
    }

    pub fn repetition_finish_judgment(&self, run: i64, f: &Finished, marks: &[Mark]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.execute(
            "UPDATE repetition_judgments SET finished_at=?, result=?, reason=?, session_id=?, \
             input=?, cache=?, output=?, peak=?, calls=?, tokens=?, partial=?, quota_before=?, \
             quota_after=?, quota_resets_at=?, quota_used=? WHERE run_id=? AND result IS NULL",
            params![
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
                run
            ],
        )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        if f.result == "ok" {
            save_marks(&tx, run, "judge", marks, &f.finished_at)?;
        }
        tx.commit()
    }

    pub fn repetition_save_evaluation(
        &self,
        run: i64,
        marks: &[Mark],
        at: &str,
        note: &str,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        save_marks(&tx, run, "analyst", marks, at)?;
        tx.execute(
            "UPDATE repetition_evaluations SET note=nullif(?,'') WHERE run_id=? AND \
             source='analyst'",
            params![note, run],
        )?;
        tx.commit()
    }

    pub fn repetition_terms(&self, round: i64) -> Result<Vec<String>> {
        self.conn
            .prepare(
                "SELECT DISTINCT v.name, coalesce(v.model,'') FROM repetition_runs x JOIN variants \
             v ON x.variant_id=v.id WHERE x.round_id=?",
            )?
            .query_map([round], |r| Ok([r.get::<_, String>(0)?, r.get(1)?]))?
            .collect::<Result<Vec<_>>>()
            .map(|pairs| pairs.into_iter().flatten().collect())
    }

    pub fn repetition_prepare_evaluation(
        &self,
        round: i64,
        criteria: &[String],
        defects: &[String],
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE repetition_rounds SET criteria=?, defects=? WHERE id=? AND criteria IS NULL \
             AND status!='running'",
            params![
                serde_json::json!(criteria).to_string(),
                serde_json::json!(defects).to_string(),
                round
            ],
        )?;
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM repetition_runs WHERE round_id=? AND result='ok' AND \
             blind_label IS NULL",
            [round],
            |r| r.get(0),
        )?;
        let bytes: Vec<u8> = self
            .conn
            .query_row("SELECT randomblob(?)", [8 * n], |r| r.get(0))?;
        let mut draws = bytes.chunks_exact(8);
        self.repetition_assign_labels(round, |_| {
            u64::from_le_bytes(draws.next().unwrap().try_into().unwrap()) as usize
        })
    }

    pub fn repetition_assign_labels(
        &self,
        round: i64,
        mut draw: impl FnMut(usize) -> usize,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.query_row(
            "SELECT id FROM repetition_rounds WHERE id=? AND status!='running'",
            [round],
            |_| Ok(()),
        )?;
        let sql = "SELECT id FROM repetition_runs WHERE round_id = ? AND result = 'ok' \
                   AND blind_label IS NULL ORDER BY id";
        let mut ids = tx
            .prepare(sql)?
            .query_map([round], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>>>()?;
        for i in (1..ids.len()).rev() {
            ids.swap(i, draw(i + 1) % (i + 1));
        }
        for (i, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE repetition_runs SET blind_label=? WHERE id=?",
                params![label(i), id],
            )?;
        }
        tx.commit()
    }

    pub fn repetition_decide(&self, round: i64, d: &Decision) -> Result<()> {
        self.conn.execute(
            "INSERT INTO repetition_decisions(project_path, case_name, case_fingerprint, \
             engine, judge_fingerprint, variant_id, decision, suggestion, reason, note, \
             runs_variant, runs_default, decided_at) SELECT r.project_path, r.case_name, \
             r.case_fingerprint, r.engine, j.fingerprint,?,?,?,?,?,?,?,? FROM repetition_rounds \
             r LEFT JOIN repetition_judges j ON j.id=r.judge_id WHERE r.id=?",
            params![
                d.variant,
                d.decision,
                d.suggestion,
                d.reason,
                d.note,
                d.runs as i64,
                d.defaults as i64,
                d.at,
                round
            ],
        )?;
        Ok(())
    }

    pub fn repetition_progress(&self, project: &str, case: &str) -> Result<(i64, i64)> {
        self.conn.query_row(
            "SELECT count(e.run_id), count(*) FROM repetition_rounds r JOIN repetition_runs x \
             ON r.id=x.round_id LEFT JOIN repetition_evaluations e ON e.run_id=x.id AND \
             e.source='analyst' WHERE r.project_path=? AND r.case_name=? AND x.result='ok'",
            [project, case],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn repetition_last_decision(&self, project: &str, case: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT decision FROM repetition_decisions WHERE project_path=? AND case_name=? \
             ORDER BY id DESC LIMIT 1",
                [project, case],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn repetition_pending(&self, project: &str, case: &str) -> Result<Vec<EvaluationRound>> {
        self.evaluation_rounds(project, case, None, |r| {
            r.status == "running" || r.runs.iter().any(|x| x.analyst.is_empty())
        })
    }

    pub(crate) fn repetition_pending_round(
        &self,
        project: &str,
        case: &str,
        id: i64,
    ) -> Result<Option<EvaluationRound>> {
        Ok(self
            .evaluation_rounds(project, case, Some(id), |r| {
                r.status != "running" && r.runs.iter().any(|x| x.analyst.is_empty())
            })?
            .pop())
    }

    /// Read both sources in one snapshot so an assessment saved concurrently cannot
    /// make a round appear twice or switch its source during the report.
    pub fn repetition_results(&self, project: &str, case: &str) -> Result<Vec<EvaluationRound>> {
        self.evaluation_rounds(project, case, None, |r| {
            r.status == "running" || !r.runs.is_empty()
        })
    }

    fn evaluation_rounds(
        &self,
        project: &str,
        case: &str,
        round_id: Option<i64>,
        include: impl Fn(&EvaluationRound) -> bool,
    ) -> Result<Vec<EvaluationRound>> {
        let tx = self.conn.unchecked_transaction()?;
        let list = |r: &rusqlite::Row<'_>, i: usize| -> Result<Option<Vec<String>>> {
            r.get::<_, Option<String>>(i)?
                .map(|s| {
                    serde_json::from_str(&s).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            i,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })
                })
                .transpose()
        };
        let (filter, args) = if round_id.is_some() {
            (
                "r.project_path = ?1 AND r.case_name = ?2 AND r.id = ?3",
                params![project, case, round_id],
            )
        } else {
            (
                "r.project_path = ?1 AND r.case_name = ?2",
                params![project, case],
            )
        };
        let sql = format!(
            "SELECT r.id, r.case_fingerprint, r.type, r.engine, r.started_at, r.status, \
                    r.criteria, r.defects, j.fingerprint, j.model||'/'||j.effort \
             FROM repetition_rounds r LEFT JOIN repetition_judges j ON j.id = r.judge_id \
             WHERE {filter} ORDER BY r.id"
        );
        let mut rounds = tx
            .prepare(&sql)?
            .query_map(args, |r| {
                Ok(EvaluationRound {
                    id: r.get(0)?,
                    fingerprint: r.get(1)?,
                    kind: r.get(2)?,
                    engine: r.get(3)?,
                    started: r.get(4)?,
                    status: r.get(5)?,
                    criteria: list(r, 6)?,
                    defects: list(r, 7)?,
                    judge_fp: r.get(8)?,
                    judge_name: r.get(9)?,
                    runs: vec![],
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        let mut locations = std::collections::HashMap::new();
        let runs = "FROM repetition_rounds r JOIN repetition_runs x ON x.round_id = r.id \
                    AND x.result = 'ok'";
        {
            let sql = format!(
                "SELECT x.id, coalesce(x.blind_label,''), x.output_dir, x.variant_id, v.name, \
                        x.tokens, x.quota_used, r.id \
                 {runs} LEFT JOIN variants v ON v.id = x.variant_id WHERE {filter} \
                 ORDER BY r.id, length(x.blind_label), x.blind_label, x.id"
            );
            let mut stmt = tx.prepare(&sql)?;
            let mut rows = stmt.query(args)?;
            while let Some(r) = rows.next()? {
                let ri = rounds
                    .binary_search_by_key(&r.get::<_, i64>(7)?, |round| round.id)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?;
                let outputs = &mut rounds[ri].runs;
                let id = r.get(0)?;
                locations.insert(id, (ri, outputs.len()));
                outputs.push(EvaluationRun {
                    id,
                    label: r.get(1)?,
                    dir: r.get(2)?,
                    variant: r.get(3)?,
                    name: r.get(4)?,
                    tokens: r.get(5)?,
                    pp: r.get(6)?,
                    analyst: vec![],
                    judge: vec![],
                });
            }
        }
        {
            let sql = format!(
                "SELECT m.source, m.item, m.number, m.mark, m.defect, m.reason, m.run_id \
                 {runs} JOIN repetition_marks m ON m.run_id = x.id WHERE {filter} \
                 ORDER BY m.run_id, m.item, m.number"
            );
            let mut stmt = tx.prepare(&sql)?;
            let mut rows = stmt.query(args)?;
            while let Some(row) = rows.next()? {
                let (ri, xi) = locations[&row.get::<_, i64>(6)?];
                let run = &mut rounds[ri].runs[xi];
                let key = |i, values: &[&'static str]| -> Result<&'static str> {
                    let s: String = row.get(i)?;
                    values
                        .iter()
                        .copied()
                        .find(|v| *v == s)
                        .ok_or(rusqlite::Error::InvalidQuery)
                };
                let mark = Mark {
                    item: key(1, &["criterion", "finding"])?,
                    number: row.get::<_, u32>(2)? as usize,
                    value: key(
                        3,
                        &[
                            "met",
                            "unmet",
                            "known",
                            "unmatched",
                            "false_alarm",
                            "real_unlisted",
                        ],
                    )?,
                    defect: row.get::<_, Option<u32>>(4)?.map(|n| n as usize),
                    reason: row.get(5)?,
                };
                if row.get::<_, String>(0)? == "judge" {
                    run.judge.push(mark);
                } else {
                    run.analyst.push(mark);
                }
            }
        }
        rounds.retain(include);
        tx.commit()?;
        Ok(rounds)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_running_round_without_outputs_cannot_be_assessed() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        db.repetition_start_round(&round("c", "t")).unwrap();
        let pending = db.repetition_pending("/p", "c").unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].status, "running");
    }
    #[test]
    fn both_orders_are_possible_for_two_blind_outputs() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        for draw in [0, 1] {
            let r = db.repetition_start_round(&round("c", "t")).unwrap();
            let ids = [0, 1].map(|_| {
                let (id, _) = db.repetition_start_run(&run(r, None, "t")).unwrap();
                db.repetition_finish_run(id, &ok("now", 1., 99)).unwrap();
                id
            });
            db.repetition_finish_round(r, "done", "now").unwrap();
            db.repetition_assign_labels(r, |_| draw).unwrap();
            db.repetition_assign_labels(r, |_| panic!()).unwrap();
            let rounds = db.repetition_pending("/p", "c").unwrap();
            assert_eq!(rounds[draw].runs[0].id, ids[1 - draw]);
            for expected in &rounds {
                let one = db
                    .repetition_pending_round("/p", "c", expected.id)
                    .unwrap()
                    .unwrap();
                assert_eq!(one.runs[0].id, expected.runs[0].id);
                assert!(
                    db.repetition_pending_round("/p", "other", expected.id)
                        .unwrap()
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn blind_labels_are_unique_and_decisions_keep_the_counts() {
        assert_eq!(
            [label(0), label(25), label(26), label(27)],
            ["A", "Z", "AA", "AB"]
        );
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let r = db.repetition_start_round(&round("c", "t")).unwrap();
        let v = db.repetition_variant("/p", &variant()).unwrap();
        let (a, _) = db.repetition_start_run(&run(r, None, "t")).unwrap();
        let (b, _) = db.repetition_start_run(&run(r, Some(v), "t")).unwrap();
        for id in [a, b] {
            db.repetition_finish_run(id, &ok("now", 1., 99)).unwrap();
        }
        db.repetition_finish_round(r, "done", "now").unwrap();
        db.repetition_assign_labels(r, |_| 0).unwrap();
        let pending = db.repetition_pending("/p", "c").unwrap();
        assert_eq!(pending[0].runs[0].id, b);
        assert!(
            db.conn
                .execute("UPDATE repetition_runs SET blind_label='A' WHERE id=?", [a])
                .is_err()
        );
        db.repetition_decide(
            r,
            &Decision {
                variant: v,
                decision: "reject",
                suggestion: "more",
                reason: "small",
                note: "note",
                runs: 1,
                defaults: 1,
                at: "now",
            },
        )
        .unwrap();
        assert_eq!(
            db.repetition_last_decision("/p", "c").unwrap().as_deref(),
            Some("reject")
        );
        assert_eq!(
            db.conn
                .query_row(
                    "SELECT runs_variant+runs_default FROM repetition_decisions",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            2
        );
    }
    #[test]
    fn blind_round_records_both_sources_atomically() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let judge = crate::repetition::judge::parse(
            b"ENGINE=\"codex\"\nMODEL=\"abc\"\nEFFORT=\"medium\"",
            "template",
        )
        .unwrap();
        let j = db.repetition_judge("/p", &judge).unwrap();
        assert_eq!(j, db.repetition_judge("/p", &judge).unwrap());
        let r = db
            .repetition_start_snapshot(
                &round("c", "t"),
                Some(j),
                &["one".into()],
                &["defect".into()],
            )
            .unwrap();
        let (a, _) = db.repetition_start_run(&run(r, None, "t")).unwrap();
        db.repetition_finish_run(a, &ok("now", 1., 99)).unwrap();
        db.repetition_start_judgment(a, j, "dir", "t").unwrap();
        let mark = Mark {
            item: "criterion",
            number: 1,
            value: "met",
            defect: None,
            reason: None,
        };
        db.repetition_finish_judgment(a, &ok("now", 1., 99), std::slice::from_ref(&mark))
            .unwrap();
        assert!(db.repetition_assign_labels(r, |_| 0).is_err());
        db.repetition_finish_round(r, "done", "now").unwrap();
        db.repetition_assign_labels(r, |_| 0).unwrap();
        db.repetition_assign_labels(r, |_| panic!()).unwrap();
        let rounds = db.repetition_pending("/p", "c").unwrap();
        assert_eq!(rounds[0].runs[0].label, "A");
        assert_eq!(rounds[0].criteria.as_ref().unwrap(), &["one"]);
        assert!(
            db.repetition_results("/p", "c").unwrap()[0].runs[0]
                .analyst
                .is_empty()
        );
        let bad = Mark {
            item: "finding",
            value: "unmatched",
            ..mark.clone()
        };
        assert!(
            db.repetition_save_evaluation(a, &[mark.clone(), bad], "t", "")
                .is_err()
        );
        db.repetition_save_evaluation(a, &[mark], "t", "").unwrap();
        assert!(db.repetition_pending("/p", "c").unwrap().is_empty());
        let rounds = db.repetition_results("/p", "c").unwrap();
        assert_eq!(rounds[0].runs[0].judge, rounds[0].runs[0].analyst);
        assert_eq!(rounds[0].runs[0].judge.len(), 1);
    }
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
