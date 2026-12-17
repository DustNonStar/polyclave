# A-class fixes — follow-up review (gpt-6.3-astra max, via Codex Dot sub-agents)

Commissioned by the user; saved verbatim by the merge reviewer on 2026-12-17. Baseline main `ff32a8d`. Follow-up jobs take their items from the "优先修复与验收" section and the per-key tables.

---

# 结论

**A 类修复已经合入主线，但还没有全部闭环。** 截至 2026 年 12 月 16 日（美东），79 个 A 类追踪键中，**48 个的原修复路径成立，29 个仍有缺口，2 个单列待真机验证**。29 个不是 29 个新故障：同一根因可能涉及多个追踪键，包含原有未闭环、集成交互和后续修改带来的回归。

建议不回退六批。先修自动合并暂停、交付结算和关票的联动，再修旧 Attempt 的停写证据及项目删除边界；严格只读审查的厂商路径单独验收。无需暂停与这些路径无关的开发。

# 审查范围与证据等级

- **固定版本**：[最终 main `ff32a8d1227ff152f9dafa2620abcb7006245846`](https://github.com/DustNonStar/polyclave/commit/ff32a8d1227ff152f9dafa2620abcb7006245846)；原开发共同基线 [`c4f001b0`](https://github.com/DustNonStar/polyclave/commit/c4f001b0767af1f5d5963823b97328f1ac553ca1)；集成点 [`021db40`](https://github.com/DustNonStar/polyclave/commit/021db40d6a214b589b9d100029919235d7503890)。

- **覆盖**：48 条云端分支、79 个原始提交在最终 main 的祖先历史中。六组各由一名 `gpt-6.3-astra / max` 子 Agent 复审。依据 [追踪表](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/docs/superpowers/plans/v5/57-tracks.csv) 与[成员清单](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/docs/superpowers/plans/v5/57-members.csv)，这 79 个键对应 108 个 A 类成员；不把键下另行排期的 B–F 成员当作未达标。[风险收益准则](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/docs/superpowers/specs/v5/23-review-tradeoffs.md)用于确定处理顺序。

- **成立**：当前生产路径及现有证据支持原缺陷已纠正；不等于每个平台及厂商均新跑过。**缺口**：代码仍有明确未闭环或跨功能回归，按实际影响分优先级。**待真机**：离线机制成立，但原验收依赖厂商或真实目录；不能以夹具替代。

- **证据分开记**：本轮的复跑、合成 SQL 对照、现有 CI、静态代码推导分别标注。未修改仓库、触发工作流、连接用户守护进程或调用真实厂商。

# 优先修复与验收

1. **门禁状态与远端动作（R54、R55、R52）**：远端读回必须与发起读取时的撤销意图是同一版，不能用旧读数确认新区间的暂停。布防后也要处理同一 SHA 上迟到的 Polyclave 必需检查；保留 GitHub 自身的分支保护，不能用宿主检查替代它。用隔离 SCM 替身验证过期读数不清除撤销意图、重跑成功替代历史失败、已声明为可选的检查不影响默认批准。

2. **交付与关票（R57、R58、S2-C19）**：把真实落地凭证与待执行结算放进同一笔事务，冻结原批准身份和候选。关票统一验证实际交付成员和指定合并人异常。本地返工后合法快进应正常关票；异常不能借普通入口关闭；中断恢复只做缺失的步骤，不再次合并。

3. **停止证据与保留（R66、R19、S5b-C11/C14、S3-C07、S4-C35）**：监督层的不确定结果传到 Attempt，只冻结相关目录的核验、复用与删除。正常完成和无关项目应照常执行。需要把不可恢复的收尾转交隔离恢复，而不是无限等待或提前称该进程已停止。

4. **盲审与输出（S3-C27、R31）**：不要把 MCP 只读当成厂商原生工具、历史及工作目录都只读。按角色限权，并统一一次性路径的输出处理。用合成标记及隔离厂商配置，验证只读 Reviewer 与正常 Hub/Manager 两侧。未见实际越权或凭据泄露。

5. **恢复、并发与使用体验（S5a-C08、S3-C04、S3-C10、R36、S3-C05、R70）**：区分预算阻塞和手动暂停、固定圆桌档案、按轮次真实执行阶段决定是否重放、允许受控重建不完整 Skill 暂存、统一通知保存与发信校验、重装时重新验证已有授权。这些可在隔离服务及最小夹具中验证，不需扩大产品范围。

# 哪些变化发生在合并之后

- **集成回退**：`7dcdfac` 后，R57 的原子结算入口失去生产调用，终态与日志分开写。两边原来的收据、批准和异常证据都应保留，而不是直接退回某一条原分支。门禁的 S2-C32 有原分支保护和真 Git 夹具，但当前名为“分支移动”的流程测试用了预置拒绝替身，不算真实并发覆盖。

- **后续修改的实际影响**：DSH `bce0ed0` 保留了指定强度，却改变了部分启动前拒绝的分类，S3-C10 的安全重放仍需补齐。Windows 的 NTFS 身份处理、项目路径编码、测试夹具及 agy 登录后改已纳入对照，没有证据把上述主要风险都归因于它们。

- **原有缺口与交互**：R19 的宿主传播、R70 的配置边界、Mesh R08/S5a-C25、S3-C27 均不能因已进入 main 而标完成。S5a-C08 和 R36 是原修复与既有状态或恢复行为的交互。R54/R55 与 S2-C19/R58 各自按共享根因处理，不因多个追踪键重复派工。

# 验证结果与未覆盖条件

- [代码相同的 `a899cec` 双平台 CI](https://github.com/DustNonStar/polyclave/actions/runs/49940178327)：macOS、Windows 的格式、Clippy、Rust workspace、UI 类型/构建/离线浏览器和协议一致性均通过；macOS 离线浏览器首次超时，重跑过。其后到固定 SHA 只有文档变化；[固定 SHA 隐私检查](https://github.com/DustNonStar/polyclave/actions/runs/49947489099)通过。没有把它说成固定 SHA 另跑了一遍双平台套件。

- 本轮额外隔离复跑 **28/28**：`python3 -B scripts/test_privacy_scan.py` 13/13；`python3 -B scripts/lead/test_gate.py` 4/4；`python3 -B scripts/lead/test_wait.py` 6/6；`node --test apps/polyclave-app/src-tauri/tests/desktop-package.mjs` 5/5。使用 Linux、临时 HOME/TMPDIR；桌面项用 Node 24.24.0 运行验证夹具，并非替代项目要求的 Node 26 或原生打包。

- 用生产 SQL 做合成内存 SQLite 对照：预算退额、关票正反例、项目删除旧代及同票补同步。它证明有关存储判断的结果，不是 Rust、HTTP、真实 GitHub 或实际文件回收端到端复现。

- **待补验**：真实各厂商只读审查与续接、Claude 历史目录、配对设备授权及重连、Mesh 联机、原生 macOS/Windows 安装和离线窗口、真实宿主异常回收。各项只验证会改变验收结论的边界。此前 [集成记录](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/docs/handoff/integration-a-class-2026-12-16.md)的真实 mcode Seatbelt 证据只覆盖其记录的那条路径。

# 79 个追踪键对账

每行链接指向固定 main 的主要生产路径；相邻定位是同一版本的补充证据。分组按本次复审负责人，不改变项目原排期。

## 门禁、发布和复审策略

| 追踪键 | 判定 | 证据与剩余条件 |
| - | - | - |
| R03 | 成立 | 人工接受独立记录操作者和已见版本，不进入已核证记忆。 [core/src/runs.rs:1514](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/runs.rs#L1514)；store/src/memory.rs:126–171 |
| S4-C51 | 成立 | 缺失工单证据时阻止送审。 [daemon/src/hub_api.rs:1098](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L1098)–1107,3336 |
| S4-C82 | 成立 | 候选已变化时提示授权审批者重新加载。 [daemon/src/hub_api.rs:2192](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L2192)；daemon/src/hub_api/http.rs:1549 |
| S4-C13 | 成立 | 先核对工具目标范围，再准备审查材料。 [daemon/src/hub_api/tools.rs:122](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api/tools.rs#L122),732–793 |
| S2-C23 | 成立 | 正式结论缺失、重复或不一致时升级，不自动返工。 [hub/src/pr_gate.rs:175](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L175)–236,2833–2859 |
| S2-C24 | 成立 | 审批证据原子绑定身份来源和候选，不把共享身份当实名。 [store/src/stage2.rs:2280](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/stage2.rs#L2280)–2384 |
| R52 | 缺口 | 初始门禁有检查，布防后同 SHA 的迟到项目要求未持续复验；历史失败记录可阻挡后来的完整绿灯。 [hub/src/scm_observer.rs:396](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/scm_observer.rs#L396)–404,581–598；hub/src/pr_gate/ci.rs:45–63 |
| R59 | 成立 | SCM 请求按类型绑定仓库、引用和账号。 [hub/src/scm.rs:1551](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/scm.rs#L1551)–1565,1961,2051–2090 |
| R53 | 成立 | 目标和重新布防受保护；低风险：集成丢了 PR 编号的显式范围检查（pr_gate.rs:4142）。 [hub/src/pr_gate.rs:5877](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L5877)–5969；store/src/stage2.rs:2420–2432 |
| S2-C32 | 成立 | 本地快进及最终发布前后核对成立；已有真 Git 夹具与预置拒绝替身，缺一个端到端并发移动测试。 [hub/src/pr_gate.rs:4035](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L4035)–4047,4359–4378；hub/src/pr_gate/tests.rs:2508–2546,2829 |
| R54 | 缺口 | 状态锁大部分在；较旧读回结果可能错误结清较新暂停意图，与 R55 同一问题。 [hub/src/scm_observer.rs:409](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/scm_observer.rs#L409)–460；hub/src/pr_gate.rs:6654–6685 |
| R55 | 缺口 | 撤销不确定性本应保留；当前读回没有绑定发起读取时的意图版本。 [hub/src/scm_observer.rs:409](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/scm_observer.rs#L409)–460；store/src/stage2.rs:2541–2549 |
| S5a-C53 | 成立 | 存储的转换和条件更新受保护；调用端旧观察问题归 R54/R55。 [store/src/stage2.rs:1489](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/stage2.rs#L1489)–1536,2498–2556 |
| S2-C10 | 成立 | 启动时只对账未知状态，不盲重发动作或复用旧批准。 [hub/src/pr_gate.rs:6567](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L6567)–6592；store/src/stage2.rs:2656–2714 |
| S4-C64 | 成立 | 存储失败不当作未配置或缺记录。 [daemon/src/hub_api.rs:2060](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L2060),2853–2874 |
| S4-C78 | 缺口 | 本地候选和审查文本检查在；查找/建立 PR 后应再验远端实际版本和状态，避免提交过期审查。 [hub/src/pr_gate.rs:4128](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L4128)–4144,4188；hub/src/scm.rs:1575–1609 |
| R48 | 成立 | 依候选和风险重算审查，先审后发；只在范围可证时增量。 [hub/src/pr_gate/candidate.rs:32](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate/candidate.rs#L32)–116；hub/src/pr_gate.rs:4055–4094,4839–4860 |
| S4-C11 | 缺口 | 重启可沿用旧收据，却未确认同模式下新增的必审席位；应离线比较，缺证就停，不自动花模型额度。 [daemon/src/hub_api.rs:2921](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L2921)–2932；hub/src/pr_gate.rs:3191–3195；hub/src/pr_gate/candidate.rs:149–184 |

## 交付、清理与存储

| 追踪键 | 判定 | 证据与剩余条件 |
| - | - | - |
| S5a-C11 | 成立 | 首份 Attempt 收据不变，后续讨论及新代不覆写。 [adapters/src/mcp.rs:263](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/mcp.rs#L263)–304,640–678；core/src/runner.rs:505–520 |
| S5a-C32 | 成立 | 写入线程丢失后只读失败关闭，不盲目重放；有提交前后故障用例。 [store/src/writer.rs:337](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/writer.rs#L337)–383；store/tests/store.rs:205–265 |
| S5a-C03 | 成立 | 已有 review_only 迁移修复，原分支新增再次打开旧库的验证。 [store/src/writer.rs:667](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/writer.rs#L667),681–683；store/tests/store.rs:3462 |
| R62 | 缺口 | 清理依据实际目标有修；同票其他 Run 的已合并记录可抑制本 Run 的补同步，需核对交付成员。隔离 SQL 已对照，不代表文件已丢。 [hub/src/branch_cleanup.rs:294](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/branch_cleanup.rs#L294)–324,415–528；core/src/runs.rs:1535–1540 |
| R63 | 成立 | 归属清单和文件身份保护成立；非空共享缓存保守保留是磁盘取舍。 [core/src/worktree.rs:63](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/worktree.rs#L63)–75,172–247；hub/src/branch_cleanup.rs:1234–1239 |
| R64 | 成立 | 占用、重试和停写不确定时保留不可变基线。 [hub/src/branch_cleanup.rs:687](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/branch_cleanup.rs#L687)–778,4930–5061 |
| R66 | 缺口 | Manager 与写入围栏成立；旧代仍有未排除写入而当前 Run 状态变化时会漏掉保留。隔离 SQL 支持。 [store/src/project_delete.rs:90](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/project_delete.rs#L90)–94,204–208；core/src/runs.rs:1500–1511 |
| S5a-C45 | 缺口 | 迁移证据有保护；WAL 快照是夹具，不是生产备份及恢复闭环。 [store/src/stage2.rs:210](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/stage2.rs#L210)–291；store/tests/store_snapshot.rs:51–59,91–147 |
| R56 | 缺口 | 远端落地 SHA 核证成立；本地仅发布却在 UI 标为已合并。 [hub/src/pr_gate.rs:6308](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L6308)–6343,6385–6412；store/src/stage2.rs:2317–2322；apps/polyclave-app/ui/src/views/inspector.ts:483–514 |
| S2-C19 | 缺口 | 合并人异常被记录，自动链拦住；普通关票未共享同一异常条件，归 R58。 [store/src/stage2.rs:2134](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/stage2.rs#L2134)–2160；store/src/hub.rs:1008–1081 |
| R57 | 缺口 | 集成后终态与日志非原子；本地快进恢复也未保留原批准人。 [hub/src/pr_gate.rs:6414](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/pr_gate.rs#L6414)–6425；hub/src/scm_observer.rs:541–566；store/src/stage2/settlement.rs:123–126 |
| S5a-C10 | 成立 | 宿主写引用串行且前后校验，不声称排除外部 Git 或自动强制回滚。 [core/src/mirror.rs:963](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/mirror.rs#L963)–1068,1735–1853 |
| R58 | 缺口 | 真实本地返工产物可能不能关票；指定合并人异常的普通关票可漏挡。两种情况均做隔离 SQL 对照。暂未开放的远端 JobBranch 不算活跃故障。 [store/src/hub.rs:1008](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/hub.rs#L1008)–1081；daemon/src/hub_api.rs:1233–1262,1338 |

## 进程、登录和盲审

| 追踪键 | 判定 | 证据与剩余条件 |
| - | - | - |
| R26 | 缺口 | 读取认得旧目录，但同代隔离 HOME 只链接新编码；实际续接待验。 [adapters/src/claude.rs:1020](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/claude.rs#L1020)–1094,1116–1149 |
| S5b-C18 | 缺口 | 版本与手工副本保护成立；未证明厂商主动撤销的完整入口。 [adapters/src/managed_login.rs:193](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/managed_login.rs#L193)–285,317–348 |
| S5b-C20 | 成立 | 首次迁移串行，重试防重复；空清单语义属另一个 B 类追踪键。 [adapters/src/lib.rs:560](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/lib.rs#L560)–625；adapters/tests/hub_migration.rs:25,74 |
| S5b-C22 | 待真机 | 歧义、特殊路径、记录冲突已有离线用例；真实厂商目录待验。 [adapters/src/lib.rs:650](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/lib.rs#L650)–770；adapters/tests/hub_migration.rs:136,156,170,190,206 |
| S5b-C11 | 缺口 | Unix 命令能排空，但无法确认的 Git 写入收尾仍被降为普通失败，未持久隔离。 [os/src/unix.rs:200](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-os/src/unix.rs#L200)–274；core/src/runs.rs:1751–1769 |
| S5b-C10 | 成立 | Windows 共用期限，不能可靠隔离时保守停机符合批准范围。 [os/src/windows.rs:473](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-os/src/windows.rs#L473)–505；os/tests/command_tree_windows.rs:18,41,193 |
| S5b-C14 | 缺口 | 监督层能表达结果不明；宿主个别启动失败路径吞掉回收证据。 [os/src/lib.rs:278](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-os/src/lib.rs#L278)–283,405–412；core/src/runner.rs:730–763 |
| S3-C07 | 缺口 | 普通 stdout 先关已修；不可继续确认的句柄仍会无限等待。 [hub/src/cli_provider.rs:1475](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/cli_provider.rs#L1475)–1544 |
| R19 | 缺口 | Worker 路径改善，但外部 Git 无确定停写证据未接入跨入口隔离；与 C11、R66 联合验收。 [core/src/recovery.rs:40](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/recovery.rs#L40)–74；core/src/runner.rs:1178–1199；core/src/runs.rs:925–947,1751–1769 |
| S5a-C31 | 成立 | 慢准备移出活动表锁，启动前核对取消和保留代次。 [core/src/runner.rs:400](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/runner.rs#L400)–449,669–679,726–766；core/src/runs/tests/scheduling.rs:65 |
| R23 | 成立 | 启动环境按厂商最小化；不等于原生工具只读或所有输出已脱敏。 [daemon/src/hub_api/one_shot.rs:41](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api/one_shot.rs#L41)–71；daemon/src/hub_api.rs:661–697,743–767 |
| S4-C35 | 缺口 | 并发输入输出和一般取消正常；不可再次确认的收尾会无限等。 [daemon/src/hub_api/one_shot.rs:139](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api/one_shot.rs#L139)–178,251–305 |
| R24 | 成立 | 登录来源与可读边界一致；agy 统一登录补丁已纳入，其他系统与原生授权还应补验。 [adapters/src/lib.rs:246](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/lib.rs#L246)–311；adapters/src/claude.rs:176–253,721 |
| R25 | 成立 | 独立回合目录成立；旧编码识别和供启动不一致归 R26。 [adapters/src/claude.rs:866](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-adapters/src/claude.rs#L866)–895,1130–1207；adapters/tests/claude_turn.rs:191 |
| S3-C27 | 缺口 | MCP 已收窄，但原生 Reviewer 与常规 Worker 未完整区分；未观察实际越权。 [core/src/runner.rs:987](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/runner.rs#L987)–1026；adapters/src/mcp.rs:136–140,750–758 |
| R31 | 缺口 | 常规输出已有保护，one-shot 未接入。用合成标记补验，不代表发生泄露。 [daemon/src/hub_api/one_shot.rs:181](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api/one_shot.rs#L181)–235；adapters/src/output.rs:9–35；hub/src/pr_gate.rs:3830–3856 |
| S4-C96 | 成立 | 启动日志不显示本地凭据，含显式要求打印的测试。 [daemon/src/main.rs:210](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/main.rs#L210),225–235,374；daemon/tests/cli_daemon_lifecycle.rs:93–145 |

## 权限、设备与 Mesh

| 追踪键 | 判定 | 证据与剩余条件 |
| - | - | - |
| R13 | 成立 | 路径组件、字面字符和改名两端都受校验；提示可再明确越界文件。 [core/src/scope.rs:69](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/scope.rs#L69)–145,240–290；core/src/stage.rs:233–242 |
| S5a-C07 | 成立 | 初次与重新占位做事务容量校验。 [core/src/runs.rs:98](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/runs.rs#L98)–118,832,968,1047 |
| S5a-C08 | 缺口 | 退额未解除因预算触发的阻塞；隔离 SQLite 对照，属 B2 修复与旧行为交叉。 [core/src/runs/reservation.rs:78](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-core/src/runs/reservation.rs#L78)–85；store/src/hub.rs:1122,1207–1214 |
| R01 | 成立 | 保留真实授权来源，派生建议不自动扩权。 [store/src/hub.rs:306](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/hub.rs#L306)–322,889–972,1175–1189；daemon/src/hub_api/tools.rs:645–683 |
| R33 | 成立 | 采纳建议和外来引用作为数据，保留来源及撤回。 [hub/src/evolution.rs:232](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/evolution.rs#L232)–264；hub/src/provider.rs:225–240；daemon/src/hub_api.rs:4251 |
| S3-C14 | 成立 | 同请求重放不再派发、不再扣费。S5a-C08 涉及不同请求。 [hub/src/triage.rs:184](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/triage.rs#L184)–224；core/src/runs.rs:716–750 |
| S4-C49 | 成立 | Gate 通知绑定 Run 所属 Hub 与项目。 [daemon/src/hub_api.rs:3437](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L3437),4466–4493 |
| R05 | 成立 | 身份和操作授权分离；真实配对设备待验。 [daemon/src/auth.rs:17](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/auth.rs#L17)–46；daemon/src/hub_api/http.rs:821–835,938–964 |
| S4-C02 | 成立 | 订阅、回放、失效时复核授权；实际设备重连待验。 [daemon/src/routes.rs:751](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/routes.rs#L751)–820；store/src/stage3.rs:516–561 |
| S4-C68 | 成立 | 配对地址与显式端口结构化验证。 [daemon/src/auth.rs:212](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/auth.rs#L212)–253 |
| R08 | 缺口 | 隔离心跳与身份、撤销不被迟到心跳恢复；真实对端身份还未接入。 [store/src/stage3.rs:710](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/stage3.rs#L710)–759；daemon/src/hub_api.rs:1565,1784–1830 |
| R09 | 成立 | 事务内绑定当前授权、撤销与占位；联机受 R08 阻挡。 [store/src/mesh_limits.rs:58](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/mesh_limits.rs#L58)–90；daemon/src/hub_api/http.rs:2472–2478,2594–2627 |
| S5a-C25 | 缺口 | 没有接收方批准不占位；生产授权来源未接入，不能算联机验收。 [daemon/src/hub_api/http.rs:2285](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api/http.rs#L2285),2444–2447,2542–2547,2587–2591 |

## Hub、记忆、续接和圆桌

| 追踪键 | 判定 | 证据与剩余条件 |
| - | - | - |
| S5a-C04 | 成立 | 在同事务核对新旧范围和来源，保留确认保护。 [store/src/memory.rs:271](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/memory.rs#L271)–289,335–369；daemon/src/hub_api/tools.rs:621–627 |
| S5a-C40 | 成立 | 重用相同键时核对正文、来源、元数据及投递语义。 [store/src/hub.rs:379](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/hub.rs#L379)–418,1620–1705 |
| S3-C43 | 成立 | 只有收到一致的结束证据才释放答复和工具调用。 [hub/src/api_provider.rs:340](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/api_provider.rs#L340)–382,424–479；daemon/src/hub_api.rs:4303–4306 |
| S3-C20 | 成立 | 配置相同时默认模型选择稳定；不能代替冻结席位使用的实际模型。 [hub/src/api_provider.rs:143](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/api_provider.rs#L143)–151,945–987 |
| S4-C21 | 成立 | 停服先封闭准入再取消和排空；永久未确认另归进程组。 [daemon/src/hub_api.rs:3923](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L3923)–3985；daemon/src/hub_api/shutdown_tests.rs:44,154 |
| S3-C02 | 成立 | 圆桌恢复前核对项目、Hub 与工单，拒绝跨项目。 [store/src/stage2.rs:594](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-store/src/stage2.rs#L594)–620,883–941；daemon/src/hub_api/tests.rs:4731 |
| S3-C21 | 待真机 | 续接刷新、清空与模型切换已有离线证据；需原生确认不会错用或重复注入。 [hub/src/cli_provider.rs:317](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/cli_provider.rs#L317)–353,661–665,1563–1600 |
| S3-C10 | 缺口 | 整轮已调用工具仍可能被当作未启动而重排。bce0ed0 又引入 DSH 的相反分类：启动前拒绝可能失去自动重试资格。重排确定，重复副作用未现场验证。 [hub/src/api_provider.rs:153](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/api_provider.rs#L153)–159；daemon/src/hub_api.rs:4105–4113,4296–4306；store/src/hub.rs:793–823 |
| S3-C04 | 缺口 | 恢复时同厂商不同档案可能串席；应冻结有效档案、模型与强度，不能只记 default。 [daemon/src/hub_api.rs:1915](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/hub_api.rs#L1915)–1920,1988–2009；hub/src/council/replay.rs:51–61,230–243 |
| R36 | 缺口 | 部分写入可卡住重启和新版本；旧库来源不明的残留应提示，不应擅删。 [hub/src/evolution/skills.rs:59](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/evolution/skills.rs#L59)–85,163–165,266–272,336–341；store/src/stage4.rs:154–160 |

## 通知、安装、隐私与打包

| 追踪键 | 判定 | 证据与剩余条件 |
| - | - | - |
| S3-C05 | 缺口 | 运行时限制有效；保存仍通过坏主题，通知自测遇首错停止。连接层私网条件尚未证明，没有实际外发证据。 [hub/src/notify.rs:84](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/crates/polyclave-hub/src/notify.rs#L84)–101,119–158,255–260；daemon/src/hub_api/http.rs:1979–2024 |
| R70 | 缺口 | 防覆盖和保守拒写成立；相同配置重装跳过归属及撤销校验，可能报成功却无法认证。 [daemon/src/setup.rs:349](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/setup.rs#L349)–359,437–469,548–571,596–608；daemon/tests/setup_preservation.rs:159–169 |
| S4-C37 | 成立 | Git 取数失败时拒绝放行；与 S4-C73 共享 13 项实跑。 [scripts/privacy-scan.sh:31](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/scripts/privacy-scan.sh#L31)–40,74–119 |
| S4-C73 | 成立 | 检查原始字节、提交元数据和非常规路径；不等于 OCR 或递归解包。 [scripts/privacy-scan.sh:74](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/scripts/privacy-scan.sh#L74)–151 |
| S4-C89 | 成立 | 任一必查失败均阻断，4 项隔离测试通过，含 10 种单项失败条件。 [scripts/lead/gate.sh:11](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/scripts/lead/gate.sh#L11)–31,37–79 |
| S4-C88 | 成立 | MCP 等待和终态契约相符；6 项替身测试通过，不是实机 daemon。 [scripts/lead/wait.sh:33](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/scripts/lead/wait.sh#L33)–43,63–101,107–137；daemon/src/lead_mcp_tools.rs:874–955 |
| S4-C61 | 成立 | 正式版不依赖 cwd；缺资源返回 503 且 API 可用，不涵盖缺失下级模块的原生安装验收。 [daemon/src/routes.rs:70](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/bins/polyclaved/src/routes.rs#L70)–98,145–194,1352–1461 |
| S6-C17 | 成立 | 核对最终资源与构建收据，5 项验证脚本通过；未跑原生 Tauri 安装包。 [apps/polyclave-app/src-tauri/build.rs:19](https://github.com/DustNonStar/polyclave/blob/ff32a8d1227ff152f9dafa2620abcb7006245846/apps/polyclave-app/src-tauri/build.rs#L19)–47；apps/polyclave-app/ui/artifact.mjs:43–63 |
