# Site Runner 2.0 本地验证版

本程序使用独立标识 `com.siterunner.lab`，与 0.4.4 并存。任务只访问内置回环站点。日常任务、私人脚本、账号档案和旧版更新渠道仍由 0.4.4 管理。请保留原版。

## 试用

1. 打开 Site Runner Lab。首次使用可在设置选择「暂不」，无需开启登录自启。
2. 在没有当天计划的新库中，进入自动化，点击「5 秒后运行一次」。关窗会释放页面，后台继续运行。重新打开应用或用托盘恢复。
3. 当天应显示完成 2/3，一项原本已签，一项新写入。记录中有两条即时告警和一条手机日报。默认全部模拟接收。
4. 在首页选择「模拟重新登录」。恢复后完成 3/3，累计写入两次，原日报仍保留 2/3。若提交结果未知，只能核对。
5. 在记录中按归属日期、任务和结果查找每次尝试。清理先预览，十分钟内复核。仅清理过期明细，保留未知结果、任务、写入计数和防重登记。
6. 退出请使用设置或托盘中的退出命令。不要把临时构建用于日常自启。

自动化支持场景、档案标识、分组、批量移动、复制和停用。全局每日计划接管启用项，暂停后恢复任务自身的手动、分组或五段 Cron 计划。规则导出取当前搜索范围，导入作为停用副本。请只使用虚构名称和档案标识。

## 构建与回归

从仓库根目录运行。需要 Rust stable、Tauri 2 系统依赖、Node 24、pnpm 和 Microsoft Edge。以下命令使用 POSIX shell。

```sh
export CARGO_TARGET_DIR="$PWD/target"
pnpm install --frozen-lockfile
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

`target/debug/runnerctl --help` 列出单次运行与查询命令。用 `--user-data` 指定独立验证目录。CLI 单次运行和窗口互斥。请勿指向正式数据库。长稳验证使用 `target/debug/runnerctl soak <全新目录>`，按 UTC 整点运行，检查 progress.jsonl，在目录中创建 STOP 可中止。

`runnerctl cli <验证目录>` 和 `runnerctl mcp <验证目录>` 通过标准输入输出逐行处理 JSON。前者可依次输入以下请求。后者用 MCP tools/call 调用同名工具。

```jsonl
{"name":"contract"}
{"name":"validate","arguments":{"version":"checkin/v2","id":"demo","expected":0,"request":"demo-1","name":"ready","cron":"0 9 * * *"}}
```

save_draft 复用 validate 参数，默认拒绝。设置里可按 CLI 或 MCP 接口授权 24 小时或撤销。同一接口内不区分进程身份。草稿保存后仍禁用，试运行和激活分开确认。契约见 [contract.json](contract.json)。

## 通知

默认只产生模拟回执。验证版数据目录下的 channels.private.json 会在启动时启用自定义投递，可选字段为 desktop 布尔值、ntfy_url 服务根地址、topic、token 和 webhook。远程地址使用 HTTPS。Unix 文件权限应为 600。配置生效后模拟任务也会向所配渠道发送消息，只有在获准的测试环境中才可启用。不要将配置放进仓库或分享。格式错误会暂停投递，修复后重启。系统或服务接收请求仍需在设备上核对显示效果。

参见 [验收记录](VALIDATION.md) 与 [旧版回归索引](BASELINE.md)。
