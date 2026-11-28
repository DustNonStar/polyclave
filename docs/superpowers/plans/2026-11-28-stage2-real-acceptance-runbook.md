# Polyclave v5 Stage 2 真机端到端验收操作清单（Runbook）

- **基线提交**：`main@3b56ecb`（或最新双平台 CI 全绿的 `main`）
- **上游计划**：`docs/superpowers/plans/2026-11-28-polyclave-v5-pre-acceptance-fixes.md` 第 2 节（`V1`–`V5`）
- **规则依据**：`AGENTS.md`、`PLAN-ISSUES.md`（“Narrow the next milestone to one end-to-end user story”）
- **单故事目标**：
  > 在 Mac 上，开发者向 Worker 派发一个真实任务；运行途中宿主发生重启，重启后页面准确展示同一任务的状态；另一厂商的 Reviewer 提出修改意见，Worker 提交新版本；开发者在手机端看到新版本的 diff、同 SHA 测试结果与未完成项，并最终批准该精确 SHA。

---

## 0. 环境准备与启动前检查

### 0.1 确认双平台 CI 全绿

```sh
gh run list --branch main --limit 3
```

确认最新 `main` 提交在 `macos-latest` 与 `windows-latest` 两个 job 均为 `success`。

### 0.2 确认人工前置条件

1. **真实 CLI 登录态**：确认本机 `codex`、`claude` 已登录可用（由用户授权本轮验收消耗真实额度）。
2. **GitHub 测试仓库与双账号 Token**（用于 `V3`、`V4`）：
   - 准备一个允许推分支、开/合 PR、配置 branch protection 与 CI 的测试仓库 `<owner/repo>`，并克隆到 `/tmp/polyclave-hc/stage2-repo`。
   - 确认 macOS Keychain 服务 `Polyclave.GitHub` 下已写入两个**不同 GitHub 账号**的 Token（GitHub 不允许 PR 作者 Approve 自己的 PR）：
     - `bot_token`：推分支、开 PR、执行合并
     - `reviewer_token`：独立提交 `REQUEST_CHANGES` / `APPROVE`
   ```sh
   security find-generic-password -s Polyclave.GitHub -a bot_token >/dev/null && echo "bot_token: ok"
   security find-generic-password -s Polyclave.GitHub -a reviewer_token >/dev/null && echo "reviewer_token: ok"
   ```
3. **Tailscale Serve**（用于 `V5`）：
   ```sh
   /Applications/Tailscale.app/Contents/MacOS/Tailscale serve --bg 4310
   /Applications/Tailscale.app/Contents/MacOS/Tailscale serve status
   ```
   记下输出的 HTTPS Origin（例如 `https://<tailnet-host>.ts.net`）。

### 0.3 构建并启动 `polyclaved`（隔离状态目录）

所有测试夹具与状态目录放在 `/tmp/polyclave-hc/` 下，避免截图或日志中暴露用户主目录路径：

```sh
cd <repo-root>/apps/polyclave-app/ui && npm ci --ignore-scripts && npm run build
cd <repo-root> && cargo build --locked -p polyclaved -p polyclave-app

rm -rf /tmp/polyclave-hc/stage2-acceptance
mkdir -p /tmp/polyclave-hc/stage2-acceptance
POLYCLAVE_STATE_DIR=/tmp/polyclave-hc/stage2-acceptance \
POLYCLAVE_PORT=4310 \
POLYCLAVE_TAILSCALE_ORIGIN="https://<tailnet-host>.ts.net" \
./target/debug/polyclaved
```

保存标准输出中的 `http://127.0.0.1:4310/#token=<LOCAL_TOKEN>`，在浏览器打开桌面端（1440×900）。

---

## 1. 逐项验收步骤与通过标准（`V1`–`V5`）

### V1 · 真实 CLI 参数、认证、MCP 握手与沙箱探针

- **操作步骤**：
  1. 在桌面端注册项目 `/tmp/polyclave-hc/stage2-repo`。
  2. 在 Hub 对话中分别向 `codex` 与 `claude` Worker 派发一个最小真实改码任务（例如修改测试文件并附带注释）。
  3. 另测一条任务或命令探针，验证 Claude 在 macOS Seatbelt 下可正常解析域名并访问模型 API，但尝试读取 `~/.ssh`、`~/.aws`、`~/.config/gh`、`~/.netrc` 时被系统拒绝。
- **通过标准**：
  - `codex` 与 `claude` 均接受宿主参数并成功连入本机 MCP，完成 `commit_and_stage` 与 `submit_result`。
  - 两个 Run 在 SQLite 与页面均进入 `done` 且 `result_source == "agent"`。
  - Claude Seatbelt 允许正常域名解析与 API 认证，对敏感目录的读取返回权限拒绝（`Operation not permitted` / `EACCES`）。

### V2 · 中途重启与两端状态一致性

- **操作步骤**：
  1. **优雅关停（`SIGTERM` / `Ctrl-C`）**：派发一个持续修改多个文件的真实 Worker Run，在 Worker 正在输出流式文本/写码中途向 `polyclaved` 发送 `SIGTERM`；记录退出耗时，检查进程列表 `ps aux | grep -E 'codex|claude|polyclaved'`，随后重启 `polyclaved`。
  2. **强杀恢复（`kill -9`）**：再派发一个真实 Worker Run，中途直接 `kill -9 <polyclaved_pid>`；3 秒内检查进程列表，随后连续重启两次 `polyclaved`，并刷新桌面端（1440px）与手机端（375px）。
- **通过标准**：
  - `SIGTERM` 后 `polyclaved` 在约 5 秒内有序退出；SQLite 中对应 Run/Turn 已结算为非 `running`（`interrupted` / `needs_review`），无孤儿 `codex` / `claude` 子进程。
  - `kill -9` 后 3 秒内无孤儿进程残留；重启后 `runner.recover()` 准确结算 Run；连续两次重启后，桌面端与手机端均无 `S.live` 旧流式文本残留，页面状态与 SQLite 一致。

### V3 · 真实 GitHub 仓库、双账号与返工 `from_sha`

- **操作步骤**：
  1. 对已完成 `V1`/`V2` 的某个 `done`（`agent`）Run，在 Run 卡片点击 `Open PR Gate`，填写 `<owner/repo>`，选择**异构 Reviewer**（Worker 为 `codex` 则 Reviewer 选 `claude`，反之亦然）。
  2. 观察异步 PR Gate 推进：推送分支、创建 PR、异构 Reviewer 执行评审。
  3. 确认首轮评审给出 `REQUEST_CHANGES`（若默认通过，可由 Reviewer 账号补充一条具体返工意见并触发修订），触发 Attempt B 局部返工（只修改其中一个文件）。
  4. 观察复审提交 `APPROVE` 并进入 `awaiting_human_approval`。
- **通过标准**：
  - `preflight` 通过，且 `bot_token` 与 `reviewer_token` 对应两个不同 GitHub 账号。
  - Attempt B 局部返工提交的父节点继承 Attempt A 的 SHA（`from_sha`），Attempt A 中未在本轮改动的文件内容完整保留。
  - 同一 Run 同一时刻仅存在 1 个活跃 Gate（I1），最终停在 `awaiting_human_approval`。

### V4 · `CLEAN` PR 合并与 `auto-merge` 武装/撤回

- **操作步骤**：
  1. **分支 A（`CLEAN` PR 直接合并）**：当 GitHub checks 已全绿且 `mergeStateStatus == CLEAN` 时，批准处于 `awaiting_human_approval` 的 Gate（可结合 `V5` 在手机端完成批准）。
  2. **分支 B（CI 未完成 PR 的武装与撤回）**：新开一个触发仓库 required CI 且检查尚在运行中的 PR Gate，待进入 `awaiting_human_approval` 后点击批准，确认进入 `auto_merge_armed`。
  3. 验证武装状态下 UI 隐藏 `Run PR Gate` 按钮，且通过 API 尝试新建/重跑兄弟 Gate 被拒绝；随后触发全局 `Pause`，检查 GitHub PR 状态。
- **通过标准**：
  - 分支 A：`approve_pr_gate` 直接调用 `mergePullRequest`（带 `expectedHeadOid`），PR 立即合并，Gate 状态变为 `merged`。
  - 分支 B：武装后状态为 `auto_merge_armed`，UI 无 `Run PR Gate` 按钮；触发全局 `Pause` 后，GitHub PR 上的 auto-merge 被实际撤回。

### V5 · Tailscale Serve、375px 手机审批与设备撤销

- **操作步骤**：
  1. 在桌面端 Settings 打开设备配对二维码，使用**真实手机**通过 Tailscale 网络扫码配对；配对成功后刷新手机浏览器页面。
  2. 在 375px 手机视口从 `Needs you` 入口直达 `V3`/`V4` 的 `awaiting_human_approval` 审批卡，展开 diff、核对同 `(run_id, head_sha)` 的 CI 测试结果与 `not_done` 未决项，点击批准。
  3. 保持手机页面（SSE 长连接）打开，在桌面端对这台手机设备点击 `Revoke`。
- **通过标准**：
  - 配对链接指向 `https://<tailnet-host>.ts.net`，服务端绑定了 `Tailscale-User-Login` 身份，刷新手机页面无需重扫。
  - 375px 手机视口无横向溢出（`scrollWidth <= clientWidth`），同屏可见精确 SHA 的 diff、同 SHA 测试结果与 `not_done` 列表，并可完成批准。
  - 桌面端撤销设备后，手机端存量 SSE **立即断开**，弹出重新连接提示，且不再收到后续新事件。

---

## 2. 验收证据记录与收尾

1. **截图与测量数据**：
   - 将桌面端（1440px）与手机端（375px）关键截图转为 JPEG（质量 ≤ 70，单张 < 300 KB，总量 ≤ 15 张），保存至 `handcheck/stage2-acceptance/`（例如 `v3-from-sha.jpg`、`v5-phone-awaiting.jpg`、`v5-phone-revoked.jpg`）。
   - 记录 `handcheck/stage2-acceptance/measurements.md`（视口宽度、溢出检查、实测 PR URL 与精确 SHA）以及单故事 3 项对照指标：
     - 人类手工中继消息次数
     - 宿主重启恢复到可做下一个决策的耗时
     - 最终批准的精确 SHA 及其对应证据
2. **更新 `HANDOFF.md`**：
   - 按 `AGENTS.md` 报告格式追加 `## Stage 2 real-environment end-to-end acceptance (V1-V5)`。
   - 若验收中发现问题并修改了代码，必须先跑通全量 `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo test --locked --workspace`（以及 UI 变更时的 `tsc` / `build` / `test:browser`）。
3. **清理与隐私扫描**：
   - 停止所有测试启动的 `polyclaved` 与子进程，清理 `/tmp/polyclave-hc/stage2-acceptance` 与 `/tmp/polyclave-hc/stage2-repo`；按需关闭 `tailscale serve`（`/Applications/Tailscale.app/Contents/MacOS/Tailscale serve --bg off`）。
   - 运行 `bash scripts/privacy-scan.sh`，确认输出 `privacy-scan: clean` 后再提交并推送。
