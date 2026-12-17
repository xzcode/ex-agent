# M01：第一次与大语言模型通信

## 目标

理解 Rust 客户端与远程 LLM 的边界。只发送一次 HTTP POST、接收 JSON 并提取回答。本课没有 Agent Loop，没有聊天历史，没有工具调用。

## 原始协议

OpenAI Responses API：POST https://api.openai.com/v1/responses

请求头：Authorization: Bearer <API_KEY>，Content-Type: application/json。
请求体：

```json
{"model":"gpt-6-luna","input":"用一句话解释什么是 AI Agent。","store":false}
```

model 指定模型，input 是输入。store:false 禁用响应作为可供后续 API 检索的记录保存，不代表完全没有服务端数据保留。
模型可用性因账户而异，OPENAI_MODEL 可以覆盖默认值。

## 代码逐段理解

- Cargo.toml：reqwest 负责 HTTP 和 TLS，serde_json 负责构造/解析 JSON。二者不是模型 SDK。
- env::var：从环境变量读取密钥，不把密钥写入源代码。
- json!：构造 JSON 请求体。
- Client::builder：设置 HTTP 超时。本课使用阻塞式请求；M05 才引入异步与流式输出。
- post / bearer_auth / json / send：构造并发送 HTTP 请求。
- response.status / text：先记录 HTTP 状态码，再读取原始响应体。非 2xx 时停止。
- serde_json::from_str：将 JSON 文本解析为 Value。
- extract_text：遍历 output，选择 type=message，遍历 content，提取 type=output_text 的 text。其他输出项并不一定包含用户可见文本。
- usage：显示服务器报告的 token 使用情况。本课暂不计算价格。
- status：HTTP 成功不等于模型已经完成。非 completed 的响应不被当作成功答案。

## 运行（macOS / Linux）

在仓库根目录执行：

```sh
cargo --version
cargo run --manifest-path lessons/m01/Cargo.toml -- --demo
cargo test --manifest-path lessons/m01/Cargo.toml
```

首次 Cargo 构建需要下载依赖；demo 本身不会访问模型服务。demo JSON 和 token 数为人工编写的示例，不是真实响应。单元测试验证能忽略 reasoning 项并提取多个文本片段。

真实调用前，先在自己的终端安全设置 OPENAI_API_KEY（不要发到聊天或提交到 Git）。macOS 默认 zsh 可使用：

```sh
read -rs 'OPENAI_API_KEY?OpenAI API key: '; echo
export OPENAI_API_KEY
export OPENAI_MODEL=gpt-6-luna
cargo run --manifest-path lessons/m01/Cargo.toml -- "请用一句话解释什么是 AI Agent"
unset OPENAI_API_KEY
```

真实调用需要可访问的 API 项目和独立 API 计费/额度。输出会显示原始响应（可能包含敏感任务数据，请勿随意公开），但不显示密钥。

## 动手实验

1. 使用 --demo 观察 request、原始 response、Assistant、Usage 的区别。
2. 使用自己的 API Key 发送两次不同的短问题，比较 response id 与 usage。
3. 在本地把 OPENAI_MODEL 改为一个不存在的名字，观察 HTTP 错误处理，然后改回有效值。
4. 修改 demo fixture 的 output 数组，加入其他类型项，理解为什么不能假定 output[0] 就是回答。

## 局限与验收

每运行一次只执行一个模型请求；不会自动续接对话，不会执行工具，不会在任务完成前继续调用模型。
学习验收：能解释 model/input/Authorization 的作用；能从 output 数组中找到回答；能区分 HTTP 2xx 和 response.status；能说明本课为什么还不是 Agent。
M02 在学员确认后开始。

官方参考：
- https://developers.openai.com/api/reference/resources/responses/methods/create
- https://developers.openai.com/api/docs/models
