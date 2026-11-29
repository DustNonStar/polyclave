# Pre-Acceptance Blind Audit — 单故事真机验收主链路

## 1. 审查元信息

| 项 | 值 |
|---|---|
| 审查模型 | DeepSeek Harness 根代理（本机 profile `desktop`；模型 id 由宿主注入，未在仓库留痕） |
| 审查基线 | `git rev-parse --short HEAD` = **`0b593c7`**（`main`，工作区干净，审查开始与结束时均无改动） |
| 日期 | 2026-11-28 |
| 审查性质 | 只读盲审。未修改任何代码/测试/配置/文档，未 `git commit` / `git push`，未运行真实 `codex` / `claude` CLI，未访问真实 GitHub，未读取 `docs/superpowers/reviews/2026-11-28-pre-acceptance/` 下任何其他文件（撰写前该目录为空）。 |
| 离线核对 | 在本机跑过一次 `cargo test --locked --workspace`，退出码 0（用于区分"测试确实覆盖了什么"与"测试只是没跑到"）。该结果不作为任何验收结论使用。 |

**实际通读的核心文件**（按接缝分组，均为仓库相对路径）：

- 接缝 1（CLI 启动与沙箱）
  - `crates/polyclave-adapters/src/lib.rs`、`codex.rs`、`claude.rs`、`mcp.rs`
  - `crates/polyclave-os/src/lib.rs`、`unix.rs`、`path.rs`
  - `crates/polyclave-core/src/runner.rs`、`stage.rs`、`classify.rs`
  - `crates/polyclave-adapters/tests/worker.rs`（仅 seatbelt 两例，用于确认沙箱边界在真机上被真实执行过）
- 接缝 2（重启恢复与前端重连）
  - `bins/polyclaved/src/main.rs`、`routes.rs`、`auth.rs`
  - `crates/polyclave-core/src/recovery.rs`、`runs.rs`
  - `crates/polyclave-store/src/writer.rs`、`hub.rs`（Hub 恢复段）
  - `apps/polyclave-app/ui/src/app.ts`、`api/sse.ts`、`state/store.ts`
- 接缝 3（GitHub 与 PR Gate）
  - `crates/polyclave-hub/src/pr_gate.rs`、`scm.rs`、`scm_observer.rs`、`publish_origin.rs`、`cli_provider.rs`（评审 CLI 段）
  - `bins/polyclaved/src/hub_api.rs`（reviewer / pr_gate deps / SCM 观察者启动）
  - `bins/polyclaved/src/hub_api/http.rs`（`/api/pr-gates/*`、错误映射）、`hub_api/tools.rs`（`run_pr_gate` 工具）
  - `crates/polyclave-store/src/stage2.rs`（gate 状态机）、`test_results.rs`
- 接缝 4（Tailscale Serve 与手机端）
  - `bins/polyclaved/src/auth.rs`、`routes.rs`（`/api/pairing/exchange`、SSE）
  - `crates/polyclave-store/src/stage3.rs`（配对票据 / 设备令牌）
  - `apps/polyclave-app/ui/src/api/sse.ts`、`views/settings.ts`、`views/inspector.ts`、`views/evidence.ts`、`views/flows.ts`
- 接缝 5（从零启动与配置）
  - `bins/polyclaved/src/main.rs`、`routes.rs`（UI 目录解析）
  - `apps/polyclave-app/src-tauri/src/shell.rs`、`keyring.rs`、`tauri.conf.json`、`build.rs`
  - `README.md`、`NEXT.md`、`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`（相关段落）
- 仅作背景参考、未作为结论依据：`HANDOFF.md` / `PLAN-ISSUES.md` 的少量检索命中（用于定位被审计过的旧问题，未采信其"已通过"结论）。

---

## 2. P0 阻断项 / 安全红线问题

### P0-1　PR Gate 在主链路里没有可用入口：前端无法创建第一个 gate，也没有任何生产路径提供 Reviewer

**证据**

1. 前端 `PR Gates` 面板在 gate 列表为空时直接返回一句空态，**不渲染任何创建控件**：

```ts
// apps/polyclave-app/ui/src/views/inspector.ts:326-334
function prGatesSection(api: Api, act: Actions): Node[] {
  const list = S.prGates;
  ...
  const active = list.find(g => g.id === S.activePrGate) ?? attentionPrGates()[0] ?? list.slice(-1)[0];
  if (!active) {
    return [head, h('p', { class: 'empty', text: 'No PR gates yet. Completed Worker runs can be pushed and reviewed through PR Gate.' })];
  }
```

2. 唯一会调用 `/pr-gates/{id}/run` 的按钮位于"已存在 gate"的卡片内部，且 `id` 是 **gate id**：

```ts
// apps/polyclave-app/ui/src/views/inspector.ts:380-385
button([icon('review', 'ic--sm'), 'Run PR Gate'], () => {
  void api.runPrGate(active.id).then(...)
```

3. 而 gate 行本身是在 `run_pr_gate` **内部**才被写入的，因此"空列表 → 无按钮 → gate 不被创建 → 列表继续为空"是闭环：

```rust
// crates/polyclave-hub/src/pr_gate.rs:773-783
let mut gate = deps.store.create_pr_gate(NewPrGate { run_id: ..., ... })?;
```

`create_pr_gate` 在生产代码中只有这一个调用点（`crates/polyclave-hub/src/pr_gate.rs:775`；`scm_observer.rs:633/1070` 两处均在 `mod tests` 内）。`Review → Runs` 卡片（`apps/polyclave-app/ui/src/views/inspector.ts:400-496`）只有 Accept / Mark failed / Allow retry，没有"送 PR Gate"的入口。

4. 即使跑到 `run_pr_gate`，Reviewer 也来自一处**没有任何生产写入者**的来源——`role='manager'` 会话：

```rust
// bins/polyclaved/src/hub_api.rs:967-1005
pub(crate) fn resolve_default_reviewers(&self, repo_cwd: &str) -> Vec<ReviewerSpec> {
    ...
    "SELECT s.profile_id, s.provider_model, s.vendor, p.base_url
     FROM sessions s JOIN provider_profiles p ON p.id = s.profile_id
     WHERE s.role = 'manager' AND s.repo_cwd = ?1 ..."
```

`register_manager`（`crates/polyclave-store/src/hub.rs:440-472`）只能经 `POST /api/sessions/{id}/manager`（`bins/polyclaved/src/hub_api/http.rs:230-242`）调用；前端没有任何 UI/API 封装调用它（`apps/polyclave-app/ui/src/api/client.ts` 无 manager 方法，`views/settings.ts`、`views/flows.ts` 无相关控件），`README.md` 也从未提到这一步。

5. Reviewer 数量不足时是硬拒绝，且发生在创建 gate 之前：

```rust
// crates/polyclave-hub/src/pr_gate.rs:754-764
let selected_reviewers: Vec<ReviewerSpec> = req.reviewers.iter()
    .filter(|r| is_heterogeneous(author_vendor, author_model.as_deref(), r))
    .take(required_reviewers).cloned().collect();
if selected_reviewers.len() < required_reviewers { return Err(Error::Policy); }
```

6. HTTP 与 MCP 工具都能收 `reviewers`（`bins/polyclaved/src/hub_api/http.rs:674-682`、`bins/polyclaved/src/hub_api/tools.rs:643-659`），但前端 `runPrGate(id)` 固定发 `{}`（`apps/polyclave-app/ui/src/api/client.ts:81`），MCP 工具的 `reviewers` 是可选参数、schema 描述里也没有"必须提供或先注册 manager"的约束；而 `run_pr_gate` 这个名字在 Hub 的 provider / 系统提示里没有任何出现（`crates/polyclave-hub/src/provider.rs`、`cli_provider.rs`、`triage.rs` 全文无命中），真实 Hub 模型没有理由主动调用它。

**触发路径（真机）**

开发者在桌面/手机页面完成一次 `done` 的 Run → 打开 `Review → PR Gates` → 看到空态文案，没有任何可点的按钮 → 换到 `Review → Runs` → 只有 accept/fail/retry。故事里的"异构 Reviewer 评审并要求修改 → Worker 返工 → 手机看 diff/tests 并批准该 SHA"这整段（`awaiting_human_approval`、`/approve`、diff、per-SHA tests）在真实前端上无法到达。

唯一可行路径是手工 curl（或让 Hub 模型恰好调用工具）：

```sh
curl -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"reviewers":[{"vendor":"claude","model":"<model>"}]}' \
  "http://127.0.0.1:4310/api/pr-gates/<runId>/run"
```

这条路径要求操作者事先知道 `{id}` 可以填 **run id**、`reviewers` 数组必填、且 `{vendor,model}` 必须与作者厂商/模型异构、且该 vendor 的 CLI 能被 `which` 解析（`bins/polyclaved/src/hub_api.rs:360-368`）。

**为什么离线单测没拦住**

`bins/polyclaved/src/hub_api/tests.rs:776, 1323, 1443, 1618, 1893` 五处 gate 测试全部用测试专用 setter `hub.set_default_reviewers(...)` 注入 Reviewer，**绕过了 `resolve_default_reviewers` 的 DB 查询**；而空列表分支只在 `pr_gate.rs` 单测里以显式 `reviewers: vec![]` 断言 `Err(Policy)`，没有任何测试断言"从空数据库 + 空 UI 能把 gate 跑起来"。前端 browser 测试（`apps/polyclave-app/ui/tests/*.mjs`）都是在已有 gate 的前提下渲染卡片，因此"第一个 gate 从哪来"从未被覆盖。

**最小修复方向**

1. `Review → Runs` 卡片对 `status === 'done' && result_source === 'agent'` 的 Run 增加一个 `Open PR Gate` 控件，直接 `POST /api/pr-gates/<runId>/run`。
2. 同屏让操作者选 Reviewer（vendor + model 下拉，数据来自已注册的 manager 会话；或提供"注册顾问"控件走 `POST /api/sessions/{id}/manager`），并在提交前用后端返回值说明被拒原因（见 P1-2）。
3. 后端在 `reviewers` 为空且没有 manager 会话时，返回可读的具体原因（"no reviewer is registered for this repository"），而不是裸 `Error::Policy`。

---

### P0-2　从 Tauri 壳（Finder 启动）拉起 `polyclaved` 时，真实 `codex` / `claude` 一定解析不到

**证据**

1. 桌面壳给伴随进程只额外设置了一个环境变量，其余**继承 GUI 进程的 environment**：

```rust
// apps/polyclave-app/src-tauri/src/shell.rs:81-86
let mut command = Command::new(&companion);
command
    .env("POLYCLAVE_PORT", "4310")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
```

2. daemon 启动时用 `which` 解析 CLI，失败则退化成裸文件名：

```rust
// bins/polyclaved/src/main.rs:69-72
codex: resolve_cli_binary(Path::new("codex")).unwrap_or_else(|_| PathBuf::from("codex")),
claude: resolve_cli_binary(Path::new("claude")).unwrap_or_else(|_| PathBuf::from("claude")),
```

```rust
// crates/polyclave-os/src/path.rs:8-12
pub fn resolve_cli_binary(path: &Path) -> io::Result<PathBuf> {
    which::which(path) ...
}
```

3. 派活时再次解析同一个路径，失败即结束 turn：

```rust
// crates/polyclave-adapters/src/codex.rs:68-70（claude.rs:198-204 同形）
Ok(WorkerCommand {
    executable: resolve_cli_binary(ctx.executable)?,
```

```rust
// crates/polyclave-core/src/runner.rs:364-369
let command = match self.command(work, turn, token) {
    Ok(c) => c,
    Err(_) => return Exit::error("worker configuration unavailable"),
};
```

4. 全仓库没有任何 PATH 补全：`base_environment()` 只是把 daemon 自己的 `PATH` 原样透传给 supervisor/worker：

```rust
// crates/polyclave-adapters/src/lib.rs:214-240
const KEYS: &[&str] = &["PATH", "HOME", ...];
```

**触发路径**

从 Finder/Spotlight 启动 `Polyclave.app` → `shell.rs` 拉起同目录 `polyclaved` → 该进程的 `PATH` 是 LaunchServices 的最小集（`/usr/bin:/bin:/usr/sbin:/sbin`），装在任何包管理器路径下的 `codex`（如 `/opt/homebrew/bin`、`~/.nvm/.../bin`）都不可见 → 开发者在前端派发第一个真实任务 → turn 在 0 秒内结束，Run 落到 `interrupted`（见 P1-1），前端只显示"retryable"，重试三次同样失败。

Reviewer 一路同样受害：`check_available` 用 `resolve_cli_binary`（`bins/polyclaved/src/hub_api.rs:360-368`），失败即 `reviewer_unavailable`（`crates/polyclave-hub/src/pr_gate.rs:809-825`）。

从终端 `cargo run -p polyclaved`（README 的首选路径）不受影响——这正是本条容易被漏掉的原因。

**为什么离线单测没拦住**

所有 Worker/Reviewer 测试要么跑在 `cargo test` 的完整 PATH 下，要么给的是绝对路径（`crates/polyclave-adapters/tests/worker.rs` 全部用绝对 fixture；daemon 测试用 `RunnerConfig { codex: "offline" }`，`bins/polyclaved/src/routes.rs:461-474`）。没有任何测试用"最小 PATH"启动 daemon 并断言 CLI 可被解析。

**最小修复方向**

在 `base_environment()` 里把常见安装目录前置到 `PATH`（Homebrew 两个前缀、`~/.local/bin`、`~/.cargo/bin`，以及 `POLYCLAVE_EXTRA_PATH` 供手工补充），或在桌面壳拉起伴随进程时注入一个"登录 shell 的 PATH"。二者都只需改一处，并且对 `which` 与 supervisor 的 `Command::new` 同时生效。

---

## 3. P1 严重体验 / 边界风险

### P1-1　Worker 启动失败对用户完全不可见，Run 还会显示成"可重试"的误导性状态

**证据**

启动失败（CLI 解析不到、supervisor 未 ready、控制管道写失败）都变成 `Exit::error(detail)`，`detail` 只被写进一条 `Inbox` 变更：

```rust
// crates/polyclave-core/src/runner.rs:238-249
let step = (|| -> Result<Option<RunDto>> {
    let outcome = self.run_process(&work, turn, &token, input, cancel);
    if let Some(detail) = outcome.detail {
        let rid = work.run.id.clone();
        self.runs.store.write(move |db| {
            change(db, ChangeTopic::Inbox, &rid, &serde_json::json!({"warning": detail}))
        })?;
    }
```

前端对 `change` 只做一次快照刷新，从未读取 `payload.warning`：

```ts
// apps/polyclave-app/ui/src/app.ts:132
if (f.event === 'change') { queueSync(); return; }
```

全仓库 UI 侧对 `warning` 没有任何引用（`grep -rn "warning" apps/polyclave-app/ui/src` 无命中）。

同时，`Exit::error` 的 `code` 是 `None` 且 supervisor 的 release marker 不存在，于是结算成 `NeverStarted`，再经 `classify_run` 落到"可重试"：

```rust
// crates/polyclave-core/src/runner.rs:252-260
let end = if !released { EndReason::NeverStarted } else if ... ;
```

```rust
// crates/polyclave-core/src/classify.rs:43-46
(None, BranchCheck::Absent) => {
    v.status = RunStatus::Interrupted;
    v.detail = Some(RETRYABLE_DETAIL.into());   // "retryable: no receipt and no mirror branch"
}
```

**触发路径**

任何启动期失败（含 P0-2 的 PATH、`claude` 在非 macOS 上被拒、`/usr/bin/sandbox-exec` 不存在导致 `ClaudeIsolationUnavailable`）→ Run 卡片显示 `Interrupted` + `retryable: no receipt and no mirror branch`，并给出 `Retry` 按钮 → 点 Retry 得到同一结果。真正的原因（"worker configuration unavailable" / "Claude worker not started: no verified external filesystem and network sandbox is available"）只存在于一条无人渲染的 change 行里，`/api/runs/{id}` 的 `detail` 里也没有。

**为什么离线单测没拦住**

`"worker configuration unavailable"` 这个字符串在整个仓库只出现在 `runner.rs:368`，没有任何测试断言它以任何形式到达用户可见面（API DTO、消息、事件）。`classify` 单测只覆盖 receipt/branch 组合，不覆盖"环境坏了"这一支。

**最小修复方向**

在 `settle()` 里把 `outcome.detail` 合入 Run 的 `detail`（优先于 `RETRYABLE_DETAIL`），或为启动类失败定义新的 `EndReason`/`detail` 前缀；前端把 `Inbox` 变更里的 `warning` 渲染成 run 卡片上的一行原因。

---

### P1-2　PR Gate 的所有拒绝都被压成一句不透明 409，preflight 的具体原因被丢弃

**证据**

preflight 已经算出了逐条原因，却在转人工/失败时整体丢弃：

```rust
// crates/polyclave-hub/src/pr_gate.rs:840-845
if !preflight.passed {
    let _ = deps.store.set_pr_gate_status(&gate.id, PrGateStatus::Failed);
    return Err(Error::Policy);
}
```

`PreflightReport.issues`（`crates/polyclave-hub/src/scm.rs:480-507`：无分支保护、要求审批数不足、未开启 squash、未开启 auto-merge）既没有写进 gate，也没有写进通知；`PrGateDto` 也没有原因字段（`crates/polyclave-proto/src/dto.rs:536-552`）。

随后错误被逐层降级为固定文案：

```rust
// bins/polyclaved/src/hub_api/http.rs:428-434
Error::Policy | Error::Profile | Error::Publish => HttpError(
    StatusCode::CONFLICT, "conflict", "Request refused in the current state"),
```

```rust
// bins/polyclaved/src/hub_api/http.rs:584-590
super::Error::Policy => HttpError(StatusCode::CONFLICT, "policy", "The host refused this operation"),
```

**触发路径**

真实 GitHub 仓库第一次跑 gate：最常见的结果是 `branch 'main' has no protection rules` 或 `repository does not have auto-merge enabled` → 前端 toast 只显示 `Request refused in the current state` / `The host refused this operation` → 开发者无法区分"没配分支保护""没开 auto-merge""Reviewer 不可用""base 分支已移动""origin 快照不匹配"这五种完全不同的修法（后三种分别走 `pr_gate.rs:809-825 / 850-866 / 788-806` 的 escalate 分支，同样只剩一句 409 或一条 Hub notice）。

**为什么离线单测没拦住**

`crates/polyclave-hub/src/scm.rs` 的 mock GitHub 默认返回 `branch_protected: true, allow_auto_merge: true, allow_squash_merge: true`（`scm.rs:1005-1015` 起的 mock 路由），失败分支的测试只断言 `matches!(err, Error::Policy)`，从不检查可读文本；`bins/polyclaved/src/hub_api/tests.rs` 的 gate 测试同样只断言状态码/状态值。

**最小修复方向**

把 `preflight.issues` 存进 gate（新增 `detail`/`issues` 字段或写一条 `PrGate` 变更）并让 `/api/pr-gates/{id}` 返回；`map_hub_err` 对 `Error::Policy` 支持携带原因的变体（例如 `PolicyReason(&'static str)`），至少让 preflight 与 reviewer 不可用两种情形有可读文案。

---

### P1-3　桌面**浏览器**页面无法承受 daemon 重启后的 token 轮换：必须手工粘贴新 token

**证据**

每次启动都会生成新 token，并且只打印到 stdout：

```rust
// bins/polyclaved/src/main.rs:102-105, 116
let token = Uuid::new_v4().simple().to_string();
let token_file = state.join("local-auth.token");
...
println!("http://127.0.0.1:{port}/#token={token}");
```

页面在首次加载时立刻把 hash 抹掉，之后 loopback 场景只能从 `sessionStorage` 拿旧值：

```ts
// apps/polyclave-app/ui/src/api/sse.ts:36-38, 52-55
const supplied = params.get('token');
if(url.hash)history.replaceState(null,'',url.pathname+url.search);
...
if(supplied && /^[0-9a-f]{32,64}$/i.test(supplied))sessionStorage.setItem(SESSION_KEY,supplied);
const bearer=sessionStorage.getItem(SESSION_KEY);
return bearer?{origin:url.origin,bearer}:null;
```

于是 `reconnect()` 拿回的 bearer 与旧值相同，`recoverAuth()` 判为"没变化"，直接弹 token 对话框：

```ts
// apps/polyclave-app/ui/src/app.ts:249-255
const next = await reconnect().catch(() => null);
const changed = next !== null && (S.connection === null || next.bearer !== S.connection.bearer || ...);
if (!next || !changed) {
    byId('connection').textContent = 'Daemon credential rejected';
    renderStatus(); tokenDialog(act);
    return false;
}
```

**触发路径**

按 `README.md:42-48` 的首选方式在浏览器里打开页面 → 中途 kill 掉 `polyclaved` 再启动 → SSE 重连收到 401 → `follow` 抛 `Unauthorized` → `recoverAuth` → 弹"Daemon credential rejected"模态框，页面停止更新 → 开发者必须从**新起进程的终端**复制 `#token=` 再粘贴。Tauri 壳（走 `local_connection`，`apps/polyclave-app/src-tauri/src/shell.rs:190-204` 每次探测 `local-auth.token`）和手机（设备令牌不随重启变化，`crates/polyclave-store/src/stage3.rs:301-332`）都能自动恢复，所以这条只在浏览器入口暴露。

**为什么离线单测没拦住**

浏览器测试从不重启 daemon；`bins/polyclaved/src/routes.rs:526-579` 只断言"错误 token 得 401"，没有任何测试断言客户端 401 后的恢复行为。`sse.ts:63-67` 的 `reconnect()` 注释声称"a restarted daemon's new token is picked up"，对 loopback 并不成立。

**最小修复方向**

为同源页面提供一个"重取本次实例 token"的端点（仅在 `Host` 为该 daemon 的 loopback 且 `Origin` 严格等于本页 origin 时返回），或让 launcher/daemon 把新 token 写进页面可读的位置（例如 CLI 打开浏览器时用 `#token=` 重新导航）。这不比现状更弱：现状下同一用户的任何本地进程都能读 `local-auth.token`。

---

## 4. 必须靠真机验证才能确认的假设清单

> 下列每条都无法用离线 fake 证明。真机验收时请按"动作 → 预期 → 失败信号"逐条记录；任何一条失败都先按对应 P0/P1 定位。

### A1　真实 `codex exec` 接受本仓库拼出的 argv 与 `-c` 键

- **待验证假设**：`codex exec [resume] --json --skip-git-repo-check -c sandbox_mode=... -c sandbox_workspace_write.writable_roots=[...] -c mcp_servers.host.bearer_token_env_var=... -- [thread] -` 能被当前安装的 codex 正确解析，并从 stdin 读取 prompt、按 `thread.started` / `item.completed` / `turn.completed` 输出 JSONL。
- **动作**：从终端启动 daemon（`PATH` 含 codex），派发一个只改 1 个文件的小任务；随后点 Retry 一次，观察 resume 分支。
- **预期**：run 卡片出现流式文本；turn 结束后 Run 进入 `needs_review` 或 `done`；`/api/runs/{id}` 的 `evidence.receipt_sha` 非空。
- **失败信号**：turn 立刻结束且 Run 为 `interrupted` + `retryable...`（P1-1）；或 `needs_review` 但 `detail` 为 "a writer may still have access to the old Attempt" 而分支为空（说明 codex 根本没启动）；或同一 argv 在终端手工执行报 usage error（说明 `crates/polyclave-adapters/src/codex.rs:10-58` 需按实际版本调整）。

### A2　真实 `claude` 能在生成的 Seatbelt profile 内完成登录并访问 Anthropic

- **待验证假设**：`CLAUDE_CONFIG_DIR=<state>/isolated-homes/claude` + `CLAUDE_SECURESTORAGE_CONFIG_DIR=""`（`crates/polyclave-adapters/src/lib.rs:107-109` 在 daemon 自身未设 `CLAUDE_CONFIG_DIR` 时就是空串）仍能让 claude 读到用户既有登录；且 profile 的 outbound 规则（443 + DNS 53，`crates/polyclave-adapters/src/claude.rs:92-94`）足以完成 TLS 与工具调用。
- **动作**：派发一个 claude Worker 任务；同时用 `log stream --predicate 'process == "sandbox-exec"'` 或 `Console` 观察拒绝日志。
- **预期**：claude 正常流式输出，并成功调用宿主 `commit_and_stage`。
- **失败信号**：进程在数秒内退出且无任何 `item.completed`；或输出"login/invalid API key"；或日志里出现 `file-write*` / `network-outbound` 拒绝指向 `~/Library/...` 或 keychain 相关路径。

### A3　Tailscale Serve 会把 `Tailscale-User-Login` 带到页面与配对 POST，并且 SSE 不被缓冲

- **待验证假设**：`tailscale serve --bg 4310` 后，手机访问 `https://<host>/#pair=<secret>` 时，`GET /`、`POST /api/pairing/exchange`、`GET /api/events` 都带 `Tailscale-User-Login`；且 serve 不缓冲 `text/event-stream`。
- **动作**：设置 `POLYCLAVE_TAILSCALE_ORIGIN=https://<host>` 后重启 daemon（`bins/polyclaved/src/hub_api.rs:652` 只在启动时读取）；在 `Settings → Devices` 生成 10 分钟票据；手机扫码。
- **预期**：页面完成 `#pair=` 交换、地址栏 hash 被抹掉、`localStorage` 里出现 `pc-device`；随后 Run 卡片状态随宿主变化而自动刷新。
- **失败信号**：`403 Pairing request refused`（`bins/polyclaved/src/routes.rs:339-369` 的首个分支），说明 serve 未注入身份头；或页面加载成功但状态永不更新（SSE 缓冲/被代理切断）；或在真实配对后仍得到 401（`crates/polyclave-store/src/stage3.rs:322-324` 的 peer 双向比对不符，例如 serve 注入的登录名与票据绑定的不一致）。

### A4　真实 GitHub 仓库满足 preflight，且 keychain 里的两个 token 可被 daemon 无提示读取

- **待验证假设**：目标仓库 `main` 有分支保护、要求 ≥1 个 approving review、允许 squash、开启 auto-merge；`Polyclave.GitHub` 服务的 `bot_token` / `reviewer_token` 两项已存在、属于两个不同账号，并且由 CLI 创建后 `polyclaved` 读取时不会弹出交互式 Keychain 授权框。
- **动作**：`security add-generic-password -s Polyclave.GitHub -a bot_token -w <token>`（reviewer 同理），重启 daemon，再按 P0-1 的手工 curl 触发一次 gate。
- **预期**：preflight 通过 → gate 状态推进到 `awaiting_human_approval`；PR 出现在 GitHub 上且 head 等于 Run 的 `result_sha`。
- **失败信号**：gate 变 `failed` 且前端只有一句 409（P1-2，请对照 `crates/polyclave-hub/src/scm.rs:480-494` 的四条 issues 自查）；或 `git push` 长时间无输出后失败（Keychain 授权被拒，`crates/polyclave-hub/src/pr_gate.rs:222-226` → `Error::Credential`）；或报 `SameBotAndReviewerAccount`（两个 token 同账号，`scm.rs:448-452`）。

### A5　手机端"看到的就是批准的那一个 SHA"，并且 `enablePullRequestAutoMerge` 在真实 PR 上生效

- **待验证假设**：375 px 下 gate 卡片的 `head`、`Show the diff for <sha>` 标题、`Approve <sha>` 按钮、`POST /approve` 的 body 三者是同一个完整 SHA；GitHub 端 `expectedHeadOid` 校验通过并真正 armed。
- **动作**：手机在 `awaiting_human_approval` 状态下：先点 `Show the diff` 记录看到的 SHA → 点 `Approve` → 抓 `POST /api/pr-gates/{id}/approve` 的 body → 回 GitHub 看 PR 的 auto-merge 状态。
- **预期**：body 的 `expected_sha` 与按钮文案里的短 SHA 前缀一致（`apps/polyclave-app/ui/src/views/inspector.ts:363-378`）；gate 变为 `auto_merge_armed`（`crates/polyclave-store/src/stage2.rs:850-856`）；GitHub 显示"Squash and merge when all checks pass"。
- **失败信号**：409 `policy`（SHA 已变，`crates/polyclave-hub/src/pr_gate.rs:1285-1292` 回退到等待态）；GraphQL 报错（`cannot be enabled in the current state` / checks 未完成），此时 gate 会停在 `approved` 而前端不再提供 Approve 按钮（见 P1-2 同族问题：`pr_gate.rs:1345-1352` 把确定失败的 gate 置回 `Approved`，而 `approve_pr_gate` 只接受 `AwaitingHumanApproval`）。

---

## 5. 安全阀：暂停模块高危安全漏洞

**无。**

已按要求只做定向排查，未发现达到"凭据泄露 / 越权 / 任意命令执行 / 破坏主链路隔离边界"级别的问题：

- Mesh：`/mesh/dispatch` 全链路过 `auth::require`，并逐级校验 token 链首节点、节点记录、`MeshPolicy::authorize`、`RepoScope`（`bins/polyclaved/src/hub_api/http.rs:1177-1226`）；`mesh-root.key` 以 0600 写入（`bins/polyclaved/src/hub_api.rs:596-613`）。
- CUA：只有锁状态机与 `reclaim`，没有可被跨信任边界触发的系统操作。
- 自我进化 / 本地技能：`sync_skill_to_isolated_homes` 的目录名经 `sanitize_skill_dir_name` 归一（`crates/polyclave-hub/src/evolution.rs:95-105`），`write_private_file` 用 `create_new`，不存在路径穿越。

一处**注释与行为不符**但不构成高危、故不单列：`crates/polyclave-hub/src/evolution.rs:108-109` 声称"Never mutates user global `~/.codex`, `~/.claude`"，但 `isolated-homes/<vendor>/skills` 本身是指向用户真实 skills 目录的符号链接（`crates/polyclave-adapters/src/lib.rs:128-133, 157-174`），宿主经该链接写入会落到用户全局技能目录；触发者是持有本地/设备令牌的用户本人（`POST /api/skills`），因此不属于跨信任边界的越权。

---

## 6. 总体验收放行建议

**建议先修 P0 再上真机。**

理由：P0-1 让故事的后半段（异构评审 → 返工 → 手机看 diff/同 SHA 测试 → 批准精确 SHA）在真实前端上根本没有入口，真机跑起来会在"PR Gates 空态"处停住，无法产出任何一条该链路的证据；P0-2 决定"从桌面壳启动"这一入口在装有 Homebrew/nvm CLI 的 Mac 上必然派活失败，而失败又被 P1-1 掩盖成"可重试"。这两条都不需要真机即可确认，也没有"边测边绕过"的价值——先修掉，再把第 4 节的 A1–A5 当作真机验收清单逐条打钩。

若必须立刻上真机（例如要在今天拿到真实 CLI 的第一手日志），最小可行顺序是：

1. 用 `README.md:42-46` 的终端方式启动 daemon（绕开 P0-2），并确认 `PATH` 里有 `codex` / `claude`。
2. 先用 curl 注册一个异构 manager 会话，再 curl `POST /api/pr-gates/<runId>/run`（绕开 P0-1），把返回体里被拒的原因手工对照 `crates/polyclave-hub/src/scm.rs:480-494`（补偿 P1-2）。
3. 手机端只验证 A3/A5，桌面浏览器只验证 A1/A2/A4；daemon 重启一步请用 Tauri 壳或手机执行（绕开 P1-3），并在报告里注明"浏览器入口的重启恢复未通过"。
