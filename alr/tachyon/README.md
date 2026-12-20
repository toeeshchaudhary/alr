# Tachyon

ALR's AArch64 -> x86-64 binary translator, a replacement for qemu-aarch64.
Design: ../../plan/DBT.md (native bridge: x86-64 ART + translated app .so only).

Independent crates (each its own workspace, std only, no external deps, one agent each in wave 1):
x86emit  x86-64 machine-code assembler
a64      A64 decoder + Insn definition
rt       code cache, block lookup, signal handling
fp       ARM floating-point semantics
sys      arm64 -> x86-64 syscall and struct translation tables
bridge   Android NativeBridge cdylib shim
difftest differential test harness vs qemu-aarch64
vkthunk  direct Vulkan thunk generator (replaces the packet bridge)
