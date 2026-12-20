//! Folding text for search: lowercase, whitespace collapsed to single spaces, cut to a byte limit.

/// The characters of `text` that folding to `limit` bytes uses, in order: every character but
/// the repeats of a whitespace run (and a leading run), up to the first one that would not fit.
fn kept(text: &str, limit: usize) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .scan((0usize, true), move |(used, last_space), c| {
            let space = c.is_whitespace();
            let needed = match (space, *last_space) {
                (true, true) => return Some(None),
                (true, false) => 1,
                (false, _) => c.to_lowercase().map(char::len_utf8).sum(),
            };
            if *used + needed > limit {
                return None;
            }
            *used += needed;
            *last_space = space;
            Some(Some(c))
        })
        .flatten()
}

/// Folds `text` and stops before `limit` bytes.
pub(crate) fn fold(text: &str, limit: usize) -> String {
    let mut out = String::with_capacity(text.len().min(limit));
    for c in kept(text, limit) {
        if c.is_whitespace() {
            out.push(' ');
        } else {
            out.extend(c.to_lowercase());
        }
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.shrink_to_fit();
    out
}

/// The part of `text` the index reads: `text` without repeated whitespace and without what lies
/// past [`crate::INDEX_TEXT_BYTES`] once folded. The index entry built from it is the one built
/// from `text`, so storage can keep this short form instead of the whole text.
#[must_use]
pub fn index_input(text: &str) -> String {
    kept(text, crate::INDEX_TEXT_BYTES).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn lowercases_and_collapses_whitespace() {
        assert_eq!(
            fold("  Hello\n\tFrom   SUPERCY ", 100),
            "hello from supercy"
        );
    }

    #[test]
    fn stops_at_the_limit_on_a_character_boundary() {
        assert_eq!(fold("示例文本", 7), "示例");
        assert_eq!(fold("abcdef", 3), "abc");
    }

    #[test]
    fn characters_that_lowercase_to_several_fit_whole_or_not_at_all() {
        // U+0130 lowercases to two characters, three bytes in all.
        assert_eq!(fold("a\u{130}", 4), "ai\u{307}");
        assert_eq!(fold("a\u{130}", 3), "a");
        assert_eq!(fold("a  ", 2), "a");
    }

    #[test]
    fn the_index_input_drops_repeated_whitespace_and_the_cut_tail() {
        assert_eq!(index_input("  Hello \n\t World  "), "Hello World ");
        let long = "x".repeat(crate::INDEX_TEXT_BYTES + 10);
        assert_eq!(index_input(&long).len(), crate::INDEX_TEXT_BYTES);
        assert_eq!(index_input(""), "");
    }

    fn pieces() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                any::<char>().prop_map(String::from),
                "[a-zA-Z\u{130}示例 ]{1,8}",
                "[ \t\n\u{3000}]{1,300}",
            ],
            0..300,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        #[test]
        fn the_index_input_folds_like_the_whole_text(text in pieces()) {
            let limit = crate::INDEX_TEXT_BYTES;
            let input = index_input(&text);
            prop_assert_eq!(fold(&input, limit), fold(&text, limit));
            prop_assert!(input.len() <= 3 * limit);
        }
    }
}
