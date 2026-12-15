//! The overview: the state of the pool controller, and the board of ui-kit with a card per value
//! and a chart per value, from the recorded history or, without a database, from the values read
//! since the page opened. The user arranges the cards, sizes them, adds his own charts, and
//! chooses the period of the recorded history.

use crate::format::{now_seconds, reading_name, reading_unit, tile_text, value_text};
use crate::state::{CurrentAnswer, Failure, get, t};
use crate::status::{self, Points};
use crate::widgets::{ErrorBox, Help};
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::Kind;
use serde::Deserialize;
use std::collections::BTreeMap;
use ui_kit::board::{Board, Card, Row, SeriesOption};
use ui_kit::charts::{Line, LineChart};
use ui_kit::icons::{Icon, icon};
use ui_kit::multi_chart::{Band, MultiUnitChart};
use ui_kit::view::{CardDisplay, Level, Size, layout, level};

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct HistoryPoint {
    t: f64,
    v: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct HistoryAnswer {
    resolution: String,
    series: BTreeMap<String, Vec<HistoryPoint>>,
}

/// The values the charts draw: the points and the times without a value of each reading, and the
/// period they cover.
#[derive(Clone, Debug, Default, PartialEq)]
struct Drawn {
    points: Points,
    gaps: BTreeMap<String, Vec<f64>>,
    range: (f64, f64),
}

const RANGES: [(f64, &str); 4] = [(86400.0, "range.day"), (7.0 * 86400.0, "range.week"), (30.0 * 86400.0, "range.month"), (365.0 * 86400.0, "range.year")];

/// The rows of the board, in their order.
const ROWS: [(&str, &str); 3] = [("values", "overview.values"), ("history", "overview.history"), (ui_kit::board::CUSTOM_ROW, "board.custom_row")];

/// The cards a level shows until the user changes the overview: «Einsteiger» the water
/// temperature, the pH and the redox potential with the chart of the water temperature; the
/// other levels every value and every chart.
fn defaults(level: Level) -> Vec<String> {
    match level {
        Level::Beginner => vec!["temperature".into(), "ph".into(), "orp".into(), "chart:temperature".into()],
        Level::Standard | Level::Expert => Kind::ALL.iter().map(|k| k.key().to_owned()).chain(Kind::ALL.iter().map(|k| chart_key(*k))).collect(),
    }
}

fn chart_key(kind: Kind) -> String {
    format!("chart:{}", kind.key())
}

fn kind_of(key: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|k| k.key() == key)
}

/// The unit a chart of the value draws on its axis; pH has none and stands by its name.
fn axis_unit(kind: Kind) -> String {
    if kind.unit().is_some() { reading_unit(kind) } else { reading_name(kind) }
}

/// The value, the note below it and the state of a value card in the last answer.
fn value_parts(kind: Kind, answer: Option<CurrentAnswer>) -> (String, Option<String>, &'static str) {
    let Some(answer) = answer else { return (t("value.loading"), None, "loading") };
    let Some(readings) = &answer.readings else { return (t("value.loading"), None, "loading") };
    // after a failed read the last values stay, marked as old
    if answer.error.is_some() {
        let (value, _, _) = tile_text(kind, readings.get(kind.key()));
        return (value, Some(t("value.stale")), "stale");
    }
    tile_text(kind, readings.get(kind.key()))
}

/// A number and its unit in the spans of the reading card of ui-kit; a text without a number
/// stays as it is.
fn metric_value(value: &str) -> AnyView {
    if !value.trim_start_matches(['+', '-', '−']).starts_with(|c: char| c.is_ascii_digit()) {
        return value.to_owned().into_any();
    }
    let unit_at = value.find(|c: char| c.is_alphabetic() || matches!(c, '°' | '%'));
    let reading = match unit_at {
        Some(at) if at > 0 => view! {
            <span class="metric-number">{value[..at].trim_end().to_owned()}</span>
            <span class="metric-unit">" "{value[at..].to_owned()}</span>
        }
        .into_any(),
        _ => view! { <span class="metric-number">{value.to_owned()}</span> }.into_any(),
    };
    view! { <span class="metric-quantity">{reading}</span> }.into_any()
}

/// The card of a current value: the value, its note and the help of the value. It follows the
/// answers in place, so an open help stays open.
fn reading_card(kind: Kind) -> AnyView {
    let parts = Memo::new(move |_| value_parts(kind, status::current().and_then(Result::ok)));
    let name = Signal::derive(move || reading_name(kind));
    view! {
        <div class="card reading-card figure" data-state=move || parts.get().2 data-reading=kind.key()>
            <div class="reading-feature">
                <p class="value">{move || metric_value(&parts.get().0)}</p>
                <p class="context">
                    {move || parts.get().1.map(|note| view! { <span class="note">{note}</span>" "})}
                    <Help text_key=format!("help.reading.{}", kind.key()) name=name />
                </p>
            </div>
        </div>
    }
    .into_any()
}

/// The values of several readings in one card, each with its name.
fn reading_rows(kinds: Vec<Kind>) -> AnyView {
    let rows = Memo::new(move |_| {
        let answer = status::current().and_then(Result::ok);
        kinds.iter().map(|kind| (kind.key(), reading_name(*kind), value_parts(*kind, answer.clone()))).collect::<Vec<_>>()
    });
    view! {
        <div class="card reading-card" data-state=move || rows.with(|r| r.iter().map(|(_, _, (_, _, s))| *s).find(|s| *s != "ok").unwrap_or("ok"))>
            <dl class="reading-rows">
                {move || rows.get().into_iter().map(|(key, name, (value, note, _))| view! {
                    <div class="metric-pair" data-series=key>
                        <dt>{name}</dt>
                        <dd class="metric-value">{metric_value(&value)}{note.map(|note| view! { <small>{note}</small> })}</dd>
                    </div>
                }).collect_view()}
            </dl>
        </div>
    }
    .into_any()
}

/// The line of a reading in a chart.
fn line(kind: Kind, slot: usize, drawn: &Drawn) -> Line {
    let mut line = Line::new(kind.key().to_owned(), reading_name(kind), reading_name(kind), slot, drawn.points.get(kind.key()).cloned().unwrap_or_default());
    line.gaps = drawn.gaps.get(kind.key()).cloned().unwrap_or_default();
    line
}

/// The chart of the readings `kinds`: one axis where they share a unit, a band per unit otherwise.
/// A chart of the redox potential names above the drawing that its scaling is not confirmed; the
/// note of a chart of ui-kit stands in its menu, where it is not seen at a glance.
fn chart(card: String, title: String, kinds: &[Kind], drawn: &Drawn) -> AnyView {
    let range = drawn.range;
    let note = kinds.contains(&Kind::Orp).then(|| view! { <p class="context note">{t("chart.orp_note")}</p> });
    if let [kind] = kinds {
        let lines = vec![line(*kind, 1, drawn)];
        let unit = axis_unit(*kind);
        return view! { {note} <LineChart title=title unit=unit lines=lines chart=card range=range /> }.into_any();
    }
    let mut bands: Vec<Band> = Vec::new();
    for (i, kind) in kinds.iter().enumerate() {
        let unit = axis_unit(*kind);
        let drawn_line = line(*kind, i + 1, drawn);
        match bands.iter_mut().find(|b| b.unit == unit) {
            Some(band) => band.lines.push(drawn_line),
            None => bands.push(Band { key: kind.key().to_owned(), unit, lines: vec![drawn_line] }),
        }
    }
    view! { {note} <MultiUnitChart title=title chart=card bands=bands range=range /> }.into_any()
}

/// The body of a card: the current values, or the chart of the selected readings over the chosen
/// period, as the user set the card to show.
fn card_view(key: String, title: String, kinds: Vec<Kind>, display: CardDisplay, data: Memo<Result<Drawn, Failure>>) -> ViewFn {
    if !display.is_chart() {
        return match kinds.as_slice() {
            [kind] => {
                let kind = *kind;
                ViewFn::from(move || reading_card(kind))
            }
            _ => ViewFn::from(move || reading_rows(kinds.clone())),
        };
    }
    ViewFn::from(move || {
        let key = key.clone();
        let title = title.clone();
        let kinds = kinds.clone();
        (move || match data.get() {
            Err(failure) => view! { <ErrorBox failure=failure /> }.into_any(),
            Ok(drawn) => chart(key.clone(), title.clone(), &kinds, &drawn),
        })
        .into_any()
    })
}

/// The parts of the layout that decide what a card shows.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    custom: BTreeMap<String, Vec<String>>,
    chart_series: BTreeMap<String, Vec<String>>,
    display: BTreeMap<String, CardDisplay>,
}

/// Every card the board can show: a value card and a chart card per reading, and the charts the
/// user added.
fn cards(shown: &Shown, available: &[Kind], data: Memo<Result<Drawn, Failure>>) -> Vec<Card> {
    let saved = ui_kit::view::Layout { custom: shown.custom.clone(), chart_series: shown.chart_series.clone(), display: shown.display.clone(), ..Default::default() };
    let selected = |key: &str, native: &[String]| -> Vec<Kind> {
        let keys = saved.chart_series.get(key).or_else(|| saved.custom.get(key)).cloned().unwrap_or_else(|| native.to_vec());
        keys.iter().filter_map(|k| kind_of(k)).filter(|kind| available.contains(kind)).collect()
    };
    let mut cards = Vec::new();
    for kind in Kind::ALL {
        let series = vec![kind.key().to_owned()];
        let name = reading_name(kind);
        let symbol = if kind == Kind::Temperature { Icon::Temperature } else { Icon::Water };
        cards.push(Card {
            key: kind.key().to_owned(),
            row: "values",
            name: name.clone(),
            detail: t("board.detail_value"),
            series: series.clone(),
            x_series: None,
            size: Size::Small,
            view: card_view(kind.key().to_owned(), name.clone(), selected(kind.key(), &series), saved.card_display(kind.key()), data),
            symbol: Some(symbol),
        });
        let key = chart_key(kind);
        cards.push(Card {
            key: key.clone(),
            row: "history",
            name: name.clone(),
            detail: t("overview.history"),
            series: series.clone(),
            x_series: None,
            size: Size::Medium,
            view: card_view(key.clone(), name, selected(&key, &series), saved.card_display(&key), data),
            symbol: None,
        });
    }
    for (key, series) in &saved.custom {
        let kinds = selected(key, series);
        let name = series.iter().filter_map(|key| kind_of(key)).map(reading_name).collect::<Vec<_>>().join(", ");
        let name = if name.is_empty() { t("ui.board.custom") } else { name };
        cards.push(Card {
            key: key.clone(),
            row: ui_kit::board::CUSTOM_ROW,
            name: name.clone(),
            detail: String::new(),
            series: series.clone(),
            x_series: None,
            size: Size::Medium,
            view: card_view(key.clone(), name, kinds, saved.card_display(key), data),
            symbol: None,
        });
    }
    cards
}

/// The readings an own chart or a card can show, with their current value.
fn options() -> Vec<SeriesOption> {
    let measurements = status::measurements().unwrap_or_default();
    Kind::ALL
        .into_iter()
        .map(|kind| {
            let current_value = measurements.get(kind.key()).and_then(readings::Reading::number).map(|v| value_text(kind, v));
            let no_reading = current_value.is_none();
            SeriesOption {
                key: kind.key().to_owned(),
                name: reading_name(kind),
                part: t("overview.device"),
                part_number: None,
                unit: kind.unit().map(|_| reading_unit(kind)).unwrap_or_default(),
                current_value,
                numeric: true,
                search_aliases: String::new(),
                no_reading,
                inactive: false,
            }
        })
        .collect()
}

/// Whether the controller answers: the state of the last read, with its time.
#[component]
fn DeviceState() -> impl IntoView {
    let shown = move || match status::current() {
        Some(Ok(answer)) => status::device_line(&answer),
        _ => ("info", String::new()),
    };
    view! {
        <section class=move || format!("message device {}", shown().0) role="status" aria-live="polite" data-state=move || shown().0>
            <h2>{move || t("overview.device")}</h2>
            <p>{move || shown().1}</p>
        </section>
    }
}

#[component]
pub fn Overview() -> impl IntoView {
    let history = RwSignal::new(None::<Result<HistoryAnswer, Failure>>);
    let range = RwSignal::new(RANGES[0].0);
    let adding = RwSignal::new(false);
    status::read_recorder();

    // with each read of the current values and each choice of a period, the recorded history is
    // read anew; an answer that is not the newest one is dropped, and an answer equal to the
    // shown one draws nothing anew
    let request = StoredValue::new(0u64);
    Effect::new(move |_| {
        status::round();
        let span = range.get();
        let Some(Ok(info)) = status::recorder() else { return };
        if !info.active {
            return;
        }
        let id = request.get_value().wrapping_add(1);
        request.set_value(id);
        spawn_local(async move {
            let now = now_seconds();
            let keys: Vec<&str> = Kind::ALL.iter().map(|k| k.key()).collect();
            let url = format!("/api/history?series={}&from={}&to={}", keys.join(","), (now - span) as i64, now as i64 + 1);
            let answer = Some(get::<HistoryAnswer>(&url).await);
            if request.try_get_value() == Some(id) && history.try_with_untracked(|h| h != &answer) == Some(true) {
                let _ = history.try_set(answer);
            }
        });
    });
    on_cleanup(ui_kit::charts::forget_pointers);

    // the values of the charts: the recorded history, or the values read since the page opened
    let data = Memo::new(move |_| -> Result<Drawn, Failure> {
        let now = now_seconds();
        match status::recorder() {
            Some(Ok(info)) if info.active => match history.get() {
                Some(Ok(answer)) => {
                    let mut drawn = Drawn { range: (now - range.get(), now), ..Default::default() };
                    for (key, points) in answer.series {
                        drawn.gaps.insert(key.clone(), points.iter().filter(|p| p.v.is_none()).map(|p| p.t).collect());
                        drawn.points.insert(key, points.into_iter().filter_map(|p| p.v.map(|v| (p.t, v))).collect());
                    }
                    Ok(drawn)
                }
                Some(Err(failure)) => Err(failure),
                None => Ok(Drawn { range: (now - range.get(), now), ..Default::default() }),
            },
            Some(Err(failure)) => Err(failure),
            _ => {
                let points = status::live();
                let from = points.values().filter_map(|p| p.first().map(|q| q.0)).fold(now, f64::min);
                Ok(Drawn { points, gaps: BTreeMap::new(), range: (from, now) })
            }
        }
    });
    let source = move || match status::recorder() {
        Some(Ok(info)) if info.active => Some((
            "active",
            match history.get() {
                Some(Ok(answer)) if answer.resolution == "raw" => t("overview.source_raw"),
                Some(Ok(_)) => t("overview.source_aggregate"),
                _ => t("overview.history_loading"),
            },
        )),
        Some(Ok(_)) => Some(("inactive", t("overview.source_live"))),
        _ => None,
    };
    let recording = move || matches!(status::recorder(), Some(Ok(info)) if info.active);

    let shown = Memo::new(move |_| {
        let saved = layout();
        Shown { custom: saved.custom, chart_series: saved.chart_series, display: saved.display }
    });
    let available = Memo::new(move |_| {
        let measurements = status::measurements().unwrap_or_default();
        Kind::ALL.into_iter().filter(|kind| measurements.get(kind.key()).and_then(readings::Reading::number).is_some()).collect::<Vec<_>>()
    });
    // Regenerate card definitions when the effective selection changes. Values update inside cards.
    let all_cards = Signal::derive(move || {
        let _ = ui_kit::text::language();
        available.with(|kinds| shown.with(|s| cards(s, kinds, data)))
    });
    let rows = Signal::derive(|| ROWS.iter().map(|(id, title)| Row { id, title: t(title) }).collect::<Vec<_>>());
    let default_keys = Signal::derive(move || defaults(level()));
    let series = Signal::derive(options);

    let failure = Memo::new(move |_| match status::current() {
        Some(Err(failure)) => Some(failure),
        _ => None,
    });
    let answered = Memo::new(move |_| matches!(status::current(), Some(Ok(_))));

    view! {
        <section class="overview">
            <div class="page-head">
                <h1>{move || t("overview.title")}</h1>
                <div class="board-tools">
                    <button type="button" class="chart-add" data-board-action="add" aria-label=move || t("ui.board.add_tile") title=move || t("ui.board.add_tile") on:click=move |_| adding.set(true)>
                        {icon(Icon::Plus)}
                    </button>
                </div>
                {move || recording().then(|| view! {
                    <fieldset class="range">
                        <legend>{t("range.title")}</legend>
                        {RANGES
                            .iter()
                            .map(|(span, label)| {
                                let span = *span;
                                view! { <button type="button" aria-pressed=move || (range.get() == span).to_string() on:click=move |_| range.set(span)>{t(label)}</button> }
                            })
                            .collect_view()}
                    </fieldset>
                })}
                {move || source().map(|(recorder, text)| view! { <p class="source" data-recorder=recorder>{text}</p> })}
            </div>
            {move || failure.get().map(|f| view! { <ErrorBox failure=f /> })}
            <Show when=move || !answered.get() && failure.get().is_none()>
                <p class="message info" role="status">{move || t("overview.loading")}</p>
            </Show>
            <Show when=move || answered.get()>
                <DeviceState />
            </Show>
            <Board rows=rows cards=all_cards defaults=default_keys adding=adding series=series value_series=series />
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_a_beginner_starts_with_three_values_and_the_chart_of_the_water_temperature() {
        assert_eq!(defaults(Level::Beginner), vec!["temperature", "ph", "orp", "chart:temperature"]);
        assert_eq!(defaults(Level::Standard).len(), 10);
        assert_eq!(defaults(Level::Expert), defaults(Level::Standard));
    }

    #[test]
    fn f16_every_card_key_names_a_reading() {
        for key in defaults(Level::Standard) {
            assert!(kind_of(key.trim_start_matches("chart:")).is_some(), "{key}");
        }
    }
}
