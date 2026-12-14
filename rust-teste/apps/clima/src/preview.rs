//! Feature-gated local rendering fixtures. No provider access or saved city edits.

use super::*;
pub(super) use weather_sky::preview::active;

pub(super) fn load(p: &weather_sky::preview::Preview) {
    a().places = vec![Place {
        name: "Harbor Bay".into(),
        wx: p.forecast.clone(),
        ..Place::default()
    }];
    a().meu_local = false;
    a().side = !p.sky_only;
    a().g_scroll = p.scroll;
}

#[derive(Default)]
pub(super) struct Clock {
    start: Option<Instant>,
    last: Option<Instant>,
    count: usize,
    timings: Vec<f64>,
    intervals: Vec<f64>,
    sample: f64,
}

impl Clock {
    pub fn elapsed(&mut self) -> f64 {
        if modo_foto() {
            self.sample
        } else {
            self.start
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs_f64()
        }
    }

    // Measure full HWND paints, including EndDraw. A separate interval series
    // makes it possible to distinguish render cost from message-loop pacing.
    pub fn record(&mut self, start: Instant) {
        let Some(p) = active() else { return };
        if modo_foto() || p.measure == 0 || self.timings.len() >= p.measure {
            return;
        }
        let last = self.last.replace(start);
        self.count += 1;
        if self.count <= 10 {
            return;
        }
        self.timings.push(start.elapsed().as_secs_f64() * 1000.);
        if let Some(previous) = last {
            self.intervals
                .push(start.saturating_duration_since(previous).as_secs_f64() * 1000.);
        }
        if self.timings.len() == p.measure {
            if let Some(out) = arg_valor("--timings") {
                p.metrics(&out, &mut self.timings);
                p.metrics(&format!("{out}.interval"), &mut self.intervals);
            }
            unsafe {
                let _ = PostMessageW(wnd(), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub(super) fn measure_photo() {
    let (Some(p), Some(path)) = (active(), foto_path()) else {
        return;
    };
    if p.measure == 0 {
        return;
    }
    let mut samples = Vec::with_capacity(p.measure);
    for i in 0..p.measure + 10 {
        a().sky.preview.sample = i as f64 / 60.;
        let t = Instant::now();
        paint();
        if i >= 10 {
            samples.push(t.elapsed().as_secs_f64() * 1000.);
        }
    }
    a().sky.preview.sample = 0.;
    p.metrics(&path, &mut samples);
}
