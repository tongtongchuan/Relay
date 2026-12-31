pub mod commands;
pub mod events;
pub mod export;
pub mod files;
pub mod i18n;
pub mod lifecycle;
pub(crate) mod startup;
pub mod state;
pub mod tray;

fn portable_file_name(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_control()
                || r#"<>:"/\|?*"#.contains(ch)
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                '_'
            } else {
                ch
            }
        })
        .collect()
}
