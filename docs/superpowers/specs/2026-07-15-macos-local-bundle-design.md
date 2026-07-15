# macOS 本地应用包设计

日期：2026-07-15

状态：用户已确认

## 目标

为当前个人本地 MVP 生成可双击运行的 Apple Silicon macOS 应用包：

- `AI Loop Dev Workbench.app`
- `AI-Loop-Dev-Workbench-<version>-arm64.dmg`

用户安装后不需要 Node.js、Rust 或单独启动 Vite。应用启动本地 Axum 服务，直接提供构建后的 React 页面，并在系统默认浏览器打开 Workbench。

## 方案选择

本版本不引入 Tauri 或 Electron。macOS `.app` 只是现有本地 Web Workbench 的轻量启动外壳：

```text
双击 .app
-> macOS launcher script
-> 内置 workbench-api
-> Axum 在 127.0.0.1 启动
-> Axum 同源提供 /api 与 React 静态文件
-> launcher 从受限日志读取一次性 URL
-> 系统浏览器打开带 fragment token 的 URL
```

优势：

- 不新增桌面 UI 框架和第二套前端运行时；
- 复用已经验证的 React/Axum/SQLite 架构；
- API 与页面同源，发行包不需要 CORS 或 Vite proxy；
- 构建产物小，故障面和供应链变化有限；
- 以后仍可独立演进为 Tauri，而不影响当前控制面。

限制：

- 第一版使用系统浏览器，不是原生 WebView 窗口；
- 只生成 Apple Silicon 包；
- 使用 ad-hoc 本地签名，不做 Apple Developer ID 签名和公证；
- 用户手动关闭浏览器后，后台 API 仍会运行，退出应用可使用活动监视器或重新启动后的单实例控制；
- 通用自动更新、卸载器、菜单栏控制和登录启动不在本次范围。

## 运行目录

应用运行状态全部存放在：

```text
~/Library/Application Support/AI Loop Dev Workbench/
  data/workbench.db
  logs/workbench.log
  run/workbench.pid
```

项目自身的 `.ai-dev/` 仍写入用户明确授权的目标项目目录。包内资源保持只读，不将数据库、日志或用户文件写入 `.app`。

## 服务与安全

- 默认监听 `127.0.0.1:4317`，不监听局域网地址；
- 页面与 API 使用同一个 origin；
- 启动时生成新的随机写令牌；
- token 只通过 URL fragment 交给页面，随后写入 `sessionStorage` 并从可见 URL 删除；
- token 不写入数据库、项目文件或打包产物；
- launcher 日志文件权限设为仅当前用户可读写；
- 如果已有健康的 Workbench 进程，重复双击只打开现有页面，不启动第二个数据库写入者；
- 如果 pid 文件陈旧，launcher 清理它后重新启动；
- 不读取 `.env`、钥匙串、证书或其他秘密文件。

## Axum 静态资源

后端新增发行模式静态资源目录配置。路由顺序保持：

```text
/api/*          -> 现有 API router
/assets/*       -> Vite 构建资源
其他 GET/HEAD   -> index.html，支持 React 客户端入口
```

开发模式继续使用 Vite `5173` 与 API `4317`，现有开发流程不变。发行模式通过环境变量或 CLI 参数设置：

- 数据库路径；
- Web origin；
- 静态资源目录；
- 启动 URL 输出文件。

这些变量只包含本地路径和地址，不包含秘密。

## macOS Bundle 结构

```text
AI Loop Dev Workbench.app/
  Contents/
    Info.plist
    MacOS/
      AI Loop Dev Workbench
      workbench-api
    Resources/
      web/
        index.html
        assets/*
```

主可执行文件是一个最小 shell launcher，负责应用支持目录、单实例、启动日志、等待健康检查和打开浏览器。Rust API 作为独立内置二进制运行，便于保留现有进程管理和测试边界。

## 构建流程

```text
npm ci
-> npm run build
-> cargo build --release --target aarch64-apple-darwin
-> 组装 .app
-> plist 检查
-> ad-hoc codesign
-> 启动 bundle smoke test
-> hdiutil 生成压缩 dmg
-> dmg 挂载与结构检查
```

构建输出放在忽略目录 `dist/macos/`，不提交二进制包到 Git。

## 验收标准

- `.app` 和 `.dmg` 均成功生成；
- `file` 确认内置 API 为 arm64 Mach-O；
- `codesign --verify --deep --strict` 通过；
- 双击等价的 `open` 启动后 `/api/health` 返回成功；
- Workbench 页面由同一 `4317` origin 返回；
- token fragment 能被页面捕获且不出现在后续可见 URL；
- 重复启动不会创建第二个 API 进程；
- SQLite 位于 Application Support，而不是仓库或 app bundle；
- 挂载 dmg 后能看到 `.app` 和 Applications 快捷方式；
- 后端、前端原有全量测试继续通过。

## 暂缓项

- Tauri 原生窗口、菜单与系统托盘；
- Developer ID 签名、notarization 和 Gatekeeper 在线分发；
- x86_64 或 universal binary；
- 自动更新；
- 安装器权限提升；
- 应用内退出后台服务按钮；
- 通用生产级浏览器验证执行器。
