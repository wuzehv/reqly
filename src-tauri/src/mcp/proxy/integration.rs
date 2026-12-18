use super::*;
use crate::mcp::{McpManager, mcp_router};
use std::net::SocketAddr;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};

// tauri-build links this resource automatically for application binaries only.
#[cfg(target_env = "msvc")]
#[link(name = "resource", kind = "static", modifiers = "-bundle")]
unsafe extern "C" {}

async fn exchange(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    timeout(Duration::from_secs(5), stream.read_to_string(&mut response))
        .await
        .unwrap()
        .unwrap();
    response.split_once("\r\n\r\n").unwrap().1.to_owned()
}

async fn rpc(port: u16, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
    let response = exchange(port, &format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()
    )).await;
    let response: Value = serde_json::from_str(&response).unwrap();
    assert!(response.get("error").is_none(), "{response}");
    response["result"].clone()
}

async fn invoke(port: u16, action: &str, args: Value) -> Value {
    let result = rpc(
        port,
        "tools/call",
        json!({"name":format!("reqly_proxy_{action}"),"arguments":args}),
    )
    .await;
    assert_eq!(result["isError"], false, "{action}: {result}");
    result["structuredContent"].clone()
}

// No WebView or desktop workspace. Exercise the HTTP boundary and a real local upstream.
#[tokio::test]
async fn proxy_tools_work_without_opening_the_capture_page() {
    let root = tempfile::tempdir().unwrap();
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = root.path().to_str().unwrap().to_owned();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .any_thread()
        .manage(Manager::default())
        .build(context)
        .unwrap();
    let handle = app.handle();
    assert_eq!(handle.path().app_data_dir().unwrap(), root.path());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = upstream.local_addr().unwrap();
    let proxy_port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    storage::save_debug_proxy_port(handle, proxy_port).unwrap();
    let router = mcp_router(handle.clone(), McpManager::default());
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let tools = rpc(port, "tools/list", json!({})).await;
    assert_eq!(
        tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["name"].as_str().unwrap().starts_with("reqly_proxy_"))
            .count(),
        12
    );
    let created = invoke(port, "create_profile", json!({"name":"demo"})).await;
    let id = &created["profileId"];
    let other = invoke(port, "create_profile", json!({"name":"other"})).await;
    invoke(port, "start", json!({"profileId":other["profileId"]})).await;
    invoke(port, "switch_profile", json!({"profileId":id})).await;
    assert_eq!(
        invoke(port, "list_profiles", json!({})).await["activeProfileId"],
        *id
    );
    let rules = format!("http://demo.test http://{target}");
    invoke(
        port,
        "update_profile",
        json!({"profileId":id,"rules":rules}),
    )
    .await;
    assert_eq!(
        invoke(port, "get_profile", json!({"profileId":id})).await["rules"],
        rules
    );
    let preview = invoke(
        port,
        "preview_route",
        json!({"url":"http://demo.test/order"}),
    )
    .await;
    assert_eq!(preview["target"], format!("http://{target}/order"));
    let origin = tokio::spawn(async move {
        let (mut socket, _) = upstream.accept().await.unwrap();
        let mut buf = [0; 1024];
        socket.read(&mut buf).await.unwrap();
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}").await.unwrap();
    });
    let response = exchange(
        proxy_port,
        "GET http://demo.test/order HTTP/1.1\r\nHost: demo.test\r\nAuthorization: Bearer sample-token\r\nConnection: close\r\n\r\n",
    ).await;
    assert!(response.contains("\"ok\":true"));
    origin.await.unwrap();
    let list = invoke(
        port,
        "list_captures",
        json!({"matchedOnly":true,"host":"demo.test"}),
    )
    .await;
    let detail = invoke(
        port,
        "get_capture",
        json!({"captureId":list["captures"][0]["captureId"]}),
    )
    .await;
    assert_eq!(detail["responseBody"], r#"{"ok":true}"#);
    assert!(!detail.to_string().contains("sample-token"));
    invoke(port, "delete_profile", json!({"profileId":id})).await;
    let direct = invoke(port, "status", json!({})).await;
    assert_eq!(direct["running"], true);
    assert!(direct["activeProfileId"].is_null());
    invoke(port, "stop", json!({})).await;
    assert_eq!(invoke(port, "status", json!({})).await["running"], false);
    server.abort();
}
