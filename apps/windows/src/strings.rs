//! The interface texts, in English and Simplified Chinese.

use cy_ffi::Language;

/// Every text the Windows shell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    /// Tray tooltip and window titles.
    pub app_name: &'static str,
    /// Tray menu: open the history.
    pub open_history: &'static str,
    /// Tray menu: take a screenshot.
    pub take_screenshot: &'static str,
    /// A pin's menu: copy the image.
    pub copy: &'static str,
    /// A pin's menu: close it.
    pub close: &'static str,
    /// A pin's menu: copy the text in the image.
    pub copy_text: &'static str,
    /// Text recognition found nothing.
    pub no_text_found: &'static str,
    /// Tray menu: pause for 15 minutes.
    pub pause_15: &'static str,
    /// Tray menu: pause for an hour.
    pub pause_60: &'static str,
    /// Tray menu: pause until resumed.
    pub pause_open: &'static str,
    /// Tray menu: resume recording.
    pub resume: &'static str,
    /// Tray menu: ignore the next copy.
    pub skip_next: &'static str,
    /// Tray menu: clear the history, pins kept.
    pub clear_history: &'static str,
    /// Tray menu: start Supercy when signing in to Windows.
    pub start_with_windows: &'static str,
    /// Tray menu: quit.
    pub quit: &'static str,
    /// Tray menu: the Settings submenu.
    pub settings: &'static str,
    /// Settings: follow the Windows display language.
    pub language_system: &'static str,
    /// Settings: paste after choosing.
    pub paste_automatically: &'static str,
    /// Settings: paste without formatting by default.
    pub paste_plain_by_default: &'static str,
    /// Settings: fuzzy search (with pinyin).
    pub search_fuzzy: &'static str,
    /// Settings: exact search.
    pub search_exact: &'static str,
    /// Settings: regular-expression search.
    pub search_regex: &'static str,
    /// Settings: mixed search.
    pub search_mixed: &'static str,
    /// Settings: the history shortcut (followed by the keys).
    pub shortcut: &'static str,
    /// The search field's placeholder.
    pub search: &'static str,
    /// An image row.
    pub image: &'static str,
    /// The history is empty or nothing matches.
    pub empty: &'static str,
    /// The window's key hints.
    pub hints: &'static str,
    /// The key hints while a snippet group is listed (after its name).
    pub snippet_hints: &'static str,
    /// The group made when text is first added to the snippets.
    pub default_group: &'static str,
    /// Text was added to a snippet group; `{}` is its name.
    pub added_to_group: &'static str,
    /// The shortcut in the settings is taken; `{}` is the shortcut used instead.
    pub shortcut_taken: &'static str,
    /// Opening the history failed; the reason follows.
    pub open_failed: &'static str,
}

const ENGLISH: Strings = Strings {
    app_name: "Supercy",
    open_history: "Open History",
    take_screenshot: "Take Screenshot",
    copy: "Copy",
    close: "Close",
    copy_text: "Copy Text",
    no_text_found: "No text was found in the image. Windows reads the languages installed under Settings → Time & language → Language.",
    pause_15: "Pause for 15 Minutes",
    pause_60: "Pause for 1 Hour",
    pause_open: "Pause Until Resumed",
    resume: "Resume Recording",
    skip_next: "Ignore Next Copy",
    clear_history: "Clear History (Keep Pins)",
    start_with_windows: "Start with Windows",
    quit: "Quit Supercy",
    settings: "Settings",
    language_system: "Language: Follow Windows",
    paste_automatically: "Paste After Choosing",
    paste_plain_by_default: "Paste Without Formatting by Default",
    search_fuzzy: "Search: Fuzzy (with Pinyin)",
    search_exact: "Search: Exact",
    search_regex: "Search: Regular Expression",
    search_mixed: "Search: Mixed",
    shortcut: "Shortcut",
    search: "Type to search",
    image: "Image",
    empty: "Nothing copied yet",
    hints: "Enter paste · Shift+Enter plain · Ctrl+Enter copy · Alt+P pin · Alt+T on screen · Alt+D to snippets · Ctrl+] snippets · Esc close",
    snippet_hints: "Enter paste · Ctrl+Enter copy · Alt+Backspace delete · Ctrl+[ Ctrl+] switch · Esc close",
    default_group: "Snippets",
    added_to_group: "Added to “{}” · Ctrl+] to see it",
    shortcut_taken: "The history shortcut is used by another app; Supercy uses {} instead.",
    open_failed: "Supercy could not open its history.",
};

const CHINESE: Strings = Strings {
    app_name: "Supercy",
    open_history: "打开历史",
    take_screenshot: "截图",
    copy: "复制",
    close: "关闭",
    copy_text: "复制文字",
    no_text_found: "图片中没有找到文字。Windows 只识别“设置 → 时间和语言 → 语言”里已安装的语言。",
    pause_15: "暂停 15 分钟",
    pause_60: "暂停 1 小时",
    pause_open: "暂停直到恢复",
    resume: "恢复记录",
    skip_next: "忽略下一次复制",
    clear_history: "清空历史（保留置顶）",
    start_with_windows: "开机时启动",
    quit: "退出 Supercy",
    settings: "设置",
    language_system: "语言：跟随 Windows",
    paste_automatically: "选中后直接粘贴",
    paste_plain_by_default: "默认粘贴为纯文本",
    search_fuzzy: "搜索：模糊（支持拼音）",
    search_exact: "搜索：精确",
    search_regex: "搜索：正则表达式",
    search_mixed: "搜索：混合",
    shortcut: "快捷键",
    search: "输入以搜索",
    image: "图片",
    empty: "还没有复制过内容",
    hints: "Enter 粘贴 · Shift+Enter 纯文本 · Ctrl+Enter 仅复制 · Alt+P 置顶 · Alt+T 贴到屏幕 · Alt+D 加入片段 · Ctrl+] 片段 · Esc 关闭",
    snippet_hints: "Enter 粘贴 · Ctrl+Enter 仅复制 · Alt+Backspace 删除 · Ctrl+[ Ctrl+] 切换 · Esc 关闭",
    default_group: "常用片段",
    added_to_group: "已加入“{}” · Ctrl+] 查看",
    shortcut_taken: "历史快捷键已被其他应用占用，Supercy 改用 {}。",
    open_failed: "Supercy 无法打开历史记录。",
};

impl Strings {
    /// The texts for the language setting; `system_is_chinese` decides "follow the system".
    #[must_use]
    pub fn for_language(language: Language, system_is_chinese: bool) -> &'static Self {
        match language {
            Language::SimplifiedChinese => &CHINESE,
            Language::System if system_is_chinese => &CHINESE,
            Language::English | Language::System => &ENGLISH,
        }
    }
}

/// Whether a Windows UI language id is Chinese (primary language `LANG_CHINESE`).
#[must_use]
pub fn is_chinese(language_id: u16) -> bool {
    language_id & 0x3FF == 0x04
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_setting_and_the_system_choose_the_texts() {
        assert_eq!(
            Strings::for_language(Language::English, true).quit,
            "Quit Supercy"
        );
        assert_eq!(
            Strings::for_language(Language::SimplifiedChinese, false).image,
            "图片"
        );
        assert_eq!(
            Strings::for_language(Language::System, true).search,
            "输入以搜索"
        );
        assert_eq!(
            Strings::for_language(Language::System, false).search,
            "Type to search"
        );
        assert!(is_chinese(0x0804) && is_chinese(0x0404));
        assert!(!is_chinese(0x0409));
    }

    #[test]
    fn both_languages_mark_where_the_shortcut_goes() {
        for strings in [&ENGLISH, &CHINESE] {
            assert_eq!(strings.shortcut_taken.matches("{}").count(), 1);
            assert_eq!(strings.added_to_group.matches("{}").count(), 1);
        }
    }
}
