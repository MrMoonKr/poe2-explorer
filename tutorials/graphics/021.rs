//! 021 정점 버퍼
//! 위치 3개와 UV 2개가 모두 f32인 정점에서 UV 시작 주소를 구한다.
pub fn evaluate(x: f32) -> f32 {
    let vertex = f32::floor(2.0 * x);
    vertex * 20.0 + 12.0
}
