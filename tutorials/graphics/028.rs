//! 028 렌더 패스와 명령 기록
//! 첫 패스가 밝기 x를 저장하고 두 번째 패스가 그 위에 흰색을 알파 0.25로 그린다.
pub fn evaluate(x: f32) -> f32 {
    let stored = x;
    0.25 + stored * 0.75
}
