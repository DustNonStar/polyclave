# 37　宿主自动调度与确定性执行引擎

> [设计核对](README.md#如何判读实施状态) · 2026-12-20 05:20（UTC−05:00） · 基线 `f0b29aa`。**用户确认架构方向（核心重点）**。优先复用既有设计（[D06](06-fast-track.md)、[D07](07-scheduling.md)、[D08](08-merge.md)、[D12](12-review.md)、[D13](13-storage.md)、[D17](17-authorization.md)、[D19](19-budget.md)、[D20](20-handoff.md)、[D24](24-verification.md)、[D34](34-manager-acceptance.md)、[D35](35-external-reviewer.md)、[D36](36-hub-control-modes.md)），避免重复建设。

## 1　设计目标与核心原则

由于外部 Agent 存在无法被宿主主动唤醒、定时检查频率受限等问题，Polyclave 将**确定性流程执行权下沉到宿主**，降低系统对主控模型持续在线的依赖：

- **主控负责规划与判断：** 一次性制定包含多个任务的开发计划（依赖关系、目标、验收标准、执行模型、预算、合并策略与必验要求），并在遇异常、冲突或需决策节点时介入。
- **宿主负责确定性执行：** 凡是可由规则、状态机、依赖图和本地检查确定的步骤，全部由宿主自主推进，**不额外调用主控模型**。
- **安全红线不可绕过：** 自动调度不得绕过用户已确定的审批规则（[D08](08-merge.md)、[D17](17-authorization.md)）、工单与账号预算（[D19](19-budget.md)、[D20](20-handoff.md)）、独立异构审查（[D12](12-review.md)）、角色与工具隔离（[D03](03-tools.md)）或 RunPod 禁令。

## 2　可持久化任务计划与工单关系（实施建议）

### 2.1　三层数据结构

1. **TaskPlan（任务计划）：** 主控创建并持久化的阶段性计划，包含 `plan_id`、`project_id`、`control_epoch`、`base_ref`、任务节点列表（DAG）、共享总预算（遵循 [D19](19-budget.md) 的 $N + \lceil N/2 \rceil$ 规则）、全局默认模型配置、合并策略引用与阶段完成通知规则。
2. **Ticket（工单）：** 沿用现有工单表作为仓库级授权与预算执行边界（`allowed_paths`、`forbidden_actions`、`acceptance_criteria`、`max_runs`）。一个 `TaskPlan` 可映射为单张多任务工单，或跨仓/大任务拆分为多张关联工单（保持 [D19](19-budget.md) 总额不因拆单放大）。
3. **PlanTask（计划子任务）：** 挂接在 `TaskPlan` 与 `Ticket` 之下的最小可调度单元，包含：
   - `task_id`、`ticket_id`、`repo_cwd`、`depends_on: Vec<TaskId>`（必须为无环 DAG，写入时做环路检测）
   - `goal`、`allowed_paths`、`acceptance_criteria`
   - `worker_profile`（厂商/模型/推理强度）、`reviewer_profiles`（单/多异构 Reviewer 及是否触发重大里程碑审查）
   - `verification_policy`（宿主检查预设、隐私扫描、CI 模式 A/B、是否要求 Manager 功能验收 [D34](34-manager-acceptance.md)）
   - `rework_policy`（普通返工上限默认 2 轮，第 3 步有条件触发 1 次负责人修正，沿用 [D08](08-merge.md)/[D19](19-budget.md)）
   - `merge_policy`（`human` | `direct` | `by_risk`，及是否显式要求主控审阅节点 `require_hub_checkpoint`）

## 3　任务执行状态机与状态转换

每个 `PlanTask` 在宿主内严格按以下状态机流转，每次转换在同一 SQLite 事务中原子写入审计日志与变更事件：

```mermaid
stateDiagram-v2
  [*] --> Pending
  Pending --> Ready : 所有前置依赖已交付且计划未暂停
  Ready --> WorkerRunning : 前置检查通过 & 预留预算/并发名额
  WorkerRunning --> SelfCheck : Worker 提交受验回执 (R1 SHA)
  SelfCheck --> ReviewAndVerify : 自检通过 & 候选校验有效
  ReviewAndVerify --> ReworkQueued : 独立审查退回 / 宿主检查失败 / CI 失败 (未超返工上限)
  ReworkQueued --> WorkerRunning : 预留返工预算 & 注入审查报告
  ReviewAndVerify --> EscalatedToManager : 2轮普通返工耗尽且配置责任 Manager (限1次)
  EscalatedToManager --> ReviewAndVerify : 负责人修正产出新 SHA
  ReviewAndVerify --> ManagerAcceptance : 技术审查+宿主检查+CI 全绿 & 需功能验收
  ReviewAndVerify --> AwaitingApproval : 技术审查+宿主检查+CI 全绿 & 无需功能验收
  ManagerAcceptance --> AwaitingApproval : 必验交互全部通过
  ManagerAcceptance --> ReworkQueued : 交互验收发现偏差 (未超上限)
  AwaitingApproval --> Merging : direct/by_risk(低风险)自动放行 或 收到精确SHA人工批准
  Merging --> Settling : 合并成功并确认目标引用 SHA
  Settling --> Cleaning : 结算工单 & 归档证据与记忆
  Cleaning --> Completed : 安全清理已合入分支与临时工作区，解锁下游依赖
  WorkerRunning --> WaitingController : 超预算 / 停滞 / 不可自动解决异常 / 需决策
  ReviewAndVerify --> WaitingController : 超返工上限 / 架构冲突 / 权限不足 / 主控检查点
  AwaitingApproval --> WaitingController : 需人工批准或主控确认
  WaitingController --> Ready : 主控或用户处置后恢复
  Pending --> Cancelled : 用户或主控取消
  Ready --> Cancelled : 用户或主控取消
  WaitingController --> Cancelled : 用户或主控取消
```

### 3.1　关键状态转换前置条件

- **`Pending → Ready`：** 全部 `depends_on` 处于 `Completed`（或跨仓交付组已满足联合验证前置）；项目未全局暂停；`control_epoch` 有效。
- **`Ready → WorkerRunning`：** 仓库基线有效且工作区干净；工单剩余预算与账号额度充足；宿主并发名额（[D07](07-scheduling.md) 轻/重队列）可用；稳定 `request_id` 幂等准入。
- **`SelfCheck → ReviewAndVerify`：** Worker 完成自检并经 `commit_and_stage` + `submit_result` 产出有效 R1 SHA，改动路径严格落在 `allowed_paths` 内。宿主随即**并行**启动独立异构 Reviewer（`review_only=true`）与完整隔离宿主检查（[D35 §5](35-external-reviewer.md)）。
- **`ReworkQueued → ReviewAndVerify`（增量复审）：** 返工产生新 SHA 后，按 [D12](12-review.md) 选项 B 判断：同基线且低风险、变更局部可控时走增量复审，否则走完整重审；旧 SHA 的审查与批准全部自动失效。
- **`ReviewAndVerify → AwaitingApproval / Merging`：** 核对独立审查结论（单/多 Reviewer 与重大里程碑规则）、宿主检查、隐私扫描（退出码 0 且 `clean`）、CI（[D08](08-merge.md) A/B 模式）及必验 Manager 验收（[D34](34-manager-acceptance.md)）。缺项、受阻或过期均不得放行。
- **`Merging → Settling → Cleaning → Completed`：** 复用 [D35 §6](35-external-reviewer.md) 的受控合并、按真实合入 SHA 结算、归档上下文/审查证据，并仅在确认已合入且无活跃写入者后清理分支与临时工作区，随后自动扫描并激活满足依赖的下游任务。

## 4　确定性执行与唤醒边界（核心规则）

严格区分“宿主自行处理”与“必须通知/唤醒主控”的边界，禁止为了查状态反复调用模型：

| 类别 | 宿主自行确定性处理（不唤醒主控） | 必须通知或唤醒主控（或等待用户） |
|---|---|---|
| 任务流转 | 正常派发、正常完成、依赖满足后启动下一项已授权任务、普通进度更新、工单状态更新与回执归档 | 整个开发阶段完成、到达主控明确要求参与的审查节点（`require_hub_checkpoint`）、用户主动介入 |
| 返工与重试 | 预算与上限内的标准返工（≤2 轮普通返工）、已确定策略内的瞬时基础设施重试、合规 Fast Track 宿主补丁（[D06](06-fast-track.md)） | 超出工单预算、超出返工次数上限（含负责人修正后仍失败）、出现无法自动解决的异常 |
| 检查与审查 | 正常并行启动独立 Reviewer、宿主测试、隐私扫描、CI 查询与增量复审路由 | 必要权限不足、环境受阻无法完成必验项、设计方案或任务目标出现冲突、架构需调整 |
| 模型与额度 | 预算与预授权范围内的正常派发与账号余量监测（[D20](20-handoff.md)） | 需要更换指定模型、启用额外付费服务或账号额度耗尽且无预授权替补 |
| 交付与清理 | `direct` 或 `by_risk` 低风险已获批/已满足门禁的合并、结算、归档与安全清理 | `human` 策略或 `by_risk` 重大/高风险变更需人工批准、远端基线冲突或合并后状态不明 |

### 4.1　合并唤醒与离线外部主控处理

1. **同工单并行回执合并（沿用 [D07](07-scheduling.md)）：** 并行子任务逐项即时入账并更新 UI/存储状态；全部完成或到达需决策节点后统一生成一份汇总通知。中途出现阻断性异常、越权、预算耗尽或需介入项时提前触发通知，同一未解决问题去重不重复打扰。
2. **外部主控离线/不可自动唤醒时的确定性策略：**
   - 将待办事项、阶段汇总与异常事件持久化到有序事件表（单调递增 `event_cursor`）。
   - 触发本机系统通知（macOS / Linux 本地通知，沿用 `wait_runs.notify` 机制），**暂不开发 Gmail 自动唤醒**，**严禁**通过持续轮询、长 `sleep` 或反复调用模型模拟唤醒。
   - 已获授权且不需额外判断的任务由宿主继续推进；需要主控或用户判断的任务转入 `WaitingController` / `AwaitingApproval` 并冻结等待，**严禁因主控离线自动扩大权限或放宽审批**。
   - 外部主控重新进入会话时，按上次已消费游标增量读取未处理事件，确认消费后推进游标，确保不重复消费、不重复派发。

## 5　并发控制、资源管理、隔离与恢复

1. **并发与资源控制（复用 [D07](07-scheduling.md)）：** 区分轻量任务（有界并行）、重型构建/测试（同仓 FIFO 串行、全局共享 `max_heavy_jobs` 名额）与外部等待（CI/审批不占计算名额）。
2. **旧 Attempt 隔离与写入者确认（复用 [D13](13-storage.md)/M03）：** 取消、超时、停滞终止或合并前，必须核实旧进程树退出与 `writer_check='excluded'`；停止无法证实的 Attempt 一律隔离（`quarantined`），保留未发布成果供恢复，绝不复用旧工作区或直接覆写。
3. **失败恢复与任务补偿：** 准入预留、派发与扣次在同一事务内记账；启动前失败自动释放预留，启动后失败保留证据并按策略决定是否进入返工或等待主控；清理部分失败可幂等重试，不触发重复合并。
4. **服务重启后的恢复和对账：** `polyclaved` 启动时扫描所有非终态 `TaskPlan`、`PlanTask`、`Run`、`PR Gate` 与在途外部副作用（推送/合并）：
   - 先核对真实 OS 进程、Git 引用与远端状态，再修正数据库状态。
   - 对状态未知的外部动作停止自动重试，转入待对账（`WaitingController`）。
   - 恢复已授权且安全的待办队列，不重复触发已消费的通知或已完成的派发。
5. **暂停、取消、恢复与人工接管：** 支持单任务、单工单、单项目及全局暂停（沿用 [D08](08-merge.md) S2-C08 / S4-C66）。暂停期间禁止新派发与自动合并；人工接管可随时介入查看、补充指令、终止 Run 或调整计划，恢复后宿主重核基线与有效证据再继续。

## 6　典型运行场景

1. **多任务 DAG 无人值守推进（外部主控离线）：** 外部主控提交 4 项任务（T1、T2 并行，T3 依赖 T1+T2，T4 依赖 T3），配置 `by_risk` 合并。外部客户端关闭后，宿主并行跑完 T1/T2 → 并行审查+宿主检查+CI → 自动合入结算清理 → 自动启动 T3；T3 审查发现 1 处缺陷 → 宿主自动退回 Worker 返工 1 轮并增量复审通过 → 启动 T4；T4 触及高风险路径转入 `AwaitingApproval` 并发送本地通知。次日外部主控上线，按游标一次读回 T1–T3 交付回执与 T4 待批清单，全程主控模型仅在开头规划和结尾终审各介入一次。
2. **返工耗尽提前介入：** T2 经历 2 轮普通返工仍未通过独立审查，且未配置责任 Manager；宿主立即将 T2 转入 `WaitingController` 并生成提前介入事件，同时不阻塞无关的 T1 继续推进。
3. **宿主重启对账：** 宿主在 `Merging` 推送后、写入回执前崩溃重启；重启后先查询目标分支实际 SHA，确认已合入则直接转入 `Settling` 完成结算与清理，避免二次合并。

## 7　兼容性、验收条件与分阶段实施

- **向后兼容：** 无 `TaskPlan` 的单次手动工单与直接 `dispatch_run` 路径继续可用；未启用自动调度的项目退化为手动逐次派发，不强迫现有工作流一次性切换。
- **验收条件：**
  1. **DAG 推进零冗余唤醒：** 4 任务 DAG（含并行与依赖）在模拟外部主控离线期间自动完成派发、自检、独立审查、标准返工与依序解锁，主控唤醒次数严格等于 0（直至终态或预设检查点）。
  2. **越界必停：** 验证超预算、超 2 轮返工、`human` 策略、重大标记、缺失 CI 与架构冲突均准确停在 `WaitingController` / `AwaitingApproval`，不自动放行。
  3. **崩溃与重启对账：** 在派发前、审查中、推送后结算前三个断点注入崩溃重启，验证零双派、零双扣、零重复合并且旧写入者隔离生效。
  4. **离线游标续接：** 验证事件持久化、本地通知、游标消费与去重，确认无轮询/无模型空转。
- **分阶段实施路径（不阻塞当前主线推进）：**
  - **阶段 A（D35 第 1–5 批）：** 先修 macOS CI 红灯，补齐 Hub 通信、宿主检查/CI、受控 Git 交付与外部主控端到端验收。
  - **阶段 B（自动调度基础，跨 M01/M03/M05/M06/M07/M08）：** 落地 `TaskPlan` 与 DAG 持久化、状态机核心、自动派发独立 Reviewer 与并行宿主检查、标准返工闭环、事件游标与本地通知。
  - **阶段 C（高阶协同，随 M02/M09/M10/M11/M13/M14 演进）：** 接入 M02 全厂商工具安全、M09 Manager 基础与负责人修正、M10 统一记忆与 `HandoffBundle`、M11 跨入口额度监测、M13 多仓联合交付与 M18 整体 UI。

[返回设计目录](README.md) · [D35 外部接管与宿主交付](35-external-reviewer.md) · [D36 三种主控模式](36-hub-control-modes.md)
