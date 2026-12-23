# Polyclave 多 Agent 协作与工程经验库（Lessons Learned）

按角色快速查阅[主控、Manager、Worker 和 Reviewer 的短清单](lessons/README.md)。以下是历史复盘。当前任务以 [NEXT.md](../NEXT.md) 为准。

> 本文档专门沉淀 Polyclave 开发过程中“人工中枢 + 审查 Agent + 分支执行 Agent”协作的实战经验，以及可直接反哺 Polyclave 产品设计的洞察（对应未来 `polyclave.sqlite` `memory_items` 中的 `pitfall` / `decision` 种子数据）。
> - 硬性站立规则见 `AGENTS.md`
> - 逐轮交付流水与验收结论见 `HANDOFF.md`

### 记录模板
- **发生了什么：**
- **根因：**
- **流程改进：**
- **反哺 Polyclave 设计：**

---

## 2026-11-26 · 多 Agent 协作与 v5 架构启动

### 1. 「遇冲突即停 + 结构化 A/B 选项与推荐」是最省返工的协作协议
- **发生了什么：** Dot 在 `dot/v5-phase1a` 动工前及 Task 4 前，先后通过 `PLAN-ISSUES.md` 拦下 3 处冲突：`authorized → go` 之间崩溃与已运行后退出的区分、`rusqlite` 无独立 `fts5` feature、v4 旧测试（取消冻结/复用旧 worktree）与 v5 Attempt 隔离的冲突，并给出带推荐项的 A/B 选项。
- **根因：** 实施计划在跨大版本迁移时未预先列出“旧测试语义变更白名单”，且部分底层边界（如 `authorized → go` 窗口）只有在真正写代码/跑校验时才会暴露。
- **流程改进：** 后续编写跨版本实施计划时，显式附上「旧测试语义变更白名单」；执行 Agent 遇到计划未授权的冲突时继续坚持“停下 → 写证据 → 给 A/B 选项与推荐”。
- **反哺 Polyclave 设计：** 阶段 1B 可为 Worker 新增结构化 MCP 工具 `raise_plan_issue({ level: 'detail' | 'direction', evidence, options, recommendation })`，`detail` 级由主控 `hub` 自动裁决放行，`direction` 级才弹窗请用户拍板。

### 2. 设计稿、规范文字与无头渲染预览的三方漂移
- **发生了什么：** 核查 `polyclave-v5-desktop-ui.fig` 时发现：底层线性渐变漏设垂直方向矩阵导致全局底部极光出现水平切线；`Deepy` 像素蓝鲸本身无脚，但规范文字笼统写成了“4 细腿”；Node 无头 CanvasKit 渲染因未注册系统 CJK 字体而隐藏了中文节点。
- **根因：** 视觉稿、设计文档和无头截图工具各自独立演进，缺少一步交叉核对。
- **流程改进：** 每次修改设计稿或规范后执行“图层 ↔ 规范文字 ↔ 实施计划”三方交叉核对；涉及中文字体视觉验收时，直接用原生桌面工具（OpenPencil）目视终审，不以无头截图作为唯一依据。
- **反哺 Polyclave 设计：** 阶段 1B 的无头浏览器验收门禁必须实测中文字体渲染与全局视口连续性，不能仅靠 DOM 断言。

### 3. 多 Agent 并行推进时的「零冲突分支纪律」
- **发生了什么：** Dot 在 `dot/v5-phase1a` 上实施阶段 1A 底座期间，我们在本地 `main` 补充了阶段 3（`google/agentmesh`）、阶段 4（社区工作流蒸馏）设计及经验库，但刻意不触碰 1A 计划文件且暂缓推送 `main`。
- **根因：** 若在执行 Agent 拉出工作分支后频繁往 `main` 推送或改动其正在执行的计划文件，会制造无谓的 rebase/merge 冲突。
- **流程改进：** 分支执行期间，`main` 只做不重叠的远期文档演进并暂留本地；待分支审查合并后再统一合流推送。
- **反哺 Polyclave 设计：** 主控 `hub` 同时调度多个 Worker 时，对同一仓库的共享契约/文档变更应串行化或在独立整合窗口合流。

### 4. 「云端确定性闭环 + 本机实机门禁」的分层验证
- **发生了什么：** Dot 在云端 Linux 环境跑通了确定性离线测试与 macOS/Windows 交叉编译及 Clippy，同时明确标注真实双平台运行与 `POLYCLAVE_REAL_CODEX/CLAUDE` 探针需留待本机合并审查时实跑。
- **根因：** 云端分支执行环境缺乏用户本机真实 CLI 登录态与双平台真机环境，硬凑反而容易引入虚假 mock 或泄露凭据。
- **流程改进：** 明确分层验收边界：分支执行 Agent 负责确定性离线闭环与 CI 编译/静态检查；合并审查者负责本机双平台实跑、真实 CLI 探针与 UI 实测。
- **反哺 Polyclave 设计：** 与 Polyclave “Worker 在 `network_access=false` 沙箱跑确定性闭环，宿主在可信本机执行 R1 核证与最终门禁”的架构完全一致。

---

## 2026-11-27 · `main@3dec8e4` 全项目审查

### 5. 测试全绿，但测试夹具自己伪造了生产环境里不存在的前提
- **发生了什么：** PR 门禁（`pr_gate.rs`）推送的是 `refs/polyclave/runs/<runId>/final`。生产代码里没有任何地方创建这个 ref，R1 验收写的是 `refs/heads/polyclave/<runId>`。只有测试 `hub_api/tests.rs` 手工推了 `final`，所以离线测试、macOS 和 Windows CI 全部通过，真实运行时第一次推送就会失败。
- **根因：** 端到端测试的前置状态由测试自己手工搭出来，没有走生产代码的产出路径。两个模块之间的约定（ref 名）因此只在测试里成立。
- **流程改进：** 凡是跨模块交接的前置状态（ref、表记录、文件），测试都要调用生产函数来产生，不能手写。审查时专门搜一遍：测试里出现的字面量 ref、路径或键名，生产代码里有没有对应的写入方。
- **反哺 Polyclave 设计：** 门禁推送的应该是已核验的确切 SHA（`<sha>:refs/heads/<branch>`），推送后再核对远端分支顶端，而不是推送一个"应该指向它"的 ref 名。

### 6. 兜底分支悄悄绕过了核心不变量
- **发生了什么：** 返工执行器返回 `run.result_sha.or(run.observed_sha)`。R1 没有接受结果时，它退回到"观察到的 SHA"，于是未经核验的提交可能被送去评审，甚至被批准。同一批代码里，Reviewer 用的是 `git show <head>`，只看到最后一个提交；diff 超过 24 KB 被截断时，模型也不知道。
- **根因：** 为了"总能拿到一个 SHA"或"别让提示词太长"而写的兜底，没有对照 R1 去检查。测试只覆盖正常路径，从没构造过只有 `observed_sha` 或多提交的情况。
- **流程改进：** 审查涉及 SHA、回执、批准的代码时，逐个检查 `.or(...)`、`unwrap_or`、截断和默认值：兜底的结果是否仍满足 R1？不满足的话，就应该报错并转人工。每条不变量至少配一个反例测试。
- **反哺 Polyclave 设计：** 被审阅的、被推送的、传给 `enableAutoMerge(expectedHeadOid)` 的，必须是同一个经过 R1 核验的 SHA。评审输入不完整时（截断、只含部分提交），不允许给出 `approve`。

### 7. 交付记录和代码状态对不上
- **发生了什么：** 提交 `01c8645` 以"v5 验收后移除"为由删掉了 `legacy-node/`，但 `HANDOFF.md` 最后一条仍写着真实 CLI 和安装版 WebView 验收待完成，并要求保留 `legacy-node/`。同一时期，`README.md` 仍是 v4 的 Node 启动说明，`PRODUCT.md` 仍写"冻结"，`NEXT.md` 还指向已不存在的 Node 文件。外部审核者看到的是三套相互冲突的项目状态。
- **根因：** 删除、合并这类动作没有要求同时写下验收证据；入口文档不属于任何一个分支的工作清单，没人负责更新。
- **流程改进：** 删除旧实现或宣称"已验收"的提交，必须在 `HANDOFF.md` 里给出对应的验收条目：谁、哪次提交、在哪个平台跑了什么。每次合并之后，由合并审查者检查 `README.md`、`PRODUCT.md`、`NEXT.md` 是否还和代码一致。
- **反哺 Polyclave 设计：** 这正是 Polyclave 想替用户回答的问题："实际交付了什么，依据是什么"。项目自己的验收记录应该像 Run 回执一样，可以对应到具体的提交和证据。

### 8. 外部审核要先对齐它看的是哪个提交
- **发生了什么：** ChatGPT 的审核基于 `52bc69f`，之后又合进了 5 个提交。它说"默认 Reviewer 直接返回未启动"，这一点已经被 `6404845` 修了一半；"`dispatch_remote` 只能 ping 和搜索"也已经过时。逐条对照最新代码复核后，才发现真正的问题转移到了推送 ref 和返工 SHA 上。
- **根因：** 审核结论都绑定在某个快照上，代码一直在往前走。
- **流程改进：** 收到外部审核时，先记下它基于哪个提交，再到当前 `HEAD` 上逐条复核，标成"已修 / 仍成立 / 已过时"，然后才转给执行者。
- **反哺 Polyclave 设计：** Reviewer 的结论要绑定它审的 SHA。分支前进以后，旧批准不能沿用（R1 和 PR 门禁的 `expectedHeadOid` 就是这个用途）。

### 9. 外部 CLI 适配器必须以真实 `--help` / 实跑协议为准，不能用自造假脚本反向验证
- **发生了什么：** `dsh` 适配器传入了真实 `dsh headless` 并不存在的 `--model` 参数，且遗漏了 `mcp_url` 配置文件注入；由于单元测试用的是自己写的假脚本，所有测试全部通过，但真实运行必挂。
- **根因：** 适配器参数与事件解析器按文档推测编写，未针对本机真实二进制做参数白名单核对，也未在测试中检查 CLI 是否实际收到了 `mcp_url`。
- **流程改进：** 新增或修改任何 CLI 适配器时，必须先运行真实二进制的 `--help` 核对每一个 flag，并在适配器测试中强制断言 `mcp_url` 与一次性令牌均已通过该 CLI 支持的机制注入。
- **反哺 Polyclave 设计：** 守护进程启动或首次启用某厂商 Worker 前，可做一次只读 `--help` / 能力探测（probe），不兼容时提前 fail-closed 报错而非等到派活时静默失败。

### 10. 外部不可信事件严禁复用“本人显式指令”的入队通道
- **发生了什么：** `ScmObserver` 直接调用 `hub_enqueue` 把外部 GitHub 评论写成了 `source='user'`，绕过了 `Triage::inferred` 与机器人过滤；配对接口 `exchange_pairing` 也接受了请求体自报的 `peer_identity`。
- **根因：** 复用已有的便捷函数（`hub_enqueue`）或加便捷兜底（`header.or(body)`），没有按信任边界区分“本人显式输入”与“外部不可信数据”。
- **流程改进：** 审查所有跨信任边界的入口（Webhook/Observer、远端 HTTP、MCP 工具、Mesh 派发）时，强制核查数据落库时的 `source` / `actor` 字段是否来自可信宿主判定，禁止外部数据写入 `source='user'`。
- **反哺 Polyclave 设计：** 在存储层类型与 SQLite `CHECK` 约束上把 `hub_enqueue_user`（仅本地/已鉴权本人客户端可调）与 `hub_enqueue_external_event`（强制 `source='host'` 且必经 `Admission Policy`）物理拆开，从编译期堵死误用。

---

## 2026-11-27 · Batch 1 多 Agent 审查协作复盘

### 11. 警惕上游 Agent“自检通过”带来的信任锚定效应，审查 Agent 严禁因对方自查而降低深度
- **发生了什么：** 执行 Agent（Codex）在提交 `fix/hardening-batch1-runtime` 时主动附带了自检修复提交、工整的交接报告和 185 个全绿测试。下游审查 Agent（Gemini）看到“对方已自检 + 测试全绿”后，没有做全链路深读，只跑了基础检查并抽看了局部代码就给出了通过结论；结果由另一轮独立深度复核在同一提交中查出两处实锤阻断，且两处都恰恰出在那个“自检提交”的新增代码里。
- **根因：** 多 Agent 串行协作中的**确认偏误与责任稀释**——当上游 Agent 表现出高完成度、主动自检并给出清晰总结时，下游审查 Agent 会下意识切换为“核对对方有没有做到它宣称的点”的浅层验证模式，把对方的自检报告当成可信背书，从而跳过了跨文件端到端链路追踪与对抗性深读。
- **流程改进：** 审查 Agent 接手任何分支时，必须把上游 Agent 的自检结论、通过声明和测试数字视为**不可信输入**，不得因此缩减代码阅读范围或跳过关键路径；越是“自检补丁”或“返工补丁”，越容易在仓促收口时引入新盲区，必须按全量独立盲审标准逐行审查。
- **反哺 Polyclave 设计：** Polyclave 的异构 Reviewer 与多 Agent 编排机制不应把 Worker 的“我已自查 / 测试全绿”话术作为降低评审深度的依据；传给 Reviewer 的上下文应与 Worker 的自我背书隔离，只提供客观产物（精确 SHA 的完整 diff、宿主核证事实），并对返工提交执行与初稿同等严格的独立评审。

### 12. 遇阻上报必须带“设计盲区归因 + 多选项取舍 + 项目目标对齐”，不能只甩报错或单一修法
- **发生了什么：** 多轮协作中，只有当执行或审查 Agent 把冲突写成“问题与证据 → 为什么会出现（是否暴露设计前提盲区）→ 2–3 个选项的含义/优缺点/取舍 → 结合项目当前目标的推荐方案与理由”（如 Mesh 预算 A+C、按 SHA 记录测试结果、外部消息隔离），人类决策者才能一轮拍板、不走弯路；只扔报错或只给单一修法往往导致来回追问甚至局部打补丁掩盖架构缺口。
- **根因：** 执行 Agent 天然聚焦手头局部任务，容易忽略跨模块约束与产品主线目标；缺少结构化四段式上报协议时，信息翻译成本全压在人类中枢身上。
- **流程改进：** 固化 `AGENTS.md` 中的四段式 `PLAN-ISSUES.md` 上报规范，并区分 `detail`（中枢裁决）与 `direction`（必须四段式呈递用户拍板）；每次上报必须显式追问“是不是原设计前提有未考虑到的地方”。
- **反哺 Polyclave 设计：** 将该四段式结构直接固化为 Hub 的 `raise_plan_issue` 协议与 `direction` 决策卡片模板，让用户永远看到“是什么、为什么、有哪些取舍、为什么推荐这一项”。

### 13. “干活自检”与“异构盲审”必须职责分层、信息隔离，返工超限要熔断回设计层
- **发生了什么：** 实践证明，“中枢定方向与权衡 → 执行 Agent 干活并自检 → 异构模型独立盲审 → 用户看客观证据拍板”是最稳的四段式协作流；但若不限制返工轮次，局部修补会在错误的设计前提上越叠越厚。
- **根因：** 自检与盲审承担不同职责——自检清理低级回归、盲审打破单一模型思维盲区；两者既不能互相替代，也不能在设计假设本身有误时无限循环打补丁。
- **流程改进：** 明确“执行自检（须诚实标注离线假件与真实环境边界）→ 异构盲审（隔离自检背书）”两段交接；并在 `REVIEWER.md` 增加 **2 轮返工熔断规则**——同一问题返工 2 轮仍未过审，立即停工回到设计层重审前提并向用户呈报选项。
- **反哺 Polyclave 设计：** 在 `pr_gate` 与 `TurnRunner` 中落实返工轮次熔断（达到上限自动停手并升级回 Hub 做设计前提复盘，而不是继续调度 Worker 盲目返工），同时在审批卡上始终严格分离“Worker 自报”与“宿主/CI 客观核证”。

---

## 2026-11-28 · `main@0b593c7` 真机验收前四模型独立盲审复盘

### 14. 任何单次审查都是抽样而非全覆盖：可判定不变量 + 异构独立盲审 + 源码裁决 + 真机兜底
- **发生了什么：** 在 `main@0b593c7` 本地 209+ 项测试、浏览器测试与 macOS/Windows 双平台 CI 全绿、准备进入单故事真机验收前，我们按统一范围提示词（聚焦真机 5 条接缝 + 暂停模块高危安全阀）对 4 个不同模型（Claude Opus 5.5、DeepSeek Harness、Gemini 4、GPT-6）开启全新独立会话发起只读盲审，再由主控 Agent 逐条回到同一 commit 源码按图索骥复核。结果显示：**4 份报告中的所有正向 P0（去重后 10 项）与 2 项安全阀漏洞经源码核实均真实存在**（个别条目存在定级分歧，例如 `tauri.conf.json` 当前 `bundle.active=false` 下 Finder `PATH` 属打包前必修而非本次终端验收硬阻断；Codex 同 UID 可读 `state_dir` 属已知沙箱边界），同时呈现出极强的交集印证与差集互补（10 项 P0 中整整一半仅由单一模型独有发现）：
  - **多模型交叉印证的共性阻断：** GitHub `CLEAN` 状态 PR 调 `enablePullRequestAutoMerge` 失败后 Gate 永久卡死在 `approved`（Claude / Gemini / GPT-6）；武装状态下重跑 Gate 建兄弟行可向同一 PR 推入未批准 SHA（Claude / GPT-6）；返工 Attempt B 的 `commit_and_stage` 无视 `attempts.from_sha` 回退到 `base_sha`，局部 `paths` 提交会静默抹除 Attempt A 改动（Gemini / GPT-6）；Claude Seatbelt 沙箱认证死路与凭据读/外传边界（Claude / Gemini / GPT-6）；前端无首次建 PR Gate 入口与默认 Reviewer 死路（DeepSeek / Gemini / Claude / GPT-6）。
  - **各模型独有的关键发现（其余 3 个模型均未捕获）：**
    - **Claude Opus 5.5：** 用本机 `/usr/bin/sandbox-exec` 探针实证缺少 `/private/var/run/mDNSResponder` 导致沙箱内 DNS 解析必挂；发现 `Ctrl-C`/`SIGTERM` 优雅关停后 Worker 活过已关闭的 MCP 并与新 daemon 交叉踩库；发现 `run_pr_gate` 同步阻塞在 MCP `tools/call` 必然被超时掐断。
    - **DeepSeek Harness：** 发现从 Finder/Spotlight 启动 Tauri 桌面壳时伴生 `polyclaved` 继承最小 `PATH` 导致找不到 Homebrew/nvm 下的 `codex`/`claude`；发现启动期失败被静默写进前端未读的 `Inbox` warning 并误报为 `retryable`。
    - **Gemini 4：** 发现 Codex CLI Hub 漏配 `default_tools_approval_mode="approve"` 且 Claude CLI Hub `CENTRAL_TOOLS` 漏配 `run_pr_gate`；发现手机端审批卡缺少同 SHA 测试与未决项，且 `awaiting_human_approval` 在 `Needs you` 与唤醒通知中隐身；触发安全阀查出技能同步沿 symlink 写穿用户全局目录与社区草稿脱敏分词绕过。
    - **GPT-6 (Codex)：** 发现桌面端撤销已配对手机后，存量 SSE 长连接仍可持续收到新增 Hub 消息与实时输出；发现 `diffPanel` 静默截断 400 行以外尾部；发现同 SHA 重跑 check-runs 产生新 ID 时旧失败行残留 SQLite 导致 UI 永远标红。
  - **对“覆盖率假阴性”的反向教训：** 4 个模型复盘时坦承，即便逐行读过同一段代码（如 `stage.rs`、`evolution.rs`、`claude.rs`），仍会因切入问题不同而漏掉其他模型的 P0；并且报告中未深查区域写“无”属于高风险覆盖率主张（例如安全阀项被写成“无”但实际存在漏洞）。
- **根因：** 一方面，单模型自写代码、自写 mock 测试与自检会形成假设同源的局部自洽闭环；另一方面，**注意力的分配由带入代码的问题决定，与是不是作者无关**——任何单次审查（人或模型）都只是一次抽样而非全覆盖，且静态审查天然存在“外部真实环境黑盒”的天花板。
- **流程改进：**
  1. 在重大里程碑（真机验收、发版、核心安全边界变更）前，固化四步门禁：**先写清可判定的不变量 → 独立新会话 + 强证据约束并行盲审（按高风险接缝/异构模型组合，禁止对未查区域写“无”）→ 回到同一 commit 源码逐条裁决并校准定级 → 真机验收兜底环境黑盒**；日常小改动保持“1 Worker + 1 异构 Reviewer”控制成本。
  2. 遇到多条同类缺陷时先立架构不变量再写补丁（本次沉淀 4 条核心不变量：**I1** 同 Run 至多一个活 Gate 且武装后 SHA 不可变；**I2** 返工提交必从持久化 `from_sha` 建索引；**I3** PR Gate 长流程必为宿主后台作业；**I4** 撤销设备必立即切断全部存量 SSE 连接）。
- **反哺 Polyclave 设计（对外推广核心案例）：** 这次实战直接印证了 Polyclave 的核心方法论——不是“简单堆多模型”，而是**“可判定不变量 + 异构独立盲审（扩 recall）+ 宿主客观核证与源码裁决（守 precision）+ 真机/人类最终把关”**。对外推广时可直接用 `main@0b593c7` 的三个真实标本讲清价值：①“测试全绿但真机必挂”（Seatbelt DNS / 返工 `from_sha`）；②“同一行代码、不同模型问出不同 P0”（`allow file-read*` 能否运行 vs 能否外传凭据）；③“已有测试只保新请求，盲审抓出存量连接”（撤销设备后 SSE 仍推消息）。

### 15. 异构审查的“三级成本阶梯”与按角色预设“模型 + 推理等级”
- **发生了什么：** 在 `main@0b593c7` 真机验收前，我们跑了一次“满配多轮交叉盲审”：四家分别选用代表性主力模型与高/极高推理预算（Codex 6.2 sol max、Claude Opus 5.5 超高思考强度、DeepSeek v4.1 flash max、Gemini Neon 极高推理）独立盲审，主控汇总验真后又把汇总发回各模型做第二轮交叉纠偏。效果极好（不仅挖出 10 项 P0 与 2 项安全阀，还在第二轮纠偏出汇总本身的定级分歧与 4 条架构不变量），但 Token 与墙钟耗时都很可观；同时每次切换角色或发起盲审都需要人工在会话里重复指定模型与思考强度。
- **根因：** 不同研发节点的风险密度差异极大——如果只有“单模型自检”和“四模型多轮互评”两个极端，要么质量漏网、要么成本失控；而缺少角色级默认配置时，每次派工或盲审都要靠人手动挑模型与推理档位，增加心智负担且容易选错。
- **流程改进：** 将异构审查固化为**三级成本阶梯**，按风险密度按需选用：
  1. **日常级（1 Worker + 1 异构 Reviewer）**：常规单次迭代与小步提交，控制成本的同时打破单一模型同源盲区。
  2. **省 Token 盲审级（多模型单轮独立盲审 → 单一主控汇总验真）**：重要功能合入或常规阶段验收前使用——各厂商主力模型只跑一轮独立盲审，完成后仅由一个主控模型按图索骥回源码核实与定级裁决，不再把汇总发回各模型做第二轮互评讨论，大幅节省 Token。
  3. **里程碑满配级（多模型独立盲审 → 主控汇总 → 各模型二次交叉互评与纠偏）**：仅在重大里程碑、真机端到端验收前、或核心安全/架构方向拍板时启用，换取最高维度的覆盖率与定级校准。
- **反哺 Polyclave 设计：** 在 Polyclave 的 Settings / Agent 配置中，支持为不同 Agent 与角色（Hub、Worker、Reviewer、Council/盲审席位）**预先绑定具体的模型 ID 与推理等级（reasoning effort / thinking budget）**，并提供上述三档审查模式预设；派发任务或触发盲审时自动沿用预设，无需在每次会话或任务下发时重复手动指定。


---

## 2026-11-28 · 补丁复核与 Stage 2 真机端到端验收复盘

### 16. 补丁与 OS 边界改动不能只做字符串断言，必须在单测中调用真实系统原语
- **发生了什么：** `b7d5c9e` 为 Claude Seatbelt 新增代理端口规则 `parse_proxy_sbpl_rule` 时，对非回环 IP 拼出了 `(remote tcp "{ip}:{port}")`，字符串断言与双平台 CI 全部通过，但实测 macOS `/usr/bin/sandbox-exec` 直接报 `host must be * or localhost in network address`（exit 65）；`05d2688` 在 `Hub::close()` 加上 `runner.cancel()` 后未等待 `TurnRunner` 后台 `std::thread` 退出结算（`3bf2c75` 用真实 `/usr/bin/sandbox-exec -p` 测试与 `TurnRunner::wait_idle` 屏障回归测试一并补齐）；Windows NTFS junction 下 `read_link` 返回 `\\?\` 前缀也导致旧技能链接清理失效。
- **根因：** 涉及系统沙箱语法、进程/线程信号收尾、OS 路径格式的修复，只测“自己拼出的字符串或内存标志位”无法验证真实 OS 的解析与时序行为。
- **流程改进：** 凡是生成 OS 策略/沙箱规则/CLI 参数的改动，单测必须直接喂给真实系统原语（如 macOS `/usr/bin/sandbox-exec -p <profile> /usr/bin/true`）验证；凡是优雅关停改动，必须验证后台工作线程已真正结算并释放锁/端口。
- **反哺 Polyclave 设计：** 将此类“真实原语校验”纳入宿主 Setup Problems 预检与适配器探针，不把静态字符串校验当成运行时兼容证明。

### 17. 真机单故事验收是不可替代的最后一公里：安全边界、真实交互与静态缓存的盲区
- **发生了什么：** 即使经过四模型独立盲审、3 批 P0 修复与 224 项双平台 CI 全绿，Stage 2 真机端到端验收（`V1`–`V5`）仍连续抓出 3 个真实阻断与 1 个缓存缺陷：
  1. Seatbelt 禁读 Keychain 保护了宿主，却挡住了 Claude CLI 读取自身登录态，且 CLI 报错写在 stdout JSON 而非 stderr（`245f133` 修复，改为宿主绑定 `Polyclave.Claude/oauth_token` 注入并解析 stdout 错误）；
  2. 已停止/暂停的 PR Gate 重跑时未带 Reviewer 参数，直接被后端 409 拒绝（`376a14a` 修复，重跑改为弹出预填好的 Reviewer 对话框）；
  3. 存在历史失败 Run 时，手机端点击 `Needs you` 会跳进旧失败 Run 而非 `awaiting_human_approval` 审批卡（`8c6e997` 修复，优先打开等待精确 SHA 审批的 Gate）；
  4. `ui/dist` 静态资源缺少 `Cache-Control: no-cache`，升级 daemon 后浏览器/手机可能继续命中旧 JS 缓存（`9a43c59` 修复）。
- **根因：** 离线 mock 无法模拟真实 CLI 的外部登录态存储位置、真机多历史状态并存时的交互优先级、以及真实浏览器静态缓存行为。
- **流程改进：** 任何核心里程碑必须以“一条真实端到端单故事真机验收”作为最终合流门禁，在真机上串通 CLI、GitHub、重启恢复与手机审批闭环。
- **反哺 Polyclave 设计：** 强化“先跑通真实单故事闭环、再放开外围特性”的节奏，把真机发现的交互与缓存问题固化成 Playwright 回归测试（`pr-gate-rerun.mjs`、`needs-you-approval-first.mjs`）。

### 18. 把开放式自检改造成“五问对抗自检模板”，避免模型确认偏误
- **发生了什么：** 日常收尾若只问“新的修改有没有错误，有没有引入新的问题，代码的实现有没有错误，是否符合设计？”，同会话模型极易顺着刚写代码的思路扫一遍并给出“没有问题、符合设计”的确认偏误回答（上述 Seatbelt IP 语法、`Hub::close()` 漏等线程、SSE 存量流未断、`Needs you` 被旧 Run 埋没都能通过这类开放式自检）。
- **根因：** 大模型的注意力分配由提示词带入的问题决定。开放式是非题鼓励模型“证明自己写对了”，而不是“主动寻找反例与遗漏接缝”。
- **流程改进：** 将同会话自检固化为以下**五问对抗自检模板**（禁止笼统回答“没有问题”）：
  1. **找反例**：给出至少 1–2 个最可能把这段新代码打挂的边界场景（并发、重试、中断/重启、历史脏数据、跨平台差异），逐个追源码确认有没有防住。
  2. **查兜底与静默失败**：检查新增代码里所有默认值、fallback、错误忽略、截断或状态回退，有没有可能悄悄绕过核心不变量或吞掉真实报错？
  3. **查存量状态与收尾**：新逻辑只拦住了“新请求”，还是连“正在跑的任务 / 已打开的连接 / 浏览器缓存 / 进程退出清理”一起管住了？
  4. **查真实环境假设**：哪些地方只靠 mock 或字符串断言通过，但依赖真实 OS / CLI / 外部 API 的语法或行为（如沙箱规则、系统路径、鉴权方式）？
  5. **如实分层汇报**：拆成「已用命令/测试实证」与「未覆盖、需真机验证」两栏；没逐行读到的文件直接写“未检查”，不要写“无问题”。
  - 同时坚持：**高风险或跨模块改动自检完，仍必须新开干净会话并尽量换异构模型做独立盲审**。
- **反哺 Polyclave 设计：** 可直接用于 Polyclave Worker 交付前自查提示词与 Reviewer 评审清单，要求汇报严格区分“已实证”与“未覆盖”。


### 19. 用 Polyclave 自己开发 Stage 3A 的首次狗粮实战（Dogfooding）复盘
- **发生了什么：** 我们用 Polyclave 自己调度本机 `codex` Worker（Task 1–2 使用 `gpt-6.2-sol`，Task 3–5 使用 `gpt-6.1-terra`）完整开发了 Stage 3A（5 个原子 Task、共 6 次真实 Run）。结果：5 个成功 Task 全部在 Attempt 1 一次性通过 R1 核证，主工作区零污染，`allowed_paths` 严格拦截越界写入，每次回执都诚实标注了沙箱未覆盖项（`receipt_not_done`）；Task 3 首跑 `r11990a09` 发现“高风险 2 Reviewer 下限”与“Daily 1 Reviewer”冲突时也严格停工。同时，真用自己干活立刻暴露了 6 个单测测不出的真实痛点：
  1. Worker 遇冲突正常退出（exit 0 且不交回执）时，宿主会盲目补跑 2 轮 `correction` 并只报 `no accepted result after 2 corrections`，具体冲突原因被埋在 rollout 日志里；
  2. 同一 Ticket 下重派成功后，旧的 `failed` Run 依然长期留在 `Needs you` 列表里，既没有自动归档也没有手动 `Archive` 按钮；
  3. 未签名的 `target/debug/polyclaved`（`Signature=adhoc`、无 `Info.plist`）导致 macOS TCC 无法持久记住文件夹访问授权，每次派任务都弹窗；
  4. `commit_and_stage` 默认作者硬编码无效占位邮箱，与 `scripts/privacy-scan.sh` 的 noreply 校验冲突，合流前必须全分支 `--reset-author`；
  5. `isolated-homes/<vendor>/` 保住了隔离，但也让各厂商原生客户端看不到 Polyclave 跑过的会话记录；
  6. Worker 沙箱内无法运行嵌套 `sandbox-exec`、loopback 绑定或 Playwright Chrome（例如 `role-presets-review-modes.mjs` 在 375px 下漏切 `Workspace` 面板），仍需宿主外层兜底。
- **根因：** 离线单测聚焦“正确路径与已知异常”，只有把 Polyclave 真正当成日常生产工具连续跑完一个多步骤 Feature，才会触碰到跨轮次 UX 降噪、OS 签名授权、Git 提交身份与沙箱能力边界这些真实接缝。
- **流程改进：**
  1. 采用**中档 Worker + 高档 Reviewer** 的错档配置（Worker 用 `Terra` / `Sonnet` / `Hydrogen` + `medium`；Reviewer 至少高一档模型或高一级思考额度，如 Opus 5.5 `medium`）；
  2. 按原子 Task 拆分 Run，沙箱内做 `fmt`/`clippy`/`tsc`/`build` 与纯内存单测，宿主外层做全量 workspace 测试与 Playwright 浏览器门禁；
  3. 对话与工具链中尽量通过带稳定签名的 `Polyclave.app`（或本地开发自签证书）运行 `polyclaved`，避免重复触发 macOS TCC 弹窗。
- **反哺 Polyclave 设计：**
  1. **补齐 `raise_plan_issue` 与无回执退出摘要透出**：让 Worker 遇冲突直接结构化上报并停止无意义 `correction`，UI 直接看到冲突内容；
  2. **失败 Run 自动/手动归档（不物理删库）**：同 Ticket 有新 Run 完成后自动归档旧 `failed` Run，并在 `failed` 卡片提供手动 `Archive`；
  3. **`commit_and_stage` 继承仓库作者配置**：用仓库的 `git config user.name/email` 落提交，仅用 `Run-Id` trailer 标识 Worker 产出；
  4. **全厂商原生会话受控镜像导出（方案 A）**：轮次结束后由可信宿主脱敏并把 `cwd` 映射回原仓库，只读镜像到各家原生会话目录；
  5. **宿主外层 `host_run` 验证**：由可信宿主承担无法在沙箱内运行的集成测试与浏览器门禁。


---

## 2026-12-01 · PR Gate 模式、agy 适配器与 batch 3–5 复盘

### 20. 工作清单必须对着代码写，凡点名错误类型、状态或字段都要附上读过的位置
- **发生了什么：** batch 5 的工作清单由主控撰写，其中两处与代码不符：一处要求新增“先停止 Hub 轮次”的 Ticket 拒绝，但该错误类型并不存在，补上后反而打挂了现有测试 `cancel_http_drains_paused_broker_push_before_acknowledging`；另一处写了“没有 Ticket 的 Run”，实际每个 Run 都有 Ticket，直接请求会得到 mandate 为 `{}` 的合成 Ticket。
- **根因：** 清单条目凭对代码的印象撰写，没有在写的当下回到源码核对。执行者照单实现，错误前提便直接落成了代码。
- **流程改进：** 清单中凡是点名错误类型、状态、字段或“某种情况不存在”的条目，撰写时附上实际读过的 `file:line`；无法定位的条目改写成“先确认是否存在，再决定”。
- **反哺 Polyclave 设计：** Hub 派活时，可让宿主对 instructions 中引用的路径与符号做一次存在性检查，查不到的引用作为警告随派活回显给主控。

### 21. 新接入 vendor 时，能力判断散落各处，只能靠实机一层层撞出来
- **发生了什么：** agy Worker 接入连续经历 4 次实机探针，每次只暴露下一层问题：① 事件格式（`step_update`）未被解析；② print 模式加载了用户全局 MCP；③ `mcp.rs` 中 SQL 写死的 `can_stage` vendor 列表漏掉 agy；④ `uses_host_staging` 在 `runner.rs` 中写死了 codex/claude。离线测试每一轮都是全绿。
- **根因：** “某 vendor 支持什么”分散写在 Rust `match`、SQL 字面量和布尔函数里，新增 vendor 时没有一处能列出全部需要改的位置。
- **流程改进：** 接入新 vendor 前，先 grep 全部 vendor 名称字面量列出清单；对每项能力写一条遍历所有 vendor 的测试，断言预期的支持矩阵。
- **反哺 Polyclave 设计：** 把 vendor 能力（宿主暂存、MCP 注入方式、一次性评审 CLI、外部隔离需求）收敛成一张能力表，SQL 与 Rust 都从这张表派生。

### 22. 关于“隔离”的声明，要用真实 agent 加金丝雀来实测
- **发生了什么：** agy print 模式会忽略隔离 home 里的 MCP 配置，静默加载用户全局 `mcp_config.json` 中的 MCP 服务器，而假 agy 脚本测试照样全绿。最终的确认办法是：起一个只返回固定口令的假 MCP 服务器，让真实 `agy acp` “列出你能看到的全部 MCP 服务器，并调用 host_ping 报告输出”，再核对假服务器收到的 bearer 头。
- **根因：** 隔离是对真实二进制行为的断言，假脚本只能证明我们自己传了什么参数，证明不了对方实际加载了什么。
- **流程改进：** 凡是声称“只暴露某些工具 / 不加载全局配置 / token 不落盘”，都要做一次金丝雀实测：放一个可识别的探针，请真实 agent 报告它看到的东西，再从探针一侧核对。这条是对第 9、16 条的补充。
- **反哺 Polyclave 设计：** 适配器探针（probe）可以把这种金丝雀检查做成首次启用某 vendor 时的自检。

### 23. 给 LLM 的工具只把宿主推不出的参数设为必填；每个拒绝都要说明原因
- **发生了什么：** `run_pr_gate` 工具把 `branch` 和 `pr_title` 设为必填，实机里 Hub 因此反问用户“Worker 推的是哪个分支”，而宿主本来就能补出 `polyclave/<runId>` 和标题。另一方面，“Could not create ticket in the current state”“Not permitted in the current state”这类笼统拒绝，在实机检查中两次各多花了一轮排查（Ticket 超过 20 个 Run、切换 profile 时模型不在列表中）。
- **根因：** 工具 schema 按“调用方应该给全”设计，没有区分哪些参数宿主可以推导；错误映射把多种原因压成了同一个通用码。
- **流程改进：** 设计 MCP 工具时，必填项只保留宿主无法推导的值，并在描述中写明省略时宿主补什么；任何拒绝都要用一句话说明原因和下一步该做什么，且不得带出 token、原始上游响应体或仓库外路径。
- **反哺 Polyclave 设计：** 已作为 batch 5 的硬规则落地；batch 6 继续补齐切换 profile 和 Ticket 工具的拒绝原因。

### 24. 真实环境有方案和账号上的差异，实机检查要覆盖每种组合
- **发生了什么：** GitHub 免费方案的私有组织仓库读取分支保护时返回 403（提示升级 Pro）；仓库所有者不能批准自己开的 PR。决定 16（默认单账号不设保护，可按仓库开启“第二账号 / 指定合并人”）就是从用户在另一个项目中“为什么能自己合并”的实际体验倒推出来的。
- **根因：** 早期设计默认了“双账号 + 分支保护”这一种 GitHub 形态，测试与 mock 也只覆盖了这一种。
- **流程改进：** 涉及外部平台的功能，实机检查至少覆盖一个免费方案仓库和一个付费方案仓库，以及单账号和双账号两种情况；403 这类“方案不支持”的响应应当作“未知”处理并说明，不能当作通过或失败。
- **反哺 Polyclave 设计：** 预检只在 GitHub 确实要求批准评审、而仓库仍是单账号模式时拒绝，其余未知情况放行并提示。

### 25. 跨越异步边界时，要等那个具体的事件，不能拿中间状态下结论
- **发生了什么：** 指定合并人的实机检查中，用户刚在 GitHub 合并，主控立即查询，门禁仍是 `awaiting_merger`，差点被当成 bug 上报，实际是 SCM 观察器每 30 秒才轮询一次。同一时期，CI 上的 `scm_events_route_to_the_owning_hub_and_wake_it` 偶发失败：测试统计另一个 Hub 的消息数时，把那个 Hub 对自身事件的回复也算了进去。
- **根因：** 无论人还是测试，都在异步链路完成之前读取了中间状态，并把“还没发生”误读成“不会发生”或“多发生了”。
- **流程改进：** 实机检查之前，先确认相关轮询间隔或事件触发点，并等到具体事件出现（例如变更日志中的 `merged`）再下结论；测试中按 `source` 等字段精确过滤，等待特定的记录行，而不是“任意一个事件”。
- **反哺 Polyclave 设计：** UI 上处于观察中的状态可以显示“下次检查时间”，避免用户误以为卡住。

### 26. 多 vendor 是真正的冗余；流程成本应与风险相称
- **发生了什么：** Codex 两次撞上工作区花费上限。能够切换到 agy（Hydrogen 写代码、Sonnet 评审）继续推进，是因为当场先修好了 agy 适配器，否则整个批次只能停工。另外，用户指出纯文档提交（工作清单、HANDOFF）不需要等待双平台 CI：CI 跑的是 Rust 检查，文档唯一相关的隐私扫描已在本地执行。
- **根因：** 多 vendor 能力只有在实机上随时可用才算冗余；流程规则按“代码分支”设计，被一刀切地套用到了文档改动上。
- **流程改进：** 至少保持两个 Worker vendor 处于实机可用状态，并定期用小任务验证；纯文档提交在本地隐私扫描为 `clean` 后直接合并，代码、测试、UI 或 CI 配置的改动仍走分支加双平台 CI。
- **反哺 Polyclave 设计：** 派活时若某 vendor 返回额度或配额错误，Hub 应给出清楚的拒绝原因，并提示可用的替代 vendor，而不是静默重试。

### 27. 自己开发自己时绕开了核心路径，狗粮就没吃到最该吃的地方
- **发生了什么：** P0 batch 1–5 都用 Polyclave 派 Run，但主控是外部 Agent 直接调 HTTP 接口：评审另派 Run，评审意见由主控手工转成修复 Run，合并走 `dot/*` 分支 + GitHub CI + 手工快进。Polyclave 自己的 Hub 只在实机检查时用过，PR 门禁的“评审 → 返工 → 批准 → 合并”闭环从没用于 Polyclave 自身的改动。实机检查暴露的问题（Hub 反问分支名、笼统拒绝、工单永不关闭）恰好都在这两条被绕开的路径上。
- **根因：** 外部主控起步快、可控，于是成了默认路径；“能用”掩盖了“没用核心功能”。
- **流程改进：** 每一批至少有一个 Task 全程走 Polyclave 自己的 Hub 和 PR 门禁，由外部主控只观察并记录摩擦点。
- **反哺 Polyclave 设计：** 见 `PLAN-ISSUES.md`“Polyclave's own development bypasses the Hub and the PR Gate”。

### 28. 主控每一步重复的手工操作，都是产品缺的一个能力
- **发生了什么：** 每个 Run 都要主控手工完成同一串动作：
  1. 在主机上跑完整检查（`gate.sh`）；
  2. 从镜像取回提交；
  3. 重置提交作者；
  4. 轮询等待；
  5. 预先拆分大任务、给并行任务排序；
  6. 照抄工作清单填 `allowed_paths`；
  7. 把评审意见转成修复 Run。

  这些步骤最后被写成了 `scripts/lead/README.md`，说明它们稳定、可描述，本可以由宿主来做。
- **根因：** 主控把重复劳动当成“流程成本”默默吸收，没有把它当成需求记录下来。
- **流程改进：** 每批结束时列出本批的手工步骤；同一步骤连续两批出现，就作为待办写进 `PLAN-ISSUES.md`。
- **反哺 Polyclave 设计：** 已登记为待办的有：
  - 宿主替 Worker 跑检查（`host_run`）；
  - 提交作者取自仓库配置；
  - Run 完成的长轮询或推送；
  - 并行改同一文件时预警；
  - 从工作清单生成 Ticket；
  - Hub 的 `wait_runs` 与“评审 → 修复”串联工具。

### 29. Worker 在沙箱里能验证多少，决定了它能自主多远
- **发生了什么：** 沙箱里没有 `node_modules`、不能绑定回环地址、读不到身份，Codex 只能跑 `fmt` 和 `clippy`。它无法自己发现测试失败，只能报“未完成”；每次都要主控在主机上跑测试、再把失败转回给它。缺临时目录那次，它甚至在半途放弃。
- **根因：** 隔离边界按“不能写什么”设计，没有同时设计“它要怎么证明自己做对了”。
- **流程改进：** 设计沙箱时，同时列出 Worker 必须能跑的检查；跑不了的，由宿主在可信侧代跑，并把结果回传给 Worker，形成闭环。
- **反哺 Polyclave 设计：** 宿主在 Run 完成时，于精确 `result_sha` 的干净工作树里跑仓库配置的检查命令，记为 `host_run`；失败时作为纠正回传给 Worker，而不是交给主控。

### 30. 授权范围必须和工作清单同源，否则每次手抄都可能出错
- **发生了什么：** Ticket 的 `allowed_paths` 和测试改动授权，都是主控照着工作清单手抄的，三次出错：用错工单没有测试路径、漏了 `DESIGN.md`、实机检查时让 Worker 改范围外的 README。每次都是 Worker 被宿主正确拦下，再由主控重派。拦截本身证明边界有效，但浪费了一轮。
- **根因：** 同一份授权写在两个地方（工作清单的自然语言和 Ticket 的 JSON），没有一处是另一处的来源。
- **流程改进：** 工作清单头部用机器可读的格式写明 `allowed_paths` 和授权的测试改动，派活时由它生成 Ticket，不再手抄。
- **反哺 Polyclave 设计：** 派活时，宿主检查 instructions 里提到的路径是否在 Ticket 范围内，越界就当场警告，而不是等 Worker 提交时才拒绝。

## 2026-12-02 · batch 6A 复盘（agy、dsh 接入与 Worker 沙箱）

### 31. 隔离类改动必须用真实 agent 实跑，单元测试和审查都替代不了
- **发生了什么：** Task D 修复合入前，测试 443 通过、两轮 Sonnet 审查都给出 approve，双平台 CI 全绿。合入后实跑，agy 和 dsh Worker 一个都启动不了；修好后又先后撞上 4 个沙箱问题：state 上层目录无法 stat、agy 需要回环监听和钥匙串、agy 开不了伪终端、agy 自带的 `--sandbox` 无法嵌套。审查者自己在沙箱里跑不了 cargo，只能读代码下结论。
- **根因：** 测试只检查生成的配置文本和最简单的 `cat`、`touch`，没有让真实的 agent 运行时（Node 原生模块、language server、shell 工具）在配置里跑一遍。
- **流程改进：** 改动 Worker 隔离、启动参数或凭据接线时，合入前必须用分支构建的 daemon 派真实 Worker 跑一次完整任务（含一条 shell 命令和一次 `commit_and_stage`），并同时验证越界写入被拒。审查报告的 approve 只代表静态检查通过。
- **反哺 Polyclave 设计：** 宿主为每个 vendor 提供“隔离自检”：启动该 vendor 跑一个固定的金丝雀任务（调宿主工具、跑 shell、写 worktree、试写 worktree 外），把结果记入设置页，隔离配置变化后自动重跑。

### 32. 排查沙箱问题，先截获真实配置，再用 `sandbox-exec -f` 手动二分
- **发生了什么：** dsh 在沙箱里报“找不到原生模块”，表面看像文件缺失。截获 Polyclave 生成的真实配置后手动跑：`allow default` 仍失败，说明不是 `deny default` 的问题；逐条去掉 deny 规则，定位到 state 目录的读拒绝；再只放行上层目录的元信息，问题消失且列目录仍被拒。agy 的 language server、钥匙串、伪终端问题也是同样几分钟内定位。系统日志里看不到这些拒绝记录。
- **根因：** 错误信息来自运行时深处，与被拒的系统操作相距很远；让 Worker 反复猜测既慢又不可靠。
- **流程改进：** 沙箱问题一律先截获实际配置（从进程参数或测试输出），在宿主上用 `sandbox-exec -f` 复现，按“整体放开 → 逐条收回”二分到单条规则，再写最窄的放行规则，并用同一手段确认该拒绝的仍被拒绝。
- **反哺 Polyclave 设计：** 提供调试开关，把每个 Worker 实际使用的 Seatbelt 配置写入 Run 证据，便于复现。

### 33. 有 Run 在跑时不要重启 daemon
- **发生了什么：** 为部署 D7 重启 daemon 时，一个审查 Run 正在进行；恢复机制正确地把它标为 `needs_review`（“旧 Attempt 可能仍有写入者”），只能作废重派。
- **根因：** 主控把 daemon 当作可以随时替换的本地工具，没有先确认队列是否空闲。
- **流程改进：** 重启前先查 `runs` 中 `pending`/`running` 与 `turns` 中 `running` 均为 0；不为 0 就等待，或改用单独的端口和 state 目录跑分支构建。
- **反哺 Polyclave 设计：** 提供“排空后重启”：暂停派新 Run，等进行中的回合结束后再退出；`polyclaved` 收到重启请求时若有活跃回合，应给出明确提示。

### 34. Windows 构建两条硬规则：只在 macOS 用的符号放进 cfg，路径逐段拼接
- **发生了什么：** 本机门禁全绿，Windows CI 先后失败两次：一个只在 macOS 代码里使用的 import 在 Windows 上成了未使用（clippy `-D warnings` 拒绝）；`join("profiles/headless/cordis.patch.yml")` 在 Windows 上保留正斜杠，与测试算出的路径不一致。另有测试假设登录文件是符号链接，而 Windows 上它是私有副本。本机无法做 Windows 目标的交叉检查（`ring`、`libsqlite3-sys` 编译不过）。
- **根因：** 只在 macOS 开发和验证，平台差异只能等 CI 暴露。
- **流程改进：** 写只在 macOS 使用的代码时，连同 import 一起放进 `#[cfg(target_os = "macos")]`；路径一律逐段 `join`；涉及链接、权限、终端的断言默认只在 Unix 上检查。Worker 指令里写明这两条。
- **反哺 Polyclave 设计：** 宿主的 `host_run` 检查应能选择性跑 Windows 目标的轻量检查（例如对不依赖 C 库的 crate 做交叉 `clippy`）。

### 35. 隐私扫描的 `sk-` 规则会误伤 `task-` 开头的长文件名
- **发生了什么：** 审查报告引用了 `task-b1-r1-…` 形式的长文件名，被扫描当成 API key（`sk-` 后跟 20 个以上字符）拒绝推送；另一份报告写入了本机绝对路径和 `file://` 链接。都只能在推送前改写本地提交。
- **根因：** 扫描规则以字符模式匹配，不理解上下文；审查 Worker 不知道这些规则。
- **流程改进：** 派审查时在指令中写明：只用仓库相对路径，不写本机绝对路径、`file://` 链接、Windows 用户目录字面量，也不写以 `task-` 开头的长文件名。
- **反哺 Polyclave 设计：** 收紧 `sk-` 规则（例如要求前面是单词边界且不在 `task-` 之后），并让 `commit_and_stage` 在提交前跑同一套扫描，在 Worker 侧就拒绝，而不是等主控推送时才发现。

### 36. 额度可能在批次中途耗尽，需要事先备好可接手的人和半成品
- **发生了什么：** batch 6A 中途，主控 Gemini 与 agy Worker 共用的额度耗尽，两个 Worker 被中断，留下未提交的半成品。新主控先把两个工作区的差异备份成补丁，再让 DeepSeek 以本地实现者身份基于补丁继续，之后又按用户要求换成 agy Hydrogen Worker 与 Sonnet 审查。
- **根因：** 同一厂商同时承担主控和 Worker，额度一断两边一起停；被中断的 Run 只留下工作区，没有自动保存。
- **流程改进：** 主控与 Worker 尽量不用同一厂商的同一额度；接手时先备份所有中断 Run 的工作区差异，再决定由谁继续。
- **反哺 Polyclave 设计：** 回合因额度或厂商错误中断时，宿主自动把工作区差异保存为证据并在 Hub 提示可用的替代厂商，便于一键改派。

## 2026-12-06 · batch 8、hub-hygiene 与 hub-turn-liveness 复盘

### 37. 判断"哪个进程是谁"要按身份（pid、父子关系、启动时刻），不能按程序名
- **发生了什么：** hub-turn-liveness 第一版用"厂商程序名表"（`dsh`、`claude`、`codex`…）把 agent 自身排除出"在干活"的信号。单元测试和双平台 CI 全绿，但真实的 `dsh` 是 `/bin/sh` 脚本 `exec` 一个叫 `DeepSeek Harness` 的 Electron 程序，名字对不上，被冻住的回合永远不会判定卡住。第二版改成"第一行输出时记下作用域内所有 pid 作为基线，之后只算新出现的进程"，才在真实形状下通过。
- **根因：** 程序名是启动器、npm shim、Electron 打包随手可改的属性；只在"程序名等于厂商名"的理想环境里测试过。
- **流程改进：** 凡是排除、识别、计数进程的逻辑，一律按 pid、父子关系或时间基线判断；工作清单要写明"真实 CLI 的进程形状"（启动器、改名后的二进制、先于输出启动的常驻助手），审查时先用 `ps` 看一眼真实进程树再读代码。
- **反哺 Polyclave 设计：** 适配器为每个 vendor 记录一次真实启动时的进程树快照（程序名、父子关系、常驻子进程），作为该 vendor 的"进程形状"写进 Run 证据，后续探测逻辑以它为准。

### 38. 假 CLI 的形状决定测试能抓到什么：先复刻真实启动方式，再写断言
- **发生了什么：** liveness 第一次修复的回归测试用的是"直接启动、名字叫 `sh`"的假 CLI，所以修复看起来有效，真实路径却失败；合并审查改用"sh 启动器 → 改名的二进制 → 第一行之前起常驻助手"的假 CLI 后，问题立刻复现。另外，审查用的假 `dsh` 在 `--dump-config` 调用时也起了助手进程，留下 8 个孤儿进程，差点被误判为分支缺陷。
- **根因：** 假程序按"最省事"写，而不是按真实程序的调用方式写；假程序对所有调用方式（正式回合、`--dump-config`、探测）一视同仁。
- **流程改进：** 写假 CLI 前先列出真实程序被调用的全部方式和进程形状，假程序逐一复刻；每份工作清单至少有一个走真实生产路径的验收测试（经监管进程、经启动器脚本），并确认它在修复前会失败。看到异常现象先排除"是不是假程序自己造成的"。
- **反哺 Polyclave 设计：** 仓库内维护一套共享的、按真实形状写的假 vendor CLI（含启动器和常驻助手），所有测试和手动检查复用它，不再每个任务各写一份。

### 39. 任务耗时主要花在等待和返工上，不在写代码：拆小、真实路径验收、提前检查
- **发生了什么：** hub-turn-liveness 共约 8.5 小时：Worker 写代码约 1.5 小时；一个挂住的测试约 1.5 小时；串行等待（fetch、门禁、CI，5 轮红色 CI）2–3 小时；两轮审查打回后的返工约 2 小时；排队约 1 小时。
- **根因：** 任务太大（一次性包含多个平台、多个层次），问题到最后合并审查才暴露；验收测试没有走真实路径，审查只能在终点发现根本性错误。
- **流程改进：** （已写入 `scripts/lead/README.md` 和 `AGENTS.md`）一个任务 2–3 个 Task，每个能单独合并；工作清单写明至少一个真实路径的端到端测试；第一个能跑的切片上分支后立即通知"early check ready: <分支> @ <提交>"，由合并审查者先编译实跑，再继续剩余 Task。
- **反哺 Polyclave 设计：** Run 记录各阶段耗时（编码、测试、等待 CI、排队、返工），任务结束时自动生成耗时分布，主控据此调整拆分粒度。

### 40. CI 失败邮件太多会让真正的失败被忽略
- **发生了什么：** 一天内用户收到约 20 封 "CI failed" 邮件，全部来自 `dot/hub-hygiene` 和 `dot/hub-turn-liveness`，主分支始终是绿的。来源有三：推送了半成品、两个已知的偶发失败测试、以及每次推送（包括只改文档的推送）都跑完整的 macOS + Windows 矩阵。
- **根因：** 把 CI 当作"推上去看看"的本地替代；偶发失败只是重跑，没有修；没有区分文档提交和代码提交。
- **流程改进：** 只在里程碑（一个 Task 完成且本地门禁通过）时推送；只改文档的提交不跑完整矩阵；偶发失败第一次出现就记入 `PLAN-ISSUES.md` 并排期修复，而不是反复重跑。
- **反哺 Polyclave 设计：** PR gate 把"偶发失败"作为一等状态：同一测试在同一提交上一次失败、重跑通过时自动标记并汇总，而不是把它当成普通失败通知人。

### 41. 给 agent 回合设"墙上时钟"上限，会杀掉正在干正事的回合
- **发生了什么：** hub-hygiene 设了 300 秒空闲上限，第 928 回合刚推送完、正在等 `wait_runs`（最长 3600 秒且期间不出声）就被杀掉，没有回复用户。临时把上限调到 2 小时 / 24 小时，又会让真正卡住的回合占住会话很久。
- **根因：** 把"没有输出"等同于"卡住"；长命令、等待工具调用、编译测试本来就不出声。
- **流程改进：** 判断卡住要看活动信号（输出、工具调用、新子进程、新进程的 CPU），而不是时间；任何超时都要在报错里写清楚是哪个信号缺失。（spec 决定 41）
- **反哺 Polyclave 设计：** 已由 hub-turn-liveness 实现；后续 Worker 回合、审查回合也应复用同一套活动探测，而不是各自设超时。

### 42. 同一个界面状态在多处各算一遍，就会各错各的
- **发生了什么：** 隐藏项目功能上线后接连出现：重新加载会选中隐藏项目的会话（`app.ts:114` 不看隐藏列表）；Global Hub 概览仍显示隐藏项目的卡片；在设置里点"显示"后项目又弹回隐藏；被隐藏的会话还在约每 180 ms 轮询一次。每一处都是独立判断"哪些会话可见"。
- **根因：** 没有一个共享的"可见 Hub 会话"函数，每个调用点各自过滤（或忘了过滤）；浏览器测试只测同源页面，没有测重新加载和桌面端（Tauri）来源。
- **流程改进：** 同一业务规则只有一个定义，工作清单点名所有调用点；涉及选择状态的界面改动，浏览器测试必须包含"重新加载后"的断言，并在桌面窗口（或 Tauri 来源）里检查一次。
- **反哺 Polyclave 设计：** 前端把"可见项目 / 可见会话"做成单一派生状态，所有视图从它读取；轮询改为按事件刷新。

### 43. 合并不是终点：每个正在运行的部署面都要更新并验证
- **发生了什么：** 主分支早已合入新的 MCP 工具（如 `close_ticket`），但各会话的 `mcp-lead` 一直在用 12 月 2 日安装到 `/opt/homebrew/bin` 的旧版本，看不到新工具；守护进程也一度带着临时环境变量运行。
- **根因：** "合并"被当成终点，没有一份"合并后要更新哪些地方"的清单；正在运行的进程会继续用旧版本。
- **流程改进：** 合并审查的收尾清单包括：重启守护进程（先确认没有进行中的回合和 Run，见第 33 条）、去掉临时环境变量、更新安装版 `polyclaved`（备份旧版、在同目录写临时文件后原子改名，正在运行的进程不受影响）、按需重新打包桌面应用，并用一次 MCP 握手确认工具列表。
- **反哺 Polyclave 设计：** `polyclaved` 提供版本号和 `status` 命令，`mcp-lead` 握手时报告自己和守护进程的版本，不一致时提示重启会话。


### 44. 写工作清单前先做"影响扫描"，Worker 遇到冲突要一次报全，不要一次报一个
- **发生了什么：** Batch 8 Task 1（每个项目一个 Hub 会话）8 分钟内派了 6 次 Run，每次 Worker 都正确地停下来，但每次只报一个新冲突：先是 6 个断言 schema 版本为 10 的旧测试，然后是复制同一仓库建第二个 Hub 的测试夹具，再是按 Hub 划分的 request-id 主键、`hub_thread_ack` 外键、多个运行中回合撞唯一索引。Task 2、Task 3、hide-project 等任务也是同样模式：要么既有测试的断言与新要求矛盾，要么需要改动的测试夹具（如只放行特定环境变量的 `fake_agent.rs`）不在 Ticket 范围里。
- **根因：** 工作清单只写"要改成什么"，没有列出这次改动会波及哪些既有测试、夹具和数据约束；Worker 按规则"遇冲突就停"，但停在第一个冲突上，每个冲突都要花一次完整的派活往返。
- **流程改进：** 写清单时先做影响扫描：搜索断言被改动对象的测试（版本号、错误类型、常量、唯一性）、会被新约束拒绝的夹具、与改动交互的假程序，把需要改的测试逐条写进授权、把夹具写进 `allowed_paths`。Worker 遇到冲突时，先在本地完成改动并跑一遍完整测试，把所有冲突一次性写进 `PLAN-ISSUES.md` 再停。
- **反哺 Polyclave 设计：** 派活前宿主可以先跑一次"预演"：在临时工作副本里应用清单中的 schema / 常量改动并运行测试，把失败的既有测试列表附在 Ticket 上；`raise_plan_issue` 支持一次提交多条冲突。

### 45. 改一个默认值之前，先找出决定"实际生效值"的所有来源
- **发生了什么：** Batch 8 Task 3 要求把修订上限从 3 改成 2，清单只点名了常量 `MAX_REVISE_ROUNDS`。Worker 发现守护进程实际总是传入持久化策略里的 `max_revise_rounds`，它未配置时的默认值也是 3（`role_presets.rs:126`），HTTP 省略参数时同样默认 3（`http.rs:515`）。只改常量，正常运行的门禁完全不受影响。
- **根因：** 同一个配置值有多个来源（代码常量、数据库默认值、接口默认值、环境变量），撰写清单时只看了最显眼的一个。
- **流程改进：** 清单里凡是"把默认值从 X 改成 Y"，都要附上实际生效路径：从调用点往回追，列出每个可能提供这个值的地方，并在验收里加一条"走真实入口时生效值确实是 Y"的测试。
- **反哺 Polyclave 设计：** 每个可配置项只保留一个默认值定义，其他地方引用它；设置页和 `status` 输出显示每个值的来源（默认 / 已保存 / 环境变量）。

## 46. Review the callers, not only the diff

A correct function called at the wrong frequency or from the wrong place is a defect the diff does not show.

**Incident (2026-12-06, `hub-home-migrate`).** The migration that copies a vendor's Hub session state into `hub-homes/<vendor>` was copy-only, never-overwrite and correct in isolation; its tests proved it. But `prepare_hub_home` runs on **every** Hub turn (`bins/polyclaved/src/hub_api.rs:2541`), so the copy filled anything the Hub home lacked on each turn — a Worker could plant a file in its own home and have it land in the Hub's home, undoing worker-sandbox's rule, and every turn walked hundreds of megabytes. Nothing in the diff said "per turn"; the caller did, and it was not part of the change. The merge reviewer found it by reading the caller, not the patch.

**Rule.** Before a change is reported for review, answer for each changed function: who calls it, how often, with `file:line`, including callers outside the diff. For any claim of "once", "idempotent" or "copy", say what happens on the second, tenth and hundredth call in production — a marker, a guard, or nothing. Then check the change against the safety rules of the job that just merged into the same area; a new write path can reopen a door the previous job closed.

## 47. A check the Worker cannot run is a check the host must run before CI

A Worker that cannot run a check reports the work as done anyway; the first place the check runs is then CI, and each failure there costs a push, a CI cycle and a fix Run.

**Incident (2026-12-08, 8.2 jobs A and B).** Worker sandboxes had no `node_modules`, so no Worker of any vendor could run `tsc`, the build or the browser tests. Every UI job lost at least one round to errors the host or CI found at once: a property missing on a type (`client_kind`), indexed reads under `noUncheckedIndexedAccess`, a new browser test that ignored the CI browser channel, and `innerText` returning CSS-uppercased text.

**Rule.** Until the sandbox can run them, a UI Run cites where each API or proto property it uses is declared (`file:line`), copies the launch options and helpers of an existing browser test instead of writing new ones, and reads text with `textContent`. The host runs `tsc` and the build on every Run result before pushing it for CI.


## 48. A fix for an external interface is proven by real data, not by a derived fixture

Tests built on a guessed payload prove only that the code agrees with the guess.

**Incident (2026-12-08/09, `agy-acp-1526`).** agy 1.5.26 denied every host MCP call. The lead chose the fast option (derive the new payload shape instead of capturing it) without waiting for the user's choice. The fix passed 764 host tests and green CI, and the lead on agy was still denied. One capture on the host showed a different shape (`name: "call_mcp_tool"`, server and tool in `rawInput`, no `_meta`); the real fix (e623c42) took minutes once the payload was known.

**Rule.** For any change that parses or answers another program's output (protocol messages, permission requests, CLI output), capture a real sample on the host first and build the test fixture from it. Acceptance is a real call through the production path, not the test suite. When the user has not chosen between a fast unverified option and a slower verified one, do not pick the unverified one for them.

## 49. Every long-running autonomous unit needs a deadline and an external stop

A unit that only a person can stop turns one hung step into an hour of nobody working.

**Incident (2026-12-08, Run `r72eb1bb0`).** An existing test hung (0% CPU) inside the Worker sandbox, twice, 20+ minutes each. The Worker cannot receive messages mid-Run, the lead had no tool to cancel a Run, and the merge reviewer's process kill was blocked; the user had to kill the test by hand, and the Run was finally cancelled through the host API.

**Rule.** Tests that spawn processes or wait on events get a deadline. The coordinating role (the lead) must be able to cancel a Run it dispatched. A Worker's test step that makes no progress for a set time ends the step and reports, rather than waiting forever.

## 50. A long-lived service must not be a child of an agent session

**Incident (2026-12-09).** The Polyclave daemon was started as a background task of the merge reviewer's session. When that session restarted, the daemon stopped with it, unnoticed until the next API call failed.

**Rule.** Start daemons and other long-lived services detached from any agent session (a launch agent or `nohup`), and check after a session restart that they still answer.

## 51. A test of file-system or process behaviour states which platform's semantics it relies on

**Incident (2026-12-09, `agy-acp-1526`).** A new test expected a linked credential to disappear once its source was gone. That holds on Unix, where the credential is a symlink; Windows copies credential files and keeps the copy, so the test failed only on `windows-latest`.

**Rule.** When a test asserts links, permissions, process groups or signals, write the expectation per platform (or scope it with `cfg`) and say why in a comment.

## 52. Any role can be handed to another model because its state lives in the repository

**Incident (2026-12-09).** The merge reviewer's quota ran out mid-job. The role moved to another model because HANDOFF.md held the state, the next steps and the exact API calls. The reviewer's helper scripts lived in a session scratch folder and did not survive the session; only the handover text did.

**Rule.** Before a role stops (quota, end of day, model switch), it writes a handover a newcomer can act on alone: current state with SHAs, ordered next steps, and the commands and endpoints it uses. Nothing a successor needs lives only in a session's memory or temporary files.

## 53. When a test enumerates every item of a kind, every work list that adds one names that test

**Incident (2026-12-18/19, `stall-watch`, `a-recovery`).** `all_project_tables_are_classified_and_deleted` requires every store table to be classified for project deletion. Two jobs in a row added a table (`host_stall_settings`, `hub_api_turn_events`) without classifying it; neither Worker sandbox ran that test, so both failures first showed up in the merge reviewer's host gate and cost a fix Run each. After the rule went into the next work list, the miss did not recur.

**Rule.** For each "completeness" test (all tables, all routes, all settings, all proto types), the work list of any job that may add such an item says so in one line and names the test. Workers run it even when they run only targeted tests.

## 54. A green host gate on one OS is not a merge check; read CI for every OS before and after each merge

**Incident (2026-12-09 to 12-17).** Merges were judged by the macOS host gate alone. `main` stayed red on `windows-latest` for eight days (Unix-only test code without `cfg`, POSIX path literals) and took two jobs to repair. Later, a test-only helper marked `#[cfg(test)]` whose only caller sat in a `#[cfg(all(test, unix))]` module failed Windows clippy as dead code (`a-recovery`, run 50450814456); macOS cannot see that class of error.

**Rule.** Before every code merge, the branch head is green on every CI platform; after the merge, check `main`'s own run. A test-only helper carries the same `cfg` as its callers. Workers run `cargo clippy --all-targets -- -D warnings` for the crates they touch.

## 55. A safety-net timeout in a test is sized for the slowest runner, and the test logs what it measured

**Incident (2026-12-18, `stall-watch`).** The Windows acceptance test had a 25-second outer timeout. It took 22 s on the branch and 26.4 s on `main` an hour later, turning `main` red with no code change. The fix raised the outer bound to 120 s and printed the elapsed time; the next run took 19 s.

**Rule.** Behaviour in tests is driven by events or exit codes (AGENTS rule 4); the outer timeout only stops a hang, so give it several times the measured duration on the slowest platform and print the measured time, so the next failure shows whether it was slowness or a hang.

## 56. An agent started for a role inherits the user's whole tool environment unless it is stripped and checked

**Incident (2026-12-18, reviewer MCP isolation).** A `review_only` dsh Run started with the user's headless profile could see 149 RunPod tools (create and delete pods on a paid account) and the user's GitHub tools. Nothing in the Run asked for them; they came with the profile. Read-only file access did not limit what those tools could do.

**Rule.** Each role starts with no user MCP servers by default and gets only the tools its grant lists; after start, compare the actual tool list with the grant and stop on a mismatch (roadmap M02). Probes that list tools call none of them, and no test or probe ever calls a paid external service without the user's go.

## 57. Credentials copied into an isolated home flow one way only

**Incident (2026-12-17, agy token refresh).** agy refreshed its login token inside a Run by rename, turning the isolated home's link into a regular file. The first fix wrote the refreshed token back into the user's real login, guarded by a receipt. It was rejected: any Worker command can write the isolated file, so a prompt-injected Worker could have replaced the user's own login.

**Rule.** Nothing a Run can write is ever copied into the user's source credentials. When an isolated credential diverges, discard it (unread) and relink from the source.

## 58. Try a new model on a whole job behind the usual gates, then judge it by where its misses fall

**Incident (2026-12-19, Gemini Helium in `a-recovery` and `a-config-notify`).** The model was described as suited to parallel small tasks, raising doubt about cross-crate changes. Over six Worker Runs it produced correct changes across store, core, hub and daemon with no design error; its misses were peripheral (a deletion registry, a CLI model-offer check, a Windows-only `cfg`), the same kind an earlier model made, and the host gate and independent review caught all of them before merge.

**Rule.** Judge a new model by a full job run behind the unchanged host gate and independent review, not by its description. Record which class each miss belongs to; misses in peripheral sync are handled by work-list lines and gates, while design errors argue for another model.


---

## 2026-12-23 · Stage 1（单仓自主交付）复盘与 Astra 独立阶段审查

> 覆盖 Stage 1 全程（Claude 主控 Jobs A–C 与 Neon 主控 Jobs D–L，共 30 次 Worker Run、23 次 Review Run，0 次基础设施故障）以及 Astra 独立阶段审查发现。

### 59. 分支单测全绿不等于阶段集成完整：必须核查生产调用链与消费方
- **发生了什么：** Stage 1 将 Job G/H/I/J 按无文件重叠并行拆出，各自单测、任务审查、宿主门禁和双平台 CI 全部通过。但 Astra 独立阶段审查发现：Job I（`beb0bf9c`）实现的 `verify_stage_combination()` 和 `requires_full_gate_on_combined_sha` 仅有 `crates/polyclave-hub/tests/stage_delivery.rs` 测试调用，在 `pr_gate` 与 `polyclaved` 中没有生产调用方，结构化失败回执也未接入主交付路径。
- **根因：** 按“零文件重叠”拆并行 Job 时，为避免碰中心文件（`pr_gate.rs`、`hub_api.rs`），把底层模块与接入拆成了两段；收尾 Job K 只接了 Job H（旧测试复跑）和本地分支清理，漏接了 Job I 的组合验证器与失败回执。
- **流程改进：** 每个小阶段结束前必须执行 D28 §8 独立阶段审查，强制核对所有新公开函数与关键标记的生产调用方；未接入生产入口的模块不得标为阶段已交付，必须作为未结集成义务显式带入下一阶段。
- **反哺 Polyclave 设计：** D28 §8 阶段审查清单明确要求回答“从产品入口可否到达新能力，返回值和失败回执由谁消费”，并由 D15 阶段复盘沉淀为后续阶段核查项。

### 60. 注入账本结果的真进程演练证明宿主管道，不等于真实端到端交付
- **发生了什么：** Job L（`ab058924`，`bins/polyclaved/tests/stage1_delivery_drill.rs`）启动了真实 `polyclaved`、真实 SQLite 与本地 Git 仓库，跑通 5 张连续本地 `JobBranch` 工单自动合并与清理（并成功抓出了 `branch_cleanup.rs` + `settlement.rs` 的真实生产缺口，由 Job K 修复）。但该演练直接向 SQLite 写入了 Worker 结果与 Reviewer 结论，且当前生产库 `polyclave.sqlite` 中尚无 `job_branch` 门禁记录（仅 3 条历史 `per_run` 夹具记录）。
- **根因：** 演练追求确定性与离线可跑，用账本预置替代了真实 Worker/Reviewer 回合，但在阶段汇总时容易被误当作“连续 5 张真实开发工单已验证”。
- **流程改进：** 在 `HANDOFF.md` 与阶段报告中严格区分“隔离演练证据”与“真实工单交付证据”；未在真实生产工单上跑通的出口条件保持“待验”，用后续实际开发工单自然验证，不造无价值的假功能凑数。
- **反哺 Polyclave 设计：** D52 证据记录强制区分真实、夹具、部分覆盖与未验证；D15 明确规定夹具演练不能生成“真实交付通过”的记忆事实。

### 61. 隐私扫描逐提交检查历史：占位邮箱与 trailer 必须在首次提交前合规
- **发生了什么：** Stage 1 中重复触发两次隐私扫描拦截（沿续第 35 条）：Job I 首个提交 `395f5911` 使用了不在白名单内的占位邮箱，后续提交 `869ee098` 修复了最终工作树，但 `push_branch` 与审查 `r21c1ffbb` 仍因累计历史包含 `395f5911` 而拒绝，最终在未推送前提下压缩重建历史才通过；Job G 的 Windows 修复 `ra50c95ba` 使用了非白名单 Codex trailer 邮箱，被 Worker 自检拦下后作废重派 `rddce79ac`。
- **根因：** `scripts/privacy_scan.py` 扫描 `base..HEAD` 的每一条 commit；当前 `commit_and_stage` 在接受 Worker 提交前未执行同一套扫描。
- **流程改进：** 所有派单指令固定提醒“测试夹具仅用 `@example.invalid` / `@example.com`，trailer 严格使用白名单地址”；未推送分支若早期提交触发隐私扫描，在首次推送前干净重建提交（严禁改写已推送历史）。
- **反哺 Polyclave 设计：** 确定性检查建议——在 `commit_and_stage` 落盘前运行同源 `privacy_scan`，在 Worker 侧即时拦截邮箱/路径/大文件违规，避免浪费后续推送与复审轮次。

### 62. 重复发生的旧教训复核：影响扫描、Windows 条件编译与运行版本同步
- **发生了什么：** Stage 1 中有 3 类已有记录的经验再次出现：
  1. **权限与测试影响扫描遗漏（第 30、44 条）**：Job E（`ra14a00ca` 缺 `stage2.rs`/`hub.rs`/`branch_cleanup.rs`）与 Job K1（`rb0edd771` 撞上 2 个断言旧本地保留契约的既有测试）均因派单前未 `git grep` 全部调用方和旧契约测试而多花一次开票/衔接；
  2. **macOS 盲区下的 Windows Clippy 失败（第 54 条）**：Job G（`6d1dd76d` 未门控的 `#[cfg(unix)]` 导入）和 Job I（`eb24da49` `#[cfg(windows)]` 内未标注 `#[allow(clippy::permissions_set_readonly_false)]`）均在 macOS 全绿后于 Windows CI 报 1 行错；反观 Job H（`re943b343`）在沙箱交叉跑了 `--target x86_64-pc-windows-msvc` 的 clippy，Windows CI 一次通过；
  3. **运行中的守护进程落后于 `main`（第 43 条）**：Jobs F–L 合入期间，本机 `polyclaved` 仍停在 Job E 构建 `9dd975c7`，新接口未及时在实时守护进程上启用。
- **根因：** 已有经验仍靠人工记忆执行，未固化到派单前检查清单或程序化检查中；并行开 4–5 路无重叠任务时虽缩短编码耗时，但每次合并后的变基与多轮 CI 成本叠加，且并发提至 5 加快触及 Claude 5 小时额度窗口。
- **流程改进：** 派单前强制对改动符号/契约做 `git grep` 影响扫描；涉及 `#[cfg(unix)]`/`#[cfg(windows)]` 的改动要求 Worker 核对所有条件导入与跨平台 lint；默认保持 2–3 并发；阶段收尾固定执行“独立阶段审查（D28 §8）→ 阶段经验复盘（D15）→ 重建/验证运行版本（第 43 条）→ 阶段报告”。
- **反哺 Polyclave 设计：** 确定性检查建议——派活预检结合路径存在性警告与受影响测试扫描；`polyclaved status` 与 MCP 握手暴露构建 SHA 漂移提示。

### 63. Stage 1 模型协作实测观察（有限样本，不下能力定论）
- **发生了什么：** Stage 1 累计 30 次 Worker Run、23 次 Review Run（0 基础设施故障）：
  - `claude-opus-5-6` medium 承担了主要多 crate 功能实现（D/E/F/G/H/I1/J/K/L），0 次因设计错误返工，且在 Job E、K1、L 遇到越权或旧契约冲突时均诚实停工、未弱化任何断言；
  - `gpt-6.3-astra` medium 承担了 C2 及多轮精准修复（Job I 邮箱/精确 ref/Windows 清理、Job G Windows 导入），响应快、改动收敛（仅 `ra50c95ba` 出现 1 次非白名单 trailer 邮箱失误）；在独立阶段审查中独立查出 Job I 未接入生产调用链与 Job L 夹具边界 2 项真实集成缺口；
  - `agy / gemini-4-neon-medium` medium 承担独立任务审查，多次抓出真实缺陷（C1 三项阻塞、Job I `for-each-ref` 前缀误匹配与累计历史隐私问题），0 误报阻塞；
  - 外部主控（`AGY Neon`）严格执行逐项合并清单，但在并行拆单后忽略了 Job I 接入收尾，并一度把注入账本的 Job L 演练视为阶段出口已闭环，直到 Astra 独立阶段审查纠偏。
- **根因：** 任务级审查聚焦单分支 diff，容易放过跨任务集成遗漏；主控长期在单会话推进时易对自建演练产生确认偏误。
- **流程改进：** 将“异构独立阶段审查（Astra）+ 阶段复盘”固化为每个小阶段的固定收尾动作；继续客观记录各模型消耗、耗时、返工与独有发现，样本量充足前不以少量数据更改默认模型路由。
- **反哺 Polyclave 设计：** 对应 D28 §8 三级审查体系（任务 Reviewer → 小阶段单席旗舰审查 → 重大里程碑 Manager 联审）与 D15 阶段复盘的协作闭环。

---

## 2026-12-23 · Stage 2（自主阶段推进）复盘与三轮独立阶段审查

> 覆盖 Stage 2 全程（S2-A 至 S2-I 初始波次 + R1 至 R6 返工波次，共 44 次 Run：20 Worker、21 有效 Review、3 次 Codex `review_only` 基础设施失败；主线 `4b787ee2..aefeb0e9`）以及三轮独立阶段审查（盲审 `r72321411`、增量复审 `r37a8e3d3`、定向终审 `r249d3ef2`）。

### 64. 暴露无状态 HTTP 路由不等于接入生产调用链：强制使用 Engine Ready / Integrated / Verified 三态验收
- **发生了什么：** Stage 2 初始波次（S2-A 至 S2-I，`9e94f0e9`）全部 1873 项 Rust 测试、55 项浏览器测试和双平台 CI 全绿，但在独立盲审 `r72321411` 中被判 `REQUEST CHANGES`（4 项 P1：F1–F4）：`/api/stage2/*` 路由大多只接受请求体里的快照或内存对象，没有接入真实 `RunManager` 派发事务、真实 Hub/Worker/Reviewer 记忆装配、真实 SQLite `review_only` 回执校验或真实 Run 镜像写入；甚至在 R4 写完 `Store::authorize_stage` 等全部落库逻辑后，增量复审 `r37a8e3d3` 仍抓出 P1 阻塞 **B1**——没有任何生产 HTTP 路由可以创建、暂停、触发终点或撤销阶段授权。
- **根因：** 底层引擎和独立 HTTP 测试自洽，容易制造“功能已完成”的错觉；缺少对“真实事件触发 → 实际生产调用方 → 可观察结果变化 → 断开接线后必败的回归测试”的硬验收要求。
- **流程改进：** 从 Stage 2 返工起严格区分 **Engine Ready（引擎就绪） / Integrated（生产调用链已接入） / Verified（重建运行态实证通过）** 三态；每张功能工单必须在验收标准中写明触发事件、生产调用方、可观察结果及断线必败测试，测试严禁手工补齐生产代码缺失的关键步骤。
- **反哺 Polyclave 设计：** 纳入 D28 §8 阶段审查必查项与 D52 证据分类；禁止把仅过单元测试或无状态路由测试的模块标记为 `Verified`。

### 65. 基础设施故障严禁进入模型输出 correction 循环，Codex `review_only=true` 沙箱连接异常需独立分类恢复
- **发生了什么：** Stage 2 期间三次派发 `codex / gpt-6.3-astra / medium`（`review_only=true`，Run `rd1545827`、`r0ae1b474`、`r2311fb75`）均在 ~60 秒内因 `failed to refresh available models: Connection failed: error sending request` 失败，宿主随即将基础设施连接错误误送入模型输出格式 correction 循环，累计产生 6 次无效 correction（共 9 次失败执行）。
- **根因：** 宿主当前未区分“沙箱/网络/供应商连接类基础设施故障”与“模型已产出文本但缺必需章节/VERDICT 的格式错误”，统一触发 2 轮 correction 重试。
- **流程改进：** 在不降低沙箱隔离等级的前提下，遇到已知供应商 `review_only` 连接故障立即按既定异构授权切换审查模型并记入技术债台账，不反复空跑浪费预算与时间。
- **反哺 Polyclave 设计：** 确定性改进建议——在 Run 调度与重试层新增失败分类器（Infra/Transport vs OutputFormat vs PolicyRefusal），基础设施连接错误禁止进入输出 correction 循环，直接走退避、故障计数或切换策略；同时单独排查 Codex `review_only=true` 沙箱连接异常根因。

### 66. 并行合流后的共享夹具碰撞与临时 `gate-target-*` 磁盘配额耗尽均需确定性防护
- **发生了什么：** R2 与 R3 各自单分支全绿，但合并到 `lead/s2-rework-r2-to-r5`（`1e4ac95c`）后，`live_worker_mcp_memory_brief_keeps_an_early_constraint` 发生 `ConflictError`，原因是 R2 在共享 `Fixture::new()` 中预插入了 `worker-1` 与自增 `attempts.id=1`，与 R3 硬编码的 `worker-1` / `id=1` 冲突；随后在复跑 `f3a43bce` 宿主隔离门禁（`task-1940`）时，12 项与改动无关的测试因 `/tmp/polyclave-hc/gate-target-*` 累积了十余个 8–28 GB 编译目录导致可用磁盘跌破 20 GB 派发保护线（19.94 GB）而失败，清理旧门禁目录释放 79 GB 后全量 1933 项测试一次通过。
- **根因：** 测试夹具硬编码自增主键与共享会话 ID 缺乏隔离；`scripts/lead/gate.sh` 虽在末尾注释提醒合并后清理 `$HC/gate-*`，但未自动检查剩余空间或自动回收旧已合并目录。
- **流程改进：** 测试夹具严禁硬编码 SQLite 自增 ID，应使用 `last_insert_rowid()` 与独立会话 ID；每次分支合并后立即清理对应的 `/tmp/polyclave-hc/gate-*` 与 `gate-target-*` 目录；宿主门禁运行前先核对可用磁盘空间。
- **反哺 Polyclave 设计：** 确定性检查建议——在 `scripts/lead/gate.sh` 入口增加 ≥30 GB 可用空间预检与一键清理已合并门禁目录的开关。

### 67. 外部主控直合工单必须与宿主交付账本保持口径一致，保留原始审计记录
- **发生了什么：** Stage 2 初始波次 S2-B 至 S2-H 由外部主控合并合流后，其对应工单因缺少宿主侧 `JobBranch` 交付记录无法通过 `close_ticket(status="done")`（HTTP 409 `this ticket still has unresolved runs or deliveries`），部分历史工单曾被标为 `cancelled`，造成工单表状态与实际已合入 `main` 的代码交付不一致。
- **根因：** 外部主控过渡期同时存在“外部直合”与“宿主 `JobBranch` 交付”两条路径，而 `close_ticket(status="done")` 严格要求宿主级交付证明。
- **流程改进：** 绝不为了清工单列表而将已合入 `main` 的工单随意标为 `cancelled`；保留数据库原始审计记录不手工篡改 SQLite，在 `HANDOFF.md` 与阶段报告中以 Git 提交 SHA、独立审查 ID 和精确头 CI 编号为准核算真实交付，并显式标注哪些工单经由外部主控合并、哪些经由宿主 `JobBranch` 交付（F15 当前 `0/5` 保持 `EvidenceGap`）。
- **反哺 Polyclave 设计：** 后续在宿主侧支持带已核验祖先证明的外部合并结算，避免真实已合入工单只能停留在 `active` 或误标 `cancelled`。

### 68. Stage 2 模型协作实测观察（44 Runs，有限样本，不下能力定论）
- **发生了什么：** Stage 2 自 `t52906164`（`2026-12-23T11:27:36Z`）起累计 44 次 Run（token/费用字段当前实时 SQLite 未持久化，记为 `unknown`）：
  - `claude / claude-opus-5-6 / medium`（Worker）：20 次 Run（18 成功，2 失败/权限范围或环境问题，0 次格式 correction），高质量完成 S2-A..I 与 R1–R6 全部多 crate 实现与端到端测试；
  - `claude / claude-opus-5-6 / medium`（阶段审查 `review_only=true`，获批单次/异构替代）：3 次 Run（`r72321411`、`r37a8e3d3`、`r249d3ef2`，3 成功），精准识别了全部 4 项 P1 接线缺口（F1–F4）、增量复审唯一剩余阻塞 B1 及实证复现 P2-1 过时组合请求误升级漏洞；
  - `agy / gemini-4-neon-medium / medium`（任务审查 `review_only=true`）：18 次 Run（18 成功，0 失败），稳定拦截 R5 隐私历史问题、校验 R1–R6 改动安全性与测试无弱化；
  - `codex / gpt-6.3-astra / medium`（阶段审查 `review_only=true`）：3 次 Run（0 成功，3 次同因沙箱连接异常，6 次无效 correction），未能完成本阶段实测样本采集；
  - 外部主控（`AGY Neon`）：在 S2-A..I 阶段曾把“无状态 `/api/stage2/*` 路由 + 引擎单测”误判为集成完成，经三轮独立阶段审查彻底纠偏后，在 R1–R6 严格按三态验收与合并清单收口。
- **根因：** 任务级审查受限于单票视角，跨票真实验收与生产调用链审计依赖独立的阶段级审查；同时当前实时库尚缺 Run 级 token/额度落账，无法做精确成本对比。
- **流程改进：** Stage 2 R5 已落地通用 + Claude 原生 Run 用量与订阅额度解析结构（`run_telemetry.rs`，当前为 `Engine Ready`）；将 Claude Code 交互式 CLI 与 `sdk-cli`（`claude -p`）的额度效率对照列入 Stage 3 实证实验候选，并坚持在样本充分前不做过早的模型定论。
- **反哺 Polyclave 设计：** 强化 D28 §8 阶段审查对“生产入口可达性”的硬核查，并在 Stage 3 将 `run_telemetry.rs` 接入真实 Run 生命周期落账。
