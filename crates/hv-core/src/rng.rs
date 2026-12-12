//! The portable counter-based random streams of spec §4 — a port of `hvsim.rng`.
//!
//! A draw is a pure function of `(world_seed, stream, n)`:
//!
//! ```text
//! draw n     : u64 = first 8 bytes, big-endian, of SHA-256("{world_seed}|{stream}|{n}")
//! uniform    : f64 = (draw >> 11) * 2^-53                       -- [0, 1)
//! normal     : Box-Muller on uniforms n, n+1 (consumes 2)       -- cos branch only
//! exponential: -ln(1 - uniform)
//! ```
//!
//! `world_seed` and `n` are formatted as decimal integers. The pinned vectors of
//! the Python engine's `tests/test_rng.py` (tag `python-engine-final`) are
//! reproduced bit for bit by this module's tests.
//!
//! `normal`, `exponential` and `poisson` call `ln`, `cos`, `sqrt` and `exp`. On a
//! native target those are the platform libm, the same one CPython uses, so the
//! vectors match exactly; on `wasm32` Rust supplies its own libm, which may differ
//! in the last bit. The raw `draw` and `uniform` are integer-exact everywhere.

use sha2::{Digest, Sha256};

/// `"HONR"` as a big-endian integer — the default world seed.
pub const WORLD_SEED: u64 = 0x484F_4E52;

const TWO_POW_MINUS_53: f64 = 1.0 / 9_007_199_254_740_992.0;

/// The `n`-th raw u64 of `stream`.
pub fn draw(world_seed: u64, stream: &str, n: u64) -> u64 {
    let mut h = Sha256::new();
    h.update(world_seed.to_string().as_bytes());
    h.update(b"|");
    h.update(stream.as_bytes());
    h.update(b"|");
    h.update(n.to_string().as_bytes());
    let digest = h.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first)
}

/// Uniform in `[0, 1)` from draw `n`: the top 53 bits scaled by `2^-53`.
pub fn uniform_at(world_seed: u64, stream: &str, n: u64) -> f64 {
    (draw(world_seed, stream, n) >> 11) as f64 * TWO_POW_MINUS_53
}

/// One named stream and its counter. Each draw increments `n`; the counter is the
/// only state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub name: String,
    pub world_seed: u64,
    pub n: u64,
}

impl Stream {
    pub fn new(name: impl Into<String>) -> Self {
        Self::at(name, WORLD_SEED, 0)
    }

    pub fn at(name: impl Into<String>, world_seed: u64, n: u64) -> Self {
        Self {
            name: name.into(),
            world_seed,
            n,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let v = draw(self.world_seed, &self.name, self.n);
        self.n += 1;
        v
    }

    /// Uniform in `[0, 1)`; consumes one draw.
    pub fn uniform(&mut self) -> f64 {
        let v = uniform_at(self.world_seed, &self.name, self.n);
        self.n += 1;
        v
    }

    /// Standard Box-Muller, cos branch only; consumes two draws. `u1` is mapped to
    /// `1 - u1` so the log argument is in `(0, 1]`.
    pub fn normal(&mut self, mu: f64, sigma: f64) -> f64 {
        let u1 = self.uniform();
        let u2 = self.uniform();
        let z = (-2.0 * (1.0 - u1).ln()).sqrt() * (2.0 * core::f64::consts::PI * u2).cos();
        mu + sigma * z
    }

    /// Exponential with rate 1: `-ln(1 - uniform)`; consumes one draw.
    pub fn exponential(&mut self) -> f64 {
        -(1.0 - self.uniform()).ln()
    }

    /// Knuth's multiplicative Poisson draw (small means); consumes `k + 1` draws.
    pub fn poisson(&mut self, mean: f64) -> u64 {
        if mean <= 0.0 {
            return 0;
        }
        let target = (-mean).exp();
        let mut k = 0;
        let mut p = 1.0;
        loop {
            p *= self.uniform();
            if p <= target {
                return k;
            }
            k += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    //! The pinned vectors of the Python `tests/test_rng.py` (spec §4's cross-language
    //! contract). Change them only together with the spec.
    use super::*;

    #[test]
    fn world_seed_is_honr() {
        assert_eq!(WORLD_SEED, 1_213_156_946);
        assert_eq!(WORLD_SEED, u32::from_be_bytes(*b"HONR") as u64);
    }

    #[test]
    fn draw_vectors() {
        assert_eq!(
            draw(WORLD_SEED, "junction:manticore-junction", 0),
            8_097_975_921_795_906_543
        );
        assert_eq!(draw(WORLD_SEED, "ship:1.2.3", 7), 5_520_978_396_038_166_732);
    }

    #[test]
    fn uniform_is_top_53_bits() {
        let d = draw(WORLD_SEED, "junction:manticore-junction", 0);
        assert_eq!(
            uniform_at(WORLD_SEED, "junction:manticore-junction", 0),
            (d >> 11) as f64 / 2f64.powi(53)
        );
    }

    #[test]
    fn stream_sequence_vectors() {
        let mut s = Stream::new("junction:manticore-junction");
        assert_eq!(s.uniform(), 0.4389921543573213);
        assert_eq!(s.normal(0.0, 1.0), -0.5700137674703339);
        assert_eq!(s.exponential(), 0.013905246027878142);
        assert_eq!(s.n, 4);
    }

    #[test]
    fn poisson_vector_and_consumption() {
        let mut s = Stream::new("ship:1.2.3");
        assert_eq!(s.poisson(3.0), 2);
        assert_eq!(s.n, 3);
    }

    #[test]
    fn counter_based_streams_are_independent() {
        let mut a = Stream::new("junction:x");
        a.uniform();
        a.uniform();
        let mut b = Stream::at("junction:x", WORLD_SEED, 2);
        assert_eq!(a.uniform(), b.uniform());
        assert_ne!(
            Stream::new("junction:y").uniform(),
            Stream::new("junction:x").uniform()
        );
    }

    #[test]
    fn normal_moments_are_sane() {
        let mut s = Stream::new("test:moments");
        let xs: Vec<f64> = (0..4000).map(|_| s.normal(0.0, 1.0)).collect();
        let mean = xs.iter().sum::<f64>() / xs.len() as f64;
        let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / xs.len() as f64;
        assert!(mean.abs() < 0.06);
        assert!((var.sqrt() - 1.0).abs() < 0.05);
    }
}
