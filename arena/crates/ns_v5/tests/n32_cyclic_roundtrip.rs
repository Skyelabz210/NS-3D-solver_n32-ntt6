//! Finite source for the cyclic N32 round trip. From `arena/`, run
//! `cargo test --release -p ns_regularity --test n32_cyclic_roundtrip`.
//! Select an input with `CRAM_N32_X` and write its observation with
//! `CRAM_N32_TAPE=/path/source.json` using the `export_source_packet` test.
//! Supply `CRAM_N32_RETURN_X` on replay to compare a signed continuum return
//! with the original finite input. The source coordinate is `wz[0][0][0] / 8`
//! in the closed window [-30030,30030]. The lifting inputs are `primary` in
//! order [2,3,5,7,11,13] and `adjacent` modulo 30031. `diagnostics.ntt_wz_k8`
//! records the six positive-mode coefficients before division by `ntt_factor`
//! in the solver's six transform fields. `diagnostics.post_wx_xz` comes from
//! the canonical step at (0,0,0), (2,0,0), (0,0,2), (2,0,2), in that order.

use ns_regularity::ns3d::{modinv, modpow, mulmod};
use ns_regularity::ns3d_n32::{
    biot_savart, discrete_laplacian, garner4, intt3d, ns_step, ntt3d, Field3D, NsParams, Vort3D,
    I_MOD, N, NS_SCALE, NTT_PRIMES,
};
use ns_regularity::ns3d_n32_crt_v4::{ns_step_crt_v4, CRTVortExtU128};
use ns_regularity::ns3d_n32_ntt6::{
    garner6_centered_i128, intt3d_ext, ntt3d_ext, I_MOD_6, NTT_PRIMES_6, NTT_ROOTS_6,
};
use std::collections::HashSet;
use std::{env, fs, thread};

const M: i64 = 30_030;
const PRIMARY: [i64; 6] = [2, 3, 5, 7, 11, 13];
const COS: [i64; 4] = [1, 0, -1, 0];
const SIN: [i64; 4] = [0, 1, 0, -1];
const MODE: usize = N / 4;
// Each raw component is 8*a*cos. Each of its two DFT coefficients is 4*N^3*a.
const NTT_FACTOR: u64 = 4 * (N as u64).pow(3);
const FOUR_SITES: [[usize; 3]; 4] = [[0, 0, 0], [2, 0, 0], [0, 0, 2], [2, 0, 2]];

fn cyclic_field(x: i64) -> Vort3D {
    assert!((-M..=M).contains(&x), "source outside signed window");
    let mut w = Vort3D::zero();
    for i in 0..N {
        for j in 0..N {
            for k in 0..N {
                w.wx[i][j][k] = 8 * M * COS[j % 4];
                w.wy[i][j][k] = 8 * M * COS[k % 4];
                w.wz[i][j][k] = 8 * x * COS[i % 4];
            }
        }
    }
    w
}

fn coordinate(raw_origin: i64) -> Option<i64> {
    let x = raw_origin / 8;
    (raw_origin % 8 == 0 && (-M..=M).contains(&x)).then_some(x)
}

fn observations(x: i64) -> ([i64; 6], i64) {
    (PRIMARY.map(|p| x.rem_euclid(p)), x.rem_euclid(M + 1))
}

fn on_axis(axis: usize, value: usize) -> [usize; 3] {
    let mut index = [0; 3];
    index[axis] = value;
    index
}

/// Each cyclic component has the same multiplier, -i/k, at its two nonzero
/// wavenumbers. The forward NTT has positive exponents. Since root^8=i on
/// these lanes, the normalized inverse gives -a*sin, including its sign.
fn check_modes(field: &Field3D, axis: usize, amplitude: i64) -> [u64; 6] {
    let [px, py, pz] = on_axis(axis, MODE);
    let [nx, ny, nz] = on_axis(axis, N - MODE);
    let mut positive_modes = [0; 6];
    let mut centered_phases = [[0; 4]; 4];
    for (lane, p) in NTT_PRIMES_6.into_iter().enumerate() {
        let imaginary = I_MOD_6[lane];
        assert_eq!(modpow(NTT_ROOTS_6[lane], MODE as u64, p), imaginary);
        let mut hat = ntt3d_ext(field, lane);
        let pos = hat[px][py][pz];
        let neg = hat[nx][ny][nz];
        assert_eq!(
            pos,
            (NTT_FACTOR as i64 * amplitude).rem_euclid(p as i64) as u64
        );
        assert_eq!(neg, pos);
        positive_modes[lane] = pos;
        if lane < NTT_PRIMES.len() {
            assert_eq!((p, imaginary), (NTT_PRIMES[lane], I_MOD[lane]));
            assert!(*ntt3d(field, lane) == *hat, "canonical forward lane {lane}");
        }
        hat[px][py][pz] = 0;
        hat[nx][ny][nz] = 0;
        assert!(hat.iter().flatten().flatten().all(|&r| r == 0));

        let multiplier = mulmod(imaginary, modinv(MODE as u64, p), p);
        hat[px][py][pz] = mulmod(pos, p - multiplier, p);
        hat[nx][ny][nz] = mulmod(neg, multiplier, p);
        let inverse = intt3d_ext(&hat, lane);
        for (i, plane) in inverse.iter().enumerate() {
            for (j, row) in plane.iter().enumerate() {
                for (k, &value) in row.iter().enumerate() {
                    let phase = [i, j, k][axis] % 4;
                    assert_eq!(value, (-amplitude * SIN[phase]).rem_euclid(p as i64) as u64);
                }
            }
        }
        if lane < NTT_PRIMES.len() {
            let canonical = intt3d(&hat, lane);
            assert!(*canonical == *inverse, "canonical inverse lane {lane}");
            for (phase, residues) in centered_phases.iter_mut().enumerate() {
                let [i, j, k] = on_axis(axis, phase);
                residues[lane] = canonical[i][j][k];
            }
        }
    }
    for (residues, sine) in centered_phases.into_iter().zip(SIN) {
        let raw = garner4(residues);
        assert_eq!(raw, -amplitude * sine);
        assert!(raw.abs() <= M);
        assert_eq!(raw / (N as i64).pow(6), 0);
    }
    positive_modes
}

struct SourcePacket {
    primary: [i64; 6],
    adjacent: i64,
    ntt_wz_k8: [u64; 6],
    post_wx_xz: [i64; 4],
}

impl SourcePacket {
    fn json(&self) -> String {
        format!(
            concat!(
                "{{\"schema\":\"cram-n32-cyclic-source-v1\",",
                "\"primary\":{:?},\"adjacent\":{},",
                "\"diagnostics\":{{\"ntt_factor\":{},\"ntt_wz_k8\":{:?},\"post_wx_xz\":{:?}}}}}\n"
            ),
            self.primary, self.adjacent, NTT_FACTOR, self.ntt_wz_k8, self.post_wx_xz
        )
    }
}

fn measure(w: &Vort3D) -> SourcePacket {
    let measured_x = coordinate(w.wz[0][0][0]).expect("exact raw source chart at the origin");
    let (primary, adjacent) = observations(measured_x);
    check_modes(&w.wx, 1, M);
    check_modes(&w.wy, 2, M);
    let ntt_wz_k8 = check_modes(&w.wz, 0, measured_x);
    let normalized = std::array::from_fn(|lane| {
        let p = NTT_PRIMES_6[lane];
        mulmod(ntt_wz_k8[lane], modinv(NTT_FACTOR % p, p), p)
    });
    assert_eq!(garner6_centered_i128(normalized), i128::from(measured_x));

    let params = NsParams {
        nu_scaled: 1,
        dt_latt: 1,
    };
    let u = biot_savart(w);
    let canonical = ns_step(w, &params);
    let crt = ns_step_crt_v4(&CRTVortExtU128::from_i64(w), &params);
    for (field, velocity, next, crt_next) in [
        (&w.wx, &u.ux, &canonical.wx, &crt.wx),
        (&w.wy, &u.uy, &canonical.wy, &crt.wy),
        (&w.wz, &u.uz, &canonical.wz, &crt.wz),
    ] {
        let lap = discrete_laplacian(field);
        for i in 0..N {
            for j in 0..N {
                for k in 0..N {
                    let original = field[i][j][k];
                    assert_eq!(velocity[i][j][k], 0);
                    assert_eq!(lap[i][j][k], -2 * original);
                    assert!(lap[i][j][k].abs() < NS_SCALE.pow(2));
                    assert_eq!(next[i][j][k], original);
                    assert_eq!(crt_next[i][j][k].to_i128(), i128::from(original));
                }
            }
        }
    }
    let post_wx_xz = FOUR_SITES.map(|[i, j, k]| canonical.wx[i][j][k]);
    let [a, b, c, d] = post_wx_xz;
    assert_eq!(post_wx_xz, [8 * M; 4]);
    assert_eq!(a - b - c + d, 0);
    SourcePacket {
        primary,
        adjacent,
        ntt_wz_k8,
        post_wx_xz,
    }
}

fn matches_return(w: &Vort3D, packet: &SourcePacket, returned: i64) -> bool {
    if !(-M..=M).contains(&returned) || observations(returned) != (packet.primary, packet.adjacent)
    {
        return false;
    }
    let returned_field = cyclic_field(returned);
    returned_field.wx == w.wx && returned_field.wy == w.wy && returned_field.wz == w.wz
}

// The production entry points use large fixed-size arrays on the stack.
fn with_grid_stack(test: impl FnOnce() + Send + 'static) {
    thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn signed_window_and_primary_collisions() {
    assert_eq!(PRIMARY.iter().product::<i64>(), M);
    let mut seen = HashSet::new();
    for x in -M..=M {
        assert!(seen.insert(observations(x)));
    }
    assert_eq!(seen.len(), 60_061);
    assert_eq!(
        [-M, 0, M].map(observations),
        [([0; 6], 1), ([0; 6], 0), ([0; 6], M)]
    );
    assert_eq!(coordinate(8 * (M + 1)), None);
    assert_eq!(coordinate(-8 * (M + 1)), None);
    assert_eq!(coordinate(8 * M - 1), None);
    // A residue taken from the raw field would permanently erase the parity bit.
    assert_eq!(observations(8).0[0], 0);
    assert_eq!(observations(coordinate(8).unwrap()).0[0], 1);
}

#[test]
fn both_production_steps_fix_the_three_colliding_inputs() {
    with_grid_stack(|| {
        for x in [-M, 0, M] {
            let mut w = cyclic_field(x);
            let packet = measure(&w);
            assert!(matches_return(&w, &packet, x));
            assert!(!matches_return(&w, &packet, if x == 0 { M } else { 0 }));
            assert!(!matches_return(&w, &packet, x + M * (M + 1)));
            // A changed off-origin value preserves the scalar receipt.
            w.wy[N - 1][1][3] += 1;
            assert!(!matches_return(&w, &packet, x));
        }
    });
}

fn integer_env(name: &str) -> Option<i64> {
    env::var_os(name).map(|value| {
        value
            .to_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| panic!("{name} must be a signed integer"))
    })
}

#[test]
fn export_source_packet() {
    with_grid_stack(|| {
        let x = integer_env("CRAM_N32_X").unwrap_or(2050);
        let w = cyclic_field(x);
        let packet = measure(&w);
        if let Some(returned) = integer_env("CRAM_N32_RETURN_X") {
            assert!(
                matches_return(&w, &packet, returned),
                "returned coordinate disagrees with source"
            );
        }
        let json = packet.json();
        if let Some(path) = env::var_os("CRAM_N32_TAPE") {
            fs::write(path, &json).expect("write source packet");
        }
        print!("{json}");
    });
}
