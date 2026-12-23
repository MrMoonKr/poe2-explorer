//! 050 밉맵과 LOD
//! 한 픽셀에 걸치는 텍셀 수가 두 배면 밉 레벨이 하나 증가한다.
pub fn evaluate(x: f32) -> f32 {
    let footprint = 1.0 + 15.0 * x;
    f32::log2(footprint)
}
