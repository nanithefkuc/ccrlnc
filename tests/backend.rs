//! Fail-closed backend tier verification for forced-tier and Intel SDE runs.
//! When `CCRLNC_REQUIRE_TIER` is set, asserts that `fgf` actually resolved
//! the requested tier for the AES/Rijndael GF(256) field rather than silently
//! downgrading.

#[cfg(feature = "simd")]
#[test]
fn requested_tier_is_resolved_when_set() {
    use fgf::binary::{AES, Polynomial};
    use fgf::{Backend, FiniteField};

    type AesField = FiniteField<2, 8, Polynomial<AES>>;

    let Ok(requested) = std::env::var("CCRLNC_REQUIRE_TIER") else {
        return;
    };
    let tier = Backend::from_name(&requested)
        .unwrap_or_else(|| panic!("unknown CCRLNC_REQUIRE_TIER `{requested}`"));

    assert_eq!(
        fgf::backend(),
        tier,
        "fgf host resolves `{}` but `{requested}` was requested",
        fgf::backend().name()
    );
    assert_eq!(
        fgf::backend_for::<AesField>(),
        tier,
        "AesField resolves `{}` but `{requested}` was requested",
        fgf::backend_for::<AesField>().name()
    );
}
