//! 081 스토리지 버퍼
//! 각 원소에 별도 가중치를 적용한다. 입력을 4개 구간으로 나눈다.
pub fn evaluate(x: f32) -> f32 {
    let index = (f32::min(3.0, f32::floor(x * 4.0))) as u32;
    let weights = [1.0, 0.5, 0.25, 0.125];
    weights[index as usize] * x
}
