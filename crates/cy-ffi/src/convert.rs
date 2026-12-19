//! Saturating conversions between the `u32` counts of the bindings and the `usize` of the core.

/// `value` as a `usize`; `usize::MAX` where it does not fit.
pub(crate) fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// `value` as a `u32`; `u32::MAX` where it does not fit.
pub(crate) fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_saturate() {
        assert_eq!(to_usize(7), 7);
        assert_eq!(to_u32(7), 7);
        assert_eq!(to_u32(usize::MAX), u32::MAX);
    }
}
