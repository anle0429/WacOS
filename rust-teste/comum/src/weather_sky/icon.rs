//! Small, static forecast symbols adapted from the existing Shell widget.
//! Use the same silhouettes on every surface, independent of emoji font support.

use super::{Report, Symbol};
use crate::{col, ell, pt, rf, rr, Cor, Ponto};
use std::f32::consts::FRAC_PI_4;
use windows::Win32::Graphics::Direct2D::{Common::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Sun,
    Moon,
    Partly,
    PartlyNight,
    Cloud,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
    Unknown,
}

pub fn icon_of(code: i32, day: bool) -> Icon {
    match Report::from_code(code).symbol() {
        Symbol::Clear if day => Icon::Sun,
        Symbol::Clear => Icon::Moon,
        Symbol::MostlyClear | Symbol::Partial if day => Icon::Partly,
        Symbol::MostlyClear | Symbol::Partial => Icon::PartlyNight,
        Symbol::Fog => Icon::Fog,
        Symbol::Drizzle => Icon::Drizzle,
        Symbol::Rain | Symbol::HeavyRain | Symbol::FreezingRain => Icon::Rain,
        Symbol::Snow => Icon::Snow,
        Symbol::Thunder => Icon::Thunder,
        Symbol::Overcast => Icon::Cloud,
        Symbol::Unknown => Icon::Unknown,
    }
}

type Target = ID2D1RenderTarget;
type Brush = ID2D1SolidColorBrush;

pub fn sun(
    dc: &Target,
    br: &Brush,
    cap: Option<&ID2D1StrokeStyle>,
    x: f32,
    y: f32,
    size: f32,
    color: Cor,
) {
    unsafe {
        br.SetColor(&color);
        dc.FillEllipse(&ell(pt(x, y), 0.2 * size, 0.2 * size), br);
        for i in 0..8 {
            let (dx, dy) = (i as f32 * FRAC_PI_4).sin_cos();
            let point = |k: f32| pt(x + dx * k * size, y - dy * k * size);
            dc.DrawLine(point(0.31), point(0.44), br, 0.075 * size, cap);
        }
    }
}

unsafe fn moon(dc: &Target, br: &Brush, x: f32, y: f32, size: f32) -> windows::core::Result<()> {
    let factory = dc.GetFactory()?;
    let outer = factory.CreateEllipseGeometry(&ell(pt(x, y), 0.32 * size, 0.32 * size))?;
    let cut = factory.CreateEllipseGeometry(&ell(
        pt(x + 0.19 * size, y - 0.13 * size),
        0.27 * size,
        0.27 * size,
    ))?;
    let path = factory.CreatePathGeometry()?;
    let sink = path.Open()?;
    outer.CombineWithGeometry(&cut, D2D1_COMBINE_MODE_EXCLUDE, None, 0.25, &sink)?;
    sink.Close()?;
    dc.FillGeometry(&path, br, None);
    Ok(())
}

unsafe fn bolt(dc: &Target, br: &Brush, points: &[Ponto]) -> windows::core::Result<()> {
    let path = dc.GetFactory()?.CreatePathGeometry()?;
    let sink = path.Open()?;
    sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLines(&points[1..]);
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    sink.Close()?;
    dc.FillGeometry(&path, br, None);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn draw_icon_ink(
    dc: &Target,
    br: &Brush,
    icon: Icon,
    cx: f32,
    cy: f32,
    size: f32,
    mono: bool,
    ink: Cor,
) {
    unsafe {
        let cap = dc.GetFactory().ok().and_then(|f| {
            f.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                },
                None,
            )
            .ok()
        });
        let cap = cap.as_ref();
        let sun_color = if mono { ink } else { col(1., 0.84, 0.04, 1.) };
        let drop = if mono { ink } else { col(0.39, 0.78, 1., 1.) };
        let point = |x: f32, y: f32| pt(cx + x * size, cy + y * size);
        let dot =
            |x: f32, y: f32, r: f32| dc.FillEllipse(&ell(point(x, y), r * size, r * size), br);
        let cloud = |x: f32, y: f32, s: f32| {
            br.SetColor(&ink);
            let a = point(x - 0.40 * s, y + 0.02 * s);
            let b = point(x + 0.44 * s, y + 0.25 * s);
            dc.FillRoundedRectangle(
                &rr(rf(a.x, a.y, b.x, b.y), 0.115 * s * size, 0.115 * s * size),
                br,
            );
            dot(x - 0.19 * s, y + 0.05 * s, 0.20 * s);
            dot(x + 0.04 * s, y - 0.06 * s, 0.27 * s);
            dot(x + 0.26 * s, y + 0.08 * s, 0.17 * s);
        };
        let saved = br.GetColor();
        br.SetColor(&ink);
        match icon {
            Icon::Sun => sun(dc, br, cap, cx, cy, size, sun_color),
            Icon::Moon => {
                let _ = moon(dc, br, cx, cy, size);
            }
            Icon::Partly | Icon::PartlyNight => {
                if icon == Icon::Partly {
                    sun(
                        dc,
                        br,
                        cap,
                        cx - 0.14 * size,
                        cy - 0.14 * size,
                        0.78 * size,
                        sun_color,
                    );
                } else {
                    let _ = moon(dc, br, cx - 0.14 * size, cy - 0.16 * size, 0.72 * size);
                }
                cloud(0.08, 0.06, 0.82);
            }
            Icon::Cloud => cloud(0., 0., 1.),
            Icon::Fog => {
                cloud(0., -0.1, 0.88);
                dc.DrawLine(point(-0.36, 0.28), point(0.36, 0.28), br, 0.07 * size, cap);
                dc.DrawLine(point(-0.26, 0.40), point(0.30, 0.40), br, 0.07 * size, cap);
            }
            Icon::Thunder => {
                cloud(0., -0.12, 0.92);
                br.SetColor(&sun_color);
                let _ = bolt(
                    dc,
                    br,
                    &[
                        point(0.02, 0.12),
                        point(-0.12, 0.33),
                        point(-0.01, 0.33),
                        point(-0.06, 0.50),
                        point(0.12, 0.26),
                        point(0.01, 0.26),
                    ],
                );
            }
            Icon::Drizzle | Icon::Rain | Icon::Snow => {
                cloud(0., -0.12, 0.92);
                br.SetColor(&if icon == Icon::Snow { ink } else { drop });
                for i in -1..=1 {
                    let x = i as f32 * 0.19;
                    match icon {
                        Icon::Rain => dc.DrawLine(
                            point(x + 0.04, 0.22),
                            point(x - 0.04, 0.42),
                            br,
                            0.075 * size,
                            cap,
                        ),
                        Icon::Drizzle => {
                            dot(x, 0.28, 0.045);
                            dot(x - 0.04, 0.42, 0.045);
                        }
                        _ => dot(x, if i == 0 { 0.40 } else { 0.34 }, 0.06),
                    }
                }
            }
            Icon::Unknown => dc.DrawLine(point(-0.21, 0.), point(0.21, 0.), br, 0.07 * size, cap),
        }
        br.SetColor(&saved);
    }
}
