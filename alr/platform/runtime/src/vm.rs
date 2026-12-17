//! Phase 1 DEX interpreter ("art-mini"): executes method bodies from DEX files against
//! framework stubs. This is deliberately a small interpreter, not ART: it proves the
//! package -> class loading -> bytecode execution -> framework call -> native bridge
//! path end to end. PRD §8.2 (ART), §16 Phase 1 exit criterion.

use alr_apk::dex::{Code, Dex};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub enum Value {
    Void,
    Int(i32),
    Str(String),
    Obj(String),
    Null,
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_obj(&self) -> Option<&str> {
        match self {
            Value::Obj(c) => Some(c),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null | Value::Void)
    }
}

/// Host hooks: the VM is Android-side code; logging and native loading cross into the
/// Linux-native runtime through this interface (PRD §7.1 bridge plane).
pub trait RuntimeHooks {
    fn log(&mut self, level: char, tag: &str, msg: &str);
    /// `System.loadLibrary(name)` -> extract + load a native library for the app.
    fn load_library(&mut self, name: &str) -> Result<(), String>;
    /// Call a JNI native method symbol in a loaded library.
    fn call_native(
        &mut self,
        class: &str,
        name: &str,
        proto: &str,
        args: &[Value],
    ) -> Result<Value, String>;
}

pub struct Vm<'a, 'h> {
    pub dexes: &'a [Dex],
    pub hooks: &'h mut dyn RuntimeHooks,
    pub executed: Vec<String>,
    pub unresolved: Vec<String>,
    pub steps: u64,
    pub steps_limit: u64,
}

fn proto_string(ret: &str, params: &[String]) -> String {
    // Standard JVM descriptor form: (params)ret
    format!("({}){}", params.join(""), ret)
}

impl<'a, 'h> Vm<'a, 'h> {
    pub fn new(dexes: &'a [Dex], hooks: &'h mut dyn RuntimeHooks) -> Self {
        Vm {
            dexes,
            hooks,
            executed: Vec::new(),
            unresolved: Vec::new(),
            steps: 0,
            steps_limit: 5_000_000,
        }
    }

    pub fn find_method(
        &self,
        class: &str,
        name: &str,
        proto: &str,
    ) -> Option<(Option<Code>, bool, alr_apk::dex::MethodId)> {
        for dex in self.dexes {
            if let Some(cd) = dex.find_class(class) {
                for m in cd.direct_methods.iter().chain(cd.virtual_methods.iter()) {
                    if let Some(id) = dex.methods.get(m.method_idx) {
                        let p = proto_string(&id.proto.ret, &id.proto.params);
                        if id.name == name && p == proto {
                            let is_native = m.access_flags & 0x100 != 0;
                            return Some((m.code.clone(), is_native, id.clone()));
                        }
                    }
                }
            }
        }
        None
    }

    /// Execute a method. `args` are ordered as in the DEX call: receiver first for
    /// instance methods.
    pub fn invoke(
        &mut self,
        class: &str,
        name: &str,
        proto: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        let full = format!("{class}.{name}{proto}");
        if !self.executed.contains(&full) {
            self.executed.push(full.clone());
        }
        match self.find_method(class, name, proto) {
            Some((Some(code), _, _)) => self.exec_code(class, name, proto, &code, args),
            Some((None, true, mid)) => {
                let native = self.hooks.call_native(class, name, proto, args)?;
                // Native methods returning objects are handled by the hook itself.
                let _ = mid;
                Ok(native)
            }
            Some((None, false, _)) => Ok(Value::Void), // declared abstract
            None => self.stub(class, name, proto, args),
        }
    }

    fn exec_code(
        &mut self,
        class: &str,
        name: &str,
        proto: &str,
        code: &Code,
        args: &[Value],
    ) -> Result<Value, String> {
        let mut regs = vec![Value::Void; code.registers_size as usize];
        let start = (code.registers_size as usize).saturating_sub(code.ins_size as usize);
        for (i, a) in args.iter().enumerate() {
            if start + i < regs.len() {
                regs[start + i] = a.clone();
            }
        }
        let insns = &code.insns;
        let mut pc: usize = 0;
        let mut last = Value::Void;
        loop {
            self.steps += 1;
            if self.steps > self.steps_limit {
                return Err(format!("vm: step limit exceeded in {class}.{name}{proto}"));
            }
            if pc >= insns.len() {
                return Err(format!("vm: fell off end of {class}.{name}{proto}"));
            }
            let u0 = insns[pc];
            let op = (u0 & 0xff) as u8;
            let aa = ((u0 >> 8) & 0xff) as usize;
            match op {
                0x00 => pc += 1,
                0x01 | 0x07 | 0x08 => {
                    // move / move-object: 12x
                    let a = ((u0 >> 8) & 0xf) as usize;
                    let b = ((u0 >> 12) & 0xf) as usize;
                    regs[a] = regs.get(b).cloned().unwrap_or(Value::Void);
                    pc += 1;
                }
                0x0a | 0x0b | 0x0c => {
                    // move-result (0x0a), move-result-wide (0x0b), move-result-object (0x0c)
                    regs[aa] = last.clone();
                    pc += 1;
                }
                0x0e => return Ok(Value::Void),
                0x0f | 0x11 => return Ok(regs[aa].clone()),
                0x10 => {
                    // return-wide: 2 regs, treat as int pair -> unsupported
                    return Err("vm: return-wide not supported".into());
                }
                0x12 => {
                    // const/4 vA, #+B (12x)
                    let a = ((u0 >> 8) & 0xf) as usize;
                    let b = ((u0 as i16) >> 12) as i32;
                    regs[a] = Value::Int(b);
                    pc += 1;
                }
                0x13 => {
                    // const/16 vAA, #+BBBB (21s)
                    let v = insns[pc + 1] as i16 as i32;
                    regs[aa] = Value::Int(v);
                    pc += 2;
                }
                0x14 => {
                    // const vAA, #+BBBBBBBB (31i)
                    let v = (insns[pc + 1] as u32 | ((insns[pc + 2] as u32) << 16)) as i32;
                    regs[aa] = Value::Int(v);
                    pc += 3;
                }
                0x1a | 0x1b => {
                    // const-string / const-string/jumbo
                    let idx = if op == 0x1a {
                        let i = insns[pc + 1] as usize;
                        pc += 2;
                        i
                    } else {
                        let i = insns[pc + 1] as usize | ((insns[pc + 2] as usize) << 16);
                        pc += 3;
                        i
                    };
                    let s = self
                        .dexes
                        .iter()
                        .find_map(|d| d.strings.get(idx).cloned())
                        .ok_or_else(|| format!("vm: string index {idx} out of range"))?;
                    regs[aa] = Value::Str(s);
                }
                0x1f => {
                    // check-cast: no-op
                    pc += 2;
                }
                0x22 => {
                    // new-instance vAA, type@BBBB
                    let tidx = insns[pc + 1] as usize;
                    let desc = self
                        .dexes
                        .iter()
                        .find_map(|d| d.types.get(tidx).cloned())
                        .unwrap_or_else(|| "Ljava/lang/Object;".into());
                    regs[aa] = Value::Obj(desc);
                    pc += 2;
                }
                0x28 => {
                    // goto +AA
                    let off = ((u0 >> 8) as i8) as isize;
                    pc = (pc as isize + off) as usize;
                }
                0x29 => {
                    // goto/16 +AAAA
                    let off = insns[pc + 1] as i16 as isize;
                    pc = (pc as isize + off) as usize;
                }
                0x6e | 0x6f | 0x70 | 0x71 | 0x72 => {
                    // invoke-virtual/super/direct/static/interface (35c)
                    let count = ((u0 >> 12) & 0xf) as usize;
                    let g = ((u0 >> 8) & 0xf) as usize;
                    let midx = insns[pc + 1] as usize;
                    let u2 = insns[pc + 2];
                    let mut arg_regs = vec![
                        (u2 & 0xf) as usize,
                        ((u2 >> 4) & 0xf) as usize,
                        ((u2 >> 8) & 0xf) as usize,
                        ((u2 >> 12) & 0xf) as usize,
                        g,
                    ];
                    arg_regs.truncate(count);
                    let args: Vec<Value> = arg_regs
                        .iter()
                        .map(|&r| regs.get(r).cloned().unwrap_or(Value::Void))
                        .collect();
                    let dex = self
                        .dexes
                        .iter()
                        .find(|d| d.methods.get(midx).is_some())
                        .ok_or_else(|| format!("vm: method index {midx} out of range"))?;
                    let mid = dex.methods[midx].clone();
                    let p = proto_string(&mid.proto.ret, &mid.proto.params);
                    last = self.invoke(&mid.class, &mid.name, &p, &args)?;
                    pc += 3;
                }
                0x62 => {
                    // sget-object vAA, field@BBBB (21c): used for System.out; unsupported
                    let fidx = insns[pc + 1] as usize;
                    self.unresolved.push(format!("sget-object field#{fidx}"));
                    regs[aa] = Value::Null;
                    pc += 2;
                }
                _ => {
                    return Err(format!(
                        "vm: unsupported opcode 0x{op:02x} in {class}.{name}{proto} at pc={pc}"
                    ));
                }
            }
        }
    }

    /// Framework stubs. Anything not implemented here is reported, never faked silently.
    fn stub(
        &mut self,
        class: &str,
        name: &str,
        proto: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        match (class, name) {
            ("Ljava/lang/Object;", "<init>") => Ok(Value::Void),
            ("Landroid/app/Activity;", "<init>") => Ok(Value::Void),
            ("Landroid/app/Activity;", "onCreate")
            | ("Landroid/app/Activity;", "onStart")
            | ("Landroid/app/Activity;", "onResume")
            | ("Landroid/app/Activity;", "onPause")
            | ("Landroid/app/Activity;", "onStop")
            | ("Landroid/app/Activity;", "onDestroy")
            | ("Landroid/app/Activity;", "setContentView") => {
                if name == "onCreate" {
                    self.hooks.log('I', "Activity", "framework: onCreate(Bundle) -> default");
                }
                Ok(Value::Void)
            }
            ("Landroid/util/Log;", "i" | "d" | "w" | "e" | "v") => {
                let level = name.chars().next().unwrap_or('i').to_ascii_uppercase();
                let tag = args.first().and_then(|v| v.as_str()).unwrap_or("alr");
                let msg = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
                self.hooks.log(level, tag, msg);
                Ok(Value::Int(0))
            }
            ("Ljava/lang/System;", "loadLibrary") => {
                let lib = args.first().and_then(|v| v.as_str()).unwrap_or("");
                self.hooks.log('I', "System", &format!("loadLibrary(\"{lib}\")"));
                self.hooks.load_library(lib)?;
                Ok(Value::Void)
            }
            ("Ljava/lang/String;", "length") => {
                let n = args.first().and_then(|v| v.as_str()).map(|s| s.len()).unwrap_or(0);
                Ok(Value::Int(n as i32))
            }
            ("Ljava/lang/String;", "toString") => Ok(args.first().cloned().unwrap_or(Value::Null)),
            ("Ljava/lang/StringBuilder;", "<init>") => {
                let init = args.get(1).and_then(|v| v.as_str()).unwrap_or("").to_string();
                Ok(Value::Obj(format!("sb:{init}")))
            }
            ("Ljava/lang/StringBuilder;", "append") => {
                let cur = args.first().and_then(|v| v.as_obj()).unwrap_or("sb:");
                let add = match args.get(1) {
                    Some(Value::Str(s)) => s.clone(),
                    Some(Value::Int(i)) => i.to_string(),
                    _ => String::new(),
                };
                Ok(Value::Obj(format!("{cur}{add}")))
            }
            ("Ljava/lang/StringBuilder;", "toString") => {
                let cur = args.first().and_then(|v| v.as_obj()).unwrap_or("sb:");
                Ok(Value::Str(cur.trim_start_matches("sb:").to_string()))
            }
            _ => {
                let full = format!("{class}.{name}{proto}");
                if !self.unresolved.contains(&full) {
                    self.unresolved.push(full);
                }
                Ok(Value::Void)
            }
        }
    }
}

/// Convert `com.example.app.MainActivity` to the DEX descriptor `Lcom/example/app/MainActivity;`.
pub fn class_descriptor(binary_name: &str) -> String {
    format!("L{};", binary_name.replace('.', "/"))
}

/// Convert `Lcom/example/app/MainActivity;` back to `com.example.app.MainActivity`.
pub fn binary_name(descriptor: &str) -> String {
    descriptor
        .trim_start_matches('L')
        .trim_end_matches(';')
        .replace('/', ".")
}
