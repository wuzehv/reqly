use axum::body::{Body, Bytes};
use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use http::{
    HeaderMap, HeaderValue, Method, Request, Response, StatusCode, Version, uri::Authority,
};
use http_body::{Body as HttpBody, Frame, SizeHint};
use hyper::{
    body::Incoming,
    server::conn::{http1, http2},
    service::service_fn,
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{
        Client,
        connect::{HttpConnector, dns::Name},
    },
    rt::{TokioExecutor, TokioIo, TokioTimer},
};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    convert::Infallible,
    io::Read,
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use time::OffsetDateTime;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    task::JoinSet,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};
use tower_service::Service;
use url::{Host, Url};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CONNECTIONS: usize = 256;
pub(crate) const CA_DOWNLOAD_PATH: &str = "/.well-known/reqly/reqly-ca.crt";
pub(crate) const APPLE_PROFILE_PATH: &str = "/.well-known/reqly/reqly-ca.mobileconfig";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "deserialize_rules")]
    pub rules: String,
}

fn deserialize_rules<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    struct LegacyRule {
        source: String,
        target: String,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Rules {
        Text(String),
        Legacy(Vec<LegacyRule>),
    }
    Ok(match Rules::deserialize(deserializer)? {
        Rules::Text(text) => text,
        Rules::Legacy(rules) => rules
            .into_iter()
            .map(|rule| format!("{} {}", rule.source.trim(), rule.target.trim()))
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub created_at: u64,
    pub method: String,
    pub url: String,
    pub target: String,
    pub rule_matched: bool,
    pub upstream_ip: Option<String>,
    pub downgraded: bool,
    pub status: u16,
    pub duration_ms: u64,
    pub request_headers: Vec<(String, String)>,
    pub response_headers: Vec<(String, String)>,
    pub request_body: String,
    pub response_body: String,
    pub error: String,
}

#[derive(Deserialize, Serialize)]
pub struct CertificateAuthority {
    pub certificate: String,
    private_key: String,
}

impl CertificateAuthority {
    pub fn missing_organization(&self) -> Result<bool, String> {
        let params =
            CertificateParams::from_ca_cert_pem(&self.certificate).map_err(string_error)?;
        Ok(params
            .distinguished_name
            .get(&DnType::OrganizationName)
            .is_none())
    }

    pub fn generate() -> Result<Self, String> {
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::CommonName, "Reqly Local Debug CA");
        params
            .distinguished_name
            .push(DnType::OrganizationName, "Reqly");
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let key = KeyPair::generate().map_err(string_error)?;
        let cert = params.self_signed(&key).map_err(string_error)?;
        Ok(Self {
            certificate: cert.pem(),
            private_key: key.serialize_pem(),
        })
    }

    fn server_config(&self, host: &str, now: OffsetDateTime) -> Result<Arc<ServerConfig>, String> {
        let issuer_key = KeyPair::from_pem(&self.private_key).map_err(string_error)?;
        let issuer = CertificateParams::from_ca_cert_pem(&self.certificate)
            .and_then(|params| params.self_signed(&issuer_key))
            .map_err(string_error)?;
        let key = KeyPair::generate().map_err(string_error)?;
        let mut params = CertificateParams::new(vec![host.to_owned()]).map_err(string_error)?;
        params.not_before = now - time::Duration::minutes(5);
        params.not_after = now + time::Duration::days(90);
        params.use_authority_key_identifier_extension = true;
        params.distinguished_name.push(
            DnType::CommonName,
            if host.len() <= 64 {
                host
            } else {
                "Reqly Local Debug"
            },
        );
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        let certificate = params
            .signed_by(&key, &issuer, &issuer_key)
            .map_err(string_error)?;
        let mut config = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(string_error)?
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .map_err(string_error)?;
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(Arc::new(config))
    }
}

fn string_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

struct Route {
    line: usize,
    source: Url,
    target: Url,
    connect_ip: Option<IpAddr>,
}

#[derive(Default)]
pub struct Routes(Vec<Route>);

impl Profile {
    pub fn direct() -> Self {
        Self {
            id: String::new(),
            name: "直连".into(),
            rules: String::new(),
        }
    }
}

impl Routes {
    pub fn parse(profile: &Profile, port: u16) -> Result<Self, String> {
        let mut routes = Vec::new();
        let mut rule_count = 0;
        for (index, line) in profile.rules.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let invalid = |error: &str| format!("第 {} 行：{error}", index + 1);
            let mut fields = line
                .split_whitespace()
                .take_while(|word| !word.starts_with('#'));
            let (Some(source), Some(target), None) = (fields.next(), fields.next(), fields.next())
            else {
                return Err(invalid("请填写来源和目标，并用空格或 Tab 分隔"));
            };
            rule_count += 1;
            if rule_count > 100 {
                return Err("每套配置最多 100 条转发规则".into());
            }
            let expanded = rule_addresses(source, target).map_err(|error| invalid(&error))?;
            for (mut source, target, connect_ip) in expanded {
                let normalized_path = source.path().trim_end_matches('/').to_owned();
                source.set_path(&normalized_path);
                if routes.iter().any(|route: &Route| route.source == source) {
                    return Err(invalid(&format!("来源地址重复：{source}")));
                }
                if target.port_or_known_default() == Some(port)
                    && matches!(target.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
                {
                    return Err(invalid("目标地址不能指向代理的监听端口"));
                }
                routes.push(Route {
                    line: index + 1,
                    source,
                    target,
                    connect_ip,
                });
            }
        }
        routes.sort_by_key(|route| std::cmp::Reverse(route.source.path().len()));
        Ok(Self(routes))
    }

    #[cfg(test)]
    fn target(&self, url: &Url) -> Option<Url> {
        self.destination(url).map(|(target, _)| target)
    }

    fn destination(&self, url: &Url) -> Option<(Url, Option<IpAddr>)> {
        self.resolve(url).map(|(target, ip, _)| (target, ip))
    }

    pub(crate) fn resolve(&self, url: &Url) -> Option<(Url, Option<IpAddr>, usize)> {
        let route = self.0.iter().find(|route| {
            route.source.origin() == url.origin()
                && strip_path_prefix(url.path(), route.source.path()).is_some()
        })?;
        let mut target = route.target.clone();
        let suffix = strip_path_prefix(url.path(), route.source.path())?;
        if !suffix.is_empty() {
            target.set_path(&format!(
                "{}/{}",
                target.path().trim_end_matches('/'),
                suffix.trim_start_matches('/')
            ));
        }
        target.set_query(url.query());
        Some((target, route.connect_ip, route.line))
    }

    pub fn intercepts(&self, url: &Url) -> bool {
        self.0
            .iter()
            .any(|route| route.source.origin() == url.origin())
    }
}

fn rule_addresses(left: &str, right: &str) -> Result<Vec<(Url, Url, Option<IpAddr>)>, String> {
    let endpoint = |text: &str| {
        if text.contains("://") {
            parse_url(text)
        } else if text.starts_with('/') || text.contains('\\') {
            Err(format!("无效的地址：{text}"))
        } else if let Ok(ip @ IpAddr::V6(_)) = text.parse() {
            parse_url(&format!("http://[{ip}]"))
        } else {
            parse_url(&format!("http://{text}"))
        }
    };
    let ip = |url: &Url| match url.host() {
        Some(Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
        _ => None,
    };
    let a = endpoint(left)?;
    let b = endpoint(right)?;
    // Fully qualified URLs are ordered rewrites, including existing IP-to-domain rules.
    if left.contains("://") && right.contains("://") {
        return Ok(vec![(a, b, None)]);
    }
    let (domain, address, ip) = match (ip(&a), ip(&b)) {
        (Some(ip), None) => (right, left, ip),
        (None, Some(ip)) => (left, right, ip),
        _ => return Err("简写规则需要一个域名和一个 IP 地址".into()),
    };
    let schemes: &[&str] = if domain.contains("://") {
        &[domain.split_once("://").unwrap().0]
    } else {
        &["http", "https"]
    };
    schemes
        .iter()
        .map(|scheme| {
            let source = if domain.contains("://") {
                endpoint(domain)?
            } else {
                parse_url(&format!("{scheme}://{domain}"))?
            };
            let explicit = address.contains("://");
            let target = if explicit {
                endpoint(address)?
            } else {
                let address = if matches!(address.parse::<IpAddr>(), Ok(IpAddr::V6(_))) {
                    format!("[{address}]")
                } else {
                    address.to_owned()
                };
                let authority = address
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .parse::<Authority>()
                    .map_err(|_| format!("无效的 IP 地址：{address}"))?;
                let upstream_scheme = if authority.port_u16().is_none() {
                    "http"
                } else {
                    scheme
                };
                parse_url(&format!("{upstream_scheme}://{address}"))?
            };
            Ok((source, target, (!explicit).then_some(ip)))
        })
        .collect()
}

fn parse_url(input: &str) -> Result<Url, String> {
    let url = Url::parse(input.trim()).map_err(|_| format!("无效的地址：{input}"))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("规则地址须为 HTTP 或 HTTPS，可包含路径".into());
    }
    Ok(url)
}

fn strip_path_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let suffix = path.strip_prefix(prefix.trim_end_matches('/'))?;
    (suffix.is_empty() || suffix.starts_with('/')).then_some(suffix)
}

pub type Routing = watch::Sender<(Profile, Routes)>;
struct Tunnel {
    upgrade: hyper::upgrade::OnUpgrade,
    target: TunnelTarget,
    origin: Url,
    mode: watch::Receiver<bool>,
    routing: watch::Receiver<(Profile, Routes)>,
}

enum TunnelTarget {
    Capture(Url, Arc<ServerConfig>),
    Direct(TcpStream),
}

pub struct Server {
    routing: Routing,
    pub decrypt_all: watch::Sender<bool>,
    certificate: Arc<CertificateAuthority>,
    tls_configs: Mutex<HashMap<String, (OffsetDateTime, Arc<ServerConfig>)>>,
    client: Client<HttpsConnector<HttpConnector>, Body>,
    host_clients: Mutex<HashMap<IpAddr, Client<HttpsConnector<HttpConnector<FixedIp>>, Body>>>,
    on_capture: Arc<dyn Fn(Capture) + Send + Sync>,
}

#[derive(Clone)]
struct FixedIp(IpAddr);

impl Service<Name> for FixedIp {
    type Response = std::iter::Once<SocketAddr>;
    type Error = std::io::Error;
    type Future = std::future::Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Name) -> Self::Future {
        std::future::ready(Ok(std::iter::once(SocketAddr::new(self.0, 0))))
    }
}

macro_rules! upstream_client {
    ($tcp:expr) => {{
        let mut tcp = $tcp;
        tcp.enforce_http(false);
        tcp.set_connect_timeout(Some(Duration::from_secs(5)));
        tcp.set_nodelay(true);
        let connector = HttpsConnectorBuilder::new()
            .with_provider_and_platform_verifier(
                tokio_rustls::rustls::crypto::ring::default_provider(),
            )
            .map_err(string_error)?
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .wrap_connector(tcp);
        Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_max_idle_per_host(16)
            .pool_idle_timeout(Duration::from_secs(60))
            .build(connector)
    }};
}

impl Server {
    pub fn new(
        profile: Profile,
        routes: Routes,
        certificate: Arc<CertificateAuthority>,
        on_capture: impl Fn(Capture) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let client = upstream_client!(HttpConnector::new());
        Ok(Self {
            routing: watch::channel((profile, routes)).0,
            decrypt_all: watch::channel(false).0,
            certificate,
            tls_configs: Mutex::default(),
            client,
            host_clients: Mutex::default(),
            on_capture: Arc::new(on_capture),
        })
    }

    fn host_client(
        &self,
        ip: IpAddr,
    ) -> Result<Client<HttpsConnector<HttpConnector<FixedIp>>, Body>, String> {
        let mut clients = self.host_clients.lock().map_err(string_error)?;
        if let Some(client) = clients.get(&ip) {
            return Ok(client.clone());
        }
        if clients.len() >= 100 {
            clients.clear();
        }
        let client = upstream_client!(HttpConnector::new_with_resolver(FixedIp(ip)));
        clients.insert(ip, client.clone());
        Ok(client)
    }

    pub fn routing(&self) -> Routing {
        self.routing.clone()
    }

    pub async fn serve(self, listener: impl Into<Arc<TcpListener>>) {
        let listener = listener.into();
        let Ok(address) = listener.local_addr() else {
            return;
        };
        let port = address.port();
        let server = Arc::new(self);
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                Some(_) = connections.join_next(), if !connections.is_empty() => {}
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { return };
                    let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
                    let _ = stream.set_nodelay(true);
                    let local = stream.local_addr().ok();
                    let server = server.clone();
                    connections.spawn(async move {
                        let _slot = slot;
                        let (tunnel_sender, mut tunnel_receiver) = tokio::sync::mpsc::channel(1);
                        let service = service_fn(|mut request: Request<Incoming>| {
                            let server = server.clone();
                            let tunnel_sender = tunnel_sender.clone();
                            async move {
                                let response = if is_ca_download(&request, local) {
                                    server.download_certificate(&request)
                                } else if request.method() == Method::CONNECT {
                                    server.connect(&mut request, tunnel_sender, port).await
                                } else {
                                    server.forward(request, None).await
                                };
                                Ok::<_, Infallible>(response)
                            }
                        });
                        let connection = http1::Builder::new()
                            .timer(hyper_util::rt::TokioTimer::new())
                            .serve_connection(TokioIo::new(stream), service)
                            .with_upgrades();
                        let _ = connection.await;
                        drop(tunnel_sender);
                        if let Some(tunnel) = tunnel_receiver.recv().await {
                            server.serve_current_tunnel(tunnel).await;
                        }
                    });
                }
            }
        }
    }

    fn download_certificate<B>(&self, request: &Request<B>) -> Response<Body> {
        let Ok(der) = crate::debug_proxy_trust::certificate_der(&self.certificate.certificate)
        else {
            return plain(StatusCode::INTERNAL_SERVER_ERROR, "无法读取根证书");
        };
        let apple = request.uri().path() == APPLE_PROFILE_PATH;
        let (mime, filename, contents) = if apple {
            (
                "application/x-apple-aspen-config",
                "reqly-ca.mobileconfig",
                apple_ca_profile(der.as_ref()),
            )
        } else {
            (
                "application/x-x509-ca-cert",
                "reqly-ca.crt",
                der.as_ref().to_vec(),
            )
        };
        Response::builder()
            .header(http::header::CONTENT_TYPE, mime)
            .header(
                http::header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{filename}\""),
            )
            .header(http::header::CONTENT_LENGTH, contents.len())
            .header(http::header::CACHE_CONTROL, "no-store")
            .body(if request.method() == Method::HEAD {
                Body::empty()
            } else {
                Body::from(contents)
            })
            .expect("valid certificate response")
    }

    async fn connect(
        &self,
        request: &mut Request<Incoming>,
        sender: tokio::sync::mpsc::Sender<Tunnel>,
        listener_port: u16,
    ) -> Response<Body> {
        let Some(authority) = request.uri().authority() else {
            return plain(StatusCode::BAD_REQUEST, "CONNECT 地址无效");
        };
        let Ok(origin) = parse_url(&format!("https://{authority}")) else {
            return plain(StatusCode::BAD_REQUEST, "CONNECT 地址无效");
        };
        let mut mode = self.decrypt_all.subscribe();
        let mut routing = self.routing.subscribe();
        let allowed =
            *mode.borrow_and_update() || routing.borrow_and_update().1.intercepts(&origin);
        let host = authority.host().trim_matches(['[', ']']);
        let target = if allowed {
            match self.tls_config(host) {
                Ok(tls) => TunnelTarget::Capture(origin.clone(), tls),
                Err(_) => return plain(StatusCode::BAD_GATEWAY, "生成 HTTPS 证书失败"),
            }
        } else {
            let started = Instant::now();
            let (profile_id, profile_name) = {
                let config = self.routing.borrow();
                (config.0.id.clone(), config.0.name.clone())
            };
            let port = authority.port_u16().unwrap_or(443);
            let connection = tokio::time::timeout(TIMEOUT, async {
                let addresses = tokio::net::lookup_host((host, port)).await?;
                let addresses: Vec<_> = addresses
                    .filter(|address| !address.ip().is_loopback() || port != listener_port)
                    .collect();
                TcpStream::connect(addresses.as_slice()).await
            })
            .await;
            let (status, error) = match &connection {
                Ok(Ok(_)) => (StatusCode::OK, String::new()),
                Ok(Err(error)) => (StatusCode::BAD_GATEWAY, error.to_string()),
                Err(_) => (StatusCode::GATEWAY_TIMEOUT, "连接 HTTPS 目标超时".into()),
            };
            (self.on_capture)(Capture {
                id: uuid::Uuid::new_v4().to_string(),
                profile_id,
                profile_name,
                created_at: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                method: "CONNECT".into(),
                url: origin.to_string(),
                target: authority.to_string(),
                rule_matched: false,
                upstream_ip: connection
                    .as_ref()
                    .ok()
                    .and_then(|result| result.as_ref().ok())
                    .and_then(|stream| stream.peer_addr().ok())
                    .map(|address| address.ip().to_string()),
                downgraded: false,
                status: status.as_u16(),
                duration_ms: started.elapsed().as_millis() as u64,
                request_headers: capture_headers(request.headers()),
                response_headers: Vec::new(),
                request_body: String::new(),
                response_body: String::new(),
                error: error.clone(),
            });
            match connection {
                Ok(Ok(stream)) => TunnelTarget::Direct(stream),
                _ => return plain(status, &error),
            }
        };
        if sender
            .send(Tunnel {
                upgrade: hyper::upgrade::on(request),
                target,
                origin,
                mode,
                routing,
            })
            .await
            .is_err()
        {
            return plain(StatusCode::BAD_GATEWAY, "建立 HTTPS 连接失败");
        }
        Response::new(Body::empty())
    }

    fn tls_config(&self, host: &str) -> Result<Arc<ServerConfig>, String> {
        let mut configs = self.tls_configs.lock().map_err(string_error)?;
        let now = OffsetDateTime::now_utc();
        if let Some((issued, config)) = configs.get(host)
            && now >= *issued - time::Duration::minutes(5)
            && now < *issued + time::Duration::days(89)
        {
            return Ok(config.clone());
        }
        let config = self.certificate.server_config(host, now)?;
        if configs.len() == 100 {
            configs.clear();
        }
        configs.insert(host.to_owned(), (now, config.clone()));
        Ok(config)
    }

    async fn serve_current_tunnel(self: &Arc<Self>, tunnel: Tunnel) {
        let Tunnel {
            upgrade,
            target,
            origin,
            mut mode,
            mut routing,
        } = tunnel;
        let intercepted = matches!(target, TunnelTarget::Capture(..));
        let mode_changed = async {
            loop {
                let changed = tokio::select! {
                    result = mode.changed() => result,
                    result = routing.changed() => result,
                };
                let intercept =
                    *mode.borrow_and_update() || routing.borrow_and_update().1.intercepts(&origin);
                if changed.is_err() || intercept != intercepted {
                    break;
                }
            }
        };
        tokio::select! {
            biased;
            _ = mode_changed => {}
            _ = self.serve_tunnel(upgrade, target) => {}
        }
    }

    async fn serve_tunnel(
        self: &Arc<Self>,
        upgrade: hyper::upgrade::OnUpgrade,
        target: TunnelTarget,
    ) {
        let Ok(Ok(upgraded)) = tokio::time::timeout(TIMEOUT, upgrade).await else {
            return;
        };
        let (origin, tls) = match target {
            TunnelTarget::Capture(origin, tls) => (origin, tls),
            TunnelTarget::Direct(mut upstream) => {
                let _ =
                    tokio::io::copy_bidirectional(&mut TokioIo::new(upgraded), &mut upstream).await;
                return;
            }
        };
        let Ok(Ok(stream)) = tokio::time::timeout(
            TIMEOUT,
            TlsAcceptor::from(tls).accept(TokioIo::new(upgraded)),
        )
        .await
        else {
            return;
        };
        let server = Arc::clone(self);
        let origin = Arc::new(origin);
        let service = service_fn(move |request| {
            let server = Arc::clone(&server);
            let origin = Arc::clone(&origin);
            async move { Ok::<_, Infallible>(server.forward(request, Some(&origin)).await) }
        });
        let negotiated_h2 = stream.get_ref().1.alpn_protocol() == Some(b"h2");
        let io = TokioIo::new(stream);
        if negotiated_h2 {
            let _ = http2::Builder::new(TokioExecutor::new())
                .serve_connection(io, service)
                .await;
        } else {
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .serve_connection(io, service)
                .await;
        }
    }

    async fn forward(&self, request: Request<Incoming>, tunnel: Option<&Url>) -> Response<Body> {
        let started = Instant::now();
        let (mut parts, body) = request.into_parts();
        let url = match request_url(&parts, tunnel) {
            Ok(url) => url,
            Err(error) => return plain(StatusCode::BAD_REQUEST, &error),
        };
        let (profile_id, profile_name, target) = {
            let config = self.routing.borrow();
            (
                config.0.id.clone(),
                config.0.name.clone(),
                config.1.destination(&url),
            )
        };
        let rule_matched = target.is_some();
        let (target, connect_ip) = target.unwrap_or_else(|| (url.clone(), None));
        let mut capture = Capture {
            id: uuid::Uuid::new_v4().to_string(),
            profile_id,
            profile_name,
            created_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            method: parts.method.to_string(),
            url: url.to_string(),
            target: target.to_string(),
            rule_matched,
            upstream_ip: None,
            downgraded: url.scheme() == "https" && target.scheme() == "http",
            status: 0,
            duration_ms: 0,
            request_headers: capture_headers(&parts.headers),
            response_headers: Vec::new(),
            request_body: String::new(),
            response_body: String::new(),
            error: String::new(),
        };
        let mut upstream_url = target;
        if connect_ip.is_some() {
            // The connector selects the IP; the logical host supplies TLS SNI and certificate identity.
            if upstream_url.set_host(url.host_str()).is_err() {
                return self.finish_error(
                    capture,
                    started,
                    StatusCode::BAD_GATEWAY,
                    "目标域名无效",
                );
            }
        }
        let Ok(uri) = upstream_url.as_str().parse() else {
            return self.finish_error(capture, started, StatusCode::BAD_GATEWAY, "目标地址无效");
        };
        let request_encoding = encoding(&parts.headers);
        let request_preview = Arc::new(Mutex::new(Preview::default()));
        let downstream_version = parts.version;
        parts.uri = uri;
        parts.version = Version::HTTP_11;
        strip_hop_headers(&mut parts.headers);
        if connect_ip.is_none() {
            parts.headers.remove(http::header::HOST);
        }
        parts.extensions.clear();
        let body = Body::new(ObservedBody::request(
            Body::new(body),
            request_preview.clone(),
        ));
        let request = Request::from_parts(parts, body);
        let upstream = if let Some(ip) = connect_ip {
            match self.host_client(ip) {
                Ok(client) => client.request(request),
                Err(error) => {
                    return self.finish_error(capture, started, StatusCode::BAD_GATEWAY, error);
                }
            }
        } else {
            self.client.request(request)
        };
        let response = match tokio::time::timeout(TIMEOUT, upstream).await {
            Ok(Ok(response)) => response,
            result => {
                capture.request_body = read_preview(&request_preview, &request_encoding);
                let (status, error) = match result {
                    Ok(Err(error)) => {
                        let mut message = format!(
                            "连接上游 {} 失败：{error}",
                            upstream_url.origin().ascii_serialization()
                        );
                        let mut cause = std::error::Error::source(&error);
                        while let Some(detail) = cause {
                            message.push_str(&format!("：{detail}"));
                            cause = detail.source();
                        }
                        (StatusCode::BAD_GATEWAY, message)
                    }
                    Err(_) => (StatusCode::GATEWAY_TIMEOUT, "等待上游响应头超时".into()),
                    Ok(Ok(_)) => unreachable!(),
                };
                return self.finish_error(capture, started, status, error);
            }
        };
        let (mut parts, body) = response.into_parts();
        capture.upstream_ip = parts
            .extensions
            .get::<hyper_util::client::legacy::connect::HttpInfo>()
            .map(|info| info.remote_addr().ip().to_string())
            .or_else(|| connect_ip.map(|ip| ip.to_string()));
        parts.version = downstream_version;
        strip_hop_headers(&mut parts.headers);
        parts.extensions.clear();
        capture.status = parts.status.as_u16();
        capture.response_headers = capture_headers(&parts.headers);
        let response_encoding = encoding(&parts.headers);
        let on_capture = self.on_capture.clone();
        let observed = ObservedBody::response(Body::new(body), move |preview, error| {
            capture.duration_ms = started.elapsed().as_millis() as u64;
            capture.request_body = read_preview(&request_preview, &request_encoding);
            capture.response_body = preview.render(&response_encoding);
            capture.error = error;
            on_capture(capture);
        });
        Response::from_parts(parts, Body::new(observed))
    }

    fn finish_error(
        &self,
        mut capture: Capture,
        started: Instant,
        status: StatusCode,
        message: impl Into<String>,
    ) -> Response<Body> {
        capture.error = message.into();
        let response = plain(status, &capture.error);
        capture.status = status.as_u16();
        capture.response_headers = capture_headers(response.headers());
        capture.duration_ms = started.elapsed().as_millis() as u64;
        (self.on_capture)(capture);
        response
    }
}

fn apple_ca_profile(der: &[u8]) -> Vec<u8> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    // The same CA keeps its profile identity across downloads, including legacy CAs
    // without an organization in the X.509 subject.
    let hash = ring::digest::digest(&ring::digest::SHA256, der);
    let profile_id =
        uuid::Builder::from_custom_bytes(hash.as_ref()[..16].try_into().unwrap()).into_uuid();
    let payload_id =
        uuid::Builder::from_custom_bytes(hash.as_ref()[16..].try_into().unwrap()).into_uuid();
    let certificate = STANDARD.encode(der);
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>PayloadType</key><string>Configuration</string>
  <key>PayloadVersion</key><integer>1</integer>
  <key>PayloadIdentifier</key><string>com.wms.reqly.ca.{profile_id}</string>
  <key>PayloadUUID</key><string>{profile_id}</string>
  <key>PayloadDisplayName</key><string>Reqly Local Debug CA</string>
  <key>PayloadOrganization</key><string>Reqly</string>
  <key>PayloadDescription</key><string>Reqly HTTPS 调试根证书</string>
  <key>PayloadContent</key><array><dict>
    <key>PayloadType</key><string>com.apple.security.root</string>
    <key>PayloadVersion</key><integer>1</integer>
    <key>PayloadIdentifier</key><string>com.wms.reqly.ca.{profile_id}.root</string>
    <key>PayloadUUID</key><string>{payload_id}</string>
    <key>PayloadDisplayName</key><string>Reqly Local Debug CA</string>
    <key>PayloadOrganization</key><string>Reqly</string>
    <key>PayloadCertificateFileName</key><string>reqly-ca.cer</string>
    <key>PayloadContent</key><data>{certificate}</data>
  </dict></array>
</dict></plist>"#).into_bytes()
}

fn is_ca_download<B>(request: &Request<B>, local: Option<SocketAddr>) -> bool {
    let uri = request.uri();
    if !matches!(uri.path(), CA_DOWNLOAD_PATH | APPLE_PROFILE_PATH)
        || !matches!(*request.method(), Method::GET | Method::HEAD)
    {
        return false;
    }
    let Some(local) = local else { return false };
    // Browsers use an absolute URI when the phone already has its HTTP proxy configured.
    let authority = uri.authority().cloned().or_else(|| {
        request
            .headers()
            .get(http::header::HOST)?
            .to_str()
            .ok()?
            .parse::<Authority>()
            .ok()
    });
    uri.scheme_str().is_none_or(|scheme| scheme == "http")
        && authority.is_some_and(|host| {
            host.port_u16().unwrap_or(80) == local.port()
                && host.host().parse::<IpAddr>().ok() == Some(local.ip())
        })
}

fn request_url(parts: &http::request::Parts, tunnel: Option<&Url>) -> Result<Url, String> {
    if let Some(origin) = tunnel {
        if parts.method == Method::CONNECT {
            return Err("HTTPS 隧道内的请求地址无效".into());
        }
        if parts.version == Version::HTTP_2 {
            let Some(authority) = parts.uri.authority() else {
                return Err("HTTPS 隧道内缺少请求域名".into());
            };
            if parts.uri.scheme_str() != Some("https") {
                return Err("HTTPS 隧道内的请求协议无效".into());
            }
            if parse_url(&format!("https://{authority}"))?.origin() != origin.origin() {
                return Err("请求域名与 HTTPS 隧道不一致".into());
            }
        } else if parts.uri.authority().is_some() {
            return Err("HTTPS 隧道内的请求地址无效".into());
        }
        if let Some(host) = parts.headers.get(http::header::HOST) {
            let authority = host
                .to_str()
                .map_err(string_error)?
                .parse::<Authority>()
                .map_err(string_error)?;
            let host_url = parse_url(&format!("https://{authority}"))?;
            if host_url.origin() != origin.origin() {
                return Err("请求域名与 HTTPS 隧道不一致".into());
            }
        }
        // Construct an absolute URL without letting a leading // change the authority.
        let path = parts
            .uri
            .path_and_query()
            .map(|part| part.as_str())
            .unwrap_or("/");
        if !path.starts_with('/') {
            return Err("HTTPS 请求路径无效".into());
        }
        return Url::parse(&format!("{}{path}", origin.origin().ascii_serialization()))
            .map_err(string_error);
    }
    let url = Url::parse(&parts.uri.to_string())
        .map_err(|_| "请将客户端配置为使用 HTTP 代理".to_string())?;
    if url.scheme() != "http"
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("HTTP 请求地址无效".into());
    }
    Ok(url)
}

fn plain(status: StatusCode, message: &str) -> Response<Body> {
    let mut response = Response::new(Body::from(message.to_owned()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn body_text(bytes: Vec<u8>) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    String::from_utf8(bytes).unwrap_or_else(|error| {
        format!(
            "[二进制内容 · Base64]\n{}",
            STANDARD.encode(error.into_bytes())
        )
    })
}

fn encoding(headers: &HeaderMap) -> String {
    headers
        .get_all(http::header::CONTENT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join(",")
        .to_ascii_lowercase()
}

#[derive(Default)]
struct Preview {
    bytes: Vec<u8>,
}

impl Preview {
    fn append(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    fn render(self, encoding: &str) -> String {
        if self.bytes.is_empty() {
            return String::new();
        }
        let mut data = self.bytes.as_slice();
        let mut decoded = Vec::new();
        let mut did_decode = false;
        for coding in encoding.rsplit(',').map(str::trim) {
            let mut next = Vec::new();
            let result = match coding {
                "" | "identity" => continue,
                "gzip" | "x-gzip" => MultiGzDecoder::new(data).read_to_end(&mut next),
                "br" => brotli_decompressor::Decompressor::new(data, 4096).read_to_end(&mut next),
                "deflate" => ZlibDecoder::new(data).read_to_end(&mut next).or_else(|_| {
                    next.clear();
                    DeflateDecoder::new(data).read_to_end(&mut next)
                }),
                _ => return encoded_body(encoding, &self.bytes),
            };
            if result.is_err() {
                return encoded_body(encoding, &self.bytes);
            }
            decoded = next;
            data = &decoded;
            did_decode = true;
        }
        body_text(if did_decode { decoded } else { self.bytes })
    }
}

fn encoded_body(encoding: &str, bytes: &[u8]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    format!("[{encoding} · Base64]\n{}", STANDARD.encode(bytes))
}

fn read_preview(preview: &Mutex<Preview>, encoding: &str) -> String {
    preview.lock().map_or_else(
        |_| String::new(),
        |mut preview| std::mem::take(&mut *preview).render(encoding),
    )
}

type FinishCapture = Box<dyn FnOnce(Preview, String) + Send>;

struct ObservedBody {
    body: Pin<Box<Body>>,
    request_preview: Option<Arc<Mutex<Preview>>>,
    response_preview: Preview,
    finish: Option<FinishCapture>,
}

impl ObservedBody {
    fn request(body: Body, preview: Arc<Mutex<Preview>>) -> Self {
        Self {
            body: Box::pin(body),
            request_preview: Some(preview),
            response_preview: Preview::default(),
            finish: None,
        }
    }

    fn response(body: Body, finish: impl FnOnce(Preview, String) + Send + 'static) -> Self {
        let mut observed = Self {
            body: Box::pin(body),
            request_preview: None,
            response_preview: Preview::default(),
            finish: Some(Box::new(finish)),
        };
        if observed.body.is_end_stream() {
            observed.complete(String::new());
        }
        observed
    }

    fn complete(&mut self, error: String) {
        if let Some(finish) = self.finish.take() {
            finish(std::mem::take(&mut self.response_preview), error);
        }
    }
}

impl HttpBody for ObservedBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let result = self.body.as_mut().poll_frame(cx);
        match &result {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(bytes) = frame.data_ref() {
                    if let Some(preview) = &self.request_preview {
                        if let Ok(mut preview) = preview.lock() {
                            preview.append(bytes);
                        }
                    } else {
                        self.response_preview.append(bytes);
                    }
                }
                if self.body.is_end_stream() {
                    self.complete(String::new());
                }
            }
            Poll::Ready(Some(Err(error))) => self.complete(error.to_string()),
            Poll::Ready(None) => self.complete(String::new()),
            Poll::Pending => {}
        }
        result
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl Drop for ObservedBody {
    fn drop(&mut self) {
        if self.finish.is_some() {
            let error = if self.body.is_end_stream() || self.body.size_hint().exact() == Some(0) {
                ""
            } else {
                "响应传输中断"
            };
            self.complete(error.into());
        }
    }
}

fn capture_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| (name.to_string(), body_text(value.as_bytes().to_vec())))
        .collect()
}

fn strip_hop_headers(headers: &mut HeaderMap) {
    let named = headers
        .get_all(http::header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| name.trim().parse::<http::HeaderName>().ok())
        .collect::<Vec<_>>();
    for name in named {
        headers.remove(name);
    }
    for name in [
        "connection",
        "proxy-connection",
        "proxy-authenticate",
        "proxy-authorization",
        "keep-alive",
        "transfer-encoding",
        "te",
        "trailer",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use curl::easy::{Easy, SslOpt};
    use std::{future::Future, net::SocketAddr};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::{
        TlsConnector,
        rustls::{
            ClientConfig, RootCertStore,
            pki_types::{CertificateDer, ServerName, pem::PemObject},
        },
    };

    #[tokio::test]
    async fn mobile_certificate_endpoint_serves_only_the_active_public_ca() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let ca = Arc::new(CertificateAuthority::generate().unwrap());
        let expected = CertificateDer::from_pem_slice(ca.certificate.as_bytes()).unwrap();
        let (tx, mut captures) = tokio::sync::mpsc::unbounded_channel();
        let server = Server::new(Profile::direct(), Routes::default(), ca, move |capture| {
            tx.send(capture).unwrap();
        })
        .unwrap();
        let proxy = tokio::spawn(server.serve(listener));
        for (method, prefix, path) in [
            ("GET", String::new(), CA_DOWNLOAD_PATH),
            ("GET", format!("http://{address}"), CA_DOWNLOAD_PATH),
            ("HEAD", String::new(), CA_DOWNLOAD_PATH),
            ("GET", String::new(), APPLE_PROFILE_PATH),
            ("GET", format!("http://{address}"), APPLE_PROFILE_PATH),
        ] {
            let mut stream = TcpStream::connect(address).await.unwrap();
            stream.write_all(format!("{method} {prefix}{path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut response = Vec::new();
            tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut response))
                .await
                .unwrap()
                .unwrap();
            let split = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let headers = String::from_utf8_lossy(&response[..split]).to_ascii_lowercase();
            assert!(headers.starts_with("http/1.1 200"));
            assert!(headers.contains("cache-control: no-store"));
            let body = &response[split + 4..];
            if path == APPLE_PROFILE_PATH {
                use base64::{Engine, engine::general_purpose::STANDARD};
                assert!(headers.contains("content-type: application/x-apple-aspen-config"));
                let profile = std::str::from_utf8(body).unwrap();
                assert!(profile.contains("<key>PayloadOrganization</key><string>Reqly</string>"));
                assert!(profile.contains(&format!(
                    "<data>{}</data>",
                    STANDARD.encode(expected.as_ref())
                )));
                assert!(!profile.contains("PRIVATE KEY"));
                continue;
            }
            assert!(headers.contains("content-type: application/x-x509-ca-cert"));
            if method == "HEAD" {
                assert!(body.is_empty());
            } else {
                assert_eq!(body, expected.as_ref());
            }
        }
        assert!(captures.try_recv().is_err());
        let unrelated = Request::get(format!("http://example.test{CA_DOWNLOAD_PATH}"))
            .body(())
            .unwrap();
        assert!(!is_ca_download(&unrelated, Some(address)));
        proxy.abort();
    }

    #[tokio::test]
    async fn multiplexes_intercepted_https_requests_over_one_h2_connection() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let router = axum::Router::new().fallback(move |request: Request<Body>| {
            let barrier = barrier.clone();
            async move {
                barrier.wait().await;
                request.uri().to_string()
            }
        });
        let profile = profile(&format!(
            "http://{}/internal",
            upstream.local_addr().unwrap()
        ));
        let upstream_task = tokio::spawn(async move { axum::serve(upstream, router).await });
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let routes = Routes::parse(&profile, address.port()).unwrap();
        let ca = Arc::new(CertificateAuthority::generate().unwrap());
        let (sender, mut captures) = tokio::sync::mpsc::unbounded_channel();
        let server = Server::new(profile, routes, ca.clone(), move |capture| {
            let _ = sender.send(capture);
        })
        .unwrap();
        let proxy_task = tokio::spawn(server.serve(listener));

        tokio::time::timeout(Duration::from_secs(5), async {
            let mut stream = TcpStream::connect(address).await.unwrap();
            stream
                .write_all(b"CONNECT debug.example.test:443 HTTP/1.1\r\nHost: debug.example.test:443\r\n\r\n")
                .await
                .unwrap();
            let mut reply = Vec::new();
            while !reply.ends_with(b"\r\n\r\n") {
                reply.push(stream.read_u8().await.unwrap());
            }
            assert!(reply.starts_with(b"HTTP/1.1 200"));

            let mut roots = RootCertStore::empty();
            roots.add(CertificateDer::from_pem_slice(ca.certificate.as_bytes()).unwrap()).unwrap();
            let mut config = ClientConfig::builder_with_provider(
                tokio_rustls::rustls::crypto::ring::default_provider().into(),
            )
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
            config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            let tls = TlsConnector::from(Arc::new(config))
                .connect(ServerName::try_from("debug.example.test").unwrap(), stream)
                .await
                .unwrap();
            assert_eq!(tls.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
            let (client, connection) = hyper::client::conn::http2::handshake(
                TokioExecutor::new(),
                TokioIo::new(tls),
            )
            .await
            .unwrap();
            let client_task = tokio::spawn(connection);
            async fn fetch(mut client: hyper::client::conn::http2::SendRequest<Body>, path: &str) -> Bytes {
                client.ready().await.unwrap();
                let response = client
                    .send_request(Request::builder()
                        .version(Version::HTTP_2)
                        .uri(format!("https://debug.example.test/api/{path}"))
                        .body(Body::empty()).unwrap())
                    .await.unwrap();
                assert_eq!(response.version(), Version::HTTP_2);
                assert_eq!(response.status(), StatusCode::OK);
                to_bytes(Body::new(response.into_body()), 1024).await.unwrap()
            }
            let (first, second) = tokio::join!(fetch(client.clone(), "one"), fetch(client, "two"));
            assert_eq!(first, "/internal/one");
            assert_eq!(second, "/internal/two");
            for _ in 0..2 {
                let capture = captures.recv().await.unwrap();
                assert!(capture.rule_matched);
                assert!(capture.downgraded);
                assert!(capture.error.is_empty());
            }
            client_task.abort();
        })
        .await
        .unwrap();
        proxy_task.abort();
        upstream_task.abort();
    }

    #[tokio::test]
    async fn live_rule_and_decryption_changes_update_open_tunnels() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let origin = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let origin_addr = origin.local_addr().unwrap();
        let profile = profile(&format!("http://{origin_addr}"));
        let routes = Routes::parse(&profile, proxy_addr.port()).unwrap();
        let server = Server::new(
            profile,
            routes,
            Arc::new(CertificateAuthority::generate().unwrap()),
            |_| {},
        )
        .unwrap();
        let mode = server.decrypt_all.clone();
        let routing = server.routing();
        let proxy = tokio::spawn(server.serve(listener));

        async fn connect(proxy: SocketAddr, target: &str) -> TcpStream {
            let mut client = TcpStream::connect(proxy).await.unwrap();
            client
                .write_all(
                    format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes(),
                )
                .await
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(client.read_u8().await.unwrap());
            }
            assert!(headers.starts_with(b"HTTP/1.1 200"));
            client
        }

        tokio::time::timeout(Duration::from_secs(5), async {
            let matched = connect(proxy_addr, "debug.example.test:443").await;
            let mut direct = connect(proxy_addr, &origin_addr.to_string()).await;
            let (mut peer, _) = origin.accept().await.unwrap();
            direct.write_all(b"x").await.unwrap();
            assert_eq!(peer.read_u8().await.unwrap(), b'x');
            mode.send_replace(true);
            assert_eq!(direct.read(&mut [0]).await.unwrap(), 0);

            let mut decrypted = connect(proxy_addr, &origin_addr.to_string()).await;
            mode.send_replace(false);
            assert_eq!(decrypted.read(&mut [0]).await.unwrap(), 0);
            // The matched connection is still waiting for a TLS handshake on the same socket.
            assert_eq!(
                matched.try_read(&mut [0]).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            let mut direct = connect(proxy_addr, &origin_addr.to_string()).await;
            let (mut peer, _) = origin.accept().await.unwrap();
            direct.write_all(b"y").await.unwrap();
            assert_eq!(peer.read_u8().await.unwrap(), b'y');

            // Adding a rule must retire an existing direct tunnel even when decrypt-all stays off.
            let mut edited = routing.borrow().0.clone();
            edited
                .rules
                .push_str(&format!("\nhttps://{origin_addr} http://{origin_addr}"));
            let routes = Routes::parse(&edited, proxy_addr.port()).unwrap();
            routing.send_replace((edited, routes));
            assert_eq!(direct.read(&mut [0]).await.unwrap(), 0);
            let mut intercepted = connect(proxy_addr, &origin_addr.to_string()).await;
            routing.send_replace((Profile::direct(), Routes::default()));
            assert_eq!(intercepted.read(&mut [0]).await.unwrap(), 0);
            let mut direct = connect(proxy_addr, &origin_addr.to_string()).await;
            let (mut peer, _) = origin.accept().await.unwrap();
            direct.write_all(b"z").await.unwrap();
            assert_eq!(peer.read_u8().await.unwrap(), b'z');
        })
        .await
        .unwrap();
        proxy.abort();
    }

    #[tokio::test]
    async fn direct_proxy_records_unmatched_http_and_connect() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        let upstream = tokio::spawn(async move {
            axum::serve(
                upstream,
                axum::Router::new().fallback(|| async { "origin" }),
            )
            .await
            .unwrap();
        });
        let tunnel = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let tunnel_addr = tunnel.local_addr().unwrap();
        let tunnel = tokio::spawn(async move {
            let (mut stream, _) = tunnel.accept().await.unwrap();
            let mut bytes = [0; 4];
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(&bytes, b"ping");
            stream.write_all(b"pong").await.unwrap();
        });
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = Profile::direct();
        let routes = Routes::parse(&config, address.port()).unwrap();
        let (sender, mut captures) = tokio::sync::mpsc::unbounded_channel();
        let server = Server::new(
            config,
            routes,
            Arc::new(CertificateAuthority::generate().unwrap()),
            move |entry| {
                sender.send(entry).unwrap();
            },
        )
        .unwrap();
        let proxy = tokio::spawn(server.serve(listener));

        async fn request(address: SocketAddr, headers: &str) -> (TcpStream, String) {
            let mut stream = TcpStream::connect(address).await.unwrap();
            stream.write_all(headers.as_bytes()).await.unwrap();
            let mut response = Vec::new();
            while !response.ends_with(b"\r\n\r\n") {
                response.push(stream.read_u8().await.unwrap());
            }
            (stream, String::from_utf8(response).unwrap())
        }

        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut stream, headers) = request(address, &format!(
                "GET http://{upstream_addr}/unmatched HTTP/1.1\r\nHost: {upstream_addr}\r\nConnection: close\r\n\r\n"
            )).await;
            assert!(headers.starts_with("HTTP/1.1 200"));
            let mut body = Vec::new();
            stream.read_to_end(&mut body).await.unwrap();
            assert_eq!(body, b"origin");
            let http = captures.recv().await.unwrap();
            assert_eq!(http.method, "GET");
            assert_eq!(http.status, 200);
            assert!(!http.rule_matched);
            assert_eq!(http.upstream_ip.as_deref(), Some("127.0.0.1"));
            assert!(!http.downgraded);
            assert_eq!(http.response_body, "origin");

            let (mut stream, headers) = request(address, &format!(
                "CONNECT {tunnel_addr} HTTP/1.1\r\nHost: {tunnel_addr}\r\n\r\n"
            )).await;
            assert!(headers.starts_with("HTTP/1.1 200"));
            let connect = captures.recv().await.unwrap();
            assert_eq!(connect.method, "CONNECT");
            assert!(!connect.rule_matched);
            assert_eq!(connect.upstream_ip.as_deref(), Some("127.0.0.1"));
            assert_eq!(connect.target, tunnel_addr.to_string());
            assert_eq!(connect.status, 200);
            stream.write_all(b"ping").await.unwrap();
            let mut reply = [0; 4];
            stream.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"pong");
        }).await.unwrap();
        proxy.abort();
        tunnel.abort();
        upstream.abort();
    }

    fn profile(target: &str) -> Profile {
        Profile {
            id: "test".into(),
            name: "测试".into(),
            rules: ["http", "https"]
                .into_iter()
                .map(|scheme| format!("{scheme}://debug.example.test/api {target}"))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    #[test]
    fn routes_preserve_encoded_path_and_query() {
        let routes = Routes::parse(&profile("http://localhost:8080/service"), 8888).unwrap();
        let url = Url::parse("https://debug.example.test/api/a%2Fb?q=a%20b").unwrap();
        assert_eq!(
            routes.target(&url).unwrap().as_str(),
            "http://localhost:8080/service/a%2Fb?q=a%20b"
        );
        assert!(
            routes
                .target(&Url::parse("https://debug.example.test/api2").unwrap())
                .is_none()
        );
        assert!(
            routes
                .target(&Url::parse("http://other.example.test/api").unwrap())
                .is_none()
        );
    }

    #[tokio::test]
    async fn host_mapping_accepts_both_orders_and_preserves_host() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let ip = upstream.local_addr().unwrap();
        let app = axum::Router::new().fallback(|request: Request<Body>| async move {
            format!(
                "{} {}",
                request.headers()[http::header::HOST].to_str().unwrap(),
                request.uri()
            )
        });
        let origin = tokio::spawn(async move { axum::serve(upstream, app).await.unwrap() });
        let config = Profile {
            rules: format!("{ip} first.example.test\nsecond.example.test {ip}"),
            ..Profile::direct()
        };
        let routes = Routes::parse(&config, address.port()).unwrap();
        for domain in ["first.example.test", "second.example.test"] {
            let (target, pinned) = routes
                .destination(&Url::parse(&format!("https://{domain}/a?b=1")).unwrap())
                .unwrap();
            assert_eq!(target.as_str(), format!("https://{ip}/a?b=1"));
            assert_eq!(pinned, Some(ip.ip()));
        }
        let server = Server::new(
            config,
            routes,
            Arc::new(CertificateAuthority::generate().unwrap()),
            |_| {},
        )
        .unwrap();
        let proxy = tokio::spawn(server.serve(listener));
        tokio::task::spawn_blocking(move || {
            for domain in ["first.example.test", "second.example.test"] {
                let mut client = Easy::new();
                client.proxy(&format!("http://{address}")).unwrap();
                client.noproxy("").unwrap();
                client.url(&format!("http://{domain}/a?b=1")).unwrap();
                client.timeout(Duration::from_secs(3)).unwrap();
                let mut result = Vec::new();
                {
                    let mut transfer = client.transfer();
                    transfer
                        .write_function(|bytes| {
                            result.extend_from_slice(bytes);
                            Ok(bytes.len())
                        })
                        .unwrap();
                    transfer.perform().unwrap();
                }
                assert_eq!(client.response_code().unwrap(), 200);
                assert_eq!(
                    String::from_utf8(result).unwrap(),
                    format!("{domain} /a?b=1")
                );
            }
        })
        .await
        .unwrap();
        proxy.abort();
        origin.abort();
    }

    #[test]
    fn bare_ip_defaults_to_http_80_for_both_rule_orders() {
        for host in ["api.example.test", "https://api.example.test:8443"] {
            for rule in [format!("127.0.0.1 {host}"), format!("{host} 127.0.0.1")] {
                let routes = Routes::parse(
                    &Profile {
                        rules: rule,
                        ..Profile::direct()
                    },
                    8888,
                )
                .unwrap();
                let source = format!(
                    "{}/orders?q=1",
                    if host.starts_with("https://") {
                        host
                    } else {
                        "https://api.example.test"
                    }
                );
                let (target, ip) = routes.destination(&Url::parse(&source).unwrap()).unwrap();
                assert_eq!(target.as_str(), "http://127.0.0.1/orders?q=1");
                assert_eq!(target.port_or_known_default(), Some(80));
                assert_eq!(ip.unwrap().to_string(), "127.0.0.1");
            }
        }
    }

    #[test]
    fn accepts_pasted_text_and_legacy_rules() {
        let config = Profile {
            rules: "# local\n\n  https://debug.example.test/api\t  http://127.0.0.1:3000/base  # local service\r\n"
                .into(),
            ..profile("http://localhost:8080")
        };
        let routes = Routes::parse(&config, 8888).unwrap();
        let source = Url::parse("https://debug.example.test/api/orders?q=1").unwrap();
        assert_eq!(
            routes.target(&source).unwrap().as_str(),
            "http://127.0.0.1:3000/base/orders?q=1"
        );
        assert!(
            Routes::parse(&config, 3000)
                .err()
                .unwrap()
                .contains("第 3 行")
        );
        let invalid = Profile {
            rules: format!("{}\nhttps://example.test", config.rules),
            ..config
        };
        assert!(
            Routes::parse(&invalid, 8888)
                .err()
                .unwrap()
                .contains("第 5 行")
        );
        let legacy: Profile = serde_json::from_value(serde_json::json!({
            "id": "legacy", "name": "旧配置", "port": 8001,
            "rules": [{"source": "https://debug.example.test/api", "target": "http://127.0.0.1:3000/base"}]
        })).unwrap();
        assert_eq!(
            legacy.rules,
            "https://debug.example.test/api http://127.0.0.1:3000/base"
        );
        assert!(serde_json::to_value(legacy).unwrap().get("port").is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn forwards_http_and_https_to_http_and_captures_both() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let target = format!("http://{}/internal", upstream.local_addr().unwrap());
        let (peer_tx, mut peer_rx) = tokio::sync::mpsc::unbounded_channel();
        let origin = axum::Router::new().fallback(
            move |axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<SocketAddr>,
                  request: Request<Body>| {
                peer_tx.send(peer).unwrap();
                async move {
                    let (parts, body) = request.into_parts();
                    let bytes = to_bytes(body, 1024).await.unwrap();
                    format!(
                        "{} {} {}",
                        parts.method,
                        parts.uri,
                        String::from_utf8_lossy(&bytes)
                    )
                }
            },
        );
        let upstream_task = tokio::spawn(async move {
            axum::serve(
                upstream,
                origin.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap()
        });
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let profile = profile(&target);
        let routes = Routes::parse(&profile, address.port()).unwrap();
        let certificate = Arc::new(CertificateAuthority::generate().unwrap());
        let (sender, mut captures) = tokio::sync::mpsc::unbounded_channel();
        let server = Server::new(profile, routes, certificate.clone(), move |capture| {
            sender.send(capture).unwrap();
        })
        .unwrap();
        let proxy_task = tokio::spawn(server.serve(listener));
        for scheme in ["http", "https"] {
            let certificate = certificate.clone();
            let body = tokio::task::spawn_blocking(move || {
                let mut client = Easy::new();
                client.proxy(&format!("http://{address}")).unwrap();
                client.noproxy("").unwrap();
                client
                    .url(&format!("{scheme}://debug.example.test/api/order?x=1"))
                    .unwrap();
                client.timeout(Duration::from_secs(5)).unwrap();
                client
                    .ssl_cainfo_blob(certificate.certificate.as_bytes())
                    .unwrap();
                let mut ssl_options = SslOpt::new();
                ssl_options.revoke_best_effort(true);
                client.ssl_options(&ssl_options).unwrap();
                client.post_fields_copy(b"hello").unwrap();
                let mut body = Vec::new();
                {
                    let mut transfer = client.transfer();
                    transfer
                        .write_function(|bytes| {
                            body.extend_from_slice(bytes);
                            Ok(bytes.len())
                        })
                        .unwrap();
                    transfer.perform().unwrap();
                }
                assert_eq!(client.response_code().unwrap(), 200);
                String::from_utf8(body).unwrap()
            })
            .await
            .unwrap();
            assert_eq!(body, "POST /internal/order?x=1 hello");
            let entry = tokio::time::timeout(Duration::from_secs(2), captures.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                entry.url,
                format!("{scheme}://debug.example.test/api/order?x=1")
            );
            assert_eq!(entry.request_body, "hello");
            assert!(entry.rule_matched);
            assert_eq!(entry.downgraded, scheme == "https");
            assert_eq!(entry.upstream_ip.as_deref(), Some("127.0.0.1"));
            assert_eq!(entry.response_body, body);
            assert_eq!(entry.status, 200);
            assert!(entry.error.is_empty());
        }
        assert_eq!(
            peer_rx.try_recv().unwrap(),
            peer_rx.try_recv().unwrap(),
            "upstream connection should be reused"
        );
        proxy_task.abort();
        upstream_task.abort();
    }

    struct GatedResponse {
        first: bool,
        gate: oneshot::Receiver<()>,
        chunks_left: usize,
    }

    use tokio::sync::oneshot;

    impl HttpBody for GatedResponse {
        type Data = Bytes;
        type Error = Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
            if self.first {
                self.first = false;
                return Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(b"first\n")))));
            }
            if self.chunks_left == 17 && Pin::new(&mut self.gate).poll(cx).is_pending() {
                return Poll::Pending;
            }
            if self.chunks_left == 0 {
                return Poll::Ready(None);
            }
            self.chunks_left -= 1;
            Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(
                &[b'x'; 1024 * 1024],
            )))))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn streams_before_upstream_finishes_and_records_the_full_body() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let target = format!("http://{}", upstream.local_addr().unwrap());
        let address = listener.local_addr().unwrap();
        let (gate_tx, gate_rx) = oneshot::channel();
        let gate = Arc::new(Mutex::new(Some(gate_rx)));
        let route = axum::Router::new().fallback(move || {
            let gate = gate.lock().unwrap().take().unwrap();
            async move {
                Body::new(GatedResponse {
                    first: true,
                    gate,
                    chunks_left: 17,
                })
            }
        });
        let upstream_task =
            tokio::spawn(async move { axum::serve(upstream, route).await.unwrap() });
        let config = profile(&target);
        let routes = Routes::parse(&config, address.port()).unwrap();
        let (capture_tx, mut capture_rx) = tokio::sync::mpsc::unbounded_channel();
        let server = Server::new(
            config,
            routes,
            Arc::new(CertificateAuthority::generate().unwrap()),
            move |capture| {
                let _ = capture_tx.send(capture);
            },
        )
        .unwrap();
        let proxy_task = tokio::spawn(server.serve(listener));
        let received = tokio::task::spawn_blocking(move || {
            let mut client = Easy::new();
            client.proxy(&format!("http://{address}")).unwrap();
            client.noproxy("").unwrap();
            client.url("http://debug.example.test/api").unwrap();
            client.timeout(Duration::from_secs(5)).unwrap();
            let mut gate = Some(gate_tx);
            let mut total = 0;
            {
                let mut transfer = client.transfer();
                transfer
                    .write_function(|bytes| {
                        if let Some(gate) = gate.take() {
                            assert!(bytes.starts_with(b"first"));
                            gate.send(()).unwrap();
                        }
                        total += bytes.len();
                        Ok(bytes.len())
                    })
                    .unwrap();
                transfer.perform().unwrap();
            }
            total
        })
        .await
        .unwrap();
        assert_eq!(received, 6 + 17 * 1024 * 1024);
        let capture = tokio::time::timeout(Duration::from_secs(2), capture_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(capture.response_body.starts_with("first\n"));
        assert_eq!(capture.response_body.len(), received);
        assert!(
            capture.response_body.as_bytes()[6..]
                .iter()
                .all(|byte| *byte == b'x')
        );
        assert!(capture.error.is_empty());
        proxy_task.abort();
        upstream_task.abort();
    }
}
