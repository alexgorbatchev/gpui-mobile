//! NativeActivity motion samples available during synchronous touch dispatch.

use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use android_activity::input::{MotionEvent, Pointer};

/// One sample in physical window pixels and Android's monotonic input time.
#[derive(Clone, Copy, Debug)]
pub struct TouchSample {
    pub position: [f32; 2],
    pub time: Instant,
}

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static SAMPLES: RefCell<Vec<TouchSample>> = const { RefCell::new(Vec::new()) };
}

/// Enables motion samples on the NativeActivity thread that calls this function.
pub fn enable() {
    ENABLED.set(true);
}

/// Reads the current NativeActivity touch's samples, oldest first.
/// The last sample is the one GPUI dispatches. Other input paths have no samples.
pub fn read<R>(read: impl FnOnce(&[TouchSample]) -> R) -> R {
    SAMPLES.with_borrow(|samples| read(samples))
}

fn monotonic() -> Option<(Instant, Duration)> {
    let mut raw = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes a timespec to the provided live pointer.
    let result = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut raw) };
    let now = Instant::now();
    (result == 0).then_some((now, Duration::new(raw.tv_sec as u64, raw.tv_nsec as u32)))
}

pub(super) fn dispatch(event: &MotionEvent<'_>, pointer: &Pointer<'_>, deliver: impl FnOnce()) {
    if !ENABLED.get() {
        return deliver();
    }
    let Some((now, uptime)) = monotonic() else {
        return deliver();
    };

    let sample = |x, y, time: i64| {
        // Android's Java MotionEvent reader reports whole uptime milliseconds.
        let event_uptime = Duration::from_millis(time.max(0) as u64 / 1_000_000);
        let ago = uptime.saturating_sub(event_uptime);
        TouchSample {
            position: [x, y],
            time: now.checked_sub(ago).unwrap_or(now),
        }
    };
    SAMPLES.with_borrow_mut(|samples| {
        samples.clear();
        samples.extend(
            pointer
                .history()
                .map(|point| sample(point.x(), point.y(), point.event_time())),
        );
        samples.push(sample(pointer.x(), pointer.y(), event.event_time()));
    });
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            SAMPLES.with_borrow_mut(Vec::clear);
        }
    }
    let _end = End;
    deliver();
}
