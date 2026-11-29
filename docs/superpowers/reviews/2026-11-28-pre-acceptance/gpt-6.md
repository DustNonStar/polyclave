# Polyclave v5 真机端到端验收前独立盲审

## 1. 审查元信息

- 模型为 GPT-6（Codex），日期为 2026-11-28。
- `git rev-parse --short HEAD` 为 `0b593c7`。`HEAD`、`main` 和本地 `origin/main` 指向同一提交。
- 结论来自该提交的生产入口、SQLite 写入、Git 引用与前端消费路径。离线覆盖按测试夹具和断言核对。本次未执行测试、真实供应商 CLI、GitHub 请求或真机操作。

实际通读的核心文件与入口如下。

- 启动与鉴权：`README.md:24`、`bins/polyclaved/src/main.rs:24`、`bins/polyclaved/src/auth.rs:68`、`bins/polyclaved/src/routes.rs:34`、`apps/polyclave-app/src-tauri/src/shell.rs:30`、`apps/polyclave-app/src-tauri/src/keyring.rs:11`、`apps/polyclave-app/src-tauri/build.rs:1`、`apps/polyclave-app/src-tauri/tauri.conf.json:6`。
- Worker、MCP、镜像与恢复：`crates/polyclave-adapters/src/lib.rs:81`、`crates/polyclave-adapters/src/codex.rs:10`、`crates/polyclave-adapters/src/claude.rs:47`、`crates/polyclave-adapters/src/mcp.rs:68`、`crates/polyclave-os/src/lib.rs:198`、`crates/polyclave-os/src/unix.rs:95`、`crates/polyclave-core/src/runner.rs:215`、`crates/polyclave-core/src/runs.rs:79`、`crates/polyclave-core/src/worktree.rs:19`、`crates/polyclave-core/src/stage.rs:25`、`crates/polyclave-core/src/mirror.rs:54`、`crates/polyclave-core/src/classify.rs:23`、`crates/polyclave-core/src/recovery.rs:19`、`crates/polyclave-store/src/schema.sql:98`、`crates/polyclave-store/src/writer.rs:203`。
- PR、Reviewer、SCM 观察与配对：`bins/polyclaved/src/hub_api.rs:131`、`bins/polyclaved/src/hub_api/http.rs:573`、`bins/polyclaved/src/hub_api/tools.rs:113`、`crates/polyclave-hub/src/publish_origin.rs:75`、`crates/polyclave-hub/src/pr_gate.rs:362`、`crates/polyclave-hub/src/scm.rs:420`、`crates/polyclave-hub/src/scm_observer.rs:178`、`crates/polyclave-store/src/publish.rs:26`、`crates/polyclave-store/src/stage2.rs:620`、`crates/polyclave-store/src/stage3.rs:175`、`crates/polyclave-store/src/test_results.rs:105`。
- 浏览器端：`apps/polyclave-app/ui/src/api/sse.ts:29`、`apps/polyclave-app/ui/src/api/client.ts:36`、`apps/polyclave-app/ui/src/app.ts:80`、`apps/polyclave-app/ui/src/state/store.ts:16`、`apps/polyclave-app/ui/src/views/chat.ts:65`、`apps/polyclave-app/ui/src/views/flows.ts:42`、`apps/polyclave-app/ui/src/views/inspector.ts:300`、`apps/polyclave-app/ui/src/views/evidence.ts:29`、`apps/polyclave-app/ui/src/views/settings.ts:68`、`apps/polyclave-app/ui/src/styles/layout.css:53`、`apps/polyclave-app/ui/src/styles/inspector.css:131`。相关测试随各项引用。

## 2. P0 阻断项 / 安全红线问题

### P0-1 Worker 的文件读权限越过凭据隔离边界

- **触发路径与影响**　从 `POST /api/runs` 调度后，Runner 写入本轮 MCP token，再以同一用户身份启动 Worker。Codex 适配器设置 `CODEX_HOME`、`workspace-write` 和网络禁用，宿主状态目录却没有读禁区。默认 `workspace-write` 限制工作区外的写入，宿主同 UID 的文件权限也无法隔开读取。按该启动策略，宿主的 `local-auth.token` 和 SQLite 内其他轮次的明文 MCP token 可被低信任 Worker 读取。Claude 的 Seatbelt 屏蔽了宿主状态和钥匙串文件目录，但其 `allow file-read*` 仍允许读状态目录外、本用户可读的其他 CLI 登录文件和明文凭据，且允许对外 HTTPS 连接。见 `bins/polyclaved/src/routes.rs:168`、`crates/polyclave-core/src/runner.rs:333`、`crates/polyclave-os/src/unix.rs:95`、`crates/polyclave-os/src/unix.rs:121`、`crates/polyclave-adapters/src/codex.rs:21`、`crates/polyclave-adapters/src/codex.rs:60`、`crates/polyclave-adapters/src/claude.rs:80`、`bins/polyclaved/src/main.rs:102`、`crates/polyclave-store/src/schema.sql:126`。[Codex CLI 沙箱权限](https://learn.chatgpt.com/docs/agent-approvals-security)
- **离线覆盖缺口**　Codex 用例检查参数与环境，MCP 用例检查 token 是否有权调用。macOS Seatbelt 测试用原生沙箱验证拒读，但四个拒读哨兵都在宿主状态目录下。见 `crates/polyclave-adapters/tests/worker.rs:12`、`crates/polyclave-core/tests/worker.rs:432`、`crates/polyclave-adapters/tests/worker.rs:699`、`crates/polyclave-adapters/tests/worker.rs:758`。
- **最小修复**　用独立系统身份或有效的文件读取白名单隔开宿主账本、主 API 凭证、其他轮次及其他供应商凭据。为 CLI 单独授予本供应商登录和本轮 MCP 所需的访问，用验收哨兵验证真实进程权限。

### P0-2 同一个远端 PR 可以带着旧 SHA 的合并授权换 head

- **触发路径与影响**　批准 A 时，SQLite 与远端当前 head 都核对 A，GraphQL mutation 也携带 `expectedHeadOid=A`。但卡上的 `Run PR Gate` 仍能发起新一轮。服务端取已有 Gate 的 Run、仓库和分支，却另建一条 Gate，并能复用 tip 已等于 A 的分支和同一 PR。如果 Reviewer 要求修改，新 Gate 会向已启用 auto-merge、仍等待合并的 PR 推送已核证的 B。armed 检查只看新行，旧授权没有撤销。启动对账只看远端是否已启用，观察器只看 `merged` 就能将旧行标为已合并。宿主允许在未确认旧授权解除时换 head。若远端继续保留 auto-merge，B 可在未获人工批准时合并。见 `apps/polyclave-app/ui/src/views/inspector.ts:380`、`bins/polyclaved/src/hub_api.rs:1091`、`bins/polyclaved/src/hub_api.rs:1123`、`crates/polyclave-store/src/stage2.rs:639`、`crates/polyclave-store/src/stage2.rs:723`、`crates/polyclave-hub/src/pr_gate.rs:417`、`crates/polyclave-hub/src/pr_gate.rs:1002`、`crates/polyclave-hub/src/pr_gate.rs:1189`、`crates/polyclave-hub/src/pr_gate.rs:1285`、`crates/polyclave-hub/src/scm.rs:614`、`crates/polyclave-hub/src/pr_gate.rs:1514`、`crates/polyclave-hub/src/scm_observer.rs:298`。
- **离线覆盖缺口**　路由测试覆盖同一 Gate 上拒绝陈旧 SHA、启用正确 SHA。并发测试在同一个 Gate 交错批准与 Pause，模拟远端以布尔值记录启用。均未覆盖第二条 Gate 改写同一远端 PR 的 head。见 `bins/polyclaved/src/hub_api/tests.rs:1669`、`crates/polyclave-hub/src/pr_gate.rs:2278`、`crates/polyclave-hub/src/pr_gate.rs:2439`。
- **最小修复**　以规范化仓库和远端 ref／PR 身份约束唯一有效 Gate。换 head 前先确认远端解除旧授权，对账同时比较远端 head 与批准 SHA，最终合并动作需要原子的 SHA 前置条件，或冻结已批准的 head 至合并。

### P0-3 已撤销的手机凭证仍能在原 SSE 连接读到新数据

- **触发路径与影响**　扫码交换在 SQLite 中绑定设备 token 哈希和代理身份。`GET /api/events` 建连时通过双重校验。桌面撤销设备后，SQLite 写入 `revoked_at` 并追加变更，但已经返回的 SSE 流只轮询 change log 和进程内广播。它不保存鉴权设备标识，也不检查撤销，仍可在同一连接收到撤销后新增的 Hub 消息和实时输出，直到流因其他原因断开。Hub 消息变更含正文。见 `bins/polyclaved/src/routes.rs:316`、`crates/polyclave-store/src/stage3.rs:273`、`bins/polyclaved/src/auth.rs:114`、`bins/polyclaved/src/auth.rs:155`、`bins/polyclaved/src/hub_api/http.rs:803`、`crates/polyclave-store/src/stage3.rs:357`、`bins/polyclaved/src/routes.rs:397`、`bins/polyclaved/src/routes.rs:425`、`crates/polyclave-store/src/hub.rs:80`。
- **离线覆盖缺口**　服务端用撤销后的新 GET 验证 401，手机测试模拟撤销后主动 reload。两者都没有保留撤销前已获授权的 SSE 响应体。见 `bins/polyclaved/src/hub_api/tests.rs:2127`、`apps/polyclave-app/ui/tests/pairing-flow.mjs:107`。
- **最小修复**　将已验证的设备身份传给 SSE，撤销事务完成后取消该设备的存量订阅，并在发送边界核对撤销状态，防止并发下继续下发私人数据。

## 3. P1 严重体验 / 边界风险

### P1-1 正常重连可以恢复 SQLite 状态，却保留旧 Worker 的实时片段

- **触发路径与影响**　同一次开机中杀掉 `polyclaved`，启动恢复将旧轮次按释放标记、进程身份和 Git 证据结算，将 Turn／Attempt／Run 写入 change log。手机设备 token 仍在库中，SSE 用同一 token 和 `Last-Event-ID` 重连。游标有效时，只回放旧流的持久化变更；浏览器收到 `change` 仅刷新快照。`S.live` 在 401 恢复、`resync_required` 或 `finished` 时清理，而被杀进程没有可回放的 `finished`。Run 可正确显示中断或待核查，卡片却仍有旧实时文本；重试同一 Run 时新输出也可能接在旧文本后。Tauri 首次 401 可重新取 token，但恢复时开启的流没有接同一个错误处理器，第二次换 token 就会终止自动跟随。见 `bins/polyclaved/src/main.rs:82`、`crates/polyclave-core/src/recovery.rs:40`、`crates/polyclave-core/src/runner.rs:621`、`crates/polyclave-store/src/writer.rs:203`、`apps/polyclave-app/ui/src/api/sse.ts:84`、`apps/polyclave-app/ui/src/app.ts:121`、`apps/polyclave-app/ui/src/app.ts:245`、`apps/polyclave-app/ui/src/app.ts:270`、`apps/polyclave-app/ui/src/views/chat.ts:65`。
- **离线覆盖缺口**　浏览器重连测试强制一次 401，再以新 URL 重开文档，Run 夹具始终为 `running`。服务端游标测试只核对回放和越界重同步。见 `apps/polyclave-app/ui/tests/restart-reconnect.mjs:13`、`apps/polyclave-app/ui/tests/restart-reconnect.mjs:69`、`apps/polyclave-app/ui/tests/restart-reconnect.mjs:90`、`bins/polyclaved/src/routes.rs:603`。
- **最小修复**　新流建立时清掉无法回放的实时片段，并用宿主实例及 Turn／Attempt 身份对齐快照与实时输出。把 401 和 Tauri 重新取证并入同一个可重复的连接循环。

### P1-2 宿主代提交把返工的首个提交接到 Run 原始基线

- **触发路径与影响**　Reviewer 的 `revise` 令生产 executor 创建新 Attempt，SQLite 记录 `from_sha=A`，新工作树确实 checkout A。但新 Attempt 的 staging ref 起初不存在，`commit_and_stage` 此时用 Run 原始 `base_sha` 当父节点并初始化索引。若 Worker 只提交本轮修过的路径，A 在其他路径上的改动会从 B 丢失。即使全量暂存保留文件，B 仍会是 A 的兄弟提交。R1 核对回执与镜像 tip，并按 Run 原始基线检查祖先与 trailer，因此仍可能签收未继承 A 的 B。此时已有的本地 `polyclave/<runId>` 无法快进到 B，只留下 A 与回拉警告；禁止非快进更新的远端也会拒绝返工推送。见 `crates/polyclave-hub/src/pr_gate.rs:1132`、`bins/polyclaved/src/hub_api.rs:461`、`crates/polyclave-core/src/runs.rs:422`、`crates/polyclave-core/src/worktree.rs:64`、`crates/polyclave-core/src/worktree.rs:119`、`crates/polyclave-core/src/stage.rs:94`、`crates/polyclave-core/src/stage.rs:130`、`crates/polyclave-core/src/stage.rs:141`、`crates/polyclave-adapters/src/mcp.rs:232`、`crates/polyclave-core/src/mirror.rs:388`、`crates/polyclave-core/src/mirror.rs:453`、`crates/polyclave-core/src/runs.rs:724`、`crates/polyclave-hub/src/pr_gate.rs:423`。
- **离线覆盖缺口**　返工集成测试检查 `from_sha` 和新回执，但假 Worker 自己以 checkout 的 HEAD 执行 Git 提交与推送，绕开生产代提交。真实 broker 测试从 `TurnMode::Start` 开始，覆盖首轮的 scope、token 和 R1。见 `bins/polyclaved/src/hub_api/tests.rs:1105`、`bins/polyclaved/src/hub_api/tests.rs:1134`、`tests/fixtures/fake_agent.rs:85`、`tests/fixtures/fake_agent.rs:131`、`crates/polyclave-core/tests/worker.rs:395`。
- **最小修复**　首笔 broker 提交从持久化 `from_sha` 所指的已核证镜像引用建立父节点与索引，并校验该引用。用只修改第二个文件的返工覆盖提交父节点、A 的未改文件和本地回拉。

### P1-3 手机批准页把证据拆开，并静默丢弃长 diff 的尾部

- **触发路径与影响**　PR Gate 卡用 Gate ID 读取镜像 diff，提交卡上的完整 `head_sha`。它展示 scope、历史评审和 diff。CI 行与 Worker 的 `receipt_not_done` 在 Runs 子页，读取 Run 当前结果和当前 Attempt，批准卡没有以 Gate head 请求或核对这些证据。重跑 Gate 或切换 Attempt 时，两处可以显示不同的 SHA。即便 SHA 一致，`diffPanel` 也只渲染前 400 行，截断提示只检查服务端按字节计算的 `truncated`。一份低于 24 KB 审查上限、超过 400 行的补丁，会无提示少显示尾部，批准按钮仍然可用。见 `bins/polyclaved/src/hub_api.rs:1008`、`crates/polyclave-hub/src/pr_gate.rs:29`、`crates/polyclave-hub/src/pr_gate.rs:106`、`apps/polyclave-app/ui/src/views/inspector.ts:301`、`apps/polyclave-app/ui/src/views/inspector.ts:316`、`apps/polyclave-app/ui/src/views/inspector.ts:360`、`apps/polyclave-app/ui/src/views/inspector.ts:400`、`apps/polyclave-app/ui/src/views/inspector.ts:429`、`bins/polyclaved/src/routes.rs:157`、`crates/polyclave-core/src/runs.rs:543`、`apps/polyclave-app/ui/src/views/evidence.ts:135`。
- **离线覆盖缺口**　PR Gate 测试用很短的 diff 验证 POST 的 SHA，另一份测试只在 Runs 卡验 CI 与未决项。没有在同一 Gate 卡核对 B 的全部证据，也没有检查第 401 行。见 `apps/polyclave-app/ui/tests/pr-gate-approval.mjs:36`、`apps/polyclave-app/ui/tests/pr-gate-approval.mjs:91`、`apps/polyclave-app/ui/tests/approval-card.mjs:234`。
- **最小修复**　由 Gate 读取 `(run_id, head_sha)` 的测试、回执和未决项，将它们与同 SHA diff 放在批准卡上。核对响应的 SHA，完整渲染补丁或提供带剩余行数的分段浏览。

### P1-4 同一 SHA 的 check-runs 更新后，旧证据仍能决定当前颜色

- **触发路径与影响**　SCM 客户端按 SHA 分页，后页失败可写未读全标记。一次完整轮询只按 `(run, sha, source, name, check_id)` upsert 并清除未读全标记。若同 SHA 的新 check run 在响应中替换旧 ID，旧失败或 pending 行仍留在 SQLite。Runs API 把所有历史行返回给手机，UI 遇到任一失败或 pending 就显示 Failed 或 Running。若第一页或随后的评论／评审请求失败，整轮提前退出，已有 CI 结果也不会被标为过期。见 `crates/polyclave-hub/src/scm.rs:710`、`crates/polyclave-hub/src/scm.rs:720`、`crates/polyclave-hub/src/scm.rs:756`、`crates/polyclave-hub/src/scm_observer.rs:178`、`crates/polyclave-hub/src/scm_observer.rs:224`、`crates/polyclave-hub/src/scm_observer.rs:277`、`crates/polyclave-store/src/test_results.rs:146`、`crates/polyclave-store/src/test_results.rs:175`、`crates/polyclave-core/src/runs.rs:556`、`apps/polyclave-app/ui/src/views/evidence.ts:99`。
- **离线覆盖缺口**　分页夹具将相同 ID 从 pending 改成失败，另一个用例让后页不完整并验证标记清除。夹具里的评论和评审请求一直成功，没有覆盖 ID 被替换或已有证据时第一页失败。见 `crates/polyclave-hub/src/scm_observer.rs:698`、`crates/polyclave-hub/src/scm_observer.rs:765`、`crates/polyclave-hub/src/scm_observer.rs:814`。
- **最小修复**　按 Run／SHA 原子更新完整的 CI 快照，保留独立的历史记录和 Worker 自报。首页拉取失败要显式标记证据过期，并独立处理评论与评审的网络错误。

### P1-5 GraphQL 拒绝会让手机失去重试入口，撤销失败也会被误记

- **触发路径与影响**　批准 POST 先将 SQLite 状态置为 `approved`，再置 armed 并发出 GraphQL。若启用明确被拒绝，错误分支清除 armed 和远端意图，状态停在 `approved`。HTTP 返回失败，但后台只接受 `awaiting_human_approval` 的批准，手机按钮也只在该状态出现。Pause 及启动对账则把 GraphQL 错误和 HTTP 4xx 归为确定结果。若权限不足导致撤销失败，本地仍会清账为 `paused`，而下次对账只查仍 armed 的行。见 `bins/polyclaved/src/hub_api/http.rs:619`、`crates/polyclave-store/src/stage2.rs:807`、`crates/polyclave-hub/src/pr_gate.rs:736`、`crates/polyclave-hub/src/pr_gate.rs:1336`、`crates/polyclave-hub/src/pr_gate.rs:1409`、`crates/polyclave-hub/src/pr_gate.rs:1483`、`crates/polyclave-store/src/stage2.rs:889`、`crates/polyclave-store/src/stage2.rs:956`、`apps/polyclave-app/ui/src/views/inspector.ts:368`。
- **离线覆盖缺口**　明确拒绝用例只断言清除 armed 和远端意图，没有再走手机批准接口。撤销模拟覆盖成功与丢失响应，没有覆盖权限拒绝后远端仍启用。见 `crates/polyclave-hub/src/pr_gate.rs:2307`、`crates/polyclave-hub/src/pr_gate.rs:2818`。
- **最小修复**　明确拒绝启用时保留可重试的同 SHA 状态，并将可操作的错误带回手机。只有 mutation 确认成功或重新读取确认已关闭时才清除撤销记录。

### P1-6 按 README 从零启动，首个 PR Gate 和手机配对缺少配置步骤

- **触发路径与影响**　README 给出的启动流程会启动 loopback daemon 和开发版 Tauri。仓库注册只创建 Hub，首个 Gate 还需要 `repo_slug` 与显式异构 Reviewer，或已登记的异构 manager。空白 PR Gates 页没有启动入口，按钮只接受已有 Gate。daemon 仅在启动时读取 GitHub Bot／Reviewer 钥匙串项，缺项会让 SCM 保持未配置；Tauri 保存控件仅绑定模型供应商。README 的 Serve 命令也没有将 HTTPS 地址配置到 `POLYCLAVE_TAILSCALE_ORIGIN`，因此票据能生成，`qr_uri` 仍为空。手工配置后可从已认证的 HTTP 或 Hub tool 启动首个 Gate。见 `README.md:24`、`README.md:54`、`README.md:61`、`bins/polyclaved/src/routes.rs:281`、`bins/polyclaved/src/hub_api.rs:651`、`bins/polyclaved/src/hub_api.rs:725`、`bins/polyclaved/src/hub_api.rs:967`、`bins/polyclaved/src/hub_api.rs:1123`、`bins/polyclaved/src/hub_api.rs:1167`、`bins/polyclaved/src/hub_api/http.rs:786`、`bins/polyclaved/src/hub_api/tools.rs:113`、`apps/polyclave-app/ui/src/views/settings.ts:68`、`apps/polyclave-app/ui/src/views/settings.ts:92`、`apps/polyclave-app/ui/src/views/inspector.ts:326`。
- **离线覆盖缺口**　路由测试注入 SCM、pusher、Reviewer 和默认 Reviewer 再请求。浏览器测试从已有 Gate 开始，没有经过空状态、真实钥匙串和首次配置。见 `bins/polyclaved/src/hub_api/tests.rs:1604`、`apps/polyclave-app/ui/tests/pr-gate-approval.mjs:15`。
- **最小修复**　集中说明原生钥匙串、两账号权限、远端基线保护、启动进程环境和首个 Gate 请求。给 R1 已核证的 Run 一个可填写仓库与 Reviewer 的入口，并显示缺失的启动配置。

## 4. 必须靠真机验证的假设清单

以下验证使用验收专用工作区、账号和无敏感信息的哨兵。记录完整 SHA、状态与结果。

| 待验证假设 | 真机操作动作 | 预期结果 | 失败信号 |
| --- | --- | --- | --- |
| 干净 macOS 起机后，Tauri、daemon 与原生钥匙串能协同工作 | 从空状态目录按 README 构建 UI 与两个二进制，用同一配置启动 daemon 和 Tauri。确认 CLI 在 daemon 的 PATH 中，配置原生钥匙串项与实际 Serve HTTPS Origin。关闭窗口再打开。 | WKWebView 可注册仓库、发消息和派发。关窗后 daemon 仍持有状态锁。GitHub 预检可读，Settings 能生成可打开的 QR。 | 仅显示占位壳、4310 或状态锁冲突、系统钥匙串拒绝、SCM 未配置、QR 无链接。 |
| 两家真实 CLI 兼容当前的认证、非交互参数及本轮 MCP | 使用当前安装版本和实际登录方式，各运行一次小任务，确认首轮和同 Attempt 续接。用哨兵确认沙箱，并让 Worker 完成代提交与回执。用异构真实 CLI Reviewer 对小 diff 返回 `revise`。 | 真实 CLI 加载本轮工具，旧 token 失效，允许的文件能改，宿主哨兵隔离。镜像 tip、回执 SHA 与 R1 一致，Reviewer 返回可解析的判定。 | 参数／认证退出、MCP 初始化失败、登录无法续期、读写边界放开、回执缺失或 Reviewer 挂住。可对照 [Codex CLI 参考](https://learn.chatgpt.com/docs/cli/reference) 与 [Claude Code CLI 参考](https://code.claude.com/docs/en/cli-reference)。 |
| 同次开机重启后状态准确，手机可用持久凭证续流 | 让真实 Worker 先发出可辨认的实时文本，在工作中杀掉并重启 daemon，保持 Tauri 和已配对手机页面打开。恢复后按 UI 的实际状态走允许重试。 | 能区分旧 Attempt 的关闭与新 Attempt 的运行。SQLite 没有重复回执，主机 token 轮换，手机无需重扫，旧实时片段不会混入新 Attempt。 | UI 留在 Running、夹杂旧输出、token 再次轮换后无法更新，或已判定有残余写入风险的 Attempt 又被用于写入。 |
| GitHub 的检验、评审和 GraphQL 能遵守 SHA 门禁 | 在验收仓库的受保护基线上发布 A，经异构 Reviewer 要求修改后由宿主 broker 交付 B。等候 B 的 CI 并核对相同 commit 上的重试结果。用验收 PR 核对实际批准及 Pause 的远端结果，同时覆盖一个已经就绪的 PR。 | 本地回拉与远端 PR head 同为 B。CI 证据来自 B，A 的批准在 B 上无效。人工批准前远端尚未启用，批准后若仍等待检查，Pause 可确认撤销；已经就绪时也能得到明确、可操作的结果。 | B 非快进失败或遗失 A 的文件、CI 只有其他 SHA 的结果、GraphQL 拒绝后无法重试、远端合并状态与账本不一致。 |
| 真手机的代理身份、长期配对、批准卡和撤销均满足边界 | 用个人登录的手机经 Serve 扫码并刷新。在 375 px 级视口看 B 的长 diff、测试和未决项，核对批准请求的完整 SHA。让另一台验收设备保持 SSE 打开，再从桌面撤销该设备。 | fragment 消失，刷新后身份正确且仍登录。证据都指向 B，窄屏可读且批准发送完整 B。已撤销设备的旧流关闭，后续请求也被拒绝。 | Serve 的 Host／Origin／身份头不匹配，diff 尾部缺失，证据与批准 SHA 分离，或撤销后旧流仍收到新消息。Serve 对带标签的来源设备不填用户身份头。[Tailscale Serve 身份头](https://tailscale.com/docs/features/tailscale-serve#identity-headers) |

## 5. 安全阀：暂停模块高危安全漏洞

无。

## 6. 总体验收放行建议

**建议先修 P0 再上真机。** 先封住 Worker 的凭据读边界、保证远端 PR 的合并授权只作用于已批准的 SHA，并让设备撤销切断存量流。修复后用第 4 节记录一次完整的 Mac 到手机验收。
