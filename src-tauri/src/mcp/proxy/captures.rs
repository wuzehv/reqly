use crate::debug_proxy_server::Capture;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use url::{Url, form_urlencoded};

const MASK: &str = "[REDACTED]";
const BODY_LIMIT: usize = 64 * 1024;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Filters {
    keyword: Option<String>,
    host: Option<String>,
    method: Option<String>,
    status: Option<u16>,
    profile_id: Option<String>,
    matched_only: bool,
    errors_only: bool,
    since: u64,
    min_duration_ms: u64,
    limit: Option<usize>,
    cursor: Option<String>,
}

impl Filters {
    fn matches(&self, c: &Capture, url: &str) -> bool {
        c.created_at >= self.since
            && c.duration_ms >= self.min_duration_ms
            && (!self.matched_only || c.rule_matched)
            && (!self.errors_only || c.status == 0 || c.status >= 400 || !c.error.is_empty())
            && self.status.is_none_or(|s| c.status == s)
            && self
                .method
                .as_ref()
                .is_none_or(|m| c.method.eq_ignore_ascii_case(m))
            && self
                .profile_id
                .as_ref()
                .is_none_or(|id| &c.profile_id == id)
            && self.host.as_ref().is_none_or(|h| {
                Url::parse(url).is_ok_and(|u| {
                    u.host_str()
                        .is_some_and(|host| host.eq_ignore_ascii_case(h))
                })
            })
            && self
                .keyword
                .as_ref()
                .is_none_or(|q| url.to_lowercase().contains(&q.to_lowercase()))
    }
}

fn sensitive(key: &str) -> bool {
    let key = key.to_ascii_lowercase().replace(['-', '_', '.'], "");
    [
        "authorization",
        "cookie",
        "password",
        "passwd",
        "token",
        "secret",
        "apikey",
        "sessionid",
        "signature",
        "credential",
        "privatekey",
    ]
    .iter()
    .any(|word| key.contains(word))
        || matches!(key.as_str(), "key" | "pwd" | "auth" | "session" | "jwt")
}

struct Redactor<'a> {
    private: Vec<&'a str>,
}

impl<'a> Redactor<'a> {
    fn new(workspace: &'a Value) -> Self {
        let mut private: Vec<_> = workspace["environments"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|env| env["variables"].as_array().into_iter().flatten())
            .filter(|var| var["isPrivate"] == true)
            .flat_map(|var| [var["value"].as_str(), var["key"].as_str()])
            .flatten()
            .filter(|s| !s.is_empty())
            .collect();
        private.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        private.dedup();
        Self { private }
    }

    fn text(&self, value: &str) -> String {
        let mut text = value.to_owned();
        for secret in &self.private {
            if text.contains(secret) {
                text = text.replace(secret, MASK);
            }
        }
        text
    }

    fn field(&self, key: &str, value: &str) -> String {
        if sensitive(key) || self.private.contains(&key) {
            MASK.into()
        } else {
            self.text(value)
        }
    }

    fn form(&self, input: &str) -> String {
        let mut out = form_urlencoded::Serializer::new(String::new());
        for (k, v) in form_urlencoded::parse(input.as_bytes()) {
            out.append_pair(&self.text(&k), &self.field(&k, &v));
        }
        out.finish()
    }

    fn url(&self, raw: &str) -> String {
        let Ok(mut url) = Url::parse(raw) else {
            return MASK.into();
        };
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_fragment(None);
        if let Some(query) = url.query() {
            let clean = self.form(query);
            url.set_query(Some(&clean));
        }
        self.text(url.as_str())
    }

    fn json(&self, value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, mut v) in std::mem::take(map) {
                    if sensitive(&key) || self.private.contains(&key.as_str()) {
                        v = MASK.into();
                    } else {
                        self.json(&mut v);
                    }
                    map.insert(self.text(&key), v);
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.json(v)),
            Value::String(s) => *s = self.text(s),
            _ if self.private.contains(&value.to_string().as_str()) => *value = MASK.into(),
            _ => {}
        }
    }

    fn headers(&self, headers: &[(String, String)]) -> Value {
        Value::Array(
            headers
                .iter()
                .map(|(key, val)| {
                    let clean = match key.to_ascii_lowercase().as_str() {
                        "location" | "referer" => self.url(val),
                        _ => self.field(key, val),
                    };
                    json!([self.text(key), clean])
                })
                .collect(),
        )
    }

    fn body(&self, body: &str, headers: &[(String, String)]) -> String {
        if body.is_empty() {
            return String::new();
        }
        if body.len() > BODY_LIMIT {
            return "[omitted: over 64 KiB]".into();
        }
        let mime = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .and_then(|(_, v)| v.split(';').next())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if mime == "application/x-www-form-urlencoded" {
            return self.form(body);
        }
        if let Ok(mut value) = serde_json::from_str::<Value>(body) {
            self.json(&mut value);
            return value.to_string();
        }
        if (mime == "text/plain" || mime.is_empty())
            && !body.contains('\0')
            && !body.starts_with('[')
            && !body.trim_start().starts_with('{')
            && !sensitive(body)
            && !body.to_ascii_lowercase().contains("bearer ")
        {
            return self.text(body);
        }
        "[omitted: unstructured or binary body]".into()
    }

    fn summary(&self, c: &Capture, url: String) -> Value {
        json!({"captureId":c.id,"profileId":c.profile_id,"profileName":self.text(&c.profile_name),
            "createdAt":c.created_at,"method":c.method,"url":url,"status":c.status,
            "durationMs":c.duration_ms,"ruleMatched":c.rule_matched,"upstreamIp":c.upstream_ip,
            "downgraded":c.downgraded,"hasError":!c.error.is_empty()})
    }

    fn detail(&self, c: &Capture) -> Value {
        let mut value = self.summary(c, self.url(&c.url));
        value["target"] = if c.method == "CONNECT" {
            self.text(&c.target)
        } else {
            self.url(&c.target)
        }
        .into();
        value["error"] = self.text(&c.error).into();
        value["requestHeaders"] = self.headers(&c.request_headers);
        value["responseHeaders"] = self.headers(&c.response_headers);
        value["requestBody"] = self.body(&c.request_body, &c.request_headers).into();
        value["responseBody"] = self.body(&c.response_body, &c.response_headers).into();
        value
    }
}

pub(super) fn query(
    entries: &[Arc<Capture>],
    workspace: &Value,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let redact = Redactor::new(workspace);
    if name == "reqly_proxy_get_capture" {
        let id = super::required_string(args, "captureId")?;
        let item = entries
            .iter()
            .find(|c| c.id == id)
            .ok_or("抓包记录已清除或过期")?;
        return Ok(redact.detail(item));
    }
    let filters: Filters = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let limit = filters.limit.unwrap_or(20);
    if !(1..=100).contains(&limit) || filters.status.is_some_and(|s| s > 599) {
        return Err("limit 须为 1 到 100，status 须为 0 到 599".into());
    }
    // Records are appended in completion order. An ID boundary survives concurrent appends.
    let end = match &filters.cursor {
        None => entries.len(),
        Some(cursor) => entries
            .iter()
            .position(|c| &c.id == cursor)
            .ok_or("抓包游标已过期，请重新查询")?,
    };
    let mut matches = entries[..end].iter().rev().filter_map(|c| {
        let url = redact.url(&c.url);
        filters.matches(c, &url).then_some((c, url))
    });
    let items: Vec<_> = matches
        .by_ref()
        .take(limit)
        .map(|(c, url)| redact.summary(c, url))
        .collect();
    let next = if matches.next().is_some() {
        items.last().map(|v| &v["captureId"])
    } else {
        None
    };
    Ok(json!({"captures":items,"nextCursor":next}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, status: u16) -> Arc<Capture> {
        Arc::new(Capture {
            id: id.into(),
            profile_id: "p1".into(),
            profile_name: "test".into(),
            method: "GET".into(),
            created_at: 100,
            duration_ms: 15,
            status,
            rule_matched: true,
            downgraded: false,
            upstream_ip: None,
            url: "https://api.test/orders?page=2&access_token=hidden1".into(),
            target: "https://backend.test/orders?api_key=hidden2".into(),
            request_headers: vec![
                ("Authorization".into(), "Bearer hidden3".into()),
                ("Cookie".into(), "hidden4".into()),
                ("X-Trace".into(), "trace".into()),
            ],
            response_headers: vec![("Set-Cookie".into(), "hidden5".into())],
            request_body: r#"{"customer":"hidden6","details":[{"password":"hidden7"}]}"#.into(),
            response_body: r#"{"data":{"accessToken":"hidden8","count":20}}"#.into(),
            error: String::new(),
        })
    }

    #[test]
    fn both_views_redact_credentials_and_private_values_without_changing_originals() {
        let entries = [entry("1", 200)];
        let workspace = json!({"environments":[{"variables":[{"key":"internal.key","value":"hidden6","isPrivate":true}]}]});
        let args = json!({"captureId":"1"});
        let detail = query(&entries, &workspace, "reqly_proxy_get_capture", &args).unwrap();
        assert!(!detail.to_string().contains("hidden"));
        assert_eq!(detail["requestHeaders"][2][1], "trace");
        assert!(detail["responseBody"].as_str().unwrap().contains("20"));
        assert!(entries[0].request_body.contains("hidden6"));
        let list = query(
            &entries,
            &workspace,
            "reqly_proxy_list_captures",
            &json!({}),
        )
        .unwrap();
        assert!(!list.to_string().contains("hidden"));
        assert!(list["captures"][0].get("requestBody").is_none());
        let redactor = Redactor::new(&workspace);
        let headers = [(
            "Content-Type".into(),
            "application/x-www-form-urlencoded; charset=UTF-8".into(),
        )];
        assert!(
            !redactor
                .body("password=hidden9&x=%68idden6", &headers)
                .contains("hidden")
        );
        assert!(
            redactor
                .body(&"a".repeat(BODY_LIMIT + 1), &[])
                .contains("omitted")
        );
    }

    #[test]
    fn filtered_cursor_survives_new_records_and_expires_with_its_entry() {
        let mut entries = vec![entry("1", 500), entry("2", 500), entry("3", 200)];
        let list = "reqly_proxy_list_captures";
        let mut args = json!({"limit":1,"method":"get","matchedOnly":true,"errorsOnly":true,
            "host":"API.test","since":100,"minDurationMs":15,"keyword":"orders","profileId":"p1"});
        let first = query(&entries, &Value::Null, list, &args).unwrap();
        assert_eq!(first["captures"][0]["captureId"], "2");
        args["cursor"] = first["nextCursor"].clone();
        entries.push(entry("4", 500));
        let second = query(&entries, &Value::Null, list, &args).unwrap();
        assert_eq!(second["captures"][0]["captureId"], "1");
        assert_eq!(second["nextCursor"], Value::Null);
        assert!(query(&entries[2..], &Value::Null, list, &args).is_err());
        assert!(query(&entries, &Value::Null, list, &json!({"limit":0})).is_err());
        assert!(query(&entries, &Value::Null, list, &json!({"limit":101})).is_err());
    }
}
