# tachyon-difftest — REPORT

Crate: `/home/toeesh/documents/droidcompat/alr/tachyon/difftest` (`tachyon-difftest`)
Std-only, no external crates, builds offline. All tests pass (`cargo test --offline`).

## What is implemented

### 1. Architectural `State` (`src/state.rs`)
- `State { x: [u64;31], sp, nzcv, fpcr, fpsr, v: [u128;32], mem: Box<[u8; 4096]> }`.
- `nzcv` uses architectural PSTATE bit positions (N=31, Z=30, C=29, V=28).
- Serialization layout for the differential harness: **800 bytes** of registers
  (x0..x30, sp, nzcv, fpcr, fpsr, 8 bytes reserved padding, then v0..v31 as
  16-byte LE quads) followed by the **4096-byte** scratch page. Total per-case
  stdout payload = 4896 bytes.
- `impl Display` and `impl Debug` (Debug prints full register dump).
- `pub fn diff(a: &State, b: &State) -> Vec<String>` and `State::diff(&self, other)`
  report every mismatched GPR, SP, NZCV, FPCR, FPSR, vector register, and memory byte.

### 2. Minimal static AArch64 ELF writer (`src/a64.rs`, `src/elf.rs`)
- `src/a64.rs` contains hand-written A64 encoders for the stub instructions
  (literal `ldr x/q`, `stp` pre-index, scaled `ldr/str`, `mrs/msr nzcv/fpcr/fpsr`,
  `movz`, `add`, `svc`, `adr`), plus `StubAsm` which collects words and a literal
  pool and patches PC-relative literal offsets. Encodings were checked against
  clang-23's AArch64 assembler (development-only oracle; not a build dependency).
- `src/elf.rs` emits an `ET_EXEC`, `EM_AARCH64` static ELF with entry `0x400100`:
  - **PT_LOAD #0 (RWX, offset 0, vaddr `0x400000`)**: ELF header, program headers,
    hand-assembled loader/dumper stub, literal pool, and the 800-byte output buffer
    at `0x402000`.
  - **PT_LOAD #1 (RW, vaddr `0x600000`, 4 KiB)**: the scratch page, preloaded with
    the initial `State::mem` bytes.
  - **PT_LOAD #2 (RW, BSS-only, vaddr `0x700000`, 64 KiB)**: stack region, zero-filled
    by the loader (`p_filesz=0`, `p_memsz=0x10000`).
  - Note: the task described one PT_LOAD; the stub segment is one RWX PT_LOAD, but
    separate scratch/stack segments are required because they must live at fixed
    addresses (`0x600000` for memory under test, `0x700000` for the stub's teardown
    stack). File size is 16 KiB (BSS stack adds no file bytes).

The stub:
1. Loads every GPR (`x0..x29`, `x30`), `nzcv`, `fpcr`, `fpsr`, `sp` and `v0..v31`
   directly from literal loads (no scratch register needed for GPRs).
2. Executes the supplied instruction words straight-line.
3. Saves all state without clobbering before saving: `stp x0,x1,[sp,#-16]!`, points
   `x0` at the output buffer, stores x0/x1 originals from the stack, x2..x30,
   original SP (reconstructed as `sp+16`), `mrs` of nzcv/fpcr/fpsr, and `str qN`.
4. Writes 800 bytes of state + 4096 bytes of scratch page to stdout with two
   `write` syscalls (A64 syscall 64), then `exit_group(0)` (syscall 94).

Contract/assumption: tests execute straight-line instructions and keep SP inside
the mapped stack region; generated states always do. Memory instructions generated
by `gen` only touch the scratch page.

### 3. Runner (`src/runner.rs`)
- `Runner::new()` locates qemu via `TACHYON_QEMU`, then
  `$HOME/.cache/alr/qemu/qemu-aarch64-static`, then `PATH`.
- Runs the ELF with `-cpu cortex-a76` (default; CPU name is a public field).
- Parses the exact 4896-byte stdout payload into `State`.
- **Gotcha discovered**: this qemu build rejects ELF files that are not executable
  (`Exec format error`); the runner writes to a unique temp file and `chmod 0755`s it.
- Temp files are named `tachyon-difftest-<pid>-<counter>.elf` and deleted after run.

### 4. Random instruction generators (`src/gen.rs`)
- `Category = { Alu, Shift, Bitfield, MulDiv, Csel, LdSt, FpScalar, Neon }`.
- Seeded SplitMix64 `Rng` (`src/rng.rs`, kept from previous attempt) with
  interesting-value bias (`INTERESTING_64/32/F64`).
- `random_state(rng)` produces well-formed states: random/interesting GPRs,
  SP inside the stack mapping, NZCV only in bits 31:28, FPCR restricted to rounding
  mode/FZ/DN (trap enables clear), FPSR restricted to defined bits, random/interesting
  vector quads, pseudo-random scratch memory.
- `gen_one(rng, cat, &mut State) -> u32` and
  `gen_stream(rng, cat, &mut State, count) -> Vec<u32>`.
  - **Alu**: ADD/SUB immediate and shifted-register (with/without flags, 32/64),
    logical shifted-register (AND/ORR/EOR/ANDS with optional N/invert and shifts),
    legal logical immediates (generated from element size / run / rotation),
    MOVN/MOVZ/MOVK, UBFM/SBFM, LSL/LSR/ASR immediate aliases.
  - **Shift**: LSLV/LSRV/ASRV/RORV, shift immediate aliases, CLZ/RBIT/REV/REV16/REV32.
  - **Bitfield**: SBFM/BFM/UBFM with legal random immr/imms and EXTR.
  - **MulDiv**: MADD/MSUB, SMADDL/UMADDL/SMULL/UMULL, SDIV/UDIV, SMULH/UMULH
    (divide-by-zero semantics are defined by A64, no traps).
  - **Csel**: CSEL/CSINC/CSINV/CSNEG and CCMP/CCMN register and immediate forms.
  - **LdSt**: unsigned-offset byte/half/word/dword/signed loads and stores, scalar
    FP S/D/Q loads/stores, STP/LDP signed-offset (X/W/S/D/Q), pre/post-index X/W/S/D/Q.
    Generator mutates base registers to valid scratch addresses. LdSt GPR destinations
    use x0..x19; base pointers use x20..x28, and `gen_stream` assigns a distinct base
    register per instruction (up to 9 instructions) so a load cannot clobber another
    instruction's base pointer.
  - **FpScalar**: FADD/FSUB/FMUL/FDIV/FMAX/FMIN/FMAXNM/FMINNM, FNEG/FABS/FSQRT,
    FMADD/FMSUB/FNMADD/FNMSUB, FCVT s<->d, FCMP (reg and #0.0), FCSEL, FMOV reg/reg and
    FP<->GPR, FRINTN/P/M/Z/A/X/I, FCVTZS/FCVTZU, SCVTF/UCVTF.
  - **Neon**: vector integer ADD/SUB (B/H/S/D with Q), bitwise AND/ORR/EOR/BIC/ORN,
    MUL/MLA, MOVI (8b/16b/2s/4s), DUP, SHL/USHR/SSHR immediate, EXT, ZIP/UZP/TRN,
    vector FP FADD/FSUB/FMUL/FDIV/FMAX/FMIN/FMAXNM/FMINNM, FNEG/FABS/FSQRT.
  - No trapping/nondeterministic instructions are generated (no atomics/exclusives,
    no branches, no system regs, no FP trap enables).

### 5. Backend abstraction and differential comparison (`src/backend.rs`)
- `pub trait Backend { fn run(&self, init: &State, words: &[u32]) -> State; }`
- `QemuBackend` wraps `Runner` (`try_run` returns `Result`; trait `run` panics on error).
- `ReferenceBackend` is a small Rust interpreter covering ADD/SUB (immediate and
  shifted-register, 32/64), AND/ORR/EOR/ANDS shifted-register (incl. invert),
  logical immediates, MOVN/MOVZ/MOVK, UBFM/SBFM/BFM, and LSL/LSR/ASR immediate
  aliases, with full NZCV flag semantics.
- `pub fn compare_states(a, b) -> Vec<String>` (wraps `state::diff`) and
  `pub fn compare_backends<A: Backend, B: Backend>(a, b, init, words) -> Result<(), Vec<String>>`.

## Tests and results

`cargo test --offline` — **16 tests, all pass** (~2.8 s):

- `state::tests::serialize_deserialize_roundtrip`
- `state::tests::diff_reports_changes`
- `a64::tests::stub_encoder_words_match_clang` (encoder words vs clang-verified constants)
- `elf::tests::elf_header_and_phdrs_are_well_formed` (plus `file`/`readelf` verified manually)
- `gen::tests::encodings_match_clang_samples`
- `gen::tests::logical_immediate_roundtrip_formula`
- `gen::tests::all_categories_generate_without_panicking`
- `gen::tests::random_state_is_well_formed`
- `runner::tests::runs_qemu_and_captures_add` (ADD x0,x1,x2 -> 42, all other state preserved)
- `runner::tests::runs_qemu_and_captures_flags_and_memory` (ADDS flags + STR writes scratch)
- `runner::tests::vector_and_fp_regs_roundtrip` (all v0..v31 survive round trip)
- `backend::tests::reference_known_alu_cases`
- `backend::tests::random_state_qemu_roundtrip_no_instructions` (10 random states, no words)
- `backend::tests::compare_1000_random_alu_cases_against_reference` — **1000 random
  ALU streams (1–4 instructions each), reference vs qemu, zero mismatches**
- `backend::tests::qemu_vs_ref_single_instructions_sample` (50 more single-word cases)
- `backend::tests::all_generator_categories_run_under_qemu` (24 cases/category, 4 words each)

Additionally, an ad-hoc stress run of 100 cases per category (4 words each, 800 qemu
processes) completed with no traps or crashes; the temporary stress binary was removed.
`cargo test --offline --release` runtime for 1000 qemu ALU cases is ~2 s on this machine.

## Known gaps / honest caveats

- **Reference interpreter scope is deliberately small**: only the ALU subset produced
  by `Category::Alu` is interpreted in Rust and differentially compared. Shift (variable
  shifts/unary), Bitfield (EXTR/dedicated category), MulDiv, Csel, LdSt, FpScalar and
  Neon are currently validated only by execution under qemu (no SIGILL/segfault/trap),
  not by a Rust semantic model. Generic `gen_stream` can feed any backend; adding a
  reference for more classes is the next natural extension.
- **Straight-line only**: generated streams contain no branches, exceptions, system
  register accesses, atomics/exclusives, or SVE/SME. The stub also assumes straight-line
  execution.
- **SP contract**: the stub uses SP for 16 bytes during teardown, so tests must leave SP
  pointing into the mapped 64 KiB stack region. `random_state` does this; hand-built
  states should too.
- **LdSt base register reuse**: for streams longer than 9 LdSt instructions, base
  registers repeat; pre/post-index instructions update their base, so a longer stream
  could use a drifted base pointer (still likely within the 4 KiB page, but not
  guaranteed for arbitrary length). Current tests use streams of 4.
- **Serialization total 4896 bytes** is fixed (`STATE_SER_LEN = 800` + page 4096);
  no header/magic in the payload (kept minimal for speed).
- **FP state**: only a valid subset of FPCR/FPSR bits is generated and compared;
  trap enables are always clear.
- **Clang cross-binaries** exist under `~/.cache/alr/qemu/cross` and were used only to
  check hand-written encodings during development. The crate itself has no build-time
  dependency on them.
- **No batching**: each case spawns one qemu process (fast enough: ~2–3 ms/case here,
  ~1000 cases in ~2 s release). Could be sped up further with multi-case payloads if
  needed.

## Public API summary

```rust
// state
pub struct State { pub x: [u64;31], pub sp: u64, pub nzcv: u64, pub fpcr: u64,
                  pub fpsr: u64, pub v: [u128;32], pub mem: Box<[u8; 4096]> }
impl State {
    pub fn new() / default() -> State;
    pub fn serialize(&self) -> [u8; 800];
    pub fn deserialize_regs(bytes: &[u8]) -> State;
    pub fn deserialize_full(bytes: &[u8]) -> State;
    pub fn flags_n/z/c/v(&self) -> bool;
    pub fn mem_write_u64(&mut self, off: usize, val: u64);
    pub fn mem_read_u64(&self, off: usize) -> u64;
    pub fn diff(&self, other: &State) -> Vec<String>;
}
pub fn state::diff(a: &State, b: &State) -> Vec<String>;
pub const SCRATCH_BASE: u64 = 0x600000;
pub const PAGE_SIZE: usize = 4096;
pub const STATE_SER_LEN: usize = 800;

// a64 encoders + StubAsm
pub fn a64::{ldr_xt_literal, ldr_qt_literal, adr, add_imm64, str_x_imm, ldr_x_imm,
             str_q_imm, ldr_q_imm, stp_x_pre, movz, mrs_*/msr_*, svc, ...};
pub struct a64::StubAsm { ... }

// elf
pub fn elf::build_elf(init: &State, words: &[u32]) -> Vec<u8>;
pub const elf::{CODE_BASE, OUTBUF_OFF, STACK_BASE, STACK_SIZE, DEFAULT_SP};

// rng
pub struct rng::Rng;  // SplitMix64: new, next_u64/u32, below, range, chance, pick
pub fn rng::{interesting_u64, interesting_u32, interesting_f64_bits};

// runner
pub struct runner::Runner { pub qemu: PathBuf, pub cpu: String, pub keep_temp: bool }
impl Runner {
    pub fn new() -> Result<Runner, RunError>;
    pub fn with_qemu(qemu: impl Into<PathBuf>) -> Runner;
    pub fn run_words(&self, init: &State, words: &[u32]) -> Result<State, RunError>;
}
pub fn runner::find_qemu() -> Option<PathBuf>;

// generators
pub enum gen::Category { Alu, Shift, Bitfield, MulDiv, Csel, LdSt, FpScalar, Neon }
pub fn gen::random_state(rng: &mut Rng) -> State;
pub fn gen::gen_one(rng: &mut Rng, cat: Category, state: &mut State) -> u32;
pub fn gen::gen_stream(rng: &mut Rng, cat: Category, state: &mut State, count: usize) -> Vec<u32>;

// backends
pub trait backend::Backend { fn run(&self, init: &State, words: &[u32]) -> State; }
pub struct backend::QemuBackend { pub runner: Runner }
pub struct backend::ReferenceBackend;
pub fn backend::compare_states(a: &State, b: &State) -> Vec<String>;
pub fn backend::compare_backends<A: Backend, B: Backend>(a, b, init, words)
    -> Result<(), Vec<String>>;
```
