use std::fmt::Display;

use ldm_ipc::Error;
use ldm_ipc::protocol::error_code;
use serde::Serialize;
use serde_json::{Map, Value};

pub type Answer = Result<Response, Problem>;

#[derive(Debug, PartialEq, Serialize)]
pub struct Response {
    ok: bool,
    #[serde(flatten)]
    content: Map<String, Value>,
    /// Fit for the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// What the extension can do something about.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

impl Default for Response {
    fn default() -> Self {
        Self { ok: true, content: Map::new(), error: None, code: None }
    }
}

impl Response {
    /// `content` has to be an object.
    pub fn with(content: Value) -> Self {
        let Value::Object(content) = content else { unreachable!("an answer is an object") };
        Self { content, ..Self::default() }
    }

    pub fn error(message: impl Display) -> Self {
        Problem::new(message).into()
    }

    pub fn timeout() -> Self {
        Problem { code: Some("timeout"), ..Problem::new("the download engine did not answer in time") }.into()
    }

    /// Something went wrong, but not everything.
    pub fn noting(mut self, problem: Option<Problem>) -> Self {
        if let Some(problem) = problem {
            (self.error, self.code) = (Some(problem.message), problem.code);
        }
        self
    }
}

impl From<Problem> for Response {
    fn from(problem: Problem) -> Self {
        Self { ok: false, ..Self::default().noting(Some(problem)) }
    }
}

#[derive(Debug)]
pub struct Problem {
    message: String,
    pub code: Option<&'static str>,
    /// The engine is gone, so asking for anything else is pointless.
    pub is_final: bool,
}

impl Problem {
    fn new(message: impl Display) -> Self {
        Self { message: message.to_string().chars().take(500).collect(), code: None, is_final: false }
    }
}

impl From<&str> for Problem {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

impl From<String> for Problem {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        let code = match &error {
            Error::Rpc(error) => match error.code {
                error_code::REJECTED => Some("rejected"),
                error_code::KNOWN => Some("known"),
                error_code::NEEDS_TOOLS => Some("needs-tools"),
                error_code::NO_MEDIA => Some("no-video"),
                error_code::NEEDS_LOGIN => Some("needs-login"),
                _ => None,
            },
            _ => None,
        };
        Self { code, is_final: !matches!(error, Error::Rpc(_)), ..Self::new(error) }
    }
}

#[cfg(test)]
mod tests {
    use ldm_ipc::protocol::RpcError;
    use serde_json::json;

    use super::*;

    fn refused(code: i64) -> Value {
        let error = RpcError { code, message: "no".into(), data: None };
        json!(Response::from(Problem::from(Error::Rpc(error))))
    }

    #[test]
    fn errors_have_a_code_if_the_extension_can_help() {
        assert_eq!(refused(6), json!({"ok": false, "error": "no", "code": "needs-tools"}));
        assert_eq!(refused(7)["code"], "no-video");
        assert_eq!(refused(8)["code"], "needs-login");
        assert_eq!(refused(-32603), json!({"ok": false, "error": "no"}));
    }

    #[test]
    fn content_is_part_of_the_answer() {
        assert_eq!(json!(Response::with(json!({"id": 1}))), json!({"ok": true, "id": 1}));
        assert_eq!(
            json!(Response::with(json!({})).noting(Some("a".into()))),
            json!({"ok": true, "error": "a"})
        );
        assert_eq!(json!(Response::error("x".repeat(900)))["error"].as_str().unwrap().len(), 500);
    }
}
