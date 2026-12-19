//! Configuration from the environment; every value has its default.

use crate::operating::{FIELDS, Operating};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// The port of the interface inside the container; `METRICS_PORT` may not take it.
pub const LISTEN_PORT: u16 = 8080;

#[derive(Clone, Debug)]
pub struct Settings {
    /// The address of the controller's Wi-Fi module, without a trailing slash.
    pub device_url: Option<String>,
    /// The operating settings from their variables or defaults, before the settings dialog.
    pub operating: Operating,
    /// The text of every operating variable that is set, for the sources the dialog shows.
    pub variables: BTreeMap<String, String>,
    /// Whether the settings dialog is on (`SETTINGS_DIALOG`); off, only the variables apply.
    pub settings_dialog: bool,
    /// The database from the variable names of the other projects: `MYSQL_*` for MariaDB or
    /// MySQL, `POSTGRES_*` for PostgreSQL.
    pub database: Option<DatabaseVariables>,
    /// The path prefix the service answers below, always with a leading and a trailing slash.
    pub base_path: String,
    pub cookie_secure: bool,
    pub public_url: Option<String>,
    pub oidc: Option<OidcSettings>,
    /// The port of the metrics listener inside the container; `None` serves no metrics.
    pub metrics_port: Option<u16>,
    /// The Docker secret with the bearer token `/metrics` demands.
    pub metrics_token_file: Option<PathBuf>,
    /// The optional Modbus source; `None` while `VISTAPOOL_MODBUS_HOST` is empty.
    pub modbus: Option<ModbusSettings>,
    /// The optional cloud source; `None` unless both secret files of the account are set.
    pub cloud: Option<CloudSettings>,
}

/// The RS485-to-TCP gateway on the bus of the controller.
#[derive(Clone, Debug, PartialEq)]
pub struct ModbusSettings {
    pub host: String,
    pub port: u16,
    pub unit: u8,
}

/// The Vistapool cloud: the secret files of the account and the addresses of the services, which
/// the tests point at a fake.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudSettings {
    pub email_file: PathBuf,
    pub password_file: PathBuf,
    pub pool_id: Option<String>,
    pub api_key: String,
    pub auth_url: String,
    pub token_url: String,
    pub firestore_url: String,
    pub functions_url: String,
    pub referrer: String,
}

pub const CLOUD_AUTH_URL: &str = "https://identitytoolkit.googleapis.com/v1/accounts";
pub const CLOUD_TOKEN_URL: &str = "https://securetoken.googleapis.com/v1/token";
pub const CLOUD_FIRESTORE_URL: &str = "https://firestore.googleapis.com/v1/projects/hayward-europe/databases/(default)/documents";
pub const CLOUD_FUNCTIONS_URL: &str = "https://europe-west1-hayward-europe.cloudfunctions.net";
pub const CLOUD_REFERRER: &str = "https://hayward-europe.web.app/";

pub use live_server::config::SettingsError;
pub use live_server::database::DatabaseVariables;
pub use live_server::secrets::Secret;

pub use live_server::oidc::OidcSettings;

pub use live_server::config::normalize_base_path;

use live_server::config::{base_path_setting, boolean_setting, normalize_public_url, parse_port, validate_public_url};

pub use live_server::config::parse_duration;

pub use live_server::config::MAX_SECONDS;


pub use live_server::config::loggable_url;

/// Whether the text is a host name or an IP address without port or scheme, as the Modbus
/// connection takes it beside its own port.
fn modbus_host(host: &str) -> bool {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-') && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

pub use live_server::config::url_host;

impl Settings {
    pub fn from_env() -> Result<Settings, SettingsError> {
        Settings::from_lookup(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Settings, SettingsError> {
        let device_url = get("VISTAPOOL_URL");
        let variables = live_server::operating::variables_from_lookup(&FIELDS, &get);
        let mut settings = Settings {
            device_url: None,
            operating: crate::operating::resolve(&variables, &BTreeMap::new())?,
            variables,
            settings_dialog: boolean_setting("SETTINGS_DIALOG", get("SETTINGS_DIALOG"), true)?,
            database: DatabaseVariables::from_lookup(&get, "vistapool", "vistapool").map_err(SettingsError)?,
            base_path: base_path_setting(get("BASE_PATH"), "/vistapool/")?,
            cookie_secure: boolean_setting("SESSION_COOKIE_SECURE", get("SESSION_COOKIE_SECURE"), true)?,
            public_url: get("PUBLIC_URL").map(normalize_public_url),
            oidc: None,
            metrics_port: match get("METRICS_PORT") {
                None => None,
                Some(text) => Some(parse_port(&text).filter(|port| *port != LISTEN_PORT).ok_or_else(|| {
                    SettingsError(format!("METRICS_PORT={text} is no port from 1 to 65535 other than {LISTEN_PORT}, the port of the interface"))
                })?),
            },
            metrics_token_file: get("METRICS_TOKEN_FILE").map(PathBuf::from),
            modbus: None,
            cloud: None,
        };
        let port = |name: &str, default: u16| -> Result<u16, SettingsError> {
            match get(name) {
                None => Ok(default),
                Some(text) => parse_port(&text).ok_or_else(|| SettingsError(format!("{name}={text} is no port from 1 to 65535"))),
            }
        };
        let modbus_port = port("VISTAPOOL_MODBUS_PORT", 502)?;
        let modbus_unit = match get("VISTAPOOL_MODBUS_UNIT_ID") {
            None => 1,
            Some(text) => text.trim().parse::<u8>().ok().filter(|u| *u <= 247).ok_or_else(|| SettingsError(format!("VISTAPOOL_MODBUS_UNIT_ID={text} is no unit id from 0 to 247")))?,
        };
        settings.modbus = match get("VISTAPOOL_MODBUS_HOST") {
            None => None,
            Some(host) if modbus_host(host.trim()) => Some(ModbusSettings { host: host.trim().to_owned(), port: modbus_port, unit: modbus_unit }),
            Some(host) => {
                return Err(SettingsError(format!("VISTAPOOL_MODBUS_HOST={host} is no host name or IP address; the port goes into VISTAPOOL_MODBUS_PORT")));
            }
        };
        // a login of the cloud in a plain variable shows in the environment of the container
        for name in ["VISTAPOOL_CLOUD_EMAIL", "VISTAPOOL_CLOUD_PASSWORD"] {
            if get(name).is_some() {
                return Err(SettingsError(format!("{name} is not read: set VISTAPOOL_CLOUD_EMAIL_FILE and VISTAPOOL_CLOUD_PASSWORD_FILE as Docker secrets")));
            }
        }
        let url = |name: &str, default: &str| -> Result<String, SettingsError> {
            let text = get(name).unwrap_or_else(|| default.to_owned());
            let text = text.trim().trim_end_matches('/').to_owned();
            url_host(&text).map(|_| text.clone()).ok_or_else(|| SettingsError(format!("{name} is no http or https address")))
        };
        settings.cloud = match (get("VISTAPOOL_CLOUD_EMAIL_FILE"), get("VISTAPOOL_CLOUD_PASSWORD_FILE")) {
            (None, None) => None,
            (Some(email), Some(password)) => Some(CloudSettings {
                email_file: PathBuf::from(email),
                password_file: PathBuf::from(password),
                pool_id: get("VISTAPOOL_CLOUD_POOL_ID").map(|p| p.trim().to_owned()),
                // the key belongs to the Hayward cloud and stays out of the repository
                api_key: get("VISTAPOOL_CLOUD_API_KEY").map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()).ok_or_else(|| {
                    SettingsError("the cloud needs VISTAPOOL_CLOUD_API_KEY, the public web key of the Hayward cloud that the Vistapool web app sends at its login".into())
                })?,
                auth_url: url("VISTAPOOL_CLOUD_AUTH_URL", CLOUD_AUTH_URL)?,
                token_url: url("VISTAPOOL_CLOUD_TOKEN_URL", CLOUD_TOKEN_URL)?,
                firestore_url: url("VISTAPOOL_CLOUD_FIRESTORE_URL", CLOUD_FIRESTORE_URL)?,
                functions_url: url("VISTAPOOL_CLOUD_FUNCTIONS_URL", CLOUD_FUNCTIONS_URL)?,
                referrer: url("VISTAPOOL_CLOUD_REFERRER", CLOUD_REFERRER)? + "/",
            }),
            _ => return Err(SettingsError("the cloud needs both VISTAPOOL_CLOUD_EMAIL_FILE and VISTAPOOL_CLOUD_PASSWORD_FILE, or neither".into())),
        };
        settings.device_url = match device_url.as_deref().map(str::trim) {
            None | Some("") if settings.modbus.is_some() || settings.cloud.is_some() => None,
            None | Some("") => Some("http://vista-pool.home.arpa".into()),
            Some("off") if settings.modbus.is_some() || settings.cloud.is_some() => None,
            Some("off") => return Err(SettingsError("VISTAPOOL_URL=off requires a Modbus or cloud source".into())),
            Some(url) if url_host(url).is_some() => Some(url.trim_end_matches('/').to_owned()),
            Some(_) => return Err(SettingsError("VISTAPOOL_URL is no http or https address; write it like http://vista-pool.home.arpa".into())),
        };
        if settings.metrics_token_file.is_some() && settings.metrics_port.is_none() {
            return Err(SettingsError("METRICS_TOKEN_FILE is set, but METRICS_PORT is not: set the port of the metrics listener".into()));
        }
        validate_public_url(settings.public_url.as_deref())?;
        settings.oidc = OidcSettings::from_lookup(
            &get,
            settings.public_url.as_deref(),
            || Ok(()),
            |_| SettingsError("OIDC_ISSUER_URL is no http or https address".into()),
        )?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn settings(pairs: &[(&str, &str)]) -> Result<Settings, SettingsError> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Settings::from_lookup(|name| map.get(name).cloned())
    }

    #[test]
    fn the_defaults() {
        let s = settings(&[]).expect("the service starts without any setting");
        assert_eq!(s.device_url.as_deref(), Some("http://vista-pool.home.arpa"));
        assert_eq!((s.base_path.as_str(), s.cookie_secure, s.settings_dialog), ("/", true, true));
        assert!(s.database.is_none() && s.oidc.is_none() && s.metrics_port.is_none());
        assert_eq!(s.operating.recorder_interval, Duration::from_secs(60));
        assert_eq!(s.operating.device_timeout, Duration::from_secs(10));
        assert_eq!((s.operating.raw_retention, s.operating.aggregate_retention, s.operating.changes_retention), (None, None, None));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("250ms"), Some(Duration::from_millis(250)));
        assert_eq!(parse_duration("10"), Some(Duration::from_secs(10)));
        assert_eq!(parse_duration("10y"), Some(Duration::from_secs(3650 * 86400)));
        assert_eq!(parse_duration("ten"), None);
        assert_eq!(parse_duration("1001y"), None);
        let e = settings(&[("RECORDER_RAW_RETENTION", "1e30y")]).unwrap_err();
        assert!(e.0.contains("RECORDER_RAW_RETENTION"), "{e}");
    }

    #[test]
    fn the_device_address_is_http_or_https_and_never_named_by_its_value() {
        let error = settings(&[("VISTAPOOL_URL", "ftp://user:SECRET@x/")]).unwrap_err();
        assert!(error.0.contains("VISTAPOOL_URL") && !error.0.contains("SECRET"), "{error}");
        assert_eq!(settings(&[("VISTAPOOL_URL", "http://192.168.100.40/")]).unwrap().device_url.as_deref(), Some("http://192.168.100.40"));
        assert_eq!(loggable_url("http://user:SECRET@vista-pool:80/x?q=SECRET#SECRET"), "http://vista-pool:80/x");
        assert_eq!(loggable_url("SECRET"), "<no address>");
    }

    #[test]
    fn the_metrics_port_is_off_by_default_and_never_the_port_of_the_interface() {
        assert_eq!(settings(&[("METRICS_PORT", "8619")]).unwrap().metrics_port, Some(8619));
        for bad in ["0", "8080", "70000", "abc"] {
            let e = settings(&[("METRICS_PORT", bad)]).unwrap_err();
            assert!(e.0.contains("METRICS_PORT"), "{bad}: {e}");
        }
        let e = settings(&[("METRICS_TOKEN_FILE", "/run/secrets/token")]).unwrap_err();
        assert!(e.0.contains("METRICS_PORT"), "{e}");
        let s = settings(&[("METRICS_PORT", "8619"), ("METRICS_TOKEN_FILE", "/run/secrets/token")]).unwrap();
        assert_eq!(s.metrics_token_file, Some(PathBuf::from("/run/secrets/token")));
    }

    #[test]
    fn the_optional_sources_are_off_until_their_settings_are_set() {
        let s = settings(&[]).unwrap();
        assert_eq!((s.modbus, s.cloud), (None, None));
        let s = settings(&[("VISTAPOOL_MODBUS_HOST", "vista-pool-modbus.home.arpa")]).unwrap();
        assert_eq!(s.modbus, Some(ModbusSettings { host: "vista-pool-modbus.home.arpa".into(), port: 502, unit: 1 }));
        let s = settings(&[("VISTAPOOL_MODBUS_HOST", "gw"), ("VISTAPOOL_MODBUS_PORT", "5020"), ("VISTAPOOL_MODBUS_UNIT_ID", "2")]).unwrap();
        assert_eq!(s.modbus.map(|m| (m.port, m.unit)), Some((5020, 2)));
        for host in ["192.168.100.41", "fd00::41", "gw.", "vista-pool-modbus"] {
            assert!(settings(&[("VISTAPOOL_MODBUS_HOST", host)]).is_ok(), "{host}");
        }
        for (name, bad) in [("VISTAPOOL_MODBUS_PORT", "0"), ("VISTAPOOL_MODBUS_PORT", "x"), ("VISTAPOOL_MODBUS_UNIT_ID", "248"), ("VISTAPOOL_MODBUS_HOST", "gw:502"), ("VISTAPOOL_MODBUS_HOST", "http://gw"), ("VISTAPOOL_MODBUS_HOST", "-gw")] {
            assert!(settings(&[(name, bad)]).unwrap_err().0.contains(name), "{name}={bad}");
        }
        for key in [None, Some(""), Some("  ")] {
            let mut pairs = vec![("VISTAPOOL_CLOUD_EMAIL_FILE", "/run/secrets/e"), ("VISTAPOOL_CLOUD_PASSWORD_FILE", "/run/secrets/p")];
            pairs.extend(key.map(|k| ("VISTAPOOL_CLOUD_API_KEY", k)));
            assert!(settings(&pairs).unwrap_err().0.contains("VISTAPOOL_CLOUD_API_KEY"), "{key:?}");
        }
        let cloud = settings(&[("VISTAPOOL_CLOUD_EMAIL_FILE", "/run/secrets/e"), ("VISTAPOOL_CLOUD_PASSWORD_FILE", "/run/secrets/p"), ("VISTAPOOL_CLOUD_API_KEY", " synthetic-web-key ")])
            .unwrap()
            .cloud
            .unwrap();
        assert_eq!((cloud.api_key.as_str(), cloud.functions_url.as_str(), cloud.pool_id), ("synthetic-web-key", CLOUD_FUNCTIONS_URL, None));
        assert_eq!(cloud.referrer, CLOUD_REFERRER);
        assert!(settings(&[("VISTAPOOL_CLOUD_EMAIL_FILE", "/e")]).unwrap_err().0.contains("VISTAPOOL_CLOUD_PASSWORD_FILE"));
        let refused = settings(&[("VISTAPOOL_CLOUD_PASSWORD", "Secret-1!")]).unwrap_err();
        assert!(refused.0.contains("VISTAPOOL_CLOUD_PASSWORD_FILE") && !refused.0.contains("Secret-1!"), "{refused}");
    }

    #[test]
    fn base_path_and_cookie() {
        assert_eq!(normalize_base_path("vistapool"), Some("/vistapool/".into()));
        assert_eq!(normalize_base_path("/a/../b"), None);
        let s = settings(&[("BASE_PATH", "/vistapool"), ("SESSION_COOKIE_SECURE", "false")]).unwrap();
        assert_eq!((s.base_path.as_str(), s.cookie_secure), ("/vistapool/", false));
        assert!(settings(&[("SESSION_COOKIE_SECURE", "maybe")]).is_err());
        assert!(settings(&[("PUBLIC_URL", "http://x/path")]).is_err());
        assert!(settings(&[("SETTINGS_DIALOG", "maybe")]).is_err());
    }

    #[test]
    fn oidc_needs_its_settings() {
        let e = settings(&[("OIDC_ISSUER_URL", "http://swarm-01/realms/home")]).unwrap_err();
        assert!(e.0.contains("OIDC_CLIENT_ID") && e.0.contains("OIDC_CLIENT_SECRET_FILE") && e.0.contains("PUBLIC_URL"), "{e}");
        let s = settings(&[
            ("OIDC_ISSUER_URL", "http://swarm-01/realms/home"),
            ("OIDC_CLIENT_ID", "vistapool"),
            ("OIDC_CLIENT_SECRET_FILE", "/run/secrets/oidc"),
            ("PUBLIC_URL", "http://swarm-01"),
            ("OIDC_REQUIRED_GROUP", "Home"),
        ])
        .unwrap();
        let oidc = s.oidc.unwrap();
        assert_eq!((oidc.scopes.as_str(), oidc.required_group.as_deref()), ("openid profile email", Some("Home")));
    }

    #[test]
    fn the_database_is_named_like_in_the_other_projects() {
        let db = settings(&[("MYSQL_HOST", "vistapool-ui-db"), ("MYSQL_PASSWORD", "p@ss word")]).unwrap().database.unwrap();
        assert_eq!(db.address("p@ss word").unwrap(), "mysql://vistapool:p%40ss%20word@vistapool-ui-db/vistapool");
        let postgres = settings(&[("POSTGRES_HOST", "postgres:5433"), ("POSTGRES_DB", "h"), ("POSTGRES_USER", "u"), ("POSTGRES_PASSWORD_FILE", "/p")])
            .unwrap()
            .database
            .unwrap();
        assert_eq!(postgres.address("x").unwrap(), "postgres://u:x@postgres:5433/h");
        assert!(settings(&[("MYSQL_HOST", "a"), ("POSTGRES_HOST", "b")]).unwrap_err().0.contains("not both"));
        assert!(settings(&[("MYSQL_HOST", "a")]).unwrap_err().0.contains("MYSQL_PASSWORD or MYSQL_PASSWORD_FILE"));
        assert!(!format!("{:?}", settings(&[("MYSQL_HOST", "a"), ("MYSQL_PASSWORD", "Secret-1!")]).unwrap()).contains("Secret-1!"));
    }
}
