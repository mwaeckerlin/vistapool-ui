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

/// The database as `MYSQL_HOST`, `MYSQL_DATABASE`, `MYSQL_USER` and `MYSQL_PASSWORD` or
/// `MYSQL_PASSWORD_FILE` name it in the other projects of the family; `POSTGRES_HOST`,
/// `POSTGRES_DB`, `POSTGRES_USER` and `POSTGRES_PASSWORD` or `POSTGRES_PASSWORD_FILE` name a
/// PostgreSQL server the same way.
#[derive(Clone, Debug)]
pub struct DatabaseVariables {
    /// `mysql` or `postgres`.
    pub scheme: &'static str,
    /// The host name, with `:port` where the port differs from the server's default.
    pub host: String,
    pub name: String,
    pub user: String,
    pub password: Option<Secret>,
    pub password_file: Option<PathBuf>,
}

impl DatabaseVariables {
    fn from_lookup(get: &impl Fn(&str) -> Option<String>) -> Result<Option<DatabaseVariables>, SettingsError> {
        let (prefix, scheme, name_variable) = match (get("MYSQL_HOST"), get("POSTGRES_HOST")) {
            (None, None) => return Ok(None),
            (Some(_), Some(_)) => return Err(SettingsError("set MYSQL_HOST or POSTGRES_HOST, not both".into())),
            (Some(_), None) => ("MYSQL", "mysql", "MYSQL_DATABASE"),
            (None, Some(_)) => ("POSTGRES", "postgres", "POSTGRES_DB"),
        };
        let variable = |suffix: &str| get(&format!("{prefix}_{suffix}"));
        let password = variable("PASSWORD").map(Secret);
        let password_file = variable("PASSWORD_FILE").map(PathBuf::from);
        match (&password, &password_file) {
            (None, None) => {
                return Err(SettingsError(format!("{prefix}_HOST is set, so {prefix}_PASSWORD or {prefix}_PASSWORD_FILE must be set too")));
            }
            (Some(_), Some(_)) => return Err(SettingsError(format!("set {prefix}_PASSWORD or {prefix}_PASSWORD_FILE, not both"))),
            _ => {}
        }
        Ok(Some(DatabaseVariables {
            scheme,
            host: variable("HOST").unwrap_or_default().trim().to_owned(),
            name: get(name_variable).map(|n| n.trim().to_owned()).unwrap_or_else(|| "vistapool".into()),
            user: variable("USER").map(|u| u.trim().to_owned()).unwrap_or_else(|| "vistapool".into()),
            password,
            password_file,
        }))
    }

    /// The address for the driver, with host, port, user, password and name URL-encoded.
    pub fn address(&self, password: &str) -> Result<String, String> {
        let prefix = if self.scheme == "mysql" { "MYSQL" } else { "POSTGRES" };
        let mut url = reqwest::Url::parse(&format!("{}://database/", self.scheme)).expect("a constant address");
        let (host, port) = match self.host.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
                (host, Some(port.parse::<u16>().map_err(|_| format!("{prefix}_HOST={} names no port", self.host))?))
            }
            _ => (self.host.as_str(), None),
        };
        url.set_host(Some(host)).map_err(|_| format!("{prefix}_HOST={} is no host name", self.host))?;
        url.set_port(port).map_err(|_| format!("{prefix}_HOST={} cannot carry a port", self.host))?;
        url.set_username(&self.user).map_err(|_| format!("{prefix}_USER cannot be part of the database address"))?;
        url.set_password(Some(password)).map_err(|_| format!("the {prefix} password cannot be part of the database address"))?;
        url.set_path(&self.name);
        Ok(url.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OidcSettings {
    pub issuer: String,
    pub client_id: String,
    pub client_secret_file: PathBuf,
    pub scopes: String,
    pub required_group: Option<String>,
    /// Members of this group may change the operating settings; `None` lets every signed-in user.
    pub admin_group: Option<String>,
    /// The signing keys of the provider from a file, instead of its `jwks_uri`.
    pub jwks_file: Option<PathBuf>,
}

/// `/`, `/vistapool/` or `vistapool` become `/` and `/vistapool/`.
pub fn normalize_base_path(text: &str) -> Option<String> {
    let inner = text.trim().trim_matches('/');
    let valid = inner.split('/').all(|segment| {
        !segment.is_empty() && segment != "." && segment != ".." && segment.chars().all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c))
    });
    if inner.is_empty() {
        Some("/".into())
    } else if valid {
        Some(format!("/{inner}/"))
    } else {
        None
    }
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// A configuration problem, phrased for the operator who reads the start log.
#[derive(Debug, PartialEq)]
pub struct SettingsError(pub String);

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Parses `250ms`, `10s`, `30m`, `12h`, `30d`, `10y` or a plain number of seconds.
pub fn parse_duration(text: &str) -> Option<Duration> {
    let text = text.trim();
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let seconds = match unit.trim() {
        "ms" => number / 1000.0,
        "" | "s" => number,
        "m" => number * 60.0,
        "h" => number * 3600.0,
        "d" => number * 86400.0,
        "y" => number * 365.0 * 86400.0,
        _ => return None,
    };
    // longer than a thousand years is a typing error, and would overflow the time arithmetic
    (seconds.is_finite() && (0.0..=MAX_SECONDS).contains(&seconds)).then(|| Duration::from_secs_f64(seconds))
}

/// The longest duration a setting accepts: 1000 years.
pub const MAX_SECONDS: f64 = 1000.0 * 365.0 * 86400.0;

/// A value that must never reach a log: `Debug` shows only that it is set.
#[derive(Clone, PartialEq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// An address as a log line may show it: scheme, host, port and path. The user information, the
/// query and the fragment never appear, and a text that is no address shows as no address.
pub fn loggable_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return "<no address>".into() };
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphabetic()) {
        return "<no address>".into();
    }
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    format!("{scheme}://{host}{path}")
}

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

/// The host part of an `https://host[:port][/…]` or `http://host[:port][/…]` address.
pub fn url_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split('/').next()?;
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next()?
    } else {
        authority.rsplit_once(':').map_or(authority, |(host, _)| host)
    };
    (!host.is_empty()).then_some(host)
}

impl Settings {
    pub fn from_env() -> Result<Settings, SettingsError> {
        Settings::from_lookup(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Settings, SettingsError> {
        let device_url = get("VISTAPOOL_URL");
        let variables: BTreeMap<String, String> = FIELDS.iter().filter_map(|f| get(f.name).map(|v| (f.name.to_owned(), v))).collect();
        let mut settings = Settings {
            device_url: None,
            operating: crate::operating::resolve(&variables, &BTreeMap::new())?,
            variables,
            settings_dialog: match get("SETTINGS_DIALOG") {
                None => true,
                Some(text) => parse_bool(&text).ok_or_else(|| SettingsError(format!("SETTINGS_DIALOG={text} is neither true nor false")))?,
            },
            database: DatabaseVariables::from_lookup(&get)?,
            base_path: {
                let text = get("BASE_PATH").unwrap_or_else(|| "/".into());
                normalize_base_path(&text).ok_or_else(|| {
                    SettingsError(format!("BASE_PATH={text} is no path prefix; write it like /vistapool/ with letters, digits, - . _ ~"))
                })?
            },
            cookie_secure: match get("SESSION_COOKIE_SECURE") {
                None => true,
                Some(text) => parse_bool(&text).ok_or_else(|| SettingsError(format!("SESSION_COOKIE_SECURE={text} is neither true nor false")))?,
            },
            public_url: get("PUBLIC_URL").map(|u| u.trim().trim_end_matches('/').to_owned()),
            oidc: None,
            metrics_port: match get("METRICS_PORT") {
                None => None,
                Some(text) => Some(text.trim().parse::<u16>().ok().filter(|p| *p != 0 && *p != LISTEN_PORT).ok_or_else(|| {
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
                Some(text) => text.trim().parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(|| SettingsError(format!("{name}={text} is no port from 1 to 65535"))),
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
        if let Some(url) = &settings.public_url {
            let scheme_ok = url.starts_with("http://") || url.starts_with("https://");
            let rest = url.split_once("://").map(|(_, r)| r).unwrap_or_default();
            if !scheme_ok || rest.is_empty() || rest.contains('/') {
                return Err(SettingsError(
                    "PUBLIC_URL must be the origin the browser uses, like https://swarm-01, without a path; the path is BASE_PATH".into(),
                ));
            }
        }
        if let Some(issuer) = get("OIDC_ISSUER_URL") {
            let missing: Vec<&str> = [("OIDC_CLIENT_ID", get("OIDC_CLIENT_ID")), ("OIDC_CLIENT_SECRET_FILE", get("OIDC_CLIENT_SECRET_FILE")), ("PUBLIC_URL", settings.public_url.clone())]
                .into_iter()
                .filter(|(_, v)| v.is_none())
                .map(|(name, _)| name)
                .collect();
            if !missing.is_empty() {
                return Err(SettingsError(format!("OIDC_ISSUER_URL is set, so {} must be set too", missing.join(" and "))));
            }
            if !(issuer.starts_with("http://") || issuer.starts_with("https://")) {
                return Err(SettingsError("OIDC_ISSUER_URL is no http or https address".into()));
            }
            settings.oidc = Some(OidcSettings {
                issuer: issuer.trim().to_owned(),
                client_id: get("OIDC_CLIENT_ID").unwrap_or_default(),
                client_secret_file: PathBuf::from(get("OIDC_CLIENT_SECRET_FILE").unwrap_or_default()),
                scopes: get("OIDC_SCOPES").unwrap_or_else(|| "openid profile email".into()),
                required_group: get("OIDC_REQUIRED_GROUP").map(|g| g.trim().to_owned()),
                admin_group: get("OIDC_ADMIN_GROUP").map(|g| g.trim().to_owned()),
                jwks_file: get("OIDC_JWKS_FILE").map(PathBuf::from),
            });
        }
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
