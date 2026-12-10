use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SplashConfig {
    pub greeting: String,
    pub antigravity_exe: String,
    pub extra_args: Vec<String>,
    pub speed: f64,
    pub min_logo_hold_ms: u64,
    pub ready_timeout_ms: u64,
    pub cooldown_minutes: u64,
    pub only_first_launch_of_day: bool,
    pub skip_if_already_running: bool,
    pub allow_esc_skip: bool,
    pub enable_debug_log: bool,
    pub wait_for_obsidian_prism: bool,
    pub obsidian_prism_log_path: String,
    pub post_prism_settle_ms: u64,
    pub corner_radius: u32,
}

impl Default for SplashConfig {
    fn default() -> Self {
        Self {
            greeting: "Welcome Anestis".to_string(),
            antigravity_exe: String::new(),
            extra_args: vec!["--remote-debugging-port=0".to_string()],
            speed: 1.0,
            min_logo_hold_ms: 380,
            ready_timeout_ms: 15000,
            cooldown_minutes: 0,
            only_first_launch_of_day: false,
            skip_if_already_running: true,
            allow_esc_skip: true,
            enable_debug_log: true,
            wait_for_obsidian_prism: true,
            obsidian_prism_log_path: String::new(),
            post_prism_settle_ms: 550,
            corner_radius: 8,
        }
    }
}

impl SplashConfig {
    pub fn resolved_antigravity_exe(&self) -> PathBuf {
        if !self.antigravity_exe.trim().is_empty() {
            return PathBuf::from(self.antigravity_exe.trim());
        }
        let local_app_data = std::env::var("LOCALAPPDATA").unwrap_or_default();
        PathBuf::from(local_app_data)
            .join("Programs")
            .join("antigravity")
            .join("Antigravity.exe")
    }

    pub fn resolved_obsidian_prism_log(&self) -> Option<PathBuf> {
        if !self.wait_for_obsidian_prism {
            return None;
        }
        if !self.obsidian_prism_log_path.trim().is_empty() {
            let p = PathBuf::from(self.obsidian_prism_log_path.trim());
            return if p.exists() || p.parent().map(|d| d.exists()).unwrap_or(false) {
                Some(p)
            } else {
                None
            };
        }
        let user_profile = std::env::var("USERPROFILE").ok()?;
        let plugin_dir = PathBuf::from(user_profile)
            .join(".gemini")
            .join("config")
            .join("plugins")
            .join("obsidian-prism");
        if plugin_dir.join("plugin.json").exists() || plugin_dir.join("daemon.log").exists() {
            Some(plugin_dir.join("daemon.log"))
        } else {
            None
        }
    }

    pub fn clamped_speed(&self) -> f64 {
        self.speed.clamp(0.4, 3.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct AgySavedWindowState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_maximized: bool,
    pub is_full_screen: bool,
}

/// Reads Antigravity's own `%APPDATA%\Antigravity\window_state.json` (which Antigravity updates
/// whenever the user moves, resizes, or closes its window) so our splash opens directly at
/// the true latest position (Position B) instead of a stale cached Position A.
pub fn load_antigravity_window_state() -> Option<AgySavedWindowState> {
    #[derive(Deserialize)]
    struct RawState {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        #[serde(rename = "isMaximized", default)]
        is_maximized: bool,
        #[serde(rename = "isFullScreen", default)]
        is_full_screen: bool,
    }

    let appdata = std::env::var("APPDATA").ok()?;
    let path = PathBuf::from(appdata).join("Antigravity").join("window_state.json");
    let text = fs::read_to_string(&path).ok()?;
    let raw: RawState = serde_json::from_str(&text).ok()?;
    if raw.width < 200 || raw.height < 200 {
        return None;
    }
    Some(AgySavedWindowState {
        x: raw.x,
        y: raw.y,
        width: raw.width,
        height: raw.height,
        is_maximized: raw.is_maximized,
        is_full_screen: raw.is_full_screen,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppStateCache {
    pub last_rect: Option<WindowRect>,
    pub last_played_epoch: u64,
    pub last_played_day: String,
}

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub preview_mode: bool,
    pub preview_hold_ms: u64,
    pub force: bool,
    pub inspect_agy: bool,
    pub custom_config_path: Option<PathBuf>,
    pub forwarded_args: Vec<String>,
}

impl LaunchOptions {
    pub fn parse_from_env() -> Self {
        let mut preview_mode = false;
        let mut preview_hold_ms = 1600u64;
        let mut force = false;
        let mut inspect_agy = false;
        let mut custom_config_path = None;
        let mut forwarded_args = Vec::new();

        let mut args = std::env::args().skip(1).peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--preview" | "--demo" => preview_mode = true,
                "--force" => force = true,
                "--inspect-agy" => inspect_agy = true,
                "--preview-hold" => {
                    if let Some(val) = args.next() {
                        if let Ok(ms) = val.parse::<u64>() {
                            preview_hold_ms = ms;
                        }
                    }
                }
                "--config" => {
                    if let Some(val) = args.next() {
                        custom_config_path = Some(PathBuf::from(val));
                    }
                }
                _ => forwarded_args.push(arg),
            }
        }

        Self {
            preview_mode,
            preview_hold_ms,
            force,
            inspect_agy,
            custom_config_path,
            forwarded_args,
        }
    }
}

pub fn app_local_data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join("agy-splash");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn app_roaming_config_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| app_local_data_dir());
    let dir = base.join("agy-splash");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_or_create_config(custom_path: Option<&Path>) -> (SplashConfig, PathBuf) {
    if let Some(p) = custom_path {
        if let Ok(text) = fs::read_to_string(p) {
            if let Ok(cfg) = serde_json::from_str::<SplashConfig>(&text) {
                return (cfg, p.to_path_buf());
            }
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let portable = exe_dir.join("config.json");
            if portable.exists() {
                if let Ok(text) = fs::read_to_string(&portable) {
                    if let Ok(cfg) = serde_json::from_str::<SplashConfig>(&text) {
                        return (cfg, portable);
                    }
                }
            }
        }
    }

    let roaming = app_roaming_config_dir().join("config.json");
    if roaming.exists() {
        if let Ok(text) = fs::read_to_string(&roaming) {
            if let Ok(cfg) = serde_json::from_str::<SplashConfig>(&text) {
                return (cfg, roaming);
            }
        }
    }

    let default_cfg = SplashConfig::default();
    if let Ok(pretty) = serde_json::to_string_pretty(&default_cfg) {
        let _ = fs::write(&roaming, pretty);
    }
    (default_cfg, roaming)
}

pub fn load_state_cache() -> AppStateCache {
    let path = app_local_data_dir().join("state.json");
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_state_cache(cache: &AppStateCache) {
    let path = app_local_data_dir().join("state.json");
    if let Ok(pretty) = serde_json::to_string_pretty(cache) {
        let _ = fs::write(path, pretty);
    }
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn today_local_string() -> String {
    // Windows local date via GetLocalTime without external chrono dependency
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
}

pub fn should_skip_by_policy(cfg: &SplashConfig, cache: &AppStateCache) -> Option<&'static str> {
    if cfg.only_first_launch_of_day {
        let today = today_local_string();
        if cache.last_played_day == today {
            return Some("already played today");
        }
    }
    if cfg.cooldown_minutes > 0 && cache.last_played_epoch > 0 {
        let now = now_epoch_secs();
        let cooldown_secs = cfg.cooldown_minutes.saturating_mul(60);
        if now.saturating_sub(cache.last_played_epoch) < cooldown_secs {
            return Some("within cooldown window");
        }
    }
    None
}

pub fn merged_launch_args(cfg: &SplashConfig, forwarded: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for a in &cfg.extra_args {
        if !a.is_empty() && !out.iter().any(|x| x == a) {
            out.push(a.clone());
        }
    }
    for a in forwarded {
        if !a.is_empty() && !out.iter().any(|x| x == a) {
            out.push(a.clone());
        }
    }
    out
}

pub fn log_line(enabled: bool, msg: &str) {
    if !enabled {
        return;
    }
    let path = app_local_data_dir().join("splash.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 256 * 1024 {
            let _ = fs::write(&path, "");
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {}", now_epoch_secs(), msg);
    }
}
