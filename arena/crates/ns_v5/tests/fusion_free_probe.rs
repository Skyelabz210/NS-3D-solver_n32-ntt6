//! Probe: are the per-tray Biot-Savart outputs readings of one integer?
//! Run: cargo test --release -p ns_regularity --test fusion_free_probe -- --nocapture
use ns_regularity::ns3d::{modinv, mulmod, submod};
use ns_regularity::ns3d_n32::{garner4, Vort3D, N};
use ns_regularity::ns3d_n32_ntt6::{garner6_centered_i128, intt3d_ext, ntt3d_ext, I_MOD_6, NTT_PRIMES_6};
use std::thread;

fn cf(k: usize) -> i64 { if k <= N / 2 { k as i64 } else { k as i64 - N as i64 } }

/// ux residues on tray pi (same spectral formula as canonical biot_savart).
fn ux_tray(w: &Vort3D, pi: usize) -> Box<[[[u64; N]; N]; N]> {
    let p = NTT_PRIMES_6[pi];
    let ip = I_MOD_6[pi];
    let red = |f: &[[[i64; N]; N]; N]| {
        let mut g = [[[0i64; N]; N]; N];
        for i in 0..N { for j in 0..N { for k in 0..N { g[i][j][k] = f[i][j][k].rem_euclid(p as i64); }}}
        g
    };
    let wy = ntt3d_ext(&red(&w.wy), pi);
    let wz = ntt3d_ext(&red(&w.wz), pi);
    let s = |kv: i64, x: u64| if kv >= 0 { mulmod(kv as u64 % p, x, p) } else { submod(0, mulmod((-kv) as u64 % p, x, p), p) };
    let mut h = Box::new([[[0u64; N]; N]; N]);
    for a in 0..N { for b in 0..N { for c in 0..N {
        let (kx, ky, kz) = (cf(a), cf(b), cf(c));
        let q = kx * kx + ky * ky + kz * kz;
        if q == 0 { continue; }
        let inv = modinv(q as u64 % p, p);
        let cx = submod(s(ky, mulmod(wz[a][b][c], inv, p)), s(kz, mulmod(wy[a][b][c], inv, p)), p);
        h[a][b][c] = mulmod(ip, cx, p);
    }}}
    intt3d_ext(&*h, pi)
}

fn probe(name: &str, w: Vort3D) -> (usize, usize) {
    let trays: Vec<_> = (0..6).map(|pi| ux_tray(&w, pi)).collect();
    let mut mism = 0;
    let mut nonzero = 0;
    for i in 0..N { for j in 0..N { for k in 0..N {
        let r4 = [trays[0][i][j][k], trays[1][i][j][k], trays[2][i][j][k], trays[3][i][j][k]];
        let r6 = std::array::from_fn(|t| trays[t][i][j][k]);
        let g4 = garner4(r4) as i128;
        if g4 != 0 { nonzero += 1; }
        if g4 != garner6_centered_i128(r6) { mism += 1; }
    }}}
    println!("{name}: cells={} nonzero_g4={nonzero} g4!=g6 cells={mism}", N * N * N);
    (nonzero, mism)
}

#[test]
fn tray_agreement_of_fused_velocity() {
    thread::Builder::new().stack_size(256 << 20).spawn(|| {
        let tg = Vort3D::taylor_green(100);
        let (nz, m) = probe("taylor_green(100)", tg);
        assert_eq!((nz, m), (0, 0), "TG ux is identically zero on every tray");
        let mut w = Vort3D::taylor_green(0);
        let mut h: u64 = 20261211;
        for i in 0..N { for j in 0..N { for k in 0..N {
            h = h.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            w.wy[i][j][k] = ((h >> 33) % 201) as i64 - 100;
            h = h.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            w.wz[i][j][k] = ((h >> 33) % 201) as i64 - 100;
        }}}
        probe("random |w|<=100", w);
        let mut d = Vort3D::taylor_green(0);
        d.wz[0][0][0] = 1;
        probe("unit impulse wz(0,0,0)=1", d);
        let abc = Vort3D::abc_flow(100);
        probe("abc_flow(100)", abc);
    }).unwrap().join().unwrap();
}

#[test]
fn canonical_velocity_of_unit_impulse() {
    thread::Builder::new().stack_size(256 << 20).spawn(|| {
        let mut d = Vort3D::taylor_green(0);
        d.wz[0][0][0] = 1;
        let u = ns_regularity::ns3d_n32::biot_savart(&d);
        let pts = [(0, 1, 0), (0, 31, 0), (1, 0, 0), (5, 7, 9), (16, 16, 16)];
        for (i, j, k) in pts { println!("unit impulse: ux{:?} = {}", (i, j, k), u.ux[i][j][k]); }
        let max = u.ux.iter().flatten().flatten().map(|v| v.abs()).max().unwrap();
        let nz = u.ux.iter().flatten().flatten().filter(|v| **v != 0).count();
        println!("unit impulse: max|ux| = {max}, nonzero cells = {nz}");
        let mut d2 = Vort3D::taylor_green(0);
        d2.wz[0][0][0] = 2;
        let u2 = ns_regularity::ns3d_n32::biot_savart(&d2);
        let lin = (0..N).all(|i| (0..N).all(|j| (0..N).all(|k| u2.ux[i][j][k] == 2 * u.ux[i][j][k])));
        println!("doubling the impulse doubles ux in every cell: {lin}");
    }).unwrap().join().unwrap();
}

/// The cyclic round-trip family under the exact-division tray step.
#[test]
fn cyclic_family_under_tray_step() {
    use ns_regularity::ns3d_n32::NsParams;
    use ns_regularity::ns3d_n32_tray::{tray_biot_savart, tray_step, TrayVort};
    thread::Builder::new().stack_size(512 << 20).spawn(|| {
        const M: i64 = 30_030;
        const COS: [i64; 4] = [1, 0, -1, 0];
        let params = NsParams { nu_scaled: 1, dt_latt: 1 };
        for x in [-M, 0, M, 2050] {
            let mut w = Vort3D::taylor_green(0);
            for i in 0..N { for j in 0..N { for k in 0..N {
                w.wx[i][j][k] = 8 * M * COS[j % 4];
                w.wy[i][j][k] = 8 * M * COS[k % 4];
                w.wz[i][j][k] = 8 * x * COS[i % 4];
            }}}
            let mut fixed = 0;
            let mut zero_vel = 0;
            for t in 0..6 {
                let tv = TrayVort::from_i64(&w, t);
                let u = tray_biot_savart(&tv);
                let z = u.ux.iter().flatten().flatten().chain(u.uy.iter().flatten().flatten()).chain(u.uz.iter().flatten().flatten()).all(|v| *v == 0);
                zero_vel += z as usize;
                let n = tray_step(&tv, &params);
                fixed += (n.wx == tv.wx && n.wy == tv.wy && n.wz == tv.wz) as usize;
            }
            let canon = ns_regularity::ns3d_n32::ns_step(&w, &params);
            let canon_fixed = canon.wx == w.wx && canon.wy == w.wy && canon.wz == w.wz;
            println!("cyclic x={x}: trays with zero velocity {zero_vel}/6, trays where step leaves w fixed {fixed}/6, canonical fixed {canon_fixed}");
        }
    }).unwrap().join().unwrap();
}
