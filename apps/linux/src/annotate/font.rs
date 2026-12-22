//! The font the core draws text and step numbers with: the core ships none, so the shell hands
//! it one that covers Chinese and Latin text. Fontconfig (there wherever GTK is) names the best
//! sans-serif face for Simplified Chinese; known files of common distributions are the fallback.

use std::path::PathBuf;

/// The program that asks fontconfig.
pub const FC_MATCH: &str = "fc-match";

/// Its arguments: the file and face index of the best sans-serif font for Simplified Chinese,
/// one per line.
pub const FC_MATCH_ARGS: [&str; 2] = ["--format=%{file}\n%{index}", "sans-serif:lang=zh-cn"];

/// Font files tried when fontconfig gives none, best first, with the face in a collection:
/// Noto CJK on Arch, Debian and Fedora, `WenQuanYi`, then `DejaVu` (Latin only).
pub const FONT_CANDIDATES: [(&str, u32); 6] = [
    ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 2),
    ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
    (
        "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
        2,
    ),
    (
        "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
        0,
    ),
    ("/usr/share/fonts/TTF/DejaVuSans.ttf", 0),
    ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
];

/// The font file and face index in `fc-match`'s output; `None` when it names no file.
#[must_use]
pub fn parse_fc_match(output: &str) -> Option<(PathBuf, u32)> {
    let mut lines = output.lines();
    let file = lines.next()?.trim();
    if file.is_empty() {
        return None;
    }
    let index = lines
        .next()
        .and_then(|line| line.trim().parse().ok())
        .unwrap_or(0);
    Some((PathBuf::from(file), index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fontconfig_output_gives_the_file_and_face() {
        assert_eq!(
            parse_fc_match("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc\n2"),
            Some((
                PathBuf::from("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"),
                2
            ))
        );
        assert_eq!(
            parse_fc_match("/usr/share/fonts/TTF/DejaVuSans.ttf\n"),
            Some((PathBuf::from("/usr/share/fonts/TTF/DejaVuSans.ttf"), 0))
        );
        assert_eq!(parse_fc_match(""), None);
        assert_eq!(parse_fc_match("  \n3"), None);
        assert!(
            FONT_CANDIDATES
                .iter()
                .all(|(file, _)| file.starts_with('/'))
        );
        assert_eq!(FC_MATCH_ARGS.len(), 2);
    }
}
