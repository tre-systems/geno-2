//! Host-testable GPU pass timestamp decoding for optional pass profiling.
//!
//! Each profiled frame writes begin/end timestamps for the five render passes
//! (`scene_pass`, `bright_pass`, `blur_h`, `blur_v`, `composite`) into a 10-slot
//! `wgpu::QuerySet`.

/// Number of render passes timed per frame.
pub const PROFILED_PASS_COUNT: usize = 5;
/// Total timestamp query slots (begin + end per pass).
pub const TIMESTAMP_QUERY_COUNT: u32 = (PROFILED_PASS_COUNT * 2) as u32;
/// Byte size of the resolved `u64` timestamp buffer (`10 * 8 = 80` bytes).
pub const TIMESTAMP_BUFFER_BYTES: u64 = (TIMESTAMP_QUERY_COUNT as u64) * 8;

/// Measured GPU durations (milliseconds) for each render pass in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PassTimingsMs {
    pub scene: f32,
    pub bright: f32,
    pub blur_h: f32,
    pub blur_v: f32,
    pub composite: f32,
    pub total: f32,
}

/// Convert 10 raw `u64` timestamp query ticks and `timestamp_period_ns`
/// (nanoseconds per tick from `Queue::get_timestamp_period`) into milliseconds.
///
/// Reversed or invalid tick pairs saturate to `0.0` so noisy/quantized driver
/// timestamps never produce negative or non-finite durations.
pub fn decode_pass_timings(ticks: &[u64; 10], timestamp_period_ns: f32) -> PassTimingsMs {
    let period_ms = if timestamp_period_ns.is_finite() && timestamp_period_ns > 0.0 {
        timestamp_period_ns as f64 / 1_000_000.0
    } else {
        0.0
    };
    let span =
        |start: u64, end: u64| -> f32 { (end.saturating_sub(start) as f64 * period_ms) as f32 };
    let scene = span(ticks[0], ticks[1]);
    let bright = span(ticks[2], ticks[3]);
    let blur_h = span(ticks[4], ticks[5]);
    let blur_v = span(ticks[6], ticks[7]);
    let composite = span(ticks[8], ticks[9]);
    let total = scene + bright + blur_h + blur_v + composite;
    PassTimingsMs {
        scene,
        bright,
        blur_h,
        blur_v,
        composite,
        total,
    }
}
