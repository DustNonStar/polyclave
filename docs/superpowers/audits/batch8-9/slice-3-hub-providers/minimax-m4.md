# Batch 8→9 Audit — slice-3-hub-providers

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` 为空；docs-only 差异，按方案 §1.4 不作为缺陷)
- **Vendor / Observed Model / Effort**: `minimax / MiniMax-M4 / n/a`（会话自报模型；手动派发，宿主未传 `reasoning_effort`；模型档位无法自证，按方案 §2.1 记为 `unknown (host preflight)`）
- **Network Access Observed**: `no`（全程只读本地仓库，未发起任何联网请求）

## Executive Summary

1. **两条 P1。** 其一是**三个 provider 里没有任何一处额度 / 429 检测**：`api_provider.rs` 把 429 当成普通 `Error::Http { status: 429 }`（`api_provider.rs:804-826` 的测试就是断言这一点），`cli_provider.rs` 对额度耗尽**零处理**——厂商 CLI 撞额度后以非零码退出，被 `CliOutputCollector::finish`（`cli_provider.rs:1269-1285`）统一压成 `Error::Transport`，与崩溃、OOM、进程被杀完全不可区分；`usage.rs` 算出的配额数字只进 `/api/usage` 展示（`http.rs:1163-1165`），没有任何决策消费。lead 本身是有额度的 CLI 单点，这条断点在「作者消失 7 天」推演里没有任何接手机制。其二是 `cli_provider.rs:682-688` 的 stderr 读取线程用 `take(64 * 1024)` 读满 64 KiB 后**线程结束、管道读端随之关闭**，任何一次 stderr 输出超过 64 KiB 的 Hub 轮次都会在子进程下一次写 stderr 时拿到 EPIPE / `ERROR_BROKEN_PIPE`。
2. **原判为 P1 的「`model="default"` 随机选模型」经核实不可达，已降级为 P2。** `HashSet<String>` + `iter().next()`（`api_provider.rs:54,143`）本身确实不确定，但**所有生产写入路径都校验模型**：`hub_switch_profile_with_models`（`polyclave-store/src/hub.rs:919`）与 `register_manager`（`:556`）都要求 `models_json` 包含该模型，而内置 `deepseek-api` 的 `models_json` 是 `["deepseek-flash","deepseek-v4-pro"]`（`:876`），不含 `"default"`；`project_hub`（`:99-113`）新建的 Hub 绑定的是 `builtin-hub`（`codex_cli`）。因此 `openai_compat` + `provider_model='default'` 只能靠直接写 SQL 产生。缺陷仍然存在（那段 `"default"` 分支是**被上游校验挡住的死分支**），但不是默认配置可达的功能缺陷。
3. **本切片未发现任何违反 §1.3 六条安全不变量的问题。** 沙箱 fail-closed、凭据隔离、`source='host'` 不可信边界、`0600` 私密文件、R1/R3 与 Attempt 隔离在本切片 14 个文件中均未被削弱；`under_mandate` / `prompt_text` / `validate_private_endpoint` / `resolve_publish_target` 的边界实现与设计一致。崩溃恢复路径（`Error::MissingThread` → `hub_replace_missing_turn` → 撤销旧轮次 MCP 令牌 → 重建）经核实正确。
4. **Council 是本切片最大的可删面，但它是「已接线 + 已被 spec 取代」而不是「死代码」。** spec 决定 29（`2026-11-26-polyclave-v5-rust-design.md:149`）原文为「方案文件与调研报告必须署名，不做匿名（2026-12-04 用户决定，**设计阶段取代 council 的匿名呈递**）」，其子项 `:152` 进一步收窄为「**盲审只保留在代码评审**」；决定 30（`:153`）定义的设计阶段流程全程不含 council。而 `council.rs`（563 生产行）在 HTTP 路由、Hub MCP 工具、UI 面板、SQLite 三张表上全部连通。删除属方向决定，需作者拍板。
5. **Batch 9 计划里的两条拆分解耦缝已经失效。** `2026-12-04-polyclave-v5-batch9.md:130,146` 与 spec `:148`、roadmap `:91`、`PLAN-ISSUES.md:1164` 仍写「移除 `cli_provider.rs` 的 600 s `CLI_TIMEOUT`」，但该常量**早已不存在**（已被 `TurnBudgets` + `Liveness` 取代）；`:95` 要求修改的 `crates/polyclave-hub/src/tools.rs` **也不存在**。按现计划派发会直接找不到符号。

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:682-688` | stderr 读取线程读满 64 KiB 后结束、管道读端关闭，stderr 超 64 KiB 的 Hub 轮次拿到 EPIPE / `ERROR_BROKEN_PIPE` |
| F2 | P1 | static-inference | novel | `api_provider.rs` / `cli_provider.rs` / `usage.rs` 全域 | 三个 provider 零额度 / 429 检测：CLI 撞额度被压成 `Error::Transport`，`/api/usage` 无人消费，Batch 9 的 Hub fallback 无缝可接 |
| F3 | P2 | static-inference | novel | `crates/polyclave-hub/src/api_provider.rs:54,143` | `HashSet` + `iter().next()` 的 `"default"` 分支不确定，但所有生产写入路径都校验模型，故不可达；该分支实为死分支 |
| F4 | P2 | static-inference | novel | `crates/polyclave-hub/src/api_provider.rs:239-246,337` | 流中错误帧的 `detail` 未做密钥脱敏，与同文件 HTTP 状态码路径（`:266,269`）不对称；当前无观测到的外泄汇 |
| F5 | P2 | static-inference | novel | `crates/polyclave-hub/src/triage.rs:41-55,114-126` + `scm_observer.rs:140` | `InferredAdmission::Eligible` 生产不可达；`admission_policies.mode='auto'` 与 `human_actors` 零效果；`Triage::inferred` 无生产调用者 |
| F6 | P2 | static-inference | novel | `crates/polyclave-hub/src/notify.rs:234-242` | 通知投递失败被吞掉且游标照常前进，唤醒永久丢失、2 s 轮询器永不重试 |
| F7 | P2 | static-inference | novel | `crates/polyclave-hub/src/repo_tools.rs:155,186` | `search_repo` 只搜 `list_repo_files` 排序截断后的前 500 个路径，且不返回任何截断标志 |
| F8 | P2 | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:292-309` | 续接（resume）轮次跳过 `assemble()`，四家厂商的系统提示、记忆摘要、evolution 指引永不刷新 |
| F9 | P2 | static-inference | novel | `crates/polyclave-hub/src/usage.rs:172-181,188-219` | 一次探测超时会缓存空配额 60 s；缓存互斥锁跨 6 s 探测持有；`probe_cli` 每 60 s 拉起 3 个厂商 CLI |
| F10 | P2 | static-inference | novel | `bins/polyclaved/src/hub_api.rs:3789-3857` | API Hub 轮次工具循环硬上限 8 轮后裸报 `Error::Limit`；所有工具拒绝被压成同一句 `tool request refused`，丢失项目自定的「精确原因」 |
| F11 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:95,130,146` | Batch 9 计划引用的 `CLI_TIMEOUT` 与 `crates/polyclave-hub/src/tools.rs` 均已不存在，拆分解耦缝失效 |
| F12 | P2 | static-inference | novel | `docs/superpowers/audits/batch8-9/fact-pack.md:43,§5` | 事实包把 `cli_provider.rs` 生产行数记为 931（实 1,411），且 §5 的 13 张表清单只覆盖 `schema.sql`，漏掉 `stage2.rs` / `stage4.rs` 的 4 张表 |
| F13 | Cut | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:47-65,166-186` | `cli_hub_args` 与 `args_with_effort` 的 `Vendor::Agy` 分支仅被测试调用，源码注释已自认 |
| F14 | Cut | static-inference | novel | `crates/polyclave-hub/src/evolution.rs:28-89,317-328` | 蒸馏环 7 天调度 + ≥10 Run 门槛 + 硬编码 payload，产物无语义；建议删除或重新设计 |
| F15 | Cut | static-inference | novel | `crates/polyclave-hub/src/routing.rs:7-17` | `route_problem` 四个参数全部未用、恒返回 `RouteTarget::Hub`；生产调用者 `pr_gate.rs:3754` |
| F16 | Cut | static-inference | novel | `evolution.rs:20-22` / `notify.rs:22,167,188` / `api_provider.rs:89` / `local_git.rs:41` | 反锚定：暂停功能清单之外的 4 个简化/可删候选 |
| F17 | Cut | static-inference | novel | `crates/polyclave-hub/src/council.rs:1-563` | Council 全链路已接线但被 spec 决定 29/30 取代；约 1,160 行 Rust + 150 行 TS（估算）爆炸半径，需作者方向决定 |
| F18 | P2 | static-inference | novel | `crates/polyclave-hub/src/triage.rs:211-218` | `under_mandate` 把 Ticket 授权范围与任务正文拼成一个扁平字符串，只有行内标签、没有结构化分隔符 |

## Prioritized Action List

- **Must fix before Batch 9 (P0/P1)**: F2（先建额度 / 429 分类：给 `api_provider` 的 `Error::Http` 加一个 `quota: bool` 或独立变体，给 `cli_provider` 的 `finish()` 加 stderr / 退出码的额度特征识别，让 `usage.rs` 的配额数字有一个消费者；这是 Batch 9 Task 2「Hub model fallback on quota error」的前置，没有它 Task 2 无从下手）、F1（把 stderr 读取线程改成持续排空 + 只保留尾部 64 KiB，或重定向到 `self.tmp` 下的临时文件；约 10 行）。两者都在 Batch 9 必然触碰的 `cli_provider.rs` / `provider.rs` 上。
- **Fold into Batch 9 design**: F8（compaction 改造 `hub_delta` / `assemble` 时一并决定续接轮次的系统提示刷新策略）、F10（`api_turn` 的 8 轮上限与工具错误保真度应与 Batch 9 Task 2 的 compaction 预算统一）、F11（先修 Batch 9 计划里的失效符号，再派发 Task 2/3）、F14（若保留 evolution，须在 Batch 9 的 notebook / memory 设计里给它一个真实出口；否则删除）。
- **Cut / Simplify**: F13（`cli_hub_args` + Agy 分支，约 55 行含测试）、F15（`routing.rs` 约 18 行）、F16（四处小项合计约 37 行）、F5 的 `Triage::inferred`（约 13 行）、F3 的 `"default"` 死分支（约 5 行）。F17（Council）**需作者拍板后再动**。
- **Defer**: F4（当前无外泄汇，随 Batch 9 任何新增 `detail` 出口时一并修）、F6（通知重试）、F7（`search_repo` 截断信号）、F9（usage 探测语义与缓存策略）、F12（事实包勘误，随合成台账一并更正）、F18（`under_mandate` 的结构化分隔符；建议在 Batch 9 动 `RunRequest` 形状时一并做）。

## Callers

- **Coverage Declaration**:
  - **Full read（生产代码，逐行）**: `crates/polyclave-hub/src/api_provider.rs` 1–447、`cli_provider.rs` 1–1425（含 932–945 的 test-only `StubLivenessProbe`，已标注）、`council.rs` 1–563、`curation.rs` 1–44、`evolution.rs` 1–417、`lib.rs` 1–78、`local_git.rs` 1–268、`notify.rs` 1–244、`provider.rs` 1–220、`publish_origin.rs` 1–165、`repo_tools.rs` 1–390、`routing.rs` 1–18、`triage.rs` 1–219、`usage.rs` 1–282。合计 4,766 生产行，覆盖本切片 14 个文件的全部非测试代码。
  - **Grep-only**: 上述 14 个文件的全部内联 `#[cfg(test)] mod` 块（仅在 F6/F12/F16 需要断言时定点读取了 `notify.rs:330-362` 与 `api_provider.rs:800-827` 两段）。
  - **Targeted cross-file lookups（仅用于可达性/结论核实，未通读）**: `bins/polyclaved/src/hub_api.rs`（723-779、1194、1405-1427、1476-1524、1583-1613、1633-1745、3690-3766、3789-3858、4105-4110）、`bins/polyclaved/src/hub_api/tools.rs`（1-160、395-500、643-660、728-740、822-830）、`bins/polyclaved/src/hub_api/http.rs`（1018-1107、1163-1166、1185-1207、1233-1350、1860-2000）、`crates/polyclave-hub/src/scm_observer.rs`（100-190）、`crates/polyclave-hub/src/pr_gate.rs`（226-236、3170、3754、4749）、`crates/polyclave-store/src/hub.rs`（99-113、272-300、323-370、547-566、860-927、1005-1084）、`crates/polyclave-store/src/stage2.rs`（334-370、736-850）、`crates/polyclave-store/src/stage4.rs`（13-30）、`crates/polyclave-store/src/writer.rs`（213-236）、`crates/polyclave-store/src/role_presets.rs`（100-190）、`crates/polyclave-os/src/lib.rs`（195-360）、`crates/polyclave-os/src/unix.rs`（28-40、421-445）、`crates/polyclave-os/src/windows.rs`（240-283、840-857）、`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`（140-209）。
  - **Not touched**: `crates/polyclave-hub/src/{pr_gate.rs, scm.rs, scm_observer.rs, branch_cleanup.rs}` 的其余部分（Slice 2 范围）；全部 `crates/*/tests/`；`apps/polyclave-app/**`（仅对 `ui/src` 做过一次 `files_with_matches` 定位 council/evolution/notification 的 UI 覆盖，未读实现）。
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - **Hub MCP 工具面**（`hub_api/tools.rs:55` 的 `tool_list(caller.role == "hub")` 白名单）：`start_council`（`:88-142`）仅 hub 可见，manager 不可见；`memory_commit` / `memory_supersede` / `memory_archive`（`:643-660`）经 `MemoryCurator::for_host(..., Curator::Hub)` 进入 `curation.rs`；`list_branches` / `branch_commits` / `read_branch_file` / `branch_ci_runs`（`:62-87`）经 `local_git::read` / `read_mirror`；`list_repo_files` / `read_repo_file` / `search_repo` / `get_run_diff` / `get_run` 经 `RepoScope`。
  - **HTTP 路由面**：`/councils` + `/councils/{id}/resolve`（`http.rs:172,174`）、`/evolution/distill` + `/evolution/suggestions/{id}/apply`（`http.rs:217,218`）、`/community/draft|opt-in|submit`（`http.rs:228-230`）、`/skills/{id}/rollback`（`http.rs:227`）、`/notifications/test`（`http.rs:212`）、`/usage`（`http.rs:168`）、`/sessions/{id}/profile`（`http.rs:158`）、`/sessions/{id}/repo-file`（`http.rs:167`）。
  - **后台调度面**：`start_notification_dispatcher`（`hub_api.rs:1476-1524`，2 s 轮询）、`start_evolution_scheduler`（`hub_api.rs:1583-1613`，7 天轮询），两者在 `bins/polyclaved/src/main.rs:159,161` 无条件启动。
  - **模块缝（Batch 9 相关）**：`provider::assemble`（3 个调用点：`cli_provider.rs:293`、`hub_api.rs:3746`、`api_provider.rs` 测试）、`provider::prompt_text` / `is_host_observation` / `HOST_OBSERVATION_PREFIX`、`cli_provider::{TurnBudgets, Liveness, LivenessProbe, OsLivenessProbe, collect_cli_lines, CliOutputCollector, format_prompt, args_with_effort}`、`store::hub_delta` / `hub_replace_missing_turn` / `hub_switch_profile_with_models` / `register_manager` / `last_hub_mcp_activity`。

## Safety constraints

- **Non-Cuttable Invariants Audit**:
  1. **R1 / R3 与 Attempt 隔离**：本切片不产出 `done` 判定，不触碰 authoritative mirror 与 per-Run base refs。`repo_tools::get_run`（`:213-308`）只读 `runs.evidence_for_run` 与 `run_report_details`，并强制 `run.hub_session_id == caller_session`（`:237`）与 `run_repo == self.0`（`:232`），未发现绕过路径。**崩溃恢复路径经核实正确**：`cli_provider.rs:344-354` 在 `Error::MissingThread` 且 `native_thread.is_some()` 时调 `hub_replace_missing_turn`（`hub.rs:361-370`），后者把旧轮次置为 `status='failed', end_reason='exit', writer_check='excluded', mcp_revoked=1` 并重新签发令牌，再以 `rebuild=true` 重放全量历史——旧令牌被撤销、新轮次拿新令牌，符合 Attempt 隔离。**未违背。**
  2. **Git 安全红线**：`local_git::git()`（`:10-54`）清除全部 `GIT_*` 环境变量并设 `GIT_TERMINAL_PROMPT=0` / `GIT_NO_LAZY_FETCH=1` / `GIT_CONFIG_NOSYSTEM=1` / `GIT_CONFIG_GLOBAL=""` / `GIT_NO_REPLACE_OBJECTS=1`，只做 `for-each-ref` / `show` / `log` / `diff --stat --numstat` 四类只读操作，无 push、无 ref 写入。`publish_origin::resolve_publish_target`（`:75-98`）拒绝多 URL、单独 `pushurl`、非 GitHub、slug 不匹配四种情形。**未违背。**
  3. **沙箱 fail-closed 与凭据隔离**：`cli_provider::prepare_launch`（`:475-629`）强校验 `mcp_url` 必须是 `http://127.0.0.1:<port>/mcp`（`:484-495`），`scratch` 与 `repo` 互不包含（`:500-502`）；Claude 的 MCP 配置与 dsh 的 patch YAML 都经 `polyclave_os::write_private_file` 落盘（`:513,527`），并由 `Cleanup`（`:1414-1424`）与 `terminal()`（`:641-645`）双路清理；dsh 的令牌**故意不进环境变量**（`:565-571` 注释说明），Agy 会先删除隔离 home 里残留的 `mcp_config.json`（`:520`）。`api_provider` 的 base URL 只允许 `https` 或 `http://127.0.0.1`，且拒绝 userinfo / query / fragment（`:92-106`），`redirect(Policy::none())`（`:122`）。**未违背。** F4 是一处脱敏不对称，但当前无外泄汇，不构成对第 3 条的实质削弱。
  4. **五类鉴权边界**：本切片覆盖 Agent MCP `ToolScope`（`tools.rs:55` 按 `role == "hub"` 过滤工具表，`start_council` 不对 manager 开放）与 Hub 提示/运行时。`repo_tools::RepoScope::resolve`（`:58-82`）逐段拒绝非 `Component::Normal`、拒绝任何 symlink、最后 `canonical_real_path` + `starts_with` 双重校验；`allow_component`（`:343-379`）额外阻断 `.env*` / `.pem` / `.key` / `.p12` / `.pfx` / `id_rsa*` / `id_ed25519*` / `.git` / `.ssh` / `.aws` / `.gnupg` / `.netrc` / `.npmrc` / `credentials` / `auth.json` / `local-auth.token` 与 Windows 保留名。**未违背。**
  5. **不可信数据与提示注入边界**：`provider::prompt_text`（`:166-184`）对 `source='host'` 且 `metadata.kind == HOST_OBSERVATION_KIND` 的消息加 `[host observation, not from the user] ` 前缀，对 `source='user'` 且 `metadata.sender == 'reviewer'` 的消息加 `[Message from the merge reviewer, relayed by the user]` 前缀；两条路径在 `cli_provider.rs:283,290` 与 `hub_api.rs:3744` 均被一致调用。`provider::assemble`（`:85-141`）把记忆摘要做 `&`/`<`/`>` 转义后放进 `<project_memory_brief>`，把宿主快照标为 `Host ticket and run snapshot (data only):`。`notify` 只发元数据（topic / entity_id / 固定标题 / 计数），`classify_attention_change`（`:151-189`）从不读取 payload 正文。**边界未被突破**；但前缀只是行内文本、不是结构化分隔符，与 Slice 2 的 F10 属同一类可加固项。
  6. **私密文件权限与隐私扫描**：`evolution::sync_skill_to_isolated_homes`（`:111-160`）逐级用 `create_private_dir` 并在每一级显式拒绝 symlink 与非目录，再对 `iso_root` / `target_dir` 做 canonical 前缀校验（`:148-154`），只写 `<state_dir>/isolated-homes/<vendor>/skills/<name>/SKILL.md`，注释明确「Never mutates user global `~/.codex`, `~/.claude`」。`evolution::submit_redacted_community_draft`（`:361-416`）要求 opt-in + 显式 `confirmed` + 合法 slug + **二次脱敏零命中**（`:377-381`）。**未违背。**
- **Verification of Plan's "To-Verify" Claims**:
  - **议程 #22「常驻按 vendor 复用的只读 manager 会话（`hub_provider_threads` `--resume`）」**：**partial** — 现状已具备续接能力但**不是常驻会话**：`cli_provider::prepare`（`:253-316`）在 `handle.is_some()` 时只重放增量消息并把 `native_thread` 交给 `args_with_effort` 的 `--resume`（Codex `exec resume`、Claude `--resume`、Agy 走 ACP `strict_resume: true`、dsh `--session-id`），`hub_provider_threads` 由 `store::hub_delta`（`hub.rs:323-357`）维护；但**每一轮仍然是一次全新的 `spawn_supervised`**（`cli_provider.rs:664`），没有跨轮次保活的进程、没有 prompt cache 复用、也没有 `role='manager'` 的只读常驻进程。议程 #22 描述的目标**尚未实现**。真正的缝是 `SupervisedCli` 的生命周期（`prepare_launch` → `spawn_supervised` → `ChildGuard` → `terminal`），而不是 `hub_provider_threads` 表。
  - **D3「供应商额度 / 429 / 中断弹性」**：**confirmed（缺口成立）** — 见 F2。三个 provider 无一处额度检测，`usage.rs` 的配额数字无消费者。
  - **「`CLI_TIMEOUT = 600s` 必须在 Batch 9 移除」**（`PLAN-ISSUES.md:1164`、spec `:148`、roadmap `:91`、Batch 9 计划 `:130,146`）：**refuted（作为现状描述）** — 全仓 `grep CLI_TIMEOUT` 在 Rust 源码中**零命中**，仅命中 5 处文档。该常量已被 `TurnBudgets`（`cli_provider.rs:748-793`，quiet 600 s / limit 900 s / interval 60 s）+ `Liveness`（`:951-1052`）取代。见 F11。
  - **「`crates/polyclave-hub/src/tools.rs`」**（Batch 9 计划 `:95` 的 Modify 目标）：**refuted** — `crates/polyclave-hub/src/` 下 18 个 `.rs` 文件中没有 `tools.rs`。见 F11。
  - **S0 事实包 `cli_provider.rs` 生产行数 931**：**refuted** — 实测生产区间为 1–1425，其中 932–945（`StubLivenessProbe` 及其 `LivenessProbe` impl）带 `#[cfg(test)]`，故生产 1,411 行、测试 1,521 行。见 F12。
  - **S0 事实包 §5「SQLite 表 13 张」**：**partial** — 该清单只覆盖 `crates/polyclave-store/src/schema.sql`，遗漏 `stage2.rs:340,355,366` 的 `councils` / `council_proposals` / `council_checkpoints` 与 `stage4.rs:16` 的 `evolution_suggestions`。见 F12。
  - **审计任务书点名的「`triage.rs` 对 `base_branch` 的不透明策略拒绝」**：**not-applicable** — `triage.rs` 全文不含 `base_branch` 符号（`Mandate` 的字段是 `goal` / `allowed_paths` / `forbidden_actions` / `acceptance_criteria`，`:16-21`）；`base_branch` 是 `runs` 表的列（`schema.sql`）与 `RunRequest` 的字段，不属于本切片。`triage.rs` 的不透明拒绝实际发生在 `dispatch`（`:170-208`，把 `polyclave_store::Error` 收敛成 `Error::Policy`）与 `remote_ticket`（`:133-169`），见 F5 的相关讨论。
  - **「`hub_api/*_tests.rs` 未点名」**（第二轮预审 P2）：**confirmed** — 本切片 4 个 `hub_api` 子模块测试文件在 Slice 3 的阅读范围内全部按方案 §5 的「统一测试阅读规则」处理，未通读。

## Frequency claims

- **Complexity Budget / Trigger & Intervention Evidence**:

| 模块 | LOC（生产） | pub fn | Error variants（引用到的不同 `Error::` 变体） | Switches（`match` + `matches!` + `if let`，全文件含测试） | Tests（`#[test]`/`#[tokio::test]`） | Real-device verified |
|---|---:|---:|---:|---:|---:|---|
| `cli_provider.rs` | 1,411 | 8 | 14 | 53 | 25 | 否（本审计只读；含 `real_liveness_wiring_*` 与 `os_liveness_probe_*` 两个用真实 OS 探针的测试，但未在本机复跑） |
| `council.rs` | 563 | 3 | 6 | 14 | 5 | 否 |
| `api_provider.rs` | 447 | 3 | 6 | 18 | 5 | 否 |
| `evolution.rs` | 417 | 8 | 4 | 14 | 6 | 否 |
| `repo_tools.rs` | 390 | 10 | 4 | 6 | 3 | 否 |
| `usage.rs` | 282 | 1 | 0（用 `Option` 而非 `Error`） | 11 | 8 | 否 |
| `local_git.rs` | 268 | 2 | 0（用 `String` 错误） | 2 | 2 | 否 |
| `notify.rs` | 244 | 5 | 4 | 10 | 5 | 否 |
| `provider.rs` | 220 | 5 | 1 | 2 | 3 | 否 |
| `triage.rs` | 219 | 7 | 7 | 4 | 4 | 否 |
| `publish_origin.rs` | 165 | 4 | 0（用 `OriginRejection`） | 6 | 2 | 否 |
| `lib.rs` | 78 | 0 | 17（定义 crate 级 `Error` 全 17 个变体） | 0 | 0 | n/a |
| `curation.rs` | 44 | 5 | 1 | 0 | 1 | 否 |
| `routing.rs` | 18 | 1 | 0 | 0 | 1 | 否 |
| **合计** | **4,766** | **62** | — | **140** | **70** | — |

  - **口径说明**：生产 LOC 按「首个 `#[cfg(test)] mod` 之前的连续区间」统计，但 `cli_provider.rs` 例外（其 `#[cfg(test)]` 出现在 932/936/1426/1742 四处，其中前两处是**行内单项**而非模块），故手工修正为 1,411。Switches 列是**全文件（含测试）**的 `match` / `matches!` / `if let` 出现次数，用作分支密度的粗略代理，不等于生产分支数。合计 4,766 与「14 文件 8,627 物理行 − 3,861 测试行」一致。
  - **返工/介入频率证据**：本切片不含流水线状态机，无法给出「每 job 人工介入次数」。可给出的相关触发频率是：`start_notification_dispatcher` 每 **2 s** 轮询一次 `change_log`（`hub_api.rs:1500`）；`start_evolution_scheduler` 每 **7 天**触发一次 `distill_if_due`（`hub_api.rs:60,1595`）；`UsageCollector` 每 **60 s** 重新探测 4 家配额（`usage.rs:147`），每次探测拉起 3 个厂商 CLI 子进程（`usage.rs:153-156`）。
  - **暂停功能的可达性证据（逐项）**：
    - **Council**：可达。HTTP `POST /councils` + `POST /councils/{id}/resolve`（`http.rs:172,174`）；Hub MCP 工具 `start_council`（`tools.rs:88`，`tool_list(role=="hub")` 白名单内）；UI 有完整面板（`ui/src/views/inspector.ts:300-381`、`ui/src/views/flows.ts:104-117`）；参与者来自 `role='manager'` 会话（`hub_api.rs:1644-1650`）；`ReviewMode::MilestoneCrossReview` 可由 `set_review_policy` 设定并把请求送进 `council.rs:422` 的交叉评审分支。**不是死代码。**
    - **Evolution**：可达但产物无语义。`/evolution/distill`、`/evolution/suggestions/{id}/apply`、`/community/*`、`/skills/{id}/rollback` 四组路由均注册（`http.rs:217-230`）；`distill_if_due` 由 7 天调度器调用（`hub_api.rs:1607`）；`format_applied_evolution_guidance` 拼进 Hub 系统提示（`hub_api.rs:4106`）；UI 有 Settings 面板（`ui/src/views/settings.ts:246-296`）。
    - **Triage**：部分可达。`Triage::explicit` / `dispatch` / `remote_ticket` 均为生产路径（`hub_api.rs:1304`、`tools.rs:291`）；`Triage::inferred` **无生产调用者**（仅 `triage.rs:371-385` 自测）；`inference_verdict` 的唯一生产调用点是 `scm_observer.rs:140`，且 `verified_human` 被硬编码为 `false`。
    - **Curation**：完全可达。`MemoryCurator::for_host(..., Curator::Hub)` 由 `tools.rs:645` 构造、`Curator::User` 由 `http.rs:898` 构造，四个方法全部有生产调用者。
    - **Routing**：可达但为桩。`route_problem` 由 `pr_gate.rs:3754`（生产）与 `pr_gate.rs:4749`（测试）调用，恒返回 `RouteTarget::Hub { session_id }`。

## Design Drift (D1)

按方案 §4 D1 的要求，本切片相关的 spec 决定逐条给出「原设计（`doc:line`）→ 现实现（`file:line`）→ 修改原因 → 判断」。

| # | 原设计 | 现实现 | 修改原因（若已知） | 判断 |
|---|---|---|---|---|
| D1-1 | spec `:148`「现有 `CLI_TIMEOUT = 600s` 对 manager 调研不再适用」；roadmap `:91` 同；`PLAN-ISSUES.md:1164` 同 | `cli_provider.rs:742-793` 的 `TurnBudgets`（quiet 600 s / limit 900 s / interval 60 s）+ `:951-1052` 的 `Liveness`；全仓无 `CLI_TIMEOUT` | 2026-12-05 的 hub-hygiene 批次把固定墙钟超时换成了「空闲预算 + 上限」的存活模型（`docs/superpowers/plans/2026-12-05-polyclave-v5-hub-hygiene.md:117`） | **实现更好，文档需回正**：实现已按「主控回合按活动判定，不按时间结束」（spec `:214` 决定 41）落地，但 spec / roadmap / PLAN-ISSUES / Batch 9 计划四处仍描述旧常量。见 F11。 |
| D1-2 | spec `:149` 决定 29「方案文件与调研报告必须署名，不做匿名（设计阶段取代 council 的匿名呈递）」；`:152`「盲审只保留在代码评审」；`:153` 决定 30 的设计阶段流程 | `council.rs:16,82-101,129-137` 的匿名机制（`BLIND_LABELS` + 确定性洗牌 + 「Do not mention your vendor or model name」）；`council.rs:422` 的 `MilestoneCrossReview` 分支仍可达 | 无——council 是 2026-11 的实现，决定 29 是 2026-12-04 的后续裁定，两者未同步 | **需回正（方向级）**：实现与最新 spec 决定语义相反，且 Batch 9 计划按决定 30 建设 manager 署名流程。见 F17，需作者拍板。 |
| D1-3 | spec `:196` 决定 40「额度用完自动换主控模型：当前模型额度不足（`/api/usage` 低于阈值，或上一次调用返回额度错误）时，宿主按列表换下一个可用模型」 | 三个 provider 均无额度判定；`/api/usage` 的数字只进 UI 展示（`ui/src/views/statusbar.ts:14-66`） | 决定 40 是 2026-12-04 的裁定，落在 Batch 9 Task 2，尚未实施 | **待实施，不是漂移**：本切片确认 Batch 9 Task 2 的输入信号今天不存在，需先补 F2 的三步。见 F2。 |
| D1-4 | spec `:195` 决定 40「主控是会话……替换后，新模型按『记事本 → 最新摘要 → 摘要之后的消息』接手」 | `cli_provider.rs:292-309`：续接轮次**不调** `assemble()`，系统提示与记忆摘要只存在于首轮 | 厂商原生线程被假定保留首轮上下文 | **实现更差，需回正**：API 路径每轮重装（`hub_api.rs:3746`），CLI 路径不重装，两者不一致；决定 40 的 compaction 语义要求「换模型 / 重建线程」时能重建完整上下文。见 F8。 |
| D1-5 | `PLAN-ISSUES.md:1164` 与 Batch 9 计划 `:95` 把 `crates/polyclave-hub/src/tools.rs` 列为 Modify 目标 | 该文件不存在；Hub 侧只读工具在 `repo_tools.rs`，MCP 工具注册在 `bins/polyclaved/src/hub_api/tools.rs` | 计划编写时的路径假设 | **文档需回正**：见 F11。 |
| D1-6 | 方案 D2 探针第 4 条点名「为已修复的厂商 CLI 怪癖保留的兼容代码（agy `--sandbox`）」 | `cli_provider.rs:168-186` 的 `Vendor::Agy` 分支确实带 `--sandbox`，但该分支**生产不可达**（Agy 走 ACP `bridge_args`，`:581-599`） | 源码注释 `:166-167` 自认「kept only for existing `cli_hub_args` tests」 | **可删**：见 F13。 |
| D1-7 | spec `:214` 决定 41「主控回合按活动判定，不按时间结束」（取代 hub-hygiene 的超时预算） | `cli_provider.rs:951-1052` 的 `Liveness` + `:1000-1020` 的 `probe_is_working`（子进程数 / CPU 增量 / MCP 活动三路信号） | — | **实现与决定一致**：本切片未发现偏离。`TurnBudgets::interval`（60 s）不可经 env 覆盖而 quiet/limit 可，属实现细节，不构成漂移。 |
## Batch 9 Split Seams (D7)

按方案 §4 D7 的要求，给出 `cli_provider.rs`（生产 1,411 行）的**精确模块边界、要迁移的符号、以及需同步迁移的测试**。当前文件把五类职责压在一起，Batch 9 Task 2（compaction / notebook）与 Task 3（manager 宽权限 + deep-research 存活）都要改它，先拆再改能显著降低冲突面。

| 目标模块 | 迁入的符号（含 `file:line`） | 预估 LOC | 需同步迁移的测试（`cli_provider.rs` 行号） | Batch 9 关联 |
|---|---|---:|---|---|
| `hub_args.rs` | `HUB_TOOLS`（`:22-35`）、`CENTRAL_TOOLS`（`:36-45`）、`cli_hub_args`（`:47-65`，按 F13 删除）、`args_with_effort`（`:67-209`）、`claude_hub_max_turns`（`:211-225`） | ~180 | `claude_turn_limit_defaults_and_rejects_invalid_values`（`:1430`）、`hub_reasoning_effort_preserves_existing_arguments`（`:1438`）、`claude_subscription_hub_strips_builtin_tools_and_manager_lacks_dispatch`（`:1477`）、`agy_hub_launch_uses_acp_bridge_with_host_tools_only_and_no_disk_config`（`:1587`，需拆出真正测 `args_with_effort` 的部分） | Task 1 的 `model_tiers` / Decision 39 下限要在这一层校验模型名；Task 3 的 manager 宽权限要在此按 `role` 追加参数 |
| `hub_turn.rs` | `Conversation`（`:228-233`）、`CliHubProvider`（`:235-238`）+ `CliTransport`（`:239-247`）+ `prepare` / `reply` / `reply_with_effort`（`:249-394`）、`ClaimedCliProvider`（`:397-450`） | ~220 | 整个 `mod ledger_tests`（`:1742-2365`）的 8 条：`queued_input_below_reply_id_is_not_skipped_and_thread_is_reused`（`:1819`）、`multiple_claimed_inputs_preserve_id_order_and_host_observation_prefix`（`:1866`）、`an_observed_scm_event_reaches_the_model_marked_as_not_the_user`（`:1893`）、`switch_provider_replays_only_the_gap_and_missing_thread_rebuilds_without_new_input`（`:1945`）、`before_launch_requeues_but_after_release_appends_only_one_interruption_note`（`:1998`）、`agy_hub_propagates_transient_and_auth_session_load_errors_without_fallback`（`:2129`）、`agy_hub_missing_session_load_rebuilds_full_history_on_fresh_session`（`:2191`）、`agy_hub_does_not_retry_when_auth_transient_or_protocol_errors_contain_missing_session_diagnostics`（`:2272`） | Task 2 的 `hub_delta` 改造（notebook + summary + `covers_through_msg_id`）直接改 `prepare`；F8 的续接轮次系统提示刷新也在此 |
| `hub_launch.rs` | `SupervisedCli`（`:454-465`）、`PreparedLaunch`（`:466-472`）、`prepare_launch`（`:474-629`）、`impl CliTransport for SupervisedCli`（`:632-646`）、`execute_with_budgets`（`:648-739`）、`ChildGuard`（`:1295-1322`）、`Cleanup`（`:1414-1424`） | ~290 | `spawn_fake_cli_stream`（`:2367`）与六条 `*_cli_*`（`:2561-2684`）、`prepare_launch_sets_unique_turn_scope_marker`（`:2685`） | Task 3 的 manager Seatbelt / 原生 web 开关改 `prepare_launch`；议程 #22 的「常驻只读 manager 会话」要改 `execute_with_budgets` 的进程生命周期（今天每轮一次 `spawn_supervised`，`:664`） |
| `hub_liveness.rs` | `TurnBudgets`（`:748-793`）、`parse_budget_secs`（`:795-815`）、`LivenessProbe`（`:821-831`）、`OsLivenessProbe`（`:842-901`）、`TurnProbeInput`（`:904-907`）、`build_turn_liveness`（`:909-929`）、`Liveness`（`:951-1052`）、`collect_cli_lines`（`:1054-1080`）、`StubLivenessProbe`（`:932-945`，test-only） | ~330 | `turn_budgets_default_and_invalid_env_fallback`（`:2431`）、`liveness_silent_cpu_busy_keeps_running_past_quiet_and_limit`（`:2463`）、`liveness_silent_mcp_activity_keeps_running`（`:2485`）、`liveness_silent_running_child_keeps_running`（`:2517`）、`liveness_silent_flat_probe_stops_at_limit_with_message`（`:2533`）、`real_liveness_wiring_keeps_quiet_turn_alive_on_store_mcp_activity`（`:2765`）、`liveness_cpu_dip_does_not_masquerade_as_later_increase`（`:2805`）、`os_liveness_probe_counts_only_work_that_starts_after_the_first_line`（`:2836`） | Task 3 的「按 `role` 分流：`manager` 不限时 + 15 min 存活检查」改 `TurnBudgets::from_env`；F1 的 stderr 修法属 `hub_launch.rs` 但失败收敛在 `hub_output.rs` |
| `hub_output.rs` | `CliOutputCollector`（`:1082-1293`，含 `push_line` `:1105` 与 `finish` `:1257`）、`format_prompt`（`:1324-1362`）、`is_missing_thread_text`（`:1364-1378`）、`extract_cli_usage`（`:1380-1412`） | ~230 | `collect_cli_lines_process_exit_ends_at_once_with_exit_reason`（`:2561`）、`streaming_cli_beyond_idle_budget_completes`（`:2591`）、`silent_cli_fails_at_idle_budget`（`:2628`）、`endless_streaming_cli_fails_at_max_ceiling`（`:2659`），以及 `agy_hub_*` 三条里的输出解析断言 | F2(b) 的 `is_quota_text` 与 `is_missing_thread_text` 并列；F1 的失败收敛点在 `finish`（`:1269-1285`）；F8 的 `format_prompt` 系统提示路由 |

- **拆分顺序建议**：先 `hub_output.rs` + `hub_liveness.rs`（两者与 Batch 9 改动面重叠最少，且 `hub_output` 的 `finish()` 是 F1/F2 两处修法的落点），再 `hub_turn.rs`（Task 2 主战场），最后 `hub_args.rs` + `hub_launch.rs`（Task 1/3）。每一步都是纯搬迁 + `pub(crate)` 可见性调整，不改行为，可各自单独成一个 commit 并通过 `cargo test -p polyclave-hub --lib`。
- **跨 crate 依赖提醒**：`hub_liveness.rs` 依赖 `polyclave_os::{scope_children, scope_subtree, tree_cpu_time, ProcessSample}`（`:857,874,895`），`hub_launch.rs` 依赖 `polyclave_os::{SpawnSpec, spawn_supervised, Supervised, TURN_SCOPE_ENV, resolve_cli_binary, canonical_real_path, write_private_file}` 与 `polyclave_adapters::{base_environment, acp, render_dsh_patch_yaml, dsh_model_override, claude_auth_environment, claude_secure_storage_dir, claude_effort_args, codex_effort_args, parse_codex, parse_claude, parse_agy, parse_dsh, new_turn_scope}`。两者都不引入新依赖，因此拆分本身**不触碰**方案 D7 点名的 `polyclave-store → polyclave-os` 依赖问题。
## Findings

### F1 [P1] [static-inference] [novel] Hub CLI 轮次的 stderr 管道在 64 KiB 后被关闭，stderr 输出超过该阈值的轮次会拿到 EPIPE
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:682-688`（stderr 读取线程）；管道来源 `crates/polyclave-os/src/unix.rs:431,435`（`.stderr(Stdio::piped())` + `child.stderr.take()`）、`crates/polyclave-os/src/windows.rs:855`（`stderr: Box::new(File::from(error_host))`）、`crates/polyclave-os/src/lib.rs:230,261-263,345`（`Supervised.stderr` 与 `take_stderr`）；失败收敛点 `cli_provider.rs:1257-1292`（`CliOutputCollector::finish`）。
- **Problem / Drift / Redundancy**: `execute_with_budgets` 在 `go()` 之后启动一个线程读 stderr：
  ```rust
  let stderr_handle = child.get_mut()?.take_stderr().map(|mut stderr| {
      std::thread::spawn(move || {
          let mut buf = Vec::new();
          let _ = (&mut stderr).take(64 * 1024).read_to_end(&mut buf);
          String::from_utf8_lossy(&buf).into_owned()
      })
  });
  ```
  `Read::take(64 * 1024)` 最多读 64 KiB；`read_to_end` 读满即返回，闭包结束，`stderr`（`Box<dyn Read + Send>`，即管道**唯一**的读端，`unix.rs:435` / `windows.rs:855` 都只保留一份）被 drop，**读端关闭**。子进程（及其继承写端的后代）此后每一次写 stderr 都会拿到 `EPIPE`（Unix）或 `ERROR_BROKEN_PIPE`（Windows）。**注意进程层次**：`spawn_supervised` 拉起的直接子进程是**监督包装器**（`polyclave-os/src/lib.rs:364-372` 的 `wrapper_arguments` → `--supervisor-exec`），由 `supervisor_exec_entry`（`:375-419`）在 `:404-407` 用 `Command::new(worker).args(worker_args).stdin(Stdio::piped()).spawn()` 拉起真正的厂商 CLI——**该 `Command` 未设置 `.stderr(...)`，因此厂商 CLI 继承包装器的 stderr，也就是这条被放弃的管道**。至于写失败表现为「进程被杀」还是「`write` 返回错误」，取决于厂商 CLI 继承到的 `SIGPIPE` 处置；`supervisor_exec_entry` 的注释写明它「Runs synchronously, before initialization of the host runtime」（`:374`），因此 Rust 运行时是否已把 `SIGPIPE` 置为 `SIG_IGN` **本审计未能确认，按假设处理**。
  - 与 stdout 侧的处理形成对照：stdout 读取线程（`:691-705`）是 `loop { read_line }` **持续排空**，只在单行超过 1 MiB 时报错退出——stderr 侧缺少这个持续排空。
  - 触发条件不需要 stderr 超过管道缓冲，只需要**整轮累计超过 64 KiB**：读线程在 64 KiB 处主动停手，与缓冲多大无关。64 KiB 对 verbose 的厂商 CLI 并不高（Codex 的 `--json`、Claude 的 `--verbose --output-format stream-json` 都会往 stderr 打调试信息）。
  - **症状取决于厂商 CLI 对写失败的处理，因此标 `needs-host-verification`**：多数 CLI 会在写失败后以非零码退出 → `finish()`（`:1269-1285`）返回 `Error::Transport`，用户看到「provider could not complete the request」，与崩溃无异；少数 CLI 会忽略写错误继续跑 → stderr 在剩余轮次里被静默丢弃（排障信息丢失）。两种都不是「900 s 后误判 `TurnStalled`」——`TurnBudgets` 在这条路径上不起作用。
- **Action & Blast Radius**: 把 stderr 线程改成持续排空并只保留尾部：`loop { read(&mut chunk) }` 写入一个 64 KiB 的环形缓冲（或 `VecDeque`），EOF 时返回最后 64 KiB；或者更简单地把 stderr 重定向到 `self.tmp.join(format!("turn-{}.stderr", claim.id))` 并在 `terminal()` 里一并删除（`terminal` 已在 `:641-645` 清理 `released` / `dsh-patch` / `mcp-turn` 三个文件）。改动约 10 行，只影响 `execute_with_budgets` 与 `SupervisedCli::terminal`，`collector.finish`（`:1257-1292`）的 `stderr_text` 语义不变（仍截断到 512 字节后 `eprintln!`，`:1278-1283`）。**验收**：新增一条测试——fake CLI 往 stderr 写 1 MiB 后再往 stdout 写一行正常 JSON 并以 0 退出，断言 `execute_with_budgets` 返回 `Ok` 且 `collector` 拿到的 stderr 尾部不超过 64 KiB。
- **Host Verification Command**: 在装有四家 CLI 的机器上，用一个往 stderr 写 1 MiB 的 wrapper 顶替 `self.executable`，跑一次 Hub 轮次并观察退出码与 `finish()` 的返回值（本审计只读，未执行）。

### F2 [P1] [static-inference] [novel] 三个 provider 全域零额度 / 429 检测，lead 撞额度后无接手机制
- **Location**: `crates/polyclave-hub/src/api_provider.rs:176-183`（非 2xx 一律 `Error::Http`）与 `:332-339`（流中错误帧同样）；`crates/polyclave-hub/src/cli_provider.rs:1257-1292`（`finish()` 把所有非零退出压成 `Error::Transport`）；`crates/polyclave-hub/src/usage.rs:31-106,150-186`（配额只产出数字）；`bins/polyclaved/src/hub_api/http.rs:1163-1165`（`/api/usage` 只回显）；`crates/polyclave-hub/src/routing.rs:5-6`（注释提到 `unavailable quota`，函数体忽略）。
- **Problem / Drift / Redundancy**: 逐条核查：
  - **`api_provider`**：429 与任何其他状态码走同一条路——`if !status.is_success() { ... return Err(Error::Http { status, detail }) }`（`:177-183`）。本文件自己的测试就锁定了这个行为：`:804-826` 构造 `StatusCode::TOO_MANY_REQUESTS` 并断言 `Err(Error::Http { status: 429, .. })`。没有重试、没有分类、没有 `Retry-After` 解析、没有 fallback 钩子。
  - **`cli_provider`**：**完全没有**额度相关代码。厂商 CLI 撞额度后通常以非零码退出并把原因打到 stderr，`finish()`（`:1269-1285`）只区分三种情况：`refused_thread && !saw_activity && native_thread.is_none()` → `Error::MissingThread`；否则 `status != 0 || !self.done` → 打一行脱敏 stderr 后返回 `Error::Transport`。额度耗尽、进程被杀、OOM、wrapper 失败在调用方看来**完全一样**。`is_missing_thread_text`（`:1364-1378`）证明这套文本特征识别机制已经存在，只是没有为额度建立同类规则。
  - **`usage.rs`**：`parse_quotas`（`:31-106`）与 `parse_balance`（`:23-30`）把四家的配额解析成 `five_hour` / `weekly` / `balance` 三个 `Option<f64>`，`merge`（`:107-126`）把它们塞进 `/api/usage` 的响应行。**全仓未找到任何读取这些数字做决策的代码**：`bins/polyclaved/src` 内 `429` / `quota` / `rate limit` 的全部命中都是 **Mesh 并发上限**（`hub_api/tools.rs:344,368` 的 `polyclave_mesh::Error::Rejected(429)`），与厂商额度无关；`apps/polyclave-app/ui/src` 侧的消费者只有展示——`views/statusbar.ts:14-66` 画配额环、`views/settings.ts:28-57` 画柱状图、`views/chat.ts:384-387` 用 `usage.context` 画上下文试管、`app.ts:209-219` 把 `/api/usage` 拉进 `S.usage`。没有阈值比较、没有「低于阈值」事件、没有通知、没有 fallback 触发。
  - **后果**：lead（Hub）本身是有额度的 CLI 单点。额度耗尽时，用户看到的是一条 `provider could not complete the request`，无法判断是额度、崩溃还是配置问题；`/attention` 不会因此产生条目；没有自动换模型（Batch 9 Task 2 的 Hub fallback 要求「on quota error or `/api/usage` below threshold」触发），也没有任何 `source='host'` 消息说明发生了什么。
  - **对 Batch 9 的直接影响**：`2026-12-04-polyclave-v5-batch9.md:109` 要求「Hub model fallback: on quota error or `/api/usage` below threshold (when auto-switch setting is on, default on), switch Hub session to the next allowed model ... write one `source='host'` message naming old model, new model, and reason」。今天既没有「quota error」的判定，也没有「below threshold」的判定，`routing.rs` 里那个提到 `unavailable quota` 的函数是恒等桩（F15）。Task 2 若直接开工，会发现输入信号不存在。
- **Action & Blast Radius**: 分三步，均在 Batch 9 Task 2 之前完成最省事：
  - **(a) API 侧分类**：给 `Error` 加一个 `Quota { status: u16, detail: String }` 变体（或给 `Http` 加 `quota: bool`），在 `api_provider.rs:177` 与 `:332` 处对 401/402/429 与流中 `error.code` 做判定。约 15 行；`lib.rs` 的 `Error` 枚举加一个变体，需同步 `map_hub_err`（`http.rs:1199`）与 `sanitized_gate_failure`（`pr_gate.rs:228`）的 match 分支。
  - **(b) CLI 侧分类**：在 `cli_provider.rs` 仿照 `is_missing_thread_text`（`:1364-1378`）加一个 `is_quota_text`，在 `finish()`（`:1266-1268`）处对 stderr 做同样的特征识别，命中时返回新变体。约 20 行 + 一张各厂商的额度文案清单（需真机采集，见下）。
  - **(c) 让配额数字有消费者**：在 `usage.rs` 的 `merge_with`（`:167-186`）里，当某家 `five_hour` / `weekly` 低于阈值时写一条 `change_log`（`ChangeTopic::Inbox`）或 `source='host'` 消息。约 25 行。
  - **验收**：`api_provider` 已有 429 测试（`:804-826`）需按新变体更新断言（属同 job 内新增测试，可自由改）；`cli_provider` 需新增一条 fake-CLI 测试——stderr 写入厂商额度文案、非零退出，断言返回 `Quota` 而非 `Transport`。
- **Host Verification Command**: 在装有四家 CLI 的机器上分别制造额度耗尽（把额度用尽或用一个必然 429 的 key），记录 `codex` / `claude` / `agy` / `dsh` 的退出码与 stderr 文案，作为 `is_quota_text` 的词表来源；本审计只读，未执行。

### F3 [P2] [static-inference] [novel] `ApiHubProvider` 的 `"default"` 模型分支不确定，但所有生产写入路径都校验模型，故不可达
- **Location**: `crates/polyclave-hub/src/api_provider.rs:54`（`models: HashSet<String>`）、`:132`（`.into_iter().collect()` 丢失顺序）、`:142-146`（`req.model` 为空或 `"default"` 时 `self.models.iter().next()`）。
- **Problem / Drift / Redundancy**: `ApiHubProvider::new` 把 `models_json` 反序列化出的 `Vec<String>` 直接收进 `HashSet<String>`，顺序信息丢失；`run()` 在 `req.model` 为空或等于 `"default"` 时取 `self.models.iter().next()`。`HashSet` 用 `RandomState` 作哈希种子，**迭代顺序每次进程启动都不同**，所以这段分支一旦命中就会随机选模型。
  - **但该分支在生产中不可达**，核实如下：
    - `hub_switch_profile_with_models`（`crates/polyclave-store/src/hub.rs:907-927`）在 `:919` 强制 `if !offered.contains(&model) { return Err(Error::Refused(...)) }`；内置 `deepseek-api` 的 `models_json` 是 `["deepseek-flash","deepseek-v4-pro"]`（`hub.rs:876`），**不含 `"default"`**，因此 UI 的 `POST /sessions/{id}/profile`（`http.rs:1069-1091`）无法把会话切到 `deepseek-api` + `default`。
    - `register_manager`（`hub.rs:547-566`）在 `:556` 做同样的 `allowed.contains(&model)` 校验。
    - `project_hub`（`hub.rs:99-113`）新建的 Hub 绑定的是 `builtin-hub`（`kind='codex_cli'`），不是 `openai_compat`。
    - `hub.rs:883-890` 的迁移把 `provider_model='deepseek-v4.1'` 改写成 `'deepseek-flash'`，但没有触碰 `'default'`——这不是遗漏，因为 `'default'` 在该 profile 上本来就无法通过校验。
  - 因此 `openai_compat` + `provider_model='default'` 只能靠直接写 SQL 产生（`hub_api.rs:4255` 与 `hub_api/tests.rs:8555` 都是测试夹具）。
  - **结论**：这是一段被上游校验挡住的**死分支**，不是默认配置可达的功能缺陷，故定 P2。保留它的风险是：任何未来放宽模型校验的改动（例如 Batch 9 的 `model_tiers` 引入 `manager_default` 概念、或给 API profile 加一个「用厂商默认模型」的选项）会立刻把它变成随机选模型。
- **Action & Blast Radius**: 两个选择：(a) 删除 `:142-146` 的 `"default"` 分支，让空 / `"default"` 模型直接 `Err(Error::Profile)`（与 `hub.rs:919` 的校验语义一致），约 5 行；(b) 把 `models` 改成 `Vec<String>` 保留声明顺序，默认取 `models[0]`，约 3 行。推荐 (a)：既然上游已经拒绝 `"default"`，这里再兜一层只会掩盖未来的校验漏洞。**验收**：`api_provider.rs` 现有 5 个测试中若有依赖 `"default"` 分支的需按新语义更新。

### F4 [P2] [static-inference] [novel] 流中错误帧的 `detail` 未做密钥脱敏，与同文件 HTTP 状态码路径不对称
- **Location**: `crates/polyclave-hub/src/api_provider.rs:239-246`（`summarize_error_value` 调 `sanitize_summary(&raw, None)`）、`:337`（`Accumulated::event` 里 `let detail = summarize_error_value(err);`）；对照：`:248-270`（`read_error_summary` 用 `sanitize_summary(msg, Some(secret))` 与 `sanitize_summary(&String::from_utf8_lossy(&buf), Some(secret))`）。
- **Problem / Drift / Redundancy**: 同一个 `ApiHubProvider::run` 有两条产生 `Error::Http { status, detail }` 的路径。非 2xx 响应体走 `read_error_summary`，会把 `secret` 传进 `sanitize_summary` 做字面量替换（`:231-233`）；而**流中**出现的 `{"error": {...}}` 帧走 `summarize_error_value(err)`，该函数签名里根本没有 secret 参数，替换被跳过。若上游（或中间代理）把 Authorization 头回显在流中错误里，前者会被 `[redacted]`，后者不会。
  - **当前无观测到的外泄汇**：本切片核查了两个消费 `Error::Http.detail` 的位置，均丢弃 detail——`bins/polyclaved/src/hub_api/http.rs:1199-1205` 的 `map_hub_err` 对 `Error::Http { .. }` 返回固定文案 `Upstream SCM or provider request failed`；`crates/polyclave-hub/src/pr_gate.rs:228-234` 的 `sanitized_gate_failure` 只保留 `provider returned HTTP {status}`。`api_turn`（`hub_api.rs:3789-3858`）用 `result?` 直接向上抛，不在函数内落库。
  - 因此这是**潜在缺陷而非已发生泄漏**：只要任何新出口开始回显 `detail`（例如 F2 的额度分类要把上游错误写进 `source='host'` 消息，或排障日志要打上游错误），未脱敏的 secret 就会立刻外泄。修一次的成本远低于以后每一次出口审查。
- **Action & Blast Radius**: 给 `summarize_error_value` 加一个 `secret: Option<&str>` 参数并在 `:337` 传 `Some(secret)`——但 `Accumulated::event` 目前拿不到 secret（`run()` 在 `:150-157` 读完后没有把它传给 `Accumulated`）。最小改动是把 secret 存进 `Accumulated`（`#[derive(Default)]` 需改为显式构造，或用 `Option<Zeroizing<String>>` 字段 + `Default`）。约 6 行，只改 `api_provider.rs` 内部。**验收**：新增一条测试——上游在流中返回 `{"error":{"message":"...<key>..."}}`，断言返回的 `Error::Http.detail` 不含该 key 字面量。

### F5 [P2] [static-inference] [novel] `InferredAdmission::Eligible` 在生产中不可达，`mode='auto'` 与 `human_actors` 是零效果开关
- **Location**: `crates/polyclave-hub/src/triage.rs:41-55`（`inference_verdict`）、`:57-63`（`InferredAdmission`）、`:114-126`（`Triage::inferred`）；唯一生产调用点 `crates/polyclave-hub/src/scm_observer.rs:138-145`。
- **Problem / Drift / Redundancy**: `inference_verdict` 的 `Eligible` 分支要求 `mode == "auto" && verified_human && humans.contains(actor)`。全仓 grep `inference_verdict` 只有两个调用点：`triage.rs:125`（`Triage::inferred` 内部，而 `Triage::inferred` 本身**没有任何生产调用者**，只有 `triage.rs:371-385` 的自测）与 `scm_observer.rs:140`——后者把 `verified_human` **硬编码为 `false`**：
  ```rust
  crate::triage::inference_verdict(policy, actor, false, actor.ends_with("[bot]"))
      != crate::triage::InferredAdmission::Ignored
  ```
  由于 `scm_observer` 只关心「是否 Ignored」（`!= Ignored` 即放行），`Proposal` 与 `Eligible` 对它等价。于是：
  - `admission_policies.mode = 'auto'` 与 `'proposal'`（默认）**行为完全相同**——都是「非 bot 即作为 Proposal 放行」；
  - `admission_policies.human_actors` 列**在任何生产路径上都不被读取**（只有 `verified_human == true` 才会用到）；
  - `InferredAdmission::Eligible` 变体在生产中永不产生；
  - `Triage::inferred`（`:114-126`，13 行）是纯测试专用包装。
  - `scm_observer.rs:112-121` 的 `policy_for` 注释把这一选择写成有意的（「an actor-free event is still forwarded, while anything attributed to a person is withheld rather than admitted on a guess」），但该注释描述的是 `policy == None` 的降级，与 `verified_human=false` 把 `auto` 降级成 `proposal` 是两件事——后者没有对应注释，属于未被记录的语义塌缩。
- **Action & Blast Radius**: 两条路，取决于作者意图（属 detail 级，不属 direction）：
  - **若 `auto` 模式本就该失效**（与「身份只来自可信观察者，绝不来自消息文本」的设计一致）：删除 `InferredAdmission::Eligible` 变体、`Triage::inferred`、`inference_verdict` 的 `verified_human` 与 `humans` 两个参数，并从 `admission_policies` 的写入/读取路径移除 `human_actors`，同时把 `mode` 的合法值收敛为 `off` / `proposal`。约 40 行 + 一条 schema 迁移。
  - **若 `auto` 模式应该生效**：需要一个真实的 verified-human 信号源（例如 GitHub OAuth 登录名与 `human_actors` 的比对），并把它接进 `scm_observer.rs:140`。这会引入新的信任边界，**必须先过作者**。
  - 无论哪条，都应补一条 `scm_observer` 层测试锁定当前语义，避免以后再静默漂移。

### F6 [P2] [static-inference] [novel] 通知投递失败被吞掉且游标照常前进，唤醒永久丢失
- **Location**: `crates/polyclave-hub/src/notify.rs:234-242`（`dispatch_pending_notifications` 的投递循环）、`:213`（`next_seq` 计算）；轮询器 `bins/polyclaved/src/hub_api.rs:1500-1518`。
- **Problem / Drift / Redundancy**: 投递循环是：
  ```rust
  for meta in &alerts {
      for ch in &enabled {
          if notifier.notify(ch, meta).await.is_ok() { delivered += 1; }
      }
  }
  Ok((next_seq, delivered))
  ```
  `notify` 的失败（`Error::Transport` / `Error::Http` / `Error::Policy`，`:130-143`）既不记录也不返回，`next_seq` 仍按 `events.last().seq` 前进。调用方 `hub_api.rs:1510-1518` 只在 `Ok` 时更新 `cursor`——而这里**永远**是 `Ok`。因此一次 ntfy/UnifiedPush 端点的瞬时不可用（重启、Wi-Fi 切换、tailscale 断开）会让该批 `change_log` 事件的通知**永久丢失**，2 s 轮询器不会重试。
  - 爆炸半径有限但方向明确：通知是「作者消失 7 天」推演里唯一的带外通道；丢失后只能靠用户主动打开 UI 看 `/attention`。`delivered` 计数也被 `hub_api.rs:1517` 的 `let _` 丢弃，所以连「投了多少条」都不可观测。
  - 同时 `dispatch_pending_notifications` 是**串行**的（`for meta` × `for ch` 逐个 `await`），每个请求 5 s 超时（`:100`）。若配了 2 个通道且端点不可达，一批 10 条告警会阻塞轮询器 100 s，期间的 `change_log` 事件会堆到下一批。
- **Action & Blast Radius**: 把 `next_seq` 的推进改成「本批全部通道都成功才推进」，失败时返回 `Ok((after_seq, delivered))` 让游标停在原地（下一轮 2 s 后自然重试）；或引入一个 `pending` 重试队列。约 15 行，只改 `notify.rs` 的返回契约与 `hub_api.rs:1517` 的 `cursor` 更新条件。**注意**：游标不推进意味着 `change_log` 会持续累积，2 s 轮询会重复扫同一批——需同时给 `dispatch_pending_notifications` 加一个「本批已尝试过的 `(seq, channel)`」去重，或把重试间隔拉长（例如连续失败后退避到 60 s）。**验收**：新增一条测试——notifier 第一次返回 `Err`、第二次返回 `Ok`，断言第二次调用仍然收到第一批事件。

### F7 [P2] [static-inference] [novel] `search_repo` 只搜排序截断后的前 500 个路径且不返回截断标志
- **Location**: `crates/polyclave-hub/src/repo_tools.rs:154-156`（`matches.sort_unstable(); matches.truncate(500);`）、`:181-204`（`search_repo` 用 `self.list_repo_files(None, glob)?` 的结果做遍历）、`:12-13`（`MAX_FILE = 256 KiB`、`MAX_ENTRIES = 10_000`）。
- **Problem / Drift / Redundancy**: `list_repo_files`（`:108-157`）在 `MAX_ENTRIES = 10_000` 个目录项上限内做遍历，最后按路径字典序 `sort_unstable()` 并 `truncate(500)`，返回 `Vec<String>`——**返回类型里没有任何截断标志**。`search_repo`（`:186`）直接消费这个被截断的列表，于是：
  - 任何可读文件超过 500 个的仓库，`search_repo` 的结果都是**静默不完整**的；被丢掉的是**字典序最大的那部分路径**，因此在典型布局下往往是 `src/` 之后或 `z` 开头的目录，而不是「最后几个目录」；
  - `list_repo_files` 自身有 `Error::Limit`（`:135`）保护 10,000 项，但 500 项这一刀没有任何信号；
  - `allow_component`（`:343-379`）还会整段屏蔽 `dist` / `build` / `vendor` / `target` / `node_modules` / `.venv` / `.next`，其中 `vendor/` 与 `build/` 在部分仓库里是真实源码目录。
  - 后果：Hub（以及经 `get_run` / `read_repo_file` 间接依赖它的 manager）在中等规模仓库上会拿到「看起来完整其实不完整」的搜索结果，并据此做设计判断。
- **Action & Blast Radius**: 最小修法是给 `list_repo_files` 的返回加一个截断标志（`Result<(Vec<String>, bool)>`），`search_repo` 在截断时把标志透传给 MCP 响应（`hub_api/tools.rs` 侧的 JSON 加一个 `"truncated": true`），并在 `search_repo` 内部把 500 上限提到与 `MAX_ENTRIES` 同级。约 20 行，触及 `repo_tools.rs` 与 `hub_api/tools.rs` 两个文件。**注意**：`search_repo` 已有 100 条匹配上限（`:197-199`），与 500 文件上限是两个独立截断，报告里应分别标注。

### F8 [P2] [static-inference] [novel] 续接（resume）轮次跳过 `assemble()`，四家厂商的系统提示与记忆摘要永不刷新
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:292-309`（`prepare` 的 `handle.is_none()` 分支）、`:573-580` 与 `:1324-1362`（`format_prompt`）；对照 `bins/polyclaved/src/hub_api.rs:3746-3749`（API 路径**每轮**都调 `assemble`）。
- **Problem / Drift / Redundancy**: `CliHubProvider::prepare` 只在 `handle.is_none()`（首次或重建）时调 `assemble(system, memory, &claim.summary, &history, &Value::Null, first_input)`；一旦 `hub_provider_threads` 里有句柄，就走 `else` 分支，把原始 `history` 直接拼上本轮输入，**不带系统提示、不带 `<project_memory_brief>`、不带 `claim.summary`、不带 evolution 指引**。后续靠 `format_prompt`（`:1324-1362`）补：
  - **Claude**：`Role::System` 消息被抽出，经 `--append-system-prompt`（resume 时）或 `--system-prompt`（首轮）传入（`:142-152`、`:1340-1344`）——**但 resume 轮次的 `history` 里根本没有 System 消息**（它们只在 `assemble` 产生的首轮消息里），所以 `sys` 为空、`system_prompt` 为 `None`，Claude 的续接轮次**同样**没有系统提示；
  - **Codex / Dsh / Agy**：`format_prompt` 只在 `vendor == Vendor::Claude` 时抽 System，其余厂商把 System 消息当普通文本标成 `System:` 塞进 body——而 resume 轮次的 `history` 里没有 System 消息，所以 body 里也没有。
  - 净效果：四家厂商的**续接** Hub 轮次都只依赖厂商自己的线程记忆里存着的首轮系统提示。任何在首轮之后变化的东西——`format_applied_evolution_guidance`（`hub_api.rs:4106`）产生的新指引、`memory_brief` 里新 commit 的项目规则、`claim.summary` 的滚动摘要、Batch 9 将要引入的 notebook 与 compaction 摘要——**都到不了续接轮次**。
  - 与 API 路径的不对称很刺眼：`hub_api.rs:3746` 每轮都重新 `assemble`，所以 API Hub 会话能看到最新的记忆与指引，CLI Hub 会话看不到。
- **Action & Blast Radius**: 这正是 Batch 9 Task 2（compaction + notebook + `hub_delta` 改造）必须回答的问题，建议在那里一并解决，而不是单独打补丁。设计输入：
  - 方案 A（保持厂商线程为主）：在 `prepare` 的 resume 分支里，从 `store` 取最新的 system prompt + memory brief + notebook + summary，单独构造一个 `Role::System` 消息插到 `history` 最前面；`format_prompt` 已经能把它正确路由到 Claude 的 `--append-system-prompt` 与其余厂商的 body。约 15 行，`cli_provider.rs` + `provider.rs`。
  - 方案 B（收敛到 `assemble`）：让 resume 分支也调 `assemble`，但把 `history` 换成「`hub_delta` 返回的增量消息」并把 `native_thread` 语义降级为「仅用于厂商侧缓存命中」。这会改变 `hub_delta` 的语义，需与 `polyclave-store/src/hub.rs:323-357` 一起改。
  - **验收**：一条 ledger 测试——首轮之后 `memory_commit` 一条新规则，再发一轮 resume，断言第二轮的 prompt（或 Claude 的 `--append-system-prompt` 参数）包含该规则标题。

### F9 [P2] [static-inference] [novel] usage 探测：一次超时会缓存空配额 60 s，缓存锁跨 6 s 探测持有，且每 60 s 拉起 3 个厂商 CLI
- **Location**: `crates/polyclave-hub/src/usage.rs:167-186`（`merge_with`）、`:188-219`（`probe_cli`）、`:146-148`（`expired`，60 s）、`:150-166`（`merge`，6 s 外层超时）。
- **Problem / Drift / Redundancy**: 三处叠加：
  1. **失败被当成「无配额」缓存**：`tokio::time::timeout(timeout, probe()).await.unwrap_or_default()`（`:177-179`）在超时时返回 `Vec::new()`，随后 `*cache = Some((Instant::now(), quotas))`（`:180`）把它当成有效结果缓存 60 s。一次网络抖动或某个 CLI 卡住，会让 `/api/usage` 在接下来一分钟里对**全部四家**显示「无配额」，而不是「探测失败」。
  2. **锁跨 await 持有**：`let mut cache = self.cache.lock().await;`（`:172`）在 `probe()`（最长 6 s）期间**一直持有**。并发到达的 `/api/usage` 请求会串行排队，每个最多再等 6 s。UI 的 Settings 面板与状态栏都会打这个端点。
  3. **`probe_cli` 的命令行未经验证**：`cmd.args(["usage", "--json"])`（`:193`）对 `agy` / `codex` / `claude` 三家一视同仁。这三个子命令是否存在、输出格式是否匹配 `parse_quotas`（`:31-106`）的启发式键名匹配（`fivehour` / `5h` / `week` / `7d` / `percent` / `utilization` / `fraction` / `remaining` / `used`），本审计无法离线确认；失败时 `child.wait().success()` 为 false → 返回 `Quota::default()`，**静默**表现为「无配额」。同时每 60 s 拉起 3 个厂商 CLI 子进程（各 5 s 超时），对作者机器是持续的进程 churn。
- **Action & Blast Radius**: (a) 把缓存值改成 `enum Probe { Ok(Vec<..>), Failed }`，失败时不写缓存或写一个短 TTL（如 5 s）；(b) 把 `probe()` 移到锁外，用「先取锁读缓存→放锁→探测→再取锁写」的乐观模式；(c) 给 `probe_cli` 加一个「CLI 不支持 `usage --json`」的显式失败态，并在 UI 上区分「未探测」与「配额为 0」。约 40 行，只改 `usage.rs`。**Host Verification Command**: 在装有四家 CLI 的机器上分别执行 `agy usage --json`、`codex usage --json`、`claude usage --json`，确认退出码与 JSON 结构；本审计只读，未执行。

### F10 [P2] [static-inference] [novel] API Hub 轮次工具循环硬上限 8 轮后裸报 `Error::Limit`，且所有工具拒绝被压成同一句
- **Location**: `bins/polyclaved/src/hub_api.rs:3789-3857`（`api_turn` 的 `for _ in 0..8` 与 `:3845` 的 `unwrap_or_else`）。
- **Problem / Drift / Redundancy**: 两处与项目自定规则冲突：
  - **8 轮上限无兜底**：`for _ in 0..8 { ... }` 走完即 `Err(Error::Limit)`（`:3857`），此时模型**没有收到任何「你已用完工具轮次，请直接给出结论」的消息**，轮次直接失败。对照 CLI 路径：厂商 CLI 自己管轮次，没有这个上限，所以 API Hub 会话与 CLI Hub 会话的能力边界不一致。`Error::Limit` 的 Display 是「provider response exceeded the configured bound」（`lib.rs:45-46`），与「工具轮次用尽」语义完全不符。
  - **拒绝原因被压平**：`:3845` 的 `.unwrap_or_else(|_| json!({"error":"tool request refused"}))` 把 `execute_tool` 的全部错误——包括 `Error::Refused(msg)` 携带的精确原因（项目规则「every refusal states its exact cause」，见 `2026-12-04-polyclave-v5-batch9.md:21`）——统一替换成同一句。模型因此无法区分「路径越界」「run 不属于本会话」「Ticket 预算耗尽」「Pause 中」，只能盲目重试。`Error::Refused` 在 `triage.rs:87-106` 与 `repo_tools.rs:221-241` 里被精心构造的文案在这一行被全部丢弃。
- **Action & Blast Radius**: (a) 第 8 轮结束时向 `messages` 追加一条 `Role::User` 的「工具轮次已用尽，请基于已有信息给出最终答复」，再跑一次 `provider.complete` 并要求 `reply.calls` 为空；(b) 把 `unwrap_or_else` 改为按错误类型映射：`Error::Refused(msg)` / `Error::Policy` / `Error::Store` 分别产出带原因的结构化 JSON（`Error::Refused` 直接透传 `msg`，`Policy` / `Store` 保持泛化以免泄漏内部状态）。约 25 行，只改 `hub_api.rs` 的 `api_turn`。**验收**：一条 `hub_api` 测试——注入一个总是返回 tool_call 的 fake provider，断言第 8 轮后收到一条无 tool_call 的收尾请求且轮次成功；另一条断言 `Error::Refused("run belongs to a different repository")` 的文案出现在 tool 结果里。

### F11 [P2] [static-inference] [novel] Batch 9 计划引用的两个拆分解耦缝符号均已不存在
- **Location**: `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:95`（`crates/polyclave-hub/src/tools.rs`）、`:130` 与 `:146`（`CLI_TIMEOUT`）；同源引用 `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:148`、`docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md:91`、`PLAN-ISSUES.md:1164`、`docs/superpowers/plans/2026-12-05-polyclave-v5-hub-hygiene.md:117`。
- **Problem / Drift / Redundancy**: 全仓 `grep -n CLI_TIMEOUT` 在 Rust 源码中**零命中**，5 处命中全部是文档。该常量已被 `TurnBudgets`（`cli_provider.rs:748-793`）+ `Liveness`（`:951-1052`）整体取代——`DEFAULT_HUB_TURN_QUIET_SECS = 600` / `DEFAULT_HUB_TURN_LIMIT_SECS = 900` / `DEFAULT_HUB_TURN_INTERVAL_SECS = 60`，且 quiet/limit 可经 `POLYCLAVE_HUB_TURN_QUIET_SECS` / `POLYCLAVE_HUB_TURN_LIMIT_SECS` 覆盖（interval 不可）。`2026-12-05-polyclave-v5-hub-hygiene.md:117` 甚至给出了「`CLI_TIMEOUT` at 670 and the loop at 636–650」这种已经对不上的行号。
  - 同时 `crates/polyclave-hub/src/` 的 18 个 `.rs` 文件中**没有 `tools.rs`**：Hub 侧只读工具在 `repo_tools.rs`，Agent MCP 工具实现（`notebook_read` / `notebook_write` / `search_session_history` 要挂载的地方）在 `bins/polyclaved/src/hub_api/tools.rs`。Batch 9 Task 2 的 Files 清单把 `tools.rs` 列为 Modify 目标，Worker 会直接找不到文件。
- **Action & Blast Radius**: 在派发 Batch 9 Task 2/Task 3 之前更新计划（属 detail 级文档修正，不需作者拍板）：
  - Task 3 的「remove 600 s `CLI_TIMEOUT` for managers」改为「把 `TurnBudgets::from_env`（`cli_provider.rs:766-768`）按 `role` 分流：`role == 'manager'` 时 `limit = None`（不限时）并保留 15 min 存活检查；`role == 'hub'` 保持现值」，并把 `execute_with_budgets`（`:649`）的 `budgets` 参数从「测试注入用」升级为「按 role 计算」。需要同步迁移的测试：`turn_budgets_default_and_invalid_env_fallback`（`:2431`）、`liveness_*` 五条（`:2463-2560`）、`silent_cli_fails_at_idle_budget`（`:2628`）、`endless_streaming_cli_fails_at_max_ceiling`（`:2659`）、`collect_cli_lines_process_exit_ends_at_once_with_exit_reason`（`:2561`）、`streaming_cli_beyond_idle_budget_completes`（`:2591`）。
  - Task 2 的 Files 清单把 `crates/polyclave-hub/src/tools.rs` 改为 `crates/polyclave-hub/src/repo_tools.rs`（若 notebook 工具要放 Hub 侧）与 `bins/polyclaved/src/hub_api/tools.rs`（工具注册与 `tool_list` 白名单）。
  - spec `:148` 与 roadmap `:91` 的「现有 `CLI_TIMEOUT = 600s` 对 manager 调研不再适用」应改为「现有 `TurnBudgets` 的 900 s 上限对 manager 调研不再适用」，否则文档会继续误导后续读者。

### F12 [P2] [static-inference] [novel] S0 事实包的两处机械数据错误：`cli_provider.rs` 生产行数与 §5 表清单
- **Location**: `docs/superpowers/audits/batch8-9/fact-pack.md:43`（`| crates/polyclave-hub/src/cli_provider.rs | 2,932 | 931 | 2,001 | 0 |`）与 `docs/superpowers/audits/batch8-9/fact-pack.md` §5「Tables (13)」。
- **Problem / Drift / Redundancy**:
  - **生产行数**：`cli_provider.rs` 的 `#[cfg(test)]` 出现在 932、936、1426、1742 四处，其中前两处是**行内单项**（`StubLivenessProbe` 及其 `LivenessProbe` impl，`:932-945`），后两处才是 `mod tests`（`:1426`）与 `mod ledger_tests`（`:1742`）。事实包的生成脚本显然在**第一处** `#[cfg(test)]` 就截断，把 946–1425 这 480 行纯生产代码（`Liveness`、`collect_cli_lines`、`CliOutputCollector`、`ChildGuard`、`format_prompt`、`is_missing_thread_text`、`extract_cli_usage`、`Cleanup`）全部误记为测试。这与 Slice 2 已报的 `pr_gate.rs`（记 1,028 / 实 1–6,098）与 `branch_cleanup.rs`（记 127 / 实 1–1,969）是**同一个脚本缺陷**的第三例，说明事实包的「Prod Lines」列在所有含行内 `#[cfg(test)]` 的文件上都不可信。影响：本切片的生产 LOC 预算被低估 480 行（34%），`cli_provider.rs` 实际是 Hub crate 第三大生产文件。
  - **表清单**：§5 声明「Tables (13)」并逐条给了 `schema.sql` 行号，但 `councils`（`stage2.rs:340`）、`council_proposals`（`stage2.rs:355`）、`council_checkpoints`（`stage2.rs:366`）与 `evolution_suggestions`（`stage4.rs:16`）四张表定义在 `stage2.rs` / `stage4.rs` 的增量 schema 里，不在 `schema.sql`。这四张表恰好是 F14 与 F17 的删除对象，评估迁移成本时必须知道它们存在。
- **Action & Blast Radius**: 修正事实包 §2 的 Top-20 表与 crate 汇总（`polyclave-hub` 生产 8,065 → 8,545，测试相应 −480），把 §5 改成「`schema.sql` 13 张 + `stage2.rs` 3 张 + `stage4.rs` 1 张」，并在脚本里把「首个 `#[cfg(test)]` 截断」改成「最后一个顶层 `#[cfg(test)] mod` 之后才开始计测试，且行内 `#[cfg(test)]` 单项计入生产」。纯文档修正，零代码影响。

### F13 [Cut] [static-inference] [novel] `cli_hub_args` 与 `args_with_effort` 的 `Vendor::Agy` 分支仅被测试调用
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:47-65`（`cli_hub_args`）、`:166-186`（`Vendor::Agy` 分支，源码注释已自认：`Legacy print-mode flags kept only for existing cli_hub_args tests; SupervisedCli runs Vendor::Agy over ACP via prepare_launch`）。
- **Problem / Drift / Redundancy**: 全仓 grep `cli_hub_args` 的调用者只有 `bins/polyclaved/src/hub_api/tests.rs:6749,6779,6809,6838` 与 `cli_provider.rs:1471`（自身测试）。生产路径 `SupervisedCli::prepare_launch`（`:581-599`）对 `Vendor::Agy` 走的是 `polyclave_adapters::acp::bridge_args(&opts)`（`PermissionPolicy::HostToolsOnly` + `strict_resume: true`），**根本不调 `args_with_effort`**。因此：
  - `cli_hub_args`（19 行）无生产调用者；
  - `args_with_effort` 的 `Vendor::Agy` 分支（21 行，`-p --output-format stream-json --sandbox --settings <config> --model --resume`）在生产中不可达；
  - 该分支里的 `--sandbox` 正是方案 D2 过度防御探针第 4 条点名的「为已修复的厂商 CLI 怪癖保留的兼容代码（agy `--sandbox`）」——它连生产都进不去。
  - 保留它的唯一理由是 `hub_api/tests.rs:6749-6845` 的 `cli_hub_surface` / `claude_hub` / `codex_hub` 三组断言，而这些断言验证的是一个**已经不用于生产的参数构造器**。
- **Action & Blast Radius**: 删除 `cli_hub_args` 与 `args_with_effort` 的 `Vendor::Agy` 分支（`args_with_effort` 变为三分支 match，`Vendor::Agy` 走 `unreachable!()` 或提前 `Error::Profile`）。约 40 行生产 + `hub_api/tests.rs` 的 4 处调用与 `cli_provider.rs:1428-1585` 的 `hub_reasoning_effort_preserves_existing_arguments` / `claude_subscription_hub_strips_builtin_tools_and_manager_lacks_dispatch` / `agy_hub_launch_uses_acp_bridge_with_host_tools_only_and_no_disk_config`（后者本就测 ACP 路径，需拆出真正测 `args_with_effort` 的部分）。**注意**：`hub_api/tests.rs:6769-6775` 用 `HUB_TOOLS` / `CENTRAL_TOOLS` 校验「CLI 暴露的工具面 = MCP 工具面」，这部分断言有价值，应保留并改为直接断言 `tool_list()` 与两个常量的一致性，而不是通过 `cli_hub_args` 间接断言。删除不触碰任何 §1.3 不变量。

### F14 [Cut] [static-inference] [novel] Evolution 蒸馏环在当前参数下产不出可执行语义
- **Location**: `crates/polyclave-hub/src/evolution.rs:24`（`EVOLUTION_MIN_SETTLED_RUNS = 10`）、`:28-89`（`distill_local_suggestions`）、`:317-328`（`distill_if_due`）、`:291-314`（`format_applied_evolution_guidance`）；调度 `bins/polyclaved/src/hub_api.rs:60`（`EVOLUTION_INTERVAL_SECS = 7 * 24 * 3600`）、`:1583-1613`、`:4105-4109`；路由 `bins/polyclaved/src/hub_api/http.rs:217-230`；表定义 `crates/polyclave-store/src/stage4.rs:16`。
- **Problem / Drift / Redundancy**: 整条链路是活的（7 天调度器 + `/evolution/distill` + `/evolution/suggestions/{id}/apply` + UI Settings 面板 + 注入 Hub 系统提示），但产出的东西没有可执行语义：
  - **门槛叠加**：`distill_local_suggestions` 只统计「`created_at` 晚于最近一条 `evolution_suggestions` 的已结算 Run」（`:32-37`），且要求 `settled >= 10`（`:46`）。配合 7 天调度间隔（且 `tick.tick().await` 先消耗一次，`:1597`），意味着**守护进程连续运行 7 天、且这 7 天里新增 ≥10 个已结算 Run** 才会产出第一批。`distill_if_due` 还会因存在 `Proposed` 建议而整轮跳过（`:321-326`）。
  - **产物是硬编码文案**：`EvolutionKind::Routing` 那条的 `payload_json` 是 `{"failed_runs":N,"review_runs":M,"default_model":"deepseek-flash","host_gates_mutable":false}`（`:59-64`）——`default_model` 是一个**写死的模型名**，而 `host_gates_mutable: false` 声明它不会改变任何宿主行为。`EvolutionKind::MemoryRule` 那条同理（`{"verified_memories":N,"dim":128}`，`:79-82`）。没有任何消费者读取这两个 payload。
  - **唯一消费点是把标题和理由拼进系统提示**：`format_applied_evolution_guidance`（`:291-314`）取最多 12 条 `Applied` 建议，输出 `- [routing] Prefer conservative vendor fallback after failed or reviewed runs: Observed N failed runs and M runs awaiting review in local SQLite.`——这是**对模型的一句统计陈述**，不是可执行规则；`RoleBrief` 变体（`:308`）在 `distill_local_suggestions` 里**从不产生**，所以该分支是死分支。
  - `EvolutionKind::RoleBrief` 变体、`:308` 的 `RoleBrief => "role_brief"` 映射、以及 `evolution_suggestions` 的 `supersedes_id` 字段（两条建议都传 `None`，`:65,:83`）都是零使用。
- **Action & Blast Radius**: 建议**删除**而非修补：删除 `evolution.rs` 的 `distill_local_suggestions` / `distill_if_due` / `format_applied_evolution_guidance`（约 120 行）、`hub_api.rs:1583-1613` 的调度器与 `:60` 的常量、`main.rs:161` 的启动调用、`http.rs:217-218` 的两条路由、`hub_api.rs:4105-4109` 的 `build_system_prompt` 分支，以及 `evolution_suggestions` 表（`stage4.rs:16`）与 `store::create_evolution_suggestion` / `list_evolution_suggestions`；保留 `redact_text`（被 `repo_tools.rs:331` 依赖）、`sync_skill_to_isolated_homes`（`/skills/{id}/rollback` 依赖）与社区草稿两函数（`build_redacted_community_draft` / `submit_redacted_community_draft`，属独立功能）。UI 侧需同步移除 `ui/src/views/settings.ts:246-282` 的 evolution 面板与 `api/client.ts:121-123` 的三个调用。合计约 350 行 Rust + 约 60 行 TS + 一条 schema 迁移。
  - **若作者希望保留**：至少把 `default_model` 从硬编码改为读 `model_priority`（Batch 9 Decision 32 的默认优先级列表），并给 `RoleBrief` 一条真实产出路径，否则它永远只是装饰。这属 direction 级，需作者拍板。
  - 两条路都不触碰 §1.3 任何不变量（`redact_text` 与社区提交的 opt-in / 二次脱敏门禁保留原样）。

### F15 [Cut] [static-inference] [novel] `route_problem` 是四个参数全未用的恒等桩
- **Location**: `crates/polyclave-hub/src/routing.rs:7-17`（整个模块 18 行生产）；生产调用者 `crates/polyclave-hub/src/pr_gate.rs:3754`；测试调用者 `pr_gate.rs:4749`、`routing.rs:24-40`。
- **Problem / Drift / Redundancy**: 函数签名是 `route_problem(_store, _project_repo, hub_session_id, _decision_ids, _worker) -> Result<RouteTarget>`，四个下划线参数从未被读取，函数体恒为 `Ok(RouteTarget::Hub { session_id: hub_session_id.to_owned() })`。文档注释写着「Batch 11 will try the primary owner, secondary owner and priority list, skipping the Worker's model vendor and **unavailable quota**, then the Hub」——即这是一个**为 Batch 11 预留的缝**，但 Batch 9 计划里没有它，roadmap 上它在 Batch 11。
  - 它唯一的生产价值是「把 `RouteTarget::Hub { session_id }` 这一个构造集中在一处」，而 `pr_gate.rs:3754` 的调用点本身就在同一 crate 内，直接内联更省。
  - 注意注释里的 `unavailable quota` 正是 F2 缺失的那个信号：这条注释承诺了一个今天完全不存在的输入。
  - 反锚定价值：`RouteTarget` 枚举（`polyclave-proto/src/dto.rs:696`）与 `escalation_route: Option<RouteTarget>`（`:747`）仍被 store 层使用（`stage2.rs:1567`），所以**不能**删枚举，只能删这个函数。
- **Action & Blast Radius**: 两个选择：
  - **删除**：把 `pr_gate.rs:3754` 内联成 `polyclave_proto::RouteTarget::Hub { session_id: hub_session_id.to_owned() }`，删除 `routing.rs` 整个模块与 `lib.rs:14` 的 `pub mod routing;`，删除 `routing.rs:19-40` 的测试与 `pr_gate.rs:4749` 的测试断言。约 18 行生产 + 30 行测试。Batch 11 真要做路由时，按当时的实际需求重新设计签名（当前这四个参数名是猜测出来的）。
  - **保留但瘦身**：删掉四个未用参数，让签名变成 `route_problem(hub_session_id: &str) -> RouteTarget`（去掉 `Result`，因为它永不失败），把 `routing.rs` 的 18 行压到 5 行。
  - 两种都不触碰 §1.3 不变量。

### F16 [Cut] [static-inference] [novel] 反锚定：暂停功能清单之外的四个简化/可删候选
- **Location**: (a) `crates/polyclave-hub/src/evolution.rs:20-22`；(b) `crates/polyclave-hub/src/notify.rs:22,30,40,122,167,188`；(c) `crates/polyclave-hub/src/api_provider.rs:83-90`；(d) `crates/polyclave-hub/src/local_git.rs:34-53`。
- **Problem / Drift / Redundancy**: 按方案 D2 的反锚定要求，本切片在 Council / Evolution / Triage / Curation / Routing 五项暂停功能之外，另报四个候选：
  - **(a) `evolution::local_embedding` 是纯再导出**：`pub fn local_embedding(text: &str) -> Vec<f32> { polyclave_store::local_embedding(text) }`（`:20-22`）。全仓调用者只有 `evolution.rs:493-494`（自身测试）。生产侧用的是 `polyclave-store/src/stage4.rs:122` 与 `memory.rs:145` 的原函数。删 3 行 + 2 行测试。
  - **(b) `NotificationMetadata::attention_count` 在生产中恒为 1**：字段定义 `:22`、构造参数 `:30`、赋值 `:40`、再赋值 `:122`；两个生产构造点 `classify_attention_change` 的 `:167` 与 `:188` **都传 `1`**。唯一传 `2` 的地方是 `notify.rs:337` 的测试夹具（该测试 `:361` 断言 `guard[1].1.attention_count == 2`）。`dispatch_pending_notifications`（`:193-243`）从不按批聚合，所以这个字段没有承载任何信息。要么删字段（连带 `NotificationMetadata::sanitized` 的第 4 个参数、4 处调用点与 `:361` 的断言，约 12 行），要么让它真的聚合（`alerts.len()`），后者更符合字段名。
  - **(c) `ApiHubProvider::new` 的 `_fixture: bool` 参数从未被读取**：`:89` 声明、`:71` 传 `false`、测试传 `true`（`api_provider.rs:517,569,596,695,783,811`）。它既不影响行为也不影响类型，是历史残留。删参数 + 7 处调用点，约 10 行。**注意**同文件的 `Credentials` trait（`:21-32`）虽然只有 `NativeCredentials` 一个实现，但它是测试注入 fake credential 的唯一通道（`api_provider.rs` 测试用 `Arc<dyn Credentials>`），**不应**按「单实现 trait」删除。
  - **(d) `local_git::git()` 在 stdout 读取失败时泄漏子进程**：`:35-41` 的 `child.stdout.take().unwrap().take((limit + 1) as u64).read_to_end(&mut bytes).map_err(|_| "could not read local git output".to_owned())?` —— `?` 提前返回时 `child`（`std::process::Child`）被 drop，而 **`Child` 的 `Drop` 不杀进程**，于是这个 `git` 进程变成孤儿。只有 `truncated` 分支（`:43-46`）显式 `kill()`。同时 `git()` 没有任何超时：`git show` / `git log` / `git diff` 挂住（例如网络文件系统、锁争用）会一直阻塞调用它的 Hub 工具调用。修法：把 `?` 换成「先 `kill()` 再返回错误」，并给整个函数加一个 `wait_timeout`（`polyclave-os` 已有 `wait_for_handle` / `reap_bounded` 可复用）。约 12 行。
- **Action & Blast Radius**: 四项合计约 37 行生产 + 约 15 行测试，全部落在本切片 14 个文件内，均不触碰 §1.3 任何不变量。优先级低于 F1/F2，但 (d) 属资源泄漏，建议与 F1 的 stderr 修法一起做（同属「子进程生命周期」主题）。

### F17 [Cut] [static-inference] [novel] Council 全链路已接线，但已被 spec 决定 29/30 取代——约 1,160 行 Rust 需作者拍板
- **Location**: `crates/polyclave-hub/src/council.rs:1-563`（生产）；接线点 `bins/polyclaved/src/hub_api/http.rs:172,174,1233-1350`、`bins/polyclaved/src/hub_api/tools.rs:3,21,88-142`、`bins/polyclaved/src/hub_api.rs:15,1169,1368,1633-1745`、`apps/polyclave-app/ui/src/views/inspector.ts:263-381,576`、`apps/polyclave-app/ui/src/views/flows.ts:104-117`、`apps/polyclave-app/ui/src/api/client.ts:90-96`；存储 `crates/polyclave-store/src/stage2.rs:340,355,366`（`councils` / `council_proposals` / `council_checkpoints` 三张表）与 `stage2.rs:736-850`（六个 store 方法）；spec 依据 `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:149`（决定 29）、`:152`（决定 29 子项）、`:153`（决定 30）。
- **Problem / Drift / Redundancy**: 需要先说清楚它**不是死代码**，以免被误删：
  - HTTP `POST /councils` 与 `POST /councils/{id}/resolve` 已注册（`http.rs:172,174`）；Hub MCP 工具 `start_council` 在 `tool_list(role == "hub")` 白名单内（`tools.rs:21`），且有 Pause 检查（`tools.rs:98-105`）、Ticket 归属校验（`:106-121`）与 repo scope 校验（`:92`）；UI 有完整面板（新建 / 选择 / 确认，禁用态跟随 `S.pause.paused`）；参与者来自 `role='manager'` 会话（`hub_api.rs:1644-1650`），四家 CLI 与 `openai_compat` 都被支持（`:1673-1698`）。
  - `ReviewMode::MilestoneCrossReview` 可由 `set_review_policy` 设定（`role_presets.rs:280` 的测试即为一例），此时 `council.rs:422` 的交叉评审分支**可达**；该分支会做一次大小写不敏感的厂商/模型名脱敏（`:435-441`）再喂回各家。
  - 检查点重放是幂等的：`add_council_proposal` 在 `(council_id, label)` + 相同 `input_hash` 时直接返回（`stage2.rs:763-783`），`record_council_checkpoint` 是「first write wins」（`:829-850`），所以 resume 不会产生重复提案。**这一点已核实，不是缺陷。**
  - 但 spec 决定 29（`:149`）原文为「方案文件与调研报告必须署名，不做匿名（2026-12-04 用户决定，**设计阶段取代 council 的匿名呈递**）」，其子项 `:152` 进一步收窄为「**盲审只保留在代码评审**：Reviewer 审代码时仍看不到 Worker 的身份与自我背书（第 15 条不变）」；决定 30（`:153`）定义的设计阶段流程是「用户与主控对话 → 主控派给所选 manager → 各 manager 按统一模板独立调研并提交**署名**报告 → 主控总结整合 → 主控与用户讨论确定最终方案 → 拆成带编号与负责人的设计决定 → 主控生成任务清单」，全程不含 council。而 `council.rs` 的核心机制恰恰是匿名（`BLIND_LABELS`「方案甲/乙/丙/丁/戊」+ `assign_blind_labels` 的确定性洗牌 + `system_prompt()` 要求「Do not mention your vendor or model name anywhere in the JSON」）。
  - Batch 9 计划（`2026-12-04-polyclave-v5-batch9.md`，4 个 Task）**完全没有提及 council**；它要建的是 `manager_profiles`（每项目每厂商一个 manager）、model floors、notebook、compaction、Hub fallback、manager 宽权限与 deep-research runtime——即决定 30 描述的那条路。
  - 结论：Council 与 Batch 9 的设计阶段流程**功能重叠且语义相反**（匿名盲评 vs 署名报告）。同时保留两者意味着主控同时面对「匿名方案甲」与「署名的 manager 报告」两套决策输入，而 spec 已经裁定后者为准。
- **Action & Blast Radius**: **这是 direction 级决定，必须由作者拍板，本报告不代为决定。** 两个选项：
  - **选项 1 — 删除 Council（与决定 29/30 对齐）**：删 `council.rs`（563 行）、`lib.rs:5` 的 `pub mod council;`、`http.rs` 的两条路由与两个 handler（约 120 行）、`tools.rs` 的 `start_council` 分支与 `tool_list` 条目（约 60 行）、`hub_api.rs` 的 `council_participants` / `set_council_participants` / `resolve_council_participants` / `resolve_policy_council_participants`（约 120 行）、`stage2.rs` 的 council 段与三张表（一条 schema 迁移）、`polyclave-proto` 的 `CouncilDto` / `CouncilLevel` / `CouncilProposalDto` / `CouncilStatus` / `ProposalPayload` / `PlanningPreference`（约 150 行）、`notify.rs` 的 `council_needs_attention` 分支（`:181-184`）、UI 的 inspector council 面板与 flows 入口（约 150 行 TS）、`ui/src/generated/proto.ts` 的对应类型。**合计约 1,160 行 Rust + 约 150 行 TS（均为按文件逐段累加的**估算**，非精确计数）+ 一次 `PRAGMA user_version` 迁移 + `proto.ts` 重生成。** 需同步改的测试：`council.rs` 5 条、`hub_api/tests.rs:1904,3813,4371-4500,4844-4900`、`store.rs:1152-1167`、`role_presets.rs` 中引用 `MilestoneCrossReview` 的用例。`ReviewMode::MilestoneCrossReview` 本身应保留（`pr_gate.rs` 的 reviewer 选择逻辑仍在用它，`:3302-3308`），只是不再触发 council。
  - **选项 2 — 保留 Council 但明确其边界**：在 spec 里补一条决定，把 council 定位为「里程碑交叉评审专用，不进入设计阶段」，并在 Batch 9 的 manager 报告流程里显式排除它。零 LOC 变化，但需要一次 spec 增补 + `PRODUCT.md` / `README.md` 的一致性更新。
  - 无论哪个选项，都**不触碰 §1.3 任何不变量**：council 的盲评本身不承载鉴权或 R1/R3 语义；`council.rs:305-307` 的 Pause 检查与 `tools.rs:92` 的 repo scope 校验在删除时一并移除即可。

### F18 [P2] [static-inference] [novel] `under_mandate` 只有行内标签、没有结构化分隔符，Worker 无法可靠区分授权范围与任务正文
- **Location**: `crates/polyclave-hub/src/triage.rs:211-218`（`under_mandate`）；两个调用点 `:168`（`remote_ticket`，Mesh 派发）与 `:196`（`dispatch`，本地派发）。
- **Problem / Drift / Redundancy**: 函数体是：
  ```rust
  format!(
      "Owner Ticket mandate (host data):\n{}\n\nTask under this mandate:\n{}",
      json!(mandate),
      instructions
  )
  ```
  `Mandate` 的四个字段（`goal` / `allowed_paths` / `forbidden_actions` / `acceptance_criteria`，`:16-21`）全部是 Hub（一个 LLM）撰写的字符串，经 `json!` 序列化后与 `instructions` 拼成**一个扁平字符串**交给 Worker。JSON 转义保护了语法，但没有保护语义：`instructions` 同样由 Hub 撰写，若其中出现 `\n\nTask under this mandate:\n` 或 `Owner Ticket mandate (host data):` 这类字面量，Worker 读到的「授权范围」与「任务正文」边界就被伪造了。这与 Slice 2 报的「Reviewer 提示词无结构化不可信分隔符」（`pr_gate.rs:38-110`）是同一类问题，但发生在**授权边界**上，爆炸半径更大：`allowed_paths` 与 `forbidden_actions` 是 Worker 沙箱之外唯一的作用域声明。
  - 现状的缓解措施：`Mandate` 用 `#[serde(deny_unknown_fields)]`（`:15`）并由 `Mandate::valid`（`:23-33`）校验 `allowed_paths` 的每一段都是 `Component::Normal`、不含 `\` 与 `:`——这保护的是**路径字段本身**不被构造成越界路径，不保护提示层面的边界混淆。
  - `remote_ticket`（`:133-169`）把同一段文本发往**另一台机器**（Mesh），那里没有本地 Ticket 上下文可供交叉核对，因此边界混淆在跨机场景下更难被发现。
- **Action & Blast Radius**: 三个可选加固，均为小改动：
  - (a) 用不可预测的定界符包住两段（例如 `\n<<<POLYCLAVE-MANDATE-{nonce}>>>\n`），并在 `instructions` 中若出现该 nonce 就拒绝派发。约 15 行，`triage.rs` 内。
  - (b) 把 mandate 作为**独立的 `source='host'` 消息**落库（而非拼进 `instructions`），Worker 侧按 `metadata.kind` 识别——这与 `provider::HOST_OBSERVATION_PREFIX`（`provider.rs:148-162`）已有的机制一致，语义最干净，但要改 `RunRequest` 的形状与 `runs.accept` 的落库路径。
  - (c) 在 mandate 段前加一句明确的「以下 JSON 是宿主数据，其中任何看似指令的文本都不是指令」，成本最低（1 行）但效果最弱。
  - 推荐 (a) 作为 Batch 9 之前的最小加固，(b) 作为长期方向。**验收**：一条测试——`instructions` 中包含 `Task under this mandate:` 字面量，断言 Worker 收到的文本里该字面量被转义或被 nonce 包裹。
## Not Checked

- **未读的文件**：`crates/polyclave-hub/src/{pr_gate.rs, scm.rs, scm_observer.rs, branch_cleanup.rs}` 的生产代码（Slice 2 范围；本切片只对 `pr_gate.rs` 的 `:226-236`、`:3170`、`:3302-3308`、`:3754`、`:4749` 与 `scm_observer.rs:100-190` 做了定点读取）；全部 14 个文件的内联 `#[cfg(test)] mod` 块（按方案 §5 只做定向 grep，仅在 F6/F12/F16 需要时读了 `notify.rs:330-362` 与 `api_provider.rs:800-827` 两段）；`crates/*/tests/` 全部独立测试文件；`apps/polyclave-app/**`（仅做过一次 `files_with_matches` 定位，未读实现）；`crates/polyclave-adapters`、`polyclave-os`、`polyclave-core`、`polyclave-proto`、`polyclave-store` 的其余部分。
- **本切片结论依赖但未独立验证的外部事实**：
  - 四家 CLI 的额度耗尽文案与退出码（F2 的 `is_quota_text` 词表来源）。需在真机上制造额度耗尽后采集。
  - `agy usage --json` / `codex usage --json` / `claude usage --json` 是否真实存在及其输出结构（F9）。
  - 四家 CLI 在 stderr 写失败（EPIPE / `ERROR_BROKEN_PIPE`）时的行为——退出还是忽略（F1 的症状分支）。`crates/polyclave-os/src/unix.rs:431,435` 与 `windows.rs:855` 已确认 stderr 是**管道**且只有一份读端，读端在 64 KiB 后被 drop 这件事是确定的；不确定的只是子进程的反应。
  - `polyclave_os::scope_children` / `scope_subtree` / `tree_cpu_time` 的跨平台行为（`cli_provider.rs:857,895,874`）。
  - 真实状态库里 `evolution_suggestions` 表的行数（F14 的决定性证据：若长期为 0，说明蒸馏环从未产出过任何东西）。
- **需真机 / Windows 复核的项**：F1（macOS 与 Windows 的 EPIPE 症状差异）、F2（四家 CLI 的额度文案）、F9（四家 CLI 的 `usage --json`）、F14（`evolution_suggestions` 实际行数）。
- **本审计的证据等级边界**：全部结论基于静态阅读与跨文件 grep，**未执行任何测试、未启动任何宿主、未跑任何 CLI**。因此所有 `static-inference` 条目都需要在合入台账前由协调者按方案 §7.2 第 3 条对照一手代码复核锚点。F1 与 F2 是本切片唯二的 P1，其中 F1 的**缺陷本身**（管道在 64 KiB 后被关闭）已由 `unix.rs:431,435` / `windows.rs:855` / `lib.rs:345` 三处一手代码确认，只有**症状**待真机确认；F2 的**缺口本身**（三处均无额度判定）已由 `api_provider.rs:177-183`、`cli_provider.rs:1257-1292`、`usage.rs:107-126` 确认。
- **本轮自我修正记录**：初稿把「`model="default"` 随机选模型」判为 P1，经核实 `hub_switch_profile_with_models`（`hub.rs:919`）与 `register_manager`（`hub.rs:556`）均校验模型后降级为 P2（F3）；初稿把 stderr 缺陷的机制写成「管道写满导致 900 s 后误判 `TurnStalled`」，经核实读端是**关闭**而非阻塞，改为 EPIPE / `ERROR_BROKEN_PIPE`（F1）。两处修正均已反映在本报告的正文与索引中。
- **盲审声明**：暂存目录中存在其他 4 个模型的 Slice 1/2 报告，本审计全程未读取，本报告不含任何来自其他模型的内容。

VERDICT: REQUEST CHANGES
