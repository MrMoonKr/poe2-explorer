//! 047 메시 구조
//! 삼각형 수를 1~65개로 늘리며 u16 인덱스 목록의 바이트 수를 구한다.
pub fn evaluate(x: f32) -> f32 {
    let triangles = 1.0 + f32::floor(x * 64.0);
    triangles * 3.0 * 2.0
}
