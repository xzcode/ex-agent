//! A successful namespace probe is not an enforcing native-tool executor.
use serde::Serialize;
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::OnceLock,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeStatus {
    Succeeded,
    Unavailable,
    Rejected,
    TimedOut,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IsolationAttempt {
    pub mechanism: String,
    pub status: ProbeStatus,
}
#[derive(Clone, Debug, Serialize)]
pub struct IsolationReport {
    attempts: Vec<IsolationAttempt>,
}
impl IsolationReport {
    /// Read-only fixture processes actually attempt OS namespace creation. No
    /// tool arguments, shell text or ambient PATH are used to choose executables.
    pub fn probe(timeout: Duration) -> Self {
        let mut attempts = Vec::new();
        if cfg!(target_os = "linux") {
            let true_path = if Path::new("/usr/bin/true").is_file() {
                "/usr/bin/true"
            } else {
                "/bin/true"
            };
            for (name, candidates, args) in [
                (
                    "bubblewrap",
                    ["/usr/bin/bwrap", "/bin/bwrap"],
                    vec![
                        "--unshare-all",
                        "--die-with-parent",
                        "--ro-bind",
                        "/",
                        "/",
                        "--proc",
                        "/proc",
                        "--dev",
                        "/dev",
                        "--",
                        true_path,
                    ],
                ),
                (
                    "unshare",
                    ["/usr/bin/unshare", "/bin/unshare"],
                    vec![
                        "--user",
                        "--map-root-user",
                        "--mount",
                        "--net",
                        "--fork",
                        true_path,
                    ],
                ),
            ] {
                let status = candidates
                    .iter()
                    .find(|path| Path::new(path).is_file())
                    .map_or(ProbeStatus::Unavailable, |path| {
                        probe_process(path, &args, timeout)
                    });
                attempts.push(IsolationAttempt {
                    mechanism: name.into(),
                    status,
                });
            }
        }
        Self { attempts }
    }
    pub fn attempts(&self) -> &[IsolationAttempt] {
        &self.attempts
    }
    /// M20 has no process executor that enforces a policy scope. In-process Rust
    /// callbacks inherit host authority, even when namespace probes succeed.
    pub fn enforcement_available(&self) -> bool {
        false
    }
    pub fn reason(&self) -> &'static str {
        "native callbacks have no enforcing isolation backend; restricted operations are denied"
    }
}
pub(crate) fn host_report() -> &'static IsolationReport {
    static REPORT: OnceLock<IsolationReport> = OnceLock::new();
    REPORT.get_or_init(|| IsolationReport::probe(Duration::from_secs(2)))
}
fn probe_process(path: &str, args: &[&str], timeout: Duration) -> ProbeStatus {
    let mut child = match Command::new(path)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return ProbeStatus::Unavailable
        }
        Err(_) => return ProbeStatus::Rejected,
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    ProbeStatus::Succeeded
                } else {
                    ProbeStatus::Rejected
                }
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return ProbeStatus::TimedOut;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return ProbeStatus::Rejected;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn successful_mechanism_probe_never_claims_enforcement() {
        let report = IsolationReport {
            attempts: vec![IsolationAttempt {
                mechanism: "fixture".into(),
                status: ProbeStatus::Succeeded,
            }],
        };
        assert!(!report.enforcement_available());
        assert!(!host_report().enforcement_available());
    }
    #[test]
    fn missing_probe_executable_is_unavailable() {
        assert_eq!(
            probe_process(
                "/ex-agent-definitely-missing-sandbox",
                &[],
                Duration::from_millis(1)
            ),
            ProbeStatus::Unavailable
        );
    }
}
