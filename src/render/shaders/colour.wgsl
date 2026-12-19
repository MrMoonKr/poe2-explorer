// Colour helpers shared by every pass. The scene texture holds linear colour; `present` encodes it for the screen.

// Rolls highlights above 0.8 off toward 1 instead of clipping them.
fn shoulder(c: vec3<f32>) -> vec3<f32> {
    return min(c, vec3<f32>(0.8)) + 0.2 * (1.0 - exp(-max(c - 0.8, vec3<f32>(0.0)) / 0.2));
}

// Glow runs far above what a pixel shows, so it is brought down as a whole rather than each channel clipping to white.
fn keep_hue(c: vec3<f32>) -> vec3<f32> {
    let peak = max(max(c.r, c.g), c.b);
    if (peak > 0.8) {
        return c * (0.8 + 0.2 * (1.0 - exp((0.8 - peak) / 0.2))) / peak;
    }
    return c;
}

// A colour picked for the screen (gamma 2.2) as linear light, and back.
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn encode_display(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}
