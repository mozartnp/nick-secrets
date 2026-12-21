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
