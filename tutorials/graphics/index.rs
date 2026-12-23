#[path = "001.rs"]
mod l001;
#[path = "002.rs"]
mod l002;
#[path = "003.rs"]
mod l003;
#[path = "004.rs"]
mod l004;
#[path = "005.rs"]
mod l005;
#[path = "006.rs"]
mod l006;
#[path = "007.rs"]
mod l007;
#[path = "008.rs"]
mod l008;
#[path = "009.rs"]
mod l009;
#[path = "010.rs"]
mod l010;
#[path = "011.rs"]
mod l011;
#[path = "012.rs"]
mod l012;
#[path = "013.rs"]
mod l013;
#[path = "014.rs"]
mod l014;
#[path = "015.rs"]
mod l015;
#[path = "016.rs"]
mod l016;
#[path = "017.rs"]
mod l017;
#[path = "018.rs"]
mod l018;
#[path = "019.rs"]
mod l019;
#[path = "020.rs"]
mod l020;
#[path = "021.rs"]
mod l021;
#[path = "022.rs"]
mod l022;
#[path = "023.rs"]
mod l023;
#[path = "024.rs"]
mod l024;
#[path = "025.rs"]
mod l025;
#[path = "026.rs"]
mod l026;
#[path = "027.rs"]
mod l027;
#[path = "028.rs"]
mod l028;
#[path = "029.rs"]
mod l029;
#[path = "030.rs"]
mod l030;
#[path = "031.rs"]
mod l031;
#[path = "032.rs"]
mod l032;
#[path = "033.rs"]
mod l033;
#[path = "034.rs"]
mod l034;
#[path = "035.rs"]
mod l035;
#[path = "036.rs"]
mod l036;
#[path = "037.rs"]
mod l037;
#[path = "038.rs"]
mod l038;
#[path = "039.rs"]
mod l039;
#[path = "040.rs"]
mod l040;
#[path = "041.rs"]
mod l041;
#[path = "042.rs"]
mod l042;
#[path = "043.rs"]
mod l043;
#[path = "044.rs"]
mod l044;
#[path = "045.rs"]
mod l045;
#[path = "046.rs"]
mod l046;
#[path = "047.rs"]
mod l047;
#[path = "048.rs"]
mod l048;
#[path = "049.rs"]
mod l049;
#[path = "050.rs"]
mod l050;
#[path = "051.rs"]
mod l051;
#[path = "052.rs"]
mod l052;
#[path = "053.rs"]
mod l053;
#[path = "054.rs"]
mod l054;
#[path = "055.rs"]
mod l055;
#[path = "056.rs"]
mod l056;
#[path = "057.rs"]
mod l057;
#[path = "058.rs"]
mod l058;
#[path = "059.rs"]
mod l059;
#[path = "060.rs"]
mod l060;
#[path = "061.rs"]
mod l061;
#[path = "062.rs"]
mod l062;
#[path = "063.rs"]
mod l063;
#[path = "064.rs"]
mod l064;
#[path = "065.rs"]
mod l065;
#[path = "066.rs"]
mod l066;
#[path = "067.rs"]
mod l067;
#[path = "068.rs"]
mod l068;
#[path = "069.rs"]
mod l069;
#[path = "070.rs"]
mod l070;
#[path = "071.rs"]
mod l071;
#[path = "072.rs"]
mod l072;
#[path = "073.rs"]
mod l073;
#[path = "074.rs"]
mod l074;
#[path = "075.rs"]
mod l075;
#[path = "076.rs"]
mod l076;
#[path = "077.rs"]
mod l077;
#[path = "078.rs"]
mod l078;
#[path = "079.rs"]
mod l079;
#[path = "080.rs"]
mod l080;
#[path = "081.rs"]
mod l081;
#[path = "082.rs"]
mod l082;
#[path = "083.rs"]
mod l083;
#[path = "084.rs"]
mod l084;
#[path = "085.rs"]
mod l085;
#[path = "086.rs"]
mod l086;
#[path = "087.rs"]
mod l087;
#[path = "088.rs"]
mod l088;
#[path = "089.rs"]
mod l089;
#[path = "090.rs"]
mod l090;
#[path = "091.rs"]
mod l091;
#[path = "092.rs"]
mod l092;
#[path = "093.rs"]
mod l093;
#[path = "094.rs"]
mod l094;
#[path = "095.rs"]
mod l095;
#[path = "096.rs"]
mod l096;
#[path = "097.rs"]
mod l097;
#[path = "098.rs"]
mod l098;
#[path = "099.rs"]
mod l099;
#[path = "100.rs"]
mod l100;
const LESSONS: &[Lesson] = &[
    Lesson {
        title: "001 화면과 픽셀",
        cpu: l001::evaluate,
        shader: include_str!("001.wgsl"),
    },
    Lesson {
        title: "002 CPU와 GPU",
        cpu: l002::evaluate,
        shader: include_str!("002.wgsl"),
    },
    Lesson {
        title: "003 해상도",
        cpu: l003::evaluate,
        shader: include_str!("003.wgsl"),
    },
    Lesson {
        title: "004 RGBA 합성",
        cpu: l004::evaluate,
        shader: include_str!("004.wgsl"),
    },
    Lesson {
        title: "005 색상 정밀도",
        cpu: l005::evaluate,
        shader: include_str!("005.wgsl"),
    },
    Lesson {
        title: "006 sRGB 디코딩",
        cpu: l006::evaluate,
        shader: include_str!("006.wgsl"),
    },
    Lesson {
        title: "007 프레임 시간",
        cpu: l007::evaluate,
        shader: include_str!("007.wgsl"),
    },
    Lesson {
        title: "008 화면 초기화",
        cpu: l008::evaluate,
        shader: include_str!("008.wgsl"),
    },
    Lesson {
        title: "009 스칼라와 벡터",
        cpu: l009::evaluate,
        shader: include_str!("009.wgsl"),
    },
    Lesson {
        title: "010 방향 벡터",
        cpu: l010::evaluate,
        shader: include_str!("010.wgsl"),
    },
    Lesson {
        title: "011 길이와 정규화",
        cpu: l011::evaluate,
        shader: include_str!("011.wgsl"),
    },
    Lesson {
        title: "012 내적",
        cpu: l012::evaluate,
        shader: include_str!("012.wgsl"),
    },
    Lesson {
        title: "013 외적",
        cpu: l013::evaluate,
        shader: include_str!("013.wgsl"),
    },
    Lesson {
        title: "014 삼각함수",
        cpu: l014::evaluate,
        shader: include_str!("014.wgsl"),
    },
    Lesson {
        title: "015 행렬 곱",
        cpu: l015::evaluate,
        shader: include_str!("015.wgsl"),
    },
    Lesson {
        title: "016 동차 좌표",
        cpu: l016::evaluate,
        shader: include_str!("016.wgsl"),
    },
    Lesson {
        title: "017 역전치 행렬",
        cpu: l017::evaluate,
        shader: include_str!("017.wgsl"),
    },
    Lesson {
        title: "018 선형 보간",
        cpu: l018::evaluate,
        shader: include_str!("018.wgsl"),
    },
    Lesson {
        title: "019 장치와 큐",
        cpu: l019::evaluate,
        shader: include_str!("019.wgsl"),
    },
    Lesson {
        title: "020 GPU 버퍼",
        cpu: l020::evaluate,
        shader: include_str!("020.wgsl"),
    },
    Lesson {
        title: "021 정점 버퍼",
        cpu: l021::evaluate,
        shader: include_str!("021.wgsl"),
    },
    Lesson {
        title: "022 인덱스 버퍼",
        cpu: l022::evaluate,
        shader: include_str!("022.wgsl"),
    },
    Lesson {
        title: "023 정점 셰이더",
        cpu: l023::evaluate,
        shader: include_str!("023.wgsl"),
    },
    Lesson {
        title: "024 래스터화",
        cpu: l024::evaluate,
        shader: include_str!("024.wgsl"),
    },
    Lesson {
        title: "025 프래그먼트 셰이더",
        cpu: l025::evaluate,
        shader: include_str!("025.wgsl"),
    },
    Lesson {
        title: "026 렌더 파이프라인",
        cpu: l026::evaluate,
        shader: include_str!("026.wgsl"),
    },
    Lesson {
        title: "027 Uniform과 Bind Group",
        cpu: l027::evaluate,
        shader: include_str!("027.wgsl"),
    },
    Lesson {
        title: "028 렌더 패스와 명령 기록",
        cpu: l028::evaluate,
        shader: include_str!("028.wgsl"),
    },
    Lesson {
        title: "029 자료형 변환",
        cpu: l029::evaluate,
        shader: include_str!("029.wgsl"),
    },
    Lesson {
        title: "030 행렬과 벡터",
        cpu: l030::evaluate,
        shader: include_str!("030.wgsl"),
    },
    Lesson {
        title: "031 시맨틱과 입출력",
        cpu: l031::evaluate,
        shader: include_str!("031.wgsl"),
    },
    Lesson {
        title: "032 상수 버퍼",
        cpu: l032::evaluate,
        shader: include_str!("032.wgsl"),
    },
    Lesson {
        title: "033 레지스터와 바인딩",
        cpu: l033::evaluate,
        shader: include_str!("033.wgsl"),
    },
    Lesson {
        title: "034 텍스처와 샘플러",
        cpu: l034::evaluate,
        shader: include_str!("034.wgsl"),
    },
    Lesson {
        title: "035 내장 함수",
        cpu: l035::evaluate,
        shader: include_str!("035.wgsl"),
    },
    Lesson {
        title: "036 패딩과 정렬",
        cpu: l036::evaluate,
        shader: include_str!("036.wgsl"),
    },
    Lesson {
        title: "037 인클루드와 매크로",
        cpu: l037::evaluate,
        shader: include_str!("037.wgsl"),
    },
    Lesson {
        title: "038 포팅 검증",
        cpu: l038::evaluate,
        shader: include_str!("038.wgsl"),
    },
    Lesson {
        title: "039 로컬 공간",
        cpu: l039::evaluate,
        shader: include_str!("039.wgsl"),
    },
    Lesson {
        title: "040 월드 공간",
        cpu: l040::evaluate,
        shader: include_str!("040.wgsl"),
    },
    Lesson {
        title: "041 뷰 공간",
        cpu: l041::evaluate,
        shader: include_str!("041.wgsl"),
    },
    Lesson {
        title: "042 원근 투영",
        cpu: l042::evaluate,
        shader: include_str!("042.wgsl"),
    },
    Lesson {
        title: "043 클립 공간과 NDC",
        cpu: l043::evaluate,
        shader: include_str!("043.wgsl"),
    },
    Lesson {
        title: "044 깊이 버퍼",
        cpu: l044::evaluate,
        shader: include_str!("044.wgsl"),
    },
    Lesson {
        title: "045 직교와 원근",
        cpu: l045::evaluate,
        shader: include_str!("045.wgsl"),
    },
    Lesson {
        title: "046 월드 위치 복원",
        cpu: l046::evaluate,
        shader: include_str!("046.wgsl"),
    },
    Lesson {
        title: "047 메시 구조",
        cpu: l047::evaluate,
        shader: include_str!("047.wgsl"),
    },
    Lesson {
        title: "048 UV 매핑",
        cpu: l048::evaluate,
        shader: include_str!("048.wgsl"),
    },
    Lesson {
        title: "049 텍스처 필터",
        cpu: l049::evaluate,
        shader: include_str!("049.wgsl"),
    },
    Lesson {
        title: "050 밉맵과 LOD",
        cpu: l050::evaluate,
        shader: include_str!("050.wgsl"),
    },
    Lesson {
        title: "051 법선과 접선",
        cpu: l051::evaluate,
        shader: include_str!("051.wgsl"),
    },
    Lesson {
        title: "052 노멀 맵과 TBN",
        cpu: l052::evaluate,
        shader: include_str!("052.wgsl"),
    },
    Lesson {
        title: "053 머티리얼 채널 패킹",
        cpu: l053::evaluate,
        shader: include_str!("053.wgsl"),
    },
    Lesson {
        title: "054 스키닝",
        cpu: l054::evaluate,
        shader: include_str!("054.wgsl"),
    },
    Lesson {
        title: "055 환경광",
        cpu: l055::evaluate,
        shader: include_str!("055.wgsl"),
    },
    Lesson {
        title: "056 Lambert 확산 반사",
        cpu: l056::evaluate,
        shader: include_str!("056.wgsl"),
    },
    Lesson {
        title: "057 방향광",
        cpu: l057::evaluate,
        shader: include_str!("057.wgsl"),
    },
    Lesson {
        title: "058 점광원",
        cpu: l058::evaluate,
        shader: include_str!("058.wgsl"),
    },
    Lesson {
        title: "059 스포트라이트",
        cpu: l059::evaluate,
        shader: include_str!("059.wgsl"),
    },
    Lesson {
        title: "060 거리 감쇠",
        cpu: l060::evaluate,
        shader: include_str!("060.wgsl"),
    },
    Lesson {
        title: "061 Blinn–Phong",
        cpu: l061::evaluate,
        shader: include_str!("061.wgsl"),
    },
    Lesson {
        title: "062 PBR과 BRDF",
        cpu: l062::evaluate,
        shader: include_str!("062.wgsl"),
    },
    Lesson {
        title: "063 Cook–Torrance",
        cpu: l063::evaluate,
        shader: include_str!("063.wgsl"),
    },
    Lesson {
        title: "064 환경 맵과 IBL",
        cpu: l064::evaluate,
        shader: include_str!("064.wgsl"),
    },
    Lesson {
        title: "065 가시성",
        cpu: l065::evaluate,
        shader: include_str!("065.wgsl"),
    },
    Lesson {
        title: "066 그림자 맵",
        cpu: l066::evaluate,
        shader: include_str!("066.wgsl"),
    },
    Lesson {
        title: "067 Shadow Bias",
        cpu: l067::evaluate,
        shader: include_str!("067.wgsl"),
    },
    Lesson {
        title: "068 PCF",
        cpu: l068::evaluate,
        shader: include_str!("068.wgsl"),
    },
    Lesson {
        title: "069 캐스케이드 그림자",
        cpu: l069::evaluate,
        shader: include_str!("069.wgsl"),
    },
    Lesson {
        title: "070 SSAO",
        cpu: l070::evaluate,
        shader: include_str!("070.wgsl"),
    },
    Lesson {
        title: "071 렌더 타깃",
        cpu: l071::evaluate,
        shader: include_str!("071.wgsl"),
    },
    Lesson {
        title: "072 전체 화면 삼각형",
        cpu: l072::evaluate,
        shader: include_str!("072.wgsl"),
    },
    Lesson {
        title: "073 Forward Rendering",
        cpu: l073::evaluate,
        shader: include_str!("073.wgsl"),
    },
    Lesson {
        title: "074 Deferred와 G-buffer",
        cpu: l074::evaluate,
        shader: include_str!("074.wgsl"),
    },
    Lesson {
        title: "075 HDR와 톤매핑",
        cpu: l075::evaluate,
        shader: include_str!("075.wgsl"),
    },
    Lesson {
        title: "076 Bloom",
        cpu: l076::evaluate,
        shader: include_str!("076.wgsl"),
    },
    Lesson {
        title: "077 화면 공간 레이 마칭",
        cpu: l077::evaluate,
        shader: include_str!("077.wgsl"),
    },
    Lesson {
        title: "078 시간 누적",
        cpu: l078::evaluate,
        shader: include_str!("078.wgsl"),
    },
    Lesson {
        title: "079 컴퓨트 파이프라인",
        cpu: l079::evaluate,
        shader: include_str!("079.wgsl"),
    },
    Lesson {
        title: "080 워크그룹",
        cpu: l080::evaluate,
        shader: include_str!("080.wgsl"),
    },
    Lesson {
        title: "081 스토리지 버퍼",
        cpu: l081::evaluate,
        shader: include_str!("081.wgsl"),
    },
    Lesson {
        title: "082 스토리지 텍스처",
        cpu: l082::evaluate,
        shader: include_str!("082.wgsl"),
    },
    Lesson {
        title: "083 공유 메모리와 배리어",
        cpu: l083::evaluate,
        shader: include_str!("083.wgsl"),
    },
    Lesson {
        title: "084 원자 연산과 리덕션",
        cpu: l084::evaluate,
        shader: include_str!("084.wgsl"),
    },
    Lesson {
        title: "085 Hi-Z 깊이 피라미드",
        cpu: l085::evaluate,
        shader: include_str!("085.wgsl"),
    },
    Lesson {
        title: "086 복셀 그리드",
        cpu: l086::evaluate,
        shader: include_str!("086.wgsl"),
    },
    Lesson {
        title: "087 렌더링 방정식",
        cpu: l087::evaluate,
        shader: include_str!("087.wgsl"),
    },
    Lesson {
        title: "088 광선과 평면",
        cpu: l088::evaluate,
        shader: include_str!("088.wgsl"),
    },
    Lesson {
        title: "089 반구 샘플링",
        cpu: l089::evaluate,
        shader: include_str!("089.wgsl"),
    },
    Lesson {
        title: "090 몬테카를로 적분",
        cpu: l090::evaluate,
        shader: include_str!("090.wgsl"),
    },
    Lesson {
        title: "091 1회 반사 GI",
        cpu: l091::evaluate,
        shader: include_str!("091.wgsl"),
    },
    Lesson {
        title: "092 다중 반사 GI",
        cpu: l092::evaluate,
        shader: include_str!("092.wgsl"),
    },
    Lesson {
        title: "093 조도 프로브",
        cpu: l093::evaluate,
        shader: include_str!("093.wgsl"),
    },
    Lesson {
        title: "094 구면 조화 함수",
        cpu: l094::evaluate,
        shader: include_str!("094.wgsl"),
    },
    Lesson {
        title: "095 반구 조화 함수",
        cpu: l095::evaluate,
        shader: include_str!("095.wgsl"),
    },
    Lesson {
        title: "096 프로브 보간",
        cpu: l096::evaluate,
        shader: include_str!("096.wgsl"),
    },
    Lesson {
        title: "097 GI 캐스케이드",
        cpu: l097::evaluate,
        shader: include_str!("097.wgsl"),
    },
    Lesson {
        title: "098 화면 공간 GI와 복셀",
        cpu: l098::evaluate,
        shader: include_str!("098.wgsl"),
    },
    Lesson {
        title: "099 SH 업스케일링",
        cpu: l099::evaluate,
        shader: include_str!("099.wgsl"),
    },
    Lesson {
        title: "100 GI 통합과 검증",
        cpu: l100::evaluate,
        shader: include_str!("100.wgsl"),
    },
];
