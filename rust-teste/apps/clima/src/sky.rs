//! The Weather window owns its timer and target. Keep frame time independent of
//! forecast time, including across a resize, power transition or lost target.

use super::*;
use weather_sky::{Budget, DisplayWatch, Frame, Policy, Renderer, Scene, Surface, Timeline};

pub(super) const WATCH: usize = 3;

#[derive(Default)]
pub(super) struct Sky {
    renderer: Renderer,
    clock: frame_clock::FrameClock,
    timeline: Timeline,
    budget: Budget,
    display: DisplayWatch,
    policy: Policy,
    visible: bool,
    cadence: clock::Cadence,
    minute: i64,
    preferences: Option<std::time::SystemTime>,
    #[cfg(feature = "weather-preview")]
    pub preview: preview::Clock,
}

fn settings_stamp() -> Option<std::time::SystemTime> {
    ajustes::caminho_padrao()?.metadata().ok()?.modified().ok()
}

impl Sky {
    pub fn attach(&mut self, h: HWND) {
        self.settings();
        if !modo_foto() {
            #[cfg(feature = "weather-preview")]
            if !self.policy.permits_motion() && preview::active().is_some_and(|p| p.measure > 0) {
                eprintln!("Live benchmarks require motion. Use photo mode for static scenes.");
                std::process::exit(2);
            }
            self.display = DisplayWatch::attach(h);
            self.cadence.watch(h, true);
            // A measured preview is deliberately non-activating. Exercise the
            // foreground clock without taking focus away from the developer.
            #[cfg(feature = "weather-preview")]
            if preview::active().is_some_and(|p| p.measure > 0) {
                self.activate(true);
            }
            unsafe {
                SetTimer(h, WATCH, 1000, None);
            }
        }
    }

    pub fn shutdown(&mut self, h: HWND) {
        unsafe {
            let _ = KillTimer(h, WATCH);
        }
        *self = Self::default();
    }

    pub fn settings(&mut self) {
        self.preferences = settings_stamp();
        let prefs = ajustes::ler_padrao();
        self.policy = Policy::detect(prefs.get("reduzir_movimento").is_some_and(|v| v == "1"));
        self.cadence.light = clock::light_mode(prefs.get("modo_leve").map(String::as_str));
    }

    pub fn activate(&mut self, focused: bool) {
        self.cadence.focused = focused;
    }

    pub fn display_changed(&mut self, h: HWND) {
        self.cadence.watch(h, true);
    }

    pub fn preferences_changed(&mut self) -> bool {
        // The WacOS motion toggle is independent of Windows animation settings.
        // Only stat the file on the slow visibility timer, never on a frame.
        if self.visible && self.preferences != settings_stamp() {
            let previous = (self.policy, self.cadence.light);
            self.settings();
            return (self.policy, self.cadence.light) != previous;
        }
        false
    }

    pub unsafe fn power(&mut self, event: usize, payload: LPARAM) {
        self.display.event(event, payload);
        self.settings();
    }

    fn schedule(&mut self, h: HWND, interval: u32) {
        if interval == 0 && self.clock.interval() != 0 {
            self.timeline.pause();
        }
        self.clock.set(h, clock::FRAME, TIMER_SKY, interval);
    }

    pub fn suspend(&mut self, h: HWND) {
        self.schedule(h, 0);
    }

    // Return whether the owner needs to discard its transparent UI layer.
    pub fn watch(&mut self, h: HWND) -> bool {
        let occluded = app2d::s().hrt.as_ref().is_some_and(|target| unsafe {
            target
                .CheckWindowState()
                .contains(D2D1_WINDOW_STATE_OCCLUDED)
        });
        let visible = !occluded && self.display.exposed(h);
        if visible {
            self.cadence.watch(h, false);
        }
        let trimmed = self.renderer.trim_hidden(visible, Instant::now());
        let minute = (now_unix() / 60.) as i64;
        let refresh = visible && (!self.visible || self.minute != minute);
        if !visible {
            self.suspend(h);
        } else if refresh {
            // Static skies still follow the sun and hourly forecasts.
            if !self.visible {
                self.settings();
            }
            app2d::invalidate();
        }
        self.minute = minute;
        self.visible = visible;
        trimmed || refresh
    }

    pub fn tick(&mut self, h: HWND) {
        self.clock.ack();
        if self.clock.interval() == 0 {
            return;
        }
        if unsafe { IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() } {
            self.suspend(h);
        } else {
            app2d::invalidate();
        }
    }

    /// A 59.94 Hz or faster clock will paint the accumulated wheel input.
    /// Slower and still skies need an explicit redraw for responsive scrolling.
    pub fn can_defer_scroll(&self) -> bool {
        matches!(self.clock.interval(), 1..=16_700_000)
    }

    pub fn cache_content(&self) -> bool {
        #[cfg(feature = "weather-preview")]
        if weather_sky::preview::active().is_some_and(|p| p.measure > 0) {
            return true;
        }
        self.clock.interval() > 0
    }

    pub fn record(&mut self, start: Instant) {
        if self.clock.interval() > 0 {
            let elapsed = start.elapsed();
            self.cadence.record(elapsed, self.clock.interval());
            self.budget.record(elapsed.as_secs_f32() * 1000.);
        }
        if app2d::s().rt.is_none() {
            self.renderer.release();
        } else if let Some(target) = &app2d::s().hrt {
            // Consume the previous EndDraw's occlusion bit. The next query
            // in watch() then reports the current visibility.
            let _ = unsafe { target.CheckWindowState() };
        }
        #[cfg(feature = "weather-preview")]
        self.preview.record(start);
    }

    pub fn draw(&mut self, area: RectF, wx: &Wx) {
        let now = Instant::now();
        let utc = now_unix();
        let animate = self.visible && wx.ok && self.policy.permits_motion();
        let quality = self.budget.quality(self.policy);
        let frame = if !self.visible {
            // A resize or paint can arrive while the window is hidden. Leave
            // the motion clock parked and retain its phase for the next show.
            Frame::still(Scene::resolve(&wx.observation, utc))
        } else if wx.ok {
            self.timeline.update(&wx.observation, utc, now, animate)
        } else {
            Frame::still(Scene::default())
        };
        #[cfg(feature = "weather-preview")]
        let (frame, quality) = if let Some(scene) = weather_sky::preview::active() {
            let frame = if animate || modo_foto() {
                scene.frame(self.preview.elapsed())
            } else {
                scene.still_frame()
            };
            let q = if modo_foto() {
                scene.quality
            } else {
                scene.quality.min(quality)
            };
            (frame, q)
        } else {
            (frame, quality)
        };
        #[cfg(feature = "weather-preview")]
        let animate = animate && !weather_sky::preview::active().is_some_and(|p| p.reduced);
        let fps = if animate {
            let rate = |scene| self.budget.rate(Surface::App, self.policy, scene, quality);
            // An unknown -> known blend starts with the neutral frame. Give
            // the destination a chance to drive that first animation tick.
            let value = rate(frame.scene);
            if value == 0 {
                rate(Scene::resolve(&wx.observation, utc))
            } else {
                value
            }
        } else {
            0
        };
        let interval = self
            .cadence
            .target(fps, quality == weather_sky::Quality::High);
        self.schedule(wnd(), interval);
        self.renderer.draw(rt(), area, frame, Surface::App, quality);
    }
}
