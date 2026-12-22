//! Sync with the person's other devices on the local network, as the Linux shell shows it: the
//! tray's Sync menu, the devices list, pairing, the notices, the network observations and the
//! pairing QR code. Plain Rust, tested on every platform; `x11::sync` draws it.
//!
//! The same behaviour as the Windows shell (`apps/windows/src/sync`): these modules mirror its
//! plain-Rust ones, with this computer's texts, and the network observations read from Linux.

pub mod devices;
pub mod menu;
pub mod networks;
pub mod notes;
pub mod pairing;
pub mod qr;
pub mod when;

/// `template` with each `{}` replaced by the next of `values`, in order; places without a value
/// stay as they are.
#[must_use]
pub fn fill(template: &str, values: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut values = values.iter();
    let mut rest = template;
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        match values.next() {
            Some(value) => out.push_str(value),
            None => out.push_str("{}"),
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn fill_puts_the_values_in_order() {
        assert_eq!(fill("{} · {}", &["a", "b"]), "a · b");
        assert_eq!(fill("no place", &["a"]), "no place");
        assert_eq!(fill("{} and {}", &["one"]), "one and {}");
        assert_eq!(fill("{}{}", &["{}", "x"]), "{}x");
    }
}
