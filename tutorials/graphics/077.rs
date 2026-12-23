//! 077 화면 공간 레이 마칭
//! 깊이 0에서 1까지 16회 전진해 장면 깊이 x를 처음 통과한 위치를 반환한다.
pub fn evaluate(x: f32) -> f32 {
    for i in 0..17u32 {
        let z = (i as f32) / 16.0;
        if z >= x {
            return z;
        }
    }
    1.0
}
