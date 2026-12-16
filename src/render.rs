use crate::render_profile::PassTimingsMs;
use crate::render_scale::RenderScaleController;
use glam::Vec3;
use std::sync::Arc;
use web_sys as web;

mod helpers;
mod post;
mod profiler;
mod targets;
mod waves;

use targets::RenderTargets;
use waves::{create_waves_resources, TouchPacked, VoicePacked, WavesResources, WavesUniforms};

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PostUniforms {
    resolution: [f32; 2],
    time: f32,
    ambient: f32,
    blur_dir: [f32; 2],
    bloom_strength: f32,
    threshold: f32,
}

// POD layout guard: the Rust side of the uniform contract in shaders/post.wgsl.
const _: () = assert!(std::mem::size_of::<PostUniforms>() == 32);

/// How a `render()` call left the swapchain, so the frame loop knows whether to
/// reconfigure. wgpu 29 replaced the old `Result<_, SurfaceError>` with the
/// `CurrentSurfaceTexture` enum; this maps it down to the loop's two reactions.
pub enum RenderOutcome {
    /// Frame submitted and presented (the swapchain may have been suboptimal).
    Presented,
    /// Swapchain lost/outdated — caller should `reconfigure()` before next frame.
    NeedsReconfigure,
    /// Transient (timeout/occluded/validation) — skip and retry next frame.
    Skipped,
}

pub struct GpuState<'a> {
    surface: wgpu::Surface<'a>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    // Waves full-screen layer
    waves: WavesResources,
    // Offscreen HDR scene + bloom ping-pong targets
    targets: RenderTargets,
    linear_sampler: wgpu::Sampler,
    // Post-processing pipelines, layouts, and uniform buffer
    post: post::PostResources,
    // Bind groups selecting the source texture for each post pass
    bg_hdr: wgpu::BindGroup,
    bg_from_bloom_a: wgpu::BindGroup,
    bg_from_bloom_b: wgpu::BindGroup,
    bg_bloom_a_only: wgpu::BindGroup, // group1 for composite, sampling bloom A

    width: u32,
    height: u32,
    scale_ctrl: RenderScaleController,
    timestamp_supported: bool,
    profiling_enabled: bool,
    profiler: Option<profiler::GpuProfiler>,
    clear_color: wgpu::Color,
    cam_eye: Vec3,
    cam_target: Vec3,
    time_accum: f32,
    ambient_energy: f32,
    swirl_uv: [f32; 2],
    swirl_strength: f32,
    swirl_active: f32,
    // Click/tap ripple state
    ripple_uv: [f32; 2],
    ripple_t0: f32,
    ripple_amp: f32,
    touch_points: [[f32; 4]; crate::input::MAX_TOUCH_POINTS],
    touch_count: f32,
    touch_energy: f32,
}

impl<'a> GpuState<'a> {
    pub async fn new(
        canvas: &'a web::HtmlCanvasElement,
        camera_z: f32,
        forced_scale: Option<f32>,
        initial_profiling: bool,
    ) -> anyhow::Result<Self> {
        let width = canvas.width();
        let height = canvas.height();
        let mut scale_ctrl = RenderScaleController::new();
        scale_ctrl.set_forced_scale(forced_scale);

        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                // Long-running ambient toy: prefer the integrated GPU to save battery.
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "No WebGPU adapter available ({e}). This could be due to:\n\
                     - WebGPU not supported in this browser\n\
                     - WebGPU disabled in browser settings\n\
                     - Running in headless mode without GPU access\n\
                     - Graphics drivers not compatible with WebGPU"
                )
            })?;
        let request_with_features = |features: wgpu::Features| wgpu::DeviceDescriptor {
            required_features: features,
            // Use default limits on web to avoid passing unknown fields to older WebGPU impls
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            experimental_features: wgpu::ExperimentalFeatures::default(),
            label: None,
            trace: wgpu::Trace::Off,
        };
        let wants_timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let (device, queue) = if wants_timestamps {
            match adapter
                .request_device(&request_with_features(wgpu::Features::TIMESTAMP_QUERY))
                .await
            {
                Ok(pair) => pair,
                Err(_) => adapter
                    .request_device(&request_with_features(wgpu::Features::empty()))
                    .await
                    .map_err(|e| {
                        anyhow::anyhow!(
                            "Failed to create WebGPU device: {:?}\n\
                             This could indicate:\n\
                             - Insufficient GPU memory\n\
                             - Requested features not supported\n\
                             - GPU driver issues",
                            e
                        )
                    })?,
            }
        } else {
            adapter
                .request_device(&request_with_features(wgpu::Features::empty()))
                .await
                .map_err(|e| {
                    anyhow::anyhow!(
                        "Failed to create WebGPU device: {:?}\n\
                         This could indicate:\n\
                         - Insufficient GPU memory\n\
                         - Requested features not supported\n\
                         - GPU driver issues",
                        e
                    )
                })?
        };
        device.on_uncaptured_error(Arc::new(|err| {
            log::error!("WebGPU uncaptured error: {err}");
        }));
        let timestamp_supported = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let adapter_info = adapter.get_info();
        log::info!(
            "WebGPU adapter: {} ({:?}, {:?}) timestamps={}",
            adapter_info.name,
            adapter_info.device_type,
            adapter_info.backend,
            timestamp_supported
        );
        let profiling_enabled = initial_profiling && timestamp_supported;
        let profiler = if profiling_enabled {
            Some(profiler::GpuProfiler::new(&device, &queue))
        } else {
            None
        };
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
                )
            })
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        // Offscreen HDR targets (scene and half-res bloom), scaled by the
        // adaptive EMA render-scale controller.
        let hdr_format = wgpu::TextureFormat::Rgba16Float;
        let bloom_format = wgpu::TextureFormat::Rgba16Float;
        let (hdr_w, hdr_h) = scale_ctrl.scaled_dimensions(width, height);
        let targets = RenderTargets::create(&device, hdr_w, hdr_h);

        // Waves fullscreen pass (drawn into HDR before bloom)
        let waves = create_waves_resources(&device, hdr_format);

        // Post shader + pipelines
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post_shader"),
            source: wgpu::ShaderSource::Wgsl(crate::core::POST_WGSL.into()),
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let post = post::create_post_resources(&device, &post_shader, bloom_format, format);
        let (bg_hdr, bg_from_a, bg_from_b, bg_a_only) = post::rebuild_bind_groups(
            &device,
            &post,
            &linear_sampler,
            &targets.hdr_view,
            &targets.bloom_a_view,
            &targets.bloom_b_view,
        );

        Ok(Self {
            surface,
            device,
            queue,
            config,
            waves,
            targets,
            linear_sampler,
            post,
            bg_hdr,
            bg_from_bloom_a: bg_from_a,
            bg_from_bloom_b: bg_from_b,
            bg_bloom_a_only: bg_a_only,
            width,
            height,
            scale_ctrl,
            timestamp_supported,
            profiling_enabled,
            profiler,
            clear_color: wgpu::Color {
                r: 0.014,
                g: 0.018,
                b: 0.023,
                a: 1.0,
            },
            cam_eye: Vec3::new(0.0, 0.0, camera_z),
            cam_target: Vec3::ZERO,
            time_accum: 0.0,
            ambient_energy: 0.0,
            swirl_uv: [0.5, 0.5],
            swirl_strength: 0.0,
            swirl_active: 0.0,
            ripple_uv: [0.5, 0.5],
            ripple_t0: -1.0,
            ripple_amp: 0.0,
            touch_points: [[0.0; 4]; crate::input::MAX_TOUCH_POINTS],
            touch_count: 0.0,
            touch_energy: 0.0,
        })
    }
    pub fn set_ambient_clear(&mut self, energy01: f32) {
        // Dark slate base that lifts toward teal/amber haze as ambient energy grows.
        let e = energy01.clamp(0.0, 1.0);
        let lift = 0.16 * e;
        self.clear_color = wgpu::Color {
            r: (0.014 + lift * 0.66) as f64,
            g: (0.018 + lift * 0.72) as f64,
            b: (0.023 + lift * 0.58) as f64,
            a: 1.0,
        };
        self.ambient_energy = e;
    }

    pub fn set_camera(&mut self, eye: Vec3, target: Vec3) {
        self.cam_eye = eye;
        self.cam_target = target;
    }

    pub fn set_swirl(&mut self, uv: [f32; 2], strength: f32, active: bool) {
        self.swirl_uv = uv;
        self.swirl_strength = strength;
        self.swirl_active = if active { 1.0 } else { 0.0 };
    }

    pub fn set_ripple(&mut self, uv: [f32; 2], amp: f32) {
        self.ripple_uv = uv;
        self.ripple_amp = amp.clamp(0.0, 2.8);
        // Anchor ripple start to current accumulated time so shader can compute age
        self.ripple_t0 = self.time_accum;
    }

    pub fn set_touches(
        &mut self,
        points: [[f32; 4]; crate::input::MAX_TOUCH_POINTS],
        count: usize,
        energy: f32,
    ) {
        self.touch_points = points;
        self.touch_count = count.min(crate::input::MAX_TOUCH_POINTS) as f32;
        self.touch_energy = energy.clamp(0.0, 1.8);
    }

    pub fn set_forced_scale(&mut self, forced: Option<f32>) {
        self.scale_ctrl.set_forced_scale(forced);
    }

    pub fn set_profiling_enabled(&mut self, enabled: bool) {
        if enabled && self.timestamp_supported {
            self.profiling_enabled = true;
            if self.profiler.is_none() {
                self.profiler = Some(profiler::GpuProfiler::new(&self.device, &self.queue));
            }
        } else {
            self.profiling_enabled = false;
        }
    }

    pub fn timestamp_supported(&self) -> bool {
        self.timestamp_supported
    }

    pub fn profiling_enabled(&self) -> bool {
        self.profiling_enabled
            && !self
                .profiler
                .as_ref()
                .is_some_and(profiler::GpuProfiler::is_disabled)
    }

    pub fn gpu_pass_timings_ms(&self) -> Option<PassTimingsMs> {
        if self.profiling_enabled {
            self.profiler
                .as_ref()
                .and_then(profiler::GpuProfiler::latest)
        } else {
            None
        }
    }

    pub fn render_scale(&self) -> f32 {
        self.scale_ctrl.scale()
    }

    pub fn forced_scale(&self) -> Option<f32> {
        self.scale_ctrl.forced_scale()
    }

    pub fn ema_dt_sec(&self) -> f32 {
        self.scale_ctrl.ema_dt_sec()
    }

    pub fn hdr_dimensions(&self) -> (u32, u32) {
        (self.targets.hdr_width, self.targets.hdr_height)
    }

    pub fn canvas_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn resize_if_needed(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.sync_hdr_targets();
        }
    }

    fn sync_hdr_targets(&mut self) {
        let (hdr_w, hdr_h) = self.scale_ctrl.scaled_dimensions(self.width, self.height);
        if hdr_w != self.targets.hdr_width || hdr_h != self.targets.hdr_height {
            self.targets.recreate(&self.device, hdr_w, hdr_h);
            self.rebuild_post_bind_groups();
        }
    }

    /// Re-apply the surface configuration after the swapchain is lost or outdated
    /// (GPU reset, tab restore). The offscreen targets and bind groups don't
    /// depend on the swapchain, so only the surface needs reconfiguring.
    pub fn reconfigure(&mut self) {
        self.surface.configure(&self.device, &self.config);
    }

    pub fn render(
        &mut self,
        dt_sec: f32,
        voice_positions: &[Vec3],
        pulse_energy: &[f32],
    ) -> RenderOutcome {
        self.time_accum += dt_sec.max(0.0);
        self.scale_ctrl.record_frame(dt_sec);
        self.sync_hdr_targets();
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            // Swapchain lost/outdated (GPU reset, tab restore): ask the caller to
            // reconfigure, then render on the next frame rather than freeze.
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                return RenderOutcome::NeedsReconfigure
            }
            // Transient: nothing to draw into this tick.
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return RenderOutcome::Skipped
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                log::error!("surface validation error while acquiring frame");
                return RenderOutcome::Skipped;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("encoder"),
            });
        let record_timestamps = if self.profiling_enabled {
            self.profiler
                .as_mut()
                .is_some_and(profiler::GpuProfiler::begin_frame)
        } else {
            false
        };
        let ts_writes = |pass_idx: u32| {
            if record_timestamps {
                self.profiler.as_ref().map(|p| p.pass_writes(pass_idx))
            } else {
                None
            }
        };
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ts_writes(0),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let w = WavesUniforms {
                resolution: [
                    self.targets.hdr_width as f32,
                    self.targets.hdr_height as f32,
                ],
                time: self.time_accum,
                ambient: self.ambient_energy,
                voices: [
                    VoicePacked {
                        pos_pulse: [
                            voice_positions[0].x,
                            voice_positions[0].y,
                            voice_positions[0].z,
                            pulse_energy[0],
                        ],
                    },
                    VoicePacked {
                        pos_pulse: [
                            voice_positions[1].x,
                            voice_positions[1].y,
                            voice_positions[1].z,
                            pulse_energy[1],
                        ],
                    },
                    VoicePacked {
                        pos_pulse: [
                            voice_positions[2].x,
                            voice_positions[2].y,
                            voice_positions[2].z,
                            pulse_energy[2],
                        ],
                    },
                ],
                swirl_uv: [
                    self.swirl_uv[0].clamp(0.0, 1.0),
                    self.swirl_uv[1].clamp(0.0, 1.0),
                ],
                swirl_strength: if self.swirl_active > 0.5 {
                    self.swirl_strength
                } else {
                    0.0
                },
                swirl_active: self.swirl_active,
                ripple_uv: self.ripple_uv,
                ripple_t0: self.ripple_t0,
                ripple_amp: self.ripple_amp,
                touches: self.touch_points.map(|p| TouchPacked {
                    uv_intensity_slot: p,
                }),
                touch_count: self.touch_count,
                touch_energy: self.touch_energy,
                _pad: [0.0, 0.0],
            };
            self.queue
                .write_buffer(&self.waves.uniform_buffer, 0, bytemuck::bytes_of(&w));
            rpass.set_pipeline(&self.waves.pipeline);
            rpass.set_bind_group(0, &self.waves.bind_group, &[]);
            rpass.draw(0..3, 0..1);
        }

        let composite_res = [self.width as f32 / 2.0, self.height as f32 / 2.0];
        let bloom_res = [
            self.targets.bloom_width as f32,
            self.targets.bloom_height as f32,
        ];
        self.post.write_uniforms(
            &self.queue,
            composite_res,
            bloom_res,
            self.time_accum,
            self.ambient_energy,
        );
        let offset_base = self.post.dynamic_offset(post::POST_SLOT_BASE);
        let offset_blur_h = self.post.dynamic_offset(post::POST_SLOT_BLUR_H);
        let offset_blur_v = self.post.dynamic_offset(post::POST_SLOT_BLUR_V);

        // Pass 2: bright pass → bloom_a
        post::blit(
            &mut encoder,
            post::BlitPass {
                label: "bright_pass",
                target: &self.targets.bloom_a_view,
                clear: wgpu::Color::BLACK,
                pipeline: &self.post.bright_pipeline,
                bg0: &self.bg_hdr,
                dynamic_offset: offset_base,
                bg1: None,
                timestamp_writes: ts_writes(1),
            },
        );

        // Pass 3: blur horizontal bloom_a -> bloom_b
        post::blit(
            &mut encoder,
            post::BlitPass {
                label: "blur_h",
                target: &self.targets.bloom_b_view,
                clear: wgpu::Color::BLACK,
                pipeline: &self.post.blur_pipeline,
                bg0: &self.bg_from_bloom_a,
                dynamic_offset: offset_blur_h,
                bg1: None,
                timestamp_writes: ts_writes(2),
            },
        );

        // Pass 4: blur vertical bloom_b -> bloom_a
        post::blit(
            &mut encoder,
            post::BlitPass {
                label: "blur_v",
                target: &self.targets.bloom_a_view,
                clear: wgpu::Color::BLACK,
                pipeline: &self.post.blur_pipeline,
                bg0: &self.bg_from_bloom_b,
                dynamic_offset: offset_blur_v,
                bg1: None,
                timestamp_writes: ts_writes(3),
            },
        );

        // Pass 5: composite to swapchain (upscaling HDR + bloom smoothly)
        post::blit(
            &mut encoder,
            post::BlitPass {
                label: "composite",
                target: &view,
                clear: self.clear_color,
                pipeline: &self.post.composite_pipeline,
                bg0: &self.bg_hdr,
                dynamic_offset: offset_base,
                bg1: Some(&self.bg_bloom_a_only),
                timestamp_writes: ts_writes(4),
            },
        );

        if record_timestamps {
            if let Some(prof) = &self.profiler {
                prof.resolve(&mut encoder);
            }
        }

        self.queue.submit(Some(encoder.finish()));
        if record_timestamps {
            if let Some(prof) = &self.profiler {
                prof.start_readback();
            }
        }
        frame.present();
        RenderOutcome::Presented
    }

    fn rebuild_post_bind_groups(&mut self) {
        let (bg_hdr, bg_from_a, bg_from_b, bg_a_only) = post::rebuild_bind_groups(
            &self.device,
            &self.post,
            &self.linear_sampler,
            &self.targets.hdr_view,
            &self.targets.bloom_a_view,
            &self.targets.bloom_b_view,
        );
        self.bg_hdr = bg_hdr;
        self.bg_from_bloom_a = bg_from_a;
        self.bg_from_bloom_b = bg_from_b;
        self.bg_bloom_a_only = bg_a_only;
    }
}
