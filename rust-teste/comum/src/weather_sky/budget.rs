//! Surface-specific layout and bounded work. WacOS owns the windows and schedules redraws.

use super::Scene;
use crate::RectF;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemServices::{
    GUID_POWER_SAVING_STATUS, GUID_SESSION_DISPLAY_STATUS,
};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Surface {
    App,
    Small,
    Medium,
    Large,
}

impl Surface {
    pub fn widget(w: f32, h: f32) -> Self {
        if h > 240. {
            Self::Large
        } else if w > 240. {
            Self::Medium
        } else {
            Self::Small
        }
    }
    pub(super) fn body(self, x: f32, angle: f32) -> (f32, f32, f32) {
        let high = angle.clamp(0., 90.).to_radians().sin();
        // Keep the body clear of the left-aligned temperature and the hourly strip.
        match self {
            Self::App => (0.5 + 0.36 * x, 0.36 - 0.29 * high, 0.024),
            Self::Small => (0.73 + 0.115 * x, 0.37 - 0.16 * high, 0.059),
            Self::Medium => (0.50 + 0.09 * x, 0.32 - 0.15 * high, 0.052),
            Self::Large => (0.50 + 0.10 * x, 0.175 - 0.078 * high, 0.032),
        }
    }
    pub(super) fn particles(self, area: RectF, q: Quality) -> usize {
        let pixels = (area.right - area.left) * (area.bottom - area.top);
        let scale = match q {
            Quality::High => 1.,
            Quality::Balanced => 0.63,
            Quality::Low => 0.32,
        };
        let full = match self {
            Self::App => (pixels / 1220.).clamp(55., 830.),
            Self::Small => 38.,
            Self::Medium => 65.,
            Self::Large => 104.,
        };
        (full * scale).round() as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, PartialOrd, Ord)]
pub enum Quality {
    Low,
    Balanced,
    #[default]
    High,
}

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub struct Policy {
    pub reduced: bool,
    pub saver: bool,
    pub battery: bool,
    pub remote: bool,
}

pub fn windows_reduces_motion() -> bool {
    let mut enabled = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    !enabled.as_bool()
}

impl Policy {
    pub fn detect(reduced: bool) -> Self {
        unsafe {
            let mut power = SYSTEM_POWER_STATUS::default();
            let read = GetSystemPowerStatus(&mut power).is_ok();
            Self {
                reduced: reduced || windows_reduces_motion(),
                saver: read && power.SystemStatusFlag == 1,
                battery: read && power.ACLineStatus == 0,
                remote: GetSystemMetrics(SM_REMOTESESSION) != 0,
            }
        }
    }
    pub fn permits_motion(self) -> bool {
        !self.reduced && !self.saver && !self.remote
    }
}

/// Follow session display notifications without polling the power subsystem per frame.
#[derive(Default)]
pub struct DisplayWatch {
    handles: Vec<HPOWERNOTIFY>,
    off: bool,
}

impl DisplayWatch {
    pub fn attach(window: HWND) -> Self {
        let handles = [GUID_SESSION_DISPLAY_STATUS, GUID_POWER_SAVING_STATUS]
            .iter()
            .filter_map(|guid| unsafe {
                RegisterPowerSettingNotification(window, guid, DEVICE_NOTIFY_WINDOW_HANDLE).ok()
            })
            .collect();
        Self {
            handles,
            off: false,
        }
    }

    /// # Safety
    /// Pass only the event and payload supplied by WM_POWERBROADCAST.
    pub unsafe fn event(&mut self, event: usize, payload: LPARAM) {
        if event == PBT_POWERSETTINGCHANGE as usize && payload.0 != 0 {
            let info = &*(payload.0 as *const POWERBROADCAST_SETTING);
            let setting = info.PowerSetting;
            if setting == GUID_SESSION_DISPLAY_STATUS && info.DataLength > 0 {
                self.off = info.Data[0] != 1;
            }
        }
    }

    /// DWM may keep a covered swap chain composited. Check ordinary opaque
    /// windows above this one at the owner's low-frequency visibility check.
    /// Be conservative about translucent overlays and partial coverage.
    pub fn exposed(&self, wnd: HWND) -> bool {
        if !self.visible(wnd) {
            return false;
        }
        unsafe {
            let mut bounds = RECT::default();
            if GetWindowRect(wnd, &mut bounds).is_err() {
                return true;
            }
            let _ = DwmGetWindowAttribute(
                wnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut bounds as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            );
            let mut cursor = wnd;
            // Bound the walk even if z-order changes during enumeration.
            for _ in 0..96 {
                let Ok(above) = GetWindow(cursor, GW_HWNDPREV) else {
                    break;
                };
                if above == wnd || above == cursor {
                    break;
                }
                cursor = above;
                let mut rect = RECT::default();
                if !IsWindowVisible(above).as_bool()
                    || GetWindowRect(above, &mut rect).is_err()
                    || !contains(rect, bounds)
                    || GetWindowLongW(above, GWL_EXSTYLE) as u32
                        & (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW).0
                        != 0
                    || !self.visible(above)
                {
                    continue;
                }
                // Exclude the invisible resize borders around a normal window.
                let _ = DwmGetWindowAttribute(
                    above,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut rect as *mut RECT).cast(),
                    std::mem::size_of::<RECT>() as u32,
                );
                if contains(rect, bounds) {
                    return false;
                }
            }
        }
        true
    }

    pub fn visible(&self, wnd: HWND) -> bool {
        if self.off || wnd.0.is_null() {
            return false;
        }
        unsafe {
            if !IsWindowVisible(wnd).as_bool()
                || IsIconic(wnd).as_bool()
                || MonitorFromWindow(wnd, MONITOR_DEFAULTTONULL).0.is_null()
            {
                return false;
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(wnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            cloaked == 0
        }
    }
}

fn contains(outer: RECT, inner: RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

impl Drop for DisplayWatch {
    fn drop(&mut self) {
        for handle in self.handles.drain(..) {
            let _ = unsafe { UnregisterPowerSettingNotification(handle) };
        }
    }
}

/// A sustained overrun drops a level. A longer period of headroom is required
/// to promote it again. Ignore one-off device initialization and resize costs.
#[derive(Default)]
pub struct Budget {
    level: Quality,
    slow: u16,
    fast: u16,
}

impl Budget {
    pub fn quality(&self, policy: Policy) -> Quality {
        if policy.saver || policy.remote {
            Quality::Low
        } else if policy.battery {
            self.level.min(Quality::Balanced)
        } else {
            self.level
        }
    }

    pub fn fps(&self, surface: Surface, policy: Policy, scene: Scene) -> u32 {
        self.rate(surface, policy, scene, self.quality(policy))
    }

    pub fn rate(&self, surface: Surface, policy: Policy, scene: Scene, quality: Quality) -> u32 {
        if surface != Surface::App || !policy.permits_motion() || scene.known == 0. {
            return 0;
        }
        let active = scene.precipitation() > 0.01 || scene.dust > 0. || scene.wind > 0.6;
        match quality.min(self.quality(policy)) {
            Quality::High if active => 60,
            Quality::High => 30,
            Quality::Balanced if active => 30,
            Quality::Balanced => 20,
            Quality::Low => 15,
        }
    }

    pub fn record(&mut self, elapsed_ms: f32) {
        // An HWND paint includes EndDraw, which can wait for the next
        // refresh. Do not penalize normal jitter on 59.94 Hz displays.
        let limit = 18.;
        if elapsed_ms > limit {
            self.slow += 1;
            self.fast = 0;
        } else {
            self.slow = self.slow.saturating_sub(1);
            self.fast = if elapsed_ms < limit * 0.67 {
                self.fast + 1
            } else {
                0
            };
        }
        if self.slow >= 8 {
            self.level = match self.level {
                Quality::High => Quality::Balanced,
                _ => Quality::Low,
            };
            self.slow = 0;
        } else if self.fast >= 120 {
            self.level = match self.level {
                Quality::Low => Quality::Balanced,
                _ => Quality::High,
            };
            self.fast = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rf,
        weather_sky::{Observation, Report},
    };
    #[test]
    fn budget_limits_and_power_policy() {
        let mut b = Budget::default();
        let scene = Scene::resolve(
            &Observation {
                report: Report::from_code(75),
                ..Default::default()
            },
            0.,
        );
        let p = Policy::default();
        assert_eq!(b.fps(Surface::App, p, scene), 60);
        for widget in [Surface::Small, Surface::Medium, Surface::Large] {
            for quality in [Quality::High, Quality::Balanced, Quality::Low] {
                assert_eq!(b.rate(widget, p, scene, quality), 0);
            }
        }
        assert_eq!(b.rate(Surface::App, p, scene, Quality::Low), 15);
        for quiet in [
            Policy { reduced: true, ..p },
            Policy { saver: true, ..p },
            Policy { remote: true, ..p },
        ] {
            assert_eq!(b.fps(Surface::App, quiet, scene), 0);
            assert_eq!(b.fps(Surface::Medium, quiet, scene), 0);
        }
        let battery = Policy { battery: true, ..p };
        assert_eq!(b.fps(Surface::App, battery, scene), 30);
        assert_eq!(b.fps(Surface::Large, battery, scene), 0);
        for _ in 0..16 {
            b.record(25.);
        }
        assert_eq!(b.quality(p), Quality::Low);
        for _ in 0..119 {
            b.record(4.);
        }
        assert_eq!(b.quality(p), Quality::Low);
        b.record(4.);
        assert_eq!(b.quality(p), Quality::Balanced);
        assert!(!DisplayWatch::default().visible(HWND::default()));
    }
    #[test]
    fn partial_coverage_keeps_motion_eligible() {
        let area = RECT {
            left: -120,
            top: 42,
            right: 278,
            bottom: 310,
        };
        assert!(contains(area, area));
        assert!(!contains(RECT { right: 277, ..area }, area));
        assert!(!contains(RECT { left: -119, ..area }, area));
        assert!(!DisplayWatch::default().exposed(HWND::default()));
    }

    #[test]
    fn resizing_adapts_composition_and_caps_work() {
        let sizes = [
            (170., 170., Surface::Small),
            (356., 170., Surface::Medium),
            (356., 356., Surface::Large),
        ];
        let mut last = 0;
        for (w, h, s) in sizes {
            assert_eq!(Surface::widget(w, h), s);
            let n = s.particles(rf(0., 0., w, h), Quality::High);
            assert!(n > last && n < 120);
            last = n;
            for x in [-1., 0., 1.] {
                let (cx, cy, r) = s.body(x, 30.);
                assert!(cx - r > 0.35 && cx + r < 1. && cy + r < 0.5);
            }
        }
        assert_eq!(
            Surface::App.particles(rf(0., 0., 7000., 4200.), Quality::High),
            830
        );
    }
}
