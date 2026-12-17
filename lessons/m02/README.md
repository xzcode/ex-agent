# M02：命令行聊天程序

## 目标

把 M01 的一次请求变成可以反复接收输入的交互式 CLI。核心知识：标准输入、标准输出、循环、函数复用。M02 没有会话历史和自主工具执行。

## 原理

启动 → 创建 HTTP Client → 显示 You> → 读取一行 → 检查退出或空行 → 请求模型 → 显示回答或错误 → 回到 You>。
用户必须再次输入，才会触发下一个请求。Interaction Loop 不是 Agent Loop。

## 代码理解

- main 只处理启动配置和交互循环。ask_model 封装 M01 的 HTTP 请求及 JSON 解析。
- std::io::stdin().read_line(&mut line) 将一行输入追加到 String。每轮新建 String，避免残留。返回 0 表示 EOF。
- print! 不自动换行，stdout().flush() 将提示符立即写出，避免终端尚未看到提示程序就阻塞等待输入。
- trim() 去掉首尾空白与换行。/exit 和空行在调用模型前被处理。
- break 退出循环，continue 开始下一轮；match Result 决定输出回答还是提示错误。
- 一个 Client 在整个运行过程中复用；HTTP 连接复用并不等于会话历史。
- 每轮仍然发送 {"model": "...", "input": "当前问题", "store": false}，不会发送上一次消息或 response id。
- --trace 输出本轮请求 JSON 和真实 API 响应（可能包含隐私数据）。不输出 Authorization 请求头；不公开 API Key。离线模式仅输出请求和本地回显。
- 请求错误时返回到输入提示，不自动重试，也不承诺执行成功。

## 运行

在仓库根目录执行：

```sh
cargo run --manifest-path lessons/m02/Cargo.toml -- --demo --trace
```

输入任意两条消息，再输入 /exit。离线模式是本地回显，不具有模型推理能力，不需要 API Key，也没有模型 Token 消耗。首次编译依赖仍可能需要网络。

真实调用（macOS zsh）：

```sh
read -rs 'OPENAI_API_KEY?OpenAI API key: '; echo
export OPENAI_API_KEY
export OPENAI_MODEL=gpt-6-luna
cargo run --manifest-path lessons/m02/Cargo.toml -- --trace
unset OPENAI_API_KEY
```

模型名称可通过 OPENAI_MODEL 改为账号支持的其他模型。真实调用使用独立 API 额度；请勿分享原始请求/响应中的敏感内容。--trace 仅用于调试，可省略。

## 学习实验

1. 输入“我叫 Jojo”，再输入“我叫什么名字？”。先用 demo 观察两条独立请求 JSON；它只会回显，不会回答问题。
2. 用真实 API 重复实验。模型没有收到第一句话，不能可靠知道名字；个别猜测并不证明存在历史。以实际请求 JSON 为准。
3. 输入空行：没有请求；输入 /exit：退出；按 Ctrl-D（macOS）模拟 EOF：正常结束。
4. 观察 main 里的 loop 和 ask_model 的关系，理解为什么下一轮不会自动开始推理。

## 验证

```sh
cargo test --manifest-path lessons/m02/Cargo.toml
```

自动测试只运行离线 CLI：验证两个独立 JSON 请求、空行跳过、退出命令不会发给模型、EOF 正常退出。没有真实 API 测试，不会消耗 API Token。

## 局限与验收

M02 能持续交互，却没有多轮上下文。复用网络连接不会自动让模型记住对话。
阻塞式请求期间也不能继续输入并处理新任务；流式、异步在 M05 引入。
能解释 read_line、flush、break、continue，能区分交互循环和 Agent Loop，能从 trace 看出每次请求只有当前消息，即达到学习验收目标。

M03 由学员确认后开始，引入历史消息列表。保留 M01/M02 独立项目，不提前进行通用 Agent 引擎重构。
