//! The filed documents — the planner -> engine seam, unchanged from Python.
//!
//! Two schemas, both JSON, both addressed by transponder:
//!
//! - `hvsim.filed-route/v1` — a one-shot route ([`FiledRoute`]);
//! - `hvsim.repeating-route/v1` — a round trip a ship lives on ([`RepeatingDoc`]).
//!
//! Parsing is as lenient as the Python engine's `from_filed` (a missing
//! `layover_s` is zero, a missing `to_body` is none, a missing `max_s` is `min_s`)
//! and as strict about what makes a document meaningless (an unknown schema, a
//! repeating route that does not return to its origin).
//!
//! That leniency is why this is a hand-written reader over [`Value`] and not a
//! `#[derive(Deserialize)]`: the schemas are `v1` formats with documents already
//! in the log, and a stricter reader is a format decision (review 2026-12-11, K3).
//! The parsed types are what the engine holds; only a command's document, which
//! the log keeps verbatim, stays JSON.

use hv_core::time::{SimDuration, SimTime};
use serde_json::{Value, json};

use crate::compile::{Mode, RouteLeg};
use crate::iso::{self, IsoError};

pub const FILED_ROUTE_SCHEMA: &str = "hvsim.filed-route/v1";
pub const REPEATING_ROUTE_SCHEMA: &str = "hvsim.repeating-route/v1";

/// Why a document was refused.
///
/// The messages are part of the log: a policy filing the artifact no longer
/// supports is logged with its reason, and a restart re-derives it.
#[derive(Clone, Debug, PartialEq)]
pub enum DocError {
    /// Not the schema this parser reads. `schema` is its short name.
    UnexpectedSchema {
        schema: &'static str,
        found: Option<Value>,
    },
    /// A required string field is absent (or not a string).
    MissingString(String),
    /// A required object or array is absent.
    Missing(&'static str),
    UnknownMode(String),
    Time(IsoError),
    NoLegs,
    NotARoundTrip,
    NoCycles,
    /// A rule lacks a required field.
    RuleNeeds(&'static str),
}

impl core::fmt::Display for DocError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("bad filed document: ")?;
        match self {
            Self::UnexpectedSchema { schema, found } => {
                write!(f, "unexpected {schema} schema: {:?}", found.as_ref())
            }
            Self::MissingString(key) => write!(f, "missing string {key:?}"),
            Self::Missing(key) => write!(f, "missing {key:?}"),
            Self::UnknownMode(mode) => write!(f, "unknown leg mode: {mode:?}"),
            Self::Time(e) => write!(f, "{e}"),
            Self::NoLegs => f.write_str("a repeating route needs at least one leg"),
            Self::NotARoundTrip => {
                f.write_str("a repeating route's last leg must return to its origin")
            }
            Self::NoCycles => f.write_str("a repeating route must run at least one cycle"),
            Self::RuleNeeds(key) => write!(f, "rule needs {key:?}"),
        }
    }
}

impl std::error::Error for DocError {}

impl From<IsoError> for DocError {
    fn from(e: IsoError) -> Self {
        Self::Time(e)
    }
}

fn schema_is(doc: &Value, want: &str, short: &'static str) -> Result<(), DocError> {
    let found = doc.get("schema");
    if found.and_then(Value::as_str) == Some(want) {
        Ok(())
    } else {
        Err(DocError::UnexpectedSchema {
            schema: short,
            found: found.cloned(),
        })
    }
}

fn str_at<'a>(v: &'a Value, key: &str) -> Result<&'a str, DocError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| DocError::MissingString(key.into()))
}

/// Python's `x or 0.0` for an optional number: absent, null or zero all read 0.
fn f64_or_zero(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

fn origin(doc: &Value) -> Result<(String, String), DocError> {
    let o = doc.get("origin").ok_or(DocError::Missing("origin"))?;
    Ok((str_at(o, "system")?.into(), str_at(o, "body")?.into()))
}

fn leg(v: &Value, layover: SimDuration) -> Result<RouteLeg, DocError> {
    Ok(RouteLeg {
        mode: Mode::parse(str_at(v, "mode")?)?,
        to_system: str_at(v, "to_system")?.into(),
        to_body: v.get("to_body").and_then(Value::as_str).map(String::from),
        layover,
    })
}

/// A one-shot filed route.
#[derive(Clone, Debug, PartialEq)]
pub struct FiledRoute {
    pub ship: String,
    pub origin_system: String,
    pub origin_body: String,
    pub depart_at: SimTime,
    pub legs: Vec<RouteLeg>,
}

impl FiledRoute {
    pub fn from_json(doc: &Value) -> Result<Self, DocError> {
        schema_is(doc, FILED_ROUTE_SCHEMA, "filed-route")?;
        let (origin_system, origin_body) = origin(doc)?;
        let legs = doc
            .get("legs")
            .and_then(Value::as_array)
            .ok_or(DocError::Missing("legs"))?
            .iter()
            .map(|l| {
                leg(
                    l,
                    SimDuration::from_secs_f64(f64_or_zero(l.get("layover_s"))),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            ship: str_at(doc, "ship")?.into(),
            origin_system,
            origin_body,
            depart_at: iso::parse(str_at(doc, "depart_at")?)?,
            legs,
        })
    }

    /// The document, in Python's `to_filed` shape.
    pub fn to_json(&self) -> Value {
        json!({
            "schema": FILED_ROUTE_SCHEMA,
            "ship": self.ship,
            "origin": {"system": self.origin_system, "body": self.origin_body},
            "depart_at": iso::format(self.depart_at),
            "legs": self.legs.iter().map(|l| json!({
                "mode": l.mode.as_str(),
                "to_system": l.to_system,
                "to_body": l.to_body,
                "layover_s": l.layover.as_secs_f64(),
            })).collect::<Vec<_>>(),
        })
    }
}

/// In a snapshot a document is the JSON it was filed as, read back by the same
/// parser a filing goes through.
macro_rules! document_serde {
    ($ty:ty) => {
        impl serde::Serialize for $ty {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                self.to_json().serialize(s)
            }
        }

        impl<'de> serde::Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let doc = <Value as serde::Deserialize>::deserialize(d)?;
                Self::from_json(&doc).map_err(serde::de::Error::custom)
            }
        }
    };
}

document_serde!(FiledRoute);
document_serde!(RepeatingDoc);

/// A stop's layover as a range; `min_s == max_s` is fixed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoverSpec {
    pub min_s: f64,
    pub max_s: f64,
}

/// Override one stop's layover on every `every`-th cycle (1-based).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CycleRule {
    pub every: i64,
    pub stop: usize,
    pub layover_s: f64,
}

/// A repeating route: one cycle's legs plus the rules for repeating them.
#[derive(Clone, Debug, PartialEq)]
pub struct RepeatingDoc {
    pub ship: String,
    pub origin_system: String,
    pub origin_body: String,
    pub start_at: SimTime,
    /// One cycle; must return to the origin. Layovers come from `layovers`/`rules`.
    pub legs: Vec<RouteLeg>,
    pub layovers: Vec<LayoverSpec>,
    pub seed: i64,
    /// `None` = forever.
    pub cycles: Option<u64>,
    pub rules: Vec<CycleRule>,
}

impl RepeatingDoc {
    pub fn from_json(doc: &Value) -> Result<Self, DocError> {
        schema_is(doc, REPEATING_ROUTE_SCHEMA, "repeating-route")?;
        let (origin_system, origin_body) = origin(doc)?;
        let empty = json!({});
        let rep = doc.get("repeat").filter(|v| !v.is_null()).unwrap_or(&empty);
        let legs = doc
            .get("legs")
            .and_then(Value::as_array)
            .ok_or(DocError::Missing("legs"))?
            .iter()
            .map(|l| leg(l, SimDuration::ZERO))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(last) = legs.last() else {
            return Err(DocError::NoLegs);
        };
        if last.to_system != origin_system || last.to_body.as_deref() != Some(origin_body.as_str())
        {
            return Err(DocError::NotARoundTrip);
        }
        let layovers = rep
            .get("layovers")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|s| {
                        let min_s = f64_or_zero(s.get("min_s"));
                        // Python: float(max_s or min_s or 0.0)
                        let max_s = s
                            .get("max_s")
                            .and_then(Value::as_f64)
                            .filter(|v| *v != 0.0)
                            .unwrap_or(min_s);
                        LayoverSpec { min_s, max_s }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cycles = match rep.get("cycles") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_i64() {
                Some(n) if n >= 1 => Some(n as u64),
                _ => return Err(DocError::NoCycles),
            },
        };
        let rules = rep
            .get("rules")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|r| {
                        Ok(CycleRule {
                            every: r
                                .get("every")
                                .and_then(Value::as_i64)
                                .ok_or(DocError::RuleNeeds("every"))?,
                            stop: r
                                .get("stop")
                                .and_then(Value::as_u64)
                                .ok_or(DocError::RuleNeeds("stop"))?
                                as usize,
                            layover_s: f64_or_zero(r.get("layover_s")),
                        })
                    })
                    .collect::<Result<Vec<_>, DocError>>()
            })
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            ship: str_at(doc, "ship")?.into(),
            origin_system,
            origin_body,
            start_at: iso::parse(str_at(doc, "start_at")?)?,
            legs,
            layovers,
            seed: rep.get("seed").and_then(Value::as_i64).unwrap_or(0),
            cycles,
            rules,
        })
    }
}

impl RepeatingDoc {
    /// The document in its canonical form: every optional field written out.
    /// [`RepeatingDoc::from_json`] reads it back to the same route.
    pub fn to_json(&self) -> Value {
        json!({
            "schema": REPEATING_ROUTE_SCHEMA,
            "ship": self.ship,
            "origin": {"system": self.origin_system, "body": self.origin_body},
            "start_at": iso::format(self.start_at),
            "legs": self.legs.iter().map(|l| json!({
                "mode": l.mode.as_str(),
                "to_system": l.to_system,
                "to_body": l.to_body,
            })).collect::<Vec<_>>(),
            "repeat": {
                "layovers": self.layovers.iter().map(|l| json!({
                    "min_s": l.min_s,
                    "max_s": l.max_s,
                })).collect::<Vec<_>>(),
                "cycles": self.cycles,
                "seed": self.seed,
                "rules": self.rules.iter().map(|r| json!({
                    "every": r.every,
                    "stop": r.stop,
                    "layover_s": r.layover_s,
                })).collect::<Vec<_>>(),
            },
        })
    }
}

/// Either schema.
#[derive(Clone, Debug, PartialEq)]
pub enum FiledDoc {
    OneShot(FiledRoute),
    Repeating(RepeatingDoc),
}

impl FiledDoc {
    pub fn from_json(doc: &Value) -> Result<Self, DocError> {
        match doc.get("schema").and_then(Value::as_str) {
            Some(REPEATING_ROUTE_SCHEMA) => RepeatingDoc::from_json(doc).map(Self::Repeating),
            _ => FiledRoute::from_json(doc).map(Self::OneShot),
        }
    }

    pub fn ship(&self) -> &str {
        match self {
            Self::OneShot(r) => &r.ship,
            Self::Repeating(r) => &r.ship,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repeating() -> Value {
        json!({
            "schema": REPEATING_ROUTE_SCHEMA,
            "ship": "1.1.1",
            "note": "an unknown key is ignored",
            "origin": {"system": "sol", "body": "earth"},
            "start_at": "2026-12-01T00:00:00+00:00",
            "legs": [
                {"mode": "nspace", "to_system": "sol", "to_body": "mars"},
                {"mode": "nspace", "to_system": "sol", "to_body": "earth"},
            ],
            "repeat": {
                "layovers": [{"min_s": 600, "max_s": 7200.0}, {"min_s": 600.0}],
                "seed": 3,
                "cycles": 4,
                "rules": [{"every": 2, "stop": 1, "layover_s": 5400.0}],
            },
        })
    }

    /// A snapshot stores a document as its canonical JSON; reading that back
    /// gives the same route, and writing it again the same JSON.
    #[test]
    fn documents_round_trip_through_their_canonical_json() {
        let rep = RepeatingDoc::from_json(&repeating()).unwrap();
        let canonical = rep.to_json();
        assert_eq!(RepeatingDoc::from_json(&canonical).unwrap(), rep);
        assert_eq!(
            serde_json::to_value(
                serde_json::from_value::<RepeatingDoc>(canonical.clone()).unwrap()
            )
            .unwrap(),
            canonical
        );

        let one = crate::repeat::cycle_route(&rep, 0, rep.start_at);
        let stored = serde_json::to_value(&one).unwrap();
        assert_eq!(stored, one.to_json());
        assert_eq!(serde_json::from_value::<FiledRoute>(stored).unwrap(), one);
    }

    /// The refusal messages are logged (a rejected policy filing), so a restart
    /// must re-derive them letter for letter.
    #[test]
    fn refusal_messages_are_stable() {
        let msg = |doc: Value| FiledDoc::from_json(&doc).unwrap_err().to_string();
        assert_eq!(
            msg(json!({})),
            "bad filed document: unexpected filed-route schema: None"
        );
        assert_eq!(
            msg(json!({"schema": "x"})),
            "bad filed document: unexpected filed-route schema: Some(String(\"x\"))"
        );
        let mut doc = repeating();
        doc["legs"][0]["mode"] = json!("warp");
        assert_eq!(msg(doc), "bad filed document: unknown leg mode: \"warp\"");
        let mut doc = repeating();
        doc["start_at"] = json!("2026-1x-01T00:00:00");
        assert_eq!(
            msg(doc),
            "bad filed document: not an ISO-8601 instant: \"month \\\"1x\\\"\""
        );
        let mut doc = repeating();
        doc["start_at"] = json!("yesterday");
        assert_eq!(
            msg(doc),
            "bad filed document: not an ISO-8601 instant: \"yesterday\""
        );
        let mut doc = repeating();
        doc["repeat"]["cycles"] = json!(0);
        assert_eq!(
            msg(doc),
            "bad filed document: a repeating route must run at least one cycle"
        );
        let mut doc = repeating();
        doc["repeat"]["rules"] = json!([{"stop": 1}]);
        assert_eq!(msg(doc), "bad filed document: rule needs \"every\"");
        let mut doc = repeating();
        doc.as_object_mut().unwrap().remove("origin");
        assert_eq!(msg(doc), "bad filed document: missing \"origin\"");
        let mut doc = repeating();
        doc.as_object_mut().unwrap().remove("ship");
        assert_eq!(msg(doc), "bad filed document: missing string \"ship\"");
    }
}
