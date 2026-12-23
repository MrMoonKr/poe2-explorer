//! 029 자료형 변환
//! float에서 uint로 변환하면 양수의 소수부를 버린다. WGSL에서는 변환을 명시한다.
pub fn evaluate(x: f32) -> f32 {
    (x * 7.0) as u32 as f32
}
