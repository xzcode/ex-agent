use crate::{LocalError, Workspace};
use agent_core::CancellationToken;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
#[cfg(target_os = "linux")]
use std::{
    fs::File,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{fs::OpenOptionsExt, net::UnixStream as StdUnixStream},
    },
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
pub const ISOLATION_BACKEND: &str = "linux-namespaces-chroot-seccomp-v1";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProcessSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub stdin: Option<String>,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub pty: bool,
}
impl Default for ProcessSpec {
    fn default() -> Self {
        Self {
            program: String::new(),
            args: Vec::new(),
            cwd: ".".into(),
            env: BTreeMap::new(),
            stdin: None,
            timeout_ms: 30000,
            max_output_bytes: 1048576,
            pty: false,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ProcessResult {
    pub executed: bool,
    pub isolation_backend: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub output_truncated: bool,
    pub stdout: String,
    pub stderr: String,
    pub pty: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct SandboxProbe {
    pub backend: String,
    pub available: bool,
    pub detail: String,
}
struct PrivateDirectory(PathBuf);
impl PrivateDirectory {
    #[cfg(target_os = "linux")]
    fn new(label: &str) -> Result<Self, LocalError> {
        use std::os::unix::fs::DirBuilderExt;
        let path = std::env::temp_dir().join(format!("ex-agent-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(LocalError::from_io)?;
        Ok(Self(path))
    }
}
impl Drop for PrivateDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub struct LocalExecutor {
    workspace: Arc<Workspace>,
    roots: Vec<PathBuf>,
    available: AtomicBool,
    #[cfg(target_os = "linux")]
    helper: PathBuf,
    #[cfg(target_os = "linux")]
    _helper_directory: PrivateDirectory,
}
pub struct SandboxChild {
    pub child: tokio::process::Child,
    #[cfg(target_os = "linux")]
    group: i32,
    _directory: PrivateDirectory,
    #[cfg(target_os = "linux")]
    terminal: Option<tokio::fs::File>,
}
impl SandboxChild {
    pub fn kill_group(&mut self) {
        // Tokio clears the child identity after wait/try_wait has reaped it. Never
        // signal a recycled group ID after the namespace supervisor has exited.
        if self.child.id().is_none() {
            return;
        }
        #[cfg(target_os = "linux")]
        unsafe {
            libc::kill(-self.group, libc::SIGKILL);
        }
        let _ = self.child.start_kill();
    }
    pub async fn terminate(&mut self) {
        self.kill_group();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
    }
}
impl Drop for SandboxChild {
    fn drop(&mut self) {
        self.kill_group();
    }
}
impl LocalExecutor {
    pub fn new(
        workspace: Arc<Workspace>,
        extra_readonly_roots: Vec<PathBuf>,
    ) -> Result<Arc<Self>, LocalError> {
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (workspace, extra_readonly_roots);
            Err(LocalError::Unavailable(
                "process isolation requires Linux namespaces and seccomp".into(),
            ))
        }
        #[cfg(target_os = "linux")]
        {
            if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
                return Err(LocalError::Unavailable(
                    "the Linux syscall filter supports x86_64 and aarch64 only".into(),
                ));
            }
            workspace.check_root()?;
            let mut roots: Vec<PathBuf> = ["/usr", "/bin", "/lib", "/lib64"]
                .into_iter()
                .filter(|p| Path::new(p).is_dir())
                .map(PathBuf::from)
                .collect();
            for root in extra_readonly_roots {
                let root = root.canonicalize().map_err(LocalError::from_io)?;
                let home = std::env::var_os("HOME").map(PathBuf::from);
                if !root.is_dir()
                    || [
                        "/",
                        "/home",
                        "/root",
                        "/etc",
                        "/var",
                        "/tmp",
                        "/run",
                        "/proc",
                        "/sys",
                        "/dev",
                        "/workspace",
                    ]
                    .contains(&root.to_str().unwrap_or(""))
                    || home.as_ref() == Some(&root)
                    || root.starts_with(workspace.root())
                    || workspace.root().starts_with(&root)
                    || root.components().any(|part| {
                        matches!(
                            part.as_os_str().to_str(),
                            Some(".ssh" | ".aws" | ".kube" | ".gnupg")
                        )
                    })
                {
                    return Err(LocalError::Denied(
                        "runtime read root is too broad, sensitive, or overlaps workspace".into(),
                    ));
                }
                if !roots.contains(&root) {
                    roots.push(root);
                }
            }
            if !Path::new("/usr/bin/unshare").is_file() {
                return Err(LocalError::Unavailable(
                    "trusted /usr/bin/unshare is unavailable".into(),
                ));
            }
            let directory = PrivateDirectory::new("helper")?;
            let helper = directory.0.join("sandbox-helper");
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o700)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&helper)
                .map_err(LocalError::from_io)?;
            std::io::Write::write_all(
                &mut file,
                include_bytes!(concat!(env!("OUT_DIR"), "/ex-agent-sandbox-helper")),
            )
            .map_err(LocalError::from_io)?;
            file.sync_all().map_err(LocalError::from_io)?;
            Ok(Arc::new(Self {
                workspace,
                roots,
                available: AtomicBool::new(false),
                helper,
                _helper_directory: directory,
            }))
        }
    }
    pub fn workspace(&self) -> &Arc<Workspace> {
        &self.workspace
    }
    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }
    pub async fn probe(&self) -> Result<SandboxProbe, LocalError> {
        let spec = ProcessSpec {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "test ! -e /etc/shadow && test ! -e /home/agent/.ssh && test -d /workspace".into(),
            ],
            timeout_ms: 5000,
            max_output_bytes: 4096,
            ..Default::default()
        };
        let available = matches!(self.run(spec,&CancellationToken::new()).await,Ok(result) if result.exit_code==Some(0)&&!result.timed_out);
        self.available.store(available, Ordering::Release);
        Ok(SandboxProbe{backend:ISOLATION_BACKEND.into(),available,detail:if available{"private mount/user/network/PID namespaces, chroot, capability drop and seccomp executed successfully"}else{"complete isolation setup failed; host execution fallback is disabled"}.into()})
    }
    pub async fn spawn_stdio(&self, spec: ProcessSpec) -> Result<SandboxChild, LocalError> {
        validate_spec(&spec)?;
        self.workspace.check_root()?;
        self.workspace.check_process_tree()?;
        #[cfg(not(target_os = "linux"))]
        {
            Err(LocalError::Unavailable(
                "Linux isolation backend unavailable".into(),
            ))
        }
        #[cfg(target_os = "linux")]
        {
            let cwd = self.workspace.relative(&spec.cwd)?;
            // Opening/listing proves cwd is a real confined directory before starting any process.
            self.workspace.list(&cwd, 100_000)?;
            let directory = PrivateDirectory::new("run")?;
            let root = directory.0.join("root");
            std::fs::create_dir(&root).map_err(LocalError::from_io)?;
            let (parent_status, child_status) =
                StdUnixStream::pair().map_err(LocalError::from_io)?;
            parent_status
                .set_nonblocking(true)
                .map_err(LocalError::from_io)?;
            let root_source = duplicate(self.workspace.root_fd())?;
            let status_source = duplicate(child_status.as_raw_fd())?;
            let parent_pid = std::process::id() as i32;
            let mut command = tokio::process::Command::new("/usr/bin/unshare");
            command
                .args([
                    "--user",
                    "--map-root-user",
                    "--mount",
                    "--net",
                    "--ipc",
                    "--pid",
                    "--fork",
                    "--kill-child=KILL",
                ])
                .arg(&self.helper)
                .arg(&root)
                .arg(&cwd)
                .args(&self.roots)
                .arg("--")
                .arg(&spec.program)
                .args(&spec.args)
                .env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("HOME", "/home/agent")
                .env("TMPDIR", "/tmp")
                .env("LANG", "C.UTF-8")
                .env("LC_ALL", "C.UTF-8")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .envs(&spec.env)
                .kill_on_drop(true);
            let (terminal, slave) = if spec.pty {
                let (master, slave) = open_terminal()?;
                (Some(master), Some(slave))
            } else {
                (None, None)
            };
            if let Some(slave) = &slave {
                command
                    .stdin(slave.try_clone().map_err(LocalError::from_io)?)
                    .stdout(slave.try_clone().map_err(LocalError::from_io)?)
                    .stderr(slave.try_clone().map_err(LocalError::from_io)?);
            } else {
                command
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
            }
            let root_fd = root_source.as_raw_fd();
            let status_fd = status_source.as_raw_fd();
            let is_pty = spec.pty;
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::getppid() != parent_pid {
                        return Err(std::io::Error::other("launcher parent disappeared"));
                    }
                    // A piped command must not inherit the host's controlling
                    // terminal through /dev/tty. Every launcher gets a session.
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if is_pty && libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::dup2(root_fd, 3) < 0 || libc::dup2(status_fd, 4) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let child = command
                .spawn()
                .map_err(|_| LocalError::Unavailable("isolated launcher could not start".into()))?;
            drop(root_source);
            drop(status_source);
            drop(child_status);
            drop(slave);
            let group = child
                .id()
                .ok_or_else(|| LocalError::Unavailable("launcher has no process identity".into()))?
                as i32;
            let mut child = SandboxChild {
                child,
                group,
                _directory: directory,
                terminal: terminal.map(tokio::fs::File::from_std),
            };
            let mut status =
                tokio::net::UnixStream::from_std(parent_status).map_err(LocalError::from_io)?;
            let mut ready = [0u8; 1];
            let handshake = tokio::time::timeout(
                Duration::from_millis(spec.timeout_ms.min(5000)),
                status.read_exact(&mut ready),
            )
            .await;
            if !matches!(handshake, Ok(Ok(_))) || ready != *b"R" {
                child.terminate().await;
                if matches!(handshake, Ok(Ok(_))) && ready == *b"F" {
                    return Err(LocalError::Unavailable(
                        "sandbox setup or command exec failed; host fallback is disabled".into(),
                    ));
                }
                return Err(LocalError::Unknown(
                    "launcher stopped before exec acknowledgement; workspace effects require review and host fallback is disabled".into(),
                ));
            }
            self.available.store(true, Ordering::Release);
            Ok(child)
        }
    }
    pub async fn run(
        &self,
        spec: ProcessSpec,
        cancellation: &CancellationToken,
    ) -> Result<ProcessResult, LocalError> {
        if cancellation.is_cancelled() {
            return Err(LocalError::Denied("process cancelled before launch".into()));
        }
        let mut process = self.spawn_stdio(spec.clone()).await?;
        let remaining = Arc::new(AtomicUsize::new(spec.max_output_bytes));
        let truncated = Arc::new(AtomicBool::new(false));
        #[cfg(target_os = "linux")]
        let (stdout_task, stderr_task) = if let Some(terminal) = process.terminal.take() {
            if let Some(input) = spec.stdin.clone() {
                let mut writer = terminal.try_clone().await.map_err(LocalError::from_io)?;
                tokio::spawn(async move {
                    let _ = writer.write_all(input.as_bytes()).await;
                });
            }
            (
                tokio::spawn(capture(terminal, remaining.clone(), truncated.clone())),
                None,
            )
        } else {
            let mut stdin = process.child.stdin.take();
            let input = spec.stdin.clone();
            tokio::spawn(async move {
                if let (Some(mut stdin), Some(input)) = (stdin.take(), input) {
                    let _ = stdin.write_all(input.as_bytes()).await;
                }
            });
            let stdout = process
                .child
                .stdout
                .take()
                .ok_or_else(|| LocalError::Io("stdout pipe unavailable".into()))?;
            let stderr = process
                .child
                .stderr
                .take()
                .ok_or_else(|| LocalError::Io("stderr pipe unavailable".into()))?;
            (
                tokio::spawn(capture(stdout, remaining.clone(), truncated.clone())),
                Some(tokio::spawn(capture(
                    stderr,
                    remaining.clone(),
                    truncated.clone(),
                ))),
            )
        };
        #[cfg(not(target_os = "linux"))]
        let (stdout_task, stderr_task) = (
            tokio::spawn(async { Vec::<u8>::new() }),
            None::<tokio::task::JoinHandle<Vec<u8>>>,
        );
        let mut timed_out = false;
        let mut cancelled = false;
        let status = tokio::select! {biased;
            _=cancellation.cancelled()=>{cancelled=true;None},
            _=tokio::time::sleep(Duration::from_millis(spec.timeout_ms))=>{timed_out=true;None},
            status=process.child.wait()=>Some(status.map_err(LocalError::from_io)?),
        };
        if status.is_none() {
            process.terminate().await;
        }
        let stdout = finish_capture(stdout_task).await;
        let stderr = if let Some(task) = stderr_task {
            finish_capture(task).await
        } else {
            Vec::new()
        };
        Ok(ProcessResult {
            executed: true,
            isolation_backend: ISOLATION_BACKEND.into(),
            exit_code: status.and_then(|s| s.code()),
            timed_out,
            cancelled,
            output_truncated: truncated.load(Ordering::Relaxed),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            pty: spec.pty,
        })
    }
}
pub(crate) fn validate_spec(spec: &ProcessSpec) -> Result<(), LocalError> {
    if spec.program.is_empty()
        || !spec.program.starts_with('/')
        || spec.program.contains('\0')
        || spec.args.len() > 256
        || spec
            .args
            .iter()
            .any(|s| s.contains('\0') || s.len() > 1_048_576)
        || spec.timeout_ms == 0
        || spec.timeout_ms > 120_000
        || spec.max_output_bytes == 0
        || spec.max_output_bytes > 16 * 1024 * 1024
        || spec.stdin.as_ref().is_some_and(|s| s.len() > 1_048_576)
    {
        return Err(LocalError::Invalid(
            "invalid process command or resource limit".into(),
        ));
    }
    for (key, value) in &spec.env {
        if key.is_empty()
            || key.len() > 128
            || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || value.contains('\0')
            || value.len() > 1_048_576
            || [
                "LD_", "DYLD_", "PYTHON", "PERL", "RUBY", "GCONV_", "MALLOC_",
            ]
            .iter()
            .any(|prefix| key.starts_with(prefix))
            || [
                "BASH_ENV",
                "ENV",
                "NODE_OPTIONS",
                "GLIBC_TUNABLES",
                "LOCPATH",
                "TZDIR",
                "IFS",
            ]
            .contains(&key.as_str())
        {
            return Err(LocalError::Denied(
                "unsafe process environment variable".into(),
            ));
        }
    }
    Ok(())
}
async fn capture<R: AsyncRead + Unpin>(
    mut reader: R,
    remaining: Arc<AtomicUsize>,
    truncated: Arc<AtomicBool>,
) -> Vec<u8> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let mut budget = remaining.load(Ordering::Relaxed);
                let accepted = loop {
                    let accepted = budget.min(count);
                    match remaining.compare_exchange_weak(
                        budget,
                        budget - accepted,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => break accepted,
                        Err(actual) => budget = actual,
                    }
                };
                output.extend_from_slice(&buffer[..accepted]);
                if accepted < count {
                    truncated.store(true, Ordering::Relaxed);
                }
            }
        }
    }
    output
}
async fn finish_capture(mut task: tokio::task::JoinHandle<Vec<u8>>) -> Vec<u8> {
    match tokio::time::timeout(Duration::from_secs(2), &mut task).await {
        Ok(Ok(output)) => output,
        _ => {
            task.abort();
            Vec::new()
        }
    }
}
#[cfg(target_os = "linux")]
fn duplicate(fd: i32) -> Result<File, LocalError> {
    let duplicate = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 100) };
    if duplicate < 0 {
        return Err(LocalError::from_io(std::io::Error::last_os_error()));
    }
    Ok(unsafe { File::from_raw_fd(duplicate) })
}
#[cfg(target_os = "linux")]
fn open_terminal() -> Result<(File, File), LocalError> {
    let fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(LocalError::from_io(std::io::Error::last_os_error()));
    }
    let master = unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::grantpt(fd) } < 0 || unsafe { libc::unlockpt(fd) } < 0 {
        return Err(LocalError::from_io(std::io::Error::last_os_error()));
    }
    let mut path = [0 as libc::c_char; 256];
    if unsafe { libc::ptsname_r(fd, path.as_mut_ptr(), path.len()) } != 0 {
        return Err(LocalError::Io("PTY slave unavailable".into()));
    }
    let path = unsafe { std::ffi::CStr::from_ptr(path.as_ptr()) };
    let slave = unsafe {
        libc::open(
            path.as_ptr(),
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
        )
    };
    if slave < 0 {
        return Err(LocalError::from_io(std::io::Error::last_os_error()));
    }
    Ok((master, unsafe { File::from_raw_fd(slave) }))
}
