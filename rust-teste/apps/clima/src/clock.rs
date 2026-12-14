//! Match the Weather window's monitor when its foreground frame budget allows.

use super::*;
use comum::windows::core::PCWSTR;
use comum::windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use comum::windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
    HMONITOR, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use comum::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use std::thread;
use std::time::{Duration, Instant};

pub(super) const FRAME: u32 = WM_APP + 78;

/// Bound queue probes independently of the display rate. One probe can make a
/// pending forecast or visibility timer eligible for normal message dispatch.
pub(super) fn probe_due(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(100)) {
        return false;
    }
    *last = Some(now);
    true
}

// Duration in nanoseconds, short enough to publish atomically to the worker.
// Keep fractional refresh rates intact (e.g. 143.98 Hz and 59.94 Hz).
const NORMAL: u32 = 16_666_667;

fn period(hz: f64) -> Option<u32> {
    (5.0..=1000.0)
        .contains(&hz)
        .then(|| (1.0e9 / hz).round() as u32)
}

fn choose_period(local: u32, compositor: f64) -> u32 {
    let mode = local as f64;
    let screen = period(mode);
    if let Some(dwm) = period(compositor) {
        // EnumDisplaySettings supplies integer Hz. The compositor reports a
        // fraction for its display, which can differ on a second monitor.
        if screen.is_none() || (mode - compositor).abs() < 1.1 {
            return dwm;
        }
    }
    screen.unwrap_or(NORMAL)
}

fn display_period(monitor: HMONITOR) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let mut timing = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            let _ = EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            );
        }
        let _ = DwmGetCompositionTimingInfo(HWND::default(), &mut timing);
    }
    let hz = timing.rateRefresh.uiNumerator as f64 / timing.rateRefresh.uiDenominator as f64;
    choose_period(mode.dmDisplayFrequency, hz)
}

/// Match Shell's automatic light-mode cutoff without reading any file on a frame.
pub(super) fn light_mode(mode: Option<&str>) -> bool {
    match mode {
        Some("1") => true,
        Some("0") => false,
        _ => {
            let mut memory = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            let low_memory = unsafe { GlobalMemoryStatusEx(&mut memory).is_err() }
                || memory.ullTotalPhys <= 10 * 1024 * 1024 * 1024;
            low_memory || !thread::available_parallelism().is_ok_and(|n| n.get() > 4)
        }
    }
}

#[derive(Default)]
pub(super) struct Cadence {
    monitor: HMONITOR,
    refresh: u32,
    pub focused: bool,
    pub light: bool,
    over: u16,
    spare: u16,
    divisor: u32,
}

impl Cadence {
    pub fn watch(&mut self, window: HWND, changed: bool) {
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        if changed || self.refresh == 0 || self.monitor != monitor {
            self.monitor = monitor;
            self.refresh = display_period(monitor);
            self.divisor = 1;
            self.over = 0;
            self.spare = 0;
        }
    }

    fn interval(&self, multiple: u32) -> u32 {
        self.refresh
            .saturating_mul(multiple)
            .min(NORMAL)
            .max(self.refresh)
    }

    pub fn target(&self, requested: u32, high: bool) -> u32 {
        if requested == 0 {
            return 0;
        }
        if high && self.focused && !self.light && self.refresh > 0 {
            self.interval(self.divisor.max(1))
        } else {
            period(requested as f64).unwrap_or(NORMAL).max(self.refresh)
        }
    }

    // Use a slower cadence before reducing detail. A single resize or texture
    // upload cannot trigger a downshift. Recovery needs sustained headroom.
    pub fn record(&mut self, elapsed: Duration, interval: u32) {
        if !self.focused
            || self.light
            || self.refresh == 0
            || self.refresh >= NORMAL
            || interval > NORMAL
        {
            return;
        }
        let ns = elapsed.as_nanos().min(u32::MAX as u128) as u64;
        // EndDraw may wait for the current refresh. Allow ordinary vsync jitter.
        if ns * 5 > interval as u64 * 6 {
            self.over += 2;
        } else {
            self.over = self.over.saturating_sub(1);
        }
        if self.over >= 16 {
            if interval < NORMAL {
                self.divisor += 1;
            }
            self.over = 0;
            self.spare = 0;
        } else if self.divisor > 1 && ns * 5 < self.interval(self.divisor - 1) as u64 * 4 {
            self.spare += 1;
            if self.spare >= 180 {
                self.divisor -= 1;
                self.spare = 0;
                self.over = 0;
            }
        } else {
            self.spare = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_probes_are_bounded_on_fast_displays_and_after_sleep() {
        let t = Instant::now();
        let mut last = None;
        for ms in 0..1000 {
            assert_eq!(
                probe_due(&mut last, t + Duration::from_millis(ms)),
                ms % 100 == 0
            );
        }
        let later = t + Duration::from_secs(3600);
        assert!(probe_due(&mut last, later));
        assert!(!probe_due(&mut last, later));
    }
    #[test]
    fn fractional_refresh_keeps_monitor_precision() {
        assert_eq!(choose_period(143, 10_000_000. / 69_455.), 6_945_500);
        assert_eq!(choose_period(60, 59.94), 16_683_350);
        assert_eq!(choose_period(75, 144.), 13_333_333);
        assert_eq!(choose_period(0, f64::NAN), NORMAL);
        assert_eq!(choose_period(1, 120.), 8_333_333);
        assert_eq!(choose_period(144, f64::INFINITY), 6_944_444);
    }

    #[test]
    fn foreground_speed_respects_activity_and_light_mode() {
        let mut cadence = Cadence {
            refresh: 6_945_500,
            divisor: 1,
            ..Cadence::default()
        };
        assert_eq!(cadence.target(60, true), NORMAL);
        assert_eq!(cadence.target(30, true), 33_333_333);
        cadence.focused = true;
        assert_eq!(cadence.target(0, true), 0);
        assert_eq!(cadence.target(30, true), 6_945_500);
        assert_eq!(cadence.target(30, false), 33_333_333);
        cadence.light = true;
        assert_eq!(cadence.target(60, true), NORMAL);
        assert!(light_mode(Some("1")));
        assert!(!light_mode(Some("0")));
        cadence.light = false;
        cadence.refresh = 20_000_000;
        assert_eq!(cadence.target(60, true), 20_000_000);
        assert_eq!(cadence.target(60, false), 20_000_000);
    }

    #[test]
    fn sustained_load_steps_down_and_recovers_with_headroom() {
        let mut cadence = Cadence {
            refresh: 6_945_500,
            focused: true,
            divisor: 1,
            ..Cadence::default()
        };
        let initial = cadence.target(60, true);
        for _ in 0..7 {
            cadence.record(Duration::from_millis(10), initial);
        }
        assert_eq!(cadence.target(60, true), initial);
        cadence.record(Duration::from_millis(10), initial);
        let slow = cadence.target(60, true);
        assert_eq!(slow, initial * 2);
        for _ in 0..179 {
            cadence.record(Duration::from_millis(3), slow);
        }
        assert_eq!(cadence.target(60, true), slow);
        cadence.record(Duration::from_millis(3), slow);
        assert_eq!(cadence.target(60, true), initial);
    }
}
