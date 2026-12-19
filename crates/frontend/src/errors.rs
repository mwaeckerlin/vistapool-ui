//! The page «Fehler»: failed reads and unreadable measurements with their start times.

use crate::format::{date_time, failure_text, reading_name};
use crate::state::{ErrorBody, Failure, get, t, tf};
use crate::widgets::ErrorBox;
use leptos::attr::{any_attribute::IntoAnyAttribute, custom::custom_attribute};
use leptos::prelude::*;
use readings::Kind;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Problem {
    subject: String,
    code: String,
    #[serde(default)]
    params: Value,
    since: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct ProblemsAnswer {
    problems: Vec<Problem>,
    read_at: Option<f64>,
}

fn subject_text(subject: &str) -> String {
    Kind::parse(subject).map(reading_name).unwrap_or_else(|| t("errors.device"))
}

/// The sentence of a problem: a failed read names its cause, a value names why it has no number.
fn problem_text(problem: &Problem) -> String {
    match problem.code.as_str() {
        "unreadable" => tf("value.unreadable", &[("text", problem.params.get("text").and_then(Value::as_str).unwrap_or_default().to_owned())]),
        _ => failure_text(&Failure::from(ErrorBody { code: problem.code.clone(), message: String::new(), params: problem.params.clone() })),
    }
}

#[component]
pub fn ErrorsPage() -> impl IntoView {
    let answer = ui_kit::live::watch(|| { let _ = crate::status::round(); }, |initial| {
        get::<ProblemsAnswer>(if initial { "/api/problems" } else { "/api/problems?renew=false" })
    });
    let body = ui_kit::pages::request_view(answer, "value.loading",
        |failure| view! { <ErrorBox failure=failure /> }.into_any(),
        |a| {
            if a.problems.is_empty() && a.read_at.is_none() {
                return view! { <ui_kit::pages::UnreadProblems text=t("errors.unread") /> }.into_any();
            }
            let empty = a.problems.is_empty();
            let rows = a
                .problems
                .into_iter()
                .map(|p| {
                    let since = p.since.map(date_time).unwrap_or_default();
                    view! {
                        <ui_kit::pages::TableRow attributes=vec![
                            custom_attribute("data-subject", p.subject.clone()).into_any_attr(),
                            custom_attribute("data-code", p.code.clone()).into_any_attr(),
                        ]>
                            <ui_kit::pages::ProblemCells name=subject_text(&p.subject).into_any()
                                message=problem_text(&p) time=since time_label="errors.since" />
                        </ui_kit::pages::TableRow>
                    }
                })
                .collect_view();
            view! {
                <ui_kit::pages::ProblemsTable empty=empty columns=ui_kit::pages::problem_columns(&[
                    ("col-subject", "errors.subject"),
                ], "errors.since")>
                    {rows}
                </ui_kit::pages::ProblemsTable>
            }
            .into_any()
        },
    );
    view! { <ui_kit::pages::ProblemsPage>{body}</ui_kit::pages::ProblemsPage> }
}
