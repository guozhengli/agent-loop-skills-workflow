use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use std::os::unix::fs::symlink;
use std::os::unix::fs::PermissionsExt;
use tempfile::TempDir;
use tower::ServiceExt;
use workbench_api::app::{build_router_with_state_and_static_web, AppState};
use workbench_api::db::Database;
use workbench_api::runtime::{publish_startup_url, write_startup_url};

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:4317";

#[tokio::test]
async fn packaged_router_serves_index_assets_and_spa_fallback_without_swallowing_api() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("assets")).unwrap();
    std::fs::write(
        temp.path().join("index.html"),
        "<!doctype html><title>Packaged Workbench</title>",
    )
    .unwrap();
    std::fs::write(
        temp.path().join("assets/app.js"),
        "globalThis.workbenchLoaded = true;",
    )
    .unwrap();

    let router = build_router_with_state_and_static_web(test_state(), Some(temp.path().into()));

    let root = get(&router, "/").await;
    assert_eq!(root.status, StatusCode::OK);
    assert!(root.body.contains("Packaged Workbench"));

    let asset = get(&router, "/assets/app.js").await;
    assert_eq!(asset.status, StatusCode::OK);
    assert_eq!(asset.body, "globalThis.workbenchLoaded = true;");

    let client_route = get(&router, "/projects/local/discovery").await;
    assert_eq!(client_route.status, StatusCode::OK);
    assert!(client_route.body.contains("Packaged Workbench"));

    let health = get(&router, "/api/health").await;
    assert_eq!(health.status, StatusCode::OK);
    assert!(health.body.contains("workbench-api"));

    let missing_api = get(&router, "/api/does-not-exist").await;
    assert_eq!(missing_api.status, StatusCode::NOT_FOUND);
    assert!(!missing_api.body.contains("Packaged Workbench"));

    let api_root = get(&router, "/api").await;
    assert_eq!(api_root.status, StatusCode::NOT_FOUND);
    assert!(!api_root.body.contains("Packaged Workbench"));
}

#[tokio::test]
async fn packaged_router_rejects_static_symlinks_that_escape_the_web_root() {
    let temp = tempfile::tempdir().unwrap();
    let web_root = temp.path().join("web");
    std::fs::create_dir_all(web_root.join("assets")).unwrap();
    std::fs::write(web_root.join("index.html"), "safe index").unwrap();
    let secret = temp.path().join("secret.txt");
    std::fs::write(&secret, "outside secret").unwrap();
    symlink(&secret, web_root.join("assets/secret.txt")).unwrap();

    let router = build_router_with_state_and_static_web(test_state(), Some(web_root));
    let response = get(&router, "/assets/secret.txt").await;

    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert!(!response.body.contains("outside secret"));
}

#[tokio::test]
async fn packaged_router_rejects_a_symlinked_spa_index_that_escapes_the_web_root() {
    let temp = tempfile::tempdir().unwrap();
    let web_root = temp.path().join("web");
    std::fs::create_dir(&web_root).unwrap();
    let secret = temp.path().join("secret.html");
    std::fs::write(&secret, "outside secret index").unwrap();
    symlink(&secret, web_root.join("index.html")).unwrap();

    let router = build_router_with_state_and_static_web(test_state(), Some(web_root));
    let response = get(&router, "/client-route").await;

    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert!(!response.body.contains("outside secret index"));
}

#[test]
fn startup_url_is_atomically_replaced_with_private_permissions_and_no_extra_output() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("startup-url");
    std::fs::write(&path, "stale contents").unwrap();

    write_startup_url(&path, "http://127.0.0.1:4317#workbench_token=test-token").unwrap();

    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "http://127.0.0.1:4317#workbench_token=test-token"
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn packaged_startup_publishes_the_url_only_to_the_private_file() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("startup-url");
    let startup_url = "http://127.0.0.1:4317#workbench_token=test-token";
    let mut output = Vec::new();

    publish_startup_url(Some(&path), startup_url, &mut output).unwrap();

    assert_eq!(std::fs::read_to_string(path).unwrap(), startup_url);
    assert!(output.is_empty());
}

#[test]
fn development_startup_prints_the_workbench_url_when_no_file_is_configured() {
    let startup_url = "http://127.0.0.1:5173#workbench_token=test-token";
    let mut output = Vec::new();

    publish_startup_url(None, startup_url, &mut output).unwrap();

    assert_eq!(
        String::from_utf8(output).unwrap(),
        format!("Workbench URL: {startup_url}\n")
    );
}

fn test_state() -> AppState {
    AppState::new(
        Database::open_in_memory().unwrap(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap()
}

async fn get(router: &axum::Router, uri: &str) -> TestResponse {
    let response = router
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    TestResponse {
        status,
        body: String::from_utf8(body.to_vec()).unwrap(),
    }
}

struct TestResponse {
    status: StatusCode,
    body: String,
}
