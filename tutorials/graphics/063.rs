//! 063 Cook–Torrance
//! 시선과 광원이 같은 방향이고 N·V=N·L=x인 경우다. α=0.5인 GGX 분포와 Schlick 기하항을 쓴다. V·H=1이라 F는 0.04다.
pub fn evaluate(x: f32) -> f32 {
    let d = 1.0 - 0.75 * x * x;
    let distribution = 0.25 / (3.14159265 * d * d);
    let g = x / (0.125 + 0.875 * x);
    distribution * 0.04 * g * g / f32::max(4.0 * x * x, 0.00001)
}
