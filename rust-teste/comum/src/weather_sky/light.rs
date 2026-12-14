//! Approximate geocentric directions for artwork, not an ephemeris.
//! Use the forecast's rise/set times at the horizon and the device UTC clock everywhere.
//! Orbital elements from Paul Schlyter, https://www.stjarnhimlen.se/comp/ppcomp.html.

use super::{smooth, Observation};
use std::f64::consts::{PI, TAU};

/// Short phase series (Meeus, chapter 48), shared with the Moon widget.
/// Returns illuminated fraction and age in turns from new moon.
pub fn moon_phase(unix: f64) -> (f64, f64) {
    let t = (unix / 86400.0 + 2440587.5 - 2451545.0) / 36525.0;
    let r = f64::to_radians;
    let d = 297.8501921 + 445267.1114034 * t;
    let m = 357.5291092 + 35999.0502909 * t;
    let mp = 134.9633964 + 477198.8675055 * t;
    let i = 180.0 - d - 6.289 * r(mp).sin() + 2.100 * r(m).sin()
        - 1.274 * r(2.0 * d - mp).sin()
        - 0.658 * r(2.0 * d).sin()
        - 0.214 * r(2.0 * mp).sin()
        - 0.110 * r(d).sin();
    (
        (1.0 + r(i).cos()) / 2.0,
        (180.0 - i).rem_euclid(360.0) / 360.0,
    )
}

#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Light {
    pub day: f32,
    pub twilight: f32,
    pub evening: f32,
    pub sun_x: f32,
    pub sun_height: f32,
    pub moon_x: f32,
    pub moon_height: f32,
    pub moon_side: f32,
    pub moon_front: f32,
}

#[derive(Default, Clone, Copy)]
struct Direction {
    west: f32,
    altitude: f32,
}

fn sky_directions(t: f64, position: (f64, f64), phase: f64) -> (Direction, Direction) {
    let (lat, lon) = (position.0.to_radians(), position.1.to_radians());
    let days = t / 86400. - 10956.;
    let tilt = (23.4393 - 3.563e-7 * days).to_radians();
    let m = (356.0470 + 0.9856002585 * days).to_radians();
    let mean = m + (282.9404 + 4.70935e-5 * days).to_radians();
    let sun = mean + 0.03342 * m.sin() + 0.00035 * (2. * m).sin();
    let sidereal = mean + PI + lon + t.rem_euclid(86400.) / 86400. * TAU;
    let project = |lambda: f64, beta: f64| {
        let x = lambda.cos() * beta.cos();
        let y = lambda.sin() * beta.cos() * tilt.cos() - beta.sin() * tilt.sin();
        let z = lambda.sin() * beta.cos() * tilt.sin() + beta.sin() * tilt.cos();
        let up = (x * sidereal.cos() + y * sidereal.sin()) * lat.cos() + z * lat.sin();
        Direction {
            west: (x * sidereal.sin() - y * sidereal.cos()) as f32,
            altitude: up.clamp(-1., 1.).asin().to_degrees() as f32,
        }
    };
    let node = (125.1228 - 0.0529538083 * days).to_radians();
    let moon = sun + phase;
    (
        project(sun, 0.),
        project(moon, 5.1454_f64.to_radians() * (moon - node).sin()),
    )
}

impl Light {
    pub(super) fn resolve(obs: &Observation, t: f64) -> Self {
        let phase = moon_phase(t).1 * TAU;
        let pair = obs
            .solar
            .iter()
            .flatten()
            .find(|(r, s)| t >= *r - 5. * 3600. && t <= *s + 5. * 3600.);
        let local = (t + obs.offset as f64).rem_euclid(86400.);
        let (mut sun, moon) = if let Some(location) = obs.coordinates {
            sky_directions(t, location, phase)
        } else {
            // Only use the illustrative arc if coordinates are missing. With no
            // ephemeris, prefer an explicit day flag to an assumed sunrise.
            let (west, altitude) = if let Some(&(rise, set)) = pair {
                let progress = ((t - rise) / (set - rise)).clamp(0., 1.);
                (
                    -(progress * PI).cos() as f32,
                    55. * (progress * PI).sin() as f32,
                )
            } else {
                let day = if obs.solar.iter().any(Option::is_some) {
                    false
                } else {
                    obs.is_day.unwrap_or((21600.0..64800.0).contains(&local))
                };
                (
                    if local < 43200. { -0.55 } else { 0.55 },
                    if day { 42. } else { -30. },
                )
            };
            (
                Direction { west, altitude },
                Direction {
                    west: 0.,
                    altitude: -90.,
                },
            )
        };
        if let Some(&(rise, set)) = pair {
            let elapsed = (t - rise).min(set - t) as f32;
            if obs.coordinates.is_none() {
                if elapsed < 0. {
                    sun.altitude = (elapsed / 300.).max(-75.);
                }
            } else {
                // Anchor the local horizon to the provider instead of fighting
                // small refraction and coordinate differences at dawn and dusk.
                let blend = 1. - smooth(0., 1200., elapsed.abs());
                let rate = (sun.altitude.abs() / elapsed.abs().max(240.)).clamp(0.0006, 0.0042);
                sun.altitude += (elapsed * rate - sun.altitude) * blend;
            }
        }
        let angle = sun.altitude;
        let hemisphere = if obs.coordinates.is_some_and(|p| p.0 < 0.) {
            -1.
        } else {
            1.
        };
        Self {
            day: smooth(-10., 12., angle),
            twilight: smooth(-14., -3., angle) * (1. - smooth(0., 17., angle)),
            evening: smooth(-0.15, 0.15, sun.west),
            sun_x: sun.west,
            sun_height: angle,
            moon_x: moon.west,
            moon_height: moon.altitude,
            moon_side: phase.sin() as f32 * hemisphere,
            moon_front: -phase.cos() as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_location_time_and_smooth_twilight() {
        let obs = Observation {
            offset: 32400,
            solar: [Some((75600., 118800.)), None],
            ..Default::default()
        };
        let light = |t| Light::resolve(&obs, t);
        assert_eq!(light(97000.).day, 1.);
        assert_eq!(light(53000.).day, 0.);
        assert!(light(75600.).twilight > 0.99);
        assert!(light(75600.).evening < 0.01 && light(118800.).evening > 0.99);
        assert!((light(75601.).day - light(75599.).day).abs() < 0.005);
        let fallback = Observation {
            offset: 32400,
            ..Default::default()
        };
        assert_eq!(Light::resolve(&fallback, 0.).day, 1.);
        assert_eq!(Light::resolve(&fallback, 43200.).day, 0.);
    }

    #[test]
    fn directions_handle_longitude_polar_days_and_lunar_phase() {
        let noon = 1710936000.; // 2024-03-20 12:00 UTC
        let at = |lat, lon, t| {
            Light::resolve(
                &Observation {
                    coordinates: Some((lat, lon)),
                    ..Default::default()
                },
                t,
            )
        };
        assert!(at(0., 0., noon).sun_height > 85.);
        assert!(at(0., 180., noon).sun_height < -85.);
        assert!(at(0., 0., noon - 10800.).sun_x < 0. && at(0., 0., noon + 10800.).sun_x > 0.);
        assert_eq!(at(85., 0., 1718928000.).day, 1.);
        assert_eq!(at(-85., 0., 1718928000.).day, 0.);
        assert!(moon_phase(1711364400.).0 > 0.98);
        assert!(moon_phase(1712600000.).0 < 0.02);
    }
}
