//! The values a VistaPool controller reports and the parser of its local status page. Shared by
//! the service, the fake controller and the browser application.

pub mod graphs;
pub mod points;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One value of the pool. The key names the series in the history, the metrics and the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Temperature,
    Ph,
    Orp,
    Chlorine,
    Conductivity,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Temperature, Kind::Ph, Kind::Orp, Kind::Chlorine, Kind::Conductivity];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Temperature => "temperature",
            Kind::Ph => "ph",
            Kind::Orp => "orp",
            Kind::Chlorine => "chlorine",
            Kind::Conductivity => "conductivity",
        }
    }

    pub fn parse(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }

    /// The label of the row on the status page.
    pub fn page_label(self) -> &'static str {
        match self {
            Kind::Temperature => "Temperature",
            Kind::Ph => "pH",
            Kind::Orp => "ORP",
            Kind::Chlorine => "Chlorine concentration",
            Kind::Conductivity => "Conductivity",
        }
    }

    /// The unit the value carries: the status page writes °C and mV; ppm and % are the units of the
    /// controller's Modbus register description and of Tasmota's NeoPool documentation, since the
    /// measured page shows no value for chlorine and conductivity.
    pub fn unit(self) -> Option<&'static str> {
        match self {
            Kind::Temperature => Some("°C"),
            Kind::Ph => None,
            Kind::Orp => Some("mV"),
            Kind::Chlorine => Some("ppm"),
            Kind::Conductivity => Some("%"),
        }
    }

    /// The decimals the interface shows: as many as the status page writes.
    pub fn decimals(self) -> usize {
        match self {
            Kind::Temperature => 1,
            Kind::Conductivity => 0,
            _ => 2,
        }
    }

    fn of_label(label: &str) -> Option<Kind> {
        let label = label.trim().trim_end_matches(':').trim();
        Kind::ALL.into_iter().find(|k| k.page_label().eq_ignore_ascii_case(label))
    }
}

/// What the status page says about one value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Reading {
    /// A number, with the unit the page writes after it.
    Value { value: f64, unit: Option<String> },
    /// The page writes «not available»: the controller has no such measurement module, or it is off.
    NotAvailable,
    /// The page has no row for this value.
    Missing,
    /// The row holds a text that is no number, or a unit other than the expected one.
    Unreadable { text: String },
}

impl Reading {
    pub fn number(&self) -> Option<f64> {
        match self {
            Reading::Value { value, .. } => Some(*value),
            _ => None,
        }
    }
}

/// Measurements from a status page or combined from configured sources.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusPage {
    pub node_uuid: Option<String>,
    /// Readings by key. The status page parser also supplies explicit missing readings.
    pub readings: BTreeMap<String, Reading>,
    /// Rows the parser does not know: label and value as the page writes them.
    pub other_rows: Vec<(String, String)>,
}

/// Why a page is no status page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParseError {
    pub detail: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

/// Replaces the character references of HTML: numeric ones and the named ones a status page uses.
pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let decoded = after.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &after[..end];
            let character = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "deg" => Some('°'),
                "micro" => Some('µ'),
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse::<u32>().ok()?,
                    };
                    char::from_u32(code)
                }
            }?;
            Some((character, end))
        });
        match decoded {
            Some((character, end)) => {
                out.push(character);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text of an HTML fragment: tags removed, references decoded, white space collapsed.
fn text_of(fragment: &str) -> String {
    let mut plain = String::with_capacity(fragment.len());
    let mut in_tag = false;
    for c in fragment.chars() {
        match c {
            '<' => {
                in_tag = true;
                plain.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }
    decode_entities(&plain).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The positions of every element `name` in `lower` (the page in lower case): start of the content
/// and end of the content.
fn elements(lower: &str, name: &str) -> Vec<(usize, usize)> {
    let open = format!("<{name}");
    let close = format!("</{name}");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&open).map(|i| i + from) {
        let after_name = i + open.len();
        // `<tr>` or `<tr class=…>`, never `<track>`
        if !lower[after_name..].starts_with(['>', ' ', '\t', '\n', '\r', '/']) {
            from = after_name;
            continue;
        }
        let Some(content) = lower[after_name..].find('>').map(|e| after_name + e + 1) else { break };
        // the element ends at its closing tag, or where the next one of its kind opens
        let end_close = lower[content..].find(&close).map(|e| content + e);
        let end_next = lower[content..].find(&open).map(|e| content + e);
        let end = match (end_close, end_next) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => lower.len(),
        };
        found.push((content, end));
        from = end.max(content);
    }
    found
}

/// The number at the start of a value text and the rest after it: `28.1 °C` gives 28.1 and `°C`.
/// The minus sign may be − or -, the decimal mark a point or a comma.
fn number_and_unit(text: &str) -> Option<(f64, Option<String>)> {
    let text = text.trim();
    let split = text
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | '−')))
        .map_or(text.len(), |(i, _)| i);
    let (number, unit) = text.split_at(split);
    let number: String = number.chars().map(|c| match c {
        '−' => '-',
        ',' => '.',
        other => other,
    }).collect();
    let value: f64 = number.parse().ok().filter(|v: &f64| v.is_finite())?;
    let unit = unit.trim();
    Some((value, (!unit.is_empty()).then(|| unit.to_owned())))
}

fn reading_of(kind: Kind, text: &str) -> Reading {
    if text.trim().eq_ignore_ascii_case("not available") {
        return Reading::NotAvailable;
    }
    match number_and_unit(text) {
        // a unit the controller does not use for this value is no value of it
        Some((value, Some(unit))) if kind.unit() == Some(unit.as_str()) => Reading::Value { value, unit: Some(unit) },
        Some((value, None)) => Reading::Value { value, unit: kind.unit().map(str::to_owned) },
        _ => Reading::Unreadable { text: text.to_owned() },
    }
}

/// Reads the status page of the controller's Wi-Fi module: the node UUID and the table of label
/// and value rows. A value row the page lacks is `Missing`; a page without any known row is no
/// status page.
pub fn parse_status_page(html: &str) -> Result<StatusPage, ParseError> {
    // ASCII lower case keeps every byte position, so the page is read at the positions found in it
    let lower = html.to_ascii_lowercase();
    let mut readings: BTreeMap<String, Reading> = BTreeMap::new();
    let mut other_rows = Vec::new();
    for (start, end) in elements(&lower, "tr") {
        let row = &html[start..end];
        let row_lower = &lower[start..end];
        let cells: Vec<String> = elements(row_lower, "td")
            .into_iter()
            .chain(elements(row_lower, "th"))
            .map(|(s, e)| (s, text_of(&row[s..e])))
            .collect::<std::collections::BTreeMap<usize, String>>()
            .into_values()
            .collect();
        let [label, value, ..] = cells.as_slice() else { continue };
        match Kind::of_label(label) {
            Some(kind) => {
                readings.entry(kind.key().to_owned()).or_insert_with(|| reading_of(kind, value));
            }
            None => other_rows.push((label.clone(), value.clone())),
        }
    }
    if readings.is_empty() {
        let shown: String = text_of(html).chars().take(200).collect();
        return Err(ParseError { detail: format!("the page holds none of the rows {}: {shown}", Kind::ALL.map(Kind::page_label).join(", ")) });
    }
    for kind in Kind::ALL {
        readings.entry(kind.key().to_owned()).or_insert(Reading::Missing);
    }
    let body = text_of(html);
    let node_uuid = body.find("Node UUID:").map(|i| &body[i + "Node UUID:".len()..]).and_then(|rest| {
        let id: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        (!id.is_empty()).then_some(id)
    });
    Ok(StatusPage { node_uuid, readings, other_rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page as the controller sent it on 2026-12-01, stored in `tests/fixtures`; the Docker
    /// stage of the tests names its directory in `FIXTURES_DIR`.
    fn fixture() -> String {
        let dir = std::env::var("FIXTURES_DIR").expect("FIXTURES_DIR names the directory of tests/fixtures");
        std::fs::read_to_string(format!("{dir}/status-page.html")).expect("the stored status page")
    }

    fn value(page: &StatusPage, key: &str) -> Reading {
        page.readings[key].clone()
    }

    #[test]
    fn the_stored_page_of_the_controller() {
        let page = parse_status_page(&fixture()).expect("a status page");
        assert_eq!(page.node_uuid.as_deref(), Some("004000344D46500320383432"));
        assert_eq!(value(&page, "temperature"), Reading::Value { value: 28.2, unit: Some("°C".into()) });
        assert_eq!(value(&page, "ph"), Reading::Value { value: 7.0, unit: None });
        assert_eq!(value(&page, "orp"), Reading::Value { value: 7.47, unit: Some("mV".into()) });
        assert_eq!(value(&page, "chlorine"), Reading::NotAvailable);
        assert_eq!(value(&page, "conductivity"), Reading::NotAvailable);
        assert!(page.other_rows.is_empty());
    }

    #[test]
    fn a_missing_row_an_entity_and_an_unknown_row() {
        let html = "<TABLE><tr><td>Temperature</td><td>21.5&nbsp;&deg;C</td></tr>\n<tr class=x><td>pH:</td><td>7,2</td></tr><tr><td>Salt</td><td>3.1 g/l</td></tr></table><p>Node UUID: ABC-1</p>";
        let page = parse_status_page(html).unwrap();
        assert_eq!(value(&page, "temperature"), Reading::Value { value: 21.5, unit: Some("°C".into()) });
        assert_eq!(value(&page, "ph"), Reading::Value { value: 7.2, unit: None });
        assert_eq!(value(&page, "orp"), Reading::Missing);
        assert_eq!(page.other_rows, vec![("Salt".to_owned(), "3.1 g/l".to_owned())]);
        assert_eq!(page.node_uuid.as_deref(), Some("ABC-1"));
    }

    #[test]
    fn a_text_or_a_foreign_unit_is_unreadable() {
        let html = "<tr><td>Temperature</td><td>82.4 &#176;F</td></tr><tr><td>ORP</td><td>error</td></tr><tr><td>Conductivity</td><td>NOT AVAILABLE</td></tr>";
        let page = parse_status_page(html).unwrap();
        assert_eq!(value(&page, "temperature"), Reading::Unreadable { text: "82.4 °F".into() });
        assert_eq!(value(&page, "orp"), Reading::Unreadable { text: "error".into() });
        assert_eq!(value(&page, "conductivity"), Reading::NotAvailable);
        assert_eq!(value(&page, "ph"), Reading::Missing);
        assert_eq!(page.node_uuid, None);
    }

    #[test]
    fn a_page_without_a_known_row_is_no_status_page() {
        for html in ["", "<html><body>Login required</body></html>", "<tr><td>Name</td><td>x</td></tr>", "<track><td>Temperature</td><td>1</td>"] {
            assert!(parse_status_page(html).is_err(), "{html}");
        }
    }

    #[test]
    fn numbers_and_entities() {
        assert_eq!(number_and_unit("−1.5 °C"), Some((-1.5, Some("°C".into()))));
        assert_eq!(number_and_unit("7.00"), Some((7.0, None)));
        assert_eq!(number_and_unit("°C"), None);
        assert_eq!(number_and_unit("NaN"), None);
        assert_eq!(decode_entities("a &#xB0; &amp; &unknown; & b"), "a ° & &unknown; & b");
        assert_eq!(decode_entities("&#99999999;"), "&#99999999;");
    }
}
