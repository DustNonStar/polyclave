# 跨等级归并与验收边界

2026-12-14 · [架构对照及四项决定](55-architecture-review.md) · [485 组逐项台账](54-cross-level-ledger.csv)

按分类快照和四级复核结论对账。534 个原编号 → 485 个主组，P0 21、P1 156、P2 211、Cut 97。每个主组只分配一个主要追踪位置，已有切片内归并不重复计算。

- **跨级合并** 29 组，含 84 个主组。**同级合并** 10 组，含 21 个主组。合并的是共同失效条件和修复责任。相同输入、授权或状态约束只定义一次，各入口仍须分别证明。
- 另有 375 个主组独立保留，包括“仅关联”列以及“关联核对”行中的全部条目。只有共同模块、平台或相近症状时共用验收准备，不认定根因相同。最后 5 项反证单列。
- R01–R84 是检索位置，不等于开发批次。以下“主要编号”才参与标明的合并。“仅关联”不能跟随主项自动关闭、提级或转为实施。暂缓、条件补证、UI 后置沿用原决定。D 编号为设计参照，设计没有直接覆盖的细节以验收列为建议。
- 以分批复核和新版决定为准。P0 见 [07](../../audits/batch8-9/closeout.md#审阅第-07-篇)，P1 见 [32](../../audits/batch8-9/closeout.md#审阅第-32-篇) 和 [33](../../audits/batch8-9/closeout.md#审阅第-33-篇)，P2 见 [50](../../audits/batch8-9/closeout.md#审阅第-50-篇)，Cut 见 [51](../../audits/batch8-9/closeout.md#审阅第-51-篇)。AGY 桌面登出另见 [17](../../audits/batch8-9/closeout.md#审阅第-17-篇)，不归因到厂商目录、迁移或额度查询。

| 索引 | 处理 | 主要编号 | 仅关联 | 设计参照、共因与分开验收的条件 |
|---|---|---|---|---|
| R01 授权来源 | 跨级合并 | P0 S3-C01、P2 S3-C25、P1 S1-C44、P1 S4-C09 | P2 S3-C26、P2 S4-C49、P1 S5a-C21 | [D02](../../specs/v5/02-roundtable.md) [D17](../../specs/v5/17-authorization.md) [D19](../../specs/v5/19-budget.md) 建票依据丢失行为主体。保留用户原话、转发者与派生建议；同一混合回合中仅真实授权片段生效。 |
| R02 恢复归属 | 关联核对 | P0 S3-C02、P1 S3-C04 | Cut S3-C48、Cut S4-C104、P2 S5a-C56、Cut S5a-C78、Cut S6-C66 | [D02](../../specs/v5/02-roundtable.md) [D17](../../specs/v5/17-authorization.md) 归属核对和推理配置冻结分别验收。跨项目拒绝，合法续会仍读旧议题；暂停旧入口和历史只读另验。 |
| R03 接受事实 | 跨级合并 | P0 S6-C01、P1 S1-C09 | P1 S1-C43、P1 S5a-C28、P2 S1-C11、P2 S1-C46、P1 S1-C48、P1 S6-C03、P1 S6-C04、P1 S6-C07、P1 S6-C08、P1 S6-C21、P2 S6-C44 | [D18](../../specs/v5/18-acceptance.md) [D15](../../specs/v5/15-memory-curation.md) 人工处置混入技术证据。操作者、已见版本和接受结果单记，备注不产生 R1、批准或已合入；界面改版后核对三种后续操作。 |
| R04 批准身份 | 关联核对 | P1 S2-C24、P2 S4-C82 | P1 S2-C23、P1 S6-C05、P1 S6-C06、P2 S6-C37 | [D08](../../specs/v5/08-merge.md) [D17](../../specs/v5/17-authorization.md) [D18](../../specs/v5/18-acceptance.md) 批准回执缺完整主体与候选绑定。旧页、旧请求不得批准新版本；正文冲突另测。 |
| R05 权限快照 | 跨级合并 | P0 S4-C01、P1 S4-C06、P1 S4-C07、P1 S4-C08 | P1 S4-C13、P2 S4-C68、P2 S6-C54 | [D09](../../specs/v5/09-mobile.md) [D21](../../specs/v5/21-tailcat.md) 设备入口未统一求当前有效角色和项目范围。受限设备不可自行扩权，默认同权仍核对审查者身份。 |
| R06 撤销生效 | 关联核对 | P0 S4-C02 | P1 S6-C15、P1 S6-C22、P2 S6-C53 | [D09](../../specs/v5/09-mobile.md) [D21](../../specs/v5/21-tailcat.md) 验证到订阅之间存在窗口。撤销前后新旧连接都必须失效；兑换、清空与旧票分别测。 |
| R07 身份凭证 | 关联核对 | P1 S4-C17、P1 S4-C24 | P2 S4-C45、Cut S4-C92 | [D09](../../specs/v5/09-mobile.md) [D17](../../specs/v5/17-authorization.md) [D21](../../specs/v5/21-tailcat.md) 凭证生命周期缺失效闭环。重复安装不留多份有效授权，回合材料单独按期清理。 |
| R08 联邦身份 | 跨级合并 | P0 S4-C05、P2 S4-C41 | P2 S4-C40、P2 S4-C43、Cut S4-C83、Cut S6-C67 | [D21](../../specs/v5/21-tailcat.md) [D17](../../specs/v5/17-authorization.md) 健康信号不足以证明节点身份。只验存活不能授权，联邦未启用时保持关闭，设备通道不继承节点权限。 |
| R09 远端准入 | 同级合并 | P1 S4-C15、P1 S5a-C26、P1 S5a-C27 | P1 S5a-C25、P2 S5a-C59、P2 S4-C42、Cut S4-C84 | [D17](../../specs/v5/17-authorization.md) [D19](../../specs/v5/19-budget.md) [D21](../../specs/v5/21-tailcat.md) 检查与预留未共同锁定撤销及容量。并发撤销不能复活节点；远端范围、重试归属和扣费单验。 |
| R10 消息与收据 | 关联核对 | P1 S5a-C09、P2 S5a-C40 | P1 S5a-C11、P1 S3-C14 | [D17](../../specs/v5/17-authorization.md) [D29](../../specs/v5/29-orchestration.md) 去重键未绑定完整输入。相同请求重放只记一次，内容变化拒绝复用；残缺收据可对账。 |
| R11 任务授权 | 跨级合并 | P1 S1-C42、P2 S7-C16 | P1 S4-C16、P1 S3-C13、P1 S1-C03、P2 S1-C19、Cut S3-C50、Cut S4-C101 | [D01](../../specs/v5/01-project.md) [D17](../../specs/v5/17-authorization.md) [D29](../../specs/v5/29-orchestration.md) 跨层约束发现过晚。派发前确认仓库、基线和范围，重试不扩大授权，报出具体阻塞。 |
| R12 仓库路径身份 | 关联核对 | P1 S4-C30、P2 S5a-C58 | P1 S3-C15 | [D01](../../specs/v5/01-project.md) [D04](../../specs/v5/04-workspace.md) 同一仓库存在不同表示。Windows 网络路径保存重开后保持身份，Unicode 边界另测。 |
| R13 范围匹配 | 跨级合并 | P0 S5a-C05、P2 S5a-C39 | Cut S5a-C75、P1 S5b-C25 | [D04](../../specs/v5/04-workspace.md) [D17](../../specs/v5/17-authorization.md) 路径规则与原生路径混用。组件、字面字符和重命名两端分别校验；工具缺路径证据不推断允许。 |
| R14 预算归属 | 关联核对 | P1 S1-C04、P2 S5a-C52 | P2 S1-C29、P2 S6-C40 | [D19](../../specs/v5/19-budget.md) [D29](../../specs/v5/29-orchestration.md) 总工单和局部票据额度不一致。按任务共享余量，超额由人决定；并发请求不能重复占用。 |
| R15 额度交接 | 关联核对 | P1 S7-C09、P2 S3-C45、P2 S3-C46 | P2 S3-C44、Cut S3-C58 | [D20](../../specs/v5/20-handoff.md) [D29](../../specs/v5/29-orchestration.md) 用量缺少可信账号、时效与交接依据。切号后旧读数不触发交接，耗尽时只续作一次。 |
| R16 准入补偿 | 关联核对 | P1 S5a-C07、P1 S5a-C08 | P1 S5a-C12、P2 S5a-C37 | [D07](../../specs/v5/07-scheduling.md) [D19](../../specs/v5/19-budget.md) 恢复与首次调度未共用容量和失败补偿。启动失败释放一次，终止后不得再启动。 |
| R17 取消权限 | 关联核对 | P1 S7-C07、P1 S4-C14 | P2 S4-C39、P1 S5a-C31 | [D19](../../specs/v5/19-budget.md) [D24](../../specs/v5/24-verification.md) 取消入口未统一到有效委托。仅管理自己派发的运行；取消中、已终止及不可撤回分别报告。 |
| R18 停服与重启 | 关联核对 | P1 S4-C21、P2 S4-C63 | P2 S4-C58、P1 S4-C36、P1 S4-C18、P2 S4-C60 | [D07](../../specs/v5/07-scheduling.md) [D20](../../specs/v5/20-handoff.md) 停服期间准入和后台任务生命周期不一致。停止收新任务，显式停服按原规则取消；崩溃重启先对账。 |
| R19 旧写入者 | 跨级合并 | P0 S5a-C02、P1 S5a-C13、P1 S5b-C15、P2 S5b-C40 | P1 S5b-C09、P1 S5b-C14 | [D07](../../specs/v5/07-scheduling.md) [D13](../../specs/v5/13-storage.md) [D20](../../specs/v5/20-handoff.md) 把没有观察到进程当作已退出。终止失败、重启或枚举异常均隔离旧代，确认前不复用。 |
| R20 进程树回收 | 关联核对 | P1 S5b-C11、P1 S5b-C12、P1 S4-C35、P2 S3-C38 | P1 S5b-C08、P1 S5b-C10、P1 S5b-C16 | [D07](../../specs/v5/07-scheduling.md) [D24](../../specs/v5/24-verification.md) 父进程退出不代表整组回收。正常、取消与异常均验子进程和输入泵；Windows Job 归属单验。 |
| R21 管道排空 | 关联核对 | P1 S3-C07、P1 S3-C08、P1 S5a-C14、P1 S6-C16 | — | [D07](../../specs/v5/07-scheduling.md) [D29](../../specs/v5/29-orchestration.md) 管道读写与退出相互等待。超量诊断继续排空，关闭输出后仍可取消；桌面子进程独立验收。 |
| R22 执行时限 | 关联核对 | P1 S2-C17、P1 S5b-C23 | P1 S3-C06、P2 S3-C42、P1 S5b-C24、P1 S7-C08 | [D07](../../specs/v5/07-scheduling.md) [D29](../../specs/v5/29-orchestration.md) 总期限未覆盖排队和读取。已有硬期限能结束，等待工具和无进展区分，不用静默触发模型心跳。 |
| R23 宿主环境 | 同级合并 | P0 S4-C04、P0 S5b-C03 | P2 S4-C79、P1 S7-C10、P2 S5b-C42、Cut S5b-C46 | [D22](../../specs/v5/22-worker-network.md) [D24](../../specs/v5/24-verification.md) 子进程继承超过任务所需的环境。一次性审查与 Worker 分别核对配置来源，Windows 入口验证等价。 |
| R24 厂商目录 | 跨级合并 | P0 S5b-C02、P0 S5b-C05、P2 S5b-C34 | P0 S5b-C04、P2 S5b-C39 | [D03](../../specs/v5/03-tools.md) [D20](../../specs/v5/20-handoff.md) [D22](../../specs/v5/22-worker-network.md) 授权资源的实际位置和可读范围不一致。无关资料不可读，合法登录可用；系统服务及空值含义须真机确认。 |
| R25 共享可写状态 | 跨级合并 | P1 S5b-C17、P2 S5b-C33 | P1 S5b-C18、Cut S5b-C43、Cut S5b-C45 | [D03](../../specs/v5/03-tools.md) [D20](../../specs/v5/20-handoff.md) [D24](../../specs/v5/24-verification.md) 共享可变目录导致跨回合串写。并发刷新互不覆盖，撤销后旧副本不再可用，不破坏日常登录。 |
| R26 私有副本 | 跨级合并 | P0 S5b-C01、P2 S5b-C38、P2 S4-C70 | — | [D13](../../specs/v5/13-storage.md) [D20](../../specs/v5/20-handoff.md) 宿主复制与复用前缺目录可信性证明。替换目录或权限异常时保留原件，拒绝危险写入。 |
| R27 受控Git | 跨级合并 | P0 S5a-C06、P1 S2-C34、P2 S2-C69 | Cut S5a-C76 | [D04](../../specs/v5/04-workspace.md) [D08](../../specs/v5/08-merge.md) Git 调用环境隔离不统一。各入口核对目标与配置；合成回归不能代替真实发布验证。 |
| R28 依赖准备 | 关联核对 | P0 S2-C02、P1 S7-C05 | P2 S2-C49、P2 S6-C57 | [D04](../../specs/v5/04-workspace.md) [D24](../../specs/v5/24-verification.md) 依赖复用缺可信来源与边界。只用锁文件一致且完整路径可信的依赖，环境不可用不能记成功。 |
| R29 开发端口 | 跨级合并 | P1 S5b-C21、P2 S5b-C28、P2 S5b-C30 | P2 S5b-C27、P2 S5b-C29、P2 S1-C12 | [D22](../../specs/v5/22-worker-network.md) [D24](../../specs/v5/24-verification.md) 端口声明、传递和监听不一致。只验证分配范围内的本次服务，区分冲突和环境阻断。 |
| R30 联网能力 | 关联核对 | P2 S5b-C31、P2 S5b-C32 | P2 S7-C25、P2 S5b-C35、Cut S5b-C55 | [D22](../../specs/v5/22-worker-network.md) [D03](../../specs/v5/03-tools.md) 可用能力与声明范围不符。默认允许任务联网，显式限定代理时不能悄悄放宽；外发权限分开。 |
| R31 输出脱敏 | 跨级合并 | P0 S3-C03、P2 S3-C22、P2 S5b-C36、P1 S2-C33、P2 S2-C37 | P2 S3-C39、P2 S6-C46 | [D04](../../specs/v5/04-workspace.md) [D17](../../specs/v5/17-authorization.md) [D29](../../specs/v5/29-orchestration.md) 不同出口过滤顺序不一。先跨片识别再截断，事件、错误、持久化与通知均不得漏出合成标记。 |
| R32 启动日志 | 关联核对 | Cut S4-C96 | P2 S1-C45、P2 S1-C32、P2 S4-C59 | [D17](../../specs/v5/17-authorization.md) [D21](../../specs/v5/21-tailcat.md) 诊断输出与保密约定脱节。手动和自动启动都只提示受控位置，路径和轮转另验。 |
| R33 外部内容信任 | 跨级合并 | P2 S2-C39、P2 S4-C46、P2 S4-C47、P1 S5a-C22 | P2 S1-C20、P2 S1-C21、P2 S2-C38 | [D03](../../specs/v5/03-tools.md) [D17](../../specs/v5/17-authorization.md) 外部数据混入高权限指令。评论、记忆和演进建议保留来源，不直接变成授权或重复唤醒。 |
| R34 通知投递 | 关联核对 | P2 S3-C23、P2 S4-C81 | P1 S3-C05、Cut S4-C85、P1 S6-C19、Cut S6-C68、Cut S3-C60 | [D09](../../specs/v5/09-mobile.md) [D17](../../specs/v5/17-authorization.md) 投递状态未逐渠道确认。失败只补失败端，目标地址最终校验独立保留，停用入口后置。 |
| R35 社区发布 | 关联核对 | P2 S4-C44、P1 S6-C18 | Cut S3-C49、Cut S6-C70 | [D09](../../specs/v5/09-mobile.md) [D17](../../specs/v5/17-authorization.md) 预览和正式授权需分离。保留草稿与历史，未明确目的地或未授权时不发送。 |
| R36 技能同步 | 跨级合并 | P1 S3-C12、P2 S3-C31 | P1 S5a-C33、Cut S6-C69 | [D03](../../specs/v5/03-tools.md) [D15](../../specs/v5/15-memory-curation.md) 目录、数据库及活动版本链不一致。冲突先拒绝，故障后能完整回滚，不删除用户文件。 |
| R37 工具契约 | 关联核对 | P2 S3-C30、P2 S4-C48 | P2 S7-C29、Cut S7-C33、P2 S3-C32、P2 S5b-C37 | [D03](../../specs/v5/03-tools.md) [D26](../../specs/v5/26-manager-task-access.md) 清单、角色和实际参数分散维护。按同一授权生成清单，必需项先载，调用端仍独立拒绝越权。 |
| R38 工具身份 | 跨级合并 | P1 S5b-C26、Cut S5b-C53 | P1 S3-C27、Cut S5b-C49 | [D03](../../specs/v5/03-tools.md) [D17](../../specs/v5/17-authorization.md) 新旧调用路径采用不同身份证据。真实厂商回放确认冲突不放行，不合并原生隔离的独立验收。 |
| R39 报告完整性 | 关联核对 | P2 S3-C35、P1 S5b-C06、P1 S7-C04 | P2 S1-C30、P2 S7-C12、P2 S4-C80 | [D04](../../specs/v5/04-workspace.md) [D24](../../specs/v5/24-verification.md) [D29](../../specs/v5/29-orchestration.md) 报告生成、传输、读取边界不一致。合法大报告可完整提交和续读，缺章节先反馈，重复分块不重入。 |
| R40 回答结束 | 关联核对 | P2 S3-C43、P2 S6-C28 | P2 S3-C24、P2 S3-C33、P2 S2-C70 | [D04](../../specs/v5/04-workspace.md) [D29](../../specs/v5/29-orchestration.md) 传输结束被误判为语义完成。截断、工具耗尽与正常答案分开；界面只消费权威状态。 |
| R41 读取上限 | 关联核对 | P1 S3-C17、P2 S3-C34、P2 S3-C36、P2 S3-C37、P2 S5a-C38 | P2 S4-C50、Cut S3-C61 | [D04](../../specs/v5/04-workspace.md) [D05](../../specs/v5/05-context.md) 限长发生在错误层级。按完整记录分页，偏移可继续，搜索和差异不完整时明确标记。 |
| R42 记忆版本 | 关联核对 | P0 S5a-C04 | P1 S5a-C23、P2 S5a-C42、Cut S5a-C69、Cut S3-C51、Cut S3-C59、Cut S7-C37 | [D14](../../specs/v5/14-memory.md) [D15](../../specs/v5/15-memory-curation.md) [D16](../../specs/v5/16-memory-retrieval.md) 替换时缺少旧项归属复核。旧版本不跨域覆盖，长期约束不被收据挤出；检索优化独立观察。 |
| R43 恢复输入 | 关联核对 | P1 S3-C10、P1 S3-C21、P2 S7-C23 | P2 S7-C13、P2 S7-C20、Cut S5b-C50、Cut S5b-C51、Cut S5b-C52 | [D05](../../specs/v5/05-context.md) [D20](../../specs/v5/20-handoff.md) 重放与当前输入缺少明确消费边界。重启不吞输入、不重复交付；历史压缩不能丢掉有效约束。 |
| R44 线程迁移 | 关联核对 | P1 S5b-C19、P1 S5b-C20、P2 S5a-C51 | P2 S4-C69、P1 S5b-C22、Cut S5b-C54 | [D05](../../specs/v5/05-context.md) [D20](../../specs/v5/20-handoff.md) 迁移标记与实际线程清单不一致。空清单、并发和重启均可重试，恢复归属按配置验证。 |
| R45 模型与配置 | 同级合并 | P2 S4-C52、P2 S5a-C60 | P1 S3-C20、P2 S3-C28、P2 S3-C40、P2 S4-C71、P2 S6-C43、Cut S4-C103、P2 S7-C24 | [D01](../../specs/v5/01-project.md) [D20](../../specs/v5/20-handoff.md) [D29](../../specs/v5/29-orchestration.md) 厂商归属依赖推断。显式配置优先，真实异构按实际厂商；升级保留既有选择。 |
| R46 负责人路由 | 关联核对 | P1 S3-C19、P2 S7-C14、P2 S5a-C65 | Cut S5a-C72、P2 S4-C76、Cut S3-C52 | [D01](../../specs/v5/01-project.md) [D12](../../specs/v5/12-review.md) [D26](../../specs/v5/26-manager-task-access.md) 角色查询未按有效责任绑定。只读当前范围，换人即失效，两段咨询保留独立回答。 |
| R47 返工升级 | 同级合并 | P2 S2-C45、P2 S2-C47 | P2 S2-C48、P2 S2-C50、P2 S2-C51 | [D12](../../specs/v5/12-review.md) [D19](../../specs/v5/19-budget.md) [D26](../../specs/v5/26-manager-task-access.md) 普通返工与负责人修正计数混用。两轮后有条件一次修正，缺席走替补再交 Hub，不自动增额。 |
| R48 审查覆盖 | 跨级合并 | P1 S1-C07、P2 S7-C17、P1 S2-C13、P2 S2-C46 | P1 S2-C22、P2 S2-C54、P2 S2-C56、P2 S7-C21、Cut S7-C38 | [D06](../../specs/v5/06-fast-track.md) [D12](../../specs/v5/12-review.md) [D28](../../specs/v5/28-review-sampling.md) [D29](../../specs/v5/29-orchestration.md) 审查没有绑定最终风险与版本。返工重算席位，新增风险完整审查，符合条件时仅复核增量。 |
| R49 审查策略 | 跨级合并 | P1 S4-C12、P2 S5a-C62 | P1 S4-C11、Cut S4-C91、Cut S5a-C74、P2 S1-C23 | [D08](../../specs/v5/08-merge.md) [D12](../../specs/v5/12-review.md) 策略部分更新和入口执行不一致。未提交字段不改变，单 Run 不得降低要求。 |
| R50 审查证据 | 关联核对 | P2 S4-C51、P2 S4-C53、P2 S2-C44 | P1 S7-C06、P2 S7-C26 | [D12](../../specs/v5/12-review.md) [D24](../../specs/v5/24-verification.md) [D29](../../specs/v5/29-orchestration.md) 读取异常与环境限制混入业务结论。绑定阶段和来源，明确未核验项，错误文本不作授权依据。 |
| R51 宿主检查 | 关联核对 | Cut S4-C89 | Cut S1-C41、P1 S2-C12、P2 S7-C18、P2 S1-C47、Cut S2-C57、Cut S2-C59、Cut S2-C63、Cut S2-C64、P2 S5a-C64、Cut S5a-C77、P2 S7-C27 | [D08](../../specs/v5/08-merge.md) [D24](../../specs/v5/24-verification.md) [D25](../../specs/v5/25-verification-contract.md) 检查缺口未沿入口传到最终结果。必需项缺失不能放行，脚本任一失败非零，旧配置和浏览器检查各自验收。 |
| R52 CI判定 | 同级合并 | P1 S2-C20、P1 S2-C21 | Cut S2-C66、Cut S6-C58 | [D08](../../specs/v5/08-merge.md) [D29](../../specs/v5/29-orchestration.md) 同候选的检查来源收集不完整。覆盖传统状态、晚到结果与分支保护，默认 A、可选 B 对未知都等待。 |
| R53 合并前复核 | 跨级合并 | P1 S2-C18、P2 S4-C65、P2 S5a-C54 | P1 S2-C32、Cut S2-C58、Cut S4-C102 | [D08](../../specs/v5/08-merge.md) [D17](../../specs/v5/17-authorization.md) 布防或恢复前未重新绑定目标与版本。目标移动、重放或历史批准均不能越过最终核对。 |
| R54 暂停互斥 | 跨级合并 | P1 S2-C06、P1 S4-C34、P2 S4-C66、P2 S2-C71 | P1 S2-C08 | [D08](../../specs/v5/08-merge.md) [D18](../../specs/v5/18-acceptance.md) 暂停、合并和观察缺统一顺序。恢复后才能批准，旧响应不得回退终态或重复收尾。 |
| R55 撤销对账 | 同级合并 | P1 S2-C03、P1 S2-C04 | P1 S2-C07、P1 S2-C09、P1 S2-C10 | [D08](../../specs/v5/08-merge.md) 请求状态与远端事实未持续对账。撤销未确认仍跟踪，重启后确认关闭、放弃或待批各自结果。 |
| R56 交付事实 | 跨级合并 | P1 S2-C05、P2 S2-C14 | P1 S2-C19、P1 S2-C11、Cut S4-C98、P1 S6-C09 | [D01](../../specs/v5/01-project.md) [D08](../../specs/v5/08-merge.md) [D18](../../specs/v5/18-acceptance.md) 把请求成功或分支就绪当成目标集成。按任务交付目标验证真实提交及执行者，本地不触发远端。 |
| R57 结算恢复 | 跨级合并 | P1 S2-C26、P1 S4-C33、P2 S5a-C36 | P1 S5a-C10、P2 S5a-C53、P2 S4-C64、Cut S4-C100 | [D08](../../specs/v5/08-merge.md) [D13](../../specs/v5/13-storage.md) 外部副作用与门禁记录不原子。崩溃后先核对引用再推进，收尾失败可重试不重合。 |
| R58 关票条件 | 跨级合并 | P1 S4-C10、P2 S5a-C55 | P1 S7-C03、P2 S5a-C61 | [D01](../../specs/v5/01-project.md) [D08](../../specs/v5/08-merge.md) [D18](../../specs/v5/18-acceptance.md) 入口绕过未完工作核对。待处置 Run 不自动关票，持久化后通知，中断可追踪。 |
| R59 SCM请求 | 跨级合并 | P1 S2-C35、P2 S2-C36 | Cut S4-C94、P1 S2-C16 | [D08](../../specs/v5/08-merge.md) [D17](../../specs/v5/17-authorization.md) 路径段和查询字段未按类型构造。合法名称不串目标，异常字段不发请求，截止时间独立验证。 |
| R60 观察连续性 | 关联核对 | P1 S2-C15、P2 S2-C41、P2 S2-C42 | P2 S2-C40、P2 S2-C43、P2 S4-C67 | [D08](../../specs/v5/08-merge.md) [D09](../../specs/v5/09-mobile.md) 一条失败或等待会截断其余观察。分页不中断，恢复仅补缺失事件，轮换后重新对账。 |
| R61 发布内容 | 关联核对 | P2 S4-C77、P2 S4-C78 | P1 S5a-C29 | [D08](../../specs/v5/08-merge.md) [D17](../../specs/v5/17-authorization.md) 发送正文缺最终来源和内容核对。与真实候选一致才发布，异常保留草稿，提交身份前置核验。 |
| R62 清理证明 | 跨级合并 | P0 S2-C01、P1 S2-C30、P2 S5a-C35 | P2 S2-C31、Cut S2-C61、Cut S2-C62、P2 S5a-C34 | [D12](../../specs/v5/12-review.md) [D13](../../specs/v5/13-storage.md) 删除前缺真实交付证明。多父独有内容、目标变化或旧回填未知时保留对应引用；已证明者独立清理。 |
| R63 工作区所有权 | 跨级合并 | P0 S5a-C01、P1 S5a-C30、P1 S2-C28 | P1 S4-C29、Cut S5a-C71、Cut S5b-C48、Cut S3-C63 | [D13](../../specs/v5/13-storage.md) [D24](../../specs/v5/24-verification.md) 清扫与创建不共享归属证据。只回收本次注册资源，不跟随意外替换路径，重启仍能对账。 |
| R64 恢复保留 | 同级合并 | P1 S2-C27、P1 S2-C29 | P2 S5a-C45 | [D13](../../specs/v5/13-storage.md) [D20](../../specs/v5/20-handoff.md) 可重试任务的基线被提前纳入回收。到期先查状态和可恢复性，唯一未交付成果转待确认。 |
| R65 清理回执 | 跨级合并 | P1 S2-C25、P2 S5a-C57 | P2 S2-C53、P2 S2-C55、Cut S2-C60 | [D13](../../specs/v5/13-storage.md) 清理进度被总状态覆盖。按对象保留失败与旧字段，只重试未完成部分。 |
| R66 项目删除 | 跨级合并 | P1 S4-C26、P1 S4-C27、P2 S5a-C48 | P1 S4-C28 | [D13](../../specs/v5/13-storage.md) [D21](../../specs/v5/21-tailcat.md) 删除未统一核对活动关系与后续清理。先冻结新写入，重启恢复待办，不误删全局共享内容。 |
| R67 数据库升级 | 关联核对 | P0 S5a-C03、P2 S5a-C50 | P2 S5a-C49、P2 S5a-C63、P2 S5a-C67 | [D13](../../specs/v5/13-storage.md) [D17](../../specs/v5/17-authorization.md) 旧库重建缺少语义校验与恢复点。迁移保留只读标志，失败可恢复，异常结构不扩大支持范围。 |
| R68 存储可用性 | 关联核对 | P1 S5a-C32 | P2 S5a-C43、P2 S5a-C46、P2 S5a-C47、P2 S4-C62 | [D07](../../specs/v5/07-scheduling.md) [D13](../../specs/v5/13-storage.md) 写线程退出不能继续服务。请求明确失败并可恢复，性能优化等实际瓶颈。 |
| R69 服务就绪 | 关联核对 | P1 S4-C19、P2 S7-C19 | P1 S4-C20、P1 S4-C25、P2 S6-C51、Cut S4-C90、P2 S6-C52 | [D09](../../specs/v5/09-mobile.md) [D21](../../specs/v5/21-tailcat.md) Windows 首启共享冲突需同一并发样本判因。就绪、端口和服务刷新分别测试，不能从共享锁推断路径根因。 |
| R70 配置安装 | 同级合并 | P1 S4-C23、P1 S7-C11 | Cut S4-C97 | [D03](../../specs/v5/03-tools.md) [D21](../../specs/v5/21-tailcat.md) 配置写入没有保全已有结构。数组表、重复安装和跨平台设置都不覆盖未知内容。 |
| R71 等待结果 | 关联核对 | P1 S4-C22 | Cut S4-C88、P2 S4-C57、Cut S4-C87、Cut S4-C86 | [D07](../../specs/v5/07-scheduling.md) [D19](../../specs/v5/19-budget.md) 等待结束未保留未观察状态。多批轮转不遗漏，旧服务回退可取消，超时不报成功。 |
| R72 事件恢复 | 关联核对 | P1 S5a-C15、P1 S6-C14、P1 S6-C20 | P2 S6-C24、P2 S6-C25 | [D09](../../specs/v5/09-mobile.md) [D29](../../specs/v5/29-orchestration.md) 订阅与快照没有连续位置。断线恢复后新事件可见，空窗强制重同步，在线标志可核验。 |
| R73 发布产物 | 关联核对 | P1 S4-C38、P1 S6-C17 | P2 S4-C61、P2 S6-C48、P2 S6-C49、P2 S6-C56、Cut S6-C75、Cut S4-C99 | [D09](../../specs/v5/09-mobile.md) [D24](../../specs/v5/24-verification.md) 实际加载资源缺候选验证。正式包不得回退到占位页或启动目录，原生桌面与 CLI 生命周期单验。 |
| R74 隐私检查 | 关联核对 | P1 S4-C37、P2 S4-C73 | P1 S3-C16 | [D17](../../specs/v5/17-authorization.md) [D24](../../specs/v5/24-verification.md) 基线无效或输入覆盖不完整。缺基线不能报清洁，误拒用合成资料回归。 |
| R75 错误映射 | 关联核对 | P2 S4-C56、Cut S2-C67 | Cut S4-C93 | [D04](../../specs/v5/04-workspace.md) [D29](../../specs/v5/29-orchestration.md) 不同错误不能折成同一成功或重试结论。共享格式时保留原因与公开边界。 |
| R76 计量证据 | 同级合并 | P2 S1-C31、P2 S7-C30 | P2 S3-C41、P2 S7-C28、P2 S4-C74 | [D10](../../specs/v5/10-benchmark.md) [D28](../../specs/v5/28-review-sampling.md) [D29](../../specs/v5/29-orchestration.md) 干预统计缺统一来源。工具、模型、人工分别计量，不以估算替代真实节省。 |
| R77 会话视图 | 跨级合并 | P1 S6-C11、P1 S6-C12、P1 S6-C13、P2 S6-C47 | P1 S6-C02、P2 S6-C42 | [D05](../../specs/v5/05-context.md) [D27](../../specs/v5/27-ui-schedule.md) 异步结果缺会话或草稿版本。切换、撤回和换语言后旧响应不能覆盖新输入。 |
| R78 状态呈现 | 关联核对 | P2 S6-C39、P2 S6-C41 | P2 S6-C23、P2 S6-C34、P2 S6-C38、P2 S6-C45、Cut S6-C60、Cut S6-C62 | [D09](../../specs/v5/09-mobile.md) [D27](../../specs/v5/27-ui-schedule.md) 展示过滤口径不统一。旧开放任务可找到，计数和宿主事实一致，未知值不误报。 |
| R79 界面开销 | 关联核对 | P2 S6-C26、P2 S6-C29、P2 S6-C30 | P2 S6-C27、Cut S6-C71、Cut S6-C73 | [D05](../../specs/v5/05-context.md) [D27](../../specs/v5/27-ui-schedule.md) 刷新生命周期重复。重做时验证卸载、后台通知及按需刷新，先测再优化。 |
| R80 交互与布局 | 关联核对 | P2 S6-C31、P2 S6-C36 | P2 S6-C32、P2 S6-C33、P2 S6-C35、P2 S6-C50、P2 S6-C55、Cut S6-C59、Cut S6-C63、Cut S6-C64、Cut S6-C65、Cut S6-C74 | [D09](../../specs/v5/09-mobile.md) [D27](../../specs/v5/27-ui-schedule.md) 尺寸和输入适配缺统一验收。按新交互验证手机、桌面、双语、键盘与内容安全。 |
| R81 操作说明 | 关联核对 | P2 S1-C13、P2 S1-C14、P2 S1-C16 | P2 S1-C15、P2 S1-C33、P2 S1-C34、P2 S1-C35、P2 S7-C22 | [D01](../../specs/v5/01-project.md) [D11](../../specs/v5/11-decisions.md) 使用说明与实际版本脱节。按同一候选校验启动命令和目录，历史审计保留原文。 |
| R82 角色手册 | 同级合并 | P2 S1-C18、P2 S1-C37 | P2 S1-C26、Cut S1-C38、Cut S1-C39、Cut S5a-C70、Cut S5b-C44 | [D01](../../specs/v5/01-project.md) [D12](../../specs/v5/12-review.md) 不同工作流的合并人与写入职责混列。主流程和可选路径分写，保留独立审查。 |
| R83 接口兼容 | 关联核对 | Cut S3-C53 | Cut S3-C54、Cut S3-C55、Cut S3-C62、Cut S5b-C47、Cut S7-C40、Cut S3-C56、Cut S3-C57、Cut S5a-C73、P2 S5b-C41 | [D03](../../specs/v5/03-tools.md) [D05](../../specs/v5/05-context.md) 公开面使用证据有限。保留对外兼容，测试名称和内部包装仅在随改时整理。 |
| R84 反证归档 | 反证 | P1 S3-C11 | Cut S2-C68、Cut S4-C95、Cut S6-C61、Cut S6-C72 | [D05](../../specs/v5/05-context.md) [D27](../../specs/v5/27-ui-schedule.md) 五项均不派修复。保留原反证，仅在版本改变且出现新事实时按原编号重开。 |
