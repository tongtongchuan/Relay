use crate::core::events::{AppNotification, NotificationKind};
use crate::core::model::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellLanguage {
    ZhCn,
    En,
}

pub fn resolve(language: Language) -> ShellLanguage {
    match language {
        Language::ZhCn => ShellLanguage::ZhCn,
        Language::En => ShellLanguage::En,
        Language::System => system_language(),
    }
}

pub fn system_language() -> ShellLanguage {
    if let Some(language) = native_system_locale()
        .as_deref()
        .and_then(language_from_locale)
    {
        return language;
    }
    ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .and_then(|value| language_from_locale(&value))
        .unwrap_or(ShellLanguage::En)
}

#[cfg(target_os = "windows")]
fn native_system_locale() -> Option<String> {
    const LOCALE_NAME_MAX_LENGTH: usize = 85;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(locale_name: *mut u16, locale_name_length: i32) -> i32;
    }

    let mut buffer = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: `buffer` is writable for the full LOCALE_NAME_MAX_LENGTH UTF-16 code units.
    let length =
        unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), LOCALE_NAME_MAX_LENGTH as i32) };
    let length = usize::try_from(length).ok()?;
    if length == 0 {
        return None;
    }
    let chars = length.saturating_sub(1).min(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..chars]))
}

#[cfg(not(target_os = "windows"))]
fn native_system_locale() -> Option<String> {
    None
}

fn language_from_locale(value: &str) -> Option<ShellLanguage> {
    let normalized = value.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized == "c" || normalized == "posix" {
        return None;
    }
    if normalized.starts_with("zh") {
        Some(ShellLanguage::ZhCn)
    } else {
        Some(ShellLanguage::En)
    }
}

pub fn catalog_open_error(
    language: ShellLanguage,
    path: &std::path::Path,
    error: &crate::core::errors::CoreError,
) -> String {
    let message = match language {
        ShellLanguage::ZhCn => {
            "Relay 无法打开 CODEX_HOME 或本地对话数据库。请选择其他目录或恢复默认设置。"
        }
        ShellLanguage::En => {
            "Relay could not open CODEX_HOME or the local conversation database. Choose another folder or restore the default."
        }
    };
    if error.code == crate::core::errors::codes::CODEX_HOME_INVALID
        && let Some(home) = &error.detail
    {
        return format!("{message}\n\n{home}");
    }
    let mut diagnostic = format!("{message}\n\n{}\n\n{}", path.display(), error.message);
    if let Some(detail) = &error.detail {
        diagnostic.push('\n');
        diagnostic.push_str(detail.trim());
    }
    diagnostic
}

pub fn show_relay_label(language: ShellLanguage) -> &'static str {
    match language {
        ShellLanguage::ZhCn => "显示主窗口",
        ShellLanguage::En => "Show Relay",
    }
}

pub fn quit_label(language: ShellLanguage) -> &'static str {
    match language {
        ShellLanguage::ZhCn => "退出",
        ShellLanguage::En => "Quit",
    }
}

pub fn tray_tooltip(language: ShellLanguage, pending: usize) -> String {
    if pending == 0 {
        return "Relay".to_string();
    }
    match language {
        ShellLanguage::ZhCn => format!("Relay — {pending} 个待处理请求"),
        ShellLanguage::En => format!("Relay — {pending} waiting for you"),
    }
}

/// How Codex begins its message when the connection breaks during an answer.
const CONNECTION_LOST: &str = "stream disconnected before completion: ";

pub fn notification_status(language: ShellLanguage, kind: NotificationKind) -> &'static str {
    match (language, kind) {
        (ShellLanguage::ZhCn, NotificationKind::Approval) => "需要审批",
        (ShellLanguage::ZhCn, NotificationKind::UserInput) => "需要你的输入",
        (ShellLanguage::ZhCn, NotificationKind::TurnCompleted) => "回合已完成",
        (ShellLanguage::ZhCn, NotificationKind::QueueCompleted) => "队列已完成",
        (ShellLanguage::ZhCn, NotificationKind::GoalCompleted) => "目标已完成",
        (ShellLanguage::ZhCn, NotificationKind::TurnFailed) => "回合失败",
        (ShellLanguage::En, _) => kind.label(),
    }
}

pub fn notification_copy(
    language: ShellLanguage,
    notification: &AppNotification,
) -> (String, String) {
    let fallback_title = notification.kind.label();
    let title = if notification.title == fallback_title {
        notification_status(language, notification.kind).to_owned()
    } else {
        notification.title.clone()
    };

    // The page shows the same text, see `src/lib/codexNotice.ts`.
    if notification.kind == NotificationKind::TurnFailed
        && let Some(reason) = notification.body.strip_prefix(CONNECTION_LOST)
    {
        let body = match language {
            ShellLanguage::ZhCn => format!("回答还没完成，连接就断开了：{reason}"),
            ShellLanguage::En => {
                format!("The connection was lost before the answer was complete: {reason}")
            }
        };
        return (title, body);
    }

    let body = match (language, notification.body.as_str()) {
        (ShellLanguage::ZhCn, "The turn failed.") => "回合失败。".to_string(),
        (ShellLanguage::ZhCn, "The goal was completed.") => "目标已完成。".to_string(),
        (ShellLanguage::ZhCn, "All queued messages finished.") => {
            "队列中的消息已全部处理。".to_string()
        }
        (ShellLanguage::ZhCn, "The turn finished.") => "回合已结束。".to_string(),
        (ShellLanguage::ZhCn, "Command approval requested") => "请求审批命令".to_string(),
        (ShellLanguage::ZhCn, "File change approval requested") => "请求审批文件改动".to_string(),
        (ShellLanguage::ZhCn, "Additional permissions requested") => "请求额外权限".to_string(),
        (ShellLanguage::ZhCn, "Codex is waiting for your answer") => {
            "Codex 正在等待你的回答".to_string()
        }
        (ShellLanguage::ZhCn, "MCP server requests input") => "MCP 服务器请求输入".to_string(),
        _ => notification.body.clone(),
    };

    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_error_includes_the_database_path_and_cause_in_both_languages() {
        let path = std::path::Path::new("data").join(crate::store::DATABASE_FILENAME);
        let error = crate::core::errors::CoreError::internal("Cannot open database")
            .with_detail("Permission denied");
        for language in [ShellLanguage::En, ShellLanguage::ZhCn] {
            let message = catalog_open_error(language, &path, &error);
            assert!(message.contains(&path.display().to_string()));
            assert!(message.contains(&error.message));
            assert!(message.contains("Permission denied"));
        }
    }

    #[test]
    fn resolves_chinese_and_neutral_locales() {
        assert_eq!(
            language_from_locale("zh_CN.UTF-8"),
            Some(ShellLanguage::ZhCn)
        );
        assert_eq!(language_from_locale("zh-TW"), Some(ShellLanguage::ZhCn));
        assert_eq!(language_from_locale("en_US.UTF-8"), Some(ShellLanguage::En));
        assert_eq!(language_from_locale("C"), None);
    }

    #[test]
    fn localizes_fallback_copy_but_preserves_thread_content() {
        let fallback = AppNotification {
            kind: NotificationKind::TurnCompleted,
            thread_id: "thread-1".to_string(),
            title: "Turn completed".to_string(),
            body: "The turn finished.".to_string(),
            request_id: None,
        };
        assert_eq!(
            notification_copy(ShellLanguage::ZhCn, &fallback),
            ("回合已完成".to_string(), "回合已结束。".to_string())
        );

        let lost = AppNotification {
            kind: NotificationKind::TurnFailed,
            thread_id: "thread-1".to_string(),
            title: "Fix build".to_string(),
            body: "stream disconnected before completion: error sending request".to_string(),
            request_id: None,
        };
        assert_eq!(
            notification_copy(ShellLanguage::ZhCn, &lost).1,
            "回答还没完成，连接就断开了：error sending request"
        );
        assert_eq!(
            notification_copy(ShellLanguage::En, &lost).1,
            "The connection was lost before the answer was complete: error sending request"
        );
        // The body of a completed turn is the answer itself.
        let answer = AppNotification {
            kind: NotificationKind::TurnCompleted,
            ..lost
        };
        assert_eq!(
            notification_copy(ShellLanguage::ZhCn, &answer).1,
            answer.body
        );

        let specific = AppNotification {
            kind: NotificationKind::Approval,
            thread_id: "thread-1".to_string(),
            title: "Fix build".to_string(),
            body: "cargo test".to_string(),
            request_id: Some("req-1".to_string()),
        };
        assert_eq!(
            notification_copy(ShellLanguage::ZhCn, &specific),
            ("Fix build".to_string(), "cargo test".to_string())
        );
    }
}
