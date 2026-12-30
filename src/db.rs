//! SQLite capture history (rusqlite, bundled SQLite, WAL mode).

use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct NewCapture {
    pub created_at: i64,
    pub kind: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub thumb_png: Option<Vec<u8>>,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct CaptureRecord {
    pub id: i64,
    pub created_at: i64,
    pub kind: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub thumb_png: Option<Vec<u8>>,
    pub source: String,
}

fn open(db_path: &Path) -> Result<Connection, String> {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(db_path).map_err(|e| format!("open history db: {e}"))?;
    conn.busy_timeout(Duration::from_millis(4000)).map_err(|e| format!("busy_timeout: {e}"))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;")
        .map_err(|e| format!("pragma: {e}"))?;
    Ok(conn)
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS captures (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            created_at INTEGER NOT NULL,
            kind TEXT NOT NULL,
            path TEXT NOT NULL,
            width INTEGER NOT NULL,
            height INTEGER NOT NULL,
            bytes INTEGER NOT NULL,
            thumb_png BLOB,
            source TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_captures_created ON captures(created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_captures_created_id ON captures(created_at DESC, id DESC);
        CREATE INDEX IF NOT EXISTS idx_captures_kind_created ON captures(kind, created_at DESC, id DESC);";

/// Open the history database and make sure the schema exists. Every caller
/// goes through here, so the database is created lazily on first use and the
/// tray start-up never touches SQLite.
fn connect(db_path: &Path) -> Result<Connection, String> {
    let conn = open(db_path)?;
    conn.execute_batch(SCHEMA).map_err(|e| format!("create history schema: {e}"))?;
    Ok(conn)
}

pub fn init_db(db_path: &Path) -> Result<(), String> {
    connect(db_path).map(|_| ())
}

pub fn insert_capture(db_path: &Path, rec: &NewCapture) -> Result<i64, String> {
    let conn = connect(db_path)?;
    conn.execute(
        "INSERT INTO captures (created_at, kind, path, width, height, bytes, thumb_png, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![rec.created_at, rec.kind, rec.path, rec.width as i64, rec.height as i64, rec.bytes.min(i64::MAX as u64) as i64, rec.thumb_png, rec.source],
    )
    .map_err(|e| format!("insert capture: {e}"))?;
    let id = conn.last_insert_rowid();
    // Trim history rows beyond the configured limit (files themselves are kept).
    Ok(id)
}

pub fn trim_history(db_path: &Path, limit: u32) -> Result<usize, String> {
    if limit == 0 {
        return Ok(0);
    }
    let conn = connect(db_path)?;
    let n = conn
        .execute(
            "DELETE FROM captures WHERE id NOT IN (SELECT id FROM captures ORDER BY created_at DESC, id DESC LIMIT ?1)",
            params![limit as i64],
        )
        .map_err(|e| format!("trim history: {e}"))?;
    Ok(n)
}

pub fn list_captures(db_path: &Path, limit: u32, offset: u32, kind_filter: Option<&str>) -> Result<Vec<CaptureRecord>, String> {
    let conn = connect(db_path)?;
    let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<CaptureRecord> {
        Ok(CaptureRecord {
            id: row.get(0)?,
            created_at: row.get(1)?,
            kind: row.get(2)?,
            path: row.get(3)?,
            width: row.get::<_, i64>(4)?.max(0) as u32,
            height: row.get::<_, i64>(5)?.max(0) as u32,
            bytes: row.get::<_, i64>(6)?.max(0) as u64,
            thumb_png: row.get(7)?,
            source: row.get(8)?,
        })
    };
    let mut out = Vec::new();
    if let Some(kind) = kind_filter {
        let mut stmt = conn
            .prepare("SELECT id, created_at, kind, path, width, height, bytes, thumb_png, source FROM captures WHERE kind = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2 OFFSET ?3")
            .map_err(|e| format!("prepare history: {e}"))?;
        let rows = stmt.query_map(params![kind, limit as i64, offset as i64], map_row).map_err(|e| format!("query history: {e}"))?;
        for r in rows {
            out.push(r.map_err(|e| format!("read history row: {e}"))?);
        }
    } else {
        let mut stmt = conn
            .prepare("SELECT id, created_at, kind, path, width, height, bytes, thumb_png, source FROM captures ORDER BY created_at DESC, id DESC LIMIT ?1 OFFSET ?2")
            .map_err(|e| format!("prepare history: {e}"))?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], map_row).map_err(|e| format!("query history: {e}"))?;
        for r in rows {
            out.push(r.map_err(|e| format!("read history row: {e}"))?);
        }
    }
    Ok(out)
}

/// Store a generated preview for an existing history record.
pub fn set_capture_thumb(db_path: &Path, id: i64, png: &[u8]) -> Result<(), String> {
    let conn = connect(db_path)?;
    conn.execute("UPDATE captures SET thumb_png = ?1 WHERE id = ?2", params![png, id])
        .map_err(|e| format!("update capture thumbnail: {e}"))?;
    Ok(())
}

pub fn count_captures(db_path: &Path) -> Result<u32, String> {
    let conn = connect(db_path)?;
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM captures", [], |r| r.get(0)).map_err(|e| format!("count history: {e}"))?;
    Ok(n.max(0) as u32)
}

/// Delete a history record. Returns its file path so the caller can decide
/// whether to remove the file too.
pub fn delete_capture(db_path: &Path, id: i64) -> Result<Option<String>, String> {
    let conn = connect(db_path)?;
    let path: Option<String> = conn
        .query_row("SELECT path FROM captures WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(|e| format!("read capture: {e}"))?;
    conn.execute("DELETE FROM captures WHERE id = ?1", params![id]).map_err(|e| format!("delete capture: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_db(tag: &str) -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("qc_db_test_{}_{}_{}.db", std::process::id(), tag, n));
        cleanup(&path);
        init_db(&path).unwrap();
        path
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    fn new_rec(created_at: i64, kind: &str, path: String) -> NewCapture {
        NewCapture {
            created_at,
            kind: kind.into(),
            path,
            width: 100,
            height: 50,
            bytes: 1234,
            thumb_png: Some(vec![1, 2, 3]),
            source: "test".into(),
        }
    }

    #[test]
    fn history_roundtrip() {
        let tmp = temp_db("roundtrip");
        for i in 0..5 {
            let id = insert_capture(&tmp, &new_rec(1000 + i, "image", format!("C:/x/{i}.png"))).unwrap();
            assert!(id > 0);
        }
        let all = list_captures(&tmp, 10, 0, None).unwrap();
        assert_eq!(all.len(), 5);
        assert_eq!(all[0].path, "C:/x/4.png");
        assert_eq!(all[0].width, 100);
        assert_eq!(all[0].bytes, 1234);
        assert_eq!(count_captures(&tmp).unwrap(), 5);
        let imgs = list_captures(&tmp, 10, 0, Some("image")).unwrap();
        assert_eq!(imgs.len(), 5);
        let videos = list_captures(&tmp, 10, 0, Some("video")).unwrap();
        assert_eq!(videos.len(), 0);
        assert_eq!(trim_history(&tmp, 3).unwrap(), 2);
        assert_eq!(count_captures(&tmp).unwrap(), 3);
        let p = delete_capture(&tmp, all[0].id).unwrap();
        assert_eq!(p.as_deref(), Some("C:/x/4.png"));
        assert_eq!(count_captures(&tmp).unwrap(), 2);
        cleanup(&tmp);
    }

    #[test]
    fn trim_ties_and_zero_limit() {
        let tmp = temp_db("trim");
        insert_capture(&tmp, &new_rec(10, "image", "a".into())).unwrap();
        insert_capture(&tmp, &new_rec(20, "image", "b".into())).unwrap();
        insert_capture(&tmp, &new_rec(20, "image", "c".into())).unwrap();
        insert_capture(&tmp, &new_rec(30, "image", "d".into())).unwrap();
        // limit 0 is a no-op (unlimited history).
        assert_eq!(trim_history(&tmp, 0).unwrap(), 0);
        assert_eq!(count_captures(&tmp).unwrap(), 4);
        // Ties on created_at keep the most recently inserted row.
        assert_eq!(trim_history(&tmp, 2).unwrap(), 2);
        let left = list_captures(&tmp, 10, 0, None).unwrap();
        let paths: Vec<&str> = left.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, vec!["d", "c"]);
        assert_eq!(trim_history(&tmp, 1).unwrap(), 1);
        assert_eq!(count_captures(&tmp).unwrap(), 1);
        cleanup(&tmp);
    }

    #[test]
    fn kind_filter_pagination_and_missing_delete() {
        let tmp = temp_db("kind");
        for i in 0..5 {
            let kind = if i % 2 == 0 { "image" } else { "video" };
            insert_capture(&tmp, &new_rec(100 + i, kind, format!("f{i}"))).unwrap();
        }
        let page = list_captures(&tmp, 2, 1, Some("video")).unwrap();
        assert_eq!(page.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), vec!["f1"]);
        let page0 = list_captures(&tmp, 1, 0, Some("video")).unwrap();
        assert_eq!(page0.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), vec!["f3"]);
        let gifs = list_captures(&tmp, 10, 0, Some("gif")).unwrap();
        assert!(gifs.is_empty());
        assert_eq!(delete_capture(&tmp, 999_999).unwrap(), None);
        assert_eq!(count_captures(&tmp).unwrap(), 5);
        cleanup(&tmp);
    }

    #[test]
    fn generated_thumbnail_replaces_an_empty_one() {
        let tmp = temp_db("thumb");
        let mut rec = new_rec(10, "video", "clip.mp4".into());
        rec.thumb_png = None;
        let id = insert_capture(&tmp, &rec).unwrap();
        assert!(list_captures(&tmp, 10, 0, None).unwrap()[0].thumb_png.is_none());
        set_capture_thumb(&tmp, id, &[9, 8, 7]).unwrap();
        let row = list_captures(&tmp, 10, 0, None).unwrap().remove(0);
        assert_eq!(row.thumb_png.as_deref(), Some(&[9, 8, 7][..]));
        cleanup(&tmp);
    }
}
