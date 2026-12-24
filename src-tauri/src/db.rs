use std::{fs, path::Path};

use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension, Row};

use crate::models::{
    ApiError, BatchClassifyInput, BatchClassifyResult, CategoryItem, CategoryRef,
    CheckAvailabilityResult, CreateCategoryInput, DeleteCategoryInput, DeleteCategoryResult,
    DocumentItem, LibraryInfo, ListDocumentsInput, OperationLogItem, UpdateCategoryInput,
    UpdateDocumentInput,
};

const DOCUMENT_COLUMNS: &str = r#"
    d.public_id,
    d.title,
    d.file_name,
    d.extension,
    d.mime_type,
    d.source_path,
    d.managed_path,
    d.source_mode,
    d.checksum_sha256,
    d.size_bytes,
    d.modified_at,
    d.imported_at,
    d.status,
    d.summary,
    d.extraction_status,
    d.kind,
    d.content_role,
    d.deleted_at,
    d.trash_path
"#;

pub struct NewDocument<'a> {
    pub public_id: &'a str,
    pub title: &'a str,
    pub file_name: &'a str,
    pub extension: &'a str,
    pub mime_type: &'a str,
    pub kind: &'a str,
    pub content_role: &'a str,
    pub source_path: &'a str,
    pub managed_path: Option<&'a str>,
    pub source_mode: &'a str,
    pub checksum_sha256: &'a str,
    pub size_bytes: i64,
    pub modified_at: &'a str,
    pub imported_at: &'a str,
    pub status: &'a str,
    pub summary: &'a str,
    pub extracted_text: &'a str,
    pub extraction_status: &'a str,
}

pub struct AvailabilityTarget {
    pub public_id: String,
    pub path: String,
    pub status: String,
}

pub struct RemovalTarget {
    pub public_id: String,
    pub file_name: String,
    pub source_mode: String,
    pub managed_path: Option<String>,
    pub trash_path: Option<String>,
    pub deleted_at: Option<String>,
}

pub fn initialize(database_path: &Path) -> Result<Connection, ApiError> {
    if let Some(parent) = database_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let connection = Connection::open(database_path)?;
    connection.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        PRAGMA synchronous = NORMAL;
        PRAGMA busy_timeout = 5000;
        "#,
    )?;
    let schema_exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'schema_migrations' AND type = 'table')",
        [], |row| row.get(0),
    )?;
    if schema_exists {
        let version: i64 = connection.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )?;
        if version > 6 {
            return Err(ApiError::new(
                "newer_database",
                "数据库由更新版本的 PKB 创建，请使用新版软件打开，避免降级损坏数据。",
            ));
        }
        if version < 6 {
            let safety_path = database_path.with_file_name(format!(
                "catalog-before-schema-6-{}.sqlite",
                uuid::Uuid::new_v4()
            ));
            connection.backup(rusqlite::DatabaseName::Main, safety_path, None)?;
        }
    }
    migrate(&connection)?;
    Ok(connection)
}

pub fn migrate(connection: &Connection) -> Result<(), ApiError> {
    apply_migration(connection, include_str!("../migrations/0001_init.sql"))?;
    let schema_version: i64 = connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;
    if schema_version < 2 {
        apply_migration(
            connection,
            include_str!("../migrations/0002_classification.sql"),
        )?;
    }
    if schema_version < 3 {
        apply_migration(
            connection,
            include_str!("../migrations/0003_repair_default_categories.sql"),
        )?;
    }
    if schema_version < 4 {
        apply_migration(
            connection,
            include_str!("../migrations/0004_workflow_and_recovery.sql"),
        )?;
    }
    if schema_version < 5 {
        apply_migration(
            connection,
            include_str!("../migrations/0005_trash_and_deletion.sql"),
        )?;
    }
    if schema_version < 6 {
        apply_migration(
            connection,
            include_str!("../migrations/0006_operation_log.sql"),
        )?;
    }
    Ok(())
}

fn apply_migration(connection: &Connection, sql: &str) -> Result<(), ApiError> {
    let transaction = connection.unchecked_transaction()?;
    transaction.execute_batch(sql)?;
    transaction.commit()?;
    Ok(())
}

pub fn record_operation(
    connection: &Connection,
    action: &str,
    entity_type: &str,
    entity_public_id: Option<&str>,
    summary: &str,
    details_json: &str,
) -> Result<(), ApiError> {
    connection.execute(
        r#"
        INSERT INTO operation_logs(
            public_id, action, entity_type, entity_public_id, summary, details_json, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        "#,
        params![
            uuid::Uuid::new_v4().to_string(),
            action,
            entity_type,
            entity_public_id,
            summary,
            details_json,
            chrono::Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(())
}

pub fn list_operation_logs(
    connection: &Connection,
    limit: usize,
) -> Result<Vec<OperationLogItem>, ApiError> {
    let limit = limit.clamp(1, 200) as i64;
    let mut statement = connection.prepare(
        r#"
        SELECT public_id, action, entity_type, entity_public_id, summary, details_json, created_at
        FROM operation_logs
        ORDER BY created_at DESC, id DESC
        LIMIT ?
        "#,
    )?;
    let rows = statement.query_map([limit], |row| {
        Ok(OperationLogItem {
            public_id: row.get(0)?,
            action: row.get(1)?,
            entity_type: row.get(2)?,
            entity_public_id: row.get(3)?,
            summary: row.get(4)?,
            details_json: row.get(5)?,
            created_at: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn library_info(
    connection: &Connection,
    library_path: &Path,
    database_path: &Path,
) -> Result<LibraryInfo, ApiError> {
    let (
        total_documents,
        inbox_documents,
        indexed_documents,
        ready_documents,
        missing_documents,
        unclassified_documents,
        trashed_documents,
        total_bytes,
    ) = connection.query_row(
        r#"
        SELECT
            COALESCE(SUM(CASE WHEN deleted_at IS NULL THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NULL AND status = 'inbox' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NULL AND extraction_status = 'ready' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NULL AND status = 'ready' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NULL AND status = 'missing' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NULL AND NOT EXISTS (
                SELECT 1 FROM document_categories dc WHERE dc.document_id = documents.id
            ) THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NOT NULL THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN deleted_at IS NULL THEN size_bytes ELSE 0 END), 0)
        FROM documents
        "#,
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        },
    )?;

    Ok(LibraryInfo {
        library_path: library_path.to_string_lossy().into_owned(),
        database_path: database_path.to_string_lossy().into_owned(),
        total_documents,
        inbox_documents,
        indexed_documents,
        ready_documents,
        missing_documents,
        unclassified_documents,
        trashed_documents,
        total_bytes,
    })
}

pub fn list_documents(
    connection: &Connection,
    input: &ListDocumentsInput,
) -> Result<Vec<DocumentItem>, ApiError> {
    let query = input.query.as_deref().unwrap_or("").trim();
    let has_query = !query.is_empty();
    let mut values: Vec<Value> = Vec::new();

    let mut sql = if has_query {
        values.push(Value::Text(to_fts_query(query)));
        values.push(Value::Text(format!("%{}%", query.to_lowercase())));
        format!(
            "SELECT {DOCUMENT_COLUMNS}, \
                (SELECT snippet(documents_fts, 2, '', '', '…', 22) \
                 FROM documents_fts \
                 WHERE documents_fts.rowid = d.id AND documents_fts MATCH ?1) AS snippet \
             FROM documents d \
             WHERE (d.id IN (SELECT rowid FROM documents_fts WHERE documents_fts MATCH ?1) \
                OR EXISTS ( \
                    SELECT 1 FROM document_tags dt \
                    JOIN tags t ON t.id = dt.tag_id \
                    WHERE dt.document_id = d.id AND t.normalized_name LIKE ?2 \
                ))"
        )
    } else {
        format!("SELECT {DOCUMENT_COLUMNS}, NULL AS snippet FROM documents d WHERE 1 = 1")
    };

    if input.trashed == Some(true) {
        sql.push_str(" AND d.deleted_at IS NOT NULL");
    } else {
        sql.push_str(" AND d.deleted_at IS NULL");
    }

    if let Some(kind) = input
        .kind
        .as_deref()
        .filter(|value| *value != "all" && !value.is_empty())
    {
        sql.push_str(" AND d.kind = ?");
        values.push(Value::Text(kind.to_owned()));
    }
    if let Some(status) = input.status.as_deref().filter(|value| !value.is_empty()) {
        sql.push_str(" AND d.status = ?");
        values.push(Value::Text(status.to_owned()));
    }
    if let Some(content_role) = input
        .content_role
        .as_deref()
        .filter(|value| *value != "all" && !value.is_empty())
    {
        sql.push_str(" AND d.content_role = ?");
        values.push(Value::Text(content_role.to_owned()));
    }
    if let Some(source_mode) = input
        .source_mode
        .as_deref()
        .filter(|value| matches!(*value, "managed" | "reference"))
    {
        sql.push_str(" AND d.source_mode = ?");
        values.push(Value::Text(source_mode.to_owned()));
    }
    if let Some(category_public_id) = input
        .category_public_id
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        sql.push_str(
            " AND EXISTS ( \
                WITH RECURSIVE descendants(id) AS ( \
                    SELECT id FROM categories WHERE public_id = ? \
                    UNION ALL \
                    SELECT c.id FROM categories c JOIN descendants p ON c.parent_id = p.id \
                ) \
                SELECT 1 FROM document_categories dc \
                JOIN descendants child ON child.id = dc.category_id \
                WHERE dc.document_id = d.id \
            )",
        );
        values.push(Value::Text(category_public_id.to_owned()));
    }
    if input.unclassified == Some(true) {
        sql.push_str(
            " AND NOT EXISTS (SELECT 1 FROM document_categories dc WHERE dc.document_id = d.id)",
        );
    }

    let sort_column = match input.sort_by.as_deref() {
        Some("modified") => "d.modified_at",
        Some("title") => "d.title COLLATE NOCASE",
        Some("size") => "d.size_bytes",
        _ => "d.imported_at",
    };
    let sort_direction = if input.sort_direction.as_deref() == Some("asc") {
        "ASC"
    } else {
        "DESC"
    };
    if has_query {
        sql.push_str(&format!(
            " ORDER BY \
                CASE \
                    WHEN LOWER(d.title) LIKE ?2 THEN 0 \
                    WHEN LOWER(d.file_name) LIKE ?2 THEN 1 \
                    WHEN EXISTS ( \
                        SELECT 1 FROM document_tags rank_dt \
                        JOIN tags rank_t ON rank_t.id = rank_dt.tag_id \
                        WHERE rank_dt.document_id = d.id AND rank_t.normalized_name LIKE ?2 \
                    ) THEN 2 \
                    ELSE 3 \
                END ASC, \
                COALESCE(( \
                    SELECT bm25(documents_fts, 8.0, 5.0, 1.0) \
                    FROM documents_fts \
                    WHERE documents_fts.rowid = d.id AND documents_fts MATCH ?1 \
                ), 1000000.0) ASC, \
                {sort_column} {sort_direction}, d.id DESC"
        ));
    } else {
        sql.push_str(&format!(
            " ORDER BY {sort_column} {sort_direction}, d.id DESC"
        ));
    }
    sql.push_str(" LIMIT ? OFFSET ?");
    values.push(Value::Integer(input.limit.unwrap_or(100).min(500) as i64));
    values.push(Value::Integer(input.offset.unwrap_or(0) as i64));

    let mut documents = {
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), document_from_row)?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    for document in &mut documents {
        document.tags = load_tags(connection, &document.public_id)?;
        document.categories = load_document_categories(connection, &document.public_id)?;
    }
    Ok(documents)
}

pub fn list_related_documents(
    connection: &Connection,
    public_id: &str,
    limit: u32,
) -> Result<Vec<DocumentItem>, ApiError> {
    let sql = format!(
        "SELECT {DOCUMENT_COLUMNS}, NULL AS snippet, \
            (SELECT COUNT(*) \
             FROM document_categories candidate_dc \
             JOIN document_categories source_dc ON source_dc.category_id = candidate_dc.category_id \
             JOIN documents source_document ON source_document.id = source_dc.document_id \
             WHERE candidate_dc.document_id = d.id AND source_document.public_id = ?1) AS shared_category_count, \
            (SELECT COUNT(*) \
             FROM document_tags candidate_dt \
             JOIN document_tags source_dt ON source_dt.tag_id = candidate_dt.tag_id \
             JOIN documents source_document ON source_document.id = source_dt.document_id \
             WHERE candidate_dt.document_id = d.id AND source_document.public_id = ?1) AS shared_tag_count \
         FROM documents d \
         WHERE d.public_id <> ?1 \
           AND d.deleted_at IS NULL \
           AND ( \
             EXISTS ( \
               SELECT 1 FROM document_categories candidate_dc \
               JOIN document_categories source_dc ON source_dc.category_id = candidate_dc.category_id \
               JOIN documents source_document ON source_document.id = source_dc.document_id \
               WHERE candidate_dc.document_id = d.id AND source_document.public_id = ?1 \
             ) \
             OR EXISTS ( \
               SELECT 1 FROM document_tags candidate_dt \
               JOIN document_tags source_dt ON source_dt.tag_id = candidate_dt.tag_id \
               JOIN documents source_document ON source_document.id = source_dt.document_id \
               WHERE candidate_dt.document_id = d.id AND source_document.public_id = ?1 \
             ) \
           ) \
         ORDER BY shared_category_count DESC, shared_tag_count DESC, \
           CASE WHEN d.content_role = (SELECT content_role FROM documents WHERE public_id = ?1) THEN 0 ELSE 1 END, \
           d.imported_at DESC, d.id DESC \
         LIMIT ?2"
    );
    let mut documents = {
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(
            rusqlite::params![public_id, limit.clamp(1, 20)],
            document_from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    for document in &mut documents {
        document.tags = load_tags(connection, &document.public_id)?;
        document.categories = load_document_categories(connection, &document.public_id)?;
    }
    Ok(documents)
}

pub fn find_by_checksum(
    connection: &Connection,
    checksum: &str,
) -> Result<Option<DocumentItem>, ApiError> {
    let sql = format!(
        "SELECT {DOCUMENT_COLUMNS}, NULL AS snippet FROM documents d WHERE d.checksum_sha256 = ?"
    );
    let mut document = connection
        .query_row(&sql, [checksum], document_from_row)
        .optional()?;
    if let Some(item) = &mut document {
        item.tags = load_tags(connection, &item.public_id)?;
        item.categories = load_document_categories(connection, &item.public_id)?;
    }
    Ok(document)
}

pub fn insert_document(
    connection: &Connection,
    document: &NewDocument<'_>,
) -> Result<DocumentItem, ApiError> {
    connection.execute(
        r#"
        INSERT INTO documents (
            public_id, title, file_name, extension, mime_type, kind,
            source_path, managed_path, source_mode, checksum_sha256,
            size_bytes, modified_at, imported_at, status, summary,
            extracted_text, extraction_status, content_role
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        params![
            document.public_id,
            document.title,
            document.file_name,
            document.extension,
            document.mime_type,
            document.kind,
            document.source_path,
            document.managed_path,
            document.source_mode,
            document.checksum_sha256,
            document.size_bytes,
            document.modified_at,
            document.imported_at,
            document.status,
            document.summary,
            document.extracted_text,
            document.extraction_status,
            document.content_role,
        ],
    )?;
    let id = connection.last_insert_rowid();
    find_by_id(connection, id)?
        .ok_or_else(|| ApiError::new("insert_failed", "资料写入后无法重新读取，请尝试重建索引。"))
}

pub fn path_for_public_id(
    connection: &Connection,
    public_id: &str,
) -> Result<Option<String>, ApiError> {
    connection
        .query_row(
            "SELECT COALESCE(managed_path, source_path) FROM documents WHERE public_id = ? AND deleted_at IS NULL",
            [public_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(Into::into)
}

pub fn removal_target(connection: &Connection, public_id: &str) -> Result<RemovalTarget, ApiError> {
    connection
        .query_row(
            "SELECT public_id, file_name, source_mode, managed_path, trash_path, deleted_at FROM documents WHERE public_id = ?",
            [public_id],
            |row| {
                Ok(RemovalTarget {
                    public_id: row.get(0)?,
                    file_name: row.get(1)?,
                    source_mode: row.get(2)?,
                    managed_path: row.get(3)?,
                    trash_path: row.get(4)?,
                    deleted_at: row.get(5)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))
}

pub fn mark_document_trashed(
    connection: &Connection,
    public_id: &str,
    trash_path: Option<&str>,
) -> Result<DocumentItem, ApiError> {
    let changed = connection.execute(
        r#"
        UPDATE documents
        SET deleted_at = ?, trash_path = ?, status_before_trash = status
        WHERE public_id = ? AND deleted_at IS NULL
        "#,
        params![chrono::Utc::now().to_rfc3339(), trash_path, public_id],
    )?;
    if changed != 1 {
        return Err(ApiError::new(
            "document_already_trashed",
            "这项资料已经在回收站中。",
        ));
    }
    find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "资料移入回收站后读取失败。"))
}

pub fn restore_document_metadata(
    connection: &Connection,
    public_id: &str,
    restored_managed_path: Option<&str>,
) -> Result<DocumentItem, ApiError> {
    let changed = connection.execute(
        r#"
        UPDATE documents
        SET deleted_at = NULL,
            trash_path = NULL,
            status = COALESCE(status_before_trash, status),
            status_before_trash = NULL,
            managed_path = COALESCE(?, managed_path)
        WHERE public_id = ? AND deleted_at IS NOT NULL
        "#,
        params![restored_managed_path, public_id],
    )?;
    if changed != 1 {
        return Err(ApiError::new(
            "document_not_trashed",
            "这项资料不在回收站中。",
        ));
    }
    find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "资料恢复后读取失败。"))
}

pub fn permanently_delete_document(
    connection: &Connection,
    public_id: &str,
) -> Result<(), ApiError> {
    let changed = connection.execute(
        "DELETE FROM documents WHERE public_id = ? AND deleted_at IS NOT NULL",
        [public_id],
    )?;
    if changed != 1 {
        return Err(ApiError::new(
            "document_not_trashed",
            "只有回收站中的资料才能永久删除。",
        ));
    }
    Ok(())
}

pub fn update_document(
    connection: &mut Connection,
    input: &UpdateDocumentInput,
) -> Result<DocumentItem, ApiError> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err(ApiError::new("invalid_title", "资料标题不能为空。"));
    }
    if !matches!(
        input.status.as_str(),
        "inbox" | "ready" | "missing" | "error"
    ) {
        return Err(ApiError::new("invalid_status", "资料状态无效。"));
    }
    validate_content_role(&input.content_role)?;

    let transaction = connection.transaction()?;
    let document_id: i64 = transaction
        .query_row(
            "SELECT id FROM documents WHERE public_id = ? AND deleted_at IS NULL",
            [&input.public_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))?;

    transaction.execute(
        "UPDATE documents SET title = ?, summary = ?, status = ?, content_role = ? WHERE id = ?",
        params![
            title,
            input.summary.trim(),
            input.status,
            input.content_role,
            document_id
        ],
    )?;
    transaction.execute(
        "DELETE FROM document_tags WHERE document_id = ?",
        [document_id],
    )?;

    let now = chrono::Utc::now().to_rfc3339();
    let mut seen = std::collections::HashSet::new();
    for raw_tag in &input.tags {
        let name = raw_tag.trim();
        if name.is_empty() {
            continue;
        }
        let normalized = name.to_lowercase();
        if !seen.insert(normalized.clone()) {
            continue;
        }
        transaction.execute(
            r#"
            INSERT INTO tags(public_id, name, normalized_name, created_at)
            VALUES (?, ?, ?, ?)
            ON CONFLICT(normalized_name) DO UPDATE SET name = excluded.name
            "#,
            params![uuid::Uuid::new_v4().to_string(), name, normalized, now],
        )?;
        let tag_id: i64 = transaction.query_row(
            "SELECT id FROM tags WHERE normalized_name = ?",
            [&normalized],
            |row| row.get(0),
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO document_tags(document_id, tag_id, created_at) VALUES (?, ?, ?)",
            params![document_id, tag_id, now],
        )?;
    }

    transaction.execute(
        "DELETE FROM document_categories WHERE document_id = ?",
        [document_id],
    )?;
    let primary = input.primary_category_public_id.as_deref();
    if primary.is_some()
        && !input
            .category_public_ids
            .iter()
            .any(|id| Some(id.as_str()) == primary)
    {
        return Err(ApiError::new(
            "invalid_primary_category",
            "主分类必须同时出现在资料的分类列表中。",
        ));
    }
    let mut seen_categories = std::collections::HashSet::new();
    for public_id in &input.category_public_ids {
        if !seen_categories.insert(public_id) {
            continue;
        }
        let category_id = category_id_by_public_id(&transaction, public_id)?;
        transaction.execute(
            "INSERT INTO document_categories(document_id, category_id, is_primary, created_at) VALUES (?, ?, ?, ?)",
            params![document_id, category_id, Some(public_id.as_str()) == primary, now],
        )?;
    }
    transaction.commit()?;

    find_by_public_id(connection, &input.public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "资料更新成功，但重新读取失败。"))
}

pub fn batch_classify(
    connection: &mut Connection,
    input: &BatchClassifyInput,
) -> Result<BatchClassifyResult, ApiError> {
    if input.public_ids.is_empty() || input.public_ids.len() > 500 {
        return Err(ApiError::new(
            "invalid_batch_size",
            "批量归类需要选择 1 到 500 项资料。",
        ));
    }
    if let Some(role) = input.content_role.as_deref() {
        validate_content_role(role)?;
    }

    let transaction = connection.transaction()?;
    let (category_id, is_archived): (i64, i64) = transaction
        .query_row(
            "SELECT id, is_archived FROM categories WHERE public_id = ?",
            [&input.category_public_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("category_not_found", "没有找到这个分类。"))?;
    if is_archived != 0 {
        return Err(ApiError::new(
            "category_archived",
            "已归档分类不能接收新的资料。",
        ));
    }

    let now = chrono::Utc::now().to_rfc3339();
    let mut updated = 0;
    let mut seen = std::collections::HashSet::new();
    for public_id in &input.public_ids {
        if !seen.insert(public_id) {
            continue;
        }
        let document_id: i64 = transaction
            .query_row(
                "SELECT id FROM documents WHERE public_id = ? AND deleted_at IS NULL",
                [public_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| ApiError::new("document_not_found", "批量操作中有资料已不存在。"))?;
        let has_primary: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM document_categories WHERE document_id = ? AND is_primary = 1)",
            [document_id],
            |row| row.get(0),
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO document_categories(document_id, category_id, is_primary, created_at) VALUES (?, ?, ?, ?)",
            params![document_id, category_id, !has_primary, now],
        )?;
        if let Some(role) = input.content_role.as_deref() {
            transaction.execute(
                "UPDATE documents SET content_role = ? WHERE id = ?",
                params![role, document_id],
            )?;
        }
        if input.mark_ready {
            transaction.execute(
                "UPDATE documents SET status = 'ready', status_before_missing = NULL WHERE id = ?",
                [document_id],
            )?;
        }
        updated += 1;
    }
    transaction.commit()?;
    Ok(BatchClassifyResult { updated })
}

pub fn availability_targets(
    connection: &Connection,
    public_ids: Option<&[String]>,
) -> Result<Vec<AvailabilityTarget>, ApiError> {
    let mut sql =
        "SELECT public_id, COALESCE(managed_path, source_path), status FROM documents WHERE deleted_at IS NULL".to_owned();
    let mut values = Vec::new();
    if let Some(ids) = public_ids.filter(|ids| !ids.is_empty()) {
        sql.push_str(" AND public_id IN (");
        sql.push_str(&vec!["?"; ids.len()].join(","));
        sql.push(')');
        values.extend(ids.iter().cloned().map(Value::Text));
    }
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(values), |row| {
        Ok(AvailabilityTarget {
            public_id: row.get(0)?,
            path: row.get(1)?,
            status: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn apply_availability_results(
    connection: &mut Connection,
    results: &[(AvailabilityTarget, bool)],
) -> Result<CheckAvailabilityResult, ApiError> {
    let transaction = connection.transaction()?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut missing = 0;
    let mut restored = 0;
    for (target, exists) in results {
        if *exists {
            if target.status == "missing" {
                transaction.execute(
                    "UPDATE documents SET status = COALESCE(status_before_missing, 'inbox'), status_before_missing = NULL, last_checked_at = ? WHERE public_id = ?",
                    params![now, target.public_id],
                )?;
                restored += 1;
            } else {
                transaction.execute(
                    "UPDATE documents SET last_checked_at = ? WHERE public_id = ?",
                    params![now, target.public_id],
                )?;
            }
        } else {
            missing += 1;
            transaction.execute(
                "UPDATE documents SET status_before_missing = CASE WHEN status = 'missing' THEN status_before_missing ELSE status END, status = 'missing', last_checked_at = ? WHERE public_id = ?",
                params![now, target.public_id],
            )?;
        }
    }
    transaction.commit()?;
    Ok(CheckAvailabilityResult {
        checked: results.len(),
        missing,
        restored,
    })
}

pub struct RefreshedDocument<'a> {
    pub checksum_sha256: &'a str,
    pub size_bytes: i64,
    pub modified_at: &'a str,
    pub extracted_text: &'a str,
    pub extraction_status: &'a str,
}

pub struct RelinkedReference<'a> {
    pub source_path: &'a str,
    pub file_name: &'a str,
    pub extension: &'a str,
    pub mime_type: &'a str,
    pub kind: &'a str,
    pub checksum_sha256: &'a str,
    pub size_bytes: i64,
    pub modified_at: &'a str,
    pub extracted_text: &'a str,
    pub extraction_status: &'a str,
}

pub fn relink_reference_file(
    connection: &Connection,
    public_id: &str,
    relinked: &RelinkedReference<'_>,
) -> Result<DocumentItem, ApiError> {
    let changed = connection
        .execute(
            r#"
            UPDATE documents
            SET source_path = ?, file_name = ?, extension = ?, mime_type = ?, kind = ?,
                checksum_sha256 = ?, size_bytes = ?, modified_at = ?, extracted_text = ?,
                extraction_status = ?, status = CASE WHEN status = 'missing'
                    THEN COALESCE(status_before_missing, 'inbox') ELSE status END,
                status_before_missing = NULL, last_checked_at = ?
            WHERE public_id = ? AND source_mode = 'reference' AND deleted_at IS NULL
            "#,
            params![
                relinked.source_path,
                relinked.file_name,
                relinked.extension,
                relinked.mime_type,
                relinked.kind,
                relinked.checksum_sha256,
                relinked.size_bytes,
                relinked.modified_at,
                relinked.extracted_text,
                relinked.extraction_status,
                chrono::Utc::now().to_rfc3339(),
                public_id,
            ],
        )
        .map_err(|error| {
            if matches!(error, rusqlite::Error::SqliteFailure(ref inner, _) if inner.extended_code == 2067)
            {
                ApiError::new("duplicate_content", "所选文件的内容已经存在于资料库中。")
            } else {
                error.into()
            }
        })?;
    if changed != 1 {
        return Err(ApiError::new(
            "reference_not_relinkable",
            "只有未删除的引用资料可以重新定位。",
        ));
    }
    find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "重新定位后读取资料失败。"))
}

pub fn update_extracted_content(
    connection: &Connection,
    public_id: &str,
    refreshed: &RefreshedDocument<'_>,
) -> Result<DocumentItem, ApiError> {
    connection
        .execute(
            r#"
            UPDATE documents
            SET checksum_sha256 = ?, size_bytes = ?, modified_at = ?, extracted_text = ?,
                extraction_status = ?, status = CASE WHEN status = 'missing'
                    THEN COALESCE(status_before_missing, 'inbox') ELSE status END,
                status_before_missing = NULL, last_checked_at = ?
            WHERE public_id = ?
            "#,
            params![
                refreshed.checksum_sha256,
                refreshed.size_bytes,
                refreshed.modified_at,
                refreshed.extracted_text,
                refreshed.extraction_status,
                chrono::Utc::now().to_rfc3339(),
                public_id,
            ],
        )
        .map_err(|error| {
            if matches!(error, rusqlite::Error::SqliteFailure(ref inner, _) if inner.extended_code == 2067)
            {
                ApiError::new("duplicate_content", "刷新后的内容与资料库中另一项资料完全相同。")
            } else {
                error.into()
            }
        })?;
    find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))
}

fn find_by_id(connection: &Connection, id: i64) -> Result<Option<DocumentItem>, ApiError> {
    let sql = format!("SELECT {DOCUMENT_COLUMNS}, NULL AS snippet FROM documents d WHERE d.id = ?");
    let mut document = connection
        .query_row(&sql, [id], document_from_row)
        .optional()?;
    if let Some(item) = &mut document {
        item.tags = load_tags(connection, &item.public_id)?;
        item.categories = load_document_categories(connection, &item.public_id)?;
    }
    Ok(document)
}

pub fn find_by_public_id(
    connection: &Connection,
    public_id: &str,
) -> Result<Option<DocumentItem>, ApiError> {
    let sql = format!(
        "SELECT {DOCUMENT_COLUMNS}, NULL AS snippet FROM documents d WHERE d.public_id = ?"
    );
    let mut document = connection
        .query_row(&sql, [public_id], document_from_row)
        .optional()?;
    if let Some(item) = &mut document {
        item.tags = load_tags(connection, &item.public_id)?;
        item.categories = load_document_categories(connection, &item.public_id)?;
    }
    Ok(document)
}

fn load_tags(connection: &Connection, public_id: &str) -> Result<Vec<String>, ApiError> {
    let mut statement = connection.prepare(
        r#"
        SELECT t.name
        FROM tags t
        JOIN document_tags dt ON dt.tag_id = t.id
        JOIN documents d ON d.id = dt.document_id
        WHERE d.public_id = ?
        ORDER BY t.name COLLATE NOCASE
        "#,
    )?;
    let rows = statement.query_map([public_id], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<String>, _>>()?)
}

fn load_document_categories(
    connection: &Connection,
    public_id: &str,
) -> Result<Vec<CategoryRef>, ApiError> {
    let mut statement = connection.prepare(
        r#"
        SELECT c.public_id, c.name, dc.is_primary
        FROM categories c
        JOIN document_categories dc ON dc.category_id = c.id
        JOIN documents d ON d.id = dc.document_id
        WHERE d.public_id = ?
        ORDER BY dc.is_primary DESC, c.name COLLATE NOCASE
        "#,
    )?;
    let rows = statement.query_map([public_id], |row| {
        Ok(CategoryRef {
            public_id: row.get(0)?,
            name: row.get(1)?,
            is_primary: row.get::<_, i64>(2)? != 0,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn list_categories(connection: &Connection) -> Result<Vec<CategoryItem>, ApiError> {
    let mut statement = connection.prepare(
        r#"
        SELECT c.public_id, c.name, parent.public_id, c.sort_order, c.is_pinned, c.is_archived,
               (
                   WITH RECURSIVE descendants(id) AS (
                       SELECT c.id
                       UNION ALL
                       SELECT child.id
                       FROM categories child
                       JOIN descendants ON child.parent_id = descendants.id
                   )
                   SELECT COUNT(DISTINCT dc.document_id)
                   FROM descendants
                   JOIN document_categories dc ON dc.category_id = descendants.id
                   JOIN documents doc ON doc.id = dc.document_id
                   WHERE doc.deleted_at IS NULL
               )
        FROM categories c
        LEFT JOIN categories parent ON parent.id = c.parent_id
        ORDER BY COALESCE(c.parent_id, 0), c.sort_order, c.name COLLATE NOCASE
        "#,
    )?;
    let rows = statement.query_map([], |row| {
        Ok(CategoryItem {
            public_id: row.get(0)?,
            name: row.get(1)?,
            parent_public_id: row.get(2)?,
            sort_order: row.get(3)?,
            is_pinned: row.get::<_, i64>(4)? != 0,
            is_archived: row.get::<_, i64>(5)? != 0,
            document_count: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn create_category(
    connection: &Connection,
    input: &CreateCategoryInput,
) -> Result<CategoryItem, ApiError> {
    let name = validate_category_name(&input.name)?;
    let parent_id = input
        .parent_public_id
        .as_deref()
        .map(|id| category_id_by_public_id(connection, id))
        .transpose()?;
    let now = chrono::Utc::now().to_rfc3339();
    let public_id = uuid::Uuid::new_v4().to_string();
    connection
        .execute(
            "INSERT INTO categories(public_id, name, normalized_name, parent_id, sort_order, is_pinned, created_at, updated_at) VALUES (?, ?, ?, ?, 0, 0, ?, ?)",
            params![public_id, name, name.to_lowercase(), parent_id, now, now],
        )
        .map_err(|error| category_write_error(error, "同一层级下已经存在同名分类。"))?;
    find_category(connection, &public_id)
}

pub fn update_category(
    connection: &Connection,
    input: &UpdateCategoryInput,
) -> Result<CategoryItem, ApiError> {
    let category_id = category_id_by_public_id(connection, &input.public_id)?;
    let name = validate_category_name(&input.name)?;
    let parent_id = input
        .parent_public_id
        .as_deref()
        .map(|id| category_id_by_public_id(connection, id))
        .transpose()?;
    if parent_id == Some(category_id) || parent_creates_cycle(connection, category_id, parent_id)? {
        return Err(ApiError::new(
            "category_cycle",
            "分类不能移动到自身或自己的子分类下。",
        ));
    }
    connection
        .execute(
            "UPDATE categories SET name = ?, normalized_name = ?, parent_id = ?, is_pinned = ?, is_archived = ?, updated_at = ? WHERE id = ?",
            params![name, name.to_lowercase(), parent_id, input.is_pinned, input.is_archived, chrono::Utc::now().to_rfc3339(), category_id],
        )
        .map_err(|error| category_write_error(error, "同一层级下已经存在同名分类。"))?;
    find_category(connection, &input.public_id)
}

pub fn delete_category(
    connection: &mut Connection,
    input: &DeleteCategoryInput,
) -> Result<DeleteCategoryResult, ApiError> {
    if !matches!(input.strategy.as_str(), "detach" | "move") {
        return Err(ApiError::new(
            "invalid_delete_strategy",
            "分类删除方式无效。",
        ));
    }

    let transaction = connection.transaction()?;
    let (category_id, parent_id): (i64, Option<i64>) = transaction
        .query_row(
            "SELECT id, parent_id FROM categories WHERE public_id = ?",
            [&input.public_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("category_not_found", "没有找到这个分类。"))?;

    let new_parent_id = if input.strategy == "move" {
        let target_public_id = input.target_public_id.as_deref().ok_or_else(|| {
            ApiError::new("target_required", "请选择接收资料和子分类的目标分类。")
        })?;
        let (target_id, target_archived): (i64, i64) = transaction
            .query_row(
                "SELECT id, is_archived FROM categories WHERE public_id = ?",
                [target_public_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| ApiError::new("category_not_found", "没有找到目标分类。"))?;
        if target_archived != 0 {
            return Err(ApiError::new(
                "category_archived",
                "不能把资料移动到已归档分类。",
            ));
        }
        if target_id == category_id
            || parent_creates_cycle(&transaction, category_id, Some(target_id))?
        {
            return Err(ApiError::new(
                "category_cycle",
                "目标分类不能是当前分类或它的子分类。",
            ));
        }
        Some(target_id)
    } else {
        parent_id
    };

    let document_ids = {
        let mut statement = transaction
            .prepare("SELECT document_id FROM document_categories WHERE category_id = ?")?;
        let rows = statement.query_map([category_id], |row| row.get::<_, i64>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let moved_children: usize = transaction.query_row(
        "SELECT COUNT(*) FROM categories WHERE parent_id = ?",
        [category_id],
        |row| row.get(0),
    )?;

    if input.strategy == "move" {
        let target_id = new_parent_id.expect("move strategy has a target");
        let now = chrono::Utc::now().to_rfc3339();
        for document_id in &document_ids {
            transaction.execute(
                "INSERT OR IGNORE INTO document_categories(document_id, category_id, is_primary, created_at) VALUES (?, ?, 0, ?)",
                params![document_id, target_id, now],
            )?;
        }
    }

    transaction
        .execute(
            "UPDATE categories SET parent_id = ?, updated_at = ? WHERE parent_id = ?",
            params![new_parent_id, chrono::Utc::now().to_rfc3339(), category_id],
        )
        .map_err(|error| {
            category_write_error(
                error,
                "目标层级存在同名分类，请先重命名或选择其他目标分类。",
            )
        })?;
    transaction.execute("DELETE FROM categories WHERE id = ?", [category_id])?;

    for document_id in &document_ids {
        let has_primary: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM document_categories WHERE document_id = ? AND is_primary = 1)",
            [document_id],
            |row| row.get(0),
        )?;
        if !has_primary {
            let replacement: Option<i64> = transaction
                .query_row(
                    "SELECT category_id FROM document_categories WHERE document_id = ? ORDER BY category_id LIMIT 1",
                    [document_id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(replacement) = replacement {
                transaction.execute(
                    "UPDATE document_categories SET is_primary = 1 WHERE document_id = ? AND category_id = ?",
                    params![document_id, replacement],
                )?;
            }
        }
    }

    transaction.commit()?;
    Ok(DeleteCategoryResult {
        affected_documents: document_ids.len(),
        moved_children,
    })
}

fn find_category(connection: &Connection, public_id: &str) -> Result<CategoryItem, ApiError> {
    connection
        .query_row(
            r#"
            SELECT c.public_id, c.name, parent.public_id, c.sort_order, c.is_pinned, c.is_archived,
                   (
                       WITH RECURSIVE descendants(id) AS (
                           SELECT c.id
                           UNION ALL
                           SELECT child.id
                           FROM categories child
                           JOIN descendants ON child.parent_id = descendants.id
                       )
                       SELECT COUNT(DISTINCT dc.document_id)
                       FROM descendants
                       JOIN document_categories dc ON dc.category_id = descendants.id
                       JOIN documents doc ON doc.id = dc.document_id
                       WHERE doc.deleted_at IS NULL
                   )
            FROM categories c
            LEFT JOIN categories parent ON parent.id = c.parent_id
            WHERE c.public_id = ?
            "#,
            [public_id],
            |row| {
                Ok(CategoryItem {
                    public_id: row.get(0)?,
                    name: row.get(1)?,
                    parent_public_id: row.get(2)?,
                    sort_order: row.get(3)?,
                    is_pinned: row.get::<_, i64>(4)? != 0,
                    is_archived: row.get::<_, i64>(5)? != 0,
                    document_count: row.get(6)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::new("category_not_found", "没有找到这个分类。"))
}

fn category_id_by_public_id(connection: &Connection, public_id: &str) -> Result<i64, ApiError> {
    connection
        .query_row(
            "SELECT id FROM categories WHERE public_id = ?",
            [public_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("category_not_found", "没有找到这个分类。"))
}

fn validate_category_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::new(
            "invalid_category_name",
            "分类名称不能为空且不能超过 80 个字符。",
        ));
    }
    Ok(name)
}

fn validate_content_role(role: &str) -> Result<(), ApiError> {
    if matches!(
        role,
        "note"
            | "reference"
            | "tutorial"
            | "code"
            | "troubleshooting"
            | "project"
            | "prompt"
            | "other"
    ) {
        Ok(())
    } else {
        Err(ApiError::new("invalid_content_role", "资料内容角色无效。"))
    }
}

fn parent_creates_cycle(
    connection: &Connection,
    category_id: i64,
    parent_id: Option<i64>,
) -> Result<bool, ApiError> {
    let Some(parent_id) = parent_id else {
        return Ok(false);
    };
    connection
        .query_row(
            r#"
            WITH RECURSIVE descendants(id) AS (
                SELECT id FROM categories WHERE parent_id = ?
                UNION ALL
                SELECT c.id FROM categories c JOIN descendants d ON c.parent_id = d.id
            )
            SELECT EXISTS(SELECT 1 FROM descendants WHERE id = ?)
            "#,
            params![category_id, parent_id],
            |row| row.get(0),
        )
        .map_err(Into::into)
}

fn category_write_error(error: rusqlite::Error, duplicate_message: &str) -> ApiError {
    if matches!(error, rusqlite::Error::SqliteFailure(ref inner, _) if inner.extended_code == 2067)
    {
        ApiError::new("duplicate_category", duplicate_message)
    } else {
        error.into()
    }
}

fn document_from_row(row: &Row<'_>) -> rusqlite::Result<DocumentItem> {
    let source_path: String = row.get(5)?;
    let managed_path: Option<String> = row.get(6)?;
    Ok(DocumentItem {
        public_id: row.get(0)?,
        title: row.get(1)?,
        file_name: row.get(2)?,
        extension: row.get(3)?,
        mime_type: row.get(4)?,
        source_available: Path::new(&source_path).is_file(),
        managed_available: managed_path
            .as_deref()
            .is_some_and(|path| Path::new(path).is_file()),
        source_path,
        managed_path,
        source_mode: row.get(7)?,
        checksum_sha256: row.get(8)?,
        size_bytes: row.get(9)?,
        modified_at: row.get(10)?,
        imported_at: row.get(11)?,
        status: row.get(12)?,
        summary: row.get(13)?,
        extraction_status: row.get(14)?,
        kind: row.get(15)?,
        content_role: row.get(16)?,
        deleted_at: row.get(17)?,
        trash_path: row.get(18)?,
        tags: Vec::new(),
        categories: Vec::new(),
        snippet: row.get(19)?,
    })
}

fn to_fts_query(query: &str) -> String {
    query
        .split_whitespace()
        .filter(|part| !part.is_empty())
        .map(|part| format!("\"{}\"*", part.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::{
        apply_availability_results, apply_migration, availability_targets, batch_classify,
        create_category, delete_category, find_by_public_id, initialize, insert_document,
        library_info, list_categories, list_documents, list_related_documents,
        mark_document_trashed, permanently_delete_document, restore_document_metadata,
        to_fts_query, update_category, update_document, NewDocument,
    };
    use crate::models::{
        BatchClassifyInput, CreateCategoryInput, DeleteCategoryInput, ListDocumentsInput,
        UpdateCategoryInput, UpdateDocumentInput,
    };

    fn temporary_workspace() -> PathBuf {
        std::env::temp_dir().join(format!("pkb-db-test-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn creates_safe_prefix_query() {
        assert_eq!(
            to_fts_query("rust ownership"),
            "\"rust\"* AND \"ownership\"*"
        );
        assert_eq!(to_fts_query("a\"b"), "\"a\"\"b\"*");
    }

    #[test]
    fn refuses_a_newer_database_without_changing_its_records() {
        let workspace = temporary_workspace();
        let path = workspace.join("catalog.sqlite");
        let connection = initialize(&path).unwrap();
        connection
            .execute(
                "INSERT INTO schema_migrations(version, applied_at) VALUES (99, CURRENT_TIMESTAMP)",
                [],
            )
            .unwrap();
        drop(connection);
        assert_eq!(initialize(&path).unwrap_err().code, "newer_database");
        let unchanged = rusqlite::Connection::open(&path).unwrap();
        let version: i64 = unchanged
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(version, 99);
        drop(unchanged);
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn rolls_back_a_failed_schema_migration() {
        let connection =
            rusqlite::Connection::open_in_memory().expect("in-memory database should initialize");
        let error = apply_migration(
            &connection,
            "CREATE TABLE partial_change(id INTEGER); THIS IS INVALID SQL;",
        )
        .expect_err("invalid migration must fail");
        assert_eq!(error.code, "database_error");
        let partial_table_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'partial_change'",
                [],
                |row| row.get(0),
            )
            .expect("schema should remain readable");
        assert_eq!(partial_table_count, 0);
        assert!(connection.is_autocommit());
    }

    #[test]
    fn upgrades_every_previous_schema_version_to_the_latest_version() {
        let migrations = [
            include_str!("../migrations/0001_init.sql"),
            include_str!("../migrations/0002_classification.sql"),
            include_str!("../migrations/0003_repair_default_categories.sql"),
            include_str!("../migrations/0004_workflow_and_recovery.sql"),
            include_str!("../migrations/0005_trash_and_deletion.sql"),
            include_str!("../migrations/0006_operation_log.sql"),
        ];

        for previous_version in 1..migrations.len() {
            let workspace = temporary_workspace();
            let database_path = workspace.join("catalog.sqlite");
            fs::create_dir_all(&workspace).expect("historical workspace should exist");
            let connection = rusqlite::Connection::open(&database_path)
                .expect("historical database should initialize");
            for migration in migrations.iter().take(previous_version) {
                apply_migration(&connection, migration).expect("historical migration should apply");
            }
            drop(connection);

            let upgraded = initialize(&database_path).expect("historical database should upgrade");
            let schema_version: i64 = upgraded
                .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                    row.get(0)
                })
                .expect("schema version should read");
            assert_eq!(schema_version, migrations.len() as i64);
            let safety_files = fs::read_dir(&workspace)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("catalog-before-schema-6-")
                })
                .collect::<Vec<_>>();
            assert_eq!(safety_files.len(), 1);
            let preserved = rusqlite::Connection::open(safety_files[0].path()).unwrap();
            let old_version: i64 = preserved
                .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(old_version, previous_version as i64);
            drop(preserved);
            let integrity: String = upgraded
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .expect("integrity check should complete");
            assert_eq!(integrity, "ok");

            drop(upgraded);
            fs::remove_dir_all(workspace)
                .expect("temporary migration workspace should be removable");
        }
    }

    #[test]
    fn ranks_title_and_file_name_matches_before_newer_body_matches() {
        let workspace = temporary_workspace();
        let database_path = workspace.join("catalog.sqlite");
        let connection = initialize(&database_path).expect("database should initialize");

        for (public_id, title, file_name, body, imported_at) in [
            (
                "body-match",
                "Recently imported reference",
                "recent.md",
                "ownership appears only in this document body",
                "2026-12-17T12:00:00Z",
            ),
            (
                "file-match",
                "A general Rust note",
                "ownership-guide.md",
                "borrowing details",
                "2026-12-16T12:00:00Z",
            ),
            (
                "title-match",
                "Rust ownership handbook",
                "older.md",
                "borrowing details",
                "2026-12-15T12:00:00Z",
            ),
        ] {
            insert_document(
                &connection,
                &NewDocument {
                    public_id,
                    title,
                    file_name,
                    extension: "md",
                    mime_type: "text/markdown",
                    kind: "markdown",
                    content_role: "reference",
                    source_path: file_name,
                    managed_path: None,
                    source_mode: "reference",
                    checksum_sha256: public_id,
                    size_bytes: 64,
                    modified_at: imported_at,
                    imported_at,
                    status: "ready",
                    summary: "",
                    extracted_text: body,
                    extraction_status: "ready",
                },
            )
            .expect("document should insert");
        }

        let matches = list_documents(
            &connection,
            &ListDocumentsInput {
                query: Some("ownership".into()),
                kind: None,
                status: None,
                category_public_id: None,
                content_role: None,
                source_mode: None,
                sort_by: Some("imported".into()),
                sort_direction: Some("desc".into()),
                unclassified: None,
                trashed: None,
                limit: Some(20),
                offset: None,
            },
        )
        .expect("ranked search should succeed");
        assert_eq!(
            matches
                .iter()
                .map(|document| document.public_id.as_str())
                .collect::<Vec<_>>(),
            vec!["title-match", "file-match", "body-match"]
        );

        drop(connection);
        fs::remove_dir_all(&workspace).expect("temporary test workspace should be removable");
    }

    #[test]
    fn finds_related_documents_from_shared_categories_and_tags() {
        let workspace = temporary_workspace();
        let database_path = workspace.join("catalog.sqlite");
        let mut connection = initialize(&database_path).expect("database should initialize");

        for (public_id, title) in [
            ("source", "Rust ownership notes"),
            ("related", "Rust borrowing guide"),
            ("unrelated", "Cooking notes"),
        ] {
            insert_document(
                &connection,
                &NewDocument {
                    public_id,
                    title,
                    file_name: public_id,
                    extension: "md",
                    mime_type: "text/markdown",
                    kind: "markdown",
                    content_role: "note",
                    source_path: public_id,
                    managed_path: None,
                    source_mode: "reference",
                    checksum_sha256: public_id,
                    size_bytes: 32,
                    modified_at: "2026-12-17T00:00:00Z",
                    imported_at: "2026-12-17T00:00:00Z",
                    status: "ready",
                    summary: "",
                    extracted_text: title,
                    extraction_status: "ready",
                },
            )
            .expect("document should insert");
        }

        for (public_id, title, tags, categories) in [
            (
                "source",
                "Rust ownership notes",
                vec!["Rust".into(), "所有权".into()],
                vec!["category-rust".into()],
            ),
            (
                "related",
                "Rust borrowing guide",
                vec!["Rust".into()],
                vec!["category-rust".into()],
            ),
            (
                "unrelated",
                "Cooking notes",
                vec!["烹饪".into()],
                Vec::new(),
            ),
        ] {
            update_document(
                &mut connection,
                &UpdateDocumentInput {
                    public_id: public_id.into(),
                    title: title.into(),
                    summary: "".into(),
                    status: "ready".into(),
                    content_role: "note".into(),
                    tags,
                    primary_category_public_id: categories.first().cloned(),
                    category_public_ids: categories,
                },
            )
            .expect("document organization should update");
        }

        let related = list_related_documents(&connection, "source", 6)
            .expect("related documents should load");
        assert_eq!(related.len(), 1);
        assert_eq!(related[0].public_id, "related");

        mark_document_trashed(&connection, "related", None)
            .expect("related document should enter trash");
        assert!(list_related_documents(&connection, "source", 6)
            .expect("related documents should reload")
            .is_empty());

        drop(connection);
        fs::remove_dir_all(&workspace).expect("temporary test workspace should be removable");
    }

    #[test]
    fn stores_searches_and_updates_a_document() {
        let workspace = temporary_workspace();
        let database_path = workspace.join("catalog.sqlite");
        let library_path = workspace.join("library");
        let mut connection = initialize(&database_path).expect("database should initialize");

        let inserted = insert_document(
            &connection,
            &NewDocument {
                public_id: "document-1",
                title: "Rust ownership notes",
                file_name: "ownership.md",
                extension: "md",
                mime_type: "text/markdown",
                kind: "markdown",
                content_role: "note",
                source_path: "C:\\notes\\ownership.md",
                managed_path: None,
                source_mode: "reference",
                checksum_sha256: "checksum-1",
                size_bytes: 128,
                modified_at: "2026-12-14T00:00:00Z",
                imported_at: "2026-12-14T00:00:00Z",
                status: "inbox",
                summary: "Imported note",
                extracted_text: "localfirst-aurora-7319 explains borrowing and ownership",
                extraction_status: "ready",
            },
        )
        .expect("document should insert");
        assert_eq!(inserted.status, "inbox");

        let matches = list_documents(
            &connection,
            &ListDocumentsInput {
                query: Some("localfirst-aurora".into()),
                kind: None,
                status: None,
                category_public_id: None,
                content_role: None,
                source_mode: None,
                sort_by: None,
                sort_direction: None,
                unclassified: None,
                trashed: None,
                limit: Some(20),
                offset: None,
            },
        )
        .expect("full-text search should succeed");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].public_id, "document-1");

        let updated = update_document(
            &mut connection,
            &UpdateDocumentInput {
                public_id: "document-1".into(),
                title: "Rust 所有权速查".into(),
                summary: "可复用的所有权经验。".into(),
                status: "ready".into(),
                content_role: "troubleshooting".into(),
                tags: vec!["Rust".into(), "编程经验".into(), "rust".into()],
                category_public_ids: vec!["category-rust".into()],
                primary_category_public_id: Some("category-rust".into()),
            },
        )
        .expect("document should update");
        assert_eq!(updated.title, "Rust 所有权速查");
        assert_eq!(updated.status, "ready");
        assert_eq!(updated.tags.len(), 2);
        assert_eq!(updated.content_role, "troubleshooting");
        assert_eq!(updated.categories.len(), 1);

        let programming_matches = list_documents(
            &connection,
            &ListDocumentsInput {
                query: None,
                kind: None,
                status: None,
                category_public_id: Some("category-programming".into()),
                content_role: Some("troubleshooting".into()),
                source_mode: None,
                sort_by: None,
                sort_direction: None,
                unclassified: None,
                trashed: None,
                limit: Some(20),
                offset: None,
            },
        )
        .expect("parent category should include documents from child categories");
        assert_eq!(programming_matches.len(), 1);

        let categories = list_categories(&connection).expect("categories should load");
        let programming = categories
            .iter()
            .find(|category| category.public_id == "category-programming")
            .expect("programming category should exist");
        assert_eq!(programming.document_count, 1);
        let rust = categories
            .iter()
            .find(|category| category.public_id == "category-rust")
            .expect("rust category should exist");
        assert_eq!(rust.document_count, 1);

        let tauri = create_category(
            &connection,
            &CreateCategoryInput {
                name: "Tauri".into(),
                parent_public_id: Some("category-rust".into()),
            },
        )
        .expect("child category should be created");
        let cycle = update_category(
            &connection,
            &UpdateCategoryInput {
                public_id: "category-rust".into(),
                name: "Rust".into(),
                parent_public_id: Some(tauri.public_id.clone()),
                is_pinned: false,
                is_archived: false,
            },
        )
        .expect_err("moving a category under its descendant must fail");
        assert_eq!(cycle.code, "category_cycle");

        let batch = batch_classify(
            &mut connection,
            &BatchClassifyInput {
                public_ids: vec!["document-1".into()],
                category_public_id: tauri.public_id.clone(),
                content_role: Some("project".into()),
                mark_ready: true,
            },
        )
        .expect("batch classification should succeed");
        assert_eq!(batch.updated, 1);
        let after_batch = find_by_public_id(&connection, "document-1")
            .expect("document query should succeed")
            .expect("document should exist");
        assert_eq!(after_batch.content_role, "project");
        assert_eq!(after_batch.categories.len(), 2);

        let targets = availability_targets(&connection, Some(&["document-1".into()]))
            .expect("availability targets should load");
        let missing = apply_availability_results(
            &mut connection,
            &targets
                .into_iter()
                .map(|target| (target, false))
                .collect::<Vec<_>>(),
        )
        .expect("missing status should update");
        assert_eq!(missing.missing, 1);
        let missing_document = find_by_public_id(&connection, "document-1")
            .expect("document query should succeed")
            .expect("document should exist");
        assert_eq!(missing_document.status, "missing");

        let targets = availability_targets(&connection, Some(&["document-1".into()]))
            .expect("availability targets should reload");
        let restored = apply_availability_results(
            &mut connection,
            &targets
                .into_iter()
                .map(|target| (target, true))
                .collect::<Vec<_>>(),
        )
        .expect("status should restore");
        assert_eq!(restored.restored, 1);

        update_category(
            &connection,
            &UpdateCategoryInput {
                public_id: tauri.public_id.clone(),
                name: "Tauri".into(),
                parent_public_id: Some("category-rust".into()),
                is_pinned: false,
                is_archived: true,
            },
        )
        .expect("category should archive without deleting documents");
        let archived = list_categories(&connection)
            .expect("categories should load")
            .into_iter()
            .find(|category| category.public_id == tauri.public_id)
            .expect("archived category should remain available");
        assert!(archived.is_archived);

        let tag_matches = list_documents(
            &connection,
            &ListDocumentsInput {
                query: Some("编程经验".into()),
                kind: None,
                status: None,
                category_public_id: None,
                content_role: None,
                source_mode: None,
                sort_by: None,
                sort_direction: None,
                unclassified: None,
                trashed: None,
                limit: Some(20),
                offset: None,
            },
        )
        .expect("tag search should succeed");
        assert_eq!(tag_matches.len(), 1);
        assert_eq!(tag_matches[0].public_id, "document-1");

        let info = library_info(&connection, &library_path, &database_path)
            .expect("library statistics should load");
        assert_eq!(info.total_documents, 1);
        assert_eq!(info.inbox_documents, 0);
        assert_eq!(info.indexed_documents, 1);
        assert_eq!(info.ready_documents, 1);
        assert_eq!(info.missing_documents, 0);
        assert_eq!(info.unclassified_documents, 0);
        assert_eq!(info.trashed_documents, 0);

        let deleted_category = delete_category(
            &mut connection,
            &DeleteCategoryInput {
                public_id: tauri.public_id,
                strategy: "detach".into(),
                target_public_id: None,
            },
        )
        .expect("category should delete without deleting documents");
        assert_eq!(deleted_category.affected_documents, 1);
        let after_category_delete = find_by_public_id(&connection, "document-1")
            .expect("document lookup should succeed")
            .expect("document must survive category deletion");
        assert_eq!(after_category_delete.categories.len(), 1);

        let trashed = mark_document_trashed(&connection, "document-1", None)
            .expect("document metadata should enter trash");
        assert!(trashed.deleted_at.is_some());
        let active_documents = list_documents(
            &connection,
            &ListDocumentsInput {
                query: None,
                kind: None,
                status: None,
                category_public_id: None,
                content_role: None,
                source_mode: None,
                sort_by: None,
                sort_direction: None,
                unclassified: None,
                trashed: None,
                limit: Some(20),
                offset: None,
            },
        )
        .expect("active document list should load");
        assert!(active_documents.is_empty());
        let trash_documents = list_documents(
            &connection,
            &ListDocumentsInput {
                query: None,
                kind: None,
                status: None,
                category_public_id: None,
                content_role: None,
                source_mode: None,
                sort_by: None,
                sort_direction: None,
                unclassified: None,
                trashed: Some(true),
                limit: Some(20),
                offset: None,
            },
        )
        .expect("trash list should load");
        assert_eq!(trash_documents.len(), 1);
        let trashed_info = library_info(&connection, &library_path, &database_path)
            .expect("trash statistics should load");
        assert_eq!(trashed_info.total_documents, 0);
        assert_eq!(trashed_info.trashed_documents, 1);

        restore_document_metadata(&connection, "document-1", None)
            .expect("document metadata should restore");
        let premature_delete = permanently_delete_document(&connection, "document-1")
            .expect_err("active documents cannot be permanently deleted");
        assert_eq!(premature_delete.code, "document_not_trashed");
        mark_document_trashed(&connection, "document-1", None)
            .expect("document should enter trash again");
        permanently_delete_document(&connection, "document-1")
            .expect("trashed document should be permanently deleted");
        assert!(find_by_public_id(&connection, "document-1")
            .expect("lookup should succeed")
            .is_none());

        drop(connection);
        let reopened = initialize(&database_path).expect("migrations should be idempotent");
        drop(reopened);
        fs::remove_dir_all(&workspace).expect("temporary test workspace should be removable");
    }
}
