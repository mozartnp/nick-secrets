//! Aggregate each session once, before joining its turns and review rounds.
use super::Db;
use crate::{
    quality::{Alert, AlertKind, Baseline, Limits, Quality, Round, tokens},
    tree::NodeId,
    usage::{Call, Report, Totals},
};
use rusqlite::Result;
use std::collections::BTreeMap;

#[derive(Default)]
struct TicketData {
    quality: Quality,
    done: bool,
    consumption: BTreeMap<String, Totals>,
}
type Samples = BTreeMap<(String, i64), TicketData>;
#[derive(Default)]
pub(super) struct Cache {
    revision: (u64, i64),
    projects: BTreeMap<i64, std::sync::Arc<Samples>>,
}
impl Db {
    pub(super) fn quality(&self, node: NodeId, report: &mut Report) -> Result<()> {
        let (filter, id) = match node {
            NodeId::Project(id) => ("p.id=?1", id),
            NodeId::Ticket(id) => ("p.id=(SELECT project_id FROM tickets WHERE id=?1)", id),
            NodeId::Agent(id) => ("a.agent_id=?1", id),
            NodeId::Epic(id) => ("t.epic_id=?1", id),
            _ => return Ok(()),
        };
        if matches!(node, NodeId::Ticket(_) | NodeId::Epic(_)) {
            let col = if matches!(node, NodeId::Ticket(_)) {
                "id"
            } else {
                "epic_id"
            };
            let sql = format!(
                "SELECT count(*) FROM ticket_stage_changes
                WHERE ticket_id IN (SELECT id FROM tickets WHERE {col}=?)
                AND from_stage IN ('done','rejected') AND to_stage NOT IN ('done','rejected')"
            );
            report.reopened = self.conn.query_row(&sql, [id], |r| r.get(0))?;
        }
        let project = match node {
            NodeId::Ticket(id) => self.get_ticket(id)?.map(|t| t.project_id),
            NodeId::Project(id) => Some(id),
            _ => None,
        };
        let data = if let Some(project) = project {
            // Local writes and commits by another nick both invalidate the snapshot.
            let revision = (
                self.conn.total_changes(),
                self.conn
                    .query_row("PRAGMA data_version", [], |r| r.get(0))?,
            );
            let mut cache = self.quality_cache.borrow_mut();
            if revision != cache.revision {
                cache.projects.clear();
                cache.revision = revision;
            }
            match cache.projects.entry(project) {
                std::collections::btree_map::Entry::Occupied(slot) => slot.get().clone(),
                std::collections::btree_map::Entry::Vacant(slot) => slot
                    .insert(self.samples("p.id=?1", project)?.into())
                    .clone(),
            }
        } else {
            std::sync::Arc::new(self.samples(filter, id)?)
        };
        self.fill_quality(node, report, &data, project)
    }

    fn samples(&self, filter: &str, id: i64) -> Result<Samples> {
        let mut data = Samples::new();
        let scope = format!(
            "WITH scope AS (
          SELECT s.id sid,s.engine,coalesce(a.stage,s.stage,'') stage,s.status,s.reader_version,
          coalesce(t.id,0) ticket,t.stage='done' done,
          CASE WHEN t.stage IN ('done','rejected') THEN
          (SELECT max(changed_at) FROM ticket_stage_changes WHERE ticket_id=t.id AND to_stage=t.stage) END cutoff
          FROM usage_sessions s LEFT JOIN usage_agents a ON a.id=s.usage_agent_id
          JOIN projects p ON p.path=s.project_path
          LEFT JOIN tickets t ON t.project_id=p.id AND t.key=coalesce(a.owner_key,s.owner_key)
          WHERE {filter})"
        );
        let sql = format!(
            "{scope}
          SELECT scope.engine,ticket,stage,c.at,c.input_new,c.cache_write,c.cache_read,c.output
          FROM scope JOIN usage_calls c ON c.usage_session_id=sid
          WHERE done AND (cutoff IS NULL OR c.at<=cutoff)"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            let engine: String = r.get(0)?;
            let totals = data
                .entry((engine.clone(), r.get(1)?))
                .or_default()
                .consumption
                .entry(r.get(2)?)
                .or_default();
            let call = Call {
                at: r.get(3)?,
                input_new: r.get(4)?,
                cache_write: r.get(5)?,
                cache_read: r.get(6)?,
                output: r.get(7)?,
                model: None,
                context: None,
                subagent: false,
            };
            totals.add(&call, &engine, false);
        }
        let sql = format!(
            "{scope},
          metrics AS (
          SELECT sid,min(c.at) first,max(c.at) last
          FROM scope JOIN usage_calls c ON c.usage_session_id=sid GROUP BY sid)
          SELECT engine,ticket,stage,coalesce(done,0),scope.status!='ok' OR reader_version<2,
          first,last,u.at,u.kind,r.result,r.high,r.medium,r.low,
          EXISTS(SELECT 1 FROM review_rounds WHERE usage_session_id=sid),sid,r.status IS NOT NULL
          FROM scope LEFT JOIN metrics USING(sid) LEFT JOIN usage_turns u ON u.usage_session_id=sid
          AND (cutoff IS NULL OR u.at<=cutoff)
          LEFT JOIN review_rounds r ON r.usage_session_id=sid AND r.turn_at=u.at AND u.kind!='interrupt'
          ORDER BY sid,u.at"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query([id])?;
        let mut previous = None;
        while let Some(r) = rows.next()? {
            let engine: String = r.get(0)?;
            let ticket: i64 = r.get(1)?;
            let stage: String = r.get(2)?;
            let d = data.entry((engine, ticket)).or_default();
            d.done = r.get(3)?;
            let a = d.quality.stages.entry(stage.clone()).or_default();
            let sid: i64 = r.get(14)?;
            if previous != Some(sid) {
                previous = Some(sid);
                a.partial |= r.get::<_, bool>(4)?;
                if let Some(first) = r.get::<_, Option<String>>(5)? {
                    a.sessions += 1;
                    if a.first.is_empty() || first < a.first {
                        a.first = first;
                    }
                    a.last = std::mem::take(&mut a.last).max(r.get(6)?);
                }
            }
            let Some(kind) = r.get::<_, Option<String>>(8)? else {
                continue;
            };
            *a.interventions.get_or_insert(0) += usize::from(kind != "prompt");
            let estimated = !r.get::<_, bool>(13)?;
            if stage == "review" && kind != "interrupt" && (estimated || r.get::<_, bool>(15)?) {
                let approved = r.get::<_, Option<String>>(9)?.map(|s| s == "approved");
                d.quality.rounds.push(Round {
                    at: r.get(7)?,
                    approved,
                    severity: if approved.is_some() {
                        Some([r.get(10)?, r.get(11)?, r.get(12)?])
                    } else {
                        None
                    },
                    estimated,
                });
            }
        }
        Ok(data)
    }
    fn fill_quality(
        &self,
        node: NodeId,
        report: &mut Report,
        data: &Samples,
        project: Option<i64>,
    ) -> Result<()> {
        let mut history = BTreeMap::<(String, String), Baseline>::new();
        for ((engine, ticket), d) in data {
            for (stage, a) in &d.quality.stages {
                if a.sessions == 0 && matches!(node, NodeId::Project(_)) {
                    continue;
                }
                let base = history.entry((engine.clone(), stage.clone())).or_default();
                base.sessions += a.sessions;
                if base.first.is_empty() || (!a.first.is_empty() && a.first < base.first) {
                    base.first = a.first.clone();
                }
                if a.last > base.last {
                    base.last = a.last.clone();
                }
                if d.done && node != NodeId::Ticket(*ticket) && d.consumption.contains_key(stage) {
                    base.done += 1;
                    if !a.partial
                        && let Some(value) = d.consumption.get(stage).and_then(tokens)
                    {
                        base.tokens.push(value);
                    }
                    if stage == "review"
                        && let Some(n) = d.quality.count()
                    {
                        base.rounds.push(n);
                    }
                }
            }
        }
        if matches!(node, NodeId::Project(_)) {
            report.baseline = history;
            return Ok(());
        }
        let limits = if let (NodeId::Ticket(_), Some(project)) = (node, project) {
            let path: String =
                self.conn
                    .query_row("SELECT path FROM projects WHERE id=?", [project], |r| {
                        r.get(0)
                    })?;
            Limits::load(std::path::Path::new(&path))
        } else {
            Limits::parse(&[])
        };
        report.invalid_limits = limits.invalid;
        for ((engine, ticket), d) in data {
            if matches!(node,NodeId::Ticket(id) if id!=*ticket) {
                continue;
            }
            let m = report.motors.entry(engine.clone()).or_default();
            let q = &mut m.quality;
            q.rounds.extend_from_slice(&d.quality.rounds);
            q.rounds.sort_by(|a, b| a.at.cmp(&b.at));
            for (stage, a) in &d.quality.stages {
                let total = q.stages.entry(stage.clone()).or_default();
                total.partial |= a.partial;
                total.sessions += a.sessions;
                if let Some(n) = a.interventions {
                    *total.interventions.get_or_insert(0) += n;
                }
            }
            if matches!(node, NodeId::Ticket(_)) {
                for (stage, a) in &q.stages {
                    let sample = history
                        .get(&(engine.clone(), stage.clone()))
                        .map_or(&[][..], |base| &base.tokens);
                    let amount = m.stages.get(stage).filter(|_| !a.partial).and_then(tokens);
                    let (active, reason) = limits.compare(amount, sample, false);
                    let stage = crate::tickets::stage_label(stage);
                    q.alerts.push(Alert {
                        active,
                        reason: format!("{stage} · tokens {reason}"),
                        factor: limits.factor,
                        kind: AlertKind::Tokens(stage),
                    });
                }
                let sample = history
                    .get(&(engine.clone(), "review".into()))
                    .map_or(&[][..], |b| &b.rounds);
                let (active, reason) = limits.compare(q.count(), sample, true);
                q.alerts.push(Alert{active,factor:limits.factor,kind:AlertKind::Rework,reason:format!(
                    "retrabalho · rodadas {reason} · correções {} chamadas · novos Reviews {} chamadas",
                    m.corrections.calls,m.reviews.calls
                )});
            }
        }
        Ok(())
    }
}
