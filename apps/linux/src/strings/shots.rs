//! The texts of screenshots, the annotation editor and pins: the same as the Windows shell's.

/// The texts of screenshots, the editor and pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotStrings {
    /// Tray menu: take a screenshot.
    pub take_screenshot: &'static str,
    /// The editor window's title.
    pub editor_title: &'static str,
    /// The editor's tools, in `annotate::Tool::ALL` order.
    pub tools: [&'static str; 13],
    /// Editor: the next colour.
    pub color: &'static str,
    /// Editor: the next line width.
    pub width: &'static str,
    /// Editor: undo.
    pub undo: &'static str,
    /// Editor: redo.
    pub redo: &'static str,
    /// Editor and pins: copy the image.
    pub copy: &'static str,
    /// Editor and pins: save the image to a file.
    pub save_as: &'static str,
    /// Editor: pin the image to the screen.
    pub pin_to_screen: &'static str,
    /// Asked before closing an editor with edits not copied, saved or pinned.
    pub discard_changes: &'static str,
    /// The button that closes without keeping them.
    pub discard: &'static str,
    /// An image could not be opened in the editor.
    pub editor_open_failed: &'static str,
    /// The file type in the save window.
    pub png_image: &'static str,
    /// A file could not be saved; the reason follows.
    pub save_failed: &'static str,
    /// The screen could not be captured.
    pub grab_failed: &'static str,
    /// Ctrl+Shift+C in the history window: there is no text recognition on Linux.
    pub no_text_recognition: &'static str,
}

pub(super) const SHOTS_ENGLISH: ShotStrings = ShotStrings {
    take_screenshot: "Take Screenshot",
    editor_title: "Supercy Annotation",
    tools: [
        "Select",
        "Rectangle",
        "Ellipse",
        "Line",
        "Arrow",
        "Pen",
        "Highlighter",
        "Text",
        "Step",
        "Mosaic",
        "Blur",
        "Eraser",
        "Crop",
    ],
    color: "Colour",
    width: "Width",
    undo: "Undo",
    redo: "Redo",
    copy: "Copy",
    save_as: "Save As…",
    pin_to_screen: "Pin",
    discard_changes: "Close without keeping the changes?",
    discard: "Close",
    editor_open_failed: "The image could not be opened for annotation.",
    png_image: "PNG image",
    save_failed: "The file could not be saved.",
    grab_failed: "The screen could not be captured.",
    no_text_recognition: "Reading the text in images is not available on Linux yet.",
};

pub(super) const SHOTS_CHINESE: ShotStrings = ShotStrings {
    take_screenshot: "截图",
    editor_title: "Supercy 标注",
    tools: [
        "选择",
        "矩形",
        "椭圆",
        "直线",
        "箭头",
        "画笔",
        "荧光笔",
        "文字",
        "序号",
        "马赛克",
        "模糊",
        "橡皮擦",
        "裁剪",
    ],
    color: "颜色",
    width: "粗细",
    undo: "撤销",
    redo: "重做",
    copy: "复制",
    save_as: "另存为…",
    pin_to_screen: "贴图",
    discard_changes: "关闭并放弃这些修改吗？",
    discard: "关闭",
    editor_open_failed: "无法打开这张图片进行标注。",
    png_image: "PNG 图片",
    save_failed: "文件没能保存。",
    grab_failed: "没能截取屏幕。",
    no_text_recognition: "Linux 版暂时不能识别图片中的文字。",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_is_there_in_both_languages() {
        for shots in [SHOTS_ENGLISH, SHOTS_CHINESE] {
            let texts = [
                shots.take_screenshot,
                shots.editor_title,
                shots.color,
                shots.width,
                shots.undo,
                shots.redo,
                shots.copy,
                shots.save_as,
                shots.pin_to_screen,
                shots.discard_changes,
                shots.discard,
                shots.editor_open_failed,
                shots.png_image,
                shots.save_failed,
                shots.grab_failed,
                shots.no_text_recognition,
            ];
            assert!(
                texts
                    .iter()
                    .chain(&shots.tools)
                    .all(|text| !text.is_empty())
            );
        }
        assert_ne!(SHOTS_ENGLISH.tools, SHOTS_CHINESE.tools);
    }
}
