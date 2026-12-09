# Polyclave v5 — Batch 8→9 Full Audit Plan (v2.1 Final)

> **Code Baseline SHA**: `b33f4cd`（8.2 `hub-chat-*`、8.3 `project-delete`、8.4a/b/c `cli-edition` 已全部合入，当前处于 Batch 9 前置 **STOP** 节点）。
> **Dispatch Baseline**: `main @ <S0-sha>`（合入本方案与 S0 事实包后的 docs-only 提交，门禁要求 `git diff --stat b33f4cd..HEAD -- ':!docs'` 为空；Worker 禁止将 docs-only SHA 差异报为缺陷）。
> **CI Baseline Snapshot**: `b33f4cd` 与 `1ee14dc` 代码树完全一致；macOS CI 与 `privacy-scan` 全绿，Windows `check` 在相同代码树上呈间歇性失败（`1ee14dc` run `48241790529` 绿、`b33f4cd` run `48244051042` 红于 `concurrent_mcp_leads_share_one_daemon` `os error 32`；`bins/polyclaved/tests/cli_daemon_lifecycle.rs:151` 与 `bins/polyclaved/src/daemon.rs:114` 为报错表象点，根因尚未在 Windows 上验证）。
> **Canonical LOC Definition (reproducible at `b33f4cd`)**:
> - Rust (`find crates bins apps/polyclave-app/src-tauri tests -name '*.rs' -print0 | xargs -0 wc -l`): **108,319** 物理行（扣除独立测试与内联 `#[cfg(test)]` 后纯生产约 48k、测试约 60k；逐文件精确拆分见 S0 事实包）。
> - UI：`apps/polyclave-app/ui/src`（`.ts/.tsx/.css`）**7,264** 行 + `apps/polyclave-app/ui/tests/*.mjs` **4,043** 行 + `apps/polyclave-app/ui/index.html` **129** 行。
> **Sources**: 整合自 `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`（items 1–22）、`PLAN-ISSUES.md`、8.3/8.4 实测记录、5 份历史竞品/安全调研，以及 5 个模型（Codex、Claude、AGY、DSH、MiniMax M4）的两轮预审共识。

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
- 新增多语言国际化（i18n）能力（注：现有 `ui/src/i18n.ts` 的精简/死代码仍归 D2 审查）、商业化计费与团队协作权限；
- 模型梯队/MiniMax M4 能力评测（留在 `docs/superpowers/evals/2026-12-08-c1-cleanup-bug.md`，不混入代码盲审，对应议程 #20–#21）。

### 1.3 不可裁剪的安全不变量（Non-Cuttable Invariants）
模型在审查“过度防御/可删代码”时，**禁止建议删除或削弱**以下 6 条核心不变量：
1. **R1 / R3 与 Attempt 隔离**：`done` 只能来自已通过独立验证的 Run/Attempt，绝不复用未验证状态；保护 append-only authoritative mirror 与不可变 per-Run base refs（`AGENTS.md:73`、v5 spec §4.3）。
2. **Git 安全红线**：`expectedHeadOid` 乐观锁、禁止 force-push、禁止改写 `main` 历史。
3. **沙箱 fail-closed 与凭据隔离**：Seatbelt/沙箱默认收紧、凭据/环境变量清洗不降级。
4. **五类鉴权边界**（见 D4）：HTTP 路由、Agent MCP `ToolScope`、Lead MCP/CLI、Tauri IPC/CSP/Keyring、Mesh 入站。
5. **不可信数据与提示注入边界**：仓库代码、diff、PR 标题/正文、评论、Worker 输出一律视为不可信数据（`source='host'` 边界不可破）。
6. **私密文件权限与隐私扫描**：`0600`/`0700` 私密文件权限与 `scripts/privacy-scan.sh`。

### 1.4 审计铁律
1. **严格只读，绝不改代码**：本次审计只记录问题、分析原因、提出方案，**严禁修改任何业务代码、测试代码或配置**；审计报告中的 `VERDICT: REQUEST CHANGES` **绝不自动触发修复 Run**。
2. **既有断言全部标为“待核实”**：本方案中引用的历史问题均属**待核实线索**，模型必须独立核查并给出 `confirmed` / `refuted` / `partial` + `file:line`，严禁直接复述。
3. **证据分级**：每条发现必须标注证据等级：`static-inference`（静态推断）/ `test-evidenced`（有测试或命令输出证据）/ `needs-host-verification`（需宿主机/真机或 Windows 实测确认）。
4. **隐私合规**：仓库公开，所有报告**严禁写入**本地绝对路径、用户名、个人邮箱、私密仓库名或密钥样式字面量。
5. **独立盲审与活体防泄漏**：5 个模型互不阅读彼此产出；所有切片报告在**全部切片完成前**不合入仓库可见路径；每切片冻结逐字一致的提示词（不把前片发现带入后片）；审计 Run 的 `resolve_run` 仅写无内容占位（如 `audit retry`），避免经 `runs.rs:1342` 写入 `verified` 记忆并通过 `memory_brief` 泄漏给后续 Worker；合成前不 curate 审计 `memory_propose` 候选。

---

## 2. 参与模型、宿主契约与派发机制

### 2.1 参与模型与实测参数核对

| Vendor | 目标模型 | 目标推理额度 | 宿主派发参数与实现核对 | 归档文件名 |
|---|---|---|---|---|
| **Codex** | `gpt-6.2-sol` | `max`（宿主夹断为 `xhigh`） | `vendor: "codex"`, `model: "gpt-6.2-sol"`, `reasoning_effort: "max"`（`codex.rs:21-30` 夹断为 `model_reasoning_effort="xhigh"`） | `codex-gpt-6.2-sol.md` |
| **Claude** | `claude-opus-5-5` | `max` | `vendor: "claude"`, `model: "claude-opus-5-5"`, `reasoning_effort: "max"`（经 `--effort` 传递） | `claude-opus-5.5.md` |
| **Antigravity (`agy`)** | `gemini-4-neon-xhigh` | extra high | `vendor: "agy"`, `model: "gemini-4-neon-xhigh"`（`supports_reasoning_effort: false`；已在本机实测可用） | `agy-gemini-4-neon.md` |
| **DeepSeek Harness (`dsh`)** | `deepseek-official/deepseek-flash` | — | `vendor: "dsh"`, `model: "deepseek-official/deepseek-flash"`（`supports_reasoning_effort: false`，模型经私有 patch overlay 注入） | `dsh-deepseek-4.1-flash.md` |
| **MiniMax** | `MiniMax M4` | 最高档 | 作者手动派发（相同 Dispatch Baseline、相同 S0 事实包、相同切片提示词与模板；关闭自由联网检索） | `minimax-m4.md` |

> **实录要求**：每份报告开头如实记录**实际观察到的** `vendor / model / effort / network_access`（无法自证的项填 `unknown (host preflight)`）。

### 2.2 宿主只读契约、派发预检与无损归档协议
1. **严格只读交付**：所有 Polyclave 审计 Run 均以 `review_only: true` 派发（`can_stage = !review_only`，禁止暂存或提交，worktree 内任何误写均不进入仓库），仅通过 `submit_result(report=...)` 回传报告文本（上限 128 KiB）。
2. **宿主 `valid_review` 校验与协调者门禁**：
   - 宿主 `pr_gate.rs:32-33` 强校验 **3 个标题**（`## Callers`、`## Safety constraints`、`## Frequency claims`，代码块外各需至少一行非 `VERDICT` 正文）+ 末行代码块外纯 ASCII 冒号 `VERDICT: <APPROVE | APPROVE WITH NITS | REQUEST CHANGES>`（无尾随文字；`attempts.rs:77-137`）。`## Findings` 为本方案必填扩展节。
   - 由于 `submit_result` 不会拒收无效格式（只令 `valid_review = false`），**协调者必须在计入有效报告前逐份校验** 3 个宿主标题 + `## Findings` + 合法 `VERDICT:`，不合格则使用该切片 Ticket 预算重跑。
3. **体积软上限与无损导出/脱敏顺序**：
   - Hub `get_run` 在 `MAX_RUN_REPORT_BYTES = 32 KiB` 处截断，且 Lead `get_run`（`routes.rs:335-345`）不返回 `report`——**禁止通过 `get_run` 采集报告**。
   - 报告软上限 **≤ 24 KiB**；若篇幅紧张，优先压缩 `Findings` 正文，**绝不裁剪** `Finding Index`、`Prioritized Action List` 与 3 个宿主必填节。
   - 导出命令直接查 SQLite 终态 Attempt：`SELECT COALESCE(a.report_text, json_extract(r.payload_json, '$.report')) FROM attempts a LEFT JOIN results r ON r.attempt_id = a.id WHERE a.run_id = ? ORDER BY a.id DESC LIMIT 1;`（导出到仓库外暂存目录）。
   - **隐私扫描顺序**：因 SQLite 导出绕过 Hub 脱敏且 `scripts/privacy-scan.sh` 仅扫描已提交历史，归档必须按四步执行：① 先在外部暂存目录预筛脱敏 → ② 按 ASCII kebab-case `<slice-id>` 组装单一 docs-only 本地提交至 `docs/superpowers/audits/batch8-9/<slice-id>/<model>.md` → ③ 运行 `scripts/privacy-scan.sh origin/main`（若脏则 amend 该未推提交）→ ④ 推送。
4. **每切片独立 Ticket 与派发预检**：
   - 受 `MAX_TICKET_RUNS = 20` 限制，每个切片独立建一个 Ticket，显式传 `max_runs: 6` 与非空 `allowed_paths`（如 `["docs/superpowers/audits/batch8-9/"]`，`runs.rs:702-707` 要求非空）。
   - `DEFAULT_LOCAL_RUN_CAP = 3`（`runs.rs:27`），并发派发 4 个模型前须确认 `PUT /api/settings/local-runs {"max_concurrent_runs": 5}`（或分 3+1 派发）。
5. **额度、回退与配额模式**：
   - 任一 vendor 额度耗尽时**禁止静默换模型**；停止并由作者决定「记录覆盖缺口」或「补派并标注盲性变化」。
   - 默认采用 **8 切片全量 5 模型对比**（`8 × 4 = 32` Polyclave Runs + 8 份手动 MiniMax M4）；Slice 1 完成后若作者希望节省额度，可切换为 **3 模型轮换模式**（Slice 1 与 Slice 7 保持 5 模型全量，Slice 2–6 每片 3 模型轮换，并在合成台账标明实际参审队列与覆盖范围）。
6. **反哺 Batch 9（议程 #22）**：当前每个 `review_only` 审计 Run 都是一次性 Worker 会话、无法复用 prompt cache；本次审计顺带记录成本与缓存痛点，作为 Batch 9「常驻按 vendor 复用的只读 manager 会话（`hub_provider_threads` `--resume`）」的实测依据。

---

## 3. 必读基线文档索引

按切片范围按需查阅（所有切片均必读 **S0 事实包**）：
- **S0 事实包**：`docs/superpowers/audits/batch8-9/fact-pack.md`（Slice 1 派发前由协调者一次性脚本生成并提交）
- **产品与设计规范**：`PRODUCT.md`、`README.md`、`README.en.md`、`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`、`docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md`、`PLAN-ISSUES.md`、`DESIGN.md`、`docs/CLI-QUICK-START.md`
- **协作规则与复盘**：`AGENTS.md`、`REVIEWER.md`、`NEXT.md`、`scripts/lead/README.md`、`docs/LESSONS.md`、`HANDOFF.md`（8.2–8.4c）、`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`、`.github/workflows/`
- **历史竞品与安全调研（5 份一手材料）**：
  - `docs/superpowers/research/2026-11-24-prior-art-and-direction.md`
  - `docs/superpowers/research/2026-11-24-t3-probe-results.md`
  - `docs/superpowers/research/2026-11-25-orca-comparison.md`
  - `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`
  - `docs/superpowers/research/2026-12-02-agent-credential-and-isolation-comparison.md`
- **历史审查归档（仅按需定向 grep，禁止通读）**：`docs/superpowers/reviews/**`

---

## 4. 核心审计维度（9 大维度，去重且可证伪）

### D1：设计与实现的一致性（切片局部偏差）
- 基于 S0 事实包的 spec decision 索引（机械列出 `doc:line`，文件映射仅作未验证提示），各切片**仅汇报本切片相关的偏差**：原设计（`doc:line`）→ 现实现（`file:line`）→ 修改原因 → 判断（`更好 / 更差 / 需回正 / 反向更新文档`）。
- 重点核查真实文档冲突（如待核实项 `PRODUCT.md:23` vs `README.md:204` 关于手工 `accept` 的表述）。

### D2：正确性、极简度、过度防御与产品级死代码
- **逻辑正确性**：隐蔽缺陷、竞态条件、边界错误。
- **过度防御探针**（缺少测试或外部触发仅作为**深查线索**，建议删除前必须给出**可达性与故障路径证据**，含 I/O、恢复与跨平台分支）：
  1. 不可达错误分支、仅在测试中构造的生产错误变体、单实现 trait / 仅注入 fake 的抽象；
  2. 永远取默认值的配置开关（env / settings / CLI flag / Ticket 字段）；
  3. 多层重试/超时叠加路径、无真实触发证据的 fallback；
  4. 为已修复的厂商 CLI 怪癖保留的兼容代码（agy `--sandbox`、dsh overlay、codex service tier）。
- **产品级死代码与反锚定要求**：盘点长期暂停/未在真实 Run 用过的功能（如 Mesh、Council、Evolution、Triage、Curation、Pet Stage、仅服务退役 merge reviewer 的代码、桌面与 CLI 重复实现），每项给**可达性 + 爆炸半径 + 可删 LOC**；**同时要求每个代码切片额外报出 ≥ 1–2 个该 6 项清单之外的简化/可删候选**（或明确证明不存在），防止锚定偏差。
- **模块复杂度预算表**：每个代码切片在 `## Frequency claims` 输出简表（`模块 | LOC | pub fn | Error variants | Switches | Tests | Real-device verified`）。

### D3：自治流水线、“无人值守”口径与额度弹性
- **三层同审**：Rust 门禁代码 + `scripts/lead/README.md` / `AGENTS.md` playbook + `HANDOFF.md` 实际人工介入记录。
- **既有议程全覆盖（均标待核实）**：A1–A6、B7–B10a、C11、D15（`cap=9` vs `MAX_TICKET_RUNS=20`）、D16、E17–E19（退役 merge reviewer 前置条件、UI 1440/375 验收、stable pipeline 判据）。
- **“作者消失 7 天”推演**：哪些 job 会卡死、什么资源会堆积、哪些必须人工点一下；以「每 job 人工介入次数」作为基线。
- **供应商额度 / 429 / 中断弹性**：lead 本身是有额度的 CLI（单点），审计检测、Run 落态、接手机制与花费可见性。

### D4：安全边界（5 类鉴权面）、提示注入与安装/生命周期卫生
1. **五类鉴权面全量矩阵**（逐条核查）：
   - HTTP 路由（`local token` vs `paired-device token`，含 loopback 与 Tailscale remote）；
   - Agent MCP `ToolScope`（`bins/polyclaved/src/hub_api/tools.rs`）；
   - Lead MCP / CLI（`bins/polyclaved/src/lead_http.rs`、`lead_mcp.rs`、`lead_mcp_tools.rs`）；
   - Tauri IPC、CSP 与 Keyring（`apps/polyclave-app/src-tauri/tauri.conf.json`、`build.rs`、`src/{keyring,shell}.rs`、`ui-shell/index.html`）；
   - Mesh 入站（`/mesh` 位于 `/api` 鉴权中间件之外 `routes.rs:62-67`、`hub_api/http.rs` `mesh_*`、`hub_api.rs:1554`、`crates/polyclave-mesh/src/`、`mesh-root.key`）。
2. **提示词与提示注入抵抗力**：按实际代码归属分片审计——Reviewer 提示与不可信 diff 注入（Slice 2：`pr_gate.rs:38,93`）、Hub 系统提示与运行时（Slice 4：`hub_api.rs:74,813,1192`）、Worker 指令（Slice 5a：`runner.rs:1135`）、文档级不可信边界策略（Slice 1）。
3. **安装 / 升级 / 卸载与 Secret 卫生**：审计 `polyclaved setup` 改写 `.claude.json` / `.codex/config.toml`、重复执行是否累积 `issue_local_cli_device_token`（`stage3.rs:176`）、吊销是否即时生效、卸载是否清理 `LaunchAgent`/令牌/状态目录，以及日志/SSE/MCP/env 清洗防泄漏。

### D5：状态机、灾难恢复、并发正确性与资源生命周期
1. **R1 / R3 与 PR Gate 状态机**：绕过 R1 标 `done` 的路径；待核实 `pr_gates` 缺 cancel/reject 阻塞 `delete_project`、Per-Run 与 Job-branch gate 并存、`branch_cleanup` merge-commit 与重复 mirror preflight、`detect_sandbox_denial`（`pr_gate.rs:1271`）。
2. **状态目录全量灾备**：按**持久状态 / 运行时产物 / 凭据**分类盘点（含 `polyclave.sqlite`、`mirrors/`、`worktrees/`、`isolated-homes/`、`hub-homes/`、`mesh-root.key`），审计备份/恢复、schema 迁移失败回滚、不可逆 `delete_project` 表与外键覆盖、搬迁新机器、磁盘写满与崩溃恢复。
3. **并发正确性与长周期资源治理**：`max_concurrent_runs`（默认 3、范围 1..=16，审计期配为 5）下的同仓竞争（镜像锁、SQLite WAL 写冲突、同 Ticket 并行 Run）；无节点时 Mesh 30s 心跳（`hub_api.rs:1554`）、磁盘增长、孤儿进程、`POLYCLAVE_TURN_SCOPE` 与 `released_worker_cancels...` 沙箱 0% CPU 挂死。

### D6：跨平台（macOS / Windows）、测试稳定性与可观测性
- **Windows 同类隐患全库扫描**：`std::fs::canonicalize` `\\?\` 前缀、对已打开文件调 `write_private_file` 触发 `os error 32`（含 `cli_daemon_lifecycle.rs:151` / `daemon.rs:114`）。
- **macOS 平台单点**：`sandbox-exec` 弃用风险与降级边界。
- **Flaky 测试与沙箱能力缺口**：核查待核实项 `crates/polyclave-core/tests/worker.rs:838`（Windows 10060）、`scm_events_route_to_the_owning_hub_and_wake_it`、`hub-hygiene.mjs:121`，以及 UI 沙箱缺少 `node_modules`。
- **可观测性与自诊断**：Run/Daemon 卡住时的用户可见状态与排障日志。

### D7：Batch 9 耦合债务与拆分解耦缝
- 聚焦回答：**哪些热点文件/依赖关系直接挡住 Batch 9**（多 vendor manager、model floors、compaction、notebook、Hub fallback、议程 #22 常驻只读 manager 会话复用），给出**精确的模块边界（缝）、要迁移的符号、以及需同步迁移的测试**（含 `polyclave-store` → `polyclave-os` 依赖）。

### D8：外部标杆与替代方案（仅在 Slice 7 执行，离线/联网解耦）
- **8a 离线增量对比（必做）**：基于 5 份历史竞品/安全调研 + S0 依赖清单（`cargo tree --depth 1`、`Cargo.toml`/`ui/package.json`）与定向 grep，**只写增量**回答三问：
  1. **依赖替代**：手写子系统能否用活跃 crate 替换（硬门槛：可净删 **≥ 300 行**；无冻结联网证据时 crate 活跃度标待联网核实）；
  2. **厂商 CLI 能力重复**：是否重复实现 Claude / Codex / AGY / DSH CLI 自身已有的隔离、worktree、review、resume 能力；
  3. **机制级对比**：「某项目机制 X vs Polyclave Z → 结论：`替换` / `借鉴一处` / `明确不引入（写理由）` + 可删 Polyclave 哪些行」，禁空泛形容词。
- **8b 联网边界（诚实声明 + 可选快照）**：`claude`/`agy`/`dsh` 的 Seatbelt 硬编码 `allow_network: true`（`claude.rs:429,602-617`），宿主无 per-Run 断网开关（仅 `codex` shell 关网），因此非 Codex 模型的离线盲审由**提示词禁止自由联网 + `Network Access Observed` 自报**约束。如需最新外部生态核实，先由单次任务产出带日期的冻结快照 `docs/superpowers/audits/batch8-9/external-landscape.md`（≤ 20 条清单），再统一喂给 Slice 7。

### D9：AI / Agent 第一人称产品共创（仅在 Slice 7 执行，证据化）
- **分角色摩擦日志（Worker / Reviewer / Hub）**：引用具体 `Run id`、`HANDOFF.md` 行或 `file:line`，说明导致白跑/返工/误判的机制，以及**什么状态必须在 compaction/恢复后存活**。
- **Top ≤ 5 愿望清单（按 ROI 排序）**：`ROI ≈ 发生频率 × 省下 Run 数 ÷ 实现复杂度`，每条新增建议**必须同时点名 1–2 项可简化或删除的现有机制**。
- **反向清单（Anti-Wishlist）**：明确列出**哪些决策绝不应该自动化**（方向变更、不可逆删除、失控的额度消耗等）。

---

## 5. 分步切片执行计划（Step 0 + 8 个均衡切片）

### Step 0：S0 事实包（协调者脚本生成、零主观判断）
在派发 Slice 1 前由协调者脚本生成并提交 `docs/superpowers/audits/batch8-9/fact-pack.md`，包含：
1. `Code Baseline SHA`（`b33f4cd`）与可复现逐 crate / 逐文件 LOC 表（明确区分生产代码、独立测试、内联 `#[cfg(test)]`）；
2. **Tracked-file manifest**（每个仓库跟踪文件的归属切片、阅读模式 `full / grep-only / excluded`）与 `cargo tree --depth 1` / `Cargo.toml` / `ui/package.json` 依赖清单；
3. HTTP 路由 + 鉴权中间件清单、Agent MCP 与 Lead MCP 工具清单、SQLite 表与外键清单、公开 env / settings / CLI 开关清单；
4. `PLAN-ISSUES.md` **仅 `open` 条目**索引、机械提取的 spec decision `doc:line` 列表（对应文件映射显式标注 `unverified hint`）；
5. `b33f4cd` CI 现状、已知 flaky 测试精确路径、`HANDOFF.md` 8.2–8.4c 人工介入统计。

### Step 1：8 个均衡切片（单切片生产代码 ≤ 13k 行，全仓无死角覆盖）
**统一测试阅读规则**：内联 `#[cfg(test)] mod` 块与全部独立测试目录/文件（`crates/*/tests/`、`crates/polyclave-hub/src/pr_gate/tests.rs`、`bins/polyclaved/src/hub_api/{tests,job_branch_tests,project_delete_tests,reviewer_sender_tests}.rs`、`bins/polyclaved/src/lead_mcp_tests.rs`、`bins/polyclaved/tests/`、`apps/polyclave-app/ui/tests/*.mjs`、`handcheck/`）一律**按需定向 grep**，禁止整文件通读。

| 切片 ID（ASCII） | 审查主题 | 重点阅读范围 | 覆盖维度 |
|---|---|---|---|
| `slice-1-docs-autonomy` | **自治流水线、文档对齐与 Open Issues** | `fact-pack.md`、`PRODUCT.md`、`README.md`、`README.en.md`、v5 spec、Batch 9 plan、`PLAN-ISSUES.md`（**仅读 open 条目 + S0 索引**）、`AGENTS.md`、`REVIEWER.md`、`NEXT.md`、`scripts/lead/README.md`、`docs/LESSONS.md`、`HANDOFF.md`（**仅读 8.2–8.4c**）、`2026-12-08-pre-batch9-audit-agenda.md`、`docs/CLI-QUICK-START.md` | D1、D3、D4（文档级提示边界） |
| `slice-2-hub-gate-scm` | **PR Gate、SCM、分支清理与 Reviewer 注入** | `crates/polyclave-hub/src/{pr_gate.rs,scm.rs,scm_observer.rs,branch_cleanup.rs}`（`pr_gate/tests.rs` 定向 grep） | D1、D2、D3、D4（Reviewer 注入 `pr_gate.rs:38,93`）、D5（含 `detect_sandbox_denial`）、D7 |
| `slice-3-hub-providers` | **Hub CLI Provider、Council 与暂停功能清理** | `crates/polyclave-hub/src/` 其余模块（`cli_provider.rs`、`council.rs`、evolution/triage/curation 等） | D1、D2、D3（额度/提示词）、D7 |
| `slice-4-daemon-auth-mesh` | **Daemon 路由鉴权、Mesh、Hub 运行时、MCP、CLI 与 CI** | `bins/polyclaved/src/`（`main.rs`、`auth.rs`、`routes.rs`、`hub_api.rs`、`hub_api/http.rs`、`hub_api/tools.rs`、`hub_api/project_cleanup.rs`、`lead_http.rs`、`lead_mcp.rs`、`lead_mcp_tools.rs`、`daemon.rs`、`setup.rs`、`service.rs`）、`crates/polyclave-mesh/src/`、`scripts/`、`packaging/homebrew/`、`.github/workflows/`（独立测试定向 grep） | D2、D4（HTTP/MCP/Lead/setup + Mesh `/mesh` + Hub 提示与运行时）、D5、D6、D7 |
| `slice-5a-core-store-proto` | **Core、Store 持久化、Proto 与灾备** | `crates/polyclave-core/src/`、`crates/polyclave-store/src/`（含 `stage2.rs`/`stage3.rs`）、`crates/polyclave-proto/src/`（`crates/{polyclave-core,polyclave-store}/tests/` 定向 grep） | D2、D4（Worker 指令）、D5（R1/R3/mirror/SQLite/灾备/并发）、D7（`store→os`） |
| `slice-5b-os-adapters` | **OS 跨平台监管、Adapters 沙箱与凭据隔离** | `crates/polyclave-os/src/`、`crates/polyclave-adapters/src/`、`tests/fixtures/fake_agent.rs`（`crates/{polyclave-os,polyclave-adapters}/tests/` 定向 grep） | D2、D4（Seatbelt/沙箱/env/MCP）、D5（监管/孤儿）、D6（Windows/macOS/flaky） |
| `slice-6-ui-tauri` | **桌面/移动端 UI 与 Tauri 安全边界** | `apps/polyclave-app/ui/src/`、`apps/polyclave-app/ui/index.html`、`apps/polyclave-app/ui-shell/index.html`、`apps/polyclave-app/src-tauri/`（含 `tauri.conf.json`、`build.rs`、`Cargo.toml`、`src/{keyring,shell}.rs`）、`DESIGN.md`（`ui/tests/*.mjs` 与 `handcheck/` 定向 grep） | D1、D2、D3（UI 1440/375 验收）、D4（Tauri IPC/CSP/Keyring）、D6 |
| `slice-7-benchmarks-ai` | **外部标杆（8a/8b）与 AI 第一人称产品共创** | 5 份历史竞品/安全调研、可选冻结快照 `external-landscape.md`、`fact-pack.md`（含逐文件 LOC 与 `cargo tree`）、`Cargo.toml`/`Cargo.lock`/`ui/package.json`（允许定向 grep 代码）、`HANDOFF.md`（8.2–8.4c） | D8（8a/8b）、D9（AI Wishlist + Anti-Wishlist） |

---

## 6. 统一输出模板（宿主 `valid_review` 兼容，软上限 ≤ 24 KiB）

> **格式铁律**：直接输出纯 Markdown，**禁止把整篇报告包在代码块围栏内**；末行必须是纯 ASCII 冒号的 `VERDICT: APPROVE` / `VERDICT: APPROVE WITH NITS` / `VERDICT: REQUEST CHANGES`（无尾随文字、且正文其他行不得以 `VERDICT:` 开头）。

# Batch 8→9 Audit — <slice-id>

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `<S0-sha>` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty)
- **Vendor / Observed Model / Effort**: `<vendor> / <model> / <effort or n/a>`
- **Network Access Observed**: `no` / `yes (unused)`

## Executive Summary
- （3–5 条最核心结论；若本切片确实无缺陷，显式写 `No findings in inspected scope`）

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
- **Coverage Declaration**: Full read `...` | Grep-only `...` | Not touched `...`
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: （本切片核查的调用入口、鉴权面或模块缝）

## Safety constraints
- **Non-Cuttable Invariants Audit**: （确认本切片是否违背 1.3 的 6 条安全不变量，以及对应鉴权面/提示注入/灾备核查结果）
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

（`slice-7-benchmarks-ai` 额外包含 `## External Benchmarks (8a/8b)` 与 `## AI First-Person Wishlist & Anti-Wishlist`）

## Not Checked
- 明确列出本切片未检查的文件、因沙箱受限无法验证的假设、以及需真机/Windows 复核的项。

VERDICT: <APPROVE | APPROVE WITH NITS | REQUEST CHANGES>

> `VERDICT` 判定规则：发现任一 `P0` 或 `P1` 填 `VERDICT: REQUEST CHANGES`；仅 `P2` / `Cut` 填 `VERDICT: APPROVE WITH NITS`；无缺陷填 `VERDICT: APPROVE`。

---

## 7. 严重度定义、合成协议与审计验收标准

### 7.1 统一严重度与证据等级
- **P0**：数据丢失/损坏、绕过 R1/R3/Attempt 隔离的错误 `done`、令牌/密钥泄漏或鉴权绕过、沙箱逃逸或提示注入提权。
- **P1**：真实功能缺陷、跨平台失败、死锁/挂死、或有绕法的自治流水线断点。
- **P2**：可维护性、Batch 9 耦合债务、可观测性或交互摩擦。
- **Cut**：不触碰 1.3 安全不变量的死代码、暂停功能、过度防御分支、零使用开关或重复机制。

### 7.2 跨模型合成与核实规则
1. **按 `(mechanism, anchor)` 去重**（保证同一符号内两个不同缺陷不被误并）；严格区分 `read-no-findings`、`not-read` 与 `sandbox-limited`。
2. **禁止少数服从多数，且将“共识度”与“已核实”解耦**：
   - 多模型一致记录为 `agreed-N/M`，单模型报出的 `P0` / `P1` 保留并标 `single-source`；
   - 仅当经一手代码/可复现测试核实后，才标为 `confirmed`（包括单模型 P0/P1）；需真机/Windows 验证的保持 `pending-host-verification` 并挂归属与验收命令。
3. **锚点校准**：所有 `P0` / `P1` 与 `Cut` 项入台账前由协调者对照一手代码复核；单独统计 MiniMax M4 的 `file:line` 锚点准确率，作为后续接入评估依据。

### 7.3 审计最终交付物（4 份台账，零业务代码改动）
全部切片完成并经作者 triage 后，产出 4 份汇总文档（不改任何生产/测试代码；经作者拍板后再决定哪些写入 `PLAN-ISSUES.md`）：
1. **确认缺陷台账**（`P0` / `P1` / `P2`，带核实后的 `file:line` 与宿主验证命令清单）；
2. **精简与可删清单**（含可达性、爆炸半径、预估可删 LOC）；
3. **Batch 9 阻塞项与解耦缝地图**（含热点文件拆分缝与议程 #22 常驻只读 manager 会话设计输入）；
4. **未审与待真机验证清单**（明确标出仍需 Windows/macOS 真机或真实 vendor 端到端验证的项）。
