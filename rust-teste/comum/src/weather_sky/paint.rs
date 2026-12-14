//! Direct2D compositor. A frame is a pure input, suitable for a HWND, a shared
//! DirectComposition device context or an offscreen WIC render target.

use super::resources::Resources;
use super::scene::{mix, smooth};
use super::{Frame, Quality, Scene, Surface};
use crate::{col, ell, linear, pt, radial, rf, rgb, Cor, Ponto, RectF};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::*;

pub(super) fn tint(a: Cor, b: Cor, t: f32) -> Cor {
    let t = t.clamp(0., 1.);
    col(
        mix(a.r, b.r, t),
        mix(a.g, b.g, t),
        mix(a.b, b.b, t),
        mix(a.a, b.a, t),
    )
}
pub(super) fn alpha(mut c: Cor, opacity: f32) -> Cor {
    c.a = opacity.clamp(0., 1.);
    c
}

pub(super) struct Palette {
    pub top: Cor,
    pub middle: Cor,
    pub horizon: Cor,
    pub lower: Cor,
    pub shadow: Cor,
    pub edge: Cor,
    pub sun: Cor,
    pub veil: Cor,
}

impl Scene {
    pub(super) fn palette(self) -> Palette {
        let l = self.light;
        let day = l.day;
        let twilight = l.twilight;
        let clear = 1. - smooth(0.27, 1., self.cover);
        let storm = (self.thunder * 0.69 + self.squall * 0.64 + self.rain * 0.33).min(1.);
        let cold = (self.snow * 0.67 + self.frost * 0.62 - self.warmth.min(0.) * 0.35).min(1.);
        let warm = self.warmth.max(0.) * (1. - 0.68 * self.squall);
        let dust = self.dust + self.smoke * 0.76;
        let c = |r, g, b| rgb(r, g, b, 1.);
        let sun = tint(
            c(255, 250, 227),
            tint(c(255, 207, 148), c(255, 153, 88), l.evening),
            twilight,
        );
        let sky = |night, blue, grey, dawn, dusk| {
            let day_color = tint(grey, blue, clear);
            let base = tint(night, day_color, day);
            let sunset = tint(dawn, dusk, l.evening);
            let sky = tint(base, sunset, twilight * (0.52 + clear * 0.48));
            let sky = tint(sky, c(12, 23, 45), storm * 0.64);
            let sky = tint(sky, tint(c(28, 54, 85), c(165, 198, 221), day), cold * 0.42);
            let sky = tint(sky, tint(c(44, 28, 38), c(172, 115, 76), day), dust * 0.75);
            let sky = tint(
                sky,
                tint(c(110, 62, 82), c(255, 188, 102), day),
                warm * (0.13 + day * 0.10),
            );
            let sky = tint(
                sky,
                tint(c(7, 18, 38), c(38, 86, 103), day),
                self.squall * 0.56 * (1. - self.drift),
            );
            tint(c(49, 74, 102), sky, self.known)
        };
        let top = sky(
            c(3, 9, 28),
            c(14, 84, 171),
            c(58, 82, 115),
            c(21, 61, 132),
            c(39, 45, 105),
        );
        let middle = sky(
            c(13, 32, 68),
            c(51, 147, 228),
            c(101, 127, 153),
            c(155, 152, 198),
            c(166, 99, 155),
        );
        let horizon = sky(
            c(42, 61, 94),
            c(191, 222, 246),
            c(182, 196, 213),
            c(255, 185, 147),
            c(252, 125, 89),
        );
        let lower = tint(horizon, middle, 0.32);
        let edge = tint(
            tint(c(93, 119, 159), c(255, 253, 247), day),
            tint(c(255, 190, 177), c(255, 163, 108), l.evening),
            twilight,
        );
        let edge = tint(
            tint(edge, c(90, 114, 150), storm * 0.59),
            tint(c(131, 91, 66), c(247, 189, 110), day),
            dust * 0.53,
        );
        let shadow = tint(
            tint(c(18, 30, 59), c(121, 150, 187), day),
            c(76, 61, 110),
            twilight,
        );
        let shadow = tint(
            tint(shadow, c(13, 25, 47), storm * 0.74),
            c(98, 69, 58),
            dust * 0.65,
        );
        let veil = tint(
            tint(c(54, 77, 109), c(202, 214, 226), day),
            sun,
            0.33 * twilight,
        );
        let veil = tint(
            veil,
            tint(
                tint(c(55, 46, 62), c(94, 69, 56), self.dust),
                tint(c(113, 85, 82), c(225, 173, 113), self.dust),
                day,
            ),
            dust,
        );
        // Sea spray is a cooler light source than inland mist. A severe
        // squall obscures the horizon as the lower band of clouds closes.
        let marine = self.sea_spray();
        let veil = tint(
            veil,
            tint(c(29, 57, 72), c(128, 186, 191), day),
            marine * 0.83,
        );
        Palette {
            top,
            middle,
            horizon,
            lower,
            shadow,
            edge,
            sun,
            veil,
        }
    }

    /// A lightweight derivative for sidebar swatches. No additional animation loop.
    pub fn colors(self) -> (Cor, Cor) {
        let p = self.palette();
        (p.top, tint(p.middle, rgb(9, 24, 53, 1.), 0.29))
    }
}

#[derive(Default)]
pub struct Renderer {
    resources: Option<Resources>,
    hidden_since: Option<Instant>,
}

impl Renderer {
    pub fn release(&mut self) {
        self.resources = None;
        self.hidden_since = None;
    }

    /// Keep a short task switch warm, then drop the textures and ask the UI
    /// owner to release its own cached lettering. Motion stops immediately.
    pub fn trim_hidden(&mut self, visible: bool, now: Instant) -> bool {
        if visible {
            self.hidden_since = None;
            return false;
        }
        let since = *self.hidden_since.get_or_insert(now);
        if now.saturating_duration_since(since) < Duration::from_secs(20) {
            return false;
        }
        self.resources.take().is_some()
    }

    pub fn draw(
        &mut self,
        target: &ID2D1RenderTarget,
        area: RectF,
        frame: Frame,
        surface: Surface,
        quality: Quality,
    ) {
        if !valid_area(area) {
            return;
        }
        if self
            .resources
            .as_ref()
            .is_none_or(|r| r.target != *target || r.small != (surface != Surface::App))
        {
            self.resources = Some(Resources::new(target, surface));
        }
        let Some(res) = &self.resources else { return };
        let painter = Painter {
            rt: target,
            res,
            area,
            w: area.right - area.left,
            h: area.bottom - area.top,
            frame,
            surface,
            quality,
            palette: frame.scene.palette(),
        };
        // Restore both the caller's clip and antialias mode, including on a
        // partial draw when a texture, brush or other optional resource failed.
        unsafe {
            target.PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            painter.paint();
            target.PopAxisAlignedClip();
        }
    }
}

fn valid_area(a: RectF) -> bool {
    let (w, h) = (a.right - a.left, a.bottom - a.top);
    w.is_finite() && h.is_finite() && w >= 1. && h >= 1.
}

pub(super) struct Painter<'a> {
    pub rt: &'a ID2D1RenderTarget,
    pub res: &'a Resources,
    pub area: RectF,
    pub w: f32,
    pub h: f32,
    pub surface: Surface,
    pub frame: Frame,
    pub quality: Quality,
    pub palette: Palette,
}

impl Painter<'_> {
    fn paint(&self) {
        let p = &self.palette;
        let horizon = match self.surface {
            Surface::App => 0.73,
            Surface::Small => 0.60,
            Surface::Medium => 0.61,
            Surface::Large => 0.49,
        };
        self.gradient(&[
            (0., p.top),
            (horizon * 0.53, p.middle),
            (horizon, p.horizon),
            (1., p.lower),
        ]);
        if self.frame.scene.known > 0.001 {
            self.celestial();
            self.clouds();
            self.weather();
        }
        self.contrast();
    }

    fn contrast(&self) {
        let dark = |a| rgb(5, 16, 35, a);
        let l = self.frame.scene.light;
        let key = l.day + 0.4 * l.twilight;
        match self.surface {
            Surface::App => {
                self.gradient(&[
                    (0., dark(0.005)),
                    (0.2, dark(0.05 + 0.019 * key)),
                    (0.42, dark(0.18 + 0.08 * key)),
                    (0.77, dark(0.25 + 0.10 * key)),
                    (1., dark(0.38 + 0.08 * key)),
                ]);
            }
            Surface::Small => {
                self.gradient(&[
                    (0., dark(0.16)),
                    (0.3, dark(0.11)),
                    (0.75, dark(0.49)),
                    (1., dark(0.61)),
                ]);
                self.glow(self.at(0.1, 0.3), self.w * 0.59, self.h * 0.6, dark(0.50));
            }
            Surface::Medium | Surface::Large => {
                let header = if self.surface == Surface::Medium {
                    0.41
                } else {
                    0.2
                };
                self.gradient(&[
                    (0., dark(0.2)),
                    (header * 0.5, dark(0.09)),
                    (header + 0.16, dark(0.49)),
                    (0.84, dark(0.55)),
                    (1., dark(0.58)),
                ]);
                for x in [0.12, 0.88] {
                    self.glow(
                        self.at(x, header * 0.54),
                        self.w * 0.4,
                        header * self.h * 1.28,
                        dark(0.53),
                    );
                }
            }
        }
    }

    pub fn at(&self, x: f32, y: f32) -> Ponto {
        pt(self.area.left + x * self.w, self.area.top + y * self.h)
    }

    pub fn solid(&self, c: Cor) -> Option<&ID2D1SolidColorBrush> {
        let b = self.res.brush.as_ref()?;
        unsafe {
            b.SetColor(&c);
        }
        Some(b)
    }

    pub fn gradient(&self, stops: &[(f32, Cor)]) {
        unsafe {
            if let Some(b) = linear(self.rt, stops, self.at(0., 0.), self.at(0., 1.)) {
                self.rt.FillRectangle(&self.area, &b);
            } else if let Some(b) = self.solid(stops[0].1) {
                self.rt.FillRectangle(&self.area, b);
            }
        }
    }

    pub fn glow(&self, center: Ponto, rx: f32, ry: f32, c: Cor) {
        if c.a < 0.002 || rx <= 0. || ry <= 0. {
            return;
        }
        let stops = [
            (0., c),
            (0.34, alpha(c, c.a * 0.69)),
            (0.72, alpha(c, c.a * 0.15)),
            (1., alpha(c, 0.)),
        ];
        unsafe {
            if let Some(b) = radial(self.rt, &stops, center, pt(0., 0.), rx, ry) {
                self.rt.FillEllipse(&ell(center, rx, ry), &b);
            }
        }
    }

    pub fn shafts(&self, source: &ID2D1Bitmap, center: Ponto, r: f32, color: Cor) {
        let rect = rf(center.x - r, center.y - r, center.x + r, center.y + r);
        self.patch(source, rect, color);
    }

    pub fn patch(&self, source: &ID2D1Bitmap, rect: RectF, color: Cor) {
        if color.a < 0.005 {
            return;
        }
        let Some(b) = self.solid(color) else { return };
        unsafe {
            let old = self.rt.GetAntialiasMode();
            self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.rt.FillOpacityMask(
                source,
                b,
                D2D1_OPACITY_MASK_CONTENT_GRAPHICS,
                Some(&rect),
                None,
            );
            self.rt.SetAntialiasMode(old);
        }
    }

    /// Wrap a horizontally periodic mask outside the clip, so no tile is visible twice.
    pub fn mask(
        &self,
        image: &ID2D1Bitmap,
        color: Cor,
        offset: f64,
        width: f32,
        top: f32,
        height: f32,
    ) {
        if color.a < 0.002 {
            return;
        }
        let Some(b) = self.solid(color) else { return };
        let tile = width.max(self.w);
        let x = self.area.left - ((-offset).rem_euclid(1.) as f32) * tile;
        let y = self.area.top + top;
        unsafe {
            let old = self.rt.GetAntialiasMode();
            self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for left in [x, x + tile] {
                if left >= self.area.right {
                    break;
                }
                let rect = rf(left, y, left + tile, y + height);
                self.rt.FillOpacityMask(
                    image,
                    b,
                    D2D1_OPACITY_MASK_CONTENT_GRAPHICS,
                    Some(&rect),
                    None,
                );
            }
            self.rt.SetAntialiasMode(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_rectangles_skip_resource_creation() {
        assert!(!valid_area(rf(10., 0., 10., 25.)));
        assert!(!valid_area(rf(0., 0., f32::NAN, 45.)));
        assert!(!valid_area(rf(0., 20., 80., 10.)));
        assert!(valid_area(rf(0., 0., 170., 170.)));
        let mut renderer = Renderer::default();
        renderer.release();
        renderer.release();
        assert!(renderer.resources.is_none());
    }
}
