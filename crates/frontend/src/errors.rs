//! The page «Fehler»: a failed read of the controller and every value the last page gave no
//! number for, each with the time since when it has been so.

use crate::format::{date_time, failure_text, reading_name};
use crate::state::{ErrorBody, Failure, get, t, tf};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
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
        "not_available" => t("value.not_available"),
        "missing" => t("value.missing"),
        "unreadable" => tf("value.unreadable", &[("text", problem.params.get("text").and_then(Value::as_str).unwrap_or_default().to_owned())]),
        _ => failure_text(&Failure::from(ErrorBody { code: problem.code.clone(), message: String::new(), params: problem.params.clone() })),
    }
}

#[component]
pub fn ErrorsPage() -> impl IntoView {
    let answer = RwSignal::new(None::<Result<ProblemsAnswer, Failure>>);
    spawn_local(async move {
        let result = get::<ProblemsAnswer>("/api/problems").await;
        let _ = answer.try_set(Some(result));
    });
    view! {
        <section class="errors-page">
            <h1>{move || t("nav.errors")}</h1>
            <p>{move || t("errors.intro")}</p>
            {move || match answer.get() {
                None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(a)) if a.problems.is_empty() && a.read_at.is_none() => view! { <p class="message info" data-errors="unread">{t("errors.unread")}</p> }.into_any(),
                Some(Ok(a)) if a.problems.is_empty() => view! { <p class="message success" data-errors="empty">{t("errors.empty")}</p> }.into_any(),
                Some(Ok(a)) => {
                    let rows = a
                        .problems
                        .into_iter()
                        .map(|p| {
                            let since = p.since.map(date_time).unwrap_or_default();
                            view! {
                                <tr data-subject=p.subject.clone() data-code=p.code.clone()>
                                    <th scope="row">{subject_text(&p.subject)}</th>
                                    <td>{problem_text(&p)}</td>
                                    <td class="time" data-label=t("errors.since")>{since}</td>
                                </tr>
                            }
                        })
                        .collect_view();
                    view! {
                        <div class="scroll">
                            <table class="problems" data-errors="active">
                                <colgroup>
                                    <col class="col-subject" />
                                    <col class="col-message" />
                                    <col class="col-time" />
                                </colgroup>
                                <thead>
                                    <tr>
                                        <th scope="col">{t("errors.subject")}</th>
                                        <th scope="col">{t("errors.message")}</th>
                                        <th scope="col">{t("errors.since")}</th>
                                    </tr>
                                </thead>
                                <tbody>{rows}</tbody>
                            </table>
                        </div>
                    }
                    .into_any()
                }
            }}
        </section>
    }
}
