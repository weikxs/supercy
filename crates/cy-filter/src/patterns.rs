//! User-supplied regular expressions: content matching one of them is not kept.

use regex::{RegexSet, RegexSetBuilder};

/// Longest pattern accepted, in bytes.
pub const MAX_PATTERN_LEN: usize = 1_000;
/// Most patterns accepted.
pub const MAX_PATTERNS: usize = 100;
/// Compiled size limit, so a pattern cannot use much memory.
const SIZE_LIMIT: usize = 1 << 20;

/// Why a pattern was refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PatternError {
    /// One pattern is refused.
    #[error("pattern {index} is not a valid regular expression: {message}")]
    Pattern {
        /// Position of the pattern in the list (0-based).
        index: usize,
        /// What is wrong, from the regular-expression parser.
        message: String,
    },
    /// The list as a whole is refused: too many patterns, or too large together.
    #[error("the patterns are not valid together: {message}")]
    List {
        /// What is wrong.
        message: String,
    },
}

impl PatternError {
    /// Position of the refused pattern, when one pattern is refused.
    #[must_use]
    pub fn index(&self) -> Option<usize> {
        match self {
            Self::Pattern { index, .. } => Some(*index),
            Self::List { .. } => None,
        }
    }
}

/// A compiled list of patterns. Equal when the sources are equal.
#[derive(Clone, Debug, Default)]
pub struct PatternSet {
    sources: Vec<String>,
    set: Option<RegexSet>,
}

impl PartialEq for PatternSet {
    fn eq(&self, other: &Self) -> bool {
        self.sources == other.sources
    }
}

impl Eq for PatternSet {}

impl PatternSet {
    /// Compiles `patterns`. Matching ignores case; `.` does not match line breaks.
    ///
    /// # Errors
    ///
    /// The first pattern that is too long, too large, matches empty text or is not valid; or
    /// too many patterns, or patterns too large together.
    pub fn new(patterns: &[String]) -> Result<Self, PatternError> {
        if patterns.len() > MAX_PATTERNS {
            return Err(PatternError::List {
                message: format!("at most {MAX_PATTERNS} patterns"),
            });
        }
        for (index, pattern) in patterns.iter().enumerate() {
            validate_pattern(pattern)
                .map_err(|message| PatternError::Pattern { index, message })?;
        }
        if patterns.is_empty() {
            return Ok(Self::default());
        }
        // Each pattern fits on its own, so a failure here is the combined size limit.
        let set = builder(patterns).build().map_err(|e| PatternError::List {
            message: e.to_string(),
        })?;
        Ok(Self {
            sources: patterns.to_vec(),
            set: Some(set),
        })
    }

    /// Whether any pattern matches somewhere in `text`.
    #[must_use]
    pub fn is_match(&self, text: &str) -> bool {
        self.set.as_ref().is_some_and(|set| set.is_match(text))
    }
}

fn builder(patterns: &[String]) -> RegexSetBuilder {
    let mut builder = RegexSetBuilder::new(patterns);
    builder
        .case_insensitive(true)
        .size_limit(SIZE_LIMIT)
        .dfa_size_limit(SIZE_LIMIT);
    builder
}

/// Checks one pattern; the error text says what is wrong.
///
/// A pattern that matches empty text (`x*`, `a?`) would match every copy, images and files
/// included, so it is refused.
///
/// # Errors
///
/// The parser's message, a length message, or the empty-match message.
pub fn validate_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() || pattern.len() > MAX_PATTERN_LEN {
        return Err(format!("a pattern has 1 to {MAX_PATTERN_LEN} bytes"));
    }
    let set = builder(&[pattern.to_owned()])
        .build()
        .map_err(|e| e.to_string())?;
    if set.is_match("") {
        return Err("a pattern must not match empty text".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(patterns: &[&str]) -> PatternSet {
        PatternSet::new(&patterns.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn matches_any_pattern_ignoring_case() {
        let patterns = set(&["^otp:", r"\bDEMO-\d+\b"]);

        assert!(patterns.is_match("OTP: 123456"));
        assert!(patterns.is_match("ticket demo-42 done"));
        assert!(!patterns.is_match("Hello from Supercy"));
        assert!(!PatternSet::default().is_match("anything"));
    }

    #[test]
    fn invalid_long_empty_and_too_many_patterns_are_refused_with_their_position() {
        let invalid = PatternSet::new(&["ok".into(), "(".into()]);
        let long = validate_pattern(&"a".repeat(MAX_PATTERN_LEN + 1));
        let many = PatternSet::new(&vec!["a".to_owned(); MAX_PATTERNS + 1]);

        assert_eq!(invalid.map(|_| ()).map_err(|e| e.index()), Err(Some(1)));
        assert!(long.is_err());
        assert!(validate_pattern("").is_err());
        assert_eq!(many.map(|_| ()).map_err(|e| e.index()), Err(None));
    }

    #[test]
    fn patterns_matching_empty_text_are_refused() {
        for pattern in ["x*", "a?", "^", "(foo)?", "^$", "|bar"] {
            assert!(validate_pattern(pattern).is_err(), "{pattern}");
        }
        let error = PatternSet::new(&["ok".into(), "x*".into()]).unwrap_err();

        assert_eq!(error.index(), Some(1));
        assert!(validate_pattern("x+").is_ok());
    }

    #[test]
    fn patterns_too_large_together_are_refused_as_a_list() {
        // The largest `\w{n}` (n doubling) that still fits on its own uses more than half
        // the limit, so a full list of copies cannot fit together.
        let pattern = |n: usize| format!(r"\w{{{n}}}");
        let mut n = 1;
        while n < 4096 && validate_pattern(&pattern(n * 2)).is_ok() {
            n *= 2;
        }
        assert!(validate_pattern(&pattern(n)).is_ok());

        let error = PatternSet::new(&vec![pattern(n); MAX_PATTERNS]).unwrap_err();

        assert_eq!(error.index(), None);
        assert!(error.to_string().contains("together"));
    }

    #[test]
    fn sets_compare_by_their_sources() {
        assert_eq!(set(&["a"]), set(&["a"]));
        assert_ne!(set(&["a"]), set(&["b"]));
    }
}
