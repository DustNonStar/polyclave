# Polyclave

**简体中文** | [English](README.en.md)

Polyclave 是一个轻量级、本地优先的多厂商编码 Agent 调度中枢，提供宿主级 Git 交付核证与人工批准的 PR 门禁。

它**不是一个 IDE**——没有内置代码编辑器、终端模拟器或浏览器。Polyclave 作为外部控制与核证层无缝接入你现有的电脑、编辑器、代码仓库与各家 CLI（`codex`、`claude`、`agy`、`dsh`）：由 Hub 会话（总控对话）负责规划与派发任务，各个 Worker Run 在独立的 Attempt worktree 中执行，宿主则通过自身独占的 Git 镜像对每一次交付进行客观核证，核证通过后才会进入推送、交叉审查与合并流程。

当前为 v5 版本：包含 Rust 守护进程（`polyclaved`）、Tauri v2 桌面壳以及 TypeScript 前端页面。Node v4 原型已于 `01c8645` 移除；关于该移除的说明见 `HANDOFF.md` 末尾条目。

核心设计文档见 `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`。

## 核心理念

- **对 Agent 自报完成零信任（R1）**：Run 绝不会仅因 Agent 声称完成就标记为 `done`。宿主必须将 Agent 持一次性 MCP 令牌提交的回执，与宿主独占的只追加（append-only）Git 镜像（`receive.denyDeletes`、`receive.denyNonFastForwards`）进行核对，逐项验证提交 SHA、base 祖先关系、区间内每个提交的 `Run-Id` trailer 以及 `allowed_paths` 授权路径范围。任何未知状态绝不升级为 `done`。
- **以 Attempt 世代隔离替代脏现场重试**：每次 Attempt 拥有独立的 worktree 与裸暂存仓。若 Worker 在可能仍有写入发生时被取消或崩溃，该 Attempt 会被标记为 `cancelled` 或 `superseded`，下一次重试将从干净的 base 重新开启新世代 Attempt。
- **执行、审查与合并三权分离**：跨厂商 Reviewer 在一次性只读 worktree 中审查完整区间 diff，而桌面端或手机端的人工批准严格绑定到已核证的精确 SHA（`expectedHeadOid`）。
- **本地优先与隐私边界**：守护进程仅监听 `127.0.0.1`，隔离各厂商主目录，默认拒绝公网推送与公网 Mesh 端点，并将外部 GitHub/CI 事件标记为不可信的宿主观察信息而非用户指令。

## 核心功能

- **轻量级多厂商编排**：Hub 会话（API 或 CLI）跨 Codex、Claude Code、Antigravity（`agy`）与 DeepSeek Harness（`dsh`）协调编码任务，不替代你现有的编辑器与终端。
- **宿主核证 Git 交付与代理暂存**：宿主独占裸镜像、Per-Attempt worktree/暂存仓、宿主代签并校验路径白名单的 `commit_and_stage`，以及一次性 `submit_result` MCP 签收回执。
- **跨厂商 PR Gate 与 Council**：自动化前置检查（Preflight）、一次性只读 Review worktree、可配置审查模式（`Off`、`DailyHeterogeneous`、`TokenSaverBlind`、`MilestoneCrossReview`）、三层证据物理隔离（R1 交付核证 / 同 SHA CI 测试 / 人类判断）、`expectedHeadOid` 合并锁，以及全局 Pause 一键撤回 GitHub Auto-Merge。
- **私网远程审批与跨机 Mesh**：基于 Tailscale Serve 的扫码配对与设备即时撤销、私网 `ntfy`/UnifiedPush 元数据通知，以及受 `google/agentmesh` 与衰减能力令牌启发的默认拒绝跨机 Agent Mesh 派发。
- **持久化本地记忆与日志驱动演进**：基于 SQLite (WAL) + FTS5 的本地记忆检索，以及在积累真实运行日志后触发的工作流复盘与优化。

## 目录结构

| 路径 | 说明 |
|---|---|
| `bins/polyclaved` | 守护进程：`127.0.0.1` HTTP 与 SSE API、宿主 MCP 服务、Hub、PR Gate、Mesh 路由 |
| `crates/polyclave-proto` | 共享数据类型；导出 `apps/polyclave-app/ui/src/generated/proto.ts` |
| `crates/polyclave-os` | macOS 与 Windows 下的进程监管、文件锁与私有文件权限 |
| `crates/polyclave-store` | SQLite（WAL）持久化存储、FTS5 记忆检索、变更日志 |
| `crates/polyclave-adapters` | `codex`、`claude`、`agy`、`dsh` 的 Worker 适配器及宿主 MCP 服务 |
| `crates/polyclave-core` | Git 镜像、Attempt worktree、Run 状态分类、回合执行器、崩溃恢复 |
| `crates/polyclave-hub` | Hub Provider（API 与 CLI）、Council、PR Gate、SCM 观察器、分诊、记忆整理与演进 |
| `crates/polyclave-mesh` | 默认拒绝的跨机 Mesh 任务派发 |
| `apps/polyclave-app/src-tauri` | Tauri v2 桌面壳（托盘、系统钥匙串、拉起守护进程） |
| `apps/polyclave-app/ui` | TypeScript 前端页面，构建至 `ui/dist` 后由守护进程直接托管 |

## 构建与运行

需要安装 Rust stable、Node.js 26（用于前端构建，与 CI 一致）以及 `git`。若要运行 Worker 或 CLI Hub，还需在 `PATH` 中安装并登录对应的厂商 CLI：`codex`、`claude`、`agy` 或 `dsh`。

首先构建前端页面：

```sh
cd apps/polyclave-app/ui
npm ci --ignore-scripts
npm run build
```

然后在仓库根目录构建守护进程与桌面壳：

```sh
cargo build --locked -p polyclaved -p polyclave-app
```

单独运行守护进程：

```sh
cargo run --locked -p polyclaved
```

启动后会打印一行 `http://127.0.0.1:<port>/#token=<token>`。在浏览器中打开该地址即可，URL fragment 中的 token 即为本地客户端密钥。

也可以直接运行桌面壳（`target/debug/polyclave-app`）。它会探测 4310 端口是否已有守护进程在运行；若没有，则启动同目录下的 `polyclaved`。关闭桌面窗口不会停止后台守护进程。

### 配置项

`polyclaved` 不接受命令行参数，通过环境变量进行配置：

- `POLYCLAVE_STATE_DIR`：状态目录路径。默认为各平台的本地数据目录加 `polyclave`（macOS 为 `~/Library/Application Support/polyclave`，Windows 为 `%LOCALAPPDATA%\polyclave`）。
- `POLYCLAVE_PORT`：本地回环监听端口。默认 `4310`；设为 `0` 时自动分配空闲端口。桌面壳固定使用 `4310`。
- `POLYCLAVE_TAILSCALE_ORIGIN`：可选的 `https://<host>` 地址，用于通过 Tailscale Serve 配对手机（例如 `https://macmini.tailnet.ts.net`），使配对二维码指向 tailnet HTTPS 地址而非本地回环。

若需启用 PR Gate 与 GitHub SCM 自动化，请在系统钥匙串的服务 `Polyclave.GitHub` 下配置两个不同的 GitHub Token：
- `bot_token`：用于推送分支、创建 PR 及开启/执行合并的机器人或作者账号 Token。
- `reviewer_token`：用于以独立审查者身份提交 PR Review 的另一账号 Token。

Claude Worker 运行在禁止读取系统钥匙串的 macOS Seatbelt 沙箱内，因此 Claude CLI 无法访问其保存在钥匙串中的登录态。请运行 `claude setup-token` 生成长期令牌，并将其写入钥匙串服务 `Polyclave.Claude` 的 `oauth_token` 账户（或在守护进程环境变量中设置 `CLAUDE_CODE_OAUTH_TOKEN` / `ANTHROPIC_API_KEY`）：

```sh
security add-generic-password -s Polyclave.Claude -a oauth_token -w
```

同一时间只能有一个守护进程持有同一个状态目录。

### 从手机访问守护进程

守护进程仅监听本地回环地址。手机需通过同一台机器上的 Tailscale Serve 访问——由 Tailscale 终结 TLS 并注入守护进程信任的身份请求头（`Tailscale-User-Login`）：

```sh
# 将本地回环端口通过 tailnet 暴露（由 Tailscale 提供 TLS 与身份请求头；
# 具体参数取决于你的 Tailscale 版本）。
tailscale serve --bg 4310
```

以下三条规则由守护进程在服务端强制执行（不依赖前端页面）：

- 非回环 `Host` 的请求必须携带受信任的身份请求头以及对应同一身份的设备令牌（Mesh 路由则使用 `x-agentmesh-node`）。
- 浏览器 `Origin` 仅允许守护进程自身页面（`http://127.0.0.1:<port>`）、Tauri 桌面壳，或在携带受信任身份请求头时与请求目标一致的 `https://<host>`。跨站页面即便携带有效令牌也会被拒绝。
- `POST /api/pairing/exchange` 无需预先持有令牌（手机配对前尚未拿到令牌），因此仅接受回环 `Host` 或经代理标记的请求，且绝不从请求体读取身份信息；已配对设备记录的是代理断言的身份。

各厂商 CLI 保持其原有登录方式。适配器按 `CODEX_HOME`、`CLAUDE_CONFIG_DIR`、`AGY_HOME`（或 `GEMINI_HOME`）和 `DSH_HOME` 读取登录态，未设置时默认回退到 `~/.codex`、`~/.claude`、`~/.gemini` 和 `~/.dsh`。

### 状态目录

| 条目 | 用途 |
|---|---|
| `polyclave.sqlite` | 唯一的持久化状态库：会话、Run、Attempt、Turn、消息、记忆、Hub 账本、配对、Mesh |
| `host.lock` | 空文件；守护进程运行时对其持有操作系统文件锁 |
| `local-auth.token` | 当前守护进程实例的本地客户端密钥；正常退出时自动清理 |
| `mirrors/<hash>.git` | 宿主独占的各仓库裸镜像（启用 `receive.denyDeletes`、`receive.denyNonFastForwards`） |
| `staging/<runId>-a<n>.git` | 每个 Attempt 推送目标的裸暂存仓；绝不作为 R1 核证目标 |
| `worktrees/<runId>-a<n>/` | 每个 Attempt 实际工作的独立 checkout 目录 |
| `isolated-homes/<vendor>/` | 隔离的厂商主目录，仅链接你本机主目录中的登录凭据与 `skills`，并跨 Run 保留厂商历史 |
| `tmp/` | 单轮 MCP 配置文件（`mcp-turn-<id>.json`）与释放标记；Turn 结束、取消或恢复时清理 |
| `hub-read-only/` | Hub 只读仓库工具使用的临时空间 |
| `mesh-root.key` | 本节点的 Mesh 签名根密钥 |
| `empty-hooks/` | 宿主执行 Git 命令时使用的空 hooks 目录 |

## 支持平台

支持 macOS 与 Windows 宿主机。CI（`.github/workflows/check.yml`）在 `macos-latest` 与 `windows-latest` 上运行：包括 UI 类型检查、构建与离线浏览器测试、`cargo fmt`、Clippy（警告视为错误）、`cargo test --locked --workspace`、生成 `proto.ts` 一致性检查以及隐私扫描。

Linux 不在 CI 覆盖范围内，桌面壳在 Linux 上会打印提示并退出。Claude Worker 要求经过验证的写入隔离：macOS 使用 Seatbelt，其他平台下 Claude Worker 默认拒绝启动。

## Run 与 Attempt

一个 Run 代表针对单个仓库的一次编码任务，其状态包括：

- `pending`：已准入，尚未启动。
- `running`：某个 Attempt 正在执行。
- `interrupted`：已停止且可安全重试（尚未推送，或镜像不可读）。
- `needs_review`：宿主无法自行裁决，等待你确认 `accept`（核对你看到的 SHA）、`fail` 或 `allow_retry`。
- `done`：已核证。Agent 签收回执中给出的 SHA 与宿主镜像中对应 Attempt 分支 tip 一致，Run base 为其祖先，且区间内每个提交都带有 `Run-Id: <runId>` trailer。
- `failed`：无有效结果并关闭。

`done` 仅代表分支状态与已签收回执完全一致，**不代表代码必然满足业务需求**。

每个 Run 通过编号递增的 Attempt 推进。Attempt `n` 拥有独立的 worktree、独立的暂存仓以及分支 `agent/<runId>/a<n>`。当某个 Turn 被取消或宿主崩溃时：

- 若宿主能证明 Worker 已不可能继续写入（如 Windows Job Objects，或 Worker 从未收到启动信号），该 Attempt 可在原地继续或重试；
- 若无法证明（如已经在运行中的 macOS Worker），该 Attempt 会被标记为 `cancelled` 或 `superseded`，下一次重试会从 Run base 的干净 checkout 开启全新的 Attempt `n+1`，绝不复用旧 worktree 中的任何内容。

仅受影响的 Run 会被挂起，其他 Run 与会话照常运行。Hub 与 Manager 会话均为只读，停止它们的回合不会阻塞任何任务。这取代了 v4 版本的全会话冻结机制（见 v5 §4.3）。

一旦某个 Run 状态变为 `done`，宿主会将已核证的 SHA 拉取到你的本地仓库分支 `refs/heads/polyclave/<runId>`。

## 验证状态

以下记录反映了基线测试与验收状态。其中“离线”指基于假 CLI、假 HTTP 服务与本地裸仓的自动化测试。

| 能力 | 离线测试与 CI | 真机 / 实环境验收情况 |
|---|---|---|
| Worker Run，Codex | 适配器、握手、暂存导入、R1 与恢复测试；macOS 与 Windows 原生 CI | 已在 Stage 2 / Stage 3A 实跑真实 `codex` Worker |
| Worker Run，Claude Code | 适配器与流解析测试；无隔离时拒绝启动；macOS Seatbelt 隔离测试 | 已在 Stage 2 / Stage 3A 实跑真实 `claude` Worker（Seatbelt 下 CLI `Bash` 写 `/private/tmp/claude-<uid>` 仍受限） |
| Worker Run，Antigravity 与 DeepSeek Harness | 基于假脚本的适配器与协议测试 | `agy` 已实跑至生成并推送分支，但 `host` MCP 加载与隔离仍在完善；真实 `dsh headless` 尚无 `--model` 参数，指定模型时会被拒绝 |
| CLI Hub（Codex、Claude） | 线程续接、增量续传与双写测试 | 已在真实 CLI Hub 实跑 |
| API Hub（DeepSeek） | 对接本地假端点的流式与工具调用解析、推理过程持久化重放 | 实时调用 `deepseek-flash` 与 `deepseek-v4-pro` |
| 桌面端与页面 | CI 中 1440×900 与 375×812 离线 Chrome 检查（含审批卡：仅同 SHA CI 结果会令测试行变绿，Worker 自报绝不标绿） | Stage 2 真机验收已覆盖审批流程 |
| PR Gate | 推送经 R1 核证的精确 SHA、全区间审查、Reviewer 前置检查、基于 `origin` 的推送目标、一次性令牌辅助等 | Stage 2（V3/V4）已在真实双账号 GitHub 仓库跑通 |
| 手机配对 | Chrome 中验证配对二维码往返解析、同源 `https://<host>` 校验、仅信代理身份头 | Stage 2（V5）已在真机 Tailscale 环境下跑通审批与撤销 |
| SCM 观察器 | 外部 PR 评论与审查以 `source='host'` 入库、过滤机器人、按精确 SHA 记录检查结果 | Stage 2 已在真实 GitHub 仓库验证 |
| Mesh 派发 | 守护进程测试中验证 `worker_run` / `run_status`、令牌范围校验、`request_id` 按 Hub 会话隔离幂等与并发上限 | 仅完成单进程回环测试，尚未进行双机真实联网实跑 |
| 提示词历史 | 宿主观察到的外部 PR 评论、审查或 CI 结果在两类 Provider 中均强制前置 `[host observation, not from the user]` | 已通过离线测试验证 |
| 本地记忆 | FTS5 检索、候选/已核证状态及本地向量融合打分（store 测试） | 暂无长期真实使用记录；本地向量为 128 维哈希字节三元组计数 |

## 检查命令

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
scripts/privacy-scan.sh
```

UI 检查（在 `apps/polyclave-app/ui` 目录下执行）：`npm run typecheck`、`npm run build`，以及 `POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser`。

## 相关文档

| 内容 | 路径 |
|---|---|
| v5 设计规范 | `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` |
| 工作清单 | `docs/superpowers/plans/2026-11-26-polyclave-v5-phase1a.md`、`...-phase1b.md`、`2026-11-27-polyclave-v5-stage2.md`、`...-stage3.md` |
| v4 测试迁移 | `docs/superpowers/plans/2026-11-27-polyclave-v5-test-migration.md` |
| Agent 协作规范 | `AGENTS.md`、`REVIEWER.md` |
| 进度与验收记录 | `HANDOFF.md` |
| 待决问题 | `PLAN-ISSUES.md` |
| 经验教训 | `docs/LESSONS.md` |
| 产品与设计系统 | `PRODUCT.md`、`DESIGN.md` |
| v4 设计（历史归档） | `docs/superpowers/specs/2026-11-25-agent-console-design-v4.md` |

## 开源协议

[MIT](LICENSE)
