# M54：模型档位与上下文用量

基于 M53 提交 a8cdbea072a034a26d51808c3bdce993a4c96984，沿用 rc.5 候选版本号；不修改已发行标签。

- 宿主可在 OpenAI Responses 的命名连接中显式设置 reasoning_effort：none、minimal、low、medium、high、xhigh、max。模型是否接受某档位由宿主配置和服务商实际响应决定；未配置时不发送 reasoning 字段，其他 provider 不接受此配置。参考 OpenAI Responses API 文档：https://developers.openai.com/api/reference/resources/responses/methods/create
- 客户端只列出宿主已经允许的连接与档位；同模型的命名连接可通过输入区档位选择器切换。连接可能具有不同的宿主路由，因此明确显示连接 ID。既有会话仍绑定原连接，选择其他档位须确认新建会话，沿用原草稿但不自动提交。
- ContextPrepared v2 事件向后兼容地增加实际规划窗口和输出预留预算。占用率指保守估算输入量／可用规划输入预算，不是模型的精确分词数，也不是供应商真实窗口。旧事件或未配置窗口不显示猜测百分比。
- 用量视图仅限本轮 run；最近一次请求按 step/attempt 区分，不累计流式重复快照。缓存与推理 Token 是子集。累计用量采用服务端 RunReport，并明确标注未报告/中断造成的不完整状态。
- 测试：84 项前端单测、18 项 Rust 定向测试及 2 项 Web 打包门禁测试已通过；完整真实服务浏览器预验收包含实际本地 Responses 请求和档位验证。模型夹具并非外部付费模型服务。
- 本地预验收与正式同提交多平台 CI、发布及第三方模型验收分开记录。

本地联合预验收：本轮源码编译的 Rust Service/Worker 与本轮 Web 工作树完成 21/21 真实服务浏览器流程，12 张原始截图通过摘要检查。新增模型档位用例通过本机 OpenAI Responses 协议夹具确认 low/high 均由适配器写入实际 HTTP 请求、两会话保持各自绑定、原草稿保留、ContextPrepared 规划元数据一致、报告 Token 数值为 123/45/168、手机用量查看可达。未使用外部模型账号或付费请求。本轮另通过 84/84 Web 单测、18/18 Rust 定向测试及 2/2 Web 打包专项测试；正式同提交跨平台 CI 和发布仍需独立验收。
