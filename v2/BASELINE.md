# 0.4.4 → 2.0 回归入口

基线 3898657，macOS arm64，Node 24。旧入口仍由根目录构建。下表是验收索引，测试名相对 tests/，省略 .test.ts。跨平台、安装版和真实系统操作须另验。

|编号|回归入口|保留行为与人工检查|
|---|---|---|
|F01|data-service, folders, site-rules|分组、未分类、导入范围、忙碌保护、筛选和批量移动|
|F02|visual-configuration, task-lifecycle|替换确认、草稿、试跑隔离、登录和编辑计划|
|F03|playwright-automation, task-lifecycle|新访问停留 5 秒，可调 0–60 秒。旧 TS 正常返回含 false 均成功，抛错失败，说明截至 1000 字符。复核 Monaco 和挑战识别|
|F04|script-templates, template-files, template-storage, recorder-service, recording|六模板、复制隔离、冲突与原子导入，任务和模板录制及放弃|
|F05|browser-service, profile-service, profile-persistence, profile-shutdown|托管、Chrome、Edge 路径与档案隔离，登录录制互斥|
|F06|batch-runner, concurrency, automation-runner|各范围、限流、停止、释放、失败后继续，分母为实际尝试|
|F07|scheduler, daily-schedule, scheduled-notifications|全局每日接管启用空闲站点含仅手动，补跑排除当日已有运行。关闭后看站点和分组 Cron。旧领取日期无法证明逐项完成|
|F08|cli, runtime, system-automation|全部、站点、目录、列表、显示模式、帮助、数据目录与环境变量，JSON 和退出码 0/1/2/3，同目录互斥，指定禁用项可运行|
|F09|data-service, logging|本地日期、每页 50、末尾 1000 条各 4000 字、截图和删除语义|
|F10|notification-providers, notification-service, scheduled-notifications|原 ntfy 发往 topic 路径，标题在请求头。Webhook 固定载荷，批次筛选与测试、空批次静默、最近 100 条回执|
|F11|configuration, site-rules, template-files|三格式、10 MB、每类 500、排除私密字段、导入停用、回滚|
|F12|cleanup, logging|十分钟复核、链接保护、默认关闭、历史 90 天与备份 30 天、10 MiB 轮换三份|
|F13|menu-bar, runtime-ipc, worker-lifecycle|旧版仅 macOS 关窗常驻。核对语言外观、单实例、资源退出次序|
|F14|updates, paths|检查、校验、安装确认、回退、手动路径与签名升级|

从根目录执行 node --test v2/tests/lab.test.mjs 和 pnpm exec vitest run --config v2/edge.config.ts --no-file-parallelism。Edge 配置只在测试中覆盖 Chromium 启动渠道，使用用例的临时档案。故障夹具使用临时 SQLite、可切换业务日、回环 HTTP、丢弃响应和可指定返回码的通知替身。强杀测试只证明夹具能保留现场，生产恢复另验。

本机记录：并行执行 123 通过、1 失败（task-lifecycle 的 600 ms 用例）。保持超时不变串行执行 124 通过、0 失败。新增夹具 3 通过、0 失败。Windows、Linux、安装版及三端性能数据待验。
