//! EMA frame-time → render-scale controller for adaptive HDR resolution.
//!
//! Scales the offscreen HDR scene target (and its half-res bloom buffers) down
//! when smoothed frame times exceed the 60 fps budget, while the composite pass
//! bilinearly upscales back to the full swapchain resolution.

/// Target frame duration at 60 fps.
pub const TARGET_DT_SEC: f32 = 1.0 / 60.0;
/// Lowest adaptive HDR render scale (0.5x per axis = 0.25x fragment load).
pub const MIN_SCALE: f32 = 0.50;
/// Full native backing resolution scale.
pub const MAX_SCALE: f32 = 1.00;
/// Discrete scale step between resolution rungs (1.0, 0.875, 0.75, 0.625, 0.5).
pub const SCALE_STEP: f32 = 0.125;
/// Exponential moving average smoothing factor per valid frame.
pub const EMA_ALPHA: f32 = 0.10;
/// Minimum clamped frame delta used in EMA updates.
pub const MIN_VALID_DT_SEC: f32 = 0.001;
/// Frame deltas larger than this are treated as tab stalls / pauses and ignored.
pub const MAX_VALID_DT_SEC: f32 = 0.25;
/// Smoothed frame time above which resolution steps down (~48.8 fps).
pub const DOWNGRADE_DT_SEC: f32 = 0.0205;
/// Smoothed frame time below which resolution recovers (~57.1 fps, compatible
/// with 60 Hz `Fifo` vsync cadence at 16.67 ms).
pub const UPGRADE_DT_SEC: f32 = 0.0175;
/// Initial frames ignored while GPU pipelines warm up.
pub const WARMUP_FRAMES: u32 = 15;
/// Minimum elapsed render time between scale-down steps.
pub const DOWNGRADE_COOLDOWN_SEC: f32 = 0.60;
/// Minimum elapsed render time between scale-up recovery steps.
pub const UPGRADE_COOLDOWN_SEC: f32 = 2.00;

/// Adaptive EMA frame-time controller for the offscreen HDR render scale.
#[derive(Clone, Copy, Debug)]
pub struct RenderScaleController {
    ema_dt_sec: f32,
    scale: f32,
    forced_scale: Option<f32>,
    warmup_remaining: u32,
    cooldown_sec: f32,
}

impl Default for RenderScaleController {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderScaleController {
    pub fn new() -> Self {
        Self {
            ema_dt_sec: TARGET_DT_SEC,
            scale: MAX_SCALE,
            forced_scale: None,
            warmup_remaining: WARMUP_FRAMES,
            cooldown_sec: 0.0,
        }
    }

    /// Force a fixed render scale in `[MIN_SCALE, MAX_SCALE]`, or pass `None`
    /// to return control to the adaptive EMA loop.
    pub fn set_forced_scale(&mut self, forced: Option<f32>) {
        self.forced_scale = forced.and_then(|s| {
            if s.is_finite() {
                Some(s.clamp(MIN_SCALE, MAX_SCALE))
            } else {
                None
            }
        });
    }

    pub fn forced_scale(&self) -> Option<f32> {
        self.forced_scale
    }

    /// Effective render scale (honors forced override when set).
    pub fn scale(&self) -> f32 {
        self.forced_scale.unwrap_or(self.scale)
    }

    /// Current exponential moving average of frame delta in seconds.
    pub fn ema_dt_sec(&self) -> f32 {
        self.ema_dt_sec
    }

    /// Scaled offscreen HDR dimensions for a swapchain of `(width, height)`,
    /// clamped to `[1, width]` × `[1, height]`.
    pub fn scaled_dimensions(&self, width: u32, height: u32) -> (u32, u32) {
        let s = self.scale();
        let w = width.max(1);
        let h = height.max(1);
        let sw = ((w as f32 * s).round() as u32).clamp(1, w);
        let sh = ((h as f32 * s).round() as u32).clamp(1, h);
        (sw, sh)
    }

    /// Record one frame's delta time (`dt_sec`) and return the effective scale.
    pub fn record_frame(&mut self, dt_sec: f32) -> f32 {
        if let Some(forced) = self.forced_scale {
            return forced;
        }
        if !dt_sec.is_finite() || dt_sec <= 0.0 || dt_sec > MAX_VALID_DT_SEC {
            return self.scale;
        }
        let dt = dt_sec.clamp(MIN_VALID_DT_SEC, MAX_VALID_DT_SEC);
        if self.warmup_remaining > 0 {
            self.warmup_remaining -= 1;
            return self.scale;
        }
        self.ema_dt_sec += EMA_ALPHA * (dt - self.ema_dt_sec);
        self.cooldown_sec += dt;

        if self.ema_dt_sec > DOWNGRADE_DT_SEC
            && self.cooldown_sec >= DOWNGRADE_COOLDOWN_SEC
            && self.scale > MIN_SCALE
        {
            self.scale = (self.scale - SCALE_STEP).clamp(MIN_SCALE, MAX_SCALE);
            self.cooldown_sec = 0.0;
        } else if self.ema_dt_sec < UPGRADE_DT_SEC
            && self.cooldown_sec >= UPGRADE_COOLDOWN_SEC
            && self.scale < MAX_SCALE
        {
            self.scale = (self.scale + SCALE_STEP).clamp(MIN_SCALE, MAX_SCALE);
            self.cooldown_sec = 0.0;
        }
        self.scale
    }
}
