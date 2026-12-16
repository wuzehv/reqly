mod credentials;
mod crypto;
mod documents;
mod github;
#[cfg(test)]
mod tests;

use crate::{backup, debug_proxy, mcp, storage};
use credentials::{Store, SyncKey};
use documents::{Document, Documents};
use github::{Head, Remote, Repository};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use tauri::{AppHandle, State};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, String>;
type Files = BTreeMap<String, Option<String>>;
type Hashes = BTreeMap<String, String>;
const INDEX: &str = "reqly/manifest.json";
const PRIVATE_DIR: &str = "reqly/private/";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Options {
    repo: String,
    branch: String,
    token: String,
    password: String,
    action: Action,
    #[serde(default)]
    sync_private: bool,
    preview: Option<String>,
    #[serde(default)]
    choices: BTreeMap<String, Side>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Test,
    Preview,
    Apply,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Side {
    Local,
    Remote,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    version: u32,
    salt: [u8; 16],
    encrypted: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Manifest {
    hashes: Hashes,
    blobs: Hashes,
    names: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Base {
    salt: [u8; 16],
    hashes: Hashes,
}

#[tauri::command]
pub(crate) async fn github_sync_credentials(
    app: AppHandle,
    repo: String,
    branch: String,
    forget: bool,
) -> Result<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = storage::app_data_dir(&app)?;
        let store = Store::new(&root, &credentials::scope(&repo, &branch));
        if forget {
            store.forget()?;
            return Ok(json!({"hasToken": false, "hasKey": false}));
        }
        let stored = store.load()?;
        Ok(json!({"hasToken": !stored.token.is_empty(), "hasKey": stored.key.is_some()}))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn github_sync(
    app: AppHandle,
    manager: State<'_, mcp::McpManager>,
    proxy: State<'_, debug_proxy::Manager>,
    mut options: Options,
) -> Result<Value> {
    let guard = manager.lock_workspace_for_backup()?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        backup::ensure_no_pending_restore()?;
        let token = Zeroizing::new(std::mem::take(&mut options.token));
        let password = Zeroizing::new(std::mem::take(&mut options.password));
        let scope = credentials::scope(&options.repo, &options.branch);
        let root = storage::app_data_dir(&app)?;
        let store = Store::new(&root, &scope);
        let (mut saved, storage_error) = match store.load() {
            Ok(saved) => (saved, None),
            Err(error)
                if !token.trim().is_empty()
                    && (options.action == Action::Test || !password.is_empty()) =>
            {
                (credentials::Credentials::default(), Some(error))
            }
            Err(error) => return Err(error),
        };
        let changed = !token.trim().is_empty() || !password.is_empty();
        if !token.trim().is_empty() {
            saved.token = token.trim().to_owned();
        }
        let mut remote = Repository {
            name: options.repo.trim(),
            branch: options.branch.trim(),
            token: &saved.token,
        };
        let mut db = storage::open(&app)?;
        let mut result = sync_workspace(
            &mut db,
            &mut remote,
            &scope,
            &password,
            &options,
            &mut saved.key,
        )?;
        // Only replace credentials after the operation has verified them. A failed
        // keychain write must not report an already completed sync as failed.
        let storage_error = storage_error.or_else(|| {
            if changed {
                store.save(&saved).err()
            } else {
                None
            }
        });
        if let Some(error) = storage_error {
            result["credentialError"] = format!("{error}。本次输入未保存在设备上").into();
        } else {
            result["hasToken"] = true.into();
            result["hasKey"] = saved.key.is_some().into();
        }
        Ok::<_, String>(result)
    })
    .await
    .map_err(|e| e.to_string())??;
    if result["profilesChanged"] == true {
        proxy.reload_profiles(&result["profiles"]).await?;
    }
    Ok(result)
}

fn hashes(docs: &Documents) -> Result<Hashes> {
    docs.iter()
        .map(|(name, doc)| Ok((name.clone(), crypto::hash(doc)?)))
        .collect()
}

fn load_index(
    remote: &mut impl Remote,
    head: &Head,
    password: &str,
    saved_key: &mut Option<SyncKey>,
) -> Result<(Base, Manifest, ring::aead::LessSafeKey)> {
    let envelope = match head.blobs.get(INDEX) {
        Some(id) => {
            let raw = remote.read(id)?;
            let header: Envelope =
                serde_json::from_str(&raw).map_err(|_| "无法识别远端同步清单")?;
            if !matches!(header.version, 1 | 2) {
                return Err("此同步版本不受支持，请升级 Reqly".into());
            }
            Some(header)
        }
        None => None,
    };
    let salt = match &envelope {
        Some(header) => header.salt,
        None => match saved_key.as_ref() {
            Some(existing) => existing.salt,
            None => crypto::random()?,
        },
    };
    if !password.is_empty() {
        *saved_key = Some(SyncKey::derive(password, salt)?);
    }
    let key = saved_key.as_ref().ok_or("请填写同步密码")?.unlock(&salt)?;
    let index: Manifest = match envelope {
        Some(header) => crypto::open(&key, INDEX, &header.encrypted)?,
        None => Manifest::default(),
    };
    if index.hashes.keys().ne(index.blobs.keys())
        || index.hashes.keys().ne(index.names.keys())
        || index
            .blobs
            .iter()
            .any(|(path, id)| head.blobs.get(path) != Some(id))
        || head.blobs.len() != index.blobs.len() + usize::from(head.blobs.contains_key(INDEX))
    {
        return Err("远程目录与加密清单不一致，请检查仓库中的手动改动".into());
    }
    Ok((
        Base {
            salt,
            hashes: Hashes::new(),
        },
        index,
        key,
    ))
}

fn remote_document(
    remote: &mut impl Remote,
    index: &Manifest,
    key: &ring::aead::LessSafeKey,
    path: &str,
) -> Result<Document> {
    let content = remote.read(&index.blobs[path])?;
    let file: Value = serde_json::from_str(&content).map_err(|_| "无法读取远端同步文件")?;
    let doc: Document = crypto::open(
        key,
        path,
        file["encrypted"].as_str().ok_or("同步文件格式无效")?,
    )?;
    if crypto::hash(&doc)? != index.hashes[path] {
        return Err("远程文件与版本清单不一致".into());
    }
    Ok(doc)
}

fn sync_workspace(
    db: &mut Connection,
    remote: &mut impl Remote,
    scope: &str,
    password: &str,
    options: &Options,
    saved_key: &mut Option<SyncKey>,
) -> Result<Value> {
    let head = remote.head()?;
    let initialized = head.blobs.contains_key(INDEX);
    if options.action == Action::Test {
        if !password.is_empty() {
            load_index(remote, &head, password, saved_key)?;
        }
        return Ok(json!({"initialized": initialized, "commit":head.commit}));
    }
    let version = db_version(db)?;
    let mut snapshot = storage::read_workspace_data(db, false)?;
    let local = documents::extract(&snapshot, options.sync_private)?;
    let local_hashes = hashes(&local)?;
    let saved: Option<String> = db
        .query_row("SELECT value FROM metadata WHERE key=?1", [scope], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|e| e.to_string())?;
    let (mut base, index, key) = load_index(remote, &head, password, saved_key)?;
    if let Some(saved) = saved {
        let old: Base = serde_json::from_str(&saved).map_err(|_| "本机同步基准损坏")?;
        if !initialized || old.salt != base.salt {
            return Err("远端同步目录已被删除或重新初始化，请先核对仓库与分支".into());
        }
        base.hashes = old.hashes;
    }
    let fingerprint = crypto::hash(&(
        scope,
        &head.commit,
        &base.hashes,
        &local_hashes,
        options.sync_private,
    ))?;
    let apply = options.action == Action::Apply;
    if apply && options.preview.as_deref() != Some(&fingerprint) {
        return Err("本地或远程数据已变化，请重新预览同步".into());
    }
    let private_key = if options.sync_private {
        Some(saved_key.as_ref().ok_or("请填写同步密码")?.private_key()?)
    } else {
        None
    };
    let key_for = |path: &str| -> Result<&ring::aead::LessSafeKey> {
        if path.starts_with(PRIVATE_DIR) {
            private_key
                .as_ref()
                .ok_or_else(|| "未启用私密变量同步".into())
        } else {
            Ok(&key)
        }
    };
    let paths: BTreeSet<_> = local.keys().chain(index.hashes.keys()).collect();
    let mut merged = local.clone();
    let mut changes = Vec::new();
    let mut generated_paths: BTreeSet<&str> = local
        .iter()
        .filter(|(path, doc)| {
            path.starts_with("reqly/collections/") && documents::is_generated(doc)
        })
        .map(|(path, _)| path.as_str())
        .collect();
    let mut pulls = 0;
    let mut pushes = 0;
    for path in paths {
        if !options.sync_private && path.starts_with(PRIVATE_DIR) {
            continue;
        }
        let here = local_hashes.get(path);
        let there = index.hashes.get(path);
        if here == there {
            continue;
        }
        let before = base.hashes.get(path);
        let deleted_here = here.is_none()
            && path.starts_with("reqly/requests/")
            && snapshot
                .deleted_requests
                .iter()
                .any(|id| path == &format!("reqly/requests/{id}.json"));
        let conflict = (here != before && there != before) || (deleted_here && before.is_none());
        let pull = if conflict && apply {
            options
                .choices
                .get(path)
                .ok_or("请为每个冲突选择要保留的版本")?
                == &Side::Remote
        } else {
            here == before && !conflict
        };
        if !apply {
            let local_name = local.get(path).and_then(|d| d.data["name"].as_str());
            let remote_name = index.names.get(path).map(String::as_str);
            if pull && path.starts_with("reqly/collections/") {
                if remote_name == Some(documents::GENERATED_NAME) {
                    generated_paths.insert(path);
                } else if there.is_none() {
                    generated_paths.remove(path.as_str());
                }
            }
            changes.push(json!({
                "path":path, "name":local_name.or(remote_name), "remoteName":remote_name,
                "direction": if conflict {"conflict"} else if pull {"pull"} else {"push"},
                "localDeleted":here.is_none(), "remoteDeleted":there.is_none(),
            }));
            continue;
        }
        if pull {
            pulls += 1;
            if there.is_some() {
                let doc = remote_document(remote, &index, key_for(path)?, path)?;
                merged.insert(path.clone(), doc);
            } else {
                merged.remove(path);
            }
        } else {
            pushes += 1;
        }
    }
    if !apply {
        return Ok(
            json!({"initialized":initialized, "preview":fingerprint, "changes":changes, "commit":head.commit,
                "mergedGenerated":generated_paths.len().saturating_sub(1)}),
        );
    }

    let merged_generated = documents::merge_generated(&mut merged, &local)?;
    let old_profiles = snapshot.debug_proxy_profiles.clone();
    documents::apply(&mut snapshot, &merged, options.sync_private)?;
    let profiles_changed = snapshot.debug_proxy_profiles != old_profiles;
    if profiles_changed {
        debug_proxy::validate_profiles(
            &snapshot.debug_proxy_profiles,
            snapshot.debug_proxy_port.unwrap_or_default(),
        )?;
    }
    // Normalize ordering after concurrent additions before computing the next baseline.
    let final_docs = documents::extract(&snapshot, options.sync_private)?;
    let final_hashes = hashes(&final_docs)?;
    let mut next = Manifest {
        hashes: final_hashes,
        blobs: index.blobs.clone(),
        names: final_docs
            .iter()
            .map(|(p, d)| (p.clone(), d.data["name"].as_str().unwrap_or("").to_owned()))
            .collect(),
    };
    let mut files = Files::new();
    for (path, doc) in &final_docs {
        if next.hashes.get(path) == index.hashes.get(path) {
            continue;
        }
        let content = json!({"encrypted":crypto::seal(key_for(path)?, path, doc)?}).to_string();
        next.blobs.insert(path.clone(), crypto::blob_id(&content));
        files.insert(path.clone(), Some(content));
    }
    for path in index.hashes.keys() {
        if next.hashes.contains_key(path) {
            continue;
        }
        // An opt-out must leave the remote files and the device's previous merge base intact.
        if !options.sync_private && path.starts_with(PRIVATE_DIR) {
            let environment = path.replacen(PRIVATE_DIR, "reqly/environments/", 1);
            if !final_docs.contains_key(&environment) {
                return Err(
                    "该环境在仓库中仍有私密变量，请启用私密变量同步后再处理环境删除".into(),
                );
            }
            next.hashes.insert(path.clone(), index.hashes[path].clone());
            next.names.insert(path.clone(), index.names[path].clone());
            continue;
        }
        next.blobs.remove(path);
        files.insert(path.clone(), None);
    }
    let commit = if files.is_empty() && initialized {
        head.commit
    } else {
        let envelope = Envelope {
            // Older clients would treat private files as deletions.
            version: if next.hashes.keys().any(|path| path.starts_with(PRIVATE_DIR)) {
                2
            } else {
                1
            },
            salt: base.salt,
            encrypted: crypto::seal(&key, INDEX, &next)?,
        };
        files.insert(
            INDEX.into(),
            Some(serde_json::to_string(&envelope).map_err(|e| e.to_string())?),
        );
        if db_version(db)? != version {
            return Err("同步期间本机数据已变化，请重新预览".into());
        }
        remote.publish(&head, files)?
    };
    if !options.sync_private {
        next.hashes.retain(|path, _| !path.starts_with(PRIVATE_DIR));
        next.hashes.extend(
            base.hashes
                .into_iter()
                .filter(|(path, _)| path.starts_with(PRIVATE_DIR)),
        );
    }
    base.hashes = next.hashes;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    if db_version(&tx)? != version {
        return Err("本机数据已变化，远端版本已保留，请重新预览".into());
    }
    if pulls > 0 || merged_generated > 0 {
        for id in &snapshot.deleted_requests {
            if final_docs.contains_key(&format!("reqly/requests/{id}.json")) {
                tx.execute("DELETE FROM deleted_requests WHERE id=?1", [id])
                    .map_err(|e| e.to_string())?;
            }
        }
        // All containers are loaded here. Rebuild search entries once, including moved requests.
        tx.execute("DELETE FROM request_search", [])
            .map_err(|e| e.to_string())?;
        storage::write_workspace(&tx, &snapshot.workspace)?;
        storage::write_debug_proxy_profiles(&tx, &snapshot.debug_proxy_profiles)?;
    }
    tx.execute("INSERT INTO metadata(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![scope, serde_json::to_string(&base).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    let request_ids: Vec<_> = final_docs
        .keys()
        .filter_map(|path| path.strip_prefix("reqly/requests/")?.strip_suffix(".json"))
        .collect();
    Ok(json!({
        "commit":commit, "pulled":pulls, "pushed":pushes,
        "profilesChanged":profiles_changed, "profiles":snapshot.debug_proxy_profiles,
        "requestIds":request_ids, "mergedGenerated":merged_generated
    }))
}

fn db_version(db: &Connection) -> Result<i64> {
    db.query_row("PRAGMA data_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())
}
