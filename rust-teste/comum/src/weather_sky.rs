//! Direct2D weather backgrounds based on Open-Meteo conditions.

mod budget;
mod condition;
mod forecast;
pub mod home;
mod foreground;
pub mod icon;
mod layers;
mod light;
mod paint;
mod particles;
mod resources;
mod scene;
pub use budget::{windows_reduces_motion, Budget, DisplayWatch, Policy, Quality, Surface};
pub use condition::{Condition, Report, Symbol};
pub use forecast::{forecast_path, Day, Forecast, Hour, Observation};
pub use foreground::Foreground;
pub use light::moon_phase;
pub use paint::Renderer;
use scene::smooth;
pub use scene::{Frame, Scene, Timeline};

#[cfg(feature = "weather-preview")]
pub mod preview;

#[cfg(test)]
mod render_tests;
