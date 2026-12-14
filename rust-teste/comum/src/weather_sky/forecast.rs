//! The app and Shell keep their own refresh schedules, caches and user settings.
//! Share the wire format and the immutable readings used to light the scene.

use super::Report;
use serde_json::Value;
use std::sync::Arc;

pub fn forecast_path(lat: &str, lon: &str, days: u8) -> String {
    format!(concat!(
        "/v1/forecast?latitude={}&longitude={}",
        "&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,",
        "wind_speed_10m,wind_direction_10m,cloud_cover,visibility,precipitation,rain,showers,snowfall",
        "&hourly=temperature_2m,weather_code,is_day,precipitation_probability",
        "&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset",
        "&timezone=auto&forecast_days={}&timeformat=unixtime"
    ),lat,lon,days)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Observation {
    pub report: Report,
    pub coordinates: Option<(f64, f64)>,
    pub offset: i32,
    /// UTC Unix seconds for today and tomorrow, independent of the PC's time zone.
    pub solar: [Option<(f64, f64)>; 2],
    pub is_day: Option<bool>,
    pub temperature_c: Option<f32>,
    pub wind_kmh: Option<f32>,
    pub wind_from_degrees: Option<f32>,
    pub cloud_fraction: Option<f32>,
    pub visibility_m: Option<f32>,
    pub precipitation_mm_h: Option<f32>,
    pub rain_mm_h: Option<f32>,
    pub snow_cm_h: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Hour {
    pub t: f64,
    pub temp: f32,
    pub code: i32,
    pub day: bool,
    /// -1 means the probability was unavailable in the cached forecast.
    pub probability: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Day {
    pub t: f64,
    pub hi: f32,
    pub lo: f32,
    pub code: i32,
    pub rise: Option<f64>,
    pub set: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Forecast {
    pub ok: bool,
    pub observation: Observation,
    pub temp: f32,
    pub feels: Option<f32>,
    pub hum: Option<f32>,
    pub code: i32,
    pub day: bool,
    pub off: i64,
    pub hours: Arc<[Hour]>,
    pub days: Arc<[Day]>,
}

fn number(value: &Value, low: f32, high: f32) -> Option<f32> {
    let n = value.as_f64()? as f32;
    (low..=high).contains(&n).then_some(n)
}

fn code(v: &Value) -> i32 {
    v.as_f64()
        .filter(|c| c.fract() == 0.0 && (0.0..=99.0).contains(c))
        .map_or(-1, |c| c as i32)
}

fn flag(v: &Value) -> Option<bool> {
    match v.as_i64() {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => v.as_bool(),
    }
}

fn timestamp(v: &Value) -> Option<f64> {
    v.as_f64().filter(|t| (0.0..=32_503_680_000.0).contains(t))
}

impl Forecast {
    pub fn parse(json: &str) -> Option<Self> {
        let root: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
        Self::from_document(&root)
    }

    pub fn from_document(root: &Value) -> Option<Self> {
        let (cur, hr, dl) = (
            root.get("current")?,
            root.get("hourly")?,
            root.get("daily")?,
        );
        let temp = number(&cur["temperature_2m"], -120., 90.)?;
        let offset = root["utc_offset_seconds"]
            .as_i64()
            .filter(|s| s.abs_diff(0) <= 86_400)
            .unwrap_or(0);
        let current_code = code(&cur["weather_code"]);
        let coordinates = root["latitude"]
            .as_f64()
            .filter(|v| v.abs() <= 90.)
            .zip(root["longitude"].as_f64().filter(|v| v.abs() <= 180.));
        let solar = std::array::from_fn(|i| {
            timestamp(&dl["sunrise"][i])
                .zip(timestamp(&dl["sunset"][i]))
                .filter(|(rise, set)| rise < set && set - rise <= 86_400.)
        });
        let is_day = flag(&cur["is_day"]);

        // Accumulations refer to the reported interval, not necessarily an hour.
        let rate = |key: &str| {
            let seconds = number(&cur["interval"], 1., 86_400.)?;
            Some(number(&cur[key], 0., 10_000.)? * 3600. / seconds)
        };
        let (rain, showers) = (rate("rain"), rate("showers"));
        let observation = Observation {
            report: Report::from_code(current_code),
            coordinates,
            offset: offset as i32,
            solar,
            is_day,
            temperature_c: Some(temp),
            wind_kmh: number(&cur["wind_speed_10m"], 0., 600.),
            wind_from_degrees: number(&cur["wind_direction_10m"], 0., 360.),
            cloud_fraction: number(&cur["cloud_cover"], 0., 100.).map(|v| v * 0.01),
            visibility_m: number(&cur["visibility"], 0., 1_000_000.),
            precipitation_mm_h: rate("precipitation"),
            rain_mm_h: rain
                .or(showers)
                .map(|_| rain.unwrap_or(0.) + showers.unwrap_or(0.)),
            snow_cm_h: rate("snowfall"),
        };
        let daylight = |t: f64| {
            if let Some((rise, set)) = solar.iter().flatten().find(|(rise, _)| {
                let date = |u: f64| ((u + offset as f64) / 86400.).floor();
                date(*rise) == date(t)
            }) {
                return (*rise..*set).contains(&t);
            }
            super::light::Light::resolve(&observation, t).sun_height >= 0.
        };
        let day = is_day
            .or_else(|| timestamp(&cur["time"]).map(daylight))
            .unwrap_or(true);
        let hours = hr["time"]
            .as_array()?
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let t = timestamp(t)?;
                Some(Hour {
                    t,
                    temp: number(&hr["temperature_2m"][i], -120., 90.)?,
                    code: code(&hr["weather_code"][i]),
                    day: flag(&hr["is_day"][i]).unwrap_or_else(|| daylight(t)),
                    probability: number(&hr["precipitation_probability"][i], 0., 100.)
                        .map_or(-1, |v| v.round() as i32),
                })
            })
            .collect();
        let days: Arc<[Day]> = dl["temperature_2m_max"]
            .as_array()?
            .iter()
            .enumerate()
            .filter_map(|(i, hi)| {
                Some(Day {
                    t: timestamp(&dl["time"][i])?,
                    hi: number(hi, -120., 90.)?,
                    lo: number(&dl["temperature_2m_min"][i], -120., 90.)?,
                    code: code(&dl["weather_code"][i]),
                    rise: timestamp(&dl["sunrise"][i]),
                    set: timestamp(&dl["sunset"][i]),
                })
            })
            .collect();
        // Never shift tomorrow's highs into today's slot on a partial response.
        if days.first()?.t != timestamp(&dl["time"][0])? {
            return None;
        }
        Some(Self {
            ok: true,
            observation,
            temp,
            feels: number(&cur["apparent_temperature"], -150., 140.),
            hum: number(&cur["relative_humidity_2m"], 0., 100.),
            code: current_code,
            day,
            off: offset,
            hours,
            days,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> Value {
        json!({
            "current":{"temperature_2m":5.0,"weather_code":81,"time":40000,"interval":900,"rain":0.5,"showers":0.25,"precipitation":0.75,"snowfall":0.1,"wind_direction_10m":245.0,"visibility":950.0,"cloud_cover":63},
            "hourly":{"time":[0,3600,7200],"temperature_2m":[1,null,3],"is_day":[1,1,0],"weather_code":[1,3,null],"precipitation_probability":[55,80,null]},
            "daily":{"time":[0,86400],"sunrise":[21600,null],"sunset":[64800,null],"temperature_2m_max":[7,5],"temperature_2m_min":[4,3]},
            "latitude":55.0,"longitude":-8.2,"utc_offset_seconds":-18000
        })
    }
    #[test]
    fn units_missing_rows_and_signals() {
        let f = Forecast::parse(&sample().to_string()).unwrap();
        let o = f.observation;
        assert!(f.day);
        assert_eq!(o.coordinates, Some((55.0, -8.2)));
        assert_eq!(o.offset, -18000);
        assert_eq!(o.rain_mm_h, Some(3.0));
        assert_eq!(o.precipitation_mm_h, Some(3.0));
        assert_eq!(o.snow_cm_h, Some(0.4));
        assert_eq!(o.visibility_m, Some(950.));
        assert_eq!(o.wind_from_degrees, Some(245.));
        assert_eq!(o.cloud_fraction, Some(0.63));
        assert_eq!(o.solar[1], None);
        assert_eq!(f.hours.len(), 2);
        assert_eq!(f.hours[0].probability, 55);
        assert_eq!(f.hours[1].t, 7200.);
        assert_eq!(f.hours[1].probability, -1);
        assert_eq!(f.hours[1].code, -1);
        assert!(!f.hours[1].day);
    }
    #[test]
    fn missing_flags_follow_the_hour_in_the_forecast_location() {
        let mut j = sample();
        j["utc_offset_seconds"] = json!(0);
        j["hourly"]["is_day"] = Value::Null;
        j["hourly"]["time"] = json!([50000, 51000, 71000]);
        let f = Forecast::parse(&j.to_string()).unwrap();
        assert!(f.day && f.hours[0].day && !f.hours[1].day);
    }

    #[test]
    fn old_cache_and_invalid_data() {
        for invalid in ["", "not json", "{}", "{\"error\":true}"] {
            assert!(Forecast::parse(invalid).is_none());
        }
        let mut j = sample();
        j["current"] = json!({"temperature_2m":30,"is_day":1,"weather_code":null,"visibility":-30,"cloud_cover":110});
        j["hourly"]["precipitation_probability"] = Value::Null;
        let f = Forecast::parse(&j.to_string()).unwrap();
        assert_eq!(f.code, -1);
        assert!(f.day);
        assert!(f.observation.cloud_fraction.is_none() && f.observation.visibility_m.is_none());
        assert_eq!(f.observation.wind_kmh, None);
        assert_eq!(f.hours[0].probability, -1);
        j["daily"]["temperature_2m_min"][0] = Value::Null;
        assert!(Forecast::parse(&j.to_string()).is_none());
    }
}
