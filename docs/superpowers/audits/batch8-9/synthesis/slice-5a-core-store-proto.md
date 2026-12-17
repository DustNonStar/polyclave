# 切片 5a · Core、Store、Proto 与恢复

五份报告中四份要求修改，DSH 为 APPROVE WITH NITS。优先保护工作成果、Attempt 边界与旧库迁移。C01、C02 来自单一模型，均可从现有写入顺序和判定条件核对。

**C03 迁移补证。** 在内存 SQLite 构造不含新厂商但已有只读字段的模拟表，插入只读值 1，执行 writer.rs 原始重建 SQL。读取结果为 `no such column: review_only`，再执行 attempts.rs 的补列 SQL 后读到 0。按可丢失已存标志升为 P0。现有补列测试通过，但没有覆盖这两个步骤的组合。未使用用户数据库，也未证明历史安装中这种组合的占比。

**裁决边界。** C04、C05 分别涉及受保护记忆与路径授权。C06 的配置差异已确认，未重新执行外部钩子。C16 只衡量 Store 侧交接缺口，完整撤销风险仍按 S4-C02 的 P0 跟踪。C28 的人工处置和 R1 认证应分别呈现。C58 待 Windows 验证。

按[方案 §7](../../../plans/2026-12-09-batch8-9-full-audit.md#L237) 对照 `b33f4cd` 和[五份原报告](../slice-5a-core-store-proto/)。[JSON](./slice-5a-core-store-proto.json) 包含原始等级、来源、源码位置与双向索引。Cxx 为 S5a-Cxx。

| 原始编号 | 汇总记录 | P0 | P1 | P2 | Cut 评估 |
|---:|---:|---:|---:|---:|---:|
| 122 | 78 | 6 | 27 | 35 | 10 |

确认 53 项，部分确认 24 项，待真机 1 项，驳回 0 项。等级不计驳回项。同一模型每项只计一次，提及数不代表同意等级。确认仅针对证据列的行为，跨片重叠按机制合并。Cut 是评估，含保留意见，行数不能直接累加。

## 交接与 Batch 9

- 将 Run 准入、代际切换和结算各自保留在原子边界内。C02、C07–13、C36。
- 统一 Store 迁移，核对灾备与旧库，OS 探测由上层注入。C03、C43–50、C63–64。
- 议程 #22 先处理 manager 身份、输入确认、记忆来源和删除互斥。C04、C18、C21–24、C65。

## P0

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C01](../../../../../crates/polyclave-core/src/worktree.rs#L63) | **缓存清扫缺所有权证明** · 确认 | agreed-1/5 · single-source<br>codex F1 | 现有检查保护工作树边界及活动任务，仍按目录名认定缓存。失败、中断或超时闲置的工作树可能含唯一未提交成果。 | 只清扫由宿主登记的可再生产物。混合受跟踪、未跟踪及待裁决内容，验证跨重启均保留。  |
| [C02](../../../../../crates/polyclave-core/src/runner.rs#L469) | **终结失败后过早排除旧写入者** · 确认 | agreed-1/5 · single-source<br>codex F2 | 异常收尾先删放行标记，再把写入者记为已排除和 Attempt 记为中断，聊天可能复用旧代。 | 先持久化不确定状态，只有明确排除写入者才可复用。分别在放行、收尾和重启间注入失败。  |
| [C03](../../../../../crates/polyclave-store/src/writer.rs#L146) | **旧库重建丢失只读标志** · 确认 | agreed-4/5<br>agy F4、codex F3、claude F3、minimax F1 | 先补 review_only 再重建 runs，重建遗漏该列。内存 SQLite 复跑实际 SQL 后字段消失，重新补列将 1 变为 0。涉及旧厂商表定义。 | 显式复制该列并校验迁移后结构。旧库含两种标志，首次及二次打开都要保值。  |
| [C04](../../../../../crates/polyclave-store/src/memory.rs#L230) | **替换记忆未复核被替换项** · 确认 | agreed-1/5 · single-source<br>agy F2 | 确认要求只检查新候选，旧记录仅校验范围、类型和状态。Hub 可调用替换，存在绕过原确认边界的风险。 | 同事务校验新旧双方的来源与授权。受保护项由用户确认，普通同项目替换仍可用。  |
| [C05](../../../../../crates/polyclave-core/src/scope.rs#L214) | **路径规则未严格按组件匹配** · 确认 | agreed-2/5<br>agy F3、codex F24 | 双星目录分支可在组件中途结束，宿主暂存与审查依赖该匹配结果。按票据范围授权风险定级，未证明错误完成。 | 按路径段处理目录通配，覆盖根、嵌套、相似文件名和多字节名，暂存与复核共用用例。  |
| [C06](../../../../../crates/polyclave-core/src/mirror.rs#L107) | **独立 Git 辅助路径缺少隔离配置** · 部分确认 | agreed-4/5<br>agy F1、claude F2、minimax F26、dsh C4 | 部分静态辅助函数新建管理器，钩子目录为空，未继承常规隔离配置。报告所述外部执行效果未在本轮重放。 | 复用受控管理器，隔离目录有效性作为前置条件。只读检查所有路径的配置一致性。  |

## P1

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C07](../../../../../crates/polyclave-core/src/runs.rs#L709) | **再激活路径未统一执行并发上限** · 确认 | agreed-1/5 · single-source<br>codex F4 | 新建检查容量，聊天、重试与修订可复用不同状态转换。接 S4-C31。 | 在非活动转活动的写事务核对容量，验证最后一个名额、同请求重放及失败回滚。  |
| [C08](../../../../../crates/polyclave-core/src/runner.rs#L356) | **准入后调度失败可能滞留** · 部分确认 | agreed-1/5 · single-source<br>codex F5 | 准入先提交，调度还有独立的空间与启动检查。并非所有失败都进入同一恢复路径。接 S4-C32。 | 持久化待调度状态，失败可重试，重启和并发领取不重复运行。  |
| [C09](../../../../../crates/polyclave-adapters/src/mcp.rs#L197) | **收据验证与持久化使用不同值** · 确认 | agreed-1/5 · single-source<br>codex F6 | 接收时修整可选 SHA，结算重新读取原始 JSON。空值、空白和重试的比较语义不同。 | 一次规范化后用于验证、落库和幂等比较。覆盖仅报告、空白和真实不匹配。  |
| [C10](../../../../../crates/polyclave-core/src/mirror.rs#L932) | **已检出分支的快进校验非原子** · 确认 | agreed-3/5<br>codex F7、claude F2、minimax F26 | 未检出路径带预期旧值，已检出路径分开检查和合并，静态管理器也没有共享同一锁。 | 串行化仓库操作，提交前后核对分支与旧值，漂移时停止并对账，禁止改写历史。  |
| [C11](../../../../../crates/polyclave-core/src/runs.rs#L851) | **不完整收据与后续聊天冲突** · 确认 | agreed-2/5<br>agy F7、dsh F11 | 不完整收据使 Run 进入待审，继续聊天可能复用已接受收据的 Attempt，新结果无法正常替换。 | 有收据时明确引导新代或拒绝继续提交，保持每代收据不可变。  |
| [C12](../../../../../crates/polyclave-core/src/runner.rs#L573) | **准备阶段未复核 Attempt 终态** · 部分确认 | agreed-1/5 · single-source<br>dsh F3 | 检查 Run 和代号后直接写 running，未在同一条件中排除已被替代的 Attempt。实际竞争未重现。 | 条件更新并核对受影响行数，用同步屏障交错人工处置和准备。  |
| [C13](../../../../../crates/polyclave-core/src/recovery.rs#L84) | **无活动回合的恢复默认排除写入者** · 部分确认 | agreed-2/5<br>dsh F4、codex F2 | 孤立运行记录走固定 Excluded 分支，缺少对异常历史的逐项证明。 | 按放行与回收证据决定隔离，未知时新建 Attempt，正常未放行情况仍可恢复。  |
| [C14](../../../../../crates/polyclave-core/src/runner.rs#L755) | **异常退出等待诊断管道无期限** · 确认 | agreed-1/5 · single-source<br>agy F8 | stdout 有收尾预算，stderr 在线程 join 上可能等待仍持有管道的后代。接 5b。 | 统一截止时间，包装进程退出而后代仍活跃时也能取消和收尾。  |
| [C15](../../../../../crates/polyclave-store/src/writer.rs#L322) | **游标有效性与回放不在同一快照** · 确认 | agreed-1/5 · single-source<br>codex F11 | 先查序号区间再读事件，中间若发生裁剪可产生未提示缺口。 | 同一读事务核验和回放，交错裁剪时只能返回连续结果或要求重新同步。  |
| [C16](../../../../../crates/polyclave-store/src/stage3.rs#L306) | **撤销与 SSE 订阅间隔** · 确认 | agreed-1/5 · single-source<br>codex F13 | 持久化撤销有效，但事件接收者不一定已订阅。补证 S4-C02，跨片按原 P0 跟踪。 | 订阅后复核授权版本，覆盖撤销先于和晚于订阅。  |
| [C17](../../../../../crates/polyclave-store/src/project_delete.rs#L52) | **项目删除后遗失清理任务** · 确认 | agreed-4/5<br>codex F8、agy F9、claude F10、minimax F11 | 数据库事务先完成，文件清理失败或中断后缺持久清单。接 S4-C28。 | 写入可恢复清单，逐项验证归属，失败重试不触碰其他项目。  |
| [C18](../../../../../crates/polyclave-store/src/project_delete.rs#L21) | **删除未覆盖活动 manager** · 确认 | agreed-3/5<br>codex F9、agy F9、claude F10 | 锁定条件只查 hub 回合，领取逻辑同时允许 manager。接 S4-C27。 | 在同一删除边界拒绝所有活动角色，覆盖并发领取。  |
| [C19](../../../../../crates/polyclave-store/src/project_delete.rs#L21) | **门禁终态与删除资格不一致** · 确认 | agreed-3/5<br>codex F10、agy F9、claude F10 | 范围违规可被自动关票视作结算，却继续阻止删除。接 S4-C26。 | 统一状态表，提供明确放弃流程并保护未确认合并。  |
| [C20](../../../../../crates/polyclave-store/src/stage3.rs#L176) | **安装重复发证** · 确认 | agreed-4/5<br>codex F12、agy F10、claude F11、dsh F7 | 刷新会新增设备记录，未关联旧安装。接 S4-C24。 | 区分安装与设备身份，部分更新失败后仍保留合法客户端并回收新凭证。  |
| [C21](../../../../../crates/polyclave-core/src/runner.rs#L451) | **Worker 指令缺少来源边界** · 确认 | agreed-5/5<br>codex F14、agy F5、claude F9、dsh F1、minimax F3 | 宿主指令和自由文本拼接，纠正回合不总是带完整任务。未证明可改变宿主权限。 | 分段标明来源，重建时重放票据目标和限制，验证仓库文本不会充当指令。  |
| [C22](../../../../../crates/polyclave-store/src/memory.rs#L52) | **候选记忆与高权限上下文耦合** · 部分确认 | agreed-4/5<br>codex F15、agy F2、claude F8、minimax F8 | 候选可被提升，已验证内容进入系统上下文。现有范围和确认检查仍生效，不能断言任意候选自动通过。 | 保留作者、证据与确认状态，隔离引用材料，测试自提自批和跨项目拒绝。  |
| [C23](../../../../../crates/polyclave-core/src/runner.rs#L975) | **自动收据挤占长期约束** · 确认 | agreed-1/5 · single-source<br>claude F1 | 无查询路径按更新时间截断，自动生成的收据与约束竞争同一窗口。 | 为有效约束保留预算，连续写入多轮收据后核对 Hub 与 Worker 简报。  |
| [C24](../../../../../crates/polyclave-store/src/hub.rs#L323) | **恢复确认缺少原生消费回执** · 部分确认 | agreed-1/5 · single-source<br>codex F16 + F26 | 已有线程标识不能证明输入已经被原生会话消费。接 S3-C10。 | 分别记录投递与确认，异常时重建上下文并避免重复副作用。  |
| [C25](../../../../../bins/polyclaved/src/hub_api/http.rs#L2134) | **远端准入缺宿主暂存范围** · 确认 | agreed-1/5 · single-source<br>codex F17 | 接收端未传票据，受保护准入可生成空授权，当前四厂商均需宿主暂存。补证 S4-C15。 | 无明确范围时在占用资源前拒绝，保留合法只读例外并验证预算。  |
| [C26](../../../../../crates/polyclave-store/src/mesh_limits.rs#L46) | **远端容量与撤销不在同一事务** · 确认 | agreed-2/5<br>codex F18、minimax F20 | 入库阶段重新检查容量，未同等复核节点有效性。接 S4-C15。 | 同一事务读取授权和上限，撤销后不再新增工作。  |
| [C27](../../../../../crates/polyclave-store/src/stage3.rs#L384) | **节点更新能覆盖撤销状态** · 确认 | agreed-2/5<br>agy F11、minimax F6 | 普通 upsert 直接覆盖状态，心跳更新却保护已撤销状态。 | 区分配置更新与显式重新授权，测试旧配置回写保持撤销。  |
| [C28](../../../../../crates/polyclave-core/src/runs.rs#L1293) | **人工接收缺结构性问题提示** · 部分确认 | agreed-2/5<br>minimax F2、codex F19 | 人工接收检查已见 tip，但不消费分支问题字段。自动核验另有拒绝条件，人工决定不能充当 R1。 | 展示问题和来源，明确人工覆盖范围，测试未经 R1 的结果不能进入发布。  |
| [C29](../../../../../crates/polyclave-core/src/stage.rs#L199) | **提交身份配置发现过晚** · 确认 | agreed-1/5 · single-source<br>agy F6 | 隔离全局配置后仍通过该路径读作者身份，只有全局配置的仓库可能在提交时才失败。 | 准入前校验可信身份来源，缺失时明确提示，不放开全局 Git 配置。  |
| [C30](../../../../../crates/polyclave-core/src/worktree.rs#L388) | **临时审查工作树脱离共享管理** · 部分确认 | agreed-1/5 · single-source<br>agy F12 | 创建、移除和 prune 走独立命令路径，锁与配置未统一，异常退出可能留目录。 | 共用受控命令和仓库锁，启动时按所有权清理，验证并发审查。  |
| [C31](../../../../../crates/polyclave-core/src/runner.rs#L356) | **慢速 Git 操作拖延取消** · 部分确认 | agreed-3/5<br>agy F14、claude F5、dsh F15 | 部分准入和工作树操作跨越全局锁，仓库锁表生命周期也较长。 | 缩小临界区并预留容量，两个项目并发验证另一任务仍可取消。  |
| [C32](../../../../../crates/polyclave-store/src/writer.rs#L164) | **写线程异常退出后无法继续写入** · 确认 | agreed-2/5<br>claude F4、dsh F13 | 写任务在单线程执行，异常退出后读池仍可能响应，健康状态易被误判。 | 异常后禁止假成功，报告不可写并安全恢复，验证事务回滚。  |
| [C33](../../../../../crates/polyclave-store/src/stage4.rs#L346) | **技能回滚后的版本链偏离活动版本** · 确认 | agreed-1/5 · single-source<br>minimax F29 | 保存以最高版本为前驱，回滚后最高版本未必是当前启用版本。 | 分离递增版本号和实际父版本，验证保存、回滚、再保存和二次回滚。  |

## P2

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C34](../../../../../crates/polyclave-core/src/mirror.rs#L440) | **多父提交与 R1 规则** · 部分确认 | agreed-3/5<br>codex F20、agy F13、minimax F25 | 校验未单列父提交数量，正常宿主暂存构造单父提交。不能推出所有合并提交都违反现行规范。 | 明确允许的历史形状，覆盖每个提交的来源和票据范围。  |
| [C35](../../../../../crates/polyclave-core/src/runs.rs#L1356) | **结果分支同步与回收** · 确认 | agreed-2/5<br>codex F21、dsh F8 | 结算后还有独立同步，失败需补偿，本地结果引用也需明确保留期。 | 写入幂等同步任务，仅在证明已安全合入后清理引用。  |
| [C36](../../../../../crates/polyclave-core/src/runner.rs#L888) | **成功结算后的清理错误** · 确认 | agreed-2/5<br>minimax F27、codex F2 | 先提交 verdict，删除临时文件失败仍可能返回错误，调用方难区分结果与清理。 | 分开记录两类结果，重试仅处理残留，禁止重复结算。  |
| [C37](../../../../../crates/polyclave-core/src/runs.rs#L654) | **准入残留和历史工作树** · 部分确认 | agreed-2/5<br>dsh F5、codex F21 | 回滚 SQL 不涵盖已经准备的文件。缓存清扫不等于完整项目回收。 | 按 Run 清单核对引用、工作树与暂存，保留所有未证明可删内容。  |
| [C38](../../../../../crates/polyclave-core/src/mirror.rs#L1314) | **差异捕获早于输出截断** · 确认 | agreed-1/5 · single-source<br>dsh F10 | 返回长度与路径数有限，子进程输出捕获不一定有同等上限。 | 流式计量并标注不完整，测试大差异与提前退出。  |
| [C39](../../../../../crates/polyclave-core/src/scope.rs#L116) | **原生路径与规则共用规范化** · 部分确认 | agreed-1/5 · single-source<br>codex F24 | Unix 文件名中的反斜杠可能是字面字符，不能默认等同目录分隔。 | 分别处理 Git 路径和用户规则，验证不同平台同名边界。  |
| [C40](../../../../../crates/polyclave-store/src/hub.rs#L209) | **消息幂等只比较文本** · 确认 | agreed-2/5<br>codex F23、agy F18 | 相同意图下来源、入队状态和元数据变化可能被当成重放。 | 把来源和投递语义纳入一致性检查，合法重放仍返回原消息。  |
| [C41](../../../../../crates/polyclave-core/src/runs.rs#L1342) | **人工说明进入已验证记忆** · 部分确认 | agreed-2/5<br>claude F7、dsh F2 | 处置说明由宿主写成已验证收据，内容不等于独立证据。 | 区分处置者、原文和机器核验事实，不把自由文本提升为指令。  |
| [C42](../../../../../crates/polyclave-store/src/memory.rs#L146) | **语义检索扫描与错误处理** · 确认 | agreed-2/5<br>minimax F7、agy F18 | 语义候选扫描未先限量，行解析失败可静默丢弃。 | 衡量大库内存和延迟，损坏行报告可见，保留有效结果。  |
| [C43](../../../../../crates/polyclave-store/src/stage3.rs#L306) | **设备认证占用单写线程** · 确认 | agreed-4/5<br>claude F11、dsh F6、agy F10、minimax F4 | 每次有效设备请求更新最近活动，不能据此断言每次都发生物理刷盘。 | 合并非关键更新时间，撤销与身份校验始终实时。  |
| [C44](../../../../../crates/polyclave-core/src/runner.rs#L576) | **回合凭证和日志防护** · 确认 | agreed-2/5<br>minimax F5、agy F18 | 回合凭证原值与设备摘要处理不同，日志过滤依赖已收集字段。接 S4-C45。 | 缩小原值生命周期，以合成标记检查日志与数据库。  |
| [C45](../../../../../crates/polyclave-store/src/writer.rs#L64) | **备份与保留边界** · 确认 | agreed-3/5<br>agy F15、claude F12、codex F22 | 已有 WAL 与变更日志裁剪，未见覆盖全部历史表和关联文件的恢复方案。 | 验证一致快照及迁移恢复，按证据保留期管理增长，禁止直接清空。  |
| [C46](../../../../../crates/polyclave-store/src/writer.rs#L297) | **读池连接复用与裁剪成本** · 部分确认 | agreed-1/5 · single-source<br>minimax F23 | 连接归还时未显式验证事务状态，追加路径执行裁剪。实际开销未测。 | 异常连接丢弃并测试连续读取，按执行计划衡量裁剪。  |
| [C47](../../../../../crates/polyclave-store/src/schema.sql#L34) | **查询与历史规模耦合** · 部分确认 | agreed-3/5<br>dsh F12、minimax F14、agy F18 | 多处全量读取后逐项加载，部分关联键未见专用索引。 | 用代表性数据检查查询计划，按项目过滤并分页，保留完整性标记。  |
| [C48](../../../../../crates/polyclave-store/src/project_delete.rs#L52) | **项目删除与全局状态** · 确认 | agreed-2/5<br>claude F10、minimax F11 | 外键检查覆盖全库，SCM 游标未按项目一并删除。共享游标未必应删除。 | 区分历史外键错误与当前引用，测试重注册与共享远端仓库。  |
| [C49](../../../../../crates/polyclave-store/src/stage2.rs#L190) | **门禁重建对关联表的假设** · 部分确认 | agreed-2/5<br>minimax F13、dsh F9 | 显式转存 reviews 和 checks，未见同样处理 fix commits。未证明旧版本会同时满足触发条件。 | 建立历史 schema 矩阵，验证关联记录和外键完整性。  |
| [C50](../../../../../crates/polyclave-store/src/writer.rs#L146) | **多阶段升级缺统一恢复点** · 确认 | agreed-2/5<br>dsh F14、agy F15 | 部分重建发生在主迁移提交后，各自有事务，不保证整次升级原子完成。 | 逐阶段中断后重开，核对版本、外键及列完整性。  |
| [C51](../../../../../crates/polyclave-store/src/writer.rs#L402) | **合并旧 Hub 时丢弃线程映射** · 确认 | agreed-1/5 · single-source<br>minimax F21 | 旧会话消息迁移，旧句柄和确认记录删除。并非聊天正文丢失。 | 明确失效并重建上下文，验证多会话合并无丢失或重复投递。  |
| [C52](../../../../../crates/polyclave-store/src/lib.rs#L38) | **票据额度约束不一致** · 确认 | agreed-1/5 · single-source<br>minimax F22 | 应用上限为 20，表约束可容纳 100。不能直接收紧已有库。 | 盘点历史值并定义兼容策略，验证所有写入口。  |
| [C53](../../../../../crates/polyclave-store/src/stage2.rs#L1274) | **门禁状态转换守卫不一** · 确认 | agreed-2/5<br>agy F18、minimax F12 | 通用更新与部分专用写入未共同限定终态和远端意图。 | 用状态转换表校验，终态拒绝过期事件，保留待对账意图。  |
| [C54](../../../../../crates/polyclave-store/src/stage2.rs#L1825) | **重复布防先于 SHA 校验** · 确认 | agreed-1/5 · single-source<br>agy F18 | 已布防分支提前返回，未比较这次预期值。未证明重复产生远端操作。 | 先核对提交身份，再允许幂等成功。  |
| [C55](../../../../../crates/polyclave-store/src/hub.rs#L115) | **自动关票与未决 Run** · 部分确认 | agreed-1/5 · single-source<br>agy F18 | 只排除活动 Run 等条件，待审和中断不在排除集合。 | 明确未决状态能否关票，验证同票多任务的处置入口仍可达。  |
| [C56](../../../../../crates/polyclave-store/src/stage2.rs#L1644) | **审查和 Council 写入缺统一限制** · 确认 | agreed-1/5 · single-source<br>minimax F15 + F16 | 若干正文与 JSON 缺统一预算，提案更新未覆盖全部状态和结构检查。 | 按字段限制大小并校验合法状态，拒绝超限时事务不变。  |
| [C57](../../../../../crates/polyclave-store/src/stage2.rs#L2101) | **清理报告覆盖旧字段** · 确认 | agreed-1/5 · single-source<br>minimax F17 | 第二次清理按整份 JSON 更新，调用者若未携带旧内容会丢失前次信息。 | 按阶段合并报告，重跑后保留旧证据与时间。  |
| [C58](../../../../../crates/polyclave-store/src/stage2.rs#L2324) | **Windows 网络路径变体** · 待真机 | agreed-1/5 · single-source<br>minimax F18 | 直接去除扩展路径前缀可能改变 UNC 表示，接 S4-C30。 | 在 Windows 临时共享目录用普通与扩展路径读写设置、重开和删除，确认同一项目身份。  |
| [C59](../../../../../crates/polyclave-store/src/remote_dispatch.rs#L156) | **远端重派保留旧关联** · 部分确认 | agreed-1/5 · single-source<br>minimax F19 + F20 | 重派重置状态，后续合并字段可能沿用旧任务标识，准入历史还需保留策略。 | 区分同请求重试和全新派发，验证计费、身份和结果归属。  |
| [C60](../../../../../crates/polyclave-proto/src/model_vendor.rs#L16) | **厂商归属依赖文本规则** · 确认 | agreed-1/5 · single-source<br>agy F16 + F18 | 模型前缀与用量兜底可能对未知厂商作出不同归类。 | 显式记录模型来源，测试带命名空间和未知模型，避免误判独立性。  |
| [C61](../../../../../crates/polyclave-proto/src/attention.rs#L7) | **中断未进入注意列表** · 确认 | agreed-1/5 · single-source<br>minimax F9 | 中断状态可处理，但提醒条件不包含它。 | 区分可恢复和待人工干预，验证提醒与去重。  |
| [C62](../../../../../crates/polyclave-store/src/repo_scm.rs#L65) | **策略部分更新与约束** · 确认 | agreed-1/5 · single-source<br>minimax F10 + F28 | 部分字段为整值覆盖，新增字段与原表约束不完全一致。 | 区别缺省、显式清空和修改，升级后验证存量行。  |
| [C63](../../../../../crates/polyclave-core/src/runs.rs#L39) | **数据库结构所有权分散** · 确认 | agreed-2/5<br>agy F15、claude F13 | Core 中也有建表与直接 SQL，迁移顺序跨模块。 | 先集中结构与升级入口，保持同事务写入。  |
| [C64](../../../../../crates/polyclave-store/src/stage2.rs#L267) | **宿主检查探测与存储边界** · 确认 | agreed-3/5<br>agy F17、claude F14 + F15、codex F25 | 能力探测和持久设置职责不同。可由调用层组合，无需新增 Store 到 OS 的直接依赖。 | 注入探测结果，失败保持拒绝，按事务边界拆分门禁与运行模块。  |
| [C65](../../../../../crates/polyclave-store/src/hub.rs#L275) | **常驻 manager 上下文身份** · 确认 | agreed-2/5<br>codex F26、agy F17 | 共享领取和确认机制不足以表达角色、账户及指令版本变化。 | 为议程 #22 单独绑定角色与策略版本，禁止复用盲审句柄。  |
| [C66](../../../../../crates/polyclave-core/src/runner.rs#L110) | **事实包误分生产代码** · 确认 | agreed-1/5 · single-source<br>claude F16 | 首个条件测试声明后仍有生产逻辑，拆分估算不能采用首标记法。 | 按编译单元统计并抽查公开入口。  |
| [C67](../../../../../crates/polyclave-store/src/stage2.rs#L2306) | **缺行和状态解码约定不统一** · 确认 | agreed-1/5 · single-source<br>minimax F24 + F33 | 同一模块存在多种缺行返回及状态解码路径。 | 保留调用方所需的缺失与失败差异，统一内部类型转换。  |
| [C68](../../../../../crates/polyclave-core/src/runner.rs#L722) | **Worker 缺进展监测** · 确认 | agreed-1/5 · single-source<br>claude F6 | 工作回合依赖退出或取消，未使用 Hub 的静默探测。 | 区分忙碌和停滞，覆盖长任务、静默无进展及人工停止。  |

## Cut

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C69](../../../../../crates/polyclave-store/src/stage4.rs#L193) | **测试专用向量接口** · 确认 | agreed-5/5<br>agy F19、claude F18、codex F28、dsh C1、minimax F30 | 未见生产调用，线上检索另走 find_memory。 | 先迁移等价测试再收窄公开面，保留嵌入生成和检索。 约 63 行 |
| [C70](../../../../../crates/polyclave-core/src/runner.rs#L1135) | **旧直推提示** · 确认 | agreed-1/5 · single-source<br>codex F27 | 四种厂商均启用宿主暂存，旧提示不经当前生产分支。 | 与 5b 能力表同步收窄，保持只读及暂存失败拒绝。 约 7 行 |
| [C71](../../../../../crates/polyclave-core/src/worktree.rs#L459) | **同步审查工作树包装** · 部分确认 | agreed-1/5 · single-source<br>codex F29 | 同步包装仅见集成测试使用，异步路径仍在线。 | 保留真实创建与异常清理断言后再合并入口。 约 13 行 |
| [C72](../../../../../crates/polyclave-core/src/runs.rs#L1552) | **咨询与兼容字段** · 部分确认 | agreed-2/5<br>agy F20、dsh C2 | 咨询有效返回宿主只读事实，未见独立咨询回合写入。 | 只清理未使用的状态表示，保留只读工具和历史兼容。 当前 0 行 |
| [C73](../../../../../crates/polyclave-core/src/runner.rs#L239) | **测试注入与包装** · 部分确认 | agreed-3/5<br>dsh C3、agy F19、claude F18 | 若干入口仅见测试调用，外部集成测试仍需公开接口。 | 先查消费者并提供等价测试注入，禁止直接移除故障覆盖。 约 20–50 行涉及面 |
| [C74](../../../../../crates/polyclave-store/src/role_presets.rs#L133) | **旧策略设置包装** · 确认 | agreed-1/5 · single-source<br>minimax F31 | 仅见测试使用，实际有多个测试调用，包装固定关闭自动门禁。 | 迁移到显式参数，保留默认行为断言。 约 15 行 |
| [C75](../../../../../crates/polyclave-core/src/scope.rs#L271) | **匹配器无效算术** · 确认 | agreed-2/5<br>dsh C4、minimax F32 | 减零包装不改变索引，后续边界检查有意义。 | 去除冗余算术并保留越界测试。 约 1 行 |
| [C76](../../../../../crates/polyclave-core/src/scope.rs#L42) | **合并受控 Git 命令构造** · 部分确认 | agreed-3/5<br>agy F21、claude F2、dsh C4 | 多个构造器隔离设置不一，不能直接删防护。 | 先统一为最严格的配置并保留分支锁，再删重复实现。 约 40–70 行涉及面 |
| [C77](../../../../../crates/polyclave-store/src/stage2.rs#L1449) | **宿主检查开关** · 部分确认 | agreed-2/5<br>claude F17、agy F19 | 设置写入仅见测试，生产仍读取历史值。 | 先核对旧库，保留缺省安全检查和不可用处理。 约 60 行涉及面 |
| [C78](../../../../../crates/polyclave-store/src/schema.sql#L5) | **暂停功能存储与零写入字段** · 部分确认 | agreed-2/5<br>agy F20 + F22、claude F19 | 部分配置无当前写入，Council、Mesh、技能和通知仍有调用及迁移。 | 分功能核对，冻结入口优先，保留已存记录、权限、协议兼容与导出。 跨层约千行涉及面，当前不直接删 |

## 核验范围

M4 索引数字位置命中 51/51。按范围或单行计，只有文件名的不计，命中符号不代表结论成立。工作区离线测试 804 项通过。未在 Windows、真实厂商、用户安装或历史库上验证。跨模块仅追踪相关调用，原报告的未读范围见各自 Not Checked。下列命令是已有测试基线，不能替代右栏验收。

| 编号 | 归属 | 基线命令 | 待验证 |
|---|---|---|---|
| S5a-C58 | 5a · Windows | `cargo test --offline --locked -p polyclave-store sandbox_probe_and_default_host_checks_setting_agree` | 在 Windows 临时共享目录用普通与扩展路径读写设置、重开和删除，确认同一项目身份。 |
