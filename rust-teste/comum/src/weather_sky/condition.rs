//! Reported weather and visual direction deliberately have different vocabularies.
//! Only the provider table below can assign a phenomenon to a live observation.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Condition {
    #[default]
    Unknown,
    Clear,
    MostlyClear,
    PartlyCloudy,
    MostlyCloudy,
    Cloudy,
    Foggy,
    Haze,
    Smoky,
    BlowingDust,
    Breezy,
    Windy,
    Drizzle,
    Rain,
    HeavyRain,
    SunShowers,
    IsolatedThunderstorms,
    ScatteredThunderstorms,
    Thunderstorms,
    StrongStorms,
    Hot,
    Frigid,
    Hail,
    Flurries,
    Snow,
    SunFlurries,
    Sleet,
    WintryMix,
    HeavySnow,
    BlowingSnow,
    Blizzard,
    FreezingDrizzle,
    FreezingRain,
    TropicalStorm,
    Hurricane,
}

/// Compact presentations use the reported weather, never an aesthetic variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Unknown,
    Clear,
    MostlyClear,
    Partial,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    HeavyRain,
    FreezingRain,
    Snow,
    Thunder,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub condition: Condition,
    /// Normalized visual strength when an accumulation is unavailable or rounded to zero.
    pub(crate) strength: f32,
    pub showers: bool,
    pub(crate) rime: bool,
    pub(crate) grains: bool,
}

impl Report {
    /// Open-Meteo's WMO interpretation table, https://open-meteo.com/en/docs.
    /// Match exact values. Reserved values such as 98 must never cause a storm warning.
    pub fn from_code(code: i32) -> Self {
        use Condition::*;
        let (condition, strength) = match code {
            0 => (Clear, 0.0),
            1 => (MostlyClear, 0.0),
            2 => (PartlyCloudy, 0.0),
            3 => (Cloudy, 0.0),
            45 | 48 => (Foggy, 0.0),
            51 => (Drizzle, 0.12),
            53 => (Drizzle, 0.22),
            55 => (Drizzle, 0.34),
            56 => (FreezingDrizzle, 0.16),
            57 => (FreezingDrizzle, 0.36),
            61 | 80 => (Rain, 0.32),
            63 | 81 => (Rain, 0.56),
            65 | 82 => (HeavyRain, 0.95),
            66 => (FreezingRain, 0.34),
            67 => (FreezingRain, 0.87),
            71 | 85 => (Flurries, 0.25),
            73 => (Snow, 0.56),
            75 | 86 => (HeavySnow, 0.97),
            77 => (Snow, 0.32),
            95 => (Thunderstorms, 0.63),
            96 => (Hail, 0.47),
            97 => (StrongStorms, 0.94),
            99 => (Hail, 1.0),
            _ => return Self::default(),
        };
        Self {
            condition,
            strength,
            showers: matches!(code, 80..=82 | 85 | 86),
            rime: code == 48,
            grains: code == 77,
        }
    }

    pub fn symbol(self) -> Symbol {
        use Condition::*;
        match self.condition {
            Unknown => Symbol::Unknown,
            Clear | Hot | Frigid => Symbol::Clear,
            MostlyClear => Symbol::MostlyClear,
            PartlyCloudy | MostlyCloudy | Breezy | Windy => Symbol::Partial,
            Cloudy => Symbol::Overcast,
            Foggy | Haze | Smoky | BlowingDust => Symbol::Fog,
            Drizzle | FreezingDrizzle => Symbol::Drizzle,
            Rain | SunShowers => Symbol::Rain,
            HeavyRain | TropicalStorm | Hurricane => Symbol::HeavyRain,
            FreezingRain => Symbol::FreezingRain,
            Flurries | Snow | SunFlurries | Sleet | WintryMix | HeavySnow | BlowingSnow
            | Blizzard => Symbol::Snow,
            IsolatedThunderstorms
            | ScatteredThunderstorms
            | Thunderstorms
            | StrongStorms
            | Hail => Symbol::Thunder,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_documented_codes_and_only_those_codes_are_recognized() {
        let codes = [
            0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82,
            85, 86, 95, 96, 97, 99,
        ];
        for code in -1..=255 {
            let r = Report::from_code(code);
            assert_eq!(
                r.symbol() != Symbol::Unknown,
                codes.contains(&code),
                "{code}"
            );
            assert_eq!(
                r.symbol() == Symbol::Thunder,
                [95, 96, 97, 99].contains(&code)
            );
        }
        assert!(Report::from_code(48).rime);
        assert!(Report::from_code(77).grains);
        assert_eq!(Report::from_code(67).condition, Condition::FreezingRain);
        assert_eq!(Report::from_code(99).condition, Condition::Hail);
        assert_eq!(Report::from_code(i32::MAX), Report::default());
    }
}
