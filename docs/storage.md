# M16：SQLite 会话与执行日志

`agent-store-sqlite` 实现 Core 的 `SessionStore` 端口；Core 不依赖 SQLite 或具体文件路径。存储采用 `rusqlite 0.44` 的 bundled SQLite 和版本化 schema，保存会话 checkpoint、原始 provider replay、运行统计、调用去重记录、Runtime 事件及工具执行日志。

适配器只保存与读取执行状态，不调用模型或工具。`SqliteStore::open(path)` 打开持久数据库；`SqliteStore::open_in_memory()` 用于测试，后者没有进程重启后的持久性。Runtime 通过 `attach_store(Arc<dyn SessionStore>)` 恢复，并校验 session、model、environment 与 workspace 的绑定。

## 保存什么

| 表 | 保存内容与约束 |
| --- | --- |
| `sessions` | 完整 `SessionSnapshot` JSON、revision、事件序号及更新时间。历史、replay、统计、seen calls、活动工具选择、run/turn 计数和待恢复阶段都在 checkpoint 内。 |
| `session_leases` | session、owner、单调递增 epoch 和过期时间。先取得租约再创建 session；释放只清除 owner，不重置 epoch。 |
| `runs` / `turns` | 稳定 run/turn 关系、事件范围、当前 checkpoint 与报告。暂停报告可以更新，`RunFinished` 后的报告不可覆盖。 |
| `steps` / `attempts` | 请求 step 与 attempt 的关系及事件范围，重试保持 step、增加 attempt。 |
| `events` | 每个 session 独立递增的完整 Runtime v2 事件，`(session_id, sequence)` 唯一且提交不得缺号。 |
| `tool_journal` | 确切调用、prepared arguments、工具 revision/effect、授权记录、状态和结果；同一执行位置的 call ID 唯一。 |

模型使用的 `history` 可以在失败时回滚；完整记录保留在 append-only 事件中。`UserMessage` 保存原始输入，`ModelTurnReceived` 保存完整响应及 opaque replay，`ToolFinished` 保存结果。上下文裁剪、provider 切换或 reset 不删除这些事件。原始返回响应先归档，再由 Runtime 判定其协议是否有效。

## 一致性边界

所有需要一起生效的 checkpoint、journal、执行索引和事件更新在同一个 `BEGIN IMMEDIATE` 事务中提交，并检查期望 revision 与会话租约。`expected_revision=None` 只允许创建；已有 session 必须提供当前 revision。任意检查失败会一起回滚，不能出现新 checkpoint 对应旧 journal 的部分更新。

租约校验以数据库内的 owner、epoch、当前过期时间为准，在事务开始和提交前检查 wall clock。心跳续约后，调用者持有的旧 `expires_at_ms` 副本不会错误地否定有效租约；过期或被替换的 epoch 也不能借助伪造的未来时间继续写入。独立线程、连接与进程通过相同事务条件竞争，读取不授予执行权。

工具执行遵守两个持久边界：先保存 intent 与授权上下文，再执行；拿到结果后先保存结果，再向模型反馈。首次 journal 记录必须是 `Intent`，不能在同一个事务中插入 intent 又把它改成结果。相同 intent 的 prepared action、执行 ID 与 effect 不可替换，授权可在相同 action fingerprint 下刷新；一旦成为终态，连结果和时间戳也不可修改，完全相同的重交除外。

如果进程在两个边界之间退出，日志留下未完成状态。恢复逻辑必须把它当作未知结果，不能假定失败后重做，也不能宣称任意外部操作 exactly-once。默认纯工具策略与 M20 的权限执行边界都遵守同一规则；数据库本身不提供操作系统沙箱，也不代替执行器的权限复核。

## 重启时如何继续

| 已提交状态 | 恢复行为 |
| --- | --- |
| `RequestingModel`，没有完整响应 | 先记录中断 attempt 的用量。未报告用量计入 unknown；即使已有部分 reported usage，也标为 incomplete。严格 token budget 下停止，不能按零成本重试。 |
| `ModelReturned`，已保存完整响应 | 直接消费保存的 `returned_turn`，不重新请求模型，也不重复统计这一响应的 usage。 |
| `ModelFailed`，已保存完整错误 | 先消费保存的 `returned_error`，不可重试或重试预算耗尽时直接结束，重启不能把已知失败变成新的请求。 |
| 已提交 retry 决定 | 保留 step、冻结的 active tools、重试次数和 `retry_not_before_ms`；恢复后等到原定时间再增加 attempt，不重复扣减重试预算。 |
| 工具 `Intent` | 转为 `Unknown` 并暂停；工具次数预算耗尽也不能越过这个检查。 |
| 工具 `Unknown` | 继续暂停，当前版本没有猜测成功、强制重跑或自动 reconciliation 的接口。 |
| 工具已保存终态和结果 | 使用已存结果继续；已经完成的工具不再次执行。 |
| `RunFinished` | 保留完成报告；下次新请求使用新的 run/turn ID，事件序号继续增长。 |

完整最终响应、完成报告、清除 pending run 和 `RunFinished` 事件一起提交。先持久化再发布事件，因此 CLI、订阅者或测试 callback 收到事件时，相应 checkpoint 已经可以从数据库读到。若写入失败，Runtime 必须重新打开持久状态，不能继续使用未提交的内存状态。

## 文件与错误处理

数据库属于私有应用状态。Unix 下新建目录使用 `0700`，数据库使用 `0600`；现有目录或文件若过于开放则拒绝，不修改其他目录权限。数据库、WAL、SHM 及 rollback journal 不能是符号链接或多硬链接文件。错误信息使用固定文本，不回显 SQL、原始会话、文件内容或 provider replay。

这不是数据库加密。拥有当前操作系统账户权限的进程仍可能读取状态；Windows 等非 Unix 平台依赖账户和目录 ACL，不宣称已经设置等价的 POSIX 权限。数据库应放在独立私有目录，不能把包含有效签名、私人输入或工具结果的数据库加入 Git。

## SQLite 设置

- WAL 模式，`synchronous=FULL`，启用 foreign keys，禁用 trusted schema。
- 1 秒 busy timeout；锁竞争被报告为 `Busy`，不无限等待。
- `PRAGMA user_version` 管理 schema 版本，拒绝比当前程序新的 schema。
- 使用 bundled SQLite，并拒绝低于 3.51.3 的版本，避开官方记录的旧 WAL-reset 竞态。

WAL 依赖同机共享内存和正确的本地文件系统语义，不支持把活动数据库放在网络文件系统供多台主机同时打开。数据库文件与 `-wal` 共同构成未 checkpoint 的已提交状态，备份时应使用一致性备份或关闭所有连接后复制完整状态；不能只复制活动主文件。

## 离线验收

```bash
cargo test -p agent-store-sqlite
```

单元测试覆盖 revision CAS、租约 fencing/续约、跨连接竞争、序号与身份校验、事务回滚、终态不可变、schema 版本、私有文件权限及错误脱敏。

`tests/runtime_recovery.rs` 使用真正的 Runtime、SQLite 和 ToolRegistry，以及确定性的本地 provider fixture。测试子进程运行完整链路，在 intent、结果、模型请求、用量更新、完整响应、完整错误或 retry 决定已提交后阻塞，父进程强制结束它，再打开同一数据库恢复。独立执行计数证明未知调用不执行、已完成调用不重复、完整响应不重新请求；已知不可重试错误与零 retry budget 也不会因重启而重发。重试测试在两个进程之间实际注册新工具，验证首次重试使用原 active snapshot，并验证原定 deadline 与次数。另有 stale revision 与失效 lease 在工具执行前阻断的故障注入。所有这些都是离线 fixture 验证，不依赖真实模型账户或网络。

## 官方依据

- [rusqlite Connection](https://docs.rs/rusqlite/latest/rusqlite/struct.Connection.html)
- [rusqlite bundled feature](https://docs.rs/crate/rusqlite/latest/features)
- [SQLite transactions](https://www.sqlite.org/lang_transaction.html)
- [SQLite WAL](https://www.sqlite.org/wal.html)
- [SQLite PRAGMA synchronous / user_version](https://www.sqlite.org/pragma.html)


## M24–M25 的宿主配置冻结

schema v1 新增 `host_data: BTreeMap<String, String>`，带 serde 默认空值，因此旧 v1 checkpoint 可继续读取。新 Runtime 可在 attach_store / run 之前设置；恢复时以原 checkpoint 为准。SQLite 验证这些字段在会话生命周期内不可增删改，并校验数量和字节上限。

CLI 在这里保存 ProfilePlan 原始引用、ProfileConfig、运行时根与 MCP 选择名。Core 不解析它们，也不据此授予权限。技能或 AGENTS 文件在执行期间被改写后，重启仍使用冻结内容；新会话才加载新文件。现有旧会话不会被悄悄升级成另一个 Profile。

启用工作区能力的 CLI 将 host config、SQLite 和自动验收合同放在 workspace 外，并在启动工具前检查 canonical 路径。不能让被审计的模型修改它自己的审计数据库。嵌入宿主需要自行维持同样的物理写入隔离；数据库文件权限不能代替它。
