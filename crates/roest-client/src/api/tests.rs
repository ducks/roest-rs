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
async fn collection_stays_on_origin_and_never_follows_links() {
    use crate::resources::CollectionPath;
    let server = MockServer::start().await;
    let api = Api::new(&server.uri(), "synthetic-only").unwrap();
    let body = r#"{"results":[{"future":7}],"next":"https://example.org/","additional":true}"#;
    Mock::given(method("GET"))
        .and(path("/fixture/"))
        .respond_with(Reply::new(200).set_body_string(body))
        .expect(1)
        .mount(&server)
        .await;
    let r = api
        .collection(&CollectionPath::new("/fixture/").unwrap())
        .await
        .unwrap();
    assert_eq!(r.raw, body.as_bytes());
    assert_eq!(r.value.rows()[0]["future"], 7);
    assert!(r.value.has_next());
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

#[tokio::test]
async fn streamed_pages_stop_on_consumer_failure() {
    let server = MockServer::start().await;
    let api = Api::new(&server.uri(), "mock-only").unwrap();
    let mut page: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/page.json")).unwrap();
    page["next"] = format!("{}/logs/?machine=1&event_flags=36&page=2", server.uri()).into();
    Mock::given(path("/logs/"))
        .respond_with(Reply::new(200).set_body_json(page))
        .expect(1)
        .mount(&server)
        .await;
    let result = crate::RoastQuery::new(1)
        .max_pages(2)
        .visit_pages(&api, async |p| {
            assert_eq!(p.number, 1);
            assert_eq!(p.roasts.len(), 1);
            assert!(p.raw.is_some());
            Err(Error::InvalidSelection("stop"))
        })
        .await;
    assert!(matches!(result, Err(Error::InvalidSelection("stop"))));
}
#[tokio::test]
async fn ordered_stream_limits_in_flight_captures() {
    use crate::Capture;
    use futures_util::StreamExt;
    let server = MockServer::start().await;
    let api = Api::new(&server.uri(), "mock-only").unwrap();
    assert!(Capture::stream(&api, &[1], 0).is_err());
    assert!(Capture::stream(&api, &[1], 17).is_err());
    for id in 1..=3 {
        let mut log: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/log.json")).unwrap();
        log["id"] = id.into();
        let delay = if id == 1 { 120 } else { 0 };
        Mock::given(path(format!("/logs/{id}/")))
            .respond_with(
                Reply::new(200)
                    .set_body_json(log)
                    .set_delay(Duration::from_millis(delay)),
            )
            .expect(1)
            .mount(&server)
            .await;
    }
    Mock::given(path("/datapoints/"))
        .respond_with(Reply::new(200).set_body_string("[]"))
        .expect(3)
        .mount(&server)
        .await;
    let mut stream = Capture::stream(&api, &[1, 2, 3], 2).unwrap();
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(stream.next().await.unwrap().unwrap().roast.id, "1");
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().any(|r| r.url.path() == "/logs/2/"));
    assert!(!requests.iter().any(|r| r.url.path() == "/logs/3/"));
    for id in ["2", "3"] {
        assert_eq!(stream.next().await.unwrap().unwrap().roast.id, id);
    }
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn linked_resources_are_opt_in_and_preserve_bodies() {
    let server = MockServer::start().await;
    let api = Api::new(&server.uri(), "mock-only").unwrap();
    let mut log: Log = serde_json::from_str(include_str!("../../tests/fixtures/log.json")).unwrap();
    log.machine = format!("{}/machines/1/", server.uri());
    log.meta.profile_data = serde_json::json!({"id":3,"name":"Original"});
    assert!(api.profile_for(&log).await.unwrap().is_none());
    assert!(server.received_requests().await.unwrap().is_empty());
    log.meta.profile = Some(format!("{}/profiles/3/", server.uri()));
    let machine = r#"{ "id": 1, "unknown": [false, null] }"#;
    let profile = r#"{ "id": 3, "name": "Revised" }"#;
    for (route, body) in [("/machines/1/", machine), ("/profiles/3/", profile)] {
        Mock::given(method("GET"))
            .and(path(route))
            .and(header_exists("Authorization"))
            .and(header("Accept", "application/json; version=1.0"))
            .respond_with(Reply::new(200).set_body_string(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    assert_eq!(api.machine_for(&log).await.unwrap().raw, machine.as_bytes());
    let live = api.profile_for(&log).await.unwrap().unwrap();
    assert_eq!(live.raw, profile.as_bytes());
    assert_eq!(live.value["name"], "Revised");
    assert_eq!(log.profile_snapshot().unwrap().name, Some("Original"));
}

#[tokio::test]
async fn linked_resource_boundaries() {
    let server = MockServer::start().await;
    let api = Api::new(&server.uri(), "mock-only").unwrap();
    let mut log: Log = serde_json::from_str(include_str!("../../tests/fixtures/log.json")).unwrap();
    for link in [
        "https://example.org/machines/1/".to_owned(),
        server.uri().replace("://", "://user@") + "/machines/1/",
        format!("{}/profiles/1/", server.uri()),
        format!("{}/../machines/1/", server.uri()),
        format!("{}/machines/1/?q=/1/", server.uri()),
        format!("{}/machines/1/#/1/", server.uri()),
        format!("{}/machines/1/2/", server.uri()),
    ] {
        log.machine = link;
        assert!(matches!(
            api.machine_for(&log).await,
            Err(Error::InvalidLink)
        ));
    }
    log.meta.profile = Some(format!("{}/profiles/7/", server.uri()));
    log.meta.profile_data = serde_json::json!({"id":8});
    assert!(matches!(api.profile_for(&log).await, Err(Error::Mismatch)));
    assert!(server.received_requests().await.unwrap().is_empty());
    log.meta.profile_data = serde_json::Value::Null;
    Mock::given(method("GET"))
        .and(path("/profiles/7/"))
        .respond_with(Reply::new(200).set_body_json(serde_json::json!({"id":8})))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(api.profile_for(&log).await, Err(Error::Mismatch)));
}

#[tokio::test]
async fn explicit_key_transport_is_exclusive_and_checks_reflection() {
    for (name, scheme, expected) in [
        ("X-API-Key", None, "synthetic-key"),
        ("Authorization", Some("Test"), "Test synthetic-key"),
    ] {
        let server = MockServer::start().await;
        let mut api = Api::from_api_key("synthetic-key", name, scheme).unwrap();
        assert!(api.auth.is_sensitive());
        api.base = Url::parse(&server.uri()).unwrap();
        Mock::given(method("GET"))
            .and(header(name, expected))
            .respond_with(Reply::new(200).set_body_string("synthetic-key"))
            .expect(1)
            .mount(&server)
            .await;
        assert!(matches!(
            api.roast(2).await,
            Err(Error::CredentialReflection)
        ));
        let requests = server.received_requests().await.unwrap();
        assert_eq!(
            requests[0].headers.contains_key("authorization"),
            scheme.is_some()
        );
        assert_eq!(
            requests[0].headers.contains_key("x-api-key"),
            scheme.is_none()
        );
    }
    for (name, scheme) in [
        ("Host", None),
        ("Authorization", None),
        ("Authorization", Some("bad\nvalue")),
        ("X-Api-Key", Some("Test")),
    ] {
        assert!(Api::from_api_key("synthetic-key", name, scheme).is_err());
    }
}
