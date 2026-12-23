//! 092 다중 반사 GI
//! 반사마다 에너지가 절반으로 줄 때 간접광 여섯 항을 더한다.
pub fn evaluate(x: f32) -> f32 {
    let mut energy = x;
    let mut sum = 0.0;
    for _ in 0..6u32 {
        energy *= 0.5;
        sum += energy;
    }
    sum
}
