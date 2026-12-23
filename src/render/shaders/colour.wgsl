// Colour helpers shared by every pass. The scene texture holds linear colour; `present` encodes it for the screen.

// The picture's tone curve, applied once in `present`: light up to 0.9 shows as it is and brighter light rolls off toward 1.
// The game multiplies by its exposure and grades through the area's 3D table; the curve rolls off highlights after optional grading.
fn tonemap(c: vec3<f32>) -> vec3<f32> {
    return min(c, vec3<f32>(0.9)) + 0.1 * (1.0 - exp(-max(c - 0.9, vec3<f32>(0.0)) / 0.1));
}

// Glow runs far above what a pixel shows, so it is brought down as a whole rather than each channel clipping to white.
fn keep_hue(c: vec3<f32>) -> vec3<f32> {
    let peak = max(max(c.r, c.g), c.b);
    if (peak > 0.8) {
        return c * (0.8 + 0.2 * (1.0 - exp((0.8 - peak) / 0.2))) / peak;
    }
    return c;
}

// A colour picked for the screen (sRGB) as linear light, and back: the game's OETF_REC709 (shaders/include/oetf.hlsl)
// and its inverse, the same curve an sRGB target applies on write.
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v / 12.92, v <= vec3<f32>(0.04045));
}

fn encode_display(c: vec3<f32>) -> vec3<f32> {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3<f32>(0.0031308));
}
