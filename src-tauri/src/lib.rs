//! BRUTAL's native backend — the Rust replacement for electron/*.cjs.
//!
//! The renderer is unchanged: src/platform/tauri/ rebuilds the exact
//! `window.electronAPI` surface that electron/preload.cjs exposed, on top of
//! the commands and events registered here. Each module below is the port of
//! one Electron file (or a closely related group) and owns its own state, so
//! modules never reach into each other except through `paths`.
//!
//! Contract: command names are the preload method's IPC channel in snake_case
//! (`read-audio-file` → `read_audio_file`, `player:publish` → `player_publish`);
//! event names are kept byte-for-byte from Electron (`import-progress`,
//! `player:snapshot`, …). See src/platform/tauri/*.ts for the JS side.

pub mod paths; // resolveExistingPath (shared by media, library, remote)

pub mod media; // electron/localMediaProtocol.cjs + read/warm/check + cloudMounts.cjs
pub mod library; // dialogs + electron/folderWatcher.cjs + electron/scanMetadata.cjs
pub mod net; // electron/httpGet.cjs + electron/icyMetadata.cjs
pub mod drive; // electron/googleAuth.cjs + electron/googleDrive.cjs
pub mod remote; // electron/remoteServer.cjs + electron/remotePage.cjs
pub mod bus; // player bus, viz stream, drag session, popped-out windows (main.cjs)
pub mod update; // electron/autoUpdate.cjs
pub mod tags; // tag editor: read/write a file's tags (lofty)

pub fn run() {
    // Registered first, as the plugin requires. A second launch (Start menu,
    // shortcut) brings this window back and exits, instead of a second BRUTAL
    // that takes the next phone port and keeps its own copy of the library.
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            use tauri::Manager;
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init());
    // ── [ship] extra plugins go here ──
    // Driven from Rust by update.rs only; no JS permission is granted for
    // either plugin's own commands.
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    // ── end [ship] ──
    let builder = media::register_protocol(builder);

    builder
        .setup(|app| {
            media::setup(app)?;
            library::setup(app)?;
            net::setup(app)?;
            drive::setup(app)?;
            remote::setup(app)?;
            bus::setup(app)?;
            update::setup(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // [media]
            media::read_audio_file,
            media::warm_audio_file,
            media::check_paths_exist,
            media::detect_cloud_mounts,
            // end [media]
            // [library]
            library::select_music_folder,
            library::select_music_files,
            library::select_video_folder,
            library::scan_metadata,
            library::watch_folders,
            tags::read_tags,
            tags::write_tags,
            tags::fetch_cover,
            // end [library]
            // [net]
            net::http_get_json,
            net::station_metadata,
            // end [net]
            // [drive]
            drive::drive_status,
            drive::drive_set_credentials,
            drive::drive_connect,
            drive::drive_disconnect,
            drive::drive_forget,
            drive::drive_list,
            drive::drive_download,
            drive::drive_download_dir,
            // end [drive]
            // [remote]
            remote::remote_start,
            remote::remote_stop,
            remote::remote_status,
            remote::remote_set_library,
            remote::remote_set_videos,
            remote::remote_push_state,
            remote::remote_devices,
            remote::remote_trust,
            remote::remote_kick,
            // end [remote]
            // [bus]
            bus::player_publish,
            bus::player_progress,
            bus::player_command,
            bus::player_request_snapshot,
            bus::viz_subscribe,
            bus::viz_unsubscribe,
            bus::viz_frame,
            bus::viz_listen,
            bus::viz_unlisten,
            bus::dnd_begin,
            bus::dnd_end,
            bus::dnd_request,
            bus::window_open,
            bus::window_close,
            bus::window_request_list,
            bus::window_dock,
            // end [bus]
            // [ship]
            update::update_check,
            update::update_install,
            // end [ship]
        ])
        .build(tauri::generate_context!())
        .expect("error while building BRUTAL")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // Mirrors main.cjs 'before-quit': release watchers, stop the server.
                library::shutdown(app);
                remote::shutdown(app);
                // Last: installing a downloaded update exits the process.
                update::shutdown(app);
            }
        });
}
