use crate::model::{Model, Topic};
use eframe::egui_wgpu::wgpu;

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Model::new(context, Topic::Material))
}

pub(crate) fn packed_map(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    const SIZE: u32 = 32;
    // Each channel is linear data. Read it as Unorm even on an sRGB monitor.
    let texture = crate::gpu::texture(
        device,
        [SIZE, SIZE],
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    let mut pixels = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32 * std::f32::consts::TAU;
            let v = y as f32 / SIZE as f32 * std::f32::consts::TAU;
            let encode = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
            pixels.extend([
                encode(0.5 + 0.23 * u.sin() * v.cos()),
                encode(0.5 + 0.23 * u.cos() * v.sin()),
                encode(0.72 + 0.28 * (u.cos() * v.cos()).abs()),
                encode(0.55 + 0.27 * u.sin() * v.sin()),
            ]);
        }
    }
    queue.write_texture(
        texture.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIZE * 4),
            rows_per_image: Some(SIZE),
        },
        wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
    );
    texture.create_view(&Default::default())
}
