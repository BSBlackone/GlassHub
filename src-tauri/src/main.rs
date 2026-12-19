// GlassHub – az összes Glass alkalmazás egyetlen programban (Tauri + Rust)
// Részek: GlassShare (képernyőmegosztás + távvezérlés), GlassCam (+Pro), GlassKey, GlassDownload.
// Minden rész a saját parancsait előtaggal kapja: s_ (Share), c_ (Cam), k_ (Key), d_ (Download), n_ (Notes), p_ (Splitter),
// ai_ (Studio), st_ (Status), f_ (FPS), l_ (Library), cl_ (Cleaner), dr_ (Driver), rgb_ (Lights), h_ (Hub).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cam;
mod cleaner;
mod driver;
mod fps;
mod library;
mod lights;
mod status;
mod winutil;
mod download;
mod hub;
mod key;
mod notes;
mod share;
mod splitter;
mod studio;
mod sys;
#[cfg(all(windows, target_env = "gnu"))]
mod wv2shim;

use std::sync::OnceLock;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

/* ---------- közös napló (%LOCALAPPDATA%\GlassHub\glasshub.log) ---------- */
struct FileLog(std::sync::Mutex<Option<std::fs::File>>);
impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        let t = m.target();
        (m.level() <= log::Level::Info && !t.starts_with("webrtc") && !t.starts_with("reqwest") && !t.starts_with("hyper")) || m.level() <= log::Level::Warn && !t.starts_with("webrtc_ice") && !t.starts_with("webrtc_mdns")
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let Some(f) = self.0.lock().unwrap().as_mut() {
            use std::io::Write;
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(f, "{t} {} [{}] {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}
fn init_log() {
    let dir = hub::hub_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("glasshub.log");
    if std::fs::metadata(&path).map(|m| m.len() > 3_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    let f = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
    static LOG: OnceLock<FileLog> = OnceLock::new();
    let l = LOG.get_or_init(|| FileLog(std::sync::Mutex::new(f)));
    if log::set_logger(l).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// minden rész rendes leállítása (kilépés, frissítés előtt)
/// a Tauri tokio futtatókörnyezete: szinkron (fő szálon futó) parancsokból is elérhető
pub fn rt_handle() -> tokio::runtime::Handle {
    tokio::runtime::Handle::try_current().unwrap_or_else(|_| match tauri::async_runtime::handle() {
        tauri::async_runtime::RuntimeHandle::Tokio(h) => h,
    })
}

pub fn shutdown_all() {
    // tokio szálon (pl. aszinkron parancsból, mint a frissítés) a key::shutdown block_on-ja
    // pánikolna, és a parancs sosem térne vissza: ilyenkor külön szálon fut le
    if tokio::runtime::Handle::try_current().is_ok() {
        let _ = std::thread::spawn(shutdown_inner).join();
    } else {
        shutdown_inner();
    }
}
fn shutdown_inner() {
    share::input::release_all();
    fps::shutdown();
    lights::shutdown();
    key::shutdown();
    download::shutdown();
    studio::ai_cancel();
}
pub fn quit_app(app: &tauri::AppHandle) {
    shutdown_all();
    app.exit(0);
}

/// frissítés után: az új példány megvárja, amíg a régi kilép (különben az egypéldányos zár
/// miatt az új azonnal kilépne, és a frissítés után nem indulna el semmi)
fn wait_for_previous() {
    let args: Vec<String> = std::env::args().collect();
    let Some(pid) = args.iter().position(|a| a == "--wait-pid").and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<u32>().ok()) else { return };
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 15_000);
            CloseHandle(h);
        }
    }
    #[cfg(not(windows))]
    {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(15) && std::path::Path::new(&format!("/proc/{pid}")).exists() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

fn main() {
    // rendszergazdai belső feladat (GlassCleaner stb.): elvégzi és kilép, ablak nélkül
    winutil::maybe_run_elevated_task();
    wait_for_previous();
    init_log();
    std::panic::set_hook(Box::new(|p| {
        log::error!("összeomlás: {p}");
        share::input::release_all();
        #[cfg(windows)]
        gk_core::win::restore_cursors();
    }));
    std::thread::spawn(hub::cleanup_old_update);
    let hidden = std::env::args().any(|a| a == "--hidden" || a == "--minimized");
    tauri::Builder::default()
        // második indításkor a már futó ablak jön elő
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            key::show_main(app);
            // Windowson a glasshub:// linket a második indítás parancssori argumentumként kapja – továbbadjuk a kezelőnek
            for a in args.iter() {
                if a.starts_with("glasshub://") {
                    hub::handle_link(app, a);
                }
            }
        }))
        // glasshub:// linkek (pl. a GlassBrowser YouTube letöltés gombja); a második indítás linkjét az egypéldányos bővítmény adja át
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        // GlassSplitter: a projektek hangfájljai és a modellek a felületnek (lejátszás, modell betöltés)
        .register_asynchronous_uri_scheme_protocol("gsplit", |_ctx, req, responder| {
            std::thread::spawn(move || responder.respond(splitter::protocol(&req)));
        })
        // GlassStudio: a generált képek és videók
        .register_asynchronous_uri_scheme_protocol("gstudio", |_ctx, req, responder| {
            std::thread::spawn(move || responder.respond(studio::protocol(&req)));
        })
        // GlassLibrary: a játékok helyi borítóképei
        .register_asynchronous_uri_scheme_protocol("glib", |_ctx, req, responder| {
            std::thread::spawn(move || responder.respond(library::protocol(&req)));
        })
        .invoke_handler(tauri::generate_handler![
            share::s_native_start, share::s_native_stop, share::s_native_offer, share::s_native_answer, share::s_native_candidate, share::s_native_close, share::s_native_send, share::s_native_source, share::s_native_stats, share::s_native_config, share::s_mic_packet, share::s_mic_status, share::s_open_url, share::s_app_info, share::s_monitors, share::s_window_rect, share::s_set_target, share::s_send_input, share::s_send_inputs, share::s_send_input_on, share::s_status, share::s_release_all,
            cam::c_cam_init, cam::c_cam_offer, cam::c_cam_candidate, cam::c_cam_close, cam::c_cam_send, cam::c_cam_opts, cam::c_cam_paused, cam::c_cam_preview, cam::c_pro_config, cam::c_pro_frame, cam::c_pro_mask, cam::c_cam_stats, cam::c_mic_status, cam::c_qr, cam::c_vcam_status, cam::c_vcam_ensure, cam::c_vcam_install_machine, cam::c_vcam_uninstall, cam::c_open_url, cam::c_app_info,
            key::k_state, key::k_connect_lan, key::k_connect_id, key::k_approve, key::k_forget, key::k_set_layout, key::k_set_settings, key::k_app_info, key::k_set_autostart, key::k_open_permission, key::k_hide_window, key::k_quit,
            download::d_get_state, download::d_set_settings, download::d_probe, download::d_add_download, download::d_pause, download::d_resume, download::d_pause_all, download::d_resume_all, download::d_remove, download::d_clear_done, download::d_reschedule, download::d_video_info, download::d_spotify_info, download::d_tools_status, download::d_install_tools, download::d_update_ytdlp, download::d_open_item, download::d_open_dir, download::d_pick_dir, download::d_app_info, download::d_cancel_shutdown, download::d_to_splitter,
            notes::n_store_get, notes::n_store_set, notes::n_store_del, notes::n_info, notes::n_open_dir,
            splitter::p_store_get, splitter::p_store_set, splitter::p_store_del, splitter::p_info, splitter::p_write, splitter::p_read, splitter::p_list, splitter::p_sha, splitter::p_delete, splitter::p_rename, splitter::p_open, splitter::p_export, splitter::p_export_all, splitter::p_models, splitter::p_model_get, splitter::p_model_cancel, splitter::p_model_del,
            studio::ai_state, studio::ai_set_settings, studio::ai_install_engine, studio::ai_model_get, studio::ai_model_del, studio::ai_cancel, studio::ai_generate, studio::ai_cloud, studio::ai_gallery, studio::ai_delete, studio::ai_reveal, studio::ai_open, studio::ai_pick_image, studio::ai_path,
            status::st_snapshot, status::st_static, status::st_kill, status::st_open_taskmgr,
            fps::f_state, fps::f_install, fps::f_start, fps::f_stop, fps::f_current, fps::f_overlay, fps::f_overlay_fit, fps::f_overlay_data, fps::f_set_settings, fps::f_history, fps::f_history_clear, fps::f_grant,
            library::l_scan, library::l_list, library::l_set_meta, library::l_add_custom, library::l_remove_custom, library::l_launch, library::l_open_dir, library::l_open_store, library::l_cover_lookup, library::l_pick_exe,
            cleaner::cl_scan, cleaner::cl_clean, cleaner::cl_stats, cleaner::cl_startup_list, cleaner::cl_startup_set, cleaner::cl_big_files, cleaner::cl_reveal, cleaner::cl_trash,
            driver::dr_list, driver::dr_check, driver::dr_install, driver::dr_backup, driver::dr_restore, driver::dr_default_backup_dir, driver::dr_open, driver::dr_pick_dir,
            lights::rgb_state, lights::rgb_connect, lights::rgb_refresh, lights::rgb_start, lights::rgb_install, lights::rgb_set, lights::rgb_hw, lights::rgb_profiles, lights::rgb_load_profile, lights::rgb_autostart, lights::rgb_open_site, lights::rgb_diag, lights::rgb_pawnio, lights::rgb_close_app, lights::rgb_restart,
            hub::h_app_info, hub::h_open_folder, hub::h_open_url, hub::h_devices_load, hub::h_devices_save, hub::h_wake, hub::h_autostart_get, hub::h_autostart_set, hub::h_set_close_to_tray, hub::h_quit, hub::h_hide, hub::h_self_update, hub::h_browser_status, hub::h_browser_open, hub::h_browser_install,
        ])
        .setup(move |app| {
            // a verzió a tauri.conf.json-ból (ugyanaz, amit a felület és a frissítés-ellenőrzés lát)
            let ver = app.package_info().version.to_string();
            log::info!("GlassHub {ver} indul ({})", std::env::consts::OS);
            std::thread::spawn(move || hub::ensure_start_menu(&ver));
            download::setup(app);
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                // Windowson a hordozható exe maga jegyzi be a glasshub:// sémát (HKCU)
                #[cfg(any(windows, target_os = "linux"))]
                if let Err(e) = app.deep_link().register_all() {
                    log::warn!("glasshub:// bejegyzés: {e}");
                }
                let h = app.handle().clone();
                app.deep_link().on_open_url(move |ev| {
                    for u in ev.urls() {
                        hub::handle_link(&h, u.as_str());
                    }
                });
                // ha a link indította el a GlassHubot
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    let h = app.handle().clone();
                    let urls: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
                    // a felület betöltése után, hogy a Letöltés fül átvehesse
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        for u in urls {
                            hub::handle_link(&h, &u);
                        }
                    });
                }
            }
            key::setup(app);
            fps::setup(app);
            library::setup(app);
            lights::setup(app);
            // tálcaikon: a GlassKey és a letöltések az ablak bezárása után is futnak
            let open = MenuItem::with_id(app, "open", "GlassHub megnyitása", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Kilépés", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            let mut tb = TrayIconBuilder::with_id("main").tooltip("GlassHub").menu(&menu).show_menu_on_left_click(false);
            if let Some(icon) = app.default_window_icon() {
                tb = tb.icon(icon.clone());
            }
            tb.on_menu_event(|app, ev| match ev.id().as_ref() {
                "open" => key::show_main(app),
                "quit" => {
                    let app = app.clone();
                    std::thread::spawn(move || quit_app(&app));
                }
                _ => {}
            })
            .on_tray_icon_event(|tray, ev| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                    key::show_main(tray.app_handle());
                }
            })
            .build(app)?;
            if !hidden {
                key::show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, ev| match ev {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if hub::CLOSE_TO_TRAY.load(std::sync::atomic::Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = w.hide();
                } else {
                    shutdown_all();
                }
            }
            tauri::WindowEvent::Destroyed => share::input::release_all(),
            _ => {}
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            log::error!("GlassHub indítása sikertelen: {e}");
            std::process::exit(1);
        });
}
