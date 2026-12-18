# M15：Gemini REST 适配器

本适配器面向 Gemini Developer API 的 `streamGenerateContent`。请求和响应由本项目直接处理，不使用厂商 SDK。接口配置、Runtime 和工具执行使用引擎公共端口。

## 协议边界

- Base URL 使用 `https://generativelanguage.googleapis.com/v1beta/`；模型名由连接配置提供，不在代码中假设某个模型一直可用。
- 请求路径为 `models/{model}:streamGenerateContent?alt=sse`，认证放在 `x-goog-api-key` 请求头，密钥不进入 URL、模型上下文或普通事件。
- `contents` 保存按顺序排列的 `user` / `model` 消息；系统指令放在 `systemInstruction`。
- 工具映射为 `tools[].functionDeclarations[]`，使用 `parametersJsonSchema` 保留内部 JSON Schema 的约束。函数结果使用 `functionResponse`。
- M15 只提供文本、函数工具与已返回推理签名的保存和重放。图片、音频、服务器托管工具、Live API 和 Interactions API 不在本实现范围。

官方当前文档同时介绍 Interactions API。本次依照 M15 范围实现仍有官方 REST 文档的 GenerateContent 协议，不把两种接口的事件格式混用。

## 流式与结束语义

每条 SSE `data` 包含一个 `GenerateContentResponse`。文本 Part 是增量文本，按流的顺序拼接。原始 Parts 逐个保存，带 `thought: true` 的文本通过推理摘要事件传递，不混入最终答复。

工具参数按完整 `functionCall.args` 接收；实验性参数碎片 `partialArgs` / `willContinue` 不启用。即使一条中间事件已经带完整函数调用，仍须等到本次响应以 `finishReason: STOP` 结束，Runtime 才能执行工具。EOF 没有终止标记属于断流，不能当成成功。

`MAX_TOKENS` 映射为输出上限；安全拦截映射为拒绝；格式错误、未知停止原因及 continuation 均保持非成功状态，不执行其中的工具。

## 函数关联和 replay

完整原始 Parts 按原顺序保存，保留 `thoughtSignature`、`partMetadata` 和其他返回字段。签名始终是 opaque 数据：不解密、不生成、不截断，也不把带签名的 Part 与另一个 Part 合并。空文本 Part 也可能携带签名，不能丢弃。

厂商返回 `functionCall.id` 时，结果携带同一个 wire ID。厂商没有返回 ID 时，引擎使用本地关联 ID 跟踪调用，发回 Gemini 时按原函数名及原顺序关联，不把自造 ID 冒充为厂商返回的 ID。

本地关联 ID 使用进程内单调递增的请求序号、会话和 Part 位置；重置上下文不会重用旧 ID。持久化恢复属于 M16，本实现不宣称本地序号能跨进程恢复。

模型产生多个调用时，先保存包含全部调用的 model 消息，再以同一 user 消息中的结果 Parts 顺序反馈。跨 provider、连接、模型或会话的 opaque replay 会被拒绝；切换上下文由 Runtime 的显式切换策略负责。

## 用量

流中的用量是本次请求的累计快照，最新快照替换旧快照，不把各条快照相加，也不沿用缺字段的新快照之前的旧总量。`promptTokenCount` 已包含缓存输入；`thoughtsTokenCount` 是额外生成的思考 token。`totalTokenCount` 是总量依据，缓存和推理明细不能再次叠加到它上面。

内部输入总量包括 tool-use prompt，输出总量包括 thoughts。相关附加计数没有报告时，不直接按零相加；只有已报告的总量能够证明缺省分量为零，才使用零值。缺少总量且分量不完整时保留未知，使 token 预算不会因漏算思考用量继续执行。

## 验收与限制

`tests/fixtures` 是按官方结构构造的脱敏测试数据，签名为假值，不能发送给真实 API。离线测试针对分块、工具反馈、签名重放、用量、断流、拒绝和异常终止。真实 API smoke 需要单独授权和有效凭据；离线通过不等于真实模型调用通过。

本批 `cargo test -p agent-provider-gemini` 的 15 项契约测试已通过。其中一项通过本地 TCP 服务提供 fixture SSE，运行实际 `GeminiProvider → Runtime → ToolRegistry → GeminiProvider` 闭环：两次模型请求、一次 `add` 执行、结果 `300`、总报告用量 `59`。该测试核对请求路径、请求头认证和原始签名反馈，不访问真实 Gemini 服务。

## 官方依据（核对日期：2026-12-18）

- [streamGenerateContent REST](https://aistudio.google.com/api-reference/generate-content/stream-generate-content)：请求字段、函数声明、函数结果和 SSE 响应。
- [GenerateContentResponse](https://aistudio.google.com/api-reference/generate-content)：结束原因及 usageMetadata 定义。
- [Thought signatures](https://docs.cloud.google.com/gemini/platform/models/capabilities/thinking/thought-signatures?hl=en)：原始 Part 保留、空文本签名及多调用结果顺序。
- [API key authentication](https://aistudio.google.com/docs/api-key)：请求头认证和环境变量凭据。
