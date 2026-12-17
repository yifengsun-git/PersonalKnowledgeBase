# PKB V1 技术架构

## 1. 技术栈

- 桌面容器：Tauri 2
- 界面：React + TypeScript + Vite
- 本地服务：Rust
- 元数据：SQLite
- 全文检索：SQLite FTS5
- 本地 AI：后续通过可替换 Provider 接入，首选 HTTP 连接本机模型服务

## 2. 进程与信任边界

```text
React WebView
  ├─ 展示列表、筛选、详情和任务反馈
  └─ 只调用经过声明的 Tauri commands
             │
             ▼
Rust application core
  ├─ LibraryService：知识库位置和托管文件
  ├─ ImportService：复制、引用、哈希和文本提取
  ├─ CatalogRepository：SQLite 事务与查询
  ├─ ClassificationService：层级分类、内容角色和置顶/最近记录
  ├─ SearchService：FTS5 查询和结果排序
  └─ TaskService：后台任务、进度与取消
             │
             ▼
Local filesystem + SQLite
```

WebView 不直接接收任意文件系统权限。文件选择由系统对话框完成，Rust 命令验证并处理返回路径。

## 3. 存储布局

默认用户资料目录：

```text
Documents/PersonalKnowledgeBase/
├── Inbox/YYYY/MM/          托管导入文件
├── Notes/                  用户 Markdown 笔记（后续）
├── Prompts/                可移植 Prompt 文件（后续）
├── Exports/                主动导出结果（后续）
├── Backups/                SQLite 手动、定时与恢复前备份
└── Trash/YYYY/MM/          可恢复的托管资料回收站
```

应用数据目录：

```text
AppData/Local/com.pkb.desktop/
├── catalog.sqlite          本地元数据与 FTS
├── cache/                  可删除缓存
├── thumbnails/             可重建缩略图
├── vectors/                可重建向量索引（后续）
└── logs/                   诊断日志
```

原始文件和用户笔记是不可替代数据；全文索引、向量和缩略图是派生数据。托管文件目录不得依赖数据库才能被普通文件管理器读取。

## 4. 前后端契约

当前 Tauri commands：

- `get_library_info()`：返回知识库位置和统计信息。
- `list_documents(input)`：分页、搜索和筛选资料。
- `get_document(public_id)`：读取资料详情。
- `import_paths(input)`：导入文件或目录，返回逐项结果。
- `create_note(input)` / `get_note_content(id)` / `update_note_content(id, content)`：原子创建、读取和更新可移植 Markdown 笔记。
- `update_document(input)`：修改标题、摘要、状态和标签。
- `batch_classify(input)`：批量归类、设置角色并可选完成整理。
- `suggest_classification(public_id)`：返回可解释、只读的本地规则建议。
- `check_document_availability(input)`：检查磁盘文件并标记/恢复缺失状态。
- `refresh_document(public_id)`：重新计算哈希、元数据和可检索正文。
- `relink_reference_document(public_id, new_path)`：引用文件移动后更新路径和派生索引。
- `create_backup()` / `list_backups()` / `delete_backup(name)`：创建、列出与删除数据库备份。
- `preview_backup_restore(name)` / `restore_backup(name)`：只读预检差异、校验并恢复数据库。
- `get_auto_backup_settings()` / `update_auto_backup_settings()` / `check_auto_backup()`：管理并按启动时机执行每日/每周本地备份。
- `list_operation_logs(limit)`：读取删除、恢复和备份操作记录。
- `trash_document()` / `restore_document()`：资料进入回收站与恢复。
- `permanently_delete_document()`：只允许永久删除回收站记录；引用原文件永不删除。
- `delete_category(input)`：安全删除分类，资料关系可解除或迁移。
- `reveal_document(public_id)`：在系统文件管理器中定位资料。

命令只返回可序列化 DTO，不向前端暴露数据库连接和内部错误类型。面向用户的错误包含稳定错误码和安全消息，详细错误进入本地日志。

## 5. 导入管线

```text
选择路径
→ 展开目录并过滤不可访问项
→ 读取基本元数据
→ 流式计算 SHA-256
→ 检查内容哈希是否重复
→ 复制到托管目录或记录引用
→ 提取可读文本
→ SQLite 事务写入资料和 FTS
→ 返回逐项结果
```

大文件不得一次性读入内存。哈希和复制使用缓冲流。单项失败被记录，批量任务继续处理剩余文件。

## 6. 搜索架构

V1 搜索由三部分组成：

1. 文件名和标题的直接匹配。
2. FTS5 对标题、文件名和提取文本的 BM25 排序。
3. 类型、状态、来源方式和时间筛选。

后续语义检索加入时使用独立向量表，最终执行混合排序。向量索引必须能从提取文本重新生成。

## 6.1 分类架构

分类采用正交维度，避免把领域、格式和用途压缩成一个枚举：

- `kind`：根据扩展名推断的文件格式类型，继续由导入器维护。
- `categories`：用户可编辑的层级领域树。
- `content_role`：资料用途，例如技术说明、代码、教程或排错记录。
- `tags`：无层级的跨领域标记。

层级分类只存父子关系，不改变磁盘路径。一份资料可关联多个分类，因此归类不会复制或移动原始文件。分类既可归档，也可安全删除；删除只解除或迁移关系，并将子分类提升或移动到指定分类，不删除资料文件。

## 7. 失败恢复

- 数据库启用 WAL 和外键。
- schema 使用递增版本迁移。
- 托管复制先写临时文件，完成后原子重命名。
- 数据库写入失败时清理本次创建的临时文件，不删除源文件。
- 启动时可检测遗留临时文件和中断任务。
- 提供文件可用性检查和单项索引刷新；缺失文件重新出现时恢复原状态。
- 数据库恢复前自动创建一份备份，并对目标备份执行 SQLite 完整性检查。
- 真正恢复前先用只读连接生成差异报告；用户确认后才替换当前数据库。
- 手动、定时和恢复前备份共用 15 份保留上限；创建成功后清理最旧项，恢复目标和刚创建的安全备份始终受保护。
- 普通资料删除先进入 `Trash`；恢复发生重名时使用 `-restored-N` 后缀，绝不覆盖已有文件。
- 高风险操作使用统一应用内确认界面，并写入 `operation_logs` 以便追溯。

## 8. AI 接入边界

V1 不要求生成式 AI。接入时 Provider 接口至少包含：

- `embed(texts)`
- `summarize(context)`
- `answer(question, cited_chunks)`

Provider 必须声明本地或远程。远程调用前需要依据资料隐私级别过滤，并在 UI 中清楚展示将发送的内容范围。AI 结果不直接成为事实数据，必须保留来源、模型和生成时间。
