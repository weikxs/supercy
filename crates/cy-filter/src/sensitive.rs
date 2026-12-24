//! Detection of sensitive content: private keys, well-known token formats, card numbers and
//! password-like strings. Only the reason is returned; the content is never logged.

use cy_model::SensitiveReason;

/// Card numbers have 13 to 19 digits.
const CARD_DIGITS: std::ops::RangeInclusive<usize> = 13..=19;
/// Password-like strings: one word of this length.
const PASSWORD_LEN: std::ops::RangeInclusive<usize> = 12..=128;
/// Minimum Shannon entropy, in bits per character, for a password-like string.
const PASSWORD_MIN_ENTROPY: f64 = 3.5;
/// A password-like string mixes at least this many of: lowercase, uppercase, digits, symbols.
const PASSWORD_MIN_CLASSES: usize = 3;

/// Why `text` looks sensitive, if it does.
#[must_use]
pub fn detect_sensitive(text: &str) -> Option<SensitiveReason> {
    if has_private_key_header(text) {
        return Some(SensitiveReason::PrivateKey);
    }
    if candidate_words(text).any(is_access_token) {
        return Some(SensitiveReason::AccessToken);
    }
    let trimmed = text.trim();
    if is_card_number(trimmed) {
        return Some(SensitiveReason::CardNumber);
    }
    is_password_like(trimmed).then_some(SensitiveReason::HighEntropy)
}

/// A PEM-style armor line opening any kind of private key: PKCS#1/#8, EC, OpenSSH, PGP
/// (`-----BEGIN PGP PRIVATE KEY BLOCK-----`) and so on.
fn has_private_key_header(text: &str) -> bool {
    text.match_indices("-----BEGIN").any(|(start, _)| {
        let rest = &text[start..];
        let line = rest.split(['\n', '\r']).next().unwrap_or(rest);
        line.contains("PRIVATE KEY")
    })
}

/// Token-shaped runs of `text`: tokens sit inside assignments (`NAME=value`), JSON strings,
/// quotes or URLs, so the text is split at every character a token cannot contain. Dots are
/// kept for JWTs; [`is_access_token`] splits at them for the other forms.
fn candidate_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(is_token_char(c) || c == '.'))
        .filter(|word| !word.is_empty())
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether `word` (token characters and dots) is a JWT, or holds a well-known token between
/// its dots (a token ending a sentence).
fn is_access_token(word: &str) -> bool {
    is_jwt(word) || word.split('.').any(is_prefixed_token)
}

/// Well-known token prefixes followed by a minimum number of token characters.
fn is_prefixed_token(word: &str) -> bool {
    const PREFIXES: &[(&str, usize)] = &[
        ("AKIA", 16),
        ("ghp_", 36),
        ("gho_", 36),
        ("ghu_", 36),
        ("ghs_", 36),
        ("ghr_", 36),
        ("github_pat_", 22),
        ("xoxb-", 10),
        ("xoxp-", 10),
        ("xoxa-", 10),
        (GENERIC_PREFIX, 32),
    ];
    PREFIXES.iter().any(|(prefix, min)| {
        word.strip_prefix(prefix).is_some_and(|rest| {
            rest.len() >= *min
                && rest.chars().all(is_token_char)
                && (*prefix != GENERIC_PREFIX || is_mixed_case_with_digits(rest))
        })
    })
}

/// The one prefix that also starts ordinary hyphenated words (`sk-learn-...`).
const GENERIC_PREFIX: &str = "sk-";

/// Generated keys mix lowercase, uppercase and digits; hyphenated words do not.
fn is_mixed_case_with_digits(rest: &str) -> bool {
    rest.chars().any(|c| c.is_ascii_lowercase())
        && rest.chars().any(|c| c.is_ascii_uppercase())
        && rest.chars().any(|c| c.is_ascii_digit())
}

/// Three base64url parts separated by dots, the first one a JSON object (`eyJ`).
fn is_jwt(word: &str) -> bool {
    const MIN_PART: usize = 8;
    if !word.starts_with("eyJ") {
        return false;
    }
    let is_b64url = |part: &str| {
        part.len() >= MIN_PART
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    let mut parts = word.split('.');
    let three = [parts.next(), parts.next(), parts.next()];
    parts.next().is_none() && three.into_iter().all(|part| part.is_some_and(is_b64url))
}

/// Only digits, spaces and dashes, 13–19 digits, valid Luhn checksum.
fn is_card_number(text: &str) -> bool {
    if !text
        .chars()
        .all(|c| c.is_ascii_digit() || c == ' ' || c == '-')
    {
        return false;
    }
    let digits: Vec<u32> = text.chars().filter_map(|c| c.to_digit(10)).collect();
    CARD_DIGITS.contains(&digits.len()) && luhn_valid(&digits)
}

fn luhn_valid(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| match (i % 2 == 1, d * 2) {
            (true, doubled) if doubled > 9 => doubled - 9,
            (true, doubled) => doubled,
            (false, _) => *d,
        })
        .sum();
    sum.is_multiple_of(10)
}

/// One word, not a link or a path, mixing character classes, with high entropy.
fn is_password_like(text: &str) -> bool {
    let len = text.chars().count();
    if !PASSWORD_LEN.contains(&len) || text.chars().any(char::is_whitespace) {
        return false;
    }
    if text.contains("://") || text.starts_with('/') || text.starts_with('~') {
        return false;
    }
    // Hashes and UUIDs are identifiers people copy all the time, not passwords.
    if text.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return false;
    }
    let classes = [
        text.chars().any(|c| c.is_ascii_lowercase()),
        text.chars().any(|c| c.is_ascii_uppercase()),
        text.chars().any(|c| c.is_ascii_digit()),
        text.chars().any(|c| !c.is_alphanumeric()),
    ];
    classes.iter().filter(|present| **present).count() >= PASSWORD_MIN_CLASSES
        && entropy_bits_per_char(text) >= PASSWORD_MIN_ENTROPY
}

#[allow(clippy::cast_precision_loss, reason = "counts are far below 2^52")]
fn entropy_bits_per_char(text: &str) -> f64 {
    let chars: Vec<char> = text.chars().collect();
    let mut counts = std::collections::BTreeMap::new();
    for c in &chars {
        *counts.entry(c).or_insert(0usize) += 1;
    }
    let total = chars.len() as f64;
    counts
        .values()
        .map(|count| {
            let p = *count as f64 / total;
            -p * p.log2()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random characters from `alphabet`, so no real token is ever written
    /// in the source.
    fn generated(alphabet: &str, len: usize, seed: u64) -> String {
        let chars: Vec<char> = alphabet.chars().collect();
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                chars[usize::try_from(state >> 33).unwrap() % chars.len()]
            })
            .collect()
    }

    const ALNUM: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

    /// A random card-like number with a valid Luhn check digit.
    fn card_number(seed: u64) -> String {
        let body: Vec<u32> = generated("0123456789", 15, seed)
            .chars()
            .filter_map(|c| c.to_digit(10))
            .collect();
        let check = (0..10)
            .find(|d| luhn_valid(&[body.clone(), vec![*d]].concat()))
            .unwrap();
        body.iter()
            .chain([check].iter())
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn private_keys_are_sensitive() {
        let pem = format!("-----BEGIN {}PRIVATE KEY-----\nMIIE...\n", "RSA ");

        assert_eq!(detect_sensitive(&pem), Some(SensitiveReason::PrivateKey));
    }

    #[test]
    fn pgp_and_other_private_key_armor_is_sensitive() {
        for kind in [
            "PGP PRIVATE KEY BLOCK",
            "OPENSSH PRIVATE KEY",
            "ENCRYPTED PRIVATE KEY",
        ] {
            let armor = format!("-----BEGIN {kind}-----\nlQOYBF...\n-----END {kind}-----\n");

            assert_eq!(
                detect_sensitive(&armor),
                Some(SensitiveReason::PrivateKey),
                "{kind}"
            );
        }
    }

    #[test]
    fn public_keys_and_unrelated_mentions_are_not_private_keys() {
        let public = "-----BEGIN PGP PUBLIC KEY BLOCK-----\nmQINBF...\n";
        let mention = "-----BEGIN notes-----\nrotate the private key monthly";

        assert_eq!(detect_sensitive(public), None);
        assert_eq!(detect_sensitive(mention), None);
    }

    #[test]
    fn tokens_inside_assignments_json_and_quotes_are_sensitive() {
        let github = ["gh", "p_", &generated(ALNUM, 36, 11)].concat();
        let openai = ["s", "k-", &generated(ALNUM, 40, 12)].concat();
        let slack = ["xo", "xb-", &generated(ALNUM, 24, 13)].concat();
        let jwt = format!(
            "eyJ{}.eyJ{}.{}",
            generated(ALNUM, 12, 14),
            generated(ALNUM, 20, 15),
            generated(ALNUM, 30, 16)
        );
        let texts = [
            format!("GITHUB_TOKEN={github}"),
            format!("export OPENAI_API_KEY=\"{openai}\""),
            format!("{{\"token\":\"{github}\"}}"),
            format!("slack = '{slack}'"),
            format!("Authorization: Bearer {jwt}"),
            format!("https://example.com/hook?key={openai}&x=1"),
            format!("the token is {github}."),
        ];

        for text in texts {
            assert_eq!(
                detect_sensitive(&text),
                Some(SensitiveReason::AccessToken),
                "{text}"
            );
        }
    }

    #[test]
    fn words_that_only_start_like_tokens_are_not_sensitive() {
        // Split, so the source holds nothing shaped like a key.
        for text in [
            [
                "pip install s",
                "k-learn-tutorial-for-beginners-2024-edition",
            ]
            .concat(),
            [
                "see the task-s",
                "k-management-overview-of-the-project page",
            ]
            .concat(),
            "the MY_AKIA_NOTE flag is short".to_owned(),
            "ghp_short".to_owned(),
        ] {
            assert_eq!(detect_sensitive(&text), None, "{text}");
        }
    }

    #[test]
    fn generated_tokens_of_known_forms_are_sensitive() {
        let tokens = [
            ["gh", "p_", &generated(ALNUM, 36, 1)].concat(),
            [
                "AK",
                "IA",
                &generated("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567", 16, 2),
            ]
            .concat(),
            ["s", "k-", &generated(ALNUM, 40, 3)].concat(),
            format!(
                "eyJ{}.eyJ{}.{}",
                generated(ALNUM, 12, 4),
                generated(ALNUM, 20, 5),
                generated(ALNUM, 30, 6)
            ),
        ];

        for token in tokens {
            assert_eq!(
                detect_sensitive(&format!("token: {token}")),
                Some(SensitiveReason::AccessToken)
            );
        }
    }

    #[test]
    fn only_three_long_base64url_parts_after_the_json_prefix_are_tokens() {
        let part = |seed| generated(ALNUM, 12, seed);
        let jwt = format!("eyJ{}.{}.{}", part(1), part(2), part(3));

        assert!(is_jwt(&jwt));
        assert!(!is_jwt(&format!("{jwt}.{}", part(4))));
        assert!(!is_jwt(&format!("eyJ{}.{}", part(1), part(2))));
        assert!(!is_jwt(&format!("abc{}.{}.{}", part(1), part(2), part(3))));
        assert!(!is_jwt(&format!("eyJ{}.short.{}", part(1), part(3))));
        assert!(!is_jwt(&format!("eyJ{}.{}.{}!", part(1), part(2), part(3))));
    }

    #[test]
    fn card_numbers_with_valid_checksums_are_sensitive() {
        let number = card_number(7);
        let spaced: String = number
            .chars()
            .enumerate()
            .flat_map(|(i, c)| {
                if i > 0 && i % 4 == 0 {
                    vec![' ', c]
                } else {
                    vec![c]
                }
            })
            .collect();

        assert_eq!(detect_sensitive(&number), Some(SensitiveReason::CardNumber));
        assert_eq!(detect_sensitive(&spaced), Some(SensitiveReason::CardNumber));
    }

    #[test]
    fn numbers_failing_the_checksum_or_length_are_not_cards() {
        let number = card_number(8);
        let last = number.chars().last().and_then(|c| c.to_digit(10)).unwrap();
        let broken = format!("{}{}", &number[..number.len() - 1], (last + 1) % 10);

        assert_eq!(detect_sensitive(&broken), None);
        assert_eq!(detect_sensitive("123456789012"), None);
    }

    #[test]
    fn password_like_words_are_sensitive() {
        let password = format!("{}#{}", generated(ALNUM, 10, 9), generated(ALNUM, 8, 10));

        assert_eq!(
            detect_sensitive(&password),
            Some(SensitiveReason::HighEntropy)
        );
    }

    #[test]
    fn ordinary_text_links_and_paths_are_not_sensitive() {
        for text in [
            "Hello from Supercy",
            "示例文本，会议纪要",
            "https://example.com/Path/To/Page?id=42",
            "/tmp/supercy-test/Demo-File_01.txt",
            "aaaaaaaaaaaaaaaaaaaa",
            "CamelCaseIdentifier",
            "short1A!",
            "3f2a9c4e-0b7d-4e1a-9f3c-5d6e7a8b9c0d",
        ] {
            assert_eq!(detect_sensitive(text), None, "{text}");
        }
    }
}
