use nick::{
    agents::Stage,
    claude::{self, Session},
    codex, prompt,
    stages::StageType,
    variants::Applied,
};
use std::ffi::OsString;
#[test]
fn overrides() {
    for (model, effort) in [("abc", ""), ("", "high"), ("a\"b\\c", "low")] {
        let v = Applied {
            model: model.into(),
            effort: effort.into(),
        };
        for session in [
            Session::New {
                id: "id",
                prompt: "p".into(),
            },
            Session::Resume {
                id: "id",
                message: None,
            },
        ] {
            let args = claude::args(
                Stage::Po,
                "notice".as_ref(),
                session,
                "name",
                None,
                Some(&v),
            );
            let mut i = args.iter().position(|x| x == "notice").unwrap() + 1;
            for (flag, value) in [("--model", model), ("--effort", effort)] {
                if !value.is_empty() {
                    assert_eq!(args[i], flag);
                    assert_eq!(args[i + 1], value);
                    i += 2;
                } else {
                    assert!(!args.iter().any(|x| x == flag));
                }
            }
        }
        for args in [
            codex::args(
                Stage::Po,
                false,
                b"",
                "id",
                b"p",
                Default::default(),
                Some(&v),
            ),
            codex::resume_args(
                Stage::Po,
                false,
                "id",
                Some(b"p"),
                Default::default(),
                Some(&v),
            ),
        ] {
            let end = args.iter().position(|x| x == "--").unwrap();
            assert_eq!(
                args.last().unwrap(),
                if args[0] == "resume" {
                    "p"
                } else {
                    "[nick-agent id]\np"
                }
            );
            for (key, value) in [("model", model), ("model_reasoning_effort", effort)] {
                let pair = [
                    OsString::from("-c"),
                    format!("{key}={}", codex::toml_basic_string(value)).into(),
                ];
                assert_eq!(args[..end].windows(2).any(|w| w == pair), !value.is_empty());
            }
        }
    }
}
#[test]
fn custom_prompt() {
    let args = prompt::Answers::default();
    let flags = prompt::Flags::default();
    let kind = StageType::Po;
    assert_eq!(
        prompt::render(kind, &args, &flags),
        prompt::render_with(prompt::template(kind), &args, &flags)
    );
    assert!(
        prompt::render_with(b"custom $UNKNOWN", &args, &flags).starts_with(b"custom $UNKNOWN\n")
    );
}
#[test]
fn migration_and_choices() {
    use nick::{
        db::{Db, Owner, migrations::MIGRATIONS},
        variants::{Choice, parse},
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    // A database at version 16 with an agent, closed before the migration to 17.
    let owner = {
        let db = Db::open_with(&path, &MIGRATIONS[..16]).unwrap();
        let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
        let owner = Owner::Ticket(
            db.insert_ticket(project.id, "NS-1", false, "test", None)
                .unwrap()
                .id,
        );
        db.connection()
            .execute(
                "INSERT INTO agents(ticket_id,stage,engine,session_id,name,opened_at,state)
                 VALUES (1,'po','claude','old','name','now','active')",
                [],
            )
            .unwrap();
        owner
    };
    let db = Db::open(&path).unwrap();
    let conn = db.connection();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    for table in ["agents", "usage_agents"] {
        assert_eq!(
            count(&format!(
                "SELECT count(*) FROM {table} WHERE draw IS NULL AND variant_id IS NULL AND drawn_variant_id IS NULL"
            )),
            1
        );
    }
    let mut v = parse(
        "fast",
        b"ENGINE=\"claude\"\nSTAGES=\"po\"\nMODEL=\"abc\"\nEFFORT=\"low\"\nALTERNATE=\"true\"\n",
        Default::default(),
    )
    .unwrap();
    for id in ["a", "b", "c", "d", "e"] {
        if id == "e" {
            v.templates.insert(StageType::Po, b"new".to_vec());
        }
        let choice = match id {
            "b" => Choice::Refused(v.clone()),
            "c" => Choice::Default,
            "d" => Choice::Outside,
            _ => Choice::Accepted(v.clone()),
        };
        let agent = db
            .insert_with_choice(owner, "po", "claude", id, "name", "NS-1", None, &choice)
            .unwrap();
        assert_eq!(db.agent_choice(agent.id).unwrap().0, choice.applied());
    }
    assert!(
        conn.execute("UPDATE agents SET draw='invalid'", [])
            .is_err()
    );
    conn.execute("DELETE FROM agents", []).unwrap();
    assert_eq!(count("SELECT count(*) FROM variants"), 2);
    assert_eq!(
        count(
            "SELECT count(*) FROM usage_agents WHERE draw='accepted' AND variant_id=drawn_variant_id"
        ),
        2
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM usage_agents WHERE draw='refused' AND variant_id IS NULL AND drawn_variant_id IS NOT NULL"
        ),
        1
    ); // The stages are not in the fingerprint: a new reading updates them on the same version.
    v.stages.push(Stage::Review);
    db.insert_with_choice(
        owner,
        "po",
        "claude",
        "f",
        "name",
        "NS-1",
        None,
        &Choice::Accepted(v),
    )
    .unwrap();
    assert_eq!(count("SELECT count(*) FROM variants"), 2);
    assert_eq!(
        count("SELECT count(*) FROM variants WHERE stages='po,review'"),
        1
    );
}
#[test]
fn variant_metrics_across_engines() {
    use nick::{
        db::{Db, Owner},
        tree::NodeId,
        variants::{Choice, parse},
    };
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
    let conf = b"ENGINE=\"claude\"\nSTAGES=\"development\"\nMODEL=\"abc\"\nEFFORT=\"low\"\nALTERNATE=\"true\"\n";
    let v = parse("fast", conf, Default::default()).unwrap();
    let conn = db.connection();
    for i in 1..=3 {
        let key = format!("NS-{i}");
        let owner = Owner::Ticket(
            db.insert_ticket(project.id, &key, false, "test", None)
                .unwrap()
                .id,
        );
        for (stage, engine, choice) in [
            ("development", "claude", Choice::Accepted(v.clone())),
            ("review", "codex", Choice::Default),
        ] {
            let session = format!("{engine}{i}");
            db.insert_with_choice(owner, stage, engine, &session, "name", &key, None, &choice)
                .unwrap();
        }
    }
    conn.execute_batch("UPDATE tickets SET stage='done' WHERE id!=2;
 INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at)
 SELECT engine,session_id,id,project_name,project_path,owner_key,stage,'agent',CASE WHEN ticket_id=3 THEN 'partial' ELSE 'ok' END,2,'now' FROM usage_agents;
 INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,cache_read,output,subagent)
 SELECT id,engine,session_id,'2020',10,0,0,2,0 FROM usage_sessions;
 INSERT INTO ticket_stage_changes(ticket_id,from_stage,to_stage,source,changed_at)
 VALUES (1,'done','development','operator','2020'),(1,'development','done','operator','2020');").unwrap();
    let r = db.usage_report(NodeId::Project(project.id), None).unwrap();
    let section = &r.variants.sections[&("development".into(), "claude".into())];
    let summary = &section.groups[0].summary;
    assert_eq!(summary.n, 1);
    assert_eq!(summary.ticket, Some(24.));
    assert_eq!(summary.stage, Some(12.));
    assert_eq!(summary.reopened, Some(1.));
    assert_eq!(
        r.variants.sections[&("review".into(), "codex".into())]
            .baseline
            .n,
        1
    );
}

/// NS-96: the done tickets whose Reviews got the result of the suite against the ones whose
/// Reviews did not, by the engine of the Review; a ticket with both is only counted.
#[test]
fn the_suite_is_compared_by_what_the_reviews_received() {
    use nick::{
        checks::Purpose,
        db::{Db, Owner},
        tree::NodeId,
    };
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
    // The reviews of each ticket: whether each one received the result.
    let tickets: [&[bool]; 8] = [
        &[false],        // 1: without
        &[true],         // 2: with
        &[true, true],   // 3: with
        &[true, false],  // 4: mixed
        &[true],         // 5: with, but not done
        &[true],         // 6: with, but its consumption is not whole
        &[false, false], // 7: without
        &[true],         // 8: with, but another agent of it was never read
    ];
    for (i, reviews) in tickets.iter().enumerate() {
        let key = format!("NS-{}", i + 1);
        let ticket = db
            .insert_ticket(project.id, &key, false, "test", None)
            .unwrap()
            .id;
        for (n, received) in reviews.iter().enumerate() {
            let session = format!("s{ticket}-{n}");
            let agent = db
                .insert_agent(
                    Owner::Ticket(ticket),
                    "review",
                    "codex",
                    &session,
                    "name",
                    &key,
                    None,
                )
                .unwrap();
            let run = db
                .insert_check_run(ticket, None, Purpose::Opening, None, None, None)
                .unwrap();
            db.record_opening(run.id, agent.id, *received).unwrap();
        }
    }
    db.connection().execute_batch("UPDATE tickets SET stage='done' WHERE id!=5;
 INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at)
 SELECT engine,session_id,id,project_name,project_path,owner_key,stage,'agent',CASE WHEN ticket_id=6 THEN 'partial' ELSE 'ok' END,2,'now' FROM usage_agents;
 INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,cache_read,output,subagent)
 SELECT id,engine,session_id,'2020',10,0,0,2,0 FROM usage_sessions;").unwrap();
    db.insert_agent(
        Owner::Ticket(8),
        "development",
        "claude",
        "unread",
        "name",
        "NS-8",
        None,
    )
    .unwrap();
    let report = db.usage_report(NodeId::Project(project.id), None).unwrap();
    assert!(report.variants.sections.is_empty(), "no draw");
    assert_eq!(report.variants.suite.len(), 1);
    let suite = &report.variants.suite["codex"];
    assert_eq!(suite.mixed, 1);
    assert_eq!(suite.section.baseline.n, 2);
    assert_eq!(suite.section.baseline.ticket, Some(18.), "12 and 24");
    assert_eq!(suite.section.groups.len(), 1);
    assert_eq!(suite.section.groups[0].name, "com resumo");
    assert_eq!(suite.section.groups[0].summary.n, 2);

    // Without any delivery there is nothing to compare; a ticket has no section.
    let ticket = db.usage_report(NodeId::Ticket(2), None).unwrap();
    assert!(ticket.variants.suite.is_empty());
    db.connection()
        .execute("DELETE FROM check_deliveries", [])
        .unwrap();
    let report = db.usage_report(NodeId::Project(project.id), None).unwrap();
    assert!(report.variants.suite.is_empty());
}

/// NS-109: the Reviews asked to run the suite are a group of their own; with a result too, in the
/// ticket or in the agent itself, the ticket is mixed. The records outlive the agent.
#[test]
fn the_suite_run_by_the_agent_is_a_group_of_its_own() {
    use nick::{
        checks::{Delivery, Purpose},
        db::{Db, Owner},
        tree::NodeId,
    };
    /// What a Review received.
    #[derive(Clone, Copy, PartialEq)]
    enum Got {
        Nothing,
        Result,
        Request,
        Both,
    }
    use Got::*;
    let report = |tickets: &[&[Got]]| {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("db")).unwrap();
        let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
        let mut agents = Vec::new();
        for (i, reviews) in tickets.iter().enumerate() {
            let key = format!("NS-{}", i + 1);
            let ticket = db
                .insert_ticket(project.id, &key, false, "test", None)
                .unwrap()
                .id;
            for (n, got) in reviews.iter().enumerate() {
                let session = format!("s{ticket}-{n}");
                let owner = Owner::Ticket(ticket);
                let agent = db
                    .insert_agent(owner, "review", "codex", &session, "name", &key, None)
                    .unwrap();
                if matches!(got, Result | Both) {
                    let run = db
                        .insert_check_run(ticket, None, Purpose::Opening, None, None, None)
                        .unwrap();
                    db.record_opening(run.id, agent.id, true).unwrap();
                }
                if matches!(got, Request | Both) {
                    // Twice, as in two rounds: one agent all the same.
                    for kind in [Delivery::Opening, Delivery::Round] {
                        db.record_request(None, agent.id, kind, true).unwrap();
                    }
                }
                agents.push(agent.id);
            }
        }
        db.connection().execute_batch("UPDATE tickets SET stage='done';
 INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at)
 SELECT engine,session_id,id,project_name,project_path,owner_key,stage,'agent','ok',2,'now' FROM usage_agents;
 INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,cache_read,output,subagent)
 SELECT id,engine,session_id,'2020',10,0,0,2,0 FROM usage_sessions;").unwrap();
        for agent in agents {
            db.stop_agent(agent).unwrap();
            db.connection()
                .execute("DELETE FROM agents WHERE id=?1", [agent])
                .unwrap();
        }
        db.usage_report(NodeId::Project(project.id), None)
            .unwrap()
            .variants
            .suite
            .remove("codex")
    };
    let shape = |section: &nick::variants::SuiteSection| {
        let groups: Vec<(String, usize)> = section
            .section
            .groups
            .iter()
            .map(|group| (group.name.clone(), group.summary.n))
            .collect();
        (section.section.baseline.n, groups, section.mixed)
    };
    let with = |n: usize| ("com resumo".to_string(), n);
    let by_agent = |n: usize| ("suíte pelo agente".to_string(), n);

    let all: [&[Got]; 9] = [
        &[Nothing],
        &[Nothing, Nothing],
        &[Result],
        &[Request],
        &[Request, Request],
        &[Request, Nothing],
        &[Request, Result],
        &[Both],
        &[Result, Both],
    ];
    let suite = report(&all).unwrap();
    assert_eq!(shape(&suite), (2, vec![with(1), by_agent(2)], 4));

    // Only requests in the project: the section is there.
    let suite = report(&[&[Nothing], &[Request]]).unwrap();
    assert_eq!(shape(&suite), (1, vec![with(0), by_agent(1)], 0));
    // None: the section of before, and none without any.
    let suite = report(&[&[Nothing], &[Result]]).unwrap();
    assert_eq!(shape(&suite), (1, vec![with(1)], 0));
    assert!(report(&[&[Nothing]]).is_none());
}

/// NS-108: the done tickets with a rejected round, by how many of those rounds went back to the
/// Development; what they are measured by is the consumption of the corrections.
#[test]
fn the_corrections_are_compared_by_what_went_back() {
    use nick::{
        db::{Db, NewDelivery, Owner},
        giveback::{Delivery, Round},
        tree::NodeId,
    };
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("db")).unwrap();
    let project = db.insert_project("auto_scrum", "p", "/p").unwrap();
    // The rounds of each ticket (`r`ejected or `a`pproved), and the ones delivered.
    let tickets: [(&str, &[u32]); 9] = [
        ("ra", &[]),      // 1: without
        ("ra", &[1]),     // 2: with
        ("rra", &[1, 2]), // 3: with
        ("rra", &[1]),    // 4: mixed
        ("a", &[]),       // 5: nothing rejected
        ("ra", &[1]),     // 6: with, but not done
        ("ra", &[1]),     // 7: with, but its consumption is not whole
        ("rra", &[1, 1]), // 8: the same round twice: mixed
        ("ra", &[1]),     // 9: with, but another agent of it was never read
    ];
    let conn = db.connection();
    for (i, (rounds, given)) in tickets.iter().enumerate() {
        let key = format!("NS-{}", i + 1);
        let owner = Owner::Ticket(
            db.insert_ticket(project.id, &key, false, "test", None)
                .unwrap()
                .id,
        );
        let dev = format!("dev{}", i + 1);
        let rev = format!("rev{}", i + 1);
        let agent = db
            .insert_agent(owner, "development", "claude", &dev, "name", &key, None)
            .unwrap();
        db.insert_agent(owner, "review", "codex", &rev, "name", &key, None)
            .unwrap();
        for number in *given {
            db.insert_development_delivery(&NewDelivery {
                agent: agent.id,
                kind: Delivery::Pasted,
                run: None,
                review: Some(&Round {
                    number: *number as _,
                    at: format!("2026-01-01T0{number}:30:00Z"),
                    severity: [1, 0, 0],
                }),
                context: None,
            })
            .unwrap();
        }
        let status = if i + 1 == 7 { "partial" } else { "ok" };
        for (session, stage, engine) in [(&dev, "development", "claude"), (&rev, "review", "codex")]
        {
            conn.execute(
                "INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,
                 project_path,owner_key,stage,attribution,status,reader_version,read_at)
                 SELECT ?3,?1,id,'p','/p',?4,?2,'agent',?5,2,'now' FROM usage_agents
                 WHERE session_id=?1",
                rusqlite::params![session, stage, engine, key, status],
            )
            .unwrap();
        }
        let call = |session: &str, at: String, tokens: i64| {
            conn.execute(
                "INSERT INTO usage_calls(usage_session_id,engine,call_key,at,input_new,cache_write,
                 cache_read,output,subagent)
                 SELECT id,engine,session_id||?2,?2,?3,0,0,0,0 FROM usage_sessions WHERE session_id=?1",
                rusqlite::params![session, at, tokens],
            )
            .unwrap();
        };
        // The first Development is no correction; the one after each round is.
        call(&dev, "2026-01-01T00:00:00Z".into(), 1000);
        for (n, result) in rounds.chars().enumerate() {
            let n = n + 1;
            let at = format!("2026-01-01T0{n}:00:00Z");
            call(&rev, at.clone(), 10);
            let result = if result == 'r' {
                "rejected"
            } else {
                "approved"
            };
            conn.execute(
                "INSERT INTO usage_turns(usage_session_id,at,kind)
                 SELECT id,?2,'prompt' FROM usage_sessions WHERE session_id=?1",
                rusqlite::params![rev, at],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO review_rounds(usage_session_id,turn_at,result,high,medium,low,status,
                 file_mtime,recorded_at)
                 SELECT id,?2,?3,1,0,0,'ok',1,'now' FROM usage_sessions WHERE session_id=?1",
                rusqlite::params![rev, at, result],
            )
            .unwrap();
            if result == "rejected" {
                call(&dev, format!("2026-01-01T0{n}:40:00Z"), 100);
            }
        }
    }
    conn.execute_batch("UPDATE tickets SET stage='done' WHERE id!=6;")
        .unwrap();
    db.insert_agent(
        Owner::Ticket(9),
        "development",
        "claude",
        "unread",
        "name",
        "NS-9",
        None,
    )
    .unwrap();

    let report = db.usage_report(NodeId::Project(project.id), None).unwrap();
    assert!(report.variants.origins.is_empty());
    conn.execute_batch(
 "UPDATE review_rounds SET escaped=CASE WHEN turn_at LIKE '%T01:%' THEN 0 ELSE 1 END,
         introduced=0 WHERE usage_session_id IN
         (SELECT id FROM usage_sessions WHERE session_id IN ('rev2','rev3','rev5','rev6','rev7','rev9'))
         OR (usage_session_id=(SELECT id FROM usage_sessions WHERE session_id='rev4')
             AND turn_at LIKE '%T01:%');").unwrap();
    let updated = db.usage_report(NodeId::Project(project.id), None).unwrap();
    let origins = &updated.variants.origins["codex"];
    assert_eq!(origins.mixed, 1);
    assert_eq!(origins.section.baseline.n, 2);
    assert_eq!(origins.section.baseline.later, Some(1.5));
    let marked = &origins.section.groups[0].summary;
    assert_eq!(marked.n, 3);
    assert_eq!(marked.later, Some(1.));
    assert_eq!(marked.origins.escaped, 3);
    assert_eq!(report.variants.givebacks.len(), 1);
    let section = &report.variants.givebacks["claude"];
    assert_eq!(section.mixed, 2);
    let base = &section.section.baseline;
    assert_eq!((base.n, base.stage, base.rounds), (1, Some(100.), Some(2.)));
    assert_eq!(base.ticket, Some(1120.));
    let group = &section.section.groups[0];
    assert_eq!((group.name.as_str(), group.summary.n), ("com entrega", 2));
    assert_eq!(group.summary.stage, Some(150.), "100 and 200");
    // The same number the ticket shows as its corrections.
    for (ticket, tokens) in [(1, 100), (3, 200)] {
        let report = db.usage_report(NodeId::Ticket(ticket), None).unwrap();
        assert_eq!(report.motors["claude"].corrections.input, Some(tokens));
        assert!(report.variants.givebacks.is_empty());
    }

    // No round went back in the project: no section, whatever suite did.
    conn.execute_batch(
        "UPDATE development_deliveries SET has_checks=1,review_round=NULL,review_at=NULL",
    )
    .unwrap();
    let report = db.usage_report(NodeId::Project(project.id), None).unwrap();
    assert!(report.variants.givebacks.is_empty());
}
