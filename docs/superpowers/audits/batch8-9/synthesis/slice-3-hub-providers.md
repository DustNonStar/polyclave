# 切片 3 · Hub 厂商接入、会话恢复与辅助工具

**五份报告均为 REQUEST CHANGES。** 建议首先修复 Council 的授权来源与恢复归属，再统一流式错误的脱敏。即使准备暂停 Council，旧记录的访问和历史来源仍需处理。

依照[方案 §7](../../../plans/2026-12-09-batch8-9-full-audit.md#L237)，以 `b33f4cd` 为代码基线，定向核对[原始报告](../slice-3-hub-providers/)所指路径。[JSON](slice-3-hub-providers.json) 保留所有证据位置、原始分级、双向索引和验收建议。下表 Cxx 对应 S3-Cxx。

| 原始编号 | 汇总记录 | P0 | P1 | P2 | Cut 评估 | 驳回 |
|---:|---:|---:|---:|---:|---:|---:|
| 103 | 63 | 3 | 18 | 25 | 16 | 1 |

42 项确认，17 项部分确认，3 项待真机，1 项驳回。等级统计排除驳回项。按机制与位置拆分，相关模型每项只计一次，票数仅表示报告提及，不代表同意全部后果或等级。确认仅限所列代码行为。Cut 包括建议保留的项目，行数为局部估计，不能相加。

## P0 证据与处理顺序

1. **C01 提案来源。** Council 输出可进入原本代表用户意图的链路，导致模型内容被当作建票依据。先隔离自动来源，再处理旧数据，保持用户明确确认可用。
2. **C02 跨项目恢复。** 仅 Codex 报告。当前项目准入无法替代旧记录归属检查。两条返回路径都应先做校验，再处理 C04 的配置一致性。
3. **C03 流式错误。** 代码可追至持久化入口。以可能泄露凭据定级，尚无真实密钥泄漏证据。C22 的常规事件另行核验。

## Batch 9 与跨片衔接

- 先冻结席位和模型配置，再把重放、确认位置与提示刷新归入会话层。C04、C10、C20–21。
- 统一进程监督、诊断排空与终止，厂商适配器只负责协议、能力和错误分类。C06–09、C28、C40–43。
- 议程 #22 常驻只读 manager 独立管理目录和工具。一次性盲审只共享监督逻辑，不继承历史和句柄。C27–30、S2-C39。

- 额度与可恢复拒绝分别并入 S1-C06、S1-C03，独立审查隔离接续 S2-C39。C18 交适配器切片 5b。跨片不重复计数。

## P0

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C01](../../../../../crates/polyclave-hub/src/council.rs#L529) | **Council 提案获得用户来源** · 确认 | agreed-2/5<br>codex F1、agy F1 | 自动排队的模型提案经 hub_enqueue 写成 user，可成为建票授权依据。确认的是来源混淆，未证明能绕过 R1 合并。 | 改存带来源的 host observation，复查历史自动项。HTTP、MCP 都应拒绝提案单独授权，保留真实用户确认。  |
| [C02](../../../../../crates/polyclave-hub/src/council.rs#L310) | **恢复 Council 未绑定原项目和票据** · 确认 | agreed-1/5 · single-source<br>codex F2 | 入口校验当前项目和可选票据，按 ID 读取旧记录后未比对归属。终态可提前返回，运行态可混用新参数。 | 按项目、票据和 ID 联合加载。双项目交叉恢复分别验证终态无返回、运行态无调用。  |
| [C03](../../../../../crates/polyclave-hub/src/api_provider.rs#L239) | **流式错误详情可能持久化凭据** · 确认 | agreed-3/5<br>codex F3、minimax F4、agy F13 | HTTP 错误显式过滤密钥，SSE 摘要传 None。与 M4 的下游判断相反，错误可经 Display 进入 host 消息和 change_log。是否实际回显取决于上游。 | 在解码后统一脱敏，错误持久化只允许安全字段。用合成标记覆盖分片、转义、消息、事件和数据库。  |

## P1 与一条驳回记录

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C04](../../../../../crates/polyclave-hub/src/council.rs#L59) | **续跑输入未冻结** · 确认 | agreed-1/5 · single-source<br>codex F2 | 输入哈希未完整覆盖 effort，运行中可重新使用调用参数。同一归属内也会产生执行差异。 | 存不可变席位快照，恢复只读快照，修改 effort 后应拒绝或新建。  |
| [C05](../../../../../crates/polyclave-hub/src/notify.rs#L58) | **通知最终地址未经同等校验** · 确认 | agreed-3/5<br>agy F2、codex F4、claude F6 | 先验证 endpoint 再做通用 URL join。保留 Agy 原 P0，但已见载荷限于通知元数据，尚无会话正文、密钥泄漏或鉴权绕过证据。 | 将 topic 限为单段并复核最终目标、解析地址与重定向。离线替身断言非法目标零投递。  |
| [C06](../../../../../crates/polyclave-hub/src/cli_provider.rs#L842) | **首行前的静默可能一直延续** · 部分确认 | agreed-2/5<br>agy F3、codex F6 | 首行后才建基线，已有 helper 可反复刷新计时。未证明所有 CPU 判断无效。 | 从启动建立基线，区分存活和进展。验证静止 helper 能结束，CPU、MCP 或真实子任务活跃时继续。  |
| [C07](../../../../../crates/polyclave-hub/src/cli_provider.rs#L727) | **stdout 结束后仍可无限等待** · 确认 | agreed-1/5 · single-source<br>dsh F5 | 读循环退出后 wait 和 stderr 收尾缺少同等监控。 | 监控覆盖进程退出及回收。用关闭 stdout 后仍存活的包装进程验证取消与清理。  |
| [C08](../../../../../crates/polyclave-hub/src/cli_provider.rs#L682) | **诊断缓存上限关闭管道** · 确认 | agreed-4/5<br>codex F7、claude F4、agy F4、minimax F1 | take 读满 64 KiB 后关闭唯一读端。各 CLI 是否因此异常退出需实测。 | 有界留存并持续排空。跨平台假进程超限后仍应返回最终响应，诊断保持限长并脱敏。  |
| [C09](../../../../../crates/polyclave-hub/src/cli_provider.rs#L1257) | **额度耗尽缺少可恢复交接** · 部分确认 | agreed-5/5<br>codex F5、agy F9、claude F5、dsh F4、minimax F2 | CLI 多归入 Transport，HTTP 保留状态码，但无统一额度类别和持久交接。与 S1-C06 合并排期。 | 区分限流、余额、认证和断网。用录制样本验证保留原任务、重试窗口和人工选择，禁止静默换厂商。  |
| [C10](../../../../../crates/polyclave-core/src/recovery.rs#L40) | **崩溃恢复过早确认输入** · 部分确认 | agreed-2/5<br>codex F8、agy F11 | 释放后 host_lost 可依据已有句柄推进确认。句柄不能证明本次输入已被消费，历史仍在。 | 分开记录发出和确认，未知状态从历史重建。覆盖释放前、释放后和新句柄落库前中断，避免重复执行。  |
| [C11](../../../../../crates/polyclave-hub/src/cli_provider.rs#L344) | **成功重建后仍永久保留旧 ID** · 驳回 | agreed-1/5 · single-source<br>agy F11 | 临时记录冲突时确实忽略插入，但完成事务会更新句柄和确认位置，推翻成功后永久丢失的结论。 | 保留完成事务和缺失线程重建测试，完成前风险归 C10。  |
| [C12](../../../../../crates/polyclave-hub/src/evolution.rs#L91) | **Teach-Once 数据库与文件不同步** · 确认 | agreed-1/5 · single-source<br>codex F9 | 更新和回滚先提交数据，再用 create_new 写文件。已有文件或中途失败会使生效版本不一致。 | 分阶段发布并持久记录待同步状态。重复更新、回滚、写入失败后重启应能收敛。  |
| [C13](../../../../../crates/polyclave-hub/src/triage.rs#L178) | **派工拒绝原因丢失** · 确认 | agreed-4/5<br>agy F8、codex F10、claude F3、dsh F2 | 除 Refused 外多种错误降为 Policy，缺基线、忙碌等无法指导恢复。关联 S1-C03。 | 保持有类型的安全原因和可重试标记，逐项断言 HTTP 与工具返回。  |
| [C14](../../../../../crates/polyclave-store/src/hub.rs#L684) | **最终准入后的重试被拒** · 确认 | agreed-1/5 · single-source<br>codex F11 | 票据额度或状态检查先于已准入请求的幂等查询。 | 验证归属与请求内容后先查已准入结果。末次配额下重复调用返回同一 Run，异参拒绝。  |
| [C15](../../../../../crates/polyclave-hub/src/publish_origin.rs#L117) | **非 ASCII 仓库路径可触发 panic** · 确认 | agreed-2/5<br>codex F13、dsh F1 | slug 校验前按字节切片，边界可能落在多字节字符中。 | 先验证或使用安全后缀操作。测试多字节路径返回受控结果并保留原合法路径。  |
| [C16](../../../../../crates/polyclave-hub/src/repo_tools.rs#L83) | **私钥标记导致源码误拒** · 确认 | agreed-3/5<br>codex F12、agy F6、claude F12 | 单个尾部字面量即可拒绝读取或差异，含保护逻辑自身。 | 区分孤立源码标记与敏感内容，对不确定内容继续拒绝。正反样本覆盖读取、搜索和 diff。  |
| [C17](../../../../../crates/polyclave-hub/src/repo_tools.rs#L12) | **搜索结果不完整却无提示** · 确认 | agreed-4/5<br>codex F14、agy F14、claude F2、minimax F7 | 列表仅前 500 条，搜索复用列表且最多 100 个匹配，跳过文件未充分披露。 | 返回稳定游标、跳过原因和完整性。用第 501 个文件及第 101 个匹配验证。  |
| [C18](../../../../../crates/polyclave-adapters/src/mcp.rs#L222) | **Worker 结果上限超过请求上限** · 确认 | agreed-1/5 · single-source<br>claude F23 | submit_result 允许 128 KiB，整个 MCP 信封受 65536 字节限制，合法结果可能先收到 413。交 5b。 | 统一按编码后信封计量或支持分段，真实入口验证临界值及转义开销。  |
| [C19](../../../../../crates/polyclave-hub/src/repo_tools.rs#L220) | **manager 可见工具与访问范围不符** · 部分确认 | agreed-1/5 · single-source<br>agy F5 | get_run 列出 manager，仍要求匹配 Hub 会话。可见性与可用性有落差，不能推导出跨会话授权。 | 按上下文发布工具清单，分别验证同项目合法访问与跨项目拒绝。  |
| [C20](../../../../../crates/polyclave-hub/src/api_provider.rs#L54) | **默认 API 模型不稳定** · 部分确认 | agreed-4/5<br>agy F7、codex F15、minimax F3、claude F7 | 常规切换有校验。兼容 API 的 Council 席位省略模型时可传 default，多模型集合首项无序。M4 的全路径不可达判断过宽。 | 配置显式默认值并持久化解析结果。两种加载顺序下重启与恢复应选同一模型。  |
| [C21](../../../../../crates/polyclave-hub/src/cli_provider.rs#L292) | **续接时提示是否仍生效** · 待真机 | agreed-4/5<br>claude F1、minimax F8、codex F19、agy F12 | 有句柄时跳过完整 assemble，Claude 续接未重发 system prompt。API 会重新组装，原生会话是否保留旧指令未知。 | macOS 与 Windows 的各厂商隔离会话中比较首轮、续接、修改指令及重建后的有效提示，确认最新策略生效且不重复注入。  |

## P2

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C22](../../../../../crates/polyclave-hub/src/api_provider.rs#L360) | **事件流过滤边界不一致** · 部分确认 | agreed-1/5 · single-source<br>codex F3 | 文本、推理及工具参数可能跨帧，原始行过滤无法证明解码结果安全。 | 用分片标记检查最终事件与日志，按字段限定可见内容。  |
| [C23](../../../../../crates/polyclave-hub/src/notify.rs#L193) | **投递失败仍推进游标** · 确认 | agreed-3/5<br>agy F16、minimax F6、codex F18 | 逐通道串行发送，仅记成功数，失败不重试。原 attention 记录仍在。 | 按通道记录结果并限次重试，验证坏通道不阻塞健康通道且成功项不重复。  |
| [C24](../../../../../crates/polyclave-hub/src/cli_provider.rs#L1114) | **流量上限计入工具回显** · 确认 | agreed-2/5<br>claude F11、agy F14 | 累计 4 MiB 限额可在最终答复前耗尽。 | 区分帧、诊断和答复预算，保留总资源上限，测试大回显的明确终止原因。  |
| [C25](../../../../../crates/polyclave-hub/src/provider.rs#L150) | **消息来源在提示中变弱** · 确认 | agreed-3/5<br>codex F19、agy F12、claude F10 | 仅部分元数据触发观察标识，其他 host 内容可能显示为 User，系统摘要另有高优先级。 | 使用独立角色和数据边界，含伪造角色文本的历史重放仍保留原始来源。  |
| [C26](../../../../../crates/polyclave-hub/src/triage.rs#L168) | **授权范围与任务正文混排** · 部分确认 | agreed-1/5 · single-source<br>minimax F18 | under_mandate 拼入 JSON 和自由文本。未发现仅靠该字符串改变宿主授权。 | 分字段渲染，验证任务文本不能改写授权及派工校验。  |
| [C27](../../../../../crates/polyclave-hub/src/cli_provider.rs#L581) | **原生工具隔离需要真机验收** · 待真机 | agreed-1/5 · single-source<br>claude F9 | 普通 Hub 与一次性审查的工作目录、MCP 和原生工具限制不同。AGY 一次性路径使用 DenyAll，其他厂商也有单独限制。关联 S2-C39。 | 在隔离测试项目逐厂商记录实际可见工具和可读范围，检查盲审不共享 manager 历史、写入受拒且不遗留会话。  |
| [C28](../../../../../crates/polyclave-hub/src/cli_provider.rs#L292) | **会话与厂商传输耦合** · 确认 | agreed-4/5<br>codex F27、agy F15、dsh F13、claude F14 | 会话策略、进程监督和各厂商协议交织，单次审查另有启动逻辑。 | 拆出会话重放、监督、协议适配。以同一假进程回归普通、重建及独立盲审三条路径。  |
| [C29](../../../../../docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md#L95) | **Batch 9 计划锚点已过时** · 确认 | agreed-3/5<br>dsh F12、claude F14、minimax F11 | CLI_TIMEOUT 已不存在，工具入口移动。manager 角色、独立 scratch 与 effort 仍需逐入口落实。 | 按现有符号重新定位计划，建立席位、工具、静默处理和恢复验收矩阵。  |
| [C30](../../../../../crates/polyclave-hub/src/cli_provider.rs#L22) | **工具清单重复维护** · 确认 | agreed-1/5 · single-source<br>agy F15 | CLI 声明与服务端注册分处两地。 | 从同一能力表派生并按角色过滤，断言注册集合与实际可用工具一致。  |
| [C31](../../../../../crates/polyclave-hub/src/evolution.rs#L91) | **技能投影的冲突与残留** · 部分确认 | agreed-1/5 · single-source<br>codex F9 | 名称规范化及逐个写入缺少完整集合对账，冲突或删除时可能部分同步。 | 预检重名，清单只回收可证明由系统生成的文件，验证无关文件保留。  |
| [C32](../../../../../bins/polyclaved/src/hub_api.rs#L3835) | **API 工具失败不可区分** · 确认 | agreed-3/5<br>dsh F2、claude F13、minimax F10 | 工具多类错误返回同一文案，不能据此推断所有 HTTP 或 CLI 也丢失错误类型。 | 提供安全错误码和下一步提示，验证越权请求不暴露内部路径。  |
| [C33](../../../../../bins/polyclaved/src/hub_api.rs#L3789) | **工具循环耗尽仅返回 Limit** · 确认 | agreed-1/5 · single-source<br>minimax F10 | 八轮上限没有携带阶段与恢复信息。 | 保留上限，记录最后完成步骤及剩余工作，验证边界轮次不会重复副作用。  |
| [C34](../../../../../crates/polyclave-hub/src/repo_tools.rs#L83) | **小片段读取受整文件限制** · 确认 | agreed-2/5<br>agy F14、codex F14 | 256 KiB 门槛先于切片，合法小窗口也会失败。 | 提供受限范围读取和明确拒绝原因，保持敏感内容防护。  |
| [C35](../../../../../crates/polyclave-hub/src/repo_tools.rs#L272) | **Run 报告截断后无续页** · 确认 | agreed-3/5<br>dsh F3、codex F14、agy F14 | 32 KiB 处有截断标记，缺少获取余文的入口。 | 绑定 Run 与内容版本分页，验证多字节边界和范围授权。  |
| [C36](../../../../../crates/polyclave-core/src/mirror.rs#L1314) | **镜像文件列表边界不精确** · 确认 | agreed-1/5 · single-source<br>codex F14 | 恰好 100 个文件与仍有后续记录难区分。 | 多读一条判断是否还有下一页，覆盖 99、100、101。  |
| [C37](../../../../../crates/polyclave-hub/src/local_git.rs#L65) | **Git 输出截断破坏记录完整性** · 部分确认 | agreed-2/5<br>codex F14、agy F14 | 限长可能切开记录或字符，调用方不能可靠判定缺失范围。 | 按完整记录截断并标注省略量，覆盖多字节文件名和大 diff。  |
| [C38](../../../../../crates/polyclave-hub/src/local_git.rs#L34) | **Git 子进程异常收尾** · 确认 | agreed-1/5 · single-source<br>minimax F16 | 读取错误可提前返回，等待无明确期限。 | 所有退出路径回收子进程并限制等待，验证读失败与取消。  |
| [C39](../../../../../crates/polyclave-hub/src/evolution.rs#L164) | **脱敏重复扫描后缀** · 部分确认 | agreed-1/5 · single-source<br>agy F14 | 多次搜索剩余输入存在额外开销，未实测延迟。 | 保留脱敏测试并测长输入增长率，按测量决定是否单遍扫描。  |
| [C40](../../../../../crates/polyclave-hub/src/api_provider.rs#L158) | **推理强度未统一传递** · 确认 | agreed-3/5<br>codex F15、claude F8、agy F13 | API 请求未编码 effort，CLI 支持程度各异。 | 按模型能力显式应用或提示不支持，检查实际出站参数。  |
| [C41](../../../../../crates/polyclave-hub/src/cli_provider.rs#L1380) | **用量计数口径不完整** · 部分确认 | agreed-1/5 · single-source<br>agy F9 | 缓存 token 与厂商计数字段处理不统一，缺值不能视为零。 | 用边界整数、缓存及缺字段样本验证计量与溢出处理。  |
| [C42](../../../../../crates/polyclave-hub/src/api_provider.rs#L121) | **API 固定时限与进展脱节** · 确认 | agreed-3/5<br>agy F13、claude F8、codex F16 | 总计 300 秒、读取 60 秒，即使有进展仍受总时限约束。 | 区分静默与总预算并暴露终止原因，模拟慢速活动和完全停滞。  |
| [C43](../../../../../crates/polyclave-hub/src/api_provider.rs#L200) | **流结束与答案完整性混同** · 部分确认 | agreed-1/5 · single-source<br>codex F16 | 收到 DONE 也可能是 length 或过滤终止，不能保证答复完整。 | 单独处理完成原因，覆盖正常、截断、过滤与缺失终帧。  |
| [C44](../../../../../crates/polyclave-hub/src/usage.rs#L146) | **用量探测阻塞并缓存空值** · 确认 | agreed-2/5<br>agy F10、minimax F9 | 锁跨探测持有，超时约 6 秒后空值可缓存 60 秒。按需刷新，并非定时启动。 | 按账号合并请求并保留上次成功时间，验证慢探测不阻塞其他账号。  |
| [C45](../../../../../crates/polyclave-hub/src/usage.rs#L43) | **超额值与未知值混同** · 部分确认 | agreed-1/5 · single-source<br>agy F10 | 超过 100 的值被拒，是否代表真实超额取决于字段定义。 | 保留非法值拒绝，另设有依据的超额字段并测试边界。  |
| [C46](../../../../../crates/polyclave-hub/src/usage.rs#L150) | **额度命令能力和账户归属** · 待真机 | agreed-4/5<br>codex F17、dsh F11、claude F21、agy F10 | 三种探测继承宿主环境与目录。没有实证说明各版本都支持或都不支持 usage --json。 | 授权测试环境按厂商版本核对支持性、账号和时间戳，使用最小环境，失败显示未知并保留有效探测。  |
| [C47](../../../../../docs/superpowers/audits/batch8-9/fact-pack.md#L43) | **事实包生产行数及表数失准** · 确认 | agreed-1/5 · single-source<br>minimax F12 | 首个测试标记后还有生产解析逻辑，931 不是完整生产行数。§5 初始建表数也未涵盖迁移。 | 按条件编译块统计并对照迁移后 schema，更新后续拆分估算。  |

## Cut 可达性与保留边界

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C48](../../../../../crates/polyclave-hub/src/council.rs#L300) | **暂停 Council 新执行** · 确认 | agreed-5/5<br>claude F15、agy F17、minimax F17、dsh F9、codex F20 | 决策 29 后仍有 HTTP、MCP、存储与界面调用，不能按死代码整删。HTTP 直接调 store，包装函数可单查。 | 先处理 C01–04，经作者确认再停写，保留历史读取和独立盲审席位。 约 250 行执行段，跨层另计 |
| [C49](../../../../../crates/polyclave-hub/src/evolution.rs#L28) | **暂停蒸馏和社区占位流程** · 确认 | agreed-4/5<br>claude F16、agy F18、codex F21、minimax F14 | 周调度与手动入口可达，手动入口未共用待处理检查，计数按全局创建时间。 | 经确认停调度与空载荷，保留脱敏、向量、技能和既有数据。验证读取仍可用。 约 190 行，含共享调用需拆分 |
| [C50](../../../../../crates/polyclave-hub/src/triage.rs#L41) | **收窄推断准入** · 确认 | agreed-5/5<br>agy F19、dsh F6、claude F17、minimax F5、codex F22 | inferred 包装仅见测试，观察器仍调用 inference_verdict 且传 false。 | 只移除无调用包装或隔离到测试，保留显式准入、机器人过滤与拒绝默认值。 约 13 行包装 |
| [C51](../../../../../crates/polyclave-hub/src/curation.rs#L11) | **保留纠正与策展权限** · 部分确认 | agreed-2/5<br>agy F19、codex F23 | 权限判断仍有用途，未证实可整体移除。 | 仅考虑合并重复错误映射，回归未授权纠正与合法操作。 整体可删 0 行 |
| [C52](../../../../../crates/polyclave-hub/src/routing.rs#L7) | **简化固定路由** · 确认 | agreed-5/5<br>dsh F10、codex F24、claude F20、agy F19、minimax F15 | 四个参数未参与选择，仍使用 hub_session_id。两处均为生产调用。 | 保留回退到 Hub 的语义，收窄签名并验证两处升级路径。 约 4–10 行 |
| [C53](../../../../../crates/polyclave-hub/src/cli_provider.rs#L396) | **移除 ClaimedCliProvider** · 确认 | agreed-3/5<br>codex F25、agy F20、claude F18 | 未发现生产调用，公开符号仍需检查外部消费者。 | 核对导出后移除封装，保留实际 claim 与恢复流程。 约 55 行 |
| [C54](../../../../../crates/polyclave-hub/src/cli_provider.rs#L47) | **退役旧 AGY print 分支** · 确认 | agreed-5/5<br>codex F25、agy F21、claude F19、dsh F7、minimax F13 | 旧参数构造仅测试覆盖，生产走独立会话路径。 | 迁移测试到实际启动参数再收窄旧分支，保持隔离断言。 约 40 行 |
| [C55](../../../../../crates/polyclave-hub/src/cli_provider.rs#L317) | **隔离测试专用 reply 包装** · 确认 | agreed-1/5 · single-source<br>claude F19 | 便捷包装只见测试调用。 | 先查公共 API 使用者，再限定测试可见性，保持真实回复路径。 约 10 行 |
| [C56](../../../../../crates/polyclave-hub/src/api_provider.rs#L83) | **移除未用 fixture 参数** · 确认 | agreed-5/5<br>agy F22、claude F22、dsh F8、minimax F16、codex F26 | 构造参数未读，调用点仍传值。 | 同步清理签名与调用者，回归凭据校验。 约 1 行加调用点 |
| [C57](../../../../../crates/polyclave-hub/src/api_provider.rs#L21) | **保留凭据测试替身边界** · 部分确认 | agreed-2/5<br>dsh F8、minimax F16 | 生产实现少，但存在 FakeCredential，不能据此认定抽象无用。 | 有等价替身注入方案后再评估，保留失败与脱敏测试。 当前 0 行 |
| [C58](../../../../../crates/polyclave-hub/src/usage.rs#L239) | **简化用量绑定校验** · 确认 | agreed-2/5<br>agy F22、codex F26 | 临时构造 provider 后丢弃，绑定检查仍有意义。 | 提取共享校验并验证无效配置仍拒绝。 约 5 行 |
| [C59](../../../../../crates/polyclave-hub/src/evolution.rs#L20) | **收窄本地 embedding 转发** · 确认 | agreed-2/5<br>claude F22、minimax F16 | 薄包装仅见测试调用，收益有限。 | 确认导出兼容并测试相同向量后内联。 约 3 行 |
| [C60](../../../../../crates/polyclave-hub/src/notify.rs#L22) | **通知计数字段暂留** · 部分确认 | agreed-1/5 · single-source<br>minimax F16 | 生产传 1，但测试保护计数语义。 | 保留序列化兼容和现有断言，先确认聚合需求。 当前 0 行 |
| [C61](../../../../../crates/polyclave-hub/src/local_git.rs#L243) | **核对 Git 统计参数冗余** · 部分确认 | agreed-2/5<br>claude F22、agy F22 | stat 与 numstat 并用，输出兼容性需验证。 | 比对重命名、二进制与空变更的解析后再删参数。 约 1 行 |
| [C62](../../../../../crates/polyclave-hub/src/cli_provider.rs#L2659) | **清理过时存活测试名称** · 确认 | agreed-1/5 · single-source<br>claude F22 | 名称写流式，实际测静默，Task 编号注释也已过时。 | 改名并更新注释，保留全部断言和执行条件。 0 行，仅改名 |
| [C63](../../../../../crates/polyclave-hub/src/cli_provider.rs#L641) | **合并临时文件清理逻辑** · 确认 | agreed-1/5 · single-source<br>claude F22 | 两处删除同一组三种临时文件，生命周期入口不同。 | 提取幂等函数，保留两个调用时机，回归取消、失败和正常完成。 约 3 行 |

## 核验范围

- M4 索引的 32 个数字位置均命中引用对象（32/32）。范围按一处计，F2 仅列文件、F12 的 §5 非行号，均不计分。位置准确不保证可达性判断正确，见 C03、C20、C52。
- 代码与基线的 crates、bins 一致。离线测试覆盖缺失线程重建、释放后中断、静默存活和探测超时。未模拟真实额度耗尽、真实厂商对断管的反应或线上泄漏。切片外只追相关调用，未通读 UI 和全部测试。各模型未读范围见原报告 Not Checked，未列明不视为已审无问题。
- 下列命令用于复跑已通过的离线基线。真机验收仍需逐项完成右列检查。

| 编号 | 归属 | 基线命令 | 真机验收 |
|---|---|---|---|
| S3-C21 | Hub · 原生续接 | `cargo test --offline --locked -p polyclave-hub switch_provider_replays_only_the_gap_and_missing_thread_rebuilds_without_new_input` | macOS 与 Windows 的各厂商隔离会话中比较首轮、续接、修改指令及重建后的有效提示，确认最新策略生效且不重复注入。 |
| S3-C27 | 5b · 厂商隔离 | `cargo test --offline --locked -p polyclaved one_shot_cli_args_passes_reasoning_effort_for_codex_and_claude` | 在隔离测试项目逐厂商记录实际可见工具和可读范围，检查盲审不共享 manager 历史、写入受拒且不遗留会话。 |
| S3-C46 | Hub · 用量探测 | `cargo test --offline --locked -p polyclave-hub timeout_is_fail_soft` | 授权测试环境按厂商版本核对支持性、账号和时间戳，使用最小环境，失败显示未知并保留有效探测。 |
