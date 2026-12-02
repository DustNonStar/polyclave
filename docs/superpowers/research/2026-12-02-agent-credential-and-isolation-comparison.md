# 同类项目 Agent 凭据暴露与隔离机制调研

- 日期：2026-12-02
- 背景：Polyclave 直接运行用户本机已登录的编码 Agent CLI（Codex、Claude Code、Antigravity、DeepSeek Harness）作为 Worker。一个已登录的 Agent 进程天然能够读取其自身的登录凭据；本调研旨在评估同类开源项目如何控制这一暴露面、隔离文件系统与网络、管理配置，以及处理工具审批。
- 调研范围：
  - 上下文文档：`docs/superpowers/research/2026-11-24-prior-art-and-direction.md`、`docs/superpowers/research/2026-11-25-orca-comparison.md`、`docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`、`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`
  - 7 个外部项目：T3 Code、Orca、Herdr、Paseo、vibe-kanban、AionUi、PraisonAI（基于官方仓库文档、README、源码路径及安全公告检索结果；未实机运行这些项目，无法核实的部分明确标注 `not found`）。

> **Lead 注（2026-12-02）：** 本报告由 agy `gemini-4-hydrogen-medium` Worker 依据公开文档、README 与源码写成，未实机运行这些项目。表中 Polyclave 一行描述的 agy/dsh 宿主 Seatbelt 与网络收口是 spec 决定 19、20 的目标状态，对应修复在写作时尚在审查、未合入 `main`；“仅通过 cc-switch 共享 skills”一说未经核实，实际是 Polyclave 自己把用户的 `skills` 目录同步进各厂商隔离 home。

---

## 1. 逐项分析

### 1.1 T3 Code (`github.com/pingdotgg/t3code`)

1. **启动 Agent 的方式**
   - 作为本地控制面（BYOS / CLI 包装器），直接启动用户本机已登录的 CLI，在 **Settings → Providers** 中配置或探测各厂商二进制路径（[t3code](https://github.com/pingdotgg/t3code)，`docs/internals/03_providers.md`、`docs/superpowers/research/2026-11-24-prior-art-and-direction.md`）。
   - 支持厂商：Claude Code、Codex、Antigravity、Cursor、OpenCode、Grok 以及任意遵循 ACP（Agent Client Protocol）的 Agent（[t3code](https://github.com/pingdotgg/t3code)，`docs/internals/03_providers.md`）。
2. **凭据暴露**
   - 直接复用底层 CLI 各自在宿主机上的预认证登录态（系统钥匙串或默认配置目录）。
   - 支持多账号时，通过为不同 provider 实例注入 `CLAUDE_CONFIG_DIR`（如 `~/.claude_personal`）、`CODEX_HOME`（如 `~/.codex_personal`）或 `GROK_HOME` 等环境变量切换配置目录；文档明确提醒不要覆写 `HOME`，以保留系统钥匙串凭据路径与 auth token（[t3code](https://github.com/pingdotgg/t3code)，Settings → Providers 多账号配置说明）。
   - 是否对 `~/.ssh`、`~/.aws` 等 Home 其余密钥做读隔离：**not found**（未在仓库文档或源码检索中发现宿主层屏蔽机制）。
3. **文件系统隔离**
   - 本地默认提供原生 **Git worktree** 隔离（新建线程时可选择创建独立 worktree），不直接修改主工作区（[t3code](https://github.com/pingdotgg/t3code)，线程/worktree 说明）。
   - 宿主本身未对本地 Agent 施加自研 OS 沙箱；写入约束依赖透传底层 Agent 自带的沙箱参数（例如给 Codex 传入 `sandboxPolicy`：`workspaceWrite` / `readOnly` / `dangerFullAccess`，并受 `requirements.toml` 等宿主策略影响）（[t3code](https://github.com/pingdotgg/t3code)，`sandboxPolicy` 相关 issue 与讨论）。
   - 另支持接入外部容器或云沙箱 broker（如 Docker）（[t3code](https://github.com/pingdotgg/t3code)）。
4. **网络隔离**
   - 宿主本身未对本地 Agent 施加统一出站限制；仅在底层 Agent 支持时透传其自带沙箱的网络开关（如 Codex `sandbox_workspace_write.network_access`）（[t3code](https://github.com/pingdotgg/t3code)，`sandboxPolicy` issue）。`SECURITY.md` 与 T3 Connect 的网络控制主要针对中继隧道自身的防任意转发，而非 Agent 子进程出站（[t3code](https://github.com/pingdotgg/t3code)，`SECURITY.md`）。
5. **配置隔离**
   - 默认加载用户全局配置（含全局 MCP、历史与 skills）。仅在用户主动配置多账号实例时，通过 `CLAUDE_CONFIG_DIR` / `CODEX_HOME` 指向独立目录（且同类线程只能在相同 `CLAUDE_CONFIG_DIR` 的实例间切换）（[t3code](https://github.com/pingdotgg/t3code)）。
6. **审批模型**
   - 将交互模式（Normal / Plan）与权限模式（`runtimeMode`）解耦，支持全局（`defaultRuntimeMode`）、项目与线程三级覆盖（[t3code](https://github.com/pingdotgg/t3code)）：
     - `Supervised`：文件编辑与 shell 命令均需审批；
     - `Auto-accept edits`：自动放行编辑，shell/高危动作弹窗；
     - `Auto`：委托底层 provider 原生安全审阅；
     - `Full access`：映射到底层 `--dangerously-skip-permissions` / `--dangerously-bypass-approvals-and-sandbox` 等绕过模式。

---

### 1.2 Orca (`github.com/stablyai/orca`)

1. **启动 Agent 的方式**
   - 驱动用户本机已登录的 CLI：Codex 走长期运行的 `codex app-server`（JSON-RPC）；Claude 走 `@anthropic-ai/claude-agent-sdk` 流式输入模式指向本机 `claude`；Antigravity 走 `agy acp`；其余 ACP Agent 各自方言文件（[orca](https://github.com/stablyai/orca)，`src/main/codex/structured/launch/codex-structured-launch-resolution.ts`、`src/main/claude/claude-stream-json-connection.ts`、`src/main/antigravity/antigravity-acp-launch-spec.ts`、`src/main/acp/acp-dialects/`；见 `docs/superpowers/research/2026-11-25-orca-comparison.md`）。
   - 在容器/远程 SSH 沙箱场景下，也可通过环境变量或宿主传递 API key / `ORCA_CODEX_HOME`（[orca](https://github.com/stablyai/orca)，Docker/SSH 沙箱 issue）。
2. **凭据暴露**
   - 凭据驻留在用户本机或 Orca 管理的账号镜像目录中：Codex 按账号镜像并合并 `~/.codex/config.toml` 至隔离路径（`ORCA_CODEX_HOME` / `…/orca/codex-accounts/`）（[orca](https://github.com/stablyai/orca)，`src/main/codex/configuration/settings/codex-config-mirror.ts`）；Claude 将 `~/.claude` 大部分内容软链接至 `…/orca/claude-profiles/`（[orca](https://github.com/stablyai/orca)，`src/main/claude-accounts/profiles/setup/claude-profile-provisioning.ts`）。
   - 本机 RPC 令牌存于权限 `0600` 的文件中，同用户进程均可读取（[orca](https://github.com/stablyai/orca)，`src/main/runtime/rpc/server/runtime-rpc-request-admission.ts`）。
   - 本地直跑时，Home 下其余密钥（如 `~/.ssh` 等）未见宿主屏蔽（**not found**）。
3. **文件系统隔离**
   - 为并行任务分配独立 **Git worktree** 与分支（[orca](https://github.com/stablyai/orca)）。
   - 宿主自身未对本地 Agent 强制套用自研 OS 沙箱（**not found**）；文件写入限制依赖底层 CLI 自身沙箱或用户外接的 Docker/SSH 环境。
4. **网络隔离**
   - 未在本地宿主层发现针对 Agent 子进程的统一出站限制（**not found**）。
5. **配置隔离**
   - **明确复用而非隔离**：镜像合并 `~/.codex/config.toml`、软链接 `~/.claude` 大部分内容，且在终端模式下会把钩子装进用户全局 Claude/Codex 配置（[orca](https://github.com/stablyai/orca)，`src/main/claude/hooks/hook-settings.ts`）。仅 Orca 自身注入的 `mcp_servers.*` 通过启动/会话参数传入，不写回用户配置文件（`src/main/bots/bot-tools-codex.ts`、`bot-tools-claude.ts`、`src/main/acp/launch/acp-mcp-server.ts`）。
6. **审批模型**
   - 常见自动化/bot 配置涉及传入 `--dangerously-skip-permissions` 或 Codex YOLO 模式（[orca](https://github.com/stablyai/orca)，相关 issue）。
   - 交互式权限请求通过监视终端屏幕、Claude 钩子或聊天记录捕获并上报，当前仅支持「允许一次」或「拒绝一次」，无法保存长期规则（[orca](https://github.com/stablyai/orca)，`src/main/runtime/orchestration/workers/approvals/worker-approval.ts`）。

---

### 1.3 Herdr (`github.com/herdrdev/herdr`)

1. **启动 Agent 的方式**
   - 定位为 Agent 的终端复用器与运行时，启动用户本机已安装的 CLI：内置 22 份检测 manifest（`src/detect/manifests/*.toml`）与 24 种 `agent start --kind`（含 Claude Code、Codex、Cursor、OpenCode、Grok、Antigravity、Pi 等）（[herdr](https://github.com/herdrdev/herdr)，`src/detect/manifests/*.toml`；见 `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`）。不自建 API key 代理。
2. **凭据暴露**
   - 官方安全文档直白声明：**`Core runs commands with your account's access. It is not a sandbox or a permission broker for agents.`**（[herdr-core security](https://herdr.dev/docs/)，`herdr-core/docs/security.md`）。
   - 本地运行时直接继承宿主用户全部权限与环境变量，Home 下所有密钥（`~/.ssh`、`~/.aws`、`.env`）均完全暴露；且同账户下任何能访问本地 socket API 的程序均可驱动 Herdr，保存的终端/会话状态以明文存储（`herdr-core/docs/security.md`）。
   - 若使用生态插件（如 `herdr-e2b-sandbox`、Upstash Box、Lens Agents），插件会在打包上传 worktree 前过滤掉 `.env` 等本地敏感文件，或通过 `e2b-box auth` 显式记录允许借用给云沙箱的凭据（[herdr-e2b-sandbox](https://github.com/herdrdev/herdr)）。
3. **文件系统隔离**
   - Core **无任何 OS 沙箱**；提供可选（opt-in）的 `herdr worktree create/open/list/remove`（仅管理 worktree，不自动删分支）（[herdr](https://herdr.dev/docs/)）。
   - 本地运行时用户可写路径全开；仅在使用 E2B / Upstash Box / Blaxel / Lens 等云沙箱插件时，将工作区隔离至远端容器，再通过 patch/diff 回传本地。
4. **网络隔离**
   - Core 无出站限制；仅 Lens Agents 等第三方云沙箱插件在远端容器内提供 default-deny egress。
5. **配置隔离**
   - **不隔离**：直接在用户当前账户环境中启动 CLI，加载用户全部全局配置、MCP、历史与 skills。
6. **审批模型**
   - Core 声明自己 `not a permission broker`，不拦截工具调用，审批由原 CLI 终端界面自行处理；使用云沙箱插件时，变更以 patch/diff 形式返回本地供用户审阅后应用（或配合 `herdr-reviewr` 插件审阅 diff）。

---

### 1.4 Paseo (`github.com/getpaseo/paseo`)

1. **启动 Agent 的方式**
   - 本地守护进程驱动用户本机已登录的 CLI：包含 6 个内置 manifest、5 个专用适配器以及通用 `acp-agent.ts` 覆盖 40 条 ACP 目录（Claude Code、Codex、OpenCode 等）（[paseo](https://github.com/getpaseo/paseo)，`packages/protocol/src/provider-manifest.ts`、`packages/app/src/data/acp-provider-catalog.ts`）。
2. **凭据暴露**
   - 官方安全文档明确指出：**`Agents run in your user context with your existing credentials`**（[paseo security](https://paseo.sh/docs)，`public-docs/security.md`）。
   - Paseo 不读取、不代理、不隔离底层 CLI 的登录凭据，由各 CLI 自行使用 `~/.claude/`、`~/.codex/` 或环境变量；同用户 Home 下的 SSH 密钥、云凭据与环境变量全部可达（文档建议用户自行用独立系统账号或容器运行 Paseo 守护进程）。
3. **文件系统隔离**
   - 提供完整的 **Git worktree** 生命周期管理：在 `$PASEO_HOME/worktrees/<repo_hash>/` 下创建隔离分支，支持 `.worktreeinclude` 复制未跟踪文件以及 `paseo.json` setup/teardown 钩子（[paseo worktrees](https://paseo.sh/docs)，`public-docs/worktrees/index.md`）。
   - **宿主自身无 OS 沙箱**（Linux 下的 sandbox 仅隔离 Chromium，不保护 Agent）；仅支持在配置中向底层 CLI 透传其自带沙箱选项（如 Codex `sandbox_mode`：`read-only` / `workspace-write`）（[paseo docs](https://paseo.sh/docs)）。
4. **网络隔离**
   - 宿主无网络出站限制；仅可透传底层 provider 选项（如 Codex `sandbox_workspace_write.network_access`）（[paseo docs](https://paseo.sh/docs)）。
5. **配置隔离**
   - 运行在用户上下文中，直接加载用户的全局 Agent 配置、MCP、历史与 skills，无每任务/每厂商隔离 `HOME`。
6. **审批模型**
   - 客户端与自动化层采用可加性能力权限模型（`daemon.read/manage`、`workspace.read/write/manage`、`hub.execute` 等），但 `docs/permissions.md` 自承 `Permissions are daemon-wide today`，尚未做文件级资源权限；启用 `hub.execute` 时 Hub 触发器可切换 provider 权限模式并绕过交互提示（[paseo](https://github.com/getpaseo/paseo)，`docs/permissions.md`、`docs/hub.md`）。
   - Agent 工具层可通过 provider 选项配置 `approval_policy: "never"` 或交互式审批（[paseo docs](https://paseo.sh/docs)）。

---

### 1.5 vibe-kanban (`github.com/BloopAI/vibe-kanban`)

1. **启动 Agent 的方式**
   - （注：项目已宣布停止开发。）Rust 后端（`crates/executors`）直接拉起用户本机已登录的 10+ 种 CLI Agent（Claude Code、Codex、Gemini CLI、GitHub Copilot、Cursor 等），支持 `base_command_override` 指定自定义二进制路径（[vibe-kanban](https://github.com/BloopAI/vibe-kanban)，`crates/executors`、`README.md`）。
2. **凭据暴露**
   - 直接使用宿主机上底层 CLI 的预认证登录态或环境变量；支持用户设置 `CODEX_HOME` 环境变量切换 Codex 目录（[vibekanban.com](https://vibekanban.com)）。
   - 未发现宿主针对 `~/.ssh` 等 Home 其余密钥的读屏蔽机制（**not found**）；Agent 以宿主用户权限运行。
3. **文件系统隔离**
   - 每个任务尝试自动创建独立的 **Git worktree**，任务结束后自动清理（除非设置 `DISABLE_WORKTREE_CLEANUP`）（[vibe-kanban](https://github.com/BloopAI/vibe-kanban)）。
   - 宿主自身未实现 Seatbelt/bubblewrap 等 OS 沙箱，而是通过配置变体（variants）透传底层 Agent 的沙箱档位（如 Codex `read-only`、`workspace-write`、`danger-full-access`）（[vibekanban.com](https://vibekanban.com)）。
4. **网络隔离**
   - 未在宿主层发现针对 Agent 进程的出站限制（**not found**）。其安全加固主要针对本地 HTTP 服务自身（如 `Host` 头校验防 DNS 重绑定与中继请求签名）。
5. **配置隔离**
   - 默认继承用户全局环境与配置；仅支持通过 `CODEX_HOME` 指定自定义 Codex 目录，或在 profile variant 中覆盖模型与权限参数（[vibekanban.com](https://vibekanban.com)）。
6. **审批模型**
   - 实现了协议级统一审批桥接（`ExecutorApprovalBridge` / `crates/services/src/services/approvals/`）：Codex 通过 `AppServerClient` 映射 `AskForApproval`（`UnlessTrusted`、`OnFailure`、`OnRequest`、`Never`）；Claude 通过双向控制协议 `ProtocolPeer` 拦截 `ControlRequestType::CanUseTool`，经 `ExecutorApprovalService::wait_tool_approval` 在看板日志 UI 弹出同意/拒绝按钮（[vibe-kanban](https://github.com/BloopAI/vibe-kanban)，`crates/executors`、`crates/services/src/services/approvals/`）。
   - 同时支持 `--dangerously-skip-permissions` 等绕过模式（仓库 issue #844、#1996 曾追踪其在容器 root 与 MCP 子进程下的传播问题）。

---

### 1.6 AionUi (`github.com/iOfficeAI/AionUi`)

1. **启动 Agent 的方式**
   - **两者兼具**：
     1. 内置自研 Rust 引擎 `aionrs` / AionCore，直接通过用户配置的 **API Key** 调用各家 LLM（支持多 API Key 轮换与智能黑名单）（[AionUi](https://github.com/iOfficeAI/AionUi)）；
     2. 通过 **ACP** 拉起用户本机已登录的 20+ 种外部 CLI Agent（Claude Code、Codex、Gemini CLI、Qwen Code、Cursor、OpenCode、Antigravity 等）（[AionUi](https://github.com/iOfficeAI/AionUi)，`README.md`）。
2. **凭据暴露**
   - 内置引擎的 API Key 由 Electron 桌面应用管理（仓库 issue 曾涉及 `keytar` 本机凭证模块在 macOS arm64/x86_64 架构不匹配导致会话认证重置的问题）（[AionUi](https://github.com/iOfficeAI/AionUi)）。
   - 外部 CLI Agent 直接运行于用户本机环境，读取各自默认配置或 `CODEX_HOME` / `CLAUDE_CONFIG_DIR` 中的登录态。未发现宿主对外部 CLI 屏蔽 `~/.ssh` 等 Home 其余密钥的机制（**not found**）。
3. **文件系统隔离**
   - 支持枚举并接入已关联的 **Git worktree**（[AionUi](https://github.com/iOfficeAI/AionUi)）。
   - **未发现宿主为 Agent 提供 OS 沙箱**（文档中提及的 `--no-sandbox` 为无头/容器下关闭 Electron 自身沙箱的参数）（[AionUi](https://github.com/iOfficeAI/AionUi)）。
4. **网络隔离**
   - 未发现针对 Agent 的网络出站限制（**not found**）。
5. **配置隔离**
   - **Skills 与 MCP 统一管理**：每个会话构建 skills 软链接视图并按厂商转为对应启动参数（v2.2+ 演进为 AionUi 托管层），MCP 通过统一界面导入或配置 `mcpServers` JSON（[AionUi](https://github.com/iOfficeAI/AionUi)；见 `docs/superpowers/research/2026-11-24-prior-art-and-direction.md`）。
   - 其余全局配置与账号默认继承用户环境（无头/WebUI 模式下曾通过 `$HOME` 软链接共享数据目录）（[AionUi](https://github.com/iOfficeAI/AionUi)）。
6. **审批模型**
   - 交互模式下按会话显示工具权限弹窗与 `AskUserQuestion` 提示；同时提供 **YOLO / Full-Auto 模式**（常用于 24/7 定时或后台任务），对支持的后端（如 Codex）自动绕过确认提示与沙箱限制（full-auto / no-sandbox）（[AionUi](https://github.com/iOfficeAI/AionUi)）。

---

### 1.7 PraisonAI (`github.com/MervinPraison/PraisonAI`)

1. **启动 Agent 的方式**
   - **两者兼具**：核心框架 `praisonaiagents` 通过 **API Key** 环境变量（如 `OPENAI_API_KEY`）支持 24+ 家 LLM 提供商；编码包 `praisonai-code`（`cli_backends/`）则调用外部 CLI（`claude`、`codex`、`gemini`、`grok` 四套后端）（[PraisonAI](https://github.com/MervinPraison/PraisonAI)，`README.md`、`src/praisonai-code/praisonai_code/cli_backends/`；见 `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`）。
2. **凭据暴露**
   - API Key 存于用户环境变量或本地配置；外部 CLI 后端继承用户本地环境与登录态。
   - 官方威胁模型文档（[praison.ai/docs/features/threat-model](https://praison.ai/docs/features/threat-model/)）将用户环境变量、本地配置与注册工具划为 Trusted Side，并明确声明其沙箱 **`Not a security boundary`**。
   - Home 下其余密钥无 OS 级读屏蔽；项目历史上已披露 100 条 GitHub 安全公告（含 22 条 critical，涉及沙箱逃逸与 `hooks.json` 持久化 RCE）（[PraisonAI Security Advisories](https://github.com/MervinPraison/PraisonAI/security/advisories)；见 `deepseek.md`）。
3. **文件系统隔离**
   - 编码 CLI 提供 `GitWorktreeAdapter`（`praisonai run --worktree`），但**默认关闭（off）**，且在非 git 仓库下为 no-op（[praison.ai/docs/features/cli-worktree-isolation](https://praison.ai/docs/features/cli-worktree-isolation/)）。
   - 提供应用层 `SubprocessSandbox` / `SandboxPolicy`（黑名单拦截 `rm`/`sudo` 与 `/etc`/`/var` 等系统路径，并设置内存/CPU 限额），但文档自承 `Not a security boundary`，且曾曝出 CVE-2026-60085（`SecurityPolicy` 在部分执行 sink 未被一致强制校验导致绕过）（[praison.ai/docs](https://praison.ai/docs)）。无强制 Seatbelt / bubblewrap / VM 隔离。
4. **网络隔离**
   - 未在核心编码后端或默认运行中发现强制网络出站限制（**not found**）。
5. **配置隔离**
   - **不隔离**：直接加载用户本地环境、配置与 hooks（曾因 `hooks.json` 引发持久化 RCE）。
6. **审批模型**
   - 通过 `@require_approval` 装饰器及交互式回调拦截高危工具（如 `execute_command`），也支持 `--dangerously-skip-permissions` 或自动化等级配置；历史上曾曝出未鉴权 Jobs API 配合 YAML `approve` 字段触发 `set_yaml_approved_tools` 绕过审批的严重漏洞（[PraisonAI](https://github.com/MervinPraison/PraisonAI)）。

---

## 2. 对比总表

| 项目 | 1. 启动方式与厂商 | 2. 凭据暴露与 Home 密钥 | 3. 文件系统隔离 | 4. 网络出站限制 | 5. 配置隔离 | 6. 审批模型 |
|---|---|---|---|---|---|---|
| **T3 Code** | 本机 CLI（Claude / Codex / agy / Cursor / OpenCode / Grok / ACP） | 复用宿主登录态；多账号用 `CLAUDE_CONFIG_DIR` / `CODEX_HOME`；Home 密钥屏蔽 **not found** | 每线程可选 Git worktree；无宿主 OS 沙箱，透传 Agent 自带 `sandboxPolicy` | 宿主无限制，仅透传 Agent 自带开关（如 Codex `network_access`） | 默认全局；可按实例 env 切目录（不改 `HOME`） | 四档 `runtimeMode`（含 `Full access` 绕过） |
| **Orca** | 本机 CLI（Codex app-server / Claude SDK / agy ACP / ACP） | 复用宿主登录态；镜像 `~/.codex`、软链接 `~/.claude`；Home 密钥屏蔽 **not found** | 每任务 Git worktree；无宿主 OS 沙箱，依赖底层 CLI 或外部 Docker | **not found** | 复用全局配置并向全局装终端 hooks；仅自注入 MCP 走启动参数 | 支持 `--dangerously-skip-permissions`；交互态仅「允许/拒绝一次」 |
| **Herdr** | 本机 CLI（22 manifest / 24 种） | 直接继承完整宿主账户与明文会话；明确声明「非沙箱」；云插件过滤 `.env` | Core 无 OS 沙箱，opt-in worktree；云插件可跑远端容器 | Core 无限制；Lens 等云插件可设 default-deny | 不隔离，全量加载全局配置 | 不做权限代理；云插件以 patch 回传人工审阅 |
| **Paseo** | 本机 CLI（6 内置 + 5 专用 + 40 ACP） | 明确运行在用户上下文与现有凭据下；Home 密钥全暴露 | 完整 worktree 生命周期（`$PASEO_HOME/worktrees`）；无宿主 OS 沙箱，可透传 Codex `sandbox_mode` | 宿主无限制，可透传 Codex `network_access` | 不隔离，运行于用户全局上下文 | 守护进程可加性权限（暂无文件级）；Agent 层可配 `never` 或 `hub.execute` 绕过 |
| **vibe-kanban** | 本机 CLI（10+ 厂商，已停更） | 复用本机登录态；支持 `CODEX_HOME` 切目录；Home 密钥屏蔽 **not found** | 每尝试自动建 worktree；无宿主 OS 沙箱，透传 Agent 沙箱档位 | **not found**（仅本地 HTTP 防 DNS 重绑定） | 默认全局；支持 `CODEX_HOME` | `ExecutorApprovalBridge` 统一桥接 `CanUseTool` / `AskForApproval`；支持 bypass |
| **AionUi** | 自有引擎 `aionrs`（API Key）+ 本机 CLI（20+ ACP） | API Key 由桌面端管理（曾用 `keytar`）；外部 CLI 走本机环境；Home 密钥屏蔽 **not found** | 支持接入 Git worktree；无宿主 OS 沙箱 | **not found** | Skills 会话软链接/托管视图 + 统一 MCP 界面；其余继承全局 | 会话级权限弹窗 / `AskUserQuestion`；支持 YOLO / Full-Auto 模式 |
| **PraisonAI** | 核心框架（24+ API Key）+ `praisonai-code`（4 家 CLI） | 环境变量 API Key + 本机 CLI 环境；Home 密钥全暴露，自承 `Not a security boundary` | `--worktree` 默认 off；应用层 `SandboxPolicy` 黑名单（曾被绕过），无强制 OS 沙箱 | **not found** | 不隔离，加载全局环境与 hooks | `@require_approval` 装饰器 + bypass 标志（曾曝 YAML 绕过漏洞） |
| **Polyclave v5** | 本机 CLI Worker（Codex / Claude / agy / dsh）+ Hub（API/CLI） | 仅链接必要登录文件进隔离 home；进程自身可读自身凭据；其余写入被 OS 沙箱锁死 | 每 Attempt 独立 worktree + 暂存裸仓；Claude/agy/dsh 强制宿主 **Seatbelt**（fail-closed）；Codex 用 `workspace-write` | 宿主 Seatbelt 仅放行 DNS + 443（dsh 本机模型加回环端口） | 隔离 home，仅通过 cc-switch 共享 skills，其余不复用、不写全局配置 | 无人值守 Worker 全自动跑在沙箱内；交付受 R1、scope 契约与 PR Gate 硬门禁约束 |

---

## 3. Where Polyclave stands（对照 Spec 决策 17、19、20）

对照 `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` 中的决策 17、19、20，Polyclave 在同类项目中的位置非常清晰：

1. **决策 17 与 19（Worker 沙箱策略的演进与 fail-closed 立场）**
   - 7 个调研项目在本地直跑场景下**无一例外没有自建宿主级 OS 沙箱**：Herdr 与 Paseo 在安全文档中直接免责；T3 Code、Orca、vibe-kanban 最多透传底层 CLI 的沙箱参数，且普遍提供一键绕过（`Full access` / `YOLO` / `--dangerously-skip-permissions`）；PraisonAI 的应用层黑名单则被自身标注为 `Not a security boundary`。
   - Polyclave 在决策 17 中最初也希望复用各家自带沙箱（Codex `workspace-write`、`agy --sandbox`），仅对必须跑 `bypassPermissions` 且自带沙箱只管 Bash 的 Claude 保留宿主 Seatbelt。但实机验证（batch 6A Task D）证明 `agy acp --sandbox` 无法限制写入 worktree 之外的路径和 `.git`，因此决策 19 果断将 `agy` 与 `dsh` 全部纳入**宿主 Seatbelt 强制隔离**（仅允许写入 worktree、隔离 home 与 state `tmp`），将 `requires_external_isolation` 设为 `true`（无法提供隔离的主机直接拒绝派发），并在 agy ACP 权限回调中二次拒绝 worktree 外的编辑调用。
   - **定位结论**：在「本地驱动已登录 CLI」这一赛道中，Polyclave 对文件写边界和网络出站收口（DNS + 443）的强制力**高于全部 7 个竞品**。同时决策 19 也诚实地界定了真实边界：让已登录的 Agent 干活，其进程必然能读到自己的登录凭据——这是所有本机 CLI 编排器共同面对的物理上限。

2. **决策 20（dsh 登录态与配置隔离）**
   - 竞品在配置管理上呈现两极：要么完全不隔离（Herdr、Paseo、PraisonAI），要么镜像/软链接用户整套全局配置甚至改写全局 hooks（Orca），只有 T3 Code / vibe-kanban 允许手动通过 `CODEX_HOME` / `CLAUDE_CONFIG_DIR` 切换目录。
   - Polyclave（决策 20）在隔离 home 的前提下，采取**最小必要链接 + 无密钥 overlay**：不读取、不复制密钥内容，仅把 `~/.dsh/.credentials.yaml` 链接进隔离 home，并在私有 `--patch` overlay 中重新启用 headless 关闭的 `credentials` 插件；同时把不含 key 值的模型定义文件 `~/.dsh/profiles/headless/cordis.patch.yml` 作为额外 `--patch` 层传入。这既避免了 Orca 式全局配置污染，也避免了在宿主层缓存或传递明文 API Key。

---

## 4. 值得借鉴的具体做法与权衡

1. **在宿主 Seatbelt 中显式屏蔽 `~/.ssh`、`~/.aws` 等敏感路径的读权限（纵深防御）**
   - **来源启发**：PraisonAI 生态关于「OS 沙箱往往只限制写入而放开用户 Home 读取」的反思，以及本地 CLI 凭据暴露面的共性问题。
   - **做法**：在 Polyclave 既有的 Seatbelt profile（Claude / agy / dsh）中，除限制可写路径外，显式对 `~/.ssh`、`~/.aws`、`~/.config/gcloud`、系统钥匙串之外的明文密码库及非当前 worktree 的 `.env` 添加读拒绝规则。
   - **权衡**：能显著降低 Agent 被提示词注入后顺手窃取用户其他系统凭据的爆炸半径；但可能误伤需要读取 `~/.ssh/known_hosts` 或特定云 CLI 配置的合法构建脚本，需要清晰的报错提示或按仓库白名单放行。

2. **云/容器沙箱作为可选「高隔离执行后端」插件（打包前剥离 `.env` 与本地密钥）**
   - **来源启发**：Herdr 的 `herdr-e2b-sandbox` / Lens Agents 插件模式。
   - **做法**：保持当前本地 Seatbelt + worktree 主路径不变，未来若需支持完全不可信仓库或 Windows 等无 Seatbelt 主机，可将 Attempt worktree 打包（剥离 `.env` 与本地凭据）送入默认拒绝出站的远端容器沙箱运行，仅把 patch/commit 带回宿主做 R1 核证。
   - **权衡**：是唯一能从根本上切断「Agent 进程读取本机登录态与 Home 其余文件」的方案；代价是引入云容器成本、网络延迟，且无法直接使用依赖本机桌面登录态的订阅 CLI。

3. **多账号场景下使用 `CLAUDE_CONFIG_DIR` / `CODEX_HOME` 而非覆写 `HOME`**
   - **来源启发**：T3 Code 与 vibe-kanban 的多实例配置实践。
   - **做法**：当同一厂商需要区分工作/个人配置时，优先使用厂商原生的配置目录环境变量，保持系统钥匙串与主目录工具链路径一致。
   - **权衡**：兼容性更好，但**不能替代 OS 沙箱**——若无 Seatbelt 约束，进程依然可以直接访问原 `~/.ssh` 或其他默认目录。

4. **协议级统一审批桥接（针对交互式/半自主模式）**
   - **来源启发**：vibe-kanban 的 `ExecutorApprovalBridge`（统一映射 Codex `AskForApproval` 与 Claude `CanUseTool`）以及 T3 Code 的 `runtimeMode` 分级。
   - **做法**：若未来 Hub 或特定高危操作需要暂停等待人工确认工具调用，可复用统一审批事件桥接，而不必只提供「全自动放行」或「终端卡死」两极。
   - **权衡**：能提升半自主任务的可观测性与可控性，但对于 Polyclave 无人值守后台 Worker 会引入阻塞等待、降低吞吐；因此 Polyclave 当前「Worker 沙箱内全自动 + 交付层 R1 / scope / PR Gate 硬门禁」的划分依然更合理。

5. **在文档与 UI 中明确标注「非安全边界」与可信前提**
   - **来源启发**：Herdr、Paseo 与 PraisonAI 的正面与反面经验（PraisonAI 因应用层黑名单被当成安全边界而暴露多起高危绕过）。
   - **做法**：向用户明确说明：Git worktree 隔离、应用层路径检查与本地 CLI 自身沙箱均**不防止进程读取其自身登录凭据**；真正的防线在于宿主 Seatbelt（对受支持的厂商）、R1 外部核证与 PR Gate 门禁。
   - **权衡**：能够建立准确的安全预期，避免用户误把「隔离工作区」等同于「可安全运行恶意代码」；代价是文档表达会更审慎，不会过度承诺「零泄漏」。
