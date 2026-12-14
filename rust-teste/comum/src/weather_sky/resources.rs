//! Target-bound textures. Never retain a swap chain or a second render target on resize.

use super::{scene::smooth, Surface};
use crate::col;
use std::cell::{OnceCell, RefCell};
use windows::core::Interface;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

pub(super) struct Masks {
    pub cloud: ID2D1Bitmap,
    pub light: ID2D1Bitmap,
    pub vapor: ID2D1Bitmap,
}

pub(super) struct Atmosphere {
    pub shelf: ID2D1Bitmap,
    pub scud: ID2D1Bitmap,
    pub rays: ID2D1Bitmap,
}

pub(super) struct Detail {
    pub cirrus: ID2D1Bitmap,
    pub curtain: ID2D1Bitmap,
    pub rime: ID2D1Bitmap,
}

struct Moon {
    phase: (i16, i16),
    image: Option<ID2D1Bitmap>,
}

pub(super) struct Resources {
    pub target: ID2D1RenderTarget,
    pub small: bool,
    pub brush: Option<ID2D1SolidColorBrush>,
    flakes: OnceCell<Option<ID2D1Bitmap>>,
    masks: OnceCell<Option<Masks>>,
    air: OnceCell<Option<Atmosphere>>,
    detail: OnceCell<Option<Detail>>,
    photos: [OnceCell<Option<ID2D1Bitmap>>; 3],
    moon: RefCell<Option<Moon>>,
}

pub(super) enum Photo {
    Overcast,
    Rain,
    Snow,
}

impl Resources {
    pub fn new(target: &ID2D1RenderTarget, surface: Surface) -> Self {
        Self {
            target: target.clone(),
            small: surface != Surface::App,
            brush: unsafe {
                target
                    .CreateSolidColorBrush(&col(0., 0., 0., 1.), None)
                    .ok()
            },
            flakes: OnceCell::new(),
            masks: OnceCell::new(),
            air: OnceCell::new(),
            detail: OnceCell::new(),
            photos: Default::default(),
            moon: RefCell::new(None),
        }
    }

    pub fn photo(&self, which: Photo) -> Option<&ID2D1Bitmap> {
        let bytes: &[u8] = match which {
            Photo::Overcast => include_bytes!("../../assets/sky/overcast.jpg"),
            Photo::Rain => include_bytes!("../../assets/sky/rain.jpg"),
            Photo::Snow => include_bytes!("../../assets/sky/snow.jpg"),
        };
        self.photos[which as usize]
            .get_or_init(|| {
                let (size, pixels) = decode(bytes, if self.small { 384 } else { 1280 })?;
                bitmap(&self.target, size, &pixels, false)
            })
            .as_ref()
    }

    fn channels(&self, bytes: &[u8], width: u32) -> Option<[ID2D1Bitmap; 3]> {
        let (size, pixels) = decode(bytes, if self.small { width / 3 } else { width })?;
        let channel = |n: usize| {
            let a: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|p| p[n]).collect();
            bitmap(&self.target, size, &a, true)
        };
        Some([channel(0)?, channel(1)?, channel(2)?])
    }

    // Three 32 px footprints share one 12 KiB bitmap. Distant flakes need a
    // wider edge filter to stay visible between pixels. The last tile also
    // includes the soft rings around out-of-focus foreground flakes.
    pub fn flakes(&self) -> Option<&ID2D1Bitmap> {
        self.flakes
            .get_or_init(|| {
                let mut pixels = Vec::with_capacity(96 * 32 * 4);
                for y in 0..32 {
                    for x in 0..96 {
                        let dx = ((x % 32) as f32 - 15.5) / 8.;
                        let dy = (y as f32 - 15.5) / 8.;
                        let d = (dx * dx + dy * dy).sqrt();
                        let edge = [0.81, 0.40, 0.30][x / 32];
                        let core = 1. - smooth(1. - edge, 1. + edge, d);
                        let glow = if x >= 64 {
                            0.21 * (1. - smooth(1.1, 1.5, d)) + 0.11 * (1. - smooth(1.6, 2., d))
                        } else {
                            0.
                        };
                        let a = core + (1. - core) * glow;
                        pixels.extend_from_slice(&[
                            (255. * a).round() as u8,
                            (250. * a).round() as u8,
                            (243. * a).round() as u8,
                            (255. * a).round() as u8,
                        ]);
                    }
                }
                bitmap(
                    &self.target,
                    D2D_SIZE_U {
                        width: 96,
                        height: 32,
                    },
                    &pixels,
                    false,
                )
            })
            .as_ref()
    }

    pub fn masks(&self) -> Option<&Masks> {
        self.masks
            .get_or_init(|| {
                let [cloud, light, vapor] =
                    self.channels(include_bytes!("../../assets/sky/clouds.png"), 1536)?;
                Some(Masks {
                    cloud,
                    light,
                    vapor,
                })
            })
            .as_ref()
    }

    pub fn atmosphere(&self) -> Option<&Atmosphere> {
        self.air
            .get_or_init(|| {
                let [shelf, scud, rays] =
                    self.channels(include_bytes!("../../assets/sky/atmosphere.png"), 1024)?;
                Some(Atmosphere { shelf, scud, rays })
            })
            .as_ref()
    }

    pub fn detail(&self) -> Option<&Detail> {
        self.detail
            .get_or_init(|| {
                let [cirrus, curtain, rime] =
                    self.channels(include_bytes!("../../assets/sky/detail.png"), 896)?;
                Some(Detail {
                    cirrus,
                    curtain,
                    rime,
                })
            })
            .as_ref()
    }

    pub fn moon(&self, side: f32, front: f32) -> Option<ID2D1Bitmap> {
        let key = ((side * 128.).round() as i16, (front * 128.).round() as i16);
        let mut slot = self.moon.borrow_mut();
        if slot.as_ref().is_none_or(|m| m.phase != key) {
            let pixels = moon_pixels(side, front);
            let image = bitmap(
                &self.target,
                D2D_SIZE_U {
                    width: 96,
                    height: 96,
                },
                &pixels,
                false,
            );
            *slot = Some(Moon { phase: key, image });
        }
        slot.as_ref()?.image.clone()
    }
}

fn decode(bytes: &[u8], max_width: u32) -> Option<(D2D_SIZE_U, Vec<u8>)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = SHCreateMemStream(Some(bytes))?;
        let reader = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let mut source: IWICBitmapSource = reader.GetFrame(0).ok()?.cast().ok()?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        if w > max_width {
            h = (h * max_width / w).max(1);
            w = max_width;
            let scaled = factory.CreateBitmapScaler().ok()?;
            scaled
                .Initialize(&source, w, h, WICBitmapInterpolationModeLinear)
                .ok()?;
            source = scaled.cast().ok()?;
        }
        let format = factory.CreateFormatConverter().ok()?;
        format
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        format
            .CopyPixels(std::ptr::null(), w * 4, &mut pixels)
            .ok()?;
        Some((
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            pixels,
        ))
    }
}

fn bitmap(
    rt: &ID2D1RenderTarget,
    size: D2D_SIZE_U,
    pixels: &[u8],
    alpha: bool,
) -> Option<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: if alpha {
                DXGI_FORMAT_A8_UNORM
            } else {
                DXGI_FORMAT_B8G8R8A8_UNORM
            },
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.,
        dpiY: 96.,
    };
    let pitch = size.width * if alpha { 1 } else { 4 };
    if pixels.len() != (pitch * size.height) as usize {
        return None;
    }
    unsafe {
        rt.CreateBitmap(size, Some(pixels.as_ptr().cast()), pitch, &props)
            .ok()
    }
}

// Orthographic sphere lit by the current Sun direction. Subtle albedo variation
// keeps a full moon from looking like another UI button.
fn moon_pixels(side: f32, front: f32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(96 * 96 * 4);
    for j in 0..96 {
        for i in 0..96 {
            let (x, y) = ((i as f32 - 47.5) / 46.5, (j as f32 - 47.5) / 46.5);
            let d = x * x + y * y;
            let z = (1. - d).max(0.).sqrt();
            let lit = side * x + front * z;
            let alpha = (1. - smooth(0.965, 1.015, d)) * (0.11 + 0.89 * smooth(-0.015, 0.045, lit));
            let maria = ((13. * x + (y * 11.).sin()).cos()
                + (y * 14. + x * 7.).sin()
                + (20. * x + 29. * y).cos())
                * 0.025;
            let value = alpha * (0.78 + 0.21 * z.sqrt() + maria).min(1.);
            pixels.extend_from_slice(&[
                (value * 255.) as u8,
                (value * 249.) as u8,
                (value * 245.) as u8,
                (alpha * 255.) as u8,
            ]);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lunar_mask_is_premultiplied_and_changes_phase() {
        let full = moon_pixels(0., 1.);
        let new = moon_pixels(0., -1.);
        assert!(full
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().all(|&v| v <= p[3])));
        assert!(full[4 * 4656 + 3] > 220 && new[4 * 4656 + 3] < 40);
        assert_eq!(full[3], 0);
    }
    #[test]
    fn invalid_image_is_recoverable() {
        assert!(decode(&[0xde, 0xad], 512).is_none());
    }
}
