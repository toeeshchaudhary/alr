use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub struct Bridge {
    child: Child,
    socket: PathBuf,
}

impl Bridge {
    pub fn start(binary: &Path, dir: &Path) -> Result<Self, String> {
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("cannot resolve dir {}: {e}", dir.display()))?;
        let socket = dir.join("alr-vulkan");

        // Remove any stale socket left by a previous instance.
        if let Ok(md) = fs::metadata(&socket) {
            if md.file_type().is_socket() {
                fs::remove_file(&socket)
                    .map_err(|e| format!("cannot remove stale socket {}: {e}", socket.display()))?;
            } else {
                return Err(format!("{} exists and is not a socket", socket.display()));
            }
        }

        let mut child = Command::new(binary)
            .arg(&socket)
            .stdin(Stdio::null())
            // The overlay belongs in the window process; this one only renders offscreen.
            .env_remove("MANGOHUD")
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", binary.display()))?;

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let _ = fs::remove_file(&socket);
                    return Err(format!(
                        "host exited before socket appeared: {status}"
                    ));
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_file(&socket);
                    return Err(format!("cannot poll host process: {e}"));
                }
            }

            if let Ok(md) = fs::metadata(&socket) {
                if md.file_type().is_socket() {
                    return Ok(Bridge { child, socket });
                }
            }

            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&socket);
                return Err(format!(
                    "timed out waiting for socket {}",
                    socket.display()
                ));
            }

            thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.socket);
    }
}
