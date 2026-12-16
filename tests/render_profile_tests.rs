use app_web::render_profile::{decode_pass_timings, TIMESTAMP_BUFFER_BYTES, TIMESTAMP_QUERY_COUNT};

#[test]
fn timestamp_constants_match_five_render_passes() {
    assert_eq!(TIMESTAMP_QUERY_COUNT, 10);
    assert_eq!(TIMESTAMP_BUFFER_BYTES, 80);
}

#[test]
fn decodes_ticks_into_per_pass_milliseconds() {
    // 1 tick = 1 nanosecond -> 1_000_000 ticks = 1.0 ms.
    let ticks = [
        1_000_000, 3_500_000, // scene: 2.5 ms
        3_500_000, 4_000_000, // bright: 0.5 ms
        4_000_000, 4_250_000, // blur_h: 0.25 ms
        4_250_000, 4_500_000, // blur_v: 0.25 ms
        4_500_000, 5_500_000, // composite: 1.0 ms
    ];
    let ms = decode_pass_timings(&ticks, 1.0);
    assert!((ms.scene - 2.5).abs() < 1e-5);
    assert!((ms.bright - 0.5).abs() < 1e-5);
    assert!((ms.blur_h - 0.25).abs() < 1e-5);
    assert!((ms.blur_v - 0.25).abs() < 1e-5);
    assert!((ms.composite - 1.0).abs() < 1e-5);
    assert!((ms.total - 4.5).abs() < 1e-5);
}

#[test]
fn scales_by_timestamp_period_and_saturates_reversed_ticks() {
    // 1 tick = 40 ns -> 25_000 ticks = 1.0 ms.
    let ticks = [
        100_000, 75_000, // reversed -> 0.0 ms
        100_000, 125_000, // 1.0 ms
        0, 0, // 0.0 ms
        10, 5, // reversed -> 0.0 ms
        200_000, 250_000, // 2.0 ms
    ];
    let ms = decode_pass_timings(&ticks, 40.0);
    assert_eq!(ms.scene, 0.0);
    assert!((ms.bright - 1.0).abs() < 1e-5);
    assert_eq!(ms.blur_h, 0.0);
    assert_eq!(ms.blur_v, 0.0);
    assert!((ms.composite - 2.0).abs() < 1e-5);
    assert!((ms.total - 3.0).abs() < 1e-5);

    let invalid = decode_pass_timings(&ticks, f32::NAN);
    assert_eq!(invalid.total, 0.0);
}
