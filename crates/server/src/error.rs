//! The one error type of the HTTP interface: a code the frontend translates, an English
//! message for the engineer and the parameters of the case.

use crate::source::SourceError;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// The code of a failed read of the controller and the code of the same case at an optional source.
pub const SOURCE_CODES: [(&str, &str); 6] = [
    ("device_unreachable", "source_unreachable"),
    ("device_timeout", "source_timeout"),
    ("device_status", "source_status"),
    ("device_unreadable", "source_unreadable"),
    ("device_rejected", "source_rejected"),
    ("device_unauthorized", "source_unauthorized"),
];

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub params: Value,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>, params: Value) -> ApiError {
        ApiError { status, code, message: message.into(), params }
    }

    pub fn no_session() -> ApiError {
        ApiError::new(StatusCode::UNAUTHORIZED, "no_session", "no valid session; log in", json!({}))
    }

    pub fn session_expired() -> ApiError {
        ApiError::new(StatusCode::UNAUTHORIZED, "session_expired", "the session expired; log in again", json!({}))
    }

    pub fn csrf() -> ApiError {
        ApiError::new(StatusCode::FORBIDDEN, "csrf", "the request lacks the token of its session", json!({}))
    }

    pub fn bad_request(message: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::BAD_REQUEST, "bad_request", message, json!({}))
    }

    /// A failed read of the controller, as the pages and the errors list name it.
    pub fn source(error: &SourceError) -> ApiError {
        ApiError::failure(error, "the pool controller")
    }

    /// A failed read or write, with the subject that failed in its message.
    fn failure(error: &SourceError, subject: &str) -> ApiError {
        let gateway = StatusCode::BAD_GATEWAY;
        match error {
            SourceError::Unreachable { detail } => ApiError::new(
                gateway,
                "device_unreachable",
                format!("{subject} does not answer: {detail}"),
                json!({ "detail": detail }),
            ),
            SourceError::Timeout { seconds } => ApiError::new(
                StatusCode::GATEWAY_TIMEOUT,
                "device_timeout",
                format!("{subject} did not answer within {seconds}s"),
                json!({ "seconds": seconds }),
            ),
            SourceError::Status { status } => ApiError::new(
                gateway,
                "device_status",
                format!("{subject} answered with status {status}"),
                json!({ "status": status }),
            ),
            SourceError::Unreadable { detail } => ApiError::new(
                gateway,
                "device_unreadable",
                format!("{subject} sent an answer without values: {detail}"),
                json!({ "detail": detail }),
            ),
            SourceError::Rejected { detail } => ApiError::new(
                gateway,
                "device_rejected",
                format!("{subject} refused the request: {detail}"),
                json!({ "detail": detail }),
            ),
            SourceError::Unauthorized { detail } => ApiError::new(
                gateway,
                "device_unauthorized",
                format!("{subject} refused the login of the account: {detail}"),
                json!({ "detail": detail }),
            ),
        }
    }

    /// A failed read or write of an optional source: the same case as [`ApiError::source`], under a
    /// code that names the source instead of the controller, so the user checks the gateway or the
    /// cloud account and not the controller.
    pub fn source_of(source: &str, error: &SourceError) -> ApiError {
        let subject = match source {
            "modbus" => "the Modbus gateway".to_owned(),
            "cloud" => "the Vistapool cloud".to_owned(),
            other => format!("the source {other}"),
        };
        let mut api = ApiError::failure(error, &subject);
        api.code = SOURCE_CODES.iter().find(|(device, _)| *device == api.code).map_or(api.code, |(_, code)| *code);
        if let Value::Object(params) = &mut api.params {
            params.insert("source".into(), Value::from(source));
        }
        api
    }

    pub fn internal(message: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message, json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_of_an_optional_source_names_the_source_and_keeps_its_detail() {
        let api = ApiError::source_of("modbus", &SourceError::Rejected { detail: "Modbus exception 2: illegal data address".into() });
        assert_eq!(api.code, "source_rejected");
        assert_eq!(api.params, json!({ "detail": "Modbus exception 2: illegal data address", "source": "modbus" }));
        assert_eq!(api.message, "the Modbus gateway refused the request: Modbus exception 2: illegal data address");
        assert!(ApiError::source_of("cloud", &SourceError::Unauthorized { detail: "INVALID_LOGIN_CREDENTIALS".into() }).message.starts_with("the Vistapool cloud refused the login"));
        assert!(ApiError::source(&SourceError::Status { status: 500 }).message.starts_with("the pool controller"));
        assert_eq!(ApiError::source_of("cloud", &SourceError::Timeout { seconds: 3.0 }).code, "source_timeout");
        assert_eq!(ApiError::source(&SourceError::Timeout { seconds: 3.0 }).code, "device_timeout", "the status page keeps its codes");
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::warn!(code = self.code, message = %self.message, "request failed");
        }
        (self.status, Json(json!({ "code": self.code, "message": self.message, "params": self.params }))).into_response()
    }
}
