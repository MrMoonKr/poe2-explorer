//! 069 캐스케이드 그림자
//! 카메라 거리 x를 3개 구간으로 나눠 그림자 맵 번호를 결정한다.
pub fn evaluate(x: f32) -> f32 {
    if x < 0.2 {
        return 0.0;
    }
    if x < 0.6 {
        return 1.0;
    }
    2.0
}
