# Polyclave v5　架构与执行优化设计集

2026-12-25 · [目标授权、工具投入与隔离探索](11-decisions.md#goal-tools) · 成品设计，实施另批。

2026-12-24 · 阶段 2.5 待收尾 · [六项决定](11-decisions.md) · [结算](40-delivery-recovery.md) · [事件与运行版本](50-durable-execution.md) · [审查与验证](28-review-sampling.md) · [外部干预统计](52-evidence-and-efficiency.md) · [路线与验收](../../plans/v5/58-roadmap.md)。以下保留历史设计记录。

2026-12-22 04:00-05:00 · 第四轮评审结束 · [用户决定](11-decisions.md#第四轮评审后的决定) · [首版代码健康](28-review-sampling.md) · [分账预算](19-budget.md) · [维护效果与通知](43-resource-management.md) · [构建缓存](13-storage.md) · [逐张集成](08-merge.md) · [验收触发](34-manager-acceptance.md) · [路线](../../plans/v5/58-roadmap.md)。集中设计评审结束，恢复按阶段开发。

2026-12-22 03:02-05:00 · 基线 `f377dee7` · [阶段交付](08-merge.md) · [磁盘上限](13-storage.md) · [阶段授权](17-authorization.md) · [共享预算](19-budget.md) · [无人值守](43-resource-management.md) · [职责与回执](50-durable-execution.md) · [阶段简报](54-project-documents.md)（设计目标，新增能力待实现和验证）。

2026-12-22 02:26-05:00 · 单仓自主交付优先 · [五阶段路线](../../plans/v5/58-roadmap.md) · [主控恢复](05-context.md) · [速度选择](32-task-workflows.md) · [流程与风险](39-workflows-and-mail.md) · [共享执行](50-durable-execution.md) · [代码健康](28-review-sampling.md) · [成本归因](10-benchmark.md)。本次只更新设计。

2026-12-22 00:01-05:00 · 第十一轮 · 基线 `95fd452b` · [执行依赖](37-host-autonomous-scheduling.md) · [联合交付](40-delivery-recovery.md) · [恢复与职责移交](50-durable-execution.md) · [53 项独立台账](../../plans/v5/59-audit.md)。本次更新设计和旧口径，未交付运行能力。

[本轮设计复核与处置](../../audits/batch8-9/design-review-disposition.md) · [六项用户决定](11-decisions.md#设计复核后的六项决定)

## 如何判读实施状态

原始日期标明文档或路线的起点。决定日期记录用户确认的时间，设计核对日期对应当时检查的代码基线。补充方案时另记修订时间、范围和状态，保留原决定日期。新修订按本地时间记录到分钟，附 UTC 偏移。历史记录只有日期时不推算时分，精确提交时间可查 Git。

每篇开头标注设计范围、核对日期、基线、已有证据与待验范围。基线指本次文档核对的仓库版本，不代表该版本通过所有功能测试。未列实证的能力按待验处理。分篇中的用户决定定义方向，字段、阈值与实施建议按各节标识处理。旧快照与被取代的步骤仅供追溯。

交付时更新对应篇首，写明代码提交、平台、入口、测试或 Run 证据和未验条件。修改决定时写明替代关系，同步主规范、路线与模块表。当前任务只查 NEXT.md 和 HANDOFF.md。2026-12-19 同步取代逐 Run 唤醒、强制全走 PR 和 M4 重复盲评的旧要求。选型统一按 [D32 §3](32-task-workflows.md)。

## 按工作查阅

[主规范](../2026-11-26-polyclave-v5-rust-design.md) · [路线与台账](../../plans/v5/README.md) · [角色清单](../../../lessons/README.md) · [当前委托](../../../../NEXT.md)

| 工作 | 先读 | 核心约束 |
|---|---|---|
| 自适应资源管理 | [D43 自适应资源管理](43-resource-management.md) | 均衡默认，进程与长期状态分离 |
| 原生入口与用量 | [D44 原生入口与用量](44-native-events.md) | 指定模型可自动选入口，原生计量优先 |
| 事件自动化与上下文 | [D45 事件自动化与上下文](45-hooks-and-context.md) | 规则与脚本分权，长结果按需展开 |
| 探索分支与记事本 | [D46 探索分支与记事本](46-conversation-branches.md) | 结论与文档变更回传，记事本增量续接 |
| 审查流水线 | [D47 宿主审查与项目规则](47-review-pipeline.md) | 必要阶段、风险增席、覆盖与反馈 |
| 第十轮 · 2026-12-21 22:28-05:00 | [D10 交付投入](10-benchmark.md) · [D37 复杂度](37-host-autonomous-scheduling.md) · [D39 选用](39-workflows-and-mail.md) · [D52 偏好与分析](52-evidence-and-efficiency.md) | 原生用量与人工分列，四档默认均衡，Decision 2 可选旁路，实验待验 |
| 第九轮 · 2026-12-21 22:17-05:00 | [执行与授权](50-durable-execution.md) · [证据](52-evidence-and-efficiency.md) · [资料](54-project-documents.md) · [插件](53-verification-levels.md) · [资源](43-resource-management.md) · [独立审查](47-review-pipeline.md) · [验收环境](34-manager-acceptance.md) | 复用底层能力，各角色独立判定。产品目标待验 |
| 第八轮 · 2026-12-21 21:29-05:00 | [D10 真实任务对照](10-benchmark.md) · [D39 模板与协作](39-workflows-and-mail.md) · [D50 步骤恢复](50-durable-execution.md) · [D52 宿主核验](52-evidence-and-efficiency.md) · [D09 移动管理](09-mobile.md) | 个人模板、关联任务订阅、原报告和事实分列、按依赖恢复与跨端续接。待验 |
| 第七轮 · 2026-12-21 21:22-05:00 | [D54 项目资料与规范](54-project-documents.md) · [D55 文件访问与资源](55-file-access.md) | 授权内共同维护、OpenSpec 只读兼容、就地执行、[完整恢复点](51-mesh-standby.md)。待验 |
| 第六轮 · 2026-12-21 14:07-05:00 | [D53 关键行为契约、分级验证与按需插件](53-verification-levels.md) | I1–I3 先试点，验证与 LSP 共享管理、分开授权。待验 |
| 第五轮 · 2026-12-21 13:55-05:00 | [D52 证据复用、上下文与开发效率](52-evidence-and-efficiency.md)、[D05 空闲压缩](05-context.md) | 原生优先、受控改进与项目偏好。待实施验证 |
| 第四轮 · 2026-12-21 13:21-05:00 | [D50](50-durable-execution.md) 持久执行与阶段授权、[D51](51-mesh-standby.md) 可选 Mesh | 一份事件历史，按需唤醒，人工接管、自动回切。待实施验证 |
| 多模型协作 | [D49 方案责任与交付成本](49-model-collaboration.md) | 前期交叉验证、实施咨询、异构验证、末期手动试验 |
| 客户端与界面 | [D48 事件恢复与界面验收](48-client-events-and-ui.md) | 内部事件、引用与批准、设计交付与原生检查 |
| 工作流模板与协作邮箱 | [D39 工作流模板与协作邮箱](39-workflows-and-mail.md) | Hub 自动选择，模板不得削弱验证，协作按工单授权 |
| 交付恢复与 CI 返工 | [D40 交付恢复与 CI 返工](40-delivery-recovery.md) | 区分受理、成果与合入，外部结果未知先对账 |
| 主控时间线与变更反馈 | [D41 主控时间线与变更反馈](41-timeline-and-feedback.md) | 跨设备恢复，批注绑定原版，阅读不唤醒模型 |
| 项目工作区与地图 | [D42 项目工作区与地图](42-project-workspace.md) | 主控对话优先，单一项目导航，右侧按需展开 |
| 代码智能与并行影响分析 | [38](38-code-intelligence.md)、[04](04-workspace.md)、[37](37-host-autonomous-scheduling.md) | 派发前分析，按 Attempt 隔离，代码关系仅作依赖与复审证据 |
| 三种主控模式与统一交接 | [36](36-hub-control-modes.md)、[35](35-external-reviewer.md) | 长期支持内部/外部/混合主控；单主控互斥；10 项结构化交接包与无历史兜底 |
| 宿主自动调度与确定性执行 | [37](37-host-autonomous-scheduling.md)、[07](07-scheduling.md) | 主控定计划，宿主按 DAG 与状态机确定性推进，不冗余唤醒；严守审批与预算边界 |
| 外部规划与合并审查 | [35](35-external-reviewer.md)、[36](36-hub-control-modes.md) | 外部主控直接派单，优先补齐宿主检查、CI 与受控交付；本地通知加游标增量读取 |
| 主控等待与唤醒 | [07](07-scheduling.md)、[19](19-budget.md)、[37](37-host-autonomous-scheduling.md) | 单项即时入账，同工单并行任务收齐后汇总，按需唤醒，需要介入时提前通知 |
| Manager 功能验收 | [34](34-manager-acceptance.md)、[33](33-native-capabilities.md) | 对照设计操作真实软件，验收时默认完全访问，结束恢复普通权限 |
| 工作流与验收 | [32](32-task-workflows.md)、[29](29-orchestration.md) | 按类型加载必要资源，核实问题归属与真实路径，按需盲评 |
| 原生能力与蜂群 | [33](33-native-capabilities.md)、[07](07-scheduling.md)、[19](19-budget.md) | 分入口验证，区分外层 Run、内部任务和共享额度 |
| 接入 MiniMax | [31](31-minimax.md)、[20](20-handoff.md) | 文本、原生线程、编程权限和实际计费分别验证 |
| 统一项目与记忆 | [30](30-project-identity.md)、[14](14-memory.md)、[16](16-memory-retrieval.md) | 同目录异名可归一，外部历史只读授权，保持来源 |
| 派发与接手 | [17](17-authorization.md)、[19](19-budget.md)、[26](26-manager-task-access.md) | 工单预算共享，逐仓授权，责任变更后及时失效 |
| 审查、验证与合并 | [06](06-fast-track.md)、[08](08-merge.md)、[12](12-review.md)、[18](18-acceptance.md)、[24](24-verification.md) | 每条证据绑定真实候选，分别认定核验、批准与交付 |
| 恢复与删除 | [13](13-storage.md)、[21](21-tailcat.md) | 保护唯一成果，核对旧写入者和当前权限 |
| 评估与排期 | [23](23-review-tradeoffs.md)、[27](27-ui-schedule.md)、[28](28-review-sampling.md) | 按风险和收益收敛，功能优先，额外抽检默认关闭 |

## 分篇与决定沿革

2026-12-21 12:21-05:00 · 第三轮 · [D38 统一代码智能](38-code-intelligence.md) 采用按需安装与加载的语言插件、增量仓库地图、关键行为契约与风险驱动的临时组合验证。Agent、调度、审查和项目架构图共用授权代码事实。

2026-12-21 11:49-05:00 · [D37 §9](37-host-autonomous-scheduling.md) 分开决策评分与生成草稿，均可关闭。Gemini Decision 2 为首个评估对象，不改变 D32 选型或自动授予外发、计费权限。

2026-12-21 11:41-05:00 · 补充调研 34–48 · [D49](49-model-collaboration.md)。沿用 D32，M19 候选竞争和模型对照均需用户手动开启。

2026-12-21 09:24-05:00 · 第二轮竞品对照 · [D43 自适应资源管理](43-resource-management.md) · [D44 原生入口与用量](44-native-events.md) · [D45 事件自动化与上下文](45-hooks-and-context.md) · [D46 探索分支与记事本](46-conversation-branches.md)。仅更新设计，代码地图留第三轮细化。

2026-12-21 07:51-05:00 · 第一轮竞品对照 · [D39 工作流模板与协作邮箱](39-workflows-and-mail.md) · [D40 交付恢复与 CI 返工](40-delivery-recovery.md) · [D41 主控时间线与变更反馈](41-timeline-and-feedback.md) · [D42 项目工作区与地图](42-project-workspace.md)。宿主功能全部完成并验收后，用 OpenPencil 绘制具体 UI 并评审，再实现和实测新界面。

2026-12-20 05:45（UTC−05:00） · [D38 代码智能服务与多 Agent 协同分析](38-code-intelligence.md) · Rust 起步，衔接 D37 §8 动态依赖。D37 §9 低成本辅助模型可选，语义查询不依赖该模型。

2026-12-20 05:20（UTC−05:00） · [D36 三种主控模式与统一交接](36-hub-control-modes.md) · [D37 宿主自动调度与确定性执行引擎](37-host-autonomous-scheduling.md) · 同步修订 [D35](35-external-reviewer.md)。当时用户确认 Gemini App Neon 接管并恢复开发（该授权已结束，现按 [NEXT](../../../../NEXT.md) 暂停），确立内部/外部/混合三种长期主控模式与宿主自动调度架构，暂缓 App 原生 Hub 适配器（保留 M09），不做 Gmail 自动唤醒与单独额度实验。

2026-12-20 04:57（UTC−05:00） · [D35 外部接管与宿主交付](35-external-reviewer.md) · 05:02 修订，Neon 先接手，再核验 App 直连 Hub。五批完善自动化。

2026-12-19 20:05（UTC−05:00） · [D28 执行失败分析与效率对照](28-review-sampling.md) · 设计参考。补充宿主预检、证据清单、失败归因、规则评估和分组统计。M05、M19 排期不变。

2026-12-18 已确认　[Manager 交互式功能验收](34-manager-acceptance.md) · [原生能力优先原则](33-native-capabilities.md)

[33 · 原生能力与多层并发](33-native-capabilities.md) · [32 · 任务工作流与验收](32-task-workflows.md) · [31 · MiniMax Code 接入与验证](31-minimax.md) · [30 · 跨 Agent 项目识别与会话归集](30-project-identity.md)

2026-12-14 已确认　[直改免独立模型复审](06-fast-track.md) · [用户委托 Hub 解除重大标记](17-authorization.md) · [关联组批准齐全后合并](08-merge.md) · [取消成果默认保留 7 天](13-storage.md)

[29 · 任务派发、交付核验与返工](29-orchestration.md)　响应完整性、覆盖指纹、返工说明、额度调度、上下文与环境预检。

[28 · 抽检与流程优化](28-review-sampling.md)　必需审查之外的额外确定性抽检默认关闭。优先复用自检与独立审查结果。本地模型实验最后做，面向通用改进。

[27 · 用户决定先完成功能，随后整体重做 UI](27-ui-schedule.md)　2026-12-14

2026-12-13 · [26　方案负责人及 Manager 按需只读查询](26-manager-task-access.md)　用户已确认，待实施。

2026-12-13 · **用户确认新增独立验证模式**　[24　功能、隔离与报告](24-verification.md) · [25　接口、迁移与验收](25-verification-contract.md)。尚未实施。

2026-12-13 · [AGY 统一登录与 A2 验证恢复](20-handoff.md)　已记录目标，未修改运行设置。

2026-12-14 · 本目录是 [v5 主规范](../2026-11-26-polyclave-v5-rust-design.md)的分篇。以最新决定和明确确认的条款为准。实现示例和建议保留提案状态。

**阅读建议**　想看如何省 Token，先读 03、04、05、06 和 10。需要核对谁能做决定，先读 02、08、11。每篇都可独立阅读，配有流程、边界和验收情形。

| 模块 | 重点问题 |
|---|---|
| [01　项目、仓库与角色](01-project.md) | 如何由一个 Hub 协调多个仓库，如何迁移单仓项目？ |
| [02　独立圆桌与纪要](02-roundtable.md) | 用户如何发起、追问、暂停、续会和查原话？ |
| [03　Skill 与 MCP 工具清单](03-tools.md) | 哪些能力先加载，怎样映射、发现、撤销和恢复？ |
| [04　复合工具、索引与结果精简](04-workspace.md) | 如何一次定位多个问题，压缩返回又不丢失败证据？ |
| [05　快照、缓存、记忆与视觉资料](05-context.md) | Hub、Manager 如何在空闲时自动压缩，续聊和换模型怎样少读历史？ |
| [06　Fast Track 直改与定向测试](06-fast-track.md) | 如何省掉 Worker 派发，在审查结论记录原因、实际修改和测试？ |
| [07　资源队列与无人等待](07-scheduling.md) | 多仓怎样共享主机，如何辨别等待和死锁？ |
| [08　合并策略与跨仓恢复](08-merge.md) | 谁需要批准，何时算完成，部分合并怎么办？ |
| [09　移动端、通知与记录权限](09-mobile.md) | 何时提醒用户，如何核验证据和处理过期卡片？ |
| [10　用量、基准与对照实验](10-benchmark.md) | 外部报告如何解读，怎样验证 Polyclave 真实节省？ |
| [11　决定沿革和 13 个审计议题](11-decisions.md) | 哪些旧提议已调整，哪些问题仍需决策？ |

2026-12-13 · [模型成本控制原则已确认](23-review-tradeoffs.md)，[有条件的增量复审已确认采用 B](12-review.md)。

[23　审查取舍与停止条件](23-review-tradeoffs.md)

## 第一轮 P0 审查补充

- [12　多仓审查、模型交接与分支清理](12-review.md)　候选版本、临时审查与 B+C 本地交付证明。
- [13　分级保留、成果恢复与存储管理](13-storage.md)　24 小时、7 天和 30 天各管什么，异常工作区和权限迁移如何处理。

## 共享记忆专题 · 第一轮第二组

- [14　记忆归属与共享边界](14-memory.md)　从现有三种范围扩展到全局、项目、仓库、工单、运行，说明与短期记事本、审查索引和存档的关系。
- [15　多 Agent 汇总与审核](15-memory-curation.md)　事实自动登记、经验提案、冲突与版本保护，含 S5a-C04 验收表。
- [16　按任务读取与成本控制](16-memory-retrieval.md)　各角色注入内容、超预算与权限失效处理、实际效果验证。

## 第一轮第二组 · 授权和验收

- [17　用户意图、会议归属与工单范围](17-authorization.md)　S3-C01、S3-C02、S5a-C05 的现状、修正与验收。记忆替换见第 15 篇。
- [18　人工接受与核验真实性](18-acceptance.md)　S6-C01 的界面与统计规则，独立终态及存档、继续验收、继续开发三个按钮。

## 第一批方向决定

- [19　任务数量、工单预算与 Hub 控制](19-budget.md)　任务数加 50%、总额内调配、超额确认和停止权限。
- [20　Worker 额度巡检与替补](20-handoff.md)　启动查额、85% 后分钟级复核、提前交接与耗尽兜底。

## 第二批方向决定

- [21　Tailscale 与 Tailcat 双通道及设备权限](21-tailcat.md)　优先使用 Tailcat，仅当 Tailcat 不支持所需功能时才使用 Tailscale Serve。Tailcat 仅用官方免费 DERP，新设备默认同权，支持其他角色。
- [22　Worker 自主联网](22-worker-network.md)　默认开放公网检索，保留原有操作授权。

## 用一个例子串起各模块

用户要求把“取消”改成“暂不合并”。当前会话从短清单选择局部读取，检查翻译键和实际点击行为。宿主按候选版本应用补丁，执行对应测试并回填审查记录。无需另派 Worker。若需要浏览器检查，宿主排队等待实际资源。若变更还影响后端取消语义，重新评估影响范围并按各仓策略分流。用户可另开圆桌讨论产品选择，系统不自动启动会议。交付后用实际用量和验收结果比较优化效果。

## 文档状态与研究优先级

“用户确认”表示明确表达的产品意图。“沿用”指已有约定。“建议”及未单独标注的具体实现属于设计提案。“待定”及“待测”需要决定或验证。示例不构成执行证据。这里没有启用新权限、合并策略或模型调用。

前轮讨论优先关注批量搜索与读取、代码大纲、输出精简、直改与验证一体化。第二组包括快照、分层加载、缓存和用量测量。视觉会话隔离和长期共享代码索引可按负载做取舍。实测比较应从基线开始。此顺序与审计缺陷严重度无关，也不是开发派工单。
