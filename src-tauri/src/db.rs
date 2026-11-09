//! Local SQLite store. Records already carry the global ID, content hash,
//! source device and tombstone that multi-Mac sync will need.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::path::Path;
use uuid::Uuid;

pub type Result<T> = rusqlite::Result<T>;

/// Bundle IDs excluded on a fresh install. Users can edit this list.
const DEFAULT_EXCLUDED: &[(&str, &str)] = &[
    ("com.1password.1password", "1Password"),
    ("com.agilebits.onepassword7", "1Password 7"),
    ("com.bitwarden.desktop", "Bitwarden"),
    ("com.lastpass.LastPass", "LastPass"),
    ("org.keepassxc.keepassxc", "KeePassXC"),
    ("com.apple.Passwords", "Passwords"),
    ("com.apple.keychainaccess", "Keychain Access"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Url,
    Image,
    Files,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Url => "url",
            Kind::Image => "image",
            Kind::Files => "files",
        }
    }

    fn parse(value: &str) -> Kind {
        match value {
            "url" => Kind::Url,
            "image" => Kind::Image,
            "files" => Kind::Files,
            _ => Kind::Text,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub kind: Kind,
    pub text: Option<String>,
    pub files: Option<Vec<String>>,
    pub asset_hash: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub byte_size: Option<i64>,
    pub source_device_name: String,
    pub source_app_name: Option<String>,
    pub created_at: i64,
    pub last_used_at: i64,
    pub pinned: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NewClip {
    pub text: Option<String>,
    pub files: Option<Vec<String>>,
    pub asset_hash: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub byte_size: Option<i64>,
    pub content_hash: String,
    pub source_app_bundle: Option<String>,
    pub source_app_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludedApp {
    pub bundle_id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub struct Db {
    conn: Connection,
    device: Device,
}

const CLIP_COLUMNS: &str = "c.id, c.kind, c.text, c.files_json, c.asset_hash, c.width, c.height, \
     c.byte_size, c.source_device_name, c.source_app_name, c.created_at, c.last_used_at, c.pinned";

fn clip_from_row(row: &Row<'_>) -> Result<Clip> {
    let kind: String = row.get(1)?;
    let files: Option<String> = row.get(3)?;
    Ok(Clip {
        id: row.get(0)?,
        kind: Kind::parse(&kind),
        text: row.get(2)?,
        files: files.and_then(|json| serde_json::from_str(&json).ok()),
        asset_hash: row.get(4)?,
        width: row.get(5)?,
        height: row.get(6)?,
        byte_size: row.get(7)?,
        source_device_name: row.get(8)?,
        source_app_name: row.get(9)?,
        created_at: row.get(10)?,
        last_used_at: row.get(11)?,
        pinned: row.get::<_, i64>(12)? != 0,
    })
}

fn escape_like(query: &str) -> String {
    query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl Db {
    pub fn open(path: &Path, device_name: &str) -> Result<Db> {
        Self::from_connection(Connection::open(path)?, device_name)
    }

    fn from_connection(conn: Connection, device_name: &str) -> Result<Db> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&conn)?;
        let device = ensure_local_device(&conn, device_name)?;
        Ok(Db { conn, device })
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Stores new content, or moves identical live content back to the top.
    pub fn insert_or_bump(&mut self, kind: Kind, new: &NewClip, now: i64) -> Result<String> {
        let tx = self.conn.transaction()?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM clips WHERE content_hash = ?1 AND deleted_at IS NULL",
                [&new.content_hash],
                |row| row.get(0),
            )
            .optional()?;
        let id = match existing {
            Some(id) => {
                tx.execute(
                    "UPDATE clips SET last_used_at = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
                id
            }
            None => {
                let id = Uuid::now_v7().to_string();
                let files = new
                    .files
                    .as_ref()
                    .map(|files| serde_json::to_string(files).unwrap_or_default());
                tx.execute(
                    "INSERT INTO clips (id, content_hash, kind, text, files_json, asset_hash, \
                     width, height, byte_size, source_device_id, source_device_name, \
                     source_app_bundle, source_app_name, created_at, last_used_at) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14)",
                    params![
                        id,
                        new.content_hash,
                        kind.as_str(),
                        new.text,
                        files,
                        new.asset_hash,
                        new.width,
                        new.height,
                        new.byte_size,
                        self.device.id,
                        self.device.name,
                        new.source_app_bundle,
                        new.source_app_name,
                        now
                    ],
                )?;
                id
            }
        };
        tx.commit()?;
        Ok(id)
    }

    pub fn list(&self, query: &str, filter: &str, limit: i64) -> Result<Vec<Clip>> {
        let filter_sql = match filter {
            "pinned" => " AND c.pinned = 1",
            "text" => " AND c.kind = 'text'",
            "url" => " AND c.kind = 'url'",
            "image" => " AND c.kind = 'image'",
            "files" => " AND c.kind = 'files'",
            _ => "",
        };
        let sql = format!(
            "SELECT {CLIP_COLUMNS} FROM clips c WHERE c.deleted_at IS NULL{filter_sql} \
             AND (?1 = '' OR c.text LIKE ?2 ESCAPE '\\' OR c.files_json LIKE ?2 ESCAPE '\\' \
                  OR c.source_app_name LIKE ?2 ESCAPE '\\') \
             ORDER BY c.pinned DESC, c.last_used_at DESC LIMIT ?3"
        );
        let pattern = format!("%{}%", escape_like(query));
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params![query, pattern, limit], clip_from_row)?;
        rows.collect()
    }

    pub fn get(&self, id: &str) -> Result<Option<Clip>> {
        let sql =
            format!("SELECT {CLIP_COLUMNS} FROM clips c WHERE c.id = ?1 AND c.deleted_at IS NULL");
        self.conn.query_row(&sql, [id], clip_from_row).optional()
    }

    pub fn touch(&self, id: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE clips SET last_used_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        Ok(())
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE clips SET pinned = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, pinned],
        )?;
        Ok(())
    }

    /// Wipes the content but keeps a tombstone, so a later sync can't revive it.
    /// Returns any image hashes that no live record uses any more.
    pub fn delete(&mut self, id: &str, now: i64) -> Result<Vec<String>> {
        self.tombstone("id = ?1 AND deleted_at IS NULL", params![id], now)
    }

    /// Deletes everything except pinned items.
    pub fn clear_unpinned(&mut self, now: i64) -> Result<Vec<String>> {
        self.tombstone("pinned = 0 AND deleted_at IS NULL", params![], now)
    }

    fn tombstone(
        &mut self,
        condition: &str,
        args: &[&dyn rusqlite::ToSql],
        now: i64,
    ) -> Result<Vec<String>> {
        let tx = self.conn.transaction()?;
        let hashes = collect_hashes(&tx, condition, args)?;
        let wipe = format!(
            "UPDATE clips SET text = NULL, files_json = NULL, asset_hash = NULL, width = NULL, \
             height = NULL, byte_size = NULL, content_hash = '', source_app_bundle = NULL, \
             source_app_name = NULL, pinned = 0, deleted_at = {now} WHERE {condition}"
        );
        tx.execute(&wipe, args)?;
        let orphans = unreferenced(&tx, hashes)?;
        tx.commit()?;
        Ok(orphans)
    }

    /// Automatic cleanup. Rows are removed outright, because trimming local
    /// history must never count as a user delete on other Macs.
    pub fn prune(&mut self, max_items: i64) -> Result<Vec<String>> {
        let tx = self.conn.transaction()?;
        let condition = "id IN (SELECT id FROM clips WHERE deleted_at IS NULL AND pinned = 0 \
                         ORDER BY last_used_at DESC LIMIT -1 OFFSET ?1)";
        let hashes = collect_hashes(&tx, condition, params![max_items])?;
        tx.execute(
            &format!("DELETE FROM clips WHERE {condition}"),
            params![max_items],
        )?;
        let orphans = unreferenced(&tx, hashes)?;
        tx.commit()?;
        Ok(orphans)
    }

    pub fn excluded_apps(&self) -> Result<Vec<ExcludedApp>> {
        let mut statement = self
            .conn
            .prepare("SELECT bundle_id, name FROM excluded_apps ORDER BY name COLLATE NOCASE")?;
        let rows = statement.query_map([], |row| {
            Ok(ExcludedApp {
                bundle_id: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn is_excluded(&self, bundle_id: &str) -> Result<bool> {
        self.conn
            .query_row(
                "SELECT 1 FROM excluded_apps WHERE bundle_id = ?1",
                [bundle_id],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
    }

    pub fn add_excluded(&self, bundle_id: &str, name: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO excluded_apps (bundle_id, name) VALUES (?1, ?2)",
            params![bundle_id, name],
        )?;
        Ok(())
    }

    pub fn remove_excluded(&self, bundle_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM excluded_apps WHERE bundle_id = ?1", [bundle_id])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        get_setting(&self.conn, key)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        put_setting(&self.conn, key, value)
    }
}

fn collect_hashes(
    conn: &Connection,
    condition: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Result<Vec<String>> {
    let sql = format!("SELECT asset_hash FROM clips WHERE asset_hash IS NOT NULL AND {condition}");
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(args, |row| row.get(0))?;
    rows.collect()
}

fn unreferenced(conn: &Connection, hashes: Vec<String>) -> Result<Vec<String>> {
    let mut orphans = Vec::new();
    for hash in hashes {
        let used: i64 = conn.query_row(
            "SELECT COUNT(*) FROM clips WHERE asset_hash = ?1",
            [&hash],
            |row| row.get(0),
        )?;
        if used == 0 {
            orphans.push(hash);
        }
    }
    Ok(orphans)
}

fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
}

fn put_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version >= 1 {
        return Ok(());
    }
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE devices (
           id TEXT PRIMARY KEY,
           name TEXT NOT NULL,
           is_local INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE clips (
           id TEXT PRIMARY KEY,
           content_hash TEXT NOT NULL,
           kind TEXT NOT NULL,
           text TEXT,
           files_json TEXT,
           asset_hash TEXT,
           width INTEGER,
           height INTEGER,
           byte_size INTEGER,
           source_device_id TEXT NOT NULL,
           source_device_name TEXT NOT NULL,
           source_app_bundle TEXT,
           source_app_name TEXT,
           created_at INTEGER NOT NULL,
           last_used_at INTEGER NOT NULL,
           pinned INTEGER NOT NULL DEFAULT 0,
           deleted_at INTEGER
         );
         CREATE UNIQUE INDEX clips_live_hash ON clips(content_hash) WHERE deleted_at IS NULL;
         CREATE INDEX clips_recent ON clips(pinned DESC, last_used_at DESC) WHERE deleted_at IS NULL;
         CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE excluded_apps (bundle_id TEXT PRIMARY KEY, name TEXT NOT NULL);
         PRAGMA user_version = 1;
         COMMIT;",
    )?;
    for (bundle_id, name) in DEFAULT_EXCLUDED {
        conn.execute(
            "INSERT OR IGNORE INTO excluded_apps (bundle_id, name) VALUES (?1, ?2)",
            params![bundle_id, name],
        )?;
    }
    Ok(())
}

fn ensure_local_device(conn: &Connection, name: &str) -> Result<Device> {
    let id = match get_setting(conn, "device_id")? {
        Some(id) => id,
        None => {
            let id = Uuid::now_v7().to_string();
            put_setting(conn, "device_id", &id)?;
            id
        }
    };
    conn.execute(
        "INSERT INTO devices (id, name, is_local) VALUES (?1, ?2, 1) \
         ON CONFLICT(id) DO UPDATE SET name = excluded.name",
        params![id, name],
    )?;
    Ok(Device {
        id,
        name: name.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::from_connection(Connection::open_in_memory().unwrap(), "Test Mac").unwrap()
    }

    fn text(value: &str) -> NewClip {
        NewClip {
            text: Some(value.into()),
            content_hash: format!("hash-{value}"),
            ..Default::default()
        }
    }

    fn image(hash: &str) -> NewClip {
        NewClip {
            asset_hash: Some(hash.into()),
            content_hash: format!("content-{hash}"),
            ..Default::default()
        }
    }

    #[test]
    fn identical_content_moves_to_top_without_a_new_row() {
        let mut db = db();
        let first = db.insert_or_bump(Kind::Text, &text("a"), 1).unwrap();
        db.insert_or_bump(Kind::Text, &text("b"), 2).unwrap();
        let again = db.insert_or_bump(Kind::Text, &text("a"), 3).unwrap();
        assert_eq!(first, again);
        let clips = db.list("", "all", 10).unwrap();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].id, first);
    }

    #[test]
    fn records_carry_the_source_device() {
        let mut db = db();
        let id = db.insert_or_bump(Kind::Text, &text("a"), 1).unwrap();
        assert_eq!(db.get(&id).unwrap().unwrap().source_device_name, "Test Mac");
    }

    #[test]
    fn delete_wipes_content_and_the_same_text_can_return() {
        let mut db = db();
        let id = db.insert_or_bump(Kind::Text, &text("secret"), 1).unwrap();
        db.delete(&id, 2).unwrap();
        assert!(db.get(&id).unwrap().is_none());
        let (stored, hash): (Option<String>, String) = db
            .conn
            .query_row(
                "SELECT text, content_hash FROM clips WHERE id = ?1",
                [&id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, None);
        assert_eq!(hash, "");
        let new_id = db.insert_or_bump(Kind::Text, &text("secret"), 3).unwrap();
        assert_ne!(id, new_id);
    }

    #[test]
    fn delete_reports_the_orphaned_image() {
        let mut db = db();
        let id = db.insert_or_bump(Kind::Image, &image("abc"), 1).unwrap();
        assert_eq!(db.delete(&id, 2).unwrap(), vec!["abc".to_string()]);
    }

    #[test]
    fn prune_keeps_pinned_and_leaves_no_tombstone() {
        let mut db = db();
        let old = db.insert_or_bump(Kind::Text, &text("old"), 1).unwrap();
        db.set_pinned(&old, true).unwrap();
        db.insert_or_bump(Kind::Image, &image("gone"), 2).unwrap();
        db.insert_or_bump(Kind::Text, &text("new"), 3).unwrap();
        assert_eq!(db.prune(1).unwrap(), vec!["gone".to_string()]);
        let clips = db.list("", "all", 10).unwrap();
        assert_eq!(clips.len(), 2);
        let rows: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM clips", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 2);
    }

    #[test]
    fn clear_keeps_pinned() {
        let mut db = db();
        let keep = db.insert_or_bump(Kind::Text, &text("keep"), 1).unwrap();
        db.set_pinned(&keep, true).unwrap();
        db.insert_or_bump(Kind::Text, &text("drop"), 2).unwrap();
        db.clear_unpinned(3).unwrap();
        let clips = db.list("", "all", 10).unwrap();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].id, keep);
    }

    #[test]
    fn search_treats_wildcards_literally_and_filters() {
        let mut db = db();
        db.insert_or_bump(Kind::Text, &text("100% done"), 1).unwrap();
        db.insert_or_bump(Kind::Text, &text("nothing"), 2).unwrap();
        assert_eq!(db.list("100%", "all", 10).unwrap().len(), 1);
        assert_eq!(db.list("%", "all", 10).unwrap().len(), 1);
        assert_eq!(db.list("", "url", 10).unwrap().len(), 0);
    }

    #[test]
    fn exclusions_start_seeded_and_are_editable() {
        let db = db();
        assert!(db.is_excluded("com.1password.1password").unwrap());
        db.remove_excluded("com.1password.1password").unwrap();
        assert!(!db.is_excluded("com.1password.1password").unwrap());
        db.add_excluded("com.example.app", "Example").unwrap();
        assert!(db.is_excluded("com.example.app").unwrap());
    }

    #[test]
    fn device_id_survives_reopening_and_rename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let first = Db::open(&path, "Old Name").unwrap().device().id.clone();
        let reopened = Db::open(&path, "New Name").unwrap();
        assert_eq!(reopened.device().id, first);
        assert_eq!(reopened.device().name, "New Name");
    }
}
