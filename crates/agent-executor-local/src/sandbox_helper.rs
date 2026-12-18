//! Standalone, single-threaded Linux namespace entrypoint. No caller-provided setup code.
use std::{
    ffi::{c_char, c_int, c_long, c_ulong, c_void, CString},
    fs, io,
    os::unix::{
        fs::MetadataExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
extern "C" {
    fn mount(
        source: *const c_char,
        target: *const c_char,
        kind: *const c_char,
        flags: c_ulong,
        data: *const c_void,
    ) -> c_int;
    fn chroot(path: *const c_char) -> c_int;
    fn chdir(path: *const c_char) -> c_int;
    fn fchdir(fd: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    fn prctl(option: c_int, ...) -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
    fn setrlimit(resource: c_int, limit: *const Rlimit) -> c_int;
}
#[repr(C)]
struct Rlimit {
    current: u64,
    maximum: u64,
}
#[repr(C)]
struct MountAttr {
    set: u64,
    clear: u64,
    propagation: u64,
    userns_fd: u64,
}
#[repr(C)]
struct Filter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}
#[repr(C)]
struct Program {
    len: u16,
    filters: *const Filter,
}
fn c(value: &str) -> io::Result<CString> {
    CString::new(value).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid argument"))
}
fn check(value: c_int) -> io::Result<()> {
    if value == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
fn mount_it(source: &str, target: &Path, kind: &str, flags: u64, data: &str) -> io::Result<()> {
    let source = c(source)?;
    let target = c(target
        .to_str()
        .ok_or_else(|| io::Error::other("invalid target"))?)?;
    let kind = c(kind)?;
    let data = c(data)?;
    check(unsafe {
        mount(
            source.as_ptr(),
            target.as_ptr(),
            kind.as_ptr(),
            flags as c_ulong,
            data.as_ptr().cast(),
        )
    })
    .map_err(|e| io::Error::other(format!("mount flags={flags}: {e}")))
}
fn bind(source: &str, target: &Path, readonly: bool) -> io::Result<()> {
    let directory = fs::metadata(source)?.is_dir();
    if directory {
        fs::create_dir_all(target)?;
    } else {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, [])?;
    }
    mount_it(
        source,
        target,
        "",
        if directory && !source.starts_with("/proc/self/fd/") {
            4096 | 16384
        } else {
            4096
        },
        "",
    )
    .map_err(|e| io::Error::other(format!("bind {source}: {e}")))?;
    if readonly {
        let path = c(target
            .to_str()
            .ok_or_else(|| io::Error::other("invalid path"))?)?;
        let attr = MountAttr {
            set: 1,
            clear: 0,
            propagation: 0,
            userns_fd: 0,
        };
        let result = unsafe {
            syscall(
                442,
                -100i32,
                path.as_ptr(),
                0x8000u32,
                &attr as *const MountAttr,
                std::mem::size_of::<MountAttr>(),
            )
        };
        if result < 0 {
            return Err(io::Error::other(format!(
                "mount_setattr: {}",
                io::Error::last_os_error()
            )));
        }
    }
    Ok(())
}
fn limit(resource: c_int, value: u64) -> io::Result<()> {
    check(unsafe {
        setrlimit(
            resource,
            &Rlimit {
                current: value,
                maximum: value,
            },
        )
    })
}
fn setup(root: &Path, cwd: &str, runtime_roots: &[String]) -> io::Result<()> {
    check(unsafe { prctl(1, 9, 0, 0, 0) })?;
    mount_it("", Path::new("/"), "", (1 << 18) | (1 << 14), "")?; // MS_PRIVATE|MS_REC
    mount_it("tmpfs", root, "tmpfs", 2 | 4, "size=134217728,mode=0755")?;
    for source in runtime_roots {
        if !source.starts_with('/') || source == "/" {
            return Err(io::Error::other("invalid runtime root"));
        }
        bind(source, &root.join(source.trim_start_matches('/')), true)?;
    }
    fs::create_dir_all(root.join("workspace"))?;
    check(unsafe { fchdir(3) })?;
    let pinned = fs::read_link("/proc/self/fd/3")?;
    let identity = fs::metadata("/proc/self/fd/3")?;
    mount_it(
        pinned.to_str().unwrap(),
        &root.join("workspace"),
        "",
        4096,
        "",
    )?;
    let mounted = fs::metadata(root.join("workspace"))?;
    if identity.dev() != mounted.dev() || identity.ino() != mounted.ino() {
        return Err(io::Error::other("workspace mount identity changed"));
    }
    fs::create_dir_all(root.join("tmp"))?;
    fs::create_dir_all(root.join("home/agent"))?;
    fs::create_dir_all(root.join("proc"))?;
    fs::create_dir_all(root.join("dev"))?;
    mount_it("proc", &root.join("proc"), "proc", 1 | 2 | 4 | 8, "")?;
    for dev in ["null", "zero", "random", "urandom", "full", "tty"] {
        let source = format!("/dev/{dev}");
        if Path::new(&source).exists() {
            bind(&source, &root.join("dev").join(dev), false)?;
        }
    }
    fs::create_dir_all(root.join("etc"))?;
    if Path::new("/etc/alternatives").is_dir() {
        bind("/etc/alternatives", &root.join("etc/alternatives"), true)?;
    }
    if Path::new("/etc/ld.so.cache").is_file() {
        bind("/etc/ld.so.cache", &root.join("etc/ld.so.cache"), true)?;
    }
    fs::write(
        root.join("etc/passwd"),
        "agent:x:0:0:Agent:/home/agent:/bin/sh\n",
    )?;
    fs::write(root.join("etc/group"), "agent:x:0:\n")?;
    let path = c(root
        .to_str()
        .ok_or_else(|| io::Error::other("invalid root"))?)?;
    check(unsafe { chroot(path.as_ptr()) })?;
    let directory = c(&format!("/workspace/{}", cwd.trim_start_matches('/')))?;
    check(unsafe { chdir(directory.as_ptr()) })?;
    unsafe {
        close(3);
    }
    // Namespace-root is still privileged until every capability is discarded.
    for capability in 0..=63 {
        unsafe {
            prctl(24, capability, 0, 0, 0);
        }
    } // PR_CAPBSET_DROP
    #[repr(C)]
    struct CapHeader {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    struct CapData {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let header = CapHeader {
        version: 0x20080522,
        pid: 0,
    };
    let data = [
        CapData {
            effective: 0,
            permitted: 0,
            inheritable: 0,
        },
        CapData {
            effective: 0,
            permitted: 0,
            inheritable: 0,
        },
    ];
    #[cfg(target_arch = "x86_64")]
    const CAPSET: c_long = 126;
    #[cfg(target_arch = "aarch64")]
    const CAPSET: c_long = 91;
    if unsafe { syscall(CAPSET, &header as *const CapHeader, data.as_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    check(unsafe { prctl(38, 1, 0, 0, 0) })?; // PR_SET_NO_NEW_PRIVS
    limit(4, 0)?; // no core dumps
    limit(7, 256)?; // open files
    limit(9, 2 * 1024 * 1024 * 1024)?; // address space
    limit(0, 120)?; // CPU seconds
                    // Do not leak any inherited host descriptors to commands. 0..2 are deliberate stdio, 4 is readiness.
    if unsafe { syscall(436, 5u32, u32::MAX, 0u32) } < 0 {
        for fd in 5..65536 {
            unsafe {
                close(fd);
            }
        }
    }
    install_seccomp()?;
    Ok(())
}
fn stmt(code: u16, k: u32) -> Filter {
    Filter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}
fn jump(k: u32, jt: u8, jf: u8) -> Filter {
    Filter {
        code: 0x15,
        jt,
        jf,
        k,
    }
}
fn install_seccomp() -> io::Result<()> {
    #[cfg(target_arch = "x86_64")]
    let (arch, socket, socketpair, clone, denied): (u32, u32, u32, u32, &[u32]) = (
        0xc000003e,
        41,
        53,
        56,
        &[
            101, 165, 166, 155, 161, 272, 308, 304, 303, 310, 311, 438, 321, 298, 323, 425, 426,
            427, 250, 248, 249, 175, 176, 313, 246, 320, 169, 167, 168, 103, 300, 112, 109, 105,
            106, 113, 114, 117, 119, 122, 123, 126, 42, 49,
        ],
    );
    #[cfg(target_arch = "aarch64")]
    let (arch, socket, socketpair, clone, denied): (u32, u32, u32, u32, &[u32]) = (
        0xc00000b7,
        198,
        199,
        220,
        &[
            117, 40, 39, 41, 51, 97, 268, 265, 264, 270, 271, 438, 280, 241, 282, 425, 426, 427,
            219, 217, 218, 105, 106, 273, 104, 294, 142, 224, 225, 116, 262, 157, 154, 146, 144,
            147, 143, 149, 151, 152, 153, 91, 200, 203,
        ],
    );
    let mut filter = vec![
        stmt(0x20, 4),
        jump(arch, 1, 0),
        stmt(0x06, 0x80000000),
        stmt(0x20, 0),
    ];
    // Reject x32 ABI syscall numbering before evaluating native numbers.
    filter.push(Filter {
        code: 0x45,
        jt: 0,
        jf: 1,
        k: 0x40000000,
    });
    filter.push(stmt(0x06, 0x80000000));
    for number in denied {
        filter.push(jump(*number, 0, 1));
        filter.push(stmt(0x06, 0x00050001));
    }
    // Force clone3 callers to use inspectable clone/fork APIs.
    filter.push(jump(435, 0, 1));
    filter.push(stmt(0x06, 0x00050026)); // ENOSYS
    filter.push(jump(clone, 0, 3));
    filter.push(stmt(0x20, 16));
    filter.push(Filter {
        code: 0x45,
        jt: 0,
        jf: 1,
        k: 0x7e020000,
    });
    filter.push(stmt(0x06, 0x00050001));
    filter.push(stmt(0x20, 0));
    // A network namespace does not hide pathname Unix sockets in visible mounts.
    // Forbid all socket() calls, including AF_UNIX. Anonymous connected stream
    // and sequenced-packet pairs remain usable by runtimes and Command's exec
    // handshake; datagram pairs could sendto another socket. bind/connect are
    // independently denied above, including on any inherited socket descriptor.
    filter.push(jump(socket, 0, 1));
    filter.push(stmt(0x06, 0x00050001));
    filter.push(jump(socketpair, 0, 8));
    filter.push(stmt(0x20, 16)); // domain
    filter.push(jump(1, 1, 0)); // AF_UNIX
    filter.push(stmt(0x06, 0x00050001));
    filter.push(stmt(0x20, 24)); // type
    filter.push(stmt(0x54, 0xf)); // strip SOCK_CLOEXEC and SOCK_NONBLOCK
    filter.push(jump(1, 2, 0)); // SOCK_STREAM
    filter.push(jump(5, 1, 0)); // SOCK_SEQPACKET
    filter.push(stmt(0x06, 0x00050001));
    filter.push(stmt(0x20, 0));
    #[cfg(target_arch = "x86_64")]
    const PRCTL: u32 = 157;
    #[cfg(target_arch = "aarch64")]
    const PRCTL: u32 = 167;
    filter.push(jump(PRCTL, 0, 3));
    filter.push(stmt(0x20, 16));
    filter.push(jump(1, 0, 1));
    filter.push(stmt(0x06, 0x00050001));
    filter.push(stmt(0x06, 0x7fff0000));
    let program = Program {
        len: filter
            .len()
            .try_into()
            .map_err(|_| io::Error::other("filter too large"))?,
        filters: filter.as_ptr(),
    };
    check(unsafe { prctl(22, 2, &program as *const Program, 0, 0) })
        .map_err(|e| io::Error::other(format!("seccomp: {e}")))
}
fn run() -> io::Result<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let separator = args
        .iter()
        .position(|a| a == "--")
        .ok_or_else(|| io::Error::other("missing command"))?;
    if separator < 2 || separator + 1 >= args.len() {
        return Err(io::Error::other("invalid invocation"));
    }
    let root = PathBuf::from(&args[0]);
    let cwd = &args[1];
    setup(&root, cwd, &args[2..separator]).map_err(report_before_exec_failure)?;
    let mut command = Command::new(&args[separator + 1]);
    command
        .args(&args[separator + 2..])
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    unsafe {
        command.pre_exec(|| {
            close(4);
            Ok(())
        });
    }
    // std::Command's exec-error pipe confirms the requested executable actually started.
    // This process remains namespace PID 1; its death kills all remaining descendants.
    let mut child = command.spawn().map_err(report_before_exec_failure)?;
    if unsafe { write(4, b"R".as_ptr().cast(), 1) } != 1 {
        return Err(io::Error::other("readiness channel closed"));
    }
    unsafe {
        close(4);
    }
    let status = child.wait()?;
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(9)))
}
fn report_before_exec_failure(error: io::Error) -> io::Error {
    // An explicit failure marker is sent only when the requested executable is
    // known not to have started. A missing acknowledgement stays outcome-unknown.
    unsafe {
        write(4, b"F".as_ptr().cast(), 1);
    }
    error
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("sandbox setup or exec failed: {error}");
            std::process::exit(125);
        }
    }
}
