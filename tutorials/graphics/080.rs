//! 080 워크그룹
//! 입력 순번 0~128을 64개씩 묶고 그룹 안에서의 로컬 번호를 구한다.
pub fn evaluate(x: f32) -> f32 {
    let index = (x * 128.0) as u32;
    (index % 64u32) as f32
}
