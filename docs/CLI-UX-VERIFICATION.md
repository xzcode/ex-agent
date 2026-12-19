# CLI 交互体验改进：验证与交接

日期：2026-12-19（Asia/Shanghai）。本记录对应现有 EX Agent 命令行的展示与输入体验，以及随后将开发版本标为 `1.0.1-rc.1` 的交付修正。当前 [LIVE-ACCEPTANCE.json](LIVE-ACCEPTANCE.json) 为 pending、检查项为空；本记录不增加里程碑，也不替换历史 M30 真实模型或稳定发布证据。

## 实现范围

CLI 改动基于 `01241281590b7894b333abd86a624cc0b3434297` 实现，已提交为 `678838799ad40b3dd0117fb3380dbd08c11a8bf7`。候选版本和证据隔离在此基础上单独修正。

- 输入和输出均为 TTY、没有 `--prompt` 或 `--events` 时，显示会话概览、分组帮助、状态、用量和运行摘要。
- `/connections` 标记当前连接；mock 明确显示为离线模拟；不把未报告用量显示成已知零用量。
- `/pending`、工具、Profile 与历史数据改用缩进 JSON，仍序列化完整原对象，不省略审批参数、范围或指纹。
- 交互模式的未知 slash 命令及缺失参数就地提示，不请求模型。`/say TEXT` 显式提交字面正文，包括以斜杠开头的路径或文本。
- 当前 provider 为 mock 时保留全部既有演示命令；非 mock 连接不会将 `/chain` 等演示命令误送入实际模型。
- 管道、重定向、`--prompt` 和 `--events` 保持原输入语义、输出前缀及单行 JSON。退出码、审批身份、运行及恢复语义不变。

展示代码位于 `crates/agent-cli/src/presentation.rs`，CLI 负责选择展示模式。没有新增终端依赖或全屏 TUI；Core、Host、provider、权限、SDK、HTTP/Worker 协议和冻结课程未修改。

EX Pilot 的 GUI 使用 API，位于其独立仓库；此处的变更不会给它增加未实现的能力，也不要求图形端解析 CLI 文本。

## 本次验证

运行环境：Linux x86_64，Rust `1.100.1`、Cargo `1.100.1`。工具链经官方 HTTPS 安装，未关闭 TLS 验证。模型请求只使用确定性 mock 或绑定 `127.0.0.1` 的本地 HTTP 夹具；没有使用实际 provider 凭据或付费模型。

| 命令 | 实际结果 |
|---|---|
| `cargo fmt --all -- --check` | 通过 |
| `cargo test --locked -p agent-cli` | 20 项通过：2 项显示测试、10 项 CLI 测试、6 项持久化测试、2 项 Profile/审批测试 |
| `cargo clippy --locked -p agent-cli --all-targets -- -D warnings` | 通过 |
| `cargo build --locked -p agent-cli` | 通过 |
| `python3 scripts/check_cli_ux.py` | 两组实际 PTY/脚本验证通过，详见下表 |
| `git diff --check` | 通过 |

| 场景 | 验证内容 |
|---|---|
| 真实终端 | 启动概览、分组帮助、当前连接、状态和运行摘要实际通过 PTY 读取 |
| 本地输入处理 | `/sttaus`、错误参数、缺失批准指纹不产生模型请求；`/say` 可将 `/status` 作为实际正文保存到对话 |
| mock 保留 | `/chain` 实际执行两次纯工具并得到 600；截断场景保持退出码 2 |
| 机器输出 | TTY 中使用 `--events` 仍有连续事件序号与最终 JSON 报告；管道和 `--prompt` 继续按旧语义发送 slash 正文 |
| 非 mock 连接误输入 | 连接到本地 HTTP 夹具后，拼错命令及 `/chain` 均被本地处理；夹具观察到零请求 |
| 完整审批 | 从实际 PTY 解析完整待批 JSON，与 `/pending` 再次读取的对象一致；64 位 action fingerprint 保持一致 |
| 拒绝错误审批 | 错误指纹不写文件，也不产生第二次模型请求 |
| 实际执行闭环 | 正确指纹获批后，在独立临时工作区实际创建文件，读取并核对完整内容；第二次回环请求携带工具结果 |

上述为本地 CLI 展示与输入分支的针对验证。另在提交 `678838799ad40b3dd0117fb3380dbd08c11a8bf7` 的 [Actions run 50439105297](https://github.com/xzcode/ex-agent/actions/runs/50439105297) 中，Linux `verify` job 实际通过 229 项 Rust 测试、6 项发布脚本测试及 1 项 live 脚本失败路径测试。该提交的工作流尚未包含新 PTY 脚本，PTY 结果仍来自上表的本地执行。

同一流水线的 Linux x86_64 包 job 通过 73 项可移植测试；Linux ARM64 包 job 通过 96 项测试，其中包含执行隔离、Worker 与 API 检查。这些是不同 job 的覆盖范围，不能相加作为一个测试套件。两者完成原生构建与接口 smoke 后，均在打包时被 `live acceptance does not match the tested and current sources` 拒绝：CLI 已变化，但当时版本及验收入口仍沿用旧 1.0.0 的 passed 报告。该拒绝正确保护了发布门禁，不能记为包发布成功。

旧流水线的 macOS ARM64 包 job 另通过 73 项测试，Windows x64 包 job 通过 71 项测试；它们同样在打包时被旧证据指纹门禁拒绝。四个平台的拒绝均保留为 failure。随后新的候选流水线依照既有 superseded-build 流程取消了旧 Intel macOS 构建和旧 publish，旧 run 最终为 `cancelled`。这份旧结果没有被重写为成功，也不是下面新候选流水线的重试。

当前候选交付修正使用新的 `1.0.1-rc.1` 版本及独立 pending 记录，并把 PTY 验证接入 Linux `verify`。新候选提交的完整 CI 与实际发布结果单列于下节；上述旧提交的测试结果仍保留其独立范围。没有重跑真实 provider 验收。PTY 和实际文件执行的本轮证据为 Linux，不构成 macOS/Windows 原生终端验收。

### 候选交付修正的针对验证

以下检查在更新版本和当前验收入口后实际执行，范围与上面的原提交 CI 分开记录。

| 检查 | 实际结果 |
|---|---|
| `python3 scripts/test_release.py` | 7 项通过；新增回归使用真实临时 Git 历史和五种压缩包，验证历史 passed 不作为当前证据、current pending 允许 RC 并拒绝 stable、current stale passed 即使是 RC 也拒绝 |
| `python3 scripts/test_live_acceptance.py` | 1 项失败路径测试通过，未请求实际模型 |
| `cargo build --locked -p agent-cli` 与 `ex-agent --version` | 构建通过，程序报告 `1.0.1-rc.1` |
| `python3 scripts/check_cli_ux.py` | 候选版本的两组 PTY/回环夹具检查通过 |
| `cargo fmt --all -- --check`、`git diff --check` | 通过 |
| 锁文件与元数据 | 20 个工作区包均为 `1.0.1-rc.1`，仅更新自身版本；外部依赖零变化 |
| 门禁实现与历史文件 | `release_support.py` 全部函数和类的 AST 与原提交一致；打包门禁、live 脚本、原 M30 报告及发布说明未修改 |

发布回归的压缩包使用测试二进制夹具，只验证发布逻辑及证据隔离；实际原生打包与发布另由下面的候选提交流水线验证。

## 候选提交的完整 CI 与实际发布

候选提交为 [`d16f80fd32ba595335c14a413de7744fb71761bc`](https://github.com/xzcode/ex-agent/commit/d16f80fd32ba595335c14a413de7744fb71761bc)，tree 为 `fed27d101efb1fd7a3a4c55fba59211cb3a7161b`。对应 [Actions run 50439930426](https://github.com/xzcode/ex-agent/actions/runs/50439930426) 的首次执行中，`verify`、五个平台包及 `publish` 共 7 个 job 全部成功。

| Job | 实际测试与交付范围 | 结果 |
|---|---|---|
| [Linux verify](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155633492296) | 229 项 Rust；7 项发布 Python 回归；1 项 live 脚本失败路径检查；2 组 CLI PTY/回环夹具检查；架构、格式、Clippy 和运行示例 | 全部通过 |
| [Linux x86_64](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155634072040) | 73 项可移植 Rust 测试；三个原生程序构建、版本/接口 smoke、归档及上传 | 通过 |
| [Linux ARM64](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155634072145) | 96 项 Rust 测试，含隔离执行、Worker、API；三个原生程序构建、版本/接口 smoke、归档及上传 | 通过 |
| [macOS Apple Silicon](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155634072114) | 73 项可移植 Rust 测试；三个原生程序构建、版本/接口 smoke、归档及上传 | 通过 |
| [macOS Intel](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155634072132) | 73 项可移植 Rust 测试；三个原生程序构建、版本/接口 smoke、归档及上传 | 通过 |
| [Windows x64](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155634072056) | 71 项可移植 Rust 测试；三个原生程序构建、版本/接口 smoke、ZIP 归档及上传 | 通过 |
| [Publish](https://github.com/xzcode/ex-agent/actions/runs/50439930426/job/155636256504) | 核对五种归档的确切 commit/manifest/源码指纹，再下载全部 10 个 Release 附件核对 SHA-256，最后重读 tag | `published_verified_release`，`verified_assets=10` |

各 Rust job 均为 0 failed、0 ignored；表中的数量属于各自 job，不相加为一个套件。五个包的版本 smoke 均为 `EX Agent 1.0.1-rc.1 (API v1; Worker v1)`。新候选的 229 项结果来自本表的新 run，独立于旧提交的同数量结果。

[`v1.0.1-rc.1`](https://github.com/xzcode/ex-agent/releases/tag/v1.0.1-rc.1) 已于 **2026-12-19 12:00:50（Asia/Shanghai）** 实际发布，Release ID 为 `488758786`，`draft=false`、`prerelease=true`。tag 直接指向上述候选提交。5 个原生归档及其 5 个 `.sha256` 文件共 10 个附件均为 uploaded；归档摘要及大小与各包 job 的输出一致，校验和文件摘要也与发布脚本生成的实际文本格式一致。发布说明与该提交的 `docs/RELEASE-NOTES.md` 一致。

源码指纹为 `dc8db9f09d25c1515dc0579721d19cc1d5e1daa1b76fe836574fb86bbde8ef53`，已核对候选 Git commit、工作区源码及发布门禁。原 [`v1.0.0`](https://github.com/xzcode/ex-agent/releases/tag/v1.0.0)（Release ID `487773067`）仍为 latest stable，其原 10 个附件的 ID、大小及摘要均未变化。

当前 `docs/LIVE-ACCEPTANCE.json` 仍为 `pending`、检查项为空。上述成功只确认候选版的离线工程、原生打包与发布，不构成新的真实模型通过声明；稳定版仍受现有真实验收门禁约束。候选包内文档使用已发布 tag 的快照，本节是发布完成后的结果补录。

## 被验证源码标识

以下 SHA-256 标识提交 `678838799ad40b3dd0117fb3380dbd08c11a8bf7` 的 CLI 源码及终端验收脚本。候选交付修正保留这些文件内容。

| 文件 | SHA-256 |
|---|---|
| `crates/agent-cli/src/main.rs` | `338adf5336a21aa104690aae207f86a7099c044a7c4b65ec5a4d64ed94f6e596` |
| `crates/agent-cli/src/presentation.rs` | `858f30f01443b6e70404d183618f63daa19e3919abc13f54e83421eb8930014c` |
| `scripts/check_cli_ux.py` | `a061ba20c79fb538fee0c55805723bd00cf5570859282466d71b942d0d0be38d` |

## 后续交接

1. 当前已发布 `v1.0.1-rc.1` 候选版，原 v1.0.0 仍为稳定版。继续开发及后续发布仍需使用确切提交并通过全部现有门禁；历史 M30 passed 不能替代当前验收。
2. 人类展示依赖 stdin/stdout 都为终端。自动化采集应使用管道或 `--events`，不要解析人类排版。
3. `/say` 与本地 slash 校验只作用于人类交互模式；脚本输入有意保留原语义，避免改变调用方正文。
4. 逐行输入方式保持不变；此次没有增加历史编辑、命令补全或多行编辑器。
5. 英文与中文 README、当前发布说明和本记录随候选包提供。历史 M30 发布说明及真实验收报告原样保留；当前验收入口为 `docs/LIVE-ACCEPTANCE.json`，发布说明入口为 `docs/RELEASE-NOTES.md`。
