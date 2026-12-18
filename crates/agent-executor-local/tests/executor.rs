#![cfg(target_os = "linux")]
use agent_core::CancellationToken;
use agent_executor_local::*;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
struct Fixture {
    base: PathBuf,
    workspace: Arc<Workspace>,
}
impl Fixture {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("agent-local-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join("work")).unwrap();
        let workspace = Workspace::open(base.join("work")).unwrap();
        Self { base, workspace }
    }
    fn executor(&self) -> Arc<LocalExecutor> {
        LocalExecutor::new(self.workspace.clone(), vec![]).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}
fn shell(command: &str) -> ProcessSpec {
    ProcessSpec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), command.into()],
        timeout_ms: 5000,
        ..Default::default()
    }
}
#[test]
fn atomic_writes_hash_preconditions_diff_search_and_permissions() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let fixture = Fixture::new();
    let ws = &fixture.workspace;
    let created = ws
        .write_atomic(
            "code.c",
            b"int add(int a,int b){return a-b;}\n",
            WriteCondition::CreateOnly,
        )
        .unwrap();
    assert!(created.diff.contains("+int add"));
    assert!(ws
        .write_atomic("code.c", b"overwrite", WriteCondition::CreateOnly)
        .is_err());
    std::fs::set_permissions(
        ws.root().join("code.c"),
        std::fs::Permissions::from_mode(0o750),
    )
    .unwrap();
    assert!(ws
        .write_atomic(
            "code.c",
            b"bad",
            WriteCondition::MatchSha256("0".repeat(64))
        )
        .is_err());
    let changed = ws
        .write_atomic(
            "code.c",
            b"int add(int a,int b){return a+b;}\n",
            WriteCondition::MatchSha256(created.new_sha256),
        )
        .unwrap();
    assert_eq!(ws.hash("code.c").unwrap(), changed.new_sha256);
    assert_eq!(
        std::fs::metadata(ws.root().join("code.c")).unwrap().mode() & 0o777,
        0o750
    );
    assert_eq!(ws.search(".", "a+b", 10).unwrap()[0].line, 1);
    assert_eq!(ws.list(".", 10).unwrap().len(), 1);
    assert!(ws.read_bytes("code.c", 2).is_err());
    assert!(ws
        .write_atomic("missing/file", b"no", WriteCondition::CreateOnly)
        .is_err());
}
#[test]
fn traversal_symlink_hardlink_special_files_and_root_replacement_are_denied() {
    let fixture = Fixture::new();
    let ws = &fixture.workspace;
    let secret = fixture.base.join("secret");
    std::fs::write(&secret, "outside").unwrap();
    for path in ["../secret", "child/../../secret", "a\\b"] {
        assert!(ws.read_text(path, 100).is_err());
        assert!(ws
            .write_atomic(path, b"bad", WriteCondition::CreateOnly)
            .is_err());
    }
    assert!(ws.read_text(secret.to_str().unwrap(), 100).is_err());
    std::os::unix::fs::symlink(&secret, ws.root().join("symlink")).unwrap();
    assert!(ws.read_text("symlink", 100).is_err());
    assert!(ws
        .write_atomic("symlink", b"bad", WriteCondition::CreateOnly)
        .is_err());
    std::fs::hard_link(&secret, ws.root().join("hardlink")).unwrap();
    assert!(ws.read_text("hardlink", 100).is_err());
    assert!(ws.check_process_tree().is_err());
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside");
    let pinned = ws.root().to_path_buf();
    std::fs::rename(&pinned, fixture.base.join("old")).unwrap();
    std::fs::create_dir(&pinned).unwrap();
    assert!(ws.read_text("anything", 100).is_err());
}
#[test]
fn descriptor_lookup_rejects_symlink_swap_races() {
    let fixture = Fixture::new();
    let ws = fixture.workspace.clone();
    std::fs::create_dir(ws.root().join("slot")).unwrap();
    std::fs::write(ws.root().join("slot/value"), "inside").unwrap();
    let outside = fixture.base.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("value"), "outside").unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let root = ws.root().to_path_buf();
    let other = outside.clone();
    let racer = std::thread::spawn(move || {
        while !signal.load(Ordering::Relaxed) {
            if std::fs::rename(root.join("slot"), root.join("hold")).is_ok() {
                let _ = std::os::unix::fs::symlink(&other, root.join("slot"));
                std::thread::yield_now();
                let _ = std::fs::remove_file(root.join("slot"));
                let _ = std::fs::rename(root.join("hold"), root.join("slot"));
            }
        }
    });
    for _ in 0..1000 {
        if let Ok(text) = ws.read_text("slot/value", 100) {
            assert_eq!(text, "inside");
        }
    }
    stop.store(true, Ordering::Relaxed);
    racer.join().unwrap();
    assert_eq!(
        std::fs::read_to_string(outside.join("value")).unwrap(),
        "outside"
    );
}
#[tokio::test]
async fn full_namespace_blocks_outside_files_network_mount_escape_and_ambient_environment() {
    let fixture = Fixture::new();
    let executor = fixture.executor();
    assert!(
        executor.probe().await.unwrap().available,
        "complete isolation is required for this test"
    );
    let outside = fixture.base.join("secret");
    std::fs::write(&outside, "keep").unwrap();
    let python = r#"import os,socket,ctypes
assert os.environ['HOME']=='/home/agent'
assert 'RUSTUP_HOME' not in os.environ
assert not os.path.exists('/etc/shadow')
assert not os.path.exists('/proc/1/root/etc/shadow')
assert not os.path.exists(OUTSIDE)
assert os.readlink('/proc/self/ns/ipc') != HOST_IPC
for path in [OUTSIDE,'/usr/agent-escape','/proc/sys/kernel/hostname']:
 try: open(path,'w').write('bad');raise AssertionError('write escaped')
 except OSError: pass
try: socket.socket(socket.AF_INET,socket.SOCK_STREAM);raise AssertionError('network escaped')
except OSError: pass
libc=ctypes.CDLL(None,use_errno=True)
assert libc.unshare(0x10000000)==-1
assert libc.mount(b'tmpfs',b'/tmp',b'tmpfs',0,None)==-1
assert libc.prctl(1,0,0,0,0)==-1
ctypes.set_errno(0);assert libc.setns(-1,0)==-1 and ctypes.get_errno()==1
ctypes.set_errno(0);assert libc.capset(None,None)==-1 and ctypes.get_errno()==1
status=open('/proc/self/status').read()
for line in status.splitlines():
 if line.startswith(('CapInh:','CapPrm:','CapEff:','CapBnd:','CapAmb:')):assert int(line.split()[1],16)==0
 if line.startswith('NoNewPrivs:'):assert line.split()[1]=='1'
open('/workspace/output.txt','w').write('inside')
print('sandbox-verified')
"#
    .replace("OUTSIDE", &format!("{:?}", outside.to_str().unwrap()))
    .replace("HOST_IPC", &format!("{:?}", std::fs::read_link("/proc/self/ns/ipc").unwrap().to_str().unwrap()));
    let result = executor
        .run(
            ProcessSpec {
                program: "/usr/bin/python3".into(),
                args: vec!["-c".into(), python],
                ..Default::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.exit_code, Some(0), "{}", result.stderr);
    assert!(result.executed);
    assert_eq!(result.isolation_backend, ISOLATION_BACKEND);
    assert!(result.stdout.contains("sandbox-verified"));
    assert_eq!(
        fixture.workspace.read_text("output.txt", 100).unwrap(),
        "inside"
    );
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "keep");
}
#[tokio::test]
async fn real_pty_and_output_limits_and_exec_failure() {
    let fixture = Fixture::new();
    let executor = fixture.executor();
    let result = executor
        .run(
            ProcessSpec {
                pty: true,
                ..shell("test -t 0 && test -t 1 && printf pty-ok")
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.exit_code, Some(0), "{}", result.stderr);
    assert!(result.stdout.contains("pty-ok"));
    assert!(result.pty);
    let result = executor
        .run(
            ProcessSpec {
                max_output_bytes: 32,
                ..shell("printf '%01000d' 1")
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(result.output_truncated);
    assert!(result.stdout.len() + result.stderr.len() <= 32);
    assert!(executor
        .run(
            ProcessSpec {
                program: "/definitely/missing".into(),
                ..Default::default()
            },
            &CancellationToken::new()
        )
        .await
        .is_err());
    let mut spec = shell("true");
    spec.env
        .insert("LD_PRELOAD".into(), "/workspace/evil.so".into());
    assert!(executor.spawn_stdio(spec).await.is_err());
    for root in ["/", "/etc", "/home", "/tmp"] {
        assert!(LocalExecutor::new(fixture.workspace.clone(), vec![PathBuf::from(root)]).is_err());
    }
}

#[tokio::test]
async fn host_unix_sockets_are_rejected_in_workspace_and_cannot_be_reached_in_runtime_roots() {
    use std::io::Read;
    let fixture = Fixture::new();
    let workspace_socket = fixture.workspace.root().join("host.sock");
    let listener = host_named_socket_pair(&workspace_socket);
    assert!(fixture.executor().spawn_stdio(shell("true")).await.is_err());
    drop(listener);
    std::fs::remove_file(workspace_socket).unwrap();

    let ipc = fixture.base.join("runtime-ipc");
    std::fs::create_dir(&ipc).unwrap();
    let socket_path = ipc.join("service.sock");
    let (mut listener, _peer) = host_named_socket_pair(&socket_path);
    let executor = LocalExecutor::new(fixture.workspace.clone(), vec![ipc]).unwrap();
    let python = r#"import os,socket
assert os.path.exists(SOCKET_PATH)
for family,kind in [(socket.AF_UNIX,socket.SOCK_STREAM),(socket.AF_UNIX,socket.SOCK_DGRAM),(socket.AF_INET,socket.SOCK_STREAM)]:
 try: socket.socket(family,kind);raise AssertionError('socket creation escaped')
 except PermissionError: pass
try: socket.socketpair(socket.AF_UNIX,socket.SOCK_DGRAM);raise AssertionError('datagram pair escaped')
except PermissionError: pass
for kind in [socket.SOCK_STREAM,socket.SOCK_SEQPACKET]:
 left,right=socket.socketpair(socket.AF_UNIX,kind)
 left.sendall(b'private');assert right.recv(7)==b'private'
 try: left.connect(SOCKET_PATH);raise AssertionError('pair reconnected to host')
 except PermissionError: pass
 try: left.bind('/workspace/attempt.sock');raise AssertionError('pair bound a pathname')
 except PermissionError: pass
 try:
  left.sendto(b'not-host',SOCKET_PATH)
  assert right.recv(8)==b'not-host'
 except OSError: pass
try: open('/dev/tty','r');raise AssertionError('inherited host terminal')
except OSError: pass
print('unix-ipc-blocked')
"#.replace("SOCKET_PATH", &format!("{:?}", socket_path.to_str().unwrap()));
    let result = executor
        .run(
            ProcessSpec {
                program: "/usr/bin/python3".into(),
                args: vec!["-c".into(), python],
                ..Default::default()
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.exit_code, Some(0), "{}", result.stderr);
    assert!(result.stdout.contains("unix-ipc-blocked"));
    assert_eq!(
        listener.read(&mut [0u8; 1]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn host_named_socket_pair(
    path: &Path,
) -> (
    std::os::unix::net::UnixStream,
    std::os::unix::net::UnixStream,
) {
    use std::{
        io::{Read, Write},
        os::{fd::AsRawFd, unix::ffi::OsStrExt},
    };
    // Some CI/host policies forbid socket(AF_UNIX) even outside this backend.
    // A real connected socketpair can still acquire a pathname; this is an
    // actual socket inode with live host endpoints, never a fabricated file.
    let (mut endpoint, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let bytes = path.as_os_str().as_bytes();
    assert!(bytes.len() < address.sun_path.len());
    for (target, byte) in address.sun_path.iter_mut().zip(bytes) {
        *target = *byte as libc::c_char;
    }
    assert_eq!(
        unsafe {
            libc::bind(
                endpoint.as_raw_fd(),
                (&address as *const libc::sockaddr_un).cast(),
                std::mem::size_of_val(&address) as libc::socklen_t,
            )
        },
        0
    );
    peer.write_all(b"host").unwrap();
    let mut proof = [0; 4];
    endpoint.read_exact(&mut proof).unwrap();
    assert_eq!(&proof, b"host");
    endpoint.set_nonblocking(true).unwrap();
    (endpoint, peer)
}

fn execution_context(workspace: &Workspace) -> agent_protocol::ExecutionContext {
    agent_protocol::ExecutionContext {
        ids: agent_protocol::ExecutionIds {
            session_id: "local-tests".into(),
            run_id: 1,
            ..Default::default()
        },
        environment_id: "local-test-environment".into(),
        workspace: Some(workspace.root().to_str().unwrap().into()),
    }
}

#[test]
fn boundary_recomputes_exact_requirements_and_rejects_forged_prepared_actions() {
    use agent_core::{ExecutionBoundary, PermissionPolicy, ToolExecutor};
    use agent_protocol::{AccessRequest, AuthorizationStatus, ToolCall};
    use serde_json::json;
    let fixture = Fixture::new();
    fixture
        .workspace
        .write_atomic("source.txt", b"source", WriteCondition::CreateOnly)
        .unwrap();
    fixture
        .workspace
        .write_atomic("other.txt", b"other", WriteCondition::CreateOnly)
        .unwrap();
    let registry = agent_tools::ToolRegistry::new();
    let boundary =
        register_tools(&registry, fixture.workspace.clone(), fixture.executor()).unwrap();
    let policy =
        agent_policy::WorkspacePolicy::new("local-test-environment", fixture.workspace.root())
            .unwrap()
            .with_boundary(boundary.clone());
    let context = execution_context(&fixture.workspace);
    let action = registry
        .prepare(
            &ToolCall {
                id: "read".into(),
                name: "file_read".into(),
                arguments: json!({"path":"source.txt"}).to_string(),
            },
            &registry.snapshot(None).unwrap(),
        )
        .unwrap();
    assert_eq!(
        policy.authorize(&action, &context).status,
        AuthorizationStatus::Allowed
    );
    for requirements in [
        vec![],
        vec![AccessRequest::ReadPath {
            path: "other.txt".into(),
        }],
        vec![AccessRequest::WritePath { path: ".".into() }],
        vec![AccessRequest::Mcp {
            server_id: "forged".into(),
            configuration_digest: "0".repeat(64),
            tool_name: "remote".into(),
        }],
    ] {
        let mut forged = action.clone();
        forged.requirements = requirements;
        assert!(boundary.check(&forged, &context).is_err());
        assert_eq!(
            policy.authorize(&forged, &context).status,
            AuthorizationStatus::Denied
        );
    }
    let mut forged = action.clone();
    forged.arguments = json!({"path":"other.txt"});
    assert!(boundary.check(&forged, &context).is_err());
    let mut forged = action;
    forged.descriptor.revision += 1;
    assert!(boundary.check(&forged, &context).is_err());
}

async fn execute_approved(
    registry: &agent_tools::ToolRegistry,
    policy: &agent_policy::WorkspacePolicy,
    context: &agent_protocol::ExecutionContext,
    name: &str,
    arguments: serde_json::Value,
) -> agent_protocol::ToolOutcome {
    use agent_core::{PermissionPolicy, ToolExecutor};
    let action = registry
        .prepare(
            &agent_protocol::ToolCall {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.into(),
                arguments: arguments.to_string(),
            },
            &registry.snapshot(None).unwrap(),
        )
        .unwrap();
    policy
        .approval_store()
        .grant(&action, context, u64::MAX)
        .unwrap();
    let authorization = policy.authorize(&action, context);
    assert_eq!(
        authorization.status,
        agent_protocol::AuthorizationStatus::Allowed,
        "{}",
        authorization.reason
    );
    ToolExecutor::execute(
        registry,
        &action,
        &agent_protocol::ToolExecutionContext {
            execution: context.clone(),
            authorization,
        },
        &CancellationToken::new(),
    )
    .await
}

#[tokio::test]
async fn registered_patch_diff_and_git_tools_use_the_real_backend() {
    use agent_protocol::ToolOutcomeStatus;
    use serde_json::json;
    let fixture = Fixture::new();
    let executor = fixture.executor();
    assert!(executor.probe().await.unwrap().available);
    let initialized = executor.run(shell("git init -q && printf 'before\\n' > tracked.txt && git add tracked.txt && git -c user.name=Fixture -c user.email=fixture@example.invalid -c commit.gpgsign=false commit -qm initial"), &CancellationToken::new()).await.unwrap();
    assert_eq!(initialized.exit_code, Some(0), "{}", initialized.stderr);
    let registry = agent_tools::ToolRegistry::new();
    let boundary = register_tools(&registry, fixture.workspace.clone(), executor).unwrap();
    let policy =
        agent_policy::WorkspacePolicy::new("local-test-environment", fixture.workspace.root())
            .unwrap()
            .with_boundary(boundary);
    let context = execution_context(&fixture.workspace);
    let read = execute_approved(
        &registry,
        &policy,
        &context,
        "file_read",
        json!({"path":"tracked.txt"}),
    )
    .await;
    assert_eq!(read.status, ToolOutcomeStatus::Succeeded);
    let patched = execute_approved(
        &registry,
        &policy,
        &context,
        "file_patch",
        json!({
            "path":"tracked.txt", "expected_sha256":read.result.output["sha256"],
            "replacements":[{"old":"before","new":"after"}]
        }),
    )
    .await;
    assert_eq!(
        patched.status,
        ToolOutcomeStatus::Succeeded,
        "{:?}",
        patched.result
    );
    let diff = execute_approved(
        &registry,
        &policy,
        &context,
        "file_diff",
        json!({"path":"tracked.txt","new_content":"next\n"}),
    )
    .await;
    assert_eq!(diff.status, ToolOutcomeStatus::Succeeded);
    assert!(diff.result.output["diff"]
        .as_str()
        .unwrap()
        .contains("+next"));
    assert_eq!(
        fixture.workspace.read_text("tracked.txt", 100).unwrap(),
        "after\n"
    );
    let status = execute_approved(&registry, &policy, &context, "git_status", json!({})).await;
    assert_eq!(
        status.status,
        ToolOutcomeStatus::Succeeded,
        "{:?}",
        status.result
    );
    assert_eq!(status.result.output["exit_code"], 0);
    assert!(status.result.output["stdout"]
        .as_str()
        .unwrap()
        .contains(" M tracked.txt"));
    let diff = execute_approved(&registry, &policy, &context, "git_diff", json!({})).await;
    assert_eq!(
        diff.status,
        ToolOutcomeStatus::Succeeded,
        "{:?}",
        diff.result
    );
    assert!(diff.result.output["stdout"]
        .as_str()
        .unwrap()
        .contains("-before"));
    assert!(diff.result.output["stdout"]
        .as_str()
        .unwrap()
        .contains("+after"));
    let created = fixture
        .workspace
        .write_atomic("repeat.txt", b"x x", WriteCondition::CreateOnly)
        .unwrap();
    let ambiguous = execute_approved(
        &registry,
        &policy,
        &context,
        "file_patch",
        json!({
            "path":"repeat.txt", "expected_sha256":created.new_sha256,
            "replacements":[{"old":"x","new":"y"}]
        }),
    )
    .await;
    assert_eq!(ambiguous.status, ToolOutcomeStatus::Failed);
    assert_eq!(
        fixture.workspace.read_text("repeat.txt", 100).unwrap(),
        "x x"
    );
}
#[tokio::test]
async fn timeout_cancel_and_background_descendants_cannot_keep_writing() {
    for cancel in [false, true] {
        let fixture = Fixture::new();
        let executor = fixture.executor();
        let cancellation = CancellationToken::new();
        if cancel {
            let signal = cancellation.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                signal.cancel();
            });
        }
        let result = executor
            .run(
                ProcessSpec {
                    timeout_ms: if cancel { 5000 } else { 50 },
                    ..shell("sleep 1; printf late > late.txt")
                },
                &cancellation,
            )
            .await
            .unwrap();
        assert!(result.timed_out || result.cancelled);
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert!(!fixture.workspace.root().join("late.txt").exists());
    }
    let fixture = Fixture::new();
    let executor = fixture.executor();
    let result = executor
        .run(
            shell("(sleep 0.3; printf late > detached.txt) & exit 0"),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.exit_code, Some(0));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!fixture.workspace.root().join("detached.txt").exists());
}
#[test]
fn parent_death_worker() {
    let Some(root) = std::env::var_os("EX_AGENT_PARENT_DEATH_ROOT") else {
        return;
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let workspace = Workspace::open(Path::new(&root)).unwrap();
        let executor = LocalExecutor::new(workspace, vec![]).unwrap();
        let _child = executor
            .spawn_stdio(shell(
                "printf started > started; sleep 1; printf escaped > escaped",
            ))
            .await
            .unwrap();
        std::future::pending::<()>().await;
    });
}
#[test]
fn killing_host_process_kills_namespace_and_its_descendants() {
    let fixture = Fixture::new();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "parent_death_worker", "--nocapture"])
        .env("EX_AGENT_PARENT_DEATH_ROOT", fixture.workspace.root())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while !fixture.workspace.root().join("started").exists() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "sandbox worker did not start"
        );
        assert!(child.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!fixture.workspace.root().join("escaped").exists());
}
