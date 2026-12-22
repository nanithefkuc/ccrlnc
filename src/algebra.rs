//! Finite-field arithmetic and deterministic coding coefficients.

use core::fmt;
use core::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use fgf::binary::{AES, Polynomial};
use fgf::{Elem, FiniteField};

mod cauchy;

pub use cauchy::CauchyAllocator;

/// Internal AES/Rijndael GF(256) field (`x^8 + x^4 + x^3 + x + 1`, `0x11B`).
pub(crate) type Gf8 = FiniteField<2, 8, Polynomial<AES>>;

// Verify at compile time that the reduction polynomial and generator match
// CCRLNC's frozen GF(256) wire convention (`0x11B`, generator `0x03`).
const _: () = {
    assert!(
        Elem::<Gf8>::from_raw(0x02)
            .mul(Elem::<Gf8>::from_raw(0x80))
            .to_raw()
            == 0x1b
    );
    assert!(
        Elem::<Gf8>::from_raw(0x53)
            .mul(Elem::<Gf8>::from_raw(0xca))
            .to_raw()
            == 0x01
    );
    assert!(Elem::<Gf8>::from_raw(0x02).inv().to_raw() == 0x8d);
    assert!(Elem::<Gf8>::GENERATOR.to_raw() == 0x03);
};

/// Opaque element of GF(256) under the AES/Rijndael polynomial (`0x11B`).
///
/// Multiplication and division follow the standard polynomial basis modulo
/// `x^8 + x^4 + x^3 + x + 1`, with additive identity `0x00`, multiplicative
/// identity `0x01`, and total inverse convention `inv(0) == 0` and `x / 0 == 0`.
/// Arithmetic is variable-time and unsuitable for secret data.
#[derive(Clone, Copy, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct Gf256(Elem<Gf8>);

impl Gf256 {
    /// Additive identity (`0x00`).
    pub const ZERO: Self = Self(Elem::<Gf8>::ZERO);

    /// Multiplicative identity (`0x01`).
    pub const ONE: Self = Self(Elem::<Gf8>::ONE);

    /// Wrap a raw byte as a GF(256) polynomial-basis element.
    #[inline]
    #[must_use]
    pub const fn from_raw(raw: u8) -> Self {
        Self(Elem::<Gf8>::from_raw(raw))
    }

    /// Return the raw byte encoding of this element.
    #[inline]
    #[must_use]
    pub const fn to_raw(self) -> u8 {
        self.0.to_raw()
    }

    /// Return whether this element is zero.
    #[inline]
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0.is_zero()
    }

    /// Return whether this element is one.
    #[inline]
    #[must_use]
    pub const fn is_one(self) -> bool {
        self.0.is_one()
    }

    /// Field addition (bitwise XOR in characteristic two).
    #[inline]
    #[must_use]
    pub const fn add(self, rhs: Self) -> Self {
        Self(self.0.add(rhs.0))
    }

    /// Field subtraction (identical to addition in characteristic two).
    #[inline]
    #[must_use]
    pub const fn sub(self, rhs: Self) -> Self {
        Self(self.0.sub(rhs.0))
    }

    /// Additive inverse (identity in characteristic two).
    #[inline]
    #[must_use]
    pub const fn neg(self) -> Self {
        Self(self.0.neg())
    }

    /// Field multiplication modulo `0x11B`.
    #[inline]
    #[must_use]
    pub const fn mul(self, rhs: Self) -> Self {
        Self(self.0.mul(rhs.0))
    }

    /// Total multiplicative inverse (`inv(0) == 0`).
    #[inline]
    #[must_use]
    pub const fn inv(self) -> Self {
        Self(self.0.inv())
    }

    /// Total field division (`x / 0 == 0`).
    #[inline]
    #[must_use]
    pub const fn div(self, rhs: Self) -> Self {
        Self(self.0.div(rhs.0))
    }

    /// Unwrap the internal `fgf` element for crate-private bulk operations.
    #[inline]
    pub(crate) const fn inner(self) -> Elem<Gf8> {
        self.0
    }
}

impl fmt::Debug for Gf256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Gf256(0x{:02x})", self.to_raw())
    }
}

impl fmt::Display for Gf256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:02x}", self.to_raw())
    }
}

impl From<u8> for Gf256 {
    #[inline]
    fn from(raw: u8) -> Self {
        Self::from_raw(raw)
    }
}

impl From<Gf256> for u8 {
    #[inline]
    fn from(value: Gf256) -> Self {
        value.to_raw()
    }
}

impl Add for Gf256 {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::add(self, rhs)
    }
}

impl Sub for Gf256 {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::sub(self, rhs)
    }
}

impl Mul for Gf256 {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self::mul(self, rhs)
    }
}

impl Div for Gf256 {
    type Output = Self;

    #[inline]
    fn div(self, rhs: Self) -> Self {
        Self::div(self, rhs)
    }
}

impl Neg for Gf256 {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        Self::neg(self)
    }
}

impl AddAssign for Gf256 {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        *self = Self::add(*self, rhs);
    }
}

impl SubAssign for Gf256 {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        *self = Self::sub(*self, rhs);
    }
}

impl MulAssign for Gf256 {
    #[inline]
    fn mul_assign(&mut self, rhs: Self) {
        *self = Self::mul(*self, rhs);
    }
}

impl DivAssign for Gf256 {
    #[inline]
    fn div_assign(&mut self, rhs: Self) {
        *self = Self::div(*self, rhs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn wrapper_traits_and_arithmetic_hold() {
        let mut a = Gf256::from(0x53u8);
        let b = Gf256::from(0xcau8);
        assert_eq!(a * b, Gf256::ONE);
        assert_eq!(a / b, a * b.inv());
        assert_eq!(a + b, a - b);
        assert_eq!(-a, a);
        assert_eq!(u8::from(Gf256::ONE), 1);
        assert!(Gf256::ZERO.is_zero());
        assert!(Gf256::ONE.is_one());
        assert_eq!(Gf256::ZERO.inv(), Gf256::ZERO);
        assert_eq!(a / Gf256::ZERO, Gf256::ZERO);
        assert_eq!(format!("{a:?}"), "Gf256(0x53)");
        assert_eq!(format!("{a}"), "0x53");
        a += b;
        a -= b;
        a *= b;
        assert_eq!(a, Gf256::ONE);
        a /= b;
        assert_eq!(a, Gf256::from_raw(0x53));
    }
}
