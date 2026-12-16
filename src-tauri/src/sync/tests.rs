use super::*;
use std::path::Path;

const PASSWORD: &str = "test-password-16";

#[derive(Default)]
struct TestRepo {
    files: BTreeMap<String, String>,
    commits: usize,
    fail: bool,
}

impl Remote for TestRepo {
    fn head(&mut self) -> Result<Head> {
        Ok(Head {
            commit: self.commits.to_string(),
            tree: String::new(),
            blobs: self
                .files
                .iter()
                .map(|(path, data)| (path.clone(), crypto::blob_id(data)))
                .collect(),
        })
    }
    fn read(&mut self, sha: &str) -> Result<String> {
        self.files
            .values()
            .find(|s| crypto::blob_id(s) == sha)
            .cloned()
            .ok_or("missing".into())
    }
    fn publish(&mut self, head: &Head, changes: Files) -> Result<String> {
        if self.fail || head.commit != self.commits.to_string() {
            return Err("conflict".into());
        }
        for (path, bytes) in changes {
            if let Some(data) = bytes {
                self.files.insert(path, data);
            } else {
                self.files.remove(&path);
            }
        }
        self.commits += 1;
        Ok(self.commits.to_string())
    }
}

fn database(device: &str, requests: Value) -> Connection {
    let db = storage::open_database(Path::new(":memory:")).unwrap();
    let tx = db.unchecked_transaction().unwrap();
    storage::write_workspace(&tx, &json!({
        "collections":[{"id":"group","name":"Orders","requestsLoaded":true,"requests":requests,"groups":[]}],
        "activeEnvironmentId":device,
        "environments":[{"id":device,"isDefault":true,"name":"Default","variables":[
            {"id":device,"key":"baseUrl","isPrivate":false,"value":"https://example.test"},
            {"id":"token","key":"secret","isPrivate":true,"value":device}
        ]}],
        "proxy":{"password":device},
        "preScriptProfiles":[]
    })).unwrap();
    tx.commit().unwrap();
    db
}

fn options() -> Options {
    serde_json::from_value(
        json!({"repo":"me/private","branch":"main","token":"","password":"","action":"preview"}),
    )
    .unwrap()
}

fn synchronize(
    db: &mut Connection,
    repo: &mut TestRepo,
    scope: &str,
    password: &str,
    input: &Options,
) -> Result<Value> {
    sync_workspace(db, repo, scope, password, input, &mut None)
}

fn sync(db: &mut Connection, repo: &mut TestRepo) -> Result<Value> {
    let mut input = options();
    let preview = synchronize(db, repo, "test", PASSWORD, &input)?;
    input.action = Action::Apply;
    input.preview = preview["preview"].as_str().map(String::from);
    synchronize(db, repo, "test", PASSWORD, &input)
}

fn add_generated(db: &mut Connection, group_id: &str, request_id: &str, source: &str) {
    let mut data = storage::read_workspace_data(db, false).unwrap();
    data.workspace["collections"].as_array_mut().unwrap().push(json!({
        "id":group_id, "name":"自动生成接口", "generatedSource":source, "requestsLoaded":true,
        "requests":[{"id":request_id,"name":"same","method":"GET","url":"https://example.test","bodyType":"none"}],
        "groups":[{"id":format!("child-{group_id}"),"name":"child","requestsLoaded":true,"requests":[
            {"id":format!("{request_id}-child"),"name":"same","method":"GET","url":"https://example.test","bodyType":"none"}
        ]}]
    }));
    let tx = db.transaction().unwrap();
    storage::write_workspace(&tx, &data.workspace).unwrap();
    tx.commit().unwrap();
}

#[test]
fn independent_generated_collections_converge_without_losing_requests_or_children() {
    let mut first = database("first", json!([]));
    let mut second = database("second", json!([]));
    let mut repo = TestRepo::default();
    add_generated(&mut first, "legacy", "a", "response-url");
    add_generated(&mut second, "reqly-generated", "b", "response-url");
    sync(&mut first, &mut repo).unwrap();
    let result = sync(&mut second, &mut repo).unwrap();
    assert_eq!(result["mergedGenerated"], 1);
    assert!(!repo.files.contains_key("reqly/collections/legacy.json"));
    sync(&mut first, &mut repo).unwrap();
    for db in [&first, &second] {
        let snapshot = storage::read_workspace_data(db, false).unwrap();
        let collections = documents::rows(&snapshot.workspace["collections"]);
        assert_eq!(collections.len(), 2);
        let generated = collections
            .iter()
            .find(|c| c["id"] == "reqly-generated")
            .unwrap();
        assert_eq!(documents::rows(&generated["requests"]).len(), 2);
        assert_eq!(documents::rows(&generated["groups"]).len(), 2);
        let names: BTreeSet<_> = documents::rows(&generated["requests"])
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(names, BTreeSet::from(["a", "b"]));
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM request_search", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            4
        );
    }
    let again = synchronize(&mut second, &mut repo, "test", PASSWORD, &options()).unwrap();
    assert_eq!(again["changes"], json!([]));
    assert_eq!(again["mergedGenerated"], 0);
}

#[test]
fn generated_duplicates_are_repaired_even_on_upload_only_sync() {
    let mut db = database("local", json!([]));
    add_generated(&mut db, "old-capture", "a", "capture");
    add_generated(&mut db, "old-url", "b", "response-url");
    let mut repo = TestRepo::default();
    let result = sync(&mut db, &mut repo).unwrap();
    assert_eq!(result["pulled"], 0);
    assert_eq!(result["mergedGenerated"], 1);
    let snapshot = storage::read_workspace_data(&db, false).unwrap();
    assert_eq!(documents::rows(&snapshot.workspace["collections"]).len(), 2);
    assert_eq!(snapshot.workspace["collections"][1]["requestCount"], 2);
    assert_eq!(
        repo.files
            .keys()
            .filter(|k| k.starts_with("reqly/collections/"))
            .count(),
        2
    );
}

#[test]
fn private_sync_is_opt_in_and_preserves_the_last_shared_version_when_disabled() {
    assert!(SyncKey::derive("123456789012345", [1; 16]).is_err());
    let mut first = database("local-a", json!([]));
    let mut second = database("local-b", json!([]));
    let mut repo = TestRepo::default();
    let mut key = None;
    let mut input = options();
    let preview =
        sync_workspace(&mut first, &mut repo, "test", PASSWORD, &input, &mut key).unwrap();
    input.sync_private = true;
    input.action = Action::Apply;
    input.preview = Some(preview["preview"].as_str().unwrap().into());
    assert!(sync_workspace(&mut first, &mut repo, "test", "", &input, &mut key).is_err());
    assert!(repo.files.is_empty());

    let private_path = "reqly/private/default.json";
    input.action = Action::Preview;
    let preview = sync_workspace(&mut first, &mut repo, "test", "", &input, &mut key).unwrap();
    assert!(!preview.to_string().contains("local-a"));
    input.preview = Some(preview["preview"].as_str().unwrap().into());
    input.action = Action::Apply;
    sync_workspace(&mut first, &mut repo, "test", "", &input, &mut key).unwrap();
    let private_blob = repo.files[private_path].clone();
    assert!(!private_blob.contains("local-a"));
    let index: Envelope = serde_json::from_str(&repo.files[INDEX]).unwrap();
    let public_key = key.as_ref().unwrap().unlock(&index.salt).unwrap();
    let encrypted: Value = serde_json::from_str(&private_blob).unwrap();
    assert!(
        crypto::open::<Document>(
            &public_key,
            private_path,
            encrypted["encrypted"].as_str().unwrap()
        )
        .is_err()
    );

    // Establish the same public baseline before editing the collection on the second device.
    sync(&mut second, &mut repo).unwrap();
    second
        .execute(
            "UPDATE workspace_state SET data=json_set(data,'$.collections[0].name','Updated')",
            [],
        )
        .unwrap();
    sync(&mut second, &mut repo).unwrap();
    assert_eq!(repo.files[private_path], private_blob);
    let variables = |db: &Connection| {
        storage::read_workspace_data(db, false).unwrap().workspace["environments"][0]["variables"]
            .clone()
    };
    assert_eq!(variables(&second)[1]["value"], "local-b");
    input.action = Action::Preview;
    let preview = sync_workspace(&mut second, &mut repo, "test", "", &input, &mut key).unwrap();
    assert_eq!(preview["changes"][0]["direction"], "conflict");
    input.preview = Some(preview["preview"].as_str().unwrap().into());
    input.action = Action::Apply;
    input.choices.insert(private_path.into(), Side::Remote);
    sync_workspace(&mut second, &mut repo, "test", "", &input, &mut key).unwrap();
    let imported = variables(&second);
    assert_eq!(imported[1]["value"], "local-a");
    assert_eq!(imported[1]["isPrivate"], true);
    assert_eq!(imported[1]["id"], "token");

    second.execute("UPDATE workspace_state SET data=json_set(data,'$.environments[0].variables[1].value','local-only')", []).unwrap();
    sync(&mut second, &mut repo).unwrap();
    assert_eq!(repo.files[private_path], private_blob);
    input.action = Action::Preview;
    let resumed = sync_workspace(&mut second, &mut repo, "test", "", &input, &mut key).unwrap();
    assert_eq!(resumed["changes"][0]["direction"], "push");
    assert_eq!(resumed["changes"][0]["path"], private_path);
}

#[test]
fn saved_key_works_after_reopening_and_rejects_a_different_manifest_salt() {
    let mut db = database("desktop", json!([]));
    let mut repo = TestRepo::default();
    let mut input = options();
    let mut saved = None;
    let preview = sync_workspace(&mut db, &mut repo, "test", PASSWORD, &input, &mut saved).unwrap();
    let serialized = serde_json::to_vec(&saved).unwrap();
    assert!(!String::from_utf8_lossy(&serialized).contains(PASSWORD));
    let mut reopened: Option<SyncKey> = serde_json::from_slice(&serialized).unwrap();
    input.action = Action::Apply;
    input.preview = Some(preview["preview"].as_str().unwrap().into());
    sync_workspace(&mut db, &mut repo, "test", "", &input, &mut reopened).unwrap();
    let loaded = sync_workspace(&mut db, &mut repo, "test", "", &options(), &mut reopened).unwrap();
    assert_eq!(loaded["changes"], json!([]));
    assert!(sync_workspace(&mut db, &mut repo, "test", "", &options(), &mut None).is_err());
    let mut replacement = Some(SyncKey::derive(PASSWORD, [0; 16]).unwrap());
    assert!(sync_workspace(&mut db, &mut repo, "test", "", &options(), &mut replacement).is_err());
    let from_password = synchronize(&mut db, &mut repo, "test", PASSWORD, &options()).unwrap();
    assert_eq!(from_password["changes"], json!([]));
}

#[cfg(target_os = "windows")]
#[test]
fn windows_dpapi_credentials_are_device_local_and_scoped() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path(), &credentials::scope("Owner/Repo", "main"));
    let mut secrets = credentials::Credentials {
        token: "test-token-1".into(),
        key: Some(SyncKey::derive(PASSWORD, [7; 16]).unwrap()),
    };
    store.save(&secrets).unwrap();
    let file = std::fs::read_dir(root.path().join("sync-credentials"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let protected = std::fs::read(&file).unwrap();
    assert!(!String::from_utf8_lossy(&protected).contains("test-token-1"));
    let reopened = Store::new(root.path(), &credentials::scope("owner/repo", "main"));
    assert_eq!(reopened.load().unwrap().token, "test-token-1");
    let other = Store::new(root.path(), &credentials::scope("owner/repo", "Main"));
    assert!(other.load().unwrap().token.is_empty());
    secrets.token = "test-token-2".into();
    store.save(&secrets).unwrap();
    let new = reopened.load().unwrap();
    assert_eq!(new.token, "test-token-2");
    assert!(new.key.as_ref().unwrap().unlock(&[7; 16]).is_ok());
    std::fs::write(file, b"corrupt").unwrap();
    assert!(reopened.load().is_err());
    reopened.forget().unwrap();
    assert!(store.load().unwrap().token.is_empty());
}

#[test]
fn two_devices_merge_independent_edits_and_propagate_deletion() {
    let mut repo = TestRepo::default();
    let mut first = database(
        "local-a",
        json!([
            {"id":"r1","name":"Orders","url":"https://example.test/a","method":"POST","bodyType":"json","headers":[
                {"id":"auth","key":"Authorization","value":"Bearer local-a"}]},
            {"id":"r2","name":"Items","url":"https://example.test/b","method":"GET","bodyType":"none"}
        ]),
    );
    let mut second = database("local-b", json!([]));
    sync(&mut first, &mut repo).unwrap();
    assert!(
        !repo
            .files
            .values()
            .any(|data| data.contains("example.test") || data.contains("local-a"))
    );
    let first_blob = repo.files["reqly/requests/r1.json"].clone();
    let pulled = sync(&mut second, &mut repo).unwrap();
    assert_eq!(pulled["pulled"], 2);
    assert_eq!(repo.commits, 1);
    let data = storage::read_workspace_data(&second, false).unwrap();
    assert_eq!(
        data.workspace["collections"][0]["requests"][0]["headers"][0]["value"],
        ""
    );
    assert_eq!(
        data.workspace["environments"][0]["variables"][1]["value"],
        "local-b"
    );
    assert_eq!(data.workspace["proxy"]["password"], "local-b");
    second
        .execute("UPDATE request_index SET name='edited b' WHERE id='r2'", [])
        .unwrap();
    first
        .execute("UPDATE request_index SET name='edited a' WHERE id='r1'", [])
        .unwrap();
    sync(&mut second, &mut repo).unwrap();
    assert_eq!(repo.files["reqly/requests/r1.json"], first_blob);
    let merged = sync(&mut first, &mut repo).unwrap();
    assert_eq!(merged["pushed"], 1);
    assert_eq!(merged["pulled"], 1);
    let data = storage::read_workspace_data(&first, false).unwrap();
    let requests = &data.workspace["collections"][0]["requests"];
    assert_eq!(requests[0]["name"], "edited a");
    assert_eq!(requests[0]["headers"][0]["value"], "Bearer local-a");
    assert_eq!(requests[1]["name"], "edited b");
    first
        .execute("DELETE FROM request_index WHERE id='r2'", [])
        .unwrap();
    sync(&mut first, &mut repo).unwrap();
    sync(&mut second, &mut repo).unwrap();
    assert!(!repo.files.contains_key("reqly/requests/r2.json"));
    assert_eq!(
        second
            .query_row("SELECT COUNT(*) FROM request_index", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn conflict_stale_preview_and_failed_push_do_not_destroy_local_edits() {
    let mut repo = TestRepo::default();
    let mut db = database("local", json!([]));
    sync(&mut db, &mut repo).unwrap();
    let mut other = database("other", json!([]));
    sync(&mut other, &mut repo).unwrap();
    db.execute(
        "UPDATE workspace_state SET data=json_set(data,'$.collections[0].name','A')",
        [],
    )
    .unwrap();
    other
        .execute(
            "UPDATE workspace_state SET data=json_set(data,'$.collections[0].name','B')",
            [],
        )
        .unwrap();
    let mut input = options();
    let old = synchronize(&mut db, &mut repo, "test", PASSWORD, &input).unwrap();
    sync(&mut other, &mut repo).unwrap();
    input.action = Action::Apply;
    input.preview = Some(old["preview"].as_str().unwrap().into());
    assert!(
        synchronize(&mut db, &mut repo, "test", PASSWORD, &input)
            .unwrap_err()
            .contains("重新预览")
    );
    let preview = synchronize(&mut db, &mut repo, "test", PASSWORD, &options()).unwrap();
    assert_eq!(preview["changes"][0]["direction"], "conflict");
    input.preview = Some(preview["preview"].as_str().unwrap().into());
    assert!(synchronize(&mut db, &mut repo, "test", PASSWORD, &input).is_err());
    input
        .choices
        .insert("reqly/collections/group.json".into(), Side::Local);
    repo.fail = true;
    assert!(synchronize(&mut db, &mut repo, "test", PASSWORD, &input).is_err());
    assert_eq!(
        storage::read_workspace_data(&db, false).unwrap().workspace["collections"][0]["name"],
        "A"
    );
    repo.fail = false;
    input
        .choices
        .insert("reqly/collections/group.json".into(), Side::Remote);
    synchronize(&mut db, &mut repo, "test", PASSWORD, &input).unwrap();
    assert_eq!(
        storage::read_workspace_data(&db, false).unwrap().workspace["collections"][0]["name"],
        "B"
    );
    assert!(synchronize(&mut db, &mut repo, "test", "wrong-password-16", &options()).is_err());
    repo.files
        .insert("reqly/collections/group.json".into(), "invalid".into());
    assert!(synchronize(&mut db, &mut repo, "test", PASSWORD, &options()).is_err());
}
