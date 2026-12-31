use std::sync::{Arc, atomic::Ordering};

#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use tauri::Manager;
use tauri_specta::{Builder, collect_commands, collect_events};

pub mod codex;
pub mod core;
pub mod logging;
pub mod shell;
pub mod store;

use crate::core::events::CoreEvent;
use crate::core::relay::RelayCore;
use crate::shell::state::AppState;

pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .dangerously_cast_bigints_to_number()
        .constant("MAX_INPUT_CHARS", core::references::MAX_INPUT_CHARS as u32)
        .constant("REFERENCE_LANGUAGE", core::references::REFERENCE_LANGUAGE)
        .constant("REFERENCE_HEADERS", core::references::reference_headers())
        .constant("SEARCH_PAGE_SIZE", core::search::SEARCH_PAGE_SIZE)
        .constant("FIND_PAGE_SIZE", core::search::FIND_PAGE_SIZE)
        .constant(
            "TEMPORARY_PLAN_PREFIX",
            core::history::TEMPORARY_PLAN_PREFIX,
        )
        .commands(collect_commands![
            shell::commands::app_info,
            shell::commands::codex_probe,
            shell::commands::projects_list,
            shell::commands::projects_add,
            shell::commands::projects_rename,
            shell::commands::projects_remove,
            shell::commands::projects_update_settings,
            shell::commands::sessions_get,
            shell::commands::resolve_target,
            shell::commands::sessions_list,
            shell::commands::thread_unsent,
            shell::commands::recover_unsent,
            shell::commands::drafts_list_targets,
            shell::commands::reading_save,
            shell::commands::drafts_hold,
            shell::commands::drafts_held,
            shell::commands::drafts_discard_held,
            shell::commands::drafts_get,
            shell::commands::drafts_save,
            shell::commands::drafts_clear,
            shell::commands::thread_open,
            shell::commands::thread_read_archived,
            shell::commands::search_conversations,
            shell::commands::search_index,
            shell::commands::local_messages,
            shell::commands::thread_find,
            shell::commands::thread_history,
            shell::commands::reference_messages,
            shell::commands::reference_preview,
            shell::commands::reference_links,
            shell::export::thread_export,
            shell::commands::thread_start,
            shell::commands::thread_resync,
            shell::commands::thread_submit_draft,
            shell::commands::delivery_receipts,
            shell::commands::delivery_resolve,
            shell::commands::thread_queue_pause,
            shell::commands::thread_queue_resume,
            shell::commands::thread_queue_remove,
            shell::commands::thread_interrupt,
            shell::commands::thread_set_options,
            shell::commands::thread_rename,
            shell::commands::sidebar_change,
            shell::commands::thread_archive,
            shell::commands::thread_unarchive,
            shell::commands::thread_delete,
            shell::commands::trash_candidate,
            shell::commands::directory_relocate,
            shell::commands::thread_cleanup_missing,
            shell::commands::thread_fork,
            shell::commands::thread_set_goal,
            shell::commands::thread_set_goal_paused,
            shell::commands::thread_clear_goal,
            shell::commands::subagent_open,
            shell::commands::pending_respond,
            shell::commands::codex_defaults,
            shell::commands::models_list,
            shell::commands::collaboration_modes_list,
            shell::commands::composer_inspect,
            shell::commands::files_search,
            shell::commands::settings_get,
            shell::commands::settings_update,
            shell::commands::attachment_save,
            shell::commands::dialog_pick_directory,
            shell::files::images::attachment_add,
            shell::files::images::image_preview,
            shell::files::shell_open_file,
            shell::commands::shell_open_path,
            shell::commands::shell_open_url,
            shell::commands::updater_check,
            shell::commands::updater_install,
            shell::commands::app_has_queue,
            shell::commands::app_restart,
            shell::commands::app_confirm_quit,
            shell::commands::app_set_active_thread,
        ])
        .events(collect_events![CoreEvent])
}

pub fn run() {
    let builder = specta_builder();
    #[cfg(debug_assertions)]
    {
        let bindings_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/ipc/bindings.ts");
        if let Err(error) = builder.export(Typescript::default(), bindings_path) {
            log::warn!("Could not export TypeScript IPC bindings: {error}");
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            shell::lifecycle::show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;

            let app_data_dir = app.path().app_data_dir()?;
            let log_dir = app_data_dir.join("logs");
            logging::init(log_dir.join("relay.log"));

            match RelayCore::open_desktop(&app_data_dir, store::home::Selection::Saved) {
                Ok(core) => start_services(app.handle(), core, app_data_dir)?,
                Err(error) => shell::startup::recover(app.handle().clone(), app_data_dir, error),
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Relay");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            // Programmatic exits (including app.restart after an update) carry an explicit
            // exit code and must not be treated as a user quit request.
            if code.is_some() {
                return;
            }
            let Some(state) = app_handle.try_state::<AppState>() else {
                return;
            };
            if !state.quitting.load(Ordering::SeqCst) {
                api.prevent_exit();
                shell::lifecycle::request_app_quit(app_handle);
            }
        }
    });
}

fn start_services(
    app: &tauri::AppHandle,
    core: RelayCore,
    data: std::path::PathBuf,
) -> tauri::Result<()> {
    let core = Arc::new(core);
    app.manage(AppState::new(core.clone(), data));
    shell::tray::setup_tray(app)?;
    shell::lifecycle::install_close_handler(app);
    shell::events::register_notification_actions(app);
    shell::events::spawn_event_bridge(app.clone());
    tauri::async_runtime::spawn(async move {
        core.bootstrap().await;
        core.run_search_index().await;
    });
    Ok(())
}
