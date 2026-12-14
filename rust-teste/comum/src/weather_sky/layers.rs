//! Sky illumination, moving optical depth, scattering and distant thunder.

use super::paint::{alpha, tint, Painter};
use super::particles::random;
use super::resources::Photo;
use super::scene::{mix, smooth};
use super::{Quality, Surface};
use crate::{ell, mat, pt, radial, rf, rgb, Cor};
use windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;

impl Painter<'_> {
    pub fn celestial(&self) {
        let s = self.frame.scene;
        let l = s.light;
        let p = &self.palette;
        let clarity = (1. - 0.91 * s.fog) * (1. - smooth(0.43, 1., s.cover) * 0.98) * s.known;
        let night = (1. - l.day) * (1. - 0.67 * l.twilight);
        let stars = night * clarity;
        let small = self.surface != Surface::App;
        if stars > 0.03 {
            let n = match self.surface {
                Surface::App => (self.w * self.h / 1690.).clamp(48., 460.) as usize,
                Surface::Small => 18,
                Surface::Medium => 32,
                Surface::Large => 50,
            };
            let n = if self.quality == Quality::Low {
                n / 3
            } else {
                n
            };
            if !small && self.quality != Quality::Low {
                self.glow(
                    self.at(0.73, 0.44),
                    self.w * 0.55,
                    self.h * 0.43,
                    rgb(70, 114, 200, stars * 0.12),
                );
                self.glow(
                    self.at(0.22, 0.79),
                    self.w * 0.81,
                    self.h * 0.28,
                    rgb(233, 132, 98, stars * 0.085),
                );
                if let Some(m) = self.res.masks() {
                    self.mask(
                        &m.vapor,
                        rgb(111, 152, 215, stars * 0.075),
                        0.135,
                        self.w * 1.36,
                        -self.h * 0.1,
                        self.h * 1.23,
                    );
                }
            }
            for i in 0..n {
                let x = random(i, 15);
                let y = random(i, 16);
                let depth = random(i, 17).powi(4);
                let flicker = if self.frame.animated && depth > 0.65 {
                    0.88 + 0.12
                        * (self.frame.seconds * (0.5 + depth as f64) + i as f64).sin() as f32
                } else {
                    1.
                };
                let a = stars * (0.32 + 0.68 * depth) * (1. - 0.78 * y) * flicker;
                let radius = (0.39 + depth * 0.74) * if small { 0.74 } else { 1. };
                if let Some(b) = self.solid(rgb(222, 237, 255, a)) {
                    unsafe {
                        self.rt.FillEllipse(&ell(self.at(x, y), radius, radius), b);
                    }
                }
            }
        }
        let dim = self.w.min(self.h);
        let (x, y, k) = self.surface.body(l.sun_x, l.sun_height);
        let sun = self.at(x, y);
        let edge = clarity * l.twilight;
        self.glow(sun, self.w * 0.83, self.h * 0.56, alpha(p.sun, edge * 0.59));
        self.glow(
            self.at(x, 0.48),
            self.w * 0.77,
            self.h * 0.21,
            rgb(255, 163, 123, edge * 0.31),
        );
        let a = smooth(-2.2, 0.8, l.sun_height) * clarity;
        self.glow(
            self.at(x, 0.58),
            self.w * 0.65,
            self.h * 0.45,
            alpha(p.sun, 0.22 * edge + 0.20 * s.warmth.max(0.) * l.day),
        );
        if a > 0.004 {
            let r = (dim * k).min(33.) * (1. + 0.24 * l.twilight);
            let hot = s.warmth.max(0.);
            let c = tint(rgb(255, 253, 238, 1.), p.sun, l.twilight);
            let c = tint(c, rgb(255, 145, 76, 1.), s.smoke + s.dust * 0.64);
            if !small && self.quality != Quality::Low {
                if let Some(m) = self.res.atmosphere() {
                    self.shafts(
                        &m.rays,
                        sun,
                        dim * 0.87,
                        alpha(c, (0.33 + 0.43 * s.cover) * a),
                    );
                }
            }
            self.glow(sun, r * 24., r * 22., alpha(c, (0.27 + hot * 0.23) * a));
            self.glow(sun, r * 9., r * 9., alpha(c, 0.48 * a));
            // A compact white core diffuses through a warm aureole. A clean
            // ellipse here reads like a second moon on a small widget.
            let core = tint(c, rgb(255, 255, 253, 1.), 0.92 - l.twilight * 0.43);
            let radius = r * (3.9 + 0.85 * hot);
            let stops = [
                (0., alpha(core, a)),
                (0.18, alpha(core, a)),
                (0.24, alpha(core, a * 0.92)),
                (0.32, alpha(c, a * 0.75)),
                (0.53, alpha(c, a * 0.36)),
                (0.81, alpha(c, a * 0.09)),
                (1., alpha(c, 0.)),
            ];
            if let Some(b) = unsafe { radial(self.rt, &stops, sun, pt(0., 0.), radius, radius) } {
                unsafe {
                    self.rt.FillEllipse(&ell(sun, radius, radius), &b);
                }
            }
        }
        let moon_opacity = night * clarity * smooth(-1., 6., l.moon_height);
        if moon_opacity > 0.02 {
            let (x, y, k) = self.surface.body(l.moon_x, l.moon_height);
            let moon = self.at(x, y);
            let r = (k * dim).min(28.) * 0.92;
            let a = moon_opacity * (0.5 + 0.5 * l.moon_front);
            self.glow(moon, r * 9.5, r * 9.5, rgb(120, 183, 255, a * 0.20));
            self.glow(moon, r * 3., r * 3., rgb(189, 218, 255, a * 0.37));
            if let Some(b) = self.res.moon(l.moon_side, l.moon_front) {
                let rect = rf(moon.x - r, moon.y - r, moon.x + r, moon.y + r);
                unsafe {
                    self.rt.DrawBitmap(
                        &b,
                        Some(&rect),
                        moon_opacity,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
        }
    }

    pub fn clouds(&self) {
        let s = self.frame.scene;
        let p = &self.palette;
        let deep =
            self.quality == Quality::High && matches!(self.surface, Surface::App | Surface::Large);
        let time = self.frame.seconds;
        let flow = self.frame.travel;
        let shear = self.frame.depth;
        let depth = (time * 0.084 + shear * 0.21).sin() as f32;
        let dense = smooth(0.48, 0.99, s.cover);
        let snow = (s.snow + s.grains + s.frost * 0.38).min(1.);
        let wet = (s.rain + s.drizzle + s.thunder + s.squall).min(1.) * (1. - snow * 0.76);
        let light = 0.29 + 0.71 * s.light.day;
        // These existing CC0 skies supply fine structure behind the moving banks.
        // They do not contain a second Sun or Moon.
        let photo = |which, weight: f32| {
            let opacity = weight * dense * light * 0.65 * s.known;
            if opacity < 0.01 {
                return;
            }
            if let Some(bitmap) = self.res.photo(which) {
                let size = unsafe { bitmap.GetSize() };
                let scale = (self.w / size.width).max(self.h / size.height);
                let (w, h) = (size.width * scale, size.height * scale);
                let c = self.at(0.5, 0.5);
                let rect = rf(c.x - w / 2., c.y - h / 2., c.x + w / 2., c.y + h / 2.);
                unsafe {
                    self.rt.DrawBitmap(
                        bitmap,
                        Some(&rect),
                        opacity,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
        };
        photo(Photo::Overcast, (1. - wet - snow).max(0.));
        photo(Photo::Rain, wet);
        photo(Photo::Snow, snow);
        let small = self.surface == Surface::Small;
        let flash = self.flash();
        let mist = smooth(0.20, 0.93, s.fog);
        let soft = mist.max(s.smoke * 0.78);
        // Dense weather sees the underside of a ceiling. Broken skies see
        // sunlit towers above a lower, more distant perspective layer.
        let ceiling = smooth(0.56, 0.94, s.cover);
        let cumulus = smooth(0.035, 0.48, s.cover)
            * s.known
            * (1. - 0.96 * ceiling)
            * (1. - 0.81 * soft)
            * (1. - 0.41 * s.wisps);
        let open = 1. - ceiling;
        let wisps = open * (0.07 + 0.42 * s.wisps + 0.56 * s.cover) * (1. - soft) * s.known;
        if wisps > 0.01 && self.quality != Quality::Low {
            if let Some(detail) = self.res.detail() {
                self.mask(
                    &detail.cirrus,
                    alpha(tint(p.edge, p.sun, 0.12 * s.light.day), wisps),
                    0.08 + flow * 0.006,
                    self.w * (1.18 + s.wisps * 0.62),
                    self.h * (-0.23 + 0.016 * depth),
                    self.h * (0.92 - 0.28 * s.wisps),
                );
            }
        }
        if let Some(m) = self.res.masks() {
            let high = tint(p.edge, p.veil, s.fog);
            let vapor = (0.062 + 0.16 * s.cover + 0.23 * s.wisps + 0.19 * s.smoke) * s.known;
            self.mask(
                &m.vapor,
                alpha(high, vapor),
                -0.19 + flow * 0.0032,
                self.w * (1.54 + s.wisps * 0.78),
                self.h * (-0.23 + 0.047 * depth),
                self.h * 1.44,
            );
            // Faint forward scattering at two different depths breaks up
            // the horizon, even when there are no cumulus banks to draw.
            if deep && ceiling < 1. {
                let air = s.known
                    * (1. - ceiling)
                    * (1. - soft)
                    * (0.06 + s.light.day * 0.13 + s.light.twilight * 0.24);
                let tint = tint(p.edge, p.sun, s.light.twilight * 0.7);
                let v = 0.022 * (time * 0.049 - 0.61).sin() as f32;
                self.mask(
                    &m.vapor,
                    alpha(tint, air),
                    0.21 + flow * 0.0073,
                    self.w * 1.93,
                    self.h * (0.38 + v),
                    self.h * 0.49,
                );
                self.mask(
                    &m.vapor,
                    alpha(p.horizon, air * 0.89),
                    -0.12 + flow * 0.011,
                    self.w * 1.63,
                    self.h * (0.57 - v),
                    self.h * 0.20,
                );
            }
            if deep && cumulus > 0.01 {
                let drift = 0.32 + flow * 0.0041 + shear * 0.0007;
                let y = self.h * (0.52 - 0.22 * s.cover + 0.013 * depth);
                let shade = tint(p.shadow, p.horizon, 0.46);
                let h = (self.h * 0.29).min(self.w * 0.42);
                self.mask(
                    &m.cloud,
                    alpha(shade, 0.62 * cumulus),
                    drift,
                    self.w * 1.11,
                    y,
                    h,
                );
                self.mask(
                    &m.light,
                    alpha(p.edge, 0.75 * cumulus),
                    drift,
                    self.w * 1.11,
                    y,
                    h,
                );
            }
            if cumulus > 0.01 {
                let span = match self.surface {
                    Surface::App => 1.31,
                    Surface::Small => 1.81,
                    Surface::Medium => 1.15,
                    Surface::Large => 1.49,
                };
                let center = if small { -0.007 } else { -0.164 };
                let drift = center + flow * 0.0105 + shear * 0.0018 - 0.11 * s.wisps as f64
                    + 0.075 * s.thunder as f64;
                let height = (self.h * (0.36 + 0.39 * s.cover - 0.12 * s.wisps)).min(self.w * 0.64);
                let y = self.h
                    * (0.35 - 0.61 * s.cover + depth * 0.022 - 0.08 * s.thunder + 0.09 * s.wisps);
                let width = self.w * (span + 0.4 * s.wisps);
                let shadow = tint(p.shadow, rgb(136, 160, 200, 1.), flash * 0.48);
                let rim = tint(p.edge, rgb(222, 231, 255, 1.), flash);
                self.mask(
                    &m.cloud,
                    alpha(shadow, cumulus * 0.97),
                    drift,
                    width,
                    y,
                    height,
                );
                self.mask(&m.light, alpha(rim, cumulus), drift, width, y, height);
            }
        }
        let wind = s.wisps.max(s.squall);
        if (ceiling + wind + s.smoke) > 0.01 {
            if let Some(m) = self.res.atmosphere() {
                let rolled = ceiling * (1. - 0.78 * soft) * (1. - 0.4 * s.snow);
                let shade = tint(p.shadow, rgb(8, 21, 46, 1.), 0.42 + 0.26 * wet);
                let edge = tint(p.edge, rgb(206, 221, 255, 1.), flash * 0.86);
                let band = alpha(shade, rolled * (0.74 + 0.24 * wet));
                let top = self.h * (-0.23 + depth * 0.035 + 0.12 * s.thunder + 0.065 * s.squall);
                self.mask(
                    &m.shelf,
                    band,
                    flow * 0.0054 + 0.26 + 0.11 * wet as f64 + 0.07 * s.squall as f64,
                    self.w * (1.18 + 0.29 * s.squall),
                    top,
                    self.h * (0.91 + 0.29 * s.squall + 0.16 * s.thunder),
                );
                let scud = (0.39 * ceiling + 0.35 * wind + 0.28 * s.smoke) * (1. - 0.53 * mist);
                let height = self.h * (1.13 - 0.44 * wind + 0.17 * s.fog);
                self.mask(
                    &m.scud,
                    alpha(edge, scud),
                    flow * 0.012 + 0.07,
                    self.w * (1.27 + wind),
                    -0.09 * self.h,
                    height,
                );
                if !small && self.quality != Quality::Low {
                    self.mask(
                        &m.scud,
                        alpha(shade, rolled * 0.55 + 0.30 * s.squall),
                        flow * 0.018 - 0.39,
                        self.w * 1.54,
                        -0.28 * self.h,
                        self.h * 1.08,
                    );
                }
            }
        }
        if flash > 0.001 {
            self.lightning(flash);
        }
        // Side-lit rain curtains pass under the lowest cloud bank. The
        // clearing narrows to a streak as the crosswind reaches gale force.
        let marine = s.sea_spray();
        if marine > 0.01 {
            let k = smooth(0.68, 1., s.squall);
            let x = 0.5 - 0.30 * s.crosswind.tanh() + 0.09 * depth;
            let day = s.light.day;
            self.glow(
                self.at(x, 0.62 + 0.10 * k),
                self.w * (0.86 - 0.22 * k),
                self.h * (0.31 - 0.19 * k),
                alpha(p.veil, (0.31 + 0.38 * day) * marine),
            );
            if !small && self.quality != Quality::Low {
                if let Some(m) = self.res.atmosphere() {
                    self.mask(
                        &m.scud,
                        alpha(p.shadow, marine * (0.43 + 0.31 * k)),
                        flow * 0.024 + 0.59,
                        self.w * 1.73,
                        self.h * (0.17 + 0.09 * k),
                        self.h * 0.67,
                    );
                }
            }
        }
        self.fallstreaks();
        if s.fog > 0.01 || s.drift > 0.01 || s.squall > 0.01 || s.warmth > 0.15 {
            self.mist(p.veil);
        }
    }

    // Light propagates inside the cloud. Keep the brightest part away from
    // the city label and soften the discharge behind the rain and drifting mist.
    fn lightning(&self, flash: f32) {
        let cycle = (self.frame.seconds / 14.).floor() as usize;
        let direction = if random(cycle, 93) > 0.5 { 1. } else { -1. };
        let x = 0.5 + direction * (0.21 + random(cycle, 94) * 0.16);
        let y = 0.11 + 0.14 * random(cycle, 95);
        self.glow(
            self.at(x, y),
            self.w * 0.49,
            self.h * 0.48,
            rgb(200, 213, 255, flash * 0.42),
        );
        self.glow(
            self.at(x, y),
            self.w * 0.17,
            self.h * 0.21,
            rgb(236, 240, 255, flash * 0.40),
        );
        if self.surface != Surface::App || self.quality != Quality::High {
            return;
        }
        let intensity = flash * smooth(0.47, 0.86, self.frame.scene.thunder);
        if intensity <= 0.01 {
            return;
        }
        let k = self.w.min(self.h);
        let mut point = self.at(x, y - 0.04);
        let mut fork = point;
        for branch in 0..2 {
            if branch == 1 {
                point = fork;
            }
            let side = if branch == 1 { direction } else { -direction };
            let length = if branch == 1 { 14 } else { 30 };
            for i in 0..length {
                let t = i as f32 / length as f32;
                let seed = cycle * 100 + branch * 33 + i;
                let dx = (random(seed, 97) - 0.5) * 0.029 + side * 0.003;
                let dy = (random(seed, 99) - 0.18) * 0.023;
                let next = pt(point.x + k * dx, point.y + k * dy);
                let opacity =
                    intensity * (1. - smooth(0.39, 1., t)) * if branch == 1 { 0.44 } else { 1. };
                for (size, weight) in [(8., 0.048), (3.3, 0.14), (1.2, 0.62)] {
                    if let Some(b) = self.solid(rgb(234, 239, 255, opacity * weight)) {
                        unsafe {
                            self.rt
                                .DrawLine(point, next, b, size * (1. - 0.62 * t), None);
                        }
                    }
                }
                point = next;
                if branch == 0 && i == 8 {
                    fork = point;
                }
            }
        }
    }

    // A distant, drifting sheet below the cloud deck moves more slowly than
    // individual drops. Shear it in the direction of the near-field rain.
    fn fallstreaks(&self) {
        let s = self.frame.scene;
        let weight =
            (0.22 * s.rain + 0.28 * s.drizzle + 0.14 * s.ice + 0.20 * s.squall + 0.25 * s.dust)
                * (1. - 0.5 * s.fog)
                * s.known;
        if weight < 0.01 || self.quality == Quality::Low {
            return;
        }
        let Some(d) = self.res.detail() else { return };
        let angle = (0.42 * s.crosswind).clamp(-0.84, 0.84);
        let mut tilt = mat::ident();
        tilt.M21 = angle;
        tilt.M31 = -angle * (self.area.top + self.h * 0.5);
        let wave = (self.frame.travel * 0.12 + self.frame.seconds * 0.016).sin() as f32;
        let dx = wave * self.w * 0.11;
        let margin = 0.14 * self.w + angle.abs() * self.h * 0.50;
        let top = self.area.top + self.h * (0.14 - 0.23 * s.squall - 0.14 * s.drizzle);
        let rect = rf(
            self.area.left - margin + dx,
            top,
            self.area.right + margin + dx,
            top + self.h * 0.95,
        );
        let tone = tint(self.palette.veil, self.palette.edge, 0.29);
        unsafe {
            let mut old = mat::ident();
            self.rt.GetTransform(&mut old);
            self.rt.SetTransform(&mat::mul(&tilt, &old));
            self.patch(&d.curtain, rect, alpha(tone, weight));
            self.rt.SetTransform(&old);
        }
    }

    // Irregular, diffuse illumination inside the cloud, with no full-screen strobe.
    fn flash(&self) -> f32 {
        let thunder = self.frame.scene.thunder;
        if !self.frame.animated || self.quality == Quality::Low || thunder <= 0. {
            return 0.;
        }
        let t = self.frame.seconds;
        let cycle = (t / 14.).floor() as usize;
        let delta = t.rem_euclid(14.) as f32 - (3. + random(cycle, 90) * 6.);
        let pulse = smooth(-0.15, 0.07, delta) * (1. - smooth(0.07, 0.93, delta));
        let echo = smooth(0.53, 0.70, delta) * (1. - smooth(0.70, 1.53, delta));
        (pulse + 0.36 * echo) * thunder
    }

    fn mist(&self, color: Cor) {
        let s = self.frame.scene;
        let fog = s.fog * s.known;
        self.gradient(&[
            (0., alpha(color, fog * 0.41)),
            (0.49, alpha(color, fog * 0.73)),
            (1., alpha(color, fog * 0.95)),
        ]);
        let Some(m) = self.res.masks() else { return };
        let hot = s.warmth.max(0.) * s.light.day * (1. - s.cover);
        if hot > 0.15 {
            let wave = (self.frame.seconds * 0.54).sin() as f32;
            self.mask(
                &m.vapor,
                rgb(255, 203, 129, hot * 0.24),
                self.frame.travel * 0.043 + self.frame.seconds * 0.007,
                self.w * 1.2,
                self.h * (0.53 + wave * 0.012),
                self.h * (0.42 - wave * 0.04),
            );
        }
        let n = if self.surface == Surface::App && self.quality != Quality::Low {
            3
        } else {
            1
        };
        for i in 0..n {
            let z = i as f32 * 0.5;
            let k = self.frame.travel * (0.016 + 0.013 * z as f64) + self.frame.seconds * 0.0012;
            let v = 0.04 * (self.frame.seconds * 0.12 + z as f64 * 3.).sin() as f32;
            let hue = if i == 1 {
                self.palette.shadow
            } else {
                tint(color, self.palette.edge, 0.54)
            };
            let a = (0.32 * fog + 0.19 * s.squall + 0.15 * s.drift) * mix(1., 0.71, z);
            self.mask(
                &m.vapor,
                alpha(hue, a),
                k + 0.34 * i as f64,
                self.w * (1.39 + z),
                self.h * (-0.15 - 0.4 * z + v),
                self.h * (1.25 + 0.54 * z),
            );
        }
    }
}
