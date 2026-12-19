// Screen derivatives keep the grid stable when zooming.
fn floor_grid(world: vec3f) -> vec3f {
    let grid = abs(fract(world.xz - 0.5) - 0.5) / max(fwidth(world.xz), vec2f(0.001));
    let fade = 1.0 - smoothstep(4.0, 16.0, distance(world, frame.eye.xyz));
    let line = (1.0 - min(min(grid.x, grid.y), 1.0)) * fade;
    return mix(vec3f(0.07, 0.08, 0.10), vec3f(0.28), line);
}
