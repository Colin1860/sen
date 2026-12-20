//! sen's private, local state: which reviews were opened, which changes were read, and the
//! notes written on them. One SQLite file, by default `$XDG_DATA_HOME/sen/sen.db` or
//! `~/.local/share/sen/sen.db`, readable only by the user. Nothing here is sent anywhere.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use eyre::{Result, WrapErr as _, eyre};
use rusqlite::{Connection, OptionalExtension as _, params};

/// Schema steps, applied in order; `PRAGMA user_version` counts how many ran.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE reviews (
        id        INTEGER PRIMARY KEY,
        key       TEXT NOT NULL UNIQUE,
        kind      TEXT NOT NULL,
        title     TEXT NOT NULL,
        repo      TEXT NOT NULL,
        url       TEXT,
        base      TEXT NOT NULL,
        head      TEXT NOT NULL,
        total     INTEGER NOT NULL,
        read      INTEGER NOT NULL DEFAULT 0,
        first_opened INTEGER NOT NULL,
        last_opened  INTEGER NOT NULL,
        archived  INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE marks (
        review    INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
        change_id TEXT NOT NULL,
        read_at   INTEGER NOT NULL,
        PRIMARY KEY (review, change_id)
    ) WITHOUT ROWID;",
    "CREATE TABLE notes (
        id        INTEGER PRIMARY KEY,
        review    INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
        body      TEXT NOT NULL,
        state     TEXT NOT NULL DEFAULT 'open',
        created   INTEGER NOT NULL,
        updated   INTEGER NOT NULL,
        -- Where it was written; all NULL for a note on the whole review.
        a_commit  TEXT,
        a_side    TEXT,
        a_path    TEXT,
        a_start   INTEGER,
        a_end     INTEGER,
        a_text    TEXT,
        a_item    TEXT,
        a_kind    TEXT,
        a_parent  TEXT
    );
    CREATE INDEX notes_by_review ON notes(review);",
];

pub struct Store {
    conn: Connection,
}

/// What is being reviewed, as known when it is opened.
#[derive(Debug, Clone)]
pub struct Opened<'a> {
    /// Stable identity across runs: `mr:<host>/<project>!<iid>` or `range:<repo>:<range>`.
    pub key: &'a str,
    /// "mr" or "range".
    pub kind: &'a str,
    pub title: &'a str,
    pub repo: &'a str,
    pub url: Option<&'a str>,
    pub base: &'a str,
    pub head: &'a str,
    pub total: usize,
}

/// One review, as the dashboard lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub id: i64,
    pub key: String,
    pub kind: String,
    pub title: String,
    pub repo: String,
    pub url: Option<String>,
    pub base: String,
    pub head: String,
    pub total: usize,
    pub read: usize,
    pub first_opened: i64,
    pub last_opened: i64,
    pub archived: bool,
    /// Notes not marked done.
    pub open_notes: usize,
}

/// Where a note was written: the version, side and lines, and what was there, to find it
/// again on a later version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub commit: String,
    /// "before" or "after".
    pub side: String,
    pub path: String,
    pub start: usize,
    pub end: usize,
    /// The text of those lines when the note was written.
    pub text: String,
    /// The innermost item around the lines, if any: name, kind and parent.
    pub item: Option<String>,
    pub kind: Option<String>,
    pub parent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub body: String,
    /// "open" or "done".
    pub state: String,
    pub created: i64,
    pub updated: i64,
    /// `None` for a note on the whole review.
    pub anchor: Option<Anchor>,
}

impl Store {
    /// `$XDG_DATA_HOME/sen/sen.db`, else `~/.local/share/sen/sen.db`.
    pub fn default_path() -> Result<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .ok_or_else(|| eyre!("neither XDG_DATA_HOME nor HOME is set"))?;
        Ok(base.join("sen").join("sen.db"))
    }

    pub fn open_default() -> Result<Store> {
        Store::open(&Store::default_path()?)
    }

    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            create_private_dir(dir)?;
        }
        let fresh = !path.exists();
        let conn = Connection::open(path).wrap_err_with(|| format!("opening {}", path.display()))?;
        if fresh {
            restrict(path)?;
        }
        let store = Store { conn };
        store.setup()?;
        Ok(store)
    }

    fn setup(&self) -> Result<()> {
        self.conn.busy_timeout(std::time::Duration::from_secs(5))?;
        self.conn.pragma_update(None, "journal_mode", "WAL")?;
        self.conn.pragma_update(None, "foreign_keys", true)?;
        let done: i64 = self.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let done = usize::try_from(done).unwrap_or(usize::MAX);
        if done > MIGRATIONS.len() {
            return Err(eyre!("sen.db was written by a newer sen (schema {done})"));
        }
        for (i, step) in MIGRATIONS.iter().enumerate().skip(done) {
            let tx = self.conn.unchecked_transaction()?;
            tx.execute_batch(step).wrap_err_with(|| format!("schema step {}", i + 1))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Records that a review was opened (new or again) and returns its id. Its version and
    /// title are updated to what is opened now; it is taken out of the archive.
    pub fn open_review(&self, r: &Opened) -> Result<i64> {
        let now = now();
        self.conn.execute(
            "INSERT INTO reviews (key, kind, title, repo, url, base, head, total, first_opened, last_opened)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
             ON CONFLICT(key) DO UPDATE SET
                kind = excluded.kind, title = excluded.title, repo = excluded.repo, url = excluded.url,
                base = excluded.base, head = excluded.head, total = excluded.total,
                last_opened = excluded.last_opened, archived = 0",
            params![r.key, r.kind, r.title, r.repo, r.url, r.base, r.head, r.total as i64, now],
        )?;
        Ok(self.conn.query_row("SELECT id FROM reviews WHERE key = ?1", [r.key], |row| row.get(0))?)
    }

    /// Ids of the changes marked read in a review, of any version.
    pub fn marks(&self, review: i64) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT change_id FROM marks WHERE review = ?1")?;
        let ids = stmt.query_map([review], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    pub fn set_mark(&self, review: i64, change_id: &str, read: bool) -> Result<()> {
        if read {
            self.conn.execute(
                "INSERT INTO marks (review, change_id, read_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO NOTHING",
                params![review, change_id, now()],
            )?;
        } else {
            self.conn.execute("DELETE FROM marks WHERE review = ?1 AND change_id = ?2", params![review, change_id])?;
        }
        Ok(())
    }

    /// How many of the current version's changes are read, for the dashboard.
    pub fn set_progress(&self, review: i64, read: usize) -> Result<()> {
        self.conn.execute("UPDATE reviews SET read = ?2 WHERE id = ?1", params![review, read as i64])?;
        Ok(())
    }

    pub fn review(&self, id: i64) -> Result<Option<Review>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {REVIEW_COLUMNS} FROM reviews WHERE id = ?1"), [id], review_row)
            .optional()?)
    }

    /// All reviews, most recently opened first.
    pub fn reviews(&self) -> Result<Vec<Review>> {
        let mut stmt =
            self.conn.prepare(&format!("SELECT {REVIEW_COLUMNS} FROM reviews ORDER BY last_opened DESC, id DESC"))?;
        let rows = stmt.query_map([], review_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn add_note(&self, review: i64, body: &str, anchor: Option<&Anchor>) -> Result<i64> {
        let now = now();
        let a = anchor;
        self.conn.execute(
            "INSERT INTO notes (review, body, created, updated,
                a_commit, a_side, a_path, a_start, a_end, a_text, a_item, a_kind, a_parent)
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                review,
                body,
                now,
                a.map(|a| &a.commit),
                a.map(|a| &a.side),
                a.map(|a| &a.path),
                a.map(|a| a.start as i64),
                a.map(|a| a.end as i64),
                a.map(|a| &a.text),
                a.and_then(|a| a.item.as_ref()),
                a.and_then(|a| a.kind.as_ref()),
                a.and_then(|a| a.parent.as_ref()),
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// A review's notes, oldest first.
    pub fn notes(&self, review: i64) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, body, state, created, updated,
                a_commit, a_side, a_path, a_start, a_end, a_text, a_item, a_kind, a_parent
             FROM notes WHERE review = ?1 ORDER BY created, id",
        )?;
        let notes = stmt
            .query_map([review], |r| {
                let commit: Option<String> = r.get(5)?;
                let anchor = match commit {
                    Some(commit) => Some(Anchor {
                        commit,
                        side: r.get(6)?,
                        path: r.get(7)?,
                        start: r.get::<_, i64>(8)? as usize,
                        end: r.get::<_, i64>(9)? as usize,
                        text: r.get(10)?,
                        item: r.get(11)?,
                        kind: r.get(12)?,
                        parent: r.get(13)?,
                    }),
                    None => None,
                };
                Ok(Note { id: r.get(0)?, body: r.get(1)?, state: r.get(2)?, created: r.get(3)?, updated: r.get(4)?, anchor })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(notes)
    }

    /// Changes a note's text or state. Only notes of `review` can be changed through it.
    pub fn update_note(&self, review: i64, id: i64, body: Option<&str>, state: Option<&str>) -> Result<bool> {
        if let Some(state) = state
            && !matches!(state, "open" | "done")
        {
            return Err(eyre!("unknown note state {state}"));
        }
        let n = self.conn.execute(
            "UPDATE notes SET body = coalesce(?3, body), state = coalesce(?4, state), updated = ?5
             WHERE id = ?1 AND review = ?2",
            params![id, review, body, state, now()],
        )?;
        Ok(n == 1)
    }

    pub fn delete_note(&self, review: i64, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM notes WHERE id = ?1 AND review = ?2", params![id, review])? == 1)
    }

    pub fn set_archived(&self, review: i64, archived: bool) -> Result<()> {
        self.conn.execute("UPDATE reviews SET archived = ?2 WHERE id = ?1", params![review, archived])?;
        Ok(())
    }
}

const REVIEW_COLUMNS: &str = "id, key, kind, title, repo, url, base, head, total, read, first_opened, \
    last_opened, archived, (SELECT count(*) FROM notes n WHERE n.review = reviews.id AND n.state = 'open')";

fn review_row(r: &rusqlite::Row) -> rusqlite::Result<Review> {
    Ok(Review {
        id: r.get(0)?,
        key: r.get(1)?,
        kind: r.get(2)?,
        title: r.get(3)?,
        repo: r.get(4)?,
        url: r.get(5)?,
        base: r.get(6)?,
        head: r.get(7)?,
        total: r.get::<_, i64>(8)? as usize,
        read: r.get::<_, i64>(9)? as usize,
        first_opened: r.get(10)?,
        last_opened: r.get(11)?,
        archived: r.get(12)?,
        open_notes: r.get::<_, i64>(13)? as usize,
    })
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .wrap_err_with(|| format!("creating {}", dir.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).wrap_err_with(|| format!("creating {}", dir.display()))
}

#[cfg(unix)]
fn restrict(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened<'a>(key: &'a str, head: &'a str, total: usize) -> Opened<'a> {
        Opened { key, kind: "range", title: "t", repo: "/r", url: None, base: "b", head, total }
    }

    #[test]
    fn marks_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/sen.db");
        let id = {
            let s = Store::open(&path).unwrap();
            let id = s.open_review(&opened("range:/r:a..b", "h1", 3)).unwrap();
            s.set_mark(id, "c1", true).unwrap();
            s.set_mark(id, "c1", true).unwrap();
            s.set_mark(id, "c2", true).unwrap();
            s.set_mark(id, "c2", false).unwrap();
            s.set_progress(id, 1).unwrap();
            id
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(s.open_review(&opened("range:/r:a..b", "h2", 4)).unwrap(), id);
        assert_eq!(s.marks(id).unwrap(), ["c1"]);
        let r = s.review(id).unwrap().unwrap();
        assert_eq!((r.head.as_str(), r.total, r.read), ("h2", 4, 1));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn notes_with_and_without_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("sen.db")).unwrap();
        let r = s.open_review(&opened("a", "h", 1)).unwrap();
        let other = s.open_review(&opened("b", "h", 1)).unwrap();
        let anchor = Anchor {
            commit: "c".into(),
            side: "after".into(),
            path: "src/a.rs".into(),
            start: 3,
            end: 4,
            text: "x\ny\n".into(),
            item: Some("f".into()),
            kind: Some("function".into()),
            parent: None,
        };
        let a = s.add_note(r, "check this", Some(&anchor)).unwrap();
        let b = s.add_note(r, "overall fine", None).unwrap();
        assert_eq!(s.review(r).unwrap().unwrap().open_notes, 2);
        assert!(s.update_note(r, a, None, Some("done")).unwrap());
        assert!(!s.update_note(other, b, Some("hijack"), None).unwrap(), "only through its own review");
        assert!(s.update_note(r, b, Some("overall good"), None).unwrap());
        assert!(s.update_note(r, b, None, Some("gone")).is_err());
        let notes = s.notes(r).unwrap();
        assert_eq!(notes[0].anchor.as_ref(), Some(&anchor));
        assert_eq!((notes[0].state.as_str(), notes[1].body.as_str()), ("done", "overall good"));
        assert_eq!(notes[1].anchor, None);
        assert_eq!(s.review(r).unwrap().unwrap().open_notes, 1);
        assert!(s.delete_note(r, a).unwrap());
        assert_eq!(s.notes(r).unwrap().len(), 1);
    }

    #[test]
    fn reviews_newest_first_and_archive() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("sen.db")).unwrap();
        let a = s.open_review(&opened("a", "h", 1)).unwrap();
        let b = s.open_review(&opened("b", "h", 1)).unwrap();
        s.set_archived(a, true).unwrap();
        let keys: Vec<_> = s.reviews().unwrap().into_iter().map(|r| (r.id, r.archived)).collect();
        assert_eq!(keys, [(b, false), (a, true)]);
        s.open_review(&opened("a", "h", 1)).unwrap();
        assert!(!s.review(a).unwrap().unwrap().archived, "opening again takes it out of the archive");
    }
}
