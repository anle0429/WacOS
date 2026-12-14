//! Exercise the real WIC software path without an HWND or network access.
//! Compare invariants on one device instead of checking in driver-specific goldens.

use super::*;
use crate::{rf, RectF};
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Fixture {
    target: ID2D1RenderTarget,
    bitmap: IWICBitmap,
    width: u32,
    height: u32,
}

impl Fixture {
    fn new(width: u32, height: u32) -> Result<Self> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bitmap = wic.CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let factory =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let properties = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            };
            let target = factory.CreateWicBitmapRenderTarget(&bitmap, &properties)?;
            Ok(Self {
                target,
                bitmap,
                width,
                height,
            })
        }
    }

    fn rect(&self) -> RectF {
        rf(0., 0., self.width as f32, self.height as f32)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        area: RectF,
        frame: Frame,
        surface: Surface,
    ) -> Result<Vec<u8>> {
        self.draw_at_quality(renderer, area, frame, surface, Quality::High)
    }

    fn draw_at_quality(
        &self,
        renderer: &mut Renderer,
        area: RectF,
        frame: Frame,
        surface: Surface,
        quality: Quality,
    ) -> Result<Vec<u8>> {
        unsafe {
            let target = &self.target;
            target.BeginDraw();
            target.Clear(None);
            let aa = target.GetAntialiasMode();
            renderer.draw(target, area, frame, surface, quality);
            assert_eq!(target.GetAntialiasMode(), aa);
            target.EndDraw(None, None)?;
            let mut pixels = vec![0; (self.width * self.height * 4) as usize];
            self.bitmap
                .CopyPixels(std::ptr::null(), self.width * 4, &mut pixels)?;
            Ok(pixels)
        }
    }
}

fn apartment() -> Result<Apartment> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    Ok(Apartment)
}

fn scene(code: i32) -> Scene {
    Scene::resolve(
        &Observation {
            report: Report::from_code(code),
            is_day: Some(true),
            ..Default::default()
        },
        45_000.,
    )
}

#[test]
fn real_target_clip_resize_replacement_and_foreground_failure() -> Result<()> {
    let _com = apartment()?;
    let mut renderer = Renderer::default();
    let first = Fixture::new(240, 158)?;
    let frame = Frame::still(scene(65));
    let empty = first.draw(&mut renderer, rf(1., 2., 1., 10.), frame, Surface::App)?;
    assert!(empty.iter().all(|&v| v == 0));
    let clipped = first.draw(&mut renderer, rf(14., 0., 210., 158.), frame, Surface::App)?;
    for (i, pixel) in clipped.as_chunks::<4>().0.iter().enumerate() {
        let within = (14..210).contains(&(i % 240));
        assert_eq!(pixel[3], if within { 255 } else { 0 });
    }
    let still = first.draw(&mut renderer, first.rect(), frame, Surface::App)?;
    assert_eq!(
        still,
        first.draw(&mut renderer, first.rect(), frame, Surface::App)?
    );
    // A failing callback must finish the layer and leave the owner drawable.
    assert!(Foreground::capture(&first.target, |_| None).is_none());
    let layer = Foreground::capture(&first.target, |_| Some(()))
        .expect("capture a small transparent layer");
    assert!(layer.current(&first.target));
    unsafe {
        first.target.SetDpi(120., 120.);
    }
    assert!(!layer.current(&first.target));
    let second = Fixture::new(342, 204)?;
    assert!(!layer.current(&second.target));
    let resized = second.draw(&mut renderer, second.rect(), frame, Surface::App)?;
    // Short coverage retains the cache. A later sustained occlusion frees
    // it once, and the next draw can rebuild the same scene.
    let t = std::time::Instant::now();
    let after = |seconds| t + std::time::Duration::from_secs(seconds);
    assert!(!renderer.trim_hidden(false, t));
    assert!(!renderer.trim_hidden(false, after(19)));
    assert!(!renderer.trim_hidden(true, after(20)));
    assert!(!renderer.trim_hidden(false, after(30)));
    assert!(renderer.trim_hidden(false, after(50)));
    assert!(!renderer.trim_hidden(false, after(51)));
    assert_eq!(
        resized,
        second.draw(&mut renderer, second.rect(), frame, Surface::App)?
    );
    renderer.release();
    renderer.release();
    assert_eq!(
        resized,
        second.draw(&mut renderer, second.rect(), frame, Surface::App)?
    );
    Ok(())
}

#[test]
fn scrolling_retains_fixed_controls_at_fractional_dpi() -> Result<()> {
    let _com = apartment()?;
    let fixture = Fixture::new(140, 112)?;
    let rt = &fixture.target;
    unsafe {
        rt.SetDpi(168., 168.);
    }
    assert!(Foreground::capture_height(rt, 100_000., |_| panic!("oversized bitmap")).is_none());
    let layer = Foreground::capture_height(rt, 96., |surface| unsafe {
        surface.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
        let brush = surface
            .CreateSolidColorBrush(&crate::rgb(255, 255, 255, 1.), None)
            .ok()?;
        surface.FillRectangle(&rf(0., 0., 16., 96.), &brush);
        brush.SetColor(&crate::rgb(0, 255, 0, 1.));
        surface.FillRectangle(&rf(16., 0., 80., 12.), &brush);
        brush.SetColor(&crate::rgb(255, 0, 0, 1.));
        surface.FillRectangle(&rf(16., 12., 80., 64.), &brush);
        brush.SetColor(&crate::rgb(0, 0, 255, 1.));
        surface.FillRectangle(&rf(16., 64., 80., 96.), &brush);
        Some(())
    })
    .expect("compatible scroll layer");
    for (offset, edge) in [(0., 112), (16.1, 84), (32., 56)] {
        let mut pixels = vec![0; 140 * 112 * 4];
        unsafe {
            rt.BeginDraw();
            rt.Clear(None);
            layer.paint_scrolled(16., 12., offset);
            rt.EndDraw(None, None)?;
            fixture
                .bitmap
                .CopyPixels(std::ptr::null(), 560, &mut pixels)?;
        }
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 140, i / 140);
            let expected = if x < 28 {
                [255, 255, 255, 255]
            } else if y < 21 {
                [0, 255, 0, 255]
            } else if y < edge {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
            assert_eq!(pixel, &expected, "offset {offset}, pixel {x},{y}");
        }
    }
    Ok(())
}

#[test]
fn snow_stays_visible_between_pixels_at_different_dpi() -> Result<()> {
    let _apartment = apartment()?;
    let f = Fixture::new(32, 32)?;
    let target = &f.target;
    let resources = resources::Resources::new(target, Surface::App);
    let mut pixels = [0; 32 * 32 * 4];
    for scale in [1., 1.25, 1.75, 2.5] {
        unsafe { target.SetDpi(96. * scale, 96. * scale) };
        let flakes = particles::Flakes::new(&resources).expect("WIC flake bitmap");
        for (radius, halo) in [(0.47, false), (1.25, false), (2.6, true)] {
            let mut min = u32::MAX;
            let mut max = 0;
            // Slide the center through one physical pixel in both directions.
            for i in 0..5 {
                for j in 0..5 {
                    let center = crate::pt(
                        (15.5 + i as f32 * 0.25) / scale,
                        (15.5 + j as f32 * 0.25) / scale,
                    );
                    unsafe {
                        target.BeginDraw();
                        target.Clear(None);
                        flakes.draw(center, radius, 0.42, halo);
                        target.EndDraw(None, None)?;
                        f.bitmap.CopyPixels(std::ptr::null(), 32 * 4, &mut pixels)?;
                    }
                    let coverage: u32 = pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| u32::from(p[3]))
                        .sum();
                    min = min.min(coverage);
                    max = max.max(coverage);
                }
            }
            assert!(
                min > 0 && min * 100 > max * 85,
                "Coverage {min}..{max} at scale {scale}, radius {radius}"
            );
        }
    }
    Ok(())
}

#[test]
fn software_render_covers_every_report_and_widget_size() -> Result<()> {
    let _com = apartment()?;
    let mut renderer = Renderer::default();
    for (w, h, surface) in [
        (170, 170, Surface::Small),
        (356, 170, Surface::Medium),
        (356, 356, Surface::Large),
    ] {
        let fixture = Fixture::new(w, h)?;
        let draw = |r: &mut Renderer, f| fixture.draw(r, fixture.rect(), f, surface);
        let neutral = draw(&mut renderer, Frame::still(scene(-1)))?;
        assert_eq!(neutral, draw(&mut renderer, Frame::still(scene(98)))?);
        for code in (0..=99).filter(|&code| Report::from_code(code).symbol() != Symbol::Unknown) {
            let pixels = draw(&mut renderer, Frame::still(scene(code)))?;
            assert!(pixels != neutral, "code {code} showed only the fallback");
            assert!(pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        }
        let snow = scene(75);
        let frame = |time, animated| Frame::sample(snow, snow, None, time, animated);
        assert_eq!(
            draw(&mut renderer, frame(3., false))?,
            draw(&mut renderer, frame(8., false))?
        );
        assert!(draw(&mut renderer, frame(3., true))? != draw(&mut renderer, frame(8., true))?);
    }
    Ok(())
}

#[test]
fn lightning_stays_local_to_the_storm_and_obeys_motion_limits() -> Result<()> {
    let _com = apartment()?;
    let fixture = Fixture::new(520, 320)?;
    let mut renderer = Renderer::default();
    let storm = scene(97);
    // Sample the crest of the first pulse, holding every trajectory fixed.
    let peak = 3.07 + 6.0 * super::particles::random(0, 90) as f64;
    let mut frame = Frame::sample(storm, storm, None, peak, true);
    let mut draw =
        |f, q| fixture.draw_at_quality(&mut renderer, fixture.rect(), f, Surface::App, q);
    let pulse = draw(frame, Quality::High)?;
    let low = draw(frame, Quality::Low)?;
    frame.animated = false;
    let calm = draw(frame, Quality::High)?;
    assert!(low == draw(frame, Quality::Low)?);
    let brightened = pulse
        .as_chunks::<4>()
        .0
        .iter()
        .zip(calm.as_chunks::<4>().0.iter())
        .filter(|(lit, unlit)| lit[1].saturating_sub(unlit[1]) > 25)
        .count();
    let fraction = brightened as f32 / (pulse.len() / 4) as f32;
    assert!((0.005..0.25).contains(&fraction), "lit fraction {fraction}");
    Ok(())
}

#[cfg(feature = "weather-preview")]
#[test]
fn every_preview_profile_has_distinct_native_output() -> Result<()> {
    let _com = apartment()?;
    let fixture = Fixture::new(360, 210)?;
    let mut renderer = Renderer::default();
    let mut seen = std::collections::HashSet::new();
    for (slug, _, _) in preview::PROFILES {
        let p = preview::Preview::parse(&[format!("--weather={slug}")])
            .unwrap()
            .unwrap();
        let pixels = fixture.draw(&mut renderer, fixture.rect(), p.frame(1.8), Surface::App)?;
        assert!(seen.insert(pixels), "duplicate scene for {slug}");
    }
    Ok(())
}
