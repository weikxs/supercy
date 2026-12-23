//! RTF from another device, without fields, objects or pictures (M3, T12).
//!
//! Groups that can link or embed anything are dropped whole: every ignorable destination
//! (`{\*\…}`, which covers `\*\fldinst` with `INCLUDEPICTURE`, `INCLUDETEXT` and `HYPERLINK`),
//! field instructions, objects, pictures, shapes, drawing objects and attached templates. The
//! `\field` and `\fldrslt` words are removed and the text they showed is kept. Anything this
//! reader is unsure about (`\bin` data, unbalanced braces, very deep nesting, a document that
//! does not start with `{\rtf`) gives `None`: keep the plain text instead.
//!
//! Readers do not insist that a destination word comes first in its group: `{\b\pict …}` and
//! `{ \fldinst …}` are pictures and fields to them too. So one of these words (or `\*`) anywhere
//! in a group drops everything from it to the end of that group, whatever came before it.

/// Groups with one of these control words are dropped with their content: from the word to the
/// end of the group, and the whole group (braces too) when the word comes first.
const DROPPED_GROUPS: &[&[u8]] = &[
    b"datastore",
    b"do",
    b"fldinst",
    b"nonshppict",
    b"object",
    b"objdata",
    b"pict",
    b"shp",
    b"shppict",
    b"template",
    b"themedata",
    b"xmlnstbl",
];

/// Control words removed while the group around them stays.
const REMOVED_WORDS: &[&[u8]] = &[b"field", b"fldrslt"];

/// Deeper nesting than this is not read.
const MAX_GROUP_DEPTH: usize = 64;
/// Longest control word name (the RTF specification allows 32 letters).
const MAX_WORD_LEN: usize = 32;
/// Longest numeric parameter of a control word.
const MAX_PARAMETER_LEN: usize = 10;

/// `rtf` without fields, objects or pictures, or `None` when it cannot be read with confidence.
#[must_use]
pub fn sanitize_rtf(rtf: &[u8]) -> Option<Vec<u8>> {
    if !rtf.starts_with(b"{\\rtf") {
        return None;
    }
    let mut out = Vec::with_capacity(rtf.len());
    let mut depth = 0usize;
    // The group being dropped, while one is.
    let mut dropping: Option<Dropping> = None;
    let mut pos = 0;
    while let Some(&byte) = rtf.get(pos) {
        match byte {
            b'{' => {
                depth += 1;
                if depth > MAX_GROUP_DEPTH {
                    return None;
                }
                if dropping.is_none() && is_dropped_group(&rtf[pos + 1..])? {
                    dropping = Some(Dropping {
                        depth,
                        close: false,
                    });
                }
                if dropping.is_none() {
                    out.push(byte);
                }
                pos += 1;
            }
            b'}' => {
                if depth == 0 {
                    return None;
                }
                match dropping {
                    None => out.push(byte),
                    Some(group) if group.depth == depth => {
                        if group.close {
                            out.push(byte);
                        }
                        dropping = None;
                    }
                    Some(_) => {}
                }
                depth -= 1;
                pos += 1;
            }
            b'\\' => {
                let control = control(&rtf[pos..])?;
                if control.name == b"bin" {
                    return None;
                }
                if dropping.is_none() && is_destination(control.name) {
                    // Not the first word of its group (that group would be dropped already):
                    // what came before it stays, the rest of the group goes, its `}` stays.
                    dropping = Some(Dropping { depth, close: true });
                }
                let removed = REMOVED_WORDS.contains(&control.name);
                if dropping.is_none() && !removed {
                    out.extend_from_slice(&rtf[pos..pos + control.len]);
                }
                pos += control.len;
            }
            _ => {
                if dropping.is_none() {
                    out.push(byte);
                }
                pos += 1;
            }
        }
    }
    (depth == 0).then_some(out)
}

/// A group being dropped: its depth, and whether its closing brace is kept (its opening one was,
/// when the dropped word was not the first in the group).
#[derive(Clone, Copy)]
struct Dropping {
    depth: usize,
    close: bool,
}

/// Whether `name` starts something that is dropped: the ignorable-destination marker `*` or one
/// of [`DROPPED_GROUPS`].
fn is_destination(name: &[u8]) -> bool {
    name == b"*" || DROPPED_GROUPS.contains(&name)
}

/// A control word (`\name-12 `) or control symbol (`\'hh`, `\*`, `\\`).
struct Control<'a> {
    /// The word's letters; empty for a symbol other than `*`, `*` for the destination marker.
    name: &'a [u8],
    /// Bytes it takes, including the space that ends a word.
    len: usize,
}

/// The control at the start of `text` (which starts with `\`); `None` when it is cut short or
/// too long.
fn control(text: &[u8]) -> Option<Control<'_>> {
    let first = *text.get(1)?;
    if !first.is_ascii_alphabetic() {
        let len = if first == b'\'' {
            let hex = text.get(2..4)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            4
        } else {
            2
        };
        let name: &[u8] = if first == b'*' { b"*" } else { b"" };
        return Some(Control { name, len });
    }
    let letters = run(&text[1..], u8::is_ascii_alphabetic);
    if letters > MAX_WORD_LEN {
        return None;
    }
    let mut len = 1 + letters;
    if text.get(len) == Some(&b'-') {
        len += 1;
    }
    let digits = run(&text[len..], u8::is_ascii_digit);
    if digits > MAX_PARAMETER_LEN {
        return None;
    }
    len += digits;
    if text.get(len) == Some(&b' ') {
        len += 1;
    }
    Some(Control {
        name: &text[1..=letters],
        len,
    })
}

/// How many bytes at the start of `text` satisfy `accept`.
fn run(text: &[u8], accept: fn(&u8) -> bool) -> usize {
    text.iter().take_while(|byte| accept(byte)).count()
}

/// Whether a group whose content starts with `text` is dropped: an ignorable destination or one
/// of [`DROPPED_GROUPS`]. `None` when the first control cannot be read.
fn is_dropped_group(text: &[u8]) -> Option<bool> {
    let start = run(text, |byte| matches!(byte, b'\r' | b'\n' | b' ' | b'\t'));
    let text = &text[start..];
    if text.first() != Some(&b'\\') {
        return Some(false);
    }
    let control = control(text)?;
    Some(is_destination(control.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn clean(rtf: &str) -> String {
        String::from_utf8(sanitize_rtf(rtf.as_bytes()).unwrap()).unwrap()
    }

    /// The names of the control words in `rtf`, outside nothing: every word, wherever it is.
    fn words(rtf: &[u8]) -> Vec<Vec<u8>> {
        let mut found = Vec::new();
        let mut pos = 0;
        while pos < rtf.len() {
            if rtf[pos] == b'\\' {
                let control = control(&rtf[pos..]).unwrap();
                found.push(control.name.to_vec());
                pos += control.len;
            } else {
                pos += 1;
            }
        }
        found
    }

    #[test]
    fn keeps_text_and_formatting() {
        let rtf =
            "{\\rtf1\\ansi{\\fonttbl\\f0 Helvetica;}\\f0\\b Hello\\b0  from Supercy\\'e9\\par}";

        assert_eq!(clean(rtf), rtf);
    }

    #[test]
    fn keeps_the_text_of_a_field_without_its_instruction() {
        let rtf = concat!(
            "{\\rtf1 see {\\field{\\*\\fldinst{HYPERLINK \"http://example.com\"}}",
            "{\\fldrslt{example}}} now}"
        );

        assert_eq!(clean(rtf), "{\\rtf1 see {{{example}}} now}");
    }

    #[test]
    fn drops_objects_pictures_and_includes() {
        let rtf = concat!(
            "{\\rtf1 a{\\object\\objautlink{\\*\\objclass Word}{\\objdata 0102}}",
            "b{\\pict\\pngblip 89504e47}",
            "c{\\fldinst INCLUDEPICTURE \"http://example.com/x.png\"}",
            "d{\\*\\shppict{\\pict 00}}",
            "e{\\template http://example.com/t.dot}",
            "f{\r\n\\*\\generator x;}g}"
        );

        assert_eq!(clean(rtf), "{\\rtf1 abcdefg}");
    }

    #[test]
    fn a_destination_after_other_words_drops_the_rest_of_its_group() {
        let rtf = concat!(
            "{\\rtf1 a{\\b\\pict\\pngblip 89504e47}",
            "b{\\b\\fldinst HYPERLINK \"file:///etc/passwd\"}",
            "c{\\i x\\object{\\objdata 00} y}",
            "d{\\b\\*\\shppict{\\pict 00}}e}"
        );

        assert_eq!(clean(rtf), "{\\rtf1 a{\\b}b{\\b}c{\\i x}d{\\b}e}");
    }

    #[test]
    fn whitespace_before_a_destination_does_not_hide_it() {
        let rtf = concat!(
            "{\\rtf1 a{ \\fldinst INCLUDEPICTURE \"http://example.com/x.png\"}",
            "b{\t\\pict 00}c{ \\*\\fldinst x}d}"
        );

        assert_eq!(clean(rtf), "{\\rtf1 abcd}");
    }

    #[test]
    fn unreadable_rtf_gives_none() {
        for rtf in [
            "not rtf",
            "{\\rtf1 open",
            "{\\rtf1 }}",
            "{\\rtf1 \\bin4 abcd}",
            "{\\rtf1 \\'zz}",
            "{\\rtf1 \\",
            "{\\rtf1 {\\",
        ] {
            assert_eq!(sanitize_rtf(rtf.as_bytes()), None, "{rtf}");
        }
        let deep = format!("{{\\rtf1 {}{}}}", "{".repeat(70), "}".repeat(70));
        assert_eq!(sanitize_rtf(deep.as_bytes()), None);
        let long = format!("{{\\rtf1 \\{} }}", "a".repeat(40));
        assert_eq!(sanitize_rtf(long.as_bytes()), None);
        let number = format!("{{\\rtf1 \\fs{} }}", "1".repeat(12));
        assert_eq!(sanitize_rtf(number.as_bytes()), None);
    }

    #[test]
    fn negative_parameters_and_symbols_are_kept() {
        assert_eq!(
            clean("{\\rtf1\\li-120 a\\~b\\\\c\\{d}"),
            "{\\rtf1\\li-120 a\\~b\\\\c\\{d}"
        );
    }

    proptest! {
        #[test]
        fn output_has_no_fields_objects_or_pictures(
            parts in prop::collection::vec(
                prop_oneof![
                    Just("{\\field{\\*\\fldinst HYPERLINK \"http://example.com\"}{\\fldrslt x}}"),
                    Just("{\\*\\fldinst INCLUDETEXT \"http://example.com\"}"),
                    Just("{\\object\\objlink{\\objdata 00}}"),
                    Just("{\\pict\\picw10 00}"),
                    Just("{\\fldinst INCLUDEPICTURE x}"),
                    Just("{\\b\\pict 00}"),
                    Just("{ \\fldinst HYPERLINK \"file:///x\"}"),
                    Just("{\\i\\*\\fldinst x}"),
                    Just("\\b "),
                    Just("{\\b bold}"),
                    Just("\\par "),
                    Just("text http://example.com "),
                    Just("{"),
                    Just("}"),
                ],
                0..16,
            )
        ) {
            let rtf = format!("{{\\rtf1 {}}}", parts.concat());
            if let Some(out) = sanitize_rtf(rtf.as_bytes()) {
                for word in words(&out) {
                    prop_assert!(
                        ![&b"*"[..], b"field", b"fldinst", b"object", b"objdata", b"pict"]
                            .contains(&word.as_slice()),
                        "{:?} kept", String::from_utf8_lossy(&word)
                    );
                }
            }
        }

        #[test]
        fn never_panics(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            let mut rtf = b"{\\rtf1 ".to_vec();
            rtf.extend(bytes);
            let _ = sanitize_rtf(&rtf);
        }
    }
}
