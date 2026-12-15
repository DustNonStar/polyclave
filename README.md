<p align="center">
  <img src="apps/polyclave-app/src-tauri/icons/icon.png" width="72" height="72" alt="Polyclave logo">
</p>

<h1 align="center">Polyclave</h1>

<p align="center">
  <strong>轻量级、本地优先的多厂商编码 Agent 调度与核证中枢</strong><br>
  <sub>不是 IDE，不替代你的编辑器与终端；对单次 Agent 自报完成零信任，用宿主核证与跨厂商交叉审查兜底。</sub>
</p>

<p align="center">
  <strong>简体中文</strong> · <a href="README.en.md">English</a> · <a href="LICENSE">MIT License</a>
</p>

<p align="center">
  <sub>由 ChatGPT · Claude · DeepSeek · Gemini · MiniMax 共同开发</sub>
</p>

<p align="center">
  <a href="#快速开始">快速开始</a> ·
  <a href="#工作流一览">工作流一览</a> ·
  <a href="#核心能力">核心能力</a> ·
  <a href="#支持的-agent-与平台">支持列表</a> ·
  <a href="#进阶配置">进阶配置</a> ·
  <a href="#相关文档">相关文档</a>
</p>

---

Polyclave 作为外部控制与核证层，接入你现有的电脑、编辑器、Git 仓库和各家编码 CLI（`codex`、`claude`、`agy`、`dsh`）：**Hub** 负责规划与派发，**Worker** 在独立隔离的 worktree 中编码，**宿主**通过独占裸镜像对每次交付进行客观核证（R1），通过后才进入跨厂商只读审查与人工按精确 SHA 批准合并。

> 当前为 **v5** 版本（Rust 守护进程 `polyclaved` + Tauri v2 桌面壳 + TypeScript 页面）。Node v4 原型已于 `01c8645` 移除，核心设计见 [v5 设计规范](docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md)。

## 开发状态

已合入 8.4c，阶段审查与设计同步完成。下一阶段先验证 [MiniMax Code 接入](docs/superpowers/specs/v5/31-minimax.md)，再按角色开放实际通过验收的能力。[同目录项目自动归集](docs/superpowers/specs/v5/30-project-identity.md)、跨厂商历史汇总和 Tailcat 优先连接仍在规划中。当前配置方法见 [CLI 快速开始](docs/CLI-QUICK-START.md)。

查看任务时请区分人工接受、宿主验证、批准合并与目标分支已更新。人工接受本身不能证明另外三项。新设计的独立终态与三种后续操作见[人工接受规范](docs/superpowers/specs/v5/18-acceptance.md)。

[设计分篇](docs/superpowers/specs/v5/README.md) · [开发路线](docs/superpowers/plans/v5/58-roadmap.md) · [审查结论与追踪](docs/superpowers/plans/v5/README.md)

## 核心能力

- **不是 IDE，无缝接入现有工作流**：没有内置编辑器、终端或浏览器，不抢占日常开发习惯；同时驱动你已登录的多家 CLI 与 API。
- **对 Agent 自报完成零信任（R1）**：Run 绝不因 Agent 口头声称完成就标为 `done`。宿主将一次性 MCP 回执（`submit_result`）与独占的只追加裸镜像（`receive.denyDeletes`、`receive.denyNonFastForwards`）逐项核对：校验提交 SHA、base 祖先关系与区间内每个提交的 `Run-Id` trailer；`allowed_paths` 授权范围则在宿主暂存提交（`commit_and_stage`）与 PR Gate 范围检查时强制校验；任何未知状态绝不升级为 `done`。
- **跨厂商交叉验证与精确 SHA 合并**：前置检查（Preflight）、一次性只读 Review worktree 全区间审查、可配置审查模式（`Off` / `DailyHeterogeneous` / `TokenSaverBlind` / `MilestoneCrossReview`）、三层证据隔离（R1 交付 / 同 SHA CI / 人类判断），以及绑定 `expectedHeadOid` 的人工合并锁和全局 Pause 一键撤回 Auto-Merge。
- **隔离重试，告别脏现场**：每次执行拥有独立 worktree 与裸暂存仓。若 Worker 取消或崩溃时可能仍有写入，该轮次标为 `cancelled`/`superseded`，下次重试从干净 base 重新开启；仅受影响的 Run 挂起，其余任务照常运行。
- **本地优先、私网遥控与跨机 Mesh**：守护进程仅监听 `127.0.0.1`、隔离各厂商主目录、将外部 GitHub/CI 事件标记为不可信宿主观察信息；支持通过 Tailscale Serve 扫码在手机端审批并即时撤销设备，以及受 `google/agentmesh` 与衰减能力令牌启发的默认拒绝跨机 Mesh 派发。
- **本地记忆与日志驱动演进**：基于 SQLite (WAL) + FTS5 持久化会话、账本与本地记忆检索，并在积累真实运行日志后触发工作流复盘与优化。

## 工作流一览

```mermaid
flowchart LR
  Hub["Hub 规划与派发<br/>(API / CLI)"] --> Work["独立隔离 Worktree<br/>+ 宿主暂存"]
  Work --> R1["宿主裸镜像 R1 核证<br/>(SHA / 祖先 / Run-Id)"]
  R1 -->|通过| Review["跨厂商只读 Review<br/>(全区间 Diff + 同 SHA CI)"]
  R1 -->|失败 / 未知| NeedsReview["needs_review<br/>(人工确认 / 重试 / 终止)"]
  Review --> Gate["桌面 / 手机人工批准<br/>(绑定 expectedHeadOid 合并)"]
```

## 快速开始

无需桌面界面的用法请参阅 [CLI 快速开始](docs/CLI-QUICK-START.md)。

### 前置条件

- **Rust stable**、**Node.js 26**（构建前端，与 CI 一致）、**git**
- 至少安装并登录一个支持的厂商 CLI：`codex`、`claude`、`agy` 或 `dsh`

### 1. 构建前端页面

```sh
cd apps/polyclave-app/ui
npm ci --ignore-scripts
npm run build
```

### 2. 构建守护进程与桌面壳

在仓库根目录执行：

```sh
cargo build --locked -p polyclaved -p polyclave-app
```

### 3. 启动守护进程或桌面壳

- **仅启动守护进程**（启动行打印 `http://127.0.0.1:<port>/` 与令牌文件 `local-auth.token` 的路径；浏览器打开该地址后粘贴令牌，或设置 `POLYCLAVE_PRINT_TOKEN=1` 让它打印一次可点击的 `#token=` 链接——令牌会因此落进日志，仅用于本地开发）：
  ```sh
  cargo run --locked -p polyclaved
  ```
- **或启动桌面壳**：运行 `target/debug/polyclave-app`。它会自动探测 `4310` 端口；若未运行，则拉起同目录下的 `polyclaved`（关闭窗口不会停止后台守护进程）。
- **macOS 每次构建后**：启动守护进程前先运行 `scripts/dev-sign-macos.sh`。它用一张固定的本地证书给 `target/debug/polyclaved` 签名，钥匙串里点过的“始终允许”（Claude、GitHub token）在重新编译后依然有效，不会反复弹窗。

## 支持的 Agent 与平台

| 维度 | 支持情况 | 说明 |
|---|---|---|
| **Worker / CLI Hub** | `codex`、`claude`、`agy`、`dsh` | 通过 `CODEX_HOME`、`CLAUDE_CONFIG_DIR`、`AGY_HOME`（或 `GEMINI_HOME`）、`DSH_HOME` 读取登录态，默认回退到 `~/.codex` 等 |
| **API Hub** | DeepSeek 等 OpenAI-compatible 端点 | 支持流式工具调用与推理过程持久化重放 |
| **宿主机平台** | **macOS**、**Windows** | 双平台原生 CI（`.github/workflows/check.yml`）；Linux 不在支持范围；macOS 使用 Seatbelt 隔离 Claude Worker，Windows 无 Claude Seatbelt 隔离 |

## PR Gate 模式

每个仓库还可选择 `merge_mode`：`human`（默认）请求批准，`direct` 在检查通过后合并，`by_risk` 自动合并低风险变更并询问高风险变更。自动合并的安全底线是所有审查批准、合并与审查一致的 R1 核验 SHA、没有越界、GitHub 检查全部完成并通过且宿主未暂停。高风险包括超出 Ticket 授权路径、修改已有测试、仓库敏感路径，以及现有的文件数量、自动化、配置、依赖和敏感目录规则。指定合并人始终在 GitHub 合并；纯本地自动合并尚未实现。Gate 合并后，若没有排队或运行中的 Run，也没有其他未结束的 Gate，Ticket 自动关闭为 done。


PR Gate 通过 `/api/settings/review-policy`（全局默认与 `auto_gate_on_done`）与 `/api/settings/repo-scm`（按仓库覆盖）配置以下合并模式：

- **`single_account`（默认）**：仅使用一个 GitHub Token（`bot_token`），推送分支、创建 PR 并发表 `COMMENT` 审查意见；合并遵循所选模式并锁定 `expectedHeadOid`。
  - **前置审查阻断**：若目标分支规则要求至少 1 个批准审查（approving review），单账号模式无法自审批准，会在推送前于预检阶段直接拒绝，并提示为该仓库开启受保护分支模式。
  - **免费版私有仓库**：免费计划私有仓库读取分支保护与规则时 GitHub 返回 `403`，预检将其视为未知状态并放行后续流程。
- **受保护分支模式（按仓库配置）**：
  - **双账号模式（`strict` / `second_account`）**：使用独立的 `reviewer_token` 在精确提交上提交 `APPROVED` 审查，按所选模式以 `expectedHeadOid` 合并。
  - **指定合并人模式（`designated_merger`）**：向配置的 GitHub 用户（`merger_login`）请求审查；你在 Polyclave 批准后发表一条确认评论并将 Gate 置为 `awaiting_merger`，由该合并人在 GitHub 上完成合并，SCM 观察器持续核对合并提交是否与已审查 SHA 一致。
- **`local_only`（纯本地模式）**：适用于无 GitHub 远端的仓库（或显式设为纯本地）。无需 GitHub 凭据，直接从宿主镜像发起审查，绝不推送远端也不创建 PR。
- **按需开启 GitHub 分支保护**：在设置页显式二次确认后，通过 `POST /api/settings/repo-scm/apply-protection`（需该仓库已开启受保护分支模式，并带 `confirm: true`；不向 MCP 暴露）为受保护分支开启或更新至少 1 人的审查保护。
- **`auto_gate_on_done`**：默认关闭；开启后，当 Run 经宿主核证为 `done` 且其 Ticket 声明了至少一个 `allowed_paths` 时，自动发起至多一次 PR Gate；没有声明授权路径的 Run（例如直接派发产生的 Direct request）仅发送发起提醒。


## Worker 沙箱与 lead MCP

Codex Worker 使用 `workspace-write`。Claude、`agy` 和 `dsh` Worker 需要宿主 macOS Seatbelt 配置，写入限于 worktree、隔离的厂商 home 和 state 临时目录；`.config/gcloud` 禁止读取。`agy` 需要读取钥匙串和不受限的回环网络以运行语言服务器，也因此可以访问其他本地服务。`dsh` 使用用户登录，并将用户的 headless 模型配置与启用凭据的私有 patch 分层；宿主不复制密钥值。`agy` 可作为 Worker、`host_tools_only` Hub 和 ACP PR Gate 审查者；`dsh` 可使用用户登录和已配置模型作为 Worker、Hub 和 PR Gate 审查者。

外部 lead 客户端可通过 stdio 连接 `polyclaved mcp-lead`。运行 `polyclaved mcp-setup --json` 生成包含 `POLYCLAVE_TOKEN` 的客户端配置；桥接器连接回环守护进程，可选配置端口和状态目录。生成的令牌属于凭据。

---

## 进阶配置

<details>
<summary><strong>环境变量、Keychain 凭据与 Tailscale 手机访问</strong></summary>

### 环境变量

`polyclaved` 不接受命令行参数，通过环境变量配置（同一状态目录同时只能由一个守护进程持有）：

| 变量 | 默认值 | 用途 |
|---|---|---|
| `POLYCLAVE_STATE_DIR` | macOS: `~/Library/Application Support/polyclave`<br>Windows: `%LOCALAPPDATA%\polyclave` | 状态目录路径 |
| `POLYCLAVE_PORT` | `4310` | 本地回环监听端口（设为 `0` 自动分配空闲端口；桌面壳固定 `4310`） |
| `POLYCLAVE_TAILSCALE_ORIGIN` | 无 | 可选 `https://<host>`（如 `https://macmini.tailnet.ts.net`），使手机配对二维码指向 Tailscale HTTPS 地址 |

### Keychain 凭据

1. **GitHub PR Gate（系统钥匙串服务 `Polyclave.GitHub`）**：
   - `bot_token`：用于推送分支、创建 PR 及开启/执行合并的账号 Token。
   - `reviewer_token`：用于以独立审查者身份提交 PR Review 的另一账号 Token。
2. **Claude Worker（macOS Seatbelt）**：Claude Worker 运行在禁止读取系统钥匙串的 Seatbelt 沙箱中。请先运行 `claude setup-token` 生成长期令牌，再存入钥匙串服务 `Polyclave.Claude` 的 `oauth_token` 账户（或通过守护进程环境变量传入 `CLAUDE_CODE_OAUTH_TOKEN` / `ANTHROPIC_API_KEY`）：
   ```sh
   security add-generic-password -s Polyclave.Claude -a oauth_token -w
   ```

### 通过 Tailscale Serve 在手机端访问

守护进程仅监听 `127.0.0.1`。手机通过同一台机器上的 Tailscale Serve 访问，由 Tailscale 终结 TLS 并注入身份请求头 `Tailscale-User-Login`：

```sh
tailscale serve --bg 4310
```

守护进程在服务端强制执行三条安全边界（不依赖前端）：
1. 非回环 `Host` 请求必须携带受信任的身份请求头（`Tailscale-User-Login`）及匹配同一身份的设备令牌。
2. 浏览器 `Origin` 仅允许守护进程自身页面、Tauri 桌面壳，或携带受信任身份请求头时与请求目标一致的 `https://<host>`；跨站页面即使携带有效令牌也会被拒绝。
3. `POST /api/pairing/exchange` 仅接受回环 `Host` 或经代理标记的请求，绝不从请求体读取身份信息。

</details>

<details>
<summary><strong>仓库模块与状态目录布局</strong></summary>

### 仓库目录

| 路径 | 说明 |
|---|---|
| `bins/polyclaved` | 守护进程：`127.0.0.1` HTTP/SSE API、宿主 MCP 服务、Hub、PR Gate、Mesh 路由 |
| `crates/polyclave-proto` | 共享数据类型；导出 `apps/polyclave-app/ui/src/generated/proto.ts` |
| `crates/polyclave-os` | macOS 与 Windows 进程监管、文件锁与私有文件权限 |
| `crates/polyclave-store` | SQLite（WAL）持久化存储、FTS5 记忆检索、变更日志 |
| `crates/polyclave-adapters` | `codex`、`claude`、`agy`、`dsh` 的 Worker 适配器及宿主 MCP 服务 |
| `crates/polyclave-core` | Git 镜像、Attempt worktree、Run 状态分类、回合执行器、崩溃恢复 |
| `crates/polyclave-hub` | Hub Provider（API/CLI）、Council、PR Gate、SCM 观察器、分诊、记忆与演进 |
| `crates/polyclave-mesh` | 默认拒绝的跨机 Mesh 任务派发 |
| `apps/polyclave-app/src-tauri` | Tauri v2 桌面壳（托盘、系统钥匙串、拉起守护进程） |
| `apps/polyclave-app/ui` | TypeScript 前端页面，构建至 `ui/dist` 后由守护进程直接托管 |

### 状态目录

| 条目 | 用途 |
|---|---|
| `polyclave.sqlite` | 唯一持久化状态库：会话、Run、Attempt、Turn、消息、记忆、Hub 账本、配对、Mesh |
| `host.lock` | 守护进程运行期间持有的操作系统文件锁 |
| `local-auth.token` | 当前守护进程实例的本地客户端密钥（正常退出自动清理） |
| `mirrors/<hash>.git` | 宿主独占的各仓库裸镜像（`receive.denyDeletes`、`receive.denyNonFastForwards`） |
| `staging/<runId>-a<n>.git` | 每个 Attempt 推送目标的裸暂存仓（绝不作为 R1 核证目标） |
| `worktrees/<runId>-a<n>/` | 每个 Attempt 实际工作的独立 checkout 目录 |
| `isolated-homes/<vendor>/` | 隔离的厂商主目录（仅链接登录凭据与 `skills`，跨 Run 保留历史） |
| `tmp/` | 单轮 MCP 配置文件（`mcp-turn-<id>.json`）与释放标记；Turn 结束/取消/恢复时清理 |
| `hub-read-only/` | Hub 只读仓库工具临时空间 |
| `mesh-root.key` | 本节点的 Mesh 签名根密钥 |
| `empty-hooks/` | 宿主执行 Git 命令时使用的空 hooks 目录 |

</details>

<details>
<summary><strong>Run 状态机与 Attempt 隔离机制</strong></summary>

一个 Run 代表针对单个仓库的一次编码任务，其状态流转如下：

- `pending`：已准入，尚未启动。
- `running`：某个 Attempt 正在执行。
- `interrupted`：已停止且可安全重试（尚未推送，或镜像不可读）。
- `needs_review`：宿主无法自行裁决，等待你确认 `accept`（核对你看到的 SHA）、`fail` 或 `allow_retry`。
- `done`：已结束并产生结果，来源有二：**宿主核证**（`result_source = agent`：Agent 签收的 `submit_result` SHA 与宿主镜像中对应 Attempt 分支 tip 一致，Run base 为其祖先，且区间内每个提交都带有 `Run-Id: <runId>` trailer）或**人工 `accept`**（`result_source = user`：在 `needs_review` / `interrupted` 状态下由你核对 SHA 后手动确认接收）。`done` 仅代表分支与回执一致，不代表满足所有业务需求。
- `failed`：无有效结果并关闭。

每个 Run 通过编号递增的 Attempt 推进（独立 worktree、暂存仓与分支 `agent/<runId>/a<n>`）。当 Turn 被取消或宿主崩溃时：
- 若宿主能证明 Worker 已不可能继续写入（如 Windows Job Objects 或未收到启动信号），可原地继续或重试；
- 若无法证明（如已运行的 macOS Worker），该 Attempt 标为 `cancelled` / `superseded`，下次从 Run base 干净开启 Attempt `n+1`。

一旦 Run 变为 `done`，宿主将已核证的 SHA 拉取至本地分支 `refs/heads/polyclave/<runId>`。

</details>

<details>
<summary><strong>当前验证状态（离线 CI vs 真机验收）</strong></summary>

> “离线”指基于假 CLI、假 HTTP 服务与本地裸仓的自动化测试；最新提交记录见 [HANDOFF.md](HANDOFF.md)。

| 能力 | 离线测试与 CI | 真机 / 实环境验收情况 |
|---|---|---|
| Worker Run（Codex） | 适配器、握手、暂存导入、R1 与恢复测试；macOS 与 Windows 原生 CI | 已实跑真实 `codex` Worker |
| Worker Run（Claude Code） | 适配器与流解析测试；无隔离拒绝启动；macOS Seatbelt 放行 `CLAUDE_CODE_TMPDIR` 私有临时目录并附 `sandbox-exec` 回归测试 | macOS 上真实 `claude` Worker 及 Seatbelt 内 `Bash` 工具已通过真机验收（`ls ~/.ssh` 与回环访问被正确阻断）；Windows 无 Seatbelt 隔离，拒绝启动 Claude Worker |
| `agy` / `dsh` Worker、Hub 与 PR Gate 审查者 | 假脚本适配器、ACP 桥接、Provider 与审查者测试 | `agy` ACP Worker 已真机验收；`dsh` 使用用户登录与已配置模型。并非每个角色都已真机验收 |
| `polyclaved mcp-lead` | stdio 工具、配置生成与守护进程 HTTP 派发测试 | 使用令牌将 lead 客户端连接到本地守护进程 |
| CLI Hub（Codex、Claude） | 线程续接、增量续传与双写测试 | 已在真实 CLI Hub 实跑 |
| API Hub（DeepSeek） | 对接本地假端点的流式与工具调用解析、推理重放 | 实时调用 `deepseek-flash` 与 `deepseek-v4-pro` |
| 桌面端与页面 | 1440×900 与 375×812 离线 Chrome 检查（仅同 SHA CI 结果标绿测试行） | 真机验收已覆盖审批流程与设置页 |
| PR Gate & 跨厂商审查 | 精确 SHA 推送、全区间审查、`REVIEWER_SYSTEM_PROMPT` 不可信数据边界、一次性令牌及各模式预检测试 | 已实环境跑通：`single_account` 合并（含 403 免费版私有仓与受保护分支预检拒绝）、`strict` 双账号合并及 `local_only` 本地 Gate；`designated_merger` 已通过假环境测试，待人工 GitHub 合并实测 |
| 手机配对与 SCM 观察器 | 二维码往返、同源 `https://<host>` 校验、外部评论/审查 `source='host'` 隔离 | 已在真机 Tailscale 与真实 GitHub 仓库跑通 |
| Mesh 派发 | 守护进程内验证 `worker_run` / `run_status`、令牌范围、按会话隔离幂等与并发上限 | 仅完成单进程回环测试，尚未双机实跑 |
| 本地记忆 | FTS5 检索、候选/已核证状态及 128 维哈希字节三元组本地向量融合打分 | 暂无长期真实使用记录 |

</details>

## 检查命令

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
scripts/privacy-scan.sh
```

UI 检查（在 `apps/polyclave-app/ui` 目录下执行）：

```sh
npm run typecheck && npm run build && POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser
```

## 相关文档

| 内容 | 路径 |
|---|---|
| v5 设计规范 | [2026-11-26-polyclave-v5-rust-design.md](docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md) |
| 工作清单 | [phase1a](docs/superpowers/plans/2026-11-26-polyclave-v5-phase1a.md) · [phase1b](docs/superpowers/plans/2026-11-26-polyclave-v5-phase1b.md) · [stage2](docs/superpowers/plans/2026-11-27-polyclave-v5-stage2.md) · [stage3](docs/superpowers/plans/2026-11-27-polyclave-v5-stage3.md) |
| 协作与交接 | [AGENTS.md](AGENTS.md) · [设计与审查取舍](scripts/lead/README.md#design-and-review-tradeoffs) · [REVIEWER.md](REVIEWER.md) · [HANDOFF.md](HANDOFF.md) · [PLAN-ISSUES.md](PLAN-ISSUES.md) |
| 产品、设计与经验 | [PRODUCT.md](PRODUCT.md) · [DESIGN.md](DESIGN.md) · [docs/LESSONS.md](docs/LESSONS.md) |

## 开源协议

[MIT](LICENSE)
