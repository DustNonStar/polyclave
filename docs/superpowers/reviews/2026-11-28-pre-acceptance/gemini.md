# Polyclave v5 真机端到端验收前独立盲审报告

## 1. 审查元信息

- **审查模型**：Gemini 4
- **审查基线**：`0b593c7`（`main` 分支最新提交）
- **审查日期**：2026-11-28
- **审查边界**：严格只读盲审，未修改任何源码/测试/配置/已有文档，未执行 `git commit` / `git push`，未读取本目录下其他评审文件，未调用真实 `codex` / `claude` CLI 或访问真实 GitHub，所有结论均直接从源码端到端核实（未采信 `HANDOFF.md` 自检结论）。
- **实际通读的核心文件清单**：
  - 根配置与文档：`Cargo.toml`、`README.md`、`docs/superpowers/research/2026-11-24-t3-probe-results.md`
  - 适配器与 MCP：`crates/polyclave-adapters/src/lib.rs`、`crates/polyclave-adapters/src/codex.rs`、`crates/polyclave-adapters/src/claude.rs`、`crates/polyclave-adapters/src/mcp.rs`、`crates/polyclave-adapters/tests/worker.rs`
  - 核心执行与恢复：`crates/polyclave-core/src/runner.rs`、`crates/polyclave-core/src/stage.rs`、`crates/polyclave-core/src/recovery.rs`、`crates/polyclave-core/src/mirror.rs`、`crates/polyclave-core/src/worktree.rs`、`crates/polyclave-core/src/runs.rs`、`crates/polyclave-core/src/classify.rs`、`crates/polyclave-core/src/scope.rs`
  - Hub、PR Gate 与 SCM：`crates/polyclave-hub/src/pr_gate.rs`、`crates/polyclave-hub/src/publish_origin.rs`、`crates/polyclave-hub/src/scm.rs`、`crates/polyclave-hub/src/scm_observer.rs`、`crates/polyclave-hub/src/cli_provider.rs`、`crates/polyclave-hub/src/api_provider.rs`、`crates/polyclave-hub/src/notify.rs`、`crates/polyclave-hub/src/evolution.rs`
  - OS 监管与存储：`crates/polyclave-os/src/unix.rs`、`crates/polyclave-store/src/schema.sql`、`crates/polyclave-store/src/writer.rs`、`crates/polyclave-store/src/hub.rs`、`crates/polyclave-store/src/attempts.rs`、`crates/polyclave-store/src/stage3.rs`、`crates/polyclave-store/src/test_results.rs`
  - 守护进程路由与鉴权：`bins/polyclaved/src/main.rs`、`bins/polyclaved/src/auth.rs`、`bins/polyclaved/src/routes.rs`、`bins/polyclaved/src/hub_api.rs`、`bins/polyclaved/src/hub_api/http.rs`、`bins/polyclaved/src/hub_api/tools.rs`
  - Tauri 桌面壳与前端：`apps/polyclave-app/src-tauri/tauri.conf.json`、`apps/polyclave-app/src-tauri/build.rs`、`apps/polyclave-app/src-tauri/src/shell.rs`、`apps/polyclave-app/src-tauri/src/keyring.rs`、`apps/polyclave-app/ui-shell/index.html`、`apps/polyclave-app/ui/src/app.ts`、`apps/polyclave-app/ui/src/api/sse.ts`、`apps/polyclave-app/ui/src/api/client.ts`、`apps/polyclave-app/ui/src/state/store.ts`、`apps/polyclave-app/ui/src/views/inspector.ts`、`apps/polyclave-app/ui/src/views/evidence.ts`、`apps/polyclave-app/ui/src/views/settings.ts`、`apps/polyclave-app/ui/src/views/flows.ts`、`apps/polyclave-app/ui/src/views/elements.ts`、`apps/polyclave-app/ui/src/views/qr.ts`、`apps/polyclave-app/ui/tests/restart-reconnect.mjs`、`apps/polyclave-app/ui/tests/pr-gate-approval.mjs`、`apps/polyclave-app/ui/tests/pairing-flow.mjs`、`apps/polyclave-app/ui/tests/approval-card.mjs`

---

## 2. P0 阻断项 / 安全红线问题

### P0-1 [接缝 1 & 3] 返工 Attempt B 的 `commit_and_stage` 完全无视 `attempts.from_sha`，总是回退到 `base_sha` 建索引，按 `paths` 提交时会静默抹除 Attempt A 的文件改动

- **精确位置**：
  - `crates/polyclave-core/src/stage.rs:94-156`（关键在 `:101-114`、`:130-151`）
  - `crates/polyclave-core/src/runs.rs:422-454`（`begin_revision`）、`:771-815`（`HostTools::commit_and_stage`）
  - `crates/polyclave-core/src/worktree.rs:38-127`（`prepare_revision_attempt`）
  - `crates/polyclave-store/src/attempts.rs:31-39`（`attempt_from_sha` 在全仓生产代码中零调用）
  - `bins/polyclaved/src/hub_api.rs:461-482`（`HostWorkerReviseExecutor::revise_pr`）
  - `crates/polyclave-hub/src/pr_gate.rs:1132-1220`（返工回合与推送）
- **完整触发路径**：
  1. Attempt 1 基于 `base_sha`（记为 `B`）修改文件 `a.rs` 和 `b.rs`，通过 `commit_and_stage` 生成已验证提交 `C1`（父提交为 `B`），并由 `pr_gate` 推上 GitHub PR 分支。
  2. 异构 Reviewer 评审返回 `revise`（要求修改 `a.rs`）→ `pr_gate.rs:1139` 调用 `exec.revise_pr` → `hub_api.rs:473` 调用 `runner.schedule_revision` → `runs.rs:422-454` 调用 `begin_revision`：在 `attempts` 表写入 Attempt 2 且记录 `from_sha = Some(C1)`，调用 `worktree.rs:38-127` 创建检出在 `C1` 的 `worktrees/<run>-a2/`，并初始化一个**全新空白裸仓库** `staging/<run>-a2.git`（其中尚无 `refs/heads/agent/<run>/a2`）。
  3. 返工 Worker（Codex / Claude）仅修改 `a.rs`，按提示调用宿主 MCP 工具 `commit_and_stage(message, paths: ["a.rs"])`（或不传 `paths`）。
  4. `RunManager::commit_and_stage`（`runs.rs:771-815`）从未读取 `from_sha`，也未将其传入 `stage.rs`。
  5. `stage.rs:101-114` 查询 `staging/<run>-a2.git` 的 `staging_ref` 得到 `None`，于是 `parent` 无条件落入 `else { &attempt.run.base }`（即 `B`）；随后 `stage.rs:130-135` 执行 `git update-ref HEAD B` 与 `git read-tree HEAD`，把宿主临时索引重置为 `base_sha`。
  6. **后果**：
     - 当 Worker 传入局部 `paths: ["a.rs"]`（返工定点修改的典型行为）时，`stage.rs:144-150` 只执行 `git add --all -- a.rs`，基于 `B` 的树生成提交 `C2`——**Attempt 1 对 `b.rs` 等其余文件的全部改动被静默回滚或删除**，随后 R1 验收通过并覆盖推送到 PR。
     - 即便 Worker 省略 `paths`（`git add --all -- .`），生成的新提交 `C2` 父提交仍是 `B` 而非 `C1`，导致 Attempt 2 在 Git 历史上变成对 `C1` 的非快进重写（丢失 Attempt 1 的提交历史与 GitHub PR 行级评审上下文）。
- **为什么离线单测没拦住**：
  - 全仓检索 `from_sha` / `attempt_from_sha` 显示，`attempt_from_sha` 仅在 `crates/polyclave-store/tests/store.rs:1197-1213` 和 `bins/polyclaved/src/hub_api/tests.rs:1136,1173` 的断言中被调用，从未接入 `stage.rs`。
  - `crates/polyclave-core/tests/worker.rs` 对 `commit_and_stage` 的测试仅覆盖 Attempt 1（`from_sha = None`）；PR Gate 返工测试使用假 Worker 直接造提交或未在 Attempt 2 上走带 `paths` 的宿主 `commit_and_stage`。
- **最小修复方向**：
  - 在 `RunManager::commit_and_stage` 中读取当前 Attempt 的 `from_sha` 并传入 `MirrorManager::commit_and_stage`；当 `staged` 为 `None` 且 `from_sha = Some(prior)` 时，从 `attempt.run.mirror` 拉取上一 Attempt 的 ref、校验 OID 等于 `prior` 且 `base_sha` 为其祖先，将 `parent` 设为 `prior` 而非 `attempt.run.base`（`base_sha..sha` 的 Ticket 路径边界校验保持不变）。

---

### P0-2 [接缝 1] macOS Seatbelt 沙箱同时存在“宿主凭据可读 + 任意 `*:443` 外传”安全红线漏洞，以及阻断真机 Claude Worker 鉴权/TLS 的死路

- **精确位置**：
  - `crates/polyclave-adapters/src/claude.rs:68-96`（Seatbelt SBPL 策略）、`:136-140`、`:163-164`（`--permission-mode bypassPermissions`）、`:213-225`（子进程环境变量）
  - `crates/polyclave-adapters/src/lib.rs:107-109`（`claude_secure_storage_dir`）、`:128-133`（`prepare_isolated_home_from`）、`:214-240`（`base_environment`）
- **完整触发路径**：
  - **安全红线（凭据隔离与沙箱边界被击穿）**：
    1. `claude_worker` 以 `--permission-mode bypassPermissions` 启动 Claude Code（`claude.rs:163-164`），模型可执行任意 shell 命令。
    2. 其 Seatbelt 策略（`claude.rs:84, 87-94`）允许全局 `(allow file-read*)`，仅拒绝 `state_dir` 与 `Keychains`；同时放开无限制的 `(allow mach-lookup)` 与面向公网任意主机的 `(allow network-outbound ... (remote tcp "*:443"))`（与 `codex.rs:24` 明确关闭 `network_access=false` 截然不同）。
    3. 被提示词注入或失控的 Claude Worker 可直接读取宿主用户的 `~/.ssh/id_*`、`~/.codex/auth.json`、`~/.config/gh/hosts.yml`、`~/.aws/credentials`、`~/.netrc`、`~/.git-credentials`，并通过 `*:443` 外传至任意外部 HTTPS 服务器（此外无限制 `mach-lookup` 仍允许访问 `securityd` / 剪贴板等 Mach 服务）。
  - **真机启动阻断（macOS 真实 Claude Code 认证与系统信任库冲突）**：
    1. `claude.rs:68-75, 90` 明确 `(deny file-read* (subpath "/Library/Keychains") (subpath "/System/Library/Keychains") (subpath "<HOME>/Library/Keychains"))`。
    2. 在真实 macOS 上，Claude Code CLI 的 OAuth 登录凭据存储在 macOS 登录钥匙串（`~/Library/Keychains/login.keychain-db`），而非仅 Linux 使用的 `.credentials.json`（`lib.rs:130` 仅链接 `.credentials.json` 与 `skills`，也未链接 `~/.claude.json`）；且 `Security.framework` 校验 TLS 根证书会读取 `/System/Library/Keychains` 与 `/Library/Keychains`。
    3. 同时 `base_environment()`（`lib.rs:214-240`）将 `ANTHROPIC_API_KEY` 剥离，导致开发者既无法走 macOS 登录钥匙串 OAuth，也无法通过 API Key 环境变量兜底，Claude Worker 在真机上缺乏可用认证通路。
- **为什么离线单测没拦住**：
  - `crates/polyclave-adapters/tests/worker.rs:684-779` 仅在 `sandbox-exec` 内执行 `/bin/sh` / `/bin/cat` 验证无法读取 `state_dir` 内的探针文件，从未拉起真实 `claude` CLI，也从未测试读取 `~/.ssh` / `~/.codex/auth.json` 并经 `*:443` 外传，或测试 macOS 钥匙串 OAuth 与 TLS 握手。
- **最小修复方向**：
  - 沙箱侧：在 SBPL 中显式拒绝读取宿主敏感凭据路径（`~/.ssh`、`~/.codex`、`~/.config/gh`、`~/.aws`、`~/.gnupg`、`~/.kube`、`~/.netrc`、`~/.git-credentials` 等），收紧 `mach-lookup` 白名单，并将 `*:443` 外网出站改为仅经宿主受控代理访问 Anthropic API（或收敛至最小受控出口）。
  - 认证侧：为 macOS Claude Worker 设计经过真机验证的凭据供给方式（如宿主侧代理注入或显式放行最小系统只读 CA 证书存储并避免直接暴露用户登录钥匙串），并补齐真实 `claude -p` 探针验收。

---

### P0-3 [接缝 1 & 3] CLI Hub 两条路径（Codex / Claude）均无法驱动主链路 MCP 工具，且前端既无入口发起 PR Gate 也无入口配置默认异构 Reviewer

- **精确位置**：
  - `crates/polyclave-hub/src/cli_provider.rs:30-36`（`CENTRAL_TOOLS` 白名单）、`:54-65`（Codex CLI Hub `-c` 参数）、`:116-126`（Claude CLI Hub `--allowedTools`）
  - 对比：`crates/polyclave-adapters/src/codex.rs:28`、`docs/superpowers/research/2026-11-24-t3-probe-results.md:138-139`
  - `bins/polyclaved/src/hub_api/tools.rs:643-658`（Hub MCP 已声明 `run_pr_gate`）
  - `bins/polyclaved/src/routes.rs:290-294`（新注册项目默认绑定 `builtin-hub` 即 `codex_cli`）
  - `apps/polyclave-app/ui/src/views/inspector.ts:326-398`（`prGatesSection`）、`:400-496`（`Runs` 视图）
  - `bins/polyclaved/src/hub_api.rs:967-1005, 1167-1169`（`resolve_default_reviewers` 仅查 `role='manager'` 会话）与 `bins/polyclaved/src/hub_api/http.rs:89`（`/sessions/{id}/manager` 在 UI 零引用）
- **完整触发路径**：
  1. **Codex CLI Hub 全部 MCP 工具调用必败**：新注册项目默认使用 `codex_cli` 作为 Hub（`routes.rs:290-294`）。`cli_provider.rs:54-65` 为 Codex Hub 配置了 `approval_policy="never"` 和 `mcp_servers.host.required=true`，却**遗漏了 `mcp_servers.host.default_tools_approval_mode="approve"`**（Worker 侧 `codex.rs:28` 已显式配置，且本仓 `t3-probe-results.md:138-139` 实测证明真实 Codex CLI 缺此项时所有 MCP 工具调用均报错 `MCP tool call requires approval, but approval policy is never`）。结果 Codex Hub 无法调用 `create_or_update_ticket`、`dispatch_task`、`run_pr_gate` 及全部读仓工具。
  2. **切换为 Claude CLI Hub 仍无法调用 `run_pr_gate`**：`cli_provider.rs:30-36, 116-126` 构造 Claude Hub 的 `--allowedTools` 时，仅纳入 `HUB_TOOLS` + `CENTRAL_TOOLS`，而 `CENTRAL_TOOLS` 中只有 `create_or_update_ticket`、`dispatch_task`、`memory_commit`、`memory_supersede`、`memory_archive`，**完全遗漏 `run_pr_gate`（以及 `start_council`、`dispatch_remote`）**。由于 Claude Hub 以无交互 `-p` 运行且无 `bypassPermissions`，真实 Claude CLI 会直接拒绝调用 `mcp__host__run_pr_gate`。
  3. **UI 与默认 Reviewer 同样是死路**：
     - 前端 `Runs` 视图（`inspector.ts:400-496`）和 `Topology` 视图没有任何按钮可以对已完成的 Run 首次触发 `POST /api/pr-gates/{run_id}/run`；`PR Gates` 子页中的 `Run PR Gate` 按钮（`inspector.ts:380`）只有在 `S.prGates` 非空时才渲染（且点击后会再次 `create_pr_gate` 插入重复记录，见 `pr_gate.rs:773`）。
     - 即使通过 HTTP 触发 `POST /api/pr-gates/{run_id}/run`（不手填 `reviewers`），`hub_api.rs:1167-1169` 调用 `resolve_default_reviewers` 仅从 `sessions WHERE role='manager' AND repo_cwd=?1` 读取 Reviewer；但整个前端（`apps/polyclave-app/ui/src/`）没有任何 UI 调用 `POST /api/sessions/{id}/manager`，导致新装环境 `reviewers` 必为空数组，被 `pr_gate.rs:762-764` 直接以 `Error::Policy` 拒绝。
- **为什么离线单测没拦住**：
  - CLI Hub 单测全部使用 `polyclave-fake-agent`，假脚本不校验 Codex 的 `-c` 工具审批策略，也不执行 Claude 的 `--allowedTools` 拦截。
  - PR Gate 单测通过 `hub.set_default_reviewers(...)` 注入测试 Reviewer 并直接调 Rust 函数或构造完整 JSON 的 HTTP 请求，绕过了 CLI Hub 工具白名单与真实 UI 入口。
- **最小修复方向**：
  - 在 `crates/polyclave-hub/src/cli_provider.rs:54-63` 为 Codex Hub 补齐 `"mcp_servers.host.default_tools_approval_mode=\"approve\""`；
  - 在 `crates/polyclave-hub/src/cli_provider.rs:30-36` 将 `"run_pr_gate"`（按需含 `"start_council"` / `"dispatch_remote"`）加入 `CENTRAL_TOOLS`；
  - 在前端已 R1 验证完成的 Run 卡片中提供发起 PR Gate 的入口（可指定 `repo_slug` / 异构 Reviewer），并提供配置项目 Manager/Reviewer 或按异构策略自动回退默认 Reviewer 的能力。

---

### P0-4 [接缝 3] 真实 GitHub 上 Reviewer 已提交 `APPROVE` 后，人类批准触发 `enablePullRequestAutoMerge` 在 `clean` 状态下会被 GitHub GraphQL 拒绝，且失败后 Gate 永久卡死在 `approved`

- **精确位置**：
  - `crates/polyclave-hub/src/pr_gate.rs:1066-1082`（Reviewer 提交 GitHub `APPROVE`）、`:1247-1302`（`approve_pr_gate`）、`:1305-1369`（`arm_and_enable`）、`:736-745`（`remote_answer_is_definite`）
  - `crates/polyclave-hub/src/scm.rs:465-495`（`preflight_repo` 要求 `required_approving_review_count >= 1`）、`:608-640`（`enable_auto_merge`）
  - `bins/polyclaved/src/hub_api/http.rs:584-597`（`map_page_err`）、`:619-641`（`POST /api/pr-gates/{id}/approve`）
- **完整触发路径**：
  1. 异构 Reviewer 对返工后的精确 SHA 评审通过后，`pr_gate.rs:1066-1082` 使用 `reviewer_token` 向真实 GitHub 提交了一个真实的 `APPROVE` Review，随后 Gate 进入 `awaiting_human_approval`。
  2. 开发者在手机端检查 diff 与同 SHA 测试结果时，CI 检查已经全绿（或目标仓库未配置必需状态检查、仅按 `preflight_repo` 要求配置了 1 个必需审批）。此时 `reviewer_token` 已经满足了 1 个审批条件，该 PR 在 GitHub 上处于 `mergeable_state = "clean"`（已可直接合并状态）。
  3. 开发者在手机端点击 `Approve <sha>` → `POST /api/pr-gates/{id}/approve`。
  4. `approve_pr_gate`（`pr_gate.rs:1260`）先将数据库状态从 `awaiting_human_approval` 改为 `approved`，随后 `arm_and_enable`（`pr_gate.rs:1336`）无条件调用 GitHub GraphQL `enablePullRequestAutoMerge`。
  5. **真实 GitHub API 规定：对已经处于 `clean`（可直接合并）状态的 PR 调用 `enablePullRequestAutoMerge` 会直接返回 GraphQL 错误（`"Pull request is in clean status"`）**。
  6. `ScmError::GraphQl` 使 `remote_answer_is_definite`（`pr_gate.rs:740`）返回 `true`，触发 `pr_gate.rs:1347-1349` 执行 `disarm_auto_merge(&armed.id, PrGateStatus::Approved)`——注意这里把状态留在 `Approved` 而不是像 `:1278` 那样回退到 `AwaitingHumanApproval`！
  7. 同时 `map_page_err`（`http.rs:584-597`）将 GraphQL 错误映射成的 `Error::Http` 吞为无诊断信息的 `500 Internal Server Error ("Host operation failed")`。前端刷新后因状态已变成 `approved` 而移除 `Approve <sha>` 按钮，GitHub PR 既未启用 auto-merge 也未合并，且人类无法重试。
- **为什么离线单测没拦住**：
  - `pr_gate.rs` 与 `scm.rs` 中的假 GitHub 实现对 `enable_auto_merge` 一律返回 `Ok(())`，完全没有模拟真实 GitHub 在 `clean` 状态下拒绝 `enablePullRequestAutoMerge` 的约束；前端 `tests/pr-gate-approval.mjs` 直接 mock 了 `/api/pr-gates/g1/approve` 响应。
- **最小修复方向**：
  - 在 `approve_pr_gate` 校验 `pr_state.head_sha == expected_head_sha` 之后：若 `pr_state.mergeable_state == Some("clean")`（或 `enablePullRequestAutoMerge` 返回 PR 已 clean 的明确错误），改为执行带 `expectedHeadOid` 与 `SQUASH` 的 `mergePullRequest`（或仅在 AI 评审阶段发 `COMMENT`，由人类批准后再提交审批/合并）；
  - 当 `arm_and_enable` 收到确定性远端拒绝且既未 arm 也未合并时，将 `pr_gates.status` 回滚到 `AwaitingHumanApproval` 而非卡死在 `Approved`，并向前端透出可读错误原因（避免统一 500）。

---

### P0-5 [接缝 4] 手机端审批主面缺失同 SHA 测试结果与未决项，且 `awaiting_human_approval` 被排除在“Needs you”入口和私密唤醒之外

- **精确位置**：
  - `apps/polyclave-app/ui/src/state/store.ts:62-63`（`attentionPrGates` 仅筛选 `scope_violation | escalated | failed`，漏掉 `awaiting_human_approval`）
  - `apps/polyclave-app/ui/src/app.ts:174-182`（顶部 `#needs-you` 跳转逻辑）
  - `apps/polyclave-app/ui/src/views/inspector.ts:39, 173`（Review / PR Gates 角标计数）、`:326-398`（`prGatesSection` 审批卡片）、`:400-496`（`Runs` 子页）
  - `crates/polyclave-hub/src/notify.rs:173`（仅匹配 `("pr_gate", "failed" | "blocked")`，既漏掉 `"awaiting_human_approval"` / `"escalated"`，又写了不存在的 `"blocked"`）
  - `apps/polyclave-app/src-tauri/src/shell.rs:272-279`（桌面托盘通知轮询同样未检查 `/api/pr-gates`）
- **完整触发路径**：
  1. 返工 Attempt B 经异构 Reviewer 通过后，PR Gate 写入 `status = "awaiting_human_approval"`。
  2. 私密唤醒调度器调用 `classify_attention_change`（`notify.rs:173`），因未匹配 `"awaiting_human_approval"`，手机端不会收到任何唤醒通知。
  3. 开发者通过 Tailscale Serve 在 375px 手机打开页面：顶部 `Needs you` 计数（`store.ts:63`）为 `0`，点击 `Needs you` 提示 `"Nothing needs your review right now"`（`app.ts:181`）；`Review` 标签与 `PR Gates` 子标签角标均不显示（`inspector.ts:39, 173`）。
  4. 即便开发者手动切换 `Inspect → Review → PR Gates`，该页面展示的审批卡片（`inspector.ts:345-397`）只渲染了 `base..head` diff 与 `Approve <sha>` 按钮：**完全没有拉取或展示对应 Run 的同 SHA 测试结果（`evidence.test_results`）与未决项（`evidence.receipt_not_done`）**！此外当 diff 超过 64 KB 被截断时，`inspector.ts:321` 提示用户 `"open the PR on GitHub to read it"`，但整张卡片未把 `active.pr_url` 渲染为可点击链接。
  5. 同 SHA 测试与未决项仅存在于另一个割裂的 `Runs` 子页（`inspector.ts:429-430`），该页既无 patch diff 也无 PR Gate 批准按钮，且受当前选中项目过滤（`visibleRuns()`），导致手机端无法在单页围绕同一个精确 SHA 完成“看 diff + 看同 SHA 测试 + 看未决项 → 显式批准”的验收闭环。
- **为什么离线单测没拦住**：
  - `apps/polyclave-app/ui/tests/approval-card.mjs` 只在 `Runs` 子页验证 `evidenceCard`，不测 `PR Gates`；
  - `apps/polyclave-app/ui/tests/pr-gate-approval.mjs` 直接手动点击 `PR Gates` 子页（未点击 `#needs-you`、未断言角标），也未断言该审批卡片包含同 SHA 测试结果或未决项；
  - `notify.rs` 单测只覆盖 `run/needs_review`、`council/awaiting_user` 及 SCM 观察事件，未覆盖 `pr_gate/awaiting_human_approval`。
- **最小修复方向**：
  - 将 `'awaiting_human_approval'` 加入 `store.ts:62` 的 `attentionPrGates()`，并让 `#needs-you` 与 `prGatesSection` 默认优先聚焦待批准的 Gate；
  - 在 `inspector.ts:345-386` 的 `prGatesSection` 审批区中，拉取对应 `active.run_id` 的 `RunDetail` 并直接嵌入绑定到 `active.head_sha` 的同 SHA 测试结果与 `receipt_not_done` 未决项（且确保与 `active.head_sha` 精确匹配），同时渲染 `active.pr_url` 外链；
  - 在 `notify.rs:173` 将匹配条件改为 `("pr_gate", "awaiting_human_approval" | "escalated" | "scope_violation" | "failed")`。

---

## 3. P1 严重体验 / 边界风险

### P1-1 [接缝 2] 重启恢复存在前端三重一致性缺口：手机长效令牌重连后 `S.live` 永久残留、二次重启未捕获 `Unauthorized` 杀死 SSE、守护进程宕机期间状态栏谎报“已连接”

- **精确位置**：
  - `apps/polyclave-app/ui/src/app.ts:90-113`（`sync()` 不清理 `S.live`）、`:245-262`（`recoverAuth`）、`:277-279`（重连后的第二次 `follow()` 未挂载 `.catch`）
  - `apps/polyclave-app/ui/src/api/sse.ts:84-134`（`follow()` 吞掉非 401 断连/重连事件，无状态回调）
  - `bins/polyclaved/src/routes.rs:385-442`（`/api/events` 对有效 `Last-Event-ID` 仅重放 `event: change`，不发 `resync_required` 或 `agent.finished`）
- **完整触发路径**：
  1. **手机端（或任何已配对设备令牌）中途重启残留流式态**：已配对手机使用的是 SQLite 持久化 `device_token`（重启后依然有效，不会触发 401）。`polyclaved` 在任务流式输出中途被杀并重启后，启动恢复向 `change_log` 追加了更高 `seq` 的状态行。手机端 `follow()` 遭遇连接 EOF 后携带 `Last-Event-ID: <旧 seq>` 重连成功，服务端判定旧游标仍有效，只下发 `event: change`（既无 401，也无 `resync_required`，也无 `agent.finished`）。前端收到 `change` 后仅调用 `sync()`，而 `sync()` 从未清理 `S.live`，导致崩溃前的半截流式输出、“Thinking”动画和“Stop turn”按钮一直卡死在屏幕上直到手工刷新页面。
  2. **桌面端二次重启永久丧失实时同步**：首次重启触发 401 → `app.ts:277` 捕获并调用 `recoverAuth()` → `app.ts:278` 启动新一次 `void follow(S.connection!, frame, stop.signal)` 时**没有再绑定 `.catch(...)`**。若守护进程再次重启，新的 `Unauthorized` 变成未捕获 Promise Rejection，SSE 永久停止；同时用户主动点击操作（`api.send` / `api.approvePrGate` 等）遇到 401 时也只走 `act.problem` 弹错，不会触发 `recoverAuth()`。
  3. **宕机期间在线状态失真**：`polyclaved` 被杀到重新拉起的空窗期内，`follow()` 在 `sse.ts:124-132` 静默捕获网络异常并指数退避重试，但 `S.online` 始终保持 `true`，状态栏继续显示 `"Local daemon connected"`。
- **为什么离线单测没拦住**：
  - `apps/polyclave-app/ui/tests/restart-reconnect.mjs` 仅模拟了桌面端 loopback token 轮换**一次**（恰好触发首次 401 → `recoverAuth()` 清空 `S.live`），未测试跨重启有效的 `device_token`、未测试连续两次重启、也未断言进程宕机空窗期的断连状态。
- **最小修复方向**：
  - 在 `app.ts` 中封装循环/递归的 `startFollow()` 持续处理 `Unauthorized`（并在全局 API 调用遇到 `Unauthorized` 时复用 `recoverAuth()`）；
  - 为 `follow()` 增加 `onDisconnect` / `onReconnect` 回调：断连时置 `S.online = false` 并更新状态栏；每次 SSE 重新建连后无条件清空 `S.live` 并执行一次完整 `sync()`。

---

### P1-2 [接缝 2 & 3] 真实 GitHub 仓库规则、分页上限与异构 Reviewer / PR Gate 恢复边界脆弱

- **精确位置**：
  - `crates/polyclave-hub/src/scm.rs:429-495`（`preflight_repo` 仅查经典 `/branches/{base}/protection` 且依赖 `/user`）、`:711-712, 756-773`（`comments` 与 `reviews` 未分页）
  - `bins/polyclaved/src/hub_api.rs:187-228`（`OneShotCliModelProvider` 未清理环境、Codex 缺 `--skip-git-repo-check` 与 `approval_policy="never"`、未传 `--json-schema` / `--output-schema`）、`:276-296`（`parse_review_outcome` 严格全文 `serde_json::from_str`）
  - `crates/polyclave-hub/src/pr_gate.rs:773`（每次重跑均新建重复 `pr_gates` 行）、`:1028-1064`（Reviewer 异常或中途重启导致 Gate 永久卡在 `reviewing`）
  - `crates/polyclave-core/src/runner.rs:167, 267-272`（`schedule_revision` 用 `TurnMode::WorkerChat`，被排除在 2 轮自动纠正闭环外）
- **完整触发路径**：
  1. **Rulesets 与 Fine-Grained PAT 拦截 preflight**：若真机验收仓库使用 GitHub 现代 **Rulesets** 而非旧版 Classic Branch Protection，`GET /repos/{o}/{r}/branches/{base}/protection`（`scm.rs:465-468`）返回 404 → `preflight` 必判未受保护并标记 Gate `failed`；若使用 Fine-Grained PAT 且未授予 `Administration: Read`，返回 403 直接报错；若使用 GitHub App installation token，`GET /user`（`scm.rs:429-446`）也会失败。
  2. **>30 条评论或评审后 SCM Observer 静默失明**：`scm.rs:756-773` 拉取 `issues/{pr}/comments` 和 `pulls/{pr}/reviews` 时未传 `per_page` 与分页逻辑，GitHub 默认仅按旧到新返回前 30 条。长周期 PR 超过 30 条后，新的人类评审与评论永远无法进入 `ScmObserver`。
  3. **Reviewer 输出含寒暄文本或中途重启导致 PR Gate 永久卡在 `reviewing`**：`OneShotCliModelProvider`（`hub_api.rs:187-228`）未采用本仓已验证可用的 `--json-schema` / `--output-schema`（见 `t3-probe-results.md:109-110`），且把多段 `agent_message` 直接拼接后走严格全文 `serde_json::from_str`（`hub_api.rs:245, 284`）。真实模型只要在 JSON 前后多输出一句说明，就会触发 `Error::Protocol` 中断 `run_pr_gate`，而 `pr_gates.status` 已被提前置为 `reviewing`（`pr_gate.rs:1030`）且未在错误分支回写失败/升级状态；同理，若 `polyclaved` 在 `run_pr_gate` 执行期间重启，启动恢复（`main.rs:82-97`）只处理 `reconcile_auto_merge`，完全不恢复卡在 `reviewing` 的 Gate。点击前端 `Run PR Gate` 重试时，`pr_gate.rs:773` 又会插入一条全新的重复 `pr_gates` 行。
  4. **返工回合丧失自动纠正机会**：`schedule_revision`（`runner.rs:167`）复用 `TurnMode::WorkerChat`，导致 `runner.rs:268-271` 跳过 2 轮缺失回执自动纠正——返工 Worker 只要有一次忘调 `submit_result`，就会立刻升级 `revise_unverified`。
- **为什么离线单测没拦住**：
  - 假 GitHub 服务器固定返回经典 `/protection` 且评论/评审条目数极少；假 Reviewer 严格只打印裸 JSON；单测未模拟 `run_pr_gate` 途中守护进程重启。
- **最小修复方向**：
  - `preflight_repo` 增加 `/repos/{o}/{r}/rules/branches/{base}` 回退查询；为 `comments` 和 `reviews` 补齐 `per_page=100` 分页循环；
  - Reviewer CLI 启用 `base_environment()`（避免继承污染的 `ANTHROPIC_API_KEY`）、为 Codex 补齐 `--skip-git-repo-check` 与 `-c approval_policy="never"`、启用 `--output-schema` / `--json-schema`（或提取首个合法 JSON 对象）；
  - `run_pr_gate` 异常退出与守护进程启动恢复均将滞留的 `reviewing` Gate 转为 `escalated`/`failed`，并允许就地续跑而非插入重复记录；将 `schedule_revision` 纳入自动纠正范围。

---

### P1-3 [接缝 4] 手机端每次 `sync()` 触发 15+ 次串行 SQLite `FULL`-fsync 写放大，且 Tailscale Serve 代理对 `Host` 头的改写会导致全量写接口 403

- **精确位置**：
  - `bins/polyclaved/src/auth.rs:39-52, 78-148`（每请求执行 `verify_device_token` 及 `Origin` vs `Host` 校验）
  - `bins/polyclaved/src/routes.rs:330-366`（`exchange_pairing` 的 `Host`/`Origin` 校验）
  - `crates/polyclave-store/src/stage3.rs:301-332`（`verify_device_token` 使用 `self.write(...)` 更新 `last_seen_at`）
  - `crates/polyclave-store/src/writer.rs:58`（单写者线程 + `PRAGMA synchronous=FULL`）
  - `apps/polyclave-app/ui/src/app.ts:90-108`（每次 `change` 事件触发 15–17 个并发请求）
- **完整触发路径**：
  1. **单写者 SQLite 写放大**：手机端每次收到 SSE `change` 事件就会触发 `sync()`（`app.ts:92-105`），并行发起 15–17 个 `GET /api/*` 请求。由于 `auth.rs:121-127` 对每个携带 `Tailscale-User-Login` 的请求都调用 `Store::verify_device_token`，而 `stage3.rs:308, 326-329` 在**单写者通道**中执行 `UPDATE paired_devices SET last_seen_at=?1` 并配合 `PRAGMA synchronous=FULL`（`writer.rs:58`）逐笔落盘 fsync，手机端单次刷新就会把 15–17 个同步磁盘 fsync 塞入与 Worker 写回执/Hub 落库共享的同一条串行写队列，在活跃任务期极易引发明显卡顿甚至 5s `busy_timeout`。
  2. **反向代理 `Host` 改写即全量 403**：`auth.rs:49, 80-88` 与 `routes.rs:330-366` 要求浏览器的 `Origin: https://<tailnet>` 必须与收到的原始 `Host` 头完全一致，既不读 `X-Forwarded-Host` 也不结合已配置的 `POLYCLAVE_TAILSCALE_ORIGIN`。如果真机 Tailscale Serve 版本或自定义反向代理在转发至 `127.0.0.1:4310` 时将 `Host` 改写为 `127.0.0.1:4310`（同时保留了 `Tailscale-User-Login` 和 `Origin: https://<tailnet>`），`same_https_origin` 将返回 `false`，导致手机端 `POST /api/pairing/exchange` 与 `POST /api/pr-gates/{id}/approve` 全部 403。
- **为什么离线单测没拦住**：
  - `tests/pairing-flow.mjs` 运行在 Node mock 服务上而非真实 Rust `polyclaved` + SQLite；Rust 鉴权单测手工构造 `Host: <tailnet>` 请求头且为低并发单请求，未在活跃写入负载下压测单写者队列。
- **最小修复方向**：
  - 将 `verify_device_token` 改为 `self.read(...)` 只读校验，并在内存中按设备节流（如每 60 秒最多异步更新一次 `last_seen_at`）；
  - 在 `auth.rs` / `routes.rs` 中，当存在 `Tailscale-User-Login` 且已配置 `POLYCLAVE_TAILSCALE_ORIGIN` 时，明确允许 `Origin` 匹配 `POLYCLAVE_TAILSCALE_ORIGIN`（即便反代将内部 `Host` 改写为 loopback，仍严格保持同源 + 单 `Origin` + `Tailscale-User-Login` 校验）。

---

### P1-4 [接缝 5] 从零启动与桌面壳存在多处真机配置/UI 死路：Tauri CSP 拦截内联样式、GitHub 钥匙串与 `POLYCLAVE_TAILSCALE_ORIGIN` 缺少入口与文档、UI 派单与路径注册预设即报错

- **精确位置**：
  - `apps/polyclave-app/src-tauri/tauri.conf.json:11`（`style-src 'self'` 缺失 `'unsafe-inline'`，与 `bins/polyclaved/src/routes.rs:69` 不一致）、`apps/polyclave-app/ui/src/views/elements.ts:20`、`apps/polyclave-app/ui/src/views/settings.ts:21,31,53,60,70,99,112,120,122,134,137,143`、`apps/polyclave-app/ui/src/views/inspector.ts:82`
  - `apps/polyclave-app/src-tauri/build.rs:6-12` 与 `apps/polyclave-app/ui-shell/index.html:1-3`
  - `README.md:52-76`、`bins/polyclaved/src/main.rs:97`、`bins/polyclaved/src/hub_api.rs:652, 725-751`、`apps/polyclave-app/src-tauri/src/keyring.rs:11-31`、`apps/polyclave-app/ui/src/views/settings.ts:92-95`
  - `apps/polyclave-app/ui/src/views/inspector.ts:98`、`apps/polyclave-app/ui/src/views/flows.ts:72-96, 130`、`crates/polyclave-core/src/runs.rs:165-171, 237-253`、`bins/polyclaved/src/routes.rs:286`
- **完整触发路径**：
  1. **Tauri WKWebView CSP 拦截内联 `style` 赋值**：`elements.ts:20` 对 `style` 属性执行 `node['style'] = '...'`（即写 `style.cssText` / 内联 `style` 属性），在 `settings.ts`（包括二维码容器、设备列表、密钥卡片的 `display:grid` 与 `overflow-wrap:anywhere`）及 `inspector.ts:82`（Worker 进度条 `--value`）中广泛使用。HTTP 服务 `routes.rs:69` 放行了 `style-src 'self' 'unsafe-inline'`，但 `tauri.conf.json:11` 仅配置 `style-src 'self'`，在真实 macOS WKWebView 中会拦截这些内联样式导致设置面板与进度条布局错乱。此外若先执行 `cargo build` 再执行 `npm run build`，`build.rs:6-12` 会把桌面壳静默编译成仅含一行文字的 `ui-shell/index.html`。
  2. **GitHub 钥匙串与 `POLYCLAVE_TAILSCALE_ORIGIN` 从零配置受阻**：`README.md:54-58` 声称 `polyclaved` 只读两个环境变量，完全未提 `POLYCLAVE_TAILSCALE_ORIGIN`（不配则配对二维码不可用），也未给出写入 macOS 钥匙串 `Polyclave.GitHub`（`bot_token` / `reviewer_token`）的命令；Tauri 桌面端 `Settings → Provider keys`（`settings.ts:92-95`、`keyring.rs:11-31`）没有保存 GitHub 双 Token 的输入框或命令；且 `main.rs:97` 仅在启动时静默读取一次钥匙串（失败既不报错也不支持运行时重载），写入后必须重启守护进程才能激活 PR Gate 与 SCM Observer。
  3. **首次上手 UI 两个明显死路**：(a) `Register project` 输入框占位符示例为 `~/Developer/project`（`flows.ts:130`），但后端 `routes.rs:286` 直接调 `canonical_real_path` 不展开 `~`，按示例填写必报 400 `"invalid repository path"`；(b) `Topology` 面板顶部的 `"Dispatch Worker"` 按钮（`inspector.ts:98`）固定传 `ticket_id: null`，但后端 `runs.rs:165-171, 237-253` 对 `codex` / `claude` 强制要求带 `allowed_paths` 的 Ticket，点击提交必报 400。
- **为什么离线单测没拦住**：
  - 所有 UI 浏览器测试都在 Chromium 下走 `routes.rs`（含 `'unsafe-inline'`）或 mock HTTP，从未启动真实 Tauri WKWebView；注册和派单单测分别使用绝对路径和预先创建的 Ticket。
- **最小修复方向**：
  - 将 `settings.ts` / `inspector.ts` 的内联 `style:` 迁入 CSS 类（或先对齐 `tauri.conf.json:11` 与 `routes.rs:69` 的 `style-src`）；
  - 在 `keyring.rs` 与 `settings.ts` 补齐 `Polyclave.GitHub` 双 Token 配置并支持热启动 `ScmObserver`，在 `README.md` 补全 `POLYCLAVE_TAILSCALE_ORIGIN`、钥匙串与 Manager/Reviewer 初始化说明；
  - `Register project` 展开前导 `~/`（或将占位符改为绝对路径），`Topology` 的无 Ticket `Dispatch Worker` 入口改为选择/创建 Ticket 后再派发。

---

## 4. 必须靠真机验证才能确认的假设清单

1. **真实 `codex` CLI 在 `workspace-write` 无外网沙箱与 `isolated-homes` 下的回环 MCP 穿透与认证**
   - **待验证假设**：在真实 Mac 上，`codex exec` 在 `sandbox_mode="workspace-write"`、`sandbox_workspace_write.network_access=false` 且 `CODEX_HOME=<state_dir>/isolated-homes/codex`（仅符号链接 `auth.json` 和 `skills`）条件下，既能读取 `auth.json` 调用远端模型，又能不受沙箱阻断地访问本机随机端口 `http://127.0.0.1:<port>/mcp` 完成 `commit_and_stage` 与 `submit_result`。
   - **真机操作动作**：用单个受限 Ticket 派发真实 `codex` Worker 修改一个测试文件并提交，观察完整 stdout 事件流与宿主 MCP 调用记录。
   - **预期结果**：Codex 正常推理、调用宿主 `commit_and_stage` 与 `submit_result`，Run 进入 `done` 且本地镜像存在带 `Run-Id` trailer 的提交。
   - **失败信号**：Codex 报认证失败、MCP 连接 `127.0.0.1:<port>` 被沙箱拦截（`EPERM` / connection refused），或忽略 MCP 转而尝试直接调用 shell `git commit/push`。

2. **真实 macOS 上 `polyclaved` 中途 `SIGKILL` 后的子进程组收割与 R1 恢复判定**
   - **待验证假设**：真实 `codex`/`claude` 及其派生的测试子进程在宿主 `polyclaved` 被 `kill -9` 后，控制管道 EOF 守卫（`crates/polyclave-os/src/unix.rs:155-177`）能在 2 秒内终结整个进程组；重启后 `TurnRunner::recover()` 正确识别 `WriterCheck::Possible`，既不产生继续修改工作树的孤儿进程，也不误标未完成任务为 `done`。
   - **真机操作动作**：派发一个会持续 15–30 秒的真实 Worker 任务（例如包含编译或测试命令），在运行中途对 `polyclaved` 执行 `kill -9`，等待 3 秒后检查 `ps` 进程树，再重启 `polyclaved` 观察恢复状态。
   - **预期结果**：`ps` 中无残留 Worker/子进程；重启后 SQLite 与前端准确显示 Run 为 `interrupted` 或 `needs_review`（依据是否已有 staging 提交与回执），无静默误判为 `done`。
   - **失败信号**：`ps` 仍可见孤儿进程在写工作树；或重启后 `exclude_old_supervisor` 报错导致 `polyclaved` 启动失败；或 Run 永久停留在 `running`。

3. **真实 GitHub HTTPS 一次性 Credential Helper 推送与双账号权限矩阵**
   - **待验证假设**：`GitMirrorPusher` 通过内联 shell `credential.helper`（`crates/polyclave-hub/src/pr_gate.rs:218, 323-329`）携带钥匙串 `Polyclave.GitHub/bot_token` 执行 `git ls-remote` / `git fetch` / `git push --force-with-lease` 访问真实 `https://github.com/<owner>/<repo>.git` 时，能绕开 macOS 系统 `osxkeychain` 干扰完成推送；且两个独立 GitHub 账号（`bot_token` + `reviewer_token`）能完整走通开 PR、异构评审 `REQUEST_CHANGES` → 返工推送 → `APPROVE` → 人类批准合并。
   - **真机操作动作**：在一个真实私密测试仓库（已开启 squash merge、auto-merge 与分支保护）中配置双账号 Token，执行一次先触发 `revise`、返工后再 `approve` 并经人类批准的完整 PR Gate 流程。
   - **预期结果**：Git 推送不弹出交互密码提示、不泄露 Token 到 stderr/日志；GitHub PR 出现带 `[agent-reviewer · …]` 标记的 `REQUEST_CHANGES` 与第二轮 `APPROVE`；人类批准后 PR 按精确 SHA 合并（或挂上 auto-merge）。
   - **失败信号**：`git push` 因 `credential.helper` 兼容性/特殊字符/PAT 权限不足报 `Error::Transport`；或 GitHub API 对 `bot_token`/`reviewer_token` 返回 403/422；或 `ScmObserver` 未将远端 CI check-run 写入精确 SHA 的 `test_results`。

4. **真实 Tailscale Serve 转发头与真实手机（iOS Safari / Android Chrome）扫码配对与 375px 操作**
   - **待验证假设**：在真机 Mac 执行 `tailscale serve --bg 4310` 并以 `POLYCLAVE_TAILSCALE_ORIGIN=https://<node>.<tailnet>.ts.net` 启动 `polyclaved` 后，真实手机扫码打开 `/#pair=<secret>` 时，Tailscale Serve 透传的 `Host` 头与 `Origin` 一致且附带 `Tailscale-User-Login`，前端成功换取持久设备令牌并从地址栏擦除 `#pair=`，且在 375px 真机视口下 diff、展开卡片与批准按钮无横向溢出或点击遮挡。
   - **真机操作动作**：在桌面端生成 10 分钟二维码，用真机手机相机扫描进入页面，检查地址栏、刷新页面验证免重扫重连，并在手机上查看 PR diff 并点击批准按钮。
   - **预期结果**：首次进入自动完成 `/api/pairing/exchange`（HTTP 200），地址栏不含 `#pair=`，设置页设备列表出现绑定真实 Tailscale 身份的活跃设备；手机端刷新后直接恢复连接，批准请求正常提交。
   - **失败信号**：`/api/pairing/exchange` 返回 403（`Host` 与 `Origin` 不一致或缺失 `Tailscale-User-Login`）；或手机浏览器拦截/丢失 `localStorage` 导致刷新掉线；或真机 375px 下 diff / 按钮横向裁切。

5. **macOS 登录钥匙串 ACL 授权弹窗与 Tauri 桌面壳伴生进程启动行为**
   - **待验证假设**：开发构建的 `target/debug/polyclave-app` 与同目录 `polyclaved` 在真机 macOS 上启动时，WKWebView 能正常调用 `local_connection` 拉起/附着 `polyclaved`，且 `polyclaved` 读取 macOS Keychain `Polyclave.GitHub` 时不会因未签名二进制权限变更触发静默拒绝或卡死启动线程。
   - **真机操作动作**：先确保 `polyclaved` 未运行，启动桌面端 `polyclave-app`，观察伴生进程拉起、钥匙串访问授权（如有）、桌面通知以及关闭窗口后后台保活行为。
   - **预期结果**：6 秒内完成连接并渲染完整 UI，`ScmObserver` 正常加载双 Token，关闭窗口后托盘常驻且 `polyclaved` 继续运行。
   - **失败信号**：`shell.rs:133` 报 6s 超时；或系统 Keychain 拒绝读取导致 `try_start_scm_observer_from_keychain` 静默跳过；或 WKWebView 控制台出现 CSP 拒绝内联样式错误。

---

## 5. 安全阀：暂停模块高危安全漏洞

### 安全阀-1 [Teach-Once Skills — 隔离边界逃逸] `sync_skill_to_isolated_homes` 沿符号链接直接改写用户全局 `~/.codex/skills`、`~/.claude/skills` 等目录

- **精确位置**：
  - `crates/polyclave-adapters/src/lib.rs:128-174`（`prepare_isolated_home_from` → `sync_isolated_entry` → `prepare_isolated_link`）
  - `crates/polyclave-os/src/unix.rs:139-141`（`std::os::unix::fs::symlink(source, destination)`）
  - `crates/polyclave-hub/src/evolution.rs:108-143`（`sync_skill_to_isolated_homes`）
  - `bins/polyclaved/src/hub_api/http.rs:1054-1086`（`POST /api/skills` 与 `POST /api/skills/{id}/rollback`）
- **利用 / 破坏路径**：
  1. 任意一次 Worker 或 CLI Hub 运行都会调用 `prepare_isolated_home`，将 `<state_dir>/isolated-homes/<vendor>/skills` 创建为指向用户真实全局目录（`~/.codex/skills`、`~/.claude/skills`、`~/.gemini/skills`、`~/.dsh/skills`）的**目录符号链接**（`lib.rs:150-167`）。
  2. 随后调用 `POST /api/skills` 或回滚技能触发 `sync_skill_to_isolated_homes`（`evolution.rs:110-143`），代码在 `:131-137` 循环执行 `create_private_dir` 并直接忽略 `AlreadyExists`，**未检查 `skills_root` 是否为符号链接，也未校验规范化路径是否仍在 `isolated-homes` 内**。
  3. 紧接着 `:138` 顺着符号链接在用户真实全局目录中创建 `<dir_name>/SKILL.md`，直接污染主机的 `~/.codex/skills`、`~/.claude/skills`、`~/.gemini/skills`、`~/.dsh/skills`——公然打破该模块自身注释与 UI 承诺的隔离边界（`"Never mutates user global ~/.codex, ~/.claude, etc."`），并可将持久化指令注入到 Polyclave 之外的普通本机 Agent 会话。
- **最小修复方向**：
  - 禁止将整个 `skills` 目录做成指向宿主全局目录的符号链接（改为仅在 `isolated-homes/<vendor>/skills` 真实目录内按条目只读链接或复制），且 `sync_skill_to_isolated_homes` 写入前强制校验 `skills_root` 非符号链接且 `canonical_real_path(&target_dir)` 严格位于 `canonical_real_path(&iso_root)` 之内。

### 安全阀-2 [Community Draft 提交 — 脱敏绕过导致本机路径与凭据泄露到公开 GitHub Issue] `redact_text` 仅按空白分词做 `starts_with` 匹配，引号/反引号/`KEY=VAL` 形态全部漏网

- **精确位置**：
  - `crates/polyclave-hub/src/evolution.rs:147-176`（`redact_text`）、`:280-320`（`submit_redacted_community_draft`）
  - `bins/polyclaved/src/hub_api/http.rs:1120-1161`（`POST /api/community/submit`，读取 `Polyclave.GitHub/bot_token` 向公开仓库发 Issue）
- **利用 / 破坏路径**：
  1. `redact_text`（`evolution.rs:153-174`）仅使用 `input.split_whitespace()` 分词，并对每个 token 做严格前缀判断 `token.starts_with(...)`（匹配主目录路径前缀、`sk-`、`ghp_`、`gho_`、`github_pat` 前缀）。
  2. 只要记忆条目或草稿文本中的敏感信息带有常见 Markdown/代码包裹符号或环境变量前缀——例如反引号路径、引号包裹的密钥、`OPENAI_API_KEY=sk-...`、`TOKEN=ghp_...`、`file://...` URL，或未列举的凭据前缀（如 `ghs_`、Bearer/JWT、私钥块）——`starts_with` 全部返回 `false`。
  3. 不仅初次生成草稿不会脱敏，连 `submit_redacted_community_draft`（`evolution.rs:296-300`）的二次脱敏拦截门禁也会得到 `s1 == 0 && s2 == 0` 直接放行，随后使用 `Polyclave.GitHub/bot_token` 将未脱敏的本机路径或凭据公开发布到 GitHub Issue。
- **最小修复方向**：
  - 放弃空白分词 + `starts_with` 逻辑，改为基于正则/边界扫描的全文子串匹配（覆盖标点/引号/反引号/`=`/URL 内嵌的路径、邮箱、`sk-`、`gh[pousr]_`、`github_pat` 前缀、`Bearer `、PEM 私钥头等），并在二次校验命中任意模式时硬拒绝外发。

---

## 6. 总体验收放行建议

**建议先修 P0 再上真机。**

当前基线 `0b593c7` 的 5 个 P0 全部直接落在单故事真机验收主链路上：返工 Attempt B 的 `commit_and_stage` 会回退到 `base_sha` 破坏 Attempt A 改动（P0-1）；macOS Seatbelt 既存在宿主凭据经 `*:443` 外传的安全红线，又因拒绝 Keychains 读取和剥离 `ANTHROPIC_API_KEY` 阻断真机 Claude 鉴权（P0-2）；Codex/Claude CLI Hub 与 UI 均无法顺畅触发 PR Gate 并解析默认异构 Reviewer（P0-3）；真实 GitHub 在 Reviewer 已 `APPROVE` 的 `clean` PR 上会拒绝 `enablePullRequestAutoMerge` 并把 Gate 永久卡死在 `approved`（P0-4）；手机端 375px 审批面缺失同 SHA 测试与未决项，且 `awaiting_human_approval` 在 `Needs you` 与唤醒通知中隐身（P0-5）。建议先完成上述 5 项 P0（并顺手封堵第 5 节两项高危安全阀漏洞）后再开展真机验收，随后逐条核对第 4 节真机假设清单。
