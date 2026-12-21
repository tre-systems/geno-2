use crate::control::{ControlHandles, PerfMacros, RenderSnapshot};
use crate::core::MusicEngine;
use crate::{audio, dom, events, frame, input, render};
use glam::Vec3;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys as web;
use web_time::Instant;

fn show_audio_error(document: &web::Document, reason: &str) {
    if let Some(el) = document.get_element_by_id("audio-error") {
        let existing_style = el.get_attribute("style").unwrap_or_default();
        let updated_style = format!("{existing_style};display:block;");
        _ = el.set_attribute("style", &updated_style);
        el.set_text_content(Some(&format!(
            "Audio initialization failed ({reason}). If permissions were denied or you are in a headless environment, audio will not play."
        )));
    }
}

fn wire_canvas_resize(canvas: &web::HtmlCanvasElement) {
    dom::sync_canvas_backing_size(canvas);
    let canvas_resize = canvas.clone();
    let resize_closure = Closure::wrap(Box::new(move || {
        dom::sync_canvas_backing_size(&canvas_resize);
    }) as Box<dyn FnMut()>);
    if let Some(window) = web::window() {
        _ = window
            .add_event_listener_with_callback("resize", resize_closure.as_ref().unchecked_ref());
    }
    resize_closure.forget();
}

struct InitParts {
    audio_ctx: web::AudioContext,
    listener_for_tick: web::AudioListener,
    engine: Rc<RefCell<MusicEngine>>,
    paused: Rc<RefCell<bool>>,
}

async fn build_audio_and_engine(_document: web::Document) -> anyhow::Result<InitParts> {
    let audio_ctx = web::AudioContext::new().map_err(|e| anyhow::anyhow!("{:?}", e))?;
    _ = audio_ctx.resume();
    let listener = audio_ctx.listener();
    listener.set_position(0.0, 0.0, 1.5);

    let engine = Rc::new(RefCell::new(MusicEngine::new(
        crate::instrument::default_voice_configs(),
        crate::instrument::default_engine_params(),
        crate::instrument::DEFAULT_SEED,
    )));
    {
        let e = engine.borrow();
        log::info!(
            "[engine] voices={} pos0=({:.2},{:.2},{:.2}) pos1=({:.2},{:.2},{:.2}) pos2=({:.2},{:.2},{:.2})",
            e.voices.len(),
            e.voices[0].position.x, e.voices[0].position.y, e.voices[0].position.z,
            e.voices[1].position.x, e.voices[1].position.y, e.voices[1].position.z,
            e.voices[2].position.x, e.voices[2].position.y, e.voices[2].position.z
        );
    }
    let paused = Rc::new(RefCell::new(true));
    Ok(InitParts {
        audio_ctx,
        listener_for_tick: listener,
        engine,
        paused,
    })
}

fn wire_overlay_dismiss(
    document: &web::Document,
    audio_ctx: &web::AudioContext,
    paused: &Rc<RefCell<bool>>,
) {
    let Some(el) = document.get_element_by_id("start-overlay") else {
        return;
    };
    let Ok(dialog) = el.dyn_into::<web::HtmlDialogElement>() else {
        return;
    };

    let started = Rc::new(Cell::new(false));

    // If the user dismissed the initial modal while WASM was still loading,
    // honor it immediately so playback begins without a second prompt.
    if dialog.get_attribute("data-dismissed").as_deref() == Some("true") {
        started.set(true);
        *paused.borrow_mut() = false;
        _ = audio_ctx.resume();
    }

    // Unlock audio synchronously inside the user gesture (`submit` for modal
    // form buttons, `cancel` for Escape / light-dismiss) and finalize state on
    // `close` for every dismissal path (including `H` and Safari fallback).
    for event_name in ["submit", "cancel", "close"] {
        let audio = audio_ctx.clone();
        let paused = paused.clone();
        let started = started.clone();
        let closure = Closure::wrap(Box::new(move || {
            if !started.get() {
                started.set(true);
                *paused.borrow_mut() = false;
                _ = audio.resume();
            } else if !*paused.borrow() {
                _ = audio.resume();
            }
        }) as Box<dyn FnMut()>);
        _ = dialog.add_event_listener_with_callback(event_name, closure.as_ref().unchecked_ref());
        closure.forget();
    }
}

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    console_log::init_with_level(log::Level::Info).ok();
    log::info!("app-web starting");

    spawn_local(async move {
        if let Err(e) = init().await {
            log::error!("init error: {:?}", e);
        }
    });
    Ok(())
}

async fn init() -> anyhow::Result<()> {
    let window = web::window().ok_or_else(|| anyhow::anyhow!("no window"))?;
    let document = window
        .document()
        .ok_or_else(|| anyhow::anyhow!("no document"))?;

    let canvas_el = document
        .get_element_by_id("app-canvas")
        .ok_or_else(|| anyhow::anyhow!("missing #app-canvas"))?;
    let canvas: web::HtmlCanvasElement = canvas_el
        .dyn_into::<web::HtmlCanvasElement>()
        .map_err(|e| anyhow::anyhow!(format!("{:?}", e)))?;

    // Don't acquire a 2D context: keep the canvas free for WebGPU to claim.
    // The initial dialog overlay starts playback on dismissal and toggles with 'H'.

    // Keep the canvas backing size at CSS size * devicePixelRatio.
    wire_canvas_resize(&canvas);

    // Initialize audio, scheduling, and the WebGPU renderer exactly once.
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Ordering::SeqCst) {
        let canvas_for_click = canvas.clone();
        spawn_local(async move {
            let InitParts {
                audio_ctx,
                listener_for_tick,
                engine,
                paused,
            } = match build_audio_and_engine(document.clone()).await {
                Ok(p) => p,
                Err(e) => {
                    log::error!("audio init error: {:?}", e);
                    show_audio_error(&document, &format!("{:?}", e));
                    return;
                }
            };

            wire_overlay_dismiss(&document, &audio_ctx, &paused);
            events::wire_overlay_toggle_h(&document);

            // FX buses + living foundation bed tuned to the default instrument
            let (initial_sub, initial_pad) = engine.borrow().pad_chord_frequencies();
            let fx = match audio::build_fx_buses(&audio_ctx, initial_sub, initial_pad) {
                Ok(f) => f,
                Err(e) => {
                    log::error!("audio FX graph initialization failed: {e:?}");
                    show_audio_error(&document, "FX graph initialization failed");
                    return;
                }
            };
            let master_gain = fx.master_gain.clone();
            let master_lp = fx.master_lp.clone();
            let initial_scale = query_render_scale(&window);
            let initial_profiling = query_render_profiling(&window);
            let render_forced_scale = Rc::new(Cell::new(initial_scale));
            let render_profiling = Rc::new(Cell::new(initial_profiling));
            let render_snapshot = Rc::new(RefCell::new(RenderSnapshot::default()));
            let macros = Rc::new(RefCell::new(PerfMacros::default()));
            let sat_pre = fx.sat_pre.clone();
            let sat_wet = fx.sat_wet.clone();
            let sat_dry = fx.sat_dry.clone();
            let reverb_in = fx.reverb_in.clone();
            let reverb_wet = fx.reverb_wet.clone();
            let delay_in = fx.delay_in.clone();
            let delay_l = fx.delay_l.clone();
            let delay_r = fx.delay_r.clone();
            let delay_fb_lr = fx.delay_fb_lr.clone();
            let delay_fb_rl = fx.delay_fb_rl.clone();
            let delay_wet = fx.delay_wet.clone();
            let bed = fx.bed.clone();
            let cursor = fx.cursor.clone();

            // Per-voice master gains -> master bus, plus effect sends
            let initial_positions: Vec<Vec3> =
                engine.borrow().voices.iter().map(|v| v.position).collect();
            let routing = match audio::wire_voices(
                &audio_ctx,
                &initial_positions,
                &master_gain,
                &delay_in,
                &reverb_in,
            ) {
                Ok(r) => r,
                Err(e) => {
                    log::error!("voice routing initialization failed: {e:?}");
                    show_audio_error(&document, "voice routing initialization failed");
                    return;
                }
            };
            let delay_sends = Rc::new(routing.delay_sends);
            let reverb_sends = Rc::new(routing.reverb_sends);
            let voice_panners = routing.voice_panners;
            let voice_gains = Rc::new(routing.voice_gains);

            // Initialize WebGPU
            let gpu: Option<render::GpuState> = frame::init_gpu(
                &canvas_for_click,
                render_forced_scale.get(),
                render_profiling.get(),
            )
            .await;

            // Visual pulses per voice and optional analyser for ambient effects
            let pulses = Rc::new(RefCell::new(vec![0.0_f32; engine.borrow().voices.len()]));
            let (analyser, analyser_buf) = audio::create_analyser(&audio_ctx);
            if let Some(a) = &analyser {
                // Tap the master bus so the analyser drives audio-reactive ambient energy.
                _ = master_gain.connect_with_audio_node(a);
            }

            // Queued ripple UV from pointer taps (read by render tick)
            let queued_ripple_uv: Rc<RefCell<Option<input::RippleEvent>>> =
                Rc::new(RefCell::new(None));

            // ---------------- Interaction state ----------------
            let mouse_state = Rc::new(RefCell::new(input::MouseState::default()));
            let drag_state = Rc::new(RefCell::new(input::DragState::default()));
            let multi_touch = Rc::new(RefCell::new(input::MultiTouchState::default()));

            crate::control::install(ControlHandles {
                engine: engine.clone(),
                paused: paused.clone(),
                master_gain: master_gain.clone(),
                audio_ctx: audio_ctx.clone(),
                canvas: canvas_for_click.clone(),
                mouse: mouse_state.clone(),
                queued_ripple_uv: queued_ripple_uv.clone(),
                voice_gains: voice_gains.clone(),
                delay_sends: delay_sends.clone(),
                reverb_sends: reverb_sends.clone(),
                macros: macros.clone(),
                render_forced_scale: render_forced_scale.clone(),
                render_profiling: render_profiling.clone(),
                render_snapshot: render_snapshot.clone(),
            });

            // Keyboard controls (with restrained acoustic confirmation cues)
            events::wire_global_keydown(events::KeyboardWiring {
                engine: engine.clone(),
                paused: paused.clone(),
                master_gain: master_gain.clone(),
                canvas: canvas_for_click.clone(),
                audio_ctx: audio_ctx.clone(),
                voice_gains: voice_gains.clone(),
                delay_sends: delay_sends.clone(),
                reverb_sends: reverb_sends.clone(),
            });

            // Pointer + wheel handlers (hover filter/pan, held ribbon voice, wheel tone/BPM)
            events::wire_input_handlers(events::InputWiring {
                canvas: canvas_for_click.clone(),
                engine: engine.clone(),
                mouse_state: mouse_state.clone(),
                drag_state: drag_state.clone(),
                multi_touch: multi_touch.clone(),
                paused: paused.clone(),
                voice_gains: voice_gains.clone(),
                delay_sends: delay_sends.clone(),
                reverb_sends: reverb_sends.clone(),
                audio_ctx: audio_ctx.clone(),
                queued_ripple_uv: queued_ripple_uv.clone(),
                macros: macros.clone(),
            });

            // Optional perf bridge kept for the relay tooling; the normal
            // performance flow uses local touch input plus /control.
            crate::perf::install(
                canvas_for_click.clone(),
                engine.clone(),
                mouse_state.clone(),
                voice_gains.clone(),
                delay_sends.clone(),
                reverb_sends.clone(),
                audio_ctx.clone(),
                queued_ripple_uv.clone(),
            );

            // Scheduler + renderer loop driven by requestAnimationFrame
            let frame_ctx = Rc::new(RefCell::new(frame::FrameContext {
                engine: engine.clone(),
                paused: paused.clone(),
                pulses: pulses.clone(),
                canvas: canvas_for_click.clone(),
                mouse: mouse_state.clone(),
                multi_touch: multi_touch.clone(),
                audio_ctx: audio_ctx.clone(),
                listener: listener_for_tick.clone(),
                voice_gains: voice_gains.clone(),
                delay_sends: delay_sends.clone(),
                reverb_sends: reverb_sends.clone(),
                voice_panners,
                master_lp,
                reverb_wet: reverb_wet.clone(),
                delay_wet: delay_wet.clone(),
                delay_l,
                delay_r,
                delay_fb_lr,
                delay_fb_rl,
                sat_pre: sat_pre.clone(),
                sat_wet: sat_wet.clone(),
                sat_dry: sat_dry.clone(),
                bed,
                cursor,
                macros,
                analyser: analyser.clone(),
                analyser_buf: analyser_buf.clone(),
                gpu,
                render_forced_scale,
                render_profiling,
                render_snapshot,
                queued_ripple_uv: queued_ripple_uv.clone(),
                last_instant: Instant::now(),
                prev_uv: [0.5, 0.5],
                swirl_energy: 0.0,
                swirl_pos: [0.5, 0.5],
                swirl_vel: [0.0, 0.0],
                swirl_initialized: false,
                pulse_energy: [0.0, 0.0, 0.0],
                visual_voice_positions: initial_positions.clone(),
                visual_swirl_strength: 0.0,
                audio_visual_energy: 0.0,
                last_audio_ripple_time: 0.0,
                next_note_time: 0.0,
                pending_visuals: Vec::new(),
            }));
            // Start RAF loop
            frame::start_loop(frame_ctx);
        });
    }

    Ok(())
}

fn query_render_scale(window: &web::Window) -> Option<f32> {
    let search = window.location().search().ok()?;
    let query = search.strip_prefix('?').unwrap_or(&search);
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("scale=") {
            if let Ok(parsed) = val.parse::<f32>() {
                if parsed.is_finite() && parsed > 0.0 {
                    return Some(parsed.clamp(
                        crate::render_scale::MIN_SCALE,
                        crate::render_scale::MAX_SCALE,
                    ));
                }
            }
        }
    }
    None
}

fn query_render_profiling(window: &web::Window) -> bool {
    let Ok(search) = window.location().search() else {
        return false;
    };
    let query = search.strip_prefix('?').unwrap_or(&search);
    query
        .split('&')
        .any(|pair| matches!(pair, "profile=1" | "profile=true"))
}
