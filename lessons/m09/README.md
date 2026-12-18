# M09：Agent Loop，自主执行循环

## 学习目标

M08 只允许一次工具执行和一次反馈。M09 将固定的二次请求改为内层自主循环，由模型每次返回的工具调用决定是否继续。外层仍然是等待用户输入的 Interaction Loop。理解 model step、tool call、agent turn 三个不同层级。

## 核心循环

```rust
for step in 1..=max_steps {
    request["input"] = json!(&history);
    let answer = ask_model(client, key, &request, trace).await?;
    history.extend(answer.output);

    let Some(call) = answer.call else {
        return Ok(());
    };

    if step == max_steps {
        return Err("Model request budget exhausted; pending tool not executed.".into());
    }
    // 实际实现还检查 call_id 是否已经处理。
    let result = registry.execute(&call);
    history.push(feedback::output_item(&call, result));
}
```

- tool_choice 每次都是 auto；parallel_tool_calls:false 仍然限制单个响应零或一个函数调用。这不限制一个用户任务只能执行一个工具。
- 每轮保留完整 output 和 function_call_output，包括错误结果，并以相同模型、工具、提示词重新请求。
- store:false 继续使用客户端历史。按照 Responses API 的无状态重放协议，保留完整 reasoning 输出；使用兼容的 include:["reasoning.encrypted_content"] 显式请求密文。当前 API 文档说明 store:false 已默认返回该字段，include 为兼容写法。
- 流式 reasoning 优先重放 response.output_item.done 中带完整密文的 reasoning item；保持 output 的原始顺序。
- 只有成功完成的模型响应且没有工具调用，才正常结束当前交互。该结束条件并不保证用户目标真的实现；未来需要独立验收。
- --max-steps N 限制单个用户任务的模型请求数，默认 12，可自行改为任意正整数。最后一次请求若还有工具调用，则不执行它，避免执行后没有后续模型请求可回传结果。简单任务在 1 步仍能结束。
- call_id 使用 HashSet 检查，拒绝已经处理过的 ID（包括保留历史中的成功/失败反馈）；不同 ID 的相同工具和参数仍可以执行。这不是持久化幂等机制，也不代表能够防止所有重复副作用。
- 工具参数校验失败会产生 ok:false 反馈，交给模型决定是否纠正；HTTP/SSE 失败不会自动重试。请求数达到上限、重复 call_id 或模型响应错误时，明确标记本轮未完成，并用 truncate(checkpoint) 回滚本轮历史，不自动重新执行工具。
- 历史回滚不能撤销 API 用量或外部副作用。目前三个工具均为纯计算。

## 实验

```sh
cargo run --manifest-path lessons/m09/Cargo.toml -- --demo --trace --max-steps 12
```

- /chain：第 1 次响应调用 add(100,200)，真实结果 300；第 2 次根据实际反馈构造 multiply(300,2)，返回 600；第 3 次返回最终文本。不是预先在执行循环中硬编码工具次序；离线模型模拟器使用确定性规则来提供这些响应。
- /recover：第 1 次错误参数被拒绝，第 2 次模拟模型看到错误后修正参数，第 3 次返回结果。
- /loop：模拟模型不断提出新的调用，直到请求上限。可另开进程指定 --max-steps 3，观察最多两次工具执行和三次模型请求。
- /duplicate：重复 call_id 被拒绝，不重复执行。
- /tool、/multiply、/uppercase：单工具闭环。
- /unknown-tool、/bad-tool：错误反馈；模型可能给出错误说明并结束。
- /tool-interrupt、/feedback-fail、/fail、/interrupt：失败回滚。
- /tools、/reset、/exit：本地控制命令。

离线 demo 的模型输出、reasoning 密文、usage 均为虚构数据，实际工具执行、参数检查、反馈和循环控制是真实的。首次 Cargo 构建可能下载依赖。不调用 API，不消耗真实模型 Token。

真实实验：本地安全配置 OPENAI_API_KEY 和可选 OPENAI_MODEL，去掉 --demo，要求模型先使用 add 计算 100+200，再使用 multiply 将结果乘 2，最后给出答案。auto 允许模型选择直接回答或采用不同路径，实际调用和费用以 trace 和 usage 为准；不得公开敏感日志。

## 验证

```sh
cargo test --manifest-path lessons/m09/Cargo.toml
```

覆盖继承的 SSE、工具校验、反馈与 reasoning 测试，以及多步骤结果依赖、错误纠正、请求数限制、重复调用拦截、普通交互、失败回滚、reset 和配置验证。测试不使用真实模型 API。

## 边界与下一课

M09 仍然只允许每个模型响应一个本地工具调用，不支持并行工具、真实文件/网络/Shell、动态工具发现、持久化或任务恢复。可配置请求次数只是第一层保护，不是 Token/费用硬上限，不限制单次请求的成本。用户任务是否真的完成还需外部验收；多轮调用停止时只报告交互结束。
M10 学习基础 Runtime：状态、异常、有限重试、预算控制；之后再讨论通用 Agent 执行引擎。M01–M08 的独立源码保持原样。

官方参考：
- https://developers.openai.com/api/docs/guides/function-calling
- https://developers.openai.com/api/docs/guides/reasoning
- https://developers.openai.com/api/reference/resources/responses/methods/create
