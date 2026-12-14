//! Keep the controls in one transparent bitmap. Extend it to the forecast's
//! measured height only when the user starts scrolling.
//! Invalidated by input, new data, time/appearance changes, DPI, size or target loss.

use super::*;
use weather_sky::Foreground;

/// The sidebar and the unified toolbar stay fixed while the forecast scrolls.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    pub left: f32,
    pub top: f32,
}

impl Layout {
    pub fn new(unified: bool, sidebar: bool) -> Self {
        let left = match (sidebar, unified) {
            (false, _) => 0.,
            (true, true) => 270.,
            (true, false) => SB_W,
        };
        Self {
            left,
            top: if unified { 52. } else { 0. },
        }
    }

    pub fn unified(self) -> bool {
        self.top > 0.
    }

    pub fn shade(self, offset: f32) {
        if let Some(shade) = ReadingShade::new(self) {
            shade.draw(offset);
        }
    }
}

/// Keep contrast anchored to the temperature. A scrolling layer reuses this
/// brush on the owning target instead of allocating gradient stops per frame.
struct ReadingShade {
    brush: ID2D1RadialGradientBrush,
    left: f32,
    right: f32,
    y: f32,
    radius: f32,
}

impl ReadingShade {
    fn new(layout: Layout) -> Option<Self> {
        let left = layout.left;
        let right = size().width;
        let (y, radius) = if layout.unified() {
            (154., 184.)
        } else {
            (123., 212.)
        };
        let width = ((right - left) * 0.54).clamp(225., 448.);
        let ink = |alpha| rgb(5, 19, 40, alpha);
        let stops = [
            (0., ink(0.41)),
            (0.36, ink(0.33)),
            (0.75, ink(0.08)),
            (1., ink(0.)),
        ];
        let center = pt((left + right) * 0.5, y);
        let brush = unsafe { radial(rt(), &stops, center, pt(0., 0.), width, radius)? };
        Some(Self {
            brush,
            left,
            right,
            y,
            radius,
        })
    }

    fn draw(&self, offset: f32) {
        let y = self.y - offset;
        if y + self.radius <= 0. {
            return;
        }
        let area = rf(self.left, y - self.radius, self.right, y + self.radius);
        unsafe {
            self.brush.SetCenter(pt((self.left + self.right) * 0.5, y));
            rt().FillRectangle(&area, &self.brush);
        }
    }
}

pub(super) struct Overlay {
    layer: Foreground,
    buttons: Vec<RectF>,
    layout: Layout,
    shade: Option<ReadingShade>,
    field: HWND,
    scrollable: bool,
}

impl Overlay {
    fn current(&self, owner: &ID2D1RenderTarget, layout: Layout) -> bool {
        self.layer.current(owner) && self.layout == layout && self.field == app2d::s().field.h
    }

    fn capture(owner: &ID2D1RenderTarget, layout: Layout, full: bool) -> Option<Self> {
        let height = if full { a().g_total } else { 0. };
        let draw = |target: ID2D1RenderTarget| {
            let brush = unsafe { target.CreateSolidColorBrush(&rgb(0, 0, 0, 1.), None).ok()? };
            // app2d drawing functions use the UI thread's current target.
            let previous = app2d::s().rt.replace(target);
            let ink = app2d::s().br.replace(brush);
            app2d::s().bar_buttons.clear();
            paint_content(layout, full);
            app2d::s().rt = previous;
            app2d::s().br = ink;
            // A resize or a new forecast may have changed the measured extent.
            // Fall back to the viewport instead of showing truncated rows.
            (!full || (a().g_total == height && height > size().height)).then_some(())
        };
        let layer = if full {
            Foreground::capture_height(owner, height, draw)
        } else {
            Foreground::capture(owner, draw)
        }?;
        Some(Self {
            layer,
            buttons: app2d::s().bar_buttons.clone(),
            layout,
            shade: if full {
                ReadingShade::new(layout)
            } else {
                None
            },
            field: app2d::s().field.h,
            scrollable: full,
        })
    }

    fn paint(&self, offset: f32) {
        app2d::s().bar_buttons.clone_from(&self.buttons);
        if !self.scrollable {
            self.layer.paint();
            return;
        }
        if let Some(shade) = &self.shade {
            shade.draw(offset);
        }
        self.layer
            .paint_scrolled(self.layout.left, self.layout.top, offset);
        if !self.layout.unified() && self.layout.left == 0. {
            icon_sidebar(pt(24., 24.), rgb(255, 255, 255, 1.));
        }
    }
}

pub(super) fn scroll(distance: f32) {
    let next = scroll_offset(a().g_scroll - distance, a().g_total, size().height);
    if next == a().g_scroll {
        return;
    }
    a().g_scroll = next;
    if !a().overlay.as_ref().is_some_and(|layer| layer.scrollable) {
        a().overlay = None;
    }
    if !a().sky.can_defer_scroll() {
        app2d::invalidate();
    }
}

pub(super) fn paint(layout: Layout, cache: bool) {
    if !cache {
        a().overlay = None;
        paint_content(layout, false);
        return;
    }
    let owner = rt().clone();
    if a()
        .overlay
        .as_ref()
        .is_none_or(|layer| !layer.current(&owner, layout))
    {
        a().overlay = None;
        let extended = a().g_scroll > 0. && a().g_total > size().height;
        a().overlay = if extended {
            Overlay::capture(&owner, layout, true)
        } else {
            None
        }
        .or_else(|| Overlay::capture(&owner, layout, false));
    }
    let app = a();
    if let Some(layer) = &app.overlay {
        layer.paint(app.g_scroll);
    } else {
        app2d::s().bar_buttons.clear();
        paint_content(layout, false);
    }
}
