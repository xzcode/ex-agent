# OpenAI Responses 适配器（M12）

本模块用原始 HTTP + SSE 连接 `/responses`，不使用模型 SDK。统一 Runtime 只接收 `ModelRequest` / `ModelTurn` / `ModelEvent`；工具定义、`function_call_output` 和 Responses 原始输出重放由本适配器转换。

## 协议边界

- 文本增量只是展示进度。`response.function_call_arguments.done` 和 `response.output_item.done` 都不触发工具执行。只有完整成功响应才返回可执行调用。
- `response.completed`、`response.incomplete`、`response.failed`、拒绝和断流分别处理。`max_output_tokens` 截断不能算正常完成。
- 保留完整输出项（包括 `phase`、未知元数据及 reasoning）作为 opaque replay；`response.output_item.done` 中的完整 reasoning 优先用于后续请求，不能拿 added 中的中间态替代。
- replay 仅在相同 provider、连接、model、session 和协议版本下复用。显式切换需要由 Runtime 先转换语义历史，适配器不自动接受别家原始 JSON。
- `usage` 取终态的累计快照。缓存输入和 reasoning 输出是明细，不再加进已报告总数。缺失用量保持未知。
- 本阶段范围为文本与自定义 function 工具；不开放厂商托管工具、音视频、后台任务、WebSocket 或自动重连。

## 验证与限制

`tests/fixtures/chain-*.sse` 是依据官方协议手工构造的脱敏 fixture，包含依赖计算 `add(100,200)` → `multiply(300,2)` → `600`。其中 `fixture-opaque-completed` 是假数据，不是真实加密推理内容。

本批已通过 `cargo test -p agent-provider-openai`。其中真实本机 HTTP fixture 测试使用生产 `Runtime` 和 `ToolRegistry` 连续执行三次模型步骤、两次纯工具调用；收到参数 done 但缺失完整响应时不会执行工具。请求中的 `strict: false` 保留内部 Schema 原义，本地注册表仍独立验证参数。

离线测试可以验证协议映射与程序控制流，不能验证账号权限、模型可用性、限流或线上 API 行为。真实 smoke 需单独明确授权及有效环境凭据，结果在总体验收文档中记录。

## 官方参考

核对日期：2026-12-18。

- [创建 Responses 请求](https://developers.openai.com/api/reference/resources/responses/methods/create)
- [Responses 流事件](https://developers.openai.com/api/reference/resources/responses/streaming-events)
- [Function calling](https://developers.openai.com/api/docs/guides/function-calling)
- [迁移到 Responses](https://developers.openai.com/api/docs/guides/migrate-to-responses)
