//! Text recognition results, tidied for the clipboard.

use crate::image::{self, Rgba};

/// The largest side Windows text recognition reads; larger images are made smaller first.
pub const MAX_SIDE: u32 = 2_600;

/// `image`, made smaller when a side is above [`MAX_SIDE`].
#[must_use]
pub fn fit(image: &Rgba) -> Rgba {
    image::shrink(image, MAX_SIDE)
}

/// The recognised lines as one text: one line each, without the spaces recognition puts between
/// Chinese, Japanese or Korean characters, empty lines left out.
#[must_use]
pub fn join_lines<I: IntoIterator<Item = String>>(lines: I) -> String {
    lines
        .into_iter()
        .map(|line| tidy(&line))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A line without the spaces between two CJK characters.
fn tidy(line: &str) -> String {
    let chars: Vec<char> = line.trim().chars().collect();
    let mut out = String::with_capacity(line.len());
    for (index, &c) in chars.iter().enumerate() {
        let between_cjk = c == ' '
            && index > 0
            && chars.get(index - 1).copied().is_some_and(is_cjk)
            && chars.get(index + 1).copied().is_some_and(is_cjk);
        if !between_cjk {
            out.push(c);
        }
    }
    out
}

/// Chinese, Japanese and Korean characters and their punctuation.
fn is_cjk(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_between_cjk_characters_are_removed_and_others_kept() {
        let lines = vec![
            "会 议 改 到 明 天".to_owned(),
            "  ".to_owned(),
            "Meeting moved to 周 五 10:00".to_owned(),
            "東 京 タ ワ ー".to_owned(),
        ];
        assert_eq!(
            join_lines(lines),
            "会议改到明天\nMeeting moved to 周五 10:00\n東京タワー"
        );
        assert_eq!(join_lines(Vec::new()), "");
    }

    #[test]
    fn large_images_are_made_to_fit() {
        let wide = Rgba {
            width: 5_200,
            height: 100,
            pixels: vec![0; 5_200 * 100 * 4],
        };
        let fitted = fit(&wide);
        assert_eq!((fitted.width, fitted.height), (2_600, 50));
        let small = Rgba {
            width: 10,
            height: 10,
            pixels: vec![0; 400],
        };
        assert_eq!(fit(&small), small);
    }
}
