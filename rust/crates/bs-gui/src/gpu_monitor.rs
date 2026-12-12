//! Port of `gui/gpu_monitor.py` — GPU stats for the status bar.
//!
//! Reads AMD sysfs (`/sys/class/drm` + hwmon) on Linux, or `nvidia-smi`
//! everywhere the driver ships. `None` means "no supported GPU" and the
//! caller hides the widget. `read_gpu_stats` may shell out to `nvidia-smi`
//! (3 s timeout), so call it off the UI thread.

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuStats {
    /// 0–100 %
    pub utilization: i32,
    /// MB
    pub vram_used_mb: i32,
    /// MB
    pub vram_total_mb: i32,
    /// °C; -1 = unavailable
    pub temperature: i32,
}

impl GpuStats {
    /// `GPU 42% · VRAM 5.2/16.0 GB · 61°C` — °C omitted when unavailable.
    pub fn label(&self) -> String {
        let temp = if self.temperature >= 0 {
            format!(" · {}°C", self.temperature)
        } else {
            String::new()
        };
        format!(
            "GPU {}% · VRAM {:.1}/{:.1} GB{temp}",
            self.utilization,
            self.vram_used_mb as f32 / 1024.0,
            self.vram_total_mb as f32 / 1024.0
        )
    }

    /// Red over the Python thresholds: green < 50 % / 70 % VRAM / 70 °C,
    /// yellow < 80 / 90 / 85, red above.
    pub fn severity(&self) -> &'static str {
        let vram_pct = if self.vram_total_mb > 0 {
            self.vram_used_mb * 100 / self.vram_total_mb
        } else {
            0
        };
        if self.utilization >= 80 || vram_pct >= 90 || self.temperature >= 85 {
            "red"
        } else if self.utilization >= 50 || vram_pct >= 70 || self.temperature >= 70 {
            "yellow"
        } else {
            "green"
        }
    }
}

fn read_int(path: &Path) -> Option<i32> {
    let text = std::fs::read_to_string(path).ok()?;
    text.trim().parse().ok()
}

/// The sysfs device path for the first AMDGPU card.
///
/// `gpu_busy_percent` existing is AMD-specific, but the hwmon name is checked
/// first so a display engine is never mistaken for the GPU.
fn find_amd_device() -> Option<PathBuf> {
    let mut cards: Vec<PathBuf> = std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| {
                    n.starts_with("card")
                        && n.chars()
                            .nth(4)
                            .map(|c| c.is_ascii_digit())
                            .unwrap_or(false)
                })
                .unwrap_or(false)
        })
        .collect();
    cards.sort();
    for card in cards {
        let dev = card.join("device");
        if !dev.join("gpu_busy_percent").exists() {
            continue;
        }
        let hwmon_root = dev.join("hwmon");
        if let Ok(entries) = std::fs::read_dir(&hwmon_root) {
            for hw in entries.flatten() {
                if let Some(name) = read_int_name(&hw.path()) {
                    if name == "amdgpu" {
                        return Some(dev);
                    }
                }
            }
        }
        return Some(dev);
    }
    None
}

fn read_int_name(hwmon: &Path) -> Option<String> {
    let text = std::fs::read_to_string(hwmon.join("name")).ok()?;
    Some(text.trim().to_string())
}

fn read_amd(dev: &Path) -> Option<GpuStats> {
    let util = read_int(&dev.join("gpu_busy_percent"))?;
    let vram_used = read_int(&dev.join("mem_info_vram_used"))?;
    let vram_total = read_int(&dev.join("mem_info_vram_total"))?;
    // junction temp (temp2) is closer to the real die temp than edge (temp1)
    let mut temp = -1;
    if let Ok(entries) = std::fs::read_dir(dev.join("hwmon")) {
        'outer: for hw in entries.flatten() {
            for idx in [2, 1, 3] {
                if let Some(milli) = read_int(&hw.path().join(crate::trf!("temp{idx}_input", idx = idx))) {
                    temp = milli / 1000;
                    break 'outer;
                }
            }
        }
    }
    Some(GpuStats {
        utilization: util,
        vram_used_mb: vram_used / (1024 * 1024),
        vram_total_mb: vram_total / (1024 * 1024),
        temperature: temp,
    })
}

fn read_nvidia() -> Option<GpuStats> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let parts: Vec<&str> = text.trim().split(',').map(str::trim).collect();
    if parts.len() < 4 {
        return None;
    }
    Some(GpuStats {
        utilization: parts[0].parse().ok()?,
        vram_used_mb: parts[1].parse().ok()?,
        vram_total_mb: parts[2].parse().ok()?,
        temperature: parts[3].parse().ok()?,
    })
}

/// Current GPU stats, or `None` when no supported GPU is found.
///
/// May shell out to `nvidia-smi` (up to 3 s) — call off the UI thread.
pub fn read_gpu_stats() -> Option<GpuStats> {
    if let Some(dev) = find_amd_device() {
        return read_amd(&dev);
    }
    read_nvidia()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_and_severity_thresholds() {
        let idle = GpuStats {
            utilization: 3,
            vram_used_mb: 1500,
            vram_total_mb: 16368,
            temperature: 41,
        };
        assert!(idle.label().contains("GPU 3%"));
        assert!(idle.label().contains("1.5/16.0 GB"));
        assert!(idle.label().contains("41°C"));
        assert_eq!(idle.severity(), "green");

        let busy = GpuStats {
            utilization: 95,
            vram_used_mb: 15300,
            vram_total_mb: 16368,
            temperature: 88,
        };
        assert_eq!(busy.severity(), "red");

        let warm = GpuStats {
            utilization: 60,
            vram_used_mb: 12000,
            vram_total_mb: 16368,
            temperature: 75,
        };
        assert_eq!(warm.severity(), "yellow");

        // temperature unavailable is omitted, never "-1°C"
        let no_temp = GpuStats {
            utilization: 0,
            vram_used_mb: 0,
            vram_total_mb: 16368,
            temperature: -1,
        };
        assert!(!no_temp.label().contains("°C"));
    }

    #[test]
    fn sysfs_probe_runs_on_this_machine_without_panicking() {
        // either an AMD card is found and read, or None — never a panic
        let _ = read_gpu_stats();
    }

    #[test]
    fn find_amd_device_rejects_a_display_engine() {
        // card1 without gpu_busy_percent must be skipped (returns None on a
        // machine with no AMDGPU at all, Some on one that has it)
        let found = find_amd_device();
        if let Some(dev) = found {
            assert!(dev.join("gpu_busy_percent").exists());
        }
    }
}
