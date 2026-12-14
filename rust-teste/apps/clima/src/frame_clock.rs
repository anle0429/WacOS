//! WM_TIMER can round a 16 ms request to nearly two scheduler ticks. Use
//! monotonic deadlines without changing the system timer resolution. Keep
//! at most one notification pending and park whenever the sky is not visible.

use comum::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use comum::windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The app window owns the clock. The worker never touches a render target.
/// The owner processes the frame message and acknowledges it on its UI thread.
#[derive(Default)]
pub(super) struct FrameClock {
    worker: Option<Worker>,
    timer: Option<(HWND, usize)>,
    interval: u32,
}

impl FrameClock {
    /// Requested interval in nanoseconds, or zero while suspended.
    pub fn interval(&self) -> u32 {
        self.interval
    }

    pub fn set(&mut self, window: HWND, message: u32, timer_id: usize, nanos: u32) {
        if self.interval == nanos {
            return;
        }
        self.cancel_timer();
        // Let Windows coalesce the slow power-saving ticks. This also bounds
        // the longest possible wait for a sleeping worker during teardown.
        let precise = nanos > 0 && nanos < 100_000_000;
        if precise && self.worker.is_none() {
            self.worker = Worker::start(window, message);
        }
        if let Some(worker) = &self.worker {
            worker.set(if precise { nanos } else { 0 });
        }
        self.interval = nanos;
        if nanos != 0 && (!precise || self.worker.is_none()) {
            let id = unsafe { SetTimer(window, timer_id, nanos.div_ceil(1_000_000), None) };
            if id == 0 {
                self.interval = 0;
            } else {
                self.timer = Some((window, timer_id));
            }
        }
    }

    pub fn ack(&self) {
        if let Some(worker) = &self.worker {
            worker.ack();
        }
    }

    fn cancel_timer(&mut self) {
        if let Some((window, id)) = self.timer.take() {
            let _ = unsafe { KillTimer(window, id) };
        }
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.cancel_timer();
    }
}

const STOP: u32 = u32::MAX;

#[derive(Default)]
struct State {
    interval: AtomicU32,
    pending: AtomicBool,
}

// DWM can report the most recent blank or the next predicted one. Place a
// draw one third into the refresh, leaving the rest of the period for the
// application and compositor. Keep the worker on its regular clock if DWM
// describes another output, a slower animation policy or no usable display.
fn phase_delay(
    period: Duration,
    hz: i64,
    refresh: u64,
    blank: u64,
    counter: i64,
) -> Option<Duration> {
    if hz <= 0 || counter < 0 || blank == 0 || period.is_zero() {
        return None;
    }
    let seconds = period.as_secs_f64();
    let reported = refresh as f64 / hz as f64;
    if (reported - seconds).abs() > seconds / 512. {
        return None;
    }
    let delta = (counter as i128 - blank as i128) as f64 / hz as f64;
    if delta.abs() > 3. * seconds {
        return None;
    }
    let until = (seconds / 3. - delta).rem_euclid(seconds);
    Some(Duration::from_secs_f64(until))
}

fn display_slot(period: Duration) -> Option<Instant> {
    use comum::windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use comum::windows::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };
    let mut timing = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    let (mut frequency, mut ticks) = (0, 0);
    let now = unsafe {
        DwmGetCompositionTimingInfo(HWND::default(), &mut timing).ok()?;
        QueryPerformanceFrequency(&mut frequency).ok()?;
        QueryPerformanceCounter(&mut ticks).ok()?;
        Instant::now()
    };
    let delay = phase_delay(
        period,
        frequency,
        timing.qpcRefreshPeriod,
        timing.qpcVBlank,
        ticks,
    )?;
    Some(now + delay)
}

// Correct slow drift against the display, never issuing a burst to catch up.
fn align_deadline(due: Instant, slot: Instant, period: Duration) -> Instant {
    if slot + period / 2 < due {
        slot + period
    } else if slot > due + period / 2 {
        slot - period
    } else {
        slot
    }
}

struct Worker {
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(window: HWND, message: u32) -> Option<Self> {
        let state = Arc::new(State::default());
        let shared = state.clone();
        let hwnd = window.0 as usize;
        let worker = thread::Builder::new()
            .name("Weather cadence".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let mut due = Instant::now();
                let mut reference: Option<(u32, Instant)> = None;
                loop {
                    let nanos = shared.interval.load(Ordering::Acquire);
                    if nanos == STOP {
                        break;
                    }
                    if nanos == 0 {
                        thread::park();
                        reference = None;
                        due = Instant::now();
                        continue;
                    }
                    let period = Duration::from_nanos(nanos.into());
                    due += period;
                    // Sample once per second, on resume and on a rate change.
                    // Between samples the worker uses its monotonic clock.
                    if reference.is_none_or(|(rate, sampled)| {
                        rate != nanos || sampled.elapsed() >= Duration::from_secs(1)
                    }) {
                        if let Some(slot) = display_slot(period) {
                            due = align_deadline(due, slot, period);
                        }
                        reference = Some((nanos, Instant::now()));
                    }
                    thread::sleep(due.saturating_duration_since(Instant::now()));
                    let now = Instant::now();
                    if now.saturating_duration_since(due) > period / 2 {
                        due = now;
                        reference = None;
                    }
                    if shared.interval.load(Ordering::Acquire) != nanos
                        || shared.pending.swap(true, Ordering::AcqRel)
                    {
                        continue;
                    }
                    if unsafe {
                        PostMessageW(HWND(hwnd as *mut _), message, WPARAM(0), LPARAM(0)).is_err()
                    } {
                        shared.pending.store(false, Ordering::Release);
                    }
                }
            })
            .ok()?;
        Some(Self {
            state,
            thread: Some(worker),
        })
    }

    fn set(&self, nanos: u32) {
        if self.state.interval.swap(nanos, Ordering::AcqRel) == 0 && nanos > 0 {
            if let Some(thread) = &self.thread {
                thread.thread().unpark();
            }
        }
    }

    fn ack(&self) {
        self.state.pending.store(false, Ordering::Release);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.state.interval.store(STOP, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_and_predicted_refreshes_produce_the_same_schedule() {
        for hz in [60, 90, 120, 144, 165, 240, 360] {
            let ticks = 10_000_000 / hz;
            let period = Duration::from_nanos(ticks * 100);
            let blank = 31 * ticks;
            for offset in [0, ticks / 4, ticks / 2, ticks - 1] {
                let at = (blank + offset) as i64;
                let a = phase_delay(period, 10_000_000, ticks, blank, at).unwrap();
                let b = phase_delay(period, 10_000_000, ticks, blank + ticks, at).unwrap();
                assert!(a.abs_diff(b) <= Duration::from_nanos(1));
                assert!(a <= period);
                let goal = period / 3
                    + if offset * 3 > ticks {
                        period
                    } else {
                        Duration::ZERO
                    };
                assert!(
                    (Duration::from_nanos(100 * offset) + a).abs_diff(goal)
                        <= Duration::from_nanos(1)
                );
            }
        }
    }

    #[test]
    fn phase_alignment_selects_the_nearest_refresh_without_catch_up() {
        let t = Instant::now();
        let p = Duration::from_millis(10);
        let expected = t + p;
        for drift in 0..10 {
            let slot = t + Duration::from_millis(drift);
            let adjusted = align_deadline(expected, slot, p);
            assert!(adjusted >= expected - p / 2 && adjusted <= expected + p / 2);
            assert!(adjusted == slot || adjusted == slot + p);
        }
    }

    #[test]
    fn unusable_display_samples_keep_the_application_deadline() {
        let period = Duration::from_nanos(6_945_500);
        assert!(phase_delay(period, 10_000_000, 69_454, 1_000_000, 1_020_000).is_some());
        for (hz, refresh, blank, now) in [
            (0, 69_455, 1, 10),
            (10_000_000, 0, 1, 10),
            (10_000_000, 69_455, 0, 10),
            (10_000_000, 69_455, 50, -1),
            (10_000_000, 69_455, 1, 9_999_999),
            (10_000_000, 69_455, u64::MAX, 10),
            (10_000_000, 166_667, 1, 10),
        ] {
            assert!(phase_delay(period, hz, refresh, blank, now).is_none());
        }
    }
}
