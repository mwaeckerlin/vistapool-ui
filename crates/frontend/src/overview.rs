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
use std::sync::Arc;
use ui_kit::board::{Board, BoardHeading, Card, CardTone, Row, SeriesOption, dashboard_pointer_down};
use ui_kit::charts::{ChartInteraction, Line, Scatter, ScatterSeries, pair, preserve_chart_focus};
use ui_kit::icons::Icon;
use ui_kit::labels::LabelInteraction;
use ui_kit::multi_chart::{Band, MultiUnitChart};
use ui_kit::period::{Span, history_interval, period_control, shift_preset_end, zurich};
use ui_kit::reading::{ReadingHeadline, ReadingItem, ReadingRows, compatible_sum, reading_card};
use ui_kit::view::{CardDisplay, Layout, Level, Size, layout, level};

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct HistoryPoint {
    t: f64,
    v: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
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
    bounds: BTreeMap<String, (f64, f64)>,
    range: (f64, f64),
    aggregate: bool,
}

impl Drawn {
    fn recorded(answer: HistoryAnswer, (start, end): (i64, i64)) -> Self {
        let aggregated = answer.resolution == "aggregate";
        let mut drawn = Self { range: (start as f64, end as f64), ..Default::default() };
        let (from, to) = drawn.range;
        for (key, points) in answer.series {
            let points: Vec<_> = points.into_iter().filter(|point| {
                if aggregated {
                    // The recorder dates each 15-minute average at its midpoint, even for a partial bucket.
                    let half_bucket = 15.0 * 60.0 / 2.0;
                    point.t + half_bucket > from && point.t - half_bucket < to
                } else {
                    point.t >= from && point.t < to
                }
            }).collect();
            let low = points.iter().filter_map(|point| point.min.or(point.v)).reduce(f64::min);
            let high = points.iter().filter_map(|point| point.max.or(point.v)).reduce(f64::max);
            if let Some(bounds) = low.zip(high) {
                drawn.bounds.insert(key.clone(), bounds);
            }
            drawn.gaps.insert(key.clone(), points.iter().filter(|point| point.v.is_none()).map(|point| point.t).collect());
            drawn.points.insert(key, points.into_iter().filter_map(|point| point.v.map(|value| (point.t, value))).collect());
        }
        drawn.aggregate = aggregated && drawn.points.values().any(|points| !points.is_empty());
        drawn
    }

    fn extrema(&self, key: &str) -> Option<(f64, f64)> {
        self.bounds.get(key).copied().or_else(|| {
            let points = self.points.get(key)?;
            points.iter().map(|point| point.1).reduce(f64::min).zip(points.iter().map(|point| point.1).reduce(f64::max))
        })
    }
}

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

/// The value, state and note of a reading in the last answer.
fn value_parts(kind: Kind, answer: Option<&CurrentAnswer>) -> (String, &'static str, Option<String>) {
    let Some(answer) = answer else { return (t("value.loading"), "loading", None) };
    let Some(readings) = &answer.readings else { return (t("value.loading"), "loading", None) };
    let (value, note, state) = tile_text(kind, readings.get(kind.key()));
    // after a failed read the last values stay, marked as old
    if answer.error.is_some() {
        return (value, "stale", Some(t("value.stale")));
    }
    (value, state, note)
}

fn formatted_extrema(kind: Kind, data: Memo<Result<Drawn, Failure>>) -> Option<(String, String)> {
    let (low, high) = data.with(|result| result.as_ref().ok().and_then(|drawn| drawn.extrema(kind.key())))?;
    Some((value_text(kind, low), value_text(kind, high)))
}

fn reading_view(mut kinds: Vec<Kind>, key: &str, saved: &Layout, data: Memo<Result<Drawn, Failure>>) -> ViewFn {
    let sum_kinds = saved.card_sum(key).then(|| kinds.clone());
    let sum_feature = saved.card_sum_feature(key);
    let show_feature_label = saved.card_feature_label(key);
    let show_extrema = saved.card_daily_extrema(key);
    let feature = saved.card_feature(key, kinds.len() == 1);
    let first = (feature && !sum_feature && !kinds.is_empty()).then(|| kinds.remove(0));
    ViewFn::from(move || {
        let figure = first.map(|kind| ReadingHeadline {
            label: reading_name(kind),
            series: Some(kind.key().into()),
            read: Arc::new(move || value_parts(kind, status::current().and_then(Result::ok).as_ref())),
            bounds: if show_extrema { Some(Arc::new(move || formatted_extrema(kind, data))) } else { None },
            help: Some(ViewFn::from(move || view! {
                <Help text_key=format!("help.reading.{}", kind.key()) name=Signal::derive(move || reading_name(kind)) />
            }.into_any())),
        });
        let sum = sum_kinds.clone().map(|kinds| {
            let amount = Memo::new(move |_| {
                let first = kinds.first()?;
                let measurements = status::measurements()?;
                let total = compatible_sum(kinds.iter().map(|kind| (kind.unit().unwrap_or_default(),
                    measurements.get(kind.key()).and_then(readings::Reading::number))))?;
                Some(value_text(*first, total))
            });
            (amount, sum_feature)
        });
        let rows: ReadingRows = Arc::new({
            let kinds = kinds.clone();
            move || {
                let answer = status::current().and_then(Result::ok);
                let rows: Vec<_> = kinds.iter().map(|&kind| {
                    let (value, state, note) = value_parts(kind, answer.as_ref());
                    ReadingItem { key: kind.key().into(), label_key: Some(kind.key().into()), label: reading_name(kind), value, note, state,
                        bounds: show_extrema.then(|| formatted_extrema(kind, data)).flatten() }
                }).collect();
                let state = rows.iter().map(|row| row.state).find(|&state| state != "ok").unwrap_or("ok");
                (rows, state)
            }
        });
        let kind = if figure.is_some() || sum_feature { "figure" } else { "readings" };
        reading_card(kind, figure, Some(rows), sum, show_feature_label)
    })
}

/// The line of a reading in a chart.
fn line(kind: Kind, slot: usize, drawn: &Drawn) -> Line {
    let mut line = Line::new(kind.key().to_owned(), reading_name(kind), reading_name(kind), slot, drawn.points.get(kind.key()).cloned().unwrap_or_default());
    line.gaps = drawn.gaps.get(kind.key()).cloned().unwrap_or_default();
    line.bounds = drawn.extrema(kind.key());
    line
}

/// A time chart with a band per unit, or a scatter chart with the selected horizontal reading.
fn chart(card: String, title: String, kinds: &[Kind], horizontal: Option<Kind>, drawn: &Drawn) -> AnyView {
    if let Some(horizontal) = horizontal {
        let x_label = reading_name(horizontal);
        let x_unit = horizontal.unit().map(|_| reading_unit(horizontal)).unwrap_or_default();
        let xs = drawn.points.get(horizontal.key()).map(Vec::as_slice).unwrap_or_default();
        let series: Vec<_> = kinds.iter().enumerate().filter_map(|(index, &kind)| {
            let points = pair(xs, drawn.points.get(kind.key())?);
            let unit = kind.unit().map(|_| reading_unit(kind)).unwrap_or_default();
            Some(ScatterSeries { key: kind.key().into(), label: reading_name(kind), unit, slot: index + 1, points, categories: Vec::new() })
        }).collect();
        return view! { <Scatter title=title chart=card x_unit=x_label x_value_unit=x_unit x_label_key=horizontal.key().to_owned() series=series /> }.into_any();
    }
    let range = drawn.range;
    let mut bands: Vec<Band> = Vec::new();
    for (i, kind) in kinds.iter().enumerate() {
        let unit = axis_unit(*kind);
        let drawn_line = line(*kind, i + 1, drawn);
        match bands.iter_mut().find(|b| b.unit == unit) {
            Some(band) => band.lines.push(drawn_line),
            None => bands.push(Band { key: kind.key().to_owned(), unit, lines: vec![drawn_line] }),
        }
    }
    view! { <MultiUnitChart title=title chart=card bands=bands range=range /> }.into_any()
}

/// The body of a card: the current values, or the chart of the selected readings over the chosen
/// period, as the user set the card to show.
fn card_view(key: String, title: String, kinds: Vec<Kind>, saved: &Layout, data: Memo<Result<Drawn, Failure>>) -> ViewFn {
    if saved.card_display(&key) == CardDisplay::Values {
        return reading_view(kinds, &key, saved, data);
    }
    let horizontal = saved.chart_x(&key, None).as_deref().and_then(kind_of);
    ViewFn::from(move || {
        let key = key.clone();
        let title = title.clone();
        let kinds = kinds.clone();
        (move || match data.get() {
            Err(failure) => view! { <ErrorBox failure=failure /> }.into_any(),
            Ok(drawn) => chart(key.clone(), title.clone(), &kinds, horizontal, &drawn),
        })
        .into_any()
    })
}

/// Every card the board can show: a value card and a chart card per reading, and the charts the
/// user added.
fn cards(saved: &Layout, available: &[Kind], data: Memo<Result<Drawn, Failure>>) -> Vec<Card> {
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
            view: card_view(kind.key().to_owned(), name.clone(), selected(kind.key(), &series), saved, data),
            symbol: Some(symbol),
            tone: match kind {
                Kind::Ph => Some(CardTone::Green),
                Kind::Orp => Some(CardTone::Orange),
                _ => None,
            },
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
            view: card_view(key.clone(), name, selected(&key, &series), saved, data),
            symbol: None, tone: None,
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
            view: card_view(key.clone(), name, kinds, saved, data),
            symbol: None, tone: None,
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
                extrema: true,
                search_aliases: String::new(),
                no_reading,
                inactive: false,
            }
        })
        .collect()
}

#[component]
pub fn Overview() -> impl IntoView {
    let history = RwSignal::new(None::<Result<Drawn, Failure>>);
    let chart_interaction = ChartInteraction::new(|| {});
    let label_interaction = LabelInteraction::watch();
    let selected_span = RwSignal::new(Span::Day);
    let past = RwSignal::new(None::<(i64, i64)>);
    let current_day = RwSignal::new(zurich::local_day(now_seconds() as i64));
    let today = current_day.get_untracked();
    let custom = RwSignal::new((today - 6, today));
    let adding = RwSignal::new(false);
    status::read_recorder();

    // Only display a history answer with the exact interval that was requested for it.
    let request = StoredValue::new(0u64);
    let pending = StoredValue::new(false);
    Effect::new(move |previous: Option<(Span, (i64, i64), Option<(i64, i64)>)>| {
        status::round();
        let span = selected_span.get();
        let dates = custom.get();
        let past = past.get();
        let selection = (span, dates, past);
        let now = now_seconds() as i64;
        let today = zurich::local_day(now);
        if current_day.get_untracked() != today { current_day.set(today); }
        let changed = previous.is_some_and(|last| last != selection);
        if changed { history.set(None); }
        if !matches!(status::recorder(), Some(Ok(info)) if info.active) {
            request.update_value(|id| *id = id.wrapping_add(1));
            pending.set_value(false);
            return selection;
        }
        if !changed && pending.get_value() { return selection; }
        let id = request.get_value().wrapping_add(1);
        request.set_value(id);
        pending.set_value(true);
        let (start, end) = history_interval(span, dates, past.map(|(end, _)| end), now);
        let start = start.max(0);
        spawn_local(async move {
            let keys: Vec<&str> = Kind::ALL.iter().map(|k| k.key()).collect();
            let to = end.min(now + 1);
            let url = format!("/api/history?series={}&from={start}&to={to}", keys.join(","));
            let answer = Some(get::<HistoryAnswer>(&url).await.map(|answer| Drawn::recorded(answer, (start, end))));
            if request.try_get_value() == Some(id) {
                let _ = pending.try_set_value(false);
                if history.try_with_untracked(|h| h != &answer) == Some(true) {
                    let _ = history.try_set(answer);
                }
            }
        });
        selection
    });
    on_cleanup(ui_kit::charts::forget_pointers);

    // The recorder or the values read since this page opened feed both the chart and its extrema.
    let drawn = Memo::new(move |_| -> Result<Drawn, Failure> {
        let now = now_seconds();
        match status::recorder() {
            Some(Ok(info)) if info.active => match history.get() {
                Some(answer) => answer,
                None => {
                    let (start, end) = history_interval(selected_span.get(), custom.get(), past.get().map(|(end, _)| end), now as i64);
                    Ok(Drawn { range: (start.max(0) as f64, end as f64), ..Default::default() })
                }
            },
            Some(Err(failure)) => Err(failure),
            _ => {
                let points = status::live();
                let from = points.values().filter_map(|p| p.first().map(|q| q.0)).fold(now, f64::min);
                Ok(Drawn { points, range: (from, now), ..Default::default() })
            }
        }
    });
    let data = Memo::new_owning(move |previous| {
        drawn.track();
        let editing = label_interaction.defer_redraw();
        let pressing = chart_interaction.defer_redraw();
        if (editing || pressing) && let Some(previous) = previous {
            return (previous, false);
        }
        preserve_chart_focus();
        (drawn.get_untracked(), true)
    });
    let recording = move || matches!(status::recorder(), Some(Ok(info)) if info.active);
    let choose_custom = move |from: i64, to: i64| {
        let today = current_day.get_untracked();
        custom.set((from.clamp(0, today), to.clamp(0, today)));
    };
    let select = move |span: Span| {
        let previous = selected_span.get_untracked();
        if previous == Span::Range && span != Span::Range {
            let last = custom.get_untracked().1;
            past.set((last < current_day.get_untracked()).then(|| (zurich::midnight(last + 1) - 1, now_seconds() as i64)));
        }
        selected_span.set(span);
    };
    let end_day = move || if selected_span.get() == Span::Range { custom.get().1 } else {
        past.get().map_or_else(|| current_day.get(), |(end, _)| zurich::local_day(end))
    };
    let shift = move |direction: i64| {
        let Some(days) = selected_span.get_untracked().days() else {
            let (from, to) = custom.get_untracked();
            let today = current_day.get_untracked();
            let span = to - from;
            let next = (to + direction * (span + 1)).clamp(span, today);
            return choose_custom(next - span, next);
        };
        let now = now_seconds() as i64;
        let (end, live) = past.get_untracked().unwrap_or((now, now));
        let next = shift_preset_end(end, direction, days);
        past.set((next < live).then_some((next.max(0), live)));
    };
    let choose_end = move |day: i64| {
        let today = current_day.get_untracked();
        let day = day.clamp(0, today);
        if selected_span.get_untracked() == Span::Range {
            let (from, to) = custom.get_untracked();
            return choose_custom(day - (to - from), day);
        }
        past.set((day != today).then(|| (zurich::midnight(day + 1) - 1, now_seconds() as i64)));
    };
    let at_latest = move || if selected_span.get() == Span::Range { custom.get().1 == current_day.get() } else { past.get().is_none() };

    let shown = Memo::new(move |_| {
        let saved = layout();
        Layout { custom: saved.custom, chart_series: saved.chart_series, chart_x: saved.chart_x, display: saved.display,
            feature_value: saved.feature_value, feature_labels: saved.feature_labels, daily_extrema: saved.daily_extrema,
            card_sums: saved.card_sums, ..Default::default() }
    });
    let available = Memo::new(move |_| {
        let measurements = status::measurements().unwrap_or_default();
        Kind::ALL.into_iter().filter(|kind| measurements.get(kind.key()).and_then(readings::Reading::number).is_some()).collect::<Vec<_>>()
    });
    // Regenerate card definitions when the effective selection changes. Values update inside cards.
    let all_cards = Memo::new_owning(move |previous| {
        let _ = ui_kit::text::language();
        available.track();
        shown.track();
        let editing = label_interaction.defer_redraw();
        let pressing = chart_interaction.defer_redraw();
        if (editing || pressing) && let Some(previous) = previous {
            return (previous, false);
        }
        preserve_chart_focus();
        (available.with(|kinds| shown.with(|s| cards(s, kinds, data))), true)
    });
    let rows = Signal::derive(|| ROWS.iter().map(|(id, title)| Row { id, title: t(title) }).collect::<Vec<_>>());
    let default_keys = Signal::derive(move || defaults(level()));
    let series = Signal::derive(options);

    let failure = Memo::new(move |_| match status::current() {
        Some(Err(failure)) => Some(failure),
        _ => None,
    });
    let answered = Memo::new(move |_| matches!(status::current(), Some(Ok(_))));
    let period = ViewFn::from(move || (move || recording().then(|| period_control(selected_span, select, end_day, shift,
        move || choose_end(current_day.get_untracked()), choose_end, at_latest, custom, choose_custom))).into_any());
    let source = ViewFn::from(move || (move || data.with(|result| result.as_ref().is_ok_and(|drawn| drawn.aggregate)).then(|| view! {
        <ui_kit::pages::OverviewSource active=true>{move || t("overview.source_aggregate")}</ui_kit::pages::OverviewSource>
    })).into_any());

    let toolbar = NodeRef::new();
    let pointer_down = dashboard_pointer_down(toolbar, chart_interaction);
    view! {
        <ui_kit::pages::OverviewFrame on_pointer_down=pointer_down
            on_key_down=Callback::new(move |event| chart_interaction.key_down(event))>
            <BoardHeading title=Signal::derive(|| t("overview.title")) adding=adding anchor=toolbar period=period source=source />
            {move || failure.get().map(|f| view! { <ErrorBox failure=f /> })}
            <Show when=move || !answered.get() && failure.get().is_none()>
                <ui_kit::pages::LoadingMessage text=Signal::derive(|| t("overview.loading")) />
            </Show>
            <Board rows=rows cards=all_cards.into() defaults=default_keys adding=adding series=series value_series=series />
        </ui_kit::pages::OverviewFrame>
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
