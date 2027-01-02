use nick::{claude, codex, usage::ReadStatus::*};
use serde_json::json;
use std::fs;
const AT: &str = "2026-12-21T14:55:18.184Z";
#[test]
fn claude_calls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let row = |id: &str, model: &str, out: i64| json!({"type":"assistant","timestamp":AT,"message":{"id":id,"model":model,"content":"FRASE PRIVADA","usage":{"input_tokens":2,"cache_creation_input_tokens":4,"cache_read_input_tokens":6,"output_tokens":out}}});
    let a = row("a", "m", 1);
    fs::write(
        &path,
        format!(
            "{a}\n{}\n{}\n{{",
            row("a", "m", 3),
            row("b", "<synthetic>", 5)
        ),
    )
    .unwrap();
    let sub = dir.path().join("s/subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("agent.jsonl"), format!("{}\n", row("c", "m", 4))).unwrap();
    let r = claude::usage::read(&path);
    assert_eq!(r.status, Ok);
    assert_eq!(r.calls.len(), 2);
    assert_eq!(r.calls["a"].output, Some(3));
    assert_eq!(r.calls["a"].context, Some(12));
    assert!(r.calls["c"].subagent);
    assert!(!format!("{r:?}").contains("FRASE PRIVADA"));
}
#[test]
fn incomplete_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.jsonl");
    for (line, status) in [
        ("", Ok),
        ("junk\n", Unreadable),
        ("{\"type\":\"assistant\"\n", Unreadable),
        ("{\"type\":\"assistant\"}\n", Unreadable),
    ] {
        fs::write(&path, line).unwrap();
        assert_eq!(claude::usage::read(&path).status, status);
    }
    fs::write(&path,format!("{}\n",json!({"type":"assistant","timestamp":AT,"message":{"id":"x","usage":{"output_tokens":5}}}))).unwrap();
    let r = claude::usage::read(&path);
    assert_eq!(r.status, Partial);
    assert_eq!(r.calls["x"].context, None);
}
#[test]
fn codex_fixture() {
    let r = codex::usage::read(std::path::Path::new("tests/ns90.jsonl"));
    assert_eq!(r.status, Ok);
    assert_eq!(
        r.parent.as_deref(),
        Some("01a29914-2e99-71f1-9698-43568ab19222")
    );
    let c = &r.calls["01a29919-7f1a-7742-ad68-d138d2c99419:24933"];
    assert!(c.subagent);
    assert_eq!(c.input_new, Some(820));
    assert_eq!(c.context, Some(24928));
    assert_eq!(r.quotas.len(), 2);
}
#[test]
fn codex_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.jsonl");
    let event = |t: i64, cache: Option<i64>| json!({"timestamp":AT,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":t},"last_token_usage":{"input_tokens":5,"cached_input_tokens":cache,"output_tokens":2}}}});
    let model = |m: &str| json!({"type":"turn_context","payload":{"model":m}});
    let rows = [
        json!({"type":"session_meta","payload":{"id":"x"}}),
        model("one"),
        event(7, Some(3)),
        model("two"),
        event(7, Some(3)),
        event(14, None),
        event(21, Some(6)),
        json!({"type":"event_msg","timestamp":AT,"payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"window_minutes":300,"used_percent":4,"resets_at":123}}}}),
    ];
    fs::write(
        path.clone(),
        rows.iter().map(|r| format!("{r}\n")).collect::<String>(),
    )
    .unwrap();
    let r = codex::usage::read(&path);
    assert_eq!(r.status, Partial);
    assert_eq!(r.calls.len(), 2);
    assert_eq!(r.quotas.len(), 1);
    assert_eq!(r.calls["x:7"].model.as_deref(), Some("one"));
    assert_eq!(r.calls["x:14"].model.as_deref(), Some("two"));
    assert_eq!(r.calls["x:14"].input_new, None);
}

#[test]
fn migration_preserves_snapshots() {
    use nick::db::{Db, migrations::MIGRATIONS};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nick.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    for sql in &MIGRATIONS[..14] {
        conn.execute_batch(sql).unwrap()
    }
    conn.execute_batch("PRAGMA user_version=14;
 INSERT INTO projects(module_id,name,path,created_at) VALUES(1,'p','/p','t');
 INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'private','t');
 INSERT INTO epics(project_id,key,is_provisional,title,created_at) VALUES(1,'E',0,'private','t');
 INSERT INTO agents(ticket_id,stage,session_id,name,opened_at,state) VALUES(1,'review','old','a','t','stopped');").unwrap();
    drop(conn);
    let db = Db::open(&path).unwrap();
    let c = db.connection();
    let count = |condition: &str| {
        c.query_row(
            &format!("SELECT count(*) FROM usage_agents WHERE {condition}"),
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(count("agent_id=1 AND owner_key='T'"), 1);
    c.execute_batch("UPDATE agents SET resume_session_id='resumed'; UPDATE tickets SET key='T2';")
        .unwrap();
    db.delete_agent(1).unwrap();
    c.execute_batch("INSERT INTO agents(epic_id,stage,session_id,name,opened_at,state,engine,resume_session_id) VALUES(1,'po','new','b','t','stopped','codex','thread');
 UPDATE epics SET key='E2';").unwrap();
    assert_eq!(
        count("agent_id=1 AND owner_key='E2' AND resume_session_id='thread'"),
        1
    );
    assert_eq!(
        count("agent_id IS NULL AND owner_key='T2' AND resume_session_id='resumed'"),
        1
    );
    c.execute_batch("DELETE FROM projects").unwrap();
    assert_eq!(
        count("agent_id IS NULL AND ticket_id IS NULL AND epic_id IS NULL AND project_path='/p'"),
        2
    );
}

#[test]
fn status_line_keeps_rules_and_captures_only_quota() {
    use nick::{agents::Stage, docs};
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("d'água teste");
    docs::prepare_nick_dir(&dir).unwrap();
    let file = docs::quota_path(&dir, "abc");
    let args = |quota| {
        claude::args(
            Stage::Po,
            "notice".as_ref(),
            claude::Session::Resume {
                id: "abc",
                message: None,
            },
            "name",
            quota,
            None,
        )
    };
    let old = args(None);
    assert_eq!(old[1], claude::settings_arg());
    let new = args(Some(&file));
    assert_eq!(old[2..], new[2..]);
    let mut settings: serde_json::Value = serde_json::from_str(new[1].to_str().unwrap()).unwrap();
    let line = settings
        .as_object_mut()
        .unwrap()
        .remove("statusLine")
        .unwrap();
    assert_eq!(
        settings,
        serde_json::from_str::<serde_json::Value>(claude::settings_arg()).unwrap()
    );
    assert_eq!(line["type"], "command");
    for text in ["{", "{}"] {
        fs::write(&file, text).unwrap();
        assert!(claude::usage::quotas(&file, AT).is_empty());
    }
    let data = json!({"private":"secret","rate_limits":{"five_hour":{"used_percentage":5.5,"resets_at":123}}});
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(line["command"].as_str().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    write!(child.stdin.take().unwrap(), "{data}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
    let q = claude::usage::quotas(&file, AT);
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].window_minutes, 300);
    assert_eq!(q[0].used_percent, 5.5);
    docs::clear_quota(&dir, "abc");
    assert!(!file.exists());
}

#[test]
fn operator_turns() {
    use nick::usage::TurnKind::*;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let human = |kind: &str| json!({"type":"user","timestamp":AT,"origin":{"kind":kind},"message":{"content":"FRASE PRIVADA"}});
    let mut rows = ["human", "task-notification", "auto-continuation"]
        .map(human)
        .to_vec();
    rows.extend([
        json!({"type":"user","timestamp":AT,"origin":null,"message":{"content":"summary"}}),
        json!({"type":"user","timestamp":AT,"origin":{"kind":"human"},"message":{"content":[{"type":"tool_result"}]}}),
        json!({"type":"user","timestamp":AT,"origin":{"kind":"human"},"message":{"content":[{"type":"image"},{"type":"text","text":"FRASE PRIVADA"}]}}),
        json!({"type":"user","timestamp":AT,"origin":null,"message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}})
    ]);
    let sub = dir.path().join("s/subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("a.jsonl"), format!("{}\n", rows[0])).unwrap();
    let check = |rows: Vec<serde_json::Value>,
                 read: fn(&std::path::Path) -> nick::usage::Reading| {
        fs::write(
            &path,
            rows.iter().map(|v| format!("{v}\n")).collect::<String>(),
        )
        .unwrap();
        let r = read(&path);
        assert_eq!(r.status, Ok);
        assert!(!format!("{r:?}").contains("FRASE PRIVADA"));
        assert_eq!(
            r.turns.iter().map(|t| t.kind).collect::<Vec<_>>(),
            [Prompt, Message, Interrupt]
        );
    };
    check(rows, claude::usage::read);
    let start = |id: &str, trigger: &str| json!({"type":"event_msg","timestamp":AT,"payload":{"type":"task_started","turn_attribution":{"turn_id":id,"turn_trigger":trigger}}});
    let abort = |reason: &str| json!({"type":"event_msg","timestamp":AT,"payload":{"type":"turn_aborted","reason":reason}});
    check(
        vec![
            start("a", "user"),
            start("a", "user"),
            start("b", "exec"),
            start("c", "user"),
            abort("other"),
            abort("interrupted"),
            json!({"type":"response_item","payload":{"role":"user","content":"FRASE PRIVADA"}}),
        ],
        codex::usage::read,
    );
}

#[test]
fn review_history() {
    use nick::docs::{self, ReviewSummary};
    let dir = tempfile::tempdir().unwrap();
    let read = || {
        docs::review_summary(dir.path(), "NS-1")
            .unwrap()
            .map(|v| v.0)
    };
    assert_eq!(read(), None);
    fs::create_dir_all(docs::docs_dir(dir.path(), "NS-1")).unwrap();
    let parse = |s: &str| {
        fs::write(dir.path().join(docs::review_path("NS-1")), s).unwrap();
        read().unwrap()
    };
    let first =
        format!("rodada: 1\ngravada_em: {AT}\nresultado: reprovado\nalta: 1\nmédia: 2\nbaixa: 0");
    let next = first
        .replace("rodada: 1", "rodada: 2")
        .replace("média", "media")
        .replace("reprovado", "aprovado")
        .replace("18.184", "19.184");
    let block = format!("  <!-- nick-review\n{first}\n\n{next}\n-->\nFRASE PRIVADA");
    let value = parse(&format!("{block}{}", "x".repeat(5000)));
    assert!(!format!("{value:?}").contains("FRASE PRIVADA"));
    let ReviewSummary::Rounds(rows) = value else {
        panic!()
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].severity, [1, 2, 0]);
    assert!(rows[1].approved);
    assert_eq!(rows[0].origins, None);
    assert_eq!(rows[1].origins, Some([0, 0]));
    let marks = "\n- **(alta)** (ESCAPOU) a\n- (correcao) _(média)_ (escapou) b\n- (alta) texto (correção)\n- (correção) x\n- (escapou) (alta) x\n- (baixa) `(correção)` y";
    for (report, expected) in [
        (block.clone(), Some([2, 2])),
        (format!("<!-- nick-review\n{first}\n-->"), Some([0, 0])),
    ] {
        for suffix in [vec![], vec![255], vec![b'x'; 1024 * 1024]] {
            fs::write(
                dir.path().join(docs::review_path("NS-1")),
                [report.as_bytes(), marks.as_bytes(), &suffix].concat(),
            )
            .unwrap();
            let ReviewSummary::Rounds(rows) = read().unwrap() else {
                panic!()
            };
            assert_eq!(
                rows.last().unwrap().origins,
                if suffix.is_empty() || rows.len() == 1 {
                    expected
                } else {
                    None
                }
            );
        }
    }
    for bad in [
        "texto".into(),
        format!("texto{block}"),
        block.replace("alta: 1", "alta: -1"),
        block.replace("alta: 1", "alta: x"),
        block.replace("alta: 1", ""),
        block.replace("alta: 1", "alta: 1\nalta: 2"),
        block.replace("rodada: 2", "rodada: 1"),
    ] {
        assert_eq!(parse(&bad), ReviewSummary::Unreadable);
    }
}

#[test]
fn quality_storage() {
    use nick::{
        db::{Db, migrations::MIGRATIONS},
        docs::{ReviewRound, ReviewSummary},
        usage::READER_VERSION,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    for sql in &MIGRATIONS[..15] {
        c.execute_batch(sql).unwrap();
    }
    c.execute_batch("PRAGMA user_version=15;
INSERT INTO projects(module_id,name,path,created_at) VALUES(1,'p','/p','t');
INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'NS-1',0,'private','t');
INSERT INTO agents(ticket_id,stage,session_id,name,opened_at,state) VALUES(1,'review','s','a','t','stopped');
INSERT INTO usage_sessions(engine,session_id,usage_agent_id,project_name,project_path,owner_key,stage,attribution,status,reader_version,read_at) VALUES('claude','s',1,'p','/p','NS-1','review','agent','ok',1,'t');
INSERT INTO usage_calls(usage_session_id,engine,call_key,at,output,subagent) VALUES(1,'claude','a','2026-12-21T14:55:18.180Z',7,0);").unwrap();
    drop(c);
    let db = Db::open(&path).unwrap();
    assert_eq!(READER_VERSION, 2);
    let c = db.connection();
    for (table, expected) in [
        ("usage_turns", "usage_session_id,at,kind"),
        (
            "review_rounds",
            "usage_session_id,turn_at,result,high,medium,low,status,file_mtime,recorded_at,escaped,introduced",
        ),
    ] {
        let cols: String = c
            .query_row(
                "SELECT group_concat(name) FROM pragma_table_info(?)",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cols, expected);
    }
    let file = dir.path().join("s.jsonl");
    let msg = |at: &str| json!({"type":"user","timestamp":at,"origin":{"kind":"human"},"message":{"content":"FRASE PRIVADA"}});
    let later = AT.replace("18.184", "19.184");
    fs::write(&file, format!("{}\n{}\n", msg(AT), msg(&later))).unwrap();
    let item = nick::usage::Import {
        engine: nick::agents::Engine::Claude,
        session: "s".into(),
        agent: Some(1),
        project: "p".into(),
        path: "/p".into(),
        named: None,
        size: 10,
        mtime: 2,
        reading: claude::usage::read(&file),
    };
    for _ in 0..2 {
        db.save_usage(&item).unwrap();
    }
    let round = |at: &str, approved| ReviewRound {
        origins: None,
        at: at.into(),
        approved,
        severity: [1, 2, 3],
    };
    let save = |marks| {
        let mut second = round(&later, false);
        second.origins = marks;
        db.save_review(
            "/p",
            "NS-1",
            &ReviewSummary::Rounds(vec![round(AT, true), second]),
            1797864921000000000,
        )
        .unwrap();
    };
    let counts = || {
        c.prepare("SELECT escaped, introduced FROM review_rounds ORDER BY turn_at")
            .unwrap()
            .query_map([], |r| {
                Result::Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    // The first collection sees two rounds. Only the second has a body.
    save(Some([2, 1]));
    assert_eq!(counts(), [(None, None), (Some(2), Some(1))]);
    // Start the incremental collection with no rounds recorded.
    c.execute("DELETE FROM review_rounds", []).unwrap();
    for (mtime, rows) in [
        (1797864919000000000, vec![round(AT, false)]),
        (
            1797864920000000000,
            vec![
                round(AT, true),
                round(&later, false),
                round("2026-12-22T00:00:00Z", true),
            ],
        ),
    ] {
        db.save_review("/p", "NS-1", &ReviewSummary::Rounds(rows), mtime)
            .unwrap();
    }
    assert_eq!(counts(), [(Some(0), Some(0)), (None, None)]);
    save(Some([1, 1]));
    let before = c.total_changes();
    save(Some([1, 1]));
    assert_eq!(before, c.total_changes());
    save(Some([2, 0]));
    assert_eq!(counts(), [(Some(0), Some(0)), (Some(2), Some(0))]);
    let changes = c.total_changes();
    db.save_usage(&item).unwrap();
    assert_eq!(changes, c.total_changes());
    let mut resumed = item;
    resumed.session = "resumed".into();
    resumed.reading.turns.truncate(1);
    resumed.reading.turns[0].at = "2026-12-21T15:20:00Z".into();
    db.save_usage(&resumed).unwrap();
    let prompts: i64 = c
        .query_row(
            "SELECT count(*) FROM usage_turns WHERE kind='prompt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(prompts, 1);
    for table in [
        "usage_turns",
        "review_rounds",
        "usage_calls",
        "usage_sessions",
        "usage_agents",
    ] {
        let mut stmt = c.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let cols = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..cols {
                if let rusqlite::types::ValueRef::Text(bytes) = row.get_ref(i).unwrap() {
                    assert!(!String::from_utf8_lossy(bytes).contains("FRASE PRIVADA"));
                }
            }
        }
    }
    db.delete_agent(1).unwrap();
    c.execute_batch("DELETE FROM projects").unwrap();
    let scalar = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(scalar("SELECT sum(output) FROM usage_calls"), 7);
    assert_eq!(scalar("SELECT count(*) FROM usage_turns"), 3);
    assert_eq!(scalar("SELECT count(*) FROM review_rounds"), 2);
    assert_eq!(
        scalar("SELECT count(*) FROM review_rounds WHERE result='approved'"),
        1
    );
}
