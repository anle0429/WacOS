//! Offline cloud volume bake. Run with cargo run -p wacos-ferramentas --release --example cloud_atlas.
//! RGB stores thin cloud optical depth, direct sunlight and cumulus opacity. No sky color is baked in.

use comum::windows::core::Result;
use comum::windows::Win32::Graphics::Imaging::*;
use comum::windows::Win32::System::Com::*;
use std::f32::consts::TAU;

const W: usize = 1536;
const H: usize = 576;
const Z: usize = 56;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + t * (b - a)
}

// A periodic lattice in x keeps the light and density fields continuous under advection.
fn noise(x: f32, y: f32, z: f32, period: i32) -> f32 {
    let (i, j, k) = (x.floor(), y.floor(), z.floor());
    let (u, v, w) = (smooth(x - i), smooth(y - j), smooth(z - k));
    let hash = |mut a: u32| {
        a = (a ^ (a >> 16)).wrapping_mul(0x7feb352d);
        a = (a ^ (a >> 15)).wrapping_mul(0x846ca68b);
        (a ^ (a >> 16)) as f32 / u32::MAX as f32
    };
    let x0 = (i as i32).rem_euclid(period) as u32;
    let x1 = (x0 + 1) % period as u32;
    let row = |dy, dz| {
        let a = ((k as i32 + dz) as u32).wrapping_mul(0x9e3779b1)
            ^ ((j as i32 + dy) as u32).wrapping_mul(0x19a81431);
        mix(hash(a ^ x0), hash(a ^ x1), u)
    };
    mix(
        mix(row(0, 0), row(1, 0), v),
        mix(row(0, 1), row(1, 1), v),
        w,
    )
}

fn turbulence(mut x: f32, mut y: f32, mut z: f32, mut period: i32) -> f32 {
    let (mut value, mut amp) = (0., 0.52);
    for _ in 0..7 {
        value += amp * (noise(x, y, z, period) - 0.5);
        (x, y, z) = (2. * x + 1.3, 2. * y + 2.7, 2. * z - 4.1);
        period *= 2;
        amp *= 0.53;
    }
    value
}

fn bake() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(W * H * 4);
    let mut light = vec![1.; W * Z];
    let mut next = light.clone();
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32;
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32;
            let warp = turbulence(5. * u, 2. * v, 7.7, 5);
            let cirrus = turbulence(6. * u + warp + v, 12. * v + warp * 3., 3.8, 6);
            // The horizon and mist passes can place either vertical edge
            // inside the viewport, even as the bank rises and falls.
            let feather = smooth(v * 4.6) * smooth((1. - v) * 4.6);
            let vapor = smooth((cirrus + warp * 0.75 + 0.13) * 2.6) * feather;
            let bank = 0.08 * (u * TAU * 3.).cos()
                + 0.20 * (u * TAU + 0.8).sin()
                + 0.08 * (u * TAU * 5.).sin();
            let level = (v - 0.56 + 0.04 * warp) / 0.45;
            let mut transmission = 1.;
            let mut sunlight = 0.;
            for z in 0..Z {
                let depth = (z as f32 + 0.5) / Z as f32;
                let a = x * Z + z;
                let b = ((x + 1) % W) * Z + z;
                let sample = |i| mix(light[i], light[i - z.min(1)], 0.10);
                let direct = mix(sample(a), sample(b), 0.62);
                let n = turbulence(
                    u * 13. + warp * 0.52,
                    v * 5.7 + 0.24 * warp,
                    depth * 2.6 + 9.1,
                    13,
                );
                let field = n + 0.16 + bank - level * level * 0.42 - (depth - 0.5).powi(2) * 1.9;
                let opacity = smooth(field * 3.2) * 0.26 * smooth(v * 12.) * smooth((1. - v) * 9.);
                sunlight += transmission * opacity * direct;
                transmission *= 1. - opacity;
                next[a] = direct * (1. - opacity * 0.115);
            }
            let byte = |f: f32| (f * 255.).round() as u8;
            pixels.extend_from_slice(&[byte(1. - transmission), byte(sunlight), byte(vapor), 255]);
        }
        std::mem::swap(&mut light, &mut next);
    }
    pixels
}

// A second, lower-frequency field looks up through a stratified ceiling.
// The light shafts are angular, so the renderer can center them at the Sun.
fn atmosphere(w: usize, h: usize) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let distance = 1. / (1.22 - v);
            let curl = turbulence(5. * u, distance * 1.9, 8.1, 5);
            let eddy = turbulence(12. * u + 0.91 * curl, distance * 5.4 - 1.3 * curl, 6.2, 12);
            let base = turbulence(4. * u + eddy, 3. * v + curl * 1.1, 17.8, 4);
            let height = v + curl * 0.26 + eddy * 0.13 + base * 0.37;
            let bank = smooth((0.76 - height) * 5.6);
            let shadow = smooth(0.53 + (base - eddy * 0.37 + curl * 0.43) * 1.98);
            let scud = smooth((0.14 + eddy + 0.65 * curl) * 2.6) * smooth((1. - v) * 4.);
            let (a, b) = (2. * u - 1., 2. * v - 1.);
            let radius = (a * a + b * b).sqrt();
            let angle = a.atan2(b) / TAU + 0.5;
            let shaft = turbulence(19. * angle, 2.8, 2.3, 19);
            let streak = noise(117. * angle, 4.3, 11.9, 117);
            let rays = (0.26 + shaft + 0.21 * streak).max(0.) * (1. - radius).max(0.).powi(3);
            let byte = |f: f32| (f * 255.).round() as u8;
            pixels.extend_from_slice(&[
                byte(bank * (0.38 + 0.62 * shadow) * smooth((1. - v) * 8.)),
                byte(scud),
                byte(rays),
                255,
            ]);
        }
    }
    pixels
}

// Thin high-altitude filaments, backlit precipitation curtains and rime on
// the edge of the glass. Each channel is composited independently at runtime.
fn detail(w: usize, h: usize) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let feather = smooth(v * 5.) * smooth((1. - v) * 4.);
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let warp = turbulence(u * 4., v * 3.2, 8., 4);
            let plume = turbulence(u * 5. + warp, v * 4. + warp, 31., 5);
            let height = v + 0.104 * (TAU * u + 2. * v).cos() + 0.15 * warp + 0.041 * plume;
            let curl = turbulence(u * 5. + v * 1.6, 28. * height + plume, 1.5, 5);
            let filament = turbulence(u * 7. + 2.2 * warp, 76. * height + 1.1 * curl, 12.2, 7);
            let cirrus = smooth((plume + 0.42 * curl + 0.095) * 2.85)
                * smooth((0.24 + curl + 0.56 * filament) * 2.04)
                * feather;
            let shaft = u + 0.032 * warp + 0.049 * (TAU * u - 1.9 * v).sin();
            let front = turbulence(9. * shaft, 1.1 * v, 77.2, 9);
            let streak = turbulence(72. * shaft, v * 2.3 + plume, 16., 72);
            let rain = smooth(0.26 + front * 2.6 + streak * 0.74)
                * feather
                * (0.75 + 0.25 * smooth((warp + 0.17) * 3.));
            // Intersect three sets of ridges at sixty degrees. Limit their
            // growth with a noisy edge field to keep the center clear.
            let edge = u.min(1. - u) * 1.85;
            let growth = smooth((0.15 + 0.41 * warp + 0.19 * plume - edge) * 6.);
            let ice = if growth > 0. {
                let mut crystal = 0.0f32;
                for k in 0..3 {
                    let angle = k as f32 * TAU / 6.;
                    let d = (angle.sin() * v + angle.cos() * u * 2.) * 51. + plume * 2.1;
                    let vein = turbulence(d, v * 41., 14., 119);
                    let ridge = 1. - smooth(vein.abs() * 14.);
                    crystal = crystal.max(ridge);
                }
                growth * (0.26 + 0.74 * crystal)
            } else {
                0.
            };
            let byte = |f: f32| (255. * f).round() as u8;
            pixels.extend_from_slice(&[byte(cirrus), byte(rain), byte(ice), 255]);
        }
    }
    pixels
}

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "comum/assets/sky/clouds.png".into());
    let out = std::path::Path::new(&path).with_file_name("atmosphere.png");
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let write = |w: usize, h: usize, pixels: &[u8], name: &str| -> Result<()> {
            let bitmap = factory.CreateBitmapFromMemory(
                w as u32,
                h as u32,
                &GUID_WICPixelFormat32bppPBGRA,
                w as u32 * 4,
                pixels,
            )?;
            comum::app2d::salvar_png(&bitmap, name)
        };
        let fine = out.with_file_name("detail.png");
        write(896, 448, &detail(896, 448), &fine.to_string_lossy())?;
        write(1024, 448, &atmosphere(1024, 448), &out.to_string_lossy())?;
        write(W, H, &bake(), &path)
    }
}
