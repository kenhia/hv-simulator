//! `Vec3<F>` — a 3-vector tagged with the frame it is expressed in.
//!
//! Two frames exist and they must never be added together by accident:
//!
//! - [`Heliocentric`] — one star system's frame, centred on its barycenter
//!   (metres). Every system has its own; the system id travels beside the vector.
//! - [`Galactic`] — the Sol-origin galactic frame (metres; the artifact stores
//!   light-years).
//!
//! The tag is a zero-sized marker, so `Vec3<Heliocentric>` and `Vec3<Galactic>`
//! are distinct types with identical layout and cost. Arithmetic is defined only
//! within one frame. The component arithmetic is written out in the same order as
//! the Python `Vec3`, so results match it bit for bit. That order now pins the
//! golden file and every logged result: reordering (or `mul_add`, `hypot`) moves
//! last bits, so it is a deliberate, golden-regenerating change — here and in
//! `kepler` and `kinematics` (review 2026-12-11, K5).

use core::fmt;
use core::marker::PhantomData;
use core::ops::{Add, Mul, Neg, Sub};

/// A coordinate frame marker.
pub trait Frame: Copy + Clone + fmt::Debug + PartialEq + Default + 'static {
    /// The frame's wire name (the API contract's `Frame` enum).
    const NAME: &'static str;
}

/// A star system's barycentric frame (metres).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Heliocentric;

/// The Sol-origin galactic frame (metres).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Galactic;

impl Frame for Heliocentric {
    const NAME: &'static str = "heliocentric";
}

impl Frame for Galactic {
    const NAME: &'static str = "galactic";
}

/// A vector in frame `F`: a position (m), velocity (m/s) or acceleration (m/s²).
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Vec3<F: Frame> {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    frame: PhantomData<F>,
}

impl<F: Frame> fmt::Debug for Vec3<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Vec3<{}>({}, {}, {})", F::NAME, self.x, self.y, self.z)
    }
}

impl<F: Frame> Vec3<F> {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self {
            x,
            y,
            z,
            frame: PhantomData,
        }
    }

    pub fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }

    pub const fn from_array([x, y, z]: [f64; 3]) -> Self {
        Self::new(x, y, z)
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// The unit vector, or `None` for the zero vector.
    pub fn unit(self) -> Option<Self> {
        let n = self.norm();
        if n == 0.0 {
            None
        } else {
            Some(Self::new(self.x / n, self.y / n, self.z / n))
        }
    }

    /// Reinterpret in another frame. The one deliberate escape hatch: use it only
    /// where a translation between frames is genuinely the identity (none today).
    pub fn reframe<G: Frame>(self) -> Vec3<G> {
        Vec3::new(self.x, self.y, self.z)
    }
}

impl<F: Frame> Add for Vec3<F> {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl<F: Frame> Sub for Vec3<F> {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl<F: Frame> Mul<f64> for Vec3<F> {
    type Output = Self;
    fn mul(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

impl<F: Frame> Neg for Vec3<F> {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

/// On the wire and in snapshots a vector is `[x, y, z]`; its frame is the type's.
#[cfg(feature = "serde")]
impl<F: Frame> serde::Serialize for Vec3<F> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_array().serialize(s)
    }
}

#[cfg(feature = "serde")]
impl<'de, F: Frame> serde::Deserialize<'de> for Vec3<F> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let [x, y, z] = <[f64; 3]>::deserialize(d)?;
        Ok(Self::new(x, y, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_and_unit() {
        let a = Vec3::<Heliocentric>::new(3.0, 4.0, 0.0);
        assert_eq!(a.norm(), 5.0);
        assert_eq!(a.unit().unwrap(), Vec3::new(0.6, 0.8, 0.0));
        assert!(Vec3::<Galactic>::ZERO.unit().is_none());
        assert_eq!((a - a), Vec3::ZERO);
        assert_eq!(a * 2.0 + a, Vec3::new(9.0, 12.0, 0.0));
    }
}
