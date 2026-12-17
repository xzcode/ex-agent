# M06：Function Calling，第一个工具

## 学习目标

理解模型提出函数调用请求、客户端验证并执行的过程。LLM 不是本地 Rust 函数运行环境。Function Calling 是一种应用层协议，类似 RPC 消息，但请求由模型生成。M06 只实现一个纯计算工具，不做 Registry（M07）、结果回传（M08）或自主 Agent Loop（M09）。

## 请求协议

在 M05 的请求中加入 tools、tool_choice 和 parallel_tool_calls。add_definition() 返回 JSON Schema 描述，不发送 Rust 源代码。

```json
{
  "tools": [{
    "type": "function",
    "name": "add",
    "description": "Add two signed 64-bit integers.",
    "parameters": {
      "type": "object",
      "properties": {"a":{"type":"integer"},"b":{"type":"integer"}},
      "required": ["a","b"],
      "additionalProperties": false
    },
    "strict": true
  }],
  "tool_choice": "auto",
  "parallel_tool_calls": false
}
```

这是请求的工具相关字段，仍需要 model、input、stream 等字段。auto 允许普通文本或工具调用；false 限制本课使用零或一个工具调用。strict 约束模型输出 Schema，但程序仍要独立校验参数。工具描述帮助模型选择能力，不等于权限授权。

## 响应协议

最终 response.output 可能包含普通 message、reasoning 或 function_call。一个没有文本但有合法 function_call 的 completed 响应是有效响应，不能误判为空答案。

```json
{
  "type": "function_call",
  "id": "fc_example",
  "call_id": "call_example",
  "name": "add",
  "arguments": "{\"a\":100,\"b\":200}",
  "status": "completed"
}
```

arguments 是 JSON 字符串，需要第二次解析。id 标识输出项，用于对应流事件；call_id 是调用关联标识，M08 回传结果时使用。

流式函数参数会经过 response.output_item.added、response.function_call_arguments.delta（可多次）、response.function_call_arguments.done、response.output_item.done、response.completed 等事件。本课 trace 会显示事件，但是不在 delta/done 时执行；只在整个 completed 响应之后从最终 output 读取工具调用。该策略减少不完整调用带来的风险。本课不实现多 Item 增量聚合。

## 本地执行

src/tools.rs 分三部分：add_definition 声明工具，extract_call 从最终响应提取名称/call_id/arguments，execute_add 根据固定允许的名称执行。

```rust
fn add(a: i64, b: i64) -> Option<i64> {
    a.checked_add(b)
}
```

execute_add 先检查函数名，再用 serde_json 解析参数，要求对象恰好有 a、b 两个字段，检查它们是 i64；checked_add 避免整数溢出。这里没有动态加载代码、eval、Shell、网络或文件访问。参数校验是针对本课工具的手工校验，不是完整通用 JSON Schema 验证器。使用 Value 解析时重复 JSON 键可能被最后一个值覆盖，本课不提供通用重复键拒绝机制。

## 本课结束边界

成功模型响应不代表用户任务完成。M06 可以真正执行本地 add，并输出本地结果，但不会生成 function_call_output 或第二次请求。为了不制造假的 assistant 回答，不把未完成的工具轮次保存到历史；之前成功的纯文本历史仍保留。工具执行失败和断流也不会产生完成的历史轮次。M08 才会保留完整模型输出并回传关联结果，M09 自动循环。

## 离线实验

```sh
cargo run --manifest-path lessons/m06/Cargo.toml -- --demo --trace
```

- /tool：预设模型请求 add(100, 200)，通过真实 SSE 解析器再执行真正的 Rust 函数，得到 300。
- /bad-tool：预设错误参数 a="oops"，被执行器拒绝。
- /tool-interrupt：收到 arguments.done 和 output_item.done 后提前断流；不执行函数。
- 普通文字：本地回显，保持 M05 历史行为。
- /reset 与 /exit 沿用前课。

demo 的模型事件和 usage 是虚构的；算术确实执行。无模型请求、无 API Key、无 API token 消耗。首次 Cargo 编译仍可能下载依赖。

真实模型实验：本地安全设置 OPENAI_API_KEY；OPENAI_MODEL 可覆盖默认模型，去掉 --demo，输入“请使用 add 工具计算 100+200”。auto 不保证一定选择工具。若返回工具调用，观察真实协议及本地结果；请求可能收费。trace 会显示原始数据，不要公开敏感内容。

## 验证

```sh
cargo test --manifest-path lessons/m06/Cargo.toml
```

离线测试覆盖原有 SSE/CLI、Schema 构造、完整调用、错误参数、未知工具、整数溢出、调用数量限制、断流不执行、结果不回传及历史回滚。

官方参考：
- https://developers.openai.com/api/docs/guides/function-calling
- https://developers.openai.com/api/reference/resources/responses/streaming-events

学习验收：能区分工具声明与执行，理解 JSON Schema、arguments 二次解析、item_id/call_id、完成事件的作用，以及为什么本课不算完整 Agent Loop。M07 等学员确认后开始。
