"""Independent exact oracle for the fusion-free N=32 tray step.

Computes one exact-division Navier-Stokes step (the ring form of
ns3d_n32::ns_step) for a sparse integer vorticity field, at selected cells,
as exact elements of Q(zeta_32) (16 rational coordinates, zeta^16 = -1).
It then writes the image of each value under every tray's root
zeta -> NTT_ROOTS_6[t] mod NTT_PRIMES_6[t].

Standard library only. Run from this directory:
    python3 -I gen_tray_step_oracle.py > tray_step_oracle.txt
"""
from fractions import Fraction
from math import lcm

N = 32
S = 10000
PRIMES = [769, 929, 1153, 1217, 1409, 1601]
ROOTS = [251, 701, 286, 540, 10, 109]
NU, DT = 7, 3
# sparse vorticity: cell -> (wx, wy, wz)
FIELD = {(0, 0, 0): (3, -2, 5), (1, 2, 0): (-1, 4, 2)}
CELLS = [(0, 0, 0), (1, 0, 0), (0, 31, 0), (1, 2, 0), (2, 2, 1), (5, 7, 9)]


def cf(k):
    return k if k <= N // 2 else k - N


KS = [(cf(a), cf(b), cf(c)) for a in range(N) for b in range(N) for c in range(N)]
L = lcm(*[kx * kx + ky * ky + kz * kz for kx, ky, kz in KS if (kx, ky, kz) != (0, 0, 0)])

_kernel = {}


def kernel(axis, z):
    """G_axis(z) = N^-3 sum_k i*k_axis/|k|^2 * zeta^(-k.z) as 16 Fractions."""
    key = (axis, z)
    if key in _kernel:
        return _kernel[key]
    acc = [0] * 32
    for k in KS:
        q = k[0] * k[0] + k[1] * k[1] + k[2] * k[2]
        if q == 0 or k[axis] == 0:
            continue
        e = (8 - k[0] * z[0] - k[1] * z[1] - k[2] * z[2]) % 32
        acc[e] += k[axis] * (L // q)
    v = [Fraction(acc[j] - acc[j + 16], L * N ** 3) for j in range(16)]
    _kernel[key] = v
    return v


def add(a, b):
    return [x + y for x, y in zip(a, b)]


def scale(c, a):
    return [c * x for x in a]


def mul(a, b):
    """Product in Q(zeta_32): negacyclic convolution, zeta^16 = -1."""
    out = [Fraction(0)] * 16
    for i, x in enumerate(a):
        if not x:
            continue
        for j, y in enumerate(b):
            if not y:
                continue
            if i + j < 16:
                out[i + j] += x * y
            else:
                out[i + j - 16] -= x * y
    return out


ZERO = [Fraction(0)] * 16


def const(n):
    return [Fraction(n)] + [Fraction(0)] * 15


def wrap(x):
    return tuple(v % N for v in x)


def shift(x, d, s):
    y = list(x)
    y[d] = (y[d] + s) % N
    return tuple(y)


class State:
    """Sparse exact vorticity: cell -> [wx, wy, wz] in Q(zeta_32)."""

    def __init__(self, cells):
        self.w = cells
        self._vel = {}

    def at(self, x, comp):
        c = self.w.get(wrap(x))
        return c[comp] if c else ZERO

    def vel(self, x):
        x = wrap(x)
        if x not in self._vel:
            u = [ZERO, ZERO, ZERO]
            for y, (wx, wy, wz) in self.w.items():
                z = tuple((x[d] - y[d]) % N for d in range(3))
                gx, gy, gz = kernel(0, z), kernel(1, z), kernel(2, z)
                u[0] = add(u[0], add(mul(wz, gy), scale(-1, mul(wy, gz))))
                u[1] = add(u[1], add(mul(wx, gz), scale(-1, mul(wz, gx))))
                u[2] = add(u[2], add(mul(wy, gx), scale(-1, mul(wx, gy))))
            n6 = Fraction(1, N ** 6)
            self._vel[x] = [scale(n6, c) for c in u]
        return self._vel[x]

    def step_at(self, x, comp):
        lap = scale(-6, self.at(x, comp))
        for d in range(3):
            for s in (1, -1):
                lap = add(lap, self.at(shift(x, d, s), comp))
        adv = ZERO
        for d in range(3):
            xp, xm = shift(x, d, 1), shift(x, d, -1)
            fp, fm = self.at(xp, comp), self.at(xm, comp)
            adv = add(adv, mul(add(fp, scale(-1, fm)), self.vel(x)[d]))
            adv = add(adv, mul(fp, self.vel(xp)[d]))
            adv = add(adv, scale(-1, mul(fm, self.vel(xm)[d])))
        adv = scale(Fraction(N, 4 * S), adv)
        st = ZERO
        for d in range(3):
            du = add(self.vel(shift(x, d, 1))[comp], scale(-1, self.vel(shift(x, d, -1))[comp]))
            st = add(st, mul(self.at(x, d), du))
        st = scale(Fraction(N, 2 * S), st)
        rhs = add(add(scale(Fraction(NU, S * S), lap), scale(-1, adv)), st)
        return add(self.at(x, comp), scale(Fraction(DT, N * N), rhs))

    def step(self):
        """Exact next state; its support is the old support dilated by one cell."""
        cells = set()
        for y in self.w:
            cells.add(y)
            for d in range(3):
                for s in (1, -1):
                    cells.add(shift(y, d, s))
        return State({x: [self.step_at(x, c) for c in range(3)] for x in sorted(cells)})


def image(v, t):
    p, r = PRIMES[t], ROOTS[t]
    return sum(c.numerator * pow(c.denominator, -1, p) * pow(r, j, p) for j, c in enumerate(v)) % p


s0 = State({x: [const(v) for v in vals] for x, vals in FIELD.items()})
s1 = s0.step()
s2 = s1.step()
print(f"# nu {NU} dt {DT}")
for x in CELLS:
    for comp in range(3):
        u, n1, n2 = s0.vel(x)[comp], s0.step_at(x, comp), s2.at(x, comp)
        for t in range(6):
            print("vel", t, *x, comp, image(u, t))
            print("next", t, *x, comp, image(n1, t))
            print("next2", t, *x, comp, image(n2, t))
