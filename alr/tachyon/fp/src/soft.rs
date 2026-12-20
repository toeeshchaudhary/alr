//! Internal IEEE-754 soft-float engine shared by all scalar helpers.

use crate::{Fpcr, Fpsr, FpResult};

pub(crate) const IOC: u32 = Fpsr::IOC;
pub(crate) const DZC: u32 = Fpsr::DZC;
pub(crate) const OFC: u32 = Fpsr::OFC;
pub(crate) const UFC: u32 = Fpsr::UFC;
pub(crate) const IXC: u32 = Fpsr::IXC;
pub(crate) const IDC: u32 = Fpsr::IDC;
pub(crate) const QC: u32 = Fpsr::QC;

/// Rounding mode.  `RA` (ties away from zero) exists only for the fixed
/// rounding forms of integer conversion (FCVTAS/FCVTAU) and FRINTA.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RMode {
    RN = 0, // nearest, ties to even
    RP = 1, // toward +infinity
    RM = 2, // toward -infinity
    RZ = 3, // toward zero
    RA = 4, // nearest, ties away from zero
}

impl RMode {
    #[inline]
    pub const fn from_bits(b: u32) -> Self {
        match b & 3 {
            0 => RMode::RN,
            1 => RMode::RP,
            2 => RMode::RM,
            _ => RMode::RZ,
        }
    }
    #[inline]
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// IEEE binary formats handled by the engine.
pub(crate) trait Format: Copy {
    const BITS: u32;
    const EXP_BITS: u32;
    const FRAC_BITS: u32;
    const BIAS: i32;
    const IS_HALF: bool;
    const DEFAULT_NAN: u64;
    const QNAN_BIT: u64;
}

#[derive(Copy, Clone)]
pub(crate) struct F16;
#[derive(Copy, Clone)]
pub(crate) struct F32;
#[derive(Copy, Clone)]
pub(crate) struct F64;

impl Format for F16 {
    const BITS: u32 = 16;
    const EXP_BITS: u32 = 5;
    const FRAC_BITS: u32 = 10;
    const BIAS: i32 = 15;
    const IS_HALF: bool = true;
    const DEFAULT_NAN: u64 = 0x7E00;
    const QNAN_BIT: u64 = 1 << 9;
}
impl Format for F32 {
    const BITS: u32 = 32;
    const EXP_BITS: u32 = 8;
    const FRAC_BITS: u32 = 23;
    const BIAS: i32 = 127;
    const IS_HALF: bool = false;
    const DEFAULT_NAN: u64 = 0x7FC0_0000;
    const QNAN_BIT: u64 = 1 << 22;
}
impl Format for F64 {
    const BITS: u32 = 64;
    const EXP_BITS: u32 = 11;
    const FRAC_BITS: u32 = 52;
    const BIAS: i32 = 1023;
    const IS_HALF: bool = false;
    const DEFAULT_NAN: u64 = 0x7FF8_0000_0000_0000;
    const QNAN_BIT: u64 = 1 << 51;
}

#[inline]
pub(crate) const fn sign_mask<F: Format>() -> u64 {
    1u64 << (F::BITS - 1)
}
#[inline]
pub(crate) const fn frac_mask<F: Format>() -> u64 {
    (1u64 << F::FRAC_BITS) - 1
}
#[inline]
pub(crate) const fn exp_field_mask<F: Format>() -> u64 {
    (1u64 << F::EXP_BITS) - 1
}
#[inline]
pub(crate) const fn max_exp_field<F: Format>() -> u32 {
    (1u32 << F::EXP_BITS) - 2
}
#[inline]
pub(crate) const fn zero_bits<F: Format>(sign: bool) -> u64 {
    if sign {
        sign_mask::<F>()
    } else {
        0
    }
}
#[inline]
pub(crate) const fn inf_bits<F: Format>(sign: bool) -> u64 {
    (if sign { sign_mask::<F>() } else { 0 }) | (exp_field_mask::<F>() << F::FRAC_BITS)
}
#[inline]
pub(crate) const fn max_finite_bits<F: Format>(sign: bool) -> u64 {
    let m = ((exp_field_mask::<F>() - 1) << F::FRAC_BITS) | frac_mask::<F>();
    if sign {
        sign_mask::<F>() | m
    } else {
        m
    }
}
#[inline]
pub(crate) const fn default_nan<F: Format>() -> u64 {
    F::DEFAULT_NAN
}
#[inline]
pub(crate) const fn is_nan<F: Format>(bits: u64) -> bool {
    ((bits >> F::FRAC_BITS) & exp_field_mask::<F>()) == exp_field_mask::<F>()
        && (bits & frac_mask::<F>()) != 0
}
#[inline]
pub(crate) const fn is_snan<F: Format>(bits: u64) -> bool {
    is_nan::<F>(bits) && (bits & F::QNAN_BIT) == 0
}
#[inline]
pub(crate) const fn is_qnan<F: Format>(bits: u64) -> bool {
    is_nan::<F>(bits) && (bits & F::QNAN_BIT) != 0
}
#[inline]
pub(crate) const fn quiet_nan<F: Format>(bits: u64) -> u64 {
    bits | F::QNAN_BIT
}
#[inline]
pub(crate) const fn flip_sign<F: Format>(bits: u64) -> u64 {
    bits ^ sign_mask::<F>()
}

/// NaN propagation for one operand (FSQRT, FRECPE, FRINT, ...).
#[inline]
pub(crate) fn process_nan1<F: Format>(a: u64, fpcr: Fpcr) -> FpResult<u64> {
    let mut flags = 0;
    if is_snan::<F>(a) {
        flags |= IOC;
    }
    if fpcr.dn() {
        return FpResult::new(default_nan::<F>(), flags);
    }
    if is_snan::<F>(a) {
        FpResult::new(quiet_nan::<F>(a), flags)
    } else {
        FpResult::new(a, flags)
    }
}

/// NaN propagation for two operands in architectural order (a, b).
#[inline]
pub(crate) fn process_nan2<F: Format>(a: u64, b: u64, fpcr: Fpcr) -> FpResult<u64> {
    let mut flags = 0;
    if is_snan::<F>(a) || is_snan::<F>(b) {
        flags |= IOC;
    }
    if fpcr.dn() {
        return FpResult::new(default_nan::<F>(), flags);
    }
    if is_snan::<F>(a) {
        return FpResult::new(quiet_nan::<F>(a), flags);
    }
    if is_snan::<F>(b) {
        return FpResult::new(quiet_nan::<F>(b), flags);
    }
    if is_qnan::<F>(a) {
        FpResult::new(a, flags)
    } else {
        FpResult::new(b, flags)
    }
}

/// NaN propagation for three operands where `order` lists them in the
/// architectural priority order (for FMADD family: addend, op1, op2).
#[inline]
pub(crate) fn process_nan3<F: Format>(order: [u64; 3], fpcr: Fpcr) -> FpResult<u64> {
    let mut flags = 0;
    for &x in &order {
        if is_snan::<F>(x) {
            flags |= IOC;
        }
    }
    if fpcr.dn() {
        return FpResult::new(default_nan::<F>(), flags);
    }
    for &x in &order {
        if is_snan::<F>(x) {
            return FpResult::new(quiet_nan::<F>(x), flags);
        }
    }
    for &x in &order {
        if is_qnan::<F>(x) {
            return FpResult::new(x, flags);
        }
    }
    // Caller guarantees at least one NaN.
    FpResult::new(default_nan::<F>(), flags | IOC)
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    Zero,
    Finite,
    Inf,
    QNaN,
    SNaN,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct Unpacked {
    pub sign: bool,
    pub class: Class,
    pub exp: i32,
    /// P-bit normalized significand (implicit leading bit at bit FRAC_BITS)
    /// for finite non-zero values.
    pub sig: u64,
}

/// Effective flush-to-zero control for a format.
#[inline]
pub(crate) fn flush_enabled<F: Format>(fpcr: Fpcr) -> bool {
    if F::IS_HALF {
        fpcr.fz16()
    } else {
        fpcr.fz()
    }
}

/// Effective flush-to-zero control for a *result* of `round_pack`.
/// Half-precision arithmetic uses FZ16; half conversions ignore flush (handled
/// by callers passing `false`).
#[inline]
pub(crate) fn result_flush<F: Format>(fpcr: Fpcr) -> bool {
    flush_enabled::<F>(fpcr)
}

/// Unpack `bits`.  If `allow_flush` and the effective FZ control is set, a
/// denormal input becomes a signed zero and `IDC` is raised for f32/f64.
/// (Empirically the FZ16 flush of half-precision arithmetic does not raise IDC;
/// it matches the Arm/QEMU behaviour in our oracle tests.)
#[inline]
pub(crate) fn unpack<F: Format>(bits: u64, fpcr: Fpcr, allow_flush: bool) -> (Unpacked, u32) {
    let sign = (bits & sign_mask::<F>()) != 0;
    let exp_field = ((bits >> F::FRAC_BITS) & exp_field_mask::<F>()) as u32;
    let frac = bits & frac_mask::<F>();
    if exp_field == exp_field_mask::<F>() as u32 {
        if frac == 0 {
            return (
                Unpacked { sign, class: Class::Inf, exp: 0, sig: 0 },
                0,
            );
        }
        let class = if (bits & F::QNAN_BIT) != 0 { Class::QNaN } else { Class::SNaN };
        return (Unpacked { sign, class, exp: 0, sig: 0 }, 0);
    }
    if exp_field == 0 {
        if frac == 0 {
            return (
                Unpacked { sign, class: Class::Zero, exp: 0, sig: 0 },
                0,
            );
        }
        if allow_flush && flush_enabled::<F>(fpcr) {
            let flags = if F::IS_HALF { 0 } else { IDC };
            return (
                Unpacked { sign, class: Class::Zero, exp: 0, sig: 0 },
                flags,
            );
        }
        // Normalize the subnormal: put its leading bit at FRAC_BITS.
        let k = 63 - frac.leading_zeros() as i32;
        let shift = F::FRAC_BITS as i32 - k;
        let sig = frac << shift;
        let exp = 1 - F::BIAS - shift;
        return (
            Unpacked { sign, class: Class::Finite, exp, sig },
            0,
        );
    }
    let sig = (1u64 << F::FRAC_BITS) | frac;
    let exp = exp_field as i32 - F::BIAS;
    (
        Unpacked { sign, class: Class::Finite, exp, sig },
        0,
    )
}

/// Shift `sig` right by `k` bits, returning `(kept, guard, sticky)` where
/// `sticky` includes the incoming `sticky` flag.  Handles k <= 0 (exact left
/// shift) and k >= 128 (all bits become guard/sticky).
#[inline]
pub(crate) fn extract_round(sig: u128, sticky: bool, k: i32) -> (u128, bool, bool) {
    if k <= 0 {
        let kept = if k == 0 {
            sig
        } else {
            // Invariant: sticky is false whenever k < 0 in this engine.
            sig << ((-k) as u32)
        };
        (kept, false, sticky)
    } else if k <= 127 {
        let ku = k as u32;
        let kept = sig >> ku;
        let guard = ((sig >> (ku - 1)) & 1) != 0;
        let mask = if ku == 1 { 0 } else { (1u128 << (ku - 1)) - 1 };
        let tail = (sig & mask) != 0;
        (kept, guard, sticky || tail)
    } else if k == 128 {
        let guard = ((sig >> 127) & 1) != 0;
        let mask = (1u128 << 127) - 1;
        (0, guard, sticky || (sig & mask) != 0)
    } else {
        (0, false, sticky || sig != 0)
    }
}

#[inline]
pub(crate) fn should_inc(rmode: RMode, sign: bool, guard: bool, sticky: bool, lsb: bool) -> bool {
    match rmode {
        RMode::RN => guard && (sticky || lsb),
        RMode::RP => !sign && (guard || sticky),
        RMode::RM => sign && (guard || sticky),
        RMode::RZ => false,
        RMode::RA => guard,
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct RoundOut {
    pub bits: u64,
    pub flags: u32,
}

/// Round a normalized value `(sig + sticky_epsilon) * 2^lsb_exp` into format `F`.
///
/// Invariants: `sig != 0`; if `sticky` is true then the most significant set
/// bit of `sig` is at least at bit `F::FRAC_BITS` (so the fractional sticky
/// bit cannot affect the integer part after the first guard shift).
#[inline]
pub(crate) fn round_pack<F: Format>(
    sign: bool,
    sig: u128,
    lsb_exp: i32,
    sticky: bool,
    rmode: RMode,
    fz_result: bool,
) -> RoundOut {
    debug_assert!(sig != 0);
    let frac_bits = F::FRAC_BITS as i32;
    let msb = 127 - sig.leading_zeros() as i32;
    let exp = lsb_exp + msb;
    let emin = 1 - F::BIAS;
    let emax = F::BIAS;
    let sm = if sign { sign_mask::<F>() } else { 0 };

    if exp < emin {
        if fz_result {
            return RoundOut { bits: sm, flags: UFC };
        }
        let target_lsb = emin - frac_bits;
        let k = target_lsb - lsb_exp;
        let (kept128, guard, sticky_all) = extract_round(sig, sticky, k);
        debug_assert!(kept128 <= (1u128 << (F::FRAC_BITS + 1)));
        let mut kept = kept128 as u64;
        let inexact = guard || sticky_all;
        if should_inc(rmode, sign, guard, sticky_all, (kept & 1) != 0) {
            kept = kept.wrapping_add(1);
        }
        let flags = if inexact { UFC | IXC } else { 0 };
        let bits = if kept == (1u64 << F::FRAC_BITS) {
            // Rounded up to the minimum normal number.
            sm | (1u64 << F::FRAC_BITS)
        } else {
            debug_assert!(kept < (1u64 << F::FRAC_BITS));
            sm | kept
        };
        return RoundOut { bits, flags };
    }

    // Normal (or overflow) path.
    let k = msb - frac_bits;
    let (kept128, guard, sticky_all) = extract_round(sig, sticky, k);
    debug_assert!(kept128 < (1u128 << (F::FRAC_BITS + 2)));
    let mut kept = kept128 as u64;
    let inexact = guard || sticky_all;
    let mut e = exp;
    if should_inc(rmode, sign, guard, sticky_all, (kept & 1) != 0) {
        kept = kept.wrapping_add(1);
        if kept == (1u64 << (F::FRAC_BITS + 1)) {
            kept >>= 1;
            e += 1;
        }
    }
    if e > emax {
        let inf = match rmode {
            RMode::RN => true,
            RMode::RZ => false,
            RMode::RP => !sign,
            RMode::RM => sign,
            RMode::RA => true,
        };
        let bits = if inf { inf_bits::<F>(sign) } else { max_finite_bits::<F>(sign) };
        return RoundOut { bits, flags: OFC | IXC };
    }
    let flags = if inexact { IXC } else { 0 };
    let exp_field = (e + F::BIAS) as u64;
    let frac = kept & frac_mask::<F>();
    let bits = sm | (exp_field << F::FRAC_BITS) | frac;
    RoundOut { bits, flags }
}

/// Exact-zero sign rule used by FPAdd/FPMulAdd.
#[inline]
pub(crate) fn exact_zero_sign(sign_a: bool, sign_b: bool, rmode: RMode) -> bool {
    if sign_a == sign_b {
        sign_a
    } else {
        rmode == RMode::RM
    }
}

#[inline]
fn shift_right_sticky(x: u128, sh: i32) -> (u128, bool) {
    if sh <= 0 {
        (x, false)
    } else if sh < 128 {
        let s = sh as u32;
        let mask = (1u128 << s) - 1;
        (x >> s, (x & mask) != 0)
    } else if sh == 128 {
        (0, x != 0)
    } else {
        (0, x != 0)
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct AddRaw {
    pub sign: bool,
    pub sig: u128,
    pub lsb: i32,
    pub sticky: bool,
}

/// Add two aligned u128 significands with their scale exponents `lsb_exp`.
/// Each non-zero input must have its most significant bit at bit 126.  The
/// result is *not* rounded; feed it to `round_pack`.  Handles both same-sign
/// addition and opposite-sign subtraction, with exact sticky handling.
#[inline]
pub(crate) fn add_aligned(
    mut a_sig: u128,
    mut a_lsb: i32,
    a_sign: bool,
    mut b_sig: u128,
    b_lsb: i32,
    b_sign: bool,
    rmode: RMode,
) -> AddRaw {
    if a_sig == 0 && b_sig == 0 {
        return AddRaw {
            sign: exact_zero_sign(a_sign, b_sign, rmode),
            sig: 0,
            lsb: 0,
            sticky: false,
        };
    }
    if a_sig == 0 {
        return AddRaw { sign: b_sign, sig: b_sig, lsb: b_lsb, sticky: false };
    }
    if b_sig == 0 {
        return AddRaw { sign: a_sign, sig: a_sig, lsb: a_lsb, sticky: false };
    }

    let mut a_sticky = false;
    let mut b_sticky = false;
    if a_lsb > b_lsb {
        let d = a_lsb - b_lsb;
        let (s, st) = shift_right_sticky(b_sig, d);
        b_sig = s;
        b_sticky = st;
    } else if b_lsb > a_lsb {
        let d = b_lsb - a_lsb;
        let (s, st) = shift_right_sticky(a_sig, d);
        a_sig = s;
        a_sticky = st;
        a_lsb = b_lsb;
    }
    let lsb = a_lsb;

    if a_sign == b_sign {
        let sum = a_sig + b_sig;
        let sticky = a_sticky || b_sticky;
        return AddRaw { sign: a_sign, sig: sum, lsb, sticky };
    }

    if a_sig == b_sig && a_sticky == b_sticky {
        return AddRaw {
            sign: exact_zero_sign(a_sign, b_sign, rmode),
            sig: 0,
            lsb,
            sticky: false,
        };
    }
    let (big_sig, big_sign, small_sig, small_sticky) =
        if a_sig > b_sig || (a_sig == b_sig && a_sticky && !b_sticky) {
            (a_sig, a_sign, b_sig, b_sticky)
        } else {
            (b_sig, b_sign, a_sig, a_sticky)
        };
    let mut res_sig = big_sig - small_sig;
    let res_sticky;
    if small_sticky {
        res_sig = res_sig.wrapping_sub(1);
        res_sticky = true;
    } else {
        res_sticky = false;
    }
    debug_assert!(res_sig != 0 || res_sticky);
    AddRaw { sign: big_sign, sig: res_sig, lsb, sticky: res_sticky }
}

/// Integer square root (floor) of a u128.
pub(crate) fn isqrt_u128(n: u128) -> u128 {
    if n == 0 {
        return 0;
    }
    let bits = 128 - n.leading_zeros();
    let mut x = 1u128 << ((bits + 1) / 2);
    loop {
        let y = (x + n / x) >> 1;
        if y >= x {
            return x;
        }
        x = y;
    }
}

// Helpers to convert an unpacked finite significand to round_pack input with
// the leading bit at bit 126 (used by add/FMA).
#[inline]
pub(crate) fn sig_to_top126<F: Format>(sig: u64) -> u128 {
    (sig as u128) << (126 - F::FRAC_BITS)
}
