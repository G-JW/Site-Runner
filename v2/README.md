# Site Runner 2.0 本地验证版

本程序使用独立标识 `com.siterunner.lab`，与 0.4.4 并存。任务只访问内置回环站点。日常任务、私人脚本、账号档案和旧版更新渠道仍由 0.4.4 管理。请保留原版。

## 试用

1. 打开 Site Runner Lab。首次使用可在设置选择「暂不」，无需开启登录自启。
2. 在没有当天计划的新库中，进入自动化，点击「5 秒后运行一次」。关窗会释放页面，后台继续运行。重新打开应用或用托盘恢复。
3. 当天应显示完成 2/3，一项原本已签，一项新写入。记录中有两条即时告警和一条手机日报。默认全部模拟接收。
4. 在首页选择「模拟重新登录」。恢复后完成 3/3，累计写入两次，原日报仍保留 2/3。若提交结果未知，只能核对。
5. 在记录中按归属日期、任务和结果查找每次尝试。清理先预览，十分钟内复核。仅清理过期明细，保留未知结果、任务、写入计数和防重登记。
6. 退出请使用设置或托盘中的退出命令。不要把临时构建用于日常自启。

自动化支持场景、档案标识、分组、批量移动、复制和停用。全局每日计划接管启用项，关闭每日计划后按任务自身的手动、分组或五段 Cron 计划运行。「暂停全部自动计划」保留已到期任务，跳过暂停期间的触发。每日补跑可选，普通 Cron 默认只在触发分钟内运行。规则导出取当前搜索范围，导入作为停用副本。请只使用虚构名称和档案标识。

手动批次可以按分组、筛选、勾选或全部启用项执行。默认并发上限 3，可在「自动化」设为 1 至 10，应用于桌面、计划和命令行。每组任务共用一个浏览器，每个任务使用独立上下文。同一档案、不同浏览器和不同执行类型分组运行。同档案保持原有顺序，每组全部完成后再领取下一组。停止只取消尚未开始的任务。重试失败项不包括结果未知的任务。任务可以明确选择 Edge、Chrome 或托管 Chromium，需要对应浏览器已安装。模拟使用临时上下文。

在任务编辑器中点击「预览未来三次计划」查看生效来源、时区和触发时间。Agent 草稿也可以预览，已启用的版本使用保存的时区。暂停时显示原计划时间，恢复后跳过暂停期间的任务。历史中的「执行过程」按阶段列出从开始到该步的毫秒数，记录随尝试一起清理。

模板编辑器的「可视化步骤」使用 0.4.4 的流程格式。可以添加、移动、删除步骤并预览脚本。仅原样生成的脚本能还原成步骤，手写或格式化后的代码需要确认替换。填入的值会进入模板和导出文件，请勿输入隐私信息。

在「自动化 → 脚本模板」管理六个旧版模板。支持双语编辑、复制和旧版 JSON 预览。恢复默认会替换整个模板库。点击「录制 Edge 模拟页」只应操作本机模拟页面，关闭录制浏览器后预览，选择替换并保存才会修改模板。模板不会变成可执行任务。可用 `node v2/templates.mjs` 从公开的旧版定义同步内置模板。

失败截图仅来自隔离的模拟页面，按需在历史中查看。自动清理默认关闭。启用后首次清理不早于一天后，核心空闲时按所选天数清理尝试及相应截图。设置页可手动查询 GitHub 的正式版信息，验证版不会下载或安装旧版更新。

`runnerctl verify-update <签名清单> <本机平台安装包>` 只做离线校验，不解包、不安装。沿用旧版公开 Ed25519 验签密钥和签名信封结构。验证版使用独立 schema 2，拒绝旧版 Electron 清单、预发布版、非本主版本和非升级版本。每个平台和架构只能有一个包，名称按 Site-Runner-版本-平台-架构.扩展名 校验，平台与扩展名分别为 darwin/zip、win32/exe、linux/AppImage。Linux 格式为本次验证假设，正式发布前仍需确认。检查文件长度和 SHA-256，结果仅对应检查时的文件，安装前必须重新校验。没有发布正式 2.0 清单或安装包。

运行时窗口显示当前任务与执行阶段。关窗不会中断，重开可读取当前阶段。阶段信息只接受固定字段，完成或异常退出执行器后清除。

## 构建与回归

从仓库根目录运行。需要 Rust stable、Tauri 2 系统依赖、Node 24、pnpm 和 Microsoft Edge。以下命令使用 POSIX shell。

```sh
export CARGO_TARGET_DIR="$PWD/target"
pnpm install --frozen-lockfile
node v2/build-editor.mjs
cargo build --locked --manifest-path v2/Cargo.toml
cargo test --locked --manifest-path v2/Cargo.toml
node --test --test-concurrency=1 v2/tests/*.test.mjs
target/debug/site-runner-lab --smoke --no-tray
target/debug/site-runner-lab --smoke --cycles
target/debug/site-runner-lab --smoke --measure
```

冒烟测试前先退出其他验证版实例。测试使用临时数据库和模拟通知。cycles 重复开关 50 次，measure 在恢复关窗后驻留 65 秒供外部采样。交互运行时省略参数。手动录制试验可用 `node v2/record.mjs` 打开回环页和 Inspector，勿输入个人资料。

macOS 可从空的目标应用路径运行以下命令。生成的本机临时签名包包含 Node、Playwright 和验证程序，仍依赖系统 Edge。

```sh
cargo build --manifest-path v2/Cargo.toml --locked --release --features custom-protocol
node v2/mac-lab.mjs
```

## CLI 和 Agent

`target/debug/runnerctl --help` 列出单次运行与查询命令。用 `--user-data` 指定独立验证目录。CLI 单次运行和窗口互斥。请勿指向正式数据库。不开桌面时，可从外部显式调用 `runnerctl --run-due`，处理本次唤醒时已到期的任务与消息后退出。被桌面占用返回 3。无需同时启用两种触发方式。本命令不注册系统任务，没有常驻窗口接收桌面通知点击。长稳验证使用 `target/debug/runnerctl soak <全新目录>`，按 UTC 整点运行，检查 progress.jsonl，在目录中创建 STOP 可中止。

`runnerctl cli <验证目录>` 和 `runnerctl mcp <验证目录>` 通过标准输入输出逐行处理 JSON。前者可依次输入以下请求。后者用 MCP tools/call 调用同名工具。

```jsonl
{"name":"contract"}
{"name":"validate","arguments":{"version":"checkin/v2","id":"demo","expected":0,"request":"demo-1","name":"ready","cron":"0 9 * * *"}}
```

在「自动化 → 录入网址」可只填公开的 HTTPS 网址，保存后按缺项逐步补充时区、登录和当日完成的判断依据。资料按版本存入本机验证库，旧版本会保留。「查看变更与计划」可核对上一版以来变动的字段。填写时区和 Cron 后可预览三次计划时间。请勿填入账号、密码、令牌、私有链接或真实页面内容。录入不会访问站点，资料齐全后仍禁止试运行和发布。接口可读 contract.siteIntake.schema，下面的请求仅校验，响应中 missing 列出待补字段。首次保存用 expected=0，更新时传当前版本号和新的 request。

```jsonl
{"name":"validate","arguments":{"version":"checkin/v2","id":"example","expected":0,"request":"example-1","name":"site","cron":"","site":{"url":"https://example.invalid/visit"}}}
```

save_draft 复用 validate 参数，默认拒绝。「设置 → 本机 Agent 接入」中，CLI 的 24 小时授权覆盖当前用户的命令行调用。MCP 客户端先发送 initialize，在响应的 result.instructions 中查看 mcp- 开头的配对码。请在 10 分钟内核对配对码并单独授权该连接，最长有效 24 小时，可提前撤销。正常关闭标准输入会清除授权。意外退出的记录可能保留至过期，新进程无法复用。旧版 MCP 接口级授权不再生效。配对用于区分本机连接，不能防御能直接修改当前用户数据库的程序。草稿保存后仍禁用，试运行和激活分开确认。授权期间可用 trial_report 传入 id 和 request 查询试运行结果。设置页展示最近 20 次权限检查。契约见 [contract.json](contract.json)。

## 通知

默认只产生模拟回执。验证版数据目录下的 channels.private.json 会在启动时启用自定义投递，可选字段为 desktop 布尔值、ntfy_url 服务根地址、topic、token 和 webhook。远程地址使用 HTTPS。Unix 文件权限应为 600。设置中可逐渠道发送测试，真实配置需再确认一次。配置生效后模拟任务也会向所配渠道发送消息，只有在获准的测试环境中才可启用。不要将配置放进仓库或分享。格式错误会暂停投递，修复后重启。系统或服务接收请求仍需在设备上核对显示效果。

参见 [验收记录](VALIDATION.md) 与 [旧版回归索引](BASELINE.md)。

## 私有快照

`runnerctl backup-lab <验证库文件> <全新目录>` 将 SQLite 一致性副本写入 snapshot.sqlite。`runnerctl restore-lab <snapshot.sqlite> <全新目录>` 在新目录创建暂停状态的 runner.sqlite，保留防重登记，取消待发消息、未开始的手动任务、历史清理策略和 Agent 授权。恢复副本不会自动替换工作库。不包含外置配置文件和外部浏览器档案。数据库可能包含模板、截图或旧库私密配置，请仅在受保护的本地目录使用。恢复历史副本之前必须另行保留并核对快照之后的动作，避免重复操作。

2.0 验证库跨版本回退用 `runnerctl rollback-lab <升级前的 snapshot.sqlite> <切换后停机备份的 snapshot.sqlite> <全新目录>`。请使用同一库、从本版起通过 backup-lab 产生且带校验和的两份可信备份。新目录恢复第一份的设置，合入第二份新增的防重记录，确认状态只会从未决变成已确认。恢复后调度暂停，不沿用 Agent 授权和待发消息。只报告总数与未决数量。两份原始备份均应保留，切换后新增的执行历史以第二份为准。此操作不覆盖原安装、浏览器档案或数据库。

旧版影子迁移演练使用 `runnerctl shadow <合成的旧库文件> <全新目录>`，用 `runnerctl rollback <影子目录>` 输出恢复副本。渠道只建立停用的映射和复核清单，旧格式、请求头和授权需要复查。不要直接替换日常数据库。

使用 `runnerctl preview-channels <影子目录>` 核对备份中的渠道编号、类型、原策略、原启用状态和是否支持转换。只在同一份可信备份上使用 `runnerctl stage-channels <影子目录> <全新私有目录> <编号> [另一编号]`，每类最多选一个 ready 为 true 的渠道。两步均校验 before.sqlite 的校验和，拒绝未启用或不支持的配置。生成的 channels.review.json 含明文凭据，禁止分享、同步或提交。Unix 目录权限 700，文件权限 600，Windows 请使用仅自己可访问的目录。原策略仅映射到手动通知，计划通知和站点名发送关闭。程序不会加载审核文件，也不会在转换时测试或激活渠道。

## 旧版便携文件

用 `runnerctl portable preview <文件...>` 检查站点规则、模板和完整配置，可各提供一份。输出仅含数量。用 `runnerctl portable stage <全新目录> <文件...>` 在内存中校验，写出停用的 legacy.sqlite 和重新生成的便携文件。另可显式使用 stage-settings 应用配置偏好，定时运行仍关闭。重名项自动编号，单文件不超过 10 MB，每类至多 500 项。仅供离线整理，验证版不会执行这些文件中的脚本。站点地址和手写脚本可能含有私密信息，分享前请逐项检查。

模板页的「打开代码编辑器」按需加载本地 Monaco。提示类型取自旧版 ScriptCodeEditor，格式化由 Prettier 完成。源文件编译前请运行 `node v2/build-editor.mjs`。生成的前端资源不进 Git。Windows 和 Linux 使用 `node v2/package-lab.mjs` 组装验证目录，依赖系统 WebView 和图形会话。

`runnerctl browsers` 只报告浏览器是否存在，`runnerctl install-chromium` 显式安装托管 Chromium 到验证版专用缓存。设置中也可在检查后确认下载。没有可用的指定浏览器时任务会失败，不会自动切换登录环境。

在自动化编辑器中选择“只访问”可设置 0–60000 毫秒停留时间和验证页检测。此模式只打开模拟页面，不申请签到许可。关闭检测时，访问成功仅表示页面已就绪。

## 旧脚本兼容试运行

`runnerctl legacy-trial --trusted-stdin` 从标准输入读取最多 1 MiB 的旧版 TypeScript，在临时 Edge 上下文打开本机模拟签到页，提供 page、log、空 config 与 expect。仅供已审阅的可信代码使用。脚本在本机 Node 进程中运行，可以访问本机文件和网络。页面路由限制不构成代码沙箱。请勿传入外部未审脚本、账号或凭据，返回说明会写入标准输出。

正常返回（包括 false）标记为 EXECUTED，仅代表执行成功。抛错报告 SCRIPT_ERROR，log 只计数，返回说明上限为 1000 字符。此命令不接入自动调度、Agent、业务签到或日报。示例只验证模拟按钮可见性。

```sh
printf '%s' 'export default async function run({ page, expect }) { await expect(page.getByRole("button")).toBeVisible(); return false; }' | runnerctl legacy-trial --trusted-stdin
```

桌面核心在验证版数据目录记录 service.log，按 10 MiB 轮换并保留三份归档。仅记录 Unix 秒和固定事件类型。不同通知渠道可同时投递，同一渠道一次只发一条。明确退出时等待在途发送结束并保存回执，系统通知的点击监听不阻止退出。

「设置 → 系统自动化向导」根据本机 runnerctl 与验证版数据路径生成当前用户的 launchd、Windows 任务计划或 systemd 用户定时器示例。仅生成文本，先退出桌面再运行同目录命令。每天唤醒一次不能覆盖一天多个触发点。只处理到期任务时请对齐触发时间，普通 Cron 过了触发分钟会记为错过。指定站点会运行停用项。请勿将含本地路径的命令公开。撤销时先停用再移除。

新建的私有快照、迁移前副本和回滚前副本均生成同名 .sha256 校验文件，请随数据库一并保留。恢复遇到校验不符、异常校验文件或未合并的写入日志会停止。旧快照缺少校验文件时会输出提示，继续使用 SQLite 完整性检查。校验文件只检查意外改动，不能证明来源可信。仅恢复自己的可信副本。

录制开始时，后台核心在内存保留当时的模板副本。关闭主窗口不会取消 Edge 模拟页录制。重新打开「自动化 → 脚本模板」可恢复这份副本并查看进度或录制结果，明确选择替换后才改变编辑内容。放弃、保存模板或退出验证程序会结束并释放该录制。关窗后重新打开模板库会优先恢复最近编辑的双语字段、脚本和未应用的可视化步骤。录入网址时的未保存内容可通过「录入网址」恢复。两种编辑器各保留一份内存草稿，保存、取消编辑或完全退出程序后清除。

Webhook 默认沿用验证版的 v2 格式。旧接收端可在 channels.private.json 中设置 `"webhook_format":"legacy"`，以 JSON POST 接收 0.4.4 的 title、body、level、timestamp 字段。时间戳固定为事件产生时间。手动批次额外包含 batch 的 total、success、failed、failedSites。默认 failedSites 为空数组，只有显式添加 `"webhook_site_names":true` 时才把失败任务显示名写入事件快照并投递给旧版 Webhook。名称可能包含个人信息，使用前请检查。切换格式或名称授权会取消该渠道尚未发送的旧版次消息。当前不读取旧自定义请求头和方法。

在 channels.private.json 中，scheduled 默认为 true。设为 false 会关闭计划告警和日报的实际投递，保留应用内结果。ntfy_manual 和 webhook_manual 独立控制手动单站及批次通知，省略即关闭。normal 只发正常完成，alert 只发故障或用户停止，all 两类都发。未尝试任何任务时不产生批次消息。手动消息不计入日报。CLI 只发送本次批次，失败重试由后续后台或到期唤醒处理。

## 验证版备份清理

默认不自动删除备份。仅在专用的本机备份父目录下运行 `runnerctl preview-backups <父目录> 30`。30 表示保留天数，允许 1–3650。预览返回候选数量、数据库字节数、有效期和 token。确认后在十分钟内运行 `runnerctl clean-backups <同一父目录> 30 <token>`。操作会永久删除命中的私有快照和对应校验文件，预览后请勿同时修改备份目录。

只检查直属子目录中的 snapshot.sqlite 与 snapshot.sqlite.sha256。保留按校验文件时间排序的最新有效快照（含并列），跳过链接、带额外文件的目录及校验不符的副本。候选变动时需要重新预览。不会递归清理浏览器档案、影子迁移目录或回滚副本。
