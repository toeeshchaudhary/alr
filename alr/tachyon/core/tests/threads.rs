//! Multi-threaded guest tests: clone/clone3 thread creation, atomics, futex join,
//! exit/exit_group semantics, TLS block + canary, signal table recording.
mod common;

use std::collections::HashMap;
use tachyon_core::Machine;

/// Assemble guest code with local labels. Lines may be `label:` or an instruction;
/// `@label` inside a branch instruction is replaced by the numeric byte offset
/// (`b @loop` -> `b #-12`, `cbz x0, @child` -> `cbz x0, #24`).
fn prog(src: &[&str]) -> Vec<u32> {
    let mut labels: HashMap<String, usize> = HashMap::new();
    let mut insns: Vec<String> = Vec::new();
    for raw in src {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(l) = line.strip_suffix(':') {
            labels.insert(l.trim().to_string(), insns.len());
            continue;
        }
        insns.push(line.to_string());
    }
    let resolved: Vec<String> = insns
        .iter()
        .enumerate()
        .map(|(i, ins)| match ins.find('@') {
            None => ins.clone(),
            Some(at) => {
                let rest = &ins[at + 1..];
                let end = rest
                    .find(|c: char| c == ',' || c.is_whitespace())
                    .map(|k| at + 1 + k)
                    .unwrap_or(ins.len());
                let name = &ins[at + 1..end];
                let target = *labels.get(name).unwrap_or_else(|| panic!("unknown label {name}"));
                let off = (target as isize - i as isize) * 4;
                format!("{}#{}", &ins[..at], off)
            }
        })
        .collect();
    let refs: Vec<&str> = resolved.iter().map(|s| s.as_str()).collect();
    let code = common::assemble(&refs);
    // As a loader does: this memory may have held an earlier test's code, and translations outlive
    // their thread.
    tachyon_core::jit::invalidate_code_range(code.as_ptr() as u64, 4 * code.len() as u64);
    code
}

/// A guest stack (host heap, identity-mapped) with a 16-aligned top.
fn guest_stack(bytes: usize) -> Box<[u8]> {
    vec![0u8; bytes].into_boxed_slice()
}

fn stack_top(s: &[u8]) -> u64 {
    (s.as_ptr() as u64 + s.len() as u64) & !0xF
}

/// Child increments a shared counter with ldaxr/stlxr and ldadd, stores its TLS
/// block/canary/self pointer in the shared state, and exits. Parent futex-waits on
/// the child tid, then returns the counter.
#[test]
fn clone_child_increments_atomic_counter_and_parent_futex_joins() {
    let code = prog(&[
        "mov x19, x0",            // x0 = shared state { counter, tidslot, child_tpidr, child_canary, child_self }
        "mov x20, x1",            // x1 = child stack top
        "add x2, x19, #8",        // parent_tid = &state[1]
        "add x4, x19, #8",        // child_tid = &state[1]
        "movz x0, #0x0f00",
        "movk x0, #0x3d, lsl #16",
        "movz x3, #0x100, lsl #16", // 0x100 << 16 == 0x01000000
        "orr x0, x0, x3",            // flags = 0x13D0F00
        "mov x1, x20",
        "mov x3, #0",             // tls = 0 => TACHYON provides a fresh TLS block
        "mov x8, #220",           // clone
        "svc #0",
        "cbz x0, @child",
        "p_loop:",
        "ldr w2, [x19, #8]",
        "cbz w2, @done",
        "add x0, x19, #8",
        "movz x1, #128",          // FUTEX_WAIT_PRIVATE
        "mov x3, #0",
        "mov x4, #0",
        "mov x5, #0",
        "mov x8, #98",
        "svc #0",                 // futex(&tid, FUTEX_WAIT_PRIVATE, tid, NULL, ...)
        "b @p_loop",
        "done:",
        "ldr x0, [x19, #0]",      // return counter
        "ret",
        "child:",
        "mrs x5, tpidr_el0",
        "str x5, [x19, #16]",
        "ldr x6, [x5, #0x28]",    // stack canary
        "str x6, [x19, #24]",
        "ldr x6, [x5, #0]",       // TCB self pointer
        "str x6, [x19, #32]",
        "mov x9, #3",
        "c_loop:",
        "ldaxr x1, [x19]",
        "add x1, x1, #1",
        "stlxr w2, x1, [x19]",
        "cbnz w2, @c_loop",
        "mov x3, #1",
        "ldadd x3, x4, [x19]",    // atomic fetch-add: counter += 1
        "subs x9, x9, #1",
        "b.ne @c_loop",
        "mov x8, #93",            // exit (thread only)
        "mov x0, #0",
        "svc #0",
    ]);
    let state = vec![0u64; 8].into_boxed_slice();
    let stack = guest_stack(64 * 1024);
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let state_ptr = state.as_ptr() as u64;
    let mut x = [0u64; 8];
    x[0] = state_ptr;
    x[1] = stack_top(&stack);
    let r = m.call(lo, x, [0; 8], &[]).unwrap();

    // 3 iterations x (ldaxr/stlxr + ldadd) = 6 increments.
    assert!(m.process().child_fault().is_none(), "child fault: {:?}", m.process().child_fault());
    assert_eq!(r.x0, 6, "counter mismatch");
    // Child exit cleared the tid slot.
    assert_eq!(state[1] as u32, 0);
    // Child got its own TLS block with a random canary and a self pointer.
    let child_tpidr = state[2];
    let child_canary = state[3];
    let child_self = state[4];
    assert_ne!(child_tpidr, 0);
    assert_ne!(child_tpidr, m.tls_addr(), "child must have its own TLS block");
    assert_eq!(child_self, child_tpidr, "TCB slot 0 is the self pointer");
    assert_ne!(child_canary, 0);
    assert_ne!(child_canary, m.tls_canary(), "child canary must be fresh");
}

/// Main thread's TLS block: tpidr_el0 points at the block, canary at +0x28, self at 0.
#[test]
fn machine_call_has_guest_tls_block_with_canary() {
    let code = prog(&[
        "mrs x0, tpidr_el0",
        "ldr x1, [x0, #0x28]",
        "ldr x2, [x0, #0]",
        "mov x0, x2",
        "ret",
    ]);
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let r = m.call(lo, [0; 8], [0; 8], &[]).unwrap();
    assert_eq!(r.x0, m.tls_addr(), "TCB self pointer");
    assert_eq!(r.x1, m.tls_canary(), "canary at tpidr_el0+0x28");
    assert_ne!(r.x1, 0);
    // Second call reuses the same block (self pointer persists).
    let r2 = m.call(lo, [0; 8], [0; 8], &[]).unwrap();
    assert_eq!(r2.x0, m.tls_addr());
    assert_eq!(r2.x1, m.tls_canary());
}

/// Four threads hammer one counter with ldadd; the final count must be exact.
#[test]
fn four_threads_ldadd_exact_count() {
    const N: u64 = 5000;
    let src = format!(
        "movz x9, #{N}"
    );
    // Build the source with N substituted in the child loop.
    let mut lines: Vec<String> = vec![
        "mov x19, x0".into(), // state: [0]=counter, [1..4]=tid slots, [8..11]=stack tops
        "mov x20, #0".into(), // thread index
        "spawn_loop:".into(),
        "add x9, x19, #64".into(),
        "ldr x1, [x9, x20, lsl #3]".into(), // stack top for thread x20
        "add x2, x19, #8".into(),
        "add x2, x2, x20, lsl #3".into(), // &tid[x20]
        "mov x4, x2".into(),
        "movz x0, #0x0f00".into(),
        "movk x0, #0x3d, lsl #16".into(),
        "movz x3, #0x100, lsl #16".into(),
        "orr x0, x0, x3".into(),
        "mov x3, #0".into(),
        "mov x8, #220".into(),
        "svc #0".into(),
        "cbz x0, @child".into(),
        "add x20, x20, #1".into(),
        "subs x21, x20, #4".into(),
        "b.ne @spawn_loop".into(),
        "mov x20, #0".into(),
        "wait_loop:".into(),
        "add x9, x19, #8".into(),
        "add x9, x9, x20, lsl #3".into(),
        "ldr w2, [x9]".into(),
        "cbz w2, @wait_next".into(),
        "mov x0, x9".into(),
        "movz x1, #128".into(),
        "mov x3, #0".into(),
        "mov x4, #0".into(),
        "mov x5, #0".into(),
        "mov x8, #98".into(),
        "svc #0".into(),
        "b @wait_loop".into(),
        "wait_next:".into(),
        "add x20, x20, #1".into(),
        "subs x21, x20, #4".into(),
        "b.ne @wait_loop".into(),
        "ldr x0, [x19]".into(),
        "ret".into(),
        "child:".into(),
        src,
        "mov x3, #1".into(),
        "child_loop:".into(),
        "ldadd x3, x4, [x19]".into(),
        "subs x9, x9, #1".into(),
        "b.ne @child_loop".into(),
        "mov x8, #93".into(),
        "mov x0, #0".into(),
        "svc #0".into(),
    ];
    let refs: Vec<&str> = lines.iter_mut().map(|s| s.as_str()).collect();
    let code = prog(&refs);

    let mut state = vec![0u64; 16].into_boxed_slice();
    let stacks: Vec<Box<[u8]>> = (0..4).map(|_| guest_stack(128 * 1024)).collect();
    for i in 0..4 {
        state[8 + i] = stack_top(&stacks[i]);
    }
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let mut x = [0u64; 8];
    x[0] = state.as_ptr() as u64;
    let r = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 4 * N, "final ldadd counter");
    assert!(m.process().child_fault().is_none(), "child fault: {:?}", m.process().child_fault());
    for i in 0..4 {
        assert_eq!(state[1 + i] as u32, 0, "tid slot {i} not cleared");
    }
}

/// clone3 with a clone_args struct specifying flags, stack base/size and tid slots.
#[test]
fn clone3_creates_a_thread() {
    let code = prog(&[
        "mov x19, x0",           // state: [0]=counter, [1]=tid slot, [2..]=clone_args (base = x19+16)
        "mov x20, x1",           // child stack base
        "mov x21, x2",           // child stack size
        "movz x3, #0x0f00",
        "movk x3, #0x3d, lsl #16",
        "movz x4, #0x100, lsl #16",
        "orr x3, x3, x4",
        "str x3, [x19, #16]",    // clone_args.flags
        "add x3, x19, #8",
        "str x3, [x19, #32]",    // clone_args.child_tid = &tid slot
        "str x3, [x19, #40]",    // clone_args.parent_tid = &tid slot
        "str x20, [x19, #56]",   // clone_args.stack (lowest address)
        "str x21, [x19, #64]",   // clone_args.stack_size
        "add x0, x19, #16",      // &clone_args
        "mov x1, #88",           // sizeof(struct clone_args)
        "mov x8, #435",          // clone3
        "svc #0",
        "cbz x0, @child",
        "p_loop:",
        "ldr w2, [x19, #8]",
        "cbz w2, @done",
        "add x0, x19, #8",
        "movz x1, #128",
        "mov x3, #0",
        "mov x4, #0",
        "mov x5, #0",
        "mov x8, #98",
        "svc #0",
        "b @p_loop",
        "done:",
        "ldr x0, [x19]",
        "ret",
        "child:",
        "movz x9, #777",
        "mov x3, #1",
        "c_loop:",
        "ldadd x3, x4, [x19]",
        "subs x9, x9, #1",
        "b.ne @c_loop",
        "mov x8, #93",
        "mov x0, #0",
        "svc #0",
    ]);
    let state = vec![0u64; 16].into_boxed_slice();
    let stack = guest_stack(64 * 1024);
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let state_ptr = state.as_ptr() as u64;
    let mut x = [0u64; 8];
    x[0] = state_ptr;
    x[1] = stack.as_ptr() as u64;
    x[2] = stack.len() as u64;
    let r = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 777, "clone3 child did not run as expected");
    assert!(m.process().child_fault().is_none(), "child fault: {:?}", m.process().child_fault());
    assert_eq!(state[1] as u32, 0, "clone3 child_tid not cleared");
}

/// exit (93) ends only the calling thread, not the process/other threads.
#[test]
fn exit_ends_only_the_calling_thread() {
    // Main thread exits with code 7 and must not execute the trailing 'mov x0,#99'.
    let code = prog(&[
        "mov x0, #7",
        "mov x8, #93",
        "svc #0",
        "mov x0, #99",
        "ret",
    ]);
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let r = m.call(lo, [0; 8], [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 7);
    assert_eq!(m.process().exit_code(), None, "exit must not end the process");
}

/// exit_group (94) ends the process, records the exit code and stops other threads.
#[test]
fn exit_group_ends_the_process_and_other_threads() {
    let code = prog(&[
        "mov x19, x0", // state: [0]=counter, [1]=tid slot
        "mov x20, x1", // child stack
        "add x2, x19, #8",
        "add x4, x19, #8",
        "movz x0, #0x0f00",
        "movk x0, #0x3d, lsl #16",
        "movz x3, #0x100, lsl #16",
        "orr x0, x0, x3",
        "mov x1, x20",
        "mov x3, #0",
        "mov x8, #220",
        "svc #0",
        "cbz x0, @child",
        "p_loop:", // until the child is well into its loop
        "ldr x4, [x19]",
        "cmp x4, #1000",
        "b.lo @p_loop",
        "mov x0, #42",
        "mov x8, #94", // exit_group(42)
        "svc #0",
        "mov x0, #99", // must not run
        "ret",
        "child:",
        "child_loop:",
        "mov x3, #1",
        "ldadd x3, x4, [x19]",
        "mov x8, #124", // sched_yield: a loop without system calls never leaves translated code
        "svc #0",
        "b @child_loop",
    ]);
    let state = vec![0u64; 8].into_boxed_slice();
    let stack = guest_stack(64 * 1024);
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    m.set_host_exit_group(false); // keep the Rust test process alive
    let mut x = [0u64; 8];
    x[0] = state.as_ptr() as u64;
    x[1] = stack_top(&stack);
    let _ = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(m.process().exit_code(), Some(42));
    // Wait for the spinning child thread to notice the process exit and finish.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while m.process().live_threads() != 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(m.process().live_threads(), 0, "child thread did not stop on exit_group");
}

/// set_tid_address + gettid: tid is the host tid, the tid slot is cleared on thread exit.
#[test]
fn set_tid_address_and_gettid() {
    // Static storage so the host kernel's set_tid_address clear can never touch freed heap.
    static SLOT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let state = vec![0u64; 4].into_boxed_slice();
    let slot_addr = &SLOT as *const _ as u64;
    let code = prog(&[
        "mov x19, x0",         // state: [1]=tid from set_tid_address, [2]=tid from gettid
        "mov x20, x1",         // x20 = &SLOT
        "mov x0, x20",
        "mov x1, #77",
        "str w1, [x20]",       // make the slot nonzero so the exit clear is observable
        "mov x8, #96",         // set_tid_address(&SLOT)
        "svc #0",
        "str x0, [x19, #8]",
        "mov x8, #178",        // gettid
        "svc #0",
        "str x0, [x19, #16]",
        "mov x0, #5",
        "mov x8, #93",         // exit(5) -> CLEARTID clears SLOT
        "svc #0",
    ]);
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let state_ptr = state.as_ptr() as u64;
    let mut x = [0u64; 8];
    x[0] = state_ptr;
    x[1] = slot_addr;
    let r = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 5);
    let tid_set = state[1];
    let tid_get = state[2];
    assert_ne!(tid_set, 0, "set_tid_address should return a tid");
    assert_eq!(tid_get, tid_set, "gettid and set_tid_address report the same tid");
    assert_eq!(SLOT.load(std::sync::atomic::Ordering::SeqCst), 0, "tid slot cleared on exit");
}

/// rt_sigaction records the guest handler instead of installing it in the host kernel;
/// tgkill/kill to self record pending signals; rt_sigprocmask passes through.
#[test]
fn signal_syscalls_record_guest_state() {
    let code = prog(&[
        "mov x19, x0", // state: [0..4]=act (handler=0x12345678), [4..8]=old, [5]=mask
        "movz x1, #0x5678",
        "movk x1, #0x1234, lsl #16",
        "str x1, [x19]",
        "mov x0, #10",
        "mov x1, x19",
        "mov x2, #0",
        "mov x3, #8",
        "mov x8, #134", // rt_sigaction(10, &act, 0, 8)
        "svc #0",
        "mov x0, #10",
        "mov x1, #0",
        "add x2, x19, #32",
        "mov x3, #8",
        "mov x8, #134", // query old action
        "svc #0",
        "mov x0, #0",   // SIG_BLOCK
        "add x1, x19, #40",
        "mov x2, #0",
        "mov x3, #8",
        "mov x8, #135", // rt_sigprocmask
        "svc #0",
        "mov x8, #172", // getpid
        "svc #0",
        "mov x20, x0",
        "mov x8, #178", // gettid
        "svc #0",
        "mov x1, x0",
        "mov x0, x20",
        "mov x2, #10",
        "mov x8, #131", // tgkill(self, self, 10)
        "svc #0",
        "mov x8, #172",
        "svc #0",
        "mov x1, #12",
        "mov x8, #129", // kill(self, 12)
        "svc #0",
        "ldr x0, [x19, #32]", // return old handler
        "ret",
    ]);
    let state = vec![0u64; 8].into_boxed_slice();
    let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
    let mut m = Machine::new(move |a| a >= lo && a < hi);
    let mut x = [0u64; 8];
    x[0] = state.as_ptr() as u64;
    let r = m.call(lo, x, [0; 8], &[]).unwrap();
    assert_eq!(r.x0, 0x1234_5678, "queried old handler");
    let h = m.process().handler(10).expect("handler recorded");
    assert_eq!(h.sa_handler, 0x1234_5678);
    let pending = m.process().pending_signals();
    assert!(pending.contains(&10), "tgkill self not recorded: {pending:?}");
    assert!(pending.contains(&12), "kill self not recorded: {pending:?}");
}

/// Default exit_group behaviour: with `set_host_exit_group(true)` (the default) guest
/// `exit_group` flushes and calls the host exit_group, terminating the process with the
/// guest's exit code. Runs itself in a subprocess so the test harness survives.
#[test]
fn exit_group_terminates_host_process_by_default() {
    if std::env::var("TACHYON_EXIT_GROUP_CHILD").is_ok() {
        let code = prog(&[
            "mov x0, #9",
            "mov x8, #94", // exit_group(9)
            "svc #0",
            "mov x0, #99",
            "ret",
        ]);
        let (lo, hi) = (code.as_ptr() as u64, code.as_ptr() as u64 + 4 * code.len() as u64);
        let mut m = Machine::new(move |a| a >= lo && a < hi);
        let _ = m.call(lo, [0; 8], [0; 8], &[]);
        // exit_group should not return control; if it does, exit with a sentinel code.
        std::process::exit(77);
    }
    let exe = std::env::current_exe().unwrap();
    let status = std::process::Command::new(exe)
        .args(["--exact", "exit_group_terminates_host_process_by_default", "--nocapture"])
        .env("TACHYON_EXIT_GROUP_CHILD", "1")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(9), "guest exit_group(9) must exit the host with 9");
}
