//! 022 인덱스 버퍼
//! 사각형을 구성하는 삼각형 두 개가 정점 0과 2를 공유한다.
pub fn evaluate(x: f32) -> f32 {
    let indices = [0u32, 1u32, 2u32, 0u32, 2u32, 3u32];
    indices[f32::min(f32::floor(x * 6.0), 5.0) as usize] as f32
}
