# M10：Agent Runtime，运行时与资源控制

## 学习目标

把 M09 的内层循环提取到 runtime.rs。CLI 只管理交互与显示，Runtime 负责状态、历史、工具、重试、停止条件、事件和统计。继续只用 OpenAI Responses API、单调用、同步纯计算工具，不提前实现通用多厂商引擎。

## 状态与事件

Idle → Preparing → RequestingModel → ExecutingTool → FeedingBack → RequestingModel。遇到已分类的临时错误可进入 RetryWaiting，再请求同一步。终止状态 Completed（模型完成响应且无更多工具调用，不保证业务任务成功）、Stopped（本地策略停止）、Failed（模型/通信等异常）。每个 RuntimeEvent 包含 turn_id、sequence、state、kind、data；通过回调交给 CLI。--events 在 stderr 输出 runtime_event: JSON，便于将来连接 UI。流式文本暂仍由 streaming.rs 打印，没有完整事件总线。

## 重试

- 默认 --max-retries 2，即单个模型步骤最多 1+2 次尝试，同时受 --max-steps 的全轮尝试数限制。
- 只重试建立连接失败或明确的暂时性 HTTP 500/502/503/504、429 rate_limit_exceeded/slow_down。429 额度/计费/未知错误不重试；400/401/403/404、读取 SSE 后的错误、超时（是否已处理不确定）不自动重试。
- 使用指数退避与小随机抖动，遵守可解析的 Retry-After 秒数；本课选择不支持 HTTP-date 或超过 60 秒的等待，直接停止而非提前重试。demo 不实际等待。
- 重试只发送当前请求（原有 history 与 tool feedback 不变），不重新执行工具、不重启整个任务。reqwest 内建重试及重定向关闭。
- 失败流的最终 usage 如果可得仍计入统计；否则记录 unreported_attempts。重试可能产生额外费用。

## 预算

- --max-steps N：单个用户 Turn 的模型请求尝试数，含失败和重试，默认 12。
- --max-tokens N：可选，单 Turn 已报告 input+output Token 的继续执行阈值。剩余不足 16 则不再请求或执行需要后续反馈的工具。成功的工具请求缺少 usage 时，若启用该阈值则停止，不能假设为零。临时失败的重试仍可能产生未知用量。
- --max-output-tokens N：可选，单个模型响应的输出上限（含推理 Token），最小 16；如果配置总阈值，则取其与剩余已报告预算的较小值。
- 这不是严格的 API 计费上限：输入 Token 仍可能超额，未知用量、缓存、费用等未精确估算；最终回答可能跨越阈值但不会继续操作。未配置时不施加额外 Token 限制。
- 保证可继续请求才执行工具；先检查重复 call_id。进程内已处理 ID 即使历史回滚或 /reset 也保留，不代表持久化幂等。

## 统计与历史

每轮输出 Summary: JSON（状态、原因、耗时、最终回答或 null、尝试次数、完成响应数、重试数、工具成功/失败数、已报告 Token、无用量报告的尝试数）。最终回答保存在 TurnReport.final_answer 中，便于未来非 CLI 调用方使用；未完成轮次为 null。Summary 可能包含敏感回答，不要公开。/stats 显示本进程累计，不因回滚或 /reset 清零；/reset 只清除会话历史。失败/停止时回滚当轮 History，但保留执行统计与已处理 ID；外部副作用和费用不能通过 history.truncate 撤销。

## 动手实验

```sh
cargo run --manifest-path lessons/m10/Cargo.toml -- --demo --trace --events
```

/chain（连续工具）、/recover（纠错）、/retry（首次临时失败）、/retry-after-tool（工具已执行，后续模型请求重试）、/retry-exhausted（重试失败）、/quota（额度错误不重试）、/duplicate、/loop、/interrupt、/incomplete（未完成但有 usage）、/missing-usage、/stats、/reset、/exit。

```sh
cargo run --manifest-path lessons/m10/Cargo.toml -- --demo --events --max-tokens 100 --max-output-tokens 80
```

输入 /chain，预期两次模型请求、一次工具成功、报告 94 Token，剩余 6 无法发下一次请求，Stopped。另开进程 --max-steps 3 输入 /loop，最多 3 次模型请求及 2 次工具执行。/retry-after-tool 观察两次相同请求、一次工具执行。demo SSE、模型决定、用量和 HTTP 故障均为模拟，Rust 工具、事件和策略真实运行，无 API 调用或实际模型费用。

真实实验：在本地设置 OPENAI_API_KEY 和可选 OPENAI_MODEL，去掉 --demo，再要求模型先 add 后 multiply。实际选择与费用取决于模型；trace 可能包含私密数据，不要公开。没有独立真实 API 验证。

## 自动验证

```sh
cargo test --manifest-path lessons/m10/Cargo.toml
```

覆盖状态事件顺序、真实本地连续计算、重试分类、次数、同一步请求重放、拒绝重复调用、Token 阈值/输出上限、未知用量、失败流统计、回滚、会话累计以及前课协议与注册机制。没有真实 API 测试。

## 边界

没有持久化任务恢复、真正的取消/并行、多工具批次、精确价格估算、文件/Shell 或权限沙箱；请求仍为单线程异步 HTTP，工具为纯计算，UI 文本事件未完全解耦。M01–M09 保留原样。本课验收后才规划通用 Agent 执行引擎，并优先做真实 API 验证及协议适配。

参考：
- https://developers.openai.com/api/reference/resources/responses/methods/create
- https://developers.openai.com/api/docs/guides/error-codes
- https://developers.openai.com/api/docs/guides/rate-limits
