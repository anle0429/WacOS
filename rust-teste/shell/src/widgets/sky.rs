//! A still sky for the standard and dark desktop styles. Glass and tinted
//! widgets use the native Shell backdrop without drawing weather behind it.

use super::*;
use weather_sky::{Frame, Quality, Renderer, Scene, Surface};

#[derive(Default)]
pub(super) struct WidgetSky {
    renderer: Renderer,
    last_paint: Option<(i64, bool)>,
}

impl WidgetSky {
    pub fn invalidate(&mut self) {
        self.last_paint = None;
    }

    pub fn needs_paint(&mut self, minute: i64, dark: bool) -> bool {
        let key = (minute, dark);
        self.last_paint.replace(key) != Some(key)
    }

    pub fn release(&mut self) {
        self.renderer.release();
    }

    fn snapshot(wx: &Weather) -> (Frame, Quality) {
        #[cfg(feature = "weather-preview")]
        if let Some(p) = weather_sky::preview::active().filter(|_| ui::em_foto()) {
            return (p.still_frame(), p.quality);
        }
        let mut observation = wx.observation;
        // The example is a sunny afternoon. Keep the sunrise pair available
        // to the separate Sun widget in the same photo.
        if crate::foto::exemplo() {
            observation.solar = [None; 2];
        }
        let quality = if crate::leve::ativo() {
            Quality::Balanced
        } else {
            Quality::High
        };
        (
            Frame::still(Scene::resolve(&observation, unix_now())),
            quality,
        )
    }

    pub unsafe fn draw(&mut self, dc: &Dc, area: RectF, wx: &Weather, dark_style: bool) {
        let Ok(target) = dc.cast::<ID2D1RenderTarget>() else {
            return;
        };
        let surface = Surface::widget(area.right - area.left, area.bottom - area.top);
        let radius = widget_radius();
        let Ok(shape) = ui::d2d().CreateRoundedRectangleGeometry(&rr(area, radius, radius)) else {
            return;
        };
        let Ok(mask) = shape.cast::<ID2D1Geometry>() else {
            return;
        };
        let layer = D2D1_LAYER_PARAMETERS {
            contentBounds: area,
            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: mat::ident(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        target.PushLayer(&layer, None);
        drop(std::mem::ManuallyDrop::into_inner(layer.geometricMask));
        let (frame, quality) = Self::snapshot(wx);
        self.renderer.draw(&target, area, frame, surface, quality);
        if dark_style {
            if let Ok(shade) = dc.CreateSolidColorBrush(&c(0.02, 0.03, 0.07, 0.32), None) {
                dc.FillRectangle(&area, &shade);
            }
        }
        target.PopLayer();
    }
}

#[cfg(feature = "weather-preview")]
pub(crate) fn photo(out: &str, p: &weather_sky::preview::Preview, scale: f32) -> Result<()> {
    let (w, h) = match p.surface {
        Surface::Small => (SMALL, SMALL),
        Surface::Medium => (MEDIUM, SMALL),
        Surface::Large => (LARGE, LARGE),
        Surface::App => return Err(E_INVALIDARG.into()),
    };
    if !(0.5..=4.).contains(&scale) {
        return Err(E_INVALIDARG.into());
    }
    ui::foto_begin(
        (w * scale).round() as u32,
        (h * scale).round() as u32,
        scale,
    )?;
    let dc = ui::foto().ok_or(Error::from(E_FAIL))?.dc.clone();
    s().dark = ui::dark();
    s().foto_k = scale;
    *WX.lock().unwrap() = Some(Weather::from(p.forecast.clone()));
    let draw = || unsafe {
        dc.Clear(None);
        dc.SetDpi(scale * 96., scale * 96.);
        // A WIC photo has no desktop to blur. Preserve alpha and use the
        // Shell's accent for a representative tinted backdrop.
        let style = ui::icon_style();
        if (style == "transparente" || style == "tingido") && !backdrop::current().reduce {
            let tint = if style == "tingido" {
                let a = ui::accent();
                c(a.r, a.g, a.b, 0.42)
            } else {
                c(0.12, 0.12, 0.13, 0.55)
            };
            let brush = dc.CreateSolidColorBrush(&tint, None)?;
            dc.FillRoundedRectangle(
                &rr(rf(0., 0., w, h), widget_radius(), widget_radius()),
                &brush,
            );
        }
        draw_widget(&dc, Kind::Weather, w, h, true);
        dc.Flush(None, None)
    };
    if p.measure > 0 {
        let mut timings = Vec::with_capacity(p.measure);
        for i in 0..p.measure + 10 {
            let start = std::time::Instant::now();
            draw()?;
            if i >= 10 {
                timings.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        p.metrics(out, &mut timings);
    }
    draw()?;
    s().sky = WidgetSky::default();
    ui::foto_end(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_snapshots_refresh_only_for_time_data_or_appearance() {
        let mut sky = WidgetSky::default();
        assert!(sky.needs_paint(123, false));
        for _ in 0..60 {
            assert!(!sky.needs_paint(123, false));
        }
        assert!(sky.needs_paint(124, false));
        assert!(sky.needs_paint(124, true));
        sky.invalidate();
        assert!(sky.needs_paint(124, true));
        assert!(!sky.needs_paint(124, true));
    }
}
