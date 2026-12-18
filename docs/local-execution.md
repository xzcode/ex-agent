# M21–M22：真实工作区工具与 Linux 进程执行

`agent-executor-local` 实现文件、Shell、PTY 和 Git 工具，复用既有 `NativeTool → ToolRegistry → PreparedToolCall → WorkspacePolicy → Runtime journal` 执行链。工作区范围、工具元数据和用户批准并不能单独构成执行隔离；本模块把它们绑定到实际的文件描述符操作和 Linux 隔离后端。

## 注册与授权

宿主打开一个工作区，建立执行器，实际探测完整隔离能力，再把注册返回的边界交给 policy：

```rust,ignore
let workspace = Workspace::open("/projects/example")?;
let executor = LocalExecutor::new(workspace.clone(), vec![])?;
let probe = executor.probe().await?;
if !probe.available {
    return Err("required isolation is unavailable".into());
}
let registry = ToolRegistry::new();
let boundary = register_tools(&registry, workspace.clone(), executor)?;
let policy = WorkspacePolicy::new("local-environment", workspace.root())?
    .with_boundary(boundary);
```

`LocalBoundary` 保存本次注册的完整 `ToolDescriptor`、revision、对应 operation 和已编译 schema。它验证原始调用与准备参数一致，重新计算要求的能力，并与 `PreparedToolCall.requirements` 精确比较；额外路径、缺失能力、MCP 能力或替换的 descriptor 不能借用边界。工作区也必须与 `ExecutionContext` 一致。具体 action 仍绑定执行身份、参数、环境和活动工具快照，由既有 policy 决定批准。

| 工具 | effect | 实际行为 |
|---|---|---|
| `file_read` | ReadOnly | 有界读取 UTF-8 文件，返回实际 SHA-256 |
| `file_list` | ReadOnly | 列出指定目录，拒绝链接、特殊文件和跨挂载点访问 |
| `file_search` | ReadOnly | 搜索文字并返回相对路径、行号和行内容 |
| `file_diff` | ReadOnly | 比较现有文件与拟写入文本，不修改文件 |
| `file_write` | SideEffect | 创建文件，或按预期 SHA-256 替换现有文件 |
| `file_patch` | SideEffect | 对预期版本依次进行唯一匹配的文本替换 |
| `shell_run` | SideEffect | 在实际隔离进程内运行指定程序和参数 |
| `git_status` / `git_diff` | SideEffect | 在相同隔离进程内运行受限的 Git 参数集 |

进程和 Git 工具声明 `Process` 及整个工作区的 `WritePath`；即使 `git_status` 通常只读，启动进程仍按副作用请求精确批准。边界不会从工具名称、description 或模型文字推断授权。

## 文件访问与替换

`Workspace::open` 固定 canonical 根目录及其目录描述符。后续读取从该描述符调用 `openat2`，使用 `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS | RESOLVE_NO_XDEV`。不是先检查一个字符串，再让普通 `open` 重新解析它。根目录被替换时拒绝操作；文件必须是单链接的普通文件。目录项、路径穿越、链接和挂载点均在实际打开时检查。[openat2 官方接口文档](https://man7.org/linux/man-pages/man2/openat2.2.html)

文件工具接受相对路径，也接受仍在固定根目录内的绝对路径；拒绝 `..`、反斜线、NUL 和非 UTF-8 路径。读写 API 上限为 16 MiB，模型可调用的文本工具另有较小的 schema 上限。`file_search` 是区分大小写的字面匹配，跳过 `.git`、`target`、`node_modules`，不读取大于 1 MiB 的文件或非 UTF-8 内容；它不是正则搜索器。

```json
{"path":"src/example.rs","content":"new content\n","expected_sha256":"64位小写十六进制值"}
```

省略 `expected_sha256` 只允许新建。替换现有文件必须先读取当前 hash。写入过程使用工作区互斥锁和 advisory flock，在同一个已打开的父目录创建唯一临时文件，写入并 fsync，再次检查原内容，使用 `renameat2` 替换并 fsync 父目录。新建使用 `RENAME_NOREPLACE`，现有文件保留普通权限位，特殊权限位不复制。父目录必须已经存在。

`FileChange` 包含 `path`、`old_sha256`、`new_sha256`、`bytes_written` 和 `diff`。diff 是包含全部旧行、新行的一个 unified hunk，用于检查变更，不承诺生成最短差异。`file_patch` 接受 `replacements: [{old,new}]`，每一项的 old 必须在当时文本中恰好出现一次；它不接收任意 unified patch 格式。

hash 复核和 flock 保护本 API 的协作写入，并检测最终复核之前的外部修改。它不是对所有非协作宿主写入者的文件系统级 compare-and-swap：其他宿主程序若在最后复核与 rename 之间改写文件，仍可能发生竞争。应把工作区交给一个任务，避免同时让其他宿主程序任意重命名根目录或修改同一文件。隔离内的进程不能访问宿主的工作区父目录。

若 rename 已发生而最终目录同步失败，结果为 `LocalError::Unknown`；NativeTool 映射为 journal Unknown，不能自动重写。取消已经派发的写入也不会被当作“确定没写”。

## 进程隔离具体做了什么

稳定后端标识是 `linux-namespaces-chroot-seccomp-v1`。当前 syscall 表支持 Linux x86_64 与 aarch64；本仓库的实际验收环境是 x86_64。需要可用的 `openat2`、递归 `mount_setattr`、user/mount/network/IPC/PID namespaces、seccomp，以及可信的 `/usr/bin/unshare`。不支持的平台或宿主禁用相关能力时明确失败；没有直接运行宿主命令的降级路径。

1. 宿主先对整个工作区扫描，拒绝现有的符号链接、硬链接、socket、设备、FIFO 和跨挂载目录，最多 200,000 个目录项。搜索的排除目录不适用于这一步。
2. 使用 `unshare --user --map-root-user --mount --net --ipc --pid --fork --kill-child=KILL` 启动内置 Rust helper。每次建立独立 session，防止管道模式借 `/dev/tty` 使用宿主控制终端；IPC namespace 隔离 System V IPC 和 POSIX 消息队列。
3. helper 设置私有挂载传播，在新的 tmpfs 根目录内挂载允许的运行时目录和工作区。工作区挂到 `/workspace`；挂载后将其设备号和 inode 与仍持有的根目录描述符比较，验证挂载身份。
4. 运行时目录递归只读，`/tmp` 和 `/home/agent` 为私有目录，`/proc` 属于新的 PID namespace 且只读。完成 chroot 后关闭工作区源描述符和其余非标准输入输出描述符。
5. 清空 effective/permitted/inheritable/ambient capabilities 和 bounding set，设置 `no_new_privs`，安装 seccomp 过滤器，再启动用户程序。
6. helper 保留为 namespace PID 1。只有 `Command::spawn` 的 exec-error 握手确认目标程序实际 exec 成功，才发送 `R`；父端读取一个字节，不等待常驻服务关闭管道。明确的启动前失败发送 `F`；丢失或超时的确认保守视为 Unknown。

这些步骤的作用来自不同机制：namespace 划分可见范围，私有挂载和 chroot 限制文件树，能力移除和 `no_new_privs` 防止重新提权，seccomp 收紧剩余系统调用。Linux 文档明确指出 seccomp 本身不是完整 sandbox；本模块没有把一条 syscall 过滤器当作所有隔离保证。[seccomp 文档](https://www.kernel.org/doc/html/latest/userspace-api/seccomp_filter.html)、[unshare 文档](https://man7.org/linux/man-pages/man1/unshare.1.html)、[mount_setattr 文档](https://man7.org/linux/man-pages/man2/mount_setattr.2.html)

### 可见的文件和环境

默认运行时目录为存在的 `/usr`、`/bin`、`/lib`、`/lib64`，全部递归只读。只选择性加入 `/etc/ld.so.cache` 和 `/etc/alternatives`，以支持动态链接器与发行版编译器别名；`passwd` 和 `group` 是生成的最小内容。宿主 `/etc`、home、SSH 配置、云凭据、Agent 配置和会话数据库不自动加入。

宿主可以通过构造参数或 CLI `--runtime-root` 明确增加只读工具链目录。拒绝 `/`、完整 home、`/etc` 等过宽根目录，拒绝与工作区重叠，以及 `.ssh`、`.aws`、`.kube`、`.gnupg` 等敏感目录。显式目录必须由宿主确认只含允许公开的运行时资产；只读不代表内容保密。不要把带 token 的包缓存或整个用户配置目录当作工具链。

环境先 `env_clear`，再设置固定的 PATH、私有 HOME/TMPDIR、locale 和不读取系统/全局 Git 配置的开关。仅加入请求里明确列出的 `env`，拒绝 `LD_*`、`DYLD_*`、解释器启动注入和 `BASH_ENV` 等变量。不自动继承 Provider API key、代理、RUSTUP_HOME 或其他宿主环境。网络下载依赖不在本阶段执行范围；离线编译需要预先存在于可见目录中的编译器和依赖。

### 网络、IPC 与逃逸系统调用

网络 namespace 没有宿主网络接口；seccomp 进一步拒绝所有 `socket()`、`bind()` 和 `connect()`，包括 pathname Unix sockets。只允许 AF_UNIX 的已连接 STREAM/SEQPACKET `socketpair`，以支持运行时内部通信和 Rust exec 握手；拒绝可能通过 sendto 指向其他地址的 datagram pairs。

同时拒绝 mount/unmount、chroot/pivot_root、unshare/setns、ptrace、process_vm、pidfd_getfd、文件句柄打开、BPF/perf、io_uring、内核模块及相关逃逸入口；普通 clone/fork 可以工作，创建新 namespace 的 clone flags 被拒绝，clone3 返回 ENOSYS 使调用者采用可检查的传统接口。程序不能重设 session/process group、凭据、capabilities 或 parent-death signal。

### 取消与进程树清理

超时、取消、transport 终止或 `SandboxChild` 被丢弃时终止整个进程组。launcher 设置 parent-death SIGKILL，unshare 的 kill-child 链连到 namespace init。宿主被 SIGKILL、Rust Drop 无法运行时，仍由内核清理链终止后代。PID namespace 的 init 退出时，内核杀死其中剩余进程，因此 `sleep ... & exit` 不能留下继续写工作区的后台任务。[PR_SET_PDEATHSIG 文档](https://man7.org/linux/man-pages/man2/PR_SET_PDEATHSIG.2const.html)、[PID namespace 文档](https://man7.org/linux/man-pages/man7/pid_namespaces.7.html)

持久的 MCP stdio 使用同一个 `spawn_stdio` 和 `SandboxChild`。启动服务已经给予它工作区写能力，必须来自可信宿主配置与启动授权；MCP 某次 tool call 的批准不能倒推授权先前启动行为。

## Shell、PTY 和结果证据

```json
{
  "program": "/bin/sh",
  "args": ["-c", "cc example.c -o example && ./example"],
  "cwd": ".",
  "env": {},
  "stdin": null,
  "timeout_ms": 10000,
  "max_output_bytes": 65536,
  "pty": false
}
```

program 必须为隔离文件树内的绝对路径；args 直接传给进程，不由工具拼成 shell 字符串。上例明确选择了 `/bin/sh -c`，这段脚本内容也属于被批准的精确参数。默认 timeout 为 30 秒，上限 120 秒；默认输出上限为 1 MiB，最大 16 MiB。启动握手另有至多 5 秒的上限。

普通模式分开捕获 stdout/stderr，合计受一个字节预算约束；超出后继续排空但不继续占用保存结果的内存。PTY 模式使用真正的伪终端，`isatty(0/1)` 为真，stdout/stderr 合并返回。`stdin` 是一次性输入，当前没有交互式终端前端或窗口调整 API。

`ProcessResult` 的字段是 `executed`、`isolation_backend`、`exit_code`、`timed_out`、`cancelled`、`output_truncated`、`stdout`、`stderr`、`pty`。只有拿到 exec 确认后才返回 `executed: true`。NativeTool 将正常零退出记为 Succeeded，非零退出保留完整结果并记为 Failed；执行后超时、取消或失去可靠确认记为 Unknown，因为已经产生的工作区修改不能假定回滚。

Git status/diff 使用相同执行器，并设置禁用 hooks、fsmonitor、optional locks 的固定参数；diff 另外禁止 external diff 和 textconv。它们不执行 push、fetch、提交或模型给出的额外 Git 参数。

## 保护范围与限制

工作区启动前会检查整个文件树。已有构建产物也受同一规则限制，例如 Cargo 的 `target/debug` 可能包含硬链接，因此对包含该目录的仓库探测可能返回 `available=false`，即使宿主具备全部 namespace 能力。当前后端明确拒绝这类树，不会猜测所有硬链接都在工作区内部。应选择干净的专用源码目录；需要 Cargo 的任务可把构建与测试放在同一次隔离命令中，并将 `CARGO_TARGET_DIR` 设为沙箱内私有 `/tmp` 下的目录，避免硬链接产物留在下一次启动要扫描的工作区。该临时构建目录在命令结束后不保留。

本后端保护任务对宿主文件、网络、进程与常见执行逃逸入口的访问，不声称提供虚拟机级内核隔离。它信任宿主内核、运行时目录、helper/unshare 与宿主配置；不能防御可修改宿主或调试 Agent 进程的同 UID/特权攻击者。宿主在预检后主动把外部 hardlink、挂载或 IPC 注入工作区，也不属于受信配置模型。

设置了每进程 256 个文件描述符、2 GiB 地址空间、120 秒 CPU 和禁用 core dump；私有根 tmpfs 为 128 MiB。没有 cgroup 总内存、总进程数或工作区磁盘配额，不能把这些上限描述为完整的抗资源耗尽保证。Shell 本身拥有整个工作区的写权限，不受 `file_write` 的 hash 条件约束；因此进程批准范围明确包含工作区写入。

## 实际验证

`crates/agent-executor-local/tests/executor.rs` 不以 mock sandbox 替代执行：

- 新建/替换、预期 hash、权限保留、diff、搜索，路径穿越、symlink、hardlink 和目录替换拒绝。
- 并发替换目录与符号链接时，描述符读取只返回工作区原内容或失败。
- 实际 namespace/chroot/seccomp 中不可读取宿主随机 canary，不能写外部路径、只读运行时或 `/proc/sys`，不能开网络 socket、mount、setns、恢复 capabilities 或取消 death signal。
- 工作区出现真实 Unix socket inode 时拒绝启动；额外只读目录中的宿主 socket 虽然可见，仍不能创建 socket、连接或把已连接 pair 指向该地址。fixture 使用可绑定路径的真实宿主 socketpair，兼容外层已禁止 `socket(AF_UNIX)` 的测试环境。
- 真正的 PTY、输出截断、执行不存在程序失败，以及 timeout、cancel、后台后代清理和直接 SIGKILL 宿主进程。
- 注册工具路径中的精确授权、patch、diff、实际 Git status/diff，以及伪造 capabilities、arguments、descriptor 被拒绝。

另见 `agent-profiles` 的真实 C 编译失败→hash 保护修复→重编译通过与 Office 文件验收，以及 `agent-mcp` 的常驻 Python stdio 初始化、调用、超时、超限与关闭测试。所有这些测试都不调用真实模型 API。
