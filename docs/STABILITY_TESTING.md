# 稳定性测试

PKB 的稳定性检查分为自动门禁、重复压力测试和人工桌面验证三层。

## 自动门禁

每次推送和 Pull Request 都会在 GitHub Actions 的 Windows Runner 上执行：

```powershell
npm ci
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --all-features -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
```

自动测试覆盖数据库迁移、全文检索、分类与回收站、文件导入与去重、引用文件丢失和重连、Markdown/Prompt 编辑、数据库备份恢复、备份保留数量、损坏备份拒绝与非法备份路径拒绝。

数据库迁移必须在单个事务中完成。任一迁移语句失败时，已经执行的结构修改会回滚，避免留下无法再次启动的半迁移数据库。

## 发布前重复测试

发布候选版本建议至少连续运行 10 轮 Rust 测试，并执行一次 Release 构建：

```powershell
1..10 | ForEach-Object {
  cargo test --manifest-path src-tauri/Cargo.toml --locked --quiet
  if ($LASTEXITCODE -ne 0) { throw "稳定性测试失败：第 $_ 轮" }
}

npm run tauri -- build --no-bundle
```

Release 可执行文件生成后，应启动至少 10 秒，确认进程未提前退出、窗口仍响应，再正常关闭程序。

## 仍需人工验证

- 使用包含数千份资料的真实知识库进行长时间导入、搜索和刷新索引。
- 在备份、恢复和存储位置迁移过程中模拟磁盘空间不足、文件占用和突然断电。
- 验证 Windows 安装、升级、卸载，以及未签名安装包的系统提示。
- 连续运行数小时并观察内存是否持续增长。
- 使用不同磁盘、中文路径、超长路径、只读目录和可移动磁盘。

任何涉及真实资料的破坏性测试，都应先复制测试知识库，禁止直接在唯一资料副本上执行。

## 更新与恢复副本

“设置与备份”新增手动检查更新。Beta 软件会比较正式版本与 Beta 版本；正式版本忽略 Beta。检测只访问公开 GitHub Releases，不发送知识库内容。网络失败会提示重试。

发布标签版本记录在 `src-tauri/src/updates.rs` 的 `RELEASE_VERSION`；发布时必须与 Git 标签一致。MSI、Cargo 和 npm 的数字版本保持一致。

“备份资料并前往下载”先执行恢复副本创建，失败时不会打开更新下载。副本包含在线备份的 SQLite 数据库，以及 Inbox、Notes、Prompts、Trash 中的文件；每个文件复制后校验 SHA-256。检测到托管文件缺失、符号链接或复制校验失败时会停止，保留原始数据。`.incomplete-` 目录表示未完成，不能作为完整恢复副本。

完整副本位于知识库 `Exports/Recovery`，附带 `manifest.json` 和 `恢复说明.txt`，不受 15 份数据库备份清理影响。副本中的数据库使用原资料绝对路径，恢复时应按说明放回原位置；不要把此副本直接当作独立可迁移的知识库。外部引用文件只记录路径，不复制原文件。

更新前应保存编辑内容，关闭旧软件后运行同一应用的安装包。知识库和数据库位于安装目录之外；不要卸载时主动删除资料目录。

历史结构升级前，原始数据库保存于数据库旁的 `catalog-before-schema-6-*.sqlite`。由更新软件创建的未知结构数据库会被拒绝打开；恢复入口也拒绝未知结构备份。

已配置的数据路径缺失时，软件停止启动并提示原目录，避免在磁盘离线时自动创建空知识库。重新接回原磁盘，或按恢复说明还原数据后再次启动。

新增测试覆盖 1000 份中文文件导入、重复去重、重启及全部索引刷新；恢复副本文件校验、回收站保留、笔记文件找回、数据库记录保留、外部引用清单、缺失托管文件阻断；Beta 版本比较、正式版过滤及降级保护。

真实网络验证可单独执行，不纳入依赖外网的日常门禁：

```powershell
cargo test --manifest-path src-tauri/Cargo.toml checks_the_public_github_release_endpoint --locked -- --ignored
```
