use crate::constants;

/// Dynamic uniform slots packed into `PostResources::uniform_buffer`:
/// - slot 0: bright-pass & final composite (`blur_dir = [0, 0]`, composite resolution)
/// - slot 1: horizontal blur (`blur_dir = [1, 0]`, bloom resolution)
/// - slot 2: vertical blur (`blur_dir = [0, 1]`, bloom resolution)
pub(crate) const POST_SLOT_BASE: usize = 0;
pub(crate) const POST_SLOT_BLUR_H: usize = 1;
pub(crate) const POST_SLOT_BLUR_V: usize = 2;
const POST_SLOT_COUNT: usize = 3;

pub(crate) struct PostResources {
    pub(crate) bgl0: wgpu::BindGroupLayout, // tex+sampler+dynamic uniform
    pub(crate) bgl1: wgpu::BindGroupLayout, // tex+sampler
    pub(crate) uniform_buffer: wgpu::Buffer,
    uniform_stride: usize,
    staging: Vec<u8>,
    pub(crate) bright_pipeline: wgpu::RenderPipeline,
    pub(crate) blur_pipeline: wgpu::RenderPipeline,
    pub(crate) composite_pipeline: wgpu::RenderPipeline,
}

impl PostResources {
    pub(crate) fn dynamic_offset(&self, slot: usize) -> u32 {
        (slot * self.uniform_stride) as u32
    }

    /// Pack all post-processing uniform variants into one staging buffer and
    /// upload them in a single `queue.write_buffer` call per frame.
    pub(crate) fn write_uniforms(
        &mut self,
        queue: &wgpu::Queue,
        composite_res: [f32; 2],
        bloom_res: [f32; 2],
        time: f32,
        ambient: f32,
    ) {
        let slots = [
            super::PostUniforms {
                resolution: composite_res,
                time,
                ambient,
                blur_dir: [0.0, 0.0],
                bloom_strength: constants::BLOOM_STRENGTH,
                threshold: constants::BLOOM_THRESHOLD,
            },
            super::PostUniforms {
                resolution: bloom_res,
                time,
                ambient,
                blur_dir: [1.0, 0.0],
                bloom_strength: constants::BLOOM_STRENGTH,
                threshold: constants::BLOOM_THRESHOLD,
            },
            super::PostUniforms {
                resolution: bloom_res,
                time,
                ambient,
                blur_dir: [0.0, 1.0],
                bloom_strength: constants::BLOOM_STRENGTH,
                threshold: constants::BLOOM_THRESHOLD,
            },
        ];

        let size = std::mem::size_of::<super::PostUniforms>();
        for (idx, uniforms) in slots.iter().enumerate() {
            let offset = idx * self.uniform_stride;
            self.staging[offset..offset + size].copy_from_slice(bytemuck::bytes_of(uniforms));
        }
        queue.write_buffer(&self.uniform_buffer, 0, &self.staging);
    }
}

pub(crate) fn create_post_resources(
    device: &wgpu::Device,
    post_shader: &wgpu::ShaderModule,
    bloom_format: wgpu::TextureFormat,
    swap_format: wgpu::TextureFormat,
) -> PostResources {
    let uniform_size = std::mem::size_of::<super::PostUniforms>();
    let min_binding_size = wgpu::BufferSize::new(uniform_size as u64);
    let min_align = device.limits().min_uniform_buffer_offset_alignment.max(1) as usize;
    let uniform_stride = uniform_size.next_multiple_of(min_align);

    let bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("post_bgl0"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size,
                },
                count: None,
            },
        ],
    });
    let bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("post_bgl1"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let staging_len = uniform_stride * POST_SLOT_COUNT;
    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("post_uniforms"),
        size: staging_len as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let pl_bright_blur = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pl_post_0"),
        bind_group_layouts: &[Some(&bgl0)],
        immediate_size: 0,
    });
    let pl_composite = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pl_post_comp"),
        bind_group_layouts: &[Some(&bgl0), Some(&bgl1)],
        immediate_size: 0,
    });
    let bright_pipeline = super::helpers::make_post_pipeline(
        device,
        &pl_bright_blur,
        post_shader,
        "fs_bright",
        bloom_format,
        None,
    );
    let blur_pipeline = super::helpers::make_post_pipeline(
        device,
        &pl_bright_blur,
        post_shader,
        "fs_blur",
        bloom_format,
        None,
    );
    let composite_pipeline = super::helpers::make_post_pipeline(
        device,
        &pl_composite,
        post_shader,
        "fs_composite",
        swap_format,
        Some(wgpu::BlendState::REPLACE),
    );

    PostResources {
        bgl0,
        bgl1,
        uniform_buffer,
        uniform_stride,
        staging: vec![0u8; staging_len],
        bright_pipeline,
        blur_pipeline,
        composite_pipeline,
    }
}

pub(crate) struct BlitPass<'a> {
    pub(crate) label: &'a str,
    pub(crate) target: &'a wgpu::TextureView,
    pub(crate) clear: wgpu::Color,
    pub(crate) pipeline: &'a wgpu::RenderPipeline,
    pub(crate) bg0: &'a wgpu::BindGroup,
    pub(crate) dynamic_offset: u32,
    pub(crate) bg1: Option<&'a wgpu::BindGroup>,
    pub(crate) timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'a>>,
}

pub(crate) fn blit(encoder: &mut wgpu::CommandEncoder, pass: BlitPass<'_>) {
    let mut r = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(pass.label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: pass.target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(pass.clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: pass.timestamp_writes,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    r.set_pipeline(pass.pipeline);
    r.set_bind_group(0, pass.bg0, &[pass.dynamic_offset]);
    if let Some(g1) = pass.bg1 {
        r.set_bind_group(1, g1, &[]);
    }
    r.draw(0..3, 0..1);
}

fn make_post_source_bg(
    device: &wgpu::Device,
    label: &str,
    post: &PostResources,
    linear_sampler: &wgpu::Sampler,
    tex_view: &wgpu::TextureView,
    uniform_size: wgpu::BufferSize,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &post.bgl0,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(tex_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &post.uniform_buffer,
                    offset: 0,
                    size: Some(uniform_size),
                }),
            },
        ],
    })
}

pub(crate) fn rebuild_bind_groups(
    device: &wgpu::Device,
    post: &PostResources,
    linear_sampler: &wgpu::Sampler,
    hdr_view: &wgpu::TextureView,
    bloom_a_view: &wgpu::TextureView,
    bloom_b_view: &wgpu::TextureView,
) -> (
    wgpu::BindGroup, // bg_hdr
    wgpu::BindGroup, // bg_from_bloom_a
    wgpu::BindGroup, // bg_from_bloom_b
    wgpu::BindGroup, // bg_bloom_a_only
) {
    let uniform_size = wgpu::BufferSize::new(std::mem::size_of::<super::PostUniforms>() as u64)
        .expect("PostUniforms is non-zero sized");

    let bg_hdr = make_post_source_bg(
        device,
        "bg_hdr",
        post,
        linear_sampler,
        hdr_view,
        uniform_size,
    );
    let bg_from_bloom_a = make_post_source_bg(
        device,
        "bg_from_bloom_a",
        post,
        linear_sampler,
        bloom_a_view,
        uniform_size,
    );
    let bg_from_bloom_b = make_post_source_bg(
        device,
        "bg_from_bloom_b",
        post,
        linear_sampler,
        bloom_b_view,
        uniform_size,
    );
    let bg_bloom_a_only = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bg_bloom_a_only"),
        layout: &post.bgl1,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(bloom_a_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
        ],
    });
    (bg_hdr, bg_from_bloom_a, bg_from_bloom_b, bg_bloom_a_only)
}
