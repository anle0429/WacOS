//! Deterministic, analytic trajectories. There are no per-particle allocations,
//! accumulators to catch up after suspension, or fixed-length animation loops.

use super::paint::{alpha, tint, Painter};
use super::resources::Resources;
use super::scene::smooth;
use super::{Quality, Surface};
use crate::{ell, pt, rf, rgb, Cor, Ponto};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
};

pub(super) fn random(index: usize, salt: u32) -> f32 {
    let mut x = (index as u32).wrapping_mul(0x9e3779b9) ^ salt.wrapping_mul(0x85ebca6b);
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}

// Use the same analytic motion and depth as the vector fallback. A bitmap
// draw replaces up to three individually tessellated ellipses per flake.
pub(super) struct Flakes<'a> {
    target: &'a ID2D1RenderTarget,
    sheet: &'a ID2D1Bitmap,
    pixel: f32,
}

impl<'a> Flakes<'a> {
    pub(super) fn new(resources: &'a Resources) -> Option<Self> {
        let target = &resources.target;
        let (mut x, mut y) = (0., 0.);
        unsafe {
            target.GetDpi(&mut x, &mut y);
        }
        Some(Self {
            target,
            sheet: resources.flakes()?,
            pixel: 96. / x.min(y).max(1.),
        })
    }

    pub(super) fn draw(&self, p: Ponto, radius: f32, opacity: f32, halo: bool) {
        let (left, r, a) = if halo {
            // Compose the two halo opacities with the core.
            (
                64.,
                radius,
                1. - (1. - opacity) * (1. - opacity * 0.12) * (1. - opacity * 0.24),
            )
        } else if radius < 1.6 * self.pixel {
            // Spread tiny marks across neighboring pixels and compensate for
            // area and the wider filter. Otherwise a flake can blink as it moves.
            let r = radius.max(0.90 * self.pixel);
            (0., r, 0.89 * opacity * (radius / r).powi(2))
        } else {
            (32., radius, opacity)
        };
        let src = rf(left, 0., left + 32., 32.);
        let h = 2. * r;
        let dst = rf(p.x - h, p.y - h, p.x + h, p.y + h);
        unsafe {
            self.target.DrawBitmap(
                self.sheet,
                Some(&dst),
                a,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&src),
            );
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Particle {
    Rain,
    Drizzle,
    Flake,
    Grain,
    Pellet,
    Dust,
}

impl Painter<'_> {
    pub fn weather(&self) {
        let s = self.frame.scene;
        let count = self.surface.particles(self.area, self.quality);
        for (particle, amount) in [
            (Particle::Rain, s.rain),
            (Particle::Drizzle, s.drizzle * 1.35),
            (Particle::Flake, s.snow),
            (Particle::Grain, s.grains * 1.20),
            (Particle::Pellet, s.ice * 0.51),
            (Particle::Dust, s.dust * 0.76),
        ] {
            if amount > 0.001 {
                self.field(particle, count, amount * s.known);
            }
        }
        if s.frost > 0.01 {
            self.frost(count, s.frost);
        }
    }

    fn field(&self, kind: Particle, limit: usize, amount: f32) {
        use Particle::*;
        let s = self.frame.scene;
        let seconds = self.frame.seconds;
        let app = self.surface == Surface::App;
        let scale = if app { 1. } else { 0.71 };
        let speed = if app { 1. } else { 0.40 };
        let flakes = if app && kind == Flake {
            Flakes::new(self.res)
        } else {
            None
        };
        let density = limit as f32 * amount;
        let offset = kind as usize * 1031;
        let storm = s.squall;
        let light = tint(rgb(177, 208, 246, 1.), rgb(239, 248, 255, 1.), s.light.day);
        let cold = rgb(243, 250, 255, 1.);
        let (w, h) = (self.w + 48., self.h + 80.);
        for k in 0..density.ceil() as usize {
            let i = k + offset;
            let z = random(i, 1).powi(2);
            let seed = random(i, 2);
            let phase = (seconds * (0.73 + 0.63 * seed as f64) + i as f64 * 2.47).sin() as f32;
            let (fall, drift) = match kind {
                Rain => (440. + 620. * z, 315. + 144. * z),
                Drizzle => (210. + 237. * z, 215. + 71. * z),
                Flake => (34. + 87. * z, 135. + 32. * z),
                Grain => (108. + 166. * z, 135. + 42. * z),
                Pellet => (318. + 420. * z, 172. + 55. * z),
                Dust => (9. + 25. * z, 285. + 128. * z),
            };
            let dy = fall * speed * (0.83 + seed * 0.34);
            let dx = drift * speed;
            let sway = match kind {
                Flake => phase * scale * (9. + seed * 18.),
                Dust => phase * scale * 21.,
                _ => phase * scale * (0.9 + storm * 6.),
            };
            let vertical = match kind {
                Dust => sway * 1.23,
                Flake => phase * (3. + s.drift * 15.) * scale,
                _ => phase * storm * 1.2,
            };
            let x = (random(i, 3) as f64 * w as f64 + self.frame.travel * dx as f64 + sway as f64)
                .rem_euclid(w as f64) as f32
                - 24.;
            let y = (random(i, 4) as f64 * h as f64 + seconds * dy as f64 + vertical as f64)
                .rem_euclid(h as f64) as f32
                - 40.;
            let center = pt(self.area.left + x, self.area.top + y);
            // Fade through the text region without cutting a visible hole in the field.
            let text = if app {
                0.54 + 0.46
                    * smooth(0.05, 0.29, (x / self.w - 0.5).abs()).max(smooth(
                        0.30,
                        0.48,
                        y / self.h,
                    ))
            } else {
                0.74 + 0.26
                    * smooth(0.04, 0.34, (x / self.w - 0.50).abs())
                        .min(1. - smooth(0.26, 0.50, y / self.h))
            };
            let fade = (density - k as f32).min(1.) * text;
            let vx = dx * s.crosswind;
            match kind {
                Rain | Drizzle => {
                    let rain = kind == Rain;
                    let exposure = (0.013 + z * 0.018 + 0.012 * storm) * (0.82 + seed * 0.40);
                    let tail = pt(center.x - vx * exposure, center.y - dy * exposure);
                    let a = (0.145 + z * 0.23) * fade * if rain { 1. } else { 0.93 };
                    let width = (0.50 + z * 0.70) * scale;
                    self.line(tail, center, alpha(light, a), width);
                    if z > 0.63 && rain && self.quality == Quality::High {
                        let mid = pt(
                            center.x - vx * exposure * 0.34,
                            center.y - dy * exposure * 0.34,
                        );
                        self.line(mid, center, alpha(cold, a * 0.60), width * 0.83);
                    }
                }
                Flake => {
                    let r = (0.58 + 2.54 * z * z) * (0.8 + seed * 0.51) * scale;
                    let a = (0.28 + 0.54 * z + phase * 0.09) * fade;
                    let halo = z > 0.79 && self.quality != Quality::Low;
                    if halo && flakes.is_none() {
                        self.dot(center, r * 1.81, alpha(cold, a * 0.12));
                        self.dot(center, r * 1.30, alpha(cold, a * 0.24));
                    }
                    if s.drift > 0.2 {
                        self.line(
                            pt(center.x - vx * 0.051, center.y - dy * 0.048),
                            center,
                            alpha(cold, a * s.drift * 0.58),
                            r,
                        );
                    }
                    if let Some(sprites) = &flakes {
                        sprites.draw(center, r, a, halo);
                    } else {
                        self.dot(center, r, alpha(cold, a));
                    }
                }
                Grain => {
                    let r = (0.49 + 0.73 * z) * scale;
                    self.line(
                        pt(center.x - vx * 0.013, center.y - dy * 0.013),
                        center,
                        alpha(cold, 0.49 * fade),
                        r,
                    );
                }
                Pellet => {
                    let r = (0.91 + 1.85 * z) * scale;
                    self.line(
                        pt(center.x - vx * 0.014, center.y - dy * 0.014),
                        center,
                        alpha(light, 0.32 * fade),
                        r * 1.5,
                    );
                    self.dot(center, r, alpha(light, fade * 0.63));
                    self.dot(
                        pt(center.x + 0.19 * r, center.y - 0.27 * r),
                        r * 0.58,
                        alpha(cold, 0.86 * fade),
                    );
                }
                Dust => {
                    self.line(
                        pt(center.x - vx * (0.012 + z * 0.022), center.y - dy * 0.021),
                        center,
                        rgb(250, 204, 139, fade * (0.12 + 0.23 * z)),
                        scale * (0.48 + z),
                    );
                }
            }
        }
    }

    fn frost(&self, n: usize, strength: f32) {
        if let Some(d) = self.res.detail() {
            let tint = tint(self.palette.edge, rgb(197, 237, 255, 1.), 0.62);
            self.patch(&d.rime, self.area, alpha(tint, strength * 0.62));
        }
        for i in 0..n / 4 {
            let edge = random(i, 71).powi(3) * 0.17;
            let x = if i % 2 == 0 { edge } else { 1. - edge };
            let p = self.at(x, random(i, 72));
            let z = random(i, 73);
            let r = (0.6 + z * z * 2.7)
                * if self.surface == Surface::App {
                    1.
                } else {
                    0.7
                };
            let a = strength * (0.62 + 0.32 * (self.frame.seconds * 0.9 + i as f64).cos() as f32);
            let c = rgb(213, 246, 255, a);
            self.line(pt(p.x, p.y - r), pt(p.x, p.y + r), c, 0.69);
            if z > 0.76 {
                self.line(pt(p.x - r * 0.60, p.y), pt(p.x + r * 0.60, p.y), c, 0.51);
            }
        }
    }

    fn line(&self, from: Ponto, to: Ponto, color: Cor, width: f32) {
        if let Some(b) = self.solid(color) {
            unsafe {
                self.rt.DrawLine(from, to, b, width, None);
            }
        }
    }

    fn dot(&self, p: Ponto, r: f32, c: Cor) {
        if let Some(b) = self.solid(c) {
            unsafe {
                self.rt.FillEllipse(&ell(p, r, r), b);
            }
        }
    }
}
