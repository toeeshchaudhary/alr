//! Running the generated ELF under the static qemu-aarch64.

use std::fmt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::elf::build_elf;
use crate::state::{State, PAGE_SIZE, STATE_SER_LEN};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct RunError(pub String);

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for RunError {}

/// Locate the static qemu-aarch64 binary. Checks `TACHYON_QEMU`, then the
/// known cache location, then `PATH`.
pub fn find_qemu() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("TACHYON_QEMU") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let pb = PathBuf::from(home).join(".cache/alr/qemu/qemu-aarch64-static");
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            for name in ["qemu-aarch64-static", "qemu-aarch64"] {
                let pb = PathBuf::from(dir).join(name);
                if pb.is_file() {
                    return Some(pb);
                }
            }
        }
    }
    None
}

pub struct Runner {
    pub qemu: PathBuf,
    pub cpu: String,
    pub keep_temp: bool,
}

impl Runner {
    pub fn new() -> Result<Self, RunError> {
        let qemu = find_qemu()
            .ok_or_else(|| RunError("qemu-aarch64-static not found (set TACHYON_QEMU)".into()))?;
        Ok(Self {
            qemu,
            cpu: "cortex-a76".to_string(),
            keep_temp: false,
        })
    }

    pub fn with_qemu(qemu: impl Into<PathBuf>) -> Self {
        Self {
            qemu: qemu.into(),
            cpu: "cortex-a76".to_string(),
            keep_temp: false,
        }
    }

    fn temp_path(&self) -> PathBuf {
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        std::env::temp_dir().join(format!("tachyon-difftest-{}-{}.elf", pid, n))
    }

    /// Run `words` starting from `init`; return the final state or an error.
    pub fn run_words(&self, init: &State, words: &[u32]) -> Result<State, RunError> {
        let elf = build_elf(init, words);
        let path = self.temp_path();
        std::fs::write(&path, &elf)
            .map_err(|e| RunError(format!("write {}: {}", path.display(), e)))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| RunError(format!("chmod {}: {}", path.display(), e)))?;
        }

        let output = Command::new(&self.qemu)
            .arg("-cpu")
            .arg(&self.cpu)
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();

        if !self.keep_temp {
            let _ = std::fs::remove_file(&path);
        }

        let output = output.map_err(|e| RunError(format!("spawn {}: {}", self.qemu.display(), e)))?;
        if !output.status.success() {
            return Err(RunError(format!(
                "qemu exited with {:?}; stderr: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let out = &output.stdout;
        if out.len() != STATE_SER_LEN + PAGE_SIZE {
            return Err(RunError(format!(
                "qemu stdout length {} != {}; stderr: {}",
                out.len(),
                STATE_SER_LEN + PAGE_SIZE,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(State::deserialize_full(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::DEFAULT_SP;

    #[test]
    fn runs_qemu_and_captures_add() {
        let runner = match Runner::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping qemu test: {}", e);
                return;
            }
        };
        let mut init = State::default();
        init.x[1] = 41;
        init.x[2] = 1;
        init.sp = DEFAULT_SP;
        init.x[30] = 0x1234_5678_9abc_def0;
        init.mem_write_u64(0, 0xdead_beef_cafe_babe);
        // add x0, x1, x2
        let final_state = runner.run_words(&init, &[0x8B02_0020]).expect("run");
        assert_eq!(final_state.x[0], 42);
        assert_eq!(final_state.x[1], 41);
        assert_eq!(final_state.x[2], 1);
        assert_eq!(final_state.sp, DEFAULT_SP);
        assert_eq!(final_state.x[30], 0x1234_5678_9abc_def0);
        assert_eq!(final_state.mem_read_u64(0), 0xdead_beef_cafe_babe);
    }

    #[test]
    fn runs_qemu_and_captures_flags_and_memory() {
        let runner = match Runner::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping qemu test: {}", e);
                return;
            }
        };
        let mut init = State::default();
        init.x[1] = 0xffff_ffff_ffff_ffff;
        init.x[2] = 1;
        init.sp = DEFAULT_SP;
        init.nzcv = 0;
        // adds x0, x1, x2 (overflow, carry, zero => Z=1 C=1 V=0)
        let s = runner.run_words(&init, &[0xAB02_0020]).expect("run");
        assert_eq!(s.x[0], 0);
        assert!(s.flags_z());
        assert!(s.flags_c());
        assert!(!s.flags_n());
        assert!(!s.flags_v());

        // str x1, [x0] with x0 = SCRATCH_BASE + 16
        let mut init = State::default();
        init.x[0] = crate::state::SCRATCH_BASE + 16;
        init.x[1] = 0x0123_4567_89ab_cdef;
        init.sp = DEFAULT_SP;
        // str x1, [x0] (unsigned offset 0)
        let s = runner.run_words(&init, &[0xF900_0001]).expect("run");
        assert_eq!(s.mem_read_u64(16), 0x0123_4567_89ab_cdef);
    }

    #[test]
    fn vector_and_fp_regs_roundtrip() {
        let runner = match Runner::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping qemu test: {}", e);
                return;
            }
        };
        let mut init = State::default();
        init.sp = DEFAULT_SP;
        for i in 0..32 {
            init.v[i] = ((i as u128) << 96) | 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;
        }
        init.fpcr = 0;
        init.fpsr = 0;
        // no instructions
        let s = runner.run_words(&init, &[]).expect("run");
        assert_eq!(s.v, init.v);
        assert_eq!(s.fpcr, init.fpcr);
        assert_eq!(s.fpsr, init.fpsr);
    }
}
