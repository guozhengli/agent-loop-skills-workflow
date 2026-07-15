# macOS 本地应用包测试指南

## 适用范围

当前发行包只支持 Apple Silicon（arm64）Mac。应用使用系统浏览器展示 Workbench，本地 API、SQLite 数据库和日志都保留在当前用户目录中。

构建产物位于：

```text
dist/macos/AI Loop Dev Workbench.app
dist/macos/AI-Loop-Dev-Workbench-<version>-arm64.dmg
```

## 构建

在仓库根目录运行：

```bash
./scripts/build-macos-app.sh 0.1.0
```

构建脚本会执行前端 `npm ci`、生产构建、Rust arm64 release 构建、app bundle 组装、ad-hoc codesign 和 DMG 生成。构建机器需要安装 Node.js、Rust 的 `aarch64-apple-darwin` target 和 Xcode Command Line Tools；最终使用应用的机器不需要 Node.js 或 Rust。

## 自动化验收

```bash
./scripts/test-macos-packaging-structure.sh
./scripts/test-macos-app.sh
```

真实 smoke test 默认设置 `WORKBENCH_NO_OPEN=1`，不会弹出浏览器。它会在临时 HOME 中启动应用，并验证：

- 内置 API 是 arm64 Mach-O；
- app 的 ad-hoc 签名有效；
- `/api/health` 和同源首页可访问；
- SQLite 只写入临时 Application Support；
- 重复启动仍只有一个 API 进程；
- DMG 可以挂载，并包含 `.app` 与 Applications 快捷方式；
- 测试结束后 API、挂载点和临时目录被清理。

也可以显式指定产物：

```bash
./scripts/test-macos-app.sh \
  "dist/macos/AI Loop Dev Workbench.app" \
  "dist/macos/AI-Loop-Dev-Workbench-0.1.0-arm64.dmg"
```

## 手动安装与运行

1. 双击 DMG。
2. 将 `AI Loop Dev Workbench.app` 拖到 Applications。
3. 首次运行应用，默认浏览器会打开本地 Workbench。
4. 数据库位于 `~/Library/Application Support/AI Loop Dev Workbench/data/workbench.db`。
5. 日志位于 `~/Library/Application Support/AI Loop Dev Workbench/logs/workbench.log`。

重复双击应用只会再次打开现有页面，不会启动第二个数据库写入进程。关闭浏览器不会停止后台 API；需要停止时，可在活动监视器中结束 `workbench-api`。

## 建议的产品测试顺序

安装后建议按下面顺序验证完整 MVP：

1. 注册一个没有秘密文件的本地测试项目。
2. 输入一条模糊需求，确认需求发现策略及中文展示。
3. 完成需求、架构、UI、测试和决策边界等固定问题。
4. 检查并分别确认范围、设计、事实源冻结和交付计划。
5. 查看生成的 Task Loop Contract，确认前检查执行按钮仍被锁定。
6. 确认合同后运行任务，观察规划、执行、验证、独立审查和证据时间线。
7. 在证据页检查变更摘要、验证结果和产物完整性。
8. 先测试“请求变更”，完成 Change Intake 并确认新的替代合同。
9. 再用另一个测试需求走“接受”，检查知识候选和一次性反馈。

请使用专门的临时 Git 项目测试，不要一开始就指向重要或包含秘密的工作目录。当前 MVP 仍以个人本地可信项目为安全边界。

Finder 启动应用时不会加载交互式 shell 配置。launcher 会显式设置一个受限 `PATH`，包含 ChatGPT 应用资源目录、`~/.local/bin`、`~/.cargo/bin`、Homebrew、`/usr/local/bin` 和系统目录，以便后端找到 Codex CLI。它不会加载 shell profile、扫描凭证目录或读取 `.env`。

## Gatekeeper 说明

当前包只做 ad-hoc 签名，**未公证**，不适合公开互联网分发。Gatekeeper 可能阻止首次启动。仅在确认 DMG 来自可信本地构建后，在 Finder 中按住 Control 点击应用，选择“打开”，再确认一次；也可以在“系统设置 → 隐私与安全性”中批准本次启动。

不要通过关闭 Gatekeeper 的全局保护来运行此测试包。Developer ID 签名、Apple notarization、公证票据 stapling 和正式发布渠道仍是后续工作。

## 故障定位

如果浏览器没有打开，先检查：

```bash
tail -n 100 "$HOME/Library/Application Support/AI Loop Dev Workbench/logs/workbench.log"
curl --fail http://127.0.0.1:4317/api/health
```

若 `4317` 端口已被其他程序占用，先停止占用进程再重新打开应用。测试脚本使用隔离端口，不会读取仓库中的 `.env` 或任何 token 文件。

## 仍未完成

- Developer ID 正式签名、Apple 公证与公开下载渠道；
- Tauri 原生窗口、菜单栏退出和应用内后台服务管理；
- Intel Mac 或 universal binary；
- 自动更新；
- UI 变更任务的通用浏览器验证执行器；
- OS 级文件系统和网络沙箱强化；
- Claude Code adapter；
- 最终无障碍与完整键盘导航审计；
- 事实源可视化 diff、行级 diff 评论和多用户协作；
- CI/CD、云端 runner、K8s/VM 发布和移动端应用。
