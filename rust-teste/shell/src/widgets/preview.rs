//! Offline photos of the native Weather widget.

use super::*;
use weather_sky::Surface;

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
    let (width, height) = ((w * scale).round() as u32, (h * scale).round() as u32);
    ui::foto_begin(width, height, scale)?;
    let (w, h) = (width as f32 / scale, height as f32 / scale);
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
    ui::foto_end(out)
}
