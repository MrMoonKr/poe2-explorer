fn fine_weight(position: vec3f) -> f32 {
    let low = frame.fine.minimum.xyz;
    let high = low + frame.fine.step.xyz * vec3f(frame.fine.shape_offset.xyz - 1u);
    let border = min(position.xz - low.xz, high.xz - position.xz);
    let distance = min(border.x, border.y);
    if frame.options.y == 0u { return select(0.0, 1.0, distance >= 0.0); }
    return smoothstep(0.0, frame.display.w, distance);
}

fn cascaded_light(position: vec3f, normal: vec3f) -> vec3f {
    let blend = fine_weight(position);
    if blend <= 0.0 { return probe_lighting(position, normal, frame.coarse); }
    if blend >= 1.0 { return probe_lighting(position, normal, frame.fine); }
    return mix(probe_lighting(position, normal, frame.coarse), probe_lighting(position, normal, frame.fine), blend);
}
