use nick::{agents::Engine, codex, db::Db, usage::Import};
use std::path::Path;

#[test]
fn repeated_import_and_duplicate_call_across_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let conn = db.connection();
    let mut import = Import {
        engine: Engine::Codex,
        session: "s".into(),
        project: "p".into(),
        path: "/p".into(),
        agent: None,
        named: None,
        size: 100,
        mtime: 12,
        reading: codex::usage::read(Path::new("tests/ns90.jsonl")),
    };
    db.save_usage(&import).unwrap();
    let changes = conn.total_changes();
    db.save_usage(&import).unwrap();
    assert_eq!(changes, conn.total_changes());
    import.session = "another".into();
    import.reading.calls.values_mut().next().unwrap().output = Some(7);
    db.save_usage(&import).unwrap();
    import.reading.calls.clear();
    db.save_usage(&import).unwrap();
    let totals: (i64, i64, i64) = conn
        .query_row(
            "SELECT count(*),sum(output),(SELECT count(*) FROM usage_quotas) FROM usage_calls",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(totals, (1, 7, 2));
}

#[test]
fn ticket_boundaries_and_groups() {
    use nick::tree::NodeId::*;
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let c = db.connection();
    c.execute_batch("INSERT INTO projects(module_id,name,path,created_at) VALUES(1,'p','/p','t');
 INSERT INTO epics(project_id,key,is_provisional,title,created_at) VALUES(1,'E',0,'e','t');
 INSERT INTO tickets(project_id,key,is_provisional,title,created_at,epic_id) VALUES(1,'T',0,'t','t',1);
 INSERT INTO usage_sessions(engine,session_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at)
 VALUES('claude','d','p','/p','T','development','name','ok',1,'t'),
 ('codex','r','p','/p','T','review','name','ok',1,'t');
 INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,subagent) VALUES
 (1,'claude','a','2026-01-01',10,2,0);").unwrap();
    let report = || db.usage_report(Ticket(1), None).unwrap();
    assert_eq!(report().motors["claude"].corrections.calls, 0);
    c.execute_batch("INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,subagent) VALUES
 (2,'codex','b','2026-01-02',5,4,0);
 UPDATE tickets SET stage='done';
 INSERT INTO ticket_stage_changes(ticket_id,from_stage,to_stage,source,changed_at) VALUES(1,'review','done','operator','2026-01-02');").unwrap();
    assert_eq!(report().motors["codex"].total.input, Some(5));
    c.execute_batch("INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,subagent) VALUES
 (1,'claude','c','2026-01-03',7,1,0),(2,'codex','d','2026-01-04',3,NULL,0);").unwrap();
    assert_eq!(report().motors["claude"].after.calls, 1);
    c.execute_batch("UPDATE tickets SET stage='review'")
        .unwrap();
    let r = report();
    assert_eq!(r.label, "em andamento");
    assert_eq!(r.motors["claude"].corrections.input, Some(8));
    assert_eq!(r.motors["codex"].reviews.calls, 1);
    assert_eq!(r.motors["claude"].total.output, None);
    for node in [Project(1), Epic(1), Ticket(1)] {
        let all = db.usage_report(node, None).unwrap();
        let part = |a, b| {
            db.usage_report(node, Some((a, b))).unwrap().motors["claude"]
                .total
                .input
                .unwrap()
        };
        assert_eq!(all.motors["claude"].stages["development"].input, Some(20));
        assert_eq!(
            part("2026-01-01", "2026-01-03") + part("2026-01-03", "2026-01-05"),
            20
        );
    }
    c.execute_batch("UPDATE tickets SET stage='done'; INSERT INTO ticket_stage_changes(ticket_id,from_stage,to_stage,source,changed_at) VALUES(1,'review','done','operator','2026-01-04');").unwrap();
    assert_eq!(report().motors["claude"].total.calls, 2);
    c.execute_batch("UPDATE tickets SET stage='rejected'; INSERT INTO ticket_stage_changes(ticket_id,from_stage,to_stage,source,reason,changed_at) VALUES(1,'review','rejected','operator','teste','2026-01-03');").unwrap();
    assert_eq!(report().label, "até a rejeição");
    assert_eq!(report().motors["codex"].total.calls, 1);
}

#[test]
fn writers_and_history_survive_removal() {
    use nick::{db::Owner, tree::NodeId};
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let c = db.connection();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    c.execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'private','t')").unwrap();
    let owner = Owner::Ticket(1);
    let a = db
        .insert_agent(owner, "development", "codex", "nick", "a", "T", None)
        .unwrap();
    db.set_codex_session(a.id, "thread").unwrap();
    let snapshot = |session: &str| {
        c.query_row(
            "SELECT id FROM usage_agents WHERE resume_session_id=?",
            [session],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    let id = snapshot("thread");
    let item = Import {
        engine: Engine::Codex,
        session: "thread".into(),
        project: "p".into(),
        path: "/p".into(),
        agent: Some(id),
        named: None,
        size: 4,
        mtime: 1,
        reading: codex::usage::read(Path::new("tests/ns90.jsonl")),
    };
    db.save_usage(&item).unwrap();
    db.delete_agent(a.id).unwrap();
    let b = db
        .insert_linked_agent(
            owner,
            "review",
            Engine::Claude,
            "new",
            Some("linked"),
            "b",
            "T",
            None,
        )
        .unwrap()
        .unwrap();
    assert_eq!(a.id, b.id);
    let linked = snapshot("linked");
    db.resume_agent(b.id, "next").unwrap();
    assert_eq!(snapshot("next"), linked);
    let r = db.usage_report(NodeId::Agent(b.id), None).unwrap();
    assert!(!r.motors.contains_key("codex"));
    let r = db.usage_report(NodeId::Ticket(1), None).unwrap();
    assert_eq!(r.motors["codex"].total.calls, 1);
    assert_eq!(r.motors["codex"].total.peak, None);
    assert_eq!(r.motors["claude"].missing, 1);
    db.delete_agent(b.id).unwrap();
    db.insert_linked_agent(
        owner,
        "development",
        Engine::Codex,
        "nick",
        None,
        "a",
        "T",
        None,
    )
    .unwrap()
    .unwrap();
    assert_eq!(snapshot("nick"), id);
    c.execute_batch("DELETE FROM projects").unwrap();
    let result:i64=c.query_row("SELECT sum(output) FROM usage_calls c JOIN usage_sessions s ON s.id=c.usage_session_id JOIN usage_agents a ON a.id=s.usage_agent_id WHERE a.project_path='/p' AND a.owner_key='T' AND a.stage='development'",[],|r|r.get(0)).unwrap();
    assert_eq!(result, 5);
}

#[test]
fn unreadable_sessions_count_as_missing_and_explicit_zero_is_known() {
    use nick::tree::NodeId;
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let c = db.connection();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    c.execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'title','t');
 INSERT INTO agents(ticket_id,stage,session_id,name,opened_at,state) VALUES(1,'po','s','p','t','stopped');
 INSERT INTO usage_sessions(engine,session_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at,usage_agent_id)
 VALUES('claude','s','p','/p','T','po','agent','unreadable',1,'t',1),
 ('claude','t','p','/p','T','review','name','ok',1,'t',NULL);
 INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,cache_read,output,context,subagent)
 VALUES(2,'claude','c','2026-01-01',1,2,0,3,3,0)").unwrap();
    let report = db.usage_report(NodeId::Ticket(1), None).unwrap();
    let m = &report.motors["claude"];
    assert_eq!(m.missing, 1);
    assert!(m.total.partial);
    assert_eq!(m.total.cache, Some(0));
    assert_eq!(m.sessions.len(), 2);
    assert_eq!(m.agents.len(), 1);
}

fn review_import(session: &str) -> Import {
    Import {
        engine: Engine::Codex,
        session: session.into(),
        project: "p".into(),
        path: "/p".into(),
        agent: None,
        named: None,
        size: 1,
        mtime: 1,
        reading: codex::usage::read(Path::new("tests/ns90.jsonl")),
    }
}

#[test]
fn review_quota_keeps_the_latest_sample_without_rewriting_older_or_equal() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let mut item = review_import("s");
    db.save_usage(&item).unwrap();
    let latest = "2026-12-21T18:00:00Z";
    let first = db.connection().total_changes();
    for at in [latest, "2026-12-21T16:00:00Z", latest] {
        for quota in &mut item.reading.quotas {
            quota.sampled_at = at.into();
        }
        let changes = db.connection().total_changes();
        db.save_usage(&item).unwrap();
        let report = db
            .usage_report(nick::tree::NodeId::Project(1), None)
            .unwrap();
        assert_eq!(report.quotas.len(), 2);
        assert!(report.quotas.iter().all(|(_, q)| q.sampled_at == latest));
        assert_eq!(
            db.connection().total_changes() - changes,
            if changes == first { 2 } else { 0 }
        );
    }
}

#[test]
fn review_empty_session_is_read() {
    use nick::{db::Owner, tree::NodeId};
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    db.connection().execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'t','t')").unwrap();
    db.insert_agent(Owner::Ticket(1), "po", "codex", "a", "a", "T", None)
        .unwrap();
    let mut item = review_import("a");
    item.agent = Some(1);
    item.reading.calls.clear();
    db.save_usage(&item).unwrap();
    for node in [NodeId::Ticket(1), NodeId::Project(1), NodeId::Agent(1)] {
        let report = db.usage_report(node, None).unwrap();
        let motor = &report.motors["codex"];
        assert_eq!(motor.missing, 0);
        assert!(!motor.total.partial);
        assert_eq!(motor.total.calls, 0);
    }
}

#[test]
fn review_named_session_follows_renames_in_its_project_even_after_reread() {
    use nick::{agents::Stage, tree::NodeId};
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    db.insert_project("auto_scrum", "q", "/q").unwrap();
    let c = db.connection();
    c.execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'t','t');
    INSERT INTO epics(project_id,key,is_provisional,title,created_at) VALUES(1,'E',0,'e','t')").unwrap();
    for (key, table, node) in [
        ("T", "tickets", NodeId::Ticket(1)),
        ("E", "epics", NodeId::Epic(1)),
    ] {
        let mut item = review_import(key);
        item.named = Some((key.into(), Stage::Po));
        let call = item.reading.calls.pop_first().unwrap().1;
        item.reading.calls.insert(key.into(), call);
        db.save_usage(&item).unwrap();
        let mut other = review_import(&format!("q-{key}"));
        other.path = "/q".into();
        other.named = item.named.clone();
        db.save_usage(&other).unwrap();
        c.execute(&format!("UPDATE {table} SET key=key||'2'"), [])
            .unwrap();
        item.size += 1;
        db.save_usage(&item).unwrap();
        assert_eq!(
            db.usage_report(node, None).unwrap().motors["codex"]
                .total
                .calls,
            1
        );
        assert_eq!(
            c.query_row(
                "SELECT owner_key FROM usage_sessions WHERE session_id=?",
                [other.session],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            key
        );
    }
}

#[test]
fn quality_per_engine() {
    use nick::tree::NodeId::*;
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let c = db.connection();
    c.execute_batch("INSERT INTO projects(module_id,name,path,created_at) VALUES(1,'p','/p','t');
WITH RECURSIVE nums(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM nums WHERE i<10)
INSERT INTO tickets(project_id,key,is_provisional,title,created_at,stage)
SELECT 1,'T'||i,0,'t','t','done' FROM nums;
UPDATE tickets SET stage='review' WHERE id=1;
INSERT INTO ticket_stage_changes(ticket_id,from_stage,to_stage,source,changed_at) VALUES(1,'rejected','review','operator','t');
INSERT INTO usage_sessions(engine,session_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at)
SELECT CASE WHEN id=10 THEN 'codex' ELSE 'claude' END,key,'p','/p',key,'review','name','ok',2,'t' FROM tickets;
INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,cache_read,output,subagent)
SELECT id,engine,session_id,'2026-01-01',CASE WHEN id=1 THEN 21 ELSE 10 END,0,0,0,0 FROM usage_sessions;
INSERT INTO usage_turns SELECT id,'a','prompt' FROM usage_sessions;
INSERT INTO usage_turns VALUES(1,'b','message'),(1,'c','interrupt'),(1,'d','message');").unwrap();
    let report = db.usage_report(Ticket(1), None).unwrap();
    let q = &report.motors["claude"].quality;
    assert_eq!(q.rounds.len(), 3);
    assert!(q.rounds.iter().all(|r| r.estimated));
    assert_eq!(q.stages["review"].interventions, Some(3));
    assert_eq!(report.reopened, 1);
    assert_eq!(q.alerts.iter().filter(|a| a.active).count(), 2);
    c.execute_batch("UPDATE tickets SET stage='rejected' WHERE id=9")
        .unwrap();
    let report = db.usage_report(Ticket(1), None).unwrap();
    assert!(
        report.motors["claude"]
            .quality
            .alerts
            .iter()
            .all(|a| !a.active && a.reason.contains("7 de 8"))
    );
}

#[test]
fn project_baseline_excludes_empty_sessions_and_late_turns() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    db.connection().execute_batch("INSERT INTO projects(module_id,name,path,created_at) VALUES(1,'p','/p','t');
    INSERT INTO tickets(project_id,key,is_provisional,title,created_at,stage) VALUES(1,'T',0,'t','t','done');
    INSERT INTO ticket_stage_changes(ticket_id,from_stage,to_stage,source,changed_at) VALUES(1,'review','done','operator','2026-01-02');
    INSERT INTO usage_sessions(engine,session_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at)
    VALUES('claude','s','p','/p','T','review','name','ok',2,'t'),('claude','empty','p','/p','T','review','name','ok',2,'t');
    INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,cache_read,output,subagent)
    VALUES(1,'claude','a','2026-01-01',1,2,3,4,0),(1,'claude','b','2026-01-03',4,5,6,7,0);
    INSERT INTO usage_turns VALUES(1,'2026-01-01','prompt'),(1,'2026-01-03','message');").unwrap();
    let r = db
        .usage_report(nick::tree::NodeId::Project(1), None)
        .unwrap();
    let base = &r.baseline[&("claude".into(), "review".into())];
    assert_eq!(base.sessions, 1);
    assert_eq!(base.tokens, [10]);
    assert_eq!(base.rounds, [1]);
    db.connection()
        .execute_batch("UPDATE usage_calls SET at='2026-01-01',cache_read=NULL WHERE call_key='b'")
        .unwrap();
    let r = db
        .usage_report(nick::tree::NodeId::Project(1), None)
        .unwrap();
    assert!(
        r.baseline[&("claude".into(), "review".into())]
            .tokens
            .is_empty()
    );
}
