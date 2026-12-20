//! HTML from another device, reduced to formatting that loads nothing (M3, T12).
//!
//! The sanitizer keeps an allow-list of formatting tags and a few attributes with plain values,
//! and drops everything else: scripts, styles, frames, images, links, forms, comments,
//! `src`, `href`, event handlers and any value that could hold `url(`, an entity or an escape.
//! Elements whose content is code or resources (`script`, `style`, `head`, `svg`, …) are dropped
//! with their content. Text keeps its entities; `<`, `>`, `(` and `=` in text are written as
//! entities, so no tag, attribute or `url(` can appear outside the tags written here. Markup it
//! cannot read (an unterminated tag, comment or quote) gives `None`: keep the plain text instead.

/// Formatting tags that are kept, without their attributes apart from [`KEPT_ATTRIBUTES`].
const KEPT_TAGS: &[&str] = &[
    "b",
    "big",
    "blockquote",
    "br",
    "caption",
    "code",
    "col",
    "colgroup",
    "dd",
    "div",
    "dl",
    "dt",
    "em",
    "font",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "li",
    "ol",
    "p",
    "pre",
    "s",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "u",
    "ul",
];

/// Elements dropped together with everything inside them.
const DROPPED_WITH_CONTENT: &[&str] = &[
    "applet",
    "audio",
    "canvas",
    "embed",
    "frame",
    "frameset",
    "head",
    "iframe",
    "math",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "plaintext",
    "script",
    "select",
    "style",
    "svg",
    "template",
    "textarea",
    "title",
    "video",
    "xmp",
];

/// Attributes kept on kept tags, when their value is plain (see [`is_plain_value`]).
const KEPT_ATTRIBUTES: &[&str] = &[
    "align", "color", "colspan", "face", "rowspan", "size", "style", "valign",
];

/// Words refused inside a kept attribute value even though its characters are plain.
const REFUSED_WORDS: &[&str] = &[
    "behavior",
    "binding",
    "expression",
    "import",
    "javascript",
    "url",
];

/// `html` with only kept formatting, or `None` when it cannot be read with confidence.
#[must_use]
pub fn sanitize_html(html: &str) -> Option<String> {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut skipping: Option<&'static str> = None;
    while let Some(start) = rest.find('<') {
        if skipping.is_none() {
            push_text(&mut out, &rest[..start]);
        }
        let (token, after) = markup(&rest[start..])?;
        rest = after;
        skipping = apply(&mut out, token, skipping);
    }
    if skipping.is_none() {
        push_text(&mut out, rest);
    }
    Some(out)
}

/// A tag's attributes: lower-case names and raw values.
type Attributes<'a> = Vec<(String, &'a str)>;

/// One piece of markup.
#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    /// A `<` that starts no tag.
    Text(&'a str),
    /// A comment, a declaration or a processing instruction.
    Ignored,
    /// A start tag with its attributes (lower-case names) and whether it ends in `/>`.
    Start {
        name: String,
        attributes: Attributes<'a>,
        closed: bool,
    },
    /// An end tag.
    End { name: String },
}

/// Writes `token` and returns the element whose content is now being dropped, if any.
fn apply(
    out: &mut String,
    token: Token<'_>,
    skipping: Option<&'static str>,
) -> Option<&'static str> {
    match token {
        Token::Text(text) => {
            if skipping.is_none() {
                push_text(out, text);
            }
            skipping
        }
        Token::Ignored => skipping,
        Token::End { name } => match skipping {
            Some(open) if open == name => None,
            Some(open) => Some(open),
            None => {
                if let Some(tag) = find(KEPT_TAGS, &name) {
                    out.push_str("</");
                    out.push_str(tag);
                    out.push('>');
                }
                None
            }
        },
        Token::Start {
            name,
            attributes,
            closed,
        } => {
            if skipping.is_some() {
                return skipping;
            }
            if let Some(tag) = find(DROPPED_WITH_CONTENT, &name) {
                return (!closed).then_some(tag);
            }
            if let Some(tag) = find(KEPT_TAGS, &name) {
                push_start(out, tag, &attributes, closed);
            }
            None
        }
    }
}

fn find(table: &[&'static str], name: &str) -> Option<&'static str> {
    table.iter().copied().find(|entry| *entry == name)
}

fn push_start(out: &mut String, tag: &str, attributes: &[(String, &str)], closed: bool) {
    out.push('<');
    out.push_str(tag);
    let mut written: Vec<&str> = Vec::new();
    for (name, value) in attributes {
        let Some(kept) = find(KEPT_ATTRIBUTES, name) else {
            continue;
        };
        if written.contains(&kept) || !is_plain_value(value) {
            continue;
        }
        written.push(kept);
        out.push(' ');
        out.push_str(kept);
        out.push_str("=\"");
        out.push_str(value);
        out.push('"');
    }
    if closed {
        out.push_str(" /");
    }
    out.push('>');
}

/// Letters, digits, spaces and `#:;,.%-` only, and none of [`REFUSED_WORDS`]: no quotes,
/// parentheses, entities or escapes, so nothing in it can load or run anything.
fn is_plain_value(value: &str) -> bool {
    let plain_chars = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " #:;,.%-".contains(c));
    let lower = value.to_ascii_lowercase();
    plain_chars && !REFUSED_WORDS.iter().any(|word| lower.contains(word))
}

/// Text with `<`, `>`, `(` and `=` written as entities; other entities are kept as they are.
fn push_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '(' => out.push_str("&#40;"),
            '=' => out.push_str("&#61;"),
            other => out.push(other),
        }
    }
}

fn is_space(c: char) -> bool {
    c.is_ascii_whitespace()
}

/// Length of a tag or attribute name at the start of `text`.
fn name_len(text: &str) -> usize {
    text.find(|c: char| is_space(c) || c == '/' || c == '>')
        .unwrap_or(text.len())
}

/// The markup at the start of `text` (which starts with `<`) and the text after it; `None` when
/// it does not end.
fn markup(text: &str) -> Option<(Token<'_>, &str)> {
    let after = &text[1..];
    if let Some(comment) = after.strip_prefix("!--") {
        let end = comment.find("-->")?;
        return Some((Token::Ignored, &comment[end + 3..]));
    }
    if after.starts_with('!') || after.starts_with('?') {
        let end = after.find('>')?;
        return Some((Token::Ignored, &after[end + 1..]));
    }
    if let Some(end_tag) = after.strip_prefix('/') {
        let len = name_len(end_tag);
        if len == 0 {
            // `</` without a name: a bogus comment up to the next `>`.
            let end = end_tag.find('>')?;
            return Some((Token::Ignored, &end_tag[end + 1..]));
        }
        let (_, _, rest) = attributes(&end_tag[len..])?;
        let name = end_tag[..len].to_ascii_lowercase();
        return Some((Token::End { name }, rest));
    }
    if !after.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Some((Token::Text("<"), after));
    }
    let len = name_len(after);
    let (attributes, closed, rest) = attributes(&after[len..])?;
    let name = after[..len].to_ascii_lowercase();
    Some((
        Token::Start {
            name,
            attributes,
            closed,
        },
        rest,
    ))
}

/// Attributes up to and including the closing `>`: the attributes, whether the tag ends in
/// `/>`, and the text after it.
fn attributes(mut text: &str) -> Option<(Attributes<'_>, bool, &str)> {
    let mut list = Vec::new();
    let mut closed = false;
    loop {
        text = text.trim_start_matches(is_space);
        let first = text.chars().next()?;
        if first == '>' {
            return Some((list, closed, &text[1..]));
        }
        if first == '/' {
            closed = true;
            text = &text[1..];
            continue;
        }
        closed = false;
        // The first character always belongs to the name, even `=`.
        let start = first.len_utf8();
        let len = text[start..]
            .find(|c: char| is_space(c) || c == '/' || c == '>' || c == '=')
            .map_or(text.len(), |n| n + start);
        let name = text[..len].to_ascii_lowercase();
        text = text[len..].trim_start_matches(is_space);
        let (value, rest) = match text.strip_prefix('=') {
            Some(value) => attribute_value(value.trim_start_matches(is_space))?,
            None => ("", text),
        };
        text = rest;
        list.push((name, value));
    }
}

/// A quoted or unquoted attribute value and the text after it.
fn attribute_value(text: &str) -> Option<(&str, &str)> {
    let first = text.chars().next()?;
    if first == '"' || first == '\'' {
        let body = &text[1..];
        let end = body.find(first)?;
        return Some((&body[..end], &body[end + 1..]));
    }
    let end = text
        .find(|c: char| is_space(c) || c == '>')
        .unwrap_or(text.len());
    Some((&text[..end], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn clean(html: &str) -> String {
        sanitize_html(html).unwrap()
    }

    #[test]
    fn keeps_formatting() {
        assert_eq!(
            clean("<p align=\"center\"><b>Hello</b> <i>from</i> Supercy</p>"),
            "<p align=\"center\"><b>Hello</b> <i>from</i> Supercy</p>"
        );
        assert_eq!(clean("line<br/>next"), "line<br />next");
        assert_eq!(
            clean("<span style=\"color: #333; font-weight: bold\">demo</span>"),
            "<span style=\"color: #333; font-weight: bold\">demo</span>"
        );
    }

    #[test]
    fn drops_remote_loads_and_scripts() {
        let html = concat!(
            "<html><head><link rel=stylesheet href=\"http://example.com/a.css\">",
            "<style>@import url(http://example.com/b.css);</style></head>",
            "<body onload=\"track()\"><img src=\"http://example.com/pixel.png\">",
            "<a href=\"https://example.com\">link</a>",
            "<script>fetch('http://example.com')</script>",
            "<div style=\"background: url(http://example.com/c.png)\">text</div>",
            "<iframe src=\"http://example.com\">inner</iframe></body></html>"
        );

        assert_eq!(clean(html), "link<div>text</div>");
    }

    #[test]
    fn drops_comments_and_declarations() {
        assert_eq!(
            clean("<!DOCTYPE html><!-- <img src=x> --><?xml?><![CDATA[x]]>demo</ >"),
            "demo"
        );
    }

    #[test]
    fn escapes_text_that_looks_like_markup() {
        assert_eq!(
            clean("1 < 2 > 0 (a=b) <3"),
            "1 &lt; 2 &gt; 0 &#40;a&#61;b) &lt;3"
        );
        assert_eq!(clean("a &lt;b&gt;"), "a &lt;b&gt;");
    }

    #[test]
    fn refuses_values_that_are_not_plain() {
        assert_eq!(
            clean("<p style=\"color:red;background:u&#114;l(x)\" align='left' align=right>x</p>"),
            "<p align=\"left\">x</p>"
        );
        assert_eq!(
            clean("<td colspan=2 onclick=x>y</td>"),
            "<td colspan=\"2\">y</td>"
        );
        assert_eq!(clean("<p style=\"x:expression\">y</p>"), "<p>y</p>");
    }

    #[test]
    fn unreadable_markup_gives_none() {
        for html in [
            "<p title=\"open",
            "<!-- never closed",
            "<!DOCTYPE",
            "<p",
            "</p",
            "</",
            "<p a=b",
        ] {
            assert_eq!(sanitize_html(html), None, "{html}");
        }
    }

    #[test]
    fn content_of_dropped_elements_goes_even_when_nested() {
        assert_eq!(
            clean("<script><b>x</b></script>after<style/>still"),
            "afterstill"
        );
        assert_eq!(clean("<SCRIPT>x</Script>ok"), "ok");
    }

    #[test]
    fn odd_attribute_names_and_multibyte_text_are_read() {
        assert_eq!(clean("<p =x é=y>é</p>"), "<p>é</p>");
        assert_eq!(clean("<p/ align=left>x</p>"), "<p align=\"left\">x</p>");
    }

    fn assert_safe(out: &str) {
        let lower = out.to_ascii_lowercase();
        for needle in [
            "url(", "src=", "href=", "<link", "<script", "<img", "<style", "<iframe",
        ] {
            assert!(!lower.contains(needle), "{needle} in {out}");
        }
    }

    proptest! {
        #[test]
        fn output_never_loads_anything(
            parts in prop::collection::vec(
                prop_oneof![
                    Just("<img src=\"http://example.com/a.png\">".to_owned()),
                    Just("<a href='https://example.com'>".to_owned()),
                    Just("<link rel=stylesheet href=http://example.com>".to_owned()),
                    Just("<div style=\"background:url(http://example.com)\">".to_owned()),
                    Just("<p onclick=\"go()\" align=center>".to_owned()),
                    Just("<script>".to_owned()),
                    Just("</script>".to_owned()),
                    Just("<style>".to_owned()),
                    Just("</style>".to_owned()),
                    Just("<b>".to_owned()),
                    Just("</b>".to_owned()),
                    Just("url(http://example.com)".to_owned()),
                    Just("src=http://".to_owned()),
                    Just("<".to_owned()),
                    Just(">".to_owned()),
                    "[a-z <>=\"'/()!-]{0,12}",
                ],
                0..24,
            )
        ) {
            let html = parts.concat();
            if let Some(out) = sanitize_html(&html) {
                assert_safe(&out);
                // Sanitizing again changes nothing that matters: still safe, still readable.
                let again = sanitize_html(&out);
                prop_assert!(again.is_some());
                assert_safe(&again.unwrap_or_default());
            }
        }

        #[test]
        fn never_panics(html in "\\PC{0,64}") {
            let _ = sanitize_html(&html);
        }
    }
}
