# 36　三种主控模式、主控切换与统一交接

2026-12-22 02:26-05:00 · 单仓自主交付优先 · 基线 `9c0db1fe` · 空闲压缩时机统一按 [D05](05-context.md) 确定。设计已确认，实施与实测待验。

2026-12-22 00:01-05:00 · 第十一轮 · 基线 `95fd452b` · 交接证据范围与缺口。设计约束，运行验收待补。

2026-12-21 13:21-05:00 · 第四轮 · [D50](50-durable-execution.md) 持久执行与阶段授权，新增范围待验。主控授权与 [D51](51-mesh-standby.md) 的主宿主持权分别核验。

> [设计核对](README.md#如何判读实施状态) · 2026-12-20 05:20（UTC−05:00） · 基线 `f0b29aa`。**用户确认架构方向（正式长期能力）**。本文区分已确认决策、实施建议、待验证能力与已实现功能。授权入口见 [NEXT.md](../../../../NEXT.md)。

## 1　设计定位与已确认决策

2026-12-20 05:20（UTC−05:00），用户正式确认 Polyclave 长期支持**内部主控（Internal Hub）**、**外部主控（External Hub）**与**混合主控（Hybrid Hub）**三种主控模式，将其作为核心架构能力，即使项目全部开发完成后也长期保留。

- **已确认决策：**
  1. 外部主控是正式且长期的运行模式，不再将 Gemini App Neon 接入 Polyclave 内部 Hub 作为开发前置条件（原生 App Hub 适配器保留在后续研究范围 / M09，待官方提供受支持入站接口后再评估）。
  2. 外部主控模式下，外部 Agent 即真正的主控（Hub）；外部主控已完成的规划、拆解与审查决策，不得要求内部 Hub 模型重复理解、重复规划或转发同一份任务。
  3. 同一项目、同一工单在同一时刻只允许存在一个有效主控调度者；混合模式下仅允许外部主控按明确范围、期限和预算向内部 Hub 授予后台代理权，严禁双主控重复调度、重复审批或重复调用模型。
  4. 即使外部 Agent 担任主控，Polyclave 宿主与 UI 仍是整个多模型开发系统的统一管理、调度、执行、审计与记忆平台。整体 UI 重做仍按 [D27](27-ui-schedule.md) 在主要功能完成后于 M18 统一实施，现阶段优先建设后端能力与必要交互入口。
  5. 既有核心决策全部继续有效：三种合并策略（[D08](08-merge.md)）、Manager 功能验收（[D34](34-manager-acceptance.md)）、Fast Track 直改免独立模型复审（[D06](06-fast-track.md)）、有条件增量复审 B（[D12](12-review.md)）、工单共享预算与额度管理（[D19](19-budget.md)、[D20](20-handoff.md)）、同工单并行回执合并唤醒（[D07](07-scheduling.md)）以及风险与成本权衡原则（[D23](23-review-tradeoffs.md)）。
- **现状与待验证边界：**
  - **已实现功能：** 本地 `polyclaved` 已具备内部 Hub 会话、工单（Ticket）、Run 调度、隔离沙箱、PR Gate 与旧版 Lead MCP（实测运行实例暴露 12 个工具；源码 `bins/polyclaved/src/lead_mcp_tools.rs` 已扩展至 20 个工具并包含 `review_only` 与 `origin_message_id`）。
  - **实测阻塞（2026-12-20）：** 当前运行中的 12 工具 MCP 实例调用 `create_ticket` 时因未传递 `origin_message_id` / `ticket_scope`，写入 `source='host'` 消息后触发宿主 `HTTP 409 ("message not found in this session")`；且该旧版 MCP 实例缺少 `dispatch_run.review_only` 参数。需升级运行中的 MCP/daemon 实例并在 D35 第 2–4 批补齐正式外部主控接口。
  - **待验证能力：** 外部主控端到端交付闭环（D35 第 5 批）、混合模式代理授权与撤销、跨主控热切换实测。

## 2　三种主控模式的职责矩阵

| 维度 | 内部主控模式（Internal Hub） | 外部主控模式（External Hub，现阶段默认） | 混合主控模式（Hybrid Hub） |
|---|---|---|---|
| 主控主体 | Polyclave 宿主通过已适配的 CLI/ACP/API 运行内置 Hub（当前 `s51f53f46` 为 `dsh-cli / deepseek-official/deepseek-flash`） | Gemini App、Codex App、Claude Code、Antigravity 等外部 Agent 通过 Polyclave MCP 或后续正式接口直接接管 | 外部主控为主要决策者；内部 Hub 作为按需启用的后台代理 |
| 用户交互入口 | Polyclave UI | 外部 Agent 原生客户端（需求讨论、规划、设计、决策、进度查询、最终审查） | 日常规划与终审在外部客户端；离线/后台期间由宿主与内部代理在授权内推进 |
| 规划与派单 | 内部 Hub 负责规划、建单、派发 Worker/Reviewer 与处理异常 | 外部主控直接规划、建单、派发 Worker/Reviewer、处理审查意见并执行交付管理，**不经内部 Hub 转发** | 外部主控制定总体计划并签发代理授权；内部 Hub 仅在代理范围内跟进已派发任务、协调常规返工与推进已批准步骤 |
| 宿主职责 | 工单与 Run 持久化、自动调度（[D37](37-host-autonomous-scheduling.md)）、沙箱隔离、Git 与工作区、权限与预算、宿主检查与 CI、统一记忆、回执汇总、异常处理、交付结算清理、UI 展示 | 同左；宿主承担全部确定性流程与持久化，外部主控仅在需模型判断或交付决策时介入 | 同左；宿主能确定性处理的工作**不额外调用内部 Hub 模型** |
| 自动唤醒能力 | 支持由宿主事件主动唤醒 | 依赖客户端原生能力，各厂商差异与限制见 [D37 §4.1](37-host-autonomous-scheduling.md)；无自动唤醒时通过持久化待办 + 本地系统通知 + 游标增量读取衔接 | 外部离线期间由宿主自动调度优先推进，遇授权内普通异常按需唤醒内部代理，超界问题冻结等待外部主控 |
| 典型场景 | 长期后台运行、自动唤醒、远程管理与无人值守开发 | 利用外部客户端原生交互与独立订阅额度（如 Gemini App Neon 负责规划管理，AGY 留给 Worker，DeepSeek 负责独立审查） | 外部客户端关闭、长时间离线、定时频率受限但仍需持续推进多阶段开发 |

## 3　主控所有权与状态机（实施建议）

每个项目（按 [D30](30-project-identity.md) 规范化后的 `project_id`）维护一份持久化的主控控制面记录 `project_control_state`：

- `project_id`：项目唯一标识。
- `control_mode`：`internal_hub` | `external_hub` | `hybrid_hub`。
- `control_epoch`：单调递增整数，每次主控变更、交接或撤销加 1。
- `primary_controller`：`{ kind, client_id, session_ref, actor_label, granted_at }`（唯一主控，决定规划与最终合并审查权）。
- `delegate_policy`（仅 `hybrid_hub` 生效）：`{ hub_session_id, scope_ticket_ids, allowed_actions, max_delegate_runs, max_delegate_revisions, expires_at, status }`。
- `paused` / `pause_reason`：全局或项目级暂停状态。

### 3.1　状态转换

```mermaid
stateDiagram-v2
  [*] --> InternalHub
  InternalHub --> ExternalHub : 用户确认外部主控接管 (epoch+1)
  ExternalHub --> InternalHub : 用户切回内部 Hub (epoch+1)
  ExternalHub --> HybridHub : 外部主控签发受限代理授权 (epoch+1)
  HybridHub --> ExternalHub : 外部主控收回代理 / 授权到期 / 撤销 (epoch+1)
  HybridHub --> InternalHub : 用户将全部主控权移交内部 Hub (epoch+1)
  InternalHub --> HybridHub : 外部主控接管并保留内部代理 (epoch+1)
```

### 3.2　单主控互斥与防重复派发

1. **代次绑定（Epoch Fencing）：** 所有写操作（建单、派发 Run、审批门禁、结算、修改计划）必须校验当前 `control_epoch` 与调用方身份；旧代次请求一律拒绝（`HTTP 409`）。
2. **工单级调度锁：** 每张工单记录 `scheduler_owner`（`external` | `internal` | `host_auto`），同一时刻禁止两个主控对同一工单或同一子任务并存有效调度权。
3. **混合模式严格分工：** 外部主控在线执行写操作时，如目标工单存在正在运行的内部代理回合，宿主必须拒绝并发写或先优雅等待/终止旧代理回合后再递增代次，严禁双方同时针对同一任务派发 Run 或审批。
4. **幂等键与派前核查：** 每个写请求携带稳定 `request_id`（绑定项目、工单、任务与参数摘要）；同键同参复用既有回执，同键异参拒绝。外部主控每次派单前须查询活跃工单与 Run，不依赖口头记忆。

## 4　权限边界、代理授权与回执归属

### 4.1　外部主控权限边界

- **允许（授权项目范围内）：** 读取项目与记忆、创建/更新持久任务计划、创建/关闭/延期工单、直接派发 Worker 与 `review_only=true` Reviewer、查询与接收回执、处理审查意见与常规返工、调用受控宿主检查与 Git 交付工具、作出最终合并审查判断。
- **禁止与需用户确认：**
  - 严禁以任何方式使用 RunPod（MCP/API/CLI/浏览器/委托）。
  - 不得获取宿主凭据、任意本机路径、任意 shell 或绕过沙箱隔离。
  - 重大架构方向变更、模型切换、新增付费服务/超总预算、扩大权限、强制推送或破坏性操作须由用户明确批准。
  - 外部主控的决定不得冒充“用户本人批准”（[D17](17-authorization.md)）；`basis_only` 仅记录派单依据，不等同于用户原文指令。

### 4.2　混合模式代理授权（Delegate Policy）

外部主控进入 `hybrid_hub` 前须显式签发结构化代理授权，至少包含：
- **作用范围：** 指定的工单 ID 或任务计划 ID（不得默认覆盖整个仓库未授权工作）。
- **允许动作白名单：** 例如 `follow_up_runs`、`trigger_standard_rework`、`start_approved_next_task`、`summarize_stage`；默认**不包含**变更架构、更换模型、追加总预算、解除重大标记、批准 `human` 合并策略。
- **预算与时限：** 代理最多消耗的 Run 次数、单任务最大返工轮次、绝对过期时间（`expires_at`）。到期后宿主自动收回代理权并回退为等待外部主控。
- **暂停、撤销与接管恢复：** 用户或外部主控可随时暂停/撤销代理；撤销立即递增 `control_epoch` 并阻止新派发，正在运行的 Worker/Reviewer 保持受控完成或按取消规则安全回收，结果留待外部主控对账，不自动扩权。

### 4.3　数据与回执归属

每条工单、Run、PR Gate、消息与审计记录必须持久化以下归属字段：
- `origin_actor`：`user` | `external_hub` | `internal_hub` | `host_scheduler`
- `controller_session_ref`：发起该动作的外部会话或内部 Hub 会话标识
- `control_epoch`：发起时的控制代次
- `request_id`：稳定幂等键

凭此保证：外部主控发起的建单与派发不会被误记为内部 Hub 行为，内部代理在授权内的动作可追溯到对应的代理策略 ID，用户批准与技术验收严格分离（[D18](18-acceptance.md)）。

## 5　额度登记与跨入口配额策略

延续 [D19](19-budget.md)、[D20](20-handoff.md) 与 [D35 §8](35-external-reviewer.md)：
- 不同客户端与模型入口（如 Gemini App Task、AGY CLI、Codex App/CLI、DeepSeek DSH、MiniMax Code、各类 API）必须**独立登记**账号别名、入口类型、套餐、模型、余量来源与刷新窗口。
- 保留用户显式配置“共享额度组”的能力（例如某两入口经实证共享同一订阅池时可手动绑定）；未证实共享或独立时标为 `unknown`，不自动相加也不静默跨入口替换。
- 当前账号已确认 Gemini App 与 AGY 额度独立计算：规划与管理优先使用 Gemini App（Neon），编码开发保留给 AGY（Helium High），独立审查使用 DeepSeek（Flash Max）。

## 6　统一主控交接、上下文与记忆机制

支持项目运行中在任意主控之间无缝切换（例如 Gemini App Neon → Codex App → Polyclave 内部 DeepSeek Hub），用户无需重新描述项目，新主控也无需重读全部历史会话。

### 6.1　交接包（Handoff Bundle）最小结构

宿主按项目实时合成一份结构化、有界大小的 `HandoffBundle`（建议通过 MCP `get_project_handoff` 与 UI 导出共用），包含以下 10 项必需字段：

1. **当前项目目标（`project_goal`）：** 当前阶段目标与授权范围摘要（来自项目长期记忆与活跃计划）。
2. **已确定的架构决定（`architecture_decisions`）：** 生效设计版本与关键不可违背约束（引用规范路径与决定日期）。
3. **已完成与未完成任务（`task_progress`）：** 任务计划 DAG 状态、已完成任务及其合入 SHA、待执行与阻塞任务列表。
4. **当前运行中的 Worker 与 Reviewer（`active_runs`）：** 正在运行的 Run ID、角色、厂商/模型、Attempt、起始时间与分支。
5. **未处理异常与回执（`pending_attention`）：** 未消费的失败、阻塞、需决策事项、事件游标及关联证据引用。
6. **预算与模型使用情况（`budget_and_quota`）：** 各工单已用/剩余 Run、返工计数、各入口最近观测到的额度状态。
7. **当前 Git 分支与候选提交（`git_state`）：** 主线基线 SHA、活跃候选分支/工作树与待合并 PR Gate 状态。
8. **待确认的用户决定（`pending_user_decisions`）：** 需人工审批的合并、超预算申请、架构分歧或权限变更。
9. **下一步建议（`next_actions`）：** 由宿主状态机推导的确定性待办（如“待审查候选 SHA”“待结算工单”），不额外调用模型生成。
10. **原始证据按需索引（`evidence_index`）：** 指向交接文档、Reviewer 长期资料、压缩摘要、CI 日志与 SQLite 记录的稳定引用，新主控仅在需要核查细节时按需读取。

### 6.2　与现有记忆和原生能力的衔接

- **优先复用：** 交接优先读取 Polyclave 统一记忆系统（[D14](14-memory.md)–[D16](16-memory-retrieval.md)）、项目级长期记忆、主控短期工作笔记、可用的空闲压缩摘要（[D05](05-context.md)）、交接文档、Reviewer 长期资料、同一路径项目自动识别（[D30](30-project-identity.md)）及 SQLite 实时状态。
- **能力降级兜底：** 不假设所有外部 Agent 具备相同能力。当外部客户端无法提供原生历史记录、无法执行自动压缩或无法导出内部记忆时，宿主完全以 Polyclave 持久化的结构化工作记录、工单/Run 回执、压缩笔记与交接包作为权威兜底，确保切换不丢上下文。

## 7　异常处理、恢复与兼容性

- **外部客户端断线或会话结束：** 宿主保留全部运行中任务、已授权自动调度与待办事件队列；新会话接入时先核对 `control_epoch` 与事件游标，增量消费未处理事项，避免重复派发或重复执行。
- **宿主重启：** 重启后从 SQLite 恢复 `project_control_state`、代理授权有效期与未消费事件；已过期的代理授权自动降级为 `expired`，对状态未知的外部副作用先对账再决定（[D37](37-host-autonomous-scheduling.md)）。
- **向后兼容：** 旧库升级默认迁移为 `internal_hub`（`control_epoch = 1`），不破坏现有内部 Hub 会话与工单表结构；旧版 12 工具 MCP 客户端在未升级前只允许安全读或经明确确认的过渡路径，不允许绕过 `TicketBasis` 或 `review_only` 校验。

## 8　验收条件与实施依赖

- **验收条件：**
  1. **外部主控直派闭环：** 外部主控通过正式 MCP 直接完成建单、派发 Worker、派发 `review_only=true` Reviewer、读取回执与结算，全程内部 Hub 推理次数为 0。
  2. **防重派与代次互斥：** 模拟旧代次请求、外部与内部同时派单、断线重试同 `request_id` 与改参重放，验证零双派、零重复扣次。
  3. **混合代理边界：** 验证代理在授权内推进常规返工、超预算/遇 `human` 门禁/到期后立即停步等待外部主控，撤销后无法继续派发。
  4. **跨主控热切换：** 在任务中途从外部主控 A 切换至外部主控 B 及内部 Hub，仅凭 `HandoffBundle` 续接，核对宿主获准且已观察的 Run 无遗漏、无重复派发。十类字段逐项标记已核实、有来源自述、不可得或不适用，保留来源、时间与缺口。未导出的外部会话不能宣称完整，关键授权未知时只读等待。
- **实施依赖：**
  - **M01（身份、授权与证据）：** 落地 `project_control_state`、`control_epoch`、`origin_actor` 与 `TicketBasis` 外部主控身份校验。
  - **M03（调度、停止与恢复）：** 落地工单级调度锁、混合代理并发互斥与重启对账。
  - **M08（设备与消息通道）：** 补齐外部主控 MCP 工具（D35 第 2–4 批）、游标增量读取与本地系统通知。
  - **M10（工具、记忆与上下文）：** 落地 `HandoffBundle` 生成、外部无历史兜底与统一记忆衔接。
  - **M11（预算与模型交接）：** 落地跨入口独立额度登记与可选共享额度组配置。
  - **M18（整体 UI 重做）：** 提供主控模式切换、代理授权管理、交接视图与统一控制面板。

[返回设计目录](README.md) · [D35 外部接管与宿主交付](35-external-reviewer.md) · [D37 宿主自动调度](37-host-autonomous-scheduling.md)
