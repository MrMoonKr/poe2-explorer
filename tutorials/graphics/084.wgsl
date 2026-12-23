// 084 원자 연산과 리덕션
fn evaluate(x: f32) -> f32 {
    var hits = 0.0;
    for (var i = 0u; i < 4u; i++) {
        if (f32(i) * 0.25 < x) {
            hits += 1.0;
        }
    }
    return hits;
}
