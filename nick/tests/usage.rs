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
            claude::Session::Resume { id: "abc" },
            "name",
            quota,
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
