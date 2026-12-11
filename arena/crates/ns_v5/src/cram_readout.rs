//! # CRAM boundary readout: transduction instead of local truncation
//!
//! Integer observables at the N32 boundary are read with the fifth operator,
//! never by truncating inside a tray. The definitions mirror Theory of the One
//! (pinned a22121a) one to one:
//!
//! | here                      | Theory of the One                                        |
//! |---------------------------|----------------------------------------------------------|
//! | `primary_address`         | ns-lean `StarRoundTrip.primaryCRT` (S6 idempotents)       |
//! | `nonunit_query`           | `IntegerSpecialization.nonunitQuery`                     |
//! | `reduced_target_period`   | `ProfiniteObservations.reducedTargetPeriod` (`h_b`)      |
//! | `target_lane_projection`  | `IntegerSpecialization.targetLaneProjection`             |
//! | `transduce`               | `WindingEngine.transduceTray`, one target lane           |
//! | `star_winding`            | adjacent query `(r - s) mod (M + 1)` with a signed window |
//!
//! `transduction_from_sister` (WindingEngine.lean) proves that
//! `target_lane_projection(r mod b, nonunit_query(r mod A, s, A, d, u), M mod b, b)`
//! equals `X mod b` whenever `h_b` divides `A / gcd(M, A)`.
//!
//! Division by a public constant `c` with `c | X` is done per target lane:
//! on a modulus coprime to `c` it is multiplication by the public inverse;
//! on a modulus `m` sharing factors with `c`, the lane reads `X mod (c·m)` by
//! transduction and divides that exact residue by `c`. Nothing is rounded.
//!
//! ## Contracts
//!
//! **C1. Lane roles are relative to a public divisor `c`.** `lane_roles(c)`
//! splits S6 into *transport* lanes (`gcd(p, c) = 1`) and *parking* lanes
//! (`p | c`). For the solver scale `S = 10⁴ = 2⁴·5⁴` the transport core is
//! `{3, 7, 11, 13}` (product 3003) and the parking lanes are `{2, 5}`. For the
//! round-trip divisor `8` only lane 2 parks. A transport lane divides by `c`
//! as multiplication by `c⁻¹ mod p`. A parking lane never takes a non-unit
//! inverse: it reads `X mod (c·p)` by transduction and divides that residue.
//!
//! **C2. Anchor admissibility.** A sister `A` with `d = gcd(M, A)` is
//! compatible with the primary only if `s ≡ r (mod d)`; otherwise
//! `sister_winding` returns `None`. Compatibility is not authenticity: a
//! spliced pair from different sources can be compatible (WINDING_ENGINE §5),
//! so source, operation, phase and epoch binding stay the producer's job.
//! The sister's reduced capacity is `a = A / d`; it supplies `K mod a`.
//! Examples: `121 → d 11, a 11`; `484 → d 22, a 22`; `60061 = 2M+1 → d 1,
//! a 60061 = 17·3533`; `16 → d 2, a 8`; `30031 = M+1 → d 1, a 30031`.
//!
//! **C3. Transduction.** Target `b` is served exactly for every signed source
//! when one admitted sister has `h_b | a`, `h_b = b / gcd(M, b)`; when
//! `h_b = 1` the primary alone serves it. Otherwise `target` returns `None`
//! and never guesses. (Combining winding classes from several sisters, as in
//! `check_winding_engine.read_winding`, is not implemented here.)
//!
//! **C4. Star window.** `target_star` reads an integer `K` from the adjacent
//! sister `M + 1` only under a declared window `|K| ≤ bound` with
//! `2·bound < M + 1`. Outside that window the call is not admitted.
//!
//! **C5. Exact quotient.** `exact_quotient_lane` requires `c | X`; the
//! divisibility of the transduced residue is asserted, never rounded.

/// Safe Basis S6 lanes, in order.
pub const S6: [i64; 6] = [2, 3, 5, 7, 11, 13];
/// Primary period.
pub const M: i64 = 30_030;
/// CRT idempotents of S6, as in ns-lean `StarRoundTrip.primaryCRT`.
pub const S6_IDEMPOTENTS: [i64; 6] = [15_015, 20_020, 6_006, 25_740, 16_380, 6_930];

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

/// Modular inverse of `a` modulo `m` (`gcd(a, m) = 1`, `m > 1`), or 0 when `m = 1`.
fn inv(a: i64, m: i64) -> i64 {
    if m == 1 {
        return 0;
    }
    let (mut t, mut nt, mut r, mut nr) = (0i128, 1i128, m as i128, a.rem_euclid(m) as i128);
    while nr != 0 {
        let q = r / nr;
        (t, nt) = (nt, t - q * nt);
        (r, nr) = (nr, r - q * nr);
    }
    assert_eq!(r, 1, "{a} is not a unit modulo {m}");
    t.rem_euclid(m as i128) as i64
}

/// Read a signed integer on the six primary lanes.
pub fn s6_packet(x: i128) -> [i64; 6] {
    S6.map(|p| x.rem_euclid(p as i128) as i64)
}

/// The primary address `r in [0, M)` from its six lane coordinates
/// (the Safe Basis ring isomorphism, `SafeBasisCRT.coordinates`).
pub fn primary_address(lanes: &[i64; 6]) -> i64 {
    let mut acc = 0i64;
    for i in 0..6 {
        acc = (acc + S6_IDEMPOTENTS[i] * lanes[i]) % M;
    }
    acc
}

/// `nonunitQuery r s A d u = (((s - r) / d) * u) mod (A / d)`.
/// Callers check compatibility (`s ≡ r mod d`) first; see `sister_winding`.
pub fn nonunit_query(r: i64, s: i64, a: i64, d: i64, u: i64) -> i64 {
    let diff = s - r;
    debug_assert_eq!(diff.rem_euclid(d), 0);
    (((diff / d) as i128 * u as i128).rem_euclid((a / d) as i128)) as i64
}

/// Lane roles for a public divisor `c` (contract C1): `(transport, parking)`.
pub fn lane_roles(c: i64) -> (Vec<i64>, Vec<i64>) {
    S6.iter().partition(|&&p| gcd(p, c) == 1)
}

/// Winding class `K mod (A / gcd(M, A))` read from the primary address and one
/// same-source sister reading `s = X mod A`. `None` if the pair is not
/// compatible on the shared factor `d` (contract C2).
pub fn sister_winding(r: i64, a: i64, s: i64) -> Option<(i64, i64)> {
    let d = gcd(M, a);
    if (s - r.rem_euclid(a)).rem_euclid(d) != 0 {
        return None;
    }
    let res = a / d;
    let u = inv(M / d, res);
    Some((nonunit_query(r.rem_euclid(a), s, a, d, u), res))
}

/// Integer winding `K` from the adjacent sister `M + 1` under an admitted
/// signed window `|K| <= bound` with `2·bound < M + 1`.
pub fn star_winding(r: i64, s_adjacent: i64, bound: i64) -> i64 {
    assert!(2 * bound < M + 1, "window too wide for one adjacent reading");
    let k = (r - s_adjacent).rem_euclid(M + 1);
    if k <= bound { k } else { k - (M + 1) }
}

/// `h_b = b / gcd(M, b)`.
pub fn reduced_target_period(b: i64) -> i64 {
    b / gcd(M, b)
}

/// `targetLaneProjection t q mB B = (t + mB * (q mod B)) mod B`.
pub fn target_lane_projection(t: i64, q: i64, m_b: i64, b: i64) -> i64 {
    ((t as i128 + m_b as i128 * q.rem_euclid(b) as i128).rem_euclid(b as i128)) as i64
}

/// Fifth operator for one target lane: `X mod b` from the primary address and
/// a winding view `q ≡ K (mod h_b)`.
pub fn transduce(r: i64, q: i64, b: i64) -> i64 {
    target_lane_projection(r.rem_euclid(b), q, M.rem_euclid(b), b)
}

/// Evidence about one signed source `X`: its primary lanes and same-source
/// sister readings `(A, X mod A)`.
#[derive(Clone, Debug)]
pub struct Observation {
    pub primary: [i64; 6],
    pub sisters: Vec<(i64, i64)>,
}

impl Observation {
    /// Producer: read a signed integer on S6 and the given sister moduli.
    pub fn read(x: i128, sister_moduli: &[i64]) -> Self {
        Observation {
            primary: s6_packet(x),
            sisters: sister_moduli.iter().map(|&a| (a, x.rem_euclid(a as i128) as i64)).collect(),
        }
    }

    /// `X mod b`, if some sister resolves `h_b`; `None` otherwise (no guess).
    pub fn target(&self, b: i64) -> Option<i64> {
        let r = primary_address(&self.primary);
        let h = reduced_target_period(b);
        if h == 1 {
            return Some(transduce(r, 0, b));
        }
        self.sisters.iter().find_map(|&(a, s)| {
            let (q, res) = sister_winding(r, a, s)?;
            (res % h == 0).then(|| transduce(r, q, b))
        })
    }

    /// `X mod b` using the adjacent sister and an admitted window on `K`.
    pub fn target_star(&self, b: i64, bound: i64) -> Option<i64> {
        let r = primary_address(&self.primary);
        let &(_, s) = self.sisters.iter().find(|(a, _)| *a == M + 1)?;
        Some(transduce(r, star_winding(r, s, bound), b))
    }
}

/// Readings of `Y = X / c` (exact, `c | X`, `c > 0`) on a target modulus `m`.
/// Coprime lanes multiply by the public inverse of `c`; a lane sharing factors
/// with `c` transduces `X mod (c·m)` and divides that residue exactly.
pub fn exact_quotient_lane(
    x_mod_m: impl Fn() -> i64,
    x_mod_cm: impl Fn(i64) -> Option<i64>,
    c: i64,
    m: i64,
) -> Option<i64> {
    if gcd(c, m) == 1 {
        return Some(((x_mod_m() as i128 * inv(c, m) as i128).rem_euclid(m as i128)) as i64);
    }
    let w = x_mod_cm(c * m)?;
    assert_eq!(w % c, 0, "source is not divisible by the public divisor");
    Some(w / c)
}

/// The round-trip boundary: the raw origin value is `8x`. Return the S6 packet
/// of `x` and `x mod (M + 1)`, read from the observation of `8x` alone.
pub fn source_packet_from_raw(raw: &Observation, star_bound: Option<i64>) -> Option<([i64; 6], i64)> {
    const C: i64 = 8;
    let read = |b: i64| match star_bound {
        Some(bound) => raw.target_star(b, bound),
        None => raw.target(b),
    };
    let mut lanes = [0i64; 6];
    for (i, &p) in S6.iter().enumerate() {
        lanes[i] = exact_quotient_lane(|| raw.primary[i], read, C, p)?;
    }
    let s = raw.sisters.iter().find(|(a, _)| *a == M + 1)?.1;
    let adjacent = exact_quotient_lane(|| s, read, C, M + 1)?;
    Some((lanes, adjacent))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WINDING_ENGINE.md §3 worked call: X = 30031, target 242, sister 121.
    #[test]
    fn worked_fifth_operator_call() {
        let obs = Observation::read(30_031, &[121]);
        let r = primary_address(&obs.primary);
        let (q, res) = sister_winding(r, 121, obs.sisters[0].1).unwrap();
        assert_eq!((r, obs.sisters[0].1, q, res), (1, 23, 1, 11));
        assert_eq!(obs.target(242), Some(23));
        assert_eq!(transduce(r, 12, 242), 23, "representative 12 gives the same lane");
    }

    /// Targets from WINDING_ENGINE.md §3 against the integer oracle, signed sources.
    #[test]
    fn transduction_matches_integer_oracle() {
        let mut h: u64 = 0x2026_1211;
        let mut n = 0;
        for _ in 0..20_000 {
            h = h.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let x = ((h >> 4) as i64 % 1_000_000_000_000_000) as i128 * if h & 1 == 0 { 1 } else { -1 };
            let obs = Observation::read(x, &[17, 121, 484, 1_009]);
            for b in [77i64, 143, 34, 242, 484, 1009 * 6, 30_030] {
                assert_eq!(obs.target(b), Some(x.rem_euclid(b as i128) as i64), "x={x} b={b}");
                n += 1;
            }
            // 73 is not resolved by these sisters: the operator declines.
            assert_eq!(obs.target(73), None);
        }
        assert_eq!(n, 140_000);
    }

    /// Every signed source of the round-trip window: recover x's S6 packet and
    /// its 30031 reading from observations of the raw value 8x alone.
    #[test]
    fn round_trip_boundary_by_transduction_full_window() {
        let mut ok = [0usize; 2];
        for x in -M..=M {
            let raw = 8 * x as i128;
            let want = (s6_packet(x as i128), (x as i128).rem_euclid((M + 1) as i128) as i64);
            // Route 1: authentic winding mod 8 from a mod-16 sister (every signed source).
            let a = Observation::read(raw, &[M + 1, 16]);
            assert_eq!(source_packet_from_raw(&a, None), Some(want), "sister-16 route x={x}");
            ok[0] += 1;
            // Route 2: integer K from the adjacent sister under the window |K| <= 8.
            let b = Observation::read(raw, &[M + 1]);
            assert_eq!(source_packet_from_raw(&b, Some(8)), Some(want), "star route x={x}");
            ok[1] += 1;
        }
        assert_eq!(ok, [60_061, 60_061]);
    }

    /// Alias control: the primary alone cannot return parity after division by 8.
    #[test]
    fn primary_alone_does_not_determine_parity() {
        let (a, b) = (Observation::read(0, &[]), Observation::read(8 * 15_015, &[]));
        assert_eq!(a.primary, b.primary, "8·0 and 8·15015 share the primary packet");
        assert_ne!(0 % 2, 15_015 % 2);
        assert_eq!(a.target(16), None, "h_16 = 8 needs a sister; the operator declines");
        // The lane-local mod-2 view of the raw value is 0 for every source.
        assert!((-M..=M).all(|x| s6_packet(8 * x as i128)[0] == 0));
    }

    /// Contract C1 for the solver scale and the round-trip divisor.
    #[test]
    fn lane_roles_for_public_divisors() {
        assert_eq!(lane_roles(10_000), (vec![3, 7, 11, 13], vec![2, 5]));
        assert_eq!(lane_roles(10_000).0.iter().product::<i64>(), 3003);
        assert_eq!(lane_roles(8), (vec![3, 5, 7, 11, 13], vec![2]));
        // SCALE division on every S6 lane of X = S·y, for signed y, with a sister
        // carrying the parking factors: transport lanes by inverse, parking lanes
        // by transduction of X mod (S·p).
        let s = 10_000i64;
        for y in [-30_030i128, -15_015, -1, 0, 1, 7, 15_015, 30_029, 123_456_789] {
            let x = s as i128 * y;
            let obs = Observation::read(x, &[M * 10_000]); // a = 10000: h(2S) = 2000, h(5S) = 5000
            for (i, &p) in S6.iter().enumerate() {
                let got = exact_quotient_lane(|| obs.primary[i], |b| obs.target(b), s, p);
                assert_eq!(got, Some(y.rem_euclid(p as i128) as i64), "y={y} p={p}");
            }
        }
    }

    /// Composite-anchor boundary matrix (contracts C2-C4): sisters 121, 484 and
    /// 60061 against signed sources at multiples of each joint period plus or
    /// minus 3, and at very large magnitudes.
    #[test]
    fn composite_anchor_boundary_matrix() {
        let cases: [(i64, &[i64], &[i64]); 3] = [
            (121, &[242, 363, 30_030 * 11], &[2_662, 1_331, 17]),
            (484, &[484, 44, 30_030 * 22, 2 * 11 * 15], &[968, 17]),
            (60_061, &[34, 17 * 30_030, 3_533 * 2, 60_061], &[19, 1_331]),
        ];
        let mut served = 0usize;
        let mut declined = 0usize;
        for (a, good, unresolved) in cases {
            let period = (M / gcd(M, a)) as i128 * a as i128; // lcm(M, A)
            let mut sources: Vec<i128> = Vec::new();
            for k in -3i128..=3 {
                for base in [period, M as i128, a as i128] {
                    for delta in -3i128..=3 {
                        sources.push(k * base + delta);
                    }
                }
            }
            for big in [1i128 << 62, 1i128 << 100, i64::MAX as i128, (i64::MAX as i128) * 1_000_003] {
                for delta in -3i128..=3 {
                    sources.push(big + delta);
                    sources.push(-big + delta);
                }
            }
            for &x in &sources {
                let obs = Observation::read(x, &[a]);
                for &b in good {
                    assert_eq!(obs.target(b), Some(x.rem_euclid(b as i128) as i64), "A={a} b={b} x={x}");
                    served += 1;
                }
                for &b in unresolved {
                    assert_eq!(obs.target(b), None, "A={a} must decline b={b}");
                    declined += 1;
                }
            }
        }
        println!("composite boundary matrix: served {served}, declined {declined}");
        assert!(served > 1_000 && declined > 500);
    }

    /// Star window for the c = 2 anchor 60061 = 2M + 1 is a general coprime
    /// sister: K mod 60061 comes from the inverse of M, and K mod 17 matches.
    #[test]
    fn c2_star_anchor_winding_and_parity_recovery() {
        for x in [-(30_030i128 * 30_030), -30_031, -1, 0, 1, 30_030, 901_800_899, 1i128 << 90] {
            let obs = Observation::read(x, &[60_061]);
            let r = primary_address(&obs.primary);
            let (q, res) = sister_winding(r, 60_061, obs.sisters[0].1).unwrap();
            let k = x.div_euclid(M as i128);
            assert_eq!((q as i128, res), (k.rem_euclid(60_061), 60_061), "x={x}");
            // Plain subtraction is the K read only for c = 1 (notes F4).
            let plain = (r as i128 - obs.sisters[0].1 as i128).rem_euclid(60_061);
            if k.rem_euclid(60_061) != 0 { assert_ne!(plain, q as i128); }
        }
        // Parity of x from 8x through a 60061 sister? h_16 = 8 does not divide
        // 60061, so the operator declines; a mod-16 sister serves it.
        let obs = Observation::read(8 * 15_015, &[60_061]);
        assert_eq!(obs.target(16), None);
        let obs16 = Observation::read(8 * 15_015, &[16]);
        assert_eq!(obs16.target(16), Some((8 * 15_015) % 16));
    }

    /// Contract C2: an incompatible pair is refused on the shared factor, and a
    /// compatible splice of two different sources is not detected arithmetically.
    #[test]
    fn compatibility_is_checked_and_is_not_authenticity() {
        let p = Observation::read(0, &[]).primary;
        let r = primary_address(&p);
        assert_eq!(sister_winding(r, 121, 5), None, "5 is not 0 mod 11");
        // Primary from source 0, sister reading of source 30030 at 60061:
        let s = 30_030 % 60_061;
        assert!(sister_winding(r, 60_061, s).is_some(), "coprime sister: nothing to check");
        let (q, _) = sister_winding(r, 60_061, s).unwrap();
        assert_eq!(q, 1, "the splice reads K = 1 although source 0 has K = 0");
    }
}
