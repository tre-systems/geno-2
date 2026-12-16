use super::helpers;

/// Offscreen color targets for the render pipeline.
///
/// Contains a resolution-scaled HDR scene color target (`Rgba16Float`) and two
/// half-resolution bloom ping-pong textures. Views are pre-created for convenience.
///
/// - `hdr_*` hold the main scene color in `Rgba16Float` for post-processing.
/// - `bloom_*` are half-res buffers (relative to `hdr_*`) used for bright-pass and blur.
pub(crate) struct RenderTargets {
    pub(crate) hdr_width: u32,
    pub(crate) hdr_height: u32,
    pub(crate) bloom_width: u32,
    pub(crate) bloom_height: u32,
    _hdr_tex: wgpu::Texture,
    pub(crate) hdr_view: wgpu::TextureView,
    _bloom_a: wgpu::Texture,
    pub(crate) bloom_a_view: wgpu::TextureView,
    _bloom_b: wgpu::Texture,
    pub(crate) bloom_b_view: wgpu::TextureView,
}

impl RenderTargets {
    pub(crate) fn create(device: &wgpu::Device, hdr_width: u32, hdr_height: u32) -> Self {
        let hdr_width = hdr_width.max(1);
        let hdr_height = hdr_height.max(1);
        let bloom_width = (hdr_width / 2).max(1);
        let bloom_height = (hdr_height / 2).max(1);
        let hdr_format = wgpu::TextureFormat::Rgba16Float;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;

        let (_hdr_tex, hdr_view) = helpers::create_color_texture(
            device, "hdr_tex", hdr_width, hdr_height, hdr_format, usage,
        );
        let (_bloom_a, bloom_a_view) = helpers::create_color_texture(
            device,
            "bloom_a",
            bloom_width,
            bloom_height,
            hdr_format,
            usage,
        );
        let (_bloom_b, bloom_b_view) = helpers::create_color_texture(
            device,
            "bloom_b",
            bloom_width,
            bloom_height,
            hdr_format,
            usage,
        );

        Self {
            hdr_width,
            hdr_height,
            bloom_width,
            bloom_height,
            _hdr_tex,
            hdr_view,
            _bloom_a,
            bloom_a_view,
            _bloom_b,
            bloom_b_view,
        }
    }

    pub(crate) fn recreate(&mut self, device: &wgpu::Device, hdr_width: u32, hdr_height: u32) {
        *self = Self::create(device, hdr_width, hdr_height);
    }
}
