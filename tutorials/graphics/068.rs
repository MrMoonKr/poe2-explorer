//! 068 PCF
//! 이웃 세 곳의 깊이를 각각 비교한 후 통과한 비율을 구한다.
pub fn evaluate(x: f32) -> f32 {
    let depths = [0.3, 0.5, 0.7];
    let mut visible: f32 = 0.0;
    for i in 0..3u32 {
        if x <= depths[i as usize] {
            visible += 1.0;
        }
    }
    visible / 3.0
}
