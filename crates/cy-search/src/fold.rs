//! Folding text for search: lowercase, whitespace collapsed to single spaces, cut to a byte limit.

/// Folds `text` and stops before `limit` bytes.
pub(crate) fn fold(text: &str, limit: usize) -> String {
    let mut out = String::with_capacity(text.len().min(limit));
    let mut last_space = true;
    for c in text.chars() {
        if c.is_whitespace() {
            if last_space {
                continue;
            }
            if out.len() + 1 > limit {
                break;
            }
            out.push(' ');
            last_space = true;
            continue;
        }
        let lower = c.to_lowercase();
        let needed: usize = lower.clone().map(char::len_utf8).sum();
        if out.len() + needed > limit {
            break;
        }
        out.extend(lower);
        last_space = false;
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.shrink_to_fit();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
