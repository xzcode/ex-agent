# M13：Claude Messages 适配器

本模块使用原始 HTTP 与公共 SSE framing，接到与其他模型相同的 `ModelProvider` 端口。课程目录没有修改。离线 fixture 为按照官方协议人工构造的公开测试数据；其中签名和 opaque 内容为无效占位值，不能用于真实 API。真实 Claude 请求需另行配置合法凭据并单独验收。

## 请求与反馈

- `AnthropicProvider::new(HttpTransport)` 注入连接；传输层使用 `Auth::Header("x-api-key".into())`，凭据只从连接指定的环境变量读取。
- 默认 API 版本为 `2026-10-21`，与本次核对的官方 streaming 文档一致。`with_api_version` 可显式指定其他版本，版本进入 replay scope；不在原会话中静默切换版本。
- 请求包含 `model`、`messages`、`stream: true`、`max_tokens`。输出上限未配置时使用 4096，并受配置的模型能力上限约束。模型名称由连接配置提供。
- 指令放在 `system`。内部工具定义映射为 `name`、`description`、`input_schema`。默认 `tool_choice: auto` 且关闭并行 tool use；启用时允许同一消息返回多个调用，Runtime 仍决定执行顺序。
- 工具执行结果转换成紧随 assistant 消息的 user `tool_result` blocks；使用 `tool_use_id` 匹配调用，失败带 `is_error: true`。连续结果合并在同一 user 消息；缺失、重复、孤立结果及插入到未完成工具批次中的其他消息均被拒绝。

## 流式与结束边界

`MessagesStream` 按索引累计 `content_block_start`、各种 delta 与 `content_block_stop`，直到完整 `message_stop`。文本可以实时展示，`ToolCallReady` 只在完整消息结束且 `stop_reason == tool_use` 后发出。单个 block 结束不授权工具执行。

| Claude stop_reason | 内部 StopReason | 可执行调用 |
|---|---|---|
| `end_turn` / `stop_sequence` | `FinalAnswer` | 无 |
| `tool_use` | `ToolCalls` | 完整并验证结构的调用 |
| `max_tokens` / `model_context_window_exceeded` | `OutputLimit` | 无 |
| `refusal` | `Refused` | 无 |
| `pause_turn` | `Incomplete` | 无 |
| 新增未知值 | `ProviderOther` | 无 |

断流、重复或缺失 block、关闭后继续 delta、事件与 payload 类型冲突、成功消息中无法解析的参数均失败。对于 token 截断造成的半截参数，等最终 stop reason 和 usage 到达后报告 `OutputLimit`；不执行、不生成可回放的伪完整参数。SSE error 只公开固定错误说明，不抄回服务端可能携带的输入或秘密；已经获得的 usage 保留。中途错误不会自动重发整个模型请求。

## Replay 与用量

成功消息保留重建后的完整 Claude Message 对象。下一次请求原样使用有序 `content`，包括 `thinking`、`signature`、`redacted_thinking`、citation 及未知 block 元数据。它们不从普通文本重新生成，也不跨连接、模型、会话、API 版本回放。已有内容中的未知元数据保留；新增顶层通知忽略；无法无损解释的新 content delta 显式返回 `Unsupported`。

`message_delta.usage` 是累计计数，替换已有字段而非反复加总。Claude 的缓存读、缓存写和普通输入计数彼此分离，因此内部 input 为三者之和；`cached_input_tokens` 只是该总数的子项。缺失 output 保持未知，不把未知用量当零。

当前端口主要提供文本和客户端函数工具，没有开放多模态输入、server tools 配置、异步工具状态、手动 thinking budget、Bedrock/Vertex 的认证和传输协议。已经返回的 thinking/signature 仍完整保留。普通 stream parser 支持完整的未知 content blocks，不代表产品已支持对应的服务端能力。

## 离线验证入口

```bash
cargo test -p agent-provider-anthropic
```

2026-12-18 本地执行通过 14 项测试。覆盖任意分块中的中文 UTF-8、参数碎片、累计用量、异常缓存计数、thinking/signature 与 metadata 回放、scope 拒绝、结束边界、非成功停止、半截参数、工具结果分组、错误脱敏和请求前取消。实际使用共享 Runtime、原生 ToolRegistry 与本地 HTTP/SSE 服务器的闭环得到 `300`，第二次请求携带真实注册表结果并完整回放签名；另一个断流用例确认工具执行次数为零。fixture 的协议通过不等于真实模型服务已验证。

## 官方依据（2026-12-18 核对）

- [Streaming messages](https://platform.claude.com/docs/en/build-with-claude/streaming)：事件顺序、累计 usage、参数与 signature delta、未知顶层事件。
- [Handle tool calls](https://platform.claude.com/docs/en/agents-and-tools/tool-use/handle-tool-calls)：有序 assistant content、紧邻的 user tool_result、错误结果标记。
- [Create a Message](https://platform.claude.com/docs/en/api/messages/create)：stop_reason 和用量字段。
- [Thinking](https://platform.claude.com/docs/en/build-with-claude/thinking)：thinking 与签名完整保留的要求。
- [Prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)：输入与缓存计数的分离。
- [Citations](https://platform.claude.com/docs/en/build-with-claude/citations)：citation delta 的累计方式。
