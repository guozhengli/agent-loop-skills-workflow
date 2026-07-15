# macOS Local Bundle Implementation Plan

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development (if subagents available) or superpowers:executing-plans to implement this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 生成无需 Node/Rust 运行环境、可双击启动的 Apple Silicon `.app` 和 `.dmg`，复用现有 React/Axum/SQLite Workbench。

**Architecture:** Axum 在发行模式下同源提供现有 API 与 Vite 静态资源。macOS app bundle 使用最小 launcher 管理 Application Support 目录、单实例、健康等待和系统浏览器打开；Rust API 保持独立内置二进制。

**Tech Stack:** Rust/Axum, tower-http ServeDir, React/Vite, POSIX shell, macOS Info.plist, codesign, hdiutil

---

## 文件结构

```text
apps/workbench-api/src/config.rs                 # 环境覆盖与 macOS 默认数据路径
apps/workbench-api/src/app.rs                    # 可选静态资源 fallback
apps/workbench-api/src/main.rs                   # 发行启动 URL 文件
apps/workbench-api/tests/config.rs               # 配置行为测试
apps/workbench-api/tests/static_web.rs           # 同源静态页面测试
packaging/macos/launcher.sh                      # bundle 启动器
packaging/macos/Info.plist                       # bundle 元数据模板
scripts/build-macos-app.sh                       # 可重复构建 .app/.dmg
scripts/test-macos-app.sh                        # 安装包 smoke test
docs/guides/TEST_MACOS_APP.md                    # 用户测试说明
```

## Chunk 1: 发行运行时

### Task 1: 配置发行运行目录

- [ ] 在 `apps/workbench-api/tests/config.rs` 写失败测试，覆盖环境变量覆盖、静态目录、启动 URL 文件和 macOS Application Support 默认路径。
- [ ] 运行 `cargo test --test config`，确认因字段/API 缺失而失败。
- [ ] 最小实现 `WorkbenchConfig::from_environment` 与新字段。
- [ ] 运行配置测试到通过。

### Task 2: 同源提供 React 页面

- [ ] 创建 `apps/workbench-api/tests/static_web.rs`，先证明 router 不能返回 index/assets。
- [ ] 运行测试并观察预期 404。
- [ ] 使用 `tower-http` 的静态文件服务和 SPA fallback 实现可选发行 Web 路由。
- [ ] 验证 `/api/health`、`/`、`/assets/*` 和未知客户端路径。

### Task 3: 安全启动 URL 交接

- [ ] 为启动 URL 文件写单元/集成测试，要求只包含 URL、父目录已存在并使用限制权限。
- [ ] 实现 main 启动时可选写入 URL 文件，同时保留终端输出用于开发。
- [ ] 运行受影响后端测试。
- [ ] 提交 `feat: add packaged web runtime`。

## Chunk 2: macOS Bundle

### Task 4: 定义 launcher 行为

- [ ] 创建 shell smoke 测试，先验证 launcher、plist 和 bundle 构建脚本不存在。
- [ ] 实现 launcher：Application Support 路径、pid 检查、陈旧 pid 清理、受限日志、等待 URL、打开浏览器。
- [ ] 实现 Info.plist，声明 arm64、最低系统版本和普通后台应用行为。
- [ ] 运行 shell 静态检查与 launcher 测试。

### Task 5: 构建 app 与 dmg

- [ ] 实现 `scripts/build-macos-app.sh`，执行前端和 Rust release 构建并组装 bundle。
- [ ] 对 `.app` 做 ad-hoc 深度签名。
- [ ] 通过 `hdiutil` 生成带 Applications 快捷方式的压缩 dmg。
- [ ] 构建产物输出到 `dist/macos/`。

### Task 6: 真实安装包 smoke

- [ ] 实现 `scripts/test-macos-app.sh`，隔离 HOME/Application Support 并启动 `.app`。
- [ ] 验证 health、同源页面、数据库位置、单实例和 arm64/codesign。
- [ ] 挂载 dmg 并验证结构，然后卸载。
- [ ] 记录包大小与 SHA-256。

## Chunk 3: 文档与收口

### Task 7: 用户测试说明

- [ ] 创建 `docs/guides/TEST_MACOS_APP.md`，提供安装、首次运行、核心闭环、停止服务和问题定位步骤。
- [ ] 标明 ad-hoc 未公证包的 Gatekeeper 处理方式以及仅限本地测试。
- [ ] 列出仍未完成的产品与发行任务。

### Task 8: 最终验证与提交

- [ ] 运行 `cargo fmt --all --check && cargo check --all-targets && cargo clippy --all-targets -- -D warnings && cargo test --all-targets`。
- [ ] 运行 `npm test && npm run typecheck && npm run build`。
- [ ] 重新生成 `.app/.dmg` 并执行 `scripts/test-macos-app.sh`。
- [ ] 运行 `git diff --check` 和敏感信息扫描。
- [ ] 提交 `feat: package local macos workbench`。
- [ ] 不执行 git push。
