# Polyclave v5 设计规范：全栈 Rust 守护进程 + Tauri v2 轻量中枢控制台

2026-12-22 03:02-05:00 · 基线 `f377dee7` · [无人值守与阶段交付](v5/50-durable-execution.md)按[五阶段路线](../plans/v5/58-roadmap.md)推进，先验证[磁盘上限与回收](v5/13-storage.md)（设计目标，新增能力待实现和验证）。

2026-12-22 04:00-05:00 · 第四轮评审后的[十项决定](v5/11-decisions.md#第四轮评审后的决定)已写入分章。首版代码健康只做维护效果、测试计数、旧测试复跑和项目检查清单，阶段预算分账。

**单仓自主交付优先 · 2026-12-22 02:26-05:00 · 基线 `9c0db1fe`**　按[五阶段路线](../plans/v5/58-roadmap.md)组织实现。选择长期 Hub 与 [D46 双区记事本](v5/46-conversation-branches.md)，受管调用按 [D32](v5/32-task-workflows.md) 默认不加速。[D17](v5/17-authorization.md) 限制扩围，[D39](v5/39-workflows-and-mail.md) 分离模板与风险，[D50](v5/50-durable-execution.md) 先承接交付，[D28 §7](v5/28-review-sampling.md) 管理里程碑代码健康。均为设计目标，不更改现用服务。

**第十一轮 · 2026-12-22 00:01-05:00 · 基线 `95fd452b`**　[D37](v5/37-host-autonomous-scheduling.md) 按事实解锁依赖，[D40](v5/40-delivery-recovery.md) 按组交付，[D50](v5/50-durable-execution.md) 逐级验证后移交职责。[审查台账](../plans/v5/59-audit.md) 随功能验收。以下同步旧条款，未变更运行版本或授权。

- 日期：2026-11-26
- 状态：2026-12-19 设计同步。M00 与 A 类五组复审已合入，零散缺口按 NEXT.md 推进。下列目标按模块实施，实际能力以当前候选的验收结果为准。
- 取代：`docs/superpowers/specs/2026-11-25-agent-console-design-v4.md` 中的 Node.js 26 后端、Capacitor 手机壳、纯外部 CLI 托管总主会话模式，以及“点取消即冻结整个会话”的旧交互。
- 仓库归档策略：本规范面向全栈 Rust 演进。进入阶段 1A 实施时，先将现有 Node 26 实现移入 `legacy-node/` 归档对照（用于逐条迁移现有的 133 个幂等、竞态与崩溃恢复边界测试），保留 `docs/superpowers/research/` 与 `DESIGN.md` 资产；阶段 1A 验收通过后移除 `legacy-node/`（2026-11-26 用户决定）。

---

## 2026-12-19 生效范围

2026-12-20 04:57（UTC−05:00） · [D35 外部接管](v5/35-external-reviewer.md) 补充现有 Hub 的外部协作入口。用户指定的外部规划者作交付判断，宿主按授权执行。单独核验反向启动客户端、原生模型接入和计费归属。

2026-12-20 05:45（UTC−05:00） · [D36 主控模式](v5/36-hub-control-modes.md) 与 [D37 自动调度](v5/37-host-autonomous-scheduling.md) 复用 [D38 代码智能服务](v5/38-code-intelligence.md)。宿主可先于 Worker 分析代码关系，按候选隔离证据，计划修订仍由授权调度流程决定。

2026-12-21 07:51-05:00 · [D39 工作流模板与协作邮箱](v5/39-workflows-and-mail.md) · [D40 交付恢复与 CI 返工](v5/40-delivery-recovery.md) · [D41 主控时间线与变更反馈](v5/41-timeline-and-feedback.md) · [D42 项目工作区与地图](v5/42-project-workspace.md)。项目导航和布局以 D42 为准，原固定三栏等视觉描述仅供历史对照。宿主功能全部完成并验收后，用 OpenPencil 绘制具体 UI 并评审，再实现和实测新界面。

2026-12-21 09:24-05:00 · 第二轮 · [D43 自适应资源管理](v5/43-resource-management.md) · [D44 原生入口与用量](v5/44-native-events.md) · [D45 事件自动化与上下文](v5/45-hooks-and-context.md) · [D46 探索分支与记事本](v5/46-conversation-branches.md)。

2026-12-21 10:27-05:00 · 补充调研 24–33 · [D47 宿主审查流水线](v5/47-review-pipeline.md) · [D48 客户端事件与界面验收](v5/48-client-events-and-ui.md)。延续既定直改、里程碑和宿主先行顺序。

**第十轮决定 · 2026-12-21 22:28-05:00**　[D10](v5/10-benchmark.md) 按合格交付归集原生用量、失败与人工投入。[D37 §9.8](v5/37-host-autonomous-scheduling.md) 由 Hub 结合风险和协作成本选择工作流，阶段 C 可选评估 Gemini Decision 2。[D52](v5/52-evidence-and-efficiency.md) 四档默认均衡，规则分析默认启用，AI 分析和后期自动切换偏好分别授权。先历史统计，完整实验留在 M19。

**第九轮决定 · 2026-12-21 22:17-05:00**　[D50](v5/50-durable-execution.md) 统一执行与恢复，用户一次确认当前项目全部已批准路线后默认无固定期限。[D52](v5/52-evidence-and-efficiency.md) 共用证据、独立判定，[D54](v5/54-project-documents.md) 共用事实、区分资料职责。[D53](v5/53-verification-levels.md) 官方按需插件先行，后续第三方 SDK 与本地安装。[D43](v5/43-resource-management.md) 四层加载、自适应预热与高级覆盖。[D34](v5/34-manager-acceptance.md) 验收期间默认完全访问，优先独立环境，允许项目收窄。

**审查口径更新**　[D47 §6](v5/47-review-pipeline.md) 适用于后续产品实现。旧文中的异构流程保留为优先路径和严格项目验收用例。普通项目允许提醒风险后的同模型隔离盲审，手动可选多轮。厂商判定、作者不可自批、指定模型约束和明确的异构硬要求不变。本仓库仍按 AGENTS 与现行授权交付。

**第八轮决定 · 2026-12-21 21:29-05:00**　[D10](v5/10-benchmark.md) 选 Orca、T3 Code、GSD Pi 对照同一真实任务，尚未运行。[D39](v5/39-workflows-and-mail.md) 个人模板可跨项目交换并重验权限，关联任务直连和订阅由宿主投递。[D52](v5/52-evidence-and-efficiency.md) 原报告与宿主事实分列，[D50](v5/50-durable-execution.md) 逐步骤恢复。[D09](v5/09-mobile.md) 支持完整 Hub 对话、项目控制、阶段授权与验收查看，复杂编辑留在桌面。新增范围待验。

**第七轮决定 · 2026-12-21 21:22-05:00**　[D54](v5/54-project-documents.md) 约定普通文件、可选 Git 和宿主 SQLite 分工，默认只读兼容 OpenSpec。AI 在授权内维护，方向、重大设计与扩权由用户确认。设计、实现和验证分列。[D55](v5/55-file-access.md) 内置有界文件操作，资源按版本与所在地登记，扩展共享插件管理并分别授权。[D51](v5/51-mesh-standby.md) 补充指定传输、可选目录同步与最后完整恢复点。沿原路线分期验证。

**第六轮决定 · 2026-12-21 14:07-05:00**　[D53](v5/53-verification-levels.md) 为自身和用户项目的关键逻辑分级验证。宿主定底线，Hub 按风险加验，用户可加强，局部证明初期显式开启。验证器与 LSP 共用管理、独立授权、按需安装加载。先试重复派发、扣次与旧授权，通用插件后置。新增范围待验。

**第五轮决定 · 2026-12-21 13:55-05:00**　[D52](v5/52-evidence-and-efficiency.md) 统一证据双视图、批量查询与分角色上下文。流程改进先对照后批准，项目偏好默认均衡。[D05](v5/05-context.md) 保留原生窗口压缩和独立的空闲 15 分钟策略，核实缓存期限后可提前。无独立压缩模型，新增范围待验。

**第四轮决定 · 2026-12-21 13:21-05:00**　[D50](v5/50-durable-execution.md) 复用事件与检查点，按已批准路线生成阶段授权，每阶段报告，授权终点暂停。按 [D39](v5/39-workflows-and-mail.md) 限制自动对话。[D51](v5/51-mesh-standby.md) 默认关闭，按项目指定备机，意外断联通知、人工安全接管、恢复后自动回切。新增范围待验。

**多模型协作原则**　设计时用不同模型交叉验证重要方案，开发时按已确定的方案实施并优先咨询原责任 Manager，验证时用独立审查（优先异构）与真实测试发现偏差。以完整交付的质量、总投入和用户精力衡量收益。沿用用户指定模型与强度优先，失败不自动升档。详见 [2026-12-21 11:41-05:00 · D49 多模型协作与交付成本](v5/49-model-collaboration.md)。

2026-12-21 11:49-05:00 · [D37 §9](v5/37-host-autonomous-scheduling.md) 分开决策评分与生成草稿，均可关闭。Gemini Decision 2 为首个评估对象，不改变 D32 选型或自动授予外发、计费权限。

2026-12-21 12:21-05:00 · 第三轮 · [D38 统一代码智能](v5/38-code-intelligence.md) 采用按需安装与加载的语言插件、增量仓库地图、关键行为契约与风险驱动的临时组合验证。Agent、调度、审查和项目架构图共用授权代码事实。

[设计分篇 D01–D49](v5/README.md) · [开发路线](../plans/v5/58-roadmap.md) · [审查收尾](../audits/batch8-9/closeout.md) · [当前任务](../../../NEXT.md)

以下修订是产品设计基线。与历史决定、旧接口示例或旧路线有差异时，以下表和对应分篇的用户确认条款为准。保留原编号便于追溯。示例参数、候选阈值和待测能力不能作为已发布承诺。当前仓库的操作权限仍由 AGENTS.md、NEXT.md 和实际委托决定。

| 领域 | 生效的产品规则 | 详细规范 |
|---|---|---|
| 执行与原生能力 | 按任务提供最少资源与分类验收。优先发挥各 Agent 的原生能力，按入口独立验证。允许跨会话与内部并行，宿主保留工单、权限、预算和交付责任。 | [D32](v5/32-task-workflows.md)、[D33](v5/33-native-capabilities.md) |
| 模型与项目身份 | MiniMax Code 已接入。M4 已获角色授权，Manager 入口仍验能力与隔离，免重复盲评，不静默改用付费 API。跨厂商项目归一前移到 M01。已授权历史按项目增量归集，保留原线程、来源和权限。导出另行授权。 | [D31](v5/31-minimax.md)、[D30](v5/30-project-identity.md)、[D01](v5/01-project.md) |
| 角色与会议 | Hub 协调。Manager 查询任务进度与证据时按当前有效责任只读，普通权限按第 28 条和 D06。交互验收期间执行者默认完全访问，结束恢复，见 [D34](v5/34-manager-acceptance.md)。Worker 自检后交独立 Reviewer，Worker 不合并。圆桌由用户主动发起，用户持续参与时保留控场，结束后压缩并保留原记录。 | [D26](v5/26-manager-task-access.md)、[D02](v5/02-roundtable.md) |
| 审查与直改 | 常规首次独立盲审。返工在同基线、覆盖完整、低风险时允许独立增量复审，新结论绑定新版本。Hub、Manager、Reviewer 合规直改无需另派 Worker 或独立模型复审，记录实际修改、原因、定向测试和结果。旧批准不转移，其他门禁仍生效。 | [D06](v5/06-fast-track.md)、[D12](v5/12-review.md)、[D29](v5/29-orchestration.md) |
| 任务与预算 | 按 [D07](v5/07-scheduling.md) 逐项入账，同工单本轮收齐后汇总，按需唤醒，需介入时提前通知。相关功能一张总工单，逐仓绑定授权。按任务数量增加 50% 共享余量，Hub 总额内调配，越额交用户。两轮普通返工后同一门禁在授权和预算内最多一次负责人修正。咨询来回单独计数。 | [D19](v5/19-budget.md)、[D20](v5/20-handoff.md) |
| 暂停与交付 | 暂停期间不合并，恢复范围显式选择。缺失必需检查默认自动补验，可改手动。CI 默认要求全部明确必需项通过，可选全部适用项通过；来源不全或必需性未知均等待。关联组联合验证并收齐各仓所需批准后按依赖落地。只有用户决定解除重大标记，Hub 可按明确指令代办。 | [D08](v5/08-merge.md)、[D17](v5/17-authorization.md) |
| 验证与人工接受 | 独立验证只交证据。人工接受用 manually_accepted 独立终态，提供存档、继续验收、继续开发三种选择。不能据此生成 R1、合并批准或交付事实。 | [D18](v5/18-acceptance.md)、[D24](v5/24-verification.md)、[D25](v5/25-verification-contract.md) |
| 存储和恢复 | 不确定旧执行已退出时隔离旧代。缓存默认 24 小时可调或关闭，可恢复冗余副本 24 小时，失败、中断和取消成果默认 7 天，完成归档默认 30 天。取消确认并安全停写后计时。唯一未交付且无法证明可恢复的成果到期转待确认，通知 Hub 和用户。 | [D13](v5/13-storage.md) |
| 记忆与工具 | 项目共享记忆分范围、可追溯，私有笔记不自动共享。Hub 与长期 Manager 会话按 D05 自适应检查压缩，未知入口空闲 15 分钟兜底。先核对入口实际工具与授权，默认不带用户 MCP，不符即停。按任务授权后必需工具预载，低频按需；宿主本地校验。 | [D03](v5/03-tools.md)、[D05](v5/05-context.md)、[D14](v5/14-memory.md) |
| 设备与网络 | 本人新配对设备默认同权，可选角色。项目删除仍需同等显式确认。审查者身份单独授权。Tailcat 优先，能力不足时使用 Tailscale Serve；Tailcat 仅用官方免费 DERP。Worker 与只读 Reviewer 默认可联网，审查可运行已有检查，工作区与 Git 保持只读，私有资料外发与发布仍需授权。 | [D21](v5/21-tailcat.md)、[D22](v5/22-worker-network.md) |
| 排期和成本 | 功能完成后整体重做 UI。对抗审查依据实际影响、可恢复性和成本收敛。额外抽检默认关闭，本地模型对照实验最后实施。 | [D23](v5/23-review-tradeoffs.md)、[D27](v5/27-ui-schedule.md)、[D28](v5/28-review-sampling.md) |

## 1. 文档定位与演进背景

Polyclave 的核心使命始终不变：**在本机运行的、绝对私有可控的多厂商 Agent 中枢控制台**——不把代码、会话和推送内容交给第三方云控制面，不照信子智能体自报的“我改完了”，由宿主根据外部 Git/远端状态硬核证结果，由总主会话中枢统一汇总上下文并调度各家最擅长的编码与评审 Agent。

### 1.1 从 v4 继承的核心原则（不变）

1. **R1 — 推送不等于完成**：针对普通代码交付 Run，只有当本轮唯一有效令牌签收了唯一的 `submit_result`、远端/宿主裸镜像目标分支 tip 与签收 SHA 一致、`base_sha` 是其祖先、区间提交非空且全区间每个提交均携带 `Run-Id: <runId>` git trailer 时，该 Run 才算技术交付 `done`。验证模式、人工接受和直改验收分别记录，均不生成 R1。
2. **四步启动握手**：先落库 `prepared` 轮次，启动受控包装器并将操作系统进程标识落库更新为 `authorized` 后，才向控制管道发送 `go` 放行；`go` 之前崩溃 100% 判定为 `never_started`。
3. **每轮独立一次性 MCP 令牌与幂等结算**：每个任务轮次签发仅在当前轮次有效的 MCP Bearer Token；相同 `(session_id, request_id)` 幂等受理，相同 `submit_result` 幂等返回，不一致则拒收。
4. **物理隔离用户全局 Agent 配置（同时持久保留隔离原生记忆）**：启动外部 CLI 时使用私有隔离目录 `<state-dir>/isolated-homes/<vendor>/`，仅通过系统链接或受控同步共享登录凭据与 `skills`（沿用 `cc-switch` 习惯），屏蔽用户全局杂乱 MCP 与自定义钩子，严禁把模型 API Key 或 GitHub 写权限 Token 注入不该持有的进程。各家 Agent 在 `<state-dir>/isolated-homes/<vendor>/` 下积累的对话历史与原生记忆**跨任务持久保留，绝不随任务完成删除**；仅在轮次结束/取消/恢复时立刻清理 `<state-dir>/tmp/` 下已作废的一次性 `0600` 临时 MCP 令牌配置文件。
5. **信任模型与视觉语言**：安全边界防“Agent 幻觉、越界修改、误操作、本机任意网页跨站请求和间接提示词注入”，不防同机恶意用户态提权；桌面端定稿采用统一三栏的深空黑曜（Deep Obsidian）/ 白昼冷晶（Daylight Crystal）光学视觉体系、七彩棱镜输入框、顺时针七彩像素棱镜 Logo、四宠方砖像素伙伴、右栏四标签拓扑核查工作台及底栏双环 / Settings 用量仪表盘（源稿见 `docs/superpowers/design/polyclave-v5-desktop-ui.fig`；`DESIGN.md` 将于阶段 1B `apps/polyclave-app/ui` 落地时同步更新）。
6. **双层记忆与分权防污染**：在持久保留外部 Agent 原生记忆与 Prompt Cache 的同时，于 `polyclave.sqlite` 内置纯本地跨项目 SQLite FTS5 记忆库，经宿主 HTTP MCP 统一开放给所有厂商；宿主代码自动固化客观硬事实，下层 Worker 与顾问 `manager` 仅可提案 `candidate` 候选记忆，由主控 `hub` 与用户审核晋升为 `verified` 并通过 `supersede` 版本链演进，杜绝低可信输出污染全局决策与红线。

### 1.2 横向吸收自外部项目的工程设计

结合 `OrchestratorInc/agent-orchestrator`（AO）、`stablyai/orca`（Orca）、`pingdotgg/t3code`（T3 Code）与 `deepseek-ai/dsh-superagent-prototype`（DSH Superagent）的架构对比与前期实测（见 `docs/superpowers/research/`），Polyclave v5 明确采纳与改造如下设计：

| 来源项目 | 采纳进 Polyclave v5 的设计 | Polyclave v5 的差异化改造 |
|---|---|---|
| **Agent Orchestrator (`ao`)** | 1. **后台守护进程与薄前端彻底分离**：`polyclaved` 独立持有状态、数据库与子进程树，关闭窗口任务不断。<br>2. **SQLite `change_log` + SSE `Last-Event-ID`**：每次事务同步记录增量序号，桌面休眠唤醒或手机经 Tailscale 重连时无损补齐状态。<br>3. **后台 `SCM Observer`**：轮询 GitHub PR/CI 状态与评审评论。<br>4. **世代分支隔离（Attempt 分支）**：每次运行尝试使用独立分支 `agent/<runId>/a<n>`。 | 1. 拒绝 AO “CI 失败直接自动打回 Worker”的黑盒回路，改为把 PR/CI 事件推回**总主会话中枢**，由中枢带全局上下文与配额预算决定重派、换模型还是询问用户。<br>2. 用 **Attempt 世代分支 + Windows Job Object / macOS 匿名管道守卫**取代 v4 “取消即冻结会话”的苛刻机制。<br>3. 零云控制面（无 `contracts/cloud`）、零遥测。 |
| **Orca (`stablyai/orca`)** | 1. **原生流式协议与会话续接**：Worker 侧优先走原生流式 JSON 输出与显式会话续接，结合阶段 2+ 长驻协议演进（`codex app-server`、`agy`/`dsh` ACP）。<br>2. **扫码一次性票据换长期凭证**的设备配对机制与宿主端撤销。<br>3. **基于启动时间戳确认进程身份**，拒绝纯 PID 复用误判。 | 阶段 1A Worker 采用**每轮有界流式 CLI 进程**（Codex `exec --json` / `exec resume`；Claude `-p --output-format stream-json --session-id` / `--resume`），确保每轮强制轮换一次性 `mcp_token` 并严格通过四步启动握手；`codex app-server` 与 ACP 留待阶段 2+ 评估。绝不采信 Worker 自报完成（必须过 R1 外部核证）；绝不镜像或修改用户的全局 `~/.codex` / `~/.claude` 配置；推送绝不经第三方网关明文转发。 |
| **T3 Code (`t3code`)** | 1. **宏流程步骤级 Checkpoint 重放**：已成功步骤落盘输入哈希与输出，宿主重启不重放外部副作用。<br>2. **Reviewer 强制使用一次性 Worktree**（已实测证实 `plan` 模式锁不住 Codex/AGY）。<br>3. **结构化输出最多 2 次自动纠偏**，超限转人工或失败分支。 | 不引入庞大的通用脚本引擎，只保留 **`council`（多模型盲评方案）** 与 **`pr_gate`（范围检查与 SHA 绑定合并门禁）** 两个宿主内置强类型原子宏流程，其余灵活编排归总主会话中枢。 |
| **`dsh-superagent-prototype` (`deepseek-ai`)** | 1. **主动值守管家心智（Proactive Personal Agent Bot）**：以“最小化人类注意力消耗（Attention Budget）”为目标，从被动一问一答升级为事件驱动的主动项目管家。<br>2. **准入策略矩阵（`Admission Policy`）**：宿主代码层严格区分本人客户端显式指令（`explicit`）与外部仓库/系统事件推断候选（`inferred`：`off \| observe \| auto`），并对外部机器人账号消息做防自激隔离。<br>3. **结构化 `Ticket` 与 `Mandate`（任务单与授权契约）**：将获准需求固化为带明确范围边界和派活预算（`max_runs`）的工单，统领其下多轮跨厂商子智能体 `Run`，防止对话跑偏或提示词注入失控。 | 1. **摆脱单仓库与 DSH Bundle 绑定**：升级为跨多项目仓库、可调度多厂商 Worker（Codex / Claude / AGY / DSH）的独立全栈 Rust 中枢守护进程。<br>2. **100% 私有通信边界（拒绝第三方商业 IM 云）**：不接入飞书、Telegram 等第三方 IM 平台，客户端统一使用自研 Tauri v2 + 轻量原生 Web/TS（经 Tailscale 端到端加密直连），私有通知仅允许本机或运行在 Tailscale 私有网内的开源自托管渠道（如自建 `ntfy` / Matrix），确保连每一句对话文字也绝不经过第三方云端（2026-11-26 用户决定）。 |
| **`google/agentmesh`（Apache-2.0）** | 1. **零信任跨设备私有网格（`agentmesh-one` / `agentmesh-node` / `agentmesh-router`）**：基于 Ed25519 节点身份、NAT 穿透中继与服务发现，摆脱对第三方协调云的依赖。<br>2. **默认拒绝策略与可衰减 Biscuit Token**：离线可验证的多跳能力令牌与本地 MCP Sidecar 暴露，精确约束远端节点仅可调用授权工具。 | 1. **阶段 1A/1B 保持单机轻量回环**，不增加额外 Sidecar 复杂度；自阶段 3 起作为完全自托管的跨设备互联与多机 Worker 联邦层（`polyclave-mesh`）接入（可与 Tailscale 并行或替代其协调面）。<br>2. Agent Mesh 仅负责零信任传输、发现与跨机身份鉴权；**R1 Git 镜像核证、SQLite 唯一账本与中枢集中调度权**仍由主控 `polyclaved` 独占。 |
| **`makecindy/cindy`（Apache-2.0）** | 1. **一键纠偏记忆心智（One-Correction Memory）**：“纠偏一次，跨任务永久生效”。<br>2. **一次示教可复用技能（Teach-Once Skill）**：将验证有效的重复工作流一键沉淀为可复用 Skill。<br>3. **桌面与移动端无缝接力体验**。 | 1. **拒绝无沙箱直连真实文件与已登录日常应用**，拒绝重型 Electron 壳，坚持纯 Rust + Tauri v2 轻量底座。<br>2. 所有代码写操作隔离在 Worktree + 每 Attempt 暂存仓，由宿主最终裸镜像执行 R1 硬核证；纠偏记忆仍须经过 `candidate` / 用户确认晋升 `verified` 与 `supersede` 版本链，防止误记污染。 |

---

## 2. 核心用户决策汇总

以下均经 2026-11-26 架构评审与审查修订后最终确认：

1. **后端全栈 Rust 重写与双平台原生支持**（2026-11-26 用户决定）：追求原生执行效率与无外部运行时依赖，放弃 Node 26 后端，在当前仓库演进重写为纯 Rust 后端工作区（Cargo Workspace）；宿主原生支持 **macOS 与 Windows**（同时兼容 Linux）。
2. **客户端采用 Tauri v2（Rust 外壳）+ 轻量原生 Web/TypeScript 界面**（2026-11-26 用户决定）：利用 Rust 原生 Tauri v2 负责多端原生能力（守护进程自动拉起、系统托盘、系统钥匙串、原生通知与桌面/移动打包）；界面层沿用并演进现有的零框架 HTML/CSS/`DESIGN.md` 资产与轻量 TypeScript，通过 `polyclave-proto` 的 `ts-rs` 在 `cargo test` 时自动导出 `.d.ts` 契约保障前后端类型对齐。不使用重型浏览器 WASM 框架，从而消除跨边界 DOM 拷贝开销与数 MB 包体延迟，确保 10–20ms 瞬开、60/120fps 原生 `Web Animations API` 丝滑动效，并天然支持由 `polyclaved` 直接静态托管供 Tailscale 浏览器免安装访问。
3. **守护进程与薄客户端解耦（方案 A）**（2026-11-26 用户决定）：后端守护进程 `polyclaved` 独立监听 `127.0.0.1:4310`（HTTP + SSE）；桌面 Tauri 客户端启动时自动探测并按需拉起本地 `polyclaved`，关闭窗口不中断后台运行的 Agent；移动端与远端电脑经 Tailscale 访问同一套受 Token 保护的 HTTP + SSE 接口。
4. **主控会话本地主权原则（Canonical Hub Ledger）**（2026-11-26 用户决定）：
   - **主控会话（`role = hub`）永远留在本项目的 `polyclave.sqlite` 中**，作为项目开发进度、架构讨论、设计决策与上下文摘要的唯一权威真相源。
   - 主控会话允许切换两类模型驱动方式（实现统一的 `HubModelProvider` trait）：
     - **原生 API 接入（如通过 DeepSeek API 调用 `deepseek-flash`（默认）或 `deepseek-v4-pro`）**：由 `polyclaved` 直接发起流式 HTTPS API 请求，保存思维链与工具调用记录。
     - **借用 `codex` 或 `claude` CLI 作为主控模型提供方（增量续接 + 双写归档）**：允许利用本地已登录的 Codex 或 Claude Code CLI 执行主控推理，在 `isolated-homes/<vendor>/` 下持久保留各家 CLI 的原生线程与记忆，通过 `hub_provider_threads` 表记录 `(session_id, profile_id, agent_thread_id, last_synced_msg_id)`：连续使用同一 CLI 时直接 `--resume` 仅发送增量消息（吃满原生记忆与 Prompt Cache）；跨模型/API 切回原 CLI 时继续 `--resume` 并只补齐其缺席期间的差量消息；同时**绝不让外部 Agent 独享主控状态**，每轮结束后把 CLI 的回复全文、推理摘要与调度意图完整双写归档回 `polyclave.sqlite` 的 `messages` 表（一旦外部 CLI 线程损坏或丢失，宿主随时基于 `rolling_summary` 与近期 `messages` 无损重建）。
5. **中枢集中调度（信息流开放、控制流收口）**（2026-11-26 用户决定）：宿主逐项核证结果，按 D07 汇总投递给主控会话，由主控会话在 `Ticket` 预算（`max_runs`）内决定下一步派谁（前序产物路径、SHA 与摘要通过 `context_refs` 传给后续智能体）；独立盲审与 `council` 按各自范围隔离材料，但子智能体绝不相互私自派活。
6. **主控升级为“主动值守的个人管家 Bot（Personal Superagent）” + 纯私有 Tailscale 触达**（2026-11-26 用户决定）：主控不仅是被动聊天框，而是具备统一事件收件箱（Event Triage Loop）、准入策略（`Admission Policy`）与 `Ticket / Mandate` 预算控制的主动大脑中枢；所有交互与通知严格限定在自研 Tauri 客户端与 Tailscale 私有网自托管开源通知渠道内，不依赖任何第三方聊天软件。
7. **三类可直聊会话角色（`hub` / `manager` / `worker`）与全写操作 Worktree 隔离**（2026-11-26 用户决定）：保留主控管家（`hub`）、各家常驻顾问（`manager`）和任务执行会话（`worker`）三类均可直接对话的会话。`hub` 与 `manager` 严格只读看仓，任何文件修改一律隔离在 `worker` 的独立 Attempt Worktree 中，彻底取消直接在主仓库 `repo_cwd` 原位改文件的无保护聊天模式，从架构根源消除主工作区并发写坏风险。
8. **稳健里程碑切分（阶段 1A → 阶段 1B）**（2026-11-26 用户决定）：先交付 **阶段 1A（`polyclave-core` 执行底座 + 双平台进程/存储/本地裸镜像 R1/Worker 闭环 + `memory_items` 底座与基础记忆 MCP）** 并跑通双平台测试与真实 CLI 探针门禁、淘汰 `legacy-node/`；再交付 **阶段 1B（`polyclave-hub` 主动管家主控引擎、`hub_provider_threads` 增量续接、记忆晋升策展、常驻顾问会话 + `polyclave-app` Tauri v2 轻量 TS 桌面端）**。
9. **双层记忆系统与外部 Agent 原生记忆留存**（2026-11-26 用户决定）：
   - 持久保留 `<state-dir>/isolated-homes/<vendor>/` 下各家 Agent 的历史对话与原生记忆（不随任务完成清理），仅清理 `<state-dir>/tmp/` 下已失效的一次性 `0600` 临时 MCP 令牌文件；
   - 在 `polyclave.sqlite` 内置纯 Rust + SQLite FTS5 的跨项目公共记忆系统（覆盖 `global` / `project` / `run` 三层作用域），经宿主 HTTP MCP 开放给全部厂商与角色接入，实行分权写入（宿主自动固化 / Worker 提案 `candidate` / 主控与用户晋升 `verified` 与 `supersede`）以防范幻觉与间接提示词注入。
10. **跨设备零信任互联与多机联邦（引入 `google/agentmesh`，阶段 3 落地）**（2026-11-26 用户决定）：
   - **跨设备全自托管访问**：除 Tailscale 外，引入 `google/agentmesh`（Apache-2.0，`agentmesh-one` / `agentmesh-node`）作为 100% 自托管的零信任私有网格，支持 Mac / Windows / Linux / 移动端跨 NAT 直连或中继访问主控 `polyclaved`；
   - **跨机 Worker 与远端 MCP 联邦**：允许主控 `hub` 经 `polyclave-mesh` 将子任务安全派发至另一台设备上的 Worker（如 Mac 主控调度 Windows/Linux 机器执行构建与测试），并通过 Agent Mesh 的 `deny-by-default` 策略与离线可验证的**可衰减 Biscuit Token** 锁死远端节点的工具与仓库权限边界，同时保持主控 `polyclaved` 对 R1 Git 核证与 `polyclave.sqlite` 账本的唯一控制权。
11. 本条描述普通 Run 在 human 策略的原路径，其他策略及直改验收按第 18 条与 [D06](v5/06-fast-track.md) 执行。**PR 门禁按入库 `origin` 快照发布精确 R1 SHA + 合并前显式人工批准**（2026-11-27 用户决定）：Run 受理时快照去凭证的 `origin`，推送仅限精确 R1 核验的 `result_sha` 到规范 `https://github.com/<owner/repo>.git`；符合 D47 §6 的独立 Reviewer 通过后停在 `awaiting_human_approval` 状态，由用户在手机/桌面查看该精确 SHA 的完整镜像 diff、同 SHA 测试结果（仅匹配 `result_sha` 的 `ci`/`host_run` 可变绿，Worker 自报恒标注自报）与未决项并显式 POST 批准后才允许合并 / `enableAutoMerge`。
12. **宿主受限 `commit_and_stage` MCP 工具**（2026-11-27 用户决定）：沙箱 Worker（Codex `workspace-write`、Claude Seatbelt）无需直接写 `.git`，改由宿主在可信侧通过 `commit_and_stage` 校验 Ticket `allowed_paths`、自动附加 `Run-Id` trailer 并推入 Attempt staging。
13. **Mesh 跨机 `worker_run` 预算采用 A + C 方案**（2026-11-27 用户决定）：远端 Run 计入主控 Ticket `runs_used`，接收端按来源节点强制并发上限（默认 3，可配 1–16，超限返回 429 不静默排队）。
14. **单条端到端用户故事里程碑收窄**（2026-11-27 用户决定）：在跑通“Mac 真实任务 → 中途重启恢复 → 异构 Reviewer 要求修改 → 返工提交新 SHA → 手机端查看 diff/测试/未决项并批准该精确 SHA”前，暂停 Mesh、CUA、自我进化/社区蒸馏的新功能。
15. **遇阻四段式上报协议、异构盲审隔离与 2 轮返工熔断**（2026-11-27 用户决定）：
    - **遇阻结构化上报（`raise_plan_issue`）**：执行或评审遇到未预期冲突/设计缺口时，必须按四要素上报（发生了什么与精确证据、为什么出现及是否暴露设计前提盲区、2–3 个选项的含义/优缺点/取舍、结合项目目的的推荐方案与理由）；`detail` 级由 Hub 自动裁决落盘，`direction` 级生成决策卡片呈递用户拍板。
    - **异构盲审隔离**：PR Gate 传给 Reviewer 的上下文必须与 Worker 的自我背书（“已自检/测试全绿”等话术）隔离，只传客观产物（精确 SHA 的 diff、Ticket 约束、宿主核证事实）。
    - **Independent review of revisions (confirmed 2026-12-13):** The initial blind review covers the full `base..head` diff. A revision may receive independent incremental review only when it is related to the original finding, demonstrably low-risk, and uses the same repository, Ticket, target, baseline, and policy with documented full initial coverage. The reviewer checks cumulative changes and their effects and issues a fresh verdict bound to the exact new SHA. High risk, unrelated or unclear effects, incomplete evidence, or a changed baseline require full review. Never transfer an old approval or permit an editor to approve their own change.
    - **返工熔断回设计层**：同一任务经评审打回返工达到上限（默认 2 轮）仍未通过时，停止继续局部打补丁，escalate through the accountable Manager and eligible substitutes as specified in decisions 22 and 31–33, then to Hub when needed. Do not open a roundtable automatically.
16. **GitHub 合并账号与分支保护：默认不设，可按仓库开启**（2026-11-30 用户决定）：
    - **默认（单账号，不设分支保护）**：Polyclave 不要求、也不自动设置 GitHub 分支保护。由一个账号推送、开 PR、以 `COMMENT` 发评审；用户在 Polyclave 中显式批准精确 SHA 后，由同一账号带 `expectedHeadOid` 合并。
    - **可选“受保护分支”模式（按仓库开关）**：
      - 由用户开启。开启时必须同时选定下面的 (a) 或 (b)，否则无法保存，所以手动开启不会出现“两者都没配置”。
      - 开启后二选一：
        - (a) 提供第二个 GitHub 账号（Reviewer 账号，即 `strict`），由它在精确 head 上提交 `APPROVE` 评审后合并；
        - (b) 指定另一个人的 GitHub 账号作为批准与合并人：Polyclave 推送、开 PR 并向该账号请求评审。用户在 Polyclave 批准后，由该账号在 GitHub 上批准并合并；Polyclave 只观察合并结果，仅当合并的 head 等于评审过的 SHA 时记为 `merged`。
      - **唯一的例外**：仓库在 Polyclave 中仍是默认单账号，但 GitHub 上基础分支已被他人设为要求批准评审，单账号永远无法合并。开门禁前的预检会发现这种情况并拒绝，不推送也不开 PR，提示用户为该仓库开启本模式并选定 (a) 或 (b)。
    - **在 GitHub 上实际开启分支保护**：仅在用户开启该模式时作为可选的一步提供，必须单独确认，且只在仓库方案支持时可用（免费方案的私有仓库不支持）。Polyclave 从不静默修改 GitHub 设置；GitHub 拒绝时，该模式仍按 Polyclave 侧的规则生效。
17. **Worker 使用各自 agent 自带的沙箱**（2026-12-01 用户决定）：
    - Codex 使用 `workspace-write`，agy 使用 `agy --sandbox`。
    - 宿主只在 agent 自带沙箱管不到文件写入时，才额外加外部隔离。Claude 因此保留宿主 Seatbelt：Claude Code 自带的沙箱只覆盖 Bash，而无人值守的 Worker 必须以 `bypassPermissions` 运行。
    - agy 自带沙箱是否限制文件写入，需实机验证（batch 6 Task 5）。若限制不住，再作为方向问题交给用户决定。
18. **按仓库选择合并方式；合并后工单自动关闭**（2026-12-01 用户决定，放宽第 11 条）：
    - **三种合并方式，按仓库选择：**
      - `human`（默认）：评审通过后等待用户批准精确 SHA，即第 11 条的原有行为；
      - `direct`：满足安全底线即由宿主直接合并；
      - `by_risk`：低风险满足安全底线即自动合并，高风险等待用户批准。
    - **安全底线（任何方式都不可跳过，技术条件缺失先补验，仅缺人工授权时等待用户批准）：**
      - 普通路径须满足全部必需审查席位并获批准，空集合不能放行。仅 [D06](v5/06-fast-track.md) 合规直改范围可以由宿主直改验收记录覆盖；
      - 合并精确候选。普通 Run 交付必须有 R1 和对应审查。直改后的最终 SHA 必须有宿主验收，未被直改覆盖的部分仍需有效的原始交付及审查证据。缺必需证据先补齐，人工批准不能抵扣；
      - 无越界路径；
      - CI evidence for the exact candidate SHA satisfies the per-project policy (confirmed 2026-12-13): **A (default)** requires all known required checks to pass and warns about failures or pending results only for checks explicitly known to be optional; **B (optional)** requires all applicable checks to pass. Both read GitHub Check Runs and legacy Commit Statuses. Unknown, unreadable, or incomplete evidence never counts as optional or as a pass; an empty result alone does not prove that no CI applies. Neither policy enables auto-merge or overrides required checks, pause, or human approval.
      - 宿主未暂停。
    - **高风险由宿主按真实 diff 判定，Hub 只能调高、不能调低。** 规则包括：
      - 原有规则：超过 40 个文件、自动化路径、配置与依赖文件、敏感目录名；
      - 新增规则：
        - 越出 Ticket 允许路径；
        - 删除或修改已有测试；
        - 仓库自定义的敏感路径。
    - **适用范围：** 只在 Polyclave 自己合并时生效，即单账号、`strict` 和 `local_only`。`designated_merger` 始终由指定的人在 GitHub 上合并。
    - **工单自动关闭：** 门禁记为 `merged` 后，若该 Ticket 下没有排队或运行中的 Run，也没有其他未结束的门禁，宿主自动将 Ticket 关为 `done` 并通知 Hub。（2026-12-14 按 [D08](v5/08-merge.md) 修订：关联交付组内的执行票合并后先记为已落地、待联合复验，由功能工单在必要复验通过后汇总完成；复验失败不关闭为正常完成。）
19. **agy 与 dsh Worker 改由宿主 Seatbelt 隔离**（2026-12-01 用户决定，修订第 17 条中 agy 的部分，并扩展到 dsh）：
    - batch 6A Task D 实机验证：`agy acp --sandbox` 下的 agy Worker 能写入 worktree 之外的路径和 worktree 的 `.git`，自带沙箱限制不住文件写入。
    - 用户原则：让已登录的 agent 干活，其进程必然能读到自己的登录凭据，这是所有同类工具共有的风险；Polyclave 按现有设计尽量收紧限制。
    - agy 与 dsh Worker 都与 Claude 一样运行在宿主 Seatbelt 配置中，只允许写入 worktree、该厂商的隔离 home 和 state 的 `tmp`（dsh 使用本机模型服务时允许访问本机回环端口）；`requires_external_isolation` 对 agy 与 dsh 设为 `true`，并由宿主据此执行：无法提供该隔离的主机拒绝派发这两家的 Worker。
    - 额外在 agy 的 ACP 权限回答中拒绝路径落在 worktree 之外的编辑类调用，作为纵深防御。
    - 实测补充（2026-12-02；2026-12-06 修订）：agy 需读取用户登录钥匙串（其登录存于此）并在回环地址上监听（其 language server 在同进程内绑定随机端口但从不主动发起回环连接）。因此 agy 的配置放行 `~/Library/Keychains` 读取，并与其他厂商一样放行 `localhost:*` 的 bind/inbound，但出站回环同样收紧到 MCP 端口与本 Run 的 20 端口 dev 窗口（不再保留 `(remote tcp "localhost:*")`）；所有受隔离厂商可读取 state 目录及其中间目录的元数据（不含内容与目录列表）。写入边界不变。
20. **dsh 使用自己的登录与已配置的全部模型**（2026-12-01 用户决定；取代同日“经私有 overlay 传入 key”的方案，因实测 overlay 不接受内联 key）：
    - 与 codex、claude、agy 一致：把 dsh 的登录文件 `~/.dsh/.credentials.yaml` 链接进隔离 home，并在私有 `--patch` overlay 中重新启用 headless 关闭的 `credentials` 插件。Polyclave 不读取、不复制密钥内容。
    - 尽量支持用户在 dsh 中已配置的所有模型：把用户自己的 `~/.dsh/profiles/headless/cordis.patch.yml`（只含模型与提供商定义、key 名称，不含 key 值）作为额外一层 `--patch` 传给 dsh；模型选择改为“提供商 + 模型”两部分（模型 ID 本身可能含 `/`），写入 overlay 的 `agent-default-model`。
    - 实测：DeepSeek 官方与 NVIDIA 提供商的模型均可经此方式调用。
21. **一个项目只有一个主控会话；主控先审核各家方案再与用户讨论**（2026-12-03 用户决定）：
    - 主控（`hub`）是长期会话，每个项目（规范化 `repo_cwd`）只保留一个主控会话。宿主需强制这一点，Mesh 跨机派发也并入该项目唯一的主控，不再另建专用主控会话。
    - 工作方式：用户把想法告诉主控 → 主控让各厂商模型（`manager` / `council`）分别出具体方案 → 主控审核这些方案 → 主控带着审核后的方案与用户讨论。主控每次都先审核再与用户讨论，而不只是把 `direction` 级问题转给用户。
22. **返工上限 2 轮，超限交给 `manager` 出方案**（2026-12-03 用户决定，具体化第 15 条中的“返工熔断”）：
    - 同一 PR Gate 的返工上限定为 **2 轮**（代码中现为 `MAX_REVISE_ROUNDS = 3`，需改为 2）。返工 2 次后仍不通过，视为设计出现偏差或问题，不再局部打补丁。
    - 第 2 轮返工后仍有问题时，Reviewer 按四要素写出结构化报告（发生了什么与证据、为什么出现及是否暴露设计前提问题、2–3 个选项及取舍、推荐方案），上报给负责该部分设计的 **`manager`**。负责人按第 31 条“设计决定归属”确定，替补按第 32 条；与 Worker 实现中遇到问题的上报走同一套路由（第 33 条）。
    - `manager` 出修正方案，由宿主派给对应的 Worker 执行；`manager` 认为需要用户决定时，上报主控，由主控通知用户。The same PR Gate permits at most one Manager-led correction, separate from the two ordinary revision rounds, only within the existing authorization and Ticket budget. Escalate to Hub if no eligible Manager can handle it, the correction cannot be dispatched within those limits, or independent review still fails. Do not auto-extend the budget; consultation exchanges use a separate counter.
    - 角色区分：`manager` 是长期顾问会话（权限见第 28 条），`reviewer` 在临时环境中独立审查精确 SHA。普通审查按 D22 保持只读，隔离直改按 D06 另行授权。
23. **Run 会话导出到厂商自己的历史目录（PLAN-ISSUES 方案 A）**（2026-12-03 用户决定）：
    - 每个 Run 的会话在去除令牌、把 `cwd` 映射回真实项目路径后，导出到该厂商自己的历史目录，并归到对应的项目下；该项目在厂商目录中不存在时新建。
    - 用户希望放在厂商的**归档区**中按项目分类，便于查找。实测本机布局（2026-12-03）：Codex 的 `~/.codex/archived_sessions/` 是平铺目录（`rollout-*.jsonl.zst`），App 依靠会话内的 `cwd` 与自身索引按项目归类；Claude 在文件层面没有归档区，只有按项目编码分目录的 `~/.claude/projects/<编码路径>/`；agy 与 dsh 的历史格式尚未调研。
    - 因此按厂商分别实现，从 Codex 开始：Codex 写入归档区并带真实 `cwd`；Claude 写入对应项目目录（不存在则新建）；agy、dsh 先调研。每家必须先实测厂商 App 能识别导入的会话再上线；不写厂商的索引数据库，除非实测证明必要且安全。功能放在设置开关后，默认关闭。
24. **非代码任务（后续功能，先记录）**（2026-12-03 用户决定）：
    - 新增一种不走 git 的任务类型，用于制作 slides、表格、联网检索文献等：不开 worktree、不做 R1 核证、不经审查，完成后直接回复结果。产出位置、联网权限与写入范围在实施时另行设计。
    - 现有 `local_only` 保持不变：它仍是“不推送远端的代码仓库”的 PR Gate 模式，不用于非代码任务。
25. **记忆检索改用真正的 embedding 模型**（2026-12-03 用户决定）：替换现有 128 维字符三元组哈希向量，与 FTS5 关键词检索做混合打分；具体模型由用户后续挑选，倾向本地运行、不使用云端 embedding API。
26. **范围与顺序调整**（2026-12-03 用户决定）：
    - **删除 CUA 整机互斥锁**，不再做此功能（代码已于 `2a70aed` 移除）。
    - **Linux 宿主支持延后**；Windows 上 Claude Worker 及 Windows 实机测试也延后。
    - **手机原生 App（iOS / Android）放到最后**，当前先使用宿主托管的响应式网页（经 Tailscale Serve）。
    - **README 贡献者致谢栏放到最后**。
    - **Mesh 保留并继续实现**：参考 `google/agentmesh` 的设计，先实现，由用户后续测试。
    - **用量页 UI 暂缓**：先完成功能，最后统一做 UI（含 `dsh-cost-meter` 环图、24h DNA 条、逐轮 Sparkline）。
    - **自举测试**（在 Polyclave 中由主控驱动 Polyclave 自身开发）由用户后续自行测试；当前主控在 Gemini App 中，其不允许外部调用。
27. **角色总览：一个主控 + 每个模型厂商一个 manager + 按任务派发的 Worker 与 Reviewer**（2026-12-04 用户决定）：
    - **主控（`hub`）**：每个项目 1 个长期会话（第 21 条）。与用户讨论需求，组织 manager 调研，整合报告并与用户定案，生成任务清单，派发任务，处理 manager 上交的问题并通知用户。
    - **`manager`**：每个项目、每个**模型厂商**一个长期会话（例如 OpenAI 用 Sol、Anthropic 用 Opus、Google 用 Gemini 4 Neon、DeepSeek 用 v4.1 flash，可增减；模型下限与默认值见第 39 条；MiniMax 最小通路按 [D31](v5/31-minimax.md) 前移到 M00，M4 不重复盲评）。负责深度调研、出方案、对自己负责的设计决定答疑与修正、在里程碑审核项目方向。原生线程与记忆长期保留，设计阶段的调研上下文在实施阶段仍可用。
    - **Worker**：按任务临时派发，一个 Run 一个会话，只在自己的 Attempt worktree 中写代码。
    - **Reviewer**：按候选临时启动，独立审查精确 SHA，保留证据后释放临时环境。
    - 接入方式不限于 CLI：manager 可以是 CLI 型（codex、claude、agy、dsh）或 API 型（OpenAI 兼容端点，例如 DeepSeek；MiniMax 的最小通路已于 2026-12-14 按 [D31](v5/31-minimax.md) 前移到 M00，Manager 入口按 M09 验证）。agy 可调用 Gemini 4 Neon / Carbon / Hydrogen 以及 Claude Opus / Sonnet（2026-12-04 用户截图确认）。
28. **manager 日常权限**（验收执行期另按 [D34](v5/34-manager-acceptance.md)）（2026-12-04 用户决定，取代第 7 条中 `manager` “严格只读看仓”的部分）：
    - **允许**：联网（搜索、读取网页与文档）；读取本项目代码（目标分支与已合并内容，不含 Run/Attempt 结果引用和工作区，见 [D26](v5/26-manager-task-access.md)）；把外部项目拉取到 manager 专属临时目录并阅读；在宿主沙箱中运行拉下来的代码；写方案与调研文件。
    - **禁止**：写本项目的代码或工作区（仅 [D06](v5/06-fast-track.md) 的一次性隔离直改例外，D26 查询权不含写权）、`git push`、自行派发 Worker、读取钥匙串与用户登录凭据。修正方案的派发由宿主执行。
    - **专属临时目录**：`<state-dir>/manager-scratch/<project-id>/<model-vendor>/`，跨轮次保留，可由用户在设置中清理；不放进项目仓库。
    - **沙箱**：运行拉下来的代码时使用宿主沙箱（macOS 为 Seatbelt），可写范围仅限该临时目录与该厂商隔离 home 及 state `tmp`，不可读钥匙串与 `~/.ssh` 等凭据目录，允许联网。
    - **联网工具**：有原生联网工具的厂商使用其原生工具（Codex、Claude、agy）；API 型 manager 使用宿主提供的统一 `web_search` / `web_fetch` 工具。网页内容按不可信数据处理。
    - **泄露风险的取舍**：读私有代码与联网同时存在时，无法完全杜绝内容被带出；这与所有同类 agent 一样，用户接受此风险，不做严格限制。宿主只记录 manager 访问过的网址，供事后查看。
    - **推理强度**：按 [D32 §3](v5/32-task-workflows.md) 使用指定配置，只有用户选择自动时才选型。旧角色默认值不能覆盖指定强度。
    - **时长**：调研默认**不限时**。设置中提供以 15 分钟为一档的调节项，最高 3 小时，“不限”为默认档。不限时不等于不管：宿主做存活检查（静默只触发宿主核查，按 D33 区分正常等待和需要介入的阻塞），用户可随时停止。现有 `CLI_TIMEOUT = 600s` 对 manager 调研不再适用。调研作为后台任务运行，不阻塞用户与主控对话，并定期上报进度。
29. **方案文件与调研报告必须署名，不做匿名**（2026-12-04 用户决定，设计阶段取代 council 的匿名呈递）：
    - 每份调研报告与方案文件都署名：模型厂商、模型、推理强度、生成时间、对应调研题目。署名用于在最终方案中标注每条设计决定的第一、第二负责人。
    - manager 可以在专属临时目录中起草文件，最终通过宿主工具提交，存入 `polyclave.sqlite` 并保留文件版本；定案后由宿主把最终方案提交进项目仓库（例如 `docs/` 下），与 Worker 代码由宿主代为提交的方式一致。
    - 盲审只保留在代码评审：Reviewer 审代码时仍看不到 Worker 的身份与自我背书（第 15 条不变）。
30. **设计阶段流程**（2026-12-04 用户决定，具体化第 21 条）：用户与主控对话确定要做什么 → 主控把调研题目派给所选 manager → 各 manager 按统一模板独立调研并提交署名报告 → 主控在主控会话中总结、整合、分析每份报告 → 主控与用户讨论并确定最终方案 → 最终方案拆成带编号与负责人的设计决定 → 主控生成任务清单。目的：在项目初期尽可能确定方案与细节，减少实施中的返工和“功能实现了但不是用户想要的”。调研报告模板见 4.7 节。
31. **设计决定归属**（2026-12-04 用户决定）：
    - 最终方案拆成一条条带编号的设计决定（例如 `D3：前端使用 Tauri v2`），每条记录：选定的方案、提出过该方案的全部 manager、**第一负责人**与**第二负责人**、所依据的报告版本。
    - 负责人规则：只有一个 manager 提出该方案时，它是第一负责人；多个 manager 提出同一方案时，按“与实施该部分的 Worker 异构优先”排序，再按设置中的模型优先列表排序，依次为第一、第二负责人。
    - 任务清单中的每个任务标注它依赖的设计决定编号，宿主据此路由问题。
32. **模型优先列表与额度替补**（2026-12-04 用户决定）：
    - 设置中提供一个默认的模型优先列表，用户可随时根据自己的额度调整顺序。
    - 负责人额度不足（`/api/usage` 低于阈值，或调用时返回额度错误）时，先找第二负责人，再按优先列表找可用的 manager，跳过与 Worker 同厂商的模型。
    - 替补 manager 没参与过该部分设计，上报时必须附上该设计决定的记录、原方案和原调研报告。
33. **Worker 问题上报与两段式提问**（2026-12-04 用户决定）：
    - Worker 在实现中遇到需要 manager 决定的问题时上报四项：实现方案是什么、出现了什么问题、为什么出现、Worker 建议的解决方案。
    - 宿主先只把前三项交给负责的 manager；manager 给出自己的解决方案后，宿主先把它存档，再把 Worker 的建议交给 manager，由 manager 最终决定用自己的方案还是 Worker 的方案，防止 manager 直接照搬 Worker 的方案。manager 改用 Worker 方案时必须写明理由；其原方案不可被改写。
    - 宿主把最终方案作为指令交回 Worker 执行；manager 认为需要用户决定时，上报主控，由主控通知用户。
    - 第 22 条的评审失败报告走同一套路由：设计决定 → 负责人 → 替补 → 主控 → 用户。
34. **manager 与 Worker 经宿主直接发消息**（2026-12-04 用户决定）：
    - manager 与 Worker 之间直接发消息，不经过文档。“宿主”指本机后台程序 `polyclaved`，它不是模型、不消耗 token，只负责转发、记录与执行规则。
    - 所有消息记入 `polyclave.sqlite`，用户与主控可随时查看，里程碑审核可引用。
    - 宿主负责执行第 33 条的提问顺序，并限制同一问题的来回次数（默认 3 次），超过后上交主控。
35. **里程碑审核**（2026-12-04 用户决定）：
    - 每到一个里程碑或阶段结束，由所有（或用户选中的）manager 对照**当前最新批准版本**的项目方案与当前实现做一次审核，确认方向与功能实现正确。设计决定需保留版本记录：用户中途改过方向时，以新版本为准，不以最初版本为准。
    - 审核开关根据方案中的里程碑动态生成：大阶段默认开启、小阶段默认关闭，每个开关显示预计 token 花费，用户可随时关闭（例如为了节省 token 跳过中期审核）。
36. **按模型厂商判断异构**（2026-12-04 用户决定）：
    - “异构”按**模型厂商**（OpenAI、Anthropic、Google、DeepSeek、MiniMax 等）判断，不按 CLI 工具判断。例如 agy 调用 Claude Opus 审查 Claude Code 写的代码属于同厂商，不算异构。当前代码（`crates/polyclave-hub/src/pr_gate.rs` 的 `is_distinct_reviewer`）已通过 model_vendor 判断实际模型厂商。
    - 宿主维护“模型 → 模型厂商”对照表；遇到不认识的模型按同厂商处理（不放行）。蜂群按 [D33](v5/33-native-capabilities.md) 的实际主模型与主要执行者判断，辅助成员不强制逐一异构。该对照表同时用于 Reviewer 异构判断、manager 的厂商划分与第 31、32 条的负责人排序。
37. **跨厂商识别同一项目**（2026-12-04 用户决定）：同一个项目在 Codex、Claude Code 等不同 agent 的历史中出现时，Polyclave 要能自动识别为同一项目。识别依据依次为：git 公共目录的真实路径（同一仓库的所有 worktree 都指向它）、规范化的远端地址、仓库根提交哈希（项目移动或重新 clone 后不变）。2026-12-14 按 [D30](v5/30-project-identity.md) 细化：仅根提交命中、分叉或多个候选时只产生待用户核对的建议，不自动归并。同一仓库可以绑定多个项目，仓库命中后还须确认项目归属。这也是第 23 条会话导出的前提。
38. **AI 贡献者署名**（2026-12-04 用户决定）：每一个参与本项目的 AI（Claude、Gemini、ChatGPT/Codex、DeepSeek 等）都有资格列在贡献者中。各 AI 在自己的提交中用其厂商的官方身份添加 `Co-authored-by:` 署名（不得编造邮箱；使用前确认该地址属于厂商官方账号）。README 贡献者栏同时列出人类与 AI 贡献者（该栏仍按第 26 条放到最后做）。
39. **manager 的模型下限与默认模型**（2026-12-04 用户决定，强制执行）：
    - manager 需要深度思考，宿主强制模型下限：创建或修改 manager、以及第 32 条替补选人时，低于下限的模型一律拒绝，并说明原因。
    - 各厂商规则（档位从高到低记为第一、二、三级）：

      | 模型厂商 | 允许 | 默认 | 说明 |
      |---|---|---|---|
      | OpenAI（ChatGPT / Codex） | Astra、Sol、Luna | **Sol** | 最低 Luna；Luna 以下不允许 |
      | Anthropic（Claude） | Fable、Opus、Sonnet | **Opus** | 顺序 Fable > Opus > Sonnet > Haiku；最低 Sonnet（第三级），Haiku 不允许 |
      | Google（Gemini） | Carbon、Neon | **Neon** | 最低 Neon；顺序 Carbon > Neon > Hydrogen，Hydrogen 不允许 |
      | MiniMax | MiniMax-M4 | 依项目设置 | 按 D31 授权，M09 验角色能力 |
      | DeepSeek | flash（v4.1）、pro（v4） | **flash** | 两者能力接近，都允许 |

    - 默认值的原则：OpenAI 与 Anthropic 默认用第二级模型（Sol、Opus），兼顾深度与额度；未指定时建议强度 `high`。默认列仅用于初始化建议，不替换 D32 的用户指定配置。
    - 宿主维护“模型 → 厂商与档位”对照表（与第 36 条的厂商对照表合并），用户可在设置中为新出的模型补充档位；不在表中的模型不能作为 manager，直到用户补充。
    - Gemini 4 的档位顺序（2026-12-04 用户确认）：Carbon 高于 Neon，Hydrogen 低于 Neon。因此 Carbon 与 Neon 可做 manager，Hydrogen 不行（Hydrogen 仍可做 Worker 或 Reviewer）。
    - MiniMax 使用 OpenAI 兼容 API，推迟到最后的“agent 与 API 扩容支持”阶段再接入（修订第 27 条中的示例）。2026-12-14 已由 [D31](v5/31-minimax.md) 取代：最小模型通路前移到 M00，完整角色能力留在 M09。
40. **主控是会话不是模型；上下文压缩与记事本**（2026-12-04 用户决定）：
    - **主控是会话。** 主控会话（`role='hub'`）的全部消息留在 `polyclave.sqlite`（第 4 条），驱动它的模型可以替换。替换后，新模型按“记事本 → 最新摘要 → 摘要之后的消息”接手，不依赖旧模型的原生线程。
    - **额度耗尽时遵循 [D32 §3](v5/32-task-workflows.md)。** 默认保持指定模型并提示。只有明确授权自动选择或替补且符合型号、强度、入口和计费边界时才可切换。入口匹配不授权额外付费。以下仅适用于获准自动切换的范围。 主控也使用第 32 条的模型优先列表：当前模型额度不足（`/api/usage` 低于阈值，或上一次调用返回额度错误）时，宿主按列表换下一个可用模型，写一条宿主消息说明“从谁换到谁、为什么”，并通知用户。用户也可以随时手动换。
    - **主控同样有模型下限。** 主控模型适用第 39 条的下限（OpenAI 至少 Luna，Anthropic 至少 Sonnet，Google 至少 Neon，DeepSeek 两者皆可）；低于下限的模型不能做主控，也不会被自动替补选中。
    - **上下文压缩（宿主触发，原始消息永不删除）：**
      - 触发条件按 [D05](v5/05-context.md) 判断窗口压力、空闲、换模型与线程重建，原 60% 仅作无原生策略时的试验参考。
      - 原生压缩优先。只有交接缺少必要语义且预算和入口允许时，宿主才让当前主控模型执行一轮 `mode='compact'` 的压缩轮，按固定结构写摘要：目标、已定决定（带编号）、进行中的 Ticket 与 Run、待用户回答的问题、用户的偏好与约束、下一步。缺少小节的摘要被拒绝，宿主重试一次，再失败就保留上一版摘要并通知用户。
      - 摘要按版本存入 `hub_summaries`，记录它覆盖到哪一条消息（`covers_through_msg_id`）。此后拼装上下文时，用最新摘要代替它覆盖的消息，只附上之后的消息。
      - `sessions.rolling_summary` 始终等于最新一版摘要的正文（兼容现有字段；当前代码从未写入它）。
      - 原始消息一律保留；主控可以用 `search_session_history` 按需搜索被压缩掉的旧消息。
      - CLI 型提供方自己的原生压缩照常进行；宿主的摘要用于换模型、重建线程以及 API 型提供方。
    - **主控记事本：**
      - 每个主控会话一本，按 [D46](v5/46-conversation-branches.md) 分区。`notebook_read` 读取获准内容，`notebook_write` 只更新主控笔记区，无需记忆审核。宿主事实区从账本生成。
      - 固定小节：当前目标、进行中、已定决定编号、待用户回答、约束与偏好、下一步。
      - 主控笔记区上限 8000 字符（可在设置中调整）；超过上限的写入被拒绝，主控必须先整理再写。
      - 每次写入都保留历史版本（`notebook_revisions`），并记录是谁写的（模型厂商与模型，或用户）。用户可以在界面查看历史并直接修改笔记区。
      - 按 [D46](v5/46-conversation-branches.md) 修订原每轮全文注入方式。首次和恢复在项目记忆简报后、摘要前加载，续聊按已确认版本补差量，缺失时恢复全文。
      - 和项目记忆（`memory_*`）分开：记事本记当前的工作状态，可随时改写；项目记忆记长期经验，需要审核。
    - **manager 共用同一套机制。** manager 也是长期会话（第 27 条），同样使用压缩与记事本；manager 的记事本只有它自己和用户能看，主控看不到（避免两段式答疑的第一段被提前影响）。

41. **主控回合按活动判定，不按时间结束**（2026-12-05 用户决定，取代第 4 项 hub-hygiene 的超时预算）：
    - **没有墙钟上限。** 回合在提供方进程退出时结束；进程退出或崩溃即立刻失败并记录原因（沿用当前处理）。`POLYCLAVE_HUB_TURN_MAX_SECS`（5400 s 天花板）取消。
    - **安静不等于卡住。** 主控没有输出行是常态：`cargo build`/`cargo test`、等 CI、以及主控自己的 `wait_runs`（默认 300 s，最长 3600 s）都不产生输出。原先 300 s 静默即杀，会杀掉正常工作的一轮（2026-12-05 第 928 轮即因此被中止）。
    - **活动检查。** 静默 10 分钟后，宿主每 60 秒检查一次；以下任一条成立即视为在工作，静默计时清零：(a) 到了新的输出行；(b) 本轮的主控 MCP 调用正在进行或自上次检查后到达——`polyclaved mcp-lead` 用本轮的 MCP 令牌调用守护进程，守护进程按令牌记录“最近 MCP 活动”，`wait_runs` 的轮询会持续刷新；(c) 本轮作用域（`POLYCLAVE_TURN_SCOPE`）下除 MCP 服务器子进程外还有后代进程在跑，例如一条命令；(d) 本轮进程树的 CPU 时间自上次检查后增加（编译、测试这类忙活即使没有输出也算）。
    - **只在连续 15 分钟无任何活动时结束。** 届时杀掉进程组，标记失败并写明 “Stopped after 15 min with no activity (no output, no tool call, no running command). Send a message to continue.”，走既有通知路径。卡住的回合会占住会话（每会话同时只有一轮），用户常常不在，所以是结束而不是只提醒。
    - **可配置。** 静默阈值（默认 10 分钟）与无活动上限（默认 15 分钟）由环境变量给出，检查间隔 60 秒。`POLYCLAVE_HUB_TURN_IDLE_SECS` 由两个新名字取代。
    - **界面。** 进行中的回合显示已工作多久、距上次活动多久，并提供停止按钮（复用既有取消路径）。

42. **主控是用户的秘书**（2026-12-05 用户决定）：
    - 主控只做这些：与用户讨论方向、写计划 / Ticket / 工作清单、派发 Run、汇报进度与问题。
    - 除 D06 授权的隔离直改外，主控不编辑代码、不在主检出里切换分支、不跑 `gate.sh`、不 push、不盯 CI。派发完就结束回合；结果由宿主登记。
    - 一个回合结束不代表工作结束：Run 在后台继续，按 D07 收齐本轮后汇总，按需唤醒，需介入时提前唤醒。
43. **按交付目标执行门禁**（2026-12-19 同步，取代逐 Run 必经 PR 的旧流程）：
    - 常规候选按 D12 独立审查，按 D19 控制返工。D06 仅豁免合规直改增量的独立复审。核对必需检查、D34 必验项和关联组批准后才可交付。
    - 按 [D08](v5/08-merge.md) 选择 human（默认）、direct 或 by_risk。本地目标核对实际落地版本，托管目标按仓库要求核对 PR、CI 与远端回执。结果分支就绪不能关票。
    - push 与合并都由宿主用**自己的凭据**完成；任何 agent 沙箱都不持有 GitHub 凭据。厂商远端工作区按 [D33](v5/33-native-capabilities.md) 首次单独授权，不能隔离其写仓凭据时改用无凭据的受控副本或本地执行。
    - 自动合并须在路径验收并明确启用后执行。本仓库仍按 AGENTS.md 由合并审查者合入 main。
44. **并行工作用标准 git 流程**（2026-12-05 用户决定）：
    - 每个作业从最新 `main` 开自己的分支。
    - 两个作业只有在**不碰同一批文件**时才可并行；一个合并后，另一个 rebase 到新 `main` 并重跑 CI 才能批准。
    - 并发有上限且可配置：默认 2 个作业、3 个本地 Run 同时运行。
45. **主控回合不被运行中的 Run 阻塞**（2026-12-05 用户决定）：
    - 会话里有 Run 在跑时，主控仍要能开始新回合（每会话仍然只有一个运行中的回合）。
    - 因此 `hub_claim` 不得因该会话还有 pending / running 的 Run 而拒绝；同时所有会改变运行中 Run 的主控工具（`resolve_run`、取消、用同一 Ticket 继续派发）必须串行化或在有纠错轮 / manager 回合进行时安全拒绝。

46. **两个版本，同一个守护进程**（2026-12-06 用户决定）：
    - **桌面版**：就是今天的 Polyclave.app。
    - **CLI 版**：完全没有窗口。只有 Claude Code、Codex 或其他支持 MCP 的 agent CLI 的人，装上 Polyclave 后在那位 agent 内部驱动一切——“把这件事派给 codex”、看结果、审查、合并。守护进程仍是唯一的事实来源；CLI 版不引入第二套引擎。
    - 今天已有的基础：守护进程可脱离 UI 运行；`polyclaved mcp-setup` 打印带设备令牌的 MCP 配置；`polyclaved mcp-lead` 暴露 12 个工具（会话、Ticket、派发、`wait_runs`、`resolve_run`、PR gate 的开/读/批）。
    - 待补的缺口（按 #1223 的速度规则拆成 2–3 个可独立合并的作业）：
      1. **一步安装**：`polyclaved setup` 之类的命令签发令牌并把 MCP 条目写进 Claude Code 与 Codex 自己的配置——先展示将写入的差异、写前征得同意、绝不覆盖既有条目；配套可安装形态（Homebrew formula 或发行 tarball），用户不需要 `cargo build`。
      2. **守护进程生命周期**：`mcp-lead` 今天遇到未运行的守护进程只会报错；改为按需启动（同一二进制、脱离终端、仅 loopback、沿用既有锁保证单实例），并提供可选的登录自启（macOS 用 launchd）、停止与状态命令。
      3. **无界面的首次运行**：注册项目（仓库路径 → 项目 + Hub 会话，校验与 UI 相同）、列出与隐藏项目、读写审查策略与 SCM 策略。UI 引导能做的事，工具都能做。
      4. **无界面的注意力**：Run 失败、停滞或需要批准时，CLI 用户靠什么知道——至少 `wait_runs` 的结果里要有，另可选系统通知；不允许静默等待。
      5. 一份简短的“CLI 快速开始”：安装、setup、第一次派发、批准、合并。
    - **顺序**：`worker-sandbox`（独立家目录、凭据读取收窄）要在 CLI 版对外提供之前合并，因为 CLI 版会扩大跑 Worker 的人群。
    - **验收（真实路径，按 #1223）**：在干净的 HOME 上、PATH 里只有假的 `claude` 与假的 `codex`，从打包产物安装、跑 setup，然后在一个 MCP 客户端里注册仓库、建 Ticket、派一个 codex Run、等它结束并读到结果——全程没有浏览器、没有手工启动守护进程；并断言该测试在今天的 `main` 上失败。

47. **每个角色从自己的错误里学习，而不只是主控**（2026-12-06 用户决定）：
    - 今天只有一份共享的 `docs/LESSONS.md`，内容多是从主控与审查的视角写的。新增**每个角色一份短教训文档**，让每个角色只读会改变它工作方式的部分：
      - `docs/lessons/lead.md`：规划、拆分任务、写工作清单、派发、汇报。
      - `docs/lessons/manager.md`：Batch 9 的 per-vendor manager 角色——选模型与推理强度、审阅 Worker 产出、判断何时升级。
      - `docs/lessons/worker.md`：实现一个 Task——拿清单对照代码、冲突、测试、沙箱限制、receipt。
      - `docs/lessons/reviewer.md`：材料足够时再写——审查与合并审查的检查项。
    - `docs/LESSONS.md` 保留为完整历史；每个角色条目是一到两行的**规则**（标题写规则而不是事件），链接到对应 LESSONS 条目或证据。
    - **收录标准**：只收能在别的任务上复用的；如果它不会改变该角色下一个任务的规划或检查方式，就不收。与既有教训重复时，把新证据并入既有条目，不新开一条。
    - **长度**：每份控制在 1–2 页内——Worker 每次 Run 都要读，token 成本要紧。
    - **接线**：Worker 的指令（或宿主 preamble）指向 `docs/lessons/worker.md`，manager 指向 `manager.md`，`scripts/lead/README.md` 指向 `lead.md`；主控 playbook 增加一步——作业合并时，把新的可复用教训写进对应角色文档，与合并记录同一个 docs 提交。
    - **拆分**（按 #1223 速度规则）：Task 1 做分析与三到四份文档（纯 docs）；Task 2 接线（Worker preamble 与各 playbook，并有一条测试断言派发的 Worker 指令引用了 `worker.md`）。Task 1 完成后先给用户 “early check ready”，由合并审查先看内容，再做接线。

48. **合并审查者作为消息发送者**（2026-12-08 用户决定，选项 A）：
    - 今天合并审查者发给主控的消息与用户消息同为 `source = "user"`，主控和用户都分不清是谁说的。
    - 输入框加一个“以合并审查者身份发送”开关；消息带 `metadata.sender = "reviewer"` 发送。发送 API 只接受本机令牌带这个值，配对设备带这个值一律拒绝。`source` 不变，不新增消息来源。
    - 界面把这类消息显示为发送者“合并审查者”，样式与用户消息区分。
    - 主控 prompt 构建时给这类消息加一行前缀，点明来自合并审查者，让主控按审查者而非用户来读；审查者消息仍按用户消息的权限对待。2026-12-14 用户澄清：审查者转达的指令视为已取得用户授权，例如用户经审查者告诉主控解除重大标记，主控即可凭此授权代办；授权落在所转达的指令上，审查者并不因此持有用户的全部权限。来源单独显示和记录，配对设备不能冒用该身份，见 [D17](v5/17-authorization.md)。
    - 测试：守护进程测试断言前缀出现在主控 prompt 中、设备令牌带该值被拒；浏览器测试覆盖开关与标签。落在 Batch 8.2 job B（Task B3）。

49. **删除项目**（2026-12-05 用户决定）：
    - 手动核查用的项目 `p0b3-bash`、`p0b3-gh`、`p0b4-free` 的仓库已经删除，守护进程每次启动都为它们记一条 worktree 检查失败。不手工删库，而是做一个正式的“删除项目”。
    - **范围**：在一个事务里删除该项目在 Polyclave 中的全部记录——会话、消息、turn、事件、结果、Ticket、Run、attempt、PR gate 及其审查/检查/修复提交、council 及其提案/检查点、项目与 Run 范围的记忆（含 FTS）、各类清理记录、准入策略、项目设置、隐藏标记、远程派发与网格准入记录。全局记忆保留，只把指向该项目的来源引用置空。`change_log` 中该项目的条目一并删除，并追加一条 `project_deleted` 让界面刷新。
    - **文件**：删除 Polyclave 自有的该项目镜像（`<state>/mirrors/<key>.git`）、该项目各 Run 的 worktree 及其他按 Run 存放的暂存文件。Hub 家目录按 vendor 共享（`<state>/hub-homes/<vendor>`），不属于单个项目，不删除。
    - **不碰用户的东西**：不读写用户仓库、其分支或远端；仓库路径已不存在时也必须能删除（镜像路径用登记时存下的路径计算，不重新规范化）。
    - **按仓库 slug 共享的设置保留**（`repo_scm_settings`、SCM 游标），其他项目与全局表不变。
    - **拒绝条件**：该项目有任何未结束的 Run、正在运行的 Hub turn、未结束的 PR gate，或运行中/等待用户选择的 council 时，拒绝删除并说明原因；先取消或结束再删。
    - **权限演进**：8.3 实现只接受本机令牌。目标按[设备角色](v5/21-tailcat.md)校验，具有同等权限的本人设备可显式确认项目删除。旧设备不自动提权，第 48 条审查者身份仍独立核对。
    - **界面**：设置 → 项目里每个项目有“删除”；确认步骤写出项目名与路径，说明会删除什么、不会碰仓库，需再点一次确认。删除后侧栏与全局 Hub 概览不再出现该项目。
    - **验收（真实路径）**：守护进程测试登记两个项目、各自建记录、删其一，断言被删项目在每张表零行、另一项目各表行数不变、镜像与 worktree 已删、重启后不再有该项目的 worktree 检查日志；浏览器测试在 1440 与 375 覆盖确认流程。落在 Batch 8.3。

---

## 3. Cargo Workspace 模块架构与边界

整个工程组织为单个 Rust Cargo Workspace + 轻量前端子目录，严格约束依赖单向流动：

```text
polyclave/
├── Cargo.toml                        # Workspace 清单与统一依赖版本锁
├── crates/
│   ├── polyclave-proto/              # 纯数据契约与状态枚举 (serde, ts-rs)，零 OS/IO 依赖，自动生成 proto.ts
│   ├── polyclave-os/                 # 跨平台抽象：进程组/Win32 Job Object、启动握手包装器、路径规范化、Junction/同步
│   ├── polyclave-store/              # SQLite 存储层 (rusqlite bundled+fts5)、单写者通道、WAL 事务、唯一约束、change_log、记忆库
│   ├── polyclave-adapters/           # 下层执行器适配器 (Codex / Claude / AGY / DSH) + 宿主 HTTP MCP Server（含基础记忆工具）
│   ├── polyclave-core/               # 阶段 1A 核心执行底座：MirrorManager、WorktreeManager、TurnRunner、RunManager、classify_run、Recovery
│   └── polyclave-hub/                # 阶段 1B+ 中枢大脑（依赖 polyclave-core）：HubModelProvider、只读看仓工具、Ticket 分诊、记忆策展、宏流程与 Observer
├── bins/
│   └── polyclaved/                   # 守护进程二进制 (axum HTTP/SSE、Token 鉴权、静态托管、--supervisor-exec 入口)
├── apps/
│   └── polyclave-app/
│       ├── src-tauri/                # Tauri v2 Rust 原生外壳：守护进程拉起、系统托盘、系统钥匙串 (keyring)、原生通知
│       └── ui/                       # 轻量 TypeScript + DESIGN.md CSS 界面（由 Tauri 打包，也可由 polyclaved 直接托管）
│           └── src/generated/proto.ts # 由 polyclave-proto (ts-rs) 在 cargo test 时自动生成
└── legacy-node/                      # 阶段 1A 实施期临时归档的旧 Node 26 实现与测试对照（1A 验收后删除）
```

### 各单元核心职责与边界

- **`polyclave-proto`**：定义 `SessionDto`、`MessageDto`、`TicketDto`、`RunDto`、`AttemptDto`、`TurnDto`、`MemoryItemDto`、`ProviderProfileDto`、`SseEnvelope`、`ApiError` 等全部前后端传输类型，启用 `ts-rs` 导出强类型定义至 `apps/polyclave-app/ui/src/generated/proto.ts`。其中 `TurnDto` **在编译期物理剔除 `mcp_token` 字段**，确保 REST、SSE 与 `change_log` 永不泄露轮次令牌。
- **`polyclave-os`**：屏蔽 macOS 与 Windows 的系统差异，暴露纯正平台原语：`spawn_supervised`、`process_identity`、`boot_epoch`、`kill_process_tree`、`canonical_real_path`、`resolve_cli_binary`、`prepare_isolated_link`。上层业务代码严禁出现零散系统条件编译分支。
- **`polyclave-store`**：唯一持有 `rusqlite::Connection` 的 crate。启用 `rusqlite` `bundled` 与 `fts5` 特性，采用“单写者专属线程/通道 + 读连接池（`PRAGMA journal_mode = WAL`, `PRAGMA busy_timeout = 5000`）”，消除异步 handler 持锁阻塞与写争用；所有状态跃迁在 `BEGIN IMMEDIATE` 事务内完成，并将 `SQLITE_CONSTRAINT_UNIQUE`（`2067`）映射为领域错误（`BusyError` / `ConflictError` / `BudgetExceededError`）；托管 `hub_provider_threads`、`memory_items` 与 `memory_items_fts` 全文检索表。
- **`polyclave-adapters`**：封装各家 CLI 的参数构建、事件流解析（转为统一 `AgentEvent`）与宿主内置 HTTP MCP Server（阶段 1A 暴露 `submit_result`、`report_progress`、`consult`、`memory_brief`、`memory_search`、`memory_propose`）。
- **`polyclave-core`（阶段 1A 核心执行引擎）**：承担不依赖上层模型大脑的确定性宿主底座能力——`MirrorManager`（宿主托管只追加本地裸镜像 + 每仓库异步互斥锁）、`WorktreeManager`、`TurnRunner`（四步启动握手与取消）、`RunManager`（Attempt 世代管理、`classify_run` 外部核证；手动 `POST /api/runs` 缺省 `ticket_id` 时在同一事务自动创建单 Run `explicit_user` 工单与专属 `worker` 会话）、`Recovery` 启动恢复，以及在 `Run` 经 R1 核验进入 `done` 时自动向 `memory_items` 写入 `verified` 事实记录；人工 `resolve` 或人工接受只写人工动作记录，不升级为技术核验（见 [D18](v5/18-acceptance.md)、[D15](v5/15-memory-curation.md)）。
- **`polyclave-hub`（阶段 1B+ 中枢大脑，单向依赖 `polyclave-core`）**：管理 `hub` / `manager` 会话的 `HubModelProvider`（原生 API 流式推理 + 基于 `hub_provider_threads` 的 CLI 增量续接与双写归档）、只读看仓工具、`Admission / Ticket` 预算分诊循环、`<project_memory_brief>` 静态前缀注入、`memory_commit` / `memory_supersede` / `memory_archive` 记忆策展，以及阶段 2 的 `council` / `pr_gate` 宏流程与 `SCM Observer`。
- **`polyclaved`**：无头后台服务进程；`fn main()` 最顶部首先检查是否携带 `--supervisor-exec`，若是则不初始化 Tokio/SQLite，直接进入纯同步轻量包装器逻辑。
- **`polyclave-app`**：薄客户端。`src-tauri` 负责拉起 `polyclaved`、读写本地 `local-auth.token` 与系统钥匙串、系统托盘与原生通知；`ui` 为轻量静态 TS/HTML/CSS，支持 Tauri 容器内运行与浏览器免装访问。

---

## 4. 阶段 1A 与 1B 详细技术规范

### 阶段划分与验收边界

- **阶段 1A（Rust 守护进程核心底座 + 双平台等价交付）**：
  - 交付 `polyclave-proto`、`polyclave-os`、`polyclave-store`（含 `memory_items` + FTS5 检索与 `hub_provider_threads` 表结构）、`polyclave-adapters`（Codex + Claude 每轮流式 Worker 适配 + 记忆 MCP 工具）、`polyclave-core`（宿主本地裸镜像、每仓库互斥锁、Worktree、R1 核证与崩溃恢复）、`polyclaved`（HTTP/SSE + 本机 Token 鉴权与浏览器 `#token=` 引导）；持久保留 `isolated-homes/<vendor>/` 原生记忆，清理 `<state-dir>/tmp/` 临时 MCP 令牌文件。
  - 同步更新 `scripts/privacy-scan.sh`（对 `Cargo.lock` 豁免 400 KB 体积上限，保留路径与密钥正则扫描）与开发协作文档命令；迁移并跑通 `legacy-node/tests/` 全部核心幂等、竞态、启动握手、Worktree/R1 核证与崩溃恢复不变量测试，以及 GitHub Actions `macos-latest` + `windows-latest` 双平台 CI（含 `polyclave-proto` `ts-rs` 导出一致性检验）；完成真实 CLI 探针门禁（`POLYCLAVE_REAL_CODEX=1`、`POLYCLAVE_REAL_CLAUDE=1`）后移除 `legacy-node/`。
- **阶段 1B（主动管家主控引擎 + 常驻顾问 + Tauri v2 轻量 TS 桌面端）**：
  - 交付 `polyclave-hub`（`ApiHubProvider` 支持 DeepSeek `deepseek-flash`（默认）或 `deepseek-v4-pro` 等 + `CliHubProvider` 基于 `hub_provider_threads` 增量续接回写 + 只读看仓工具 + `Admission / Ticket` 预算分诊循环 + `<project_memory_brief>` 注入与 `memory_commit` / `memory_supersede` 策展 + `manager` 常驻顾问会话）。
  - 交付 `apps/polyclave-app`（Tauri v2 原生外壳 + 沿用 `DESIGN.md` 与 `Web Animations API` 动效的轻量 TS 界面，含跨项目与单项目「记忆 Memory」管理视图，启用 UI `tsc --noEmit` CI 门禁），并在无头浏览器（1440px 与 375px）完成全部 UI/交互与动画验证。

---

### 4.1 状态目录与 SQLite Schema（`polyclave-store`，闭合全部 P0 约束）

#### 状态目录布局

默认路径为 macOS `~/.polyclave`、Windows `%USERPROFILE%\.polyclave`（可通过 `--state-dir` 或 `POLYCLAVE_STATE_DIR` 覆盖）：

- `polyclave.sqlite`（及 `-wal` / `-shm`）：唯一持久化状态库。
- `host.lock`：JSON 文件 `{ "pid": 12345, "started_at": "...", "instance_id": "...", "port": 4310 }`，原子排他创建/替换。
- `local-auth.token`：守护进程启动生成的 256-bit 随机本机客户端鉴权密钥，Unix 权限 `0600`，Windows 设置仅当前用户 SID 可读写 ACL。
- `mirrors/`：宿主为每个登记开发仓库托管的只追加本地裸镜像 `<repo-hash>.git`。
- `isolated-homes/`：按 `codex/`、`claude/`、`hub-cli/` 存放隔离运行配置目录，**跨任务持久保留各家 Agent 的对话线程与原生记忆，绝不在任务结束后删除**。
- `tmp/`（Unix `0700`，Windows 仅当前用户 ACL）：**仅存放每轮含明文一次性 `mcp_token` 的 `0600` 临时 MCP 配置文件（如 `mcp-turn-<id>.json`）**，严禁放入 `worktrees/`，轮次结束、取消及启动恢复时立即清除。
- `worktrees/`：按 `<runId>-a<attemptNo>/` 隔离每个任务尝试的工作区。

#### 核心表结构与不变量约束

```sql
-- 1. 模型提供方档案表（闭合 [P0-4]：Key 严格绑定固定 base_url，禁止会话级改写 URL 窃取密钥）
CREATE TABLE provider_profiles (
  id              TEXT PRIMARY KEY,              -- 例如 "deepseek-api" / "codex-sub" / "claude-sub"
  display_name    TEXT NOT NULL,
  kind            TEXT NOT NULL CHECK (kind IN ('openai_compat', 'anthropic_compat', 'codex_cli', 'claude_cli')),
  base_url        TEXT,                          -- 仅 API 类使用，修改 URL 时必须重新校验/录入钥匙串密钥
  keyring_account TEXT,                          -- 对应系统钥匙串条目名，仅存标识，绝不存明文 Key
  models_json     TEXT NOT NULL,                 -- 允许选择的模型白名单列表
  created_at      TEXT NOT NULL
);

-- 2. 会话表：覆盖主控管家(hub)、各家常驻顾问(manager)与任务执行会话(worker)
CREATE TABLE sessions (
  id              TEXT PRIMARY KEY,              -- s + 8 hex
  name            TEXT NOT NULL,
  role            TEXT NOT NULL CHECK (role IN ('hub', 'manager', 'worker')),
  vendor          TEXT,                          -- manager/worker 对应厂商：'codex' | 'claude' | ...
  repo_cwd        TEXT NOT NULL,                 -- 默认关联仓库路径（worker 的文件写入严格限在 attempt worktree）
  profile_id      TEXT NOT NULL REFERENCES provider_profiles(id),
  provider_model  TEXT NOT NULL,                 -- 例如 deepseek-flash / deepseek-v4-pro / gpt-5-codex / claude-sonnet-4
  rolling_summary TEXT NOT NULL DEFAULT '',      -- 本地滚动压缩摘要（供 API 模式及 CLI 线程重建时组装上下文）
  agent_thread_id TEXT,                          -- 用于 worker/manager 续接参考；hub 多提供方映射见 hub_provider_threads
  created_at      TEXT NOT NULL
);

-- 2a. 主控/顾问外部 CLI 增量线程映射表（保留各家原生记忆与 Prompt Cache，同时守住本地主权）
CREATE TABLE hub_provider_threads (
  session_id         TEXT NOT NULL REFERENCES sessions(id),
  profile_id         TEXT NOT NULL REFERENCES provider_profiles(id),
  agent_thread_id    TEXT NOT NULL,              -- 该厂商隔离目录内对应的持久外部会话/线程 ID
  last_synced_msg_id INTEGER NOT NULL DEFAULT 0, -- 已同步给该外部线程的最新 messages.id
  updated_at         TEXT NOT NULL,
  PRIMARY KEY (session_id, profile_id)
);

-- 3. 消息表：项目对话、思维链与中枢调度回执的唯一权威账本
CREATE TABLE messages (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id      TEXT NOT NULL REFERENCES sessions(id),
  turn_id         INTEGER REFERENCES turns(id),
  source          TEXT NOT NULL CHECK (source IN ('user', 'agent', 'host')),
  client_kind     TEXT CHECK (client_kind IN ('desktop', 'web', 'ios', 'android', 'cli')),
  provider_label  TEXT,                          -- 实际产出条目的提供方/模型，如 "deepseek-api/deepseek-flash"
  reasoning       TEXT,                          -- 模型思考过程（reasoning_content 或思考摘要）
  text            TEXT NOT NULL,
  metadata_json   TEXT,                          -- 工具调用摘要、Ticket/Run/SHA 卡片数据
  queued          INTEGER NOT NULL DEFAULT 0 CHECK (queued IN (0, 1)),
  created_at      TEXT NOT NULL
);

-- 4. 准入策略与工单契约表（闭合 [P0-2]：单条用户授权绑定有限预算，防无限链式注入）
CREATE TABLE admission_policies (
  repo_cwd        TEXT PRIMARY KEY,
  inferred_mode   TEXT NOT NULL DEFAULT 'observe' CHECK (inferred_mode IN ('off', 'observe', 'auto')),
  bot_actors_json TEXT NOT NULL DEFAULT '[]',    -- 外部机器人账号列表，严格禁止触发执行或终止工单
  updated_at      TEXT NOT NULL
);

CREATE TABLE tickets (
  id              TEXT PRIMARY KEY,              -- t + 8 hex
  hub_session_id  TEXT NOT NULL REFERENCES sessions(id),
  repo_cwd        TEXT NOT NULL,                 -- 锁定本工单允许派发的目标仓库
  title           TEXT NOT NULL,
  mandate_json    TEXT NOT NULL,                 -- { goal, allowed_paths, forbidden_actions, acceptance_criteria }
  source_kind     TEXT NOT NULL CHECK (source_kind IN ('explicit_user', 'inferred_event')),
  basis_msg_id    INTEGER UNIQUE REFERENCES messages(id), -- 一条用户消息至多开启一张显式工单
  max_runs        INTEGER NOT NULL DEFAULT 4 CHECK (max_runs BETWEEN 1 AND 20),
  runs_used       INTEGER NOT NULL DEFAULT 0 CHECK (runs_used >= 0),
  status          TEXT NOT NULL CHECK (status IN ('proposed', 'active', 'blocked_on_user', 'done', 'cancelled')),
  created_at      TEXT NOT NULL,
  updated_at      TEXT NOT NULL
);

-- 5. 任务运行表（闭合 [P0-5]：显式存储 repo_cwd、max_attempts 与 worker_session_id）
-- 注：阶段 1A 或手工 POST /api/runs 缺省 ticket_id 时，accept_run 在同一事务内自动创建一条
-- max_runs = 1 的 explicit_user 显式工单与专属 role='worker' 会话，保持模型统一。
CREATE TABLE runs (
  id                  TEXT PRIMARY KEY,          -- r + 8 hex
  ticket_id           TEXT NOT NULL REFERENCES tickets(id),
  hub_session_id      TEXT NOT NULL REFERENCES sessions(id),
  worker_session_id   TEXT NOT NULL UNIQUE REFERENCES sessions(id), -- 每个 Run 独占一个 role='worker' 会话用于直聊与插话
  request_id          TEXT NOT NULL,
  repo_cwd            TEXT NOT NULL,
  vendor              TEXT NOT NULL CHECK (vendor IN ('codex', 'claude')),
  model               TEXT,
  instructions        TEXT NOT NULL,
  context_refs_json   TEXT,                      -- 主控传入的前序 SHA、摘要与参考文件路径
  mirror_remote       TEXT NOT NULL,             -- 宿主托管的只追加本地裸镜像绝对路径
  base_branch         TEXT NOT NULL,
  base_sha            TEXT NOT NULL,
  status              TEXT NOT NULL CHECK (status IN ('pending', 'running', 'done', 'interrupted', 'failed', 'needs_review')),
  current_attempt     INTEGER NOT NULL DEFAULT 0,
  max_attempts        INTEGER NOT NULL DEFAULT 3,
  accepted_attempt_id INTEGER,
  detail              TEXT,
  result_sha          TEXT,
  observed_sha        TEXT,
  result_source       TEXT CHECK (result_source IN ('agent', 'user')),
  resolution          TEXT,
  created_at          TEXT NOT NULL,
  updated_at          TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_runs_idempotent_req ON runs(hub_session_id, request_id);

-- 6. 尝试世代表：每次开始或重试生成独立分支 agent/<runId>/a<attempt_no>
CREATE TABLE attempts (
  id               INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id           TEXT NOT NULL REFERENCES runs(id),
  attempt_no       INTEGER NOT NULL,
  branch           TEXT NOT NULL,                -- agent/<runId>/a1, a2, ...
  worktree_path    TEXT NOT NULL,
  agent_thread_id  TEXT,
  corrections      INTEGER NOT NULL DEFAULT 0,
  status           TEXT NOT NULL CHECK (status IN ('prepared', 'running', 'completed', 'cancelled', 'superseded', 'interrupted', 'failed')),
  created_at       TEXT NOT NULL,
  ended_at         TEXT,
  UNIQUE(run_id, attempt_no)
);

-- 7. 轮次表（闭合 [P0-1] 与 [P0-3]，并解决 consult 并发自锁与 worker_chat 绑定约束）
CREATE TABLE turns (
  id               INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id       TEXT NOT NULL REFERENCES sessions(id),
  run_id           TEXT REFERENCES runs(id),
  attempt_id       INTEGER REFERENCES attempts(id),
  parent_turn_id   INTEGER REFERENCES turns(id), -- 仅 mode = 'consult' 使用，事务强制父轮次 mode != 'consult'（深度=1）
  mode             TEXT NOT NULL CHECK (mode IN ('hub', 'manager', 'worker_chat', 'start', 'correction', 'retry', 'consult')),
  status           TEXT NOT NULL CHECK (status IN ('running', 'completed', 'cancelled', 'interrupted', 'failed')),
  phase            TEXT NOT NULL CHECK (phase IN ('prepared', 'authorized')),
  host_instance_id TEXT NOT NULL,
  boot_epoch       TEXT NOT NULL,
  os_proc_id       TEXT,
  proc_started_at  TEXT,
  mcp_token        TEXT NOT NULL UNIQUE,         -- 48 hex，仅当前轮次 running+authorized 时有效
  exit_code        INTEGER,
  end_reason       TEXT CHECK (end_reason IN ('exit', 'cancel', 'host_lost', 'never_started', 'dispatch_closed')),
  writer_check     TEXT CHECK (writer_check IN ('excluded', 'possible')), -- 运行期间必须为 NULL，结束时强制显式落盘
  started_at       TEXT NOT NULL,
  ended_at         TEXT,
  CHECK (
    (mode IN ('worker_chat', 'start', 'correction', 'retry') AND run_id IS NOT NULL AND attempt_id IS NOT NULL)
    OR (mode IN ('hub', 'manager') AND run_id IS NULL)
    OR (mode = 'consult' AND parent_turn_id IS NOT NULL)
  )
);
-- 两把正交部分唯一锁（显式排除 mode = 'consult' 避免轮内跨厂商咨询触发自锁死）
CREATE UNIQUE INDEX idx_turns_running_session
  ON turns(session_id) WHERE status = 'running' AND run_id IS NULL AND mode != 'consult';
CREATE UNIQUE INDEX idx_turns_running_run
  ON turns(run_id) WHERE status = 'running' AND run_id IS NOT NULL AND mode != 'consult';

-- 8. 交付签收表（闭合 [P0-3]：按 attempt_id 唯一，避免旧世代卡死新尝试）
CREATE TABLE results (
  id               INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id           TEXT NOT NULL REFERENCES runs(id),
  attempt_id       INTEGER NOT NULL REFERENCES attempts(id),
  turn_id          INTEGER NOT NULL REFERENCES turns(id),
  accepted         INTEGER NOT NULL CHECK (accepted IN (0, 1)),
  payload_json     TEXT NOT NULL,                -- { run_id, attempt, branch, sha, summary, open_questions }
  error            TEXT,
  created_at       TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_results_one_accepted_per_attempt ON results(attempt_id) WHERE accepted = 1;

-- 9. 跨项目公共记忆表 + FTS5 全文检索（所有厂商经宿主 MCP 共享、分权防污染）
CREATE TABLE memory_items (
  id              TEXT PRIMARY KEY,              -- m + 8 hex
  scope           TEXT NOT NULL CHECK (scope IN ('global', 'project', 'run')),
  repo_cwd        TEXT,                          -- scope = 'global' 时可为 NULL；'project'/'run' 必填
  kind            TEXT NOT NULL CHECK (kind IN ('decision', 'constraint', 'progress', 'codebase_fact', 'pitfall', 'preference', 'receipt')),
  title           TEXT NOT NULL,
  content         TEXT NOT NULL,
  tags_json       TEXT NOT NULL DEFAULT '[]',
  evidence_json   TEXT,                          -- 溯源：{ run_id, sha, files, detail }
  status          TEXT NOT NULL CHECK (status IN ('candidate', 'verified', 'superseded', 'archived')),
  supersedes_id   TEXT REFERENCES memory_items(id),
  created_by      TEXT NOT NULL,                 -- 'user' | 'host' | 'hub' | 'codex' | 'claude' | ...
  source_run_id   TEXT REFERENCES runs(id),
  source_turn_id  INTEGER REFERENCES turns(id),
  embedding_blob  BLOB,                          -- 阶段 4 预留：本地语义混合检索向量
  created_at      TEXT NOT NULL,
  updated_at      TEXT NOT NULL,
  CHECK ((scope = 'global') OR (repo_cwd IS NOT NULL))
);
CREATE INDEX idx_memory_scope_repo_status
  ON memory_items(scope, repo_cwd, status, updated_at DESC);

CREATE VIRTUAL TABLE memory_items_fts USING fts5(
  title,
  content,
  tags_json,
  content='memory_items',
  content_rowid='rowid'
);
-- 注：配套 AFTER INSERT / UPDATE / DELETE 触发器在 BEGIN IMMEDIATE 事务内保持 memory_items_fts 实时同步。

-- 10. 原始事件流与增量通知表
CREATE TABLE events (
  id               INTEGER PRIMARY KEY AUTOINCREMENT,
  turn_id          INTEGER NOT NULL REFERENCES turns(id),
  event_kind       TEXT NOT NULL,
  payload_json     TEXT NOT NULL,
  created_at       TEXT NOT NULL
);

CREATE TABLE change_log (
  seq              INTEGER PRIMARY KEY AUTOINCREMENT,
  topic            TEXT NOT NULL,                -- 'message' | 'turn' | 'ticket' | 'run' | 'attempt' | 'memory' | 'hub_receipt' | 'inbox'
  entity_id        TEXT NOT NULL,
  payload_json     TEXT NOT NULL,
  created_at       TEXT NOT NULL
);
```

### 4.2 跨平台进程管控与文件系统适配（`polyclave-os`）

| 能力 | macOS（及类 Unix）实现 | Windows 实现 |
|---|---|---|
| **进程树硬隔离与防逃逸** | 创建独立进程组（`process_group(0)`）；`polyclaved --supervisor-exec` 在 `fn main()` 最顶部拦截并直入纯同步逻辑（不启 Tokio/SQLite）。父进程发完 `go\n` 后**必须保持控制管道写端常开直至轮次结束**；父进程强杀时内核关闭写端，包装器 0ms 感知 EOF 并执行 `SIGTERM` → 2s → `SIGKILL` 清空整组。 | 必须以 **`CREATE_SUSPENDED`** 挂起标志创建子进程 → 调用 `CreateJobObjectW`（设 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`，**不开启** `BREAKAWAY_OK`）并 `AssignProcessToJobObject` 绑定 → 再 `ResumeThread` 放行，消除创建竞态逃逸窗。句柄关闭或主动 `TerminateJobObject` 时由内核原子清空整棵进程树。 |
| **进程身份防 PID 复用与开机标识** | 通过 `sysctl` / `proc_pidinfo`（辅以固定英文 UTC `ps`）读取精确进程启动时间；结合 `kern.boottime` 秒微秒数校验跨重启。 | 通过 `OpenProcess` + `GetProcessTimes` 读取 100ns 精度 `CreationTime`；**严禁使用 `SystemTime - GetTickCount64` 反推（防休眠/校时漂移）**，优先读取内核 `NtQuerySystemInformation(SystemBootEnvironmentInformation)` 的本次开机唯一 128-bit `BootIdentifier` GUID（完全免疫 NTP 校时、修改系统时间、时区与休眠），不支持时退回 `BootTime - BootTimeBias`，并在阶段 1A `windows-latest` CI 实测锁定。 |
| **启动四步握手** | 1. SQLite 写 `prepared`；2. 启动包装器回传 `ready` 与系统标识；3. SQLite 更新 `authorized`；4. 写入 `go\n`（并持续保活管道）。 | 完全一致的四步握手，经匿名句柄传递 `ready` 与 `go\n`，未放行前崩溃 100% 判定 `never_started`。 |
| **路径与沙箱根规范** | `dunce::canonicalize` 消除 `/tmp` 等符号链接前缀。 | `dunce::canonicalize` **剥离标准库 `\\?\C:\...` UNC 前缀**，避免 `git` 与 CLI 报错；`which` 解析 `.exe` / `.cmd` / `.bat`。 |
| **隔离目录链接与记忆留存** | `skills` 与 `auth.json` 使用标准 Unix symlink；`<state-dir>/isolated-homes/<vendor>/` 跨任务持久保留原生记忆与会话历史，仅 `<state-dir>/tmp/mcp-turn-<id>.json` 用完即删。 | `skills` 目录共享使用免提权 **NTFS Junction（`junction` crate）**；单文件凭据避免被 CLI 原子 rename 打断硬链接，改用目录级 Junction（若隔离边界允许）或轮次启动前/结束后受控同步副本；`<state-dir>/isolated-homes/<vendor>/` 持久保留，`<state-dir>/tmp/` 临时 MCP 令牌配置随轮次结束立即清理。 |

### 4.3 宿主托管本地裸镜像、Attempt 世代与崩溃恢复（闭合 `[P0-3]` / `[P0-5]`）

1. **宿主托管的只追加本地裸镜像（R1/R3 在真实项目上的统一落地）**：
   - 无论 `repo_cwd` 的上游 `origin` 是 GitHub HTTPS/SSH URL 还是本地路径，宿主都自动在 `<state-dir>/mirrors/<sha256(real_repo_cwd)[..16]>.git` 初始化并维护一个裸仓，强制设置 `receive.denyDeletes=true` 与 `receive.denyNonFastForwards=true`。
   - **不可变基线引用推送**：派发任务前，宿主在 `repo_cwd` 解析 `base_branch` 对应的 `base_sha`，统一执行 `git -C <repo_cwd> push <mirror_remote> <base_sha>:refs/bases/<runId>`（写入每个 `Run` 独占的不可变 `refs/bases/<runId>`，绝不往镜像推送易因用户本地 `rebase` / `amend` / `reset --hard` 触发非快进拒收的可变分支名）。Worker 仅向本 Attempt 暂存区提交。宿主校验后单独发布到权威镜像的 `refs/heads/agent/<runId>/a<n>`，在镜像核对 R1。共享 Git 元数据、最终镜像均只由宿主管理。
   - **分支引用回拉与非回滚语义**：当某个 `Run` 经 R1 核证通过进入 `done` 后，宿主执行 `git -C <repo_cwd> fetch <mirror_remote> refs/heads/agent/<runId>/a<n>:refs/heads/polyclave/<runId>` 并校验本地分支等于 `result_sha`；若因用户在 `repo_cwd` 并发操作 git 导致回拉短暂失败，仅记录可重试警告并支持幂等重同步，**绝不回滚已生效的 `done` 状态**（阶段 2 再由宿主用独立 Bot Token 推送到 GitHub 开 PR）。
   - **进程内每仓库异步互斥锁**：`polyclave-core` 的 `MirrorManager / WorktreeManager` 按规范化 `real_repo_cwd` 维护进程内互斥锁，串行化所有针对主仓库 `.git` 元数据的 `worktree add/prune`、镜像基线推送与 `done` 后回拉操作，杜绝并发任务互相踩坏 `.git` 锁。
2. **三类会话的取消、直聊与 Attempt 世代边界**：
   - **`hub` 与 `manager` 会话**：运行在纯只读看仓工具下，任何时候点击 `Stop turn` 取消均**不冻结、不重演**，立即允许继续对话。
   - **`worker` 会话（隔离在独立 Worktree 内直聊与插话）**：
     - 约束与锁：`worker_chat` 轮次**必须同时绑定 `run_id` 与 `attempt_id`**（由 `idx_turns_running_run` 保证同一 `Run` 内执行与直聊严格串行）。仅允许对非终态 `Run`（`status IN ('running', 'interrupted', 'needs_review')`）发起 `worker_chat`；已进入 `done` 或 `failed` 终态的 `Run` 一律拒绝 `worker_chat`（返回 `409 Conflict`），如需新改动必须新建 `Run`，确保已核证 `result_sha` 与工作区不可变。
     - 空闲直聊：用户在 `worker` 空闲时发送消息，直接在该 Attempt 的 `worktree_path` 内续接执行。
     - 运行中取消（`Stop turn`）：在 Windows 上 Job Object 确保 `writer_check = 'excluded'`，可原地继续直聊或重试；在 macOS 上若轮次已 `authorized`（`writer_check = 'possible'`），则当前 Attempt 标记为 `cancelled/superseded`，新指令或重试自动切到 **`attempt_no + 1`**（分支 `agent/<runId>/a<n+1>`、独立工作树 `worktrees/<runId>-a<n+1>`）。
     - **新世代构造与语义升级细则**：（a）新开启的 `attempt_no + 1` Worktree **必须从 `run.base_sha`（或已合法落盘的 `refs/bases/<runId>`）干净创建**，严禁从可能被脱离组子进程续写的旧 `a<n>` 工作区拷贝；（b）每次创建新 Attempt 均递增 `runs.current_attempt` 并受 `runs.max_attempts`（默认 3）约束；（c）相对 `legacy-node` 133 个测试中“远端存在分支即禁止 `allow_retry`”的旧规，v5 明确规定：`POST /api/runs/:id/resolve { decision: 'allow_retry' }` **允许在旧世代分支 `agent/<runId>/a<k>` 仍存在于镜像时放行重试**，将 `a<k>` 标为 `superseded` 并在下次 `retry` 时分配新分支 `agent/<runId>/a<k+1>`（阶段 1A 迁移对照表须显式记录此语义升级）。
3. **修复 `check_run_branch` 与全区间 `commit_summary`**：
   - `check_run_branch` 在校验 `base_sha..tip` 期间，若发现某中间提交缺少 `Run-Id` trailer，返回 `BranchCheck::Present { sha: tip, problem: Some(...) }`——**始终返回真实分支 `tip`**（问题详情里标明违规提交哈希），彻底修复旧版返回中间提交 SHA 导致无法手动 `Accept` 的死循环。
   - `commit_summary` 在本地镜像上执行 `git diff --numstat base_sha..sha` 与 `git log --format=%H%x09%s base_sha..sha`，向用户与主控展示**整个任务分支相对于 `base_sha` 的完整累计改动文件与全部提交主题**。
4. **统一判定表（`classify_run`，仅针对当前有效 `current_attempt` 分支 `agent/<runId>/a<current>`）**：

| `writer_check` | 当前 Attempt `accepted` 记录 | 镜像 `agent/<runId>/a<current>` 分支检查 | `classify_run` 结论 | 下一步动作 |
|---|---|---|---|---|
| `possible`（macOS 同次开机强杀且无法排除脱逃写入） | 任意 | 任意 | `needs_review` | 标为待核查；保留旧 Attempt 分支，允许用户切至 `attempt + 1` 重试或手工核对后采纳 |
| `excluded` | 无 | 缺失 (`absent`) | `retryable` (`interrupted`) | 安全：可自动或由主控决定开启 `attempt + 1` |
| `excluded` | 无 | 存在 (`present`) | `needs_review` | 推送了但未签收，展示全区间 `commit_summary` 等待人工 `accept` / `fail` / `allow_retry` |
| `excluded` | 有 (`sha = S`) | 存在且 `tip == S` 且全区间合法 | **`done`** | 核证通过，同步 `polyclave/<runId>` 引用、自动写入 `verified` `progress`/`receipt` 记忆并回传主控 |
| `excluded` | 有 (`sha = S`) | 缺失 / `tip != S` / 缺 Trailer | `needs_review` | 状态不一致，禁止自动标完成，交 `Needs you` 裁决（人工 `resolve` 单记操作者、所见版本与处置，不生成技术核证） |
| 任意 | 任意 | 镜像读取失败 (`error`) | `check_failed` (`interrupted`) | 记录错误详情待重试核查 |

（注：已被取代的旧世代 `a<k>` 若事后收到滞后推送，宿主仅写入事件日志留痕，不改变现行 Attempt 状态。）

### 4.4 主控与顾问引擎、内置记忆系统、只读看仓工具及 Worker 适配器（`polyclave-hub` & `polyclave-adapters`）

#### `HubModelProvider` 双模接口与增量续接上下文拼装

- **原生 API 模式（`ApiHubProvider`，首选默认）**：支持绑定在 `provider_profiles` 上的兼容端点（内置 DeepSeek `https://api.deepseek.com` / `deepseek-flash`（默认）或 `deepseek-v4-pro` 等），从系统钥匙串读 Key；流式解析 `reasoning_content` 与原生 Tool Call；上下文按 **`[系统角色指令 + <project_memory_brief>] → [rolling_summary] → [已固化历史轮次]`** 稳定前缀拼装，将动态 `Ticket / Run` 状态快照与本轮最新输入置于末尾。
- **借用 CLI 模式（`CliHubProvider`，增量续接 + 双写归档）**：
  - 在 `<state-dir>/isolated-homes/<vendor>/` 持久保留各家 CLI 的会话历史与原生记忆，并通过 `hub_provider_threads` 表维护 `(session_id, profile_id, agent_thread_id, last_synced_msg_id)`：
    - **同提供方连续对话**：直接 `--resume <agent_thread_id>` 仅喂入上次之后的增量消息，保留原生记忆并最大化命中厂商 Prompt Cache；
    - **跨提供方切换再切回**：继续 `--resume` 原 CLI 线程，仅把其缺席期间由其他 API/厂商产出的差量消息补发给它；
    - **本地权威双写与无损重建**：每轮结束必把 CLI 回复全文、思考摘要与工具意图写回 `polyclave.sqlite` 的 `messages` 表；若外部线程损坏或失效，宿主自动新开线程并以静态前缀 `[系统角色指令 + <project_memory_brief> + rolling_summary + 近期 messages]` 无损重建上下文。
  - **Claude CLI 精确参数与 `--bare` 避坑规则（来自 `claude-code-probe` 调研）**：
    - 严禁使用 `--permission-mode plan`（实测不可靠且会触发内置规划流程）；统一使用 `--tools ""` 剥离全部内置写/Shell 工具，并用 `--allowedTools` 仅放行宿主提供的只读/调度/记忆 MCP 工具：
      `claude -p --verbose --output-format stream-json --include-partial-messages --strict-mcp-config --mcp-config <state-dir>/tmp/mcp-turn-<id>.json --setting-sources "" --tools "" --allowedTools mcp__host__... --max-turns <n>`，配合 `CLAUDE_CONFIG_DIR` 隔离视图。
    - **禁止对订阅登录传 `--bare`**：Claude Code 的 `--bare` 会禁用 OAuth 订阅登录并强制要求 `ANTHROPIC_API_KEY`；仅在用户显式配置 API Key 模式时开启 `--bare`。
    - 宿主 HTTP MCP 配置模板（`<state-dir>/tmp/mcp-turn-<id>.json`，`0600`）：`{ "mcpServers": { "host": { "type": "http", "url": "http://127.0.0.1:<port>/mcp", "headers": { "Authorization": "Bearer <mcp_token>" } } } }`。

#### 内置跨项目记忆系统与全厂商 MCP 接入

为实现跨项目进度掌握与多厂商接力共享知识，且不引入任何外部向量服务或第三方云：

- **三层作用域**：`global`（所有登记项目的活跃总览、跨项目偏好与工程红线）、`project`（按 `repo_cwd` 隔离的架构决策 `decision`、约束红线 `constraint`、里程碑进度 `progress`、代码库事实 `codebase_fact` 与实测踩坑 `pitfall`）、`run`（任务交付 `receipt`、改动统计与遗留问题）。
- **拉取与开局自动推送**：
  - 全部角色（`hub` / `manager` / `worker` / `reviewer`）经宿主 HTTP MCP 接入 `memory_brief({ repo_cwd? })`（传仓库路径返回该项目的活体档案，缺省则返回全部进行中项目的全局进度总览）与 `memory_search({ scope?, repo_cwd?, query, kinds?, limit? })`（SQLite FTS5 全文 + 结构化过滤检索，带溯源 `source_run_id` / `sha`）。
  - 启动 `hub` / `manager` / `worker` 轮次时，宿主将受控长度（≤ 2,000 tokens，按 `constraint → decision → pitfall → progress` 排序）的 `<project_memory_brief>` 拼入静态前缀，确保任意新派入的模型第 1 秒即掌握项目设计与当前进度。
- **分权写入防幻觉与防注入**：
  - **宿主自动固化（`verified`）**：`Run` 过 R1 进入 `done`、且具备对应核证证据时，宿主代码自动写入带真实 `result_sha` 溯源的 `progress` / `receipt` 记忆；
  - **下层 `worker` / `manager` 仅可提案（`memory_propose`）**：只能写入 `status = 'candidate'` 候选记录（强制绑定 `created_by`、`source_run_id`、`source_turn_id`），**绝无权限修改或覆盖既有 `verified` 决策与红线**；
  - **主控 `hub` 与用户审核晋升（`memory_commit` / `memory_supersede` / `memory_archive`）**：在讨论或验收后将 `candidate` 晋升为 `verified`；更新既有结论时必须走 `supersede`（以 `supersedes_id` 串起版本链），永不物理覆写，支持随时回滚。
  - **一键纠偏入库（One-Correction Memory UX，阶段 1B 界面支持）**：当用户在主控对话中或 `Needs you` 核查裁决卡片（`Mark failed` / `Allow retry` 备注）中纠正 Agent 错误时，界面提供一键 **“记住这条规则”** 操作，自动起草带溯源的 `preference` / `constraint` / `pitfall` 记忆草案，经用户确认后直接作为 `verified`（或 `supersede` 旧规则）落库并跨厂商、跨会话立即生效。
- **阶段 2 隔离边界提示**：`council` 盲评期间仍可读取长期项目记忆但彼此屏蔽同期方案；`reviewer` 可读取 `project` 记忆中的红线约束，但必须启用新一次性工作区，绝不复用编写该代码的 `worker` 原生线程。

#### 主控与顾问专用受控只读看仓工具

为避免 `hub` 与 `manager` 会话成为“盲人”，宿主直接内置 4 个进程内受控只读工具（不经过外部 Shell）：
- `list_repo_files({ repo_cwd, dir?, glob? })`
- `read_repo_file({ repo_cwd, rel_path, start_line?, end_line? })`
- `search_repo({ repo_cwd, pattern, glob? })`
- `get_run_diff({ run_id })`（返回指定 `Run` 相对于 `base_sha` 的全区间改动文件与受控长度 Diff）

**安全边界**：所有路径经 `dunce::canonicalize` 强制校验落在已登记 `repo_cwd` 内，硬编码拒绝读取 `.env*`、私钥文件、`.git/config` 凭据与二进制大文件。

#### 主动管家事件分诊循环（Event Triage & Ticket 预算护栏）

- **三类入站事件**：（1）客户端本人 `source = 'user'` 显式指令（`explicit`）；（2）下层 `Run` 终态/阻塞回执（`worker_receipt`）；（3）仓库/系统信号（`inferred`，受 `admission_policies` 约束：`off` 丢弃、`observe` 仅起草 `proposed` 提案、`auto` 仅认白名单人工触发并严防外部 Bot 账号自激）。
- **闭环自动接力与 `Ticket` 配额硬限制（闭合 `[P0-2]`）**：
  - `create_or_update_ticket` 对显式用户消息绑定唯一 `basis_msg_id` 并锁死 `repo_cwd` 与 `max_runs`（默认 4）。
  - 当宿主按 D07 投递汇总或介入请求并唤醒 `hub` 会话继续推进同一张 `Ticket` 时，宿主在 `BEGIN IMMEDIATE` 事务中原子检查 `ticket.status == 'active'`、`ticket.repo_cwd == run.repo_cwd` 且 `runs_used < max_runs` 才允许执行 `dispatch_task` 并递增 `runs_used`。配额耗尽或试图越仓派活立即拒收并把 `Ticket` 转为 `blocked_on_user`，必须由你发新消息才能解锁继续。
- **Attention-Budget 汇报纪律**：常规单次纠偏或 `Ticket` 中间步静默更新卡片进度；仅当整张 `Ticket` 验收完毕、出现路径超界/路线分叉或进入 `needs_review` 时主动发出决策卡片。

#### 下层编码 Worker（Codex / Claude）

- **阶段 1A 统一采用每轮有界流式进程（保证轮次 Token 轮换与四步握手）**：
  - **Codex Worker**：每轮启动 `codex exec --json` / `codex exec resume` + `--ignore-user-config`，`CODEX_HOME = <state-dir>/isolated-homes/codex`（持久保留对话与原生记忆），`sandbox_mode = "workspace-write"`、`network_access = false`（当前实现；2026-12-14 起按 [D22](v5/22-worker-network.md) 改为默认开放公网，待 M02 实施）、`writable_roots 仅含核准工作区及本 Attempt 专用暂存范围`，通过环境变量传入每轮一次性 `POLYCLAVE_MCP_TOKEN`。
  - **Claude Code Worker**：每轮启动 `claude -p --verbose --output-format stream-json --include-partial-messages --session-id <uuid>`（同一 Attempt 内续接与直聊使用 `--resume <uuid>`），挂载 `--strict-mcp-config --mcp-config <state-dir>/tmp/mcp-turn-<id>.json --setting-sources ""`，使用在 `POLYCLAVE_REAL_CLAUDE=1` 实机门禁中核准的非交互工具放行参数（保留代码读写与 Shell 工具，**不传 `--tools ""`**；订阅登录模式下**不传 `--bare`**），`CLAUDE_CONFIG_DIR = <state-dir>/isolated-homes/claude`（持久保留项目上下文与自动记忆）。
  - **令牌隔离与垃圾清理**：每次 Worker 轮次结束、取消或守护进程重启恢复时，宿主必须**立即删除 `<state-dir>/tmp/mcp-turn-<id>.json`**；而 `<state-dir>/isolated-homes/` 下的原生对话历史与记忆永久留存。
- **Worker MCP 工具权限边界**：仅暴露 `submit_result`、`report_progress`、`consult`（单层只读，深度=1）、`memory_brief`、`memory_search`、`memory_propose`；**物理不提供 `dispatch_task`、`create_or_update_ticket`、`memory_commit`、`memory_supersede`**。

### 4.5 Loopback 安全鉴权、SSE 流控与 Tauri v2 + 轻量 TS 界面

#### 本机安全与 HTTP/SSE 协议

- **强本机鉴权与浏览器免装引导（闭合 `[P0-4]`）**：
  - `polyclaved` 启动写入 `0600` 的 `local-auth.token`；**所有 `/api/*` 路由（含 `/cancel`、`/retry` 与 `/api/events`）必须携带 `Authorization: Bearer <token>`**（严禁经 URL query 传 token），并校验 `Host` 与严格 `Origin` 白名单（`tauri://localhost`、`http://tauri.localhost`、`https://tauri.localhost`、`http://127.0.0.1:<port>`）。
  - **浏览器免装直连引导流**：`polyclaved` 启动时在 stdout 打印带 URL Fragment 的本地地址 `http://127.0.0.1:<port>/#token=<local_auth_token>`（`#` 后的 Fragment 不会随 HTTP 请求发给服务端，也不会落入访问日志）；前端启动读取 `location.hash` 后立即通过 `history.replaceState` 抹除地址栏并写入内存/`sessionStorage`，随后所有 `fetch`（含 SSE）统一附带 `Authorization: Bearer`；若以无 hash 的普通地址打开，页面弹出本机 Token 粘贴校验框。
  - REST 路由仅允许切换已登记的 `(profile_id, provider_model)`，彻底封堵改写 `api_base_url` 窃取 Key 的攻击面。
- **双通道流式事件与 `change_log` 裁剪**：
  - 持久化状态变更（`message`、`turn`、`ticket`、`run`、`attempt`、`memory`、`hub_receipt`、`inbox`）写入 `change_log`（保留最近 10,000 条；`TurnDto` 在编译期物理不含 `mcp_token`；当客户端携带的 `Last-Event-ID` 满足 `< min_retained_seq - 1` 或 `> max_seq`——例如重建/清空数据库后——服务端统一下发 `event: resync_required` 触发前端全量对齐）。
  - 高频流式 token delta 与思考增量仅走内存 `tokio::sync::broadcast`，不写入 SQLite 避免写放大。
  - 前端使用 **`fetch` + `ReadableStream` SSE 解析器**（而非不支持自定义鉴权头的原生 `EventSource`），按增量事件局部更新 DOM 并复用/演进防打断焦点保持机制（`withFocusPreserved`）。

#### Tauri v2 + 轻量 TS 界面分工

- **`src-tauri`**：自动拉起与保活 `polyclaved`；读取 `local-auth.token` 注入授权上下文；通过 `keyring` 管理 API Key（向前端仅回传 `configured: bool` 与掩码尾号）；提供系统托盘驻留与桌面原生通知。
- **`ui`**：继承并演进 `DESIGN.md`（阶段 1B 落地时同步更新），采用统一三栏的深空黑曜 / 白昼冷晶双主题（`276px / 1fr / 432px` + `34px` 底栏）、右栏四标签切换（`拓扑 / 核查 / 文件 / 记忆`）、底栏各厂商额度微组件与 `Settings · 用量与额度` 详情页、七彩棱镜输入框、四宠像素伙伴与物理阻尼动效；`<860px` 切换三标签响应式布局。所有契约类型直接导入 `ts-rs` 自动生成的 `proto.ts`，页面零外部网络请求。

#### 桌面端 UI、品牌 Logo 与光学动效定稿规范（源稿：`docs/superpowers/design/polyclave-v5-desktop-ui.fig`）

1. **品牌标识 · 竖立六角彩色像素棱镜钻石（`9×15`）**：顶部 `1px` 细白光束直入 `1-3-3-5-5-5-3-3-1` 全对称白心，外圈严格按 **红 → 橙 → 黄 → 绿 → 蓝 → 靛 → 紫** 顺时针无缝渐变且左右零重复色；统一用作左上角侧栏 Brand Logo、Host 核证徽标、桌面应用图标，以及输入框右顶角棱镜图腾（配对称微星光）。
2. **双主题统一三栏与克制光学色板**：
   - 默认 **深空黑曜（Deep Obsidian）**：左/中/右三栏与底栏统一 `#0D0D10`，凹槽区（拓扑画布、Diff 井、代码容器）为 `#08080B`，卡片 `#141418` 配 `1px` 顶缘高光与中性细描边 `#23252F`。取消整框彩色描边与实心塑料色块：运行/待核查活动卡片仅以左侧 `2.5px` 竖向光学灯条 + 极淡定向光晕（whisper wash）+ 半透玻璃胶囊（翡翠绿 `#10221A / #23523D / #58CF98`；珊瑚暖橙 `#241612 / #593224 / #F09B78`）提示；主操作按钮 `Accept <sha>` 采用磨砂银白胶囊 `#F2F3F7`（深曜石字 `#0E0F14` + 翡翠对勾）；已完成与归档态收束至静态雾霾蓝 `#8AB4F8` / 暗紫 `#9B72CB`。
   - 亮色 **白昼冷晶（Daylight Crystal）**：统一 `#F4F7FB` / `#E8EEF6` / `#FFFFFF` / `#0F172A`（并预留暖炭玄岩 `#141413` 与暖白画册 `#F6F4EE` 可选光学预设）。
3. **对话内嵌公式与代码芯片**：采用 **无边框 + 与 UI 同系中性淡灰底**（暗色 `#24262E` / 亮色 `#E1E7F0`），仅等宽字体着色——暗色 **淡蓝紫 `#9EB4FA`**、亮色 **淡橙黄 `#CF7E1F`**。
4. **七彩棱镜输入框、全局底部极光与 Agent 像素伙伴**：输入框上下配备 `1.5px` 全七彩折光边线、切工水晶 `Auto` 档位、迷你液位试管与七彩角向渐变停止/发送环；桌面全局底部配备跨三栏与半透底栏的 **Global Horizon Aurora 动态极光背景**（参考 `RMvdesi/obsidian-prism` 底部地平线极光着色器思路，运行/思考时 ~30fps 柔和流动，空闲 1.2s 自动降频至 `0fps` 休眠）；输入框顶缘栖息 4 只原创像素伙伴——**DeepSeek `Deepy`（无脚钴蓝鲸，配尾鳍与动态喷水）**，以及按 `16×10` 零黑描边、`1×2` 竖眼、4 细腿极简方砖语法绘制的 **Codex `银白小龙`（GPT Dragon）**、**Claude `Clawd`（暖陶橙）** 与 **Gemini `小紫猫`（支持叠叠乐）**，并与右顶角 **像素棱镜钻石** 同框响应运行/思考/待核查/休眠状态。
5. **右栏四标签与底栏 / Settings 用量体系**：右栏 `拓扑` 展示主控 → 子代理 DAG（含厂商/模型、Token · 花费、分段上下文条与低对比度光学连线）及底部快捷核查卡；底栏右下角以双环圆圈（外环 5 小时额度 / 内环周额度；无 5 小时限制厂商用实心圆）实时展示 **Claude（`#D97757`）、Codex（`#F2F2F5` / `#0F172A`）、Gemini（`#8E84F5`）、DeepSeek（`#4F8BFF`）**；`Settings · 用量与额度` 融合 Agent HUD 配额条（冷调钴蓝 `#5B89D6` / 冰川青 `#5FB2D4` / 鸢尾紫 `#8E7CE8` + 高水位暖橙 `#E8835C` 预警，DeepSeek 余额白字）、`dsh-cost-meter` 环图 / 24h DNA 条 / 分时段堆叠柱图 / 逐轮 Sparkline，以及 `512K` 高硼硅上下文液位试管（合规采集仅依赖 SQLite 本地台账 + 官方余额 API + Agent HUD 只读同步）。
6. **物理动效与净室合规边界**：UI 光学质感与动效体系参考 `RMvdesi/obsidian-prism`（四档二阶阻尼弹簧曲线、全局底部极光着色器、512K 高硼硅流体舱、`CSS.highlights` 零 DOM 包裹五级水墨流式淡入、`60–120fps → ~30fps → 0fps` 分频休眠调度、三态 `0fps` 语义余晖与 `prefers-reduced-motion` 自动降级）；全部前端代码与图形资产 **100% 净室原创实现**（不复制任何 GPL-3.0 第三方源码），并在阶段 1B `apps/polyclave-app/ui` 实施时同步更新 `DESIGN.md`。

### 4.6 测试、双平台 CI 与实机门禁

1. **纯 Rust 确定性离线测试夹具**：
   - `fake-agent`：支持脚本化轮次锁、文件/管道屏障、模拟带 `Run-Id` trailer 提交推送、`submit_result` 及故意脱逃的子进程写入测试（覆盖 macOS 与 Windows 双平台恢复场景）。
   - `fake-llm-server`：本地回环 `axum` 模拟流式 SSE、`reasoning_content` 与 `tool_calls`，离线验证 `ApiHubProvider` 与 `Ticket` 配额拦截。
   - **硬性纪律**：严禁固定 `sleep` 凑时序；阶段 1A 必须完整迁移 `legacy-node/tests/` 的核心不变量用例，并新增测试覆盖：`memory_items` FTS5 检索与 `candidate` 写隔离、轮内 `consult` 不触发并发唯一锁死锁、`worker_chat` 终态拒绝 `409`、以及 `refs/bases/<runId>` 不可变镜像推送与回拉重同步。
2. **真实 CLI 门禁（必须实跑关掉，不再悬空）**：
   - 在具备本机环境的机器上通过环境变量显式开启 `POLYCLAVE_REAL_CODEX=1` 与 `POLYCLAVE_REAL_CLAUDE=1` 完成实机验收（含核实 Claude Worker 保留文件/Shell 工具与 `isolated-homes/` 记忆持久化、临时 `mcp-turn-<id>.json` 自动清理）；并在阶段 1B 启动前用实机探针验证一次 `CliHubProvider`（`--tools ""` 只读借脑）的实际延迟与工具调用准确率。
3. **GitHub Actions 矩阵与仓库治理同步**：
   - 在 `macos-latest` 与 `windows-latest` 上并行执行：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（含 `polyclave-proto` 的 `ts-rs` 导出一致性检查）与 `scripts/privacy-scan.sh`（阶段 1A 同步更新以豁免 `Cargo.lock` 的 400 KB 文件大小限制，保留本地路径与密钥扫描，并同步更新 `AGENTS.md` / `REVIEWER.md` 验证命令）。
   - 阶段 1B `apps/polyclave-app/ui` 落地后，在 CI 矩阵追加 UI TypeScript `tsc --noEmit` 与无头浏览器验证。

### 4.7 设计阶段、manager 与问题路由（第 27–37 条的实现规范，2026-12-04）

本节把第 27–37 条落到数据、工具与流程上。实施由 batch 8 起分批完成（见 `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`）。

#### 4.7.1 模型厂商与项目身份

- **模型厂商**：`ModelVendor` 枚举（`openai`、`anthropic`、`google`、`deepseek`、`minimax`、`other`），由宿主内置的“模型 ID → 模型厂商”对照表给出，用户可在设置中为新模型补充映射。判断规则：先查对照表；查不到时按 CLI 工具的默认厂商推断（codex → openai、claude → anthropic、agy 的 Gemini 模型 → google、dsh 按其提供商）；仍无法确定时记为 `other`，且 `other` 与任何厂商都**不算异构**。
- **异构判断**：`is_heterogeneous(a, b) = a.model_vendor != b.model_vendor && a, b 均不为 other`。此函数只判断厂商差异。Reviewer 准入另按 [D47 §6](v5/47-review-pipeline.md) 核对独立性和项目策略；Manager 排序和替补仍按原规则。
- **项目身份**（M01，详见[跨厂商归集](v5/30-project-identity.md)）：宿主持久化独立的 `project_id`，用项目绑定表关联可共享的 `repository_id`。仓库识别依据依次为 git 公共目录的规范化真实路径、规范化远端地址（去凭证、统一 `https`/`ssh` 写法）、根提交哈希；仅根提交命中时只给出待核对建议，不自动归并。主控会话、manager 会话、设计决定与会话导出都按 `project_id` 归属；`repo_cwd` 保留为当前检出路径。

#### 4.7.2 数据模型（新增表，均在 `polyclave.sqlite`）

```text
manager_profiles     -- 每个项目每个模型厂商的 manager 配置
  project_id, model_vendor, session_id(role='manager'), profile_id, model,
  reasoning_effort (默认 high), enabled, created_at
  UNIQUE(project_id, model_vendor)
  -- 写入前宿主检查第 39 条的模型下限；低于下限或不在对照表中的模型拒绝写入

model_tiers          -- “模型 → 厂商与档位”对照表（第 36、39 条），内置 + 用户补充
  model_pattern, model_vendor, tier (1 = 最高), manager_allowed, manager_default,
  source (builtin | user)

model_priority       -- 全局模型优先列表（设置页可拖动排序）
  position, model_vendor, profile_id, model, enabled

research_tasks       -- 主控发起的一次调研
  id, project_id, hub_session_id, topic, question, status
  (draft | running | collecting | awaiting_hub | discussed | closed),
  time_limit_minutes (NULL = 不限；否则 15 的倍数，≤ 180), created_at

research_assignments -- 调研派给每个 manager 的一份任务
  research_id, manager_session_id, status (queued | running | submitted | failed | stopped),
  started_at, last_output_at, ended_at

design_documents     -- 署名的调研报告与方案文件（只追加，保留版本）
  id, research_id, kind (report | proposal | final_design | audit),
  author_model_vendor, author_model, author_effort, version, supersedes_id,
  title, body_markdown, sources_json, created_at

design_decisions     -- 最终方案拆出的设计决定（带版本）
  id ("D3"), project_id, version, title, chosen_option, rationale,
  proposed_by_json (提出过该方案的 manager 列表),
  primary_owner (model_vendor), secondary_owner (model_vendor),
  based_on_document_ids_json, status (active | superseded), created_at

task_decisions       -- 任务清单中的任务依赖哪些设计决定
  ticket_id 或 run_id, decision_id

consultations        -- Worker 或 Reviewer 发给 manager 的问题与两段式回答
  id, run_id / gate_id, decision_ids_json, routed_to (manager session),
  route_reason (primary | secondary | priority_fallback | hub),
  stage (asked | manager_answered | worker_revealed | decided | escalated_to_hub),
  question_json {approach, problem, cause}, worker_suggestion (stage≥worker_revealed 前不可见),
  manager_answer (存档后不可改), final_choice (manager | worker), final_reason,
  round_trips, created_at

milestone_audits     -- 里程碑审核开关与结果
  id, project_id, milestone, enabled, estimated_tokens,
  design_version, status, result_document_ids_json

manager_web_log      -- manager 访问过的网址（只记录，不拦截）
  manager_session_id, url, at

hub_summaries        -- 主控与 manager 会话的压缩摘要（第 40 条），只追加
  id, session_id, version, covers_through_msg_id, body_markdown,
  written_by_vendor, written_by_model, turn_id, created_at
  UNIQUE(session_id, version)

session_notebooks    -- 每个主控或 manager 会话一本记事本（第 40 条）
  session_id PRIMARY KEY, body_markdown, char_limit (默认 8000), version, updated_at

notebook_revisions   -- 记事本的每一次写入，只追加
  session_id, version, body_markdown, author (model_vendor/model 或 'user'), turn_id, created_at
```

#### 4.7.3 manager 的工具（宿主 MCP，仅 `manager` 角色可见）

| 工具 | 用途 |
|---|---|
| `list_repo_files` / `read_repo_file` / `search_repo` / `get_run_diff` | 读本项目（沿用现有只读工具） |
| `web_search` / `web_fetch` | API 型 manager 的联网；CLI 型优先用原生联网工具 |
| `scratch_clone({ url, ref? })` | 把外部仓库拉到专属临时目录 |
| `scratch_run({ cwd, command, timeout_minutes? })` | 在宿主沙箱中、于临时目录内运行命令 |
| `submit_report({ research_id, title, body_markdown, sources })` | 提交署名调研报告（宿主自动填入署名，模型不能伪造） |
| `answer_consultation({ consultation_id, answer })` | 两段式第一段：提交自己的方案 |
| `decide_consultation({ consultation_id, choice: "manager" \| "worker", reason })` | 两段式第二段：看过 Worker 建议后最终决定 |
| `escalate_to_hub({ consultation_id 或 gate_id, reason })` | 需要用户决定时上交主控 |
| `memory_brief` / `memory_search` / `memory_propose` | 沿用现有记忆工具 |
| `notebook_read` / `notebook_write({ body_markdown, expected_version })` | 读写本会话的记事本（第 40 条；主控同样可用） |
| `search_session_history({ query, limit? })` | 搜索本会话被压缩掉的旧消息（第 40 条；主控同样可用） |

CLI 型 manager 运行在宿主沙箱中：可写范围为其临时目录、隔离 home 与 state `tmp`，不可读钥匙串与凭据目录，允许联网。

#### 4.7.4 调研报告模板（`submit_report` 的正文结构）

1. **结论摘要**：是否推荐、一句话理由。
2. **是否适合本项目**：结合项目目标、现有架构与约束的判断。
3. **能用的部分与用法**：具体到模块、接口、集成方式和改动量。
4. **不能用的部分与原因**：技术、许可、维护状态、与现有设计冲突等。
5. **替代或可直接使用的项目**：各自优缺点，与主选方案的对比。
6. **类似项目的可吸收经验**：设计、踩坑、测试方式。
7. **风险与成本**：实现量、维护、安全、性能、token 与额度。
8. **尚未解决的问题**：需要用户或主控决定的点。
9. **来源**：每条结论附链接或仓库路径与提交号。

宿主在报告头部写入署名（模型厂商、模型、推理强度、时间、调研题目、版本）。

#### 4.7.5 流程

**A. 设计阶段**
1. 用户与主控讨论，主控用 `start_research` 创建调研任务（题目、问题、参与的 manager、可选时限）。
2. 宿主把题目发给每个选中的 manager，作为后台任务运行；每个 manager 独立调研，期间不看彼此的报告。
3. 每个 manager 用 `submit_report` 提交；全部提交（或用户提前结束）后，宿主把所有署名报告交给主控。
4. 主控在主控会话中逐份总结、对比、整合，再与用户讨论。讨论中可要求某个 manager 补充调研（新版本报告，`supersedes_id` 串联）。
5. 定案后，主控用 `record_decisions` 写入设计决定：每条带编号、选定方案、提出者列表与第一/第二负责人（第 31 条规则，宿主校验）。宿主把最终方案文档提交进项目仓库。
6. 主控生成任务清单，每个任务标注依赖的设计决定编号。

**B. 实施阶段的问题路由**（Worker 问题与评审失败共用）
1. 宿主根据任务的设计决定编号找到第一负责人。
2. 负责人不可用（未启用、额度不足、与 Worker 同厂商）时，依次尝试第二负责人、模型优先列表中的下一个可用且与 Worker 异构的 manager；替补时附带设计决定记录、原方案与原报告。
3. 找不到任何可用 manager 时交主控。
4. 两段式提问：宿主先发 `{approach, problem, cause}`；收到 `answer_consultation` 后存档；再发 `worker_suggestion`；收到 `decide_consultation` 后把最终方案交回 Worker。同一问题来回超过 3 次即上交主控。
5. manager 可随时 `escalate_to_hub`，主控通知用户。

**C. 里程碑审核**
1. 定案时宿主根据方案中的里程碑生成审核开关（大阶段开、小阶段关，附预计 token）。
2. 到达开启的里程碑时，宿主请参与的 manager 对照当前最新批准的设计决定版本与当前实现做审核，提交 `audit` 类署名文档。
3. 主控汇总审核结果并与用户讨论；发现方向偏差时，新版本设计决定取代旧版本。

#### 4.7.6 设置页新增项

- 每个项目的 manager 列表：模型厂商、模型（只列出第 39 条允许的模型，默认 Sol / Opus / Neon / flash）、推理强度（默认 `high`）、启用开关。
- 模型优先列表（拖动排序）。
- 调研时限：不限（默认）或 15 分钟一档，最高 3 小时。
- 里程碑审核开关（随方案生成）。
- “模型 → 厂商与档位”对照表的用户补充项（新模型要先补充档位，才能被选为 manager）。
- manager 临时目录占用与清理。
- 主控模型：当前模型、手动切换，以及额度耗尽时是否在预授权范围自动切换（默认关）。
- 上下文压缩阈值（默认上下文窗口的 60%）与记事本上限（默认 8000 字符）；每个会话的摘要版本与记事本历史可查看，记事本可直接编辑。

---

## 5. 后续子项目路线图概览（阶段 2～4）

- **阶段 2：多模型内阁 `council` + 真实 GitHub PR 门禁与 `SCM Observer`**
  - 接入 **Antigravity (`agy`)** 与 **DeepSeek Harness (`dsh`)** 适配器。
  - 实现 `council` 原子宏流程：主控发起方案讨论 → 各家 `manager` 并行独立输出结构化 `Proposal` → 代码剥离厂商标识呈递“方案甲/乙/丙” → `direction` 级交用户拍板、`detail` 级结合偏好决策。
  - 实现 `pr_gate` 与后台 `SCM Observer`：三层 `touched_paths` 范围契约校验；按 D47 §6 选独立 Reviewer（严格项目强制异构），在一次性 Worktree 中blind review of the exact `head_sha` (full `base..head` initially; a revision may use the independent incremental path in decision 15; isolate the author's native Worker thread and self-assessment)；Bot 账号与 Reviewer 账号物理隔离、将本地镜像通过 R1 的精确 `result_sha` 推送到入库 `origin` 快照、Reviewer 通过后进入 `awaiting_human_approval` 等待用户批准确切 SHA 再开 auto-merge；after two ordinary revisions, stop patching and escalate per decisions 22 and 31–33；PR/CI 失败或评论变更实时作为 `source='host'` 事件推回主控收件箱。
- **阶段 3：Tauri v2 移动双端（iOS / Android）、`google/agentmesh` 跨设备联邦与纯私有通知配对**
  - 编译打包 iOS 与 Android Tauri v2 客户端，适配真机 375px 触控交互。
  - 引入 **`google/agentmesh`（Apache-2.0，`polyclave-mesh`）**：支持基于 `agentmesh-one` / `agentmesh-node` 的全自托管跨设备零信任组网（与 Tailscale 并行或替代），实现跨机客户端访问与主控对远端 Windows/Linux 设备 Worker/MCP 的联邦调度，并以 `deny-by-default` 策略及可衰减 Biscuit Token 锁死跨机工具调用权限（R1 核证与主账本仍由主控 `polyclaved` 独占）。
  - 实现扫码 10 分钟一次性票据换长期设备凭证、`tailscale serve` / Agent Mesh 节点身份双重验证与宿主端设备吊销。
  - 坚持纯私有触达边界（拒绝第三方 IM 云）：移动端访问走 Agent Mesh / Tailscale 端到端加密通道（原生 App + 宿主静态托管响应式 Web 备选）；远端提醒默认走**运行在用户本机或私有网内的开源自托管通知渠道**（如自建 `ntfy` / UnifiedPush 或自建 Matrix 服务），推送载荷不含敏感明文正文，App 唤醒后经 `Last-Event-ID` 增量拉取完整内容。
- **阶段 4：CUA 桌面互斥锁、基于记忆库的本地进化循环与社区经验共建**
  - 实现整机单把 CUA 互斥锁（检测键鼠空闲、用户桌面随时一秒收回）。
  - 在既有 `memory_items` 底座上叠加本地语义混合检索（填充 `embedding_blob`）与定期蒸馏总结：基于 `polyclave.sqlite` 历史工单、返工次数、评审打回率与运行耗时，通过本地模型或 API 生成版本化、带 `supersedes_id` 一键回滚的路由表、记忆规则与 Role Brief 优化建议（严格禁止触碰宿主门禁代码与用户全局 `skills`）。
  - **Teach-Once 可复用 Skill 沉淀**：支持用户将验证有效的高频工作流一键打包为版本化、可回滚的本地 Skill（经软链/Junction 同步至各家 `isolated-homes/`），并可在脱敏后作为经验模板分享给社区。
  - **可选的社区工作流经验蒸馏与贡献者致谢闭环（Opt-in，默认关闭）：** 主控会话定期从本地 `memory_items` 与历史工单中蒸馏通用的工作流改进建议与踩坑经验；**严格守住隐私边界**——仅在用户显式开启并逐字审阅脱敏草案（自动剔除本地路径、业务代码片段、密钥与仓库标识）后，才允许上传至 Polyclave 上游仓库 GitHub Issues，方便社区共同优化；同时在项目主页与 `README.md` 中持续列出并致谢所有参与问题反馈、工作流优化与代码贡献的开发者（Contributors）。
