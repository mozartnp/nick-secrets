use std::path::{Path, PathBuf};

pub fn index(path: &Path, rows: &[(&str, &str, &str, &str)]) -> PathBuf {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE threads(id TEXT PRIMARY KEY, cwd TEXT, title TEXT, rollout_path TEXT)",
    )
    .unwrap();
    for &(id, cwd, title, rollout) in rows {
        db.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4)",
            (id, cwd, title, rollout),
        )
        .unwrap();
    }
    path.to_path_buf()
}
