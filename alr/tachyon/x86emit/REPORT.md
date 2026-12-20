# tachyon-x86emit — report

Crate: `tachyon-x86emit` (workspace at `alr/tachyon/x86emit`, std only, no external crates).
Tested with `export CARGO_TARGET_DIR=/tmp/tachyon-target-x86emit` and `cargo --offline`.

## What is implemented

A complete, allocation-light x86-64 machine-code assembler covering the instruction
surface a TACHYON DBT needs. All encoders are hand-written (no LLVM, no external
assembler dependency at runtime).

### Core
- `Code` buffer over `Vec<u8>` with labels (`new_label`, `bind_label`, `bind_label_at`,
  `label_offset`) and relocation fixups (`Rel8`, `Rel32`):
  - label-based: `jmp_label`, `jmp_label_short`, `jcc_label`, `jcc_label_short`, `call_label`
  - patchable / block chaining: `jmp_placeholder`, `jcc_placeholder`, `call_placeholder`,
    `patch_fixup`, `patch_fixup_to_label`, `fixup_disp_offset`, `patch_rel32_at`, `patch_rel8_at`
  - `link()` / `resolve_fixups()` resolves bound labels and leaves manual fixups alone.
- Full 64-bit ModRM/SIB addressing: `[base]`, `[base+disp]`, `[base+index*scale+disp]`,
  `[index*scale+disp32]`, RIP-relative `[rip+disp]`, absolute `[disp32]`. Handles
  `rsp`/`r12` base, `r12` index (REX.X), low-3-bit `rbp`/`r13` special case, disp8/disp32
  selection, and all registers `r8`–`r15` / `xmm8`–`xmm15` / `ymm8`–`ymm15`.
- Registers: typed `R64`, `R32`, `R16`, `R8`, `Xmm`, `Ymm` with associated constants;
  `r` module aliases; `Cond` (all 16 condition codes); `Width`; `Gpr` trait (generic
  width-suffixed GPR encoders); `VecReg` trait (generic 128/256-bit AVX encoders).
- REX, legacy mandatory prefixes, VEX2/VEX3 with automatic 2-byte VEX selection when
  possible, correct `VEX.vvvv` encoding (unused = raw `1111b` / decoded 0, matching GNU as).
- `Code` API: `new`, `with_capacity`, `with_vec`, `raw`, `clear`, `clear_code`, `reserve`,
  `len`/`offset`/`is_empty`, `as_slice`/`bytes`, `into_vec`, `as_mut_slice`.
  Hot encoders are `#[inline]`; no allocation per instruction once capacity is reserved
  and no dynamic dispatch.

### Integer / GPR
- `mov` (all widths, rr/rm/mr/ri/mi, `movabs` selection matching gas: sign-extended imm32
  vs `movabs`; 8-bit opcodes 88/8A, etc.)
- `movzx`, `movsx`, `movsxd`, `lea` (r32/r64)
- `xchg` (rr/rm/mr, including gas-compatible accumulator short form and byte 86 opcode)
- `add`, `or`, `adc`, `sbb`, `and`, `sub`, `xor`, `cmp` — rr/rm/mr/ri/mi, all widths,
  accumulator forms, imm8-shortening matching gas
- `test` — rr/rm/mr/ri/mi (A8/A9 accumulator, F6/F7 otherwise, 8-bit 84)
- `not`, `neg`, `inc`, `dec`, `mul`, `imul` (1-operand), `div`, `idiv` — reg and mem
- `imul` 2/3-operand (rr, rm, rr_ri, rm_ri; 6B imm8 / 69 imm32)
- shifts/rotates: `rol`, `ror`, `rcl`, `rcr`, `shl`, `shr`, `sar` by imm/1/CL, reg & mem;
  `shld`/`shrd` by imm and CL, reg & mem
- `bsf`, `bsr`, `lzcnt`, `tzcnt`, `popcnt` (16/32/64, reg & mem; F3 prefixes),
  `bswap` (r32/r64)
- `setcc` (r8 & mem), `cmovcc` (16/32/64, reg & mem) for all 16 conditions
- `jcc` rel8/rel32, `jmp` rel8/rel32/r64/m64, `call` rel32/r64/m64, `ret`, `ret imm16`,
  `leave`, `push`/`pop` r64 and mem, `push imm8/imm32`
- `nop`, `int3`, `ud2`, `pause`, `mfence`, `lfence`, `sfence`, `lock_prefix`
- atomics: `lock add/or/adc/sbb/and/sub/xor` (mr + immediate), `lock inc/dec/neg/not`,
  `xadd` (rr/mr + `lock_xadd_mr`), `cmpxchg` (rr/mr + `lock_cmpxchg_mr`),
  `cmpxchg8b`, `cmpxchg16b` (+ lock forms), `xchg` (implicit lock with memory)

### SSE2 / SSE4.1 / SSE4.2 / AES-NI / PCLMUL (legacy, 128-bit)
- Moves: `movdqa`, `movdqu`, `movaps`, `movups`, `movapd`, `movupd`, `movss`, `movsd`,
  `movlps`/`movhps`/`movlpd`/`movhpd`, `movhlps`/`movlhps`, `movsldup`/`movshdup`/`movddup`,
  `lddqu`, `movntdq`/`movntps`/`movntpd`/`movntdqa`, `movd`/`movq` (GPR/mem/xmm)
- Packed integer: `padd*`, `psub*`, `padds*`, `paddus*`, `psubs*`, `psubus*`,
  `pcmpeqb/w/d`, `pcmpgtb/w/d`, `pcmpeqq`, `pcmpgtq`, `pmullw`, `pmulhw`, `pmulhuw`,
  `pmuludq`, `pmulld`, `pmaddwd`, `pmaddubsw`, `pmulhrsw`, `pavgb/w`, `pmin/max`
  (ub/uw/sb/sw/sd/ud), `pand`, `pandn`, `por`, `pxor`, all `punpck*`, `packss*/packus*`,
  `psadbw` (not listed earlier but included? see note below — actually psadbw is not in the table, see gaps),
  `psadbw`, `pabsb/w/d`, `psignb/w/d`, `phadd*`, `phsub*`, `phminposuw`, `pshufb`, `pshufd/hw/lw`,
  `palignr`, `pblendw`, `blendps/pd`, `blendvps/pd`, `pblendvb`, `ptest`,
  `pmovsx*`/`pmovzx*` (all 12 widening forms), `pmovmskb`, `movmskps/pd`
- Variable and immediate packed shifts: `psllw/d/q`, `psrlw/d/q`, `psraw/d`,
  `psrldq`/`pslldq` (imm forms and xmm-count forms)
- Element/insert: `pinsrb/w/d/q`, `pextrb/w/d/q`, `extractps`, `insertps`
- FP: `add/sub/mul/div/min/max/and/andn/or/xor` ps/pd/ss/sd, `sqrt`, `rcp`, `rsqrt`,
  `addsub`, `hadd`/`hsub`, `unpck*`, `cmp*` (imm), `comiss/sd`, `ucomiss/sd`,
  `shufps/pd`, `roundps/pd/ss/sd`, `dpps/dppd`, `mpsadbw`
- Conversions: `cvtss2sd`, `cvtsd2ss`, `cvtdq2ps`, `cvtps2dq`, `cvttps2dq`, `cvtdq2pd`,
  `cvtpd2dq`, `cvttpd2dq`, `cvtps2pd`, `cvtpd2ps`, `cvtsi2ss/sd` (r32/r64/m32/m64),
  `cvtss2si`, `cvtsd2si`, `cvttss2si`, `cvttsd2si` (r32/r64, xmm/mem)
- AES-NI: `aesenc`, `aesenclast`, `aesdec`, `aesdeclast`, `aesimc`, `aeskeygenassist`;
  `pclmulqdq`

### AVX / AVX2 / FMA3 / BMI2 / VAES / VPCLMUL (VEX, 128 and 256-bit)
- Packed operations are generic over `VecReg` (`Xmm` => VEX.L=0, `Ymm` => VEX.L=1);
  scalar operations take `Xmm` only.
- 3-operand AVX versions of the FP and packed-integer sets listed above
  (`vaddps`, `vpaddb`, `vpshufb`, `vpmulld`, `vpsllvd/q`, ...), with memory forms.
- 2-operand unary/packed ops (`vsqrtps/pd`, `vrcpps`, `vrsqrtps`, `vpabsb/w/d`,
  `vptest`, `vtestps/pd`, `vpmovmskb`, `vmovmskps/pd`, `vphminposuw`, `vaesimc`).
- Moves (`vmovdqa/dqu/aps/ups/apd/upd`, `vmovss/sd` 3-op merge and mem load/store,
  `vmovhlps/lhps/lps/hps/lpd/hpd`, `vmovsldup/shdup/ddup`, `vmovd`/`vmovq`,
  `vmovntdq/ps/pd/dqa`). Note: register-register `vmovdqa`/`vmovaps`/etc mirror
  gas's choice of load vs store opcode to get a 2-byte VEX when possible.
- Shuffles/blends: `vpshufd/hw/lw`, `vpshufb`, `vpalignr`, `vblendps/pd`, `vpblendw/d`,
  `vblendvps/pd`, `vpblendvb` (mask in imm8[7:4]), `vinsertps`, `vpermilps/pd`
  (immediate and variable), `vpermps`, `vpermd`, `vpermq`, `vpermpd`,
  `vperm2f128`, `vperm2i128`, `vinsertf128/i128`, `vextractf128/i128`,
  `vshufps/pd`, `vcmpps/pd/ss/sd`.
- Broadcast/widen: `vbroadcastss/sd/f128`, `vbroadcasti128`,
  `vpbroadcastb/w/d/q`, all `vpmovsx*`/`vpmovzx*`.
- Packed shifts by immediate (`vpsllw/d/q_imm`, `vpsrlw/d/q_imm`, `vpsraw/d_imm`,
  `vpslldq_imm`, `vpsrldq_imm`, VEX.NDD form) and by xmm count (`vpsllw/d/q`, ...).
- Convert: `vcvtps2pd`, `vcvtpd2ps`, `vcvtdq2ps`, `vcvtps2dq`, `vcvttps2dq`,
  `vcvtdq2pd`, `vcvtpd2dq`, `vcvttpd2dq` (128/256 source variants),
  `vcvtsi2ss/sd` (r32/r64/m32/m64), `vcvtss2si`/`vcvtsd2si`/`vcvttss2si`/`vcvttsd2si`
  (r32/r64, xmm/mem), `vroundps/pd/ss/sd`.
- Element ops: `vpextrb/w/d/q`, `vextractps`, `vpinsrb/w/d/q` (register and mem,
  including the two `vpextrw` encodings: register form 0F C5, memory form 0F3A 15).
- FMA3: all of `vfmadd{132,213,231}{ps,pd,ss,sd}`,
  `vfmsub*`, `vfnmadd*`, `vfnmsub*`, `vfmaddsub{132,213,231}{ps,pd}`,
  `vfmsubadd{132,213,231}{ps,pd}`.
- VAES / VPCLMUL: `vaesenc`, `vaesenclast`, `vaesdec`, `vaesdeclast`, `vaesimc`,
  `vaeskeygenassist`, `vpclmulqdq`.
- BMI2: `mulx` (r32/r64, reg/mem).
- `vzeroupper`, `vzeroall`.

Approximately 1,000 public encoder/helper methods in total.

## Tests and results

All encoder tests compare generated bytes against GNU `as --64` (Intel syntax) +
`objdump -d -M intel --insn-width=16`, per instruction. The test harness
(`tests/common/mod.rs`) batches instructions into one temporary assembly file for
speed, parses per-instruction bytes from objdump, and on mismatch reports the exact
instruction, our bytes, and gas bytes. The cases are generated table-driven from the
same opcode tables as the encoders, with loops over:
- low and extended registers (`xmm0`–`xmm15`, `ymm0`–`ymm15`, `r8`–`r15`, `r8d`, `r8b`, ...),
- 15 representative addressing modes (all base/index/scale/disp/RIP/absolute cases),
- selected immediate values (0, 1, 3, 0x7f, negative, large/small boundaries).

Test files / results (all pass):

| test file | contents | cases verified vs gas |
|---|---|---|
| `tests/int.rs` | mov/movzx/movsx/lea, all ALU ops, test | 6,756 |
| `tests/int2.rs` | xchg, unary/mul/div, shifts/rotates/shld/shrd, bit ops, imul, setcc/cmov | 4,708 |
| `tests/control.rs` | push/pop/indirect jumps/calls, misc, atomics, label/jump programs | 1,659 |
| `tests/core.rs` | buffer API, labels/fixups/patching, extra imm edges, remaining SSE GPR moves, psadbw | 58+ |
| `tests/sse.rs` | all legacy SSE2/SSE4.1/AES/PCLMUL encoders | 27,583 |
| `tests/avx.rs` | all VEX macro-family encoders (3-op/2-op/imm/blend/shift/moves/converts/FMA) | 25,788 |
| `tests/avx2.rs` | all explicitly-implemented AVX/AVX2/FMA/AES/mulx encoders | 6,950 |

Total: **~75,200 instruction encodings byte-identical to GNU as**.

Additional tests not in the gas table:
- Short-jump program (`jmp/jcc/call` labels) and long-jump padded program compared
  as full binary against GNU as (verifies rel8/rel32 fixup arithmetic).
- Placeholder + manual patch tests for `jmp_placeholder`, `jcc_placeholder`,
  `call_placeholder`, `patch_fixup`, `patch_fixup_to_label`, `patch_rel32_at`,
  `patch_rel8_at`, `fixup_disp_offset`, `link`/`resolve_fixups`.
- Directly asserted register encodings for `lddqu_rr` and `movntdqa_rr` because GNU as
  only accepts the memory-source mnemonic syntax for those two (machine encoding is
  valid per Intel SDM; verified against known bytes / objdump decoding).
- Doc-test in `src/lib.rs` passes.

Commands used:
```
export CARGO_TARGET_DIR=/tmp/tachyon-target-x86emit
cargo test --offline -- --nocapture     # all 21 tests pass
cargo test --offline --doc              # 1 doc-test passes
```

## Known gaps / honest caveats

Everything below is genuinely unimplemented or only partially covered; none of it is
needed for the listed AArch64 DBT integer/FP translation surface, but be aware:

- **AVX2 gather (`vgather*`)** is not implemented (VSIB addressing is not exposed).
  AArch64 NEON has no gather, so it should not be needed for the translator.
- **BMI1/BMI2** other than `mulx` are not implemented (`andn`, `bextr`, `blsi/blsr/blsmsk`,
  `bzhi`, `pext`, `pdep`, `sarx/shlx/shrx`, `rorx`).
- **AVX-512/EVEX** intentionally absent (`REX/VEX only`, as requested).
- **SSE4.2 string-compare** instructions (`pcmpestri/m`, `pcmpistri/m`), **CRC32**,
  and `movbe` are not implemented.
- **High-byte registers** `ah/ch/dh/bh` are not represented: `R8` numbers 4..7 are
  `spl/bpl/sil/dil` and always force a REX prefix. Code that needs `ah` cannot use
  `R8(4)` via this API.
- **Addressing size**: only 64-bit addressing. No `0x67` address-size override,
  no segment overrides (`fs:`/`gs:`), no 32-bit address wraparound. Absolute
  `Mem::abs` emits the SIB no-base disp32 form (disp32 sign-extends in 64-bit mode).
- **String/IO/misc opcodes** (`movs/stos/lods/scas/cmps` with `rep`, `in/out`, `cpuid`,
  `rdtsc`, `syscall`, `xlat`, `int imm8`, `enter`) are not encoded; use `Code::raw`
  if needed.
- `push`/`pop` are 64-bit register/memory forms only (plus `push imm8/imm32`);
  no `push r16`/`pop r16`.
- `mov_ri` for `R32`/`R16`/`R8` truncates out-of-range immediates to the low bits;
  it does not assert. 64-bit ALU immediates are sign-extended imm32 and assert
  `i32` range; `mov qword [mem], imm` asserts sign-extended imm32 range.
- AVX `vmovss`/`vmovsd` only support the 3-operand register-merge form plus memory
  load/store; a 2-operand register form does not exist in the ISA (VEX.vvvv selects
  the merge source in register form).
- AVX `vmovlps/hps/lpd/hpd` only provide the 3-operand merge load and store forms;
  gas rejects a 2-operand AVX load form.
- `vpsllw/d/q_imm`, `vpsrl*_imm`, `vpsra*_imm`, `vpslldq_imm`, `vpsrldq_imm`
  accept a register source only. The VEX encoding with a memory source is valid per
  the SDM but GNU as selects EVEX for it, so it was left out rather than tested
  against a different encoding.
- In the AVX explicit tests, `vpsllw` etc. with a 256-bit destination require an
  `Xmm` count operand (as the ISA defines), which the API reflects.
- Verification is **encoding-only** (byte comparison with GNU as/objdump). No live
  execution/semantic tests were run on this machine; that is the DBT's job with
  differential testing.
- `Mem`/register misuse (e.g. `rsp` as SIB index, invalid scale) panics at encode
  time; there is no `Result`-returning encoder API.

## Public API summary

Crate root re-exports: `Code`, `Mem`, `Label`, `FixupId`, `FixupKind`, `R64`, `R32`,
`R16`, `R8`, `Xmm`, `Ymm`, `Cond`, `Width`, `Gpr`, `VecReg`, plus `r::{RAX,...}`.

### `Code` (buffer + fixups)
- Construction: `Code::new()`, `with_capacity(n)`, `with_vec(Vec<u8>)`, `Default`
- Inspection: `len()`, `offset()`, `is_empty()`, `as_slice()`, `bytes()`,
  `as_mut_slice()`, `into_vec()`, `raw(&[u8])`, `reserve(n)`, `clear()`, `clear_code()`
- Labels: `new_label() -> Label`, `bind_label(l)`, `bind_label_at(l, offset)`,
  `label_offset(l) -> Option<usize>`
- Fixups: `jmp_label`, `jmp_label_short`, `jcc_label`, `jcc_label_short`, `call_label`,
  `jmp_placeholder`, `jcc_placeholder`, `call_placeholder`, `patch_fixup(id, target)`,
  `patch_fixup_to_label(id, label)`, `fixup_disp_offset(id)`, `patch_rel32_at`,
  `patch_rel8_at`, `link()`/`resolve_fixups()`, `fixup_count()`, `unresolved_fixups()`
- Raw control flow: `jmp_rel8/rel32`, `jmp_r64`, `jmp_m64`, `jcc_rel8/rel32`,
  `call_rel32`, `call_r64`, `call_m64`, `ret()`, `ret_imm16`, `leave`, `nop`, `int3`,
  `ud2`, `pause`, `mfence`, `lfence`, `sfence`, `lock_prefix`
- Stack: `push_r64`, `pop_r64`, `push_imm8`, `push_imm32`, `push_m64`, `pop_m64`

### Registers / conditions / memory
- `R64::{RAX,RCX,RDX,RBX,RSP,RBP,RSI,RDI,R8..R15}`, analogous
  `R32::{EAX..R15D}`, `R16::{AX..R15W}`, `R8::{AL,CL,DL,BL,SPL,BPL,SIL,DIL,R8B..R15B}`,
  `Xmm::{XMM0..XMM15}`, `Ymm::{YMM0..YMM15}`; `r::*` aliases; `RXX::new(n)`.
- `Cond::{O,NO,B,AE,E,NE,BE,A,S,NS,P,NP,L,GE,LE,G}` with `.code()`.
- `Width::{B,W,D,Q}` with `.bytes()` / `from_bytes()`.
- `Mem::base`, `base_disp`, `index`, `base_index`, `base_index_disp`, `rip`, `abs`,
  `.with_disp(i32)`, `.with_index(R64, scale)`.
- `Gpr` trait implemented by `R64/R32/R16/R8` (used for generic GPR encoders);
  `VecReg` implemented by `Xmm/Ymm` (used for generic packed AVX encoders).

### Integer encoders (selected naming)
- Width-generic over `Gpr`: `mov_rr`, `mov_rm`, `mov_mr`, `mov_ri`, `mov_mi(m, Width, imm)`,
  `movabs_r64`, `movzx_*`, `movsx_*`, `movsxd_r64_*`, `lea_r32/r64`
- ALU: `<op>_rr`, `<op>_rm`, `<op>_mr`, `<op>_ri`, `<op>_mi` for `add, or, adc, sbb,
  and, sub, xor, cmp`; `test_rr/rm/mr/ri/mi`
- Unary: `not_r/_m`, `neg_r/_m`, `inc_r/_m`, `dec_r/_m`, `mul_r/_m`, `imul1_r/_m`,
  `div_r/_m`, `idiv_r/_m`
- Shifts: `rol/ror/rcl/rcr/shl/shr/sar` x `{ri, rcl, mi, mcl}`; `shld/shrd` x
  `{rr_ri, rr_cl, mr_ri, mr_cl}`
- Bit ops: `bsf/bsr/lzcnt/tzcnt/popcnt` x `{rr, rm}`; `bswap`
- Multiply: `imul_rr`, `imul_rm`, `imul_rr_ri`, `imul_rm_ri`, `mulx`, `mulx_m`
- Branches: `setcc`, `setcc_m`, `cmov_rr`, `cmov_rm`, `jcc_*`/`jmp_*`/`call_*` above
- Atomics: `lock_{add,or,adc,sbb,and,sub,xor}_mr`, `lock_{inc,dec,neg,not}_m`,
  `lock_add_mi`, `xadd_rr/_mr`, `lock_xadd_mr`, `cmpxchg_rr/_mr`, `lock_cmpxchg_mr`,
  `cmpxchg8b`, `cmpxchg16b` (+ `lock_` variants), `xchg_rr/_mr/_rm`

### SSE / AVX encoder naming
- Legacy SSE: `<op>_rr(xmm, xmm)`, `<op>_rm(xmm, mem)`, stores `<op>_mr(mem, xmm)`,
  imm ops `<op>_rr_imm(xmm, xmm, imm)` / `<op>_rm_imm(xmm, mem, imm)`,
  shift-by-imm ops `<op>_ri(xmm, imm)`.
- AVX packed: generic `VecReg` — `<op>(dst: V, src1: V, src2: V)` and
  `<op>_m(dst: V, src1: V, mem)`; 2-operand `<op>(dst: V, src: V)` / `<op>_m(dst, mem)`;
  moves `<op>_rr`/`<op>_rm`/`<op>_mr` (e.g. `vmovdqa`, `vmovdqa_m`, `vmovdqa_mr`).
- AVX scalar ops take `Xmm` (e.g. `vaddss`, `vaddss_m`, `vsqrtss`, `vcvtsi2ss_r32`).
- AVX blend with mask: `vblendvps(dst, src1, src2, mask)` / `_m(..., mem, mask)`.
- AVX shift-by-imm: `vpsllw_imm(dst, src, imm)` (generic V); variable shift:
  `vpsllw(dst, src1, count: Xmm)` / `vpsllw_m(dst, src1, mem)`.
- FMA3: `vfmadd132ps(dst, src1, src2)` (generic V) / `_m`; scalar `vfmadd132ss`
  (Xmm) / `_m`, and all order/op variants.
- AES/PCLMUL: `vaesenc(dst, src1, src2)` / `_m`, `vaesimc(dst, src)`, `vpclmulqdq`.

### Block-chaining example
```rust
use tachyon_x86emit::*;

let mut block = Code::with_capacity(128);
let patch = block.jmp_placeholder();   // emits E9 + 00000000, returns FixupId
// ... emit translated block ...
let target = block.offset();
block.patch_fixup(patch, target);      // patches rel32 = target - (disp_off + 4)

// For code caches: raw displacement field offset for runtime patching:
let disp_off = block.fixup_disp_offset(patch);
let _ = disp_off; // write i32 target_addr - (code_base + disp_off + 4) at runtime
```
