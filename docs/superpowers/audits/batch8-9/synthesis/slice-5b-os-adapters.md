# 切片 5b · OS 进程监管、Adapters 与隔离

五份报告均为 REQUEST CHANGES。优先收紧会话文件复制与凭据隔离，随后统一 Worker、受控命令和一次性审查的收尾规则。

**P0 的证据边界。** C01、C02 已核实宿主复制和配置生成逻辑。C03、C04 等待专用账户验证。C05 取决于本机是否混用管理与厂商配置。本轮只使用现有离线夹具，没有测试真实凭据或厂商账户，也没有证据表明已经发生凭据泄漏。

**与前片的分工。** C06 确认 S3-C18 的两处限制仍是 64 KiB 和 128 KiB。C07 与 S4-C19 共用 Windows 验收。C08 中按标记查询的路径使用正确映射，另一条按根进程采样的路径缺少对应关系。C10 的终止分支由静态代码确认。Windows 补充基线为 `cargo test --offline --locked -p polyclave-os --test command_tree_windows cancelling_broker_waits_for_git_like_descendant`，只覆盖受控命令取消，不能代替 C09 的 Worker 验收，本轮未在 Windows 执行。C13 与 S5a-C14 同源。C26 的 AGY 夹具仍是派生样本，沿用 PLAN-ISSUES.md 的待核项。

按[方案 §7](../../../plans/2026-12-09-batch8-9-full-audit.md#L237) 对照 `b33f4cd` 和[五份原报告](../slice-5b-os-adapters/)。[JSON](./slice-5b-os-adapters.json) 包含原始等级、来源、源码位置与双向索引。Cxx 为 S5b-Cxx。

| 原始编号 | 汇总记录 | P0 | P1 | P2 | Cut 评估 |
|---:|---:|---:|---:|---:|---:|
| 91 | 55 | 5 | 21 | 16 | 13 |

确认 25 项，部分确认 24 项，待真机 6 项，驳回 0 项。等级不计驳回项。同一模型每项只计一次，提及数不代表同意等级。确认仅针对证据列的行为，跨片重叠按机制合并。Cut 是评估，含保留意见，行数不能直接累加。

## 交接与 Batch 9

- 按平台区分 Worker 监督、受控命令与一次性审查，复用可取消的管道和退出确认。S4-C35、C08–15。
- 将凭据来源、厂商配置、私有路径和会话迁移分开管理。常驻 manager 不与 Worker、临时审查共享历史。C01–05、C17–22。
- 适配器统一工具预算、权限解析和厂商能力，保留宿主对票据范围和结果的最终校验。C06、C23–26、C43–45。

## P0

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C01](../../../../../crates/polyclave-adapters/src/claude.rs#L382) | **宿主复制会话记录时信任可写目录** · 确认 | agreed-1/5 · single-source<br>codex F2 | 源和目标位于 Worker 可写项目树，检查与复制分开，未见完整的链接及目录归属约束。确认边界缺口，未验证实际越界读写。 | 仅从受信清单复制，拒绝链接及不明归属，使用私有原子写入，异常时保留源与目标。  |
| [C02](../../../../../crates/polyclave-adapters/src/lib.rs#L207) | **厂商凭据根与隔离规则不一致** · 确认 | agreed-2/5<br>codex F3、claude F12 | 初始化支持自定义来源，隔离规则主要按默认路径表生成。确认配置不一致，不推断凭据已外泄。 | 从同一规范化来源生成权限清单，未知根拒绝启动。合成文件验证四厂商默认与自定义配置。  |
| [C03](../../../../../crates/polyclave-adapters/src/lib.rs#L923) | **进程环境中的敏感材料** · 待真机 | agreed-1/5 · single-source<br>claude F1 | 存在通过环境提供认证材料的路径。原报告标注测试证据，本轮未独立验证实际设备上其他进程的可见范围。 | macOS 专用测试账户仅用合成标记，核对受监督进程及无关子任务的凭据隔离，诊断不得含原值。  |
| [C04](../../../../../crates/polyclave-adapters/src/claude.rs#L23) | **系统凭据服务授权边界** · 待真机 | agreed-2/5<br>agy F1、claude F2 | 特定厂商豁免与系统授权共同决定可见范围。已有测试验证必要能力，不能证明其他凭据可读。 | 隔离账户和临时凭据库中验证仅本厂商授权成功，其他服务拒绝，无真实密钥参与。  |
| [C05](../../../../../crates/polyclave-adapters/src/claude.rs#L23) | **同厂商配置豁免范围过大** · 部分确认 | agreed-3/5<br>agy F2、claude F6、minimax F6 | 同厂商配置可能混存 Lead 设置和登录材料。配置共存不等于 Worker 已取得有效授权。 | 将登录所需材料与管理配置分开，只挂载最小集合。用虚构配置核对管理字段不可见。  |

## P1

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C06](../../../../../crates/polyclave-adapters/src/mcp.rs#L213) | **工具结果预算与请求信封不匹配** · 确认 | agreed-5/5<br>codex F1、agy F3、claude F3、dsh F3、minimax F3 | 解码报告允许 128 KiB，整个编码请求仅 64 KiB。较大合法内容在业务校验前即被拒绝。确认 S3-C18。 | 统一以编码字节计算并保留资源上限。测试边界、转义、多字节与超限错误。  |
| [C07](../../../../../crates/polyclave-os/src/windows.rs#L1243) | **Windows 私有文件首次创建竞争** · 待真机 | agreed-5/5<br>codex F7、agy F4、claude F5、dsh F1、minimax F1 | 独占创建、随后打开为不同操作。共享冲突窗口存在，历史错误归因仍需实测。接 S4-C19。 | Windows 全新临时目录并发启动 Lead，分别确认锁、认证文件与日志发布的错误源，最终只保留一个实例。  |
| [C08](../../../../../crates/polyclave-os/src/windows.rs#L947) | **Windows 进程采样可能选错 Job** · 确认 | agreed-4/5<br>codex F6、agy F6、claude F9、dsh F4 | scope_subtree 从存活项中选首项，root_pid 只用于过滤。scope_children 按 marker 查找，不能把两者一概而论。 | 按所属回合定位 Job，两个并发任务分别忙碌与静默时验证采样互不影响。  |
| [C09](../../../../../crates/polyclave-os/src/windows.rs#L629) | **Windows Worker 回收完成性** · 待真机 | agreed-1/5 · single-source<br>agy F7 + F12 | 取消和等待分支撤销登记并关闭 Job，未见与受控命令相同的清空确认。是否存在残余写入者需真机验证。 | Windows 通过真实监督入口运行包装器和长寿命帮助进程，取消及自然结束均须证明回收，不确定时隔离旧代。  |
| [C10](../../../../../crates/polyclave-os/src/windows.rs#L463) | **Windows 受控命令收尾可终止宿主** · 确认 | agreed-4/5<br>codex F12、agy F8、dsh F5、claude F8 | 清空循环无自身期限，Drop 遇错直接终止宿主。该保护意在阻止继续使用未知写入状态。 | 设置受控期限，持久标记不可复用状态后隔离失败任务。验证失败时不能继续核验或合并。  |
| [C11](../../../../../crates/polyclave-os/src/unix.rs#L184) | **Unix 受控命令成功后放弃进程组** · 确认 | agreed-1/5 · single-source<br>codex F13 | 根进程结束时清空句柄，Drop 对该路径不再清理后代。与 Worker 监督路径不同。 | 以进程组回收作为完成条件，测试根进程先退出、帮助进程仍在和主动取消。  |
| [C12](../../../../../crates/polyclave-os/src/lib.rs#L404) | **输入泵收尾可能无限等待** · 部分确认 | agreed-3/5<br>codex F4、agy F12、claude F8 | 主进程退出后仍 join 输入线程。Unix 有组清理，不能由此证明所有平台和继承管道均能退出。 | 写入可取消并限时，长输入、提前退出和未读管道均要有终态。  |
| [C13](../../../../../crates/polyclave-core/src/runner.rs#L722) | **失败路径等待 stderr 无独立期限** · 确认 | agreed-4/5<br>codex F5、agy F12、claude F8、minimax F8 | stdout 设收尾预算，失败诊断等待线程退出，管道由后代持有时可能卡住。与 S5a-C14 同一项。 | 在监督层统一排空与回收，失败时保留限长脱敏尾部，测试退出不依赖管道自然关闭。  |
| [C14](../../../../../crates/polyclave-os/src/lib.rs#L334) | **取消和启动失败缺最终回收保证** · 部分确认 | agreed-3/5<br>dsh F2、agy F12、claude F8 | Unix 依赖关闭控制管道通知监督器，取消方法本身不发送额外动作。异步回收不保证故障监督器及时退出。 | 覆盖就绪前故障和控制端消失，使用退出事件和期限，回收未知时按可能写入处理。  |
| [C15](../../../../../crates/polyclave-os/src/lib.rs#L299) | **崩溃恢复缺持久进程范围证据** · 部分确认 | agreed-3/5<br>claude F7、minimax F7、agy F17 | 运行时有回合标记，恢复主要依据监督器身份。不能据此断言每次崩溃都会遗留后代。 | 持久化可核对的范围身份，重启重核代际和进程归属，保留对其他任务的保护。  |
| [C16](../../../../../crates/polyclave-core/tests/worker.rs#L228) | **测试超时后阻塞接收仍存活** · 确认 | agreed-3/5<br>codex F8、claude F4、agy F9 | 阻塞 accept 在子进程未到达屏障时可继续等待，外层异步超时不能自动回收阻塞调用。本次正常路径通过。 | 用可取消的屏障并同时观察子进程退出，模拟提前失败后运行时可退出，不削弱原断言。  |
| [C17](../../../../../crates/polyclave-adapters/src/lib.rs#L355) | **共享厂商目录并发刷新** · 部分确认 | agreed-4/5<br>codex F10、agy F5、claude F11、minimax F2 | 读取、移除和重新创建分离，Windows 文件副本无法命中符号链接快路径。并发失败频率未测。 | 按目标序列化并使用私有原子替换，校验链接目标标准化后幂等，双启动互不影响。  |
| [C18](../../../../../crates/polyclave-adapters/src/lib.rs#L798) | **来源删除后凭据副本可能残留** · 确认 | agreed-2/5<br>codex F20、minimax F2 | 来源缺失分支只移除链接，Windows 普通文件副本属于另一种表示。 | 记录受管副本来源，撤销后只移除可证明归属的副本，无关数据保留。  |
| [C19](../../../../../crates/polyclave-adapters/src/lib.rs#L275) | **空线程清单也会完成一次性迁移** · 确认 | agreed-4/5<br>codex F11、agy F13、claude F14、minimax F16 | 一次性审查与 Hub 入口传入不同清单，未复制文件也可能写完成标记。厂商筛选方式不同。 | 只有权威清单完整才迁移并记录版本，验证先审查后恢复、重复及并发启动。  |
| [C20](../../../../../crates/polyclave-adapters/src/lib.rs#L415) | **迁移标记并发写入** · 部分确认 | agreed-2/5<br>agy F13、dsh F11 | 先检查再排他创建，两个初始化者可能竞争。文件已存在不代表整次迁移完成。 | 按厂商串行化并核验完成记录，失败时可恢复，不能无条件吞掉冲突。  |
| [C21](../../../../../crates/polyclave-adapters/src/dsh.rs#L203) | **DSH 开发端口未同步传入** · 确认 | agreed-4/5<br>codex F14、agy F10、claude F13、minimax F4 | Worker 提示包含端口，DSH 环境构造未调用共享导出逻辑。 | 按同一工作树计算并传递，实际启动夹具核对提示、环境和隔离规则。  |
| [C22](../../../../../crates/polyclave-adapters/src/claude.rs#L794) | **Claude 项目目录命名兼容性** · 待真机 | agreed-1/5 · single-source<br>agy F11 | 只替换几类字符，含空格或盘符时是否匹配所安装版本尚未核实。接 S4-C29。 | 授权的干净测试账户中核对真实目录命名、重试续接和清理，覆盖空格、Unicode 及 Windows 盘符。  |
| [C23](../../../../../crates/polyclave-adapters/src/acp.rs#L1086) | **ACP 排队和单帧读取缺总预算** · 确认 | agreed-1/5 · single-source<br>codex F16 | 双向队列和读取存在无界增长风险。已有超时检查不能限制一条过长输入。 | 限制帧与队列，压力下仍可取消和接收控制消息，避免双向等待。  |
| [C24](../../../../../crates/polyclave-adapters/src/acp.rs#L1110) | **静默 ACP 桥接缺默认完成期限** · 部分确认 | agreed-1/5 · single-source<br>codex F16 | 循环支持显式期限，但 Worker 默认控制对象与受限调用不同。轮询本身不保证结束。 | 独立跟踪进展、取消与总预算，测试静默和持续有效进展，接 S5a-C68。  |
| [C25](../../../../../crates/polyclave-adapters/src/acp.rs#L537) | **编辑权限对路径证据的处理不统一** · 部分确认 | agreed-3/5<br>agy F16、claude F13、codex F17 | 候选路径为空时逐项判定无法证明范围；额外临时目录与主工作树策略也可能不符。外层隔离仍有效。 | 变更类请求必须提供完整可解析范围，临时目录显式授权，测试缺路径与多目标拒绝。  |
| [C26](../../../../../crates/polyclave-adapters/src/acp.rs#L225) | **主机工具身份判定分叉** · 待真机 | agreed-2/5<br>codex F17、claude F17 | 专用与通用请求识别使用不同字段，真实厂商事件形态待核。 | 统一解析后校验所有权，冲突信息拒绝。保留派生夹具，真实脱敏样本验证后再收窄。  |

## P2

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C27](../../../../../tests/fixtures/fake_agent.rs#L194) | **回环夹具重试与超时** · 确认 | agreed-3/5<br>codex F9、agy F15、minimax F13 | 两处快速失败后让出线程并重试，最终分支又使用无显式期限的连接。 | 共享受总期限约束的连接与读写逻辑，断开时及时报告，不用固定睡眠。  |
| [C28](../../../../../tests/fixtures/fake_agent.rs#L23) | **测试环境白名单与端口键不一致** · 部分确认 | agreed-1/5 · single-source<br>agy F15 | 通用假进程拒绝部分内部键，是否收到端口变量取决于具体启动入口。 | 按真实入口断言非敏感端口元数据，继续拒绝宿主凭据。  |
| [C29](../../../../../crates/polyclave-adapters/src/lib.rs#L995) | **开发端口范围可能重叠** · 确认 | agreed-3/5<br>codex F15、claude F10、minimax F9 | 按 Run 散列分配，无并发占用登记。确定性不保证唯一。 | 记录冲突并提供可重试分配，验证重复与并行启动。  |
| [C30](../../../../../crates/polyclave-adapters/src/claude.rs#L596) | **回环监听与端口提示范围不同** · 确认 | agreed-3/5<br>codex F15、dsh F6、minimax F5 | 监听与入站规则范围大于推荐的开发窗口，出站另有约束。 | 区分推荐与强制规则，验证实际厂商启动需求后缩小例外。  |
| [C31](../../../../../crates/polyclave-adapters/src/claude.rs#L225) | **代理目标与准入规则精度不同** · 部分确认 | agreed-3/5<br>dsh F7、agy F14、codex F15 | 非本机代理生成的规则没有保留全部目标身份，实际路由依赖系统配置。 | 显式约束受信目的地，以隔离代理替身校验授权范围。  |
| [C32](../../../../../crates/polyclave-adapters/src/claude.rs#L427) | **联网策略缺少每次运行的显式选择** · 确认 | agreed-3/5<br>dsh F8、agy F14、codex F15 | 当前厂商构造使用统一联网配置，不能从端口窗口推断完全离线。 | 将必要能力显式化，保留隔离失败拒绝，验证脱网与授权联网。  |
| [C33](../../../../../crates/polyclave-adapters/src/claude.rs#L383) | **共享临时区与厂商目录** · 部分确认 | agreed-3/5<br>claude F6、dsh F13、minimax F6 | 部分路径以厂商或系统账户共享，尚无实际跨回合读写证据。 | 按回合区分可写状态，双任务验证临时数据和迁移范围。  |
| [C34](../../../../../crates/polyclave-adapters/src/claude.rs#L48) | **系统服务和用户文件例外偏宽** · 部分确认 | agreed-2/5<br>agy F14、claude F2 + F12 | 现有规则覆盖部分敏感目录，系统服务调用可见性仍需按系统版本核验。 | 按必要能力收窄，使用虚构资料做权限回归，保留正常登录与网络配置。  |
| [C35](../../../../../crates/polyclave-adapters/src/claude.rs#L129) | **隔离可用性探测延迟** · 确认 | agreed-2/5<br>codex F18、agy F17 | 检测阶段先看程序文件，运行时仍可能失败，未证明失败会自动放开权限。 | 复用受限能力自检，区分缺失与不可执行，禁止静默降级。  |
| [C36](../../../../../crates/polyclave-adapters/src/lib.rs#L886) | **脱敏材料和输出通道不一致** · 部分确认 | agreed-3/5<br>codex F19、agy F16、claude F13 | 代理设置、认证环境及工具输入覆盖范围不同。桥接 stderr 是否另受保护取决于外层接收者。 | 集中构造敏感字段清单，使用合成标记分别检查工具、输出和日志，禁止记录原值。  |
| [C37](../../../../../crates/polyclave-adapters/src/mcp.rs#L387) | **工具返回拒绝原因过于笼统** · 确认 | agreed-1/5 · single-source<br>minimax F17 | 敏感内容与无效文本均可能得到参数错误。拒绝本身仍需保留。 | 提供安全错误类别，测试不会回显敏感字段。  |
| [C38](../../../../../crates/polyclave-adapters/src/lib.rs#L707) | **迁移副本权限缺显式约束** · 确认 | agreed-1/5 · single-source<br>minimax F14 | 普通复制可能保留源权限，不能据此判断最终父目录可访问性。 | 私有创建并验证最终权限，覆盖宽权限源和中途失败。  |
| [C39](../../../../../crates/polyclave-adapters/src/lib.rs#L231) | **Claude 存储配置缺省语义** · 部分确认 | agreed-1/5 · single-source<br>minimax F15 | 来源缺省返回空值，启动时仍导出，和完全省略是否等价依赖厂商。 | 离线比较未设、空值与显式值，保留已有登录兼容。  |
| [C40](../../../../../crates/polyclave-os/src/unix.rs#L514) | **进程组枚举失败处理不一致** · 部分确认 | agreed-1/5 · single-source<br>minimax F18 | 空列表和查询失败在不同平台可能表现为过早完成或长时间等待。 | 明确区分空、仍活跃、未知，模拟枚举失败后禁止误报安全回收。  |
| [C41](../../../../../crates/polyclave-os/src/unix.rs#L655) | **其他 Unix 目标条件编译** · 部分确认 | agreed-1/5 · single-source<br>agy F17 | 备用分支引用仅在特定平台声明的局部变量，未在额外目标编译。 | 按支持矩阵检查条件编译，不扩大正式平台承诺。  |
| [C42](../../../../../crates/polyclave-os/src/windows.rs#L425) | **Windows 启动参数和环境合并** · 部分确认 | agreed-1/5 · single-source<br>agy F17 | 不同入口的程序解析、环境键去重及启动失败清理不一致。 | 规范化目标和环境，验证大小写重复键及部分启动失败的回收。  |

## Cut

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C43](../../../../../crates/polyclave-adapters/src/lib.rs#L30) | **未消费的注入元数据** · 确认 | agreed-3/5<br>codex F21、agy F19、minimax F10 | 能力表声明注入方式，未见生产读取该字段；实际注入仍由各适配器执行。 | 先查对外使用，删冗余字段或由其驱动校验，不删认证路径。 约 10–20 行 |
| [C44](../../../../../crates/polyclave-adapters/src/lib.rs#L50) | **固定的暂存能力** · 部分确认 | agreed-2/5<br>agy F19、minimax F10 | 四家都启用宿主暂存，能力值仍有生产读取，不能连同权限检查删除。 | 接 S5a-C70，仅收窄不可达分支，保留票据和只读校验。 约 7 行，与 5a 重叠 |
| [C45](../../../../../crates/polyclave-adapters/src/codex.rs#L91) | **Codex 临时目录准备重复** · 确认 | agreed-3/5<br>codex F22、agy F19、minimax F13 | 临时目录创建和环境设置可复用，保留厂商特有项。 | 共用私有目录逻辑，比较实际环境和权限，已有文件异常仍拒绝。 约 12 行 |
| [C46](../../../../../crates/polyclave-os/src/windows.rs#L203) | **Windows 环境块重复** · 确认 | agreed-3/5<br>codex F23、agy F17、claude F18 | 两个命令入口都从宿主构造环境并应用增删。 | 共享实现并核对忽略大小写的覆盖和移除。 约 15 行 |
| [C47](../../../../../crates/polyclave-os/src/lib.rs#L31) | **桌面空闲时间接口** · 确认 | agreed-4/5<br>agy F18、dsh F9、minimax F12、claude F18 | 仓库内仅见空闲时间自测和导出。 | 核实外部消费者后收窄，保留相应平台行为覆盖。 约 60 行 |
| [C48](../../../../../crates/polyclave-os/src/lib.rs#L133) | **带范围的便捷构造器** · 确认 | agreed-4/5<br>agy F18、dsh F9、minimax F11、claude F18 | 一个构造器仅由测试使用，另一个未见调用；底层范围清理仍在生产使用。 | 先迁移测试，再缩小接口，保留范围标记与跨任务隔离。 约 16 行 |
| [C49](../../../../../crates/polyclave-adapters/src/acp.rs#L620) | **过宽的公开包装** · 部分确认 | agreed-4/5<br>agy F19、dsh F9、minimax F13、claude F18 | 多个包装主要供集成测试使用。进程名称规范化、进程树终止在 OS 内部仍有生产调用。 | 只收窄可见性或复用底层入口，先处理跨 crate 测试。 约 30–45 行涉及面 |
| [C50](../../../../../crates/polyclave-adapters/src/acp.rs#L169) | **ACP 更新转换重复** · 确认 | agreed-2/5<br>agy F19、dsh F9 | 公开转换函数与实际会话事件处理功能重叠。 | 统一转换并验证历史回放不作为新输出。 约 8 行 |
| [C51](../../../../../crates/polyclave-adapters/src/agy.rs#L71) | **旧版事件解析** · 部分确认 | agreed-3/5<br>agy F19、claude F15、dsh F10 | parse_agy 仍有生产调用，部分旧格式分支未见当前桥接产生，DSH 兼容性未实测。 | 仅在版本矩阵和回放覆盖后退役旧格式，保留最终状态判定。 约 80–135 行涉及面 |
| [C52](../../../../../crates/polyclave-adapters/src/acp.rs#L796) | **缺失会话分类器** · 部分确认 | agreed-3/5<br>claude F16、dsh F12、agy F19 | 生产恢复依赖该判断，过宽或过窄均影响历史重建。 | 用授权脱敏样本固定错误码和结构，瞬时故障不能触发重建。 约 200 行涉及面 |
| [C53](../../../../../crates/polyclave-adapters/src/acp.rs#L231) | **通用工具识别分支** · 部分确认 | agreed-3/5<br>claude F17、agy F19、codex F17 | 新旧请求路径仍共存，当前权限夹具为派生样本。 | 先完成 C26 的真实样本验证，不减弱含混输入拒绝。 约 120 行涉及面 |
| [C54](../../../../../crates/polyclave-adapters/src/lib.rs#L404) | **一次性迁移退役条件** · 部分确认 | agreed-4/5<br>claude F14、minimax F16、agy F13、codex F11 | 老安装可能尚未完成迁移，空清单问题尚存。 | 先修 C19–20，再核实存量和兼容期，不能删历史数据与回归测试。 约 335 行涉及面 |
| [C55](../../../../../crates/polyclave-adapters/src/lib.rs#L113) | **隔离接口拆分** · 部分确认 | agreed-2/5<br>agy F19、claude F18 | 生产使用带厂商与工作区的入口，部分简化包装服务于测试。 | 测试改走等价生产入口后再收窄，保留拒绝缺失隔离的行为。 约 20 行涉及面 |

## 核验范围

M4 索引数字位置命中 30/31。按范围或单行计，只有文件名的不计，命中符号不代表结论成立。5b F15 的 868–871 行应在 claude.rs，原索引误列为 lib.rs。工作区离线测试 804 项通过。未在 Windows、真实厂商、用户安装或历史库上验证。跨模块仅追踪相关调用，原报告的未读范围见各自 Not Checked。下列命令是已有测试基线，不能替代右栏验收。

| 编号 | 归属 | 基线命令 | 待验证 |
|---|---|---|---|
| S5b-C03 | 5b · 进程环境 | `cargo test --offline --locked -p polyclave-adapters each_vendor_reads_only_its_own_credential_and_keeps_package_configs_readable` | macOS 专用测试账户仅用合成标记，核对受监督进程及无关子任务的凭据隔离，诊断不得含原值。 |
| S5b-C04 | 5b · macOS | `cargo test --offline --locked -p polyclave-adapters macos_seatbelt_lets_confined_workers_stat_state_ancestors_and_agy_use_loopback_and_keychain` | 隔离账户和临时凭据库中验证仅本厂商授权成功，其他服务拒绝，无真实密钥参与。 |
| S5b-C07 | Daemon · Windows | `cargo test --offline --locked -p polyclaved concurrent_mcp_leads_share_one_daemon` | Windows 全新临时目录并发启动 Lead，分别确认锁、认证文件与日志发布的错误源，最终只保留一个实例。 |
| S5b-C09 | OS · Windows | `cargo test --offline --locked -p polyclave-os closing_the_control_handle_stops_a_released_worker` | Windows 通过真实监督入口运行包装器和长寿命帮助进程，取消及自然结束均须证明回收，不确定时隔离旧代。 |
| S5b-C22 | Adapters · Claude | `cargo test --offline --locked -p polyclave-adapters hub_home_migration_copies_only_hub_claude_project_and_skips_worker_projects` | 授权的干净测试账户中核对真实目录命名、重试续接和清理，覆盖空格、Unicode 及 Windows 盘符。 |
| S5b-C26 | Adapters · AGY | `cargo test --offline --locked -p polyclave-adapters permission_policies_enforce_host_tools_only_and_deny_all` | 统一解析后校验所有权，冲突信息拒绝。保留派生夹具，真实脱敏样本验证后再收窄。 |
