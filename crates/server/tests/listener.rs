//! The service against the fake controller in this process: the reads, the metrics listener and
//! the interface port.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;
use vistapool_fake::{FakeState, Template};
use vistapool_ui::settings::Settings;
use vistapool_ui::{app, build, metrics, recorder};

const PAGE: &str = "<html><body><p>Node UUID: 00AB</p><table>\n<tr><td>Temperature</td><td>28.2 &#176;C</td></tr>\n<tr><td>pH</td><td>7.00</td></tr>\n<tr><td>ORP</td><td>7.47 mV</td></tr>\n<tr><td>Chlorine concentration</td><td>not available</td></tr>\n<tr><td>Conductivity</td><td>not available</td></tr>\n</table></body></html>";

async fn fake() -> (Arc<FakeState>, u16, u16) {
    let (state, ports) = fake_with_sources().await;
    (state, ports.device, ports.control)
}

struct Ports {
    device: u16,
    control: u16,
    modbus: u16,
    cloud: u16,
}

const CLOUD_EMAIL: &str = "pool@example.org";
const CLOUD_PASSWORD: &str = "Cloud-Secret-1";

async fn fake_with_sources() -> (Arc<FakeState>, Ports) {
    let cloud = vistapool_fake::cloud::CloudFake::new(CLOUD_EMAIL.into(), CLOUD_PASSWORD.into());
    let state = Arc::new(FakeState::new(Template::parse(PAGE).unwrap(), Duration::from_secs(30), vistapool_fake::modbus::ModbusFake::new(1), cloud));
    let listen = || async { tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap() };
    let listeners = vistapool_fake::Listeners { device: listen().await, control: listen().await, modbus: listen().await, cloud: listen().await };
    let port = |l: &tokio::net::TcpListener| l.local_addr().unwrap().port();
    let ports = Ports { device: port(&listeners.device), control: port(&listeners.control), modbus: port(&listeners.modbus), cloud: port(&listeners.cloud) };
    vistapool_fake::start(state.clone(), listeners).await;
    (state, ports)
}

async fn service(pairs: &[(&str, String)]) -> Arc<app::AppState> {
    let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    build(Settings::from_lookup(|name| map.get(name).cloned()).unwrap()).await.unwrap()
}

async fn received(control: u16) -> Vec<(String, String)> {
    let answer: serde_json::Value = reqwest::get(format!("http://127.0.0.1:{control}/_fake/requests")).await.unwrap().json().await.unwrap();
    answer.as_array().unwrap().iter().map(|r| (r["method"].as_str().unwrap().to_owned(), r["path"].as_str().unwrap().to_owned())).collect()
}

async fn get(router: axum::Router, path: &str, token: Option<&str>) -> (StatusCode, String, String) {
    let mut request = Request::get(path);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = router.oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    let status = response.status();
    let kind = response.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    let body = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    (status, kind, body)
}

fn token_file(token: &str) -> String {
    let directory = std::env::temp_dir().join(format!("vistapool-ui-listener-{}", vistapool_ui::session::random_token()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("token");
    std::fs::write(&file, format!("{token}\n")).unwrap();
    file.display().to_string()
}

#[tokio::test]
async fn a_round_reads_the_page_with_one_get_and_the_metrics_name_its_values() {
    let (_fake, device, control) = fake().await;
    let state = service(&[("VISTAPOOL_URL", format!("http://127.0.0.1:{device}")), ("METRICS_PORT", "8619".into())]).await;
    recorder::poll(&state).await;
    assert_eq!(received(control).await, vec![("GET".to_owned(), "/".to_owned())], "one GET of the root, nothing else");
    let (status, kind, body) = get(metrics::router(state.clone()), "/metrics", None).await;
    assert_eq!((status, kind.as_str()), (StatusCode::OK, metrics::CONTENT_TYPE));
    for line in ["vistapool_device_reachable 1", "vistapool_water_temperature_celsius 28.2", "vistapool_ph 7", "vistapool_orp_millivolts 7.47", "vistapool_reading_missing{reading=\"chlorine\"} 1"] {
        assert!(body.lines().any(|l| l == line), "{line} missing in\n{body}");
    }
    for _ in 0..3 {
        get(metrics::router(state.clone()), "/metrics", None).await;
    }
    assert_eq!(received(control).await.len(), 1, "a scrape sends no request to the controller");
    let (status, _, _) = get(metrics::router(state.clone()), "/other", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_metrics_demand_the_token_and_the_interface_port_serves_none() {
    let (_fake, device, _control) = fake().await;
    let file = token_file("Scrape-Token-1");
    let state = service(&[("VISTAPOOL_URL", format!("http://127.0.0.1:{device}")), ("METRICS_PORT", "8619".into()), ("METRICS_TOKEN_FILE", file)]).await;
    recorder::poll(&state).await;
    let router = || metrics::router(state.clone());
    assert_eq!(get(router(), "/metrics", None).await.0, StatusCode::UNAUTHORIZED);
    let (status, _, body) = get(router(), "/metrics", Some("wrong")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(!body.contains("Scrape-Token-1"));
    let (status, _, body) = get(router(), "/metrics", Some("Scrape-Token-1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("# TYPE vistapool_ph gauge"));
    let (_, kind, body) = get(app::router(state.clone()), "/metrics", None).await;
    assert!(!kind.starts_with("text/plain; version=0.0.4") && !body.contains("# TYPE"), "the interface port serves the page, never the exposition");
    let based = service(&[("VISTAPOOL_URL", format!("http://127.0.0.1:{device}")), ("BASE_PATH", "/vistapool/".into())]).await;
    for path in ["/metrics", "/vistapool/metrics"] {
        let (_, kind, body) = get(app::router(based.clone()), path, None).await;
        assert!(!kind.starts_with("text/plain; version=0.0.4") && !body.contains("# TYPE"), "{path}");
    }
}

/// A request to the interface with the session cookie and its token; the answer's status and JSON body.
async fn call(router: axum::Router, method: &str, path: &str, session: Option<(&str, &str)>, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value, Option<String>) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some((cookie, csrf)) = session {
        request = request.header(header::COOKIE, cookie).header("x-csrf-token", csrf);
    }
    let request = match body {
        Some(body) => request.header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string())).unwrap(),
        None => request.body(Body::empty()).unwrap(),
    };
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let cookie = response.headers().get(header::SET_COOKIE).and_then(|v| v.to_str().ok()).map(|v| v.split(';').next().unwrap_or_default().to_owned());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null), cookie)
}

/// The session the interface opens without OpenID Connect: its cookie and its token.
async fn open_session(state: &Arc<app::AppState>) -> (String, String) {
    let (_, body, cookie) = call(app::router(state.clone()), "GET", "/api/session", None, None).await;
    (cookie.expect("a session cookie"), body["csrf"].as_str().unwrap().to_owned())
}

/// A secret file with the text, as Docker provides it.
fn secret(text: &str) -> String {
    token_file(text)
}

#[tokio::test]
async fn both_optional_sources_read_the_pool_and_write_a_point_with_its_read_back() {
    let (fake, ports) = fake_with_sources().await;
    let state = service(&[
        ("VISTAPOOL_URL", format!("http://127.0.0.1:{}", ports.device)),
        ("VISTAPOOL_TIMEOUT", "3s".into()),
        ("VISTAPOOL_MODBUS_HOST", "127.0.0.1".into()),
        ("VISTAPOOL_MODBUS_PORT", ports.modbus.to_string()),
        ("VISTAPOOL_CLOUD_EMAIL_FILE", secret(CLOUD_EMAIL)),
        ("VISTAPOOL_CLOUD_PASSWORD_FILE", secret(CLOUD_PASSWORD)),
        ("VISTAPOOL_CLOUD_API_KEY", vistapool_fake::cloud::WEB_KEY.into()),
        ("VISTAPOOL_CLOUD_AUTH_URL", format!("http://127.0.0.1:{}/identitytoolkit/v1/accounts", ports.cloud)),
        ("VISTAPOOL_CLOUD_TOKEN_URL", format!("http://127.0.0.1:{}/securetoken/v1/token", ports.cloud)),
        ("VISTAPOOL_CLOUD_FIRESTORE_URL", format!("http://127.0.0.1:{}/firestore/v1/projects/hayward-europe/databases/(default)/documents", ports.cloud)),
        ("VISTAPOOL_CLOUD_FUNCTIONS_URL", format!("http://127.0.0.1:{}/functions", ports.cloud)),
    ])
    .await;
    recorder::poll(&state).await;
    let (cookie, csrf) = open_session(&state).await;
    let (status, body, _) = call(app::router(state.clone()), "GET", "/api/sources", Some((&cookie, &csrf)), None).await;
    assert_eq!(status, StatusCode::OK);
    for source in &body["sources"].as_array().unwrap()[..] {
        assert_eq!(source["enabled"], true, "{source}");
        assert_eq!(source["values"]["ph"], 7.2, "{source}");
        assert_eq!(source["values"]["ph_high"], 7.5, "{source}");
        assert_eq!(source["values"]["filtration_timer1_stop"], 59400, "{source}");
        assert_eq!(source["values"]["aux1"], true, "{source}");
    }
    let (status, body, _) = call(app::router(state.clone()), "POST", "/api/sources/modbus/points/ph_high", Some((&cookie, &csrf)), Some(serde_json::json!({ "value": 7.4 }))).await;
    assert_eq!((status, body["outcome"].clone()), (StatusCode::OK, serde_json::json!("confirmed")), "{body}");
    {
        let registers = fake.modbus.state.lock().unwrap();
        assert_eq!(registers.holding[&0x0504], 740);
        let order: Vec<u16> = registers.writes.iter().map(|w| w.address).collect();
        assert_eq!(order, vec![0x0504, 0x02F0, 0x02F5], "write, save to EEPROM, apply");
    }
    let (status, body, _) = call(app::router(state.clone()), "POST", "/api/sources/modbus/points/aux2", Some((&cookie, &csrf)), Some(serde_json::json!({ "value": true }))).await;
    assert_eq!((status, body["reading"].clone()), (StatusCode::OK, serde_json::json!(true)), "{body}");
    let (status, body, _) = call(app::router(state.clone()), "POST", "/api/sources/cloud/points/light", Some((&cookie, &csrf)), Some(serde_json::json!({ "value": true }))).await;
    assert_eq!((status, body["outcome"].clone()), (StatusCode::OK, serde_json::json!("confirmed")), "{body}");
    {
        let cloud = fake.cloud.state.lock().unwrap();
        let command = cloud.commands.last().unwrap();
        assert_eq!((command["operation"].clone(), command["gateway"].clone()), (serde_json::json!("WRP"), serde_json::json!("fake-gateway")));
        let changes: serde_json::Value = serde_json::from_str(command["changes"].as_str().unwrap()).unwrap();
        assert_eq!(changes, serde_json::json!({ "light": { "status": 1, "mode": 0 } }));
    }
    // the cloud has no chlorine setpoint, and a value outside its bounds is never sent
    let (status, body, _) = call(app::router(state.clone()), "POST", "/api/sources/cloud/points/chlorine_setpoint", Some((&cookie, &csrf)), Some(serde_json::json!({ "value": 1.0 }))).await;
    assert_eq!((status, body["code"].clone()), (StatusCode::CONFLICT, serde_json::json!("point_not_writable")));
    let (status, body, _) = call(app::router(state.clone()), "POST", "/api/sources/modbus/points/ph_low", Some((&cookie, &csrf)), Some(serde_json::json!({ "value": 15 }))).await;
    assert_eq!((status, body["code"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, serde_json::json!("validation")));
    // without the token of the session nothing is written
    let (status, _, _) = call(app::router(state.clone()), "POST", "/api/sources/modbus/points/ph_low", Some((&cookie, "wrong")), Some(serde_json::json!({ "value": 7.1 }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let text = metrics::render(&state.current.lock().unwrap().clone(), &Default::default(), 60.0, &[("modbus", Some(state.controls[0].current.lock().unwrap().clone()))]);
    assert!(text.contains("vistapool_source_reachable{source=\"modbus\"} 1"), "{text}");
}

#[tokio::test]
async fn a_write_through_a_source_that_is_off_is_refused() {
    let (fake, ports) = fake_with_sources().await;
    let state = service(&[("VISTAPOOL_URL", format!("http://127.0.0.1:{}", ports.device))]).await;
    let (cookie, csrf) = open_session(&state).await;
    for source in ["modbus", "cloud"] {
        let (status, body, _) = call(app::router(state.clone()), "POST", &format!("/api/sources/{source}/points/light"), Some((&cookie, &csrf)), Some(serde_json::json!({ "value": true }))).await;
        assert_eq!((status, body["code"].clone()), (StatusCode::CONFLICT, serde_json::json!("source_off")), "{source}");
    }
    let (_, body, _) = call(app::router(state.clone()), "GET", "/api/sources", Some((&cookie, &csrf)), None).await;
    assert_eq!(body["sources"], serde_json::json!([{ "id": "modbus", "enabled": false }, { "id": "cloud", "enabled": false }]));
    assert!(fake.modbus.state.lock().unwrap().writes.is_empty() && fake.cloud.state.lock().unwrap().commands.is_empty());
}

#[tokio::test]
async fn a_refused_cloud_login_and_a_failing_gateway_are_named() {
    let (fake, ports) = fake_with_sources().await;
    let state = service(&[
        ("VISTAPOOL_URL", format!("http://127.0.0.1:{}", ports.device)),
        ("VISTAPOOL_TIMEOUT", "1s".into()),
        ("VISTAPOOL_MODBUS_HOST", "127.0.0.1".into()),
        ("VISTAPOOL_MODBUS_PORT", ports.modbus.to_string()),
        ("VISTAPOOL_CLOUD_EMAIL_FILE", secret(CLOUD_EMAIL)),
        ("VISTAPOOL_CLOUD_PASSWORD_FILE", secret("wrong password")),
        ("VISTAPOOL_CLOUD_API_KEY", vistapool_fake::cloud::WEB_KEY.into()),
        ("VISTAPOOL_CLOUD_AUTH_URL", format!("http://127.0.0.1:{}/identitytoolkit/v1/accounts", ports.cloud)),
        ("VISTAPOOL_CLOUD_TOKEN_URL", format!("http://127.0.0.1:{}/securetoken/v1/token", ports.cloud)),
        ("VISTAPOOL_CLOUD_FIRESTORE_URL", format!("http://127.0.0.1:{}/firestore/documents", ports.cloud)),
        ("VISTAPOOL_CLOUD_FUNCTIONS_URL", format!("http://127.0.0.1:{}/functions", ports.cloud)),
    ])
    .await;
    fake.modbus.state.lock().unwrap().mode = vistapool_fake::modbus::ModbusMode::Exception;
    recorder::poll(&state).await;
    let modbus = state.controls[0].current.lock().unwrap().clone();
    let cloud = state.controls[1].current.lock().unwrap().clone();
    assert_eq!((modbus.error.as_ref().map(|e| e.reason()), modbus.reachable), (Some("rejected"), Some(true)));
    assert_eq!((cloud.error.as_ref().map(|e| e.reason()), cloud.reachable), (Some("unauthorized"), Some(true)));
    fake.modbus.state.lock().unwrap().mode = vistapool_fake::modbus::ModbusMode::Silent;
    recorder::poll(&state).await;
    let modbus = state.controls[0].current.lock().unwrap().clone();
    assert_eq!((modbus.error.as_ref().map(|e| e.reason()), modbus.reachable, modbus.poll_errors["timeout"]), (Some("timeout"), Some(false), 1));
}

#[tokio::test]
async fn a_page_the_controller_refuses_is_left_out_unless_it_holds_points() {
    let (fake, ports) = fake_with_sources().await;
    let state = service(&[
        ("VISTAPOOL_URL", format!("http://127.0.0.1:{}", ports.device)),
        ("VISTAPOOL_TIMEOUT", "3s".into()),
        ("VISTAPOOL_MODBUS_HOST", "127.0.0.1".into()),
        ("VISTAPOOL_MODBUS_PORT", ports.modbus.to_string()),
    ])
    .await;
    // an older controller without the MISC page answers its addresses with exception 2
    fake.modbus.state.lock().unwrap().holding.retain(|a, _| !(0x0600..=0x060F).contains(a));
    recorder::poll(&state).await;
    let modbus = state.controls[0].current.lock().unwrap().clone();
    assert!(modbus.error.is_none(), "{:?}", modbus.error);
    let values = modbus.values.unwrap();
    assert_eq!(values["ph"], 7.2);
    assert_eq!(values["registers"]["refused"], serde_json::json!(["0x0600"]));
    assert!(values["registers"]["holding"].get("0x0600").is_none() && values["registers"]["holding"].get("0x0502").is_some());
    // a refused page with points fails the read
    fake.modbus.state.lock().unwrap().holding.remove(&0x0504);
    recorder::poll(&state).await;
    let modbus = state.controls[0].current.lock().unwrap().clone();
    assert_eq!(modbus.error.as_ref().map(|e| e.reason()), Some("rejected"));
}

#[tokio::test]
async fn an_empty_token_file_stops_the_start() {
    let file = token_file("");
    let map: HashMap<String, String> = [("METRICS_PORT", "8619".to_owned()), ("METRICS_TOKEN_FILE", file)].into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    let error = match build(Settings::from_lookup(|name| map.get(name).cloned()).unwrap()).await {
        Ok(_) => panic!("an empty token is no token"),
        Err(error) => error,
    };
    assert!(error.contains("is empty"), "{error}");
}

#[tokio::test]
async fn a_failed_read_keeps_the_last_page_and_names_the_failure() {
    let (_fake, device, control) = fake().await;
    let state = service(&[("VISTAPOOL_URL", format!("http://127.0.0.1:{device}"))]).await;
    recorder::poll(&state).await;
    let client = reqwest::Client::new();
    client.post(format!("http://127.0.0.1:{control}/_fake/mode")).json(&serde_json::json!({ "mode": "status", "status": 503 })).send().await.unwrap();
    recorder::poll(&state).await;
    let current = state.current.lock().unwrap().clone();
    assert!(current.page.is_some(), "the last page stays for the pages");
    assert_eq!(current.error.as_ref().map(|e| e.reason()), Some("http"));
    assert_eq!(current.reachable, Some(true), "the controller answered");
    assert_eq!(current.poll_errors["http"], 1);
    let text = metrics::render(&current, &Default::default(), 60.0, &[]);
    assert!(!text.contains("vistapool_ph "), "{text}");
}
