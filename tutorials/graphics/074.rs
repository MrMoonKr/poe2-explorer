//! 074 Deferred와 G-buffer
//! RGBA8 두 장과 32비트 깊이를 저장하는 데 드는 MiB를 면적 비율 x에 따라 계산한다.
pub fn evaluate(x: f32) -> f32 {
    1920.0 * 1080.0 * x * 12.0 / 1048576.0
}
