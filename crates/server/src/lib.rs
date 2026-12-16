pub mod app;
pub mod cloud;
pub mod control;
pub mod error;
mod live;
pub mod metrics;
pub mod modbus;
pub mod oidc;
pub mod operating;
pub mod recorder;
pub mod session;
pub mod settings;
pub mod source;

use std::sync::Arc;

/// Builds the state from the settings: the source, OpenID Connect, the metrics token and, where a
/// database is set, the history store with the stored values of the settings dialog.
pub async fn build(settings: settings::Settings) -> Result<Arc<app::AppState>, String> {
    let source = settings.device_url.as_deref()
        .map(|url| source::LocalPage::new(url, settings.operating.device_timeout))
        .transpose()?
        .map(|source| Box::new(source) as Box<dyn source::Source>);
    let url = match &settings.database {
        Some(database) => {
            let password = match (&database.password, &database.password_file) {
                (Some(password), _) => password.0.clone(),
                (None, Some(file)) => recorder::read_secret(file)?,
                (None, None) => unreachable!("the settings need a password for the database"),
            };
            Some(database.address(&password)?)
        }
        None => None,
    };
    let store = match url {
        Some(url) => Some(recorder::Store::connect(&url).await.map_err(|e| e.to_string())?),
        None => {
            tracing::info!("no history is recorded: no database is set (MYSQL_HOST or POSTGRES_HOST)");
            None
        }
    };
    let oidc = match &settings.oidc {
        Some(oidc) => Some(oidc::Oidc::new(oidc.clone(), settings.public_url.as_deref().unwrap_or_default(), &settings.base_path)?),
        None => {
            tracing::warn!("OIDC_ISSUER_URL is not set: every browser that reaches the service sees the values and may change the settings");
            None
        }
    };
    let metrics_token = match &settings.metrics_token_file {
        Some(file) => Some(recorder::read_secret(file)?),
        None => None,
    };
    if settings.metrics_port.is_some() && metrics_token.is_none() {
        tracing::warn!("METRICS_TOKEN_FILE is not set: every container that reaches METRICS_PORT reads the metrics");
    }
    let timeout = settings.operating.device_timeout;
    let mut controls = Vec::new();
    match &settings.modbus {
        Some(m) => {
            tracing::info!(host = %m.host, port = m.port, unit = m.unit, "the Modbus source is on");
            controls.push(control::Control::new(Box::new(modbus::ModbusSource::new(&m.host, m.port, m.unit, timeout))));
        }
        None => tracing::info!("the Modbus source is off: VISTAPOOL_MODBUS_HOST is not set"),
    }
    match &settings.cloud {
        Some(c) => {
            let email = recorder::read_secret(&c.email_file)?;
            let password = recorder::read_secret(&c.password_file)?;
            tracing::info!(functions = %settings::loggable_url(&c.functions_url), "the cloud source is on");
            controls.push(control::Control::new(Box::new(cloud::CloudSource::new(c.clone(), email, password, timeout)?)));
        }
        None => tracing::info!("the cloud source is off: VISTAPOOL_CLOUD_EMAIL_FILE and VISTAPOOL_CLOUD_PASSWORD_FILE are not set"),
    }
    let mut state = app::AppState::new(settings, source, store);
    state.controls = controls;
    state.oidc = oidc;
    state.metrics_token = metrics_token;
    // the stored values of the settings dialog take precedence over the variables
    if let (true, Some(store)) = (state.dialog_enabled(), &state.store) {
        let stored = store.dialog_values().await.map_err(|e| e.to_string())?;
        // a stored value that no longer fits the variables is left out, so the service still starts
        let (dialog, dropped) = operating::usable_dialog(&state.settings.variables, stored);
        for (setting, value, reason) in dropped {
            tracing::warn!(%setting, %value, %reason, "a stored value of the settings dialog is ignored");
        }
        let operating = state.apply_dialog(dialog).map_err(|e| e.0)?;
        tracing::info!(?operating, "operating settings with the values of the settings dialog");
    } else if !state.settings.settings_dialog {
        tracing::info!("SETTINGS_DIALOG is off: only the variables apply");
    }
    Ok(Arc::new(state))
}

/// Starts the recorder, which reads the controller with or without a database, and the session
/// sweep beside the given state.
pub fn spawn_background(state: Arc<app::AppState>) {
    tokio::spawn(recorder::run(state.clone()));
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            ticker.tick().await;
            state.sessions.sweep();
        }
    });
}
