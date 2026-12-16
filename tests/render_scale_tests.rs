use app_web::render_scale::{
    RenderScaleController, MAX_SCALE, MIN_SCALE, SCALE_STEP, TARGET_DT_SEC, WARMUP_FRAMES,
};

#[test]
fn holds_full_scale_at_steady_60fps_and_120fps() {
    for dt in [TARGET_DT_SEC, 1.0 / 120.0] {
        let mut ctrl = RenderScaleController::new();
        for _ in 0..300 {
            let s = ctrl.record_frame(dt);
            assert_eq!(s, MAX_SCALE);
        }
    }
}

#[test]
fn ignores_warmup_and_outlier_stalls() {
    let mut ctrl = RenderScaleController::new();
    // Heavy warmup frames should not prematurely drop resolution.
    for _ in 0..WARMUP_FRAMES {
        assert_eq!(ctrl.record_frame(0.05), MAX_SCALE);
    }
    // Single background-tab stall (> MAX_VALID_DT_SEC) is ignored completely.
    assert_eq!(ctrl.record_frame(2.5), MAX_SCALE);
    assert_eq!(ctrl.record_frame(f32::NAN), MAX_SCALE);
    assert_eq!(ctrl.record_frame(0.0), MAX_SCALE);
    assert_eq!(ctrl.record_frame(-0.01), MAX_SCALE);
    assert!((ctrl.ema_dt_sec() - TARGET_DT_SEC).abs() < 1e-5);
}

#[test]
fn scales_down_under_sustained_load_and_recovers_at_60fps() {
    let mut ctrl = RenderScaleController::new();
    for _ in 0..WARMUP_FRAMES {
        ctrl.record_frame(TARGET_DT_SEC);
    }

    // Simulate sustained 30 fps load: should step down discretely to MIN_SCALE.
    for _ in 0..200 {
        ctrl.record_frame(1.0 / 30.0);
    }
    assert_eq!(ctrl.scale(), MIN_SCALE);

    // Once load clears and 60 Hz vsync (16.67 ms) resumes, it should climb back up.
    for _ in 0..600 {
        ctrl.record_frame(TARGET_DT_SEC);
    }
    assert_eq!(ctrl.scale(), MAX_SCALE);
}

#[test]
fn discrete_steps_respect_cooldown_and_never_thrash() {
    let mut ctrl = RenderScaleController::new();
    for _ in 0..WARMUP_FRAMES {
        ctrl.record_frame(TARGET_DT_SEC);
    }

    // Drive EMA up; the first downgrade drops by a single SCALE_STEP, not all the way.
    let mut first_drop = MAX_SCALE;
    for _ in 0..60 {
        let s = ctrl.record_frame(0.035);
        if s < MAX_SCALE {
            first_drop = s;
            break;
        }
    }
    assert!((first_drop - (MAX_SCALE - SCALE_STEP)).abs() < 1e-6);

    // Immediately following slow frame within cooldown must not drop again.
    assert_eq!(ctrl.record_frame(0.035), first_drop);
}

#[test]
fn forced_low_scale_overrides_ema_and_scales_dimensions() {
    let mut ctrl = RenderScaleController::new();
    ctrl.set_forced_scale(Some(0.5));
    assert_eq!(ctrl.forced_scale(), Some(0.5));
    assert_eq!(ctrl.scale(), 0.5);
    assert_eq!(ctrl.scaled_dimensions(1280, 720), (640, 360));
    // Even healthy frames keep the forced scale until cleared.
    for _ in 0..100 {
        assert_eq!(ctrl.record_frame(TARGET_DT_SEC), 0.5);
    }

    // Out-of-range forced scales clamp cleanly; tiny canvas clamps to at least 1x1.
    ctrl.set_forced_scale(Some(0.1));
    assert_eq!(ctrl.scale(), MIN_SCALE);
    assert_eq!(ctrl.scaled_dimensions(1, 1), (1, 1));

    ctrl.set_forced_scale(None);
    assert_eq!(ctrl.forced_scale(), None);
    assert_eq!(ctrl.scale(), MAX_SCALE);
    assert_eq!(ctrl.scaled_dimensions(1280, 720), (1280, 720));
}
