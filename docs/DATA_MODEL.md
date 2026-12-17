# PKB V1 数据模型

## 1. documents

资料的目录记录。内部使用整数主键以便 SQLite 和 FTS 关联，对外使用稳定 UUID。

| 字段 | 类型 | 说明 |
|---|---|---|
| id | INTEGER PK | 内部主键 |
| public_id | TEXT UNIQUE | 对外稳定 ID |
| title | TEXT | 显示标题 |
| file_name | TEXT | 实际文件名 |
| extension | TEXT | 小写扩展名 |
| mime_type | TEXT | 推断的 MIME |
| source_path | TEXT | 导入来源路径 |
| managed_path | TEXT | 托管副本路径；引用模式为空 |
| source_mode | TEXT | managed/reference |
| checksum_sha256 | TEXT | 内容哈希 |
| size_bytes | INTEGER | 文件大小 |
| modified_at | TEXT | 文件修改时间 |
| imported_at | TEXT | 导入时间 |
| status | TEXT | inbox/ready/missing/error |
| summary | TEXT | 用户或 AI 摘要 |
| extracted_text | TEXT | 可重建的提取文本 |
| extraction_status | TEXT | pending/ready/unsupported/error |
| content_role | TEXT | note/reference/tutorial/code/troubleshooting/project/prompt/other；分类改造阶段新增 |
| status_before_missing | TEXT | 文件缺失前的状态，用于文件恢复后还原 |
| last_checked_at | TEXT | 最近一次磁盘可用性检查时间 |
| deleted_at | TEXT | 非空表示资料在知识库回收站中 |
| trash_path | TEXT | 托管副本在回收站中的路径；引用资料为空 |
| status_before_trash | TEXT | 进入回收站前的整理状态 |

`checksum_sha256` 建唯一索引，用于内容去重。若未来允许同一内容保留多个逻辑记录，需要将去重关系拆为 `blobs` 表；V1 不做该复杂化。

## 2. tags 与 document_tags

```text
tags(id, public_id, name, normalized_name, color, created_at)
document_tags(document_id, tag_id, created_at)
```

`normalized_name` 唯一。标签名称保留用户输入形式。

## 2.1 categories 与 document_categories

```text
categories(
  id, public_id, name, normalized_name,
  parent_id, sort_order, is_pinned,
  is_archived, created_at, updated_at
)

document_categories(
  document_id, category_id, is_primary, created_at
)
```

- `parent_id` 形成任意深度的领域分类树。
- `document_categories` 允许一份资料属于多个分类。
- 同一资料最多一个 `is_primary = 1` 的主分类。
- `is_archived` 用于可恢复隐藏；安全删除分类时可解除资料关系或迁移到目标分类，但不删除 `documents` 或磁盘文件。
- 循环父子关系必须由 Rust 服务层拒绝。
- 常用分类置顶，最近使用时间单独记录或由本地查询历史计算，避免把完整分类树塞进左侧导航。

## 3. documents_fts

FTS5 外部内容表，索引 title、file_name 和 extracted_text，使用触发器与 `documents` 保持同步。删除和更新操作必须走事务，避免目录表与 FTS 不一致。

## 4. settings

```text
settings(key TEXT PRIMARY KEY, value_json TEXT, updated_at TEXT)
```

只保存知识库级设置。密码、API Key 和密钥不得进入此表，应使用系统凭据存储。

当前 `auto_backup` 设置保存 `frequency`（off/daily/weekly）和 `lastBackupAt`；应用启动时据此判断是否创建本地数据库备份。

## 5. operation_logs

```text
operation_logs(
  id, public_id, action, entity_type, entity_public_id,
  summary, details_json, created_at
)
```

记录删除、回收站恢复、引用重新定位、笔记创建和数据库备份/恢复等维护操作。它是审计记录，不替代回收站或数据库备份。

## 6. import_runs 与 import_items

用于保留批量导入的可诊断结果：

```text
import_runs(id, public_id, started_at, completed_at, mode, state)
import_items(id, run_id, input_path, document_id, state, error_code, error_message)
```

后续支持后台任务时可继续扩展进度和取消字段。

## 7. 文件型笔记

V1 的 Markdown 笔记不建立独立 `notes` 表，而是以普通 `.md` 文件保存在 `Notes/YYYY/MM`，并作为 `documents.kind = markdown`、`content_role = note` 的托管资料进入统一检索和分类流程。应用内正文编辑仅允许作用于该目录，使用同目录临时文件和回滚文件完成原子替换。

Prompt 使用相同的文件优先原则，以 `.prompt.md` 保存在 `Prompts/YYYY/MM`，映射为 `documents.kind = prompt`、`content_role = prompt`，不依赖专有格式即可由普通编辑器读取。

## 8. 未来扩展

- `note_revisions`：可选的 Markdown 笔记历史版本（当前版本仍以文件为准）。
- `prompts`、`prompt_versions`、`prompt_runs`：Prompt 资产。
- `chunks`：带页码或行号的文档分块。
- `embeddings`：模型版本化的向量。
- `relations`：资料、概念、项目之间的有类型关系。
- `ai_artifacts`：包含模型、来源和时间的 AI 派生内容。

这些表不进入 V1 初始迁移，避免在真实工作流确认前固化错误抽象。
