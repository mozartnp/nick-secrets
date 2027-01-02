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
    /// The Development after the first Review of the ticket, as `usage::Motor::corrections`.
    corrections: Option<Totals>,
}
use crate::variants::{Arm, Group, Sample, Section, SuiteSection, VariantReport, group};
#[derive(Default)]
struct Samples {
    metrics: Metrics,
    project: VariantReport,
    tickets: BTreeMap<i64, VariantReport>,
}
type Metrics = BTreeMap<(String, i64), TicketData>;
#[derive(Default)]
pub(super) struct Cache {
    revision: (u64, i64),
    projects: BTreeMap<i64, std::sync::Arc<Samples>>,
}
/// A change of stage that reopens a closed ticket (NS-103), over `ticket_stage_changes`.
const REOPENING: &str = "from_stage IN ('done','rejected') AND to_stage NOT IN ('done','rejected')";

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
                WHERE ticket_id IN (SELECT id FROM tickets WHERE {col}=?) AND {REOPENING}"
            );
            report.reopened = self.conn.query_row(&sql, [id], |r| r.get(0))?;
        }
        let project = match node {
            NodeId::Ticket(id) => self.get_ticket(id)?.map(|t| t.project_id),
            NodeId::Project(id) => Some(id),
            _ => None,
        };
        let data = if let Some(project) = project {
            self.project_samples(project)?
        } else {
            std::sync::Arc::new(self.samples(filter, id)?)
        };
        match node {
            NodeId::Project(_) => report.variants = data.project.clone(),
            NodeId::Ticket(id) => {
                report.variants = data.tickets.get(&id).cloned().unwrap_or_default()
            }
            NodeId::Agent(id) => {
                use rusqlite::OptionalExtension;
                let ticket = self
                    .conn
                    .query_row(
                        "SELECT t.project_id,t.id FROM agents a JOIN tickets t ON a.ticket_id=t.id
                         WHERE a.id=? AND EXISTS(SELECT 1 FROM usage_agents u
                                                 WHERE u.ticket_id=t.id AND u.draw IS NOT NULL)",
                        [id],
                        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                    )
                    .optional()?;
                if let Some((project, ticket)) = ticket {
                    report.variants = self
                        .project_samples(project)?
                        .tickets
                        .get(&ticket)
                        .cloned()
                        .unwrap_or_default();
                } else if let Ok((_, Some(label))) = self.agent_choice(id) {
                    let key = self.conn.query_row(
                        "SELECT stage,engine FROM agents WHERE id=?",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    report.variants.labels.insert(key, label);
                }
            }
            _ => {}
        }
        self.fill_quality(node, report, &data.metrics, project)
    }

    fn project_samples(&self, project: i64) -> Result<std::sync::Arc<Samples>> {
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
        Ok(match cache.projects.entry(project) {
            std::collections::btree_map::Entry::Occupied(slot) => slot.get().clone(),
            std::collections::btree_map::Entry::Vacant(slot) => slot
                .insert({
                    // NS-91: the comparison of the variants is by project, so it rides only on
                    // the snapshot of the project.
                    let mut samples = self.samples("p.id=?1", project)?;
                    self.variant_samples(project, &mut samples)?;
                    self.suite_samples(project, &mut samples)?;
                    self.giveback_samples(project, &mut samples)?;
                    self.origin_samples(project, &mut samples)?;
                    samples.into()
                })
                .clone(),
        })
    }
    fn samples(&self, filter: &str, id: i64) -> Result<Samples> {
        let mut data = Metrics::new();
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
          SELECT scope.engine,ticket,stage,c.at,c.input_new,c.cache_write,c.cache_read,c.output,
          stage='development' AND
          c.at>min(CASE WHEN stage='review' THEN c.at END) OVER (PARTITION BY ticket)
          FROM scope JOIN usage_calls c ON c.usage_session_id=sid
          WHERE done AND (cutoff IS NULL OR c.at<=cutoff)"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            let engine: String = r.get(0)?;
            let ticket = data.entry((engine.clone(), r.get(1)?)).or_default();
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
            // NULL: the ticket has no Review.
            if r.get::<_, Option<bool>>(8)? == Some(true) {
                let corrections = ticket.corrections.get_or_insert_default();
                corrections.add(&call, &engine, false);
            }
            let totals = ticket.consumption.entry(r.get(2)?).or_default();
            totals.add(&call, &engine, false);
        }
        let sql = format!(
            "{scope},
          metrics AS (
          SELECT sid,min(c.at) first,max(c.at) last
          FROM scope JOIN usage_calls c ON c.usage_session_id=sid GROUP BY sid)
          SELECT engine,ticket,stage,coalesce(done,0),scope.status!='ok' OR reader_version<2,
          first,last,u.at,u.kind,r.result,r.high,r.medium,r.low,
          EXISTS(SELECT 1 FROM review_rounds WHERE usage_session_id=sid),sid,r.status IS NOT NULL,r.escaped,r.introduced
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
                    origins: r
                        .get::<_, Option<i64>>(16)?
                        .zip(r.get(17)?)
                        .map(|(a, b)| [a, b]),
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
        Ok(Samples {
            metrics: data,
            ..Default::default()
        })
    }
    fn fill_quality(
        &self,
        node: NodeId,
        report: &mut Report,
        data: &Metrics,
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

struct Assignment {
    actual: Option<i64>,
    draw: Option<String>,
    name: Option<String>,
}
impl Db {
    fn variant_samples(&self, project: i64, data: &mut Samples) -> Result<()> {
        let mut stmt = self.conn.prepare(&format!(
            "WITH tested AS (
                 SELECT DISTINCT u.ticket_id id FROM usage_agents u JOIN tickets t ON t.id=u.ticket_id
                 WHERE t.project_id=?1 AND u.draw IS NOT NULL),
             reopened AS (
                 SELECT ticket_id id,count(*) n FROM ticket_stage_changes
                 WHERE ticket_id IN (SELECT id FROM tested) AND {REOPENING} GROUP BY ticket_id)
             SELECT a.ticket_id,a.stage,a.engine,a.variant_id,a.draw,a.drawn_variant_id,v.name,
                    v.fingerprint,coalesce(r.n,0),
                    EXISTS(SELECT 1 FROM usage_sessions s WHERE s.usage_agent_id=a.id AND s.status='ok')
             FROM usage_agents a JOIN tested x ON x.id=a.ticket_id
             LEFT JOIN reopened r ON r.id=a.ticket_id
             LEFT JOIN variants v ON v.id=a.drawn_variant_id
             ORDER BY a.ticket_id,a.id"
        ))?;
        let mut rows = stmt.query([project])?;
        let mut assignments = BTreeMap::new();
        let mut sections: BTreeMap<_, BTreeMap<Option<i64>, Arm>> = BTreeMap::new();
        let mut reopened = BTreeMap::new();
        let mut missing = std::collections::BTreeSet::new();
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let key = (r.get::<_, String>(1)?, r.get::<_, String>(2)?);
            let draw: Option<String> = r.get(4)?;
            let name = r
                .get::<_, Option<String>>(6)?
                .zip(r.get::<_, Option<String>>(7)?)
                .map(|(n, hash)| format!("{n} · {hash:.8}"));
            if let Some(status) = &draw {
                let arm = sections
                    .entry(key.clone())
                    .or_default()
                    .entry(r.get(5)?)
                    .or_default();
                arm.draws += 1;
                arm.refused += usize::from(status == "refused");
                if let Some(n) = &name {
                    arm.name = n.clone();
                }
            }
            reopened.insert(id, r.get::<_, i64>(8)?);
            if !r.get::<_, bool>(9)? {
                missing.insert(id);
            }
            assignments
                .entry((id, key))
                .or_insert_with(Vec::new)
                .push(Assignment {
                    actual: r.get(3)?,
                    draw,
                    name,
                });
        }
        for ((id, key), agents) in assignments {
            if !agents.iter().any(|a| a.draw.is_some()) {
                continue;
            }
            let g = group(
                &agents
                    .iter()
                    .map(|a| (a.actual, a.draw.as_deref()))
                    .collect::<Vec<_>>(),
            );
            let label = match g {
                Group::Outside => "fora do teste".into(),
                Group::Refused => "recusada".into(),
                Group::Mixed => "misto".into(),
                Group::Default => "padrão (sorteado)".into(),
                Group::Variant(_) => agents[0].name.clone().unwrap_or_default(),
            };
            data.tickets
                .entry(id)
                .or_default()
                .labels
                .insert(key.clone(), label);
            let arm = match g {
                Group::Default => None,
                Group::Variant(v) => Some(v),
                _ => continue,
            };
            if !missing.contains(&id)
                && let Some(sample) =
                    ticket_sample(&data.metrics, id, &key.0, &key.1, reopened[&id])
            {
                sections
                    .get_mut(&key)
                    .unwrap()
                    .entry(arm)
                    .or_default()
                    .samples
                    .push(sample);
            }
        }
        data.project.sections = sections
            .into_iter()
            .map(|(key, arms)| (key, Section::compare(arms)))
            .collect();
        Ok(())
    }

    /// NS-96: the comparison of the suite before the Review, only in a project where some Review
    /// got a result or the request to run it (NS-109): the tickets by what their Reviews of each
    /// engine received, all of them the same, or the ticket is mixed. An agent with no
    /// call (opened and closed) received nothing that counts; a ticket with an agent not read
    /// whole is out, as in the variants.
    fn suite_samples(&self, project: i64, data: &mut Samples) -> Result<()> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT a.ticket_id,a.engine,
                    count(DISTINCT a.id),
                    count(DISTINCT d.usage_agent_id),
                    (SELECT count(*) FROM ticket_stage_changes
                     WHERE ticket_id=a.ticket_id AND {REOPENING}),
                    EXISTS(SELECT 1 FROM usage_agents u WHERE u.ticket_id=a.ticket_id
                           AND NOT EXISTS(SELECT 1 FROM usage_sessions s
                                          WHERE s.usage_agent_id=u.id AND s.status='ok')),
                    count(DISTINCT q.usage_agent_id)
             FROM usage_agents a JOIN tickets t ON t.id=a.ticket_id
             LEFT JOIN check_deliveries d ON d.usage_agent_id=a.id
             LEFT JOIN check_requests q ON q.usage_agent_id=a.id
             WHERE t.project_id=?1 AND t.stage='done' AND a.stage='review'
               AND EXISTS(SELECT 1 FROM usage_sessions s JOIN usage_calls c
                          ON c.usage_session_id=s.id WHERE s.usage_agent_id=a.id)
               AND EXISTS(SELECT 1 FROM usage_agents u JOIN tickets x ON x.id=u.ticket_id
                          WHERE x.project_id=?1
                            AND (EXISTS(SELECT 1 FROM check_deliveries e
                                        WHERE e.usage_agent_id=u.id)
                                 OR EXISTS(SELECT 1 FROM check_requests e
                                           WHERE e.usage_agent_id=u.id)))
             GROUP BY a.ticket_id,a.engine ORDER BY a.ticket_id"
        ))?;
        let mut rows = stmt.query([project])?;
        let mut engines: BTreeMap<String, (BTreeMap<Option<i64>, Arm>, usize)> = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let (id, engine): (i64, String) = (r.get(0)?, r.get(1)?);
            let (reviews, received, asked): (i64, i64, i64) = (r.get(2)?, r.get(3)?, r.get(6)?);
            let (arms, mixed) = engines.entry(engine.clone()).or_default();
            let arm = match (received, asked) {
                (0, 0) => None,
                (all, 0) if all == reviews => Some(WITH_RESULT),
                (0, all) if all == reviews => Some(BY_AGENT),
                _ => {
                    *mixed += 1;
                    continue;
                }
            };
            if r.get::<_, bool>(5)? {
                continue;
            }
            if let Some(sample) = ticket_sample(&data.metrics, id, "review", &engine, r.get(4)?) {
                arms.entry(arm).or_default().samples.push(sample);
            }
        }
        data.project.suite = engines
            .into_iter()
            .map(|(engine, (mut arms, mixed))| {
                arms.entry(Some(WITH_RESULT)).or_default().name = "com resumo".into();
                if let Some(arm) = arms.get_mut(&Some(BY_AGENT)) {
                    arm.name = "suíte pelo agente".into();
                }
                let section = Section::compare(arms);
                (engine, SuiteSection { section, mixed })
            })
            .collect();
        Ok(())
    }

    fn origin_samples(&self, project: i64, data: &mut Samples) -> Result<()> {
        use crate::quality::{later_problems, ordered_rounds};
        const MARKED: i64 = 1;
        let mut engines: BTreeMap<String, (BTreeMap<Option<i64>, Arm>, usize)> = BTreeMap::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.id,
                    (SELECT count(*) FROM ticket_stage_changes
                     WHERE ticket_id=t.id AND {REOPENING}),
                    EXISTS(SELECT 1 FROM usage_agents u WHERE u.ticket_id=t.id
                           AND NOT EXISTS(SELECT 1 FROM usage_sessions s
                                          WHERE s.usage_agent_id=u.id AND s.status='ok'))
             FROM tickets t WHERE t.project_id=? AND t.stage='done' ORDER BY t.id"
        ))?;
        let mut rows = stmt.query([project])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let reviews = crate::agents::Engine::ALL
                .into_iter()
                .filter_map(|engine| {
                    let metrics = data.metrics.get(&(engine.key().into(), id))?;
                    (!metrics.quality.rounds.is_empty())
                        .then_some((engine.key(), &metrics.quality.rounds))
                })
                .collect::<Vec<_>>();
            let rounds = ordered_rounds(reviews.iter().flat_map(|(_, rounds)| rounds.iter()));
            let known = rounds.iter().filter(|r| r.origins.is_some()).count();
            for (engine, _) in reviews {
                let (arms, mixed) = engines.entry(engine.into()).or_default();
                if known > 0 && known < rounds.len() {
                    *mixed += 1;
                    continue;
                }
                if row.get::<_, bool>(2)? {
                    continue;
                }
                if let Some(mut sample) =
                    ticket_sample(&data.metrics, id, "review", engine, row.get(1)?)
                {
                    (sample.later, sample.origins) = later_problems(&rounds);
                    arms.entry((known > 0).then_some(MARKED))
                        .or_default()
                        .samples
                        .push(sample);
                }
            }
        }
        if engines
            .values()
            .any(|(arms, _)| arms.contains_key(&Some(MARKED)))
        {
            for (engine, (mut arms, mixed)) in engines {
                arms.entry(Some(MARKED)).or_default().name = "com marcas".into();
                data.project.origins.insert(
                    engine,
                    SuiteSection {
                        section: Section::compare(arms),
                        mixed,
                    },
                );
            }
        }
        Ok(())
    }

    /// NS-108: the comparison of the corrections, only in a project where some round went back: the
    /// done tickets with a rejected round, by whether all of those rounds were delivered, or none.
    /// Its `stage` is the consumption of the corrections, by the engine that made them. As in
    /// `suite_samples`, a ticket with an agent not read whole is out.
    fn giveback_samples(&self, project: i64, data: &mut Samples) -> Result<()> {
        let mut stmt = self.conn.prepare(&format!(
            "WITH given AS (
                 SELECT u.ticket_id id,count(DISTINCT d.review_at) n
                 FROM development_deliveries d JOIN usage_agents u ON u.id=d.usage_agent_id
                 JOIN tickets t ON t.id=u.ticket_id
                 WHERE t.project_id=?1 AND d.review_at IS NOT NULL GROUP BY u.ticket_id)
             SELECT t.id,coalesce(g.n,0),
                    (SELECT count(*) FROM ticket_stage_changes
                     WHERE ticket_id=t.id AND {REOPENING}),
                    EXISTS(SELECT 1 FROM usage_agents u WHERE u.ticket_id=t.id
                           AND NOT EXISTS(SELECT 1 FROM usage_sessions s
                                          WHERE s.usage_agent_id=u.id AND s.status='ok'))
             FROM tickets t LEFT JOIN given g ON g.id=t.id
             WHERE t.project_id=?1 AND t.stage='done' AND EXISTS(SELECT 1 FROM given)
             ORDER BY t.id"
        ))?;
        let mut rows = stmt.query([project])?;
        let mut engines: BTreeMap<String, (BTreeMap<Option<i64>, Arm>, usize)> = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let (id, given): (i64, i64) = (r.get(0)?, r.get(1)?);
            let of = |engine: crate::agents::Engine| {
                data.metrics
                    .get(&(engine.key().into(), id))
                    .map(|metrics| (engine.key(), metrics))
            };
            let rejected = crate::agents::Engine::ALL
                .into_iter()
                .filter_map(of)
                .flat_map(|(_, metrics)| &metrics.quality.rounds)
                .filter(|round| round.approved == Some(false))
                .count() as i64;
            if rejected == 0 {
                continue;
            }
            for (engine, metrics) in crate::agents::Engine::ALL.into_iter().filter_map(of) {
                let Some(corrections) = &metrics.corrections else {
                    continue;
                };
                let (arms, mixed) = engines.entry(engine.into()).or_default();
                let arm = match given {
                    0 => None,
                    all if all == rejected => Some(GIVEN_BACK),
                    _ => {
                        *mixed += 1;
                        continue;
                    }
                };
                if r.get::<_, bool>(3)? {
                    continue;
                }
                let sample = ticket_sample(&data.metrics, id, "development", engine, r.get(2)?);
                if let Some((sample, stage)) = sample.zip(tokens(corrections)) {
                    let sample = Sample { stage, ..sample };
                    arms.entry(arm).or_default().samples.push(sample);
                }
            }
        }
        data.project.givebacks = engines
            .into_iter()
            .map(|(engine, (mut arms, mixed))| {
                arms.entry(Some(GIVEN_BACK)).or_default().name = "com entrega".into();
                let section = Section::compare(arms);
                (engine, SuiteSection { section, mixed })
            })
            .collect();
        Ok(())
    }
}

/// The group of the tickets whose rejected rounds all went back to the Development.
const GIVEN_BACK: i64 = 1;
/// The groups of the suite before the Review, in the order they are shown.
const WITH_RESULT: i64 = 1;
const BY_AGENT: i64 = 2;

fn ticket_sample(
    metrics: &Metrics,
    id: i64,
    stage: &str,
    engine: &str,
    reopened: i64,
) -> Option<Sample> {
    let d = metrics.get(&(engine.into(), id))?;
    let activity = d.quality.stages.get(stage)?;
    let stage = tokens(d.consumption.get(stage)?)?;
    let mut ticket = 0i64;
    let mut quality = Quality::default();
    for motor in crate::agents::Engine::ALL {
        let Some(data) = metrics.get(&(motor.key().into(), id)) else {
            continue;
        };
        if !data.done || data.quality.stages.values().any(|a| a.partial) {
            return None;
        }
        for totals in data.consumption.values() {
            ticket = ticket.checked_add(tokens(totals)?)?;
        }
        quality.rounds.extend_from_slice(&data.quality.rounds);
    }
    Some(Sample {
        ticket,
        stage,
        reopened,
        rounds: quality.count(),
        severity: quality
            .severity()
            .and_then(|(s, partial)| (!partial).then_some(s)),
        interventions: activity.interventions.map(|n| n as i64),
        ..Default::default()
    })
}
