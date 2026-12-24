use crate::io::inp::parse_inp_str;
use crate::model::analysis::allocate_customer_points;
use crate::model::network::{CustomerPoint, NetworkModel};

pub const DEMO_INP: &str = r#"[TITLE]
Semarang Sector Demo — 24h EPS Water Distribution Network (SI)

[JUNCTIONS]
;ID       Elev    Demand  Pattern
J1        12.0    0.0     
J2        14.0    4.5     P_DOM
J3        16.5    6.2     P_DOM
J4        18.0    5.0     P_DOM
J5        15.0    8.5     P_COM
J6        13.5    7.0     P_COM
J7        19.5    4.0     P_DOM
J8        21.0    5.5     P_DOM
J9        17.0    6.0     P_DOM
J10       14.5    7.5     P_COM
J11       16.0    4.8     P_DOM

[RESERVOIRS]
;ID       Head    Pattern
R_IPA     18.0    

[TANKS]
;ID       Elev    InitLvl MinLvl  MaxLvl  Diam    MinVol
T_NORTH   48.0    3.2     0.8     6.0     14.0    0

[PIPES]
;ID       Node1   Node2   Length  Diam    Roughness  MinorLoss  Status
P1        J1      J2      420     300     130        0          Open
P2        J2      J3      380     250     130        0          Open
P3        J3      J4      410     200     130        0          Open
P4        J2      J6      360     250     130        0          Open
P5        J6      J5      390     200     130        0          Open
P6        J3      J5      350     200     130        0          Open
P7        J5      J9      440     200     130        0          Open
P8        J4      J7      370     150     130        0          Open
P9        J7      J8      390     150     130        0          Open
P10       J4      J9      360     200     130        0          Open
P11       J9      J8      380     150     130        0          Open
P12       J6      J10     430     200     130        0          Open
P13       J10     J11     390     150     130        0          Open
P14       J9      J11     340     150     130        0          Open
P15       J3      T_NORTH 320     250     130        0          Open

[PUMPS]
;ID       Node1   Node2   Parameters
PU1       R_IPA   J1      HEAD C_PUMP1

[VALVES]
;ID       Node1   Node2   Diam    Type    Setting    MinorLoss
V1        J5      J10     200     PRV     26.0       0

[PATTERNS]
;ID       Multipliers
P_DOM     0.55 0.45 0.40 0.45 0.65 1.05 1.45 1.55 1.35 1.15 1.05 1.00
P_DOM     0.95 0.90 0.92 1.05 1.25 1.48 1.50 1.30 1.08 0.88 0.72 0.60
P_COM     0.40 0.35 0.35 0.40 0.55 0.80 1.10 1.35 1.50 1.55 1.50 1.45
P_COM     1.40 1.35 1.30 1.25 1.15 1.00 0.85 0.70 0.60 0.50 0.45 0.40

[CURVES]
;ID       X-Value Y-Value
C_PUMP1   0       52
C_PUMP1   55      42
C_PUMP1   110     22

[CONTROLS]
LINK PU1 CLOSED IF NODE T_NORTH ABOVE 5.6
LINK PU1 OPEN IF NODE T_NORTH BELOW 1.4

[TIMES]
Duration           24:00
Hydraulic Timestep 1:00
Pattern Timestep   1:00
Report Timestep    1:00

[OPTIONS]
Units              LPS
Headloss           H-W
Specific Gravity   1.0
Viscosity          1.0
Trials             40
Accuracy           0.001

[COORDINATES]
;Node     X-Coord   Y-Coord
R_IPA     80.0      360.0
J1        210.0     360.0
J2        380.0     360.0
J3        570.0     430.0
T_NORTH   570.0     610.0
J4        790.0     450.0
J5        580.0     260.0
J6        380.0     210.0
J7        990.0     490.0
J8        1010.0    290.0
J9        800.0     270.0
J10       560.0     90.0
J11       810.0     100.0

[VERTICES]
P15       570.0     520.0
P8        895.0     485.0
P12       450.0     130.0

[END]
"#;

pub fn demo_network() -> NetworkModel {
    let mut m = parse_inp_str(DEMO_INP).unwrap_or_default();

    // Populate sample custom attributes on pipes
    for (i, l) in m.links.iter_mut().enumerate() {
        l.custom_attrs.insert("kode_aset".into(), format!("PDAM-SMG-{:03}", i + 1));
        l.custom_attrs.insert("tahun_pasang".into(), if i % 3 == 0 { "2018".into() } else { "2023".into() });
        l.custom_attrs.insert("material".into(), if l.diameter >= 250.0 { "DCI".into() } else { "HDPE".into() });
    }

    // Add realistic residential & commercial Customer Points (L/day)
    let sample_cps = [
        ("SR-01", 650.0, 465.0, 24_000.0),
        ("SR-02", 720.0, 420.0, 18_500.0),
        ("SR-03", 865.0, 505.0, 32_000.0),
        ("SR-04", 945.0, 445.0, 21_000.0),
        ("SR-05", 1030.0, 390.0, 26_000.0),
        ("SR-06", 895.0, 310.0, 19_500.0),
        ("SR-07", 680.0, 240.0, 45_000.0),
        ("SR-08", 470.0, 200.0, 35_000.0),
        ("SR-09", 470.0, 105.0, 28_000.0),
        ("SR-10", 675.0, 72.0, 22_000.0),
        ("SR-11", 830.0, 185.0, 30_000.0),
        ("SR-12", 740.0, 125.0, 17_500.0),
    ];
    for (id, x, y, d) in sample_cps {
        let mut cp = CustomerPoint::new(id.into(), x, y, d);
        cp.pattern = "P_DOM".into();
        m.customers.push(cp);
    }

    let _ = allocate_customer_points(&mut m);
    m
}
