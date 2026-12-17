# M03：多轮对话与 Context

## 目标

在 M02 的交互循环中加入进程内历史。掌握 message、role、history、context，以及下一次请求为什么会包含上一次的对话。

## 原始协议

M02 的 input 是一个字符串。M03 的 input 改为有序消息数组：

```json
{
  "model": "gpt-6-luna",
  "store": false,
  "input": [
    {"role": "user", "content": "我叫 Jojo。"},
    {"role": "assistant", "content": "你好，Jojo！"},
    {"role": "user", "content": "我叫什么名字？"}
  ]
}
```

上面的内容是假设对话，不是真实响应。role 标记消息是谁发出的，content 是消息文本；顺序有意义。第一次只有一条 user，第二次有三条，第三次有五条。

本课手动发送历史，既不使用 previous_response_id，也不创建服务端 Conversation 对象。store:false 不是对所有数据留存的承诺。

## 核心代码

```rust
let mut history: Vec<Value> = Vec::new();
// 每轮读取有效用户输入之后：
history.push(json!({"role": "user", "content": prompt}));
let request = json!({"model": model, "input": &history, "store": false});
// 调用模型之后：
match result {
    Ok(answer) => {
        history.push(json!({"role": "assistant", "content": &answer}));
        println!("Agent> {answer}");
    }
    Err(error) => {
        history.pop();
        eprintln!("Turn failed: {error}");
    }
}
```

- Vec<Value>：顺序保存 JSON 消息；保持与 M01/M02 相同的 serde_json 数据类型，不额外引入 trait 或序列化抽象。
- 历史在 loop 之外创建，每轮复用；在 loop 内创建会使每轮重新开始。
- push：追加消息；&history 传递引用给 JSON 构造，序列化请求时生成 JSON 数据，并不会把 Rust 内存地址发给服务器。
- 成功时追加 assistant，失败时 pop 撤销本轮暂存的 user。旧历史不变。失败请求也可能产生 API 用量，不代表服务端操作被撤销。
- /reset：history.clear()，清空客户端历史；不向模型发送命令，也不是删除服务端日志。
- /exit 或 EOF：进程结束，RAM 中历史消失。

## 运行与实验

```sh
cargo run --manifest-path lessons/m03/Cargo.toml -- --demo --trace
```

输入“我叫 Jojo”，再输入“我叫什么名字？”，查看第二次请求是否包含三条消息。demo 只是本地回显，不具备推理能力；trace 证明请求结构，而不证明模型答对问题。

接着输入 /fail（只在 demo 模式中人为产生错误），再输入新问题，观察失败的消息不在后续历史中。输入 /reset 后再发送问题，此时 input 只有一条 user。/exit 结束会话。

真实 API 实验（macOS zsh）：

```sh
read -rs 'OPENAI_API_KEY?OpenAI API key: '; echo
export OPENAI_API_KEY
export OPENAI_MODEL=gpt-6-luna
cargo run --manifest-path lessons/m03/Cargo.toml -- --trace
unset OPENAI_API_KEY
```

使用账号可用模型，重复名字实验。真实 API 可能产生费用。--trace 会输出会话历史和响应，不应公开含敏感信息的日志。

## Token 与上下文

历史在每次请求中再次出现。若每轮用户和助手分别为 20、80 token，忽略消息封装开销、缓存、推理 token 等，第 n 轮 input 约为 100*(n-1)+20 token。输入累积约按二次增长。实际模型 usage、缓存命中和账单并不等同于这个简化计算。

Context 是模型当前可用的输入；History 是客户端保存的对话记录。以后还会有项目文件、指令、工具结果等内容进入 Context。

## 有意保留的局限

- 纯文本教学版本：仅保存可见回答，未重放完整 output 项、assistant phase 或加密 reasoning。官方建议正式的无状态推理模型集成保留可重放的完整输出；后续工具调用课程再完善协议。
- 历史仅存 RAM，不跨进程；没有上下文长度限制、压缩、缓存策略、持久化。
- 仍是阻塞式交互，没有系统指令、工具执行或自主 Agent Loop。
- /reset 只清空本地历史，不是删除 API 服务端数据。
- 失败回滚是本课选择的交互策略；不会自动重试。

## 验证

```sh
cargo test --manifest-path lessons/m03/Cargo.toml
```

四个离线集成测试验证历史顺序、reset、失败回滚、进程间隔离与 EOF；不测试真实模型是否理解上下文。真实实验由学员使用自己的 API 项目完成。

学习验收：能解释角色与消息顺序、为何每轮需要带历史、失败如何回滚、reset 的作用、历史增长与 token 的关系。M04 在学员确认后开始。

官方参考：
- https://developers.openai.com/api/docs/guides/conversation-state
- https://developers.openai.com/api/reference/resources/responses/methods/create
