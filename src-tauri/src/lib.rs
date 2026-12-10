mod config;
mod plugin_gate;
mod readiness;
mod win32_overlay;

use config::{
    load_antigravity_window_state, load_or_create_config, load_state_cache, log_line,
    merged_launch_args, now_epoch_secs, save_state_cache, should_skip_by_policy,
    today_local_string, LaunchOptions, SplashConfig, WindowRect,
};
use plugin_gate::{PrismGate, PrismPollResult};
use readiness::FrameSample;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Debug, Clone, Serialize)]
struct FrontendInitPayload {
    greeting: String,
    speed: f64,
    min_logo_hold_ms: u64,
    allow_esc_skip: bool,
    preview_mode: bool,
    already_ready: bool,
    maximized: bool,
    corner_radius: u32,
}

struct SharedRuntime {
    config: SplashConfig,
    forwarded_args: Vec<String>,
    preview_mode: bool,
    preview_hold_ms: u64,
    initial_rect: WindowRect,
    splash_hwnd: AtomicIsize,
    uncloaked: AtomicBool,
    spawned_target: AtomicBool,
    agy_ready: AtomicBool,
    logo_completed_at: Mutex<Option<Instant>>,
    target_hwnd: AtomicIsize,
    latest_rect: Mutex<Option<WindowRect>>,
    exiting: AtomicBool,
}

fn resolve_aumid_anchor_lnk() -> Option<PathBuf> {
    // Prefer Start Menu\Programs\Antigravity.lnk (points to Antigravity.exe with AUMID=electron.app.Antigravity),
    // fallback to the pinned TaskBar shortcut.
    if let Ok(appdata) = std::env::var("APPDATA") {
        let start_menu = PathBuf::from(&appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Antigravity.lnk");
        if start_menu.exists() {
            return Some(start_menu);
        }
        let taskbar = PathBuf::from(&appdata)
            .join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar")
            .join("Antigravity.lnk");
        if taskbar.exists() {
            return Some(taskbar);
        }
    }
    None
}

fn spawn_antigravity(cfg: &SplashConfig, forwarded_args: &[String]) -> Result<(), String> {
    let exe = cfg.resolved_antigravity_exe();
    if !exe.exists() {
        return Err(format!("Antigravity.exe not found at {}", exe.display()));
    }
    let args = merged_launch_args(cfg, forwarded_args);
    let anchor = resolve_aumid_anchor_lnk();
    log_line(
        cfg.enable_debug_log,
        &format!(
            "Spawning {} with STARTF_TITLEISLINKNAME={:?}",
            exe.display(),
            anchor
        ),
    );
    win32_overlay::spawn_process_with_shortcut_aumid(&exe, &args, anchor.as_deref())
}

fn ensure_target_spawned_and_coordinated(app: &AppHandle, rt: &Arc<SharedRuntime>, source: &str) {
    if rt.spawned_target.swap(true, Ordering::SeqCst) {
        return;
    }
    let splash_hwnd = rt.splash_hwnd.load(Ordering::SeqCst);
    let debug = rt.config.enable_debug_log;

    if rt.preview_mode {
        let gate = PrismGate::snapshot_before_launch(None, false, 0, false);
        start_coordinator(app.clone(), Arc::clone(rt), splash_hwnd, gate);
        return;
    }

    // Snapshot Obsidian Prism log offset & tray state right before spawning Antigravity.exe
    let agy_was_in_tray = !win32_overlay::collect_antigravity_pids().is_empty();
    let prism_gate = PrismGate::snapshot_before_launch(
        rt.config.resolved_obsidian_prism_log(),
        agy_was_in_tray,
        rt.config.post_prism_settle_ms,
        debug,
    );

    log_line(
        debug,
        &format!("Overlay painted (trigger={}) -> spawning Antigravity.exe behind splash", source),
    );
    if let Err(err) = spawn_antigravity(&rt.config, &rt.forwarded_args) {
        log_line(debug, &err);
        rt.agy_ready.store(true, Ordering::SeqCst);
        let _ = app.emit("agy-ready", true);
        return;
    }
    log_line(debug, "Spawned Antigravity.exe");
    start_coordinator(app.clone(), Arc::clone(rt), splash_hwnd, prism_gate);
}

fn ensure_uncloaked(app: &AppHandle, rt: &Arc<SharedRuntime>, source: &str) {
    if rt.uncloaked.swap(true, Ordering::SeqCst) {
        return;
    }
    let splash_hwnd = rt.splash_hwnd.load(Ordering::SeqCst);
    if splash_hwnd != 0 {
        win32_overlay::finalize_splash_popup_style(splash_hwnd, None);
        win32_overlay::set_window_cloaked(splash_hwnd, false);
        log_line(
            rt.config.enable_debug_log,
            &format!("Uncloaked splash atomically (trigger={})", source),
        );
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_focus();
    }
}

#[tauri::command]
fn on_splash_frame_ready(app: AppHandle, state: State<'_, Arc<SharedRuntime>>) {
    ensure_uncloaked(&app, &state, "frame2-committed");
}

#[tauri::command]
fn on_splash_visible(app: AppHandle, state: State<'_, Arc<SharedRuntime>>) {
    ensure_uncloaked(&app, &state, "on_splash_visible");
    ensure_target_spawned_and_coordinated(&app, &state, "frontend-painted");
}

#[tauri::command]
fn get_init_config(state: State<'_, Arc<SharedRuntime>>) -> FrontendInitPayload {
    FrontendInitPayload {
        greeting: state.config.greeting.clone(),
        speed: state.config.clamped_speed(),
        min_logo_hold_ms: state.config.min_logo_hold_ms,
        allow_esc_skip: state.config.allow_esc_skip,
        preview_mode: state.preview_mode,
        already_ready: state.agy_ready.load(Ordering::SeqCst),
        maximized: state.initial_rect.maximized,
        corner_radius: state.config.corner_radius,
    }
}

#[tauri::command]
fn on_logo_complete(state: State<'_, Arc<SharedRuntime>>) -> bool {
    let mut guard = state.logo_completed_at.lock().unwrap();
    if guard.is_none() {
        *guard = Some(Instant::now());
        log_line(
            state.config.enable_debug_log,
            &format!(
                "Logo complete; agy_ready={}",
                state.agy_ready.load(Ordering::SeqCst)
            ),
        );
    }
    state.agy_ready.load(Ordering::SeqCst)
}

#[tauri::command]
fn begin_dissolve(_app: AppHandle, state: State<'_, Arc<SharedRuntime>>) {
    log_line(state.config.enable_debug_log, "Begin dissolve -> click-through + focus target");
    let splash = state.splash_hwnd.load(Ordering::SeqCst);
    if splash != 0 {
        win32_overlay::set_splash_click_through(splash);
    }
    let target = state.target_hwnd.load(Ordering::SeqCst);
    if target != 0 {
        win32_overlay::bring_window_to_front(target);
    }
}

#[tauri::command]
fn finish_splash(app: AppHandle, state: State<'_, Arc<SharedRuntime>>, skipped: bool) {
    if state.exiting.swap(true, Ordering::SeqCst) {
        return;
    }
    log_line(
        state.config.enable_debug_log,
        &format!("Finish splash (skipped={})", skipped),
    );

    // If user skipped within the first 130ms before on_splash_visible ran, still launch Antigravity!
    if !state.preview_mode && !state.spawned_target.swap(true, Ordering::SeqCst) {
        let _ = spawn_antigravity(&state.config, &state.forwarded_args);
    }

    let target = state.target_hwnd.load(Ordering::SeqCst);
    if target != 0 {
        win32_overlay::bring_window_to_front(target);
    }

    if !state.preview_mode {
        let mut cache = load_state_cache();
        if let Some(rect) = *state.latest_rect.lock().unwrap() {
            cache.last_rect = Some(rect);
        } else if target != 0 {
            if let Some(rect) = win32_overlay::get_visible_window_rect(
                windows::Win32::Foundation::HWND(target as *mut _),
            ) {
                cache.last_rect = Some(rect);
            }
        }
        cache.last_played_epoch = now_epoch_secs();
        cache.last_played_day = today_local_string();
        save_state_cache(&cache);
    }

    app.exit(0);
}

fn start_coordinator(
    app_handle: AppHandle,
    rt: Arc<SharedRuntime>,
    splash_hwnd: isize,
    mut prism_gate: PrismGate,
) {
    std::thread::spawn(move || {
        let debug = rt.config.enable_debug_log;

        if rt.preview_mode {
            log_line(
                debug,
                &format!(
                    "Preview mode active; will hold {}ms after logo completes",
                    rt.preview_hold_ms
                ),
            );
            while !rt.exiting.load(Ordering::SeqCst) {
                let completed = rt.logo_completed_at.lock().unwrap().is_some();
                if completed {
                    std::thread::sleep(Duration::from_millis(rt.preview_hold_ms));
                    if !rt.exiting.load(Ordering::SeqCst) {
                        rt.agy_ready.store(true, Ordering::SeqCst);
                        let _ = app_handle.emit("agy-ready", true);
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            return;
        }

        let spawn_at = Instant::now();
        let mut found_at: Option<Instant> = None;
        let mut last_applied: Option<WindowRect> = Some(rt.initial_rect);
        let mut detached_topmost = false;
        let mut target_reached_maximized = false;

        let mut last_sample_at = Instant::now() - Duration::from_millis(200);
        let mut prev_sample: Option<FrameSample> = None;
        let mut stable_streak: u32 = 0;
        let mut print_fail_streak: u32 = 0;
        let mut sample_counter: u32 = 0;

        while !rt.exiting.load(Ordering::SeqCst) {
            let mut target = rt.target_hwnd.load(Ordering::SeqCst);

            if target == 0 {
                if let Some(fw) = win32_overlay::find_antigravity_main_window(false) {
                    rt.target_hwnd.store(fw.hwnd, Ordering::SeqCst);
                    target = fw.hwnd;
                    found_at = Some(Instant::now());
                    log_line(
                        debug,
                        &format!(
                            "Found Antigravity HWND={} pid={} title='{}' rect={:?}",
                            fw.hwnd, fw.pid, fw.title, fw.rect
                        ),
                    );
                } else if spawn_at.elapsed() > Duration::from_secs(5)
                    && win32_overlay::collect_antigravity_pids().is_empty()
                {
                    log_line(debug, "No Antigravity process detected after 5s; releasing splash");
                    rt.agy_ready.store(true, Ordering::SeqCst);
                    let _ = app_handle.emit("agy-ready", true);
                    break;
                }
            }

            if target != 0 {
                // If window_state.json said isMaximized=true, Electron initially creates BrowserWindow
                // at its restored size for ~50-250ms before calling .maximize(). Hold our maximized
                // overlay geometry during that brief boot window so splash never shrinks & snaps back!
                let hold_max = rt.initial_rect.maximized
                    && !target_reached_maximized
                    && found_at
                        .map(|t| t.elapsed() < Duration::from_millis(3000))
                        .unwrap_or(true);

                match win32_overlay::sync_overlay_to_target(
                    splash_hwnd,
                    target,
                    &mut last_applied,
                    &mut detached_topmost,
                    hold_max,
                ) {
                    Some(rect) => {
                        if rect.maximized && !hold_max {
                            target_reached_maximized = true;
                        } else if win32_overlay::get_visible_window_rect(
                            windows::Win32::Foundation::HWND(target as *mut _),
                        )
                        .map(|r| r.maximized)
                        .unwrap_or(false)
                        {
                            target_reached_maximized = true;
                        }
                        *rt.latest_rect.lock().unwrap() = Some(rect);
                    }
                    None => {
                        if !win32_overlay::is_window_alive(target) {
                            log_line(debug, "Antigravity window closed during splash; exiting");
                            rt.exiting.store(true, Ordering::SeqCst);
                            app_handle.exit(0);
                            break;
                        }
                    }
                }

                if !rt.agy_ready.load(Ordering::SeqCst)
                    && last_sample_at.elapsed() >= Duration::from_millis(150)
                {
                    last_sample_at = Instant::now();
                    sample_counter += 1;

                    let prism_state = prism_gate.poll(found_at, debug);
                    if prism_state == PrismPollResult::JustInjected {
                        // Force fresh post-Prism visual stability verification
                        stable_streak = 0;
                        prev_sample = None;
                    }
                    let prism_satisfied = prism_state == PrismPollResult::Satisfied;

                    // When Obsidian Prism gate is active, DO NOT call PrintWindow at all while
                    // Antigravity is still booting/un-themed (avoids unnecessary GDI/DWM interaction
                    // and any white corner artifact on Electron's initial white frame!).
                    if !prism_satisfied {
                        if sample_counter % 8 == 1 {
                            log_line(
                                debug,
                                &format!(
                                    "Waiting for Obsidian Prism gate (state={:?})",
                                    prism_state
                                ),
                            );
                        }
                    } else if let Some(sample) = readiness::sample_window_visual(target) {
                        if sample.all_zero {
                            print_fail_streak += 1;
                            stable_streak = 0;
                        } else {
                            print_fail_streak = 0;
                            let has_ui = sample.has_real_ui();
                            let diff = prev_sample
                                .as_ref()
                                .map(|p| sample.mean_diff(p))
                                .unwrap_or(255.0);

                            if has_ui && diff < 1.8 && prism_satisfied {
                                stable_streak += 1;
                            } else {
                                stable_streak = 0;
                            }

                            if sample_counter % 4 == 1 || stable_streak >= 2 {
                                log_line(
                                    debug,
                                    &format!(
                                        "Sample #{}: non_bg={:.3} edges=(side:{},top:{},main:{},bot:{}) diff={:.2} ui={} prism={:?} streak={}",
                                        sample_counter,
                                        sample.non_bg_ratio,
                                        sample.sidebar_edges,
                                        sample.top_edges,
                                        sample.main_edges,
                                        sample.bottom_edges,
                                        diff,
                                        has_ui,
                                        prism_state,
                                        stable_streak
                                    ),
                                );
                            }
                            prev_sample = Some(sample);

                            let min_elapsed = found_at
                                .map(|t| t.elapsed() >= Duration::from_millis(700))
                                .unwrap_or(false);

                            if prism_satisfied && stable_streak >= 3 && min_elapsed {
                                log_line(
                                    debug,
                                    if prism_gate.is_enabled() {
                                        "Antigravity + Obsidian Prism UI verified READY & STABLE"
                                    } else {
                                        "Antigravity main UI verified READY & STABLE"
                                    },
                                );
                                rt.agy_ready.store(true, Ordering::SeqCst);
                                let _ = app_handle.emit("agy-ready", true);
                            }
                        }
                    } else {
                        print_fail_streak += 1;
                    }

                    // Fallback if PrintWindow cannot read GPU surface on an unusual graphics driver
                    if !rt.agy_ready.load(Ordering::SeqCst)
                        && prism_satisfied
                        && print_fail_streak >= 28
                        && found_at
                            .map(|t| t.elapsed() >= Duration::from_millis(4200))
                            .unwrap_or(false)
                    {
                        log_line(
                            debug,
                            "PrintWindow returned blank/failed repeatedly; releasing via 4.2s fallback",
                        );
                        rt.agy_ready.store(true, Ordering::SeqCst);
                        let _ = app_handle.emit("agy-ready", true);
                    }
                }
            }

            // Hard safety timeout counted AFTER the Antigravity Logo has finished drawing
            if !rt.agy_ready.load(Ordering::SeqCst) {
                let timed_out = rt
                    .logo_completed_at
                    .lock()
                    .unwrap()
                    .map(|t| t.elapsed() >= Duration::from_millis(rt.config.ready_timeout_ms))
                    .unwrap_or(false);
                if timed_out {
                    log_line(
                        debug,
                        &format!(
                            "Reached ready_timeout_ms ({}ms) after logo complete; releasing splash",
                            rt.config.ready_timeout_ms
                        ),
                    );
                    rt.agy_ready.store(true, Ordering::SeqCst);
                    let _ = app_handle.emit("agy-ready", true);
                }
            }

            std::thread::sleep(Duration::from_millis(40));
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    win32_overlay::init_process_identity();

    let opts = LaunchOptions::parse_from_env();
    let (cfg, cfg_path) = load_or_create_config(opts.custom_config_path.as_deref());
    let state_cache = load_state_cache();

    log_line(
        cfg.enable_debug_log,
        &format!(
            "=== agy-splash start === preview={} force={} inspect={} cfg={}",
            opts.preview_mode,
            opts.force,
            opts.inspect_agy,
            cfg_path.display()
        ),
    );

    if opts.inspect_agy {
        let target_hwnd = win32_overlay::find_antigravity_main_window(true)
            .map(|w| w.hwnd)
            .unwrap_or(0);
        for line in win32_overlay::collect_window_diagnostics("direct-inspect", target_hwnd, 0) {
            log_line(true, &line);
        }
        return;
    }

    if !opts.preview_mode && !opts.force {
        // 1. If Antigravity already has a visible or minimized main window, just focus it.
        if cfg.skip_if_already_running {
            if let Some(existing) = win32_overlay::find_antigravity_main_window(true) {
                log_line(
                    cfg.enable_debug_log,
                    &format!(
                        "Antigravity main window already open (HWND={}); bringing to front and exiting",
                        existing.hwnd
                    ),
                );
                win32_overlay::bring_window_to_front(existing.hwnd);
                return;
            }
        }

        // 2. Cooldown / daily first launch policy
        if let Some(reason) = should_skip_by_policy(&cfg, &state_cache) {
            log_line(
                cfg.enable_debug_log,
                &format!("Skipping splash ({}); launching Antigravity directly", reason),
            );
            if let Err(err) = spawn_antigravity(&cfg, &opts.forwarded_args) {
                log_line(cfg.enable_debug_log, &err);
            }
            return;
        }
    }

    // Prefer Antigravity's own `%APPDATA%\Antigravity\window_state.json` (updated whenever the user
    // moves/resizes/closes Agy) so we open directly at Position B with zero stale Position A flash!
    let initial_rect = if let Some(agy_saved) = load_antigravity_window_state() {
        let resolved = win32_overlay::resolve_agy_saved_rect(agy_saved);
        log_line(
            cfg.enable_debug_log,
            &format!(
                "Initial rect from Antigravity window_state.json: {:?} -> {:?}",
                agy_saved, resolved
            ),
        );
        resolved
    } else {
        let fallback = win32_overlay::sanitize_initial_rect(state_cache.last_rect);
        log_line(
            cfg.enable_debug_log,
            &format!("Initial rect from fallback state.json/default: {:?}", fallback),
        );
        fallback
    };

    let shared = Arc::new(SharedRuntime {
        config: cfg,
        forwarded_args: opts.forwarded_args,
        preview_mode: opts.preview_mode,
        preview_hold_ms: opts.preview_hold_ms,
        initial_rect,
        splash_hwnd: AtomicIsize::new(0),
        uncloaked: AtomicBool::new(false),
        spawned_target: AtomicBool::new(false),
        agy_ready: AtomicBool::new(false),
        logo_completed_at: Mutex::new(None),
        target_hwnd: AtomicIsize::new(0),
        latest_rect: Mutex::new(None),
        exiting: AtomicBool::new(false),
    });

    let shared_for_setup = Arc::clone(&shared);

    tauri::Builder::default()
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            get_init_config,
            on_splash_frame_ready,
            on_splash_visible,
            on_logo_complete,
            begin_dissolve,
            finish_splash
        ])
        .setup(move |app| {
            let win = app
                .get_webview_window("main")
                .expect("main webview window must exist");

            if let Ok(raw_hwnd) = win.hwnd() {
                let splash_hwnd = raw_hwnd.0 as isize;
                shared_for_setup
                    .splash_hwnd
                    .store(splash_hwnd, Ordering::SeqCst);
                win32_overlay::prepare_splash_hwnd(splash_hwnd, &initial_rect);
                // Show while DWMWA_CLOAK=1 so WebView2 renders Frame 1 invisibly (zero hollow border!)
                let _ = win.show();
                // Apply pure borderless WS_POPUP + WS_EX_TOOLWINDOW AFTER win.show() so tao's
                // internal set_visible -> to_window_styles() cannot overwrite our styles!
                win32_overlay::finalize_splash_popup_style(splash_hwnd, Some(&initial_rect));

                // Failsafe watchdog: uncloak & spawn even if WebView2 is unexpectedly delayed
                let app_handle = app.handle().clone();
                let rt_watchdog = Arc::clone(&shared_for_setup);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(900));
                    ensure_uncloaked(&app_handle, &rt_watchdog, "watchdog");
                    ensure_target_spawned_and_coordinated(&app_handle, &rt_watchdog, "watchdog");
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running agy-splash");
}
