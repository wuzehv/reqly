use crate::{
    backup,
    debug_proxy_server::{Capture, CertificateAuthority, Profile, Routes, Routing, Server},
    debug_proxy_trust, storage, system_proxy,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::Write,
    net::Ipv4Addr,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{AppHandle, Emitter, State};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle};

const CAPTURE_LIMIT: usize = 500;

#[derive(Default)]
pub struct Manager {
    running: Arc<Mutex<Option<Running>>>,
    captures: Arc<std::sync::Mutex<VecDeque<Arc<Capture>>>>,
    startup_error: Mutex<Option<String>>,
}

// The Windows updater clears Tauri resources before launching the installer and
// calling process::exit, which skips RunEvent::Exit. Normal exits already stop
// the listener before this guard is dropped.
#[cfg(windows)]
pub(crate) fn register_exit_cleanup(app: &AppHandle) {
    use tauri::Manager as _;

    struct ProxyCleanup(std::sync::Weak<Mutex<Option<Running>>>);
    impl tauri::Resource for ProxyCleanup {}
    impl Drop for ProxyCleanup {
        fn drop(&mut self) {
            if let Some(running) = self.0.upgrade()
                && let Ok(guard) = running.try_lock()
                && let Some(active) = guard.as_ref()
                && let Err(error) = system_proxy::clear(active.port)
            {
                eprintln!("更新时清理系统代理失败：{error}");
            }
        }
    }
    let manager = app.state::<Manager>();
    app.resources_table()
        .add(ProxyCleanup(Arc::downgrade(&manager.running)));
}

#[derive(Clone)]
struct CaptureWriter {
    app: AppHandle,
    captures: Arc<std::sync::Mutex<VecDeque<Arc<Capture>>>>,
}

fn summary(entry: &Capture) -> Value {
    json!({"id":entry.id,"profileName":entry.profile_name,"method":entry.method,"url":entry.url,
        "status":entry.status,"durationMs":entry.duration_ms,"ruleMatched":entry.rule_matched,
        "upstreamIp":entry.upstream_ip,"downgraded":entry.downgraded})
}

struct Running {
    profile: Profile,
    port: u16,
    listener: Arc<TcpListener>,
    routing: Routing,
    decrypt_all: tokio::sync::watch::Sender<bool>,
    system_proxy: Arc<AtomicBool>,
    certificate: Arc<CertificateAuthority>,
    task: JoinHandle<()>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub(crate) profile_id: String,
    pub(crate) address: String,
    pub(crate) system_proxy: bool,
}

impl Running {
    fn start(
        listener: TcpListener,
        port: u16,
        profile: Profile,
        routes: Routes,
        certificate: Arc<CertificateAuthority>,
        writer: CaptureWriter,
        decrypt_all: bool,
    ) -> Result<Self, String> {
        let server = Server::new(
            profile.clone(),
            routes,
            certificate.clone(),
            move |capture| {
                writer.record(capture);
            },
        )?;
        Ok(Self::spawn(
            Arc::new(listener),
            port,
            profile,
            certificate,
            server,
            decrypt_all,
        ))
    }

    fn spawn(
        listener: Arc<TcpListener>,
        port: u16,
        profile: Profile,
        certificate: Arc<CertificateAuthority>,
        server: Server,
        decrypt_all: bool,
    ) -> Self {
        let routing = server.routing();
        server.decrypt_all.send_replace(decrypt_all);
        let decrypt_all = server.decrypt_all.clone();
        let task = tokio::spawn(server.serve(listener.clone()));
        Self {
            listener,
            profile,
            port,
            routing,
            decrypt_all,
            system_proxy: Arc::new(AtomicBool::new(false)),
            certificate,
            task,
        }
    }

    fn status(&self) -> Status {
        Status {
            profile_id: self.profile.id.clone(),
            address: format!("http://{}:{}", Ipv4Addr::UNSPECIFIED, self.port),
            system_proxy: self.system_proxy.load(Ordering::Relaxed),
        }
    }

    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn bind_proxy_port(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
        .await
        .map_err(|error| format!("监听端口 {port} 失败：{error}"))
}

impl Manager {
    pub(crate) async fn configuration(
        &self,
        app: &AppHandle,
    ) -> Result<(u16, Vec<Profile>, Option<Status>), String> {
        let running = self.running.lock().await;
        let (port, profiles) = storage::load_debug_proxy_settings(app)?;
        let status = running
            .as_ref()
            .filter(|r| !r.task.is_finished())
            .map(Running::status);
        Ok((port, read_profiles(profiles)?, status))
    }

    pub(crate) fn capture_snapshot(&self) -> Result<Vec<Arc<Capture>>, String> {
        Ok(self
            .captures
            .lock()
            .map_err(|_| "抓包记录锁不可用")?
            .iter()
            .cloned()
            .collect())
    }

    pub(crate) async fn switch_profile(&self, app: &AppHandle, id: &str) -> Result<Status, String> {
        backup::ensure_no_pending_restore()?;
        let mut running = self.running.lock().await;
        let active = running
            .as_mut()
            .filter(|r| !r.task.is_finished())
            .ok_or("请先启动抓包代理")?;
        let (_, profile, routes) = saved_profile(app, Some(id))?;
        active.routing.send_replace((profile.clone(), routes));
        active.profile = profile;
        Ok(active.status())
    }

    // Serialize read-modify-write and the live route swap with listener changes.
    pub(crate) async fn edit_profiles<T>(
        &self,
        app: &AppHandle,
        edit: impl FnOnce(&mut Vec<Profile>) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut running = self.running.lock().await;
        let (port, data) = storage::load_debug_proxy_settings(app)?;
        let mut profiles = read_profiles(data)?;
        let result = edit(&mut profiles)?;
        save_profiles(app, &mut running, port, profiles)?;
        Ok(result)
    }

    pub(crate) async fn reload_profiles(&self, profiles: &Value) -> Result<(), String> {
        let profiles: Vec<Profile> =
            serde_json::from_value(profiles.clone()).map_err(|e| e.to_string())?;
        let mut running = self.running.lock().await;
        if let Some(active) = running.as_mut() {
            let next = profiles
                .into_iter()
                .find(|p| p.id == active.profile.id)
                .unwrap_or_else(Profile::direct);
            let routes = Routes::parse(&next, active.port)?;
            active.routing.send_replace((next.clone(), routes));
            active.profile = next;
        }
        Ok(())
    }

    fn writer(&self, app: &AppHandle) -> CaptureWriter {
        CaptureWriter {
            app: app.clone(),
            captures: self.captures.clone(),
        }
    }

    pub async fn client_proxy(&self, url: &str) -> Option<(String, Option<String>)> {
        let running = self.running.lock().await;
        let running = running
            .as_ref()
            .filter(|running| !running.task.is_finished())?;
        let address = format!("http://{}:{}", Ipv4Addr::LOCALHOST, running.port);
        let intercept = *running.decrypt_all.borrow()
            || url::Url::parse(url).is_ok_and(|url| running.routing.borrow().1.intercepts(&url));
        Some((
            address,
            intercept.then(|| running.certificate.certificate.clone()),
        ))
    }
}

impl CaptureWriter {
    fn record(&self, capture: Capture) {
        let entry = summary(&capture);
        let mut captures = self.captures.lock().unwrap_or_else(|err| err.into_inner());
        if captures.len() >= CAPTURE_LIMIT {
            captures.pop_front();
        }
        captures.push_back(Arc::new(capture));
        let _ = self
            .app
            .emit("debug-proxy-captures", json!({"entries": [entry]}));
    }
}

fn read_local_certificate(path: &Path) -> Result<Option<CertificateAuthority>, String> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map(Some)
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn local_certificate(app: &AppHandle) -> Result<CertificateAuthority, String> {
    let root = storage::app_data_dir(app)?;
    let path = root.join("debug-proxy-ca.json");
    if let Some(certificate) = read_local_certificate(&path)? {
        return Ok(certificate);
    }
    let ca = CertificateAuthority::generate()?;
    let content = serde_json::to_vec(&ca).map_err(|error| error.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(|error| error.to_string())?;
    file.write_all(&content)
        .map_err(|error| error.to_string())?;
    match file.persist_noclobber(&path) {
        Ok(_) => Ok(ca),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            read_local_certificate(&path)?.ok_or_else(|| "找不到本地根证书".into())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn prepare_legacy_upgrade(
    root: &Path,
) -> Result<(Arc<CertificateAuthority>, tempfile::NamedTempFile), String> {
    let path = root.join("debug-proxy-ca.json");
    let previous = read_local_certificate(&path)?.ok_or("找不到当前根证书")?;
    if !previous.missing_organization()? {
        return Err("当前根证书已包含组织名称，无需更新".into());
    }
    let next = CertificateAuthority::generate()?;
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut file, &next).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    Ok((Arc::new(next), file))
}

fn install_replacement(
    root: &Path,
    next: &CertificateAuthority,
    file: tempfile::NamedTempFile,
    install: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    install(&next.certificate)?;
    file.persist(root.join("debug-proxy-ca.json"))
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn upgrade_debug_proxy_certificate(
    app: AppHandle,
    manager: State<'_, Manager>,
    profile_id: Option<String>,
) -> Result<Status, String> {
    backup::ensure_no_pending_restore()?;
    let mut running = manager.running.lock().await;
    let root = storage::app_data_dir(&app)?;
    let (next, file) = prepare_legacy_upgrade(&root)?;
    // Keep the bound socket while the old server handles traffic during OS authorization.
    let (listener, port, profile, routes, decrypt_all, system_proxy) = match running.as_ref() {
        Some(active) if !active.task.is_finished() => (
            active.listener.clone(),
            active.port,
            active.profile.clone(),
            Routes::parse(&active.profile, active.port)?,
            *active.decrypt_all.borrow(),
            active.system_proxy.load(Ordering::Relaxed),
        ),
        _ => {
            let (port, profile, routes) = saved_profile(&app, profile_id.as_deref())?;
            (
                Arc::new(bind_proxy_port(port).await?),
                port,
                profile,
                routes,
                storage::load_decrypt_all(&app)?,
                false,
            )
        }
    };
    let writer = manager.writer(&app);
    let server = Server::new(profile.clone(), routes, next.clone(), move |capture| {
        writer.record(capture)
    })?;
    let candidate = next.clone();
    tauri::async_runtime::spawn_blocking(move || {
        install_replacement(&root, &candidate, file, |pem| {
            if debug_proxy_trust::STORE.is_some() {
                debug_proxy_trust::install(pem)?;
            }
            Ok(())
        })
    })
    .await
    .map_err(|error| error.to_string())??;
    if let Some(previous) = running.take() {
        previous.stop().await;
    }
    let active = Running::spawn(listener, port, profile, next, server, decrypt_all);
    active.system_proxy.store(system_proxy, Ordering::Relaxed);
    let status = active.status();
    *running = Some(active);
    *manager.startup_error.lock().await = None;
    Ok(status)
}

#[tauri::command]
pub async fn load_debug_proxy(
    app: AppHandle,
    manager: State<'_, Manager>,
) -> Result<Value, String> {
    let (port, profiles, status) = manager.configuration(&app).await?;
    let captures: Vec<_> = manager
        .capture_snapshot()?
        .iter()
        .map(|entry| summary(entry))
        .collect();
    let startup_error = if status.is_none() {
        manager.startup_error.lock().await.clone()
    } else {
        None
    };
    Ok(
        json!({ "port": port, "profiles": profiles, "captures": captures, "status": status, "startupError": startup_error, "systemProxySupported": system_proxy::SUPPORTED, "decryptAll":storage::load_decrypt_all(&app)? }),
    )
}

fn read_profiles(profiles: Vec<Value>) -> Result<Vec<Profile>, String> {
    profiles
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
}

pub(crate) fn validate_profiles(profiles: &[Value], port: u16) -> Result<(), String> {
    if profiles.len() > 30 {
        return Err("合并后超过 30 套代理配置".into());
    }
    for profile in read_profiles(profiles.to_vec())? {
        Routes::parse(&profile, port).map_err(|e| format!("{} · {e}", profile.name))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn load_debug_proxy_capture(
    manager: State<'_, Manager>,
    id: String,
) -> Result<Value, String> {
    let capture = manager
        .captures
        .lock()
        .map_err(|_| "抓包记录锁不可用")?
        .iter()
        .find(|capture| capture.id == id)
        .cloned()
        .ok_or("抓包记录已清除或过期")?;
    serde_json::to_value(capture.as_ref()).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_debug_proxy_capture_body(
    app: AppHandle,
    manager: State<'_, Manager>,
    id: String,
) -> Result<String, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};

    backup::ensure_no_pending_restore()?;
    let capture = manager
        .captures
        .lock()
        .map_err(|_| "抓包记录锁不可用")?
        .iter()
        .find(|capture| capture.id == id)
        .cloned()
        .ok_or("抓包记录已清除或过期")?;
    let (_, encoded) = capture
        .request_body
        .strip_prefix('[')
        .and_then(|body| body.split_once(" · Base64]\n"))
        .ok_or("抓包记录没有二进制请求体")?;
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|error| error.to_string())?;
    let dir = storage::active_data_dir(&app)?.join("attachments");
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let mut file = tempfile::Builder::new()
        .prefix("capture-")
        .suffix(".bin")
        .tempfile_in(dir)
        .map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())?;
    let (_, path) = file.keep().map_err(|error| error.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn save_debug_proxy_profiles(
    app: AppHandle,
    manager: State<'_, Manager>,
    profiles: Vec<Profile>,
    expected_profiles: Vec<Profile>,
) -> Result<(), String> {
    manager
        .edit_profiles(&app, |current| {
            if *current != expected_profiles {
                return Err("代理配置已在其他位置更新，请检查最新配置后重试".into());
            }
            *current = profiles;
            Ok(())
        })
        .await
}

fn save_profiles(
    app: &AppHandle,
    running: &mut Option<Running>,
    port: u16,
    profiles: Vec<Profile>,
) -> Result<(), String> {
    if profiles.len() > 30 {
        return Err("最多保存 30 套代理配置".into());
    }
    let mut ids = HashSet::new();
    let mut updated_routes = None;
    for profile in &profiles {
        if profile.id.is_empty() || profile.name.trim().is_empty() || !ids.insert(&profile.id) {
            return Err("代理配置须有名称和唯一标识".into());
        }
        let routes =
            Routes::parse(profile, port).map_err(|error| format!("{} · {error}", profile.name))?;
        if running.as_ref().is_some_and(|active| {
            !active.task.is_finished()
                && active.profile.id == profile.id
                && (active.profile.rules != profile.rules || active.profile.name != profile.name)
        }) {
            updated_routes = Some((profile.clone(), routes));
        }
    }
    if let Some(active) = running.as_ref() {
        if !active.profile.id.is_empty()
            && !profiles
                .iter()
                .any(|profile| profile.id == active.profile.id)
        {
            let next = Profile::direct();
            let routes = Routes::parse(&next, port)?;
            updated_routes = Some((next, routes));
        }
    }
    let profiles = profiles
        .into_iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    storage::save_debug_proxy_profiles(app, port, &profiles)?;
    if let (Some(active), Some((profile, routes))) = (running.as_mut(), updated_routes) {
        active.routing.send_replace((profile.clone(), routes));
        active.profile = profile;
    }
    Ok(())
}

#[tauri::command]
pub async fn save_debug_proxy_port(
    app: AppHandle,
    manager: State<'_, Manager>,
    port: u16,
) -> Result<Option<Status>, String> {
    if port == 0 {
        return Err("监听端口须为 1 至 65535".into());
    }
    let mut running = manager.running.lock().await;
    let (current_port, profiles) = storage::load_debug_proxy_settings(&app)?;
    if port == current_port {
        return Ok(running
            .as_ref()
            .filter(|active| !active.task.is_finished())
            .map(Running::status));
    }
    for profile in read_profiles(profiles)? {
        Routes::parse(&profile, port).map_err(|error| format!("{} · {error}", profile.name))?;
    }
    if let Some(active) = running.as_ref().filter(|active| !active.task.is_finished()) {
        let routes = Routes::parse(&active.profile, port)?;
        let using_system = system_proxy::enabled(active.port)?;
        let listener = bind_proxy_port(port).await?;
        let writer = manager.writer(&app);
        let replacement = Running::start(
            listener,
            port,
            active.profile.clone(),
            routes,
            active.certificate.clone(),
            writer,
            *active.decrypt_all.borrow(),
        )?;
        if using_system {
            replacement.system_proxy.store(true, Ordering::Relaxed);
            if let Err(error) = system_proxy::enable(port) {
                replacement.stop().await;
                return Err(error);
            }
        }
        if let Err(error) = storage::save_debug_proxy_port(&app, port) {
            let restored = if using_system {
                system_proxy::enable(active.port)
            } else {
                Ok(())
            };
            replacement.stop().await;
            restored?;
            return Err(error);
        }
        if let Some(previous) = running.replace(replacement) {
            previous.stop().await;
        }
    } else {
        storage::save_debug_proxy_port(&app, port)?;
        *running = None;
    }
    Ok(running.as_ref().map(Running::status))
}

#[tauri::command]
pub async fn start_debug_proxy(
    app: AppHandle,
    manager: State<'_, Manager>,
    profile_id: Option<String>,
) -> Result<Status, String> {
    let status = start_saved_profile(&app, &manager, profile_id.as_deref())
        .await?
        .ok_or("找不到代理配置")?;
    *manager.startup_error.lock().await = None;
    Ok(status)
}

pub(crate) async fn start_default(
    app: &AppHandle,
    manager: &Manager,
) -> Result<Option<Status>, String> {
    let result = start_saved_profile(app, manager, None).await;
    *manager.startup_error.lock().await = result.as_ref().err().cloned();
    result
}

fn saved_profile(
    app: &AppHandle,
    profile_id: Option<&str>,
) -> Result<(u16, Profile, Routes), String> {
    let (port, profiles) = storage::load_debug_proxy_settings(app)?;
    let profiles = read_profiles(profiles)?;
    let (profile, routes) = if let Some(id) = profile_id {
        let profile = profiles
            .into_iter()
            .find(|profile| profile.id == id)
            .ok_or("找不到代理配置")?;
        let routes = Routes::parse(&profile, port)?;
        (profile, routes)
    } else {
        profiles
            .into_iter()
            .find_map(|profile| {
                Routes::parse(&profile, port)
                    .ok()
                    .map(|routes| (profile, routes))
            })
            .unwrap_or_else(|| (Profile::direct(), Routes::default()))
    };
    Ok((port, profile, routes))
}

async fn start_saved_profile(
    app: &AppHandle,
    manager: &Manager,
    profile_id: Option<&str>,
) -> Result<Option<Status>, String> {
    backup::ensure_no_pending_restore()?;
    let mut running = manager.running.lock().await;
    if profile_id.is_none()
        && running
            .as_ref()
            .is_some_and(|active| !active.task.is_finished())
    {
        return Ok(running.as_ref().map(Running::status));
    }
    let (port, profile, routes) = saved_profile(app, profile_id)?;
    if let Some(active) = running
        .as_mut()
        .filter(|active| active.port == port && !active.task.is_finished())
    {
        active.routing.send_replace((profile.clone(), routes));
        active.profile = profile;
        return Ok(Some(active.status()));
    }
    let writer = manager.writer(app);
    let certificate = Arc::new(local_certificate(app)?);
    let listener = bind_proxy_port(port).await?;
    let active = Running::start(
        listener,
        port,
        profile,
        routes,
        certificate,
        writer,
        storage::load_decrypt_all(app)?,
    )?;
    let status = active.status();
    if let Some(previous) = running.replace(active) {
        previous.stop().await;
    }
    Ok(Some(status))
}

#[tauri::command]
pub fn get_debug_proxy_system_state(port: u16) -> Result<bool, String> {
    system_proxy::enabled(port)
}

#[tauri::command]
pub async fn set_debug_proxy_decryption(
    app: AppHandle,
    manager: State<'_, Manager>,
    enabled: bool,
) -> Result<(), String> {
    let running = manager.running.lock().await;
    storage::save_decrypt_all(&app, enabled)?;
    if let Some(active) = running.as_ref() {
        active.decrypt_all.send_if_modified(|mode| {
            if *mode == enabled {
                return false;
            }
            *mode = enabled;
            true
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn set_debug_proxy_system(
    manager: State<'_, Manager>,
    enabled: bool,
) -> Result<Status, String> {
    let running = manager.running.lock().await;
    let active = running
        .as_ref()
        .filter(|active| !active.task.is_finished())
        .ok_or("请先启动抓包代理")?;
    if enabled {
        system_proxy::enable(active.port)?;
    } else {
        system_proxy::clear(active.port)?;
    }
    active.system_proxy.store(enabled, Ordering::Relaxed);
    Ok(active.status())
}

#[tauri::command]
pub async fn stop_debug_proxy(manager: State<'_, Manager>) -> Result<(), String> {
    let mut running = manager.running.lock().await;
    if let Some(active) = running.as_ref() {
        system_proxy::clear(active.port)?;
    }
    if let Some(active) = running.take() {
        active.stop().await;
    }
    Ok(())
}

#[tauri::command]
pub async fn get_debug_proxy_mobile_certificate(
    manager: State<'_, Manager>,
) -> Result<Value, String> {
    let (port, certificate) = {
        let running = manager.running.lock().await;
        let active = running
            .as_ref()
            .filter(|active| !active.task.is_finished())
            .ok_or("请先启动抓包监听")?;
        (active.port, active.certificate.clone())
    };
    let der = debug_proxy_trust::certificate_der(&certificate.certificate)?;
    let fingerprint = debug_proxy_trust::fingerprint(&ring::digest::SHA256, der.as_ref());
    let mut ips: Vec<_> = crate::listener_ipv4_addresses()?
        .into_iter()
        .filter(Ipv4Addr::is_private)
        .collect();
    ips.sort_by_key(|ip| !ip.octets().starts_with(&[192, 168]));
    let addresses: Vec<_> = ips
        .into_iter()
        .map(|ip| format!("http://{ip}:{port}"))
        .collect();
    Ok(json!({
        "addresses": addresses,
        "path": crate::debug_proxy_server::CA_DOWNLOAD_PATH,
        "applePath": crate::debug_proxy_server::APPLE_PROFILE_PATH,
        "legacy": certificate.missing_organization()?,
        "fingerprint": fingerprint,
    }))
}

#[tauri::command]
pub async fn get_debug_proxy_certificate_status(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = storage::app_data_dir(&app)?.join("debug-proxy-ca.json");
        let (installed, legacy) = match read_local_certificate(&path)? {
            Some(ca) => (
                debug_proxy_trust::installed(&ca.certificate)?,
                ca.missing_organization()?,
            ),
            None => (false, false),
        };
        Ok(json!({ "installed": installed, "legacy": legacy, "store": debug_proxy_trust::STORE }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn install_debug_proxy_certificate(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = debug_proxy_trust::STORE.ok_or("此系统暂不支持从 Reqly 安装根证书")?;
        let certificate = local_certificate(&app)?;
        debug_proxy_trust::install(&certificate.certificate)?;
        Ok(json!({ "installed": true, "legacy": certificate.missing_organization()?, "store": store }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn clear_debug_proxy_captures(
    app: AppHandle,
    manager: State<'_, Manager>,
) -> Result<(), String> {
    let mut captures = manager.captures.lock().map_err(|_| "抓包记录锁不可用")?;
    captures.clear();
    app.emit("debug-proxy-captures", json!({"cleared":true}))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, DnType, KeyPair};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn download_root(port: u16) -> Vec<u8> {
        let mut stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        stream
            .write_all(
                format!(
                    "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n",
                    crate::debug_proxy_server::CA_DOWNLOAD_PATH
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut bytes = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            stream.read_to_end(&mut bytes),
        )
        .await
        .unwrap()
        .unwrap();
        let offset = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        bytes.split_off(offset)
    }

    #[tokio::test]
    async fn upgrading_legacy_root_preserves_listener_on_cancel_and_serves_new_ca_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("debug-proxy-ca.json");
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::CommonName, "Reqly Local Debug CA");
        let key = KeyPair::generate().unwrap();
        let old = params.self_signed(&key).unwrap().pem();
        fs::write(
            &path,
            json!({"certificate":old, "private_key":key.serialize_pem()}).to_string(),
        )
        .unwrap();
        let listener = Arc::new(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap());
        let port = listener.local_addr().unwrap().port();
        let start = |ca: Arc<CertificateAuthority>| {
            let server =
                Server::new(Profile::direct(), Routes::default(), ca.clone(), |_| {}).unwrap();
            Running::spawn(listener.clone(), port, Profile::direct(), ca, server, true)
        };
        let active = start(Arc::new(read_local_certificate(&path).unwrap().unwrap()));
        let (candidate, staged) = prepare_legacy_upgrade(dir.path()).unwrap();
        assert!(
            install_replacement(dir.path(), &candidate, staged, |_| Err("cancelled".into()))
                .is_err()
        );
        assert_eq!(
            read_local_certificate(&path).unwrap().unwrap().certificate,
            old
        );
        assert_eq!(
            download_root(port).await,
            debug_proxy_trust::certificate_der(&old).unwrap().as_ref()
        );
        let (candidate, staged) = prepare_legacy_upgrade(dir.path()).unwrap();
        install_replacement(dir.path(), &candidate, staged, |pem| {
            assert_ne!(pem, old);
            assert_eq!(
                read_local_certificate(&path).unwrap().unwrap().certificate,
                old
            );
            Ok(())
        })
        .unwrap();
        active.stop().await;
        let replacement = start(candidate.clone());
        assert_eq!(
            download_root(port).await,
            debug_proxy_trust::certificate_der(&candidate.certificate)
                .unwrap()
                .as_ref()
        );
        replacement.stop().await;
        let ca = read_local_certificate(&path).unwrap().unwrap();
        assert_ne!(ca.certificate, old);
        let params = CertificateParams::from_ca_cert_pem(&ca.certificate).unwrap();
        assert_eq!(
            params.distinguished_name.get(&DnType::OrganizationName),
            Some(&rcgen::DnValue::Utf8String("Reqly".into()))
        );
        assert!(prepare_legacy_upgrade(dir.path()).is_err());
        assert_eq!(
            read_local_certificate(&path).unwrap().unwrap().certificate,
            ca.certificate
        );
    }
}
