# Polyclave v5 — Batch 8→9 全量审计方案

> **适用基线**：`main @ b33f4cd`（8.2 `hub-chat-*`、8.3 `project-delete`、8.4a/b/c `cli-edition` 已全部合入，双平台 CI 全绿，当前处于 Batch 9 前置 **STOP** 节点）。
> **前置议程来源**：整合自 `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`、`PLAN-ISSUES.md` 未关闭项、8.3/8.4 实测发现，以及项目作者提出的 5 项核心审查要求。

---

## 1. 项目定位与审计红线（所有模型必读）

### 1.1 项目第一性原理
- **作者自用优先、MIT 开源**：Polyclave 不是为了商业化卖钱，而是作者为了**自己用着顺手**而做的个人多 Agent 编排器。
- **立项初衷**：参考了 **Orca**、**T3 Code**、**Paseo** 等同类工具，但它们的工作流对作者而言不够完善，因此自建 Polyclave。
- **核心判断标准**：一切审计结论与删改建议，都以 **“更极简、更可靠、自用更顺手、AI 自治度更高”** 为准绳，**拒绝为假想的企业级/多租户/商业化场景堆砌复杂度**。

### 1.2 审计铁律
1. **严格只读，绝不改代码**：本次审计只记录问题、分析原因、提出方案，**严禁修改任何业务代码、测试代码或配置**。
2. **证据优先，严禁直猜**：每条结论必须附带精确的 `file:line`、函数/符号名、或已验证的一手文档/Run 证据；无法在沙箱内联网核实的外部信息必须显式标注“待联网核实”。
3. **隐私合规**：仓库为公开仓库，所有审计报告**严禁写入**本地绝对路径、用户名、个人邮箱、私密仓库名或密钥样式字面量（必须通过 `scripts/privacy-scan.sh`）。
4. **独立盲审**：五个模型互不抄袭、互不参考彼此输出，各自独立落盘到指定报告文件，便于后续横向对比。

---

## 2. 参与模型与派发配置

本次审计采用 **5 模型异构独立盲审**：4 个已接入模型通过 Polyclave 自动派发，第 5 个模型 **MiniMax M4** 由作者手动发送本文档独立参与（同时作为 MiniMax M4 接入前的真实能力观察）：

| Agent / Vendor | 目标模型 | 目标推理额度 | 派发方式 / Polyclave 参数参考 | 报告文件名 |
|---|---|---|---|---|
| **Codex** | GPT-6.2 Sol | `max` | Polyclave：`vendor: "codex"`, `model: "gpt-6.2-sol"`, `reasoning_effort: "max"` | `codex-gpt-6.2-sol.md` |
| **Claude** | Claude Opus 5.5 | 超高（`max`） | Polyclave：`vendor: "claude"`, `model: "claude-opus-5-5"`, `reasoning_effort: "max"` | `claude-opus-5.5.md` |
| **Antigravity (`agy`)** | Gemini 4 Neon | extra high | Polyclave：`vendor: "agy"`, `model: "gemini-4-neon-xhigh"`（若本机发现名不同以实际为准） | `agy-gemini-4-neon.md` |
| **DeepSeek Harness (`dsh`)** | DeepSeek 4.1 Flash | `max` | Polyclave：`vendor: "dsh"`, `model: "deepseek-official/deepseek-flash"`, `reasoning_effort: "max"` | `dsh-deepseek-4.1-flash.md` |
| **MiniMax** | MiniMax M4 | 最高档 | 作者手动发送审计文档与切片范围，独立输出后归档至同目录 | `minimax-m4.md` |

> **输出目录约定**：`docs/superpowers/audits/batch8-9/<slice-id>/<报告文件名>`（例如 `docs/superpowers/audits/batch8-9/slice-1-design-and-ai-needs/codex-gpt-6.2-sol.md`）。

---

## 3. 必读基线文档索引

审查前请按需查阅以下项目一手文档：
- `PRODUCT.md` — 产品定位与核心原则
- `README.md` — v5 Rust + Tauri v2 架构与能力验证状态表
- `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` — v5 核心设计规范（含编号 spec decisions）
- `PLAN-ISSUES.md` — 所有已决方向（`direction`）与未关闭细节项（`detail, open`）
- `AGENTS.md` & `scripts/lead/README.md` — 多 Agent 协作规则与主控手册
- `DESIGN.md` — UI 设计规范
- `HANDOFF.md` — 近期交付与实测记录（重点看 8.2、8.3、8.4a/b/c）
- `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md` — 既有 Batch 9 前审计议程
- `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md` — 历史竞品审查（对比 T3 Code、Orca、Paseo 等同类工具的功能差异与借鉴经验）
- `docs/superpowers/research/2026-11-25-orca-comparison.md` — Orca 专题对比分析
- `docs/superpowers/research/2026-12-02-agent-credential-and-isolation-comparison.md` — 跨项目 Agent 凭证暴露与隔离机制横向对比

---

## 4. 核心审计问题清单（10 大板块）

### 板块 1：设计与实现的一致性
1. 当前项目的实际实现与原始设计（`PRODUCT.md`、v5 spec、`PLAN-ISSUES.md`）是否一致？
2. 所有**不一致/偏离**的地方分别是怎么改的？为什么要改？
3. 客观评估：这些修改后的新方案，相比原设计是**更好了还是更差了**？哪些应该回正，哪些应该反向更新设计文档？

### 板块 2：实现正确性、代码简洁度、过度防御与死代码清理
1. 当前代码与功能的实现是否正确？是否存在隐蔽的逻辑缺陷、竞态条件或边界错误？
2. 代码和功能是否足够简洁？有没有**过度防御性编程**（over-defensive code）、冗余抽象或不必要的复杂度？
3. 哪些代码和模块可以**大幅简化**？
4. 有没有**用不到的功能、死代码（dead code）、废弃兼容逻辑或可彻底清理的冗余代码**？

### 板块 3：自治流水线与“去人工中继”断点（整合原议程 A / B / C / E）
1. **B 组规则复盘**：rules 4/7/10 与固定指令块在 8.3、8.4a/b/c 中的实际效果如何？还有哪些规则仍在无谓地打断 Worker？
2. **A 组 6 大人工断点**：
   - A1：Host 侧自动跑全量测试（含 loopback 与 UI `tsc`/`test:browser`）；
   - A2：Job-branch PR gate 自动推 GitHub、触发并读取双平台 CI；
   - A3：`dispatch_task` 的 `base_branch` 限制与模糊报错（仅返回 `"Tool request refused"`）；
   - A4：Ticket 预算上限与自动续期规则（8.3、8.4b 均触发了人工 `extend_ticket`）；
   - A5：合并进 `main`、`HANDOFF.md` verdict、删分支的自动化闭环；
   - A6：同任务新 Run 落地后自动将旧 Run 标记为 `superseded`。
3. **E 组退役 merge reviewer 的前置条件**：
   - E17：补齐 A1/A3/A4 的缺失设计；
   - E18：无人工 merge reviewer 时的 UI 1440/375 验收方案（如 Reviewer Run 自动附截图）；
   - E19：“stable pipeline” 判据（何时允许从 `human` 切到 `by_risk`/`direct`，何时自动回退）。

### 板块 4：安全边界、鉴权一致性与隔离
1. **全量路由权限矩阵**：逐条核查 `bins/polyclaved/src/hub_api/http.rs` 与 `routes.rs` 中所有敏感/写接口，确认 `local token` vs `paired-device token`（含 loopback 与 Tailscale remote）的拦截逻辑是否一致无漏洞（8.3 曾抓出 `is_remote()` 漏拦 loopback paired-device 的漏洞）。
2. **Token / Secret 防泄漏**：审计日志、SSE `change_log`、MCP 工具返回、`setup` diff 预览、`daemon.json`、`daemon.log`、`LaunchAgent` plist、以及 Worker 环境变量清洗。
3. **沙箱与进程清理**：审计 Seatbelt 规则、`detect_sandbox_denial` 重设计（议程 #13）、`POLYCLAVE_TURN_SCOPE` 清理，以及 `released_worker_cancels_without_correction_and_removes_only_turn_files` 在沙箱内 0% CPU 挂死的原因。

### 板块 5：状态机、数据完整性与孤儿资源（Store / Mirror / PR Gate）
1. **R1 与 Attempt 隔离不变量**：是否存在绕过 R1 标 `done` 或错误复用未验证 Attempt 的路径？
2. **PR Gate 生命周期闭环**：8.3 手检暴露出 `pr_gates` **缺少 cancel/reject 路径**（废弃的 `awaiting_human_approval` gate 无法通过 UI/API 结单，进而阻塞删项目）；同时复查议程 #12（Per-Run vs Job-branch gate 行为差异）和 #16（`branch_cleanup` 遗留项：`git cherry` 忽略 merge commit、mirror preflight 重复运行）。
3. **SQLite 与磁盘清理**：核查 `delete_project` 的表覆盖与外键约束、长周期运行后的 worktree/mirror/staging 残留清理。

### 板块 6：跨平台（macOS / Windows）隐患与测试稳定性
1. **同类 Windows 隐患全库扫描**：8.3、8.4a、8.4c 连续踩中 3 个同类 Windows 坑（`std::fs::canonicalize` 保留 `\\?\` 前缀、对已打开文件调 `write_private_file` 触发 `os error 32`）——全库是否还有残留的同类隐患？
2. **Flaky 测试与沙箱能力缺口**：核查已知偶发失败测试（`worker.rs:880` Windows 10060、`scm_events_route_to_the_owning_hub_and_wake_it`、`hub-hygiene.mjs:121`），以及 UI 沙箱缺少 `node_modules` 导致的重复返工（议程 #13a）。

### 板块 7：大文件与架构耦合债务（为 Batch 9 铺路）
- 当前 Rust 代码共 **82,692 行**，核心文件已严重膨胀：`hub_api/tests.rs`（10,711 行）、`pr_gate.rs`（6,100 行）、`hub_api.rs`（5,491 行）、`branch_cleanup.rs`（4,582 行）、`scm.rs`（3,127 行）、`stage2.rs`（2,997 行）、`cli_provider.rs`（2,932 行）、`runs.rs`（2,887 行）。
- Batch 9 将叠加多 vendor manager、model floors、context compaction、notebook 与 Hub fallback：哪些热点文件/耦合关系（含议程 #14 的 `polyclave-store` → `polyclave-os` 依赖）必须先拆或解耦？

### 板块 8：外部标杆与 GitHub 先进能力借鉴（延续 2026-11-29 竞品审查）
1. **对照历史竞品审查复盘**：请参考 `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`、`docs/superpowers/research/2026-11-25-orca-comparison.md` 与 `docs/superpowers/research/2026-12-02-agent-credential-and-isolation-comparison.md`，检查当时总结的 **T3 Code、Orca、Paseo** 等同类工具功能差异与借鉴点中：**哪些 Polyclave 已经吸收到位、哪些仍未吸收、哪些做法在今天看来可以更优？**
2. **新生态与更优替代方案**：结合 Polyclave 的架构和目标，当前 GitHub 开源生态中（包括但不限于 **Orca**、**T3 Code**、**Paseo**，以及其他优秀的 agent harness / coding orchestrator / worktree manager / MCP 编排项目）有哪些**更优秀、更简洁或更先进的功能/交互/架构模式**值得借鉴，甚至直接替换 Polyclave 现有实现？
3. 请给出具体的参考项目名、机制要点、与 Polyclave 现有实现的对比，以及是否值得引入的明确建议（无法联网核实的细节请标明“待联网核实”）。

### 板块 9：AI / Agent 自身视角的产品共创（开放提需求）
> Polyclave 是一个高度依赖 AI 和 Agent 的项目——无论是现在用来开发 Polyclave 自身，还是以后用来开发其他项目，**你们自己就是核心使用者之一，这个项目我们自己说了算，有什么功能想要都可以直接提。**

请站在 **AI / Agent 自己干活的视角** 坦诚回答：
1. **你们还想要什么功能？**（例如上下文/记忆、工具原语、错误反馈、沙箱能力、跨 Agent 协作、测试/构建回执、状态查询等，哪些能让你干活更快、更准、少返工？）
2. **哪些现有功能需要修改或重新设计？**（哪些机制反人类/反 AI、让你容易误判或白耗 token？）
3. **哪些现有功能根本用不到、建议直接删除？**
4. **有哪些功能是 T3 Code、Orca、Paseo 等常见 agent harness 没有、但 Polyclave 完全可以专门为 Agent 加上的“杀手级能力”？**

### 板块 10：遗留 Open Issues、端到端就绪度与模型梯队（整合原议程 F）
1. 复核 `PLAN-ISSUES.md` 中全部仍处于 `open` 状态的条目（如 `connect_loopback` busy-spin、Review 面板重渲染丢失 decision note、Hub visibility 与 branch handoff 缺口等）。
2. 对照 `README.md` 能力验证表，指出哪些能力至今仍只停留在离线 mock、缺乏真实环境端到端验证。
3. 核查 `docs/superpowers/evals/2026-12-08-c1-cleanup-bug.md` 与 MiniMax M4（API）评测前置条件（议程 #20–#21），以及 Codex `priority` tier 到期提醒（`2027-01-01`）。

---

## 5. 分模块切片执行计划（分批审查，保证深度）

不要求一次吐出全库审计结果，而是拆成 **5 个独立切片** 逐批派发给 5 个模型（4 个经 Polyclave 自动派发 + MiniMax M4 手动参与，每个切片各模型独立产出一份文件）：

| 切片 ID | 审查主题 | 重点阅读范围 | 核心覆盖板块 |
|---|---|---|---|
| **Slice 1** | **设计对齐、极简裁剪、外部标杆与 AI 自身需求** | `PRODUCT.md`、`README.md`、v5 spec、`PLAN-ISSUES.md`、`HANDOFF.md`（8.2–8.4c）、`2026-12-08-pre-batch9-audit-agenda.md`、竞品对比文档（`2026-11-29-competitor-review/deepseek.md`、`2026-11-25-orca-comparison.md`、`2026-12-02-agent-credential-and-isolation-comparison.md`） | 板块 1、3、8、9、10 |
| **Slice 2** | **核心编排、PR Gate、SCM 与自治断点** | `crates/polyclave-hub/src/`（`pr_gate.rs`、`scm.rs`、`scm_observer.rs`、`branch_cleanup.rs`、`cli_provider.rs`、`council.rs` 等） | 板块 1、2、3、5、7 |
| **Slice 3** | **Daemon 路由鉴权、CLI Edition 与 MCP 工具层** | `bins/polyclaved/src/`（`main.rs`、`auth.rs`、`routes.rs`、`hub_api.rs`、`hub_api/http.rs`、`daemon.rs`、`setup.rs`、`service.rs`、`lead_mcp*.rs`） | 板块 2、4、5、6、7 |
| **Slice 4** | **Core、OS 跨平台、适配器沙箱与 Store 持久化** | `crates/polyclave-core/src/`、`crates/polyclave-os/src/`、`crates/polyclave-adapters/src/`、`crates/polyclave-store/src/`、`crates/polyclave-proto/src/` | 板块 2、4、5、6、7 |
| **Slice 5** | **桌面/移动端 UI、交互流与可精简项** | `apps/polyclave-app/ui/src/`、`DESIGN.md`、`apps/polyclave-app/src-tauri/` | 板块 1、2、3（UI 验收）、8、9 |

> **执行节奏**：建议先跑 **Slice 1**（全貌与方向定调），再依次或两两并行跑 **Slice 2–5**。每个切片跑完 5 份模型报告后，由我们汇总出一份横向对比摘要供作者拍板。

---

## 6. 各模型报告统一输出模板

每个模型在每个切片中必须按以下结构输出报告，确保五份报告可直接横向对比：

```markdown
# Batch 8→9 Audit — <Slice ID> (<vendor> / <model> / <effort>)

## 1. Executive Summary (3–5 bullet points)
- 最关键的发现、最值得删除/简化的项、以及最重要的建议。

## 2. Design vs Implementation Drift (设计 vs 实现偏差)
- 表格或条目：`设计要求 (doc:line)` | `当前实现 (file:line)` | `为何修改` | `判断（更好/更差/需回正）`

## 3. Correctness, Simplicity, Over-Defense & Dead Code
- 按严重度标注 `[P0]` / `[P1]` / `[P2]` / `[Cut]`：
  - **位置**：`file:line`
  - **问题 / 冗余点**：精确事实
  - **简化或清理建议**：具体做法

## 4. Security, Isolation, State Machine & Cross-Platform (视切片适用)
- 权限矩阵漏洞、跨平台隐患（Windows/macOS）、状态机死角、测试稳定性问题。

## 5. External Benchmarks & Better Alternatives (GitHub / 开源借鉴)
- 参考项目（Orca / T3 Code / Paseo / 其他）| 机制与优势 | 可替换或改进 Polyclave 的哪部分 | 是否需联网核实

## 6. AI / Agent First-Person Wishlist (站在 AI 自身视角)
- **想要新增的功能**（尤其是其他 harness 没有的）
- **想要修改的现有机制**
- **建议直接删除的无用功能**

## 7. Prioritized Action List (排期建议)
- **Must fix before Batch 9 (P0/P1)**
- **Fold into Batch 9 design**
- **Nice to have / Defer**
```
