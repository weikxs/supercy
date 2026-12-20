#![allow(clippy::unwrap_used, reason = "tests")]

use pinyin::ToPinyinMulti;
use proptest::prelude::*;

use super::*;
use crate::fold::fold;
use crate::pinyin_forms::pinyin_forms;
use crate::reference;

/// Characters for random texts: ASCII in both cases, accented letters, characters whose
/// lowercase form is special (U+0130, the Kelvin sign, long s, sigma) and Chinese, some with
/// several readings.
const POOL: &[char] = &[
    'a', 'b', 'e', 'h', 'i', 'k', 'n', 'o', 's', 'y', 'z', 'A', 'B', 'H', 'I', 'K', 'S', 'Y', '0',
    '7', ' ', ' ', '-', '_', '.', '/', '\t', 'é', 'É', 'ü', 'ß', '\u{130}', '\u{212A}', 'ſ', 'Σ',
    'σ', 'ǅ', '会', '议', '纪', '要', '银', '行', '中', '长', '乐', '女', '绿',
];

fn text(max: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(POOL), 0..max)
        .prop_map(|chars| chars.into_iter().collect::<String>())
}

/// The haystacks of `raw` as the index builds them.
fn haystacks(raw: &str) -> Vec<String> {
    let folded = fold(raw, 512);
    let forms = pinyin_forms(&folded, 384);
    let mut hays = vec![folded];
    if let Some(forms) = forms {
        hays.push(forms.primary.to_string());
        hays.extend(forms.alternate.map(String::from));
    }
    hays
}

/// Terms of `raw` as the query parser makes them.
fn terms(raw: &str) -> Vec<Vec<char>> {
    fold(raw, 256)
        .split(' ')
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().collect())
        .collect()
}

fn reference_best(hays: &[String], term: &[char], subsequence: bool) -> Option<u32> {
    hays.iter()
        .filter_map(|hay| reference::score(hay, term, subsequence))
        .max()
}

fn new_best(hays: &[String], term: &[char], subsequence: bool) -> Option<u32> {
    best_score(
        &Needle::new(term),
        hays.iter().map(String::as_str),
        subsequence,
    )
}

/// Every character that can be in a haystack is its own first lowercase character, except an
/// uppercase ASCII letter (a syllable start in a pinyin form). Haystacks hold folded text (the
/// lowercase forms of characters, and spaces) and pinyin syllables. This makes the byte-level
/// path exact, and the mask sound: no non-ASCII haystack character matches an ASCII term
/// character, and matching characters have the same mask bit.
#[test]
fn folded_characters_are_their_own_lowercase() {
    for c in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
        for folded in c.to_lowercase() {
            assert_eq!(lower(folded), folded, "{c:?} folds to {folded:?}");
        }
    }
}

#[test]
fn pinyin_syllables_are_lowercase() {
    for c in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
        let Some(multi) = c.to_pinyin_multi() else {
            continue;
        };
        for reading in multi {
            for p in reading.plain().chars() {
                assert_eq!(lower(p), p, "{c:?} reads {:?}", reading.plain());
            }
        }
    }
}

#[test]
fn subsequence_bound_is_the_highest_subsequence_score() {
    let initials: Vec<char> = "hyjy".chars().collect();
    let needle = Needle::new(&initials);

    // Matched at a start and consecutively throughout.
    assert_eq!(needle.subsequence("HYJY"), Some(needle.subsequence_bound));
    assert!(needle.subsequence_bound < MIN_CONTIGUOUS);
}

#[test]
fn long_terms_compare_subsequence_and_contiguous_matches() {
    let long: Vec<char> = "abcdefghijklmnopqrstuvwxyz".chars().collect();
    let needle = Needle::new(&long);
    let spread = "ABCDEFGHIJKLM.NOPQRSTUVWXYZ";
    let hays = [
        "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxabcdefghijklmnopqrstuvwxyz",
        spread,
    ];

    assert!(needle.subsequence_bound >= MIN_CONTIGUOUS);
    assert_eq!(needle.subsequence(spread), Some(964));
    assert_eq!(best_score(&needle, hays.iter().copied(), true), Some(964));
    assert_eq!(
        best_score(&needle, hays.iter().copied(), true),
        hays.iter()
            .filter_map(|hay| reference::score(hay, &long, true))
            .max()
    );
}

#[test]
fn masks_give_letters_and_digits_their_own_bits() {
    let letters = char_mask(('a'..='z').chain('0'..='9'));

    assert_eq!(letters.count_ones(), ALPHANUMERIC_BITS);
    assert_eq!(char_mask("Hz".chars()), char_mask("hZ".chars()));
    assert_eq!(char_mask("会".chars()).count_ones(), 1);
    assert_eq!(char_mask("会".chars()) & letters, 0);
}

proptest! {
    #[test]
    fn scores_match_the_reference(raw in text(60), query in text(12), subsequence in any::<bool>()) {
        let hays = haystacks(&raw);
        for term in terms(&query) {
            prop_assert_eq!(
                new_best(&hays, &term, subsequence),
                reference_best(&hays, &term, subsequence),
                "{:?} in {:?}", term, hays
            );
        }
    }

    #[test]
    fn scores_of_terms_taken_from_the_text_match_the_reference(
        raw in text(60),
        picks in prop::collection::vec(any::<prop::sample::Index>(), 1..8),
        subsequence in any::<bool>(),
    ) {
        let hays = haystacks(&raw);
        let source: Vec<char> = hays.iter().flat_map(|h| h.chars()).filter(|c| *c != ' ').collect();
        prop_assume!(!source.is_empty());
        let mut indices: Vec<usize> = picks.iter().map(|i| i.index(source.len())).collect();
        indices.sort_unstable();
        let term: String = indices.iter().map(|&i| source[i]).collect();
        for term in terms(&term) {
            prop_assert_eq!(
                new_best(&hays, &term, subsequence),
                reference_best(&hays, &term, subsequence),
                "{:?} in {:?}", term, hays
            );
        }
    }

    #[test]
    fn masks_never_reject_a_match(raw in text(60), query in text(12)) {
        let hays = haystacks(&raw);
        let mask = char_mask(hays.iter().flat_map(|h| h.chars()));
        for term in terms(&query) {
            if reference_best(&hays, &term, true).is_some() {
                let needle = Needle::new(&term);
                prop_assert_eq!(mask & needle.mask(), needle.mask());
            }
        }
    }

    #[test]
    fn pinyin_forms_match_the_reference(raw in text(80), limit in 0usize..64) {
        let folded = fold(&raw, 512);
        prop_assert_eq!(pinyin_forms(&folded, limit), reference::pinyin_forms(&folded, limit));
    }
}

#[test]
fn pinyin_forms_of_every_chinese_character_match_the_reference() {
    for c in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
        if c.to_pinyin_multi().is_some() {
            let text = c.to_string();
            assert_eq!(
                pinyin_forms(&text, 384),
                reference::pinyin_forms(&text, 384)
            );
        }
    }
}
