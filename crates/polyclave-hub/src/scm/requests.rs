use super::*;
use axum::{extract::State, http::Uri, Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Fixture {
    requests: Mutex<Vec<(Method, Uri)>>,
}
async fn serve(
    State(fixture): State<Arc<Fixture>>,
    method: Method,
    uri: Uri,
) -> (StatusCode, Json<Value>) {
    fixture
        .requests
        .lock()
        .unwrap()
        .push((method.clone(), uri.clone()));
    let value = match (method, uri.path()) {
        (Method::GET, "/api/v3/user") => json!({"login":"fixture-bot"}),
        (Method::GET, "/api/v3/repos/Org-2/repo_3.test") => {
            json!({"default_branch":"main","permissions":{"push":true},"allow_squash_merge":true,"allow_auto_merge":true})
        }
        (Method::GET, "/api/v3/repos/Org-2/repo_3.test/collaborators/Valid-9/permission") => {
            json!({"permission":"maintain"})
        }
        (Method::GET, "/api/v3/repos/Org-2/repo_3.test/branches/release%2F1%2B2/protection") => {
            json!({})
        }
        (Method::GET, "/api/v3/repos/Org-2/repo_3.test/rules/branches/release%2F1%2B2") => {
            json!([])
        }
        (Method::GET, "/api/v3/repos/Org-2/repo_3.test/pulls") => json!([{
            "number":41,"node_id":"fixture","state":"open","head":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            "base":{"ref":"release/1+2","sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","repo":{"full_name":"Org-2/repo_3.test"}},
            "html_url":"fixture"
        }]),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"message":"unhandled request"})),
            )
        }
    };
    (StatusCode::OK, Json(value))
}

async fn setup() -> (GitHubScmClient, Arc<Fixture>, tokio::task::JoinHandle<()>) {
    let fixture = Arc::new(Fixture::default());
    let server = Router::new().fallback(serve).with_state(fixture.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let client = GitHubScmClient::new(
        GitHubConfig::new(SecretToken::new("fixture"), None)
            .with_base_urls(format!("{url}/api/v3"), format!("{url}/api/graphql")),
    )
    .unwrap();
    (client, fixture, task)
}

const SLUG: &str = "Org-2/repo_3.test";

fn request(head: &str, base: &str) -> OpenPrRequest {
    OpenPrRequest {
        repo_slug: SLUG.to_owned(),
        head_branch: head.to_owned(),
        base_branch: base.to_owned(),
        title: "Fixture".into(),
        body: crate::scm::publication::draft(
            "Fixture",
            "Example",
            &"0".repeat(40),
            &"1".repeat(40),
        )
        .unwrap(),
    }
}

#[tokio::test]
async fn invalid_fields_are_rejected_before_any_network_request() {
    let (client, fixture, task) = setup().await;
    for owner in ["bad owner/repo", "org/bad name", "org/.", "org/repo/more"] {
        assert!(client.get_pr_state(owner, 7).await.is_err());
    }
    for account in ["", "bad name", "-empty", "bad--name", "bad/name"] {
        assert!(client
            .preflight_designated_merger(SLUG, "main", account)
            .await
            .is_err());
        assert!(client
            .request_reviewers(SLUG, 41, &[account.to_owned()])
            .await
            .is_err());
    }
    for base in [
        "",
        "HEAD",
        ".hidden",
        "feature/name.lock",
        "bad branch",
        "bad.",
    ] {
        assert!(client
            .open_or_find_pr(request("topic", base))
            .await
            .is_err());
        assert!(client.open_or_find_pr(request(base, "main")).await.is_err());
        assert!(client
            .preflight_repo(SLUG, base, ScmPolicy::SingleAccount)
            .await
            .is_err());
        assert!(client
            .preflight_designated_merger(SLUG, base, "Valid-9")
            .await
            .is_err());
    }
    for sha in ["a", "not-a-commit", "reference/name"] {
        assert!(client
            .list_pr_checks_and_comments(SLUG, 41, sha)
            .await
            .is_err());
        assert!(client.candidate_ci(SLUG, "main", sha).await.is_err());
    }
    assert_eq!(fixture.requests.lock().unwrap().len(), 0);
    task.abort();
}

#[tokio::test]
async fn pr_lookup_preserves_ref_bytes_and_never_posts_after_a_failed_lookup() {
    let (client, fixture, task) = setup().await;
    let req = request("topic/欢迎#9&50%=fix+ok", "release/1+2");
    let found = client.open_or_find_pr(req.clone()).await.unwrap();
    assert_eq!(found.number, 41);
    assert!(!found.created);
    let missing = OpenPrRequest {
        repo_slug: "Org-2/other".to_owned(),
        ..req.clone()
    };
    assert!(client.open_or_find_pr(missing).await.is_err());
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|(method, _)| *method == Method::GET));
    let uri = &requests[0].1;
    assert_eq!(uri.path(), "/api/v3/repos/Org-2/repo_3.test/pulls");
    let url = reqwest::Url::parse(&client.config.rest_base_url)
        .unwrap()
        .join(&uri.to_string())
        .unwrap();
    assert_eq!(
        url.query_pairs().into_owned().collect::<Vec<_>>(),
        vec![
            ("state".to_owned(), "open".to_owned()),
            ("head".to_owned(), format!("Org-2:{}", req.head_branch)),
            ("base".to_owned(), req.base_branch)
        ]
    );
    task.abort();
}

#[tokio::test]
async fn ordinary_account_and_repository_names_preserve_the_configured_origin_and_path() {
    let (client, fixture, task) = setup().await;
    let report = client
        .preflight_designated_merger(SLUG, "release/1.2", "Valid-9")
        .await
        .unwrap();
    assert!(report.passed, "{:?}", report.issues);
    assert_eq!(fixture.requests.lock().unwrap().len(), 3);
    assert!(parse_repo_slug("valid-user/.github").is_ok());
    let report = client
        .preflight_repo(SLUG, "release/1+2", ScmPolicy::SingleAccount)
        .await
        .unwrap();
    assert!(report.passed);
    assert_eq!(fixture.requests.lock().unwrap().len(), 7);
    task.abort();
}

#[test]
fn endpoint_configuration_does_not_mix_origins_or_embed_request_fields() {
    for (rest, graphql) in [
        (
            "http://127.0.0.1:8001/api/v3",
            "http://127.0.0.1:8002/api/graphql",
        ),
        (
            "http://127.0.0.1/api/v3?format=json",
            "http://127.0.0.1/api/graphql",
        ),
        (
            "http://127.0.0.1/api/v3",
            "http://127.0.0.1/api/graphql#section",
        ),
    ] {
        let cfg =
            GitHubConfig::new(SecretToken::new("fixture"), None).with_base_urls(rest, graphql);
        assert!(GitHubScmClient::new(cfg).is_err());
    }
}
