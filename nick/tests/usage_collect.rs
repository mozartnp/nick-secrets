// Only the git of the cases (common/git.rs), without the PTY of the rest of common/.
#[path = "common/git.rs"]
mod common_git;

use common_git::git;
use nick::{claude, db::Db, launcher::Host, usage::Schedule};
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
fn overlapping_requests_coalesce() {
    let mut s = Schedule::default();
    let now = Instant::now();
    assert!(s.start(now, true));
    assert!(!s.start(now, true));
    s.request();
    s.request();
    assert!(!s.start(now, true));
    s.finish();
    assert!(s.start(now, true));
    s.finish();
    assert!(!s.start(now, true));
    assert!(s.start(now + Duration::from_secs(60), true));
}
#[test]
fn history_and_change_detection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut host = Host::from_process();
    host.claude_config_dir = Some(root.into());
    host.home = Some(root.into());
    host.codex_home = None;
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "a_b", "/a_b").unwrap();
    let file = |id: &str| claude::conversation_file(root.as_os_str(), "/a_b".as_ref(), id.as_ref());
    fs::create_dir_all(file("s").parent().unwrap()).unwrap();
    fs::write(file("wrong"), "{\"type\":\"user\",\"cwd\":\"/a-b\"}\n").unwrap();
    let data = "{\"type\":\"user\",\"cwd\":\"/a_b\"}\n{\"type\":\"agent-name\",\"agentName\":\"a_b · Dev · T\"}\n";
    fs::write(file("s"), data).unwrap();
    let run = || {
        let mut n = 0;
        let ok = db.collection().unwrap().run(&host, |item| {
            n += 1;
            db.save_usage(&item).unwrap()
        });
        (n, ok)
    };
    assert_eq!(run(), (1, true));
    assert_eq!(run(), (0, true));
    assert_eq!(
        db.connection()
            .query_row("SELECT owner_key FROM usage_sessions", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "T"
    );
    fs::write(file("s"), format!("{data}{data}")).unwrap();
    assert_eq!(run(), (1, true));
    db.connection()
        .execute("UPDATE usage_sessions SET reader_version=0", [])
        .unwrap();
    assert_eq!(run(), (1, true));
    fs::remove_file(file("s")).unwrap();
    fs::write(file("unknown"), "{\"type\":\"user\",\"cwd\":\"/a_b\"}\n").unwrap();
    assert_eq!(run(), (1, true));
    assert_eq!(
        db.connection()
            .query_row("SELECT count(*) FROM usage_sessions", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    fs::create_dir_all(root.join(".codex")).unwrap();
    fs::write(
        root.join(".codex").join(nick::codex::index::INDEX_FILE),
        "bad",
    )
    .unwrap();
    assert_eq!(run(), (0, false));
}

#[test]
fn continuation_becomes_attributable_after_link() {
    check_continuation(false)
}

#[test]
fn review_late_continuation() {
    check_continuation(true)
}

fn check_continuation(late: bool) {
    use nick::db::Owner;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = Host {
        claude_config_dir: Some(root.into()),
        home: Some(root.into()),
        codex_home: None,
        ..Host::from_process()
    };
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    db.connection().execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'T',0,'t','t')").unwrap();
    let a = "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
    let b = "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb";
    let file = |id: &str| claude::conversation_file(root.as_os_str(), "/p".as_ref(), id.as_ref());
    fs::create_dir_all(file(a).parent().unwrap()).unwrap();
    let cwd = "{\"type\":\"user\",\"cwd\":\"/p\"}\n";
    fs::write(file(a),format!("{cwd}{{\"type\":\"continued-in\",\"sessionId\":\"{a}\",\"continuedInSessionId\":\"{b}\"}}\n")).unwrap();
    if !late {
        fs::write(file(b), cwd).unwrap();
    }
    let run = || {
        assert!(
            db.collection()
                .unwrap()
                .run(&host, |i| db.save_usage(&i).unwrap())
        )
    };
    run();
    db.insert_agent(Owner::Ticket(1), "review", "claude", a, "a", "T", None)
        .unwrap();
    run();
    if late {
        fs::write(file(b), cwd).unwrap();
        run();
        run();
    }
    let count: i64 = db
        .connection()
        .query_row(
            "SELECT count(*) FROM usage_sessions WHERE attribution='agent'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn review_changes_without_new_calls() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut host = Host::from_process();
    host.home = Some(root.into());
    host.claude_config_dir = Some(root.into());
    host.codex_home = None;
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", root.to_str().unwrap())
        .unwrap();
    let file = claude::conversation_file(root.as_os_str(), root.as_os_str(), "s".as_ref());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let at = "2026-12-21T14:55:18.184Z";
    let next = "2026-12-21T14:55:19.184Z";
    let user = |time: &str| serde_json::json!({"type":"user","cwd":root,"timestamp":time,"origin":{"kind":"human"},"message":{"content":"private"}});
    let assistant = serde_json::json!({"type":"assistant","timestamp":at,"message":{"id":"a","usage":{"input_tokens":1,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":1}}});
    fs::write(
        file,
        format!(
            "{}\n{}\n{assistant}\n{}\n",
            user(at),
            serde_json::json!({"type":"agent-name","agentName":"p · Review · NS-1"}),
            user(next)
        ),
    )
    .unwrap();
    let path = root.join(nick::docs::review_path("NS-1"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let review = |time: &str| {
        format!(
            "<!-- nick-review\nrodada: 1\ngravada_em: {time}\nresultado: aprovado\nalta: 0\nmédia: 0\nbaixa: 0\n-->\n"
        )
    };
    let run = || {
        let mut n = 0;
        let ok = db.collection().unwrap().run_with_reviews(
            &host,
            |i| db.save_usage(&i).unwrap(),
            |i| {
                db.save_review(&i.path, &i.key, &i.summary, i.mtime)
                    .unwrap();
                n += 1;
            },
            // NS-104: the root of the case is not a git repository; the reports are the
            // business of the cases of the capture, below.
            |_| {},
        );
        let count: i64 = db
            .connection()
            .query_row("SELECT count(*) FROM review_rounds", [], |r| r.get(0))
            .unwrap();
        (ok, n, count)
    };
    fs::write(&path, "Relatório antigo sem bloco").unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1797864919))
        .unwrap();
    assert_eq!(run(), (true, 0, 0));
    for (i, t) in [at, at, next].iter().enumerate() {
        if i == 1 {
            db.connection()
                .execute("UPDATE review_rounds SET recorded_at='original'", [])
                .unwrap();
        }
        if i == 2 {
            for body in ["Sem bloco".to_string(), review("2025-01-01T00:00:00Z")] {
                db.connection()
                    .execute("DELETE FROM review_rounds WHERE turn_at=?", [next])
                    .unwrap();
                fs::write(&path, body).unwrap();
                fs::File::open(&path)
                    .unwrap()
                    .set_modified(std::time::UNIX_EPOCH + Duration::from_millis(1797864919300))
                    .unwrap();
                assert_eq!(run(), (true, 1, 2));
                assert_eq!(
                    db.connection()
                        .query_row(
                            "SELECT status FROM review_rounds WHERE turn_at=?",
                            [next],
                            |r| r.get::<_, String>(0)
                        )
                        .unwrap(),
                    "unreadable"
                );
            }
        }
        fs::write(&path, review(t)).unwrap();
        fs::File::open(&path)
            .unwrap()
            .set_modified(
                std::time::UNIX_EPOCH + Duration::from_millis(1797864918300 + [0, 200, 1200][i]),
            )
            .unwrap();
        assert_eq!(run(), (true, 1, if i == 2 { 2 } else { 1 }));
        assert_eq!(run().1, 0);
        if i == 1 {
            assert_eq!(
                db.connection()
                    .query_row("SELECT recorded_at FROM review_rounds", [], |r| r
                        .get::<_, String>(0))
                    .unwrap(),
                "original"
            );
        }
    }
    fs::write(&path, review(at).replace("aprovado", "reprovado")).unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1797865919))
        .unwrap();
    run();
    let rejected: i64 = db
        .connection()
        .query_row(
            "SELECT count(*) FROM review_rounds WHERE result='rejected'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rejected, 0);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(run(), (false, 0, 2));
}

#[test]
fn inherited_codex_turns_are_not_new_operator_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = Host {
        home: Some(root.into()),
        codex_home: Some(root.into()),
        claude_config_dir: Some(root.into()),
        ..Host::from_process()
    };
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    let index = rusqlite::Connection::open(root.join(nick::codex::index::INDEX_FILE)).unwrap();
    index
        .execute_batch("CREATE TABLE threads(id TEXT,title TEXT,rollout_path TEXT,cwd TEXT)")
        .unwrap();
    let row = |id: &str, t: &str| serde_json::json!({"type":"event_msg","timestamp":t,"payload":{"type":"task_started","turn_attribution":{"turn_trigger":"user","turn_id":id}}});
    let first = row("a", "2026-12-21T10:10:10Z");
    let message = row("b", "2026-12-21T10:10:11Z");
    let run = || {
        assert!(
            db.collection()
                .unwrap()
                .run(&host, |item| db.save_usage(&item).unwrap())
        )
    };
    for (id, parent) in [("root", None), ("child", Some("root"))] {
        let path = root.join(id);
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":id,"parent_thread_id":parent}});
        fs::write(&path, format!("{meta}\n{first}\n{message}\n")).unwrap();
        index
            .execute(
                "INSERT INTO threads VALUES(?,'p · Review · NS-1',?,'/p')",
                [id, path.to_str().unwrap()],
            )
            .unwrap();
        run();
    }
    let n: i64 = db
        .connection()
        .query_row("SELECT count(*) FROM usage_turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn continuation_has_no_second_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = Host {
        home: Some(root.into()),
        codex_home: None,
        claude_config_dir: Some(root.into()),
        ..Host::from_process()
    };
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    let a = "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
    let b = "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb";
    let file = |id: &str| claude::conversation_file(root.as_os_str(), "/p".as_ref(), id.as_ref());
    fs::create_dir_all(file(a).parent().unwrap()).unwrap();
    let user = serde_json::json!({"type":"user","timestamp":"2026-12-21T10:10:10Z","origin":{"kind":"human"},"message":{"content":"secret"},"cwd":"/p"});
    fs::write(
        file(a),
        format!(
            "{user}\n{}\n",
            serde_json::json!({"type":"continued-in","sessionId":a,"continuedInSessionId":b})
        ),
    )
    .unwrap();
    fs::write(file(b), format!("{user}\n")).unwrap();
    let mut kinds = Vec::new();
    assert!(
        db.collection()
            .unwrap()
            .run(&host, |i| kinds.push(i.reading.turns[0].kind))
    );
    use nick::usage::TurnKind::*;
    assert_eq!(kinds, [Prompt, Message]);
}

#[test]
fn reader_upgrade_keeps_every_call_and_adds_turns() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = Host {
        home: Some(root.into()),
        codex_home: None,
        claude_config_dir: Some(root.into()),
        ..Host::from_process()
    };
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", "/p").unwrap();
    let file = claude::conversation_file(root.as_os_str(), "/p".as_ref(), "s".as_ref());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let user = serde_json::json!({"type":"user","cwd":"/p","timestamp":"2026-12-21T14:55:17Z","origin":{"kind":"human"},"message":{"content":"private"}});
    let call = |id: &str| serde_json::json!({"type":"assistant","timestamp":"2026-12-21T14:55:18Z","message":{"id":id,"model":"m","usage":{"input_tokens":10,"cache_creation_input_tokens":2,"cache_read_input_tokens":7,"output_tokens":3}}});
    fs::write(&file, format!("{user}\n{}\n{}\n", call("a"), call("b"))).unwrap();
    let run = || {
        let mut changes = 0;
        assert!(db.collection().unwrap().run(&host, |item| {
            db.save_usage(&item).unwrap();
            changes += 1;
        }));
        changes
    };
    let c = db.connection();
    let calls = || {
        c.prepare("SELECT * FROM usage_calls ORDER BY id")
            .unwrap()
            .query_map([], |r| {
                (0..r.as_ref().column_count())
                    .map(|i| r.get::<_, rusqlite::types::Value>(i))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert_eq!(run(), 1);
    c.execute_batch("DELETE FROM usage_turns; UPDATE usage_sessions SET reader_version=1;")
        .unwrap();
    let before = calls();
    assert_eq!(before.len(), 2);
    assert_eq!(run(), 1);
    assert_eq!(calls(), before);
    assert_eq!(run(), 0);
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM usage_turns WHERE kind='prompt'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

/// A Review session of `NS-1` in `project` (attributed by its name), for the collection to read
/// its `review.md`.
fn review_session(root: &std::path::Path, project: &std::path::Path) {
    let file = claude::conversation_file(root.as_os_str(), project.as_os_str(), "s".as_ref());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let at = "2026-12-21T14:55:18.184Z";
    fs::write(
        file,
        format!(
            "{}\n{}\n",
            serde_json::json!({"type":"user","cwd":project,"timestamp":at,"origin":{"kind":"human"},"message":{"content":"x"}}),
            serde_json::json!({"type":"agent-name","agentName":"p · Review · NS-1"}),
        ),
    )
    .unwrap();
}

/// The `review.md` of `NS-1` with `rounds` (gravada_em, approved), each mtime a new one.
fn write_rounds(project: &std::path::Path, rounds: &[(&str, bool)], tick: u64) {
    let mut text = String::from("<!-- nick-review\n");
    for (i, (at, approved)) in rounds.iter().enumerate() {
        text.push_str(&format!(
            "rodada: {}\ngravada_em: {at}\nresultado: {}\nalta: 1\nmédia: 0\nbaixa: 0\n",
            i + 1,
            if *approved { "aprovado" } else { "reprovado" }
        ));
    }
    text.push_str("-->\n# Review\n\n- (alta) Falta validar\n");
    let path = project.join(nick::docs::review_path("NS-1"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_797_000_000 + tick))
        .unwrap();
}

/// A collection with `run_with_reviews`: its snapshot reports (round and outcome).
fn collect(db: &Db, host: &Host) -> Vec<(String, String, usize, nick::snapshot::Outcome)> {
    let mut reports = Vec::new();
    let ok = db.collection().unwrap().run_with_reviews(
        host,
        |i| db.save_usage(&i).unwrap(),
        |i| {
            db.save_review(&i.path, &i.key, &i.summary, i.mtime)
                .unwrap()
        },
        |r| reports.push((r.path, r.key, r.round, r.outcome)),
    );
    assert!(ok);
    reports
}

fn has_ref(project: &std::path::Path, round: usize) -> bool {
    !git(
        project,
        &["for-each-ref", &nick::snapshot::reference("NS-1", round)],
    )
    .is_empty()
}

/// NS-104, F4: the collection that reads the `review.md` saves the code of its last round when
/// it is rejected and no Development opened after it; an approved one, a saved one and one
/// followed by a Development give no report.
#[test]
fn the_collection_saves_the_code_of_a_rejected_round() {
    use nick::db::Owner;
    use nick::snapshot::Outcome;
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let project = root.join("p");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q"]);
    fs::write(project.join("a.rs"), "// a\n").unwrap();
    git(&project, &["add", "-A"]);
    git(&project, &["commit", "-qm", "a"]);
    let host = Host {
        claude_config_dir: Some(root.clone().into()),
        home: Some(root.clone().into()),
        codex_home: None,
        ..Host::from_process()
    };
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", project.to_str().unwrap())
        .unwrap();
    db.connection().execute_batch("INSERT INTO tickets(project_id,key,is_provisional,title,created_at) VALUES(1,'NS-1',0,'t','t')").unwrap();
    review_session(&root, &project);
    let path = project.to_str().unwrap().to_string();
    // Rejected, with no Development: saved.
    write_rounds(&project, &[("2026-12-20T10:00:00Z", false)], 1);
    fs::write(project.join("a.rs"), "// revisado\n").unwrap();
    let reports = collect(&db, &host);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(
        reports[0],
        (
            path.clone(),
            "NS-1".into(),
            1,
            Outcome::Saved {
                reference: "refs/nick/review/NS-1/1".into(),
                skipped: vec![],
                mirrors: vec![],
            }
        )
    );
    assert_eq!(
        git(&project, &["show", "refs/nick/review/NS-1/1:a.rs"]),
        "// revisado\n"
    );
    // Nothing new: the file is not read again. Written again: already saved, no report.
    assert_eq!(collect(&db, &host), []);
    write_rounds(&project, &[("2026-12-20T10:00:00Z", false)], 2);
    assert_eq!(collect(&db, &host), []);
    // The last round approved: nothing.
    write_rounds(
        &project,
        &[
            ("2026-12-20T10:00:00Z", false),
            ("2026-12-20T11:00:00Z", true),
        ],
        3,
    );
    assert_eq!(collect(&db, &host), []);
    assert!(!has_ref(&project, 2));
    // A Development opened (now) after the round: the code may have changed, no capture.
    db.insert_agent(
        Owner::Ticket(1),
        "development",
        "claude",
        "dddddddd-dddd-4ddd-dddd-dddddddddddd",
        "p · Dev · NS-1",
        "NS-1",
        None,
    )
    .unwrap();
    write_rounds(
        &project,
        &[
            ("2026-12-20T10:00:00Z", false),
            ("2026-12-20T11:00:00Z", true),
            ("2026-12-20T12:00:00Z", false),
        ],
        4,
    );
    assert_eq!(collect(&db, &host), []);
    assert!(!has_ref(&project, 3));
    // A round after that Development: saved.
    write_rounds(
        &project,
        &[
            ("2026-12-20T10:00:00Z", false),
            ("2026-12-20T11:00:00Z", true),
            ("2026-12-20T12:00:00Z", false),
            ("2099-01-01T00:00:00Z", false),
        ],
        5,
    );
    let reports = collect(&db, &host);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].2, 4);
    assert!(has_ref(&project, 4));
}

/// NS-104, F4: a project out of git gives `NotGit`, and the review is still delivered.
#[test]
fn the_collection_reports_a_project_out_of_git() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let project = root.join("p");
    fs::create_dir_all(&project).unwrap();
    let host = Host {
        claude_config_dir: Some(root.clone().into()),
        home: Some(root.clone().into()),
        codex_home: None,
        ..Host::from_process()
    };
    let db = Db::open(&root.join("db")).unwrap();
    db.insert_project("auto_scrum", "p", project.to_str().unwrap())
        .unwrap();
    review_session(&root, &project);
    write_rounds(&project, &[("2026-12-20T10:00:00Z", false)], 1);
    let mut reviews = 0;
    let mut reports = Vec::new();
    db.collection().unwrap().run_with_reviews(
        &host,
        |i| db.save_usage(&i).unwrap(),
        |_| reviews += 1,
        |r| reports.push((r.round, r.outcome)),
    );
    assert_eq!(reviews, 1);
    assert_eq!(reports, [(1, nick::snapshot::Outcome::NotGit)]);
}
