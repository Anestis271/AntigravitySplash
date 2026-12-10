use crate::config::log_line;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrismPollResult {
    /// Gate is disabled or Obsidian Prism injection + settle period is complete.
    Satisfied,
    /// Just saw Obsidian Prism inject on this poll -> caller should reset visual stability streak!
    JustInjected,
    /// Waiting for Obsidian Prism to attach & inject into Antigravity.
    WaitingInjection,
    /// Injection logged; waiting post_prism_settle_ms for CSS/fonts/wallpaper to paint.
    WaitingSettle,
}

pub struct PrismGate {
    log_path: Option<PathBuf>,
    offset: u64,
    partial_line: String,
    agy_was_in_tray: bool,
    post_settle_ms: u64,
    injected_at: Option<Instant>,
    seen_daemon_boot: bool,
    tray_bypassed: bool,
}

impl PrismGate {
    /// Must be constructed BEFORE spawning Antigravity.exe so `offset` captures
    /// the exact end of `daemon.log` prior to this launch.
    pub fn snapshot_before_launch(
        log_path: Option<PathBuf>,
        agy_was_in_tray: bool,
        post_settle_ms: u64,
        debug: bool,
    ) -> Self {
        let offset = log_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);

        if let Some(ref p) = log_path {
            log_line(
                debug,
                &format!(
                    "Obsidian Prism gate enabled: log={} initial_offset={} agy_was_in_tray={} settle={}ms",
                    p.display(),
                    offset,
                    agy_was_in_tray,
                    post_settle_ms
                ),
            );
        }

        Self {
            log_path,
            offset,
            partial_line: String::new(),
            agy_was_in_tray,
            post_settle_ms,
            injected_at: None,
            seen_daemon_boot: false,
            tray_bypassed: false,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.log_path.is_some()
    }

    pub fn poll(&mut self, found_at: Option<Instant>, debug: bool) -> PrismPollResult {
        let Some(ref path) = self.log_path else {
            return PrismPollResult::Satisfied;
        };

        if let Some(t) = self.injected_at {
            if t.elapsed() >= Duration::from_millis(self.post_settle_ms) {
                return PrismPollResult::Satisfied;
            }
            return PrismPollResult::WaitingSettle;
        }

        if let Ok(meta) = fs::metadata(path) {
            let len = meta.len();
            if len < self.offset {
                // Log file rotated/truncated
                self.offset = 0;
                self.partial_line.clear();
            }
            if len > self.offset {
                if let Ok(mut f) = File::open(path) {
                    if f.seek(SeekFrom::Start(self.offset)).is_ok() {
                        let mut buf = Vec::new();
                        if let Ok(n) = f.read_to_end(&mut buf) {
                            self.offset += n as u64;
                            let chunk = String::from_utf8_lossy(&buf);
                            self.partial_line.push_str(&chunk);

                            while let Some(pos) = self.partial_line.find('\n') {
                                let line = self.partial_line[..pos].trim().to_string();
                                self.partial_line.drain(..=pos);

                                if line.contains("PrismDaemon started") && !self.seen_daemon_boot {
                                    self.seen_daemon_boot = true;
                                    log_line(debug, "Obsidian Prism daemon boot observed");
                                }

                                if line.contains("Attached & injected Obsidian Prism")
                                    && !line.contains("skipped-")
                                {
                                    self.injected_at = Some(Instant::now());
                                    log_line(
                                        debug,
                                        &format!(
                                            "Obsidian Prism UI injected! ({}) -> settling {}ms + visual check",
                                            line, self.post_settle_ms
                                        ),
                                    );
                                    return PrismPollResult::JustInjected;
                                }
                            }
                        }
                    }
                }
            }
        }

        // If Antigravity was already running in the system tray and simply unhid an already-styled window,
        // Obsidian Prism won't emit a fresh attach line; release gracefully after 2.2s grace.
        if self.agy_was_in_tray && !self.tray_bypassed {
            if let Some(t) = found_at {
                if t.elapsed() >= Duration::from_millis(2200) {
                    self.tray_bypassed = true;
                    log_line(
                        debug,
                        "Tray wake-up detected without new Prism re-attach after 2.2s -> assuming Prism UI already active",
                    );
                    self.injected_at = Some(Instant::now());
                    return PrismPollResult::Satisfied;
                }
            }
        }

        PrismPollResult::WaitingInjection
    }
}
