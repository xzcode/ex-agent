# M05：Streaming、SSE 与异步响应

## 目标

从 M04 的一次性 JSON 响应变为实时 SSE 事件流。仍保留命令行、文本历史和应用指令；不加入工具调用、复杂并发或通用架构。

## 1. 请求协议

在 POST https://api.openai.com/v1/responses 的 JSON 中添加 "stream": true。Authorization 不变，Accept: text/event-stream。成功响应应为 text/event-stream。

简化的响应示例（省略序号等字段）：

```text
event: response.output_text.delta
data: {"type":"response.output_text.delta","delta":"你好"}

event: response.output_text.delta
data: {"type":"response.output_text.delta","delta":" Rust"}

event: response.output_text.done
data: {"type":"response.output_text.done","text":"你好 Rust"}

event: response.completed
data: {"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"你好 Rust"}]}],"usage":{"input_tokens":20,"output_tokens":10,"total_tokens":30}}}

```

SSE (Server-Sent Events) 是 HTTP 响应中的 UTF-8 文本事件格式，不是 WebSocket。空行分隔事件，data: 提供负载，多行 data: 用换行合并；冒号开头是注释。网络分块和 SSE 事件边界不等价，中文字符也可能被拆分。

## 2. Rust 实现

- main.rs 保留 M04 交互循环、instructions、/reset 和失败回滚，增加 stream:true。
- reqwest::Client 替代 blocking::Client；tokio 新增 macros 和 rt 两个 feature，使用单线程异步 runtime。
- #[tokio::main(flavor = "current_thread")] 建立异步运行时；send().await 等待响应头，response.chunk().await 等待下一批可用字节。await 让任务在等待时可挂起，不意味着自动开启新线程。
- sse.rs：按字节处理 CR、LF、CRLF，保存半行，完整行才 UTF-8 解码；空行才交付完整 data 字符串。不会把一个 chunk 当成一个 JSON。
- streaming.rs：将 data 解析为 JSON，按 type 分发；delta 立即 print! 和 flush；done 不重复打印；completed 检查 response.status，读取最终 output 和 usage。
- response.failed、response.incomplete、error、非法 JSON、HTTP/网络错误或流提前结束均视为未完成；已经显示的片段标为未完成，不保存到历史。
- 最终 output 与已显示片段不同，则显示标记后的最终文本，并以最终 output 为历史的权威来源。
- usage 为服务端报告的 JSON，可能为 null，不估算、不虚构真实 Token 数。demo usage 固定为 20/10/30，仅是示例。
- 不统计 delta 数量作为 Token 数量。一个 delta 可包含多个 token 或 token 的部分文本。
- 客户端总请求超时仍为 120 秒；不自动重试。stdin 仍是阻塞式，下一次用户输入需等待本轮结束。异步网络不等于多任务并发或持续运行。

核心逻辑：

```rust
while let Some(chunk) = response.chunk().await? {
    for data in decoder.feed(&chunk)? {
        // 解析 JSON，然后根据 type 更新状态。
        // delta: 输出片段；completed: 返回最终文本和 usage。
    }
}
```

## 3. 运行与实验

```sh
cargo run --manifest-path lessons/m05/Cargo.toml -- --demo --trace
```

输入普通文字观察 request.stream 与事件，再输入 /fail 和 /interrupt，观察错误及历史回滚。demo 构造虚拟事件，再以 7 字节分块通过真实 SSE 解析器处理；没有网络模型调用，也不模拟真实时间延迟。真实流式体验需要自己的 API 项目。

真实运行：在本地安全设置 OPENAI_API_KEY，可通过 OPENAI_MODEL 修改模型；然后执行：

```sh
cargo run --manifest-path lessons/m05/Cargo.toml -- --trace
```

建议提问“分 10 条解释 Rust 所有权”，观察逐步输出及最终 usage。去掉 --trace 可避免事件日志干扰阅读。trace 包含消息和响应，避免分享私密内容。

## 4. 自动验证

```sh
cargo test --manifest-path lessons/m05/Cargo.toml
```

测试覆盖 CR/LF/CRLF、UTF-8 跨块、多行 data、多个事件、未完成事件、BOM 与注释、delta 不重复、最终状态、失败和断流、usage、完整历史及 M04 提示词选项。测试是离线协议与 CLI 验证，未验证真实 HTTP 请求或真实模型表现。

## 5. 局限

本课的 SSE 是面向 Responses API 的基础解析器，忽略 EventSource 自动重连、id/retry 等语义；不做生产级内存上限、取消机制或流控，不重放完整 reasoning/tool 项。多文本片段按事件到达顺序展示、最终 output 校正历史，不提供独立多轨 UI。未来工具调用需处理其他事件类型，不能仅解析文本。

M06 在学员确认后开始。

官方参考：
- https://developers.openai.com/api/docs/guides/streaming-responses
- https://developers.openai.com/api/reference/resources/responses/streaming-events
