# 切片 6 · UI 与 Tauri

五份报告均为 REQUEST CHANGES。先解决人工处置和 R1 认证混同，再处理审批证据错位、输入丢失和桌面启动。C01 与 S5a-C28 共用人工接受路径，前者核对结果来源和标签，后者核对结构性问题提示，未发现据此自动合并的证据。

**C02 实测。** 临时副本使用 hub-hygiene.mjs 前 88 行的模拟数据和实际构建页面，Chrome 1440×900 填写失败备注后，不点提交，等待原输入节点脱离 DOM。新控件仍有焦点，值从 `accepted failure after inspection` 变为空串，POST 数为 0。原套件允许重填并重试，因此通过不能排除丢稿。C21 的撤回竞争仍未稳定复现。

**C36 实测。** 同一页面切换至 375×812，等待字体就绪。英文 Topology、Review（1）、Files、Memory 的 clientWidth 与 scrollWidth 均为 88，高度均为 44 像素。该样例未见标签横向溢出，未覆盖长文本、原生 WebView 或所有语言。

按[方案 §7](../../../plans/2026-12-09-batch8-9-full-audit.md#L237) 对照 `b33f4cd` 和[五份原报告](../slice-6-ui-tauri/)。[JSON](./slice-6-ui-tauri.json) 包含原始等级、来源、源码位置与双向索引。Cxx 为 S6-Cxx。

| 原始编号 | 汇总记录 | P0 | P1 | P2 | Cut 评估 |
|---:|---:|---:|---:|---:|---:|
| 108 | 75 | 1 | 21 | 35 | 16 |

确认 43 项，部分确认 28 项，待真机 2 项，驳回 2 项。等级不计驳回项。同一模型每项只计一次，提及数不代表同意等级。确认仅针对证据列的行为，跨片重叠按机制合并。Cut 是评估，含保留意见，行数不能直接累加。

## 交接与 Batch 9

- 审批链按对象、Attempt 和 SHA 绑定，保持人工处置、R1、历史检查和当前证据可区分。C01、C04–10。
- 按会话维护草稿与快照，用可控事件验证断线、重绘和逆序返回。C02–05、C11–15、C20–28。
- 桌面发布须验证真实资源、子进程和原生权限。C16–17、C22、C45–49。暂停功能的可达性与删除成本分开评估。

## P0

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C01](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L663) | **人工接受被标为已验证** · 确认 | agreed-1/5 · single-source<br>codex F1 | 人工核对镜像 tip 后写入 done/user，通用标签和统计把所有 done 算作 Verified。证据卡能区分来源，开 Gate 仍要求 agent。 | 与 S5a-C28 一起处理。统一按 R1 来源展示和计数，单列人工处置及历史记录，回归无回执接受。  |

## P1

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C02](../../../../../apps/polyclave-app/ui/src/state/focus.ts#L1) | **重绘清空审查输入** · 确认 | agreed-5/5<br>agy F2、claude F3、codex F2、dsh F1、minimax F1 | 只恢复焦点和选区。实测失败备注被清空，聊天、议会备注和未提交路径也重新建控件。 | 按对象和字段保留草稿，切换对象不串值。用重绘屏障后一次提交校验完整文本。  |
| [C03](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L636) | **接受操作漏校验备注** · 确认 | agreed-1/5 · single-source<br>codex F3 | 前端放行空 Accept，服务端对所有决议拒绝空白及超过 4096 字节的备注。 | 统一必填和字节限制，拒绝后保留输入，覆盖空白和多字节边界。  |
| [C04](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L248) | **二次确认只绑定 Run** · 确认 | agreed-2/5<br>codex F4、minimax F2 | 同一 Run 更新后可沿用确认态，第二次操作读取新 SHA。服务端仍核提交时的 tip。 | 把确认绑定 Run、Attempt 和完整 SHA，切换或刷新到新目标后重新确认。  |
| [C05](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L95) | **旧 Review 请求覆盖新面板** · 确认 | agreed-3/5<br>claude F7、codex F5、dsh F3 | 等待详情后无面板或选择序号复核，失败可沿用旧详情。 | 逆序完成两次读取，仅当前选择可提交，过期详情禁用决议。  |
| [C06](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L402) | **差异缓存与审批目标错配** · 确认 | agreed-1/5 · single-source<br>codex F6 | 按卡片 ID 和 head 缓存，回应中的 gate、base、head 未核对。 | 三者一致才渲染或复用，变更时撤销展开状态，保持后端精确 SHA 校验。  |
| [C07](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L447) | **回执和自报测试混入审批证据** · 确认 | agreed-1/5 · single-source<br>codex F7 | 只要 test_sha 匹配就可能显示其他回执内容。缺失与无遗留混同，自报通过也着成功色。 | 按 receipt_sha 绑定，分别显示缺失、自报、宿主验证及作业范围。  |
| [C08](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L544) | **历史检查被归到当前提交** · 确认 | agreed-1/5 · single-source<br>codex F7 | 遍历所有检查却以当前 head 为标题，未跳过且未通过一律显示失败。 | 按 checked_sha 分历史和当前，协议区分执行中、失败与跳过。  |
| [C09](../../../../../apps/polyclave-app/ui/src/i18n.ts#L248) | **审批说明误报尚未发布** · 确认 | agreed-1/5 · single-source<br>codex F14 | 托管流程已推送并打开或找到 PR，标准说明仍承诺审批前不会发送。 | 双语区分已发布、待检查和授权合并，覆盖本地、托管和指定合并人。  |
| [C10](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L490) | **未终结 Gate 阻塞删除** · 确认 | agreed-3/5<br>agy F9、claude F2、codex F12 | 删除排除 merged、escalated、failed，等待审批等状态仍阻塞，面板没有放弃入口。 | 增加有审计记录的终止路径，先确认无活跃执行，再允许删除。不得通过批准来清理。  |
| [C11](../../../../../apps/polyclave-app/ui/src/app.ts#L93) | **切换会话残留旧消息和记忆** · 确认 | agreed-1/5 · single-source<br>codex F8 | 已有选择复核，但切换未立即清空两组数据，记忆请求失败时可复用旧数组。 | 按会话隔离加载、失败和缓存，慢响应及失败均不展示上一项目内容。  |
| [C12](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L708) | **旧文件读取写回当前会话** · 确认 | agreed-1/5 · single-source<br>codex F8 | 响应直接更新全局文件内容或错误，无会话和路径复核。 | 绑定会话、路径和请求序号，交错返回时仅保留最新结果。  |
| [C13](../../../../../apps/polyclave-app/ui/src/views/chat.ts#L317) | **撤回或旧发送覆盖新草稿** · 确认 | agreed-1/5 · single-source<br>codex F9 | 撤回直接覆盖输入，发送只比较去空白文本，跨会话同文仍可能被清空。 | 按会话与编辑版本更新，冲突时单独提供撤回文本，测试途中切换和继续输入。  |
| [C14](../../../../../apps/polyclave-app/ui/src/app.ts#L416) | **断线仍显示在线** · 确认 | agreed-3/5<br>agy F11、codex F10、minimax F4 | 在线仅置真，重试无状态回调。首次同步失败可提前返回，凭据失效后仍可能显示旧快照。 | 显式区分断线、重连和拒绝，冻结过期操作，恢复后刷新并重订阅。  |
| [C15](../../../../../apps/polyclave-app/ui/src/api/sse.ts#L36) | **配对兑换成功后丢失连接** · 确认 | agreed-1/5 · single-source<br>codex F19 | 一次性兑换成功后本地存储写入异常直接返回 null，普通令牌分支却支持内存使用。 | 保留当次内存连接并提示刷新后重配。模拟存储拒绝，检查票只消费一次。  |
| [C16](../../../../../apps/polyclave-app/src-tauri/src/shell.rs#L81) | **桌面子进程错误管道无人消费** · 确认 | agreed-4/5<br>agy F1、claude F1、codex F17、dsh F4 | 成功路径仅等待子进程，读取只在失败分支。持续写满可能阻塞，退出后具体行为未实测。 | 启动即持续排空并限制诊断保留，验证大量日志、桌面退出和守护进程继续响应。  |
| [C17](../../../../../apps/polyclave-app/src-tauri/build.rs#L5) | **桌面构建可回退占位页** · 确认 | agreed-5/5<br>agy F4、claude F14、codex F15、dsh F2、minimax F8 | 默认嵌入 ui-shell，仅存在 dist 且无配置覆盖时切换，未校验产物版本。 | 发布前构建并验证同版 UI，缺失或陈旧即失败。保留开发占位的显式选项。  |
| [C18](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L283) | **社区预览持久开启选项** · 确认 | agreed-2/5<br>agy F7、dsh F8 | 先写 true 再取预览，失败也没有关闭入口。未见预览即对外发布的证据。 | 分离预览与持久授权，显示当前状态并提供关闭，测试取稿失败。  |
| [C19](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L222) | **通知渠道缺少停用入口** · 确认 | agreed-1/5 · single-source<br>dsh F9 | 界面可新增和测试，未提供对应删除操作。 | 接通已有移除能力，确认并刷新，验证停用后不再发送。  |
| [C20](../../../../../apps/polyclave-app/ui/src/app.ts#L461) | **缓存恢复后事件流停掉** · 部分确认 | agreed-1/5 · single-source<br>claude F10 | pagehide 中止订阅，无 pageshow 恢复逻辑。是否进入往返缓存取决于浏览器。 | 以持久化返回事件重建唯一订阅，验证前进后退后仍接收更新。  |
| [C21](../../../../../apps/polyclave-app/ui/tests/hub-hygiene.mjs#L43) | **浏览器确认和撤回存在竞争** · 部分确认 | agreed-5/5<br>agy F8、claude F19、codex F21、dsh F13、minimax F12 | 短 SSE 会重连重绘，确认测试可重填重试，弹窗也可能迟到。已复现输入丢失，未证明撤回超时只有这一原因。 | 用可控长连接、弹窗生命周期及 DOM 替换屏障，严格断言一次点击、一次请求和草稿内容。  |
| [C22](../../../../../apps/polyclave-app/src-tauri/src/keyring.rs#L115) | **清空凭据后的原生状态** · 待真机 | agreed-3/5<br>agy F5、codex F18、dsh F10 | 删除实际写空值，错误统一显示不可用。原生访问控制、缓存失效和跨进程可见性仍待测。 | 在隔离的 macOS 与 Windows 测试账户写入、读取、移除临时条目，确认运行中和重启后均失效，区分拒绝与不存在。  |

## P2

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C23](../../../../../apps/polyclave-app/ui/src/views/chat.ts#L41) | **静默时长只增不减** · 确认 | agreed-2/5<br>agy F3、codex F25 | 同一回合直接复用旧锚点，活动更新写另一份计时状态。 | 用可控时钟验证新片段与新快照重置静默时间，总工时连续。  |
| [C24](../../../../../apps/polyclave-app/ui/src/app.ts#L205) | **每次同步拉取整组数据** · 确认 | agreed-4/5<br>agy F12、claude F11、codex F11、minimax F5 | 17 个并发读取，有选中会话时再加两个，含关闭的设置区。 | 按变更主题刷新，设置按需请求，核对重连完整性和每轮请求数。  |
| [C25](../../../../../apps/polyclave-app/ui/src/api/sse.ts#L98) | **重同步信号可能重复** · 部分确认 | agreed-1/5 · single-source<br>codex F11 | 显式 resync 后若连接结束，重连又触发同类回调。并非每帧必然执行两次。 | 按连接代际合并，测试显式帧随后断流及连续事件。  |
| [C26](../../../../../apps/polyclave-app/ui/src/views/chat.ts#L337) | **历史整页重建** · 确认 | agreed-2/5<br>dsh F12、claude F11 | 全量渲染重建历史，增量文本另走 renderLive。 | 按消息标识复用，测长历史、展开状态及滚动位置。  |
| [C27](../../../../../apps/polyclave-app/ui/src/app.ts#L253) | **清流后动画状态残留** · 确认 | agreed-1/5 · single-source<br>claude F6 | 清空 live 并不保证发送空闲事件，等待态未变化时可能沿用旧动画。 | 根据同步后状态统一派发空闲或审查事件。  |
| [C28](../../../../../apps/polyclave-app/ui/src/app.ts#L265) | **丢结束帧后仍显示运行** · 部分确认 | agreed-1/5 · single-source<br>minimax F7 | 计数依赖 live，普通快照未完全校正，重新连接时会清空。 | 模拟仅遗漏结束事件，根据回合身份和快照清理残留。  |
| [C29](../../../../../apps/polyclave-app/ui/src/motion/pet-stage.ts#L151) | **宠物独立刷新循环** · 确认 | agreed-2/5<br>agy F10、claude F5 | 可见且启用时自行调度，隐藏或禁用会停。未测实际功耗。 | 交由统一时钟调度，量化空闲、拖动和减少动效模式。  |
| [C30](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L204) | **拓扑观察器重复注册** · 部分确认 | agreed-1/5 · single-source<br>claude F4 | 回调中断开再观察同一目标，持续重排频率未测。 | 仅目标变化时注册，记录稳定窗口的回调次数。  |
| [C31](../../../../../apps/polyclave-app/ui/src/styles/composer.css#L142) | **手机画布纵横比变化** · 确认 | agreed-1/5 · single-source<br>dsh F6 | 逻辑 160×20，手机样式 176×40，横纵比例不同。 | 等比缩放并核对触点映射。  |
| [C32](../../../../../apps/polyclave-app/ui/index.html#L80) | **初始宠物说明语言** · 部分确认 | agreed-1/5 · single-source<br>dsh F16 | 初值为英文，更新依赖事件，实际首屏受初始化顺序影响。 | 挂载时按当前语言初始化，覆盖无事件启动。  |
| [C33](../../../../../apps/polyclave-app/ui/src/styles/base.css#L11) | **诊断文字难选择** · 确认 | agreed-2/5<br>agy F6、claude F9 | 全局禁止选择，白名单含旧选择器，文件查看器类名已变更。 | 按需限制装饰区，测试复制 SHA、错误和文件正文。  |
| [C34](../../../../../apps/polyclave-app/ui/src/styles/chat.css#L158) | **宿主提示只能看一行** · 确认 | agreed-1/5 · single-source<br>claude F8 | 长文本不换行且裁剪，没有就地展开完整内容。 | 支持展开和复制，验证长错误及键盘操作。  |
| [C35](../../../../../apps/polyclave-app/ui/src/styles/inspector.css#L138) | **未定义的样式变量** · 确认 | agreed-3/5<br>agy F13、dsh F5、minimax F3 | 差异背景引用 ground，悬停边框引用 line-hi，主题缺对应变量。 | 复用现有令牌，校验双主题计算样式。  |
| [C36](../../../../../apps/polyclave-app/ui/src/styles/inspector.css#L2) | **小屏与中间宽度布局** · 部分确认 | agreed-3/5<br>codex F20、dsh F7、agy F13 | 部分控件基础高度偏小，数字输入样式不统一。375 英文四标签本次未溢出，长 SHA 和不同字号仍需测。 | 1440、859 两侧及 375 双语测触控区域、长路径和可见溢出。  |
| [C37](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L524) | **审批不可用原因不持久** · 确认 | agreed-2/5<br>minimax F6、dsh F19 | 暂停直接禁用操作，拒绝错误经全局通知八秒消失。 | 在卡片说明禁用原因和最后一次失败，恢复后清除。  |
| [C38](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L470) | **升级信息与作业上下文不足** · 部分确认 | agreed-1/5 · single-source<br>agy F9 | 主卡未完整展示升级报告与作业分支，不能由此推断宿主未保存。 | 显示可用的分支、范围及升级原因，区分缺失和不适用。  |
| [C39](../../../../../apps/polyclave-app/ui/src/state/store.ts#L89) | **待处理和隐藏项目计数分歧** · 确认 | agreed-2/5<br>codex F13、claude F17 | 界面过滤隐藏项目，侧栏运行数取全量，托盘另读 attention。 | 定义全局和可见范围，比较同一隐藏项目的三处统计。  |
| [C40](../../../../../apps/polyclave-app/ui/src/views/flows.ts#L51) | **预算输入限制与宿主不符** · 确认 | agreed-1/5 · single-source<br>codex F26 | 前端按 parseInt 取前缀并封顶 12，Store 上限为 20。 | 严格解析整数并共享上限，验证 12、13、20、21 和混合文本。  |
| [C41](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L151) | **旧开放票不可见** · 确认 | agreed-1/5 · single-source<br>codex F26 | 先截取最后六张再展示，早期未结票会被挤出。 | 开放项优先并提供完整列表，测试七张以上。  |
| [C42](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L385) | **切换语言丢仓库合并草稿** · 确认 | agreed-1/5 · single-source<br>codex F27 | 快照仅收集标记控件，仓库表单异步重绘未复原。 | 按仓库保存非敏感改动，覆盖加载中切换语言。  |
| [C43](../../../../../apps/polyclave-app/ui/src/views/flows.ts#L216) | **界面硬编码模型策略** · 确认 | agreed-1/5 · single-source<br>claude F16 | 评审模型回退、展示顺序和上下文容量写在前端。 | 由配置提供可变值，保留缺值时的兼容行为。  |
| [C44](../../../../../apps/polyclave-app/ui/src/views/evidence.ts#L27) | **证据分类依赖文字** · 确认 | agreed-2/5<br>dsh F11、claude F16 | 旧 Attempt 写入风险由宿主英文详情识别。 | 引入稳定原因码，保留旧格式兼容并验证翻译变化。  |
| [C45](../../../../../apps/polyclave-app/src-tauri/src/keyring.rs#L55) | **凭据错误分类依赖字符串** · 确认 | agreed-4/5<br>agy F5、dsh F11、codex F18、minimax F9 | 特定通用错误映射为未配置，其他错误有独立分支，不能说全部被吞。 | 传递类型化原因，区分锁定、拒绝、缺失及平台不支持。  |
| [C46](../../../../../apps/polyclave-app/src-tauri/src/keyring.rs#L44) | **掩码重复** · 确认 | agreed-1/5 · single-source<br>agy F5 | 原生尾部已经带圆点，翻译再次添加。 | 只在一端格式化，测试短值与无尾部状态。  |
| [C47](../../../../../apps/polyclave-app/src-tauri/src/keyring.rs#L98) | **原始输入缓冲区生命周期** · 部分确认 | agreed-1/5 · single-source<br>minimax F9 | 规范化结果有清零包装，入参仍为普通字符串，未证实外泄。 | 尽早缩短明文生命周期，验证异常路径无日志残留。  |
| [C48](../../../../../apps/polyclave-app/src-tauri/src/shell.rs#L212) | **原生桥与导航边界** · 待真机 | agreed-3/5<br>agy F14、claude F12 + F13、codex F16 | 主渲染器取得本地连接并可调用密钥命令，外链实现与平台行为需分开验证。没有证据表明远端页面取得权限。 | 分别在 WKWebView 和 WebView2 用隔离配置验证外链交给系统、非主窗口不可调用特权命令，记录允许范围。  |
| [C49](../../../../../apps/polyclave-app/src-tauri/tauri.conf.json#L11) | **两套内容策略需同步** · 确认 | agreed-3/5<br>agy F14、claude F12、minimax F10 | 均允许内联样式且未设 form-action，页面仍有内联样式调用。 | 明确表单目的地与对象策略，迁移样式后再收紧，测双端渲染。  |
| [C50](../../../../../apps/polyclave-app/ui/src/views/elements.ts#L11) | **通用 DOM 属性赋值面宽** · 部分确认 | agreed-1/5 · single-source<br>dsh F18 | 辅助函数接受任意属性名，未证实现有不可信文本可选择危险属性。 | 限制可写属性并保留文本节点与链接校验。  |
| [C51](../../../../../apps/polyclave-app/src-tauri/src/shell.rs#L22) | **桌面连接固定端口** · 确认 | agreed-1/5 · single-source<br>agy F1 + F11 | 探测和启动使用固定 4310，不能直接跟随其他端口。 | 统一受信配置与策略，测试非默认端口及已占用时的明确错误。  |
| [C52](../../../../../apps/polyclave-app/ui/src/api/sse.ts#L8) | **IPv6 回环判断不一致** · 部分确认 | agreed-1/5 · single-source<br>dsh F14 | 回环判断包含 IPv6，信任判断的 HTTP 分支仅接受 IPv4。未确认支持 IPv6 服务。 | 统一支持矩阵，保持精确来源校验。  |
| [C53](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L107) | **二维码可沿用旧票** · 确认 | agreed-1/5 · single-source<br>codex F19 | 重新打开仍绘制 lastPairing，缺地址也会显示创建成功。 | 按到期和消费状态清除，缺地址先提示配置。  |
| [C54](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L463) | **设备端仍展示所有者操作** · 部分确认 | agreed-1/5 · single-source<br>codex F19 | 删除与评审发送入口未据设备权限裁剪，展示不等于授权。 | 根据宿主返回的能力隐藏不可用操作，保留服务端拒绝测试。  |
| [C55](../../../../../DESIGN.md#L15) | **设计说明与现状不一致** · 确认 | agreed-4/5<br>agy F15、claude F15、dsh F17、minimax F11 | 文档写有桌面锁回收入口并混有旧版说明，当前状态栏缺少对应操作。 | 将已交付、暂停和规划拆开，逐项复核布局数字、发布语义及产品说明。  |
| [C56](../../../../../.github/workflows/check.yml#L40) | **原生和候选版本验收缺口** · 部分确认 | agreed-3/5<br>agy F15、claude F18、codex F22 | 现有脚本覆盖模拟浏览器，不能代替原生桥与实际守护进程联合验收。 | 按候选提交保存双尺寸、双主题及原生端结果。  |
| [C57](../../../../../apps/polyclave-app/ui/package.json#L10) | **独立检出缺 UI 环境** · 部分确认 | agreed-2/5<br>claude F20、codex F22 | 此检出缺 node_modules，默认 Playwright 浏览器缺失。已用主检出依赖与系统 Chrome 验证，不能推断所有 Worker 都无法运行。 | 启动前报告依赖及浏览器通道，提供锁定的离线环境。  |

## Cut

| 编号与首个锚点 | 机制与状态 | 原报告 | 证据与限定 | 修复及验收建议 |
|---|---|---|---|---|
| [C58](../../../../../apps/polyclave-app/ui/src/app.ts#L333) | **无行为的 Auto 开关** · 确认 | agreed-4/5<br>agy F17、claude F21、codex F24、minimax F13 + F17 | 仅改变标签与按下状态，发送不读取它。 | 移除空开关和关联文案，保留评审发送。 约 30 行 |
| [C59](../../../../../apps/polyclave-app/ui/index.html#L95) | **重复模型入口** · 部分确认 | agreed-1/5 · single-source<br>claude F22 | 顶部与编辑区均能操作模型，布局可达性可能不同。 | 确认手机和键盘均有入口后再合并。 约 10 行 |
| [C60](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L19) | **状态翻译分支** · 部分确认 | agreed-1/5 · single-source<br>claude F23 | 分支在使用中，大量状态与键同名。 | 用类型化映射覆盖例外及未知状态。 约 40 行 |
| [C61](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L505) | **删除设置草稿恢复** · 驳回 | agreed-1/5 · single-source<br>claude F24 | 语言切换会重建表单，现存恢复逻辑保护未提交修改。 | 保留并补齐仓库草稿，参见 C42。 保留约 25 行 |
| [C62](../../../../../apps/polyclave-app/ui/src/api/client.ts#L20) | **旧版协议回退** · 部分确认 | agreed-1/5 · single-source<br>claude F25 | 旧字段仍有兼容用途，未证明所有部署都同版。 | 先确定版本下限及供应商支持，再移除不可达回退。 约 10 行 |
| [C63](../../../../../apps/polyclave-app/ui/src/styles/base.css#L14) | **旧翻译键与选择器** · 确认 | agreed-4/5<br>agy F17、claude F26、dsh F15、codex F24 | 旧文件等类名与实际 DOM 不符，双语重复文案不必然无调用。 | 逐键查动态引用，保留两种语言并测复制选择。 约 12 行翻译及 3 个选择器 |
| [C64](../../../../../apps/polyclave-app/ui/src/motion/spring.ts#L14) | **闲置动画、DOM 和 API 辅助代码** · 部分确认 | agreed-4/5<br>minimax F14、agy F17、dsh F15、codex F24 | play 与 el 缺少外部调用，图标和包装器需分别排除动态引用。 | 以导出和调用清单逐个移除，保留在用预设和差异接口。 约 30–60 行，含部分样式重叠 |
| [C65](../../../../../apps/polyclave-app/ui/src/motion/smooth-caret.ts#L1) | **自绘光标** · 部分确认 | agreed-1/5 · single-source<br>agy F17 | 主界面实际挂载，输入法影响未实测。 | 先验证原生光标、中文组合输入及无障碍表现。 约 33 行 |
| [C66](../../../../../apps/polyclave-app/ui/src/views/inspector.ts#L300) | **议会入口和轮询** · 部分确认 | agreed-4/5<br>agy F16、claude F27、codex F23、minimax F15 | 审查页有真实操作且会请求列表。 | 按能力延迟挂载，保留待决定项目访问与计数。 约 119 行界面 |
| [C67](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L158) | **Mesh 设置与请求** · 部分确认 | agreed-4/5<br>agy F16、claude F27、codex F23、minimax F15 | 并发设置和撤销仍可达。 | 隐藏前保留撤销通道及已有节点管理。 约 55 行 |
| [C68](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L215) | **通知设置** · 部分确认 | agreed-2/5<br>claude F27、minimax F15 | 有新增和测试路径，不能据近期未用判断停用。 | 先核实在用渠道及移除能力，见 C19。 约 28 行 |
| [C69](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L246) | **演进与技能设置** · 部分确认 | agreed-4/5<br>agy F16、claude F27、codex F23、minimax F15 | 有应用、回滚和保存动作。 | 按需加载，确保既有技能可管理、已应用变更可回滚。 约 36 行 |
| [C70](../../../../../apps/polyclave-app/ui/src/views/settings.ts#L283) | **社区草稿入口** · 部分确认 | agreed-4/5<br>agy F16、claude F27、codex F23、minimax F15 | 预览可写入授权，隐藏入口不能撤销已存设置。 | 先落实 C18，再决定停用范围。 约 14 行 |
| [C71](../../../../../apps/polyclave-app/ui/src/motion/index.ts#L25) | **宠物舞台** · 部分确认 | agreed-3/5<br>agy F16、codex F23、minimax F16 | 当前确实挂载，暂停规划不等于运行时不可达。 | 先按设置延迟挂载并处理 C29，整块移除需产品决定。 模块 437 行 |
| [C72](../../../../../apps/polyclave-app/ui/src/app.ts#L126) | **删除手机面板切换** · 驳回 | agreed-1/5 · single-source<br>minimax F17 | 手机隐藏记忆快捷按钮，但审批跳转和记忆流程仍调用 setPanel。 | 保留共享导航，不按隐藏按钮推断分支无用。 保留约 3 行 |
| [C73](../../../../../apps/polyclave-app/src-tauri/src/shell.rs#L49) | **托盘重复探测** · 部分确认 | agreed-1/5 · single-source<br>agy F18 | 连接检查和 attention 请求叠加，后台通知仍有用途。 | 合并请求前验证重启与凭据轮换，保留退出后的状态语义。 约 5–15 行 |
| [C74](../../../../../apps/polyclave-app/src-tauri/src/lib.rs#L1) | **移动端入口** · 部分确认 | agreed-1/5 · single-source<br>agy F18 | 仅移动目标启用，桌面无调用不等于所有目标无用。 | 确认目标平台计划后处理库入口和构建配置。 约 10 行 |
| [C75](../../../../../apps/polyclave-app/src-tauri/src/shell.rs#L62) | **桌面与 CLI 启动流程重复** · 部分确认 | agreed-1/5 · single-source<br>agy F18 | 两处都涉及启动，但进程归属和退出约束不同。 | 抽取共享探测逻辑，保留各自生命周期测试。 桌面涉及约 77 行，净减待定 |

## 核验范围

M4 索引数字位置命中 30/32。按范围或单行计，只有文件名的不计，命中符号不代表结论成立。M4 F10 的 CSP 位于配置第 11 行，第 9 行为窗口。F17 的设置页 69–97 行是凭据区，手机隐藏规则见 composer.css 第 148 行。工作区离线测试 804 项通过，UI 类型检查、构建及 POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser 通过。未在 原生 WebView、Windows、真实厂商或用户安装上验证。跨模块仅追踪相关调用，原报告的未读范围见各自 Not Checked。下列命令仅覆盖错误映射与网页链接处理，不能替代右栏验收。

| 编号 | 归属 | 基线命令 | 待验证 |
|---|---|---|---|
| S6-C22 | 6 · 原生凭据 | `cargo test --offline --locked -p polyclave-app masked_from_result_distinguishes_unconfigured_from_real_errors` | 在隔离的 macOS 与 Windows 测试账户写入、读取、移除临时条目，确认运行中和重启后均失效，区分拒绝与不存在。 |
| S6-C48 | 6 · 桌面桥 | `cd apps/polyclave-app/ui && POLYCLAVE_BROWSER_CHANNEL=chrome node tests/markdown-safety.mjs` | 分别在 WKWebView 和 WebView2 用隔离配置验证外链交给系统、非主窗口不可调用特权命令，记录允许范围。 |
