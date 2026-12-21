//! Read-only access to the local Codex thread index.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::launch::is_session_id;

pub const INDEX_FILE: &str = "state_5.sqlite";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Found(String),
    NoIndex,
    Unreadable(String),
    NotFound,
    Ambiguous(usize),
}

fn connect(index: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(
        index,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(500))?;
    Ok(db)
}

pub fn find_by_marker(index: &Path, marker: &str, cwd: &[u8]) -> Lookup {
    if matches!(index.try_exists(), Ok(false)) {
        return Lookup::NoIndex;
    }
    let read = || {
        let db = connect(index)?;
        let mut statement = db.prepare(
            "SELECT id FROM threads WHERE substr(title, 1, length(?1)) = ?1 AND cwd = ?2",
        )?;
        // SQLite stores cwd as TEXT. A byte slice would otherwise bind as BLOB.
        let cwd = ToSqlOutput::Borrowed(ValueRef::Text(cwd));
        let mut rows = statement.query(params![marker, cwd])?;
        let Some(row) = rows.next()? else {
            return Ok(Lookup::NotFound);
        };
        let id = match row.get_ref(0)? {
            ValueRef::Text(id) if is_session_id(id) => {
                Some(String::from_utf8_lossy(id).into_owned())
            }
            _ => None,
        };
        let mut count = 1;
        while rows.next()?.is_some() {
            count += 1;
        }
        Ok(match (count, id) {
            (1, Some(id)) => Lookup::Found(id),
            (1, None) => Lookup::Unreadable("o índice do codex tem um ID inesperado".into()),
            (count, _) => Lookup::Ambiguous(count),
        })
    };
    read().unwrap_or_else(|error: rusqlite::Error| Lookup::Unreadable(error.to_string()))
}

pub struct Thread {
    pub cwd: Option<Vec<u8>>,
    pub rollout: Option<PathBuf>,
}

pub fn thread(index: &Path, id: &str) -> Result<Option<Thread>, String> {
    if matches!(index.try_exists(), Ok(false)) {
        return Ok(None);
    }
    let read = || {
        let db = connect(index)?;
        db.query_row(
            "SELECT cwd, rollout_path FROM threads WHERE id = ?1",
            [id],
            |row| {
                let text = |column| -> rusqlite::Result<Option<Vec<u8>>> {
                    match row.get_ref(column)? {
                        ValueRef::Text(bytes) => Ok(Some(bytes.to_vec())),
                        _ => Ok(None),
                    }
                };
                Ok(Thread {
                    cwd: text(0)?,
                    rollout: text(1)?.map(|raw| PathBuf::from(OsString::from_vec(raw))),
                })
            },
        )
        .optional()
    };
    read().map_err(|error| {
        format!(
            "Erro: não consegui ler o índice do codex ({}): {error}.",
            index.display()
        )
    })
}

pub(crate) struct Source {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
}
pub(crate) fn sources(index: &Path, cwd: &Path) -> rusqlite::Result<Vec<Source>> {
    if matches!(index.try_exists(), Ok(false)) {
        return Ok(Vec::new());
    }
    let db = connect(index)?;
    let mut q = db.prepare("SELECT id,title,rollout_path FROM threads WHERE cwd=?")?;
    let cwd = ToSqlOutput::Borrowed(ValueRef::Text(cwd.as_os_str().as_bytes()));
    q.query_map([cwd], |r| {
        Ok(Source {
            id: r.get(0)?,
            title: r.get(1)?,
            path: PathBuf::from(OsString::from_vec(r.get_ref(2)?.as_bytes()?.to_vec())),
        })
    })?
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01a25336-098b-76c1-8bbe-5ae48613245f";
    const OTHER: &str = "01a25336-098b-76c1-8bbe-5ae486132450";
    const MARKER: &str = "[nick-agent local-id]";

    #[test]
    fn the_marker_must_start_the_title_in_the_right_directory() {
        let dir = tempfile::tempdir().unwrap();
        let file = super::super::test_support::index(
            &dir.path().join(INDEX_FILE),
            &[
                (
                    ID,
                    "/project",
                    &format!("{MARKER} {}", "x".repeat(1000)),
                    "/rollout",
                ),
                (OTHER, "/project", &format!("later {MARKER}"), "/other"),
            ],
        );
        assert_eq!(
            find_by_marker(&file, MARKER, b"/project"),
            Lookup::Found(ID.into())
        );
        assert_eq!(
            find_by_marker(&file, MARKER, b"/elsewhere"),
            Lookup::NotFound
        );
        assert_eq!(
            find_by_marker(&file, "[nick-agent local-i]", b"/project"),
            Lookup::NotFound
        );
    }

    #[test]
    fn multiple_matches_and_a_missing_index_are_distinct() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            find_by_marker(&dir.path().join(INDEX_FILE), MARKER, b"/project"),
            Lookup::NoIndex
        );
        let file = super::super::test_support::index(
            &dir.path().join(INDEX_FILE),
            &[
                (ID, "/project", MARKER, "/one"),
                (OTHER, "/project", MARKER, "/two"),
            ],
        );
        assert_eq!(
            find_by_marker(&file, MARKER, b"/project"),
            Lookup::Ambiguous(2)
        );
    }

    #[test]
    fn a_bad_schema_or_a_malformed_file_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(INDEX_FILE);
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE threads(id TEXT, cwd TEXT)")
            .unwrap();
        assert!(matches!(
            find_by_marker(&path, MARKER, b"/project"),
            Lookup::Unreadable(_)
        ));
        std::fs::write(&path, b"not a SQLite database").unwrap();
        assert!(matches!(
            find_by_marker(&path, MARKER, b"/project"),
            Lookup::Unreadable(_)
        ));
        assert!(thread(&path, ID).is_err());
    }

    #[test]
    fn the_read_times_out_and_does_not_write_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let file = super::super::test_support::index(
            &dir.path().join(INDEX_FILE),
            &[(ID, "/project", MARKER, "/rollout")],
        );
        let bytes = std::fs::read(&file).unwrap();
        let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
        let lock = Connection::open(&file).unwrap();
        lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let start = std::time::Instant::now();
        assert!(matches!(
            find_by_marker(&file, MARKER, b"/project"),
            Lookup::Unreadable(_)
        ));
        assert!(start.elapsed() < Duration::from_secs(2));
        lock.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            find_by_marker(&file, MARKER, b"/project"),
            Lookup::Found(ID.into())
        );
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_invalid_id_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let file = super::super::test_support::index(
            &dir.path().join(INDEX_FILE),
            &[("invalid", "/project", MARKER, "/rollout")],
        );
        assert!(matches!(
            find_by_marker(&file, MARKER, b"/project"),
            Lookup::Unreadable(_)
        ));
    }
}
