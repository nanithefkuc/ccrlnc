//! Arithmetic in GF(256) using the AES/Rijndael polynomial `0x11B`.

use core::fmt;

const REDUCTION_LOW: u8 = 0x1b;
const GENERATOR: u8 = 0x03;

/// One field element represented in the polynomial basis.
#[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub struct Gf256(u8);

impl Gf256 {
    /// Additive identity.
    pub const ZERO: Self = Self(0);
    /// Multiplicative identity.
    pub const ONE: Self = Self(1);

    /// Construct a field element from its polynomial-basis byte.
    pub const fn from_byte(value: u8) -> Self {
        Self(value)
    }

    /// Return the polynomial-basis byte.
    pub const fn to_byte(self) -> u8 {
        self.0
    }

    /// Field addition, which is bitwise XOR.
    pub const fn add(self, rhs: Self) -> Self {
        Self(self.0 ^ rhs.0)
    }

    /// Reference shift-and-XOR multiplication.
    pub const fn mul_xtime(self, rhs: Self) -> Self {
        Self(mul_byte_xtime(self.0, rhs.0))
    }

    /// Table-backed field multiplication.
    pub const fn mul(self, rhs: Self) -> Self {
        if self.0 == 0 || rhs.0 == 0 {
            return Self::ZERO;
        }
        let exponent = LOG[self.0 as usize] as usize + LOG[rhs.0 as usize] as usize;
        Self(EXP[exponent])
    }

    /// Return the multiplicative inverse, or `None` for zero.
    pub const fn inverse(self) -> Option<Self> {
        if self.0 == 0 {
            return None;
        }
        Some(Self(INVERSE[self.0 as usize]))
    }

    /// Divide by a nonzero field element.
    pub const fn checked_div(self, rhs: Self) -> Option<Self> {
        match rhs.inverse() {
            Some(inverse) => Some(self.mul(inverse)),
            None => None,
        }
    }
}

impl fmt::Debug for Gf256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Gf256(0x{:02x})", self.0)
    }
}

impl From<u8> for Gf256 {
    fn from(value: u8) -> Self {
        Self::from_byte(value)
    }
}

impl From<Gf256> for u8 {
    fn from(value: Gf256) -> Self {
        value.to_byte()
    }
}

impl core::ops::Add for Gf256 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        self.add(rhs)
    }
}

impl core::ops::Sub for Gf256 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        self.add(rhs)
    }
}

impl core::ops::Mul for Gf256 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        self.mul(rhs)
    }
}

impl core::ops::AddAssign for Gf256 {
    fn add_assign(&mut self, rhs: Self) {
        *self = self.add(rhs);
    }
}

impl core::ops::MulAssign for Gf256 {
    fn mul_assign(&mut self, rhs: Self) {
        *self = self.mul(rhs);
    }
}

const fn mul_byte_xtime(mut lhs: u8, rhs: u8) -> u8 {
    let mut product = 0;
    let mut bit = 0;
    while bit < 8 {
        if rhs & (1 << bit) != 0 {
            product ^= lhs;
        }
        let reduce = lhs & 0x80 != 0;
        lhs <<= 1;
        if reduce {
            lhs ^= REDUCTION_LOW;
        }
        bit += 1;
    }
    product
}

const fn build_exp() -> [u8; 510] {
    let mut table = [0; 510];
    let mut value = 1;
    let mut index = 0;
    while index < 255 {
        table[index] = value;
        table[index + 255] = value;
        value = mul_byte_xtime(value, GENERATOR);
        index += 1;
    }
    table
}

const fn build_log() -> [u8; 256] {
    let mut table = [0; 256];
    let mut index = 0;
    while index < 255 {
        table[EXP[index] as usize] = index as u8;
        index += 1;
    }
    table
}

const EXP: [u8; 510] = build_exp();
const LOG: [u8; 256] = build_log();

const fn build_inverse() -> [u8; 256] {
    let mut table = [0u8; 256];
    let mut value: usize = 1;
    while value < 256 {
        table[value] = EXP[255 - LOG[value] as usize];
        value += 1;
    }
    table
}

const INVERSE: [u8; 256] = build_inverse();

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn lookup_multiplication_matches_reference(a: u8, b: u8) {
            let a = Gf256::from_byte(a);
            let b = Gf256::from_byte(b);
            prop_assert_eq!(a.mul(b), a.mul_xtime(b));
        }

        #[test]
        fn distributive(a: u8, b: u8, c: u8) {
            let a = Gf256::from_byte(a);
            let b = Gf256::from_byte(b);
            let c = Gf256::from_byte(c);
            prop_assert_eq!(a.mul(b.add(c)), a.mul(b).add(a.mul(c)));
        }

        #[test]
        fn inverse_round_trip(value in 1u8..=u8::MAX) {
            let value = Gf256::from_byte(value);
            prop_assert_eq!(value.mul(value.inverse().unwrap()), Gf256::ONE);
        }
    }

    #[test]
    fn known_aes_products_and_inverse() {
        assert_eq!(
            Gf256::from_byte(0x80).mul(Gf256::from_byte(2)),
            Gf256::from_byte(0x1b)
        );
        assert_eq!(
            Gf256::from_byte(3).mul(Gf256::from_byte(3)),
            Gf256::from_byte(5)
        );
        assert_eq!(Gf256::from_byte(2).inverse(), Some(Gf256::from_byte(0x8d)));
        assert_eq!(Gf256::ZERO.inverse(), None);
    }

    #[test]
    fn every_lookup_product_matches_reference() {
        for lhs in 0..=u8::MAX {
            for rhs in 0..=u8::MAX {
                let lhs = Gf256::from_byte(lhs);
                let rhs = Gf256::from_byte(rhs);
                assert_eq!(lhs.mul(rhs), lhs.mul_xtime(rhs));
            }
        }
    }

    #[test]
    fn generator_visits_every_nonzero_element() {
        let mut seen = [false; 256];
        let mut value = Gf256::ONE;
        for _ in 0..255 {
            seen[value.to_byte() as usize] = true;
            value *= Gf256::from_byte(GENERATOR);
        }
        assert_eq!(value, Gf256::ONE);
        assert!(seen[1..].iter().all(|present| *present));
        assert!(!seen[0]);
    }

    #[test]
    fn conversions_formatting_operators_and_checked_division_match_field_operations() {
        let lhs = Gf256::from(0x53);
        let rhs = Gf256::from(0xca);

        assert_eq!(u8::from(lhs), 0x53);
        assert_eq!(format!("{lhs:?}"), "Gf256(0x53)");
        assert_eq!(lhs + rhs, lhs.add(rhs));
        assert_eq!(lhs - rhs, lhs.add(rhs));
        assert_eq!(lhs * rhs, lhs.mul(rhs));

        let mut sum = lhs;
        sum += rhs;
        assert_eq!(sum, lhs.add(rhs));
        let mut product = lhs;
        product *= rhs;
        assert_eq!(product, lhs.mul(rhs));

        assert_eq!(lhs.checked_div(rhs), Some(lhs.mul(rhs.inverse().unwrap())));
        assert_eq!(lhs.checked_div(Gf256::ZERO), None);
    }
}
