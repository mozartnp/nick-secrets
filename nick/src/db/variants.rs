//! NS-91: the versions of the variants used or drawn (`variants`) and the choice of each agent.

use super::Db;
use crate::variants::{Applied, Choice, Variant, fingerprint};
use rusqlite::{Connection, Result, params};
use std::collections::HashMap;

/// Records the version of the variant of `choice` (an upsert by project, name and fingerprint)
/// and gives the `variant_id`, `drawn_variant_id` and `draw` of the agent of `ticket` or `epic`.
/// The stages are not in the fingerprint, so a new reading updates them on the same version.
pub(super) fn record(
    conn: &Connection,
    ticket: Option<i64>,
    epic: Option<i64>,
    choice: &Choice,
) -> Result<(Option<i64>, Option<i64>, Option<&'static str>)> {
    let v = match choice {
        Choice::Outside => return Ok((None, None, None)),
        Choice::Default => return Ok((None, None, Some("accepted"))),
        Choice::Accepted(v) | Choice::Refused(v) => v,
    };
    let project_path: String = conn.query_row(
        "SELECT path FROM projects \
         WHERE id = coalesce((SELECT project_id FROM tickets WHERE id = ?1), \
                             (SELECT project_id FROM epics WHERE id = ?2))",
        params![ticket, epic],
        |r| r.get(0),
    )?;
    let id = upsert(conn, &project_path, v)?;
    Ok(if choice.selected().is_some() {
        (Some(id), Some(id), Some("accepted"))
    } else {
        (None, Some(id), Some("refused"))
    })
}

/// The upsert of the version of the variant `v` of the project `project_path` (by project, name
/// and fingerprint; the stages updated on the same version), giving its id: the one of `record`
/// (NS-91) and of the controlled repetition (NS-105), which runs a variant with no ticket.
pub(crate) fn upsert(conn: &Connection, project_path: &str, v: &Variant) -> Result<i64> {
    let stages = v
        .stages
        .iter()
        .map(|s| s.key())
        .collect::<Vec<_>>()
        .join(",");
    let templates = serde_json::Value::Object(
        v.templates
            .iter()
            .map(|(k, v)| {
                (
                    k.key().into(),
                    String::from_utf8_lossy(v).into_owned().into(),
                )
            })
            .collect(),
    )
    .to_string();
    conn.query_row(
        "INSERT INTO variants \
         (project_path, name, engine, model, effort, fingerprint, stages, templates, first_used_at) \
         VALUES (?1, ?2, ?3, nullif(?4, ''), nullif(?5, ''), ?6, ?7, ?8, \
                 strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) \
         ON CONFLICT (project_path, name, fingerprint) DO UPDATE SET stages = excluded.stages \
         RETURNING id",
        params![
            project_path,
            v.name,
            v.engine.key(),
            v.model,
            v.effort,
            fingerprint(v),
            stages,
            templates
        ],
        |r| r.get(0),
    )
}

/// The `Variante:` label of an agent with a draw: the name of the variant that ran, `padrão
/// (sorteado)` or `padrão (recusou <nome>)`.
fn label(draw: &str, name: Option<String>) -> String {
    match (draw, name) {
        ("refused", Some(n)) => format!("padrão (recusou {n})"),
        (_, Some(n)) => n,
        _ => "padrão (sorteado)".into(),
    }
}

impl Db {
    /// The model and the effort the agent `id` ran with (for its resumes, even without the folder
    /// of the variant) and its `Variante:` label; `(None, None)` without a draw.
    pub fn agent_choice(&self, id: i64) -> Result<(Option<Applied>, Option<String>)> {
        self.conn.query_row(
            "SELECT a.draw, v.name, coalesce(v.model, ''), coalesce(v.effort, '') \
             FROM agents a LEFT JOIN variants v ON v.id = a.drawn_variant_id \
             WHERE a.id = ?1",
            [id],
            |r| {
                let Some(draw) = r.get::<_, Option<String>>(0)? else {
                    return Ok((None, None));
                };
                let name: Option<String> = r.get(1)?;
                let applied = (draw == "accepted" && name.is_some())
                    .then(|| -> Result<_> {
                        Ok(Applied {
                            model: r.get(2)?,
                            effort: r.get(3)?,
                        })
                    })
                    .transpose()?;
                Ok((applied, Some(label(&draw, name))))
            },
        )
    }

    /// The `Variante:` label of every agent with a draw, by agent id.
    pub fn variant_labels(&self) -> Result<HashMap<i64, String>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.draw, v.name \
             FROM agents a LEFT JOIN variants v ON v.id = a.drawn_variant_id \
             WHERE a.draw IS NOT NULL",
        )?;
        stmt.query_map([], |r| {
            Ok((r.get(0)?, label(&r.get::<_, String>(1)?, r.get(2)?)))
        })?
        .collect()
    }

    /// A uniform index in `0..n` (`n > 0`) from the `random()` of SQLite, the source of
    /// `random_session_id`: the values out of the largest multiple of `n` are drawn again.
    pub fn random_below(&self, n: usize) -> Result<usize> {
        assert!(n > 0);
        let limit = (i64::MAX as u64 / n as u64) * n as u64;
        loop {
            let value: i64 = self.conn.query_row("SELECT random()", [], |r| r.get(0))?;
            let sample = value.unsigned_abs();
            if sample > 0 && sample <= limit {
                return Ok(((sample - 1) % n as u64) as usize);
            }
        }
    }
}
