//! The API through the real router: the security rules first, then each part on a small
//! throwaway repository and store.

use std::path::Path;
use std::process::Command;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::*;
use crate::session::{self, Target};

const TOKEN: &str = "test-token";
const HOST: &str = "127.0.0.1:9";

fn app(store: Option<sen_store::Store>, current: Option<Current>) -> Arc<App> {
    // Nothing here builds an index; a folder that is never created.
    app_with_cache(store, current, Path::new("/nonexistent/sen-cache"))
}

fn app_with_cache(store: Option<sen_store::Store>, current: Option<Current>, cache: &Path) -> Arc<App> {
    Arc::new(App {
        token: TOKEN.into(),
        hosts: [HOST.into(), "localhost:9".into()],
        store: store.map(Mutex::new),
        opts: Options { backend: Some(Arc::new(sen_backend_sem::SemCore::new())), grouping: Default::default() },
        cache: cache.to_owned(),
        current: RwLock::new(current.map(Arc::new)),
    })
}

async fn call(app: &Arc<App>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, String) {
    let req = Request::builder().method(method).uri(uri).header("host", HOST).header("x-sen-token", TOKEN);
    let req = match body {
        Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    };
    let res = router(app.clone()).oneshot(req.unwrap()).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// A repository with two commits, reviewed as `HEAD~1..HEAD`, saved in a store.
fn review(dir: &Path) -> (sen_store::Store, Current) {
    let repo_dir = dir.join("repo");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    git(&repo_dir, &["init", "-q", "-b", "main"]);
    std::fs::write(repo_dir.join("src/a.rs"), "fn a() {\n    1;\n}\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-qm", "one"]);
    std::fs::write(repo_dir.join("src/a.rs"), "fn a() {\n    2;\n}\n\nfn b() {}\n").unwrap();
    git(&repo_dir, &["commit", "-qam", "two"]);

    let repo = session::open_repo(&repo_dir).unwrap();
    let target = Target::Range("HEAD~1..HEAD".into());
    let opts = Options { backend: Some(Arc::new(sen_backend_sem::SemCore::new())), grouping: Default::default() };
    let report = session::analyze(&repo, &target, &opts).unwrap();
    let store = sen_store::Store::open(&dir.join("sen.db")).unwrap();
    let id = session::remember(&store, &repo, &target, &report).unwrap();
    let current = Current::new(repo, &report, Some(id)).unwrap();
    (store, current)
}

#[tokio::test]
async fn foreign_host_is_refused() {
    let app = app(None, None);
    let req = Request::builder().uri("/").header("host", "evil.example:9").body(Body::empty()).unwrap();
    let res = router(app).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn api_needs_the_token_and_pages_carry_the_csp() {
    let app = app(None, None);
    for token in [None, Some("wrong"), Some("test-tokem")] {
        let mut req = Request::builder().uri("/api/report").header("host", HOST);
        if let Some(t) = token {
            req = req.header("x-sen-token", t);
        }
        let res = router(app.clone()).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{token:?}");
        assert!(res.headers().contains_key("content-security-policy"));
    }
}

#[tokio::test]
async fn nothing_open_is_404_and_the_dashboard_still_works() {
    let app = app(None, None);
    assert_eq!(call(&app, "GET", "/api/report", None).await.0, StatusCode::NOT_FOUND);
    let (status, body) = call(&app, "GET", "/api/reviews", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["saved"], false);
}

#[tokio::test]
async fn files_stay_inside_the_repository() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cur) = review(dir.path());
    let app = app(Some(store), Some(cur));
    let (status, body) = call(&app, "GET", "/api/file?rev=head&path=src/a.rs", None).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "fn a() {\n    2;\n}\n\nfn b() {}\n"));
    for path in ["../sen.db", "/etc/passwd", "src/../../x"] {
        let uri = format!("/api/file?rev=head&path={}", path.replace('/', "%2F"));
        assert_eq!(call(&app, "GET", &uri, None).await.0, StatusCode::BAD_REQUEST, "{path}");
    }
    assert_eq!(call(&app, "GET", "/api/file?rev=base&path=src/nope.rs", None).await.0, StatusCode::NOT_FOUND);
    // The editor: never outside the checkout, and nothing is started for a bad request.
    let open = |path: &str| json!({ "path": path, "line": 1 });
    assert_eq!(call(&app, "POST", "/api/open", Some(open("../x"))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&app, "POST", "/api/open", Some(open("src/nope.rs"))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        call(&app, "POST", "/api/open", Some(json!({ "path": "src/a.rs", "line": 0 }))).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn marks_only_for_changes_of_this_review() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cur) = review(dir.path());
    let id = cur.changes.keys().next().unwrap().clone();
    let app = app(Some(store), Some(cur));
    let (status, _) = call(&app, "POST", "/api/marks", Some(json!({ "id": "nope", "read": true }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        call(&app, "POST", "/api/marks", Some(json!({ "id": id, "read": true }))).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, body) = call(&app, "GET", "/api/marks", None).await;
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["read"], json!([id]));
}

#[tokio::test]
async fn notes_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cur) = review(dir.path());
    let app = app(Some(store), Some(cur));
    let at = json!({ "side": "head", "path": "src/a.rs", "start": 2, "end": 2 });
    let (status, body) = call(&app, "POST", "/api/notes", Some(json!({ "body": "why 2?", "at": at }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = serde_json::from_str::<Value>(&body).unwrap()["id"].as_i64().unwrap();
    assert_eq!(call(&app, "POST", "/api/notes", Some(json!({ "body": "all fine" }))).await.0, StatusCode::OK);

    let (_, body) = call(&app, "GET", "/api/notes", None).await;
    let list: Value = serde_json::from_str(&body).unwrap();
    let n = &list["notes"][0];
    assert_eq!(n["anchor"]["text"], "    2;\n");
    assert_eq!(n["anchor"]["item"], "a", "{n}");
    assert_eq!(n["place"], json!({ "status": "here", "path": "src/a.rs", "start": 2, "end": 2 }));
    assert_eq!(list["notes"][1]["place"], Value::Null);

    let bad = [
        json!({ "body": " " }),
        json!({ "body": "x", "at": { "side": "head", "path": "src/a.rs", "start": 0, "end": 1 } }),
        json!({ "body": "x", "at": { "side": "head", "path": "src/a.rs", "start": 1, "end": 99 } }),
        json!({ "body": "x", "at": { "side": "head", "path": "../a.rs", "start": 1, "end": 1 } }),
    ];
    for b in bad {
        assert_eq!(call(&app, "POST", "/api/notes", Some(b.clone())).await.0, StatusCode::BAD_REQUEST, "{b}");
    }
    let uri = format!("/api/notes/{id}");
    assert_eq!(call(&app, "PUT", &uri, Some(json!({ "state": "gone" }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&app, "PUT", &uri, Some(json!({ "state": "done" }))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &uri, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &uri, None).await.0, StatusCode::NOT_FOUND);

    let (_, body) = call(&app, "GET", "/api/reviews", None).await;
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["reviews"][0]["open_notes"], 1);
}

#[tokio::test]
async fn unsaved_review_keeps_no_notes() {
    let dir = tempfile::tempdir().unwrap();
    let (_, cur) = review(dir.path());
    let cur = Current { review: None, ..cur };
    let app = app(None, Some(cur));
    let (status, body) = call(&app, "POST", "/api/notes", Some(json!({ "body": "x" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (_, body) = call(&app, "GET", "/api/notes", None).await;
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["saved"], false);
}

#[test]
fn only_plain_relative_paths() {
    assert!(is_repo_relative(Path::new("src/main.rs")));
    assert!(!is_repo_relative(Path::new("../secret")));
    assert!(!is_repo_relative(Path::new("/etc/passwd")));
    assert!(!is_repo_relative(Path::new("src/../x")));
    assert!(!is_repo_relative(Path::new("")));
}

#[tokio::test]
async fn callers_and_definitions() {
    let dir = tempfile::tempdir().unwrap();
    let repo_dir = dir.path().join("repo");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    git(&repo_dir, &["init", "-q", "-b", "main"]);
    std::fs::write(repo_dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    std::fs::write(repo_dir.join("src/lib.rs"), "mod a;\nmod b;\n").unwrap();
    std::fs::write(repo_dir.join("src/a.rs"), "pub fn a() -> u8 {\n    1\n}\n").unwrap();
    std::fs::write(repo_dir.join("src/b.rs"), "fn old() -> u8 {\n    crate::a::a()\n}\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-qm", "one"]);
    std::fs::write(repo_dir.join("src/a.rs"), "pub fn a() -> u8 {\n    2\n}\n").unwrap();
    std::fs::write(repo_dir.join("src/b.rs"), "fn new() -> u8 {\n    crate::a::a()\n}\n").unwrap();
    git(&repo_dir, &["commit", "-qam", "two"]);

    let repo = session::open_repo(&repo_dir).unwrap();
    let opts = Options { backend: Some(Arc::new(sen_backend_sem::SemCore::new())), grouping: Default::default() };
    let report = session::analyze(&repo, &Target::Range("HEAD~1..HEAD".into()), &opts).unwrap();
    let id = report
        .change_ids
        .iter()
        .zip(&report.changes)
        .find(|(_, c)| c.label.as_deref() == Some("a"))
        .map(|(id, _)| id.clone())
        .expect("a change of fn a");
    let app = app_with_cache(None, Some(Current::new(repo, &report, None).unwrap()), &dir.path().join("cache"));

    let (status, body) = call(&app, "GET", &format!("/api/impact?change={id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["available"], true);
    let users: Vec<(String, String)> = v["impact"]["users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| (u["item"]["name"].as_str().unwrap().to_owned(), u["status"].as_str().unwrap().to_owned()))
        .collect();
    assert_eq!(users, [("new".to_owned(), "new".to_owned()), ("old".to_owned(), "gone".to_owned())]);

    let (status, body) = call(&app, "GET", "/api/definition?rev=head&path=src/b.rs&line=2&name=a", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!((v["found"].as_str(), v["targets"][0]["path"].as_str()), (Some("exact"), Some("src/a.rs")));

    let (status, body) = call(&app, "GET", &format!("/api/churn?change={id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["commits"], 1, "{body}");

    assert_eq!(call(&app, "GET", "/api/impact?change=nope", None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        call(&app, "GET", "/api/definition?rev=head&path=..%2Fx&line=1&name=a", None).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn only_archived_reviews_that_are_not_open_can_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cur) = review(dir.path());
    let id = cur.review.unwrap();
    let open = app(Some(store), Some(cur));
    let uri = format!("/api/reviews/{id}");
    assert_eq!(call(&open, "DELETE", &uri, None).await.0, StatusCode::BAD_REQUEST, "open now");

    // The same review on the dashboard, with nothing open.
    let dash = app(Some(sen_store::Store::open(&dir.path().join("sen.db")).unwrap()), None);
    assert_eq!(call(&dash, "DELETE", &uri, None).await.0, StatusCode::BAD_REQUEST, "not archived");
    let archive = format!("/api/reviews/{id}/archive");
    assert_eq!(call(&dash, "POST", &archive, Some(json!({ "archived": true }))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&dash, "DELETE", &uri, None).await.0, StatusCode::NO_CONTENT);
    let (_, body) = call(&dash, "GET", "/api/reviews", None).await;
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["reviews"], json!([]));
}
