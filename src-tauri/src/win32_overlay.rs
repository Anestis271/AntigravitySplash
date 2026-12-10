use crate::config::{AgySavedWindowState, WindowRect};
use std::collections::HashSet;
use std::mem::size_of;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_CLOAKED,
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_NCRENDERING_ENABLED, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, GetWindowRgnBox, MonitorFromPoint,
    MonitorFromRect, SetWindowRgn, HDC, HMONITOR, HRGN, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTF_TITLEISLINKNAME,
    STARTUPINFOW,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, GW_OWNER, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE,
    WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_EX_WINDOWEDGE,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

#[derive(Debug, Clone)]
pub struct FoundWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub rect: WindowRect,
    #[allow(dead_code)]
    pub is_minimized: bool,
}

pub fn init_process_identity() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Match Antigravity's native Electron AUMID so Windows Shell never confuses taskbar identity
        let mut aumid: Vec<u16> = "electron.app.Antigravity".encode_utf16().collect();
        aumid.push(0);
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(aumid.as_ptr()));
    }
}

pub fn get_primary_default_rect() -> WindowRect {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let work = mi.rcWork;
            let work_w = (work.right - work.left).max(800);
            let work_h = (work.bottom - work.top).max(600);
            let width = ((work_w as f64) * 0.72).round().clamp(960.0, 1440.0) as i32;
            let height = ((work_h as f64) * 0.78).round().clamp(640.0, 960.0) as i32;
            let width = width.min(work_w);
            let height = height.min(work_h);
            return WindowRect {
                x: work.left + (work_w - width) / 2,
                y: work.top + (work_h - height) / 2,
                width,
                height,
                maximized: false,
            };
        }
    }
    WindowRect {
        x: 160,
        y: 90,
        width: 1200,
        height: 800,
        maximized: false,
    }
}

/// Converts Electron's saved DIP window bounds (`window_state.json`) into exact Win32
/// physical screen pixels, supporting multi-monitor negative coordinates and mixed DPI scaling.
pub fn resolve_agy_saved_rect(saved: AgySavedWindowState) -> WindowRect {
    #[derive(Clone, Copy)]
    struct MonEntry {
        phys_mon: RECT,
        phys_work: RECT,
        scale: f64,
        is_primary: bool,
    }

    unsafe extern "system" fn mon_enum(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<MonEntry>);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let mut dx = 96u32;
            let mut dy = 96u32;
            let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
                && dx > 0
            {
                (dx as f64) / 96.0
            } else {
                1.0
            };
            list.push(MonEntry {
                phys_mon: mi.rcMonitor,
                phys_work: mi.rcWork,
                scale,
                is_primary: (mi.dwFlags & 1) != 0,
            });
        }
        BOOL(1)
    }

    let mut monitors: Vec<MonEntry> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(mon_enum),
            LPARAM(&mut monitors as *mut Vec<MonEntry> as isize),
        );
    }

    // Approximate each monitor's Electron DIP rect (exact when uniform DPI, very close on mixed DPI)
    let primary_scale = monitors
        .iter()
        .find(|m| m.is_primary)
        .map(|m| m.scale)
        .unwrap_or(1.0);

    let cx = saved.x as f64 + (saved.width as f64) * 0.5;
    let cy = saved.y as f64 + (saved.height as f64) * 0.5;

    let matched = monitors.iter().min_by(|a, b| {
        let dist = |m: &MonEntry| {
            let dip_l = (m.phys_mon.left as f64) / primary_scale;
            let dip_t = (m.phys_mon.top as f64) / primary_scale;
            let dip_w = ((m.phys_mon.right - m.phys_mon.left) as f64) / m.scale;
            let dip_h = ((m.phys_mon.bottom - m.phys_mon.top) as f64) / m.scale;
            let dx = if cx < dip_l {
                dip_l - cx
            } else if cx > dip_l + dip_w {
                cx - (dip_l + dip_w)
            } else {
                0.0
            };
            let dy = if cy < dip_t {
                dip_t - cy
            } else if cy > dip_t + dip_h {
                cy - (dip_t + dip_h)
            } else {
                0.0
            };
            dx * dx + dy * dy
        };
        dist(a)
            .partial_cmp(&dist(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    if let Some(m) = matched {
        if saved.is_full_screen {
            return WindowRect {
                x: m.phys_mon.left,
                y: m.phys_mon.top,
                width: m.phys_mon.right - m.phys_mon.left,
                height: m.phys_mon.bottom - m.phys_mon.top,
                maximized: true,
            };
        }
        if saved.is_maximized {
            return WindowRect {
                x: m.phys_work.left,
                y: m.phys_work.top,
                width: m.phys_work.right - m.phys_work.left,
                height: m.phys_work.bottom - m.phys_work.top,
                maximized: true,
            };
        }
        let dip_l = (m.phys_mon.left as f64) / primary_scale;
        let dip_t = (m.phys_mon.top as f64) / primary_scale;
        // Electron window_state.json stores BrowserWindow.getBounds() without Win11's 1px DWM
        // left/right/bottom frame border, whereas DWMWA_EXTENDED_FRAME_BOUNDS is (-1, 0, +2, +1).
        let border_px = m.scale.round().max(1.0) as i32;
        let phys_x = m.phys_mon.left + ((saved.x as f64 - dip_l) * m.scale).round() as i32 - border_px;
        let phys_y = m.phys_mon.top + ((saved.y as f64 - dip_t) * m.scale).round() as i32;
        let phys_w = ((saved.width as f64) * m.scale).round() as i32 + border_px * 2;
        let phys_h = ((saved.height as f64) * m.scale).round() as i32 + border_px;
        return sanitize_initial_rect(Some(WindowRect {
            x: phys_x,
            y: phys_y,
            width: phys_w,
            height: phys_h,
            maximized: false,
        }));
    }

    sanitize_initial_rect(Some(WindowRect {
        x: saved.x,
        y: saved.y,
        width: saved.width,
        height: saved.height,
        maximized: saved.is_maximized || saved.is_full_screen,
    }))
}

/// Ensure a cached rect is still visible on a connected monitor (e.g., if an external display was unplugged).
pub fn sanitize_initial_rect(cached: Option<WindowRect>) -> WindowRect {
    let Some(r) = cached else {
        return get_primary_default_rect();
    };
    if r.width < 400 || r.height < 300 || r.width > 8000 || r.height > 5000 {
        return get_primary_default_rect();
    }
    unsafe {
        let rc = RECT {
            left: r.x,
            top: r.y,
            right: r.x + r.width,
            bottom: r.y + r.height,
        };
        let hmon = MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let work = mi.rcWork;
            let work_w = (work.right - work.left).max(600);
            let work_h = (work.bottom - work.top).max(400);
            if r.maximized {
                return WindowRect {
                    x: work.left,
                    y: work.top,
                    width: work_w,
                    height: work_h,
                    maximized: true,
                };
            }
            let width = r.width.min(work_w);
            let height = r.height.min(work_h);
            let x = r.x.clamp(work.left, work.right - width);
            let y = r.y.clamp(work.top, work.bottom - height);
            return WindowRect {
                x,
                y,
                width,
                height,
                maximized: false,
            };
        }
    }
    get_primary_default_rect()
}

pub fn get_visible_window_rect(hwnd: HWND) -> Option<WindowRect> {
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        let dwm_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .is_ok();
        if !dwm_ok && GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return None;
        }
        Some(WindowRect {
            x: rect.left,
            y: rect.top,
            width,
            height,
            maximized: IsZoomed(hwnd).as_bool(),
        })
    }
}

pub fn collect_antigravity_pids() -> HashSet<u32> {
    let mut pids = HashSet::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("Antigravity.exe") {
                    pids.insert(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snapshot);
    }
    pids
}

struct EnumContext {
    pids: HashSet<u32>,
    include_minimized: bool,
    found: Vec<FoundWindow>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumContext);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if !ctx.pids.contains(&pid) {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let is_minimized = IsIconic(hwnd).as_bool();
    if is_minimized && !ctx.include_minimized {
        return BOOL(1);
    }

    // Ignore owned popups and tool windows
    if GetWindow(hwnd, GW_OWNER)
        .map(|o| !o.0.is_null())
        .unwrap_or(false)
    {
        return BOOL(1);
    }
    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }

    let mut cls_buf = [0u16; 128];
    let cls_len = GetClassNameW(hwnd, &mut cls_buf);
    let class_name = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);
    if class_name != "Chrome_WidgetWin_1" {
        return BOOL(1);
    }

    let mut title_buf = [0u16; 256];
    let title_len = GetWindowTextW(hwnd, &mut title_buf);
    let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);

    let rect = if is_minimized {
        WindowRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            maximized: false,
        }
    } else {
        match get_visible_window_rect(hwnd) {
            Some(r) if r.width >= 400 && r.height >= 300 => r,
            _ => return BOOL(1),
        }
    };

    ctx.found.push(FoundWindow {
        hwnd: hwnd.0 as isize,
        pid,
        title,
        rect,
        is_minimized,
    });
    BOOL(1)
}

pub fn find_antigravity_main_window(include_minimized: bool) -> Option<FoundWindow> {
    let pids = collect_antigravity_pids();
    if pids.is_empty() {
        return None;
    }
    let mut ctx = EnumContext {
        pids,
        include_minimized,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut ctx as *mut EnumContext as isize),
        );
    }
    ctx.found.sort_by(|a, b| {
        let a_pref = a.title.to_ascii_lowercase().contains("antigravity");
        let b_pref = b.title.to_ascii_lowercase().contains("antigravity");
        let a_non_empty = !a.title.trim().is_empty();
        let b_non_empty = !b.title.trim().is_empty();
        let a_area = (a.rect.width as i64) * (a.rect.height as i64);
        let b_area = (b.rect.width as i64) * (b.rect.height as i64);
        b_pref
            .cmp(&a_pref)
            .then_with(|| b_non_empty.cmp(&a_non_empty))
            .then_with(|| b_area.cmp(&a_area))
    });
    ctx.found.into_iter().next()
}

const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

pub fn set_window_cloaked(hwnd_raw: isize, cloaked: bool) {
    let hwnd = HWND(hwnd_raw as *mut _);
    let val: u32 = if cloaked { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &val as *const u32 as *const _,
            size_of::<u32>() as u32,
        );
    }
}

pub fn prepare_splash_hwnd(splash_hwnd_raw: isize, initial_rect: &WindowRect) {
    let hwnd = HWND(splash_hwnd_raw as *mut _);
    unsafe {
        // Cloak BEFORE showing so WebView2 initializes invisibly
        set_window_cloaked(splash_hwnd_raw, true);

        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            initial_rect.x,
            initial_rect.y,
            initial_rect.width,
            initial_rect.height,
            SWP_NOACTIVATE,
        );
    }
}

/// Converts Tauri's `WS_CAPTION | WS_EX_APPWINDOW` window into a pure borderless DirectComposition
/// `WS_POPUP | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP` overlay AFTER `win.show()` (while still
/// cloaked!) so:
/// 1. Windows 11 DWM never draws a ghost shadow/border at opacity=0 (no need for `DWMNCRP_DISABLED`!).
/// 2. UXTheme never attaches Aero Basic's `COMPLEXREGION` (`rgn=3`: 5px top, 90° square bottom!)
///    which previously leaked Antigravity's unrounded backing corners through transparent pixels!
/// 3. `WS_EX_TOOLWINDOW` stays intact (not wiped by `win.show()`), preventing Chromium's
///    `NativeWindowOcclusionTrackerWin` from pausing Antigravity's compositor behind our splash!
pub fn finalize_splash_popup_style(splash_hwnd_raw: isize, rect: Option<&WindowRect>) {
    let hwnd = HWND(splash_hwnd_raw as *mut _);
    let pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND;
    let no_border = DWMWA_COLOR_NONE;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let strip_style = WS_CAPTION.0
            | WS_SYSMENU.0
            | WS_MINIMIZEBOX.0
            | WS_MAXIMIZEBOX.0
            | WS_THICKFRAME.0
            | WS_BORDER.0
            | WS_DLGFRAME.0;
        let new_style = (style & !strip_style) | WS_POPUP.0;
        if new_style != style {
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
        }

        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let strip_ex = WS_EX_APPWINDOW.0
            | WS_EX_WINDOWEDGE.0
            | WS_EX_DLGMODALFRAME.0
            | WS_EX_CLIENTEDGE.0;
        let new_ex = (ex & !strip_ex) | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0;
        if new_ex != ex {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
        }

        // Clear any residual Win32 window region so DWM composites cleanly without rgn=3 clipping
        let _ = SetWindowRgn(hwnd, HRGN::default(), false);

        // Keep DWM non-client rendering enabled (default) while ensuring no native corner/border chrome
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &no_border as *const u32 as *const _,
            size_of::<u32>() as u32,
        );

        if let Some(r) = rect {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                r.x,
                r.y,
                r.width,
                r.height,
                SWP_FRAMECHANGED | SWP_NOACTIVATE,
            );
        } else {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// Enables mouse click-through directly via Win32 without letting Tauri/tao rewrite `GWL_STYLE`
/// back to `WS_CAPTION | WS_EX_APPWINDOW` during dissolve.
pub fn set_splash_click_through(splash_hwnd_raw: isize) {
    let hwnd = HWND(splash_hwnd_raw as *mut _);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let new_ex = ex | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        if new_ex != ex {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                0,
                0,
                0,
                0,
                SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_NOACTIVATE,
            );
        }
    }
}

/// Aligns the splash overlay precisely over Antigravity's visible DWM bounds while keeping
/// splash STRICTLY HWND_TOPMOST (preventing any 1-frame white flash of Antigravity on top!)
/// unless the user explicitly switches focus to an unrelated third-party window.
///
/// When `hold_maximized_geometry` is true (Electron creates BrowserWindow at restored bounds
/// briefly before calling `.maximize()`), we keep splash locked at its maximized geometry
/// instead of flashing down to the transient un-maximized size.
pub fn sync_overlay_to_target(
    splash_hwnd_raw: isize,
    target_hwnd_raw: isize,
    last_applied: &mut Option<WindowRect>,
    detached_topmost: &mut bool,
    hold_maximized_geometry: bool,
) -> Option<WindowRect> {
    let splash = HWND(splash_hwnd_raw as *mut _);
    let target = HWND(target_hwnd_raw as *mut _);
    unsafe {
        if !IsWindow(target).as_bool() || !IsWindowVisible(target).as_bool() {
            return None;
        }
        if IsIconic(target).as_bool() {
            return None;
        }
        let target_rect = get_visible_window_rect(target)?;

        let skip_transient_shrink = hold_maximized_geometry && !target_rect.maximized;
        let applied_rect = if skip_transient_shrink {
            last_applied.unwrap_or(target_rect)
        } else {
            target_rect
        };

        // Ignore 1-3px DWM border micro-deltas so spawning Antigravity doesn't trigger an unnecessary
        // WebView2 swapchain reallocation when splash is already aligned pixel-close!
        let geom_changed = match last_applied {
            None => true,
            Some(prev) => {
                prev.maximized != applied_rect.maximized
                    || (prev.x - applied_rect.x).abs() > 3
                    || (prev.y - applied_rect.y).abs() > 3
                    || (prev.width - applied_rect.width).abs() > 3
                    || (prev.height - applied_rect.height).abs() > 3
            }
        };
        let need_geom = !skip_transient_shrink && geom_changed;
        if need_geom {
            *last_applied = Some(applied_rect);
        }

        // Check whether the user intentionally switched away to an unrelated third-party app.
        let fg = GetForegroundWindow();
        let user_switched_away = !fg.0.is_null() && fg != splash && fg != target;

        if user_switched_away {
            // Drop TOPMOST and sit directly above Antigravity so the user's other app cleanly covers both!
            if !*detached_topmost {
                let _ = SetWindowPos(
                    splash,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                *detached_topmost = true;
            }
            let prev_above_target = GetWindow(target, GW_HWNDPREV).ok();
            let z_ok = prev_above_target == Some(splash);
            if need_geom || !z_ok {
                let insert_after = match prev_above_target {
                    Some(h) if !h.0.is_null() && h != splash => h,
                    _ => HWND_TOP,
                };
                let mut flags = SWP_NOACTIVATE;
                if !need_geom {
                    flags |= SWP_NOMOVE | SWP_NOSIZE;
                }
                if z_ok {
                    flags |= SWP_NOZORDER;
                }
                let _ = SetWindowPos(
                    splash,
                    insert_after,
                    applied_rect.x,
                    applied_rect.y,
                    applied_rect.width,
                    applied_rect.height,
                    flags,
                );
            }
        } else {
            // Normal launch flow: KEEP splash strictly HWND_TOPMOST above the booting Antigravity window
            // so Antigravity can NEVER flash white in front of the splash for even 1 frame!
            let ex = GetWindowLongPtrW(splash, GWL_EXSTYLE) as u32;
            let is_topmost = (ex & WS_EX_TOPMOST.0) != 0;
            *detached_topmost = false;

            if need_geom || !is_topmost {
                let mut flags = SWP_NOACTIVATE;
                if !need_geom {
                    flags |= SWP_NOMOVE | SWP_NOSIZE;
                }
                let _ = SetWindowPos(
                    splash,
                    HWND_TOPMOST,
                    applied_rect.x,
                    applied_rect.y,
                    applied_rect.width,
                    applied_rect.height,
                    flags,
                );
            }
        }

        Some(applied_rect)
    }
}

pub fn bring_window_to_front(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn is_window_alive(hwnd_raw: isize) -> bool {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe { IsWindow(hwnd).as_bool() }
}

fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Spawns Antigravity.exe using Win32 CreateProcessW with STARTF_TITLEISLINKNAME pointing
/// to a .lnk carrying System.AppUserModel.ID = "electron.app.Antigravity" so Windows 11
/// Taskbar reliably assigns the exact AUMID and merges onto the single pinned taskbar icon.
pub fn spawn_process_with_shortcut_aumid(
    exe_path: &std::path::Path,
    args: &[String],
    shortcut_lnk: Option<&std::path::Path>,
) -> Result<(), String> {
    let mut cmd_str = quote_win_arg(&exe_path.to_string_lossy());
    for a in args {
        cmd_str.push(' ');
        cmd_str.push_str(&quote_win_arg(a));
    }

    let mut exe_w: Vec<u16> = exe_path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut cmd_w: Vec<u16> = cmd_str.encode_utf16().chain(std::iter::once(0)).collect();
    let cwd_w: Option<Vec<u16>> = exe_path.parent().map(|p| {
        p.as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });

    let mut lnk_w: Option<Vec<u16>> = shortcut_lnk
        .filter(|p| p.exists())
        .map(|p| {
            p.as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect()
        });

    let mut si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    if let Some(ref mut title_buf) = lnk_w {
        si.dwFlags = STARTF_TITLEISLINKNAME;
        si.lpTitle = PWSTR(title_buf.as_mut_ptr());
    }

    let mut pi = PROCESS_INFORMATION::default();
    let cwd_pcwstr = cwd_w
        .as_ref()
        .map(|b| PCWSTR(b.as_ptr()))
        .unwrap_or(PCWSTR::null());

    unsafe {
        CreateProcessW(
            PCWSTR(exe_w.as_mut_ptr()),
            PWSTR(cmd_w.as_mut_ptr()),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            cwd_pcwstr,
            &si,
            &mut pi,
        )
        .map_err(|e| format!("CreateProcessW failed for {}: {}", exe_path.display(), e))?;

        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

fn fmt_rect(r: RECT) -> String {
    format!(
        "({},{},{},{} {}x{})",
        r.left,
        r.top,
        r.right,
        r.bottom,
        r.right - r.left,
        r.bottom - r.top
    )
}

fn describe_single_hwnd(hwnd: HWND) -> String {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
            return format!("HWND={}(invalid)", hwnd.0 as isize);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut cls_buf = [0u16; 128];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf);
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        let mut title_buf = [0u16; 128];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);

        let vis = IsWindowVisible(hwnd).as_bool();
        let zoomed = IsZoomed(hwnd).as_bool();
        let iconic = IsIconic(hwnd).as_bool();
        let dpi = GetDpiForWindow(hwnd);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let exstyle = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;

        let mut wr = RECT::default();
        let _ = GetWindowRect(hwnd, &mut wr);

        let mut er = RECT::default();
        let er_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut er as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .is_ok();

        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        let mut tl = POINT { x: cr.left, y: cr.top };
        let mut br = POINT { x: cr.right, y: cr.bottom };
        let _ = ClientToScreen(hwnd, &mut tl);
        let _ = ClientToScreen(hwnd, &mut br);
        let cr_scr = RECT {
            left: tl.x,
            top: tl.y,
            right: br.x,
            bottom: br.y,
        };

        let mut nc_enabled: BOOL = BOOL(0);
        let nc_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_ENABLED,
            &mut nc_enabled as *mut BOOL as *mut _,
            size_of::<BOOL>() as u32,
        )
        .is_ok();

        let mut corner_pref: u32 = 99;
        let corner_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &mut corner_pref as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        )
        .is_ok();

        let mut border_thick: u32 = 99;
        let bt_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_VISIBLE_FRAME_BORDER_THICKNESS,
            &mut border_thick as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        )
        .is_ok();

        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        );

        let mut rgn_rc = RECT::default();
        let rgn_kind = GetWindowRgnBox(hwnd, &mut rgn_rc);

        format!(
            "HWND={} pid={} cls='{}' title='{}' vis={} zoom={} icon={} dpi={} style=0x{:08X} ex=0x{:08X} wr={} ext={}({}) cli={} nc={}({}) corner={}({}) border_px={}({}) cloak={} rgn={}({})",
            hwnd.0 as isize,
            pid,
            cls,
            title,
            vis,
            zoomed,
            iconic,
            dpi,
            style,
            exstyle,
            fmt_rect(wr),
            if er_ok { fmt_rect(er) } else { "err".to_string() },
            er_ok,
            fmt_rect(cr_scr),
            nc_enabled.as_bool(),
            nc_ok,
            corner_pref,
            corner_ok,
            border_thick,
            bt_ok,
            cloaked,
            rgn_kind.0,
            fmt_rect(rgn_rc)
        )
    }
}

/// Read-only Win32/DWM diagnostics snapshot for debugging corner rounding / frame alignment.
pub fn collect_window_diagnostics(
    label: &str,
    target_hwnd_raw: isize,
    splash_hwnd_raw: isize,
) -> Vec<String> {
    let mut lines = Vec::new();
    unsafe {
        let fg = GetForegroundWindow();
        let fg_tag = if fg.0 as isize == splash_hwnd_raw && splash_hwnd_raw != 0 {
            "SPLASH"
        } else if fg.0 as isize == target_hwnd_raw && target_hwnd_raw != 0 {
            "TARGET"
        } else {
            "OTHER"
        };
        lines.push(format!(
            "[DIAG:{}] fg={}({}) -> {}",
            label,
            fg.0 as isize,
            fg_tag,
            describe_single_hwnd(fg)
        ));

        if splash_hwnd_raw != 0 {
            lines.push(format!(
                "[DIAG:{}] SPLASH: {}",
                label,
                describe_single_hwnd(HWND(splash_hwnd_raw as *mut _))
            ));
        }

        if target_hwnd_raw != 0 {
            let target = HWND(target_hwnd_raw as *mut _);
            lines.push(format!(
                "[DIAG:{}] TARGET: {}",
                label,
                describe_single_hwnd(target)
            ));

            // Enumerate direct child windows of target (e.g. Intermediate D3D Window / Chrome_RenderWidgetHostHWND)
            unsafe extern "system" fn child_cb(ch: HWND, lp: LPARAM) -> BOOL {
                let out = &mut *(lp.0 as *mut Vec<String>);
                out.push(describe_single_hwnd(ch));
                BOOL(1)
            }
            let mut children: Vec<String> = Vec::new();
            let _ = EnumChildWindows(
                target,
                Some(child_cb),
                LPARAM(&mut children as *mut Vec<String> as isize),
            );
            for (idx, c) in children.iter().enumerate() {
                lines.push(format!("[DIAG:{}]   CHILD[{}]: {}", label, idx, c));
            }
        }

        // Enumerate all visible top-level windows belonging to any Antigravity.exe process
        struct AllAgyCtx {
            pids: HashSet<u32>,
            out: Vec<String>,
        }
        unsafe extern "system" fn all_agy_cb(h: HWND, lp: LPARAM) -> BOOL {
            let ctx = &mut *(lp.0 as *mut AllAgyCtx);
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if ctx.pids.contains(&pid) && IsWindowVisible(h).as_bool() {
                ctx.out.push(describe_single_hwnd(h));
            }
            BOOL(1)
        }
        let mut all_ctx = AllAgyCtx {
            pids: collect_antigravity_pids(),
            out: Vec::new(),
        };
        let _ = EnumWindows(
            Some(all_agy_cb),
            LPARAM(&mut all_ctx as *mut AllAgyCtx as isize),
        );
        for (idx, w) in all_ctx.out.iter().enumerate() {
            lines.push(format!("[DIAG:{}]   AGY_VIS[{}]: {}", label, idx, w));
        }
    }
    lines
}
