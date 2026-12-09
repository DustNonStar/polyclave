# Polyclave v5 — Batch 8→9 Full Audit Plan (v2)

> **Pinned Baseline**: `main @ b33f4cd` (8.2 `hub-chat-*`, 8.3 `project-delete`, 8.4a/b/c `cli-edition` merged; currently at the pre-Batch-9 **STOP** gate).
> **CI Baseline Status (honest snapshot)**: macOS CI and `privacy-scan` passed on `b33f4cd`; Windows `check` failed on GitHub Actions run `48244051042` (`concurrent_mcp_leads_share_one_daemon`, `os error 32` at `bins/polyclaved/tests/cli_daemon_lifecycle.rs:151` / `bins/polyclaved/src/daemon.rs:114`; root cause not yet verified on Windows — treat as an audit input, not a proven root cause).
> **Canonical LOC Definition (reproducible at `b33f4cd`)**:
> - Rust (`find crates bins apps/polyclave-app/src-tauri tests -name '*.rs' -print0 | xargs -0 wc -l`): **108,319** lines (~68.3k prod + ~40.0k tests; excluding `tests/` = 108,078).
> - UI (`find apps/polyclave-app/ui/src apps/polyclave-app/ui/tests -type f \( -name '*.ts' -o -name '*.tsx' -o -name '*.css' \) -print0 | xargs -0 wc -l`): **7,264** lines.
> - Exact per-crate and per-file counts live in the **S0 Fact Pack** (`docs/superpowers/audits/batch8-9/fact-pack.md`).
> **Pre-Audit Agenda Sources**: `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md` (items 1–22), `PLAN-ISSUES.md`, 8.3/8.4实测记录, 5 historical competitor/research docs, and Round 1 plan reviews from all 5 models (Codex, Claude, AGY, DSH, MiniMax M4).

---

## 1. 第一性原理、审计红线与“不审清单”

### 1.1 项目第一性原理
- **作者自用优先、MIT 开源**：Polyclave 不是商业化 SaaS，而是作者为**自己用着顺手**而做的个人多 Agent 编排器。
- **立项初衷**：参考了 **Orca**、**T3 Code**、**Paseo** 等同类工具，但它们的工作流对作者不够完善，因此自建 Polyclave。
- **核心判断标准**：一切审计结论与删改建议，都以 **“更极简、更可靠、自用更顺手、AI 自治度更高”** 为准绳。

### 1.2 明确的“不审清单”（Out of Scope）
以下企业级/商业化维度**明确不审**，禁止将其作为缺陷或建议塞入报告：
- 多租户隔离、企业级 RBAC / SSO / IAM；
- 合规审计日志（SOC2 / ISO / GDPR）与企业 SLA；
- 多语言国际化（i18n）、商业化计费与团队协作权限。

### 1.3 不可裁剪的安全不变量（Non-Cuttable Invariants）
模型在审查“过度防御/可删代码”时，**禁止建议删除或削弱**以下 6 条核心不变量：
1. **R1 验证链与 Attempt 隔离**：`done` 只能来自已通过独立验证的 Run/Attempt，绝不复用未验证状态。
2. **Git 安全红线**：`expectedHeadOid` 乐观锁、禁止 force-push、禁止改写 `main` 历史。
3. **沙箱 fail-closed 与凭据隔离**：Seatbelt/沙箱默认收紧、凭据/环境变量清洗不降级。
4. **五类鉴权边界**（见 4.4）：HTTP 路由、Agent MCP `ToolScope`、Lead MCP/CLI、Tauri IPC/Keyring、Mesh 入站。
5. **不可信数据与提示注入边界**：仓库代码、diff、PR 标题/正文、评论、Worker 输出一律视为不可信数据（`source='host'` 边界不可破）。
6. **私密文件权限与隐私扫描**：`0600`/`0700` 私密文件权限与 `scripts/privacy-scan.sh`。

### 1.4 审计铁律
1. **严格只读，绝不改代码**：本次审计只记录问题、分析原因、提出方案，**严禁修改任何业务代码、测试代码或配置**。
2. **既有断言全部标为“待核实”**：本方案中引用的历史问题（如 `pr_gates` 缺 cancel/reject、`is_remote()`、flaky 测试、议程条目）均属**待核实线索**，模型必须独立核查并给出 `confirmed` / `refuted` / `partial` + `file:line`，严禁直接复述为结论。
3. **证据分级**：每条发现必须标注证据等级：`static-inference`（静态推断）/ `test-evidenced`（有测试或命令输出证据）/ `needs-host-verification`（需宿主机/真机或 Windows 实测确认）。
4. **隐私合规**：仓库公开，所有报告**严禁写入**本地绝对路径、用户名、个人邮箱、私密仓库名或密钥样式字面量（归档前必须通过 `scripts/privacy-scan.sh`）。
5. **独立盲审**：5 个模型互不阅读彼此产出；所有切片报告在**全部切片完成前**不合入仓库可见路径，避免后序切片被前序模型污染。

---

## 2. 参与模型、宿主契约与派发机制

### 2.1 参与模型与实测参数核对

| Vendor | 目标模型 | 目标推理额度 | 宿主派发参数与实现核对 | 归档文件名 |
|---|---|---|---|---|
| **Codex** | `gpt-6.2-sol` | `max` | `vendor: "codex"`, `model: "gpt-6.2-sol"`, `reasoning_effort: "max"`（经 `model_reasoning_effort=` 传递） | `codex-gpt-6.2-sol.md` |
| **Claude** | `claude-opus-5-5` | `max` | `vendor: "claude"`, `model: "claude-opus-5-5"`, `reasoning_effort: "max"`（经 `--effort` 传递） | `claude-opus-5.5.md` |
| **Antigravity (`agy`)** | `gemini-4-neon-xhigh` | extra high | `vendor: "agy"`, `model: "gemini-4-neon-xhigh"`（`supports_reasoning_effort: false`，额度编码在模型名中） | `agy-gemini-4-neon.md` |
| **DeepSeek Harness (`dsh`)** | `deepseek-official/deepseek-flash` | — | `vendor: "dsh"`, `model: "deepseek-official/deepseek-flash"`（`supports_reasoning_effort: false`，模型经私有 patch overlay 注入） | `dsh-deepseek-4.1-flash.md` |
| **MiniMax** | `MiniMax M4` | 最高档 | 作者手动派发（相同 pinned SHA、相同 S0 事实包、相同切片提示词与模板；关闭自由联网检索；报告头实录模型/额度/联网状态） | `minimax-m4.md` |

> **实录要求**：每份报告开头必须如实记录**实际观察到的** `vendor / model / effort / network_access`，便于后续复核。

### 2.2 宿主只读契约与无损归档协议（消除 `review_only` 冲突与 32 KiB 截断）
1. **严格只读交付**：所有 Polyclave 审计 Run 均以 `review_only: true` 派发（`can_stage = !review_only`，禁止写文件或提交），仅通过 `submit_result(report=...)` 回传报告文本。
2. **宿主 `valid_review` 兼容**：Polyclave 宿主对 review-only Run 强校验 `## Callers`、`## Safety constraints`、`## Frequency claims`、`## Findings` 四个章节及文末代码块外的 `VERDICT:` 行；第 6 节模板已原生内置这些章节，避免 Run 被拒。
3. **体积上限与前置摘要**：Hub `get_run` 会在 `MAX_RUN_REPORT_BYTES = 32 KiB` 处截断，且外部 `mcp-lead get_run` 不返回 `report`。因此：
   - 每份报告控制在 **≤ 24 KiB**（约 8,000 中文字以内）；
   - 将 `Executive Summary`、`Finding Index` 与 `Prioritized Action List` 置于报告**最顶部**；
   - 协调者直接从 SQLite `attempts.report_text` 无损导出报告到仓库外暂存目录，待**全部切片完成**并经 `scripts/privacy-scan.sh` 校验 `clean` 后，再一次性以 docs-only commit 归档至 `docs/superpowers/audits/batch8-9/<slice-id>/<model>.md`。
4. **每切片独立 Ticket**：受限于 `MAX_TICKET_RUNS = 20`，每个切片单独建一个 Ticket（预算 6 Runs，保留重试余量）。
5. **额度、回退与停止规则**：
   - 任一 vendor 额度耗尽时**禁止静默换模型**；停止并由作者决定「记录覆盖缺口」或「补派并标注盲性变化」。
   - 若某切片中 >50% 发现仅重复 `PLAN-ISSUES.md` 已知条目，暂停并收紧下一切片提示词（提高新发现门槛）再继续。
   - **配额模式选项**：默认 **全量 5 模型对比**（7 切片 × 4 Polyclave Runs = 28 Runs + 7 份手动 MiniMax M4）；若作者在 Slice 1 完成后希望节省额度，可在 Slice 2–6 切换为 **3 模型轮换模式**（Slice 1 与 Slice 7 保持 5 模型全量，其余每片 3 模型轮换）。
6. **反哺 Batch 9（议程 #22）**：当前每个 `review_only` 审计 Run 都是一次性 Worker 会话、无法复用 prompt cache；本次审计顺带记录成本与缓存痛点，作为 Batch 9「常驻按 vendor 复用的只读 manager 会话（`hub_provider_threads` `--resume`）」的实测依据。

---

## 3. 必读基线文档索引

按切片范围按需查阅（所有切片均必读 **S0 事实包**）：
- **S0 事实包**：`docs/superpowers/audits/batch8-9/fact-pack.md`（Slice 1 派发前一次性脚本生成）
- **产品与设计规范**：`PRODUCT.md`、`README.md`、`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`、`docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md`、`PLAN-ISSUES.md`、`DESIGN.md`、`docs/CLI-QUICK-START.md`
- **协作规则与复盘**：`AGENTS.md`、`REVIEWER.md`、`scripts/lead/README.md`、`docs/LESSONS.md`、`HANDOFF.md`（重点 8.2–8.4c）、`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`、`.github/workflows/`
- **历史竞品与安全调研（共 5 份一手材料）**：
  - `docs/superpowers/research/2026-11-24-prior-art-and-direction.md`
  - `docs/superpowers/research/2026-11-24-t3-probe-results.md`
  - `docs/superpowers/research/2026-11-25-orca-comparison.md`
  - `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`
  - `docs/superpowers/research/2026-12-02-agent-credential-and-isolation-comparison.md`

---

## 4. 核心审计维度（9 大维度，去重且可证伪）

### D1：设计与实现的一致性（切片局部偏差）
- 不做全库重复抄写：基于 S0 事实包的「spec decision → 实现位置」索引，各切片**仅汇报本切片代码/文档相关的偏差**。
- 对每条偏差说明：原设计（`doc:line`）→ 现实现（`file:line`）→ 修改原因 → 判断（`更好 / 更差 / 需回正 / 反向更新文档`）。
- 重点核查文档间真实冲突（例如待核实项：`PRODUCT.md:23` 与 `README.md:204` 关于手工 `accept` 的表述差异）。

### D2：正确性、极简度、过度防御与产品级死代码
- **逻辑正确性**：隐蔽缺陷、竞态条件、边界错误。
- **过度防御尖锐探针（逐条核查）**：
  1. 哪个测试能走到该错误分支？外部输入造不出且无测试覆盖 → 标 `Cut`；
  2. 仅在测试中构造的生产错误变体、单实现 trait / 仅用于注入 fake 的抽象 → 提议改为 test-only seam；
  3. 永远取默认值的配置开关（env / settings / CLI flag / Ticket 字段）→ 提议删开关；
  4. 多层重试/超时叠加路径；
  5. 给不出真实触发证据的 fallback（`host_fallback`、404 降级等）→ `Cut-candidate`；
  6. 为已修复的厂商 CLI 怪癖保留的兼容代码（agy `--sandbox`、dsh overlay、codex service tier 等）是否仍有效。
- **产品级死代码与暂停功能**：重点盘点长期暂停/未在真实 Run 用过的功能（如 **Mesh、Council、Evolution、Triage、Curation、Pet Stage**、仅服务于即将退役的 merge reviewer 的代码、桌面与 CLI 重复实现），每项给出**可达性 + 爆炸半径 + 可删行数估算**。
- **模块复杂度预算表**：每个代码切片在 `## Frequency claims` 中附带简表（`模块 | LOC | pub fn 数 | 错误变体数 | 开关数 | 测试数 | 是否真机验证`），便于跨模型量化比较“极简度”。

### D3：自治流水线、“无人值守”口径与额度弹性
- **三层同审**：同时审 Rust 门禁代码、`scripts/lead/README.md` + `AGENTS.md` 的 playbook、以及 `HANDOFF.md` 中的实际人工介入记录。
- **既有议程全覆盖（均标待核实）**：A1–A6（Host 自动全量测试、Job-branch PR gate 自动推 CI、dispatch `base_branch` 与模糊拒绝、Ticket 预算自动续期、合并/verdict/删分支闭环、旧 Run 自动 `superseded`）、B4/B7/B10、C11、D15（`cap=9` vs `MAX_TICKET_RUNS=20`）、D16、E17–E19（退役 merge reviewer 前置条件、UI 1440/375 验收、stable pipeline 判据）。
- **“作者消失 7 天”无人值守推演**：哪些 job 会卡死、什么资源会堆积、哪些动作必须人工点一下；以「每 job 人工介入次数」作为量化基线。
- **供应商额度 / 429 / 中断弹性**：lead 本身是有额度的 CLI（单点），审计限流/额度耗尽检测、Run 落态、接手机制与花费可见性。

### D4：安全边界（5 类鉴权面）、提示注入与安装/生命周期卫生
1. **五类鉴权面全量矩阵**（对照 S0 事实包逐条核查）：
   - HTTP 路由（`local token` vs `paired-device token`，同时覆盖 loopback 与 Tailscale remote；待核实 8.3 `is_remote()` 类遗漏）；
   - Agent MCP `ToolScope`（`bins/polyclaved/src/hub_api/tools.rs`）；
   - Lead MCP / CLI（`bins/polyclaved/src/lead_http.rs`、`lead_mcp*.rs`）；
   - Tauri IPC 与 Keyring（`apps/polyclave-app/src-tauri/src/{keyring,shell}.rs`）；
   - Mesh 入站（`crates/polyclave-mesh/`、`/mesh` 路由是否在 `/api` 鉴权中间件之外、`mesh-root.key` 权限与暴露面）。
2. **提示词与提示注入抵抗力**：审计 `REVIEWER_SYSTEM_PROMPT`、`crates/polyclave-core/src/runner.rs` `worker_instructions`、Hub 系统提示、记忆摘要；检查 Worker 产出的 diff/注释/PR 文本能否注入并操控 Reviewer 给出 `APPROVE` 或污染记忆库。
3. **安装 / 升级 / 卸载与 Secret 卫生**：审计 `polyclaved setup` 改写 `.claude.json` / `.codex/config.toml`、重复执行是否累积 `issue_local_cli_device_token`（`crates/polyclave-store/src/stage3.rs:176`）、吊销是否即时生效、卸载是否清理 `LaunchAgent` / 令牌 / 状态目录，以及日志/SSE/MCP/env 清洗中的 secret 防泄漏。

### D5：状态机、灾难恢复、并发正确性与资源生命周期（合并原 4.3 与 5.3）
1. **R1 与 PR Gate 状态机**：是否存在绕过 R1 标 `done` 的路径；待核实 `pr_gates` 缺 cancel/reject 阻塞 `delete_project`、Per-Run 与 Job-branch gate 两套并存是否可合并、`branch_cleanup` 的 `git cherry` merge-commit 与重复 mirror preflight。
2. **灾难恢复与数据完整性**：全部状态在 `polyclave.sqlite` + `mirrors/` + `worktrees/`，审计备份/恢复、schema 迁移失败回滚、不可逆 `delete_project` 覆盖表与外键、状态目录迁移到新机器、磁盘写满与崩溃恢复。
3. **并发正确性与长周期资源治理**：`max_concurrent_runs = 5` 下的同仓竞争（镜像锁、SQLite WAL 写冲突、同 Ticket 并行 Run）；无节点时 Mesh 30s 心跳（待核实 `hub_api.rs:1554`）、`mirrors/`/`worktrees/`/`staging/` 磁盘增长、孤儿进程、Seatbelt `detect_sandbox_denial` 重设计、`POLYCLAVE_TURN_SCOPE` 清理与 `released_worker_cancels...` 沙箱 0% CPU 挂死。

### D6：跨平台（macOS / Windows）、测试稳定性与可观测性
- **Windows 同类隐患全库扫描**：`std::fs::canonicalize` 保留 `\\?\` 前缀、对已打开文件调 `write_private_file` 触发 `os error 32`（含待核实项 `cli_daemon_lifecycle.rs:151` / `daemon.rs:114`）。
- **macOS 平台单点**：`sandbox-exec` 弃用风险与降级/隔离边界。
- **Flaky 测试与沙箱能力缺口**：核查待核实项 `worker.rs:880`（Windows 10060）、`scm_events_route_to_the_owning_hub_and_wake_it`、`hub-hygiene.mjs:121`，以及 UI 沙箱缺少 `node_modules` 导致的返工。
- **可观测性与自诊断**：Run/Daemon 卡住时用户看到什么、日志与状态接口是否足以快速定位。

### D7：Batch 9 耦合债务与拆分解耦缝
- 不泛泛讨论“该不该拆”，只回答：**哪些热点文件/依赖关系直接挡住 Batch 9**（多 vendor manager、model floors、context compaction、notebook、Hub fallback、常驻只读 manager 会话复用），并给出**精确的模块边界（缝）、要迁移的符号、以及需同步迁移的测试**（含待核实项 `polyclave-store` → `polyclave-os` 依赖）。

### D8：外部标杆与替代方案（仅在 Slice 7 执行，离线/联网解耦）
- **8a 离线增量对比（必做）**：先通读第 3 节全部 5 份历史竞品/安全调研，**只写增量**，聚焦三个离线可验证问题：
  1. **依赖替代**：手写子系统能否用活跃 crate 替换（硬门槛：可净删 **≥ 300 行**）；
  2. **厂商 CLI 能力重复**：Polyclave 是否重复实现了 Claude / Codex / AGY / DSH CLI 自身已有的隔离、worktree、review、resume 能力；
  3. **机制级对比**：只允许「某项目用机制 X 解决 Y，Polyclave 用 Z → 结论：`替换` / `借鉴一处` / `明确不引入（写理由）` + 可删 Polyclave 哪些行」，禁空泛形容词。
- **8b 联网快照（可选、独立前置）**：派发前先实测各 vendor 沙箱 `allow_network` 实际行为；所有 5 模型盲审期间**一律关闭自由联网**。若作者需要外部新生态核实，先由单次联网任务产出带日期的冻结快照 `docs/superpowers/audits/batch8-9/external-landscape.md`（≤ 20 条清单），再统一喂给 Slice 7 的 5 个模型。

### D9：AI / Agent 第一人称产品共创（仅在 Slice 7 执行，证据化）
- **分角色摩擦日志（Worker / Reviewer / Hub）**：必须引用具体 `Run id`、`HANDOFF.md` 行或 `file:line`，说明最近导致白跑/返工/误判的机制，以及**什么状态必须在 compaction/恢复后存活**。
- **Top ≤ 5 愿望清单（按 ROI 排序）**：`ROI ≈ 发生频率 × 省下 Run 数 ÷ 实现复杂度`，每条新增建议**必须同时点名 1–2 项可简化或删除的现有机制**（一增一减原则）。
- **反向清单（Anti-Wishlist）**：明确列出**哪些决策绝不应该自动化**（方向变更、不可逆删除、失控的额度消耗等）。

> **明确移出本次代码审计的项**：MiniMax M4 能力评测与模型梯队对比留在独立评测文档 `docs/superpowers/evals/2026-12-08-c1-cleanup-bug.md`（避免污染盲审）；Codex `priority` tier 到期提醒（`2027-01-01`）移出审计正题，作为日常运维待办保留。

---

## 5. 分步切片执行计划（Step 0 + 7 个均衡切片）

### Step 0：S0 事实包（单次脚本化、零主观判断）
在派发 Slice 1 之前，一次性脚本生成并提交 `docs/superpowers/audits/batch8-9/fact-pack.md`，包含：
1. Pinned SHA（`b33f4cd`）与可复现的逐 crate / 逐文件 LOC 表（区分生产与测试）；
2. HTTP 路由 + 鉴权中间件清单、Agent MCP 与 Lead MCP 工具清单；
3. SQLite 表与外键清单、公开 env / settings / CLI 开关清单；
4. `PLAN-ISSUES.md` 中**仅 `open` 条目**索引、spec decision → 切片/文件映射表；
5. `b33f4cd` CI 现状、已知 flaky 测试精确路径、`HANDOFF.md` 8.2–8.4c 人工介入统计。

> 5 个模型共享同一份事实包：**盲的是彼此的判断，不是基础事实**，避免 5 倍重复统计与口径冲突。

### Step 1：7 个均衡切片（全仓无死角覆盖）
大型测试文件（`bins/polyclaved/src/hub_api/tests.rs` 10,711 行、`crates/polyclave-hub/src/pr_gate/tests.rs` 9,020 行、`apps/polyclave-app/ui/tests/` ~4,000 行）一律**仅按需定向 grep**，禁止整文件通读浪费上下文。

| 切片 ID | 审查主题 | 重点阅读范围（全仓覆盖） | 覆盖维度 |
|---|---|---|---|
| **Slice 1** | **自治流水线、文档对齐与 Open Issues** | `fact-pack.md`、`PRODUCT.md`、`README.md`、v5 spec、Batch 9 plan、`PLAN-ISSUES.md`、`AGENTS.md`、`REVIEWER.md`、`scripts/lead/README.md`、`docs/LESSONS.md`、`HANDOFF.md`（8.2–8.4c）、`2026-12-08-pre-batch9-audit-agenda.md`、`docs/CLI-QUICK-START.md` | D1、D3、D4（提示词/边界） |
| **Slice 2** | **PR Gate、SCM、分支清理与合并闭环** | `crates/polyclave-hub/src/{pr_gate.rs,scm.rs,scm_observer.rs,branch_cleanup.rs}`（`pr_gate/tests.rs` 定向 grep） | D1、D2、D3、D5、D7 |
| **Slice 3** | **Hub 编排、CLI Provider、Mesh 与暂停功能清理** | `crates/polyclave-hub/src/` 其余模块（`cli_provider.rs`、`council.rs`、hub 主循环/记忆/提示词、evolution/triage/curation 等）、`crates/polyclave-mesh/src/` | D1、D2、D3（额度/提示词）、D4（Mesh `/mesh`）、D7 |
| **Slice 4** | **Daemon 路由鉴权、MCP 工具层、CLI 生命周期与打包 CI** | `bins/polyclaved/src/`（`main.rs`、`auth.rs`、`routes.rs`、`hub_api.rs`、`hub_api/http.rs`、`hub_api/tools.rs`、`lead_http.rs`、`lead_mcp*.rs`、`daemon.rs`、`setup.rs`、`service.rs`、`project_cleanup.rs`）、`scripts/`、`packaging/homebrew/`、`.github/workflows/`（`hub_api/tests.rs` 与 `bins/polyclaved/tests/` 定向 grep） | D2、D4（HTTP/MCP/Lead/setup）、D5、D6、D7 |
| **Slice 5** | **Core、Store 持久化、Proto、OS 跨平台与 Adapters 沙箱** | `crates/polyclave-core/src/`、`crates/polyclave-store/src/`（含 `stage2.rs`/`stage3.rs`）、`crates/polyclave-proto/src/`、`crates/polyclave-os/src/`、`crates/polyclave-adapters/src/`、`tests/fixtures/fake_agent.rs` | D2、D4（沙箱/env/提示词）、D5（SQLite/灾备/并发/孤儿）、D6（跨平台/flaky）、D7（`store→os`） |
| **Slice 6** | **桌面/移动端 UI 与 Tauri 安全边界** | `apps/polyclave-app/ui/src/`、`DESIGN.md`、`apps/polyclave-app/src-tauri/src/`（含 `keyring.rs`/`shell.rs`）（`ui/tests/` 定向 grep） | D1、D2、D3（UI 1440/375 验收）、D4（Tauri IPC/Keyring）、D6 |
| **Slice 7** | **外部标杆（8a/8b）与 AI 第一人称产品共创** | 5 份历史竞品/安全调研文档、可选冻结快照 `external-landscape.md`、`fact-pack.md`、`HANDOFF.md` | D8（8a/8b）、D9（AI Wishlist + Anti-Wishlist） |

---

## 6. 统一输出模板（宿主 `valid_review` 兼容，硬上限 ≤ 24 KiB）

每份报告必须严格遵循以下结构（4 个宿主必填节名不可改动，`VERDICT:` 必须在末行且在代码块外）：

```markdown
# Batch 8→9 Audit — <Slice ID>

- **Pinned SHA**: `b33f4cd`
- **Vendor / Observed Model / Effort**: `<vendor> / <model> / <effort or n/a>`
- **Network Access Observed**: `no` / `yes (unused)`

## Executive Summary
- （3–5 条最核心结论：最致命风险、最值得删除/简化的项、最重要建议）

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P0/P1/P2/Cut | static-inference / test-evidenced / needs-host-verification | novel / known | `file:line` | 一句话摘要 |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F...
- **Fold into Batch 9 design**: F...
- **Cut / Simplify**: F...
- **Defer**: F...

## Callers
- **Coverage Declaration**:
  - Full read: `...`
  - Grep-only: `...`
  - Not touched: `...`
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: （本切片核查的调用入口、鉴权面或模块缝）

## Safety constraints
- **Non-Cuttable Invariants Audit**: （确认本切片是否违背 1.3 的 6 条安全不变量，以及五类鉴权面/提示注入/灾备核查结果）
- **Verification of Plan's "To-Verify" Claims**: （对本切片涉及的待核实线索给出 `confirmed` / `refuted` / `partial` + `file:line`）

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**:
  - 代码切片输出模块复杂度预算表（`模块 | LOC | pub fn | Error variants | Switches | Tests | Real-device verified`）；
  - 流程/工具切片输出返工频率、fallback 触发证据或人工介入统计。

## Findings
### F1 [<Severity>] [<Evidence>] [<novel|known>] <Title>
- **Location**: `file:line` (`symbol`)
- **Problem / Drift / Redundancy**: 精确事实（若是设计偏差，附 `doc:line` 与判断）
- **Action & Blast Radius**: 具体修复或删除建议（含预估 LOC delta / Batch 9 拆分缝）
- **Host Verification Command**（仅 `needs-host-verification` 必填）: `<command>`

（Slice 7 额外包含 `## External Benchmarks (8a/8b)` 与 `## AI First-Person Wishlist & Anti-Wishlist`）

## Not Checked
- 明确列出本切片未检查的文件、因沙箱受限无法验证的假设、以及需真机/Windows 复核的项。

VERDICT: REQUEST CHANGES
```
> `VERDICT` 判定规则：本切片发现任一 `P0` 或 `P1` 填 `VERDICT: REQUEST CHANGES`；仅 `P2` / `Cut` / 无缺陷填 `VERDICT: APPROVE`。

---

## 7. 严重度定义、合成协议与审计验收标准

### 7.1 统一严重度与证据等级
- **P0**：数据丢失/损坏、绕过 R1/Attempt 隔离的错误 `done`、令牌/密钥泄漏或鉴权绕过、沙箱逃逸或提示注入提权。
- **P1**：真实功能缺陷、跨平台失败、死锁/挂死、或有绕法的自治流水线断点。
- **P2**：可维护性、Batch 9 耦合债务、可观测性或交互摩擦。
- **Cut**：不触碰 1.3 安全不变量的死代码、暂停功能、过度防御分支、零使用开关或重复机制。

### 7.2 跨模型合成与核实规则
1. **按 `(file, symbol)` 去重**：区分 `read-no-findings`（读过且确认无问题）、`not-read`（未读）与 `sandbox-limited`（沙箱受限），不把未读当成“无缺陷”。
2. **禁止少数服从多数**：哪怕仅 1 个模型报出的 `P0` / `P1`（标 `single-source`），也**必须保留**并经一手代码/测试交叉核实或证伪（历史 C1 bug 即为单模型发现）；多模型一致标 `confirmed`。
3. **交叉核实与锚点校准**：所有 `P0` / `P1` 与 `Cut` 项在写入最终台账前须由协调者/跨 vendor 对照一手代码核实；单独统计 MiniMax M4 的 `file:line` 锚点准确率，作为后续接入评估依据。

### 7.3 审计最终交付物（4 份台账，零业务代码改动）
全部切片完成并经作者 triage 后，产出 4 份汇总文档（不改任何生产/测试代码；经作者拍板后再决定哪些写入 `PLAN-ISSUES.md`）：
1. **确认缺陷台账**（`P0` / `P1` / `P2`，带核实后的 `file:line` 与宿主验证命令清单）；
2. **精简与可删清单**（含可达性、爆炸半径、预估可删 LOC）；
3. **Batch 9 阻塞项与解耦缝地图**（含热点文件拆分缝与议程 #22 常驻只读 manager 会话设计输入）；
4. **未审与待真机验证清单**（明确标出仍需 Windows/macOS 真机或真实 vendor 端到端验证的项）。
