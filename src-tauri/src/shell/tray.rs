use tauri::{
    App, AppHandle, Manager, Runtime,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};

use crate::core::model::Language;

use super::{
    i18n::{self, ShellLanguage},
    lifecycle::{request_app_quit, show_main_window},
    state::AppState,
};

pub const TRAY_ID: &str = "relay-tray";
const MENU_SHOW: &str = "relay.show";
const MENU_QUIT: &str = "relay.quit";

pub fn setup_tray(app: &mut App) -> tauri::Result<()> {
    let language = *app.state::<AppState>().language.read();
    let menu = build_menu(app, language)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip(i18n::tray_tooltip(language, 0))
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_SHOW => show_main_window(app),
            MENU_QUIT => request_app_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;

    let state = app.state::<AppState>().inner().clone();
    let app_handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(settings) = state.core.get_settings().await {
            set_tray_language(&app_handle, &state, settings.language);
        }
    });
    Ok(())
}

fn build_menu<R: Runtime, M: Manager<R>>(
    manager: &M,
    language: ShellLanguage,
) -> tauri::Result<Menu<R>> {
    let show_item = MenuItem::with_id(
        manager,
        MENU_SHOW,
        i18n::show_relay_label(language),
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(
        manager,
        MENU_QUIT,
        i18n::quit_label(language),
        true,
        None::<&str>,
    )?;
    Menu::with_items(manager, &[&show_item, &quit_item])
}

pub fn set_tray_language<R: Runtime>(app: &AppHandle<R>, state: &AppState, language: Language) {
    let resolved = i18n::resolve(language);
    if *state.language.read() == resolved {
        return;
    }
    *state.language.write() = resolved;
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    if let Ok(menu) = build_menu(app, resolved) {
        let _ = tray.set_menu(Some(menu));
    }
    let pending: usize = state.pending_counts.read().values().sum();
    update_tray_badge(app, pending);
}

pub fn update_tray_badge<R: Runtime>(app: &AppHandle<R>, pending: usize) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let language = *app.state::<AppState>().language.read();
    let _ = tray.set_tooltip(Some(i18n::tray_tooltip(language, pending)));
    apply_platform_badge(app, &tray, pending);
}

#[cfg(target_os = "macos")]
fn apply_platform_badge<R: Runtime>(_app: &AppHandle<R>, tray: &TrayIcon<R>, pending: usize) {
    let title = (pending > 0).then(|| pending.min(99).to_string());
    let _ = tray.set_title(title);
}

#[cfg(not(target_os = "macos"))]
fn apply_platform_badge<R: Runtime>(app: &AppHandle<R>, tray: &TrayIcon<R>, pending: usize) {
    let _ = tray.set_title(Option::<String>::None);
    let Some(base) = app.default_window_icon() else {
        return;
    };
    if pending == 0 {
        let _ = tray.set_icon(Some(base.clone()));
        return;
    }
    if let Some(rgba) = draw_badge_rgba(base.rgba(), base.width(), base.height()) {
        let image = tauri::image::Image::new_owned(rgba, base.width(), base.height());
        let _ = tray.set_icon(Some(image));
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn draw_badge_rgba(base: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width < 16 || height < 16 || base.len() != expected {
        return None;
    }
    let short = width.min(height);
    let radius = (short / 6).max(3) as i32;
    let border = (short / 18).max(1) as i32;
    let outer = radius + border;
    let margin = border + 1;
    let cx = width.saturating_sub((outer + margin) as u32) as i32;
    let cy = (outer + margin).min(height.saturating_sub((outer + margin) as u32) as i32);
    let mut pixels = base.to_vec();

    for y in (cy - outer).max(0)..=(cy + outer).min(height as i32 - 1) {
        for x in (cx - outer).max(0)..=(cx + outer).min(width as i32 - 1) {
            let dx = x - cx;
            let dy = y - cy;
            let distance = dx * dx + dy * dy;
            if distance > outer * outer {
                continue;
            }
            let color = if distance <= radius * radius {
                [239, 68, 68]
            } else {
                [255, 255, 255]
            };
            let index = ((y as usize) * (width as usize) + (x as usize)) * 4;
            pixels[index..index + 3].copy_from_slice(&color);
            pixels[index + 3] = 255;
        }
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_red_badge_without_changing_dimensions() {
        let base = vec![0u8; 32 * 32 * 4];
        let badged = draw_badge_rgba(&base, 32, 32).expect("badge");
        assert_eq!(badged.len(), base.len());

        let center = (8 * 32 + 24) * 4;
        assert_eq!(&badged[center..center + 4], &[239, 68, 68, 255]);
        assert_eq!(&badged[0..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn rejects_invalid_icon_buffers() {
        assert!(draw_badge_rgba(&[0; 4], 32, 32).is_none());
        assert!(draw_badge_rgba(&[], 8, 8).is_none());
    }
}
