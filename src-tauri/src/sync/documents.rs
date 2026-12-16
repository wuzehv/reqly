use super::Result;
use crate::storage::WorkspaceSnapshot;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type Documents = BTreeMap<String, Document>;
const GENERATED_ID: &str = "reqly-generated";
pub const GENERATED_NAME: &str = "自动生成接口";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Document {
    pub parent: String,
    pub position: usize,
    pub data: Value,
}

pub fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn id(value: &Value) -> Result<&str> {
    value["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "工作区对象缺少 ID".into())
}

pub fn path(kind: &str, key: &str) -> Result<String> {
    if key.is_empty()
        || key.len() > 128
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err("同步对象 ID 格式无效".into());
    }
    Ok(format!("reqly/{kind}/{key}.json"))
}

fn add(docs: &mut Documents, kind: &str, parent: &str, position: usize, data: Value) -> Result<()> {
    let key = path(kind, id(&data)?)?;
    if docs
        .insert(
            key,
            Document {
                parent: parent.to_owned(),
                position,
                data,
            },
        )
        .is_some()
    {
        return Err("存在重复的工作区 ID，无法安全同步".into());
    }
    Ok(())
}

fn default_id(workspace: &Value) -> Result<&str> {
    id(rows(&workspace["environments"])
        .iter()
        .find(|env| env["isDefault"] == true)
        .ok_or("工作区缺少默认环境")?)
}

pub fn is_generated(doc: &Document) -> bool {
    doc.data["id"] == GENERATED_ID
        || doc.data["name"] == GENERATED_NAME
        || matches!(
            doc.data["generatedSource"].as_str(),
            Some("response-url" | "capture")
        )
}

// Older clients used different collection IDs for generated requests on each device.
// Keep one existing ID, and move only its peers' direct requests and subgroups.
pub fn merge_generated(docs: &mut Documents, local: &Documents) -> Result<usize> {
    let mut candidates: Vec<_> = docs
        .iter()
        .filter(|(path, doc)| path.starts_with("reqly/collections/") && is_generated(doc))
        .map(|(path, doc)| (path.clone(), doc.clone()))
        .collect();
    if candidates.is_empty() {
        return Ok(0);
    }
    candidates.sort_by_key(|(_, doc)| {
        (
            doc.data["id"] != GENERATED_ID,
            doc.data["generatedSource"] != "response-url",
            doc.position,
        )
    });
    let (target_path, target) = &candidates[0];
    let target_id = id(&target.data)?.to_owned();
    let mut aliases = BTreeSet::new();
    let mut settings = target.data.clone();
    for (path, other) in candidates.iter().skip(1) {
        for (field, default) in [("preScriptProfileId", ""), ("cookiePolicy", "environment")] {
            let value = other.data[field].as_str().unwrap_or(default);
            let current = settings[field].as_str().unwrap_or(default);
            if value == default {
                continue;
            }
            if current != default
                && (value != current
                    || (field == "preScriptProfileId"
                        && settings["preScriptPlaceholders"]
                            != other.data["preScriptPlaceholders"]))
            {
                return Err("自动生成分组的脚本或 Cookie 设置不同，请先统一设置再合并".into());
            }
            settings[field] = value.into();
            if field == "preScriptProfileId" {
                settings["preScriptPlaceholders"] = other.data["preScriptPlaceholders"].clone();
            }
        }
        aliases.insert(id(&other.data)?.to_owned());
        docs.remove(path);
    }
    if !aliases.is_empty() {
        settings["generatedSource"] = "response-url".into();
        docs.get_mut(target_path).unwrap().data = settings;
    }
    // A peer may already have consolidated a group while this device added new requests to it.
    for (path, doc) in local {
        if path.starts_with("reqly/collections/") && !docs.contains_key(path) && is_generated(doc) {
            aliases.insert(id(&doc.data)?.to_owned());
        }
    }
    for (path, doc) in docs {
        if (path.starts_with("reqly/requests/") || path.starts_with("reqly/groups/"))
            && aliases.contains(&doc.parent)
        {
            doc.parent.clone_from(&target_id);
        }
    }
    Ok(candidates.len() - 1)
}

// Default is created with a different UUID on each installation.
fn remap_environment(request: &mut Value, from: &str, to: &str) {
    fn replace(map: &mut Value, from: &str, to: &str) {
        if let Some(values) = map.as_object_mut()
            && let Some(value) = values.remove(from)
        {
            values.insert(to.to_owned(), value);
        }
    }
    for field in ["params", "headers", "formBody", "formData"] {
        if let Some(items) = request.get_mut(field).and_then(Value::as_array_mut) {
            for item in items {
                if let Some(values) = item.get_mut("environmentValues") {
                    replace(values, from, to);
                }
            }
        }
    }
    if let Some(values) = request
        .get_mut("bodyEnvironmentValues")
        .and_then(Value::as_object_mut)
    {
        for map in values.values_mut() {
            replace(map, from, to);
        }
    }
}

// Paths and literal credentials stay on the device. Reattach only to the same field.
fn local_fields(request: &mut Value, original: &Value) {
    for field in ["headers", "formData"] {
        if let Some(items) = request.get_mut(field).and_then(Value::as_array_mut) {
            for item in items {
                let key = item["key"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let secret = field == "headers"
                    && matches!(
                        key.as_str(),
                        "cookie" | "authorization" | "proxy-authorization" | "x-api-key"
                    );
                if !secret && !(field == "formData" && item["type"] == "file") {
                    continue;
                }
                let prior = rows(&original[field]).iter().find(|row| {
                    row["id"].is_string()
                        && row["id"] == item["id"]
                        && row["key"] == item["key"]
                        && row["type"] == item["type"]
                });
                let value = item["value"].as_str().unwrap_or("");
                if !secret
                    || !(value.starts_with("{{")
                        && value.ends_with("}}")
                        && value.matches("{{").count() == 1)
                {
                    item["value"] = prior
                        .map(|row| row["value"].clone())
                        .unwrap_or_else(|| Value::from(""));
                }
                if let Some(map) = item.as_object_mut() {
                    map.remove("environmentValues");
                    if let Some(values) = prior.and_then(|row| row.get("environmentValues")) {
                        map.insert("environmentValues".into(), values.clone());
                    }
                }
            }
        }
    }
    if request["bodyType"] == "binary" {
        request["body"] = Value::from(
            original
                .pointer("/bodies/binary")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
    }
    if let Some(binary) = request.pointer_mut("/bodies/binary") {
        *binary = Value::from(
            original
                .pointer("/bodies/binary")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
    }
    if let Some(values) = request.pointer_mut("/bodyEnvironmentValues/binary") {
        *values = original
            .pointer("/bodyEnvironmentValues/binary")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
    }
}

pub fn extract(snapshot: &WorkspaceSnapshot, sync_private: bool) -> Result<Documents> {
    let mut docs = Documents::new();
    let workspace = &snapshot.workspace;
    let default = default_id(workspace)?;
    for (pos, env) in rows(&workspace["environments"]).iter().enumerate() {
        let mut env = env.clone();
        if id(&env)? == default {
            env["id"] = "default".into();
        }
        let mut public = Vec::new();
        let mut private = Vec::new();
        for row in rows(&env["variables"]) {
            let is_private = row["isPrivate"] == true;
            if is_private && (!sync_private || row["key"].as_str().unwrap_or("").trim().is_empty())
            {
                continue;
            }
            // Variable IDs identify local editor rows, not the synced data.
            let mut row = row.clone();
            if let Some(object) = row.as_object_mut() {
                object.remove("id");
            }
            if is_private {
                private.push(row);
            } else {
                public.push(row);
            }
        }
        if !private.is_empty() {
            add(
                &mut docs,
                "private",
                "",
                0,
                serde_json::json!({
                    "id": env["id"], "name": env["name"], "variables": private
                }),
            )?;
        }
        env["variables"] = Value::Array(public);
        add(&mut docs, "environments", "", pos, env)?;
    }
    for (kind, items) in [
        ("scripts", rows(&workspace["preScriptProfiles"])),
        ("proxy", snapshot.debug_proxy_profiles.as_slice()),
    ] {
        for (pos, item) in items.iter().enumerate() {
            add(&mut docs, kind, "", pos, item.clone())?;
        }
    }
    for (pos, collection) in rows(&workspace["collections"]).iter().enumerate() {
        // The UI always places the generated collection last, regardless of creation order.
        let pos = if id(collection)? == GENERATED_ID {
            u32::MAX as usize
        } else {
            pos
        };
        let groups = rows(&collection["groups"]);
        for (container, parent, kind, index) in
            std::iter::once((collection, "", "collections", pos)).chain(
                groups
                    .iter()
                    .enumerate()
                    .map(|(i, g)| (g, collection["id"].as_str().unwrap_or(""), "groups", i)),
            )
        {
            let mut data = container.as_object().ok_or("无效的分组")?.clone();
            for key in [
                "expanded",
                "requestsLoaded",
                "requestCount",
                "requests",
                "groups",
                "archiveExpanded",
            ] {
                data.remove(key);
            }
            add(&mut docs, kind, parent, index, Value::Object(data))?;
            for (i, request) in rows(&container["requests"]).iter().enumerate() {
                let mut data = request.clone();
                local_fields(&mut data, &Value::Null);
                remap_environment(&mut data, default, "default");
                add(&mut docs, "requests", id(container)?, i, data)?;
            }
        }
    }
    Ok(docs)
}

pub fn apply(snapshot: &mut WorkspaceSnapshot, docs: &Documents, sync_private: bool) -> Result<()> {
    let workspace = &mut snapshot.workspace;
    let default = default_id(workspace)?.to_owned();
    let mut original = HashMap::new();
    let mut expanded = HashMap::new();
    for collection in rows(&workspace["collections"]) {
        for group in std::iter::once(collection).chain(rows(&collection["groups"])) {
            expanded.insert(id(group)?, group["expanded"].clone());
            for req in rows(&group["requests"]) {
                original.insert(id(req)?, req);
            }
        }
    }
    let mut collections = vec![];
    let mut groups = BTreeMap::<String, Vec<Value>>::new();
    let mut requests = BTreeMap::<String, Vec<Value>>::new();
    let mut scripts = vec![];
    let mut profiles = vec![];
    let mut environments = vec![];
    let mut private = BTreeMap::new();
    let mut ordered: Vec<_> = docs.iter().collect();
    ordered.sort_by_key(|(_, doc)| doc.position);
    for (name, doc) in ordered {
        let mut data = doc.data.clone();
        let key = id(&data)?.to_owned();
        let kind = name.split('/').nth(1).ok_or("同步目录无效")?;
        if &path(kind, &key)? != name || !data["name"].is_string() {
            return Err("同步对象标识或名称无效".into());
        }
        match kind {
            "requests" => {
                if !data["method"].is_string() || !data["url"].is_string() {
                    return Err("接口数据无效".into());
                }
                remap_environment(&mut data, "default", &default);
                local_fields(
                    &mut data,
                    original.get(key.as_str()).copied().unwrap_or(&Value::Null),
                );
                requests.entry(doc.parent.clone()).or_default().push(data);
            }
            "collections" | "groups" => {
                data["expanded"] = expanded.get(key.as_str()).cloned().unwrap_or(false.into());
                if kind == "collections" {
                    collections.push(data);
                } else {
                    groups.entry(doc.parent.clone()).or_default().push(data);
                }
            }
            "scripts" => scripts.push(data),
            "proxy" => profiles.push(data),
            "private" if sync_private => {
                if !data["variables"].is_array() {
                    return Err("私密变量格式无效".into());
                }
                let env_id = if key == "default" {
                    default.clone()
                } else {
                    key
                };
                private.insert(env_id, data["variables"].take());
            }
            "environments" => {
                if (key == "default") != (data["isDefault"] == true) {
                    return Err("默认环境配置无效".into());
                }
                if key == "default" {
                    data["id"] = default.clone().into();
                }
                let old = rows(&workspace["environments"])
                    .iter()
                    .find(|env| env["id"] == data["id"]);
                let variables = data["variables"].as_array_mut().ok_or("环境变量无效")?;
                for (i, variable) in variables.iter_mut().enumerate() {
                    if !variable.is_object() || variable["isPrivate"] == true {
                        return Err("远程公开变量格式无效".into());
                    }
                    let prior = old
                        .and_then(|env| {
                            rows(&env["variables"])
                                .iter()
                                .filter(|row| row["isPrivate"] != true)
                                .nth(i)
                        })
                        .filter(|row| row["key"] == variable["key"]);
                    variable["id"] = prior
                        .and_then(|row| row.get("id"))
                        .cloned()
                        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string().into());
                }
                environments.push(data);
            }
            _ => return Err("不支持的同步对象".into()),
        }
    }
    if !environments.iter().any(|env| env["isDefault"] == true) {
        return Err("同步数据缺少默认环境".into());
    }
    for env in &mut environments {
        let env_id = id(env)?.to_owned();
        let Some(incoming) = private.remove(&env_id) else {
            continue;
        };
        let local = rows(&workspace["environments"])
            .iter()
            .find(|e| e["id"] == env_id);
        let variables = env["variables"].as_array_mut().ok_or("环境变量无效")?;
        for row in rows(&incoming) {
            if row["isPrivate"] != true
                || row["key"].as_str().is_none_or(|s| s.trim().is_empty())
                || !row["value"].is_string()
            {
                return Err("远程私密变量格式无效".into());
            }
            if variables.iter().any(|v| v["key"] == row["key"]) {
                return Err("私密变量与已有变量重名，请先检查环境配置".into());
            }
            let mut secret = row.clone();
            secret["id"] = local
                .and_then(|e| {
                    rows(&e["variables"])
                        .iter()
                        .find(|v| v["isPrivate"] == true && v["key"] == row["key"])
                })
                .and_then(|v| v.get("id"))
                .cloned()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string().into());
            variables.push(secret);
        }
    }
    if !private.is_empty() {
        return Err("私密变量所属环境已删除，请核对同步选择".into());
    }
    for local in rows(&workspace["environments"]) {
        for secret in rows(&local["variables"]).iter().filter(|row| {
            row["isPrivate"] == true
                && (!sync_private || row["key"].as_str().is_none_or(|key| key.trim().is_empty()))
        }) {
            let env = environments
                .iter_mut()
                .find(|env| env["id"] == local["id"])
                .ok_or("远端删除了仍有本地私密变量的环境，请先在本机迁移这些变量")?;
            let variables = env["variables"].as_array_mut().ok_or("环境变量无效")?;
            if variables
                .iter()
                .any(|row| row["key"] == secret["key"] || row["id"] == secret["id"])
            {
                return Err("远端公开变量与本机私密变量重名，请先调整变量名".into());
            }
            variables.push(secret.clone());
        }
    }
    if !environments
        .iter()
        .any(|env| env["id"] == workspace["activeEnvironmentId"])
    {
        workspace["activeEnvironmentId"] = default.into();
    }
    for collection in &mut collections {
        let binding = collection["preScriptProfileId"].as_str().unwrap_or("");
        if !binding.is_empty() && !scripts.iter().any(|script| script["id"] == binding) {
            return Err("集合引用的脚本模板已删除，请先解除绑定".into());
        }
        collection["groups"] = Value::Array(groups.remove(id(collection)?).unwrap_or_default());
        fn attach(group: &mut Value, requests: &mut BTreeMap<String, Vec<Value>>) -> Result<()> {
            let items = requests.remove(id(group)?).unwrap_or_default();
            group["requestsLoaded"] = true.into();
            group["requestCount"] = items.len().into();
            group["requests"] = Value::Array(items);
            Ok(())
        }
        attach(collection, &mut requests)?;
        for group in collection["groups"].as_array_mut().unwrap() {
            attach(group, &mut requests)?;
        }
    }
    if !requests.is_empty() || !groups.is_empty() {
        return Err("同步后存在失去所属分组的接口或子分组，请检查分组删除冲突".into());
    }
    workspace["collections"] = Value::Array(collections);
    workspace["environments"] = Value::Array(environments);
    workspace["preScriptProfiles"] = Value::Array(scripts);
    snapshot.debug_proxy_profiles = profiles;
    Ok(())
}
