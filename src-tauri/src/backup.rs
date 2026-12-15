use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use ring::{
    aead, digest, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::AppHandle;
use tempfile::NamedTempFile;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::storage::{self, WorkspaceSnapshot};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ATTACHMENT_BYTES: u64 = 128 * 1024 * 1024;
const LOCAL_MAGIC: &[u8] = b"REQLY-BACKUP-1\n";
const ENCRYPTED_MAGIC: &[u8] = b"REQLY-ENCRYPTED-1\n";
const KDF_ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
static OPERATIONS: Mutex<()> = Mutex::new(());
static RESTORE_PENDING: AtomicBool = AtomicBool::new(false);
pub(crate) static COOKIE_ACCESS: RwLock<()> = RwLock::new(());

pub(crate) fn ensure_no_pending_restore() -> Result<(), String> {
    if RESTORE_PENDING.load(Ordering::Acquire) {
        return Err("工作区恢复已准备就绪，请先重启 Reqly".into());
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    id: String,
    created_at: u64,
    app_version: String,
    collections: usize,
    requests: usize,
    missing_attachments: Vec<String>,
    rollback: bool,
}

#[derive(Serialize, Deserialize)]
struct Blob {
    name: String,
    #[serde(with = "base64_bytes")]
    bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Backup {
    version: u32,
    summary: Summary,
    data: WorkspaceSnapshot,
    session: Value,
    cookies: Vec<Blob>,
    attachments: Vec<Blob>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub(crate) enum BackupAction {
    List,
    Delete {
        id: String,
    },
    Create {
        session: Value,
    },
    Export {
        path: PathBuf,
        password: String,
        session: Value,
    },
    Inspect {
        id: Option<String>,
        path: Option<PathBuf>,
        password: Option<String>,
    },
    Restore {
        id: Option<String>,
        path: Option<PathBuf>,
        password: Option<String>,
        fingerprint: String,
        session: Value,
    },
}

#[tauri::command]
pub(crate) async fn workspace_backup(
    app: AppHandle,
    manager: tauri::State<'_, crate::mcp::McpManager>,
    operation: BackupAction,
) -> Result<Value, String> {
    let _mutation_guard = if matches!(
        &operation,
        BackupAction::Create { .. } | BackupAction::Export { .. } | BackupAction::Restore { .. }
    ) {
        Some(manager.lock_workspace_for_backup()?)
    } else {
        None
    };
    tauri::async_runtime::spawn_blocking(move || run(&app, operation))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) fn take_restored_session(app: AppHandle) -> Result<Option<Value>, String> {
    let path = storage::active_data_dir(&app)?.join("restored-session.json");
    let bytes = match read_limited(&path, MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let session = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    fs::remove_file(path).map_err(|error| error.to_string())?;
    Ok(Some(session))
}

fn run(app: &AppHandle, operation: BackupAction) -> Result<Value, String> {
    let _guard = OPERATIONS.try_lock().map_err(|_| "已有备份操作正在进行")?;
    ensure_no_pending_restore()?;
    let root = storage::app_data_dir(app)?;
    let snapshots = root.join("snapshots");
    fs::create_dir_all(&snapshots).map_err(|error| error.to_string())?;
    match operation {
        BackupAction::List => list_snapshots(&snapshots),
        BackupAction::Delete { id } => {
            delete_local_snapshot(&snapshots, &id)?;
            Ok(Value::Null)
        }
        BackupAction::Create { session } => {
            let _cookies = lock_cookies_for_backup()?;
            let backup = capture(app, session, false)?;
            save_local(&snapshots, &backup)?;
            preview(&backup)
        }
        BackupAction::Export {
            path,
            password,
            session,
        } => {
            let password = Zeroizing::new(password);
            if password.chars().count() < 8 {
                return Err("备份密码至少需要 8 个字符".into());
            }
            if !path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("reqly-backup"))
            {
                return Err("请使用 .reqly-backup 文件扩展名".into());
            }
            let _cookies = lock_cookies_for_backup()?;
            let backup = capture(app, session, false)?;
            atomic_write(&path, &encode(&backup, Some(&password))?, true)?;
            preview(&backup)
        }
        BackupAction::Inspect { id, path, password } => {
            let password = password.map(Zeroizing::new);
            let (backup, fingerprint) = load_source(
                &snapshots,
                id,
                path,
                password.as_deref().map(String::as_str),
            )?;
            let mut result = preview(&backup)?;
            result["fingerprint"] = json!(fingerprint);
            Ok(result)
        }
        BackupAction::Restore {
            id,
            path,
            password,
            fingerprint,
            session,
        } => {
            let password = password.map(Zeroizing::new);
            let (mut backup, actual_fingerprint) = load_source(
                &snapshots,
                id,
                path,
                password.as_deref().map(String::as_str),
            )?;
            if fingerprint != actual_fingerprint {
                return Err("备份文件已变更，请重新预览".into());
            }
            let _cookies = lock_cookies_for_backup()?;
            let rollback = capture(app, session, true)
                .map_err(|error| format!("无法创建恢复前备份，已取消恢复。{error}"))?;
            install_with_rollback(&root, &snapshots, &mut backup, &rollback)?;
            RESTORE_PENDING.store(true, Ordering::Release);
            Ok(json!({ "rollbackId": rollback.summary.id }))
        }
    }
}

fn list_snapshots(snapshots: &Path) -> Result<Value, String> {
    let mut items = Vec::<Summary>::new();
    for entry in fs::read_dir(snapshots)
        .map_err(|error| error.to_string())?
        .flatten()
    {
        let id = entry.file_name();
        if !id.to_str().is_some_and(|id| Uuid::parse_str(id).is_ok()) {
            continue;
        }
        if let Ok(bytes) = read_limited(&entry.path().join("summary.json"), MAX_BYTES)
            && let Ok(summary) = serde_json::from_slice(&bytes)
        {
            items.push(summary);
        }
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
    serde_json::to_value(items).map_err(|error| error.to_string())
}

fn lock_cookies_for_backup() -> Result<std::sync::RwLockWriteGuard<'static, ()>, String> {
    COOKIE_ACCESS
        .try_write()
        .map_err(|_| "请等待正在执行的请求结束后再备份".into())
}

fn capture(app: &AppHandle, session: Value, rollback: bool) -> Result<Backup, String> {
    let active = storage::active_data_dir(app)?;
    let mut remaining = MAX_ATTACHMENT_BYTES;
    let mut cookies = Vec::new();
    let cookie_path = active.join("cookies");
    if cookie_path.exists() {
        for entry in fs::read_dir(cookie_path).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if cookie_name_valid(&name)
                && entry
                    .file_type()
                    .map_err(|error| error.to_string())?
                    .is_file()
            {
                let bytes = read_limited(&entry.path(), remaining)
                    .map_err(|error| format!("读取 Cookie 备份失败：{error}"))?;
                remaining -= bytes.len() as u64;
                cookies.push(Blob { name, bytes });
            }
        }
    }
    let mut data = storage::read_snapshot(app)?;
    let mut paths = BTreeSet::new();
    let (collections, requests) = visit_requests(&mut data.workspace, |request| {
        visit_attachment_paths(request, |path| {
            paths.insert(path.clone());
        });
        Ok(())
    })?;
    let mut attachments = Vec::new();
    let mut missing_attachments = Vec::new();
    for name in paths {
        let path = Path::new(&name);
        if !path.is_absolute() || !path.is_file() {
            missing_attachments.push(name);
            continue;
        }
        match read_limited(path, remaining) {
            Ok(bytes) => {
                remaining -= bytes.len() as u64;
                attachments.push(Blob { name, bytes });
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                return Err("附件和 Cookie 总大小超过 128 MiB".into());
            }
            Err(_) => missing_attachments.push(name),
        }
    }
    Ok(Backup {
        version: VERSION,
        summary: Summary {
            id: Uuid::new_v4().to_string(),
            created_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|error| error.to_string())?
                .as_millis() as u64,
            app_version: env!("CARGO_PKG_VERSION").into(),
            collections,
            requests,
            missing_attachments,
            rollback,
        },
        data,
        session,
        cookies,
        attachments,
    })
}

fn preview(backup: &Backup) -> Result<Value, String> {
    let mut result = serde_json::to_value(&backup.summary).map_err(|error| error.to_string())?;
    result["proxyEnabled"] = json!(
        backup
            .data
            .workspace
            .pointer("/proxy/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    );
    result["mcpEnabled"] = json!(
        backup
            .data
            .workspace
            .pointer("/mcp/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    );
    result["mcpPort"] = json!(
        backup
            .data
            .workspace
            .pointer("/mcp/port")
            .and_then(Value::as_u64)
            .unwrap_or(3765)
    );
    result["attachmentCount"] = json!(backup.attachments.len());
    Ok(result)
}

fn save_local(snapshots: &Path, backup: &Backup) -> Result<(), String> {
    let stage = tempfile::tempdir_in(snapshots).map_err(|error| error.to_string())?;
    atomic_write(
        &stage.path().join("backup.bin"),
        &encode(backup, None)?,
        false,
    )?;
    let summary = serde_json::to_vec(&backup.summary).map_err(|error| error.to_string())?;
    atomic_write(&stage.path().join("summary.json"), &summary, false)?;
    fs::rename(stage.path(), snapshots.join(&backup.summary.id)).map_err(|error| error.to_string())
}

fn delete_local_snapshot(snapshots: &Path, id: &str) -> Result<(), String> {
    let id = Uuid::parse_str(id).map_err(|_| "无效的本地快照标识")?;
    let path = snapshots.join(id.to_string());
    let metadata = fs::symlink_metadata(&path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "找不到本地快照".into()
        } else {
            format!("无法读取本地快照：{error}")
        }
    })?;
    if !metadata.file_type().is_dir() {
        return Err("无效的本地快照目录".into());
    }
    // Move it out of the visible list before removing its files.
    let trash = tempfile::tempdir_in(snapshots).map_err(|error| error.to_string())?;
    fs::rename(path, trash.path().join("snapshot")).map_err(|error| error.to_string())?;
    trash
        .close()
        .map_err(|error| format!("清理快照文件失败：{error}"))
}

fn load_source(
    snapshots: &Path,
    id: Option<String>,
    path: Option<PathBuf>,
    password: Option<&str>,
) -> Result<(Backup, String), String> {
    let (path, password) = match (id, path, password) {
        (Some(id), None, None) => {
            let id = Uuid::parse_str(&id).map_err(|_| "无效的本地快照标识")?;
            (snapshots.join(id.to_string()).join("backup.bin"), None)
        }
        (None, Some(path), Some(password)) => (path, Some(password)),
        _ => return Err("请选择本地快照或输入迁移包密码".into()),
    };
    let bytes = read_limited(&path, MAX_BYTES).map_err(|error| error.to_string())?;
    let fingerprint = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        digest::digest(&digest::SHA256, &bytes),
    );
    let mut backup = decode(bytes, password)?;
    validate(&mut backup)?;
    Ok((backup, fingerprint))
}

fn validate(backup: &mut Backup) -> Result<(), String> {
    if backup.version != VERSION
        || !(1..=storage::SCHEMA_VERSION).contains(&backup.data.schema_version)
    {
        return Err("此备份版本不受支持".into());
    }
    let workspace = &backup.data.workspace;
    if !workspace["proxy"].is_object() || !workspace["environments"].is_array() {
        return Err("备份工作区格式无效".into());
    }
    let mut ids = BTreeSet::new();
    let (collections, requests) = visit_requests(&mut backup.data.workspace, |request| {
        let id = request["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("接口缺少标识")?;
        if !ids.insert(id.to_owned()) {
            return Err("备份中存在重复接口标识".into());
        }
        if !request["name"].is_string()
            || !request["method"].is_string()
            || !request["url"].is_string()
        {
            return Err("备份接口格式无效".into());
        }
        Ok(())
    })?;
    let deleted: BTreeSet<_> = backup.data.deleted_requests.iter().collect();
    if deleted.len() != backup.data.deleted_requests.len()
        || deleted.iter().any(|id| ids.contains(*id))
    {
        return Err("备份的接口索引与删除记录不一致".into());
    }
    let mut cookie_names = BTreeSet::new();
    for cookie in &backup.cookies {
        if !cookie_name_valid(&cookie.name) || !cookie_names.insert(&cookie.name) {
            return Err("备份的 Cookie 文件名无效".into());
        }
    }
    let mut attachment_names = BTreeSet::new();
    let total = backup
        .attachments
        .iter()
        .chain(&backup.cookies)
        .map(|blob| blob.bytes.len() as u64)
        .sum::<u64>();
    if total > MAX_ATTACHMENT_BYTES
        || backup
            .attachments
            .iter()
            .any(|blob| !attachment_names.insert(&blob.name))
    {
        return Err("备份的附件无效或超过大小限制".into());
    }
    backup.summary.collections = collections;
    backup.summary.requests = requests;
    Ok(())
}

fn install_with_rollback(
    root: &Path,
    snapshots: &Path,
    backup: &mut Backup,
    rollback: &Backup,
) -> Result<(), String> {
    save_local(snapshots, rollback)
        .map_err(|error| format!("无法保存恢复前备份，已取消恢复。{error}"))?;
    install(root, backup)
}

fn install(root: &Path, backup: &mut Backup) -> Result<(), String> {
    let workspaces = root.join("workspaces");
    fs::create_dir_all(&workspaces).map_err(|error| error.to_string())?;
    let id = Uuid::new_v4().to_string();
    let target = workspaces.join(&id);
    let stage = tempfile::tempdir_in(&workspaces).map_err(|error| error.to_string())?;
    let cookies = stage.path().join("cookies");
    let attachments = stage.path().join("attachments");
    fs::create_dir(&cookies)
        .and_then(|_| fs::create_dir(&attachments))
        .map_err(|error| error.to_string())?;
    for cookie in &backup.cookies {
        atomic_write(&cookies.join(&cookie.name), &cookie.bytes, false)?;
    }
    let mut paths = BTreeMap::new();
    for blob in &backup.attachments {
        let name = attachment_name(&blob.name);
        atomic_write(&attachments.join(&name), &blob.bytes, false)?;
        let path = target.join("attachments").join(name);
        paths.insert(blob.name.as_str(), path.to_string_lossy().into_owned());
    }
    let open_ids: BTreeSet<_> = backup.session["openRequestIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(50)
        .map(str::to_owned)
        .collect();
    let mut request_ids = Vec::new();
    let mut open_tabs = Vec::new();
    visit_requests(&mut backup.data.workspace, |request| {
        request_ids.push(request["id"].clone());
        if request["id"]
            .as_str()
            .is_some_and(|id| open_ids.contains(id))
        {
            open_tabs.push(json!({
                "id": request["id"], "name": request["name"], "method": request["method"]
            }));
        }
        visit_attachment_paths(request, |path| {
            if let Some(replacement) = paths.get(path.as_str()) {
                *path = replacement.clone();
            }
        });
        Ok(())
    })?;
    storage::write_snapshot(stage.path(), &backup.data)?;
    if let Some(session) = backup.session.as_object_mut() {
        session.insert("requestIds".into(), Value::Array(request_ids));
        session.insert("openTabs".into(), Value::Array(open_tabs));
    }
    let session = serde_json::to_vec(&backup.session).map_err(|error| error.to_string())?;
    atomic_write(&stage.path().join("restored-session.json"), &session, false)?;
    fs::rename(stage.path(), &target).map_err(|error| error.to_string())?;
    atomic_write(&root.join("active-workspace"), id.as_bytes(), true)
}

fn attachment_name(path: &str) -> String {
    let leaf = path.rsplit(['\\', '/']).next().unwrap_or_default();
    let safe_leaf: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    format!("{}-{}", Uuid::new_v4(), safe_leaf.trim_end_matches('.'))
}

fn cookie_name_valid(name: &str) -> bool {
    name.strip_suffix(".txt").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

fn visit_requests(
    workspace: &mut Value,
    mut visit: impl FnMut(&mut Value) -> Result<(), String>,
) -> Result<(usize, usize), String> {
    let collections = workspace["collections"]
        .as_array_mut()
        .ok_or("备份集合列表无效")?;
    let mut count = 0;
    let mut container_ids = BTreeSet::new();
    let mut visit_container = |group: &mut Value| -> Result<(), String> {
        let id = group["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("集合或分组缺少标识")?;
        if !container_ids.insert(id.to_owned()) {
            return Err("备份中存在重复的集合或分组标识".into());
        }
        let requests = group["requests"]
            .as_array_mut()
            .ok_or("备份的接口列表无效")?;
        count += requests.len();
        for request in requests {
            visit(request)?;
        }
        group["requestsLoaded"] = Value::Bool(true);
        Ok(())
    };
    for collection in collections.iter_mut() {
        visit_container(collection)?;
        let groups = collection["groups"]
            .as_array_mut()
            .ok_or("备份分组列表无效")?;
        for group in groups {
            visit_container(group)?;
        }
    }
    Ok((collections.len(), count))
}

fn visit_attachment_paths(request: &mut Value, mut visit: impl FnMut(&mut String)) {
    fn apply(value: Option<&mut Value>, visit: &mut impl FnMut(&mut String)) {
        if let Some(Value::String(path)) = value
            && !path.trim().is_empty()
        {
            visit(path);
        }
    }
    if request["bodyType"].as_str() == Some("binary") {
        apply(request.get_mut("body"), &mut visit);
    }
    apply(request.pointer_mut("/bodies/binary"), &mut visit);
    if let Some(values) = request
        .pointer_mut("/bodyEnvironmentValues/binary")
        .and_then(Value::as_object_mut)
    {
        for value in values.values_mut() {
            apply(Some(value), &mut visit);
        }
    }
    if let Some(fields) = request.get_mut("formData").and_then(Value::as_array_mut) {
        for field in fields.iter_mut().filter(|field| field["type"] == "file") {
            apply(field.get_mut("value"), &mut visit);
            if let Some(values) = field
                .get_mut("environmentValues")
                .and_then(Value::as_object_mut)
            {
                for value in values.values_mut() {
                    apply(Some(value), &mut visit);
                }
            }
        }
    }
}

fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "文件超过备份大小限制",
        ));
    }
    Ok(bytes)
}

fn atomic_write(path: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    let directory = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    }
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn derive_key(password: &str, salt: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0; 32]);
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        KDF_ROUNDS,
        salt,
        password.as_bytes(),
        key.as_mut(),
    );
    key
}

fn encryption_key(password: &str, salt: &[u8]) -> Result<aead::LessSafeKey, String> {
    let key = derive_key(password, salt);
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, key.as_ref())
        .map_err(|_| "无法初始化备份加密")?;
    Ok(aead::LessSafeKey::new(key))
}

fn encode(backup: &Backup, password: Option<&str>) -> Result<Vec<u8>, String> {
    let plain = serde_json::to_vec(backup).map_err(|error| error.to_string())?;
    if plain.len() as u64 > MAX_BYTES {
        return Err("完整工作区备份超过 256 MiB".into());
    }
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(&plain).map_err(|error| error.to_string())?;
    let mut data = gzip.finish().map_err(|error| error.to_string())?;
    let mut output = Vec::new();
    if let Some(password) = password {
        let rng = SystemRandom::new();
        let mut salt = [0; 16];
        let mut nonce = [0; 12];
        rng.fill(&mut salt)
            .and_then(|_| rng.fill(&mut nonce))
            .map_err(|_| "无法生成备份密钥参数")?;
        output.extend_from_slice(ENCRYPTED_MAGIC);
        output.extend_from_slice(&salt);
        output.extend_from_slice(&nonce);
        encryption_key(password, &salt)?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(&output),
                &mut data,
            )
            .map_err(|_| "备份加密失败")?;
    } else {
        output.extend_from_slice(LOCAL_MAGIC);
        output.extend_from_slice(digest::digest(&digest::SHA256, &data).as_ref());
    }
    output.extend(data);
    if output.len() as u64 > MAX_BYTES {
        return Err("完整工作区备份超过 256 MiB".into());
    }
    Ok(output)
}

fn decode(mut bytes: Vec<u8>, password: Option<&str>) -> Result<Backup, String> {
    let compressed = if let Some(password) = password {
        let offset = ENCRYPTED_MAGIC.len();
        if !bytes.starts_with(ENCRYPTED_MAGIC) || bytes.len() < offset + 28 {
            return Err("文件不是受支持的加密迁移包".into());
        }
        let (header, data) = bytes.split_at_mut(offset + 28);
        let (salt, nonce) = header[offset..].split_at(16);
        let key = encryption_key(password, salt)?;
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| "迁移包格式无效")?;
        key.open_in_place(nonce, aead::Aad::from(&*header), data)
            .map_err(|_| "密码错误或迁移包已损坏")?
    } else {
        let offset = LOCAL_MAGIC.len();
        if !bytes.starts_with(LOCAL_MAGIC) || bytes.len() < offset + 32 {
            return Err("本地快照格式无效".into());
        }
        let (hash, data) = bytes[offset..].split_at_mut(32);
        if hash != digest::digest(&digest::SHA256, data).as_ref() {
            return Err("本地快照校验失败".into());
        }
        data
    };
    let mut json_bytes = Vec::new();
    GzDecoder::new(&*compressed)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut json_bytes)
        .map_err(|error| format!("解压备份失败：{error}"))?;
    if json_bytes.len() as u64 > MAX_BYTES {
        return Err("解压后备份超过 256 MiB".into());
    }
    serde_json::from_slice(&json_bytes).map_err(|error| format!("读取备份失败：{error}"))
}

mod base64_bytes {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let input = String::deserialize(deserializer)?;
        STANDARD.decode(input).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_removes_only_the_selected_local_snapshot() {
        let snapshots = tempfile::tempdir().unwrap();
        let selected = fixture();
        let other = fixture();
        save_local(snapshots.path(), &selected).unwrap();
        save_local(snapshots.path(), &other).unwrap();
        assert!(delete_local_snapshot(snapshots.path(), "../workspaces").is_err());
        delete_local_snapshot(snapshots.path(), &selected.summary.id).unwrap();
        assert!(!snapshots.path().join(&selected.summary.id).exists());
        assert!(
            snapshots
                .path()
                .join(&other.summary.id)
                .join("backup.bin")
                .is_file()
        );
        assert!(delete_local_snapshot(snapshots.path(), &selected.summary.id).is_err());
    }

    fn fixture() -> Backup {
        Backup {
            version: VERSION,
            summary: Summary {
                id: Uuid::new_v4().to_string(),
                created_at: 1,
                app_version: "test".into(),
                collections: 1,
                requests: 1,
                missing_attachments: Vec::new(),
                rollback: false,
            },
            data: WorkspaceSnapshot {
                schema_version: storage::SCHEMA_VERSION,
                workspace: json!({
                    "collections": [{"id": "collection", "name": "测试", "groups": [{
                        "id": "group", "name": "未打开的分组",
                        "requests": [{"id": "request", "name": "上传", "method": "POST",
                            "url": "https://example.com", "bodyType": "binary",
                            "body": "C:\\old\\file.txt", "pinned": true, "archived": true}]
                    }], "requests": []}],
                    "environments": [{"id": "local", "variables": [{"key":"token", "value":"demo", "isPrivate":true}]}],
                    "proxy": {"enabled": true, "password": "demo"},
                    "mcp": {"enabled": false, "port": 4777},
                    "selectedRequestId": "request"
                }),
                deleted_requests: vec!["deleted".into()],
                request_history: Vec::new(),
                debug_proxy_profiles: vec![json!({"id":"proxy-1","name":"本地","port":8888,"rules":[]})],
                debug_proxy_port: Some(9988),
                debug_proxy_decrypt_all: true,
            },
            session: json!({ "openRequestIds": ["request"] }),
            cookies: vec![Blob {
                name: "environment_local.txt".into(),
                bytes: b"cookie".to_vec(),
            }],
            attachments: vec![Blob {
                name: "C:\\old\\file.txt".into(),
                bytes: b"attachment".to_vec(),
            }],
        }
    }

    #[test]
    fn encrypted_backup_rejects_wrong_password_and_tampering() {
        let encrypted = encode(&fixture(), Some("test password")).unwrap();
        assert!(decode(encrypted.clone(), Some("wrong password")).is_err());
        let decoded = decode(encrypted.clone(), Some("test password")).unwrap();
        assert_eq!(decoded.data.workspace["proxy"]["password"], "demo");
        let mut modified = encrypted;
        *modified.last_mut().unwrap() ^= 1;
        assert!(decode(modified, Some("test password")).is_err());
    }

    #[test]
    fn restore_rebuilds_unopened_group_and_remaps_attachments() {
        let mut backup = decode(encode(&fixture(), None).unwrap(), None).unwrap();
        validate(&mut backup).unwrap();
        let root = tempfile::tempdir().unwrap();
        let snapshots = root.path().join("snapshots");
        fs::create_dir(&snapshots).unwrap();
        let mut rollback = fixture();
        rollback.summary.rollback = true;
        rollback.data.workspace["mcp"]["port"] = json!(3765);
        fs::write(root.path().join("reqly.db"), b"old workspace").unwrap();
        install_with_rollback(root.path(), &snapshots, &mut backup, &rollback).unwrap();
        let (saved_rollback, _) =
            load_source(&snapshots, Some(rollback.summary.id), None, None).unwrap();
        assert!(saved_rollback.summary.rollback);
        assert_eq!(saved_rollback.data.workspace["mcp"]["port"], 3765);
        let generation = fs::read_to_string(root.path().join("active-workspace")).unwrap();
        let active = root.path().join("workspaces").join(generation);
        let mut connection = rusqlite::Connection::open(active.join("reqly.db")).unwrap();
        let restored = storage::read_snapshot_from(&mut connection).unwrap();
        let request = &restored.workspace["collections"][0]["groups"][0]["requests"][0];
        assert!(
            Path::new(request["body"].as_str().unwrap()).starts_with(active.join("attachments"))
        );
        assert_eq!(
            fs::read(request["body"].as_str().unwrap()).unwrap(),
            b"attachment"
        );
        assert!(request.get("archived").is_none());
        assert_eq!(request["pinned"], true);
        assert_eq!(restored.workspace["mcp"]["port"], 4777);
        assert_eq!(restored.debug_proxy_profiles, backup.data.debug_proxy_profiles);
        assert_eq!(restored.debug_proxy_port, backup.data.debug_proxy_port);
        assert!(restored.debug_proxy_decrypt_all);
        assert_eq!(
            restored.workspace["environments"][0]["variables"][0]["isPrivate"],
            true
        );
        assert_eq!(
            fs::read(active.join("cookies/environment_local.txt")).unwrap(),
            b"cookie"
        );
        assert_eq!(restored.deleted_requests, ["deleted"]);
        assert_eq!(backup.session["requestIds"], json!(["request"]));
        assert_eq!(
            fs::read(root.path().join("reqly.db")).unwrap(),
            b"old workspace"
        );
    }

    #[test]
    fn restore_stops_when_rollback_cannot_be_saved() {
        let root = tempfile::tempdir().unwrap();
        let snapshots = root.path().join("snapshots");
        fs::write(&snapshots, b"not a directory").unwrap();
        let active_workspace = root.path().join("active-workspace");
        fs::write(&active_workspace, b"current workspace").unwrap();
        let error = install_with_rollback(root.path(), &snapshots, &mut fixture(), &fixture())
            .unwrap_err();
        assert!(error.contains("无法保存恢复前备份"));
        assert_eq!(fs::read(active_workspace).unwrap(), b"current workspace");
        assert!(!root.path().join("workspaces").exists());
    }

    #[test]
    fn restore_rejects_cookie_paths_outside_the_workspace() {
        let mut backup = fixture();
        backup.cookies[0].name = "../reqly.txt".into();
        assert!(validate(&mut backup).is_err());
    }
}
