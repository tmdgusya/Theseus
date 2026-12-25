//! A Goal's `theseus.measures` and `theseus.due` (ontology/meta-model.md §1). People write them
//! by hand, so nothing written here is an error: what is not a measure is kept as its text.

use serde_yaml_ng::Value;

/// One measure of a Goal.
#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    /// `{name, current, target, unit}`: where it stands against where it should be.
    Gauge {
        name: String,
        current: f64,
        target: f64,
        unit: Option<String>,
    },
    /// Anything else, as written.
    Text(String),
}

impl Measure {
    /// How far along it is, 0 to 1; `None` when there is no such share (text, or a target that
    /// is not above zero).
    pub fn share(&self) -> Option<f64> {
        match self {
            Self::Gauge {
                current, target, ..
            } if *target > 0.0 => Some((current / target).clamp(0.0, 1.0)),
            _ => None,
        }
    }

    fn read(value: &Value) -> Self {
        let gauge = || {
            Some(Self::Gauge {
                name: text(value.get("name")?).filter(|n| !n.is_empty())?,
                current: number(value.get("current")?)?,
                target: number(value.get("target")?)?,
                unit: value.get("unit").and_then(text).filter(|u| !u.is_empty()),
            })
        };
        gauge().unwrap_or_else(|| Self::Text(text(value).unwrap_or_default()))
    }
}

/// `theseus.measures`: a list, or a single one written without the list.
pub(crate) fn measures(value: &Value) -> Vec<Measure> {
    match value {
        Value::Null => Vec::new(),
        Value::Sequence(all) => all
            .iter()
            .filter(|v| !v.is_null())
            .map(Measure::read)
            .collect(),
        one => vec![Measure::read(one)],
    }
}

/// A number, also one written as text or with thousands separators.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace([',', '_'], "").parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

/// `value` on one line, the way it was most likely written; `None` for nothing.
pub(crate) fn text(value: &Value) -> Option<String> {
    let join = |parts: Vec<String>| parts.join(", ");
    Some(match value {
        Value::Null => return None,
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        Value::Sequence(all) => join(all.iter().filter_map(text).collect()),
        Value::Mapping(map) => join(
            map.iter()
                .map(|(k, v)| {
                    let (k, v) = (text(k), text(v));
                    format!("{}: {}", k.unwrap_or_default(), v.unwrap_or_default())
                })
                .collect(),
        ),
        Value::Tagged(t) => return text(&t.value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(yaml: &str) -> Vec<Measure> {
        measures(&serde_yaml_ng::from_str(yaml).unwrap())
    }

    #[test]
    fn a_measure_is_a_name_and_two_numbers() {
        let read = read(
            "- {name: paying_customers, current: 3, target: 10}\n\
             - {name: revenue, current: \"12,000\", target: 5e4, unit: USD}\n\
             - {name: churn, current: 4, target: 0}\n",
        );
        assert_eq!(read[0].share(), Some(0.3));
        assert_eq!(
            read[1],
            Measure::Gauge {
                name: "revenue".into(),
                current: 12_000.0,
                target: 50_000.0,
                unit: Some("USD".into()),
            }
        );
        assert_eq!(read[2].share(), None);
    }

    #[test]
    fn what_is_not_a_measure_stays_as_text() {
        let text = |s: &str| Measure::Text(s.into());
        assert_eq!(
            read(
                "- about ten happy teams\n- {name: nps, current: good, target: 50}\n-\n- 7\n- {current: 1, target: .nan}\n"
            ),
            [
                text("about ten happy teams"),
                text("name: nps, current: good, target: 50"),
                text("7"),
                text("current: 1, target: .nan"),
            ]
        );
        assert_eq!(read("just words"), [text("just words")]);
        assert_eq!(read("{name: a, current: 1, target: 2}").len(), 1);
        assert_eq!(read("~"), []);
    }
}
