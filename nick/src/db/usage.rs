//! Write each session atomically, retaining calls when the source shrinks.
use super::Db;
use crate::{
    tree::NodeId,
    usage::{Call, Collection, Import, QuotaSample, READER_VERSION, ReadStatus, Report, Snapshot},
};
use rusqlite::{Connection, Result, params};

/// The same percentage can be observed repeatedly, including on replay of an older log.
pub(super) fn save_quota(conn: &Connection, engine: &str, q: &QuotaSample) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO usage_quotas(engine,window_minutes,used_percent,resets_at,sampled_at)
         VALUES(?,?,?,?,?)
         ON CONFLICT(engine,window_minutes,resets_at,used_percent) DO UPDATE SET
             sampled_at=excluded.sampled_at
         WHERE excluded.sampled_at>usage_quotas.sampled_at",
    )?
    .execute(params![
        engine,
        q.window_minutes,
        q.used_percent,
        q.resets_at,
        q.sampled_at
    ])?;
    Ok(())
}

impl Db {
    pub fn save_run_settings(&self, id: i64, run: Option<&crate::variants::Applied>) -> Result<()> {
        self.conn.execute(
            "UPDATE usage_agents SET run_model=?2,run_effort=?3 WHERE agent_id=?1",
            params![
                id,
                run.map_or("", |a| a.model.as_str()),
                run.map_or("", |a| a.effort.as_str())
            ],
        )?;
        Ok(())
    }
    pub fn run_settings(&self) -> Result<std::collections::HashMap<i64, crate::variants::Applied>> {
        self.conn
            .prepare(
                "SELECT agent_id,run_model,run_effort FROM usage_agents
                 WHERE agent_id IS NOT NULL AND run_model IS NOT NULL AND run_effort IS NOT NULL",
            )?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    crate::variants::Applied {
                        model: r.get(1)?,
                        effort: r.get(2)?,
                    },
                ))
            })?
            .collect()
    }

    pub fn save_usage(&self, item: &Import) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let engine = item.engine.key();
        let (key, stage) = item
            .named
            .as_ref()
            .map_or((None, None), |(key, stage)| (Some(key), Some(stage.key())));
        let attribution = if item.agent.is_some() {
            "agent"
        } else if key.is_some() {
            "name"
        } else {
            "none"
        };
        let status = match item.reading.status {
            ReadStatus::Ok => "ok",
            ReadStatus::Partial => "partial",
            ReadStatus::Unreadable => "unreadable",
        };
        tx.execute(
            "INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,project_path,
 owner_key,stage,attribution,status,file_size,file_mtime,reader_version,read_at,next_session_id)
 SELECT ?1,?2,?3,?4,?5,coalesce(a.owner_key,?6),coalesce(a.stage,?7),?8,?9,?10,?11,?12,
 strftime('%Y-%m-%dT%H:%M:%fZ','now'),?13
 FROM (SELECT 1) LEFT JOIN usage_agents a ON a.id=?3 WHERE true
 ON CONFLICT(engine,session_id) DO UPDATE SET
 usage_agent_id=coalesce(excluded.usage_agent_id,usage_sessions.usage_agent_id),
 next_session_id=coalesce(excluded.next_session_id,usage_sessions.next_session_id),
 owner_key=CASE WHEN excluded.usage_agent_id IS NOT NULL THEN excluded.owner_key
                ELSE coalesce(usage_sessions.owner_key,excluded.owner_key) END,
 stage=coalesce(excluded.stage,usage_sessions.stage),
 attribution=CASE WHEN usage_sessions.usage_agent_id IS NOT NULL THEN 'agent'
                  WHEN excluded.attribution='none' THEN usage_sessions.attribution
                  ELSE excluded.attribution END,
 status=excluded.status,file_size=excluded.file_size,file_mtime=excluded.file_mtime,
 reader_version=excluded.reader_version,read_at=excluded.read_at
 WHERE (status,file_size,file_mtime,reader_version) IS NOT
 (excluded.status,excluded.file_size,excluded.file_mtime,excluded.reader_version)
 OR (attribution='none' AND excluded.attribution='name') OR
 (excluded.usage_agent_id IS NOT NULL AND excluded.usage_agent_id IS NOT usage_agent_id)",
            params![
                engine,
                item.session,
                item.agent,
                item.project,
                item.path,
                key,
                stage,
                attribution,
                status,
                item.size,
                item.mtime,
                READER_VERSION,
                item.reading.next
            ],
        )?;
        let id: i64 = tx.query_row(
            "SELECT id FROM usage_sessions WHERE engine=? AND session_id=?",
            params![engine, item.session],
            |r| r.get(0),
        )?;
        {
            let mut insert=tx.prepare("INSERT INTO usage_calls(usage_session_id,engine,call_key,at,model,input_new,cache_write,cache_read,output,context,subagent)
 VALUES (?,?,?,?,?,?,?,?,?,?,?)
 ON CONFLICT(engine,call_key) DO UPDATE SET
 model=coalesce(model,excluded.model),
 input_new=nullif(max(ifnull(input_new,-1),ifnull(excluded.input_new,-1)),-1),
 cache_write=nullif(max(ifnull(cache_write,-1),ifnull(excluded.cache_write,-1)),-1),
 cache_read=nullif(max(ifnull(cache_read,-1),ifnull(excluded.cache_read,-1)),-1),
 output=nullif(max(ifnull(output,-1),ifnull(excluded.output,-1)),-1),
 context=nullif(max(ifnull(context,-1),ifnull(excluded.context,-1)),-1)
 WHERE (model IS NULL AND excluded.model IS NOT NULL)
 OR excluded.input_new>ifnull(input_new,-1) OR excluded.cache_write>ifnull(cache_write,-1)
 OR excluded.cache_read>ifnull(cache_read,-1) OR excluded.output>ifnull(output,-1)
 OR excluded.context>ifnull(context,-1)")?;
            for (key, c) in &item.reading.calls {
                insert.execute(params![
                    id,
                    engine,
                    key,
                    c.at,
                    c.model,
                    c.input_new,
                    c.cache_write,
                    c.cache_read,
                    c.output,
                    c.context,
                    c.subagent
                ])?;
            }
        }
        {
            use crate::usage::TurnKind;
            // A resumed agent can get a new session without a continued-in event.
            // Session files are scanned by ID, so the earliest prompt may arrive last.
            let previous: Option<String> = if let Some(agent) = item.agent {
                tx.query_row(
                    "SELECT min(t.at) FROM usage_sessions s JOIN usage_turns t
                  ON t.usage_session_id=s.id WHERE s.usage_agent_id=? AND t.kind='prompt'",
                    [agent],
                    |r| r.get(0),
                )?
            } else {
                None
            };
            let mut insert =
                tx.prepare("INSERT INTO usage_turns VALUES(?,?,?) ON CONFLICT DO NOTHING")?;
            for turn in &item.reading.turns {
                let kind = match turn.kind {
                    TurnKind::Prompt if previous.as_ref().is_some_and(|at| *at < turn.at) => {
                        "message"
                    }
                    TurnKind::Prompt => {
                        if previous.as_ref().is_some_and(|at| *at > turn.at) {
                            tx.execute("UPDATE usage_turns SET kind='message' WHERE kind='prompt'
                                AND usage_session_id IN (SELECT id FROM usage_sessions WHERE usage_agent_id=?)",[item.agent])?;
                        }
                        "prompt"
                    }
                    TurnKind::Message => "message",
                    TurnKind::Interrupt => "interrupt",
                };
                insert.execute(params![id, turn.at, kind])?;
            }
        }
        for q in &item.reading.quotas {
            save_quota(&tx, engine, q)?;
        }
        tx.commit()
    }

    /// Periods are half-open. Identify review milestones on the ticket timeline before
    /// separating motor totals, so a review by the other motor still counts.
    pub fn usage_report(&self, node: NodeId, period: Option<(&str, &str)>) -> Result<Report> {
        let mut report = Report::default();
        let mut cutoff: Option<String> = None;
        let (filter, id) = match node {
            NodeId::Module(_) | NodeId::ReviewChecks(_) => return Ok(report),
            NodeId::Agent(id) => ("agent_id=?1", id),
            NodeId::Project(id) => ("project_id=?1", id),
            NodeId::Epic(id) => ("epic_id=?1", id),
            NodeId::Ticket(id) => {
                if let Some(t) = self.get_ticket(id)? {
                    report.label = match t.stage.as_str() {
                        "done" => "até a aprovação",
                        "rejected" => "até a rejeição",
                        _ => "em andamento",
                    }
                    .into();
                    if matches!(t.stage.as_str(), "done" | "rejected") {
                        cutoff = self.conn.query_row(
                            "SELECT max(changed_at) FROM ticket_stage_changes
                         WHERE ticket_id=? AND to_stage=?",
                            params![id, t.stage],
                            |r| r.get(0),
                        )?;
                    }
                }
                ("ticket_id=?1", id)
            }
        };
        let sql=format!("WITH scope AS (
 SELECT a.id snapshot,a.agent_id,a.name,p.id project_id,t.id ticket_id,coalesce(e.id,t.epic_id) epic_id,
 coalesce(a.owner_key,s.owner_key,'sem ticket') owner,coalesce(a.stage,s.stage,'') stage,
 coalesce(a.engine,s.engine) engine,s.id sid,s.session_id,s.status
 FROM usage_agents a FULL JOIN usage_sessions s ON a.id=s.usage_agent_id
 LEFT JOIN projects p ON p.path=coalesce(a.project_path,s.project_path)
 LEFT JOIN tickets t ON t.project_id=p.id AND t.key=coalesce(a.owner_key,s.owner_key)
 LEFT JOIN epics e ON e.project_id=p.id AND e.key=coalesce(a.owner_key,s.owner_key))
 SELECT scope.engine,owner,stage,snapshot,name,session_id,status,
 c.at,c.model,c.input_new,c.cache_write,c.cache_read,c.output,c.context,c.subagent
 FROM scope LEFT JOIN usage_calls c ON c.usage_session_id=sid WHERE {filter} ORDER BY c.at,c.id");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query([id])?;
        let mut review = None;
        let mut correction = None;
        while let Some(r) = rows.next()? {
            let engine: String = r.get(0)?;
            let stage: String = r.get(2)?;
            let m = report.motors.entry(engine.clone()).or_default();
            let agent = match r.get::<_, Option<i64>>(3)? {
                Some(id) => Some(format!("#{id} {}", r.get::<_, String>(4)?)),
                None => None,
            };
            let session = r.get::<_, Option<String>>(5)?;
            let partial = r.get::<_, Option<String>>(6)?.as_deref() != Some("ok");
            let at = r.get::<_, Option<String>>(7)?;
            if let Some(name) = &agent {
                let totals = m.agents.entry(name.clone()).or_default();
                totals.has_reading |= !partial || at.is_some();
                totals.partial |= partial;
            }
            let Some(session) = session else { continue };
            let Some(at) = at else {
                let totals = m.sessions.entry(session).or_default();
                totals.has_reading = !partial;
                totals.partial = partial;
                m.total.has_reading |= !partial;
                m.total.partial |= partial;
                continue;
            };
            let call = Call {
                at,
                model: r.get(8)?,
                input_new: r.get(9)?,
                cache_write: r.get(10)?,
                cache_read: r.get(11)?,
                output: r.get(12)?,
                context: r.get(13)?,
                subagent: r.get(14)?,
            };
            let at = call.at.as_str();
            let fixed = stage == "development" && review.as_deref().is_some_and(|t: &str| at > t);
            let again = stage == "review" && correction.as_deref().is_some_and(|t: &str| at > t);
            if fixed {
                correction.get_or_insert_with(|| at.to_owned());
            }
            if stage == "review" {
                review.get_or_insert_with(|| at.to_owned());
            }
            if period.is_some_and(|(start, end)| at < start || at >= end) {
                continue;
            }
            if cutoff.as_deref().is_some_and(|end| at > end) {
                m.after.add(&call, &engine, partial);
                continue;
            }
            if m.first.is_empty() {
                m.first = at.into();
            }
            m.last = at.into();
            m.total.add(&call, &engine, partial);
            if matches!(node, NodeId::Ticket(_)) {
                if fixed {
                    m.corrections.add(&call, &engine, partial)
                }
                if again {
                    m.reviews.add(&call, &engine, partial)
                }
            }
            m.stages
                .entry(stage)
                .or_default()
                .add(&call, &engine, partial);
            m.tickets
                .entry(r.get(1)?)
                .or_default()
                .add(&call, &engine, partial);
            if let Some(name) = agent {
                m.agents
                    .entry(name)
                    .or_default()
                    .add(&call, &engine, partial);
            }
            m.sessions
                .entry(session)
                .or_default()
                .add(&call, &engine, partial);
        }
        for m in report.motors.values_mut() {
            m.missing = m.agents.values().filter(|agent| !agent.has_reading).count();
            m.total.partial |= m.missing > 0;
        }
        let mut q=self.conn.prepare("SELECT engine,window_minutes,used_percent,resets_at,sampled_at FROM
 (SELECT *,row_number() OVER(PARTITION BY engine,window_minutes ORDER BY sampled_at DESC,rowid DESC) n FROM usage_quotas) WHERE n=1")?;
        report.quotas = q
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    QuotaSample {
                        window_minutes: r.get(1)?,
                        used_percent: r.get(2)?,
                        resets_at: r.get(3)?,
                        sampled_at: r.get(4)?,
                    },
                ))
            })?
            .collect::<Result<_>>()?;
        if period.is_none() {
            self.quality(node, &mut report)?;
        }
        Ok(report)
    }

    pub fn collection(&self) -> Result<crate::usage::Collection> {
        let agents = self
            .conn
            .prepare(
                "SELECT id,project_path,engine,session_id,resume_session_id FROM usage_agents",
            )?
            .query_map([], |r| {
                Ok(Snapshot {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    engine: r.get(2)?,
                    session: r.get(3)?,
                    resume: r.get(4)?,
                })
            })?
            .collect::<Result<_>>()?;
        let mut sessions = self.conn.prepare(
            "SELECT engine,session_id,file_size,file_mtime,usage_agent_id
             FROM usage_sessions WHERE reader_version=? AND file_size IS NOT NULL
             AND file_mtime IS NOT NULL",
        )?;
        let known = sessions
            .query_map([READER_VERSION], |r| {
                Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?)))
            })?
            .collect::<Result<_>>()?;
        let continuations = self
            .conn
            .prepare(
                "SELECT project_path,next_session_id,session_id FROM usage_sessions
             WHERE engine='claude' AND next_session_id IS NOT NULL",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_>>()?;
        let reviews = self.conn.prepare(
            "SELECT s.project_path,coalesce(a.owner_key,s.owner_key),max(r.file_mtime)
            FROM usage_sessions s JOIN projects p ON p.path=s.project_path
            LEFT JOIN usage_agents a ON a.id=s.usage_agent_id LEFT JOIN review_rounds r ON r.usage_session_id=s.id
            WHERE s.stage='review' AND s.attribution!='none' AND coalesce(a.owner_key,s.owner_key) IS NOT NULL
            GROUP BY 1,2",
        )?
        .query_map([],|r|Ok(((r.get(0)?,r.get(1)?),r.get(2)?)))?
        .collect::<Result<_>>()?;
        let reviewers=self.conn.prepare("SELECT id,owner_key FROM usage_agents WHERE stage='review' AND owner_key IS NOT NULL")?
            .query_map([],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<Result<_>>()?;
        let mut corrections = std::collections::BTreeMap::new();
        for row in self
            .conn
            .prepare(&format!(
                "SELECT project_path,owner_key,at {DEVELOPMENTS}
                 ORDER BY julianday(at),id"
            ))?
            .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
        {
            // In the order of the instant: the last one wins.
            let (owner, at): ((String, String), String) = row?;
            corrections.insert(owner, at);
        }
        Ok(Collection {
            corrections,
            legacy_reviews: self.legacy_reviews.clone(),
            reviews,
            reviewers,
            continuations,
            projects: self.list_projects("auto_scrum")?,
            agents,
            known,
        })
    }

    pub(crate) fn record_claude_quota(&self, file: &std::path::Path) -> Result<()> {
        let Ok((_, mtime)) = crate::usage::stamp(file) else {
            return Ok(());
        };
        let at: String = self.conn.query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?1,'unixepoch')",
            [mtime as f64 / 1e9],
            |r| r.get(0),
        )?;
        for q in crate::claude::usage::quotas(file, &at) {
            save_quota(&self.conn, "claude", &q)?;
        }
        Ok(())
    }
}

/// NS-104, D7: when a Development of a ticket may have started to change the code: the opening of
/// each agent and, since the NS-108, each delivery to one. Ordered by the instant (`julianday`,
/// never the text: the formats of RFC 3339 differ). From `usage_agents`, which outlives the removal
/// of an agent (NS-90).
const DEVELOPMENTS: &str = "FROM (SELECT u.id,u.project_path,u.owner_key,t.at FROM usage_agents u
     JOIN (SELECT id AS agent,opened_at AS at FROM usage_agents
           UNION ALL SELECT usage_agent_id,delivered_at FROM development_deliveries) t
     ON t.agent=u.id WHERE u.stage='development' AND u.owner_type='ticket') WHERE true";

impl Db {
    /// NS-104, D7: when a Development last opened, or received something back (NS-108), for the
    /// ticket `key` of the project at `path`.
    pub fn last_development(&self, path: &str, key: &str) -> Result<Option<String>> {
        self.conn
            .prepare(&format!(
                "SELECT at {DEVELOPMENTS} AND project_path=?1 AND owner_key=?2
                 ORDER BY julianday(at) DESC,id DESC LIMIT 1"
            ))?
            .query_map([path, key], |r| r.get(0))?
            .next()
            .transpose()
    }

    pub fn save_review(
        &self,
        path: &str,
        key: &str,
        summary: &crate::docs::ReviewSummary,
        mtime: i64,
    ) -> Result<()> {
        use crate::docs::ReviewSummary;
        let tx = self.conn.unchecked_transaction()?;
        {
            // Only accept a file written during a review. Attribute each entry by its own
            // timestamp, leaving overlapping sessions unresolved rather than guessing.
            const WINDOWS: &str = "WITH windows AS (
                SELECT s.id,min(julianday(c.at)) start,max(julianday(c.at))+5.0/1440 finish
                FROM usage_sessions s JOIN usage_calls c ON c.usage_session_id=s.id
                LEFT JOIN usage_agents a ON a.id=s.usage_agent_id
                WHERE s.project_path=?1 AND coalesce(a.owner_key,s.owner_key)=?2
                AND s.stage='review' AND s.attribution IN ('agent','name')
                GROUP BY s.id)";
            let sql=format!("{WINDOWS},
                active AS (SELECT id FROM windows WHERE julianday(?3) BETWEEN start AND finish)
                INSERT INTO review_rounds(usage_session_id,turn_at,result,high,medium,low,status,file_mtime,recorded_at,escaped,introduced)
                SELECT usage_session_id,at,?4,?5,?6,?7,?8,?9,strftime('%Y-%m-%dT%H:%M:%fZ','now'),?11,?12
                FROM usage_turns WHERE usage_session_id=(SELECT id FROM active)
                AND EXISTS(SELECT 1 FROM windows WHERE julianday(?9 / 1e9,'unixepoch') BETWEEN start AND finish)
                AND (SELECT count(*) FROM active)=1 AND kind!='interrupt'
                AND julianday(at)<=julianday(?3) ORDER BY julianday(at) DESC LIMIT 1
                ON CONFLICT(usage_session_id,turn_at) DO UPDATE SET result=excluded.result,
                high=excluded.high,medium=excluded.medium,low=excluded.low,status=excluded.status,
                file_mtime=excluded.file_mtime,
                escaped=CASE WHEN ?10 THEN excluded.escaped ELSE escaped END,
                introduced=CASE WHEN ?10 THEN excluded.introduced ELSE introduced END,
                recorded_at=CASE WHEN (result,high,medium,low) IS (excluded.result,excluded.high,excluded.medium,excluded.low)
                    THEN recorded_at ELSE excluded.recorded_at END
                WHERE excluded.file_mtime>=file_mtime AND ((result,high,medium,low)
                IS NOT (excluded.result,excluded.high,excluded.medium,excluded.low)
                OR (?10 AND (file_mtime,escaped,introduced) IS NOT (excluded.file_mtime,excluded.escaped,excluded.introduced)))");
            let mut save = tx.prepare(&sql)?;
            let mut unreadable = matches!(summary, ReviewSummary::Unreadable);
            if let ReviewSummary::Rounds(rows) = summary {
                for (index, row) in rows.iter().enumerate() {
                    let latest = index + 1 == rows.len();
                    let [h, m, l] = row.severity;
                    let origins = if !latest {
                        None
                    } else if index == 0 {
                        Some([0, 0])
                    } else {
                        row.origins
                    };
                    let changed = save.execute(params![
                        path,
                        key,
                        row.at,
                        if row.approved { "approved" } else { "rejected" },
                        h,
                        m,
                        l,
                        "ok",
                        mtime,
                        latest,
                        origins.map(|m| m[0]),
                        origins.map(|m| m[1])
                    ])?;
                    if latest && changed == 0 {
                        // Only the latest entry can fall back to the current file time.
                        // Preserve the ambiguity rule when more than one window matches.
                        let valid = format!(
                            "{WINDOWS} SELECT EXISTS(
                            SELECT 1 FROM windows WHERE julianday(?3) BETWEEN start AND finish)"
                        );
                        unreadable = !tx.query_row(&valid, params![path, key, row.at], |r| {
                            r.get::<_, bool>(0)
                        })?;
                    }
                }
            }
            if unreadable {
                let at: String = tx.query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',? / 1e9,'unixepoch')",
                    [mtime],
                    |r| r.get(0),
                )?;
                save.execute(params![
                    path,
                    key,
                    at,
                    None::<i64>,
                    None::<i64>,
                    None::<i64>,
                    None::<i64>,
                    "unreadable",
                    mtime,
                    true,
                    None::<i64>,
                    None::<i64>
                ])?;
            }
        }
        tx.commit()
    }
}
