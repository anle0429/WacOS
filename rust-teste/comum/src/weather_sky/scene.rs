//! Continuous layer weights and a monotonic motion clock. Rendering never mutates the forecast.

use super::{light::Light, Condition, Observation};
use std::time::Instant;

const TRANSITION: f64 = 2.8;

pub(super) fn smooth(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Scene {
    pub(super) light: Light,
    pub(super) known: f32,
    pub(super) cover: f32,
    pub(super) wisps: f32,
    pub(super) fog: f32,
    pub(super) dust: f32,
    pub(super) smoke: f32,
    pub(super) warmth: f32,
    pub(super) frost: f32,
    pub(super) squall: f32,
    pub(super) thunder: f32,
    pub(super) drizzle: f32,
    pub(super) rain: f32,
    pub(super) snow: f32,
    pub(super) grains: f32,
    pub(super) ice: f32,
    pub(super) drift: f32,
    pub(super) wind: f32,
    pub(super) crosswind: f32,
    pub(super) headwind: f32,
}

impl Scene {
    pub fn resolve(obs: &Observation, utc: f64) -> Self {
        use Condition::*;
        let r = obs.report;
        let family = r.condition;
        let mut s = Self {
            light: Light::resolve(obs, utc),
            known: 1.,
            ..Self::default()
        };
        // Values are art direction, not inferred weather readings. Only a weather
        // report can turn on a precipitation, storm, dust or smoke system.
        let (clouds, wind, strength) = match family {
            Unknown => {
                return Self {
                    cover: 0.65,
                    ..Self::default()
                }
            }
            Clear => (0., 6., 0.),
            MostlyClear => (0.18, 8., 0.),
            PartlyCloudy => (0.48, 12., 0.),
            MostlyCloudy => (0.75, 15., 0.),
            Cloudy => (1., 12., 0.),
            Foggy => {
                s.fog = 0.90;
                s.frost = if r.rime { 0.78 } else { 0. };
                (0.86, 4., 0.)
            }
            Haze => {
                s.fog = 0.44;
                s.warmth = 0.30;
                (0.23, 5., 0.)
            }
            Smoky => {
                s.smoke = 0.92;
                s.fog = 0.61;
                (0.46, 16., 0.)
            }
            BlowingDust => {
                s.dust = 1.;
                s.fog = 0.60;
                (0.24, 61., 0.)
            }
            Breezy => {
                s.wisps = 0.53;
                (0.23, 25., 0.)
            }
            Windy => {
                s.wisps = 0.95;
                (0.52, 54., 0.)
            }
            Drizzle => {
                s.fog = 0.23;
                (0.85, 10., 0.22)
            }
            Rain => (0.90, 18., 0.56),
            HeavyRain => {
                s.fog = 0.24;
                (1., 32., 0.96)
            }
            SunShowers => (0.36, 13., 0.36),
            IsolatedThunderstorms => {
                s.thunder = 0.35;
                (0.55, 19., 0.25)
            }
            ScatteredThunderstorms => {
                s.thunder = 0.56;
                (0.72, 25., 0.48)
            }
            Thunderstorms => {
                s.thunder = 0.74;
                (0.94, 30., 0.68)
            }
            StrongStorms => {
                s.thunder = 1.;
                s.squall = 0.29;
                s.fog = 0.18;
                (1., 53., 1.)
            }
            Hot => {
                s.warmth = 1.;
                s.fog = 0.16;
                (0.05, 4., 0.)
            }
            Frigid => {
                s.warmth = -1.;
                s.frost = 0.82;
                (0.10, 6., 0.)
            }
            Hail => {
                s.thunder = 0.77;
                (0.94, 34., 0.82)
            }
            Flurries => (0.60, 10., 0.25),
            Snow => (0.88, 14., 0.58),
            SunFlurries => (0.31, 11., 0.30),
            Sleet => (0.93, 24., 0.64),
            WintryMix => (0.86, 18., 0.60),
            HeavySnow => {
                s.fog = 0.31;
                (1., 23., 0.94)
            }
            BlowingSnow => {
                s.drift = 0.93;
                s.fog = 0.36;
                (0.75, 59., 0.52)
            }
            Blizzard => {
                s.drift = 1.;
                s.fog = 0.79;
                s.squall = 0.56;
                (1., 83., 1.)
            }
            FreezingDrizzle => {
                s.frost = 0.56;
                s.fog = 0.37;
                (0.81, 13., 0.29)
            }
            FreezingRain => {
                s.frost = 0.72;
                (0.96, 22., 0.66)
            }
            TropicalStorm => {
                s.squall = 0.68;
                s.fog = 0.32;
                s.warmth = 0.24;
                (0.97, 82., 0.86)
            }
            Hurricane => {
                s.squall = 1.;
                s.fog = 0.57;
                (1., 145., 1.)
            }
        };
        let amount = if r.strength > 0. {
            r.strength
        } else {
            strength
        };
        // Saturating response keeps light precipitation legible. The WMO category
        // is still meaningful when a short interval has rounded to zero.
        let weight = |rate: Option<f32>, scale: f32| {
            rate.map_or(amount, |v| {
                amount * 0.50 + 0.50 * (1. - (-v / scale).exp()).sqrt()
            })
        };
        let rain = weight(obs.rain_mm_h.or(obs.precipitation_mm_h), 5.);
        let snow = weight(obs.snow_cm_h, 1.8);
        match family {
            Drizzle | FreezingDrizzle => s.drizzle = weight(obs.precipitation_mm_h, 1.2),
            Rain
            | HeavyRain
            | SunShowers
            | IsolatedThunderstorms
            | ScatteredThunderstorms
            | Thunderstorms
            | StrongStorms
            | TropicalStorm
            | Hurricane => s.rain = rain,
            FreezingRain => {
                s.rain = rain;
                s.ice = rain * 0.17;
            }
            Hail => {
                s.rain = rain * 0.58;
                s.ice = amount;
            }
            Snow if r.grains => s.grains = snow,
            Flurries | Snow | HeavySnow | SunFlurries | BlowingSnow | Blizzard => s.snow = snow,
            Sleet => {
                s.ice = amount * 0.45;
                s.grains = amount;
                s.rain = rain * 0.25;
            }
            WintryMix => {
                s.rain = rain * 0.66;
                s.snow = snow * 0.73;
            }
            _ => {}
        }
        if amount > 0. && obs.rain_mm_h.unwrap_or(0.) > 0. && obs.snow_cm_h.unwrap_or(0.) > 0. {
            s.rain = s.rain.max(rain * 0.56);
            s.snow = s.snow.max(snow * 0.62);
        }
        s.cover = obs
            .cloud_fraction
            .unwrap_or(if r.showers { clouds * 0.76 } else { clouds })
            .clamp(0., 1.);
        if let Some(v) = obs.visibility_m {
            let mist = 1. - smooth(100., 14000., v);
            s.fog = if family == Foggy {
                0.50 + 0.48 * mist
            } else {
                s.fog.max(mist * 0.52)
            };
        }
        if let Some(c) = obs.temperature_c {
            s.warmth =
                (s.warmth + 0.72 * smooth(27., 43., c) - 0.85 * smooth(0., 30., -c)).clamp(-1., 1.);
        }
        // A restrained edge treatment cues extreme cold without changing a
        // clear report to snow or assigning an ice warning.
        s.frost = s.frost.max(smooth(0.46, 0.9, -s.warmth) * 0.54);
        let speed = obs.wind_kmh.unwrap_or(wind).clamp(0., 180.);
        // Meteorological direction points *from* the wind source. Project to
        // eastward travel and an independent depth/shear component.
        let angle = obs.wind_from_degrees.unwrap_or(254.).to_radians();
        s.wind = (speed / 70.).min(2.2);
        s.crosswind = -angle.sin() * s.wind;
        s.headwind = angle.cos() * s.wind;
        s.wisps = s.wisps.max(smooth(14., 62., speed) * 0.65);
        s.drift = s.drift.max(smooth(24., 72., speed) * s.snow);
        s
    }

    fn blend(self, to: Self, progress: f32) -> Self {
        if progress <= 0. {
            return self;
        }
        if progress >= 1. {
            return to;
        }
        let t = smooth(0., 1., progress);
        let mut out = self;
        macro_rules! interpolate {
            ($($key:ident),+) => { $(out.$key=mix(self.$key,to.$key,t);)+ };
        }
        interpolate!(
            known, cover, wisps, fog, dust, smoke, warmth, frost, squall, thunder, drizzle, rain,
            snow, grains, ice, drift, wind, crosswind, headwind
        );
        macro_rules! light {
            ($($key:ident),+) => { $(out.light.$key=mix(self.light.$key,to.light.$key,t);)+ };
        }
        light!(
            day,
            twilight,
            evening,
            sun_x,
            sun_height,
            moon_x,
            moon_height,
            moon_side,
            moon_front
        );
        out
    }

    pub fn precipitation(self) -> f32 {
        self.drizzle + self.rain + self.snow + self.grains + self.ice
    }

    pub(super) fn sea_spray(self) -> f32 {
        smooth(0.4, 0.78, self.squall) * (1. - self.drift)
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Frame {
    pub scene: Scene,
    pub(super) seconds: f64,
    pub(super) travel: f64,
    pub(super) depth: f64,
    pub(super) animated: bool,
}

impl Frame {
    pub fn still(scene: Scene) -> Self {
        Self {
            scene,
            ..Self::default()
        }
    }
    #[cfg(any(feature = "weather-preview", test))]
    pub(super) fn sample(
        start: Scene,
        end: Scene,
        progress: Option<f32>,
        seconds: f64,
        animated: bool,
    ) -> Self {
        if !animated {
            return Self::still(start.blend(end, progress.unwrap_or(1.)));
        }
        let t = (seconds / TRANSITION).clamp(0., 1.);
        let scene = start.blend(end, progress.unwrap_or(t as f32));
        // Integrate the same cubic ease used by the live player. Scrubbing to
        // a fixed blend uses that blend's velocity for the whole clip.
        let distance = |a: f32, b: f32, v: f32| {
            if progress.is_some() {
                return seconds * v as f64;
            }
            let integral = TRANSITION * t * t * t * (1. - t * 0.5) + (seconds - TRANSITION).max(0.);
            (seconds - integral) * a as f64 + integral * b as f64
        };
        Self {
            scene,
            seconds,
            travel: distance(start.crosswind, end.crosswind, scene.crosswind),
            depth: distance(start.headwind, end.headwind, scene.headwind),
            animated,
        }
    }
}

/// One timeline for the animated app window. Never multiply absolute
/// elapsed time by a new wind speed. Integrate velocity across changes instead.
#[derive(Default)]
pub struct Timeline {
    last: Option<Instant>,
    previous: Option<Observation>,
    resolved_at: f64,
    from: Scene,
    to: Scene,
    change: f64,
    duration: f64,
    frame: Frame,
}

impl Timeline {
    pub fn pause(&mut self) {
        self.last = None;
    }

    pub fn update(&mut self, obs: &Observation, utc: f64, now: Instant, animate: bool) -> Frame {
        let dt = self.last.replace(now).map_or(0., |then| {
            now.saturating_duration_since(then).as_secs_f64().min(0.2)
        });
        if !animate {
            self.previous = None;
            self.last = None;
            self.frame = Frame::still(Scene::resolve(obs, utc));
            return self.frame;
        }
        let mut frame = self.frame;
        frame.animated = true;
        frame.seconds += dt;
        let changed = self.previous.as_ref() != Some(obs);
        if changed || (utc - self.resolved_at).abs() >= 30. {
            self.to = Scene::resolve(obs, utc);
            self.from = if self.previous.is_none() {
                self.to
            } else {
                frame.scene
            };
            self.change = frame.seconds;
            self.duration = if changed { TRANSITION } else { 28. };
            self.previous = Some(*obs);
            self.resolved_at = utc;
        }
        frame.scene = self.from.blend(
            self.to,
            ((frame.seconds - self.change) / self.duration) as f32,
        );
        frame.travel += frame.scene.crosswind as f64 * dt;
        frame.depth += frame.scene.headwind as f64 * dt;
        self.frame = frame;
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather_sky::Report;
    fn reading(code: i32) -> Observation {
        Observation {
            report: Report::from_code(code),
            is_day: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn resolved_parameters_are_independent() {
        let mut obs = reading(63);
        obs.wind_kmh = Some(31.);
        obs.wind_from_degrees = Some(90.);
        obs.cloud_fraction = Some(0.29);
        obs.rain_mm_h = Some(2.);
        obs.snow_cm_h = Some(0.2);
        let a = Scene::resolve(&obs, 0.);
        assert!(a.snow > 0. && a.rain > 0. && a.crosswind < 0.);
        assert_eq!(a.cover, 0.29);
        obs.wind_from_degrees = Some(270.);
        obs.visibility_m = Some(500.);
        obs.temperature_c = Some(-12.);
        obs.rain_mm_h = Some(28.);
        let b = Scene::resolve(&obs, 0.);
        assert!(b.crosswind > 0. && b.fog > a.fog && b.warmth < a.warmth && b.rain > a.rain);
        assert_eq!(Scene::resolve(&reading(-1), 0.).known, 0.);
        assert_eq!(Scene::resolve(&reading(0), 0.).precipitation(), 0.);
        for code in [71, 73, 75, 77, 85, 86] {
            let s = Scene::resolve(&reading(code), 0.);
            assert!(s.snow + s.grains > 0.);
        }
    }

    #[test]
    fn preview_integrates_wind_without_a_jump_at_the_end() {
        let a = Scene {
            crosswind: 1.,
            ..Scene::default()
        };
        let b = Scene {
            crosswind: -1.,
            ..Scene::default()
        };
        let sample = |t| Frame::sample(a, b, None, t, true);
        assert!(sample(TRANSITION).travel.abs() < 0.0001);
        assert!((sample(TRANSITION + 0.1).travel + 0.1).abs() < 0.0001);
        assert_eq!(Frame::sample(a, b, None, 0., false).scene.crosswind, -1.);
    }

    #[test]
    fn refresh_interrupt_pause_and_resume_are_continuous() {
        let mut player = Timeline::default();
        let t = Instant::now();
        let time = |n: u64| t + std::time::Duration::from_millis(n * 100);
        let a = player.update(&reading(0), 0., t, true);
        let b = player.update(&reading(65), 0., time(1), true);
        assert_eq!(a.scene.cover, b.scene.cover);
        let mut c = b;
        for i in 2..16 {
            c = player.update(&reading(65), 0., time(i), true);
        }
        assert!(c.scene.rain > 0. && c.scene.rain < 0.95);
        let d = player.update(&reading(73), 0., time(16), true);
        assert_eq!(d.scene.rain, c.scene.rain);
        player.pause();
        let e = player.update(&reading(73), 0., time(9999), true);
        assert_eq!(e.seconds, d.seconds);
        assert_eq!(e.travel, d.travel);
        let f = player.update(&reading(73), 0., time(10000), false);
        assert_eq!(f.seconds, 0.);
        assert!(!f.animated && f.scene.snow > 0.);
    }
}
