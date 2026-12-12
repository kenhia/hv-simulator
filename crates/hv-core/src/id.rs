//! Identifier newtypes (review 2026-12-11, K6 and K7; Sprint 059).
//!
//! The port carried every identifier as a `String`, so a system id could be passed
//! where a junction id was wanted and nothing noticed. Each kind of id is its own
//! type here, and they do not convert into one another.
//!
//! - [`SystemId`] — a star system (`sol`, `manticore`).
//! - [`BodyId`] — something a ship can be *at* inside a system: a body or a place
//!   riding one, bare (`earth`) or qualified (`sol:earth`) as the artifact and the
//!   filed documents spell it. Which spelling is resolved by the universe
//!   (`qualify_body`), as before.
//! - [`JunctionId`] — a wormhole junction (a bridge is stored as one too).
//! - [`Transponder`] — a ship's dotted `nation.class.hull` identity.
//! - [`BodyRef`] — a system and a body together. Internal only: the documents, the
//!   log, the HTTP contract and the feed keep their flat `*_system` / `*_body`
//!   fields, and a `BodyRef` is built from them where code wants the pair.
//!
//! **What they serialise as.** Exactly the string they hold (a transparent
//! representation), so no log row, snapshot, document or response changes.
//!
//! **What construction refuses: nothing.** An id is a name, and whether a name is
//! valid is answered by looking it up — in the universe for a system, body or
//! junction, in the universe or the world for a transponder. Those lookups run
//! where they ran before and refuse with the same words, which are logged and
//! compared on replay. A syntactic check at construction would refuse nothing the
//! lookup accepts, only earlier and in new words, so there is none. The kept-for-a-
//! reason text is in `sprints/059-identifier-newtypes.md`.
//!
//! **Cheap to copy.** Each holds an `Arc<str>`, so the many places that own an id
//! (segments, compiled routes, event bodies, indexes) share one allocation.
//!
//! There is deliberately no `Deref<Target = str>`: a `&SystemId` does not coerce to
//! `&str`, so a function still taking `&str` for an id shows up at its call sites
//! as an explicit `.as_str()`.

use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

macro_rules! name_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Arc<str>);

        impl $name {
            pub fn new(id: impl Into<Arc<str>>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// The empty id. std's `Arc<str>::default()` shares one static
            /// allocation, so this does not allocate. For records whose names take
            /// no part in the maths (hv-wasm) and the few places the port fills a
            /// missing name with `""`.
            pub fn empty() -> Self {
                Self(Arc::default())
            }
        }

        impl fmt::Debug for $name {
            /// As the string's own `Debug`, so `{:?}` in a logged message is unchanged.
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&*self.0, f)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self(s.into())
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s.into())
            }
        }

        impl From<&String> for $name {
            fn from(s: &String) -> Self {
                Self(s.as_str().into())
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                &*self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                &*self.0 == *other
            }
        }

        #[cfg(feature = "serde")]
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.0)
            }
        }

        #[cfg(feature = "serde")]
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(d)
                    .map(|s| Self(Arc::from(&*s)))
            }
        }
    };
}

name_id! {
    /// A star system's id (`sol`, `manticore`).
    SystemId
}

name_id! {
    /// A body or place inside a system, bare (`earth`) or qualified (`sol:earth`).
    BodyId
}

name_id! {
    /// A wormhole junction's id.
    JunctionId
}

name_id! {
    /// A ship's transponder, `nation.class.hull` (Sprint 017).
    Transponder
}

impl Transponder {
    /// The display transponder `nation.class.hull`.
    pub fn format(nation: i64, ship_class: i64, hull: i64) -> Self {
        Self::from(format!("{nation}.{ship_class}.{hull}"))
    }

    /// The three codes, or `None` when this is not `nation.class.hull`.
    pub fn parts(&self) -> Option<(i64, i64, i64)> {
        let mut parts = self.0.split('.');
        let out = (
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        );
        parts.next().is_none().then_some(out)
    }
}

/// A body in a system: where a ship can be (K7). Never serialised — the stored and
/// wire shapes keep their flat `system` / `body` fields.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyRef {
    pub system: SystemId,
    pub body: BodyId,
}

impl BodyRef {
    pub fn new(system: impl Into<SystemId>, body: impl Into<BodyId>) -> Self {
        Self {
            system: system.into(),
            body: body.into(),
        }
    }
}

impl fmt::Display for BodyRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.system, self.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transponders_round_trip() {
        assert_eq!(Transponder::from("347.5.3").parts(), Some((347, 5, 3)));
        assert_eq!(Transponder::format(347, 5, 3), "347.5.3");
        assert_eq!(Transponder::from("1.2").parts(), None);
        assert_eq!(Transponder::from("1.2.3.4").parts(), None);
        assert_eq!(Transponder::from("a.2.3").parts(), None);
    }

    #[test]
    fn debug_and_display_are_the_strings() {
        let s = SystemId::from("sol");
        assert_eq!(format!("{s:?}"), format!("{:?}", "sol"));
        assert_eq!(s.to_string(), "sol");
    }

    #[test]
    fn orders_as_the_string() {
        let mut ids = vec![
            JunctionId::from("b"),
            JunctionId::from("a"),
            JunctionId::from("ab"),
        ];
        ids.sort();
        assert_eq!(ids, ["a", "ab", "b"]);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serialises_as_the_bare_string() {
        let id = BodyId::from("sol:earth");
        let text = serde_json::to_string(&id).unwrap();
        assert_eq!(text, r#""sol:earth""#);
        assert_eq!(serde_json::from_str::<BodyId>(&text).unwrap(), id);
        // An escaped string (not borrowable) parses too.
        assert_eq!(
            serde_json::from_str::<SystemId>(r#""a\"b""#).unwrap(),
            "a\"b"
        );
    }
}
