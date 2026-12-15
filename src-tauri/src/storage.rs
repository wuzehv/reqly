use std::{collections::HashSet, fs, path::{Path, PathBuf}, sync::OnceLock};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

pub(crate) const SCHEMA_VERSION: i64 = 3;
const REQUEST_HISTORY_LIMIT: i64 = 10;
const DEFAULT_DEBUG_PROXY_PORT: u16 = 8888;
static ACTIVE_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory)
}

pub(crate) fn legacy_workspace_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("workspace.json"))
}

fn database_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(active_data_dir(app)?.join("reqly.db"))
}

pub(crate) fn active_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    ACTIVE_DATA_DIR.get().cloned().map_or_else(|| app_data_dir(app), Ok)
}

pub(crate) fn open(app: &AppHandle) -> Result<Connection, String> {
    open_database(&database_path(app)?)
}

pub(crate) fn open_database(path: &Path) -> Result<Connection, String> {
    let connection = Connection::open(path).map_err(|error| error.to_string())?;
    // Retain the old archive column for compatibility with existing databases.
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS workspace_state (id INTEGER PRIMARY KEY CHECK (id = 1), data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS request_details (id TEXT PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS deleted_requests (id TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS request_index (
           id TEXT PRIMARY KEY,
           container_id TEXT NOT NULL,
           position INTEGER NOT NULL,
           name TEXT NOT NULL,
           method TEXT NOT NULL,
           url TEXT NOT NULL,
           archived INTEGER NOT NULL DEFAULT 0,
           pinned INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_request_container ON request_index(container_id, position);
         CREATE INDEX IF NOT EXISTS idx_request_name ON request_index(name);
         CREATE TABLE IF NOT EXISTS request_history (
           id TEXT PRIMARY KEY,
           request_id TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           data TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_request_history_time ON request_history(request_id, created_at DESC, id DESC);
         CREATE VIRTUAL TABLE IF NOT EXISTS request_search USING fts5(id UNINDEXED, name, url, tokenize='trigram');",
    ).map_err(|error| error.to_string())?;
    Ok(connection)
}

pub(crate) fn initialize(app: &AppHandle) -> Result<(), String> {
    let root = app_data_dir(app)?;
    let active = match fs::read_to_string(root.join("active-workspace")) {
        Ok(id) => {
            let id = Uuid::parse_str(id.trim()).map_err(|_| "无效的工作区标识")?;
            let active = root.join("workspaces").join(id.to_string());
            if !active.join("reqly.db").is_file() {
                return Err("找不到已恢复的工作区数据库".into());
            }
            active
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => root.clone(),
        Err(error) => return Err(error.to_string()),
    };
    let _ = ACTIVE_DATA_DIR.set(active.clone());
    let mut connection = open(app)?;
    let has_state = connection
        .query_row("SELECT 1 FROM workspace_state WHERE id = 1", [], |_| Ok(()))
        .optional()
        .map_err(|error| error.to_string())?
        .is_some();
    if !has_state && active == root {
        let legacy = legacy_workspace_path(app)?;
        if legacy.exists() {
            let backup = legacy.with_file_name("workspace.pre-sqlite-backup.json");
            if !backup.exists() {
                fs::copy(&legacy, &backup)
                    .map_err(|error| format!("cannot back up workspace.json: {error}"))?;
            }
            let workspace: Value = serde_json::from_str(
                &fs::read_to_string(&legacy).map_err(|error| error.to_string())?,
            )
            .map_err(|error| format!("cannot migrate workspace.json: {error}"))?;
            save_with_connection(&mut connection, &workspace)?;
        }
    }
    migrate_index(&mut connection)?;
    connection.execute(
        "DELETE FROM request_history WHERE id IN (
           SELECT id FROM (
             SELECT id, ROW_NUMBER() OVER (PARTITION BY request_id ORDER BY created_at DESC, id DESC) AS position
             FROM request_history
           ) WHERE position > ?1
         )",
        [REQUEST_HISTORY_LIMIT],
    ).map_err(|error| error.to_string())?;
    connection
        .execute(
            "INSERT INTO request_search(id,name,url)
         SELECT i.id,i.name,i.url FROM request_index i
         WHERE NOT EXISTS (SELECT 1 FROM request_search s WHERE s.id=i.id)",
            [],
        )
        .map_err(|error| error.to_string())?;
    connection
        .execute(
            "INSERT INTO metadata(key, value) VALUES('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [SCHEMA_VERSION.to_string()],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct WorkspaceSnapshot {
    pub(crate) schema_version: i64,
    pub(crate) workspace: Value,
    pub(crate) deleted_requests: Vec<String>,
    #[serde(default)]
    pub(crate) request_history: Vec<Value>,
    #[serde(default)]
    pub(crate) debug_proxy_profiles: Vec<Value>,
    #[serde(default)]
    pub(crate) debug_proxy_port: Option<u16>,
    #[serde(default)]
    pub(crate) debug_proxy_decrypt_all: bool,
}

pub(crate) fn read_snapshot(app: &AppHandle) -> Result<WorkspaceSnapshot, String> {
    let mut connection = open(app)?;
    read_snapshot_from(&mut connection)
}

pub(crate) fn read_snapshot_from(connection: &mut Connection) -> Result<WorkspaceSnapshot, String> {
    read_workspace_data(connection, true)
}

pub(crate) fn read_workspace_data(connection: &Connection, include_history: bool) -> Result<WorkspaceSnapshot, String> {
    let snapshot = || -> Result<WorkspaceSnapshot, Box<dyn std::error::Error>> {
        let connection = connection.unchecked_transaction()?;
        let data: String = connection.query_row(
            "SELECT data FROM workspace_state WHERE id=1", [], |row| row.get(0),
        )?;
        let mut workspace: Value = serde_json::from_str(&data)?;
        for_each_container_mut(&mut workspace, |id, container| {
            let load = || -> Result<Vec<Value>, Box<dyn std::error::Error>> {
                let mut query = connection.prepare(
                    "SELECT d.data, i.id, i.name, i.method, i.url, i.pinned
                     FROM request_index i LEFT JOIN request_details d ON d.id=i.id
                     WHERE i.container_id=?1 ORDER BY i.position",
                )?;
                let mut rows = query.query([id])?;
                let mut requests = Vec::new();
                while let Some(row) = rows.next()? {
                    let mut request: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
                    let object = request.as_object_mut().ok_or("接口详情格式无效")?;
                    for (index, key) in ["id", "name", "method", "url"].iter().enumerate() {
                        object.insert((*key).into(), Value::String(row.get(index + 1)?));
                    }
                    object.remove("archived");
                    object.insert("pinned".into(), Value::Bool(row.get::<_, i64>(5)? != 0));
                    requests.push(request);
                }
                Ok(requests)
            };
            container["requests"] = Value::Array(load().map_err(|error| error.to_string())?);
            container["requestsLoaded"] = Value::Bool(true);
            Ok(())
        })?;
        let mut query = connection.prepare("SELECT id FROM deleted_requests ORDER BY id")?;
        let deleted_requests = query.query_map([], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let request_history = if include_history { query_history(&connection)? } else { vec![] };
        let debug_proxy_profiles = query_debug_proxy_profiles(&connection)?;
        let debug_proxy_port = Some(query_debug_proxy_port(&connection, &debug_proxy_profiles)?);
        let debug_proxy_decrypt_all = query_decrypt_all(&connection)?;
        Ok(WorkspaceSnapshot {
            schema_version: SCHEMA_VERSION, workspace, deleted_requests, request_history,
            debug_proxy_port, debug_proxy_profiles, debug_proxy_decrypt_all,
        })
    };
    snapshot().map_err(|error| error.to_string())
}

pub(crate) fn write_snapshot(dir: &Path, snapshot: &WorkspaceSnapshot) -> Result<(), String> {
    if !(1..=SCHEMA_VERSION).contains(&snapshot.schema_version) {
        return Err("此备份的数据库版本不受支持".into());
    }
    let mut connection = open_database(&dir.join("reqly.db"))?;
    save_with_connection(&mut connection, &snapshot.workspace)?;
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    for id in &snapshot.deleted_requests {
        transaction.execute("INSERT INTO deleted_requests(id) VALUES(?1)", [id])
            .map_err(|error| error.to_string())?;
    }
    for entry in &snapshot.request_history {
        insert_history(&transaction, entry)?;
    }
    write_debug_proxy_profiles(&transaction, &snapshot.debug_proxy_profiles)?;
    let port = snapshot.debug_proxy_port.filter(|port| *port > 0)
        .unwrap_or_else(|| legacy_debug_proxy_port(&snapshot.debug_proxy_profiles));
    write_debug_proxy_port(&transaction, port)?;
    write_decrypt_all(&transaction, snapshot.debug_proxy_decrypt_all)?;
    transaction.execute("INSERT INTO metadata(key,value) VALUES('schema_version',?1)", [SCHEMA_VERSION.to_string()])
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    connection.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").map_err(|error| error.to_string())
}

fn query_debug_proxy_profiles(connection: &Connection) -> Result<Vec<Value>, String> {
    let json: Option<String> = connection.query_row(
        "SELECT value FROM metadata WHERE key = 'debug_proxy_profiles'", [], |row| row.get(0),
    ).optional().map_err(|error| error.to_string())?;
    match json {
        Some(data) => serde_json::from_str(&data).map_err(|error| error.to_string()),
        None => Ok(Vec::new()),
    }
}

fn query_decrypt_all(connection: &Connection) -> Result<bool, String> {
    connection.query_row("SELECT value = '1' FROM metadata WHERE key='debug_proxy_decrypt_all'", [], |row| row.get(0))
        .optional().map(|value| value.unwrap_or(false)).map_err(|error| error.to_string())
}

fn write_decrypt_all(connection: &Connection, enabled: bool) -> Result<(), String> {
    connection.execute("INSERT INTO metadata(key,value) VALUES('debug_proxy_decrypt_all',?1)
        ON CONFLICT(key) DO UPDATE SET value=excluded.value", [if enabled { "1" } else { "0" }])
        .map(|_| ()).map_err(|error| error.to_string())
}

pub(crate) fn load_decrypt_all(app: &AppHandle) -> Result<bool, String> {
    query_decrypt_all(&open(app)?)
}

pub(crate) fn save_decrypt_all(app: &AppHandle, enabled: bool) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    write_decrypt_all(&open(app)?, enabled)
}

fn legacy_debug_proxy_port(profiles: &[Value]) -> u16 {
    profiles.iter().find_map(|profile| {
        let port = u16::try_from(profile["port"].as_u64()?).ok()?;
        (port != 0).then_some(port)
    }).unwrap_or(DEFAULT_DEBUG_PROXY_PORT)
}

fn query_debug_proxy_port(connection: &Connection, profiles: &[Value]) -> Result<u16, String> {
    let port: Option<String> = connection.query_row(
        "SELECT value FROM metadata WHERE key = 'debug_proxy_port'", [], |row| row.get(0),
    ).optional().map_err(|error| error.to_string())?;
    Ok(port.and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or_else(|| legacy_debug_proxy_port(profiles)))
}

fn write_debug_proxy_port(connection: &Connection, port: u16) -> Result<(), String> {
    connection.execute(
        "INSERT INTO metadata(key,value) VALUES('debug_proxy_port',?1)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [port.to_string()],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn write_debug_proxy_profiles(connection: &Connection, profiles: &[Value]) -> Result<(), String> {
    let data = serde_json::to_string(profiles).map_err(|error| error.to_string())?;
    connection.execute(
        "INSERT INTO metadata(key,value) VALUES('debug_proxy_profiles',?1)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [data],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn load_debug_proxy_settings(app: &AppHandle) -> Result<(u16, Vec<Value>), String> {
    let connection = open(app)?;
    let profiles = query_debug_proxy_profiles(&connection)?;
    Ok((query_debug_proxy_port(&connection, &profiles)?, profiles))
}

pub(crate) fn save_debug_proxy_profiles(app: &AppHandle, port: u16, profiles: &[Value]) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    let mut connection = open(app)?;
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    write_debug_proxy_port(&transaction, port)?;
    write_debug_proxy_profiles(&transaction, profiles)?;
    transaction.commit().map_err(|error| error.to_string())
}

pub(crate) fn save_debug_proxy_port(app: &AppHandle, port: u16) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    write_debug_proxy_port(&open(app)?, port)
}

fn query_history(connection: &Connection) -> Result<Vec<Value>, String> {
    let mut statement = connection.prepare(
        "SELECT data FROM request_history ORDER BY created_at DESC, id DESC",
    ).map_err(|error| error.to_string())?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?;
    rows.map(|row| {
        let data = row.map_err(|error| error.to_string())?;
        serde_json::from_str(&data).map_err(|error| error.to_string())
    }).collect()
}

pub(crate) fn load_request_history(app: &AppHandle, request_id: &str) -> Result<Vec<Value>, String> {
    let connection = open(app)?;
    let mut statement = connection.prepare(
        "SELECT id, created_at, json_extract(data, '$.response.status'),
                json_extract(data, '$.error') IS NOT NULL
         FROM request_history WHERE request_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
    ).map_err(|error| error.to_string())?;
    let rows = statement.query_map(params![request_id, REQUEST_HISTORY_LIMIT], |row| {
        let status = row.get::<_, Option<i64>>(2)?;
        Ok(json!({
            "id": row.get::<_, String>(0)?,
            "requestId": request_id,
            "createdAt": row.get::<_, i64>(1)?,
            "response": status.map(|status| json!({ "status": status })),
            "error": row.get::<_, bool>(3)?,
        }))
    }).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

pub(crate) fn load_request_history_entry(app: &AppHandle, id: &str) -> Result<Option<Value>, String> {
    let connection = open(app)?;
    let data = connection.query_row(
        "SELECT data FROM request_history WHERE id = ?1", [id], |row| row.get::<_, String>(0),
    ).optional().map_err(|error| error.to_string())?;
    data.map(|data| serde_json::from_str(&data).map_err(|error| error.to_string())).transpose()
}

fn insert_history(connection: &Connection, entry: &Value) -> Result<bool, String> {
    let id = entry["id"].as_str().ok_or("历史记录缺少 ID")?;
    let request_id = entry["requestId"].as_str().ok_or("历史记录缺少接口 ID")?;
    let created_at = entry["createdAt"].as_i64().ok_or("历史记录缺少时间")?;
    let data = serde_json::to_string(entry).map_err(|error| error.to_string())?;
    let inserted = connection.execute(
        "INSERT OR IGNORE INTO request_history(id, request_id, created_at, data)
         SELECT ?1, ?2, ?3, ?4 WHERE EXISTS(SELECT 1 FROM request_index WHERE id = ?2)",
        params![id, request_id, created_at, data],
    ).map_err(|error| error.to_string())?;
    connection.execute(
        "DELETE FROM request_history WHERE id IN (
           SELECT id FROM request_history WHERE request_id = ?1
           ORDER BY created_at DESC, id DESC LIMIT -1 OFFSET ?2
         )",
        params![request_id, REQUEST_HISTORY_LIMIT],
    ).map_err(|error| error.to_string())?;
    Ok(inserted > 0)
}

pub(crate) fn save_request_history(app: &AppHandle, entry: &Value) -> Result<bool, String> {
    crate::backup::ensure_no_pending_restore()?;
    let mut connection = open(app)?;
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let inserted = insert_history(&transaction, entry)?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(inserted)
}

pub(crate) fn clear_request_history(app: &AppHandle, request_id: &str) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    open(app)?.execute("DELETE FROM request_history WHERE request_id = ?1", [request_id])
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn delete_request_history_entry(app: &AppHandle, request_id: &str, id: &str) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    open(app)?.execute("DELETE FROM request_history WHERE request_id = ?1 AND id = ?2", params![request_id, id])
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn migrate_index(connection: &mut Connection) -> Result<(), String> {
    let version = connection
        .query_row(
            "SELECT value FROM metadata WHERE key = 'schema_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let Some(data) = connection
        .query_row("SELECT data FROM workspace_state WHERE id = 1", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .map_err(|error| error.to_string())?
    else {
        return Ok(());
    };
    let mut workspace: Value = serde_json::from_str(&data).map_err(|error| error.to_string())?;
    let embedded_requests = workspace["collections"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|collection| {
            collection["requests"].as_array().map_or(0, Vec::len)
                + collection["groups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|group| group["requests"].as_array().map_or(0, Vec::len))
                    .sum::<usize>()
        })
        .sum::<usize>();
    if embedded_requests == 0 {
        return Ok(());
    }
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    extract_all_requests(&transaction, &mut workspace)?;
    write_state(&transaction, &workspace)?;
    transaction.commit().map_err(|error| error.to_string())
}

pub(crate) fn load_workspace_index(app: &AppHandle) -> Result<Option<Value>, String> {
    let connection = open(app)?;
    let data = connection
        .query_row("SELECT data FROM workspace_state WHERE id = 1", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .map_err(|error| error.to_string())?;
    data.map(|content| serde_json::from_str(&content).map_err(|error| error.to_string()))
        .transpose()
}

pub(crate) fn load_container_requests(
    app: &AppHandle,
    container_id: &str,
) -> Result<Vec<Value>, String> {
    let connection = open(app)?;
    query_container_requests(&connection, container_id)
}

pub(crate) fn search_requests(
    app: &AppHandle,
    query: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let connection = open(app)?;
    let (sql, pattern) = if query.chars().count() >= 3 {
        (
            "SELECT i.id,i.container_id,i.name,i.method,i.url,i.pinned
             FROM request_search s JOIN request_index i ON i.id=s.id
             WHERE request_search MATCH ?1 ORDER BY i.name LIMIT ?2",
            format!("\"{}\"", query.replace('"', "\"\"")),
        )
    } else {
        (
            "SELECT id,container_id,name,method,url,pinned FROM request_index
             WHERE name LIKE ?1 OR url LIKE ?1 ORDER BY name LIMIT ?2",
            format!("%{query}%"),
        )
    };
    let mut statement = connection.prepare(sql).map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![pattern, limit as i64], row_to_search_result)
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub(crate) fn locate_request(app: &AppHandle, request_id: &str) -> Result<Option<Value>, String> {
    let connection = open(app)?;
    connection.query_row(
        "SELECT id, container_id, name, method, url, pinned FROM request_index WHERE id = ?1",
        [request_id], row_to_search_result,
    ).optional().map_err(|error| error.to_string())
}

pub(crate) fn get_request(app: &AppHandle, request_id: &str) -> Result<Option<Value>, String> {
    let connection = open(app)?;
    let data = connection
        .query_row(
            "SELECT data FROM request_details WHERE id = ?1",
            [request_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    data.map(|content| {
        let mut request: Value = serde_json::from_str(&content).map_err(|error| error.to_string())?;
        if let Some(object) = request.as_object_mut() {
            object.remove("archived");
        }
        Ok(request)
    }).transpose()
}

pub(crate) fn save_request(app: &AppHandle, request: &Value) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    let id = request["id"].as_str().ok_or("request id is required")?;
    let mut connection = open(app)?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let deleted = transaction
        .query_row("SELECT 1 FROM deleted_requests WHERE id=?1", [id], |_| {
            Ok(())
        })
        .optional()
        .map_err(|error| error.to_string())?
        .is_some();
    if deleted {
        return Err(format!("request has been deleted: {id}"));
    }
    transaction.execute(
        "INSERT INTO request_details(id, data) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET data = excluded.data",
        params![id, serde_json::to_string(request).map_err(|error| error.to_string())?],
    ).map_err(|error| error.to_string())?;
    transaction.execute(
        "UPDATE request_index SET name=?2, method=?3, url=?4, archived=0, pinned=?5 WHERE id=?1",
        params![id, text(request, "name"), text(request, "method"), text(request, "url"), bool_int(request, "pinned")],
    ).map_err(|error| error.to_string())?;
    transaction
        .execute("DELETE FROM request_search WHERE id=?1", [id])
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO request_search(id,name,url) VALUES(?1,?2,?3)",
            params![id, text(request, "name"), text(request, "url")],
        )
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())
}

pub(crate) fn delete_request(app: &AppHandle, request_id: &str) -> Result<Option<Value>, String> {
    crate::backup::ensure_no_pending_restore()?;
    let mut connection = open(app)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let located = transaction
        .query_row(
            "SELECT container_id, name FROM request_index WHERE id=?1",
            [request_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((container_id, request_name)) = located else {
        return Ok(None);
    };

    transaction
        .execute(
            "INSERT OR IGNORE INTO deleted_requests(id) VALUES(?1)",
            [request_id],
        )
        .map_err(|error| error.to_string())?;
    transaction
        .execute("DELETE FROM request_search WHERE id=?1", [request_id])
        .map_err(|error| error.to_string())?;
    transaction
        .execute("DELETE FROM request_index WHERE id=?1", [request_id])
        .map_err(|error| error.to_string())?;
    transaction
        .execute("DELETE FROM request_details WHERE id=?1", [request_id])
        .map_err(|error| error.to_string())?;
    transaction
        .execute("DELETE FROM request_history WHERE request_id=?1", [request_id])
        .map_err(|error| error.to_string())?;

    let data = transaction
        .query_row("SELECT data FROM workspace_state WHERE id=1", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|error| error.to_string())?;
    let mut workspace: Value = serde_json::from_str(&data).map_err(|error| error.to_string())?;
    if let Some(container) = find_container_mut(&mut workspace, &container_id) {
        let count: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM request_index WHERE container_id=?1",
                [&container_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        container["requestCount"] = Value::from(count);
        container["requests"] = json!([]);
        container["requestsLoaded"] = Value::Bool(false);
    }
    if workspace["selectedRequestId"].as_str() == Some(request_id) {
        let next_id = transaction
            .query_row(
                "SELECT id FROM request_index
                 ORDER BY CASE WHEN container_id=?1 THEN 0 ELSE 1 END,
                 pinned DESC, position LIMIT 1",
                [&container_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        workspace["selectedRequestId"] = Value::String(next_id);
    }
    write_state(&transaction, &workspace)?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(Some(json!({
        "deletedRequestId": request_id,
        "requestName": request_name,
        "containerId": container_id
    })))
}

pub(crate) fn save_workspace(app: &AppHandle, workspace: &Value) -> Result<(), String> {
    crate::backup::ensure_no_pending_restore()?;
    let mut connection = open(app)?;
    save_with_connection(&mut connection, workspace)
}

pub(crate) fn load_workspace_with_summaries(app: &AppHandle) -> Result<Option<Value>, String> {
    let Some(mut workspace) = load_workspace_index(app)? else {
        return Ok(None);
    };
    let connection = open(app)?;
    for_each_container_mut(&mut workspace, |container_id, container| {
        container["requests"] = Value::Array(query_container_requests(&connection, container_id)?);
        container["requestsLoaded"] = Value::Bool(true);
        Ok(())
    })?;
    Ok(Some(workspace))
}

pub(crate) fn inspect_artifact_import(
    app: &AppHandle,
    path: &str,
) -> Result<Option<Value>, String> {
    let content = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let payload: Value = serde_json::from_str(&content).map_err(|error| error.to_string())?;
    if payload["format"].as_str() != Some("reqly-collection") {
        return Ok(None);
    }
    let Some(profile_name) = payload
        .pointer("/data/preScriptProfile/name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
    else {
        return Ok(None);
    };
    let workspace = load_workspace_index(app)?.ok_or("工作区尚未初始化")?;
    let existing = workspace["preScriptProfiles"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|profile| profile["name"].as_str() == Some(profile_name));
    Ok(existing.map(|profile| json!({ "profileName": profile_name, "templateId": profile["id"] })))
}

pub(crate) fn import_artifact<F>(
    app: &AppHandle,
    path: &str,
    target_container_id: Option<&str>,
    pre_script_strategy: Option<&str>,
    mut progress: F,
) -> Result<Value, String>
where
    F: FnMut(u8, &str),
{
    crate::backup::ensure_no_pending_restore()?;
    progress(5, "正在读取导入文件");
    let content = fs::read_to_string(path).map_err(|error| error.to_string())?;
    progress(20, "正在解析 JSON");
    let payload: Value = serde_json::from_str(&content).map_err(|error| error.to_string())?;
    let format = payload["format"].as_str().ok_or("不支持的文件类型")?;
    let mut data = payload.get("data").cloned().ok_or("导入文件缺少 data")?;
    let total = artifact_request_count(format, &data).max(1);
    let mut processed = 0usize;
    let mut report = |processed: usize| {
        let percent = 25 + ((processed as f64 / total as f64) * 45.0).round() as u8;
        progress(percent.min(70), "正在生成接口副本");
    };

    let mut connection = open(app)?;
    let mut workspace = load_workspace_index(app)?.ok_or("工作区尚未初始化")?;
    if format == "reqly-collection" && pre_script_strategy == Some("reuse") {
        let profile_name = data
            .pointer("/preScriptProfile/name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if let Some(profile_name) = profile_name {
            let existing_id = workspace["preScriptProfiles"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|profile| profile["name"].as_str() == Some(profile_name))
                .and_then(|profile| profile["id"].as_str())
                .map(str::to_string);
            if let Some(existing_id) = existing_id {
                data["preScriptProfileId"] = Value::String(existing_id);
                data["preScriptBinding"] = Value::Null;
                data["preScriptProfile"] = Value::Null;
                data["preScript"] = Value::Null;
            }
        }
    }
    let selected_request_id = match format {
        "reqly-request" => {
            let target_id = target_container_id
                .map(str::to_string)
                .or_else(|| first_container_id(&workspace))
                .ok_or("请先创建一个分组")?;
            let mut request = regenerate_request(data, &mut processed, &mut report)?;
            request["name"] = Value::String(format!("{} 副本", text(&request, "name")));
            let selected_request_id = text(&request, "id");
            let existing = query_container_requests(&connection, &target_id)?;
            let target = find_container_mut(&mut workspace, &target_id).ok_or("目标分组不存在")?;
            target["requests"] = Value::Array(existing.into_iter().chain([request]).collect());
            target["requestsLoaded"] = Value::Bool(true);
            selected_request_id
        }
        "reqly-subgroup" => {
            let parent_id = target_container_id
                .and_then(|id| parent_collection_id(&workspace, id))
                .or_else(|| {
                    workspace["collections"]
                        .as_array()
                        .and_then(|items| items.first())
                        .and_then(|item| item["id"].as_str())
                        .map(str::to_string)
                })
                .ok_or("请先创建一个一级分组")?;
            let group = regenerate_subgroup(data, &mut processed, &mut report)?;
            let selected_request_id = first_request_id(&group).unwrap_or_default();
            let parent = workspace["collections"]
                .as_array_mut()
                .and_then(|items| {
                    items
                        .iter_mut()
                        .find(|item| item["id"].as_str() == Some(parent_id.as_str()))
                })
                .ok_or("目标一级分组不存在")?;
            parent["groups"]
                .as_array_mut()
                .ok_or("一级分组 groups 格式无效")?
                .push(group);
            selected_request_id
        }
        "reqly-collection" => {
            let collection = regenerate_collection(data, &mut processed, &mut report)?;
            let selected_request_id = first_request_id(&collection).unwrap_or_default();
            workspace["collections"]
                .as_array_mut()
                .ok_or("collections 格式无效")?
                .push(collection);
            selected_request_id
        }
        _ => return Err("不支持的文件类型，请选择 Reqly 分组或接口导出文件".into()),
    };

    progress(75, "正在写入 SQLite 数据库");
    save_with_connection(&mut connection, &workspace)?;
    progress(96, "正在刷新分组索引");
    let index = load_workspace_index(app)?.ok_or("无法读取导入后的工作区")?;
    progress(100, "导入完成");
    Ok(json!({ "workspace": index, "selectedRequestId": selected_request_id }))
}

fn artifact_request_count(format: &str, data: &Value) -> usize {
    match format {
        "reqly-request" => 1,
        "reqly-subgroup" => data["requests"].as_array().map_or(0, Vec::len),
        "reqly-collection" => {
            data["requests"].as_array().map_or(0, Vec::len)
                + data["groups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|group| group["requests"].as_array().map_or(0, Vec::len))
                    .sum::<usize>()
        }
        _ => 0,
    }
}

fn regenerate_request<F>(
    mut request: Value,
    processed: &mut usize,
    progress: &mut F,
) -> Result<Value, String>
where
    F: FnMut(usize),
{
    if !request.is_object() {
        return Err("接口数据格式无效".into());
    }
    request["id"] = Value::String(Uuid::new_v4().to_string());
    for field in ["params", "headers", "formBody", "formData"] {
        if let Some(items) = request[field].as_array_mut() {
            for item in items {
                item["id"] = Value::String(Uuid::new_v4().to_string());
            }
        }
    }
    *processed += 1;
    if (*processed).is_multiple_of(250) {
        progress(*processed);
    }
    Ok(request)
}

fn regenerate_subgroup<F>(
    mut group: Value,
    processed: &mut usize,
    progress: &mut F,
) -> Result<Value, String>
where
    F: FnMut(usize),
{
    if !group.is_object() {
        return Err("二级分组数据格式无效".into());
    }
    group["id"] = Value::String(Uuid::new_v4().to_string());
    group["name"] = Value::String(format!("{} 副本", text(&group, "name")));
    group["expanded"] = Value::Bool(false);
    let requests = group["requests"].as_array().cloned().unwrap_or_default();
    let mut regenerated = Vec::with_capacity(requests.len());
    for request in requests {
        regenerated.push(regenerate_request(request, processed, progress)?);
    }
    group["requestCount"] = Value::from(regenerated.len());
    group["requestsLoaded"] = Value::Bool(true);
    group["requests"] = Value::Array(regenerated);
    Ok(group)
}

fn regenerate_collection<F>(
    mut collection: Value,
    processed: &mut usize,
    progress: &mut F,
) -> Result<Value, String>
where
    F: FnMut(usize),
{
    if !collection.is_object() {
        return Err("分组数据格式无效".into());
    }
    collection["id"] = Value::String(Uuid::new_v4().to_string());
    collection["name"] = Value::String(format!("{} 副本", text(&collection, "name")));
    collection["expanded"] = Value::Bool(true);
    let requests = collection["requests"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut regenerated = Vec::with_capacity(requests.len());
    for request in requests {
        regenerated.push(regenerate_request(request, processed, progress)?);
    }
    collection["requestCount"] = Value::from(regenerated.len());
    collection["requestsLoaded"] = Value::Bool(true);
    collection["requests"] = Value::Array(regenerated);
    let groups = collection["groups"].as_array().cloned().unwrap_or_default();
    let mut regenerated_groups = Vec::with_capacity(groups.len());
    for group in groups {
        regenerated_groups.push(regenerate_subgroup(group, processed, progress)?);
    }
    collection["groups"] = Value::Array(regenerated_groups);
    Ok(collection)
}

fn find_container_mut<'a>(workspace: &'a mut Value, container_id: &str) -> Option<&'a mut Value> {
    for collection in workspace["collections"].as_array_mut()? {
        if collection["id"].as_str() == Some(container_id) {
            return Some(collection);
        }
        if let Some(group) = collection["groups"]
            .as_array_mut()?
            .iter_mut()
            .find(|group| group["id"].as_str() == Some(container_id))
        {
            return Some(group);
        }
    }
    None
}

fn parent_collection_id(workspace: &Value, container_id: &str) -> Option<String> {
    workspace["collections"]
        .as_array()?
        .iter()
        .find(|collection| {
            collection["id"].as_str() == Some(container_id)
                || collection["groups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|group| group["id"].as_str() == Some(container_id))
        })
        .and_then(|collection| collection["id"].as_str())
        .map(str::to_string)
}

fn first_container_id(workspace: &Value) -> Option<String> {
    workspace["collections"]
        .as_array()?
        .first()
        .and_then(|collection| collection["id"].as_str())
        .map(str::to_string)
}

fn first_request_id(container: &Value) -> Option<String> {
    container["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(
            container["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|group| group["requests"].as_array().into_iter().flatten()),
        )
        .find_map(|request| request["id"].as_str().map(str::to_string))
}

fn save_with_connection(connection: &mut Connection, workspace: &Value) -> Result<(), String> {
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    write_workspace(&transaction, workspace)?;
    transaction.commit().map_err(|error| error.to_string())
}

pub(crate) fn write_workspace(transaction: &Transaction, workspace: &Value) -> Result<(), String> {
    let mut index = workspace.clone();
    let mut valid_containers = HashSet::new();
    for_each_container_mut(&mut index, |container_id, container| {
        valid_containers.insert(container_id.to_string());
        let loaded = container["requestsLoaded"].as_bool().unwrap_or_else(|| {
            container["requests"]
                .as_array()
                .is_some_and(|requests| !requests.is_empty())
        });
        if loaded {
            sync_container(
                &transaction,
                container_id,
                container["requests"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            )?;
        }
        let count: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM request_index WHERE container_id=?1",
                [container_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        container["requestCount"] = Value::from(count);
        container["requests"] = json!([]);
        container["requestsLoaded"] = Value::Bool(false);
        Ok(())
    })?;
    let mut statement = transaction
        .prepare("SELECT DISTINCT container_id FROM request_index")
        .map_err(|error| error.to_string())?;
    let containers = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);
    for container_id in containers {
        if !valid_containers.contains(&container_id) {
            transaction.execute(
                "DELETE FROM request_search WHERE id IN (SELECT id FROM request_index WHERE container_id=?1)",
                [&container_id],
            ).map_err(|error| error.to_string())?;
            transaction
                .execute(
                    "DELETE FROM request_index WHERE container_id=?1",
                    [&container_id],
                )
                .map_err(|error| error.to_string())?;
        }
    }
    transaction
        .execute(
            "DELETE FROM request_details WHERE id NOT IN (SELECT id FROM request_index)",
            [],
        )
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "DELETE FROM request_search WHERE id NOT IN (SELECT id FROM request_index)",
            [],
        )
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "DELETE FROM request_history WHERE request_id NOT IN (SELECT id FROM request_index)",
            [],
        )
        .map_err(|error| error.to_string())?;
    let selected_id = index["selectedRequestId"].as_str().unwrap_or_default();
    let selected_exists = !selected_id.is_empty()
        && transaction
            .query_row(
                "SELECT 1 FROM request_index WHERE id=?1",
                [selected_id],
                |_| Ok(()),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .is_some();
    if !selected_id.is_empty() && !selected_exists {
        let next_id = transaction
            .query_row(
                "SELECT id FROM request_index ORDER BY container_id, pinned DESC, position LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        index["selectedRequestId"] = Value::String(next_id);
    }
    write_state(transaction, &index)
}

fn extract_all_requests(transaction: &Transaction, workspace: &mut Value) -> Result<(), String> {
    for_each_container_mut(workspace, |container_id, container| {
        let requests = container["requests"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        sync_container(transaction, container_id, requests)?;
        let count: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM request_index WHERE container_id=?1",
                [container_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        container["requestCount"] = Value::from(count);
        container["requests"] = json!([]);
        container["requestsLoaded"] = Value::Bool(false);
        Ok(())
    })
}

fn sync_container(
    transaction: &Transaction,
    container_id: &str,
    requests: Vec<Value>,
) -> Result<(), String> {
    transaction
        .execute(
            "DELETE FROM request_search WHERE id IN (SELECT id FROM request_index WHERE container_id=?1)",
            [container_id],
        )
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "DELETE FROM request_index WHERE container_id=?1",
            [container_id],
        )
        .map_err(|error| error.to_string())?;
    for (position, request) in requests.into_iter().enumerate() {
        let id = request["id"].as_str().ok_or("request id is required")?;
        let deleted = transaction
            .query_row("SELECT 1 FROM deleted_requests WHERE id=?1", [id], |_| {
                Ok(())
            })
            .optional()
            .map_err(|error| error.to_string())?
            .is_some();
        if deleted {
            continue;
        }
        transaction.execute(
            "INSERT INTO request_index(id, container_id, position, name, method, url, archived, pinned)
             VALUES(?1,?2,?3,?4,?5,?6,0,?7)
             ON CONFLICT(id) DO UPDATE SET container_id=excluded.container_id, position=excluded.position,
             name=excluded.name, method=excluded.method, url=excluded.url, archived=excluded.archived, pinned=excluded.pinned",
            params![id, container_id, position as i64, text(&request, "name"), text(&request, "method"), text(&request, "url"), bool_int(&request, "pinned")],
        ).map_err(|error| error.to_string())?;
        transaction
            .execute(
                "INSERT INTO request_search(id,name,url) VALUES(?1,?2,?3)",
                params![id, text(&request, "name"), text(&request, "url")],
            )
            .map_err(|error| error.to_string())?;
        if request.get("params").is_some() || request.get("bodyType").is_some() {
            transaction.execute(
                "INSERT INTO request_details(id, data) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
                params![id, serde_json::to_string(&request).map_err(|error| error.to_string())?],
            ).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn query_container_requests(
    connection: &Connection,
    container_id: &str,
) -> Result<Vec<Value>, String> {
    let mut statement = connection
        .prepare(
            "SELECT id, name, method, url, pinned FROM request_index
         WHERE container_id=?1 ORDER BY pinned DESC, position",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([container_id], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?, "name": row.get::<_, String>(1)?,
                "method": row.get::<_, String>(2)?, "url": row.get::<_, String>(3)?,
                "pinned": row.get::<_, i64>(4)? != 0
            }))
        })
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

fn row_to_search_result(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(0)?, "containerId": row.get::<_, String>(1)?,
        "name": row.get::<_, String>(2)?, "method": row.get::<_, String>(3)?,
        "url": row.get::<_, String>(4)?, "pinned": row.get::<_, i64>(5)? != 0
    }))
}

fn write_state(transaction: &Transaction, workspace: &Value) -> Result<(), String> {
    transaction.execute(
        "INSERT INTO workspace_state(id,data) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
        [serde_json::to_string(workspace).map_err(|error| error.to_string())?],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

fn for_each_container_mut<F>(workspace: &mut Value, mut visitor: F) -> Result<(), String>
where
    F: FnMut(&str, &mut Value) -> Result<(), String>,
{
    for collection in workspace["collections"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let collection_id = collection["id"]
            .as_str()
            .ok_or("collection id is required")?
            .to_string();
        visitor(&collection_id, collection)?;
        for group in collection["groups"].as_array_mut().into_iter().flatten() {
            let group_id = group["id"]
                .as_str()
                .ok_or("group id is required")?
                .to_string();
            visitor(&group_id, group)?;
        }
    }
    Ok(())
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}
fn bool_int(value: &Value, key: &str) -> i64 {
    i64::from(value[key].as_bool().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_round_trips_debug_proxy_settings() {
        let original = tempfile::tempdir().unwrap();
        let mut connection = open_database(&original.path().join("reqly.db")).unwrap();
        save_with_connection(&mut connection, &json!({"collections": []})).unwrap();
        let profile = json!({"id": "profile-1", "name": "本地", "port": 8888, "rules": [
            {"source": "https://api.example.test", "target": "http://127.0.0.1:3000"}
        ]});
        write_debug_proxy_profiles(&connection, std::slice::from_ref(&profile)).unwrap();
        assert_eq!(query_debug_proxy_port(&connection, std::slice::from_ref(&profile)).unwrap(), 8888);
        write_debug_proxy_port(&connection, 9988).unwrap();
        let snapshot = read_snapshot_from(&mut connection).unwrap();

        let restored = tempfile::tempdir().unwrap();
        write_snapshot(restored.path(), &snapshot).unwrap();
        let connection = open_database(&restored.path().join("reqly.db")).unwrap();
        let profiles = query_debug_proxy_profiles(&connection).unwrap();
        assert_eq!(profiles, vec![profile]);
        assert_eq!(query_debug_proxy_port(&connection, &profiles).unwrap(), 9988);
    }

    #[test]
    fn migrates_embedded_requests_to_lazy_index() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(
            "CREATE TABLE request_details(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE deleted_requests(id TEXT PRIMARY KEY);
             CREATE TABLE request_index(id TEXT PRIMARY KEY, container_id TEXT NOT NULL, position INTEGER NOT NULL,
             name TEXT NOT NULL, method TEXT NOT NULL, url TEXT NOT NULL, archived INTEGER NOT NULL, pinned INTEGER NOT NULL);
             CREATE VIRTUAL TABLE request_search USING fts5(id UNINDEXED, name, url, tokenize='trigram');"
        ).unwrap();
        let mut workspace = json!({
            "collections": [{
                "id": "collection-1", "name": "API", "groups": [],
                "requests": [{
                    "id": "request-1", "name": "Login", "method": "POST", "url": "https://example.com/login",
                    "archived": true, "pinned": false, "params": [], "headers": [], "bodyType": "json", "body": "{}"
                }]
            }]
        });
        let transaction = connection.transaction().unwrap();
        extract_all_requests(&transaction, &mut workspace).unwrap();
        transaction.commit().unwrap();

        assert_eq!(workspace["collections"][0]["requestCount"], 1);
        assert_eq!(workspace["collections"][0]["requests"], json!([]));
        assert_eq!(workspace["collections"][0]["requestsLoaded"], false);
        let indexed: i64 = connection
            .query_row("SELECT COUNT(*) FROM request_index", [], |row| row.get(0))
            .unwrap();
        let detailed: i64 = connection
            .query_row("SELECT COUNT(*) FROM request_details", [], |row| row.get(0))
            .unwrap();
        assert_eq!(indexed, 1);
        assert_eq!(detailed, 1);
        let requests = query_container_requests(&connection, "collection-1").unwrap();
        assert_eq!(requests[0]["id"], "request-1");
        assert!(requests[0].get("archived").is_none());
    }

    #[test]
    fn imported_groups_keep_request_counts() {
        let source = json!({
            "id": "old-collection", "name": "Performance", "requests": [],
            "groups": [{
                "id": "old-group", "name": "Group", "requests": [
                    { "id": "old-1", "name": "One", "method": "GET", "url": "https://example.com/1", "params": [] },
                    { "id": "old-2", "name": "Two", "method": "GET", "url": "https://example.com/2", "params": [] }
                ]
            }]
        });
        let mut processed = 0;
        let imported = regenerate_collection(source, &mut processed, &mut |_| {}).unwrap();
        assert_eq!(processed, 2);
        assert_eq!(imported["groups"][0]["requestCount"], 2);
        assert_eq!(imported["groups"][0]["requestsLoaded"], true);
        assert_eq!(
            imported["groups"][0]["requests"].as_array().unwrap().len(),
            2
        );
        assert_ne!(imported["groups"][0]["requests"][0]["id"], "old-1");
    }
}
