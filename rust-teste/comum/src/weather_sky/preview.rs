//! Developer-only fixtures shared by the two native --foto entry points.
//! The English labels and example readings never enter the provider or the cache.

use super::{Condition::*, *};
use std::sync::OnceLock;

pub const PROFILES: &[(&str, Condition, i32)] = &[
    ("clear", Clear, 0),
    ("mostly-clear", MostlyClear, 1),
    ("partly-cloudy", PartlyCloudy, 2),
    ("mostly-cloudy", MostlyCloudy, 2),
    ("cloudy", Cloudy, 3),
    ("foggy", Foggy, 45),
    ("haze", Haze, 45),
    ("smoky", Smoky, 45),
    ("blowing-dust", BlowingDust, 45),
    ("breezy", Breezy, 1),
    ("windy", Windy, 2),
    ("drizzle", Drizzle, 53),
    ("rain", Rain, 63),
    ("heavy-rain", HeavyRain, 65),
    ("sun-showers", SunShowers, 80),
    ("isolated-thunderstorms", IsolatedThunderstorms, 95),
    ("scattered-thunderstorms", ScatteredThunderstorms, 95),
    ("thunderstorms", Thunderstorms, 95),
    ("strong-storms", StrongStorms, 97),
    ("hot", Hot, 0),
    ("frigid", Frigid, 0),
    ("hail", Hail, 96),
    ("flurries", Flurries, 71),
    ("snow", Snow, 73),
    ("sun-flurries", SunFlurries, 85),
    ("sleet", Sleet, 77),
    ("wintry-mix", WintryMix, 73),
    ("heavy-snow", HeavySnow, 75),
    ("blowing-snow", BlowingSnow, 75),
    ("blizzard", Blizzard, 75),
    ("freezing-drizzle", FreezingDrizzle, 56),
    ("freezing-rain", FreezingRain, 67),
    ("tropical-storm", TropicalStorm, 65),
    ("hurricane", Hurricane, 65),
    ("unknown", Unknown, -1),
];

pub struct Preview {
    /// Named art fixtures override the UI label. WMO fixtures exercise the real translations.
    pub label: Option<String>,
    pub forecast: Forecast,
    pub utc: f64,
    pub quality: Quality,
    pub reduced: bool,
    pub surface: Surface,
    pub viewport: Option<(i32, i32)>,
    pub scroll: f32,
    pub measure: usize,
    pub at: f64,
    pub sky_only: bool,
    from: Scene,
    to: Scene,
    progress: Option<f32>,
}

pub fn active() -> Option<&'static Preview> {
    static INSTANCE: OnceLock<Option<Preview>> = OnceLock::new();
    INSTANCE
        .get_or_init(|| {
            let args: Vec<_> = std::env::args().collect();
            Preview::parse(&args).unwrap_or_else(|error| {
                eprintln!("Weather preview: {error}");
                std::process::exit(2);
            })
        })
        .as_ref()
}

fn profile(slug: &str) -> Result<(Report, i32), String> {
    if let Some(code) = slug
        .strip_prefix("wmo-")
        .and_then(|s| s.parse::<i32>().ok())
    {
        return Ok((Report::from_code(code), code));
    }
    PROFILES
        .iter()
        .find(|p| p.0 == slug)
        .map(|&(_, condition, code)| {
            (
                Report {
                    condition,
                    ..Report::default()
                },
                code,
            )
        })
        .ok_or_else(|| format!("unknown weather profile {slug}"))
}

// An equatorial equinox fixture with a nearly full moon, UTC and no DST.
const DATE: f64 = 1711324800.;
const RISE: f64 = 22080.;
const SET: f64 = 65280.;

fn clock(s: &str) -> Result<f64, String> {
    let seconds = match s {
        "dawn" => RISE - 1500.,
        "sunrise" => RISE,
        "day" => 9.5 * 3600.,
        "noon" => 12. * 3600.,
        "sunset" => SET,
        "twilight" => SET + 1380.,
        "night" => 22. * 3600.,
        _ => return Err(format!("invalid time {s}")),
    };
    Ok(DATE + seconds)
}

impl Preview {
    pub fn parse(args: &[String]) -> Result<Option<Self>, String> {
        let option = |key: &str| args.iter().find_map(|a| a.strip_prefix(key));
        let Some(slug) = option("--weather=") else {
            return Ok(None);
        };
        let number = |key: &str, min: f32, max: f32| -> Result<Option<f32>, String> {
            option(key)
                .map(|v| {
                    v.parse::<f32>()
                        .ok()
                        .filter(|v| (min..=max).contains(v))
                        .ok_or_else(|| format!("expected {min}..{max} for {key}"))
                })
                .transpose()
        };
        let (report, code) = profile(slug)?;
        let time = option("--sky-time=").unwrap_or("day");
        let utc = clock(time)?;
        let quality = match option("--quality=").unwrap_or("high") {
            "high" => Quality::High,
            "balanced" => Quality::Balanced,
            "low" => Quality::Low,
            _ => return Err("invalid quality".into()),
        };
        let surface = match option("--surface=").unwrap_or("app") {
            "app" => Surface::App,
            "small" => Surface::Small,
            "medium" => Surface::Medium,
            "large" => Surface::Large,
            _ => return Err("invalid surface".into()),
        };
        let viewport = if let Some(raw) = option("--viewport=") {
            let size = raw
                .split_once('x')
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .filter(|(w, h)| (360..=2560).contains(w) && (300..=1440).contains(h))
                .ok_or("invalid viewport")?;
            Some(size)
        } else {
            None
        };
        let temp = number("--temperature=", -90., 60.)?.unwrap_or(match report.condition {
            Hot => 39.,
            Frigid => -22.,
            Flurries | Snow | SunFlurries | HeavySnow | BlowingSnow | Blizzard => -4.,
            Sleet | FreezingDrizzle | FreezingRain | WintryMix => -1.,
            TropicalStorm | Hurricane => 26.,
            Clear | MostlyClear | PartlyCloudy | Breezy => 21.,
            _ => 12.,
        });
        let solar = [
            Some((DATE + RISE, DATE + SET)),
            Some((DATE + RISE + 86400., DATE + SET + 86400.)),
        ];
        let mut observation = Observation {
            report,
            coordinates: Some((0., 0.)),
            solar,
            temperature_c: Some(temp),
            cloud_fraction: number("--clouds=", 0., 100.)?.map(|v| v / 100.),
            visibility_m: number("--visibility=", 0., 100000.)?,
            wind_kmh: number("--wind=", 0., 300.)?,
            wind_from_degrees: number("--direction=", 0., 360.)?,
            ..Default::default()
        };
        let mut to = Scene::resolve(&observation, utc);
        observation.wind_kmh = Some(to.wind * 70.);
        if let Some(weight) = number("--intensity=", 0., 1.)? {
            let factor = weight / to.precipitation().max(0.001);
            to.rain *= factor;
            to.drizzle *= factor;
            to.snow *= factor;
            to.ice *= factor;
            to.grains *= factor;
        }
        let from = if option("--from=").is_some() || option("--from-time=").is_some() {
            let prior = Observation {
                report: profile(option("--from=").unwrap_or(slug))?.0,
                coordinates: observation.coordinates,
                solar,
                ..Default::default()
            };
            Scene::resolve(&prior, clock(option("--from-time=").unwrap_or(time))?)
        } else {
            to
        };
        let day = |t: f64| (RISE..SET).contains(&t.rem_euclid(86400.));
        let hours = (0..48)
            .map(|i| {
                let t = (utc / 3600.).floor() * 3600. + i as f64 * 3600.;
                Hour {
                    t,
                    code,
                    day: day(t),
                    temp: temp - 3. * (i as f32 * 0.43).sin(),
                    probability: -1,
                }
            })
            .collect();
        let days = (0..10)
            .map(|i| {
                let t = DATE + i as f64 * 86400.;
                Day {
                    t,
                    hi: temp + 4. + (i as f32).sin() * 2.,
                    lo: temp - 3. - (i as f32).cos(),
                    code,
                    rise: Some(t + RISE),
                    set: Some(t + SET),
                }
            })
            .collect();
        let forecast = Forecast {
            ok: true,
            observation,
            temp,
            feels: Some(temp - 2.),
            hum: Some(64.),
            code,
            day: day(utc),
            off: 0,
            hours,
            days,
        };
        let label = (!slug.starts_with("wmo-")).then(|| {
            let mut name = slug.replace('-', " ");
            name[..1].make_ascii_uppercase();
            name
        });
        let measure = option("--measure=")
            .unwrap_or("0")
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= 3600)
            .ok_or("invalid frame count")?;
        let reduced = args.iter().any(|a| a == "--reduced-motion");
        if measure > 0
            && !args
                .iter()
                .any(|a| a == "--foto" || a.starts_with("--foto="))
            && (reduced || to.known == 0.)
        {
            return Err("use --foto for benchmarks of static skies".into());
        }
        Ok(Some(Self {
            label,
            forecast,
            utc,
            quality,
            surface,
            viewport,
            from,
            to,
            measure,
            reduced,
            sky_only: args.iter().any(|a| a == "--sky-only"),
            progress: number("--progress=", 0., 1.)?,
            scroll: number("--scroll=", 0., 2000.)?.unwrap_or(0.),
            at: number("--at=", 0., 86400.)?.unwrap_or(0.) as f64,
        }))
    }

    pub fn frame(&self, elapsed: f64) -> Frame {
        let t = self.at + elapsed;
        Frame::sample(self.from, self.to, self.progress, t, !self.reduced)
    }

    /// System motion preferences also apply to a live preview. Show the
    /// destination of an automatic transition and suppress lightning.
    pub fn still_frame(&self) -> Frame {
        Frame::sample(self.from, self.to, self.progress, 0., false)
    }

    pub fn metrics(&self, path: &str, timings: &mut [f64]) {
        if timings.is_empty() {
            return;
        }
        timings.sort_by(f64::total_cmp);
        let n = timings.len();
        let mean = timings.iter().sum::<f64>() / n as f64;
        let report = format!(
            "{} {:?} {:?} n={n} mean_ms={mean:.3} p50_ms={:.3} p95_ms={:.3}\n",
            self.label
                .clone()
                .unwrap_or_else(|| format!("WMO {}", self.forecast.code)),
            self.surface,
            self.quality,
            timings[n / 2],
            timings[n * 95 / 100]
        );
        if let Err(err) = std::fs::write(format!("{path}.medir.txt"), report) {
            eprintln!("{err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_preview_profiles_and_times_resolve() {
        assert_eq!(PROFILES.len(), 35);
        for (index, &(slug, kind, _)) in PROFILES.iter().enumerate() {
            assert!(PROFILES[..index].iter().all(|p| p.1 != kind));
            for time in [
                "dawn", "sunrise", "day", "noon", "sunset", "twilight", "night",
            ] {
                let fixture =
                    Preview::parse(&[format!("--weather={slug}"), format!("--sky-time={time}")])
                        .unwrap()
                        .unwrap();
                assert_eq!(fixture.forecast.observation.report.condition, kind);
                let frame = fixture.frame(1.);
                assert!(frame.scene.cover.is_finite());
                assert_eq!(frame.scene.known == 0., kind == Unknown);
            }
        }
    }
    #[test]
    fn provider_fixtures_exercise_translated_condition_labels() {
        for code in [0, 48, 65, 75, 97, 98] {
            let p = Preview::parse(&[format!("--weather=wmo-{code}")])
                .unwrap()
                .unwrap();
            assert_eq!(p.forecast.code, code);
            assert_eq!(p.forecast.observation.report, Report::from_code(code));
            assert!(p.label.is_none());
        }
        let p = Preview::parse(&["--weather=sun-showers".into()])
            .unwrap()
            .unwrap();
        assert_eq!(p.label.as_deref(), Some("Sun showers"));
    }

    #[test]
    fn deterministic_still_and_transition() {
        let args = [
            "--weather=heavy-rain",
            "--from=clear",
            "--progress=0.5",
            "--intensity=0.8",
            "--reduced-motion",
        ]
        .map(String::from);
        let p = Preview::parse(&args).unwrap().unwrap();
        assert_eq!(p.frame(3.).seconds, p.frame(30.).seconds);
        let moving = Preview::parse(&["--weather=strong-storms".into(), "--from=clear".into()])
            .unwrap()
            .unwrap();
        let still = moving.still_frame();
        assert!(!still.animated && still.scene.thunder > 0.0);
        assert!((p.frame(0.).scene.rain - 0.4).abs() < 0.001);
        assert!(Preview::parse(&["--weather=rain".into(), "--wind=nan".into()]).is_err());
    }
}
