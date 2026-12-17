use super::*;
use engine::Operation::{Debt, Revenue};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

struct Scratch(PathBuf);

#[test]
fn advice_is_scoped_to_message_analysis() {
    use engine::Operation::{Margin, Messages};
    let phase = Phase::for_goals(Focus::Evidence, &[Goal::Recommend]);
    let choices = phase.options(&[Margin, Messages]);
    assert!(
        choices
            .iter()
            .any(|(_, i, c)| *i == 1 && *c == Claim::Prevention)
    );
    assert!(
        !choices
            .iter()
            .any(|(_, i, c)| *i == 0 && *c == Claim::Prevention)
    );
    assert!(
        !Phase::compose(Focus::Evidence)
            .options(&[Messages])
            .iter()
            .any(|(_, _, c)| *c == Claim::Prevention)
    );
}

#[test]
fn rc8_budget_supports_synthesis() {
    let dir = Scratch::new();
    let mut body = json!({"model":"qwen/qwen4-35b-a3b","max_tokens":960,"store":false,"reasoning":{"effort":"none"},
        "provider":{"allow_fallbacks":false,"only":["chutes/fp4"],"require_parameters":true,
        "max_price":{"prompt":5,"completion":40,"request":0}}});
    assert!(provider::reserve(&dir.0, &body.to_string(), false).is_err());
    provider::reserve(&dir.0, &body.to_string(), true).unwrap();
    body["max_tokens"] = json!(961);
    assert!(provider::reserve(&dir.0, &body.to_string(), true).is_err());
    assert!(provider::reserve_slot(&dir.0, true).is_err());
    for _ in 1..40 {
        provider::reserve_slot(&dir.0, false).unwrap();
    }
    assert!(provider::reserve_slot(&dir.0, false).is_err());
    for _ in 0..20 {
        provider::reserve_slot(&dir.0, true).unwrap();
    }
    assert!(provider::reserve_slot(&dir.0, true).is_err());
}

#[test]
fn rc5_budget_persists_across_attempts_and_models() {
    let dir = Scratch::new();
    let mut body = json!({"model":"qwen/qwen4-35b-a3b","max_tokens":512,"store":false,"reasoning":{"effort":"none"},
        "provider":{"allow_fallbacks":false,"only":["chutes/fp4"],"require_parameters":true,
        "max_price":{"prompt":5,"completion":40,"request":0}}});
    let reserve = |v: &Value| provider::reserve(&dir.0, &v.to_string(), false);
    for (field, v) in [
        ("max_tokens", json!(513)),
        ("model", json!("unknown")),
        ("store", json!(true)),
        ("reasoning", json!({})),
    ] {
        let mut bad = body.clone();
        bad[field] = v;
        assert!(reserve(&bad).is_err());
    }
    let mut bad = body.clone();
    bad["provider"]["max_price"]["completion"] = json!(41);
    assert!(reserve(&bad).is_err());
    for i in 0..40 {
        if i == 20 {
            body["model"] = json!("deepseek/deepseek-v4.1-flash-1214");
            body["provider"]["only"] = json!(["modelrun/fp4"]);
        }
        reserve(&body).unwrap();
    }
    assert!(reserve(&body).is_err());
}

#[test]
fn review_requires_fresh_reference_scope_and_relation() {
    let phase = || Phase::for_goals(Focus::Evidence, &[Goal::Review]);
    let current = phase();
    let ops = [Operation::Debt];
    let mut body = json!({"order":[0],"fact_0":current.options(&ops)[0].0,"presentation":"Steps","relation":"Verification"});
    let valid = |v: &Value, p, op| validate_answer(&v.to_string(), p, &[op]).is_ok();
    assert!(valid(&body, current, Operation::Debt));
    assert!(!valid(&body, phase(), Operation::Debt));
    assert!(!valid(&body, current, Operation::Margin));
    body["relation"] = json!("PeriodDynamics");
    assert!(!valid(&body, current, Operation::Debt));
}

#[tokio::test]
#[ignore = "Explicit opt-in: public catalog GET only, no key or inference"]
async fn polza_public_catalog() {
    let mut profile = find_profile("polza").unwrap().clone();
    profile.auth_mode = registry::AuthMode::None;
    let url = profile.base_url;
    let remote = OpenAiCompatible::new(
        Box::leak(Box::new(profile)),
        url,
        None,
        Duration::from_secs(10),
        0,
        false,
    )
    .await
    .unwrap();
    let journal =
        Journal(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.private/preflight"));
    let models = CloudProvider::Remote(remote)
        .list_models(&journal)
        .await
        .unwrap();
    assert!(
        models
            .iter()
            .any(|m| m.id == "google/gemini-3.5-flash-lite")
    );
    assert!(
        models
            .iter()
            .any(|m| m.id == "google/gemini-3.1-flash-lite")
    );
    assert!(models.iter().any(|m| m.id == "z-ai/glm-5.3-flash"));
}

#[tokio::test]
async fn polza_flash_contract() {
    let server = MockServer::start().await;
    let dir = Scratch::new();
    let mut gw = Gateway::for_test(&server, &dir.0, 0);
    let profile = find_profile("polza").unwrap();
    if let CloudProvider::Remote(remote) = &mut gw.provider {
        remote.profile = profile;
    }
    gw.model = "google/gemini-3.1-flash-lite".to_owned();
    Mock::given(method("POST")).respond_with(|req:&wiremock::Request|{
        let body:Value=serde_json::from_slice(&req.body).unwrap();
        let token=&body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]["enum"][0];
        let content=json!({"order":[0],"fact_0":token,"presentation":"Steps","relation":"SingleSummary"}).to_string();
        ResponseTemplate::new(200).set_body_json(json!({
            "model":"google/gemini-3.1-flash-lite",
            "usage":{"prompt_tokens":301,"completion_tokens":12,"total_tokens":313,"cost_rub":0.0061},
            "choices":[{"finish_reason":"stop","message":{"role":"assistant","content":content}}]
        }))
    }).mount(&server).await;
    let result = gw.test_connection().await;
    let wire = server.received_requests().await.unwrap();
    assert_eq!(wire.len(), 1);
    let body: Value = serde_json::from_slice(&wire[0].body).unwrap();
    assert_eq!(body["model"], "google/gemini-3.1-flash-lite");
    assert_eq!(body["reasoning"]["effort"], "minimal");
    assert_eq!(body["provider"]["allow_fallbacks"], false);
    assert_eq!(body["provider"]["require_parameters"], true);
    assert_eq!(
        body["provider"]["only"],
        json!(["google-ai-studio/flex", "google-vertex/global/flex"])
    );
    assert_eq!(body["response_format"]["json_schema"]["strict"], true);
    assert_eq!(body["max_tokens"], 256);
    assert_eq!(
        body["provider"]["max_price"],
        json!({"prompt":20,"completion":120,"request":0})
    );
    assert_eq!(
        serde_json::to_value(result.unwrap()).unwrap()["cost_rub"],
        0.0061
    );
}

#[test]
fn claims_are_bound_to_operation_scope_and_focus() {
    let phase = Phase::compose(Focus::Evidence);
    let token = phase.options(&[Revenue])[0].0.clone();
    let response =
        json!({"order":[0],"fact_0":token,"presentation":"SummaryFirst","relation":"SingleSummary"})
            .to_string();
    assert!(validate_answer(&response, phase, &[Revenue]).is_ok());
    assert!(validate_answer(&response, phase, &[Debt]).is_err());
    assert!(validate_answer(&response, Phase::compose(Focus::Evidence), &[Revenue]).is_err());
    assert!(validate_answer(&response.replace("Range", "Peak"), phase, &[Revenue]).is_err());

    // Reject duplicate index or mismatched fact slot even if token exists in another slot.
    let phase2 = Phase::compose(Focus::Evidence);
    let opts2 = phase2.options(&[Revenue, Debt]);
    let t0 = &opts2[0].0;
    let dup = json!({
        "order": [0, 0],
        "fact_0": t0,
        "fact_1": t0,
        "presentation": "SummaryFirst",
        "relation": "CompareMetrics"
    })
    .to_string();
    assert!(validate_answer(&dup, phase2, &[Revenue, Debt]).is_err());
}

#[tokio::test]
async fn every_cloud_contract_on_loopback() {
    for profile in registry::REGISTRY.iter().filter(|p| p.requires_api_key) {
        let server = MockServer::start().await;
        let dir = Scratch::new();
        let mut gw = Gateway::for_test(&server, &dir.0, 0);
        gw.model = profile.default_model.to_owned();
        if let CloudProvider::Remote(remote) = &mut gw.provider {
            remote.profile = profile;
        }
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .and(header("Authorization", "Bearer synthetic-test-key"))
            .respond_with(|req: &wiremock::Request| {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                let text = body["messages"][1]["content"].as_str().unwrap();
                if let Some(token) = text.split_whitespace().find(|s| s.ends_with(":Range")) {
                    completion(json!({"order":[0],"fact_0":token,"presentation":"Steps","relation":"SingleSummary"}))
                } else {
                    completion(json!({"order":[0],"focus":"Evidence"}))
                }
            })
            .mount(&server)
            .await;
        let catalog = Mock::given(method("GET")).and(path("/v1/models"));
        let catalog = if profile.id == "polza" {
            catalog.and(|req: &wiremock::Request| {
                !req.headers.contains_key("authorization")
                    && req.url.query().is_some_and(|q| q.starts_with("type=chat"))
            })
        } else {
            catalog.and(header("Authorization", "Bearer synthetic-test-key"))
        };
        catalog
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":[{"id":"test"}]})))
            .mount(&server)
            .await;
        gw.list_models().await.unwrap();
        gw.plan(Uuid::new_v4(), &[Revenue]).await.unwrap();
        gw.test_connection().await.unwrap();
        let wire = server.received_requests().await.unwrap();
        assert_eq!(
            wire.len(),
            2 + usize::from(profile.supports_models_endpoint)
        );
        assert_eq!(gw.audit().await.unwrap().lines().count(), 2 * wire.len());
        for req in wire.iter().filter(|r| !r.body.is_empty()) {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["model"], profile.default_model);
            assert_eq!(body["store"], false);
            assert_eq!(
                body["response_format"]["type"],
                if profile.supports_json_schema {
                    "json_schema"
                } else {
                    "json_object"
                }
            );
        }
    }
}

impl Gateway {
    fn for_test(server: &MockServer, dir: &std::path::Path, retries: u8) -> Self {
        let profile = find_profile("openai").unwrap();
        let provider = OpenAiCompatible::for_mock_server(
            profile,
            "synthetic-test-key".into(),
            Duration::from_secs(2),
            retries,
            format!("{}/v1/chat/completions", server.uri()),
        )
        .unwrap();
        Self {
            revision: Uuid::new_v4(),
            catalog: Default::default(),
            provider: CloudProvider::Remote(provider),
            model: "gpt-4.1-mini".into(),
            routing: Default::default(),
            min_group: 5,
            journal: Journal(dir.into()),
            timeout_secs: 2,
            retries,
            temperature_zero: false,
            has_api_key: true,
        }
    }
}

impl Scratch {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.private")
            .join(format!("gateway-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn completion(content: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "choices":[{"finish_reason":"stop","message":{"role":"assistant","content":content.to_string()}}]
    }))
}

#[tokio::test]
async fn interrupted_audit_after_post_stops_retries() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 1);
    let log = dir.0.join("audit.jsonl");
    let path = log.clone();
    Mock::given(method("POST"))
        .respond_with(move |_: &wiremock::Request| {
            fs::rename(&path, path.with_extension("saved")).unwrap();
            fs::create_dir(&path).unwrap();
            ResponseTemplate::new(503)
        })
        .mount(&server)
        .await;
    assert!(gateway.plan(Uuid::new_v4(), &[Debt]).await.is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    fs::remove_dir(&log).unwrap();
    fs::rename(log.with_extension("saved"), &log).unwrap();
    let raw = gateway.audit().await.unwrap();
    let event: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(event["delivery_status"], "attempted");
    assert_eq!(fs::read_to_string(log).unwrap(), raw);
}

#[tokio::test]
async fn no_delivery_without_a_complete_journal_record() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    let log = dir.0.join("audit.jsonl");
    fs::create_dir(&log).unwrap();
    assert!(gateway.list_models().await.is_err());
    assert!(gateway.plan(Uuid::new_v4(), &[Debt]).await.is_err());
    fs::remove_dir(&log).unwrap();
    fs::write(&log, b"{").unwrap();
    assert!(gateway.plan(Uuid::new_v4(), &[Debt]).await.is_err());
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(gateway.attempts(), 0);
}

#[tokio::test]
async fn runtime_selection_does_not_trust_free_form_metadata_or_client_approval() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gw = Gateway::for_test(&server, &dir.0, 0);
    let mut cfg = GatewayConfig {
        provider_id: "openai".into(),
        base_url: None,
        model: Some("ivan-petrov".into()),
        api_key: Some("synthetic-test-key".into()),
        timeout_secs: 2,
        retries: 0,
        min_group: 5,
        temperature_zero: true,
        custom_admin_approved: true,
        routing: Default::default(),
    };
    assert!(
        gw.reconfigure(cfg.clone())
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("catalog")
    );
    cfg.model = None;
    cfg.base_url = Some("https://api.openai.com/v1/person".into());
    assert!(gw.reconfigure(cfg.clone()).await.is_err());
    cfg.provider_id = "custom".into();
    cfg.base_url = Some(format!("https://{}.invalid/v1", Uuid::new_v4()));
    assert!(
        gw.reconfigure(cfg)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("not approved on server")
    );
    assert_eq!(gw.attempts(), 0);
}

#[tokio::test]
async fn invalid_dsl_still_counts_the_http_response_and_retries() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gw = Gateway::for_test(&server, &dir.0, 1);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(completion(
            json!({"order":[0],"fact_0":"stale:Range","presentation":"Steps","relation":"SingleSummary"}),
        ))
        .mount(&server)
        .await;
    let mut stats = GatewayCallStats::default();
    assert!(
        gw.compose_with_context(
            Uuid::new_v4(),
            &[Revenue],
            Goal::Result,
            Focus::Evidence,
            &mut stats
        )
        .await
        .is_err()
    );
    assert_eq!(
        (stats.network_calls, stats.responses, stats.audit_ids.len()),
        (2, 1, 2)
    );
    assert_eq!(stats.attempts, 2);
    assert!(stats.latency_ms >= 250);
}

#[tokio::test]
async fn cancellation_after_delivery_still_records_the_result() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gw = Gateway::for_test(&server, &dir.0, 0);
    let delivered = std::sync::Arc::new(tokio::sync::Notify::new());
    let signal = delivered.clone();
    Mock::given(method("GET"))
        .respond_with(move |_: &wiremock::Request| {
            signal.notify_one();
            ResponseTemplate::new(200)
                .set_body_json(json!({"data":[]}))
                .set_delay(Duration::from_millis(100))
        })
        .mount(&server)
        .await;
    let task = tokio::spawn(async move { gw.list_models().await });
    tokio::time::timeout(Duration::from_secs(2), delivered.notified())
        .await
        .unwrap();
    task.abort();
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(
        Journal(dir.0.clone()).read().await.unwrap().lines().count(),
        2
    );
}

#[tokio::test]
async fn review_wire_excludes_canaries_and_has_a_paired_digest() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    Mock::given(method("POST")).and(path("/v1/chat/completions"))
        .respond_with(|req:&wiremock::Request|{
            let body:Value=serde_json::from_slice(&req.body).unwrap();
            let choices=&body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]["enum"];
            completion(json!({"order":[0],"fact_0":choices[1],"presentation":"Steps","relation":"Verification"}))
        }).mount(&server).await;
    for (name, threshold) in [("CANARY_FIRST", 981237), ("CANARY_SECOND", 971329)] {
        let q = engine::parse(
            format!(
                "Топ-3 должников с долгом выше {threshold} рублей. Сделай вывод о концентрации. {name}"
            ),
            "2026-12-01".parse().unwrap(),
        );
        let mut stats = GatewayCallStats::default();
        let review = gateway
            .compose_with_goals(
                Uuid::new_v4(),
                &q.ops,
                &[Goal::Review],
                Focus::Evidence,
                &mut stats,
            )
            .await
            .unwrap();
        assert_eq!(review.claims, [Claim::StressTest]);
        assert_eq!((stats.network_calls, stats.responses), (1, 1));
    }
    let wire = server.received_requests().await.unwrap();
    let audit = gateway.audit().await.unwrap();
    let records: Vec<Value> = audit
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!((wire.len(), records.len()), (2, 4));
    let mut previous = String::new();
    for (req, pair) in wire.iter().zip(records.as_chunks::<2>().0) {
        let raw = std::str::from_utf8(&req.body).unwrap();
        assert!(raw.is_ascii());
        for marker in [
            "CANARY",
            "981237",
            "971329",
            "2026",
            "synthetic-test-key",
            "Rank",
            "Above",
            "Below",
        ] {
            assert!(!raw.contains(marker) && !pair[0]["request_body"].to_string().contains(marker));
        }
        assert_eq!(
            pair[0]["payload_sha256"],
            format!("{:x}", Sha256::digest(&req.body))
        );
        assert_eq!(pair[0]["audit_id"], pair[1]["audit_id"]);
        let body: Value = serde_json::from_str(raw).unwrap();
        let user = body["messages"][1]["content"].as_str().unwrap();
        assert_ne!(user, previous);
        previous = user.to_owned();
    }
}

#[tokio::test]
async fn models_requires_a_paired_secret_free_audit() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":[{"id":"test"}]})))
        .mount(&server)
        .await;
    assert_eq!(gateway.list_models().await.unwrap(), ["test"]);
    assert_eq!(gateway.attempts(), 1);
    let audit = gateway.audit().await.unwrap();
    let entries: Vec<Value> = audit
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["method"], "GET");
    assert_eq!(entries[0]["audit_id"], entries[1]["audit_id"]);
    assert_eq!(entries[1]["delivery_status"], "received");
    assert!(!audit.contains("synthetic-test-key"));
    assert!(!audit.to_lowercase().contains("authorization"));
}

#[tokio::test]
async fn retries_are_bounded_and_individually_audited() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 1);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).set_body_string("private-provider-error"))
        .mount(&server)
        .await;
    let error = gateway.plan(Uuid::new_v4(), &[Debt]).await.unwrap_err();
    assert!(!format!("{error:?}").contains("private-provider-error"));
    let audit = gateway.audit().await.unwrap();
    assert!(!audit.contains("private-provider-error"));
    let wire = server.received_requests().await.unwrap();
    assert_eq!(wire.len(), 2);
    assert_eq!(gateway.attempts(), 2);
    let lines: Vec<Value> = audit
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert_ne!(lines[0]["audit_id"], lines[2]["audit_id"]);
    assert_eq!(wire[0].body, wire[1].body);
    for (pair, request) in lines.as_chunks::<2>().0.iter().zip(wire) {
        let record = &pair[0];
        assert_eq!(record["audit_id"], pair[1]["audit_id"]);
        assert_eq!(pair[1]["http_status"], 503);
        assert_eq!(pair[1]["delivery_status"], "failed");
        assert_eq!(
            record["payload_sha256"],
            format!("{:x}", Sha256::digest(request.body))
        );
    }
}

#[tokio::test]
async fn formatting_only_is_not_a_valid_answer() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    Mock::given(method("POST"))
        .respond_with(completion(json!({"order":[0],"presentation":"Steps"})))
        .mount(&server)
        .await;
    assert!(gateway.compose(Uuid::new_v4(), &[Revenue]).await.is_err());
}

#[tokio::test]
async fn composition_uses_only_permitted_presentation_and_fact_references() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    for mode in 0..6 {
        Mock::given(method("POST"))
            .respond_with(move |req:&wiremock::Request|{
                let body:Value=serde_json::from_slice(&req.body).unwrap();
                let f0=&body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]["enum"];
                let f1=&body["response_format"]["json_schema"]["schema"]["properties"]["fact_1"]["enum"];
                completion(match mode {
                    0=>json!({"order":[1,0],"fact_0":f0[0],"fact_1":f1[0],"presentation":"TableFirst","relation":"CompareMetrics"}),
                    1=>json!({"order":[0,1],"fact_0":f0[0],"fact_1":f1[0],"presentation":"Steps","relation":"CompareMetrics"}),
                    2=>json!({"order":[0,1],"fact_0":"unknown:Range","fact_1":f1[0],"presentation":"SummaryFirst","relation":"CompareMetrics"}),
                    3=>json!({"order":[0,1],"fact_0":f0[0],"fact_1":f1[0],"presentation":"private-provider-error","relation":"CompareMetrics"}),
                    4=>json!({"order":[1,1],"fact_0":f0[0],"fact_1":f1[1],"presentation":"TableFirst","relation":"CompareMetrics"}),
                    _=>json!({"order":[1,0],"fact_0":f0[0],"fact_1":f1[0],"presentation":"TableFirst","relation":"CompareMetrics","answer":"invented"}),
                })
            })
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    let ops = &[Revenue, Debt];
    let outline = gateway.compose_answer(Uuid::new_v4(), ops).await.unwrap();
    assert_eq!(outline.order, [1, 0]);
    assert_eq!(outline.presentation, Presentation::TableFirst);
    assert_eq!(gateway.compose(Uuid::new_v4(), ops).await.unwrap(), [0, 1]);
    for _ in 0..4 {
        assert!(gateway.compose(Uuid::new_v4(), ops).await.is_err());
    }
    assert_eq!(gateway.attempts(), 6);
    let wire = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&wire[0].body).unwrap();
    assert_eq!(
        body["response_format"]["json_schema"]["schema"]["properties"]["presentation"]["enum"],
        json!(["SummaryFirst", "TableFirst", "Steps"])
    );
    assert!(wire.iter().skip(1).all(|r| r.body != wire[0].body));
}

#[tokio::test]
async fn mock_has_no_audit_file() {
    let dir = Scratch::new();
    let gateway = Gateway {
        revision: Uuid::new_v4(),
        catalog: Default::default(),
        provider: CloudProvider::Mock(MockProvider),
        model: "mock-v1".into(),
        routing: Default::default(),
        journal: Journal(dir.0.clone()),
        min_group: 5,
        timeout_secs: 5,
        retries: 0,
        temperature_zero: false,
        has_api_key: false,
    };
    let id = Uuid::new_v4();
    assert_eq!(gateway.plan(id, &[Revenue]).await.unwrap(), [Revenue]);
    assert!(!dir.0.join("audit.jsonl").exists());
    assert_eq!(gateway.audit().await.unwrap(), "");
}

#[tokio::test]
async fn rejected_completion_still_counts_reported_usage() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "usage":{"cost_rub":0.012,"prompt_tokens":12,"completion_tokens":512},
            "choices":[{"finish_reason":"length","message":{"role":"assistant","content":"{"}}]
        })))
        .mount(&server)
        .await;
    let mut stats = GatewayCallStats::default();
    assert!(
        gateway
            .plan_with_goals(Uuid::new_v4(), &[Debt], &[Goal::Result], &mut stats)
            .await
            .is_err()
    );
    assert_eq!(stats.costs_rub.len(), 1);
    assert_eq!(stats.completion_tokens, 512);
}

#[tokio::test]
async fn no_redirects_and_no_retry_on_invalid_success() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let other = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 1);
    for template in [
        ResponseTemplate::new(307).insert_header("Location", other.uri()),
        ResponseTemplate::new(200).set_body_string(" ".repeat(32769) + r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"{\"order\":[0]}"}}]}"#),
        ResponseTemplate::new(200).set_body_json(json!({"choices":[{"finish_reason":"length","message":{"role":"assistant","content":"{\"order\":[0]}"}}]})),
        ResponseTemplate::new(200).set_body_json(json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","refusal":"denied","content":"{\"order\":[0]}"}}]})),
        ResponseTemplate::new(200).set_body_json(json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","tool_calls":[],"content":"{\"order\":[0]}"}}]})),
    ] {
        Mock::given(method("POST")).respond_with(template).up_to_n_times(1).mount(&server).await;
        assert!(gateway.plan(Uuid::new_v4(), &[Debt]).await.is_err());
    }
    assert_eq!(gateway.attempts(), 5);
    assert!(other.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn presentation_must_be_a_json_string() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    Mock::given(method("POST"))
        .respond_with(|req:&wiremock::Request|{
            let body:Value=serde_json::from_slice(&req.body).unwrap();
            let token=&body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]["enum"][0];
            completion(json!({"order":[0],"fact_0":token,"presentation":{"SummaryFirst":null},"relation":"SingleSummary"}))
        })
        .mount(&server)
        .await;
    assert!(gateway.compose(Uuid::new_v4(), &[Revenue]).await.is_err());
}

#[tokio::test]
async fn timeout_is_a_single_logged_attempt() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let mut gateway = Gateway::for_test(&server, &dir.0, 0);
    if let CloudProvider::Remote(ref mut remote) = gateway.provider {
        *remote = OpenAiCompatible::for_mock_server(
            find_profile("openai").unwrap(),
            "synthetic-test-key".into(),
            Duration::from_millis(150),
            0,
            format!("{}/v1/chat/completions", server.uri()),
        )
        .unwrap();
    }
    Mock::given(method("POST"))
        .respond_with(completion(json!({"order":[0]})).set_delay(Duration::from_secs(1)))
        .mount(&server)
        .await;
    assert!(gateway.plan(Uuid::new_v4(), &[Debt]).await.is_err());
    let audit = gateway.audit().await.unwrap();
    assert_eq!(audit.lines().count(), 2);
    assert!(audit.lines().last().unwrap().contains("failed"));
    assert_eq!(gateway.attempts(), 1);
}

#[tokio::test]
async fn mock_and_policy_decisions_are_not_counted_as_network_attempts() {
    let dir = Scratch::new();
    let gateway = Gateway {
        revision: Uuid::new_v4(),
        catalog: Default::default(),
        provider: CloudProvider::Mock(MockProvider),
        model: "mock-v1".into(),
        routing: Default::default(),
        journal: Journal(dir.0.clone()),
        min_group: 5,
        timeout_secs: 5,
        retries: 0,
        temperature_zero: false,
        has_api_key: false,
    };
    assert_eq!(gateway.provider(), "mock");
    assert_eq!(gateway.min_group(), 5);
    let id = Uuid::new_v4();
    assert!(gateway.audit().await.unwrap().is_empty());
    assert!(gateway.plan(id, &[]).await.is_err());
    assert!(gateway.plan(id, &[Debt, Debt]).await.is_err());
    gateway.blocked(id).await.unwrap();
    assert!(gateway.audit().await.unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("policy.jsonl"))
            .unwrap()
            .lines()
            .count(),
        3
    );
    assert_eq!(
        gateway.plan(id, &[Revenue, Debt]).await.unwrap(),
        [Revenue, Debt]
    );
    assert_eq!(gateway.compose(id, &[Revenue, Debt]).await.unwrap(), [0, 1]);
    assert_eq!(gateway.attempts(), 0);
}

#[tokio::test]
async fn unsolicited_or_missing_tools_cannot_be_executed() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    for mut data in [
        json!({"order":[1]}),
        json!({"order":[0,0]}),
        json!({"order":[0,2]}),
        json!({"order":[0,1],"sql":"private-provider-error"}),
        json!({"order":["Revenue","Debt"]}),
    ] {
        data["focus"] = json!("Evidence");
        Mock::given(method("POST"))
            .respond_with(completion(data))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let error = gateway
            .plan(Uuid::new_v4(), &[Revenue, Debt])
            .await
            .unwrap_err();
        assert!(!format!("{error:?}").contains("private-provider-error"));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn wire_plan_is_prelogged_byte_for_byte_and_reorders_only_requested_tools() {
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let log = dir.0.join("audit.jsonl");
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("Authorization", "Bearer synthetic-test-key"))
        .respond_with(move |_: &wiremock::Request| {
            if log.exists() && fs::metadata(&log).unwrap().len() > 0 {
                completion(json!({"order":[1,0],"focus":"Highlights"}))
            } else {
                ResponseTemplate::new(400)
            }
        })
        .mount(&server)
        .await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);
    let id = Uuid::new_v4();
    let plan = gateway.plan(id, &[Revenue, Debt]).await.unwrap();
    assert_eq!(plan, [Debt, Revenue]);
    let wire = server.received_requests().await.unwrap();
    assert_eq!(wire.len(), 1);
    let body = std::str::from_utf8(&wire[0].body).unwrap();
    let audit = gateway.audit().await.unwrap();
    let record: Value = serde_json::from_str(audit.lines().next().unwrap()).unwrap();
    assert_eq!(record["request_id"], id.to_string());
    assert_eq!(record["delivery_status"], "attempted");
    assert_eq!(
        record["payload_sha256"],
        format!("{:x}", Sha256::digest(body))
    );
    assert!(audit.contains(&format!("\"request_body\":{body}")));
    assert!(
        record["request_body"]["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("Revenue")
    );
    assert!(!body.contains(&id.to_string()));
    assert!(!audit.contains("synthetic-test-key"));
}

#[test]
fn metadata_is_not_a_free_text_channel() {
    for model in [
        "79001234567",
        "employee-000000000001",
        "test@invalid",
        "../secret",
        "qwen3:8b-cloud",
    ] {
        assert!(!valid_model_id(model));
    }
}

#[test]
fn registry_and_ssrf_url_validation() {
    for id in [
        "mock",
        "ollama",
        "openai",
        "openrouter",
        "vibecode",
        "proxyapi",
        "aitunnel",
        "polza",
        "routerai",
        "gptunnel",
        "genapi",
        "vsegpt",
        "llmlink",
        "neurongate",
        "custom",
    ] {
        assert!(find_profile(id).is_some(), "missing profile {id}");
    }
    let openai = find_profile("openai").unwrap();
    assert!(provider::validate_base_url("https://api.openai.com/v1", openai, false).is_ok());
    assert!(provider::validate_base_url("http://api.openai.com/v1", openai, false).is_err());
    assert!(provider::validate_base_url("https://evil.example/v1", openai, false).is_err());

    let ollama = find_profile("ollama").unwrap();
    assert!(provider::validate_base_url("http://127.0.0.1:11434/v1", ollama, false).is_ok());
    assert!(provider::validate_base_url("http://192.168.1.10:11434/v1", ollama, false).is_err());
    assert!(provider::validate_base_url("http://127.0.0.1:8787/api", ollama, false).is_err());

    let custom = find_profile("custom").unwrap();
    assert!(provider::validate_base_url("https://llm.corp.example/v1", custom, false).is_err());
    assert!(provider::validate_base_url("https://llm.corp.example/v1", custom, true).is_ok());
    assert!(provider::validate_base_url("https://127.0.0.1/v1", custom, true).is_err());
    assert!(provider::validate_base_url("https://10.0.0.1/v1", custom, true).is_err());
    for host in [
        "[::ffff:127.0.0.1]",
        "[64:ff9b::a00:1]",
        "198.18.0.1",
        "169.254.169.254",
        "100.64.0.1",
    ] {
        assert!(provider::validate_base_url(&format!("https://{host}/v1"), custom, true).is_err());
    }
}

#[tokio::test]
async fn invalid_structured_llm_response_and_duplicate_fact_reference_are_rejected_and_classified()
{
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gateway = Gateway::for_test(&server, &dir.0, 0);

    // Case 10: Invalid structured JSON response -> schema_mismatch / invalid_json
    Mock::given(method("POST"))
        .respond_with(completion(json!({"unexpected": true})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let mut stats = GatewayCallStats::default();
    let err_invalid = gateway
        .compose_with_goals(
            Uuid::new_v4(),
            &[Revenue, Debt],
            &[Goal::Result, Goal::Count],
            Focus::Evidence,
            &mut stats,
        )
        .await
        .unwrap_err();
    assert_eq!(classify_error(&err_invalid), "schema_mismatch");

    // Case 11a: Duplicate order index [0, 0] -> duplicate_or_missing_fact
    Mock::given(method("POST"))
        .respond_with(|req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let f0 = &body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]
                ["enum"][0];
            let f1 = &body["response_format"]["json_schema"]["schema"]["properties"]["fact_1"]
                ["enum"][0];
            completion(json!({
                "order": [0, 0],
                "fact_0": f0,
                "fact_1": f1,
                "presentation": "SummaryFirst",
                "relation": "OrderVsRealization"
            }))
        })
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let err_dup_order = gateway
        .compose_with_goals(
            Uuid::new_v4(),
            &[Revenue, Debt],
            &[Goal::Result, Goal::Count],
            Focus::Evidence,
            &mut stats,
        )
        .await
        .unwrap_err();
    assert_eq!(classify_error(&err_dup_order), "duplicate_or_missing_fact");

    // Case 11b: Duplicate fact_0 token passed in fact_1 -> duplicate_or_missing_fact or unknown_predicate
    Mock::given(method("POST"))
        .respond_with(|req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let f0 = &body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]
                ["enum"][0];
            completion(json!({
                "order": [0, 1],
                "fact_0": f0,
                "fact_1": f0,
                "presentation": "SummaryFirst",
                "relation": "OrderVsRealization"
            }))
        })
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let err_dup_token = gateway
        .compose_with_goals(
            Uuid::new_v4(),
            &[Revenue, Debt],
            &[Goal::Result, Goal::Count],
            Focus::Evidence,
            &mut stats,
        )
        .await
        .unwrap_err();
    assert!(matches!(
        classify_error(&err_dup_token),
        "duplicate_or_missing_fact" | "unknown_predicate"
    ));
}

#[tokio::test]
async fn polza_glm_and_routing_adapt_parameters_without_lock() {
    let server = MockServer::start().await;
    let dir = Scratch::new();
    let mut gw = Gateway::for_test(&server, &dir.0, 0);
    let profile = find_profile("polza").unwrap();
    if let CloudProvider::Remote(remote) = &mut gw.provider {
        remote.profile = profile;
    }
    gw.model = "z-ai/glm-5.3-flash".to_owned();
    Mock::given(method("POST"))
        .respond_with(|req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let token =
                &body["response_format"]["json_schema"]["schema"]["properties"]["fact_0"]["enum"][0];
            completion(json!({"order":[0],"fact_0":token,"presentation":"SummaryFirst","relation":"SingleSummary"}))
        })
        .mount(&server)
        .await;
    gw.test_connection().await.unwrap();
    let wire = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&wire[0].body).unwrap();
    // GLM 5.3 Flash does NOT support "minimal" reasoning effort; must omit reasoning & NOT lock google-vertex/global/flex.
    assert_eq!(body["model"], "z-ai/glm-5.3-flash");
    assert!(body.get("reasoning").is_none());
    assert_eq!(body["max_tokens"], 960);
    assert_eq!(body["provider"]["allow_fallbacks"], false);
    assert_eq!(body["provider"]["require_parameters"], true);
    let only: Vec<String> = serde_json::from_value(body["provider"]["only"].clone()).unwrap();
    assert!(!only.is_empty());
    assert!(!only.contains(&"google-vertex/global/flex".to_owned()));
}

#[tokio::test]
async fn http_error_codes_are_safely_classified_without_raw_body_leakage() {
    let server = MockServer::start().await;
    let dir = Scratch::new();
    let gw = Gateway::for_test(&server, &dir.0, 0);
    let cases = [
        (
            400,
            json!({"error":{"message":"invalid reasoning_effort: sensitive-raw-text"}}),
            "incompatible_parameter",
        ),
        (
            401,
            json!({"error":{"message":"bad key sk-secret-raw"}}),
            "auth_failed",
        ),
        (
            402,
            json!({"error":{"message":"insufficient balance"}}),
            "insufficient_balance",
        ),
        (
            403,
            json!({"error":{"message":"forbidden raw details"}}),
            "access_forbidden",
        ),
        (
            404,
            json!({"error":{"message":"model not found"}}),
            "model_unavailable",
        ),
        (
            429,
            json!({"error":{"message":"rate limit raw"}}),
            "rate_limited",
        ),
        (
            503,
            json!({"error":{"message":"no provider available for google-vertex/global/flex"}}),
            "route_unavailable",
        ),
    ];
    for (status, body, expected_code) in cases {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let err = gw.plan(Uuid::new_v4(), &[Revenue]).await.unwrap_err();
        assert_eq!(classify_error(&err), expected_code);
        assert_eq!(extract_http_status(&err), Some(status));
        let rendered = format!("{err:?}");
        assert!(!rendered.contains("sensitive-raw-text"));
        assert!(!rendered.contains("sk-secret-raw"));
        assert!(!rendered.contains("forbidden raw details"));
    }
    let audit = gw.audit().await.unwrap();
    assert!(!audit.contains("sensitive-raw-text"));
    assert!(!audit.contains("sk-secret-raw"));
    assert!(audit.contains("\"error_code\":\"route_unavailable\""));
    assert!(audit.contains("\"http_status\":503"));
}

#[tokio::test]
async fn catalog_rejects_unstructured_model_and_preserves_capabilities() {
    let bytes = json!({
        "data": [
            {
                "id": "z-ai/glm-5.3-flash",
                "name": "Z.ai: GLM 5.3 Flash",
                "supported_parameters": ["max_tokens","temperature","response_format","structured_outputs","reasoning","reasoning_effort"],
                "top_provider": {
                    "name": "z-ai/fp8",
                    "pricing": {"prompt_per_million": "18.33", "completion_per_million": "61.12"},
                    "capabilities": {
                        "json_schema_strict": {"status": "supported"},
                        "json_object": {"status": "supported"},
                        "reasoning_effort": {"status": "supported", "values": ["max","high","low"]}
                    }
                },
                "providers": []
            },
            {
                "id": "z-ai/glm-4.5v",
                "name": "Z.AI: GLM 4.5V",
                "supported_parameters": ["max_tokens","temperature"],
                "providers": []
            }
        ]
    })
    .to_string()
    .into_bytes();
    let entries = provider::parse_catalog_response(&bytes, None, "polza").unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].json_schema, SupportLevel::Supported);
    assert_eq!(entries[1].json_schema, SupportLevel::Unsupported);
    assert_eq!(entries[1].json_object, SupportLevel::Unsupported);

    let cfg = GatewayConfig {
        provider_id: "polza".into(),
        base_url: None,
        model: Some("z-ai/glm-4.5v".into()),
        api_key: Some("synthetic-test-key".into()),
        timeout_secs: 20,
        retries: 0,
        min_group: 5,
        temperature_zero: true,
        custom_admin_approved: false,
        routing: RoutingOptions::default(),
    };
    let dir = Scratch::new();
    let server = MockServer::start().await;
    let gw = Gateway::for_test(&server, &dir.0, 0);
    let err = gw
        .reconfigure_with_catalog(cfg, &entries)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("structured JSON output"));
}

#[tokio::test]
async fn polza_reasoning_disable_budget_and_truncation_diagnostics() {
    let server = MockServer::start().await;
    let dir = Scratch::new();
    // Dynamically parsed Polza catalog entry (model-agnostic capability detection)
    let cat_bytes = json!({
        "data": [{
            "id": "vendor/reasoning-model",
            "name": "Vendor Reasoning",
            "reasoning": {"supported_efforts": ["xhigh", "high", "low", "none"]},
            "supported_parameters": ["reasoning", "max_tokens", "temperature", "response_format", "structured_outputs"],
            "providers": [{
                "name": "route-a",
                "pricing": {"prompt_per_million": "3.0", "completion_per_million": "18.0"},
                "supported_parameters": ["reasoning", "max_tokens", "temperature", "response_format", "structured_outputs"],
                "capabilities": {
                    "json_schema_strict": {"status": "supported"},
                    "json_object": {"status": "supported"},
                    "reasoning_effort": {"status": "supported", "values": ["xhigh", "high", "low", "none"]}
                }
            }, {
                "name": "route-no-none",
                "pricing": {"prompt_per_million": "2.0", "completion_per_million": "15.0"},
                "supported_parameters": ["reasoning", "max_tokens", "temperature", "response_format"],
                "capabilities": {
                    "json_schema_strict": {"status": "rejected"},
                    "json_object": {"status": "supported"},
                    "reasoning_effort": {"status": "supported", "values": ["low", "medium", "high"]}
                }
            }]
        }]
    })
    .to_string()
    .into_bytes();
    let entries = provider::parse_catalog_response(&cat_bytes, None, "polza").unwrap();
    assert!(entries[0].reasoning_efforts.contains(&"none".to_owned()));

    let mut gw = Gateway::for_test(&server, &dir.0, 0);
    if let CloudProvider::Remote(remote) = &mut gw.provider {
        remote.profile = find_profile("polza").unwrap();
    }
    gw.model = "vendor/reasoning-model".to_owned();
    gw.set_catalog(entries);

    // 1. Simulated finish_reason=length with content=null & reasoning_content -> TRUNCATED + usage recorded
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{
                "finish_reason": "length",
                "message": {"role": "assistant", "content": null, "reasoning_content": "thinking..."}
            }],
            "usage": {"prompt_tokens": 407, "completion_tokens": 960, "total_tokens": 1367}
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    let req = cloud::SafeSemanticRequest {
        candidates: vec![Revenue],
        period_relation: cloud::PeriodRelation::SinglePeriod,
        grouping: cloud::SafeGrouping::Period,
        independent_filters: 0,
        has_limit: false,
        has_repayment_scenario: false,
        has_cost_counterfactual: false,
        has_alternative_scenarios: false,
        has_unit_ratio: false,
        has_cost_price_audit: false,
        has_dialogue_context: false,
        asks_cost: false,
        asks_efficiency: false,
        asks_financial_result: false,
        asks_divergence: false,
        wants_explanation: false,
        wants_recommendation: false,
        wants_risks: false,
        wants_compact: false,
        wants_no_table: false,
    };
    let mut stats = GatewayCallStats::default();
    let err = gw
        .interpret_semantic_plan(Uuid::new_v4(), &req, &mut stats)
        .await
        .unwrap_err();
    assert_eq!(safe_rejection_code(&err), "TRUNCATED", "err={err:#}");
    assert_eq!(stats.completion_tokens, 960);

    // 2. Valid completion -> verifies reasoning={"effort":"none"}, max_tokens=2048, price limits & route-a selected
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{
                "finish_reason": "stop",
                "message": {"role": "assistant", "content": cloud::MINIMAL_VALID_DAG_EXAMPLE}
            }],
            "usage": {"prompt_tokens": 400, "completion_tokens": 80, "total_tokens": 480}
        })))
        .mount(&server)
        .await;
    let plan = gw
        .interpret_semantic_plan(Uuid::new_v4(), &req, &mut stats)
        .await
        .unwrap();
    assert_eq!(plan.ordered_ops, vec![Revenue]);

    let received = server.received_requests().await.unwrap();
    let wire: Value = serde_json::from_slice(&received[1].body).unwrap();
    assert_eq!(wire["reasoning"]["effort"], "none");
    assert_eq!(wire["max_tokens"], 2048);
    assert_eq!(wire["provider"]["only"], json!(["route-a"]));
    assert_eq!(wire["provider"]["max_price"]["prompt"], 20);
    assert_eq!(wire["provider"]["max_price"]["completion"], 120);
}
