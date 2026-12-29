mod adb;
mod apps;
mod config;
mod deskbar;
mod diag;
mod display;
mod embed;
mod files;
mod gestures;
mod hotkeys;
mod notifications;
mod phonelink;
mod pmos;
mod pointer_shape;
mod projection;
mod quit;
mod remote;
mod remote_desktop;
mod remote_usb;
mod scrcpy;
mod send;
mod shell;
mod store;
mod tether;
mod transfer;
mod tray;
mod wireless;
mod wm;

/// One phone app's window and nothing else, for trying it by hand —
/// examples/app_window.rs. Not part of the app.
#[cfg(windows)]
#[doc(hidden)]
pub fn app_window_probe(serial: &str, socket: &str, pkg: &str, label: &str, icon_png: Option<Vec<u8>>) -> Result<(), String> {
    apps::probe(serial, socket, pkg, label, icon_png)
}

/// The other program of this crate (src/screen.rs): a phone's own screen in a
/// window, without the app. It ends the program itself.
pub fn screen() -> ! {
    #[cfg(any(windows, target_os = "macos"))]
    {
        apps::screen::leave(apps::screen::main())
    }
    // A Linux computer has scrcpy's window, as it has for the phone's apps.
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::process::exit(3)
    }
}

/// `ssh-proxy`: when ssh runs this binary as a phone's ProxyCommand, that is
/// all it is — see remote::run_cli. `Some(exit code)` when it was that.
pub fn remote_cli() -> Option<i32> {
    remote::run_cli()
}

/// `--game-controls`: the window of a phone's own screen has this program show
/// the page to set up a game's controls, and that is all this run is — see
/// apps/game/apart.rs. `Some(exit code)` when it was that.
pub fn game_page() -> Option<i32> {
    apps::game::apart::is_asked_for().then(|| apps::game::apart::run(context()))
}

/// The app's settings, its page and its icons, as they were built in (tauri.conf.json).
fn context() -> tauri::Context {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    store::tie_adb_to_this_app();
    // A phone app opened at start (a pinned taskbar button) is timed from here.
    apps::note_start();
    let mut builder = tauri::Builder::default();

    // The Mac App Store edition has no single-instance plugin: the plugin's
    // socket lives in /tmp, which the sandbox does not let the app write, and
    // LaunchServices already keeps an app that is opened again to one copy
    // (store.rs).
    #[cfg(desktop)]
    {
        if !store::sandboxed() {
            // note: no window-state plugin — the launcher window is a fixed-size
            // status surface; tauri.conf.json is the single source of truth.
            builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
                // "Quit" in the menu of the icon by the clock.
                if argv.iter().any(|a| a == "--quit") {
                    return quit::asked_by_the_tray(app);
                }
                // A phone app pinned to the taskbar, clicked: its window, not this one.
                if apps::open_from_args(app, &argv) {
                    return;
                }
                // This app started again by hand: its window — shown, if a pinned
                // app started this run without it (apps/pin.rs).
                apps::pin::show_main(app);
            }));
        }
    }

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_os::init())
        .plugin(store::plugin())
        // Every step of a launch is written to disk — see diag.rs for why the
        // plugin's defaults (40 KB, keep one, no adb/scrcpy detail) left a
        // failed connection with nothing to look at.
        .plugin(diag::log_plugin())
        .manage(scrcpy::MirrorState::default())
        .invoke_handler(tauri::generate_handler![
            adb::adb_version,
            adb::adb_devices,
            adb::adb_list_devices,
            adb::adb_list_apps,
            adb::adb_launch_on_display,
            adb::adb_prepare_desktop,
            adb::adb_end_desktop,
            adb::adb_reboot,
            adb::adb_connect,
            adb::adb_start_launcher,
            // The way back out of a fullscreen window on a phone that cannot
            // draw a titlebar to close it with.
            wm::desktop_home,
            wm::desktop_close_top,
            wireless::wireless_support,
            wireless::wireless_go_wireless,
            wireless::wireless_discover,
            wireless::wireless_pair,
            wireless::wireless_qr_begin,
            wireless::wireless_qr_poll,
            wireless::wireless_qr_cancel,
            wireless::wireless_known,
            wireless::wireless_forget,
            wireless::wireless_reconnect_known,
            wireless::wireless_disconnect,
            projection::projection_support,
            projection::projection_open_settings,
            projection::projection_install_receiver,
            projection::projection_install_command,
            scrcpy::start_mirror,
            scrcpy::stop_mirror,
            scrcpy::focus_session,
            scrcpy::list_mirror_sessions,
            embed::embed_session,
            embed::move_session,
            embed::set_session_visible,
            embed::raise_session,
            diag::diag_collect,
            diag::diag_log_path,
            diag::diag_reveal,
            remote::remote_phones,
            remote::remote_pair_code,
            remote::remote_pair_usb,
            remote::remote_desktop_phone,
            remote::remote_usb_status,
            remote::remote_forget,
            remote::remote_probe,
            remote::remote_open_terminal,
            remote::remote_open_vscode,
            remote_desktop::remote_open_desktop,
            remote_desktop::remote_desktop_connect,
            remote_desktop::remote_desktop_put,
            remote_desktop::remote_desktop_put_cancel,
            remote_desktop::remote_desktop_inbox,
            remote_desktop::remote_desktop_stream,
            remote_desktop::remote_open_phone,
            remote_desktop::remote_phone_view_set,
            remote_desktop::remote_phone_stream,
            remote_desktop::remote_desktop_reveal,
            remote_usb::remote_desktop_usb,
            phonelink::phonelink_state,
            phonelink::phonelink_on,
            phonelink::phonelink_off,
            phonelink::phonelink_on_loan,
            phonelink::phonelink_dismiss,
            phonelink::phonelink_forget,
            phonelink::phonelink_open,
            pmos::pmos_status,
            pmos::pmos_pair,
            pmos::pmos_forget,
            pmos::pmos_open,
            pmos::pmos_close,
            pmos::pmos_session,
            pmos::pmos_window_link,
            pmos::pmos_put,
            pmos::pmos_put_cancel,
            pmos::pmos_apps,
            pmos::pmos_open_app,
            pmos::pmos_app_windows,
            apps::apps_prepare,
            apps::apps_drop,
            apps::apps_list,
            apps::apps_open,
            apps::apps_windows,
            apps::apps_close,
            apps::apps_startup,
            apps::apps_pending,
            apps::apps_clipboard_files,
            apps::apps_paste,
            apps::game::editor::game_editor_load,
            apps::game::editor::game_still,
            apps::game::editor::game_warned,
            apps::game::editor::game_save,
            apps::game::editor::game_export,
            apps::game::editor::game_import,
            apps::game::editor::game_reveal,
            notifications::notifications_state,
            notifications::notifications_apps,
            notifications::notifications_set,
            notifications::notifications_mute,
            notifications::notifications_test,
            notifications::notifications_fix,
            notifications::notifications_counts,
            // Send to computer, the Photos tab and Keep a copy (send/).
            send::send_state,
            send::send_set,
            send::send_setup,
            send::inbox::send_recent,
            send::inbox::send_clear,
            send::inbox::send_act,
            send::photos_watch,
            send::photos::photos_list,
            send::photos::photos_older,
            send::photos::photos_thumb,
            send::photos::photos_act,
            send::keep::keep_state,
            send::keep::keep_set,
            send::keep::keep_choose,
            send::keep::keep_show,
            quit::app_close_seen,
            quit::app_close_answer,
            tray::tray_state,
            tray::tray_stays,
            tray::tray_files,
            tray::phone_screen,
            // The Internet tab: this computer online through the phone (src/tether).
            tether::net_status,
            tether::net_start,
            tether::net_stop,
            tether::net_put_back,
            tether::net_keep_proxy,
            tether::net_repoint,
            tether::net_app,
            tether::net_icon,
            tether::net_sites,
            tether::net_search,
            tether::net_clear,
            tether::net_settings,
            tether::net_set_settings,
            tether::net_blocks,
            tether::net_block,
            tether::net_unblock,
            tether::net_speed_test,
            tether::net_phone_settings,
            tether::net_usb_tethering,
            tether::net_network,
            tether::net_usb_problem,
            tether::net_open_device_manager,
            tether::net_every_again,
            tether::net_every_blips,
            tether::net_every_start
        ])
        .on_window_event(|window, event| match event {
            // The main window's close is the app's: it asks first when that
            // would end a desktop or a phone app's window (quit.rs).
            tauri::WindowEvent::CloseRequested { api, .. } => quit::close_requested(window, api),
            // A phone's desktop window takes its local port and its tunnel with it.
            tauri::WindowEvent::Destroyed => {
                remote_desktop::window_closed(window.label());
                phonelink::window_closed(tauri::Manager::app_handle(window), window.label());
                pmos::window_closed(window.label());
            }
            _ => {}
        })
        .setup(|app| {
            let argv: Vec<String> = std::env::args().collect();
            // Meant for a run that had just ended by itself: nothing to quit, and nothing to start.
            if argv.iter().any(|a| a == "--quit") {
                std::process::exit(0);
            }
            // The window, made first and shown at once — unless a pinned phone
            // app started this run: then that app's window is all there is to
            // see, and this one waits until it is wanted (apps/pin.rs).
            apps::pin::start(&app.handle().clone(), &argv)?;
            diag::log_startup(&app.handle().clone());
            // The desktop's window is opened at the exact size of its content,
            // which on a Mac means knowing the title bar above it — and AppKit
            // only answers that on this thread.
            display::measure_window_frame();
            // Each paired phone's ProxyCommand names this binary by path, and
            // an update or a move changes that path. Rewritten on every start
            // so `ssh <phone>` follows the app wherever it is.
            remote::refresh_ssh_files();
            // Before anything else touches the pad: if a previous run was
            // killed mid-session it left the host's own touchpad gestures
            // stood down, and this is the pass that gives them back.
            gestures::restore_host_settings(&app.handle().clone());
            // Started from a phone app pinned to the taskbar or the Dock: that app's window.
            apps::open_at_startup(&app.handle().clone(), &argv);
            // The phone's notifications as this computer's own, for every phone
            // that is attached while they are on.
            notifications::start(&app.handle().clone());
            // Send to computer and the photos: each attached phone's link, while something wants it.
            send::start(&app.handle().clone());
            phonelink::start(&app.handle().clone());
            // The Internet tab's settings and blocks, and a proxy setting a
            // previous run left pointing at a relay that is no longer there.
            tether::init(&app.handle().clone());
            // "Quit" in the menu bar's icon is for this app as well.
            #[cfg(target_os = "macos")]
            tray::hear_quit(app.handle());
            // An icon that is by the clock is this copy's from now on.
            #[cfg(windows)]
            tray::renew(app.handle());
            Ok(())
        })
        .build(context())
        .expect("error while running tauri application")
        .run(|app, event| match event {
            // A phone app kept in the Dock, clicked: the URL it hands this app (apps/pin.rs).
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => apps::open_from_urls(app, urls.iter().map(|u| u.as_str())),
            // This app's own Dock icon: its window, if a pinned app started this run without it.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => apps::pin::reopened(app),
            tauri::RunEvent::Exit => {
                log::info!("── application exiting ──");
                // On a Mac quitting is for everything, and closing the window is
                // what leaves the icon: ⌘Q takes the icon along (quit.rs).
                #[cfg(target_os = "macos")]
                if !quit::decided() {
                    tray::leave(app);
                }
                // This computer's own proxy setting back before anything else:
                // every app on it is online through the phone until it is.
                tether::shutdown();
                // Nothing ends the run a second time as its windows close below.
                apps::pin::exiting();
                // The phone's toasts first: nothing can act on them once this has gone.
                notifications::stop();
                // What is on its way from a phone stops, its part and reservation removed.
                send::stop();
                phonelink::stop();
                // Every phone app's window closes first, each app back on its
                // phone at once — before the seconds the desktop's undo takes.
                apps::shutdown(app);
                scrcpy::kill_all(app);
                // The reader owns a host-wide subscription and, on Windows, a
                // registry change: neither may outlive the process, and the
                // session's stop flag alone would race us to the door.
                gestures::stop_engine();
                gestures::restore_host_settings(app);
                // A keyboard hook must not outlive the process that owns its
                // callback, and on macOS neither must an event tap.
                hotkeys::stop_engine();
                // A bound listener must not outlive the process either, and
                // the per-session stop flag alone races us to the door: the
                // accept thread only observes it once per 200ms poll.
                files::shutdown_all();
                // Each open desktop window holds the phone awake; say goodbye.
                remote_desktop::close_all();
                pmos::close_all();
            }
            _ => {}
        });
}
