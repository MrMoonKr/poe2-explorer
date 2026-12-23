//! 084 원자 연산과 리덕션
//! 네 표본 중 x보다 작은 값의 수를 순차 집계한다. 병렬 버전에서는 공유 카운터 증가에 atomicAdd가 필요하다.
pub fn evaluate(x: f32) -> f32 {
    let mut hits: f32 = 0.0;
    for i in 0..4u32 {
        if (i as f32) * 0.25 < x {
            hits += 1.0;
        }
    }
    hits
}
