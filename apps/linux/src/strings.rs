//! The interface texts, in English and Simplified Chinese.

mod shots;
mod sync;

use cy_ffi::Language;

pub use shots::ShotStrings;
pub use sync::SyncStrings;

/// Every text the Linux shell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    /// Tray title and window titles.
    pub app_name: &'static str,
    /// Tray menu: open the history.
    pub open_history: &'static str,
    /// Tray menu: pause recording.
    pub pause: &'static str,
    /// Tray menu: resume recording.
    pub resume: &'static str,
    /// Tray menu: clear the history, pins kept.
    pub clear_history: &'static str,
    /// Asked before clearing.
    pub clear_question: &'static str,
    /// The button that clears.
    pub clear: &'static str,
    /// Dialog button.
    pub cancel: &'static str,
    /// Dialog button.
    pub ok: &'static str,
    /// Tray menu: the preferences submenu.
    pub preferences: &'static str,
    /// Preferences: the language group.
    pub language: &'static str,
    /// Preferences: follow the system language.
    pub language_system: &'static str,
    /// Preferences: paste into the app in front after choosing.
    pub paste_automatically: &'static str,
    /// Preferences: paste without formatting unless Shift says otherwise.
    pub paste_plain_by_default: &'static str,
    /// Preferences: the search group.
    pub search: &'static str,
    /// Search modes.
    pub search_fuzzy: &'static str,
    /// Search modes.
    pub search_exact: &'static str,
    /// Search modes.
    pub search_regex: &'static str,
    /// Search modes.
    pub search_mixed: &'static str,
    /// Preferences: the shortcut that opens the history.
    pub shortcut: &'static str,
    /// Preferences: start Supercy at login.
    pub start_at_login: &'static str,
    /// Tray menu: quit.
    pub quit: &'static str,
    /// A row that is an image, followed by its size.
    pub image: &'static str,
    /// The search field's placeholder.
    pub search_placeholder: &'static str,
    /// The keys of the history window, under the list.
    pub hints: &'static str,
    /// The history is empty.
    pub empty: &'static str,
    /// The key hints while a snippet group is listed (after its name).
    pub snippet_hints: &'static str,
    /// The group made when text is first added to the snippets.
    pub default_group: &'static str,
    /// Text was added to a snippet group; `{}` is its name.
    pub added_to_group: &'static str,
    /// An app was added to the ignore list; `{}` is its name.
    pub app_ignored: &'static str,
    /// Preferences: the ignored apps, each ticked; choosing one records it again.
    pub ignored_apps: &'static str,
    /// Shown on Wayland, then Supercy quits.
    pub x11_only: &'static str,
    /// The history could not be opened; the reason follows.
    pub open_failed: &'static str,
    /// What to check when the Secret Service failed.
    pub keyring_hint: &'static str,
    /// The shortcut in the settings is taken: `{}` is it, then `{}` the one used instead.
    pub shortcut_taken: &'static str,
    /// No shortcut could be grabbed at all.
    pub no_shortcut: &'static str,
    /// Closes a window.
    pub close: &'static str,
    /// The texts of sync.
    pub sync: SyncStrings,
    /// The texts of screenshots, the editor and pins.
    pub shots: ShotStrings,
}

const ENGLISH: Strings = Strings {
    app_name: "Supercy",
    open_history: "Open History",
    pause: "Pause Recording",
    resume: "Resume Recording",
    clear_history: "Clear History…",
    clear_question: "Clear the history? Pinned items are kept.",
    clear: "Clear",
    cancel: "Cancel",
    ok: "OK",
    preferences: "Preferences",
    language: "Language",
    language_system: "System Language",
    paste_automatically: "Paste Automatically",
    paste_plain_by_default: "Paste as Plain Text by Default",
    search: "Search",
    search_fuzzy: "Fuzzy",
    search_exact: "Exact",
    search_regex: "Regular Expression",
    search_mixed: "Mixed",
    shortcut: "Shortcut",
    start_at_login: "Start at Login",
    quit: "Quit Supercy",
    image: "Image",
    search_placeholder: "Search",
    hints: "Enter paste · Shift+Enter plain text · Ctrl+Enter copy only · Alt+P pin · \
            Alt+T on screen · Ctrl+E annotate · Alt+Backspace delete · Alt+D to snippets · \
            Ctrl+] snippets · Esc close",
    empty: "Nothing copied yet.",
    snippet_hints: "Enter paste · Ctrl+Enter copy · Alt+Backspace delete · Ctrl+[ Ctrl+] switch · \
                    Esc close",
    default_group: "Snippets",
    added_to_group: "Added to “{}” · Ctrl+] to see it",
    app_ignored: "Copies from {} are no longer recorded. Preferences → Ignored Apps lists them.",
    ignored_apps: "Ignored Apps (choose to record again)",
    x11_only: "Supercy for Linux works in X11 sessions only for now. Choose an X11 session \
               on the login screen (for example “GNOME on Xorg” or “Plasma (X11)”) to use it.",
    open_failed: "Supercy could not open its history.",
    keyring_hint: "Supercy keeps the key of its encrypted history in the Secret Service \
                   (GNOME Keyring, KWallet or KeePassXC). Make sure one is running and \
                   unlocked, then start Supercy again.",
    shortcut_taken: "The shortcut {} is used by another app; the history opens with {} instead.",
    no_shortcut: "No shortcut could be registered; open the history from the tray icon.",
    close: "Close",
    sync: sync::SYNC_ENGLISH,
    shots: shots::SHOTS_ENGLISH,
};

const CHINESE: Strings = Strings {
    app_name: "Supercy",
    open_history: "打开历史",
    pause: "暂停记录",
    resume: "恢复记录",
    clear_history: "清空历史…",
    clear_question: "清空历史吗？已置顶的条目会保留。",
    clear: "清空",
    cancel: "取消",
    ok: "好",
    preferences: "偏好设置",
    language: "语言",
    language_system: "跟随系统",
    paste_automatically: "选择后自动粘贴",
    paste_plain_by_default: "默认粘贴为纯文本",
    search: "搜索方式",
    search_fuzzy: "模糊",
    search_exact: "精确",
    search_regex: "正则表达式",
    search_mixed: "混合",
    shortcut: "快捷键",
    start_at_login: "登录时启动",
    quit: "退出 Supercy",
    image: "图片",
    search_placeholder: "搜索",
    hints: "回车 粘贴 · Shift+回车 纯文本 · Ctrl+回车 仅复制 · Alt+P 置顶 · Alt+T 贴图 · \
            Ctrl+E 标注 · Alt+退格 删除 · Alt+D 加入片段 · Ctrl+] 片段 · Esc 关闭",
    empty: "还没有复制任何内容。",
    snippet_hints: "回车 粘贴 · Ctrl+回车 仅复制 · Alt+退格 删除 · Ctrl+[ Ctrl+] 切换 · Esc 关闭",
    default_group: "常用片段",
    added_to_group: "已加入“{}” · Ctrl+] 查看",
    app_ignored: "不再记录来自 {} 的复制。可在“偏好设置 → 忽略的应用”中查看。",
    ignored_apps: "忽略的应用（点选即恢复记录）",
    x11_only: "Supercy 的 Linux 版目前只支持 X11 会话。请在登录界面选择 X11 会话（例如\
               “GNOME on Xorg”或“Plasma (X11)”）后再使用。",
    open_failed: "Supercy 无法打开历史记录。",
    keyring_hint: "Supercy 把加密历史的密钥存放在 Secret Service（GNOME Keyring、KWallet 或 \
                   KeePassXC）中。请确认其中之一正在运行并已解锁，然后重新启动 Supercy。",
    shortcut_taken: "快捷键 {} 已被其他应用占用，改用 {} 打开历史。",
    no_shortcut: "无法注册任何快捷键，请从托盘图标打开历史。",
    close: "关闭",
    sync: sync::SYNC_CHINESE,
    shots: shots::SHOTS_CHINESE,
};

impl Strings {
    /// The texts for `language`; `system_is_chinese` decides for the system language.
    #[must_use]
    pub fn for_language(language: Language, system_is_chinese: bool) -> &'static Self {
        let chinese = match language {
            Language::SimplifiedChinese => true,
            Language::English => false,
            Language::System => system_is_chinese,
        };
        if chinese { &CHINESE } else { &ENGLISH }
    }

    /// The notice that `taken` is used elsewhere and `used` opens the history instead.
    #[must_use]
    pub fn shortcut_taken_notice(&self, taken: &str, used: &str) -> String {
        self.shortcut_taken
            .replacen("{}", taken, 1)
            .replacen("{}", used, 1)
    }
}

/// Whether the locale in these environment variables (`var` reads one) is Chinese: the first
/// of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set decides, as for gettext.
#[must_use]
pub fn system_is_chinese(var: impl Fn(&str) -> Option<String>) -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| var(name).filter(|value| !value.is_empty()))
        .is_some_and(|locale| locale.to_ascii_lowercase().starts_with("zh"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locale(vars: &[(&str, &str)]) -> bool {
        system_is_chinese(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn the_language_setting_or_the_locale_decides() {
        assert_eq!(
            Strings::for_language(Language::SimplifiedChinese, false).open_history,
            "打开历史"
        );
        assert_eq!(
            Strings::for_language(Language::English, true).open_history,
            "Open History"
        );
        assert_eq!(
            Strings::for_language(Language::System, true).quit,
            "退出 Supercy"
        );
        assert!(locale(&[("LANG", "zh_CN.UTF-8")]));
        assert!(!locale(&[
            ("LC_ALL", "en_US.UTF-8"),
            ("LANG", "zh_CN.UTF-8")
        ]));
        assert!(locale(&[
            ("LC_ALL", ""),
            ("LC_MESSAGES", "zh_TW"),
            ("LANG", "C")
        ]));
        assert!(!locale(&[]));
    }

    #[test]
    fn notices_name_both_shortcuts() {
        let english = Strings::for_language(Language::English, false);
        assert_eq!(
            english.shortcut_taken_notice("Shift+Super+V", "Ctrl+Alt+V"),
            "The shortcut Shift+Super+V is used by another app; the history opens with \
             Ctrl+Alt+V instead."
        );
        let chinese = Strings::for_language(Language::SimplifiedChinese, false);
        assert!(
            chinese
                .shortcut_taken_notice("A", "B")
                .contains("快捷键 A 已被")
        );
    }

    #[test]
    fn every_text_is_there_in_both_languages() {
        for strings in [&ENGLISH, &CHINESE] {
            let texts = [
                strings.open_history,
                strings.pause,
                strings.resume,
                strings.clear_history,
                strings.clear_question,
                strings.preferences,
                strings.hints,
                strings.x11_only,
                strings.keyring_hint,
                strings.no_shortcut,
            ];
            assert!(texts.iter().all(|text| !text.is_empty()));
            assert_eq!(strings.shortcut_taken.matches("{}").count(), 2);
            assert_eq!(strings.added_to_group.matches("{}").count(), 1);
            assert_eq!(strings.app_ignored.matches("{}").count(), 1);
            assert!(!strings.snippet_hints.is_empty() && !strings.default_group.is_empty());
        }
    }
}
