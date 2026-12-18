//! `alr-runtime`: the Phase 1 Android execution plane.
//!
//! - `vm`: DEX interpreter + framework stubs (Activity lifecycle, Log, System.loadLibrary)
//! - `native`: host dynamic loader bridge + minimal JNIEnv for NDK fixtures
//!
//! See `docs/phase1-report.md` for an honest statement of scope.

pub mod dexgen;
pub mod native;
pub mod vm;

pub use dexgen::{build_activity_launcher, build_framework_probe, build_propinit, build_propserv};

use alr_apk::dex::Dex;
use serde::Serialize;
use std::path::PathBuf;

/// Host sink for Android log output (the manager routes it to stdout and per-app logs).
pub trait Host {
    fn log(&mut self, level: char, tag: &str, msg: &str);
}

pub struct RunInput {
    pub package: String,
    /// Binary activity name, e.g. `com.example.hello.MainActivity`.
    pub activity: String,
    /// (file name, bytes) for each classes*.dex in the package.
    pub dex_files: Vec<(String, Vec<u8>)>,
    /// (file name such as `libhello.so`, bytes) for the selected ABI.
    pub native_libs: Vec<(String, Vec<u8>)>,
    pub cache_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunReport {
    pub package: String,
    pub activity: String,
    pub dex_version: Option<String>,
    pub classes_executed: Vec<String>,
    pub unresolved: Vec<String>,
    pub native: Vec<native::NativeLoadReport>,
    pub native_errors: Vec<String>,
    pub jni_implemented_calls: u64,
    pub jni_unimplemented_calls: u64,
    pub jni_found_classes: Vec<String>,
    pub steps: u64,
}

struct Hooks<'a> {
    host: &'a mut dyn Host,
    libs: Vec<(String, Vec<u8>)>,
    loaded: Vec<native::LoadedLibrary>,
    cache_dir: PathBuf,
    reports: Vec<native::NativeLoadReport>,
    errors: Vec<String>,
}

impl<'a> Hooks<'a> {
    fn find_lib(&self, name: &str) -> Option<(String, Vec<u8>)> {
        let base = name.strip_prefix("lib").unwrap_or(name);
        let candidates = [
            name.to_string(),
            format!("{base}.so"),
            format!("lib{base}.so"),
        ];
        self.libs.iter().find(|(n, _)| candidates.iter().any(|c| c == n)).cloned()
    }
}

impl<'a> vm::RuntimeHooks for Hooks<'a> {
    fn log(&mut self, level: char, tag: &str, msg: &str) {
        self.host.log(level, tag, msg);
    }

    fn load_library(&mut self, name: &str) -> Result<(), String> {
        if self.loaded.iter().any(|l| l.name == format!("{name}.so") || l.name == name) {
            return Ok(());
        }
        let (fname, bytes) = self.find_lib(name).ok_or_else(|| {
            format!("loadLibrary: no native library matching \"{name}\" was shipped for the selected ABI")
        })?;
        match native::load_library(&fname, &bytes, &self.cache_dir) {
            Ok(lib) => {
                self.host.log(
                    'I',
                    "Linker",
                    &format!(
                        "loaded {} (JNI_OnLoad -> {})",
                        lib.report.path,
                        lib.report
                            .jni_on_load_version
                            .map(|v| format!("0x{v:08x}"))
                            .unwrap_or_else(|| "absent".into())
                    ),
                );
                self.reports.push(lib.report.clone());
                self.loaded.push(lib);
                Ok(())
            }
            Err(e) => {
                self.host.log('E', "Linker", &e);
                self.errors.push(e.clone());
                Err(e)
            }
        }
    }

    fn call_native(
        &mut self,
        class: &str,
        name: &str,
        proto: &str,
        args: &[vm::Value],
    ) -> Result<vm::Value, String> {
        if self.loaded.is_empty() {
            return Err(format!(
                "native method {class}.{name} called but no library is loaded"
            ));
        }
        let libs: Vec<usize> = (0..self.loaded.len()).collect();
        let mut last_err = String::new();
        for i in libs {
            match native::call_native_method(&self.loaded[i], class, name, proto, args) {
                Ok(v) => return Ok(v),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }
}

/// Execute an installed package: create the activity, run `<init>` and `onCreate`.
pub fn run(input: RunInput, host: &mut dyn Host) -> Result<RunReport, String> {
    host.log(
        'I',
        "ActivityThread",
        &format!("Starting activity {}/{}", input.package, input.activity),
    );
    let mut dexes = Vec::new();
    let mut dex_version = None;
    for (name, bytes) in &input.dex_files {
        let dex = Dex::parse(bytes).map_err(|e| format!("runtime: {name}: {e}"))?;
        if dex_version.is_none() {
            dex_version = Some(dex.version.clone());
        }
        dexes.push(dex);
    }
    if dexes.is_empty() {
        return Err("runtime: package has no DEX code".into());
    }

    let mut hooks = Hooks {
        host,
        libs: input.native_libs,
        loaded: Vec::new(),
        cache_dir: input.cache_dir,
        reports: Vec::new(),
        errors: Vec::new(),
    };

    let desc = vm::class_descriptor(&input.activity);
    let (classes_executed, unresolved, steps) = {
        let mut vm = vm::Vm::new(&dexes, &mut hooks);
        vm.invoke(&desc, "<init>", "()V", &[vm::Value::Obj(desc.clone())])
            .map_err(|e| format!("runtime: activity <init>: {e}"))?;
        vm.invoke(
            &desc,
            "onCreate",
            "(Landroid/os/Bundle;)V",
            &[vm::Value::Obj(desc.clone()), vm::Value::Null],
        )
        .map_err(|e| format!("runtime: activity onCreate: {e}"))?;
        (vm.executed.clone(), vm.unresolved.clone(), vm.steps)
    };

    hooks.host.log(
        'I',
        "ActivityTaskManager",
        &format!("Displayed {}/{}", input.package, input.activity),
    );
    let (implemented, unimplemented, found) = native::jni_stats();
    Ok(RunReport {
        package: input.package,
        activity: input.activity,
        dex_version,
        classes_executed,
        unresolved,
        native: hooks.reports,
        native_errors: hooks.errors,
        jni_implemented_calls: implemented,
        jni_unimplemented_calls: unimplemented,
        jni_found_classes: found,
        steps,
    })
}
