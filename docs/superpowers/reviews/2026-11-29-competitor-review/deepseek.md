# 竞品对抗性对比与立项必要性审查 — Polyclave v5 vs Paseo / herdr / PraisonAI

## 1. 审查元信息

| 项 | 值 |
|---|---|
| 审查模型 | DeepSeek Harness 根代理（本会话 profile，模型 id 由宿主注入，未在仓库留痕） |
| 审查基线 | 本地 `main` @ **`aade13c`**（`fix(tests): avoid real macOS Keychain reads during offline worker tests`，2026-11-29 03:52 -0500）；`origin/main` 记录见 `README.md` 验证表 |
| 日期 | 2026-11-29 |
| 审查性质 | 只读竞品调研 + 立项审查。未修改代码/测试/配置，未 `git commit` / `git push`，未运行真实 `codex` / `claude` / `agy` / `dsh` CLI，未访问真实 GitHub（只读公开 API）、未使用真机配对。 |
| 离线核对 | 本机跑过一次 `cargo test --locked --workspace`，退出码 0，合计 **245 passed / 0 failed**。该结果只用于确认「代码确实能跑」，不作为任何验收或竞品结论的依据。 |
| 一手事实边界 | Polyclave 侧结论全部来自本仓库代码与文档；竞品侧结论全部来自 GitHub REST API、raw 文件、官方文档站页面（抓取时间 2026-11-29 约 09:00 UTC）。**没有任何一条竞品结论来自记忆或二手博客。** |

**实际通读或抓取的对象**

- Polyclave 侧（仓库相对路径）
  - 顶层：`README.md`、`PRODUCT.md`、`AGENTS.md`、`REVIEWER.md`、`HANDOFF.md`（末尾三节）、`Cargo.toml`
  - 设计：`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`（R1 定义、§4.3、prior-art 表）
  - 前期调研：`docs/superpowers/research/2026-11-24-prior-art-and-direction.md`、`2026-11-25-orca-comparison.md`
  - 经验库：`docs/LESSONS.md`
  - 代码：`crates/polyclave-core/src/{classify,mirror,scope,worktree}.rs`、
    `crates/polyclave-hub/src/{pr_gate,council,evolution}.rs`、
    `crates/polyclave-mesh/src/lib.rs`、`crates/polyclave-adapters/src/{agy,dsh,claude}.rs`、
    `crates/polyclave-proto/src/dto.rs`（`ReviewMode`）、
    `bins/polyclaved/src/{routes.rs,hub_api.rs,hub_api/http.rs}`
- 竞品侧
  - `api.github.com/repos/{getpaseo/paseo, herdrdev/herdr, MervinPraison/PraisonAI, DustNonStar/polyclave}`
  - `raw.githubusercontent.com/getpaseo/paseo/main/README.md`；`api.github.com/repos/herdrdev/herdr/readme`
  - `paseo.sh/docs`、`/docs/parallel-development`、`/docs/hub`、`/docs/orchestration`、`/cloud`
  - `herdr.dev/docs/{concepts,agents}/`、`/mobile/`、`/core/`、`blog/herdr-raised-a-seed`
  - `praison.ai/docs/features/{threat-model,cli-worktree-isolation}/`
  - 二手交叉验证：HN Algolia、App Store 页面、pypistats、npm registry

---

## 2. 一句话结论

> **B：建议收缩聚焦后推进 —— 但只留一条线：把「宿主独立核证交付」做成产品。其余全部砍掉。**

并且，三个对标对象里有一个根本不是竞品（PraisonAI），另外两个正面战场打不赢（Paseo / herdr）；真正该怕的两个（T3 Code 7.7 万星、Orca）早已在本仓库 `docs/superpowers/research/` 里分析过。**当前缺的不是竞品情报，是取舍纪律。**

---

## 3. 先纠正三个前提

### 3.1 PraisonAI 不是同类竞品，把它列进来是分类错误

它是 Python agent 平台（MIT，9,713★，871 个 release，`praisonaiagents` / `praisonai-code` / `praisonai-bot` / Ship 四层发布物），仓库 description 与 topics（`regulated-industries, air-gapped, on-premise`）显示其核心叙事是「受监管行业的离线私有 AI」。coding agent 编排只是它第三层能力包。

拿它对比 Polyclave 的 R1 / PR Gate，等于拿 LangChain 对比 tmux。**唯一的有效信息是反面教材**：100 条可见安全公告（`critical 22 / high 61 / medium 17`，2026-05-19 → 2026-11-19）、CVSS 10.0 沙箱逃逸、`hooks.json` 持久化 RCE，而它自己的威胁模型页写着 `Not a security boundary`，`--worktree` 默认 off。一个常驻守护进程 + 自主改代码的产品，隔离默认关，结局就是这个。

### 3.2 herdr 不在同一赛道，但它证明了一件对 Polyclave 不利的事

herdr 是终端复用器（53,454★，Apache-2.0，2,471,368 次下载，98 个 release，$6M seed、Bessemer 领投）。它不碰 git、不做编排策略。它的文档**亲手否认了自己能证明任务完成**：

> `unknown` means an agent is present but Herdr cannot classify it confidently; **it does not prove completion**.
>
> Antigravity and Grok count as idle once they return to their prompt, **even if background tasks, monitors, or subagents are still running**.

也就是说：一个 53k star、247 万下载、拿到真金白银融资的项目，公开承认「我不知道它干完没有」，然后**照样卖爆**。这是对 Polyclave 立项前提最硬的一击 —— 市场当前并不为「完成态可核证」这个不变量付费。

### 3.3 Paseo 是唯一真正的正面竞品，而且它已经把 Polyclave 规划的东西做完了

26,186★ / 3,248 fork / Apache-2.0 / 235 个 release（v0.1.2 2026-02-11 → v0.18.1 2026-11-27，约 24.5 版/月）/ `@getpaseo/cli` 近 28 天下载 179,560 / App Store 4.9 分（120 评）/ Hub 已收费 $15/seat/月（Free 50 runs/月）。

它有的：worktree 隔离、10 个 native provider + 40 条 ACP 长尾目录、原生 iOS/Android、E2EE relay、TypeScript SDK、插件市场、`/paseo-advisor` `/paseo-committee` 异体评审 skill、Hub 事件触发（GitHub / Linear / Slack / Discord / Schedules / Webhooks）、Docker 自托管、SSH 隧道。

**它没有的只有一样：R1。**

---

## 4. 竞品能力矩阵

| 维度 | **Polyclave v5** | **Paseo** | **herdr** | **PraisonAI** |
|---|---|---|---|---|
| **定位与核心场景** | 单机 hub 主控 + 多厂商 Worker，**宿主自己核证交付**。多 Agent 编排 + 后台自治（Hub 会话派活） | 多端同源的 ADE：桌面 / 原生手机 / Web / CLI / SDK。多 Agent 编排 + IDE 集成 + 后台自治（Hub 触发器） | agent 的终端运行时（tmux 替代）。**不编排**，只保证终端不死 + 告诉你谁卡住了 | agent 平台（受监管行业离线私有化）+ 附带 coding CLI 与 Ship PR 流水线 |
| **仓库隔离** | **已实现**：每 Attempt 独立 worktree + 独立暂存裸仓；宿主自持裸镜像（`denyDeletes` / `denyNonFastForwards`）；崩溃后旧 Attempt 标 `superseded`，`n+1` 从干净 base 重开 | **已实现（git 层）**：`New worktree`（branch-off / checkout-branch / checkout-pr），路径 `$PASEO_HOME/worktrees/...`，可 `.worktreeinclude` | **部分**：`herdr worktree create/open/list/remove`，opt-in，只跑 `git worktree remove`，不删分支 | **部分**：`GitWorktreeAdapter` + `--worktree`，**默认 off**，非 git 仓库 no-op |
| **沙箱 / 安全边界** | **部分**：Claude Worker 走 macOS Seatbelt（实测拒绝 `~/.ssh` 读、放行 DNS + 443）；**Windows 上 Claude Worker 直接拒启（fail-closed）**；codex / agy / dsh 无沙箱 | **无**。`Agents run in your user context with your existing credentials`。Linux sandbox 只保护 Chromium，不保护 agent | **无**，且明确否认：`Core runs commands with your account's access. It is not a sandbox or a permission broker for agents.` | **无**，自认 `Not a security boundary`；100 条 advisory / 22 critical |
| **R1 宿主提交验证（完成态防伪）** | **已实现**：`submit_result` 一次性 MCP 令牌签收 → 回执 SHA == 宿主镜像分支 tip → base 是祖先 → 全区间每提交带 `Run-Id: <runId>` trailer → 才 `done`。`classify.rs` 70 行是全函数，无歧义分支 | **无**。`client.agents.create()` → `await agent.waitForFinish()` → 读 `result.lastMessage`。完成 = agent 说完了 | **无**。屏幕 manifest 形状匹配（22 份）或 OSC 7501 自报。文档亲口否认是完成证明 | **无**。Ship 的 `approvals.yml` 是 commit check，不是交付核证 |
| **作用域检查** | **已实现**：三层 `touched_paths` 契约；越界先让 Worker 返修 1 次，二次越界 escalate 给 Hub（`check_touched_paths` + `bounce_scope_violation`） | **无**（`docs/permissions.md` 自承 `Permissions are daemon-wide today`，file preview 尚未做资源级） | **无** | **无** |
| **多厂商编排** | **已实现但窄**：4 个 Worker（codex / claude / agy / dsh）+ Hub provider（API: DeepSeek；CLI: codex / claude）。**调度由宿主代码执行，禁止模型互相派活** | **已实现且宽**：6 个 manifest 内置 + 5 个专用适配器 + 通用 `acp-agent.ts` 罩 40 条 ACP 目录。agent 可调 agent（MCP + CLI 双通道）、`queue/steer/interrupt`、profiles、schedule、heartbeat | **已实现**：22 份 detection manifest + 24 个 `agent start --kind`；agent 通过 CLI / socket 递归驱动 agent | **部分**：24 家 LLM provider；claude / codex / gemini / grok 四套 CLI backend（含 resume + JSONL） |
| **异构 / 盲审代码审查** | **已实现且是强制**：一次性 worktree 盲审 `base..head` 全量 diff；reviewer preflight（没 reviewer 就**不推**）；`ReviewMode` 四档（Off / DailyHeterogeneous / TokenSaverBlind / MilestoneCrossReview）；高危保留 2 人下限；`max_revise_rounds` 熔断回 Hub；另有 Council 二层 | **部分（且是自愿）**：`/paseo-advisor` `/paseo-committee` 是 `npx skills add` 装的 **SKILL.md**，agent 可以不听。应用内 diff 注释 + 把意见作为 `type:"review"` attachment 发回 agent | **无**。文档里的 `reviewer` 只是「起一个叫 reviewer 的 codex」的配方 | **部分**：Ship Pillar 1 内联自审 + Pillar 2 CI Steward（修 3 次）；**永不 merge** |
| **PR / 合并门禁** | **已实现**：只推精确 R1 核证的 `result_sha`；`expectedHeadOid` 锁死 auto-merge；reviewer 用独立账号（`reviewer_token` ≠ `bot_token`）；停在 `awaiting_human_approval` 等人在手机上批；全局 Pause 真的撤 GitHub auto-merge | **部分**：`github-service.ts` 4,635 行（create / merge / auto-merge / checks rollup），但**无 approval 状态机、无必需审批、无 merge queue、审查与合并之间无强制门禁** | **无**（他们自己造 herdr 时用 Greptile + CodeRabbit 当 CI 卡口，但这不是 herdr 的功能） | **部分**：draft PR + `approvals.yml` commit check；**Never merge** 是硬约束 |
| **远程访问** | **部分**：仅 Tailscale Serve（`tailscale serve --bg 4310`）+ 一次性票据换长期凭证 + 宿主端撤销。无 relay、无 SSH、无 Docker、无自托管 Web UI 多端 | **已实现（最强）**：自研 E2EE relay（Noise NK + X25519 + ChaCha20-Poly1305，公钥走 URL fragment，默认关）+ SSH 隧道 + Tailscale 直连 + Docker 自托管 Web UI | **已实现**：`herdr --remote ssh://`、`machine add` 多机单侧边栏、无账号无云中转 | **部分**：`praison-daemon`（强制 loopback）、bot 网关 10 通道 |
| **移动端** | **部分**：浏览器页面（Tailscale 访问）。**无原生 App、无推送**（只本机 / ntfy 元数据） | **已实现**：Expo 原生 iOS/Android（App Store 4.9 / 120），语音输入、push、每版附 APK | **已实现**：iOS `id6828898364` + Google Play `dev.herdr.app`，走 SSH 直连 core | **部分**：`src/praisonai-mobile/` 365 文件（Tauri），但**是否用于查看/批准 coding 会话未查到证据** |
| **易用性 / 上手门槛** | **很差**：装 Rust + Node 26 → 先 `npm ci && npm run build` UI → `cargo build`。**无 LICENSE、无 release、无安装包** | **最好**：下载 App / `npm i -g @getpaseo/cli` / brew / Docker 一行 | **好**：`curl -fsSL https://herdr.dev/install.sh \| sh` / `brew install herdr` / `mise` / Windows PowerShell | **中**：`pip install praisonai`（9 个包） |
| **生态成熟度** | 0★ / 0 fork / 0 release / 0 用户 / 0 贡献者 / 5 天 282 commits / 38,008 行 src + 10,499 行测试 / 245 测试全绿 | 26,186★ / 6,970 commits / 263 贡献者（但 `boudra` 一人 78.9%）/ 1,042 open issue、1,180 open PR | 53,454★ / 98 release / 2.47M 下载 / 89 贡献者（一人 70%）/ 543 open issue / $6M seed | 9,713★ / 871 release / 1,021 commits 近 30 天 / 一人 54.3% / HN 讨论 ≈ 0 |
| **开源 / 商业状态** | **法律上不是开源**：根目录无 `LICENSE`。无 release。 | Apache-2.0 + Hub 收费（Free 50 runs/月；Pro $15/seat/月）+ 赞助位 | Apache-2.0 + 无付费层 + $6M seed | MIT + 企业版 early access（无定价页，`praison.ai/pricing/` → 404） |

（表内新增了一行「R1 宿主提交验证」，因为这是本次审查的决定性轴，不属于原定的五个维度。）

---

## 5. 重叠度与不可替代性分析

### 5.1 已经造完的轮子（别人更成熟，而且追不上）

| Polyclave 造了 | 谁已经做得更好 | 差距量级 |
|---|---|---|
| Tauri v2 桌面壳 + 三栏 UI（`DESIGN.md` 58KB，UI 3,841 行 TS） | Paseo 的 Electron + 编辑器 + 终端 + 内置浏览器 + diff 分屏；herdr 的 TUI + GPUI App | **一个数量级**。他们各自 235 / 98 个 release 打磨过 |
| 4 个 vendor 适配器 | Paseo：6 native + 40 ACP 一条通用适配器全罩 | **10 倍覆盖**，且新增 provider 只需 6 步 checklist |
| Tailscale + QR 配对 + 手机审批 | Paseo：原生 App + E2EE relay + push + 语音；herdr 双商店 App | **代差**，不是差距 |
| Attempt worktree 隔离 | Paseo 的 worktree 生命周期（`.worktreeinclude`、`paseo.json` setup/teardown、最后引用方归档后自动 teardown） | Polyclave 更严格（每 Attempt 独立暂存仓），但**用户感知不到** |
| Council（异构顾问 + escalation level） | Paseo `/paseo-committee`（两个对立 agent 做根因 + 出方案） | **重叠**，且 Polyclave 有两套审查系统，多了一个 |
| SCM observer / 外部事件回灌 | Paseo Hub：GitHub / Linear / Slack / Discord / Schedules / Webhooks，YAML 化 trigger + `hub deploy` | **覆盖面差一个量级** |
| Mesh（跨机派单 + 衰减 token + 预算 A+C） | Paseo `paseo run --host workstation.local:6767`；herdr `machine add` | **635 行 + 一堆路由 + 计费规则，换一个 `--host` 的等价物**。且从未两机实跑 |

### 5.2 真刚需差异（逐条到代码里核过，只有 3 条）

**① R1：完成态由宿主外部状态判定，不由 agent 自述。**
这是唯一一条**两家都公开承认自己没做**的。不是「他们做得浅」，是「他们的架构里没有这个位置」：Paseo 的完成语义挂在 `await agent.waitForFinish()` 上，herdr 挂在「提示符回来了」上。

Polyclave 的实现有三处别人难补的细节：

- 镜像 `receive.denyDeletes` + `denyNonFastForwards` → agent 不能靠 force-push 造假；
- 全区间 `Run-Id` trailer 校验 → 挡住「把自己上游的提交冒充成本次成果」（`mirror.rs::branch_problem` 逐 commit `git show --format=%(trailers:key=Run-Id,...)`）；
- `classify_run` 是 70 行全函数，`BranchCheck::Unreadable` → `Interrupted` 而非 `Done`，**未知永不升级为成功**。这条和 herdr 的 `unknown` 处理是同一种克制，但他们只做到「告诉你」，Polyclave 做到「拒绝结算」。

**② 「无法证明 Worker 已停写」时降级为 Attempt 世代，而不是重试同一现场。**
Paseo 文档自承：`This is best-effort continuation… there is no recovery retry loop or exactly-once turn guarantee`。Polyclave 的做法：macOS 上 Worker 已启动后取消 → 旧 Attempt 标 `cancelled` / `superseded`，`n+1` 从干净 base 重开，旧 worktree 一个字节不复用（`PRODUCT.md` §Attempt isolation，`worktree.rs::prepare_attempt`）。这是 Paseo 补不上的，因为它的 UI 假设「worktree 是用户的资产」。

**③ 审查是门禁，不是建议。**
Paseo 的 committee 是 SKILL.md；Polyclave 的 `execute_admitted_pr_gate` 里，reviewer `check_available` 失败就 escalate 且不推任何东西（`pr_gate.rs:975-1000`），`touched_paths` 越界先返修再 escalate，`expected_head_sha` 不匹配就拒绝 `approve_pr_gate`。**这是「能力」与「制度」的差别**，而制度这个东西只有宿主能提供。

### 5.3 自嗨差异（该砍的，不要自我安慰）

| 以为是差异，其实不是 | 证据 |
|---|---|
| **Mesh 跨机零信任网格** | 635 行 + Biscuit 式衰减 token + 预算 A+C + 并发上限，换来的能力是 Paseo 一条 `--host` 命令。**从未两机实跑**。个人开发者的真实痛点是「我的第二台机器能不能用」，不是「我要离线可验证的多跳能力令牌」 |
| **Teach-Once / 自我进化 / 社区蒸馏** | `evolution.rs` 的 `local_embedding` 是 128 维**哈希字节三元组计数**，`PRODUCT.md` 自己写「Do not call it semantic search」。且 project owner 已决定 **paused**。没有人因为「自动蒸馏技能」而选一个工具 |
| **四档 ReviewMode + role presets + reasoning effort 全链路** | 0 个用户的时候先做了 4 种档位。`TokenSaverBlind` 与 `MilestoneCrossReview` 的区别，是一个还不存在的用户才会提的需求 |
| **两套审查系统（PR Gate + Council）** | Council 的 escalation level 和 PR Gate 的 `max_revise_rounds` 是同一个问题的两个答案。留一个 |
| **Windows 支持** | Windows 上 Claude Worker **fail-closed 直接拒启**（无沙箱）。Windows 用户拿不到最强调的那条隔离。双平台 CI 的成本，换一个「跑不完整」的平台 |
| **58KB 的 DESIGN.md + Deep Obsidian / Daylight Crystal 设计系统** | 0 个用户之前锁定视觉系统，然后去打 Paseo（4.9 分原生 App）最擅长的界面仗。必输 |
| **227KB HANDOFF + 86KB PLAN-ISSUES + 三 agent 接力流程** | 这套流程是好东西（它确实让 5 天产出 48k 行且 245 测试全绿），但它是**给作者省时间的**，不是给用户创造价值的。不要把它当成产品的一部分去炫耀 |

### 5.4 必须更正的一条既有记录

多轮记忆里「真实环境（真实 codex / claude / dsh CLI、真实 GitHub、真机扫码）尚未实跑」已过时。按 `HANDOFF.md` 末尾三节核实：

- **Stage 2 真实环境验收 V1–V5 全部通过**，期间修掉 3 个真实缺陷（`245f133`、`376a14a`、`8c6e997`）：
  - V1 codex + claude：真实 CLI 跑通，Run `r4243339c` `done` / `result_source=agent` / 24s；修复 Seatbelt 拒绝 Keychain 导致 claude Worker `Not logged in` 的 P0（改用宿主绑定 `Polyclave.Claude` / `oauth_token`）；
  - V3：真实异构评审 —— codex Worker + claude Reviewer（第二个 GitHub 账号）。埋入缺陷拿到 `CHANGES_REQUESTED`，Attempt 2 只改 `notes.md` 且 `README.md` 字节不变，二轮 `APPROVED`，gate 进入 `awaiting_human_approval`；
  - V4-A / V4-B：真实 PR 合并；必需 check 仍在跑时 arm auto-merge（SQUASH），全局 Pause 真的移除 GitHub 上的 auto-merge 请求；
  - V5：真机 Tailscale + 扫码配对，手机上批准 gate `g8da71fd1` 后 PR #1 合并；撤销设备后手机页面立即要求重连。
- **Stage 3A 由 Polyclave 自己开发完成**（5 个真实 Run：`b2bf506` / `ba2d12d` / `6dcb05e` / `ed01838` / `12124bc`）。

这不是客套：一个 5 天、0 star 的仓库，真的在真机上把「异构盲审 → 精确 SHA 推送 → 人手机批准 → 合并」跑通了，并拿自己 dogfood 过。这比 99% 的 0-star 仓库走得远 —— 也是本审查给出 B 而不是 C / D 的唯一理由。

（该更正已写回项目记忆，标题 `Correction: 真实环境验收状态（V1–V5 已全部通过）`。）

---

## 6. 灵魂拷问：**B（收缩聚焦后推进）**

### 6.1 为什么不是 A（强烈建议继续推进）

1. **法律上现在不是开源项目。** 根目录没有 `LICENSE`，GitHub 上 0 release。任何人 clone 下来默认「保留所有权利」。在这两样补上之前，「通用开源产品」是个不存在的东西。
2. **正面战场的差距是代差，不是差距。** 4 个 provider vs Paseo 的 40 条 ACP；浏览器手机端 vs 原生双端 4.9 分；手写 3,841 行 UI vs 235 个 release 磨出来的编辑器 + 终端 + 浏览器 + diff。这不是「再写两个月」能追的距离。
3. **差异化本身没有市场验证，且反证很强。** herdr 53k star + 247 万下载，文档公开写「我不知道它干完没有」，照样融资 600 万；Paseo 26k star + 付费用户，完成态就是 `lastMessage`。**市场在用行为投票：他们容忍自述。** 不能假设「他们只是还没意识到痛」——那是创业里最贵的自我欺骗。
4. **核心不可替代部分只有约 1,500 行。** `mirror.rs` + `classify.rs` + `scope.rs` + `stage.rs` + `pr_gate.rs` 的 R1 那一半。剩下 46,500 行在跟人打一场必输的仗。

### 6.2 为什么不是 C（仅个人自用 / 练手）

R1 那一条不是玩具：它在真实 GitHub、真实双账号、真机上验过，并且回答了一个 26k 与 53k 星项目都公开回避的问题。这种东西不该只躺在作者自己的 Mac 上。而且已经 dogfood 过了 —— 它不是「理论上能跑」。

### 6.3 为什么不是 D（改用 / 贡献给现有项目）

- **贡献给 Paseo 不成立**：它的完成语义是 `waitForFinish()`，是 UI 与 SDK 契约的一部分。接 R1 要改它的 agent 生命周期 + 加宿主镜像层，等于重写主循环。且 `CONTRIBUTING.md` 写明 **Pull requests are closed by default**，生产代码 >3,000 行的 PR 基本不收，1,180 个 open PR 堆着。这条路在制度上就是关的。
- **贡献给 herdr 更不成立**：它是终端层，连 git 都不碰，R1 在它的抽象里没有位置。它的 core 已用 OSC 7501 表态「不猜屏幕」，即**主动放弃**判断完成态。

### 6.4 B 的具体内容：砍什么、留什么

**留（把 90% 注意力放这里）**

1. R1 核证三重（镜像 tip == 回执 SHA、base 祖先、全区间 `Run-Id` trailer）+ `Unreadable → Interrupted` 的保守分类。
2. Attempt 世代隔离（无法证明停写就换世代，绝不复用旧现场）。
3. PR Gate 的**制度**部分：reviewer preflight 不通过就不推、`touched_paths` 三层契约、`expected_head_sha` 绑定批准、`expectedHeadOid` 锁 auto-merge、独立 reviewer 账号。
4. **一个能被人一键装上并跑通的最小路径** —— 当前最大的空洞，比任何功能都重要。

**砍（冻结，不再投入）**

1. `polyclave-mesh` 整个 crate + 全部 mesh 路由 + 预算 A+C。
2. `evolution.rs` 全部（Teach-Once / 社区蒸馏 / 128 维哈希「向量」）+ `/evolution/*` `/skills` 路由。
3. Council 与 PR Gate 二选一 —— 留 PR Gate，Council 降级为 PR Gate 内部的一个 reviewer 选择策略。
4. `ReviewMode` 从 4 档砍到 2 档（`Off` + `Heterogeneous`）。等有第二个用户再谈档位。
5. Windows 目标平台。改成「仅 macOS」，把双平台 CI 的成本换成一条 provider。
6. UI 的视觉野心。三栏 + 主题 + motion 冻结在「能用」水平，不再和 Paseo 比界面。
7. 新增 provider（agy / dsh 保持现状即可，不再扩）。

**转向（若 4 周验证通过，这才是真正的产品形态）**

把 R1 抽成**能脱离 Polyclave 存在**的东西：`polyclave-verify`（一个二进制 / 一个 git pre-receive 钩子 / 一个 GitHub App）。这样不必赢 ADE 战争 —— 只需要让 Paseo、herdr，以及任何自己写编排脚本的人，能一行接入「宿主核证的完成态」。

---

## 7. 未来 4 周最关键的 3 个决策

### 决策 1：先证明「陌生人能跑起来」，而不是加功能

动作（本周内可完成）：

- 加 `LICENSE`（Apache-2.0，与依赖生态一致），打第一个 `v0.1.0` release，附 macOS arm64 的 `polyclaved` + `polyclave-app` 预编译包。
- 把「装 Rust + Node 26 + 先 build UI 再 build daemon」压成**一条命令**（`npx polyclave` 或 `install.sh`）。
- 写一页 5 分钟 quickstart，用**离线 fake CLIs**（`tests/fixtures/fake_agent.rs` 已存在）跑出第一个 `done`，不需要真实 vendor 登录。

**止损信号（任一条出现就停手转 D）**

- 30 天内，除作者之外完成 quickstart 的人数 < 5；
- 外部提问里超过一半是安装 / 配置问题，而不是「你们的核证怎么做的」；
- 4 周里超过 2 周花在打包和 CI 上。

### 决策 2：做一份「R1 能抓到、而它们抓不到」的对抗性证据集

动作：构造 6 个 fake-done 场景，每个都必须让 **Paseo 的 `waitForFinish` 判成功、Polyclave 的 `classify_run` 判 `needs_review` / `failed`**：

1. agent 报 SHA，但从未 push；
2. agent push 了，但没有 `Run-Id` trailer；
3. agent 把自己的上游提交 force-push 成「本次成果」；
4. agent 报 SHA A，push 的是 SHA B（镜像 tip ≠ 回执）；
5. agent 的 base 已被改写（base 不是祖先）；
6. agent 报成功，同时另一个写者仍在旧 Attempt 里写（`WriterCheck::Possible`）。

每个场景录一段 30 秒屏幕录制 + 一份 `git log` 证据。**这是唯一能拿出去卖的物料。**

**止损信号**

- 构造不出那种让**有经验的工程师**看完说「对，Paseo 这里会说 done 而且说错了，这坑我踩过」的场景；
- 6 个场景里有 3 个以上是「理论上会发生但现实中没人遇到」；
- 把材料发给 10 个 agent 重度用户，**0 个人问「怎么装」**（说明他们只当技术趣闻）。

### 决策 3：决定「是 ADE 还是核证层」，并且只做一个

动作：二选一，四周内不许改：

- **(a) 核证层**：抽出 `polyclave-verify`，做成能装进任何 git 服务端的 pre-receive 钩子 + 一个 GitHub App。Polyclave 本体降级为它的参考实现。
- **(b) 极窄 ADE**：只服务「一个人 + 一台 Mac + 需要手机批准的高危合并」。砍到只剩 Hub 会话 + Codex/Claude 两个 Worker + PR Gate + 手机浏览器审批。

判断依据只有一个问题：**更想让别人「用你的产品」，还是「用你的不变量」？** 前者要赢 Paseo，后者不需要。

**止损信号**

- 选 (a) 但 4 周内没有一个外部项目来问怎么集成；
- 选 (b) 但 4 周后作者日常工作时仍更愿意直接用 `claude` / `codex` 命令行（dogfood 停止 = 产品已死，比任何指标都准）；
- 无论选哪个，只要又开始写 mesh / 进化 / 新 provider / 新主题 —— **那就是在逃避这个决策**，直接判停。

---

## 8. 收尾

这个项目最珍贵的东西不是 48k 行代码，是 `classify.rs` 那 70 行 ——「未知永不升级为成功」。最大的风险也不是竞品，是**已经证明了自己能在 5 天里造出 48k 行，于是很容易继续造第 49k 行，而不是去问有没有第二个人想用**。

这两件事的差别，就是 B 和 C 的差别。

---

## 附录：证据索引

**Polyclave（本仓库，`main` @ `aade13c`）**

- `README.md`（架构、状态目录、Runs 与 Attempts、Verification status 表、平台）
- `PRODUCT.md`（定位、Operating Context、Capabilities and Constraints、Product Principles）
- `HANDOFF.md`（Stage 2 验收三节 + Stage 3A dogfood 节）
- `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`（R1 定义第 16 行；§4.3；prior-art 对照表；决策 10 / 11）
- `docs/superpowers/research/2026-11-24-prior-art-and-direction.md`、`2026-11-25-orca-comparison.md`（T3 Code / Orca / AionUi / zeroshot / vibe-kanban 既有分析）
- `docs/LESSONS.md`（第 5 条：测试夹具伪造生产前提）
- `crates/polyclave-core/src/classify.rs`（`classify_run` 全函数）
- `crates/polyclave-core/src/mirror.rs`（`reconcile`、`check_under_lock`、`branch_problem`、`staging_ref`）
- `crates/polyclave-core/src/scope.rs`、`worktree.rs`
- `crates/polyclave-hub/src/pr_gate.rs`（`execute_admitted_pr_gate`、`ReviewerExecutor::check_available`、`MirrorPusher::push_verified_sha`、`approve_pr_gate`）
- `crates/polyclave-hub/src/{council,evolution}.rs`、`crates/polyclave-mesh/src/lib.rs`
- `crates/polyclave-proto/src/dto.rs`（`ReviewMode`）
- `bins/polyclaved/src/hub_api/http.rs`（`/evolution/*`、`/skills`、`/mesh/*` 路由）
- 统计口径：`api.github.com/repos/DustNonStar/polyclave` → 0★ / 0 fork / 0 release / created 2026-11-25 / 无 license

**Paseo**

- `api.github.com/repos/getpaseo/paseo`（26,186★ / 3,248 fork / Apache-2.0 via `LICENSE`，API 判 `NOASSERTION` / pushed 2026-11-29T08:50Z）
- `raw.githubusercontent.com/getpaseo/paseo/main/README.md`
- `packages/protocol/src/provider-manifest.ts`、`packages/app/src/data/acp-provider-catalog.ts`
- `docs/architecture.md`、`docs/permissions.md`、`docs/agent-lifecycle.md`、`docs/hub.md`
- `public-docs/security.md`、`public-docs/worktrees/index.md`、`public-docs/orchestration-workflows.md`
- `CONTRIBUTING.md`（PR closed by default）、`CHANGELOG.md`
- `paseo.sh/docs`、`/docs/parallel-development`、`/docs/hub`、`/docs/orchestration`、`/cloud`（Free / Pro $15 定价）
- `apps.apple.com/us/app/paseo-remote-coding-agents/id6758887924`（4.9 / 120）
- HN `48377250`（92 分 / 54 评论）、`47575827`

**herdr**

- `api.github.com/repos/herdrdev/herdr`（53,454★ / 4,312 fork / Apache-2.0 / created 2026-03-27 / 默认分支 `master`）
- README（`the runtime your coding agents live on`）、`AGENTS.md`、`CHANGELOG.md`
- `herdr-core/docs/security.md`（`not a sandbox or a permission broker for agents`）
- `docs/.../agents.mdx`（`unknown … does not prove completion`；`idle status is not authorization to approve an action`）
- `src/detect/manifests/*.toml`（22 份）
- `herdr.dev/docs/{concepts,agents}/`、`/mobile/`、`/core/`、`blog/herdr-raised-a-seed`（$6M seed，Bessemer 领投）
- releases API：98 release / 2,471,368 次下载

**PraisonAI**

- `api.github.com/repos/MervinPraison/PraisonAI`（9,713★ / 1,590 fork / MIT / created 2024-03-19）
- `README.md`（74,290 B，24 家 provider 表）
- `praison.ai/docs/features/threat-model/`（`Not a security boundary`）、`/docs/features/cli-worktree-isolation/`
- `src/praisonai-code/praisonai_code/cli_backends/claude.py`
- `products/openship/README.md` + `ship/__init__.py`（Never merge）
- `api.github.com/repos/.../security-advisories`（critical 22 / high 61 / medium 17）
- pypistats：`praisonaiagents` 37,131 / `praisonai` 12,893 / `praisonai-code` 5,244（近 30 天）
