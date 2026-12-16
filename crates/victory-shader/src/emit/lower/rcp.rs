//! The reciprocal rounded to nearest where the program rounds what it makes of
//! it to a whole number (`VICTORY_RCP_NEAREST`: unset or `1` in every program,
//! `0` in none, else in those whose name holds one of its parts, `+` between).
//!
//! The console's `v_rcp_f32` gives the nearest float for nearly every input;
//! the host's division may be a step or more off. That step is nothing in a
//! colour, but `ceil(w * rcp(w / 2))` is 3 where it must be 2, and the title's
//! passes that count tiles or texels that way (its reflections) then work on
//! one too many or too few. The correction is some thirty integer operations,
//! so it is made only where a rounding reads the reciprocal after at most one
//! multiplication or addition.
//!
//! From VODKA's port of the larp project's 3251 (GPL-3.0-or-later), written
//! anew for this tree.

use std::collections::{HashMap, HashSet};

use super::super::bitcode::{Bin, Cast, V, pred};
use super::Lower;
use crate::ir::{Inst, Program, Reg, Value};

/// The largest exponent field corrected: the reciprocal of a larger one is not
/// a normal number.
const TOP: u32 = 251;

/// The programs `VICTORY_RCP_NEAREST` asks the correction for.
#[derive(Debug, PartialEq, Eq)]
enum Wanted {
    All,
    None,
    /// Those whose name (it is in the container) holds one of these.
    Named(Vec<String>),
}

impl Wanted {
    fn read(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            None | Some("1") => Self::All,
            Some("0" | "") => Self::None,
            Some(parts) => Self::Named(parts.split('+').map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect()),
        }
    }

    fn takes(&self, container: &[u8]) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Named(parts) => parts.iter().any(|p| container.windows(p.len()).any(|w| w == p.as_bytes())),
        }
    }
}

fn wanted() -> &'static Wanted {
    static WANTED: std::sync::OnceLock<Wanted> = std::sync::OnceLock::new();
    WANTED.get_or_init(|| Wanted::read(std::env::var("VICTORY_RCP_NEAREST").ok().as_deref()))
}

thread_local! {
    /// Whether the program being translated is one of [`wanted`]'s: set by
    /// [`crate::emit::translate`] for each container.
    static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Notes whether `container` gets the correction, before it is translated.
///
/// In every program it turned headlights, tail lights and their glare green at
/// night on an RTX 2060, and without it the reflections on glass come in
/// squares of four texels: so it can be asked for by name.
pub(in crate::emit) fn note_program(container: &[u8]) {
    HERE.set(wanted().takes(container));
}

/// Roundings to a whole number.
fn rounds(name: &str) -> bool {
    matches!(
        name,
        "v_ceil_f32"
            | "v_floor_f32"
            | "v_trunc_f32"
            | "v_rndne_f32"
            | "v_fract_f32"
            | "v_cvt_u32_f32"
            | "v_cvt_i32_f32"
            | "v_cvt_flr_i32_f32"
            | "v_cvt_rpi_i32_f32"
    )
}

/// Moves, which change nothing on the way.
fn moves(name: &str) -> bool {
    matches!(name, "v_mov_b32" | "s_mov_b32" | "v_cndmask_b32" | "v_readfirstlane_b32")
}

/// Operations an error of one step goes through.
fn carries(name: &str) -> bool {
    matches!(
        name,
        "v_mul_f32"
            | "v_mul_legacy_f32"
            | "v_mac_f32"
            | "v_mac_legacy_f32"
            | "v_fmac_f32"
            | "v_fmac_legacy_f32"
            | "v_mad_f32"
            | "v_madak_f32"
            | "v_madmk_f32"
            | "v_mad_legacy_f32"
            | "v_fma_f32"
            | "v_fmaak_f32"
            | "v_fmamk_f32"
            | "v_fma_legacy_f32"
            | "v_add_f32"
            | "v_sub_f32"
            | "v_subrev_f32"
            | "v_min_f32"
            | "v_max_f32"
    )
}

/// The reciprocals of `p` a rounding reads after at most one operation of
/// [`carries`], followed backwards from the roundings through moves and joins.
pub(super) fn rounded_reciprocals(p: &Program) -> HashSet<Value> {
    let mut made: HashMap<Value, &Inst> = HashMap::new();
    let mut joins: HashMap<Value, &[Value]> = HashMap::new();
    let mut work: Vec<(Value, bool)> = Vec::new();
    let mut seen: HashSet<(Value, bool)> = HashSet::new();
    let mut found = HashSet::new();
    let sources = |inst: &Inst| -> Vec<Value> {
        let asked = crate::ir::operand_reads(p, inst);
        inst.reads
            .iter()
            .filter(|r| matches!(r.0, Reg::V(_) | Reg::S(_)) && asked.contains(&r.0))
            .map(|r| r.1)
            .collect()
    };
    for block in &p.blocks {
        joins.extend(block.phis.iter().map(|phi| (phi.value, &phi.args[..])));
        for inst in &block.insts {
            made.extend(inst.writes.iter().map(|w| (w.1, inst)));
            if rounds(inst.name()) {
                work.extend(sources(inst).into_iter().map(|v| (v, false)));
            }
        }
    }
    while let Some((v, carried)) = work.pop() {
        if !seen.insert((v, carried)) {
            continue;
        }
        if let Some(args) = joins.get(&v) {
            work.extend(args.iter().map(|&a| (a, carried)));
        } else if let Some(inst) = made.get(&v) {
            let name = inst.name();
            if name == "v_rcp_f32" {
                found.insert(v);
            } else if moves(name) {
                work.extend(sources(inst).into_iter().map(|a| (a, carried)));
            } else if carries(name) && !carried {
                work.extend(sources(inst).into_iter().map(|a| (a, true)));
            }
        }
    }
    found
}

impl Lower<'_> {
    /// Whether the reciprocal `inst` makes is one of [`rounded_reciprocals`].
    pub(super) fn rcp_rounds(&self, inst: &Inst) -> bool {
        HERE.get() && {
            let found = self.rounded_rcps.get_or_init(|| rounded_reciprocals(self.x.p));
            inst.writes.iter().any(|w| found.contains(&w.1))
        }
    }

    /// `r`, the host's `1 / a` a few steps off at most, as the nearest float.
    ///
    /// With the 24-bit fractions `m` of `a` and `n` of `r`, `m * n` misses a
    /// power of two by the error, `m` for each step of `r`. That power is past
    /// the low 32 bits, which so hold the miss itself, signed. It is divided by
    /// `m` (with `r` for the reciprocal) and taken off; what is still more than
    /// half a step goes with one more. Zeros, infinities, NaN and denormal
    /// numbers keep the host's quotient. The same in integers: [`nearest`].
    pub(super) fn rcp_nearest(&mut self, a: V, r: V) -> V {
        let c = self.cur;
        let (ab, rb) = (self.as_int(a), self.as_int(r));
        let k = |l: &mut Self, n: u32| l.s.m.i32(n);
        let (low, hidden, one, zero) = (k(self, 0x7F_FFFF), k(self, 0x80_0000), k(self, 1), k(self, 0));
        let fraction = |l: &mut Self, x: V| {
            let x = l.s.m.bin(c, Bin::And, x, low);
            l.s.m.bin(c, Bin::Or, x, hidden)
        };
        let m = fraction(self, ab);
        let n = fraction(self, rb);
        let miss = self.s.m.bin(c, Bin::Mul, m, n);
        // 1 / m = |r| * 2^(a's exponent) * 2^-23.
        let (no_sign, exponent) = (k(self, 0x7FFF_FFFF), k(self, 0x7F80_0000));
        let size = self.s.m.bin(c, Bin::And, rb, no_sign);
        let size = self.as_float(size);
        let scale = self.s.m.bin(c, Bin::And, ab, exponent);
        let scale = self.as_float(scale);
        let per = self.s.m.bin(c, Bin::Mul, size, scale);
        let step = self.s.m.f32(0x3400_0000);
        let per = self.s.m.bin(c, Bin::Mul, per, step);
        let f32t = self.s.t.f32;
        let steps = self.s.m.cast(c, Cast::SiToFp, miss, f32t);
        let steps = self.s.m.bin(c, Bin::Mul, steps, per);
        let steps = self.unary(26, steps);
        let i32t = self.s.t.i32;
        let steps = self.s.m.cast(c, Cast::FpToSi, steps, i32t);
        let near = self.s.m.bin(c, Bin::Sub, rb, steps);
        // The half step.
        let n = fraction(self, near);
        let miss = self.s.m.bin(c, Bin::Mul, m, n);
        let twice = self.s.m.bin(c, Bin::Shl, miss, one);
        let over = self.s.m.cmp(c, pred::SGT, twice, m);
        let over = self.s.m.select(c, over, one, zero);
        let minus = self.s.m.bin(c, Bin::Sub, zero, m);
        let under = self.s.m.cmp(c, pred::SLT, twice, minus);
        let under = self.s.m.select(c, under, one, zero);
        let near = self.s.m.bin(c, Bin::Sub, near, over);
        let near = self.s.m.bin(c, Bin::Add, near, under);
        // Exponent fields 1 to `TOP` only.
        let shift = k(self, 23);
        let field = self.s.m.bin(c, Bin::LShr, ab, shift);
        let byte = k(self, 0xFF);
        let field = self.s.m.bin(c, Bin::And, field, byte);
        let field = self.s.m.bin(c, Bin::Sub, field, one);
        let top = k(self, TOP);
        let normal = self.s.m.cmp(c, pred::IULT, field, top);
        let out = self.s.m.select(c, normal, near, rb);
        self.as_float(out)
    }
}

/// [`Lower::rcp_nearest`] on the bits.
#[cfg(test)]
fn nearest(a: u32, r: u32) -> u32 {
    if (a >> 23 & 0xFF).wrapping_sub(1) >= TOP {
        return r;
    }
    let fraction = |x: u32| x & 0x7F_FFFF | 0x80_0000;
    let m = fraction(a);
    let miss = m.wrapping_mul(fraction(r)) as i32;
    let per = f32::from_bits(r & 0x7FFF_FFFF) * f32::from_bits(a & 0x7F80_0000) * f32::from_bits(0x3400_0000);
    let near = r.wrapping_sub((miss as f32 * per).round_ties_even() as i32 as u32);
    let twice = (m.wrapping_mul(fraction(near)) << 1) as i32;
    near.wrapping_sub(u32::from(twice > m as i32)).wrapping_add(u32::from(twice < -(m as i32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reciprocal_a_few_steps_off_becomes_the_nearest() {
        let mut x = 0x9E37_79B9u32;
        let mut values: Vec<f32> = vec![984.0, 992.0, 1.0, 2.0, 0.5, 3.0, 0.1, -7.3, 1.0f32.next_up(), 2.0f32.next_down(), f32::MIN_POSITIVE];
        for _ in 0..20_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            values.push(f32::from_bits(x & 0x807F_FFFF | (1 + x % TOP) << 23));
        }
        for a in values {
            let exact = 1.0 / f64::from(a);
            let want = (exact as f32).to_bits();
            let step = f64::from_bits(exact.abs().to_bits() >> 52 << 52) / f64::from(1 << 23);
            for off in -4..=4 {
                let r = want.wrapping_add_signed(off);
                // (Across a power of two the steps change size.)
                if r & 0x7F80_0000 != 0 && (f64::from(f32::from_bits(r)) - exact).abs() <= 2.5 * step {
                    assert_eq!(nearest(a.to_bits(), r), want, "1 / {a:e}, {off} steps off");
                }
            }
        }
        for a in [0.0f32, -0.0, 1e-40, f32::INFINITY, f32::NAN, 2.0f32.powi(125), f32::MAX] {
            let r = (1.0 / a).to_bits();
            assert_eq!(nearest(a.to_bits(), r), r);
        }
    }

    #[test]
    fn the_correction_can_be_asked_for_by_name() {
        assert_eq!(Wanted::read(None), Wanted::All);
        assert_eq!(Wanted::read(Some("1")), Wanted::All);
        assert_eq!(Wanted::read(Some("0")), Wanted::None);
        let some = Wanted::read(Some("CS_RayPrePass + CS_Tiling"));
        assert!(some.takes(b"..sr_tracing:CS_RayPrePass_Opaque_SSR_1a2b_Wrapped.."));
        assert!(some.takes(b"CS_Tiling"));
        assert!(!some.takes(b"..PS_DeferredTextured_942fcba4_Wrapped.."));
        assert!(!some.takes(b"CS_"));
        assert!(Wanted::All.takes(b"") && !Wanted::None.takes(b"CS_Tiling"));
    }

    fn found(words: &[u32]) -> usize {
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        rounded_reciprocals(&crate::ir::build(&code, false, 8).expect("a program")).len()
    }

    #[test]
    fn only_reciprocals_near_a_rounding_are_corrected() {
        const RCP: u32 = 0x7E02_5500; // v_rcp_f32 v1, v0
        const MUL: u32 = 0x1002_0300; // v_mul_f32 v1, v0, v1
        const CEIL: u32 = 0x7E02_4501; // v_ceil_f32 v1, v1
        const END: u32 = 0xBF81_0000;
        assert_eq!(found(&[RCP, CEIL, END]), 1);
        assert_eq!(found(&[RCP, MUL, CEIL, END]), 1);
        assert_eq!(found(&[RCP, MUL, MUL, CEIL, END]), 0);
        assert_eq!(found(&[RCP, MUL, END]), 0);
    }
}
