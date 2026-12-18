use super::*;
use wiremock::{Mock, MockServer, ResponseTemplate as Reply, matchers::*};
#[tokio::test]
async fn pages_and_origin() {
    let s = MockServer::start().await;
    let a = Api::new(&s.uri(), "mock-only").unwrap();
    Mock::given(method("GET"))
        .and(path("/logs/"))
        .and(query_param("machine", "1"))
        .and(query_param("event_flags", "36"))
        .and(header("Accept", "application/json; version=1.0"))
        .and(header_exists("Authorization"))
        .respond_with(
            Reply::new(200).set_body_string(include_str!("../../tests/fixtures/page.json")),
        )
        .expect(2)
        .mount(&s)
        .await;
    assert_eq!(a.logs(1, None).await.unwrap().value.count, 1);
    let page = format!("{}/logs/?machine=1&event_flags=36&page=2", s.uri());
    a.logs(1, Some(&page)).await.unwrap();
    for url in [
        page.replace("127.0.0.1", "localhost"),
        page.replace("machine=1", "machine=2"),
        page.replace("logs", "other"),
    ] {
        assert!(a.logs(1, Some(&url)).await.is_err());
    }
}
#[tokio::test]
async fn errors_and_retry() {
    let s = MockServer::start().await;
    let a = Api::new(&s.uri(), "mock-only").unwrap();
    for (id, status, n) in [(1, 401, 1), (2, 302, 1), (3, 503, 3)] {
        Mock::given(method("GET"))
            .and(path(format!("/logs/{id}/")))
            .respond_with(
                Reply::new(status)
                    .insert_header("Location", "https://example.org")
                    .set_body_string("private"),
            )
            .expect(n)
            .mount(&s)
            .await;
        let error = a.roast(id).await.err().unwrap();
        if status == 401 {
            assert!(matches!(error, Error::AccessDenied(401)));
        }
        let e = error.to_string();
        assert!(!e.contains("private") && !e.contains("mock-only"));
        assert!(e.contains(&status.to_string()));
    }
}
#[tokio::test]
async fn selection_preserves_pages_and_reports_limits() {
    use crate::RoastQuery;
    let s = MockServer::start().await;
    let api = Api::new(&s.uri(), "mock-only").unwrap();
    let mut page: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/page.json")).unwrap();
    page["next"] = format!("{}/logs/?machine=1&event_flags=36&page=2", s.uri()).into();
    let first = serde_json::to_vec(&page).unwrap();
    Mock::given(path("/logs/"))
        .and(query_param("machine", "1"))
        .respond_with(Reply::new(200).set_body_bytes(first.clone()))
        .expect(2)
        .mount(&s)
        .await;
    page["current_page_no"] = 2.into();
    page["next"] = serde_json::Value::Null;
    page["results"][0]["id"] = 3.into();
    page["results"][0]["batch_no"] = 4.into();
    Mock::given(path("/logs/"))
        .and(query_param("page", "2"))
        .respond_with(Reply::new(200).set_body_json(page))
        .with_priority(1)
        .expect(1)
        .mount(&s)
        .await;
    let q = RoastQuery::new(1);
    let result = q.clone().list(&api).await.unwrap();
    assert!(result.truncated);
    assert_eq!(result.raw_pages, vec![first]);
    let both = q.batches(3..=4).max_pages(2).list(&api).await.unwrap();
    assert_eq!(both.roasts.len(), 2);
    assert_eq!(both.raw_pages.len(), 2);
    assert!(!both.truncated);
}
