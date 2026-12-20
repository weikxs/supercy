//! The scorer, character mask and pinyin forms as they were before the byte-level and
//! allocation-free rewrites, kept verbatim as references: the tests check that the current code
//! gives exactly the same results.

use pinyin::{PinyinMulti, ToPinyin, ToPinyinMulti};

use crate::pinyin_forms::PinyinForms;

const CONTIGUOUS_BASE: u32 = 1_000;
const PER_CHAR: u32 = 16;
const CONSECUTIVE_BONUS: u32 = 12;
const BOUNDARY_BONUS: u32 = 10;
const MAX_START_PENALTY: u32 = 50;

pub(crate) fn char_mask(chars: impl Iterator<Item = char>) -> u64 {
    chars.fold(0, |mask, c| mask | bit(c))
}

fn bit(c: char) -> u64 {
    1 << (u32::from(c.to_ascii_lowercase()) % 64)
}

pub(crate) fn score(hay: &str, term: &[char], subsequence: bool) -> Option<u32> {
    if let Some(start) = find_contiguous(hay, term) {
        let at_boundary = is_boundary(hay, start);
        let penalty = u32::try_from(start)
            .unwrap_or(u32::MAX)
            .min(MAX_START_PENALTY);
        return Some(CONTIGUOUS_BASE + if at_boundary { BOUNDARY_BONUS * 2 } else { 0 } - penalty);
    }
    if subsequence {
        subsequence_score(hay, term)
    } else {
        None
    }
}

fn find_contiguous(hay: &str, term: &[char]) -> Option<usize> {
    let first = *term.first()?;
    hay.char_indices()
        .enumerate()
        .find_map(|(position, (byte, c))| {
            (c.to_ascii_lowercase() == first && starts_with_term(&hay[byte..], term))
                .then_some(position)
        })
}

fn starts_with_term(hay: &str, term: &[char]) -> bool {
    let mut chars = hay.chars();
    term.iter()
        .all(|t| chars.next().is_some_and(|h| h.to_ascii_lowercase() == *t))
}

fn is_boundary(hay: &str, char_index: usize) -> bool {
    if char_index == 0 {
        return true;
    }
    let mut chars = hay.chars().skip(char_index - 1);
    let previous = chars.next();
    let current = chars.next();
    current.is_some_and(|c| c.is_ascii_uppercase())
        || previous.is_some_and(|p| !p.is_alphanumeric())
}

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
            total += PER_CHAR
                + if previous_matched {
                    CONSECUTIVE_BONUS
                } else {
                    0
                }
                + if boundary { BOUNDARY_BONUS } else { 0 };
            wanted.next();
        }
        previous_matched = matched;
        previous = Some(c);
    }
    wanted.peek().is_none().then_some(total)
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

pub(crate) fn pinyin_forms(folded: &str, limit: usize) -> Option<PinyinForms> {
    if !folded.chars().any(|c| c.to_pinyin().is_some()) {
        return None;
    }
    let mut primary = String::new();
    let mut alternate = String::new();
    let mut has_alternate = false;
    for c in folded.chars() {
        let Some(multi) = c.to_pinyin_multi() else {
            let len = c.len_utf8();
            if primary.len() + len > limit || alternate.len() + len > limit {
                break;
            }
            primary.push(c);
            alternate.push(c);
            continue;
        };
        let (first, second) = readings(c, multi);
        if primary.len() + first.len() > limit || alternate.len() + second.len() > limit {
            break;
        }
        has_alternate |= first != second;
        primary.push_str(&first);
        alternate.push_str(&second);
    }
    Some(PinyinForms {
        primary: primary.into_boxed_str(),
        alternate: has_alternate.then(|| alternate.into_boxed_str()),
    })
}

fn readings(c: char, multi: PinyinMulti) -> (String, String) {
    let mut plain = multi.into_iter().map(|p| capitalize(p.plain()));
    let first = plain.next().unwrap_or_else(|| c.to_string());
    let second = plain.next().unwrap_or_else(|| first.clone());
    (first, second)
}

fn capitalize(syllable: &str) -> String {
    let mut chars = syllable.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}
