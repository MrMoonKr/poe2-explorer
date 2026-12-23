//! 017 역전치 행렬
//! x축을 1~4배 늘리면 법선 (1,1)의 x 성분에는 역수를 적용한 뒤 정규화한다.
pub fn evaluate(x: f32) -> f32 {
    let scale = 1.0 + 3.0 * x;
    1.0 / f32::sqrt(1.0 + scale * scale)
}
