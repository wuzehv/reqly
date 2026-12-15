use super::{Files, INDEX, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use curl::easy::{Easy, List, SslOpt};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

const MAX_RESPONSE: usize = 24 * 1024 * 1024;

pub struct Repository<'a> {
    pub name: &'a str,
    pub branch: &'a str,
    pub token: &'a str,
}

#[derive(Default)]
pub struct Head {
    pub commit: String,
    pub tree: String,
    pub blobs: BTreeMap<String, String>,
}

pub trait Remote {
    fn head(&mut self) -> Result<Head>;
    fn read(&mut self, sha: &str) -> Result<String>;
    fn publish(&mut self, head: &Head, changes: Files) -> Result<String>;
}

fn sha(value: &Value) -> Result<String> {
    value
        .as_str()
        .filter(|id| id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(String::from)
        .ok_or_else(|| "GitHub 返回的版本标识无效".into())
}

impl Repository<'_> {
    pub fn validate(&self) -> Result<()> {
        let valid = |part: &str| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
        };
        if self.name.split('/').count() != 2 || !self.name.split('/').all(valid) {
            return Err("请输入 GitHub 仓库，格式为 用户名/仓库名".into());
        }
        if !self.branch.split('/').all(valid) || self.branch.contains("..") {
            return Err("分支名仅支持英文、数字、点、下划线、短横线和斜杠".into());
        }
        if self.token.is_empty() || !self.token.bytes().all(|c| c.is_ascii_graphic()) {
            return Err("请输入有效的 GitHub 访问令牌".into());
        }
        Ok(())
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<(u32, Value)> {
        let mut easy = Easy::new();
        let network = |err: curl::Error| format!("GitHub 连接失败：{err}");
        easy.url(&format!("https://api.github.com/repos/{}{path}", self.name))
            .map_err(network)?;
        // Keep sync credentials out of the debug proxy, including system proxy settings.
        easy.proxy("").map_err(network)?;
        easy.connect_timeout(Duration::from_secs(10))
            .map_err(network)?;
        easy.timeout(Duration::from_secs(45)).map_err(network)?;
        easy.useragent("Reqly-Sync").map_err(network)?;
        let mut ssl = SslOpt::new();
        ssl.revoke_best_effort(true);
        easy.ssl_options(&ssl).map_err(network)?;
        let mut headers = List::new();
        headers
            .append(&format!("Authorization: Bearer {}", self.token))
            .map_err(network)?;
        headers
            .append("Accept: application/vnd.github+json")
            .map_err(network)?;
        headers
            .append("Content-Type: application/json")
            .map_err(network)?;
        easy.http_headers(headers).map_err(network)?;
        if let Some(body) = body {
            let bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
            if bytes.len() > MAX_RESPONSE {
                return Err("本次同步数据超过 24 MiB，请减少大体积请求数据".into());
            }
            easy.post_fields_copy(&bytes).map_err(network)?;
        }
        easy.custom_request(method).map_err(network)?;
        let mut bytes = Vec::new();
        {
            let mut transfer = easy.transfer();
            transfer
                .write_function(|chunk| {
                    if bytes.len() + chunk.len() > MAX_RESPONSE {
                        return Ok(0);
                    }
                    bytes.extend_from_slice(chunk);
                    Ok(chunk.len())
                })
                .map_err(network)?;
            transfer.perform().map_err(network)?;
        }
        let status = easy.response_code().map_err(network)?;
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok((status, value))
    }

    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let (status, value) = self.call(method, path, body)?;
        match status {
            200..=299 if value.is_object() => Ok(value),
            401 => Err("GitHub 令牌无效或已过期".into()),
            403 | 429 => Err("GitHub 拒绝访问，请检查仓库内容读写权限或稍后重试".into()),
            404 => Err("未找到仓库、分支或文件，请检查地址及访问权限".into()),
            409 | 422 => Err("GitHub 分支已更新或不允许写入，请检查分支规则并重新预览".into()),
            _ => Err(format!("GitHub 返回异常（HTTP {status}）")),
        }
    }
}

impl Remote for Repository<'_> {
    fn head(&mut self) -> Result<Head> {
        self.validate()?;
        let repo = self.request("GET", "", None)?;
        if repo["private"] != true {
            return Err("仅支持同步到 GitHub 私有仓库".into());
        }
        if repo["archived"] == true
            || repo.pointer("/permissions/push") == Some(&Value::Bool(false))
        {
            return Err("当前仓库不可写".into());
        }
        let (status, reference) =
            self.call("GET", &format!("/git/ref/heads/{}", self.branch), None)?;
        if status == 409 || status == 404 {
            let (status, branches) = self.call("GET", "/branches?per_page=1", None)?;
            if status == 200 && branches.as_array().is_some_and(Vec::is_empty) {
                return Ok(Head::default());
            }
            return Err("未找到指定分支，请先在 GitHub 创建分支".into());
        }
        if status != 200 {
            return Err(format!("无法读取 GitHub 分支（HTTP {status}）"));
        }
        let commit = sha(&reference["object"]["sha"])?;
        let tree =
            sha(&self.request("GET", &format!("/git/commits/{commit}"), None)?["tree"]["sha"])?;
        let listing = self.request("GET", &format!("/git/trees/{tree}?recursive=1"), None)?;
        if listing["truncated"] != false {
            return Err("仓库目录过大，无法安全读取，请使用独立的私有仓库".into());
        }
        let mut blobs = BTreeMap::new();
        for item in listing["tree"].as_array().ok_or("GitHub 目录无效")? {
            let path = item["path"].as_str().ok_or("无效的文件路径")?;
            if !path.starts_with("reqly/") || item["type"] == "tree" {
                continue;
            }
            if item["mode"] != "100644" {
                return Err("同步目录中存在非普通文件".into());
            }
            blobs.insert(path.to_owned(), sha(&item["sha"])?);
        }
        if !blobs.is_empty() && !blobs.contains_key(INDEX) {
            return Err("仓库的 reqly 目录缺少同步清单，已停止写入".into());
        }
        Ok(Head {
            commit,
            tree,
            blobs,
        })
    }

    fn read(&mut self, sha: &str) -> Result<String> {
        let value = self.request("GET", &format!("/git/blobs/{sha}"), None)?;
        let text = value["content"].as_str().ok_or("无法读取 GitHub 文件")?;
        let bytes = STANDARD
            .decode(text.replace(['\r', '\n'], ""))
            .map_err(|_| "GitHub 文件编码无效")?;
        String::from_utf8(bytes).map_err(|_| "同步文件格式无效".into())
    }

    fn publish(&mut self, head: &Head, changes: Files) -> Result<String> {
        let initial;
        let head = if head.commit.is_empty() {
            // GitHub's Git database endpoints require a repository with a first commit.
            self.request(
                "PUT",
                "/contents/README.md",
                Some(json!({
                    "message":"Initialize Reqly sync", "branch":self.branch,
                    "content": STANDARD.encode("# Reqly Sync\n")
                })),
            )?;
            initial = self.head()?;
            if !initial.blobs.is_empty() {
                return Err("仓库已初始化，请重新预览".into());
            }
            &initial
        } else {
            head
        };
        let mut entries = Vec::new();
        for (path, data) in changes {
            let mut entry = json!({"path":path, "mode":"100644", "type":"blob"});
            match data {
                Some(data) => entry["content"] = Value::String(data),
                None => entry["sha"] = Value::Null,
            }
            entries.push(entry);
        }
        let tree = self.request(
            "POST",
            "/git/trees",
            Some(json!({"base_tree": head.tree, "tree":entries})),
        )?;
        let commit = self.request(
            "POST",
            "/git/commits",
            Some(json!({
                "message":"Sync Reqly workspace", "parents":[head.commit], "tree":sha(&tree["sha"])?
            })),
        )?;
        let id = sha(&commit["sha"])?;
        self.request(
            "PATCH",
            &format!("/git/refs/heads/{}", self.branch),
            Some(json!({"sha":id,"force":false})),
        )?;
        Ok(id)
    }
}
