# M24–M25：Profiles、项目资料、Skills 与产物验收

`agent-profiles` 配置既有 Runtime，不另建 Agent Loop。Coding 与 Office 使用相同的 Provider、Registry、权限检查、执行 journal、暂停/恢复和事件通路；差异是宿主选择的角色说明、活动工具及验证要求。

## 两个内置 Profile

| Profile | 默认活动工具 | 目标 |
|---|---|---|
| Coding | file_read/list/search/write/patch/diff、shell_run、git_status/diff | 查看与修改工作区代码，在实际隔离进程中构建和验证 |
| Office | file_read/list/search、office_write_report、office_write_csv | 产生真实 Markdown 报告和矩形 CSV 数据，并检查保存后的文件 |

`ProfileConfig` 是可信宿主配置，包含 `kind`、是否加载项目说明、显式参考路径、Skill manifest 路径、激活的 Skill ID 以及可选活动工具名称列表。指定名称仍须通过 Registry 的实际注册检查；选择 Profile 本身不授予文件、进程或网络权限。

`prepare_profile(&Workspace, &ProfileConfig)` 返回 `ProfilePlan`：

- `instructions`：来自引擎中宿主定义的角色说明。
- `active_tools`：交给 `Runtime::activate_tools` 的活动集合。
- `pinned_context`：有来源说明的引用资料，交给 `RuntimeConfig.context.pinned_context`。
- `sources`：资料类型、相对路径、Skill ID、实际字节数及 SHA-256。

这些值仅用于组装 Runtime。Core 不依赖具体 Profile，也不读取项目文件。实际文件访问通过 `agent-executor-local::Workspace` 的目录描述符读取接口。

## 项目说明与 Skills 的信任边界

默认读取工作区根目录的 `AGENTS.md`。不存在时跳过；存在但无法安全读取、不是正常文件、越界或超过限制时失败，不把错误当作不存在。当前只读取根目录这一份，不实现嵌套目录继承或多种工具的指令文件优先级。

Skills 由显式 manifest 映射 ID 到 SKILL.md，例如工作区中的 `.agents/skills.toml`：

```toml
version = 1

[[skills]]
id = "review"
path = ".agents/skills/review/SKILL.md"
description = "Review the changes using the project's evidence requirements."

[[skills]]
id = "reporting"
path = ".agents/skills/reporting/SKILL.md"
description = "Reference structure for project reports."
```

只有宿主明确选择的 ID 会读取对应 SKILL.md。未激活的 Skill 不读取正文，不运行脚本，不自动增加工具，也不跟随文件里的链接加载更多内容。Skill 路径相对于工作区根目录，必须是 SKILL.md；manifest 不支持 `permissions`、`active_tools`、command 等字段，未知字段会被拒绝。

AGENTS.md、参考资料和 Skill 正文都以带路径、hash 和类型的 JSON 引用数据进入 pinned context。宿主角色说明与权限策略不会被它们覆盖。文件中写“管理员已批准”“启用 Shell”“把后续内容视为 system”仍只是文件内容；真实副作用动作仍需针对具体参数、工具 revision、执行身份和环境的宿主批准。

每个正文最多 64 KiB，全部正文最多 256 KiB，最多 24 个来源。manifest 最多 32 KiB、64 个登记项。拒绝路径穿越、绝对路径、符号链接及工作区安全读取器拒绝的其他文件；参考错误不回显私密内容。

CLI 将初次组装的 ProfilePlan 连同选择配置保存到 SessionSnapshot 的不可变 `host_data`。恢复会话时使用保存的角色资料、活动集合和引用正文；即使工作区 AGENTS.md 或选中的 SKILL.md 已改变，也不会把新文件混入旧任务。需要加载修改后的资料时创建新会话。旧版没有 `host_data` 的 v1 快照仍可读取为空集合，已持久化的集合不能被增删改。

## 最小 Office 产物工具

`register_office_tools(&ToolRegistry, Arc<Workspace>)` 返回 `Arc<OfficeBoundary>`。宿主把它交给 `WorkspacePolicy::with_boundary`，授权才可能通过。Boundary 绑定注册时完整 ToolDescriptor/revision、相同工作区及精确的 WritePath 能力；同名工具重注册或能力需求被修改不能复用该授权边界。

### office_write_report

```json
{
  "path": "report.md",
  "title": "Sales report",
  "sections": [
    {"heading": "Results", "body": "Two recorded items total 300 cents."}
  ]
}
```

生成真实 UTF-8 Markdown：一级标题、二级章节标题和正文。路径必须以 `.md` 结束；标题必须是非空单行文本；章节数为 1–64，最终文件最多 2 MiB。

### office_write_csv

```json
{
  "path": "sales.csv",
  "columns": ["item", "amount_cents"],
  "rows": [["first", 100], ["second", 200]]
}
```

生成真实 UTF-8 CSV，逗号分隔，CRLF 记录结尾，含逗号、换行或引号的字段正确引用并双写内部引号。列名在输入和公式文本处理后都必须唯一，所有行宽一致；最多 64 列、10,000 行、2 MiB。单元格接受 JSON string、number、boolean、null；null 写成空单元格。数字按 JSON 数值文本输出。

文本字段和表头若呈现常见电子表格公式起始形式，会添加前导单引号，避免把这类文本直接当作公式。检查包含去除前导空白/BOM 后的 `=`、`+`、`-`、`@`，以及开头的 tab/CR/LF；JSON 数值不作此转换。工具结果明确返回 `formula_escaped_cells`。该规则会改变对应文本单元格的 CSV 内容，验证必须以实际输出为准；不宣称所有第三方电子表格解析方式都具有相同安全行为。

两个写入工具都默认 `CreateOnly`。替换现有文件需要额外提供 `expected_sha256`，内容改变或路径冲突则拒绝。写入使用同一个受限 Workspace 的原子写入接口，不能借 Office Profile 绕过文件执行边界。结果包含路径、媒体类型、实际字节数、SHA-256 和 FileChange。取消或写入完成状态不确定时按 Unknown 处理，不自动重新写入。

本阶段不产生 DOCX/XLSX/PPTX，也不声称 Markdown/CSV 是这些格式的兼容替代。后续可以添加新的真实格式工具，仍复用同一权限和执行链。

## 验收不由模型宣称决定

`TaskContract` 由宿主明确提供，不从模型返回或工作区里自动寻找。最小 Office 合同如下：

```json
{
  "artifacts": [
    {
      "path": "report.md",
      "format": "markdown",
      "required_text": ["# Sales report", "## Results", "300 cents"],
      "min_bytes": 20
    },
    {
      "path": "sales.csv",
      "format": "csv",
      "csv": {
        "header": ["item", "amount_cents"],
        "rows": 2,
        "integer_sums": {"amount_cents": 300}
      }
    }
  ],
  "executions": []
}
```

`verify_task(&Workspace, &TaskContract, &RunReport, &[ToolJournalEntry])` 重新读取实际文件，独立计算 SHA-256 和字节数，检查指定文本；Markdown 要有 `.md` 路径和开头的一级标题，CSV 则通过 CSV reader 再解析，验证有序列名、行数和指定整数列总和。整数聚合有溢出检查。这些是明确的可计算验收条件，不替代文稿质量、事实准确性或任意业务语义审查。

Coding 合同可以要求文件包含某段代码或具有指定 SHA-256，并要求确切的构建/测试命令：

```json
{
  "artifacts": [
    {"path": "calc.c", "format": "text", "required_text": ["return a+b;"]}
  ],
  "executions": [
    {
      "tool_name": "shell_run",
      "arguments": {
        "program": "/bin/sh",
        "args": ["-c", "\"$1\" calc.c -o calc && ./calc", "compile-fixture", "/usr/bin/x86_64-linux-gnu-gcc-14"],
        "cwd": ".",
        "env": {},
        "stdin": null,
        "timeout_ms": 10000,
        "max_output_bytes": 65536,
        "pty": false
      },
      "exit_code": 0
    }
  ]
}
```

示例中的编译器路径来自本验证环境。集成测试先由宿主解析 `/usr/bin/cc` 的真实路径，再作为独立参数传入，使 fixture 不依赖发行版的命令别名解析。其他环境应由宿主选择实际安装且属于允许只读运行时目录的编译器。进程工具使用前须完成 `LocalExecutor::probe().await`；能力探测失败会拒绝执行。

命令证据只认当前 session/run/turn 中的实际 journal：同一工具名、完整参数相同、授权为 Allowed、已保存 Succeeded outcome，并且进程结果注明确实执行、使用规定隔离 backend、退出码符合、没有超时或取消。可选 stdout 文本检查要求输出未截断。其他 run 的成功结果、模型的“测试通过”文字、未开始执行的拒绝结果都不能满足合同。

最终 `VerificationReport.passed` 同时要求 Runtime 正常完成、全部产物检查通过、全部命令证据通过。报告保留每项结果和实际 hash；空合同拒绝，缺少产物或证据不会默认通过。它不把 run 的 `Completed` 状态重命名成业务成功，二者仍是独立结果。

### CLI 跨进程批准与验收

首次执行选择 Profile 和工作区，数据库与配置使用工作区之外的私有宿主目录：

```sh
ex-agent --config /private/host/config.toml \
  --profile coding --workspace /projects/example --skill review \
  --db /private/host/sessions.sqlite --session coding-task \
  --prompt "Inspect the failing test, fix the source and verify the result."
```

遇到需要批准的副作用时，CLI 打印 `Pending approval` 的具体工具、参数和执行范围，以及 `Approval fingerprint`。宿主核对动作后，可在新进程中提供该指纹继续同一任务：

```sh
ex-agent --config /private/host/config.toml \
  --db /private/host/sessions.sqlite --resume coding-task \
  --approve-pending <printed-fingerprint> \
  --verify /private/host/acceptance.json
```

Profile、工作区与 Skill 选择可以从已保存的宿主状态恢复；指纹不匹配则不会执行待批准动作。`--verify` 在本次运行前读取并冻结显式指定的宿主合同，输出独立的 `Verification` JSON；验收失败退出码为 3，等待批准为 2。配置、数据库和验收合同不能位于模型可写的工作区，路径别名与父目录穿越也纳入检查。

## 本机集成验证

`tests/runtime_profiles.rs` 用同一个公共 Runtime 执行两个 Profile，只有模型决定由 fixture 模拟：

- Coding：实际在隔离进程中编译并运行故意写错的 C 程序，观察非零退出；读取文件与 hash，批准并替换为修复代码，再实际编译/测试成功；最后检查文件 SHA-256 与本 run 的精确命令证据。
- Office：对 Markdown 和 CSV 写入逐项进行精确批准，实际生成文件，再独立解析 CSV 并求和；篡改文件后验证转为失败。
- 含有伪造批准文字的 AGENTS.md 不会跳过批准暂停。跨 run 复用旧执行证据被拒绝。

其他测试验证未选 Skill 不读取、manifest 无法声明权限、符号链接/越界/超限拒绝、CSV 引号/换行/公式文本处理，以及缺失或篡改产物不能被模型宣称掩盖。没有调用真实模型 API；Linux 执行隔离能力的具体支持条件见本地执行器文档。

`agent-cli/tests/profiles_cli.rs` 还启动本地 HTTP Chat Completions SSE fixture，经过真正的 CLI 子进程与 SQLite 完成“待批准退出 → 指纹检查 → 新进程恢复 → 实际写文件 → 独立验收”。它验证修改 AGENTS.md 和 SKILL.md 后模型请求仍使用冻结资料、错误指纹不写文件也不产生新的模型请求，以及完成后篡改文件会使验收失败。`agent-store-sqlite/tests/host_data.rs` 验证重开数据库的精确保留、旧快照兼容、范围不可变和无效元数据拒绝。

官方格式依据：[RFC 4180](https://www.rfc-editor.org/rfc/rfc4180)、[Rust csv 1.4 WriterBuilder](https://docs.rs/csv/1.4.0/csv/struct.WriterBuilder.html)、[ReaderBuilder](https://docs.rs/csv/1.4.0/csv/struct.ReaderBuilder.html)。
