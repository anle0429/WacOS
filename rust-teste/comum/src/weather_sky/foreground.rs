//! Keep static text and hit testing out of the animation path. This is a transparent
//! bitmap owned by one renderer. Contents and invalidation belong to the calling UI.

use windows::core::Interface;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub struct Foreground {
    owner: ID2D1RenderTarget,
    image: ID2D1Bitmap,
    size: D2D_SIZE_U,
    dpi: (f32, f32),
}

fn dpi(target: &ID2D1RenderTarget) -> (f32, f32) {
    let (mut x, mut y) = (0., 0.);
    unsafe {
        target.GetDpi(&mut x, &mut y);
    }
    (x, y)
}

impl Foreground {
    pub fn current(&self, target: &ID2D1RenderTarget) -> bool {
        self.owner == *target
            && self.size == unsafe { target.GetPixelSize() }
            && self.dpi == dpi(target)
    }

    /// Return None to let the caller draw normally when a layer cannot be allocated.
    pub fn capture(
        owner: &ID2D1RenderTarget,
        draw: impl FnOnce(ID2D1RenderTarget) -> Option<()>,
    ) -> Option<Self> {
        Self::capture_height(owner, 0., draw)
    }

    /// Optionally retain the part of a scrollable forecast below the fold.
    /// The viewport size still identifies the owner and invalidates on resize.
    pub fn capture_height(
        owner: &ID2D1RenderTarget,
        height: f32,
        draw: impl FnOnce(ID2D1RenderTarget) -> Option<()>,
    ) -> Option<Self> {
        let size = unsafe { owner.GetPixelSize() };
        let dpi = dpi(owner);
        let rows = (height * dpi.1 / 96.).ceil() as u32;
        let extent = D2D_SIZE_U {
            width: size.width,
            height: size.height.max(rows),
        };
        // Bound the extra storage on very large, high-DPI or multi-screen windows.
        if size.width == 0
            || size.height == 0
            || extent.width.saturating_mul(extent.height) > 8_400_000
        {
            return None;
        }
        let format = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        unsafe {
            let layer = owner
                .CreateCompatibleRenderTarget(
                    None,
                    Some(&extent),
                    Some(&format),
                    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
                )
                .ok()?;
            let target = layer.cast().ok()?;
            layer.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            layer.BeginDraw();
            layer.Clear(None);
            let result = draw(target);
            layer.EndDraw(None, None).ok()?;
            result?;
            Some(Self {
                owner: owner.clone(),
                image: layer.GetBitmap().ok()?,
                size,
                dpi,
            })
        }
    }

    /// Keep the sidebar and toolbar fixed. Round the source offset once in
    /// device pixels so text stays sharp at fractional display scales.
    pub fn paint_scrolled(&self, left: f32, top: f32, offset: f32) {
        let (sx, sy) = (self.dpi.0 / 96., self.dpi.1 / 96.);
        let (w, h) = (self.size.width as f32 / sx, self.size.height as f32 / sy);
        let x = (left * sx).round() / sx;
        let y = (top * sy).round() / sy;
        let dy = (offset * sy).round() / sy;
        let paint = |left, top, right, bottom, delta: f32| {
            let dst = D2D_RECT_F {
                left,
                top,
                right,
                bottom,
            };
            let src = D2D_RECT_F {
                top: top + delta,
                bottom: bottom + delta,
                ..dst
            };
            unsafe {
                self.owner.DrawBitmap(
                    &self.image,
                    Some(&dst),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    Some(&src),
                );
            }
        };
        if x > 0. {
            paint(0., 0., x, h, 0.);
        }
        if y > 0. {
            paint(x, 0., w, y, 0.);
        }
        paint(x, y, w, h, dy);
    }

    pub fn paint(&self) {
        unsafe {
            self.owner.DrawBitmap(
                &self.image,
                None,
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
        }
    }
}
