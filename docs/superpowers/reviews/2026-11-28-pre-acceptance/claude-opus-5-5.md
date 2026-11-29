# Polyclave v5 真机验收前独立盲审（Claude Opus 5.5）

## 1. 审查元信息

- **审查模型**：Claude Opus 5.5（`claude-opus-5-5`）
- **审查基线**：`0b593c7`（`main`）
- **日期**：2026-11-28
- **方法**
  - 只读追踪源码。没有采信 `HANDOFF.md`、`PLAN-ISSUES.md`、`REVIEWER.md` 里的自检结论。
  - 没有运行真实的 `codex` / `claude` CLI，没有访问 GitHub，没有读本目录下的其他文件。
  - PR Gate 和"后端重启恢复"两条接缝，先由两个只读子代理并行通读。凡是写进本报告的结论，我都回到源码逐行复核过，下文行号均为复核后的行号。
  - 在仓库外的临时目录，用 `/usr/bin/sandbox-exec` 加载了一份与 `claude.rs` 同构的 Seatbelt 配置，做了两项本地探针。探针不改仓库文件，不启动任何 vendor CLI，唯一的外部动作是一次 `example.com` 的 DNS 解析对照。
- **实际通读的核心文件**
  - daemon
    - `bins/polyclaved/src/main.rs`
    - `bins/polyclaved/src/auth.rs`
    - `bins/polyclaved/src/routes.rs`
    - `bins/polyclaved/src/hub_api.rs`（120–330、455–800、1060–1245 行）
    - `bins/polyclaved/src/hub_api/http.rs`（20–110、584–800、1163–1200 行）
    - `bins/polyclaved/src/hub_api/tools.rs`（1–200 行）
  - 适配器
    - `crates/polyclave-adapters/src/codex.rs`
    - `crates/polyclave-adapters/src/claude.rs`
    - `crates/polyclave-adapters/src/lib.rs`
    - `crates/polyclave-adapters/src/mcp.rs`
    - `crates/polyclave-adapters/tests/worker.rs`（Seatbelt 用例）
  - 进程监管
    - `crates/polyclave-os/src/lib.rs`
    - `crates/polyclave-os/src/unix.rs`
    - `crates/polyclave-os/src/path.rs`
  - Run 执行与恢复
    - `crates/polyclave-core/src/runner.rs`
    - `crates/polyclave-core/src/recovery.rs`
    - `crates/polyclave-core/src/stage.rs`
    - `crates/polyclave-core/src/classify.rs`（部分）
    - `crates/polyclave-core/src/runs.rs`（部分）
  - 存储
    - `crates/polyclave-store/src/writer.rs`（`changes` / `append_change`）
    - `crates/polyclave-store/src/stage3.rs`（配对、设备令牌）
    - `crates/polyclave-store/src/stage2.rs`（`pr_gates` 部分）
  - Hub 与 PR Gate（均为部分）
    - `crates/polyclave-hub/src/pr_gate.rs`
    - `crates/polyclave-hub/src/scm.rs`
    - `crates/polyclave-hub/src/scm_observer.rs`
    - `crates/polyclave-hub/src/cli_provider.rs`
  - 前端
    - `apps/polyclave-app/ui/src/app.ts`
    - `apps/polyclave-app/ui/src/api/sse.ts`
    - `apps/polyclave-app/ui/src/api/client.ts`
    - `apps/polyclave-app/ui/src/views/evidence.ts`
    - `apps/polyclave-app/ui/src/views/inspector.ts`（部分）
    - `apps/polyclave-app/ui/src/views/chat.ts`（部分）
  - Tauri 壳
    - `apps/polyclave-app/src-tauri/src/shell.rs`
    - `apps/polyclave-app/src-tauri/src/keyring.rs`（部分）
    - `apps/polyclave-app/src-tauri/tauri.conf.json`
    - `apps/polyclave-app/src-tauri/build.rs`
  - 文档
    - `README.md`（运行与配置部分）
    - `docs/superpowers/research/2026-11-24-t3-probe-results.md`（第 8–10 节）

---

## 2. P0：阻断项与安全红线

### P0-1　Claude Worker 在 Seatbelt 里解析不了域名，也读不到登录凭据，真实 Claude Worker 一轮都跑不起来

**位置**

- `crates/polyclave-adapters/src/claude.rs:92-94`：`network-outbound` 只放行三类连接：MCP 端口、`*:443` TCP、`*:53` UDP。macOS 的域名解析走 Unix socket `/private/var/run/mDNSResponder`，这条没有放行。
- `crates/polyclave-adapters/src/claude.rs:68-75`、`:90`：`(deny file-read* …/Library/Keychains …)`。
- `crates/polyclave-adapters/src/lib.rs:214-240`：环境白名单里既没有 `ANTHROPIC_API_KEY`，也没有 `CLAUDE_CODE_OAUTH_TOKEN`。
- `crates/polyclave-adapters/src/lib.rs:130`：隔离 home 只链接 `.credentials.json` 和 `skills`。macOS 上 Claude Code 默认把 OAuth 凭据存在钥匙串里，`~/.claude/.credentials.json` 一般不存在。

**触发路径**

1. 派发 `vendor=claude` 的 Run（`bins/polyclaved/src/routes.rs:168-197`）。
2. `TurnRunner::schedule` → `crates/polyclave-core/src/runner.rs:554` `claude_worker`。
3. `claude.rs:198-204` 包装成 `sandbox-exec -p <profile> claude -p …`，再由 `crates/polyclave-os/src/lib.rs:228` 启动。
4. Claude Code 解析 `api.anthropic.com` 失败（ENOTFOUND）。同时 `security find-generic-password` 读不到钥匙串，于是处于未登录状态。
5. 结果是 `result.is_error`。`parse_claude`（`claude.rs:270-277`）只产出 `Finished{success:false}`，没有 receipt。
6. 两轮纠错之后，Run 失败。

**本地证据**（同构配置，探针脚本在仓库外）

| 探针 | 沙箱外 | 沙箱内 |
|---|---|---|
| `connect("/var/run/mDNSResponder")`（AF_UNIX） | OK | `EPERM` |
| `getaddrinfo("example.com", 443)` | 返回 4 条 | `errno 8 nodename nor servname provided` |
| `security show-keychain-info login.keychain` | 正常输出 | `UNIX[Operation not permitted]` |

**离线测试为什么没拦住**

- `crates/polyclave-adapters/tests/worker.rs:684-778` 只验证两件事：文件读写，以及用 `nc` 连回环上的 MCP 端口。
- 没有任何用例在沙箱里做域名解析、出网 443 或读钥匙串。
- 规格里计划的 `real_claude` 实机探针测试，仓库里不存在。

**最小修复方向**

- profile 追加：`(allow network-outbound (remote unix-socket (path-literal "/private/var/run/mDNSResponder")))`。
- 凭据不要靠沙箱去读钥匙串。由沙箱外的宿主取得 `CLAUDE_CODE_OAUTH_TOKEN` 或 `ANTHROPIC_API_KEY`，注入 Worker 环境，并纳入 `secretless` 过滤。
- 补一条 macOS CI 用例：在 `verified_worker_command` 产出的沙箱里 `getaddrinfo` 一个域名。

**真机规避**：本轮 Worker 选 Codex，Reviewer 选 Claude。Reviewer 不进 Seatbelt。

### P0-2　用 Ctrl-C / SIGTERM 重启 `polyclaved`：旧进程放掉了锁和端口，却不退出；Worker 继续跑，还会对已关闭的 MCP 发起纠错轮

**位置**

- `bins/polyclaved/src/main.rs:42`：`_lock` 是 `serve()` 里的局部变量。
- `bins/polyclaved/src/main.rs:117-125`：收到信号后依次执行 `stop_hub.close()`、`mcp.abort()`、删 token 文件，然后 `serve()` 返回。host lock 和 4310 监听随之释放。
- `bins/polyclaved/src/main.rs:32`：随后 drop runtime。tokio 的 `BlockingPool` 会无超时地等待所有 blocking 线程。
- `bins/polyclaved/src/hub_api.rs:1230-1240`：`track()` 在 `spawn_blocking` 里调 `worker.join()`，一直阻塞到 Worker 这一轮结束。
- `bins/polyclaved/src/hub_api.rs:1194-1228`：`Hub::close()` 只取消 Hub 会话，从不对 Worker 轮调 `runner.cancel`。
- `crates/polyclave-os/src/unix.rs:101`：supervisor 在独立进程组里，终端 Ctrl-C 发出的 SIGINT 到不了 Worker。
- `crates/polyclave-core/src/runner.rs:277-291`：MCP 已关，Worker 交不了结果，以 retryable 退出，之后最多再拉起 2 轮纠错。

**触发路径**

1. 在终端按 Ctrl-C，或执行 `kill <pid>`。
2. 页面断线，看起来像已退出，实际进程还挂着。再按 Ctrl-C 也没用，因为 tokio 的信号处理器仍然注册着。
3. 测试者另开终端启动新 daemon，或者 Tauri 壳发现 4310 空闲、自己拉起一个（`apps/polyclave-app/src-tauri/src/shell.rs:62-92`）。
4. 新 daemon 的 `recover()` 和旧进程的 `settle()` 互相覆盖同一条 turn 的结论：
   - `recover()` 一侧：同 boot 时杀掉旧 supervisor（`crates/polyclave-core/src/recovery.rs:40-50`），并删除 released 标记（`recovery.rs:186-205`）。
   - `settle()` 一侧：`runner.rs:621` 执行 `UPDATE turns … WHERE id=?1`，没有 `status='running'` 守卫。
5. 还有一种更糟的情况：旧进程在新 daemon 恢复之后又插入一条纠错 turn，然后被 `kill -9`。这条 `running` turn 挂在旧 host id 下，直到下一次重启前，retry 和 resolve 都返回 409。

**离线测试为什么没拦住**：路由测试都是直接构造 `App`，恢复测试是手工插入 stale 行。没有任何测试让真实二进制去接收信号。

**最小修复方向**

- 关停时，先对 runner 里所有活动的 Run 调 `cancel`，并有界等待。
- 使用 `Runtime::shutdown_timeout`。
- 把 host lock 挪到 `main` 里持有，等 runtime 关停之后再释放。
- `settle` 更新 turns 时加上 `AND status='running'`。

**真机规避**：重启一律用 `kill -9`。

### P0-3　PR Gate 的整个生命周期同步跑在 Hub 的一次 MCP `tools/call` 里，必然被 Hub CLI 的超时掐断，返工链路走不完

生命周期指：推送 → 评审 → Attempt B 返工 → 复审 → 等人批准。

**位置**

- `bins/polyclaved/src/hub_api/http.rs:57`：Hub 的 MCP handler 内联执行 `hub.call_tool(...).await`。
- `bins/polyclaved/src/hub_api/tools.rs:113-166`：`run_pr_gate` 内联执行 `execute_pr_gate(&deps, req).await`。
- `crates/polyclave-hub/src/pr_gate.rs:1019-1238`：评审和返工循环。其中 `:1139` 是 `exec.revise_pr(...).await`。
- `bins/polyclaved/src/hub_api.rs:461-482`：`revise_pr` 会等 Worker 线程 join，也就是等完一整轮真实 Worker。
- `crates/polyclave-hub/src/cli_provider.rs:48-63`：Codex Hub 的 `-c` 没有设置 `mcp_servers.host.tool_timeout_sec`。
- `crates/polyclave-hub/src/cli_provider.rs:515`、`:634`：Hub CLI 每轮有 600 s 硬上限。
- `crates/polyclave-store/src/hub.rs:665`：默认 Hub 是 Codex CLI。

**触发路径**

1. UI 没有新建 Gate 的入口，`apps/polyclave-app/ui/src/views/inspector.ts:333` 的空态只有一句说明。所以用户只能在对话里让 Hub 调 `run_pr_gate`。
2. Codex 的 MCP 工具调用默认 60 s 超时（Codex `tool_timeout_sec` 的默认值，需真机确认）。换成 Claude Hub 也逃不过 600 s 硬上限。
3. 客户端放弃请求，连接关闭，hyper 丢弃 handler future，循环停在 `reviewing` 或 `revise_requested`。
4. Attempt B 的 Worker 线程仍会跑完，R1 也可能接受 B。但 B 不会被推送，不会复审，Gate 也进不了 `awaiting_human_approval`。
5. 此时重跑 Gate 会新建 G2。G2 的首推要求远端分支不存在，或已经等于 B（`pr_gate.rs:416-421`）。可远端仍是 A，于是 `push_refused` 升级，死路。
6. 启动时也没有任何逻辑去恢复处于 `reviewing` 的 Gate。
7. HTTP 入口 `bins/polyclaved/src/hub_api/http.rs:720` 同样是内联执行。手机锁屏或刷新页面，会造成一样的中断。

**离线测试为什么没拦住**：测试里的 reviewer 和 revise executor 都是即时返回的假实现。Hub 工具测试直接调 `call_tool`，不经过一个会超时的 MCP 客户端。

**最小修复方向**

- `run_pr_gate` 立即返回 gate id，生命周期放进由 Hub lifecycle 持有的后台任务。
- 启动时，把处于 `reviewing` / `revise_requested` 的 Gate 恢复，或者明确置为失败。
- 重跑 Gate 时，允许接管"远端 tip 等于本 Run 上一个已验证 SHA"的分支。

### P0-4　最后一步：人工批准时 PR 往往已经是 CLEAN，`enablePullRequestAutoMerge` 被 GitHub 拒绝，Gate 卡死在 `approved`，而且无法再批准

**位置**

- `crates/polyclave-hub/src/scm.rs:608-640`：唯一的合并路径是 `enablePullRequestAutoMerge`（SQUASH）。没有 `mergePullRequest` 兜底，也不读 `mergeStateStatus`。
- `crates/polyclave-hub/src/pr_gate.rs:1066-1082`：Reviewer 账号在人工批准**之前**就以 APPROVE 提交了 review。
- `crates/polyclave-hub/src/scm.rs:465-495`：preflight 要求至少 1 个必需审批。Reviewer 的 APPROVE 正好满足这一条。
- `crates/polyclave-hub/src/pr_gate.rs:1345-1349`：GraphQL 错误被当作确定答复，于是执行 `disarm_auto_merge(&armed.id, PrGateStatus::Approved)`。
- `crates/polyclave-store/src/stage2.rs:811`：批准要求状态是 `AwaitingHumanApproval`，所以之后永远返回 409。
- `bins/polyclaved/src/hub_api/http.rs:584-597`：GitHub 给的原因被吞掉，变成 500 "Host operation failed"。

**触发路径**

1. 手机上看完同 SHA 的测试，此时 CI 已结束，点 Approve。
2. `approve_pr_gate` → `arm_and_enable`。
3. PR 已经可以立即合并，GitHub 返回 "Pull request is in clean status"。
4. Gate 被置为 `approved`，没有武装，也没有合并。

**离线测试为什么没拦住**：`scm.rs` 测试里的假 `/graphql` 对 enable 一律返回成功。

**最小修复方向**

- 先查 `mergeStateStatus`。状态为 `CLEAN` / `HAS_HOOKS` / `UNSTABLE` 时，直接调 `mergePullRequest(input:{pullRequestId, expectedHeadOid, mergeMethod})`。
- 遇到确定性拒绝时，把 Gate 退回 `awaiting_human_approval`，并把 GitHub 原文（脱敏后）交给 UI。

### P0-5　安全红线，条件触发：Gate 已武装时再按一次"Run PR Gate"，GitHub 可能合并一个没人批准过的 SHA

**位置**

- `apps/polyclave-app/ui/src/views/inspector.ts:380-385`："Run PR Gate"按钮在武装状态下照样显示。
- `bins/polyclaved/src/hub_api.rs:1096-1132`：由已有的 Gate 反查 Run，沿用同一个分支（默认 `polyclave/<run>`）。
- `crates/polyclave-hub/src/pr_gate.rs:773-783`：每次运行都 `create_pr_gate`。`crates/polyclave-store/src/stage2.rs:622-659` 既无唯一性约束，也不检查兄弟 Gate。
- `crates/polyclave-hub/src/pr_gate.rs:416-421`：远端 tip 已经等于这个 SHA 时，首推直接通过。
- `crates/polyclave-hub/src/pr_gate.rs:1189-1199`：返工推送只以**本 Gate** 的 head 作为租约。
- `crates/polyclave-hub/src/scm_observer.rs:298-301`：一观察到 merged 就置 `Merged`，不比较合入的 head 和批准的 SHA。

**触发路径**

1. G1 对 B 已批准并武装。CI 未完成时 enable 能成功。
2. 用户按"Run PR Gate"，或者 Hub LLM 再调一次 `run_pr_gate`，生成 G2。
3. G2 复审 B。如果 LLM 这次给出 revise，就产生 Attempt C。
4. C 由有写权限的 bot 推上同一分支，租约是 B，推送成功。
5. Reviewer 账号批准 C。
6. G1 的 auto-merge 仍然开着。GitHub 只在**没有写权限**的人推送时才自动关闭 auto-merge，而 `expectedHeadOid` 只在 enable 那一刻校验。
7. GitHub 合并了 C，可人只批准过 B。

**离线测试为什么没拦住**：没有同一个 Run 带两个 Gate 的测试。

**最小修复方向**

- 同一个 Run 下存在 `auto_merge_armed` 或 `awaiting_human_approval` 的 Gate 时，拒绝 `run_pr_gate` 和 `begin_revision`。或者先确认 `disablePullRequestAutoMerge` 成功再继续。
- 武装状态下隐藏这个按钮。
- observer 看到 merged 时，核对 PR head 和武装的 SHA，不一致就告警。

**真机规避**：修复前，武装状态下不要重跑 Gate。

---

## 3. P1：严重体验缺陷与边界风险

### P1-1　前端重启恢复只能恢复一次，手机端重连后 `S.live` 永远不清空

- **恢复只生效一次**：`apps/polyclave-app/ui/src/app.ts:271`、`:278` 恢复后重新调用的 `follow(...)` 没有挂 `.catch`。第二次重启时抛出的 `Unauthorized` 成了未处理的 rejection，SSE 静默停止，状态栏却还显示"Local daemon connected"。如果页面首次加载就碰到 401，则第一次重启就会如此。
- **手机端残留 live 状态**：
  - 设备令牌跨重启仍然有效，`seq` 是 AUTOINCREMENT。手机带着旧的 `Last-Event-ID` 重连（`apps/polyclave-app/ui/src/api/sse.ts:84-133`），拿到的是正常增量。服务端（`bins/polyclaved/src/routes.rs:385-442`）不会发 `resync_required`。
  - 而 `S.live` 只在收到 `resync_required` 或 401 时清空（`app.ts:126`、`:246`）。
  - 被杀那一轮的 `finished` 事件永远不会到。于是该会话的"Thinking / Writing"框和 Cancel 按钮（`apps/polyclave-app/ui/src/views/chat.ts:183-194`）、Run 卡片上的最后 140 字（`chat.ts:78`）、状态栏计数都会一直留着。
- **浏览器桌面页**：`sse.ts:52-55`、`:63-66` 重连时仍读 sessionStorage 里的旧令牌，必然弹令牌框，要从终端复制新的 `#token=` URL。Tauri 壳会重读 `local-auth.token`，不受影响。

**离线测试为什么没拦住**：浏览器测试只覆盖单次 401 和单次 resync。

**修复方向**

- 服务端在 SSE 首帧下发 daemon 实例 id，或者把实例 id 编进事件 id。实例变了就发 `resync_required`。
- 客户端把 `follow` / `recoverAuth` 写成循环，任何重连都清空 `S.live`。

### P1-2　macOS 同 boot 重启必然作废当前 Attempt，而且 3 次 Attempt 的预算正好被本故事用光

- **结果被作废**：
  - `crates/polyclave-core/src/recovery.rs:57-61`：同 boot 且已 release，判为 `WriterCheck::Possible`。
  - `crates/polyclave-core/src/classify.rs:38-41`：还没看 receipt 就返回 needs_review。
  - `crates/polyclave-core/src/runner.rs:627`：Attempt 置为 `cancelled`。
  - 即使被杀前 `submit_result` 已被接受、receipt 等于镜像 tip，也拿不到 `result_sha`。
- **只能从头重来**：选 Accept 会得到 `result_source='user'`，而 `bins/polyclaved/src/hub_api.rs:1144-1149` 的 PR Gate 拒收手工接受。只能选 Allow retry，从 base 重开一个新 Attempt。
- **预算刚好耗尽**：`crates/polyclave-store/src/schema.sql:86` 中 `max_attempts` 默认为 3，而 `crates/polyclave-core/src/runs.rs:367-371` 显示返工（`begin_revision`）也消耗 Attempt。
  - 被杀的 A1 + 重试的 A2 + 返工的 A3，正好 3 次。
  - 再多一轮评审意见，或者再有一次启动失败，就是 `BudgetExceeded`。

**离线测试为什么没拦住**：`released_same_boot_uses_platform_writer_guarantee` 这个用例没有 receipt。也没有"重启 + 返工"的组合用例。

**修复方向**

- Codex 和 Claude 只能通过宿主 MCP 改动镜像，而宿主 MCP 按 host id 隔离。对它们来说，`Possible` 不应否决"receipt 等于镜像 tip"的结果。
- 或者让返工不计入 `max_attempts`，或者提高默认值。

**真机注意**：重启后要手动 Allow retry，再点 Retry。本次故事里不能再出现第二轮返工。

### P1-3　真实 CLI 失败时零诊断

- `crates/polyclave-core/src/runner.rs:453-458`：Worker 的 stderr 全部丢弃。
- `crates/polyclave-adapters/src/codex.rs:76-95` 忽略 `error` 类事件。`crates/polyclave-adapters/src/claude.rs:270-277` 只取 `is_error`，不取错误文本。
- UI 只显示一句"The turn ended without finishing"（`app.ts:157`）。

真机上最常见的失败，比如未登录、参数不被当前版本接受、代理不通，全都表现为同一句话。离线的 fake CLI 永远成功，所以没被发现。

**修复方向**

- 保留 stderr 尾部的几 KB，沿用 token 过滤，写入 Inbox warning。
- 解析并展示 codex 的 `error` / `turn.failed` 事件，以及 claude 的 `result.result` 文本。

### P1-4　环境白名单剥掉了代理和 API key，隔离 home 也不带 vendor 配置

- `crates/polyclave-adapters/src/lib.rs:214-240` 的白名单里没有下面这些变量：
  - 代理：`HTTPS_PROXY`、`HTTP_PROXY`、`ALL_PROXY`、`NO_PROXY`
  - 密钥：`OPENAI_API_KEY`、`ANTHROPIC_API_KEY`
- `crates/polyclave-adapters/src/lib.rs:128-133`：隔离 home 只链接登录文件和 `skills`，不含 `config.toml`。用户自定义的 `model_provider` / `base_url` 因此丢失。
- Worker 和 Hub 都经 supervisor 执行 `env_clear`（`crates/polyclave-os/src/unix.rs:99-100`）。
- Claude 的 Seatbelt 还禁止连接本机代理端口（`claude.rs:92-94` 只放行 MCP 端口）。

在依赖环境变量代理或中转 provider 的机器上，Worker 和 Hub 会直接连不上模型 API。再叠加 P1-3，没有任何提示。

**修复方向**

- 白名单加入代理变量。
- 给隔离 home 提供显式的 provider 配置透传。
- README 写明这些要求。

### P1-5　从零配置时的死路：GitHub 前置条件苛刻，失败原因被吞，文档缺失

- **preflight 苛刻且吞掉原因**
  - `crates/polyclave-hub/src/scm.rs:465-495`：要求同时满足经典分支保护、至少 1 个必需审批、仓库允许 auto-merge、仓库允许 squash。
  - `crates/polyclave-hub/src/scm.rs:335-337`：只有 404 被视作"无保护"。以下情况都会失败：
    - 免费计划上的私有仓库返回 403；
    - bot 不是管理员，读不到保护规则；
    - 仓库改用了 rulesets。
  - `crates/polyclave-hub/src/pr_gate.rs:838-845`：失败时丢弃 `issues`，只回 409 "Request refused in the current state"。
- **GitHub 账号与令牌配置**
  - 需要两个不同的 GitHub 账号（`scm.rs:44` 要求 bot 和 reviewer 不能相同）。
  - 令牌只能手工写进钥匙串：service 为 `Polyclave.GitHub`，account 为 `bot_token` 和 `reviewer_token`。Tauri 端 `apps/polyclave-app/src-tauri/src/keyring.rs:11-31` 只能保存 provider profile 的绑定。
  - daemon 只在启动时读一次令牌（`bins/polyclaved/src/main.rs:97`、`bins/polyclaved/src/hub_api.rs:725-750`）。这次读取和 `reconcile_auto_merge` 都在写 `local-auth.token`、开始 serve 之前同步执行。
  - 如果钥匙串弹出授权框，daemon 就一直不可用，Tauri 的 6 s 就绪检查（`shell.rs:100-140`）随之报错。
- **README 缺失**：`README.md:54-71` 写的是"reads two environment variables"。以下内容都没提：
  - `POLYCLAVE_TAILSCALE_ORIGIN`：不设置，QR 就不可用（`bins/polyclaved/src/hub_api.rs:652`、`bins/polyclaved/src/hub_api/http.rs:786-788`）；
  - GitHub 令牌和双账号；
  - 仓库需要的设置；
  - `tailscale serve` 的确切命令。
- **无建 Gate 入口**：UI 没有"为已完成的 Run 新建 PR Gate"的入口（`inspector.ts:333`）。只能靠 Hub LLM 正确填写 `repo_slug`、`branch`、`pr_title` 去调工具。

**修复方向**

- 把 preflight 的 `issues` 透传到 Hub notice 和 HTTP 响应。
- 钥匙串读取移到 serve 之后的后台任务，并支持热加载。
- README 补全真机配置清单。

### P1-6　外部调用都没有超时，Reviewer 输出又脆弱，Gate 会静默卡在 `reviewing`

- **没有超时**
  - `crates/polyclave-hub/src/scm.rs:279-283`：reqwest client 没有 `timeout` / `connect_timeout`。
  - `crates/polyclave-hub/src/pr_gate.rs:341-342`、`:430-436`：`ls-remote` 和 `push` 用 `.output()`，没有期限。
  - `bins/polyclaved/src/hub_api.rs:187-256`：Reviewer CLI 不走 supervisor，也没有期限。
- **Reviewer 输出脆弱**：`bins/polyclaved/src/hub_api.rs:276-290` 要求 Reviewer 回复是纯 JSON，只容忍代码围栏。模型多说一句话，就是 `Protocol` 错误。
- **失败后静默卡住**：`crates/polyclave-hub/src/pr_gate.rs:1060-1064` 任何一步失败都经 `?` 直接返回，Gate 停在 `reviewing`，没有 Hub notice。
- **Pause 也会挂住**：卡住的 `enable_auto_merge` 持有 `pr_gate.rs:1256` 的锁，`pause_all`（`pr_gate.rs:1391`）跟着挂起。

**修复方向**

- 统一加超时。
- Reviewer 走 supervisor，并设 deadline。
- JSON 提取改为"取最后一个 JSON 对象"。提取失败时，把 Gate 置为 `escalated` 并发 notice。

---

## 4. 必须靠真机验证的假设

| # | 待验证假设 | 真机操作 | 预期结果 | 失败信号 |
|---|---|---|---|---|
| 1 | Tailscale Serve 会透传原始 `Host`，并注入或覆盖 `Tailscale-User-Login`。`auth.rs:80-99` 和 `routes.rs:330-366` 都依赖 Host 等于手机访问的 https 主机名。 | 运行 `tailscale serve --bg 4310`；设置 `POLYCLAVE_TAILSCALE_ORIGIN=https://<机器>.<tailnet>.ts.net` 后重启 daemon；手机扫码配对，刷新页面，在 375 px 下点任意 POST（如 Approve）。 | exchange 返回 200；之后的 GET / POST 都是 200；设备列表里出现正确的 peer identity。 | exchange 或 POST 返回 403：Host 被改写为 `127.0.0.1:4310`，Origin 不匹配。返回 401：手机是 tagged 设备，或经 Funnel 访问，没有身份头。 |
| 2 | 本机安装的 Codex 版本接受 Worker 和 Hub 的全部参数（见 `codex.rs:16-57`、`cli_provider.rs:48-75`）。涉及：放在 `exec resume` 之后的 `--json --skip-git-repo-check`；`-c mcp_servers.host.default_tools_approval_mode`、`bearer_token_env_var`、`mcp_servers.host.required=true`；以及 Hub 的 `features.shell_tool=false`、`features.remote_plugin=false`、`web_search="disabled"`。 | Codex Worker 跑一轮后，发一条 worker-chat（走 resume）；在 Hub 发一条消息。 | 第二轮复用同一个 `agent_thread_id`，`submit_result` 被接受；Hub 正常回复。 | 进程秒退；没有 thread id；Hub 显示"turn ended without finishing"。受 P1-3 影响，要在终端用同样参数手工复现才能看到原因。 |
| 3 | 隔离的 `CLAUDE_CONFIG_DIR` 加上 `CLAUDE_SECURESTORAGE_CONFIG_DIR`，能让不进沙箱的 Claude Reviewer / Hub 读到用户现有的登录。用户没设 `CLAUDE_CONFIG_DIR` 时，该变量会被置为空串（`lib.rs:107-109`），空串的语义未知。 | Worker 选 Codex、Reviewer 选 Claude，跑一次 PR Gate。 | Reviewer 在 GitHub 上提交了 review。 | Gate 停在 `reviewing`，没有 review：未登录，或 `Protocol` 错误。 |
| 4 | P0-4 和 P0-5 依赖的两条 GitHub 语义：①PR 已是 CLEAN 时 enable auto-merge 会被拒绝；②有写权限的人推送不会关闭 auto-merge。 | 测试仓库开经典分支保护（1 个必需审批），开启 auto-merge 和 squash，Reviewer 账号有写权限。先在 CI 全绿后从手机批准；再找一个 CI 未完成的 PR 批准，然后用 bot 推一个新提交。 | 按当前代码：前者复现"clean status"，Gate 卡在 `approved`；后者 auto-merge 保持开启。 | 实际行为与上述相反，则相应调整 P0-4 / P0-5 的修复优先级。 |
| 5 | 用 `kill -9` 重启时，进程和状态都正确；macOS 的 `kern.boottime` 在睡眠唤醒前后保持稳定（`recovery.rs:41` 按微秒比较 boot 时间）。 | Worker 运行中执行 `kill -9 <polyclaved>`；3 秒内运行 `ps -ax -o pid,pgid,command`，查看有没有 codex / claude 进程；重启 daemon，查看 Tauri 桌面和已配对的手机页；另记录一次睡眠唤醒前后的 `sysctl kern.boottime`。 | 没有孤儿进程；Run 显示 needs_review（"a writer may still have access…"）；Allow retry 后能开新 Attempt；boottime 不变。 | 孤儿进程仍在写 worktree；Run 卡在 running，或 Retry 返回 409；手机页的 live 框一直残留（P1-1）；boottime 变化，导致同 boot 的重启被当成重新开机。 |

---

## 5. 安全阀：暂停模块的高危安全漏洞

**无。**

我检查过的内容：

- `/mesh` 路由挂在 `auth::require` 之外（`bins/polyclaved/src/routes.rs:62-63`）。但 `mesh_dispatch` 自己校验签名令牌链和节点登记（`bins/polyclaved/src/hub_api/http.rs:1163-1200`），没有发现能直接利用的越权。
- `/mesh/health` 只暴露实例 id，不足以伪造 MCP 调用，因为 MCP 还要求每轮的一次性 token。
- 没有对 Mesh、CUA、自我进化模块做深审。

---

## 6. 总体验收放行建议

**建议先修 P0 再上真机。**

- P0-3（PR Gate 生命周期被 Hub 工具超时掐断）挡住"Worker 返工提交新版本"这一步，现场没有规避手段。
- P0-4（CLEAN 状态下无法合并，Gate 卡死）挡住"显式批准该精确 SHA"这一步，现场同样没有规避手段。
- P0-1、P0-2 有临时规避：Worker 用 Codex；重启用 `kill -9`。
- P0-5 在修复前，要避免在武装状态下重跑 Gate。

如果只想先跑通前半段（派发 → `kill -9` 重启 → 前端恢复显示），可以在上述规避下先行，边测边核对第 4 节第 1、2、5 条。
