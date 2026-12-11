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

use hv_core::time::{SimDuration, SimTime};
use serde_json::{Value, json};

use crate::compile::{Mode, RouteLeg};
use crate::iso;

pub const FILED_ROUTE_SCHEMA: &str = "hvsim.filed-route/v1";
pub const REPEATING_ROUTE_SCHEMA: &str = "hvsim.repeating-route/v1";

/// Why a document was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocError(pub String);

impl core::fmt::Display for DocError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "bad filed document: {}", self.0)
    }
}

impl std::error::Error for DocError {}

fn err<T>(msg: impl Into<String>) -> Result<T, DocError> {
    Err(DocError(msg.into()))
}

fn str_at<'a>(v: &'a Value, key: &str) -> Result<&'a str, DocError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| DocError(format!("missing string {key:?}")))
}

/// Python's `x or 0.0` for an optional number: absent, null or zero all read 0.
fn f64_or_zero(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

fn origin(doc: &Value) -> Result<(String, String), DocError> {
    let o = doc
        .get("origin")
        .ok_or_else(|| DocError("missing \"origin\"".into()))?;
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
        if doc.get("schema").and_then(Value::as_str) != Some(FILED_ROUTE_SCHEMA) {
            return err(format!(
                "unexpected filed-route schema: {:?}",
                doc.get("schema")
            ));
        }
        let (origin_system, origin_body) = origin(doc)?;
        let legs = doc
            .get("legs")
            .and_then(Value::as_array)
            .ok_or_else(|| DocError("missing \"legs\"".into()))?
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
            depart_at: iso::parse(str_at(doc, "depart_at")?)
                .map_err(|e| DocError(e.to_string()))?,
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
        if doc.get("schema").and_then(Value::as_str) != Some(REPEATING_ROUTE_SCHEMA) {
            return err(format!(
                "unexpected repeating-route schema: {:?}",
                doc.get("schema")
            ));
        }
        let (origin_system, origin_body) = origin(doc)?;
        let empty = json!({});
        let rep = doc.get("repeat").filter(|v| !v.is_null()).unwrap_or(&empty);
        let legs = doc
            .get("legs")
            .and_then(Value::as_array)
            .ok_or_else(|| DocError("missing \"legs\"".into()))?
            .iter()
            .map(|l| leg(l, SimDuration::ZERO))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(last) = legs.last() else {
            return err("a repeating route needs at least one leg");
        };
        if last.to_system != origin_system || last.to_body.as_deref() != Some(origin_body.as_str())
        {
            return err("a repeating route's last leg must return to its origin");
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
                _ => return err("a repeating route must run at least one cycle"),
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
                                .ok_or_else(|| DocError("rule needs \"every\"".into()))?,
                            stop: r
                                .get("stop")
                                .and_then(Value::as_u64)
                                .ok_or_else(|| DocError("rule needs \"stop\"".into()))?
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
            start_at: iso::parse(str_at(doc, "start_at")?).map_err(|e| DocError(e.to_string()))?,
            legs,
            layovers,
            seed: rep.get("seed").and_then(Value::as_i64).unwrap_or(0),
            cycles,
            rules,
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
