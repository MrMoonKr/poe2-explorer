//! 086 복셀 그리드
//! 4³ 격자의 대각선을 따라 (i,i,i)를 행 우선으로 평탄화한다.
pub fn evaluate(x: f32) -> f32 {
    let i = f32::min(f32::floor(4.0 * x), 3.0);
    i + 4.0 * i + 16.0 * i
}
