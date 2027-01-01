//! Randomness from the operating system, for keys, nonces and identifiers.

pub use getrandom::rand_core::Rng;
use getrandom::{rand_core::UnwrapErr, SysRng};

/// A computer that cannot give random numbers cannot make a safe key, so this
/// stops the work at hand instead of going on without them.
pub fn rng() -> UnwrapErr<SysRng> {
    UnwrapErr(SysRng)
}
