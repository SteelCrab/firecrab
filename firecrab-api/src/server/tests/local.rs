use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn the_default_origin_list_is_empty() {
    if env::var_os("FIRECRAB_TEST_CLEAN_CONFIG").is_some() {
        assert!(HttpConfig::load().unwrap().allowed_origins.is_empty());
        return;
    }
    let result = std::process::Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            concat!(module_path!(), "::the_default_origin_list_is_empty")
                .split_once("::")
                .unwrap()
                .1,
        ])
        .env_clear()
        .env("FIRECRAB_TEST_CLEAN_CONFIG", "1")
        .status()
        .unwrap();
    assert!(result.success());
}

async fn fetch(address: SocketAddr, line: &str, headers: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = format!("{line}\r\nConnection: close\r\n{headers}\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

#[tokio::test]
async fn plain_requests_check_the_address_before_serving_any_route() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("index.html"), "dashboard").unwrap();
    let mut config = HttpConfig::from_values("127.0.0.1:0", "https://Proxy.Example.:443").unwrap();
    config.static_root = Some(directory.path().to_owned());
    let app = build_router(test_state(directory.path()).await, &config);
    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(crate::tls::serve(listener, app, None));
    let get = "GET /index.html HTTP/1.1";
    for host in [
        "localhost",
        "Foo.Localhost.:80",
        "127.0.0.1",
        "192.0.2.1:5523",
        "[::1]",
        "[2001:db8::2]:9020",
        "proxy.example",
        "PROXY.example.:9000",
    ] {
        let reply = fetch(address, get, &format!("Host: {host}\r\n")).await;
        assert!(
            reply.contains(" 200 OK") && reply.contains("dashboard"),
            "{host}"
        );
    }
    for (line, headers) in [
        ("GET / HTTP/1.0", ""),
        (get, "Host: localhost\r\nHost: localhost\r\n"),
        (get, "Host: elsewhere.test\r\n"),
        (
            get,
            "Host: elsewhere.test\r\nOrigin: https://Proxy.Example.:443\r\n",
        ),
        (
            "POST /api/vms HTTP/1.1",
            "Host: elsewhere.test\r\nOrigin: http://elsewhere.test\r\n",
        ),
        (
            "GET /ws/vms/1/console HTTP/1.1",
            "Host: elsewhere.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n",
        ),
        (
            "OPTIONS /api/vms HTTP/1.1",
            "Host: elsewhere.test\r\nOrigin: https://Proxy.Example.:443\r\nAccess-Control-Request-Method: GET\r\n",
        ),
        (
            "GET http://elsewhere.test/index.html HTTP/1.1",
            "Host: localhost\r\n",
        ),
    ] {
        let reply = fetch(address, line, headers).await;
        assert!(
            reply.contains(" 403 Forbidden") && reply.contains("FIRECRAB_ALLOWED_ORIGINS"),
            "{line} {headers}"
        );
        assert!(!reply.contains("access-control-allow-origin"));
    }
    for extra in [
        "Origin: http://localhost:8080",
        "Sec-Fetch-Site: cross-site",
    ] {
        let reply = fetch(address, get, &format!("Host: localhost\r\n{extra}\r\n")).await;
        assert!(reply.contains(" 403 Forbidden"), "{extra}");
    }
    let reply = fetch(
        address,
        get,
        "Host: localhost\r\nSec-Fetch-Site: cross-site\r\nOrigin: https://proxy.example.\r\n",
    )
    .await;
    assert!(reply.contains(" 200 OK"));
    server.abort();
}

#[tokio::test]
async fn an_unlisted_or_malformed_name_does_not_reach_the_dashboard() {
    use tower::ServiceExt;
    let directory = tempfile::tempdir().unwrap();
    let config = HttpConfig::from_values("127.0.0.1:0", "https://proxy.example").unwrap();
    let app = build_router(test_state(directory.path()).await, &config)
        .layer(Extension(super::super::local::PlainListener));
    for host in [
        "",
        "localhost:",
        "localhost:65536",
        "localhost:abc",
        "localhost:+80",
        "localhost..",
        ".localhost",
        "a..localhost",
        "-a.localhost",
        "a@localhost",
        "[foo]",
        "::1",
        "127.0.0.1.example.com",
        "127.0.0.999",
        "localhost.example",
        "sub.proxy.example",
        "localhost,localhost",
        "127.0.0.1:80:80",
    ] {
        let request = Request::builder()
            .uri("/api/vms")
            .header(header::HOST, host)
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::FORBIDDEN,
            "{host}"
        );
    }
}

#[tokio::test]
async fn a_peer_needs_no_local_name_and_a_proxy_can_use_a_uri_authority() {
    use tower::ServiceExt;
    let directory = tempfile::tempdir().unwrap();
    let config = HttpConfig::from_values("127.0.0.1:0", "https://proxy.example").unwrap();
    let app = build_router(test_state(directory.path()).await, &config);
    let peer = app.clone().layer(Extension(axum::extract::ConnectInfo(
        crate::tls::AuthenticatedHost {
            host_id: Uuid::new_v4(),
        },
    )));
    let plain = app.layer(Extension(super::super::local::PlainListener));
    for (app, url) in [
        (peer, "https://peer.example/api/vms"),
        (plain, "http://proxy.example:9000/api/vms"),
    ] {
        let request = Request::builder()
            .uri(url)
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
    }
}

#[tokio::test]
async fn a_link_from_another_site_opens_the_dashboard_but_does_not_embed_it() {
    use tower::ServiceExt;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("index.html"), "dashboard").unwrap();
    let mut config = HttpConfig::from_values("127.0.0.1:0", "").unwrap();
    config.static_root = Some(directory.path().to_owned());
    let app = build_router(test_state(directory.path()).await, &config)
        .layer(Extension(super::super::local::PlainListener));
    for (method, path, mode, dest, expected) in [
        ("GET", "/", "navigate", "document", 200),
        ("HEAD", "/index.html", "navigate", "document", 200),
        ("GET", "/auth/callback", "navigate", "document", 400),
        ("GET", "/auth/callback", "no-cors", "image", 403),
        ("GET", "/", "no-cors", "script", 403),
        ("GET", "/", "navigate", "iframe", 403),
        ("GET", "/", "cors", "empty", 403),
        ("POST", "/api/vms", "navigate", "document", 403),
    ] {
        let request = Request::builder()
            .uri(path)
            .method(method)
            .header(header::HOST, "localhost")
            .header("sec-fetch-site", "cross-site")
            .header("sec-fetch-mode", mode)
            .header("sec-fetch-dest", dest)
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), expected, "{method} {path} {mode} {dest}");
    }
}

#[tokio::test]
async fn a_configured_proxy_can_have_an_underscore_in_its_name() {
    use tower::ServiceExt;
    let directory = tempfile::tempdir().unwrap();
    let config = HttpConfig::from_values("127.0.0.1:0", "https://firecrab_api").unwrap();
    let app = build_router(test_state(directory.path()).await, &config)
        .layer(Extension(super::super::local::PlainListener));
    for (host, expected) in [("firecrab_api:9000", 200), ("other_api:9000", 403)] {
        let request = Request::builder()
            .uri("/api/vms")
            .header(header::HOST, host)
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            expected
        );
    }
}

#[test]
fn an_unusable_origin_warns_once_and_leaves_the_other_origins_in_place() {
    use std::io::{Read, Seek};
    let mut log = tempfile::tempfile().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(Arc::new(log.try_clone().unwrap()))
        .finish();
    let config = tracing::subscriber::with_default(subscriber, || {
        HttpConfig::from_values(
            "127.0.0.1:0",
            "dashboard.example.org, https://proxy.example",
        )
        .unwrap()
    });
    log.rewind().unwrap();
    let mut text = String::new();
    log.read_to_string(&mut text).unwrap();
    assert_eq!(text.matches("WARN").count(), 1);
    assert!(text.contains("FIRECRAB_ALLOWED_ORIGINS") && text.contains("dashboard.example.org"));
    assert_eq!(config.allowed_origins, ["https://proxy.example"]);
}

#[test]
fn an_origin_is_kept_in_the_form_a_browser_sends() {
    use std::io::{Read, Seek};
    let mut log = tempfile::tempfile().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(Arc::new(log.try_clone().unwrap()))
        .finish();
    let entries = [
        ("https://dash.example:443", "https://dash.example"),
        ("https://Dash.Example", "https://dash.example"),
        ("https://dash.example/", "https://dash.example"),
        ("http://127.0.0.1:80", "http://127.0.0.1"),
        ("http://[::1]:8080", "http://[::1]:8080"),
        ("HTTP://Proxy.Example.:8443/", "http://proxy.example.:8443"),
        ("https://proxy.example:8443", "https://proxy.example:8443"),
    ];
    let input = entries.map(|(entry, _)| entry).join(",");
    let config = tracing::subscriber::with_default(subscriber, || {
        HttpConfig::from_values("127.0.0.1:0", &input).unwrap()
    });
    let stored: Vec<_> = config
        .allowed_origins
        .iter()
        .map(|origin| origin.to_str().unwrap())
        .collect();
    assert_eq!(stored, entries.map(|(_, form)| form));

    log.rewind().unwrap();
    let mut text = String::new();
    log.read_to_string(&mut text).unwrap();
    let lines: Vec<_> = text.lines().collect();
    let changed: Vec<_> = entries
        .iter()
        .filter(|(entry, form)| entry != form)
        .collect();
    assert_eq!(lines.len(), changed.len(), "{text}");
    for (entry, form) in changed {
        assert!(
            lines
                .iter()
                .any(|line| line.contains(entry) && line.contains(form)),
            "{entry}: {text}"
        );
    }
    assert!(
        !text.contains("[::1]") && !text.contains("https://proxy.example:8443"),
        "{text}"
    );
}

#[tokio::test]
async fn a_write_from_a_proxy_matches_an_origin_written_with_its_default_port() {
    use tower::ServiceExt;
    let directory = tempfile::tempdir().unwrap();
    let config = HttpConfig::from_values("127.0.0.1:0", "https://Dash.Example:443/").unwrap();
    let app = build_router(test_state(directory.path()).await, &config)
        .layer(Extension(super::super::local::PlainListener));
    let request = Request::builder()
        .method("DELETE")
        .uri("/api/vms/00000000-0000-0000-0000-000000000000")
        .header(header::HOST, "127.0.0.1:5523")
        .header(header::ORIGIN, "https://dash.example")
        .body(axum::body::Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_ne!(response.status(), axum::http::StatusCode::FORBIDDEN);
}
