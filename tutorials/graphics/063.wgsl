// 063 Cook–Torrance
fn evaluate(x: f32) -> f32 {
    let d = 1.0 - 0.75 * x * x;
    let distribution = 0.25 / (3.14159265 * d * d);
    let g = x / (0.125 + 0.875 * x);
    return distribution * 0.04 * g * g / max(4.0 * x * x, 0.00001);
}
