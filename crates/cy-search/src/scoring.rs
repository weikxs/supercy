//! Scoring one query term against an item's haystacks (its folded text and pinyin forms).
//!
//! A haystack is folded text or a pinyin form whose uppercase ASCII letters mark syllable
//! starts; a term is folded. A contiguous (substring) match scores highest; otherwise, when
//! subsequence matching is on, the term's characters are matched in order with gaps allowed.
//!
//! Terms that are all ASCII (and not uppercase) take a byte-level path: in UTF-8 an ASCII byte
//! only ever encodes that ASCII character, and no character a haystack can hold lowercases to an
//! ASCII letter unless it is that letter in either case (see the exhaustive tests below), so
//! searching bytes for the lowercase or uppercase letter finds exactly the characters the
//! character-level comparison accepts. Other terms take the character-level path.

use memchr::{memchr, memchr2};

/// Score for a contiguous (substring) match, before position adjustments.
pub(crate) const CONTIGUOUS_BASE: u32 = 1_000;
/// Score per matched character in a subsequence match.
const PER_CHAR: u32 = 16;
/// Extra score when a matched character follows the previous match directly.
const CONSECUTIVE_BONUS: u32 = 12;
/// Extra score when a matched character starts a word or a pinyin syllable.
const BOUNDARY_BONUS: u32 = 10;
/// Highest penalty for where the match starts.
pub(crate) const MAX_START_PENALTY: u32 = 50;

// Bounds that let `best_score` skip haystacks without changing the result.
//
// A contiguous match scores `CONTIGUOUS_BASE + (2 * BOUNDARY_BONUS if at a boundary) - penalty`
// with `0 <= penalty <= MAX_START_PENALTY`, so it lies in [MIN_CONTIGUOUS, MAX_CONTIGUOUS] =
// [950, 1020].
//
// A subsequence match of an n-character term adds, per matched character, PER_CHAR plus at most
// CONSECUTIVE_BONUS plus at most BOUNDARY_BONUS. The first matched character cannot be
// consecutive (no character before it was matched), so the total is at most
// PER_CHAR + BOUNDARY_BONUS + (n - 1) * (PER_CHAR + CONSECUTIVE_BONUS + BOUNDARY_BONUS)
// = 26 + 38 * (n - 1), which is below MIN_CONTIGUOUS for every n <= 25.
/// Lowest score of a contiguous match.
const MIN_CONTIGUOUS: u32 = CONTIGUOUS_BASE - MAX_START_PENALTY;
/// Highest score of a contiguous match.
const MAX_CONTIGUOUS: u32 = CONTIGUOUS_BASE + 2 * BOUNDARY_BONUS;

/// A query term prepared for scoring: its characters, its bytes when it can take the byte-level
/// path, its character mask and the highest score a subsequence match of it can reach.
#[derive(Clone, Debug)]
pub(crate) struct Needle<'a> {
    chars: &'a [char],
    ascii: Option<Vec<u8>>,
    mask: u64,
    subsequence_bound: u32,
}

impl<'a> Needle<'a> {
    pub(crate) fn new(chars: &'a [char]) -> Self {
        let ascii = chars
            .iter()
            .all(|c| c.is_ascii() && !c.is_ascii_uppercase())
            .then(|| chars.iter().filter_map(|&c| u8::try_from(c).ok()).collect());
        let rest = u32::try_from(chars.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let subsequence_bound = if chars.is_empty() {
            0
        } else {
            (PER_CHAR + BOUNDARY_BONUS)
                .saturating_add(rest.saturating_mul(PER_CHAR + CONSECUTIVE_BONUS + BOUNDARY_BONUS))
        };
        Self {
            chars,
            ascii,
            mask: char_mask(chars.iter().copied()),
            subsequence_bound,
        }
    }

    /// Bits that the mask of a haystack matching this term must contain.
    pub(crate) const fn mask(&self) -> u64 {
        self.mask
    }

    /// Score of the first contiguous match in `hay`.
    fn contiguous(&self, hay: &str) -> Option<u32> {
        let at = match &self.ascii {
            Some(bytes) => find_ascii_contiguous(hay.as_bytes(), bytes)?,
            None => find_contiguous(hay, self.chars)?,
        };
        Some(contiguous_score(hay, at))
    }

    /// Score of the leftmost greedy subsequence match in `hay`.
    fn subsequence(&self, hay: &str) -> Option<u32> {
        match &self.ascii {
            Some(bytes) => ascii_subsequence_score(hay, bytes),
            None => subsequence_score(hay, self.chars),
        }
    }
}

/// The best score of `needle` over `hays`: each haystack scores its contiguous match if it has
/// one, else (with `subsequence`) its subsequence match; `None` when no haystack matches.
pub(crate) fn best_score<'h>(
    needle: &Needle<'_>,
    hays: impl Iterator<Item = &'h str> + Clone,
    subsequence: bool,
) -> Option<u32> {
    if subsequence && needle.subsequence_bound >= MIN_CONTIGUOUS {
        // A long term: a subsequence match may outscore a contiguous one, so score each.
        return hays
            .filter_map(|hay| needle.contiguous(hay).or_else(|| needle.subsequence(hay)))
            .max();
    }
    // Every contiguous match outscores every subsequence match (see the bounds above): when
    // any haystack has one, the subsequence passes cannot change the best score.
    let mut best = None;
    for hay in hays.clone() {
        if let Some(score) = needle.contiguous(hay) {
            best = best.max(Some(score));
            if score >= MAX_CONTIGUOUS {
                return best;
            }
        }
    }
    if best.is_some() || !subsequence {
        return best;
    }
    let mut best = None;
    for hay in hays {
        if let Some(score) = needle.subsequence(hay) {
            best = best.max(Some(score));
            if score >= needle.subsequence_bound {
                break;
            }
        }
    }
    best
}

/// Byte offset of the first occurrence of ASCII `lower` or its uppercase in `hay[from..]`.
fn find_ascii(hay: &[u8], from: usize, lower: u8) -> Option<usize> {
    let rest = hay.get(from..)?;
    let upper = lower.to_ascii_uppercase();
    let found = if upper == lower {
        memchr(lower, rest)
    } else {
        memchr2(lower, upper, rest)
    };
    found.map(|offset| from + offset)
}

/// Byte offset of the first case-insensitive occurrence of the ASCII `term` in `hay`.
fn find_ascii_contiguous(hay: &[u8], term: &[u8]) -> Option<usize> {
    let (&first, rest) = term.split_first()?;
    let mut from = 0;
    while let Some(at) = find_ascii(hay, from, first) {
        let tail = hay.get(at + 1..at + term.len())?;
        if tail
            .iter()
            .zip(rest)
            .all(|(h, t)| h.to_ascii_lowercase() == *t)
        {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// Byte offset of the first case-insensitive occurrence of `term` in `hay`.
fn find_contiguous(hay: &str, term: &[char]) -> Option<usize> {
    let first = *term.first()?;
    hay.char_indices().find_map(|(byte, c)| {
        (c.to_ascii_lowercase() == first && starts_with_term(&hay[byte..], term)).then_some(byte)
    })
}

fn starts_with_term(hay: &str, term: &[char]) -> bool {
    let mut chars = hay.chars();
    term.iter()
        .all(|t| chars.next().is_some_and(|h| h.to_ascii_lowercase() == *t))
}

/// Score of a contiguous match starting at byte `at` (a character boundary) of `hay`.
fn contiguous_score(hay: &str, at: usize) -> u32 {
    let before = hay.get(..at).unwrap_or_default();
    // The penalty is the character position, capped: counting stops at the cap.
    let cap = usize::try_from(MAX_START_PENALTY).unwrap_or(usize::MAX);
    let position = before.chars().take(cap).count();
    let penalty = u32::try_from(position).unwrap_or(MAX_START_PENALTY);
    let bonus = if is_boundary(hay, at) {
        BOUNDARY_BONUS * 2
    } else {
        0
    };
    CONTIGUOUS_BASE + bonus - penalty
}

/// Whether the character at byte `at` starts a word or a syllable: the text starts there, it is
/// an uppercase ASCII letter, or the character before it is not alphanumeric.
fn is_boundary(hay: &str, at: usize) -> bool {
    hay.as_bytes().get(at).is_some_and(u8::is_ascii_uppercase)
        || hay
            .get(..at)
            .and_then(|before| before.chars().next_back())
            .is_none_or(|previous| !previous.is_alphanumeric())
}

fn match_bonus(consecutive: bool, boundary: bool) -> u32 {
    PER_CHAR
        + if consecutive { CONSECUTIVE_BONUS } else { 0 }
        + if boundary { BOUNDARY_BONUS } else { 0 }
}

/// Leftmost greedy subsequence match of an ASCII term, found byte by byte; only the character
/// before each match is decoded.
fn ascii_subsequence_score(hay: &str, term: &[u8]) -> Option<u32> {
    let bytes = hay.as_bytes();
    let mut total = 0u32;
    let mut previous: Option<usize> = None;
    for &want in term {
        let at = find_ascii(bytes, previous.map_or(0, |p| p + 1), want)?;
        // Matched characters are single bytes, so the character before this one was matched
        // exactly when the previous match is the byte just before.
        let consecutive = previous.is_some_and(|p| p + 1 == at);
        total += match_bonus(consecutive, is_boundary(hay, at));
        previous = Some(at);
    }
    Some(total)
}

/// Leftmost greedy subsequence match with bonuses for consecutive and boundary characters, in
/// one pass without allocating.
fn subsequence_score(hay: &str, term: &[char]) -> Option<u32> {
    let mut wanted = term.iter().peekable();
    let mut total = 0u32;
    let mut previous_matched = false;
    let mut previous: Option<char> = None;
    for c in hay.chars() {
        let Some(&&want) = wanted.peek() else { break };
        let matched = lower(c) == want;
        if matched {
            let boundary = c.is_ascii_uppercase() || previous.is_none_or(|p| !p.is_alphanumeric());
            total += match_bonus(previous_matched, boundary);
            wanted.next();
        }
        previous_matched = matched;
        previous = Some(c);
    }
    wanted.peek().is_none().then_some(total)
}

/// The first character of the lowercase form of `c`.
pub(crate) fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Bit set of the characters in a text, for cheap rejection: a term can only match a text whose
/// mask contains the term's mask. ASCII letters and digits have a bit each (case-insensitive);
/// other characters share the remaining bits.
pub(crate) fn char_mask(chars: impl Iterator<Item = char>) -> u64 {
    chars.fold(0, |mask, c| mask | bit(c))
}

/// Bits for the letters `a` to `z` and the digits `0` to `9`.
const ALPHANUMERIC_BITS: u32 = 36;

fn bit(c: char) -> u64 {
    let c = c.to_ascii_lowercase();
    let index = match c {
        'a'..='z' => u32::from(c) - u32::from('a'),
        '0'..='9' => 26 + u32::from(c) - u32::from('0'),
        _ => ALPHANUMERIC_BITS + spread(u32::from(c), u64::BITS - ALPHANUMERIC_BITS),
    };
    1 << index
}

/// Hashes `value` into `0..range` without dividing (this runs for every indexed character).
fn spread(value: u32, range: u32) -> u32 {
    let hashed = u64::from(value.wrapping_mul(0x9E37_79B9));
    u32::try_from((hashed * u64::from(range)) >> 32).unwrap_or(0)
}

#[cfg(test)]
#[path = "scoring_tests.rs"]
mod tests;
