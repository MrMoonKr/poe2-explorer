//! 040 월드 공간
//! 로컬 위치를 두 배 확대한 뒤 월드에서 3만큼 이동한다.
pub fn evaluate(x: f32) -> f32 {
    let local = 2.0 * x - 1.0;
    local * 2.0 + 3.0
}
