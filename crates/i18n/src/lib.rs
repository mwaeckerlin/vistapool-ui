//! The one translation system of the interface: German (Swiss spelling, the default), French
//! (Switzerland), Italian (Switzerland) and English.

use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    De,
    Fr,
    It,
    En,
}

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::De, Lang::Fr, Lang::It, Lang::En];

    pub fn code(&self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::It => "it",
            Lang::En => "en",
        }
    }

    /// The locale for dates and numbers.
    pub fn locale(&self) -> &'static str {
        match self {
            Lang::De => "de-CH",
            Lang::Fr => "fr-CH",
            Lang::It => "it-CH",
            Lang::En => "en-GB",
        }
    }

    pub fn parse(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| code.to_ascii_lowercase().starts_with(l.code()))
    }
}

fn load(source: &str) -> HashMap<String, String> {
    serde_json::from_str(source).expect("translation file is a flat JSON object of strings")
}

pub static DE: LazyLock<HashMap<String, String>> = LazyLock::new(|| load(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/de.json"))));
pub static FR: LazyLock<HashMap<String, String>> = LazyLock::new(|| load(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/fr.json"))));
pub static IT: LazyLock<HashMap<String, String>> = LazyLock::new(|| load(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/it.json"))));
pub static EN: LazyLock<HashMap<String, String>> = LazyLock::new(|| load(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/en.json"))));

pub fn table(lang: Lang) -> &'static HashMap<String, String> {
    match lang {
        Lang::De => &DE,
        Lang::Fr => &FR,
        Lang::It => &IT,
        Lang::En => &EN,
    }
}

/// The text of a key; a missing key shows as `⟦key⟧`, which the tests never let through.
pub fn text(lang: Lang, key: &str) -> String {
    table(lang).get(key).cloned().unwrap_or_else(|| format!("⟦{key}⟧"))
}

/// The text of a key with its `{name}` placeholders replaced.
pub fn format(lang: Lang, key: &str, args: &[(&str, String)]) -> String {
    args.iter().fold(text(lang, key), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
}

/// A number as the locale of the language writes it: the thousands separator is ’ in de-CH and
/// it-CH, a narrow no-break space in fr-CH and a comma in English; the decimal mark is a comma in
/// fr-CH and a point elsewhere. A negative number carries the minus sign −.
pub fn number(lang: Lang, value: f64, decimals: usize) -> String {
    let text = format!("{:.*}", decimals, value.abs());
    let (whole, fraction) = text.split_once('.').map_or((text.as_str(), None), |(w, f)| (w, Some(f)));
    let separator = match lang {
        Lang::De | Lang::It => '’',
        Lang::Fr => '\u{202f}',
        Lang::En => ',',
    };
    let decimal = if lang == Lang::Fr { ',' } else { '.' };
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(separator);
        }
        grouped.push(c);
    }
    let sign = if value < 0.0 && value.abs() >= 0.5 * 10f64.powi(-(decimals as i32)) { "−" } else { "" };
    match fraction {
        Some(f) => format!("{sign}{grouped}{decimal}{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// A value of an operating setting as the change log shows it: a text as it is, a number in the
/// locale, yes or no, and «unbekannt» for nothing.
pub fn plain_value(lang: Lang, value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => text(lang, if *b { "value.true" } else { "value.false" }),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 => number(lang, f, 0),
            Some(f) => number(lang, (f * 100.0).round() / 100.0, if (f * 10.0).fract() == 0.0 { 1 } else { 2 }),
            None => n.to_string(),
        },
        Value::Null => text(lang, "changes.unknown_old"),
        Value::Array(items) => items.iter().map(|v| plain_value(lang, v)).collect::<Vec<_>>().join(", "),
        Value::Object(map) => map.iter().map(|(k, v)| format!("{k}: {}", plain_value(lang, v))).collect::<Vec<_>>().join(", "),
    }
}

/// The `{name}` placeholders of a text, sorted.
pub fn placeholders(text: &str) -> Vec<String> {
    let mut names: Vec<String> = text.split('{').skip(1).filter_map(|part| part.split_once('}').map(|(name, _)| name.to_owned())).collect();
    names.sort();
    names
}

/// The pages a help text may lead to with `[[page:<name>]]`; the interface maps each to its route.
pub const HELP_PAGES: [&str; 6] = ["overview", "control", "changes", "errors", "system", "settings"];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The `[[kind:value]]` tokens of a text, as ui-kit reads them.
    fn tokens(text: &str) -> Vec<&str> {
        text.split("[[").skip(1).filter_map(|rest| rest.split_once("]]").map(|(token, _)| token)).collect()
    }

    #[test]
    fn every_token_of_a_text_leads_to_a_page_of_the_interface() {
        assert_eq!(tokens("See [[page:errors]] and [[page:system]]."), vec!["page:errors", "page:system"]);
        for lang in Lang::ALL {
            for (key, value) in table(lang) {
                assert_eq!(value.matches("[[").count(), tokens(value).len(), "{lang:?} {key}: a token without its end");
                for token in tokens(value) {
                    let page = token.strip_prefix("page:");
                    assert!(page.is_some_and(|p| HELP_PAGES.contains(&p)), "{lang:?} {key}: [[{token}]] leads to no page");
                }
            }
        }
    }

    #[test]
    fn every_language_has_the_same_keys_no_empty_text_and_the_same_placeholders() {
        let de: BTreeSet<&String> = DE.keys().collect();
        for lang in Lang::ALL {
            let keys: BTreeSet<&String> = table(lang).keys().collect();
            assert_eq!(de.difference(&keys).collect::<Vec<_>>(), Vec::<&&String>::new(), "missing in {lang:?}");
            assert_eq!(keys.difference(&de).collect::<Vec<_>>(), Vec::<&&String>::new(), "only in {lang:?}");
            for (key, value) in table(lang) {
                assert!(!value.trim().is_empty(), "{lang:?} {key} is empty");
                assert!(!value.contains('ß'), "{lang:?} {key}: {value}");
                assert_eq!(placeholders(&DE[key]), placeholders(value), "{lang:?} {key}");
            }
        }
    }

    #[test]
    fn interface_texts_differ_between_languages() {
        // proper names, units and identifiers may be equal in two languages; interface texts may not
        let allowed = [
            "app.title",
            "nav.system",
            "system.title",
            "reading.ph",
            "overview.maximum",
            "overview.minimum",
            "unit.temperature",
            "unit.orp",
            "unit.chlorine",
            "operating.variable_is",
            "field.node_uuid",
            "field.version",
            "ui.nav.menu",
            "ui.level.standard",
            "ui.level.expert",
            "ui.status.short",
            "value.false",
            "point.ph",
            "source.modbus",
            "source.cloud",
            "mode.smart",
            "mode.intelligent",
        ];
        for (i, a) in Lang::ALL.iter().enumerate() {
            for b in &Lang::ALL[i + 1..] {
                let same: Vec<&String> = table(*a)
                    .iter()
                    .filter(|(key, value)| table(*b)[*key] == **value && value.chars().any(char::is_alphabetic))
                    .map(|(key, _)| key)
                    .filter(|key| !allowed.contains(&key.as_str()))
                    .collect();
                assert!(same.is_empty(), "same text in {a:?} and {b:?}: {same:?}");
            }
        }
    }

    #[test]
    fn numbers_and_formats() {
        assert_eq!(number(Lang::De, 1254.5, 1), "1’254.5");
        assert_eq!(number(Lang::Fr, -0.25, 2), "−0,25");
        assert_eq!(number(Lang::En, 1254.0, 0), "1,254");
        assert_eq!(number(Lang::De, -0.001, 2), "0.00");
        assert_eq!(placeholders("a {x} b {y}"), vec!["x", "y"]);
        assert_eq!(Lang::parse("de-CH"), Some(Lang::De));
        assert_eq!(Lang::parse("it-CH"), Some(Lang::It));
        assert_eq!(Lang::parse("nl"), None);
        assert_eq!(text(Lang::De, "no.such.key"), "⟦no.such.key⟧");
        assert_eq!(plain_value(Lang::De, &serde_json::json!("60s")), "60s");
    }
}
