//! 008 화면 초기화
//! 선형 clear 색상 x를 8비트 UNORM 대상에 저장할 정수로 변환한다.
pub fn evaluate(x: f32) -> f32 {
    f32::floor(255.0 * x + 0.5)
}
