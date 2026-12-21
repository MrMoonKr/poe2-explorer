//! The textures one picture is drawn into: multisampled colour and depth, the colour resolved to one sample,
//! a copy of that colour for passes that read the picture they draw over, and the bloom's chain of ever smaller copies.

use super::{wgpu, DEPTH_FORMAT, SCENE_FORMAT};

pub struct SceneTargets {
    pub size: [u32; 2],
    /// Drawn into when the picture has more than one sample a pixel, and resolved into `colour`.
    multisampled: Option<wgpu::TextureView>,
    /// The finished picture, one sample a pixel, linear.
    colour_texture: wgpu::Texture,
    pub colour: wgpu::TextureView,
    /// Readable while a pass tests against it without writing it.
    pub depth: wgpu::TextureView,
    behind_texture: wgpu::Texture,
    /// The picture as `copy_behind` last found it.
    pub behind: wgpu::TextureView,
    /// The bloom's levels as the engine makes them: level nought the picture's quarter, cut off, and each after half
    /// the one before; one view a level to draw into, and all of them to gather from.
    pub bloom_mips: Vec<wgpu::TextureView>,
    pub bloom: wgpu::TextureView,
    /// A chain of the same shape: levels one on hold each level's blur along x, and level nought the gathered bloom
    /// that `present` reads.
    pub bloom_spare: Vec<wgpu::TextureView>,
    /// Effects drawn at half size: the colour they gather, and in alpha how much of what is behind still shows.
    pub low: wgpu::TextureView,
}

/// How many levels the bloom's chain has: level nought and the five the game gathers, or fewer for a small picture.
pub const BLOOM_MIPS: u32 = 6;

/// The bloom's level nought for a picture: a quarter of each side, at least one (BuildBloomPass's first level).
pub fn bloom_size(size: [u32; 2]) -> [u32; 2] {
    [(size[0] / 4).max(1), (size[1] / 4).max(1)]
}

/// How many levels a chain from `quarter` has: each halves it, down to one texel along the shorter side.
pub fn bloom_levels(quarter: [u32; 2]) -> u32 {
    BLOOM_MIPS.min(32 - quarter[0].min(quarter[1]).leading_zeros())
}

impl SceneTargets {
    pub fn new(device: &wgpu::Device, size: [u32; 2], samples: u32) -> Self {
        let extent = wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 };
        let texture = |label, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] })
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        let multisampled = (samples > 1).then(|| texture("scene colour (multisampled)", SCENE_FORMAT, samples, attachment).create_view(&Default::default()));
        let colour_texture = texture("scene colour", SCENE_FORMAT, 1, attachment | read | wgpu::TextureUsages::COPY_SRC);
        let behind_texture = texture("scene colour behind", SCENE_FORMAT, 1, read | wgpu::TextureUsages::COPY_DST);
        let quarter = bloom_size([extent.width, extent.height]);
        let mips = bloom_levels(quarter);
        let chain = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: quarter[0], height: quarter[1], depth_or_array_layers: 1 },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: attachment | read,
                view_formats: &[],
            })
        };
        let bloom_texture = chain("scene bloom");
        let spare_texture = chain("scene bloom spare");
        let levels = |texture: &wgpu::Texture| -> Vec<wgpu::TextureView> {
            (0..mips).map(|mip| texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() })).collect()
        };
        let low = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("scene effects at half size"),
                size: wgpu::Extent3d { width: extent.width.div_ceil(2), height: extent.height.div_ceil(2), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: attachment | read,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Self {
            low,
            bloom_mips: levels(&bloom_texture),
            bloom_spare: levels(&spare_texture),
            bloom: bloom_texture.create_view(&Default::default()),
            size,
            multisampled,
            colour: colour_texture.create_view(&Default::default()),
            colour_texture,
            depth: texture("scene depth", DEPTH_FORMAT, samples, attachment | read).create_view(&Default::default()),
            behind: behind_texture.create_view(&Default::default()),
            behind_texture,
        }
    }

    /// Colour cleared to `clear`, or kept as drawn so far when `None`; resolved at the end of the pass when multisampled.
    pub fn colour_attachment(&self, clear: Option<wgpu::Color>) -> wgpu::RenderPassColorAttachment<'_> {
        let load = clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear);
        let ops = wgpu::Operations { load, store: wgpu::StoreOp::Store };
        match &self.multisampled {
            Some(view) => wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: Some(&self.colour), ops },
            None => wgpu::RenderPassColorAttachment { view: &self.colour, depth_slice: None, resolve_target: None, ops },
        }
    }

    /// The half-size effects, cleared to nothing gathered and everything behind showing.
    pub fn low_attachment(&self) -> wgpu::RenderPassColorAttachment<'_> {
        let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }), store: wgpu::StoreOp::Store };
        wgpu::RenderPassColorAttachment { view: &self.low, depth_slice: None, resolve_target: None, ops }
    }

    /// Depth cleared to the far plane and kept for later passes.
    pub fn depth_attachment(&self) -> wgpu::RenderPassDepthStencilAttachment<'_> {
        wgpu::RenderPassDepthStencilAttachment { view: &self.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }
    }

    /// Depth tested against but not written, so the pass may also read it as a texture.
    pub fn depth_read_only(&self) -> wgpu::RenderPassDepthStencilAttachment<'_> {
        wgpu::RenderPassDepthStencilAttachment { view: &self.depth, depth_ops: None, stencil_ops: None }
    }

    /// Copies the resolved picture into `behind`.
    pub fn copy_behind(&self, encoder: &mut wgpu::CommandEncoder) {
        let extent = wgpu::Extent3d { width: self.size[0].max(1), height: self.size[1].max(1), depth_or_array_layers: 1 };
        encoder.copy_texture_to_texture(self.colour_texture.as_image_copy(), self.behind_texture.as_image_copy(), extent);
    }
}
