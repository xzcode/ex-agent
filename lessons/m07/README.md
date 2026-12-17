# M07：Tool Registry 工具注册中心

## 目标

从 M06 的单一 add 执行器演进为通用注册和分发机制。掌握 Trait、Box<dyn Tool>、HashMap、工具元数据和实际实现的关系。保持 Rust、原始 HTTP、SSE，不提前实现 M08 结果反馈、M09 Agent Loop 或通用引擎架构。

## 核心问题

如果每增加一个工具都修改主程序的 match 分支，声明和实际执行容易不一致。本课注册一次工具，同时得到描述和可执行实现。

```rust
pub trait Tool {
    fn definition(&self) -> ToolDefinition;
    fn execute(&self, args: &Value) -> ToolResult;
}
```

ToolResult = Result<Value, Box<dyn Error>>。使用 JSON Value 作为参数与返回值的统一边界，可以支持数字、字符串、对象等结果。

- ToolDefinition：name、description、input_schema，内部不采用 OpenAI 专属外层结构。
- RegisteredTool：缓存元数据及 Box<dyn Tool> 实现。
- ToolRegistry：HashMap<String, RegisteredTool>，按工具名称查找；同名注册拒绝，不覆盖旧工具。
- Box<dyn Tool>：装入不同大小/类型的工具对象；运行时按实际类型动态分发，'static 表示此处不保存短生命周期借用，不表示对象永远不释放。
- definitions()：返回已注册描述，按名称排序，避免 HashMap 随机遍历顺序影响观察。
- openai_definition()：将内部描述转换为 Responses API 的 type:function/parameters/strict。只是一个小转换函数，不是多模型架构。
- execute()：按名称查找 → JSON 字符串二次解析 → 验证参数 → 调用实际 Rust 实现 → 返回 JSON Value。

```rust
let mut registry = ToolRegistry::new();
registry.register(AddTool)?;
registry.register(MultiplyTool)?;
registry.register(UppercaseTool)?;

let wire_tools: Vec<Value> = registry.definitions()
    .into_iter().map(registry::openai_definition).collect();
// 每次请求使用同一组已注册工具定义。
```

添加第四个工具只需实现 Tool 并在初始化处注册，不需要修改核心执行分支。当前注册在启动时进行，不支持运行期动态加载外部插件。

## 参数验证

为了学习，不引入完整 JSON Schema 库。注册时仅接受明确受支持的子集：平面 object、所有字段 required、additionalProperties:false、integer（映射 i64）或 string 属性、可选 description。拒绝不支持的嵌套、范围、可选字段、数组等约束，而不是静默忽略。

调用时检查 JSON 对象、字段存在、类型、额外字段。整数运算使用 checked_add / checked_mul；uppercase 使用 Rust Unicode 大写转换。未知工具、同名注册、错误参数均被拒绝，实际实现不运行。Value 的 JSON 对象解析仍可能覆盖重复键；不是生产级通用验证器，也不是权限管理。工具由应用代码可信注册，没有 Shell、文件、网络等副作用。

## 运行

```sh
cargo run --manifest-path lessons/m07/Cargo.toml -- --demo --trace
```

输入 /tools 列出工具（不发模型请求）；输入 /tool 得到 300，/multiply 得到 42，/uppercase 得到 JSON 字符串 "RUST"。输入 /unknown-tool、/bad-tool、/tool-interrupt 观察拦截。离线模型事件和 usage 是虚构的，实际 Rust 工具执行是真实的；没有 API 调用。普通文字仍使用历史及回显。

真实模式：本地设置 OPENAI_API_KEY，可选 OPENAI_MODEL，再去掉 --demo；输入“请使用 multiply 工具计算 6×7”或“请用 uppercase 工具转换 Rust”。auto 允许模型选择直接回答；本课仍禁用并行调用，等待 response.completed 才执行。本地显示结果后停止工具轮次，不回传 function_call_output，不将未完成轮次写入历史。真实 API 可能收费，trace 包含敏感信息。

## 动手练习

尝试自己实现 SubtractTool：ToolDefinition 使用两个 integer；execute 使用 checked_sub 返回 JSON 数字；在 main 中 register。观察 /tools 和 trace 中自动出现 subtract，核心 registry.execute 不需要改动。再补测试直接验证注册与分发。

## 验证

```sh
cargo test --manifest-path lessons/m07/Cargo.toml
```

覆盖 SSE、完成状态、已注册工具动态分发、稳定定义、重复注册不覆盖、未知工具、参数验证在执行之前、未支持 Schema 拒绝、整数溢出、历史与断流。测试不访问模型 API，不证明真实模型会选择正确工具。

## 局限和下一课

同步工具接口、启动期注册、单次响应最多一个调用，未实现真实权限、并发、动态卸载、完整 Schema、厂商专用工具或结果反馈。M08 学习 call_id 和 function_call_output，保持模型通信与工具执行边界。M09 才引入自主循环。
