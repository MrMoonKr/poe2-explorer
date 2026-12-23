//! A deliberately small, synchronous reference calculation triggered by the student.
use super::{cross, dot, mix, norm, sub, Asset, Pick};
use eframe::wgpu::{self, util::DeviceExt};

fn diffuse(a: &Asset, tri: usize, w: [f32; 3]) -> [f32; 4] {
    let rgba = a.colour(tri, w).unwrap_or([180., 180., 180., 255.]);
    let mut rgb = rgba.map(|v| {
        let c = v / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    rgb[3] = 0.;
    rgb
}

pub(super) fn estimate(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    a: &Asset,
    hit: Pick,
    light: [f32; 3],
    count: u32,
) -> Result<[f32; 4], String> {
    if !matches!(count, 64 | 256 | 1024) {
        return Err("Expected 64, 256 or 1024 samples".into());
    }
    let total = a.mesh.triangle_count();
    if total > 50000 || count * total as u32 > 16000000 {
        return Err(
            "광선 × 삼각형이 너무 많습니다. 광선 수를 줄이거나 더 작은 메시를 고르세요.".into(),
        );
    }
    let vertices = a.vertices(hit.tri);
    let [x, y, z] = vertices;
    let mut n = norm(cross(sub(y, x), sub(z, x)));
    if dot(n, n) < 0.9 {
        return Err("면적이 0인 삼각형입니다.".into());
    }
    let smooth = mix(
        a.indices(hit.tri)
            .map(|i| a.mesh.normals.get(i).copied().unwrap_or_default()),
        hit.w,
    );
    if dot(n, smooth) < 0. {
        n = n.map(|v| -v);
    }
    let size = sub(a.mesh.max, a.mesh.min)
        .into_iter()
        .fold(0.0_f32, f32::max);
    let eps = size * 0.0001;
    let p = mix(vertices, hit.w);
    let start = [0, 1, 2].map(|i| p[i] + n[i] * eps);
    let vec4 = |v: [f32; 3], w| [v[0], v[1], v[2], w];
    let params = [
        vec4(start, eps),
        vec4(n, a.mesh.max[2] + size * 0.05),
        vec4(light, 0.),
        diffuse(a, hit.tri, hit.w),
    ];
    let triangles = (0..total)
        .filter(|&i| !a.material(i).is_some_and(|m| m.hidden))
        .map(|i| {
            let [a0, b, c] = a.vertices(i);
            [
                vec4(a0, 0.),
                vec4(b, 0.),
                vec4(c, 0.),
                diffuse(a, i, [1. / 3.; 3]),
            ]
        })
        .collect::<Vec<_>>();
    if triangles.is_empty() {
        return Err("No visible triangles".into());
    }
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("poe_bounce"),
        source: wgpu::ShaderSource::Wgsl(include_str!("poe_bounce.wgsl").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("bounce"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let input = buffer(
        bytemuck::cast_slice(&triangles),
        wgpu::BufferUsages::STORAGE,
    );
    let query = buffer(bytemuck::cast_slice(&params), wgpu::BufferUsages::UNIFORM);
    let size = u64::from(count / 64) * 16;
    let empty = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let result = empty(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let read = empty(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: query.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: result.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(count / 64, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&result, 0, &read, 0, size);
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    receive
        .recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mapped = read
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let groups: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
    Ok(std::array::from_fn(|i| {
        groups.iter().map(|v| v[i]).sum::<f32>() / groups.len() as f32
    }))
}
