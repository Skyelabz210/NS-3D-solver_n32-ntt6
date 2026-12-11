//! Fusion-free N=32 tray step against an independent exact Q(ζ₃₂) oracle.
//! Oracle: `tests/fixtures/gen_tray_step_oracle.py` (standard library only).
//! Run: cargo test --release -p ns_regularity --test fusion_free_tray_step -- --nocapture
use ns_regularity::ns3d_n32::{biot_savart, NsParams, Vort3D, N};
use ns_regularity::ns3d_n32_ntt6::NTT_PRIMES_6;
use ns_regularity::ns3d_n32_tray::{tray_biot_savart, tray_step, TrayVort};
use std::thread;

const ORACLE: &str = include_str!("fixtures/tray_step_oracle.txt");
const TRAY_SRC: &str = include_str!("../src/ns3d_n32_tray.rs");

fn with_stack(f: impl FnOnce() + Send + 'static) {
    thread::Builder::new().stack_size(512 << 20).spawn(f).unwrap().join().unwrap();
}

fn oracle_field() -> Vort3D {
    let mut w = Vort3D::taylor_green(0);
    for (c, v) in [((0, 0, 0), (3, -2, 5)), ((1, 2, 0), (-1, 4, 2))] {
        w.wx[c.0][c.1][c.2] = v.0;
        w.wy[c.0][c.1][c.2] = v.1;
        w.wz[c.0][c.1][c.2] = v.2;
    }
    w
}

#[test]
fn tray_step_matches_exact_oracle_on_every_tray() {
    with_stack(|| {
        let w = oracle_field();
        let params = NsParams { nu_scaled: 7, dt_latt: 3 };
        assert!(ORACLE.starts_with("# nu 7 dt 3"));
        let mut checked = [0usize; 3];
        let mut failed = 0usize;
        for t in 0..6 {
            let tv = TrayVort::from_i64(&w, t);
            let u = tray_biot_savart(&tv);
            let next = tray_step(&tv, &params);
            let next2 = tray_step(&next, &params);
            for line in ORACLE.lines().filter(|l| !l.starts_with('#')) {
                let f: Vec<&str> = line.split_whitespace().collect();
                let n: Vec<usize> = f[1..].iter().map(|s| s.parse().unwrap()).collect();
                if n[0] != t { continue; }
                let (i, j, k, comp, want) = (n[1], n[2], n[3], n[4], n[5] as u64);
                let got = match (f[0], comp) {
                    ("vel", 0) => u.ux[i][j][k], ("vel", 1) => u.uy[i][j][k], ("vel", _) => u.uz[i][j][k],
                    ("next", 0) => next.wx[i][j][k], ("next", 1) => next.wy[i][j][k], ("next", _) => next.wz[i][j][k],
                    (_, 0) => next2.wx[i][j][k], (_, 1) => next2.wy[i][j][k], _ => next2.wz[i][j][k],
                };
                checked[match f[0] { "vel" => 0, "next" => 1, _ => 2 }] += 1;
                if got != want {
                    failed += 1;
                    println!("tray {t} p={} {} ({i},{j},{k}) comp {comp}: got {got} want {want}", NTT_PRIMES_6[t], f[0]);
                }
            }
        }
        println!("oracle agreement: velocity {} , one step {} , two steps {} , mismatches {failed}", checked[0], checked[1], checked[2]);
        assert_eq!(failed, 0);
        assert_eq!(checked, [108, 108, 108]);
    });
}

#[test]
fn tray_velocity_is_linear_and_canonical_fused_velocity_is_not() {
    with_stack(|| {
        let mut a = Vort3D::taylor_green(0);
        a.wz[0][0][0] = 1;
        let mut b = Vort3D::taylor_green(0);
        b.wz[0][0][0] = 2;
        let mut tray_ok = true;
        for t in 0..6 {
            let p = NTT_PRIMES_6[t];
            let ua = tray_biot_savart(&TrayVort::from_i64(&a, t));
            let ub = tray_biot_savart(&TrayVort::from_i64(&b, t));
            for i in 0..N { for j in 0..N { for k in 0..N {
                tray_ok &= ub.ux[i][j][k] == (2 * ua.ux[i][j][k]) % p;
            }}}
        }
        let (ca, cb) = (biot_savart(&a), biot_savart(&b));
        let canon_ok = (0..N).all(|i| (0..N).all(|j| (0..N).all(|k| cb.ux[i][j][k] == 2 * ca.ux[i][j][k])));
        println!("doubling the impulse doubles ux: tray readings {tray_ok}, canonical fused {canon_ok}");
        assert!(tray_ok);
        assert!(!canon_ok);
    });
}

#[test]
fn tray_module_contains_no_fusion() {
    let code: String = TRAY_SRC
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    let mut hits = Vec::new();
    for word in ["garner", "mrc", "mixed_radix", "crt", "to_i64", "to_i128", "clamp", "as i128", "i128"] {
        if code.contains(word) { hits.push(word); }
    }
    println!("fusion identifiers in tray step code: {hits:?}");
    assert!(hits.is_empty());
}
