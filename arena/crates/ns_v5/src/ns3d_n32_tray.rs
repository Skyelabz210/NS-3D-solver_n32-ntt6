//! # Fusion-free N=32 step: every tray runs the step on its own residue
//!
//! Each NTT tray `p` (from `NTT_PRIMES_6`) carries one residue per cell and
//! performs the whole Navier–Stokes step as ring arithmetic in `Z/p`:
//! the spectral Biot–Savart with that tray's own root of unity, the stencil
//! Laplacian, skew advection, stretching and the time update. Every fixed
//! public divisor of the canonical step (`N⁶`, `4·S`, `2·S`, `S²`, `N²`) is
//! applied as multiplication by its public inverse modulo `p`.
//!
//! No tray ever reads another tray. There is no Garner, mixed-radix or CRT
//! recombination anywhere in this module, and no clamp: a residue is always
//! in `[0, p)`.
//!
//! ## What a tray reading means
//!
//! The spectral Biot–Savart symbol `i·k/|k|²` makes the exact velocity an
//! element of `Q(ζ₃₂)`, not of `Z`. A tray with root `ω_p` is the ring map
//! `ζ ↦ ω_p` restricted to `Z[ζ₃₂][1/(2·5·|k|²)]`; since every operation
//! here is a ring operation, the tray output is exactly the image of the exact
//! step (with exact division) under that map. The test
//! `tests/fusion_free_tray_step.rs` checks this against an exact `Q(ζ₃₂)`
//! reference computed independently.
//!
//! Semantics: this is the exact-division form of `ns3d_n32::ns_step`.
//! Canonical `ns_step` truncates after fusing the trays with `garner4`; that
//! fused value depends on which trays are fused (see the probe test), so it
//! is not reproduced here.

use crate::ns3d::{addmod, modinv, mulmod, scale_mod, submod};
use crate::ns3d_n32::{NsParams, Vort3D, N, NS_SCALE};
use crate::ns3d_n32_ntt6::{intt3d_ext, ntt3d_ext, I_MOD_6, NTT_PRIMES_6};

/// One residue per cell on a single tray.
pub type TrayField = Box<[[[u64; N]; N]; N]>;

/// Vorticity carried on one tray.
pub struct TrayVort {
    pub p_idx: usize,
    pub wx: TrayField,
    pub wy: TrayField,
    pub wz: TrayField,
}

/// Velocity carried on one tray (already scaled by the public inverse of N⁶).
pub struct TrayVel {
    pub ux: TrayField,
    pub uy: TrayField,
    pub uz: TrayField,
}

fn zero_tray() -> TrayField {
    Box::new([[[0u64; N]; N]; N])
}

#[inline]
fn cfreq(k: usize) -> i64 {
    if k <= N / 2 { k as i64 } else { k as i64 - N as i64 }
}

/// Public inverse of a positive integer constant on tray `p`.
fn pub_inv(d: u128, p: u64) -> u64 {
    let r = (d % p as u128) as u64;
    assert!(r != 0, "public divisor {d} is not a unit on tray {p}");
    modinv(r, p)
}

fn reduce_i64(v: i64, p: u64) -> u64 {
    v.rem_euclid(p as i64) as u64
}

impl TrayVort {
    /// Read an integer vorticity field onto tray `p_idx` (lane-local reduction).
    pub fn from_i64(w: &Vort3D, p_idx: usize) -> Self {
        let p = NTT_PRIMES_6[p_idx];
        let read = |f: &[[[i64; N]; N]; N]| {
            let mut t = zero_tray();
            for i in 0..N { for j in 0..N { for k in 0..N {
                t[i][j][k] = reduce_i64(f[i][j][k], p);
            }}}
            t
        };
        TrayVort { p_idx, wx: read(&w.wx), wy: read(&w.wy), wz: read(&w.wz) }
    }

    pub fn prime(&self) -> u64 {
        NTT_PRIMES_6[self.p_idx]
    }
}

fn as_i64_field(t: &TrayField) -> Box<[[[i64; N]; N]; N]> {
    let mut f = Box::new([[[0i64; N]; N]; N]);
    for i in 0..N { for j in 0..N { for k in 0..N {
        f[i][j][k] = t[i][j][k] as i64;
    }}}
    f
}

/// Spectral Biot–Savart on one tray: `û = i·k × ω̂ / |k|²`, inverse NTT, then
/// multiplication by the public inverse of `N⁶` (the canonical divisor).
pub fn tray_biot_savart(w: &TrayVort) -> TrayVel {
    let pi = w.p_idx;
    let p = NTT_PRIMES_6[pi];
    let i_p = I_MOD_6[pi];
    let wx_hat = ntt3d_ext(&as_i64_field(&w.wx), pi);
    let wy_hat = ntt3d_ext(&as_i64_field(&w.wy), pi);
    let wz_hat = ntt3d_ext(&as_i64_field(&w.wz), pi);
    let mut ux_hat = zero_tray();
    let mut uy_hat = zero_tray();
    let mut uz_hat = zero_tray();
    for a in 0..N { for b in 0..N { for c in 0..N {
        let (kx, ky, kz) = (cfreq(a), cfreq(b), cfreq(c));
        let ksq = kx * kx + ky * ky + kz * kz;
        if ksq == 0 { continue; }
        let inv = pub_inv(ksq as u128, p);
        let wxs = mulmod(wx_hat[a][b][c], inv, p);
        let wys = mulmod(wy_hat[a][b][c], inv, p);
        let wzs = mulmod(wz_hat[a][b][c], inv, p);
        let cx = submod(scale_mod(ky, wzs, p), scale_mod(kz, wys, p), p);
        let cy = submod(scale_mod(kz, wxs, p), scale_mod(kx, wzs, p), p);
        let cz = submod(scale_mod(kx, wys, p), scale_mod(ky, wxs, p), p);
        ux_hat[a][b][c] = mulmod(i_p, cx, p);
        uy_hat[a][b][c] = mulmod(i_p, cy, p);
        uz_hat[a][b][c] = mulmod(i_p, cz, p);
    }}}
    let n6_inv = pub_inv((N as u128).pow(6), p);
    let finish = |h: &TrayField| {
        let mut r = intt3d_ext(h, pi);
        for i in 0..N { for j in 0..N { for k in 0..N {
            r[i][j][k] = mulmod(r[i][j][k], n6_inv, p);
        }}}
        r
    };
    TrayVel { ux: finish(&ux_hat), uy: finish(&uy_hat), uz: finish(&uz_hat) }
}

#[inline]
fn nb(i: usize) -> (usize, usize) {
    ((i + 1) % N, (i + N - 1) % N)
}

/// 7-point stencil Laplacian on one tray.
pub fn tray_laplacian(f: &TrayField, p: u64) -> TrayField {
    let mut out = zero_tray();
    for i in 0..N { for j in 0..N { for k in 0..N {
        let (ip, im) = nb(i); let (jp, jm) = nb(j); let (kp, km) = nb(k);
        let mut s = 0u64;
        for v in [f[ip][j][k], f[im][j][k], f[i][jp][k], f[i][jm][k], f[i][j][kp], f[i][j][km]] {
            s = addmod(s, v, p);
        }
        out[i][j][k] = submod(s, mulmod(6, f[i][j][k], p), p);
    }}}
    out
}

/// Skew advection on one tray: canonical stencil, then `· N · (4S)⁻¹`.
pub fn tray_advection_skew(u: &TrayVel, wl: &TrayField, p: u64) -> TrayField {
    let scale = mulmod(N as u64 % p, pub_inv(4 * NS_SCALE as u128, p), p);
    let uf = [&u.ux, &u.uy, &u.uz];
    let mut out = zero_tray();
    for i in 0..N { for j in 0..N { for k in 0..N {
        let (ip, im) = nb(i); let (jp, jm) = nb(j); let (kp, km) = nb(k);
        let sp = [(ip, j, k), (i, jp, k), (i, j, kp)];
        let sm = [(im, j, k), (i, jm, k), (i, j, km)];
        let mut raw = 0u64;
        for d in 0..3 {
            let (a0, a1, a2) = sp[d];
            let (b0, b1, b2) = sm[d];
            let u_here = uf[d][i][j][k];
            let u_plus = uf[d][a0][a1][a2];
            let u_minus = uf[d][b0][b1][b2];
            let f_plus = wl[a0][a1][a2];
            let f_minus = wl[b0][b1][b2];
            let adv = mulmod(u_here, submod(f_plus, f_minus, p), p);
            let cons = submod(mulmod(u_plus, f_plus, p), mulmod(u_minus, f_minus, p), p);
            raw = addmod(raw, addmod(adv, cons, p), p);
        }
        out[i][j][k] = mulmod(raw, scale, p);
    }}}
    out
}

/// Vortex stretching on one tray: canonical stencil, then `· N · (2S)⁻¹`.
pub fn tray_stretching(w: &TrayVort, ul: &TrayField, p: u64) -> TrayField {
    let scale = mulmod(N as u64 % p, pub_inv(2 * NS_SCALE as u128, p), p);
    let mut out = zero_tray();
    for i in 0..N { for j in 0..N { for k in 0..N {
        let (ip, im) = nb(i); let (jp, jm) = nb(j); let (kp, km) = nb(k);
        let mut raw = mulmod(w.wx[i][j][k], submod(ul[ip][j][k], ul[im][j][k], p), p);
        raw = addmod(raw, mulmod(w.wy[i][j][k], submod(ul[i][jp][k], ul[i][jm][k], p), p), p);
        raw = addmod(raw, mulmod(w.wz[i][j][k], submod(ul[i][j][kp], ul[i][j][km], p), p), p);
        out[i][j][k] = mulmod(raw, scale, p);
    }}}
    out
}

/// One Navier–Stokes step on one tray, exact-division form of `ns_step`:
/// `w' = w + dt·N⁻²·(ν·S⁻²·Δw − adv + str)`.
pub fn tray_step(w: &TrayVort, params: &NsParams) -> TrayVort {
    let p = w.prime();
    let u = tray_biot_savart(w);
    let nu_s2 = mulmod(reduce_i64(params.nu_scaled, p),
                       pub_inv((NS_SCALE as u128) * (NS_SCALE as u128), p), p);
    let dt_n2 = mulmod(reduce_i64(params.dt_latt, p), pub_inv((N * N) as u128, p), p);
    let step = |wl: &TrayField, ul: &TrayField| -> TrayField {
        let lap = tray_laplacian(wl, p);
        let adv = tray_advection_skew(&u, wl, p);
        let st = tray_stretching(w, ul, p);
        let mut out = zero_tray();
        for i in 0..N { for j in 0..N { for k in 0..N {
            let rhs = addmod(submod(mulmod(nu_s2, lap[i][j][k], p), adv[i][j][k], p), st[i][j][k], p);
            out[i][j][k] = addmod(wl[i][j][k], mulmod(dt_n2, rhs, p), p);
        }}}
        out
    };
    TrayVort {
        p_idx: w.p_idx,
        wx: step(&w.wx, &u.ux),
        wy: step(&w.wy, &u.uy),
        wz: step(&w.wz, &u.uz),
    }
}
