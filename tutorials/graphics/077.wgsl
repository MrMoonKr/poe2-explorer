// 077 화면 공간 레이 마칭
fn evaluate(x: f32) -> f32 {
    for (var i = 0u; i < 17u; i++) {
        let z = f32(i) / 16.0;
        if (z >= x) {
            return z;
        }
    }
    return 1.0;
}
