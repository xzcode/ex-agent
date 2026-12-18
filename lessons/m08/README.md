# M08：工具执行与结果反馈

## 学习目标

M07 能够注册、验证和执行工具，但没有把结果交给模型。M08 完成一次工具调用闭环：第一次模型请求 → 真实本地执行 → 第二次模型请求 → 最终回答。不提前实现 M09 自主循环。

## 原始协议

第一轮模型的 output 可能包括 reasoning、message 和 function_call。call_id 标识一次工具调用，与输出项 id 不同。M08 不再把模型输出压缩成可见文本的 assistant 消息，而是保留原始 output 数组（完整内容、phase、reasoning 等）及顺序。store:false，客户端自行管理历史。

```json
{
  "type":"function_call",
  "id":"fc_example",
  "call_id":"call_example",
  "name":"add",
  "arguments":"{\"a\":100,\"b\":200}",
  "status":"completed"
}
```

本地 Rust 工具执行后，在原始输出项后追加：

```json
{
  "type":"function_call_output",
  "call_id":"call_example",
  "output":"{\"ok\":true,\"value\":300}"
}
```

output 是字符串。内部 ok/value/error 是 EX Agent 自己定义的反馈格式，不是 OpenAI 强制字段。结果来自真实工具执行，错误也作为结构化结果回传，不让模型猜测。第二次请求包括原始用户输入、完整模型输出、function_call_output，保持同样 tools 和 instructions，但 tool_choice:none 禁止进一步工具调用。本课不是通用循环。

## 实现

- streaming.rs 的 Answer 增加 output:Vec<Value>；从 completed 的最终 response.output 取原始输出，保留顺序。若最终 reasoning 缺少 encrypted_content 而同 id 的 output_item.done 事件提供完整密文，则补充该字段；无需理解或解密。
- feedback.rs：output_item(call, result) 构造关联 call_id 的 function_call_output。serde_json 序列化成功或失败 envelope。
- main.rs：记录 history.len() 为本轮 checkpoint；先添加 user，发送第一次请求，追加原始 output。存在调用时 registry.execute 一次，追加反馈，再发送第二次请求。第二次响应不允许有新的调用；只在完整成功后保留本轮历史。
- 请求、SSE、工具校验等复用 M07，保持单次响应最多一个调用。
- 若第一次响应没有工具调用，只进行一次请求，保存原始输出。
- 若工具执行失败但模型第二次回答正常，保留调用及失败反馈，便于后续解释；若模型请求失败/断流/意外二次调用，history.truncate(checkpoint) 清理本轮全部新增项。已经发生的工具执行、API 消耗不会因此撤销。这里只使用纯计算工具，不自动重试。
- 每次响应分别打印 Usage，不把两次响应的 token 当作相同的请求统计。

## 实验

```sh
cargo run --manifest-path lessons/m08/Cargo.toml -- --demo --trace
```

输入 /tool，观察第一、第二次 request 的 input；两者间有一次真实加法，结果 300。/multiply 得到 42，/uppercase 得到 "RUST"。/bad-tool、/unknown-tool 会生成 ok:false 反馈。/tool-interrupt 不执行工具，也没有第二次请求。/feedback-fail 模拟工具已执行、第二次响应断开；历史回滚但不会重跑工具。/feedback-call 模拟第二次模型违规发出调用，拒绝执行并回滚。/tools、/reset、/exit 是本地控制命令。

demo 的模型事件（含虚构 reasoning 密文）、回答和 usage 是教学数据；本地工具执行是真实的，模拟的第二次回答读取实际生成的反馈内容，不是模型推理。首次 Cargo 构建可能下载依赖。真实实验：安全设置 OPENAI_API_KEY（可选 OPENAI_MODEL），去掉 --demo，要求模型使用 add/multiply/uppercase。auto 不保证模型一定调用。真实请求收费，避免共享敏感 trace。

## 验证

```sh
cargo test --manifest-path lessons/m08/Cargo.toml
```

离线测试覆盖 SSE、原始输出重放与 reasoning 密文保留、call_id 关联、成功和错误反馈、两次请求上限、断流拦截、完整轮次回滚、普通对话、reset 和提示词。未验证真实 API。

## 局限与下一课

仍是固定最多两次模型请求，不是自主 Agent Loop；不支持多工具批次、动态工具发现、工具副作用撤销、持久化或完整上下文压缩。M09 才研究如何根据模型响应自主反复执行工具并设定停止条件。M10 后再考虑通用引擎。M01–M07 独立源码保持原样。

官方参考：
- https://developers.openai.com/api/docs/guides/function-calling
- https://developers.openai.com/api/docs/guides/conversation-state
- https://developers.openai.com/api/docs/guides/reasoning
