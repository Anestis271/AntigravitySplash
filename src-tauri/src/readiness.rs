use std::ffi::c_void;
use std::mem::size_of;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

const PW_CLIENTONLY: u32 = 0x0000_0001;
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
const PW_CLIENT_FULLCONTENT: u32 = PW_CLIENTONLY | PW_RENDERFULLCONTENT;
const GRID_W: usize = 96;
const GRID_H: usize = 64;

#[derive(Debug, Clone)]
pub struct FrameSample {
    pub grid: Vec<u8>,
    pub all_zero: bool,
    pub non_bg_ratio: f32,
    pub sidebar_edges: u32,
    pub top_edges: u32,
    pub main_edges: u32,
    pub bottom_edges: u32,
}

impl FrameSample {
    pub fn has_real_ui(&self) -> bool {
        if self.all_zero || self.non_bg_ratio < 0.012 {
            return false;
        }
        let active_zones = [
            self.sidebar_edges >= 10,
            self.main_edges >= 10,
            self.bottom_edges >= 10,
            self.top_edges >= 8,
        ]
        .into_iter()
        .filter(|&b| b)
        .count();

        active_zones >= 2 && (self.sidebar_edges >= 10 || self.bottom_edges >= 10)
    }

    pub fn mean_diff(&self, other: &FrameSample) -> f32 {
        if self.grid.len() != other.grid.len() || self.grid.is_empty() {
            return 255.0;
        }
        let sum: u32 = self
            .grid
            .iter()
            .zip(other.grid.iter())
            .map(|(&a, &b)| (a as i32 - b as i32).unsigned_abs())
            .sum();
        sum as f32 / self.grid.len() as f32
    }
}

struct GdiGuard {
    screen_dc: HDC,
    mem_dc: HDC,
    old_obj: HGDIOBJ,
    hbmp: HBITMAP,
}

impl Drop for GdiGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    let _ = SelectObject(self.mem_dc, self.old_obj);
                }
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.hbmp.is_invalid() {
                let _ = DeleteObject(self.hbmp);
            }
            if !self.screen_dc.is_invalid() {
                let _ = ReleaseDC(HWND::default(), self.screen_dc);
            }
        }
    }
}

/// Captures Antigravity's DirectComposition client surface ONLY (`PW_CLIENTONLY | PW_RENDERFULLCONTENT`)
/// so Windows 11 DWM never triggers non-client `WM_NCPAINT` / white square GDI frame corners!
pub fn sample_window_visual(hwnd_raw: isize) -> Option<FrameSample> {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if !(200..=10000).contains(&w) || !(200..=10000).contains(&h) {
            return None;
        }

        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let Ok(hbmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
        else {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        };
        if hbmp.is_invalid() || bits_ptr.is_null() {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        }

        let old_obj = SelectObject(mem_dc, hbmp);
        let _guard = GdiGuard {
            screen_dc,
            mem_dc,
            old_obj,
            hbmp,
        };

        let ok = PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(PW_CLIENT_FULLCONTENT));
        if !ok.as_bool() {
            return None;
        }

        let total_bytes = (w as usize) * (h as usize) * 4;
        let pixels = std::slice::from_raw_parts(bits_ptr as *const u8, total_bytes);

        // Downsample interior (skip outer 3% to ignore invisible Win10/11 border shadow)
        let pad_x = ((w as f32) * 0.03) as usize;
        let pad_y = ((h as f32) * 0.02) as usize;
        let inner_w = (w as usize).saturating_sub(pad_x * 2).max(1);
        let inner_h = (h as usize).saturating_sub(pad_y * 2).max(1);

        let mut grid = Vec::with_capacity(GRID_W * GRID_H);
        let mut hist = [0u32; 256];
        let mut all_zero = true;

        for gy in 0..GRID_H {
            let py = pad_y + (gy * inner_h) / GRID_H;
            let row_off = py * (w as usize) * 4;
            for gx in 0..GRID_W {
                let px = pad_x + (gx * inner_w) / GRID_W;
                let idx = row_off + px * 4;
                let b = pixels[idx] as u32;
                let g = pixels[idx + 1] as u32;
                let r = pixels[idx + 2] as u32;
                if (r | g | b) != 0 {
                    all_zero = false;
                }
                let luma = ((r * 77 + g * 150 + b * 29) >> 8) as u8;
                grid.push(luma);
                hist[luma as usize] += 1;
            }
        }

        // Dominant background luminance (mode)
        let mut bg_luma = 0u8;
        let mut bg_count = 0u32;
        for (lvl, &cnt) in hist.iter().enumerate() {
            if cnt > bg_count {
                bg_count = cnt;
                bg_luma = lvl as u8;
            }
        }

        let non_bg_count = grid
            .iter()
            .filter(|&&v| (v as i32 - bg_luma as i32).abs() >= 10)
            .count();
        let non_bg_ratio = non_bg_count as f32 / (GRID_W * GRID_H) as f32;

        let mut sidebar_edges = 0u32;
        let mut top_edges = 0u32;
        let mut main_edges = 0u32;
        let mut bottom_edges = 0u32;

        for gy in 0..(GRID_H - 1) {
            for gx in 0..(GRID_W - 1) {
                let c = grid[gy * GRID_W + gx] as i32;
                let right = grid[gy * GRID_W + (gx + 1)] as i32;
                let down = grid[(gy + 1) * GRID_W + gx] as i32;
                let is_edge = (c - right).abs() >= 10 || (c - down).abs() >= 10;
                if !is_edge {
                    continue;
                }

                if gy < 8 {
                    top_edges += 1;
                } else if gx < 21 && gy < 60 {
                    sidebar_edges += 1;
                } else if gx >= 23 && gy >= 14 && gy < 46 {
                    main_edges += 1;
                } else if gx >= 23 && gy >= 46 && gy < 61 {
                    bottom_edges += 1;
                }
            }
        }

        Some(FrameSample {
            grid,
            all_zero,
            non_bg_ratio,
            sidebar_edges,
            top_edges,
            main_edges,
            bottom_edges,
        })
    }
}
