use std::net::SocketAddr;
use vistapool_ui::settings::{LISTEN_PORT, Settings, loggable_url};
use vistapool_ui::{app, build, metrics, spawn_background};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    let settings = match Settings::from_env() {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("vistapool-ui cannot start: {error}");
            std::process::exit(2);
        }
    };
    let state = match build(settings).await {
        Ok(built) => built,
        Err(error) => {
            eprintln!("vistapool-ui cannot start: {error}");
            std::process::exit(2);
        }
    };
    let listen = format!("0.0.0.0:{LISTEN_PORT}");
    let settings = &state.settings;
    let address = settings.public_url.as_deref().map_or_else(|| listen.clone(), |url| format!("{}{}", loggable_url(url), settings.base_path));
    let device = settings.device_url.as_deref().map(loggable_url);
    tracing::info!(?device, "open {address}; the service listens on {listen} inside the container");
    tracing::info!("{}", if state.store.is_some() { "the history is recorded in the database" } else { "the history is not recorded: no database, set MYSQL_HOST or POSTGRES_HOST" });
    spawn_background(state.clone());
    if let Some(port) = settings.metrics_port {
        let address = format!("0.0.0.0:{port}");
        let listener = match tokio::net::TcpListener::bind(&address).await {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("vistapool-ui cannot listen on {address} for the metrics: {error}");
                std::process::exit(2);
            }
        };
        tracing::info!("the metrics are served at http://{address}/metrics");
        let router = metrics::router(state.clone());
        tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, router).with_graceful_shutdown(shutdown()).await {
                eprintln!("the metrics listener stopped: {error}");
                std::process::exit(1);
            }
        });
    }
    let listener = match tokio::net::TcpListener::bind(&listen).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("vistapool-ui cannot listen on {listen}: {error}");
            std::process::exit(2);
        }
    };
    let service = app::router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    if let Err(error) = axum::serve(listener, service).with_graceful_shutdown(shutdown()).await {
        eprintln!("vistapool-ui stopped: {error}");
        std::process::exit(1);
    }
}

async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
