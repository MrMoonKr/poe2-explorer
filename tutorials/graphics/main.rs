use eframe::egui_wgpu::wgpu::{self, util::DeviceExt};
struct Lesson {
    title: &'static str,
    cpu: fn(f32) -> f32,
    shader: &'static str,
}
include!("index.rs");

struct Lab(wgpu::Device, wgpu::Queue);
impl Lab {
    fn new() -> Self {
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))
                .expect("wgpu adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).expect("wgpu device");
        Self(device, queue)
    }

    fn evaluate(&self, lesson: &Lesson, input: &[f32]) -> Vec<f32> {
        let Self(device, queue) = self;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(lesson.title),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{}", lesson.shader, include_str!("kernel.wgsl")).into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(lesson.title),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let data = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("samples"),
            contents: bytemuck::cast_slice(input),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: data.as_entire_binding(),
            }],
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: data.size(),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups((input.len() as u32).div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&data, 0, &readback, 0, data.size());
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        bytemuck::cast_slice(&bytes).to_vec()
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    if arg.is_empty() || arg == "--list" {
        for item in LESSONS {
            println!("{}", item.title);
        }
        return;
    }
    let all = arg == "--check";
    let selected = if all {
        LESSONS
    } else {
        let n = arg
            .parse::<usize>()
            .ok()
            .filter(|i| (1..=LESSONS.len()).contains(i))
            .expect("001..100 | --check | --list");
        &LESSONS[n - 1..n]
    };
    let lab = Lab::new();
    let inputs: Vec<_> = (0..=128).map(|i| i as f32 / 128.0).collect();
    for item in selected {
        println!("{}", item.title);
        let mut error = 0.0_f32;
        for (i, (&x, gpu)) in inputs.iter().zip(lab.evaluate(item, &inputs)).enumerate() {
            let cpu = (item.cpu)(x);
            let delta = (gpu - cpu).abs();
            assert!(
                delta <= 0.0002 * cpu.abs().max(1.0),
                "x={x} CPU={cpu} GPU={gpu}"
            );
            error = error.max(delta);
            if !all && i % 16 == 0 {
                println!("x={x:.3} Rust={cpu:.6} WGSL={gpu:.6}");
            }
        }
        println!("max absolute error {error:.7}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_match_documented_values() {
        assert_eq!(LESSONS.len(), 100);
        for (index, lesson) in LESSONS.iter().enumerate() {
            let number = format!("{:03}", index + 1);
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("graphics")
                .join(format!("{number}.md"));
            let doc = std::fs::read_to_string(path).unwrap();
            assert!(doc.starts_with(&format!("# {number} ")));
            assert!(doc.contains(lesson.title));
            for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let y = (lesson.cpu)(x);
                assert!(
                    y.is_finite() && doc.contains(&format!("| {x} | {y:.6} |")),
                    "{number} x={x}"
                );
            }
        }
    }

    #[test]
    fn perspective_depth_round_trip() {
        for i in 0..=128 {
            let x = i as f32 / 128.0;
            let depth = l044::evaluate(x);
            assert!((l046::evaluate(depth) - (1.0 + 9.0 * x)).abs() < 0.00002);
        }
    }
}
