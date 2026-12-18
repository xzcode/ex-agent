# Chat Completions 兼容适配器（M14）

本模块用原始 HTTP + SSE 连接 `/chat/completions`，支持文本和 `tool_calls`。`OpenAI-compatible` 仅表示选定的协议范围；第三方服务支持的字段、模型能力和扩展都需要由连接配置明确声明。

## 协议边界

- 本阶段固定单个 completion choice，按 `tool_calls[].index` 累积调用 ID、函数名与参数。索引不能当作最终调用 ID。
- 非空 `finish_reason` 用于判断自然结束、工具交接、输出截断、过滤和其他终止。只收到文本或完整参数都不能证明请求完成。
- 开启 `stream_options.include_usage` 时，用量块的 `choices` 可以是空数组。累计用量覆盖先前快照，不重复相加；没有用量块时保持未知。
- assistant message 与其工具调用、后续 `role: tool` 的 `tool_call_id` 必须关联。完整回放信息限定在相同 provider / 连接 / model / session / 协议版本。
- 不默认支持旧版 `function_call`、多 choice、音视频或未声明的第三方私有扩展。未知功能明确拒绝，避免把有损转换伪装成兼容。
- 基础 URL、TLS、重定向、认证和环境变量读取由共享 HTTP 层处理；适配器不输出密钥或完整 HTTP 错误正文。

## 兼容配置

`ChatCompatibility` 可作为连接配置中的 `chat` 对象；未识别字段拒绝加载。

| 字段 | 默认 | 含义 |
|---|---|---|
| `tools` | `true` | 该连接是否支持 function tools |
| `parallel_tool_calls` | `false` | 是否声明支持一次生成多个调用；同时要求启用对应请求字段，Runtime 仍串行执行 |
| `send_parallel_tool_calls` | `true` | 是否发送对应请求字段；旧服务可关闭 |
| `include_usage` | `true` | 请求最后的累计用量块 |
| `strict_tools` | `false` | 启用时发送 `strict: true`；本地参数验证始终独立进行 |
| `require_done` | `true` | 默认必须收到 `[DONE]`；显式关闭后仍必须有 finish_reason |
| `send_store` | `true` | 发送 `store: false`；不认识该字段的服务可关闭 |
| `max_tokens_field` | `max_completion_tokens` | 旧服务可显式选 `max_tokens` |
| `reasoning_content` | `false` | 显式支持该第三方字符串扩展，按原字段重放；不当作普通展示文本 |

没有相应能力时请求会明确失败，系统不会自动把一次带工具的调用改成纯文本请求。

## 验证与限制

`tests/fixtures/chain-*.sse` 是依据公开协议手工构造的脱敏 fixture。离线验收不能证明所有标注“兼容 OpenAI”的服务都可直接使用。每个真实连接仍需独立 smoke；没有有效凭据时只标记离线验证。

本批已通过 `cargo test -p agent-provider-chat`。其中真实本机 HTTP fixture 测试使用生产 `Runtime` 和 `ToolRegistry` 连续执行三次模型步骤、两次纯工具调用，验证反馈和调用 ID；断流测试确认已报告用量不丢失且不会自动重试。该 HTTP 服务只回放固定数据，没有连接真实模型。

## 官方参考

核对日期：2026-12-18。

- [创建 Chat Completion](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)
- [Chat Completions 流事件](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events)
- [流式响应说明](https://developers.openai.com/api/docs/guides/streaming-responses)
- [Function calling](https://developers.openai.com/api/docs/guides/function-calling)
