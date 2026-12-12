use std::sync::Arc;
use std::time::Duration;
use vistapool_fake::cloud::CloudFake;
use vistapool_fake::modbus::ModbusFake;
use vistapool_fake::{FakeState, Listeners, Template, start};

/// The ports inside the container: the status page, the control interface, the Modbus gateway, the cloud.
const DEVICE: &str = "0.0.0.0:8080";
const CONTROL: &str = "0.0.0.0:8081";
const MODBUS: &str = "0.0.0.0:5020";
const CLOUD: &str = "0.0.0.0:8082";

fn variable(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_owned())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().init();
    let file = variable("FAKE_PAGE_FILE", "/fixtures/status-page.html");
    let template = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}")).and_then(|page| Template::parse(&page)).unwrap_or_else(|e| {
        eprintln!("vistapool-fake cannot read the stored status page: {e}");
        std::process::exit(2);
    });
    let slow = variable("FAKE_SLOW_SECONDS", "30").parse().unwrap_or(30.0);
    let unit = variable("FAKE_MODBUS_UNIT", "1").parse().unwrap_or(1);
    let cloud = CloudFake::new(variable("FAKE_CLOUD_EMAIL", "pool@example.org"), variable("FAKE_CLOUD_PASSWORD", "fake-cloud-password"));
    let state = Arc::new(FakeState::new(template, Duration::from_secs_f64(slow), ModbusFake::new(unit), cloud));
    let bind = |address: &'static str| async move { tokio::net::TcpListener::bind(address).await.unwrap_or_else(|e| panic!("{address}: {e}")) };
    let listeners = Listeners { device: bind(DEVICE).await, control: bind(CONTROL).await, modbus: bind(MODBUS).await, cloud: bind(CLOUD).await };
    start(state, listeners).await;
    tracing::info!(device = DEVICE, control = CONTROL, modbus = MODBUS, cloud = CLOUD, "vistapool-fake serves");
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
