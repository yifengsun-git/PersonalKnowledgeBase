mod classifier;
mod db;
mod importer;
mod models;
mod recovery;
mod updates;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

use models::{
    ApiError, AutoBackupSettings, BackupInfo, BatchClassifyInput, BatchClassifyResult,
    CategoryItem, CheckAvailabilityInput, CheckAvailabilityResult, ClassificationSuggestion,
    CreateCategoryInput, CreateNoteInput, DeleteCategoryInput, DeleteCategoryResult, DocumentItem,
    ImportBatchResult, ImportPathsInput, LibraryInfo, ListDocumentsInput, OperationLogItem,
    RefreshAllResult, RelocateStorageInput, RelocateStorageResult, RestorePreview,
    UpdateCategoryInput, UpdateDocumentInput,
};
use rusqlite::{Connection, DatabaseName, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};
use walkdir::WalkDir;

#[derive(Clone)]
pub(crate) struct AppPaths {
    library_root: PathBuf,
    database_path: PathBuf,
}

struct AppState {
    connection: Arc<Mutex<Connection>>,
    paths: AppPaths,
    config_path: PathBuf,
}

const MAX_BACKUP_FILES: usize = 15;

#[derive(Debug, Serialize, Deserialize)]
struct StorageConfig {
    library_root: String,
    database_path: String,
}

#[tauri::command]
fn get_library_info(state: State<'_, AppState>) -> Result<LibraryInfo, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::library_info(
        &connection,
        &state.paths.library_root,
        &state.paths.database_path,
    )
}

#[tauri::command]
fn list_documents(
    state: State<'_, AppState>,
    input: ListDocumentsInput,
) -> Result<Vec<DocumentItem>, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::list_documents(&connection, &input)
}

#[tauri::command]
fn list_related_documents(
    state: State<'_, AppState>,
    public_id: String,
    limit: Option<u32>,
) -> Result<Vec<DocumentItem>, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::list_related_documents(&connection, &public_id, limit.unwrap_or(6))
}

#[tauri::command]
fn list_categories(state: State<'_, AppState>) -> Result<Vec<CategoryItem>, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::list_categories(&connection)
}

#[tauri::command]
fn list_operation_logs(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<OperationLogItem>, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::list_operation_logs(&connection, limit.unwrap_or(20))
}

#[tauri::command]
fn create_category(
    state: State<'_, AppState>,
    input: CreateCategoryInput,
) -> Result<CategoryItem, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::create_category(&connection, &input)
}

#[tauri::command]
fn update_category(
    state: State<'_, AppState>,
    input: UpdateCategoryInput,
) -> Result<CategoryItem, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::update_category(&connection, &input)
}

#[tauri::command]
fn delete_category(
    state: State<'_, AppState>,
    input: DeleteCategoryInput,
) -> Result<DeleteCategoryResult, ApiError> {
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let result = db::delete_category(&mut connection, &input)?;
    let _ = db::record_operation(
        &connection,
        "delete_category",
        "category",
        Some(&input.public_id),
        "删除分类",
        &serde_json::json!({
            "strategy": input.strategy,
            "targetPublicId": input.target_public_id,
            "affectedDocuments": result.affected_documents,
            "movedChildren": result.moved_children,
        })
        .to_string(),
    );
    Ok(result)
}

#[tauri::command]
fn batch_classify(
    state: State<'_, AppState>,
    input: BatchClassifyInput,
) -> Result<BatchClassifyResult, ApiError> {
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::batch_classify(&mut connection, &input)
}

#[tauri::command]
fn suggest_classification(
    state: State<'_, AppState>,
    public_id: String,
) -> Result<ClassificationSuggestion, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    classifier::suggest_classification(&connection, &public_id)
}

#[tauri::command]
async fn import_paths(
    state: State<'_, AppState>,
    input: ImportPathsInput,
) -> Result<ImportBatchResult, ApiError> {
    let connection = Arc::clone(&state.connection);
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        importer::import_paths(&connection, &paths, input)
    })
    .await
    .map_err(|error| ApiError::new("import_task_failed", format!("导入任务异常终止：{error}")))?
}

fn safe_note_file_stem(title: &str) -> String {
    let mut stem = title
        .chars()
        .map(|character| {
            if matches!(
                character,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            ) || character.is_control()
            {
                '_'
            } else {
                character
            }
        })
        .take(80)
        .collect::<String>();
    stem = stem.trim().trim_end_matches(['.', ' ']).to_owned();
    if stem.is_empty() {
        return "未命名笔记".to_owned();
    }
    let uppercase = stem.to_ascii_uppercase();
    let reserved = matches!(uppercase.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (uppercase.len() == 4
            && (uppercase.starts_with("COM") || uppercase.starts_with("LPT"))
            && uppercase
                .chars()
                .last()
                .is_some_and(|value| ('1'..='9').contains(&value)));
    if reserved {
        stem.insert(0, '_');
    }
    stem
}

fn unique_text_asset_path(directory: &Path, title: &str, suffix: &str) -> PathBuf {
    let stem = safe_note_file_stem(title);
    let first = directory.join(format!("{stem}{suffix}"));
    if !first.exists() {
        return first;
    }
    for index in 2..=10_000 {
        let candidate = directory.join(format!("{stem}-{index}{suffix}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    directory.join(format!("{stem}-{}{suffix}", uuid::Uuid::new_v4()))
}

fn create_markdown_note(
    connection: &Connection,
    paths: &AppPaths,
    input: &CreateNoteInput,
) -> Result<DocumentItem, ApiError> {
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 120 {
        return Err(ApiError::new(
            "invalid_note_title",
            "笔记标题需要包含 1 到 120 个字符。",
        ));
    }
    if input.content.len() > 2 * 1024 * 1024 {
        return Err(ApiError::new(
            "note_too_large",
            "单篇内置笔记暂时不能超过 2 MB。",
        ));
    }
    let (directory_name, suffix, kind, content_role) = match input.asset_type.as_deref() {
        Some("prompt") => ("Prompts", ".prompt.md", "prompt", "prompt"),
        Some("note") | None => ("Notes", ".md", "markdown", "note"),
        Some(_) => {
            return Err(ApiError::new(
                "invalid_asset_type",
                "文本资产类型必须是 note 或 prompt。",
            ))
        }
    };
    let directory = paths
        .library_root
        .join(directory_name)
        .join(chrono::Local::now().format("%Y").to_string())
        .join(chrono::Local::now().format("%m").to_string());
    fs::create_dir_all(&directory)?;
    let final_path = unique_text_asset_path(&directory, title, suffix);
    let temporary_path = directory.join(format!(".creating-{}.tmp", uuid::Uuid::new_v4()));
    let markdown = format!("# {title}\n\n{}", input.content.trim());
    fs::write(&temporary_path, markdown.as_bytes())?;
    let checksum = importer::hash_file(&temporary_path)?;
    if db::find_by_checksum(connection, &checksum)?.is_some() {
        let _ = fs::remove_file(&temporary_path);
        return Err(ApiError::new(
            "duplicate_content",
            "相同内容的笔记已经存在于资料库中。",
        ));
    }
    if let Err(error) = fs::rename(&temporary_path, &final_path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }
    let path = final_path.to_string_lossy().into_owned();
    let file_name = final_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let now = chrono::Utc::now().to_rfc3339();
    let summary = input
        .content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(180)
        .collect::<String>();
    let public_id = uuid::Uuid::new_v4().to_string();
    let result = db::insert_document(
        connection,
        &db::NewDocument {
            public_id: &public_id,
            title,
            file_name: &file_name,
            extension: "md",
            mime_type: "text/markdown",
            kind,
            content_role,
            source_path: &path,
            managed_path: Some(&path),
            source_mode: "managed",
            checksum_sha256: &checksum,
            size_bytes: markdown.len() as i64,
            modified_at: &now,
            imported_at: &now,
            status: "inbox",
            summary: &summary,
            extracted_text: &markdown,
            extraction_status: "ready",
        },
    );
    if result.is_err() {
        let _ = fs::remove_file(&final_path);
    }
    result
}

fn editable_note_target(
    connection: &Connection,
    paths: &AppPaths,
    public_id: &str,
) -> Result<(DocumentItem, PathBuf), ApiError> {
    let document = db::find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这篇笔记。"))?;
    if document.deleted_at.is_some()
        || document.source_mode != "managed"
        || !matches!(document.kind.as_str(), "markdown" | "prompt")
    {
        return Err(ApiError::new(
            "note_not_editable",
            "只有 Notes 或 Prompts 目录中的自建文本资产可以在应用内编辑正文。",
        ));
    }
    let managed_path = document
        .managed_path
        .as_deref()
        .ok_or_else(|| ApiError::new("note_not_editable", "这篇笔记没有托管文件。"))?;
    let path = PathBuf::from(managed_path);
    if !path.is_file() {
        return Err(ApiError::new(
            "file_missing",
            "笔记文件不存在或已经被移动。",
        ));
    }
    let asset_root = if document.kind == "prompt" {
        paths.library_root.join("Prompts")
    } else {
        paths.library_root.join("Notes")
    };
    ensure_path_inside(&path, &asset_root, "只有自建文本资产可以编辑。")?;
    Ok((document, path))
}

#[tauri::command]
fn get_note_content(state: State<'_, AppState>, public_id: String) -> Result<String, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let (_, path) = editable_note_target(&connection, &state.paths, &public_id)?;
    let metadata = fs::metadata(&path)?;
    if metadata.len() > 2 * 1024 * 1024 {
        return Err(ApiError::new(
            "note_too_large",
            "应用内编辑的 Markdown 笔记不能超过 2 MB。",
        ));
    }
    fs::read_to_string(path)
        .map_err(|error| ApiError::new("note_read_failed", format!("笔记读取失败：{error}")))
}

fn update_markdown_note(
    connection: &mut Connection,
    paths: &AppPaths,
    public_id: &str,
    content: &str,
) -> Result<DocumentItem, ApiError> {
    if content.len() > 2 * 1024 * 1024 {
        return Err(ApiError::new(
            "note_too_large",
            "应用内编辑的 Markdown 笔记不能超过 2 MB。",
        ));
    }
    let (_, path) = editable_note_target(connection, paths, public_id)?;
    let parent = path
        .parent()
        .ok_or_else(|| ApiError::new("invalid_note_path", "笔记路径无效。"))?;
    let temporary = parent.join(format!(".updating-{}.tmp", uuid::Uuid::new_v4()));
    let previous = parent.join(format!(".previous-{}.md", uuid::Uuid::new_v4()));
    fs::write(&temporary, content.as_bytes())?;
    let checksum = importer::hash_file(&temporary)?;
    if db::find_by_checksum(connection, &checksum)?
        .is_some_and(|existing| existing.public_id != public_id)
    {
        let _ = fs::remove_file(&temporary);
        return Err(ApiError::new(
            "duplicate_content",
            "相同内容的资料已经存在于知识库中。",
        ));
    }
    if let Err(error) = fs::rename(&path, &previous) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temporary, &path) {
        let _ = fs::rename(&previous, &path);
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    let updated = (|| {
        let metadata = fs::metadata(&path)?;
        let modified_at: chrono::DateTime<chrono::Utc> = metadata
            .modified()
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
            .into();
        db::update_extracted_content(
            connection,
            public_id,
            &db::RefreshedDocument {
                checksum_sha256: &checksum,
                size_bytes: metadata.len() as i64,
                modified_at: &modified_at.to_rfc3339(),
                extracted_text: content,
                extraction_status: "ready",
            },
        )
    })();
    let document = match updated {
        Ok(document) => document,
        Err(error) => {
            let _ = fs::remove_file(&path);
            let _ = fs::rename(&previous, &path);
            return Err(error);
        }
    };
    let _ = fs::remove_file(&previous);
    Ok(document)
}

#[tauri::command]
fn update_note_content(
    state: State<'_, AppState>,
    public_id: String,
    content: String,
) -> Result<DocumentItem, ApiError> {
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let document = update_markdown_note(&mut connection, &state.paths, &public_id, &content)?;
    let asset_label = if document.kind == "prompt" {
        "Prompt"
    } else {
        "Markdown 笔记"
    };
    let _ = db::record_operation(
        &connection,
        "update_note",
        "document",
        Some(&public_id),
        &format!("更新 {asset_label}：{}", document.title),
        "{}",
    );
    Ok(document)
}

#[tauri::command]
fn create_note(
    state: State<'_, AppState>,
    input: CreateNoteInput,
) -> Result<DocumentItem, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let document = create_markdown_note(&connection, &state.paths, &input)?;
    let asset_label = if document.kind == "prompt" {
        "Prompt"
    } else {
        "Markdown 笔记"
    };
    let _ = db::record_operation(
        &connection,
        "create_note",
        "document",
        Some(&document.public_id),
        &format!("新建 {asset_label}：{}", document.title),
        "{}",
    );
    Ok(document)
}

#[tauri::command]
async fn check_document_availability(
    state: State<'_, AppState>,
    input: CheckAvailabilityInput,
) -> Result<CheckAvailabilityResult, ApiError> {
    let connection = Arc::clone(&state.connection);
    tauri::async_runtime::spawn_blocking(move || {
        let mut connection = connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        let targets = db::availability_targets(&connection, input.public_ids.as_deref())?;
        let results = targets
            .into_iter()
            .map(|target| {
                let exists = PathBuf::from(&target.path).is_file();
                (target, exists)
            })
            .collect::<Vec<_>>();
        db::apply_availability_results(&mut connection, &results)
    })
    .await
    .map_err(|error| {
        ApiError::new(
            "availability_task_failed",
            format!("文件检查异常终止：{error}"),
        )
    })?
}

#[tauri::command]
async fn refresh_document(
    state: State<'_, AppState>,
    public_id: String,
) -> Result<DocumentItem, ApiError> {
    let connection = Arc::clone(&state.connection);
    tauri::async_runtime::spawn_blocking(move || {
        let mut connection = connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        importer::refresh_document(&mut connection, &public_id)
    })
    .await
    .map_err(|error| ApiError::new("refresh_task_failed", format!("刷新索引异常终止：{error}")))?
}

#[tauri::command]
async fn refresh_all_documents(state: State<'_, AppState>) -> Result<RefreshAllResult, ApiError> {
    let connection = Arc::clone(&state.connection);
    tauri::async_runtime::spawn_blocking(move || {
        let mut connection = connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        let result = importer::refresh_all_documents(&mut connection)?;
        let _ = db::record_operation(
            &connection,
            "refresh_all_indexes",
            "library",
            None,
            &format!(
                "刷新全部索引：成功 {}，缺失 {}，失败 {}",
                result.refreshed, result.missing, result.failed
            ),
            &serde_json::json!({
                "total": result.total,
                "refreshed": result.refreshed,
                "missing": result.missing,
                "failed": result.failed,
            })
            .to_string(),
        );
        Ok(result)
    })
    .await
    .map_err(|error| {
        ApiError::new(
            "refresh_all_task_failed",
            format!("刷新全部索引异常终止：{error}"),
        )
    })?
}

#[tauri::command]
async fn relink_reference_document(
    state: State<'_, AppState>,
    public_id: String,
    new_path: String,
) -> Result<DocumentItem, ApiError> {
    let connection = Arc::clone(&state.connection);
    tauri::async_runtime::spawn_blocking(move || {
        let mut connection = connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        let document =
            importer::relink_reference_document(&mut connection, &public_id, Path::new(&new_path))?;
        let _ = db::record_operation(
            &connection,
            "relink_document",
            "document",
            Some(&public_id),
            &format!("重新定位引用文件：{}", document.file_name),
            &serde_json::json!({ "newPath": new_path }).to_string(),
        );
        Ok(document)
    })
    .await
    .map_err(|error| {
        ApiError::new(
            "relink_task_failed",
            format!("重新定位任务异常终止：{error}"),
        )
    })?
}

fn copy_library_tree(source: &Path, target: &Path) -> Result<(), ApiError> {
    fs::create_dir_all(target)?;
    for entry in WalkDir::new(source).follow_links(false) {
        let entry = entry.map_err(|error| {
            ApiError::new("storage_copy_failed", format!("读取资料目录失败：{error}"))
        })?;
        let relative = entry
            .path()
            .strip_prefix(source)
            .map_err(|_| ApiError::new("storage_copy_failed", "无法计算资料迁移的相对路径。"))?;
        let destination = target.join(relative);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&destination)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

fn remap_path(value: Option<String>, old_root: &Path, new_root: &Path) -> Option<String> {
    let value = value?;
    let path = PathBuf::from(&value);
    path.strip_prefix(old_root)
        .ok()
        .map(|relative| new_root.join(relative).to_string_lossy().into_owned())
        .or(Some(value))
}

fn rewrite_copied_library_paths(
    connection: &mut Connection,
    old_root: &Path,
    new_root: &Path,
) -> Result<(), ApiError> {
    let rows = {
        let mut statement = connection
            .prepare("SELECT public_id, source_path, managed_path, trash_path FROM documents")?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let transaction = connection.transaction()?;
    for (public_id, source_path, managed_path, trash_path) in rows {
        transaction.execute(
            "UPDATE documents SET source_path = ?, managed_path = ?, trash_path = ? WHERE public_id = ?",
            rusqlite::params![
                remap_path(Some(source_path), old_root, new_root),
                remap_path(managed_path, old_root, new_root),
                remap_path(trash_path, old_root, new_root),
                public_id,
            ],
        )?;
    }
    transaction.commit()?;
    Ok(())
}

#[tauri::command]
async fn relocate_storage(
    state: State<'_, AppState>,
    input: RelocateStorageInput,
) -> Result<RelocateStorageResult, ApiError> {
    let connection = Arc::clone(&state.connection);
    let current_paths = state.paths.clone();
    let config_path = state.config_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let library_parent = input.library_parent.map(PathBuf::from).ok_or_else(|| {
            ApiError::new("missing_storage_parent", "请同时选择资料目录和数据库目录。")
        })?;
        let database_parent = input.database_parent.map(PathBuf::from).ok_or_else(|| {
            ApiError::new("missing_storage_parent", "请同时选择资料目录和数据库目录。")
        })?;
        if !library_parent.is_dir() || !database_parent.is_dir() {
            return Err(ApiError::new(
                "invalid_storage_parent",
                "请选择已经存在的文件夹。",
            ));
        }
        let library_parent = library_parent.canonicalize()?;
        let database_parent = database_parent.canonicalize()?;
        let current_library = current_paths.library_root.canonicalize()?;
        if library_parent.starts_with(&current_library)
            || database_parent.starts_with(&current_library)
        {
            return Err(ApiError::new(
                "unsafe_storage_target",
                "新的资料或数据库位置不能位于当前知识库内部。",
            ));
        }

        let new_library = library_parent.join("PersonalKnowledgeBase");
        let new_database_dir = database_parent.join("PersonalKnowledgeBaseDatabase");
        let new_database = new_database_dir.join("catalog.sqlite");
        let library_changes = new_library != current_paths.library_root;
        let database_changes = new_database != current_paths.database_path;
        if !library_changes && !database_changes {
            return Err(ApiError::new(
                "storage_unchanged",
                "选择的位置与当前存储位置相同。",
            ));
        }
        if library_changes && !database_changes {
            return Err(ApiError::new(
                "database_target_unchanged",
                "更换知识库位置时，请同时为数据库选择一个新的上级目录，以便保留原数据库。",
            ));
        }
        if library_changes && new_library.exists() {
            return Err(ApiError::new(
                "storage_target_exists",
                "目标位置已经存在 PersonalKnowledgeBase 文件夹，请选择其他位置。",
            ));
        }
        if database_changes && new_database_dir.exists() {
            return Err(ApiError::new(
                "storage_target_exists",
                "目标位置已经存在 PersonalKnowledgeBaseDatabase 文件夹，请选择其他位置。",
            ));
        }

        let suffix = uuid::Uuid::new_v4().simple().to_string();
        let staged_library = library_parent.join(format!(".pkb-library-{suffix}"));
        let staged_database_dir = database_parent.join(format!(".pkb-database-{suffix}"));
        let staged_database = staged_database_dir.join("catalog.sqlite");
        let migration = (|| -> Result<(), ApiError> {
            if library_changes {
                copy_library_tree(&current_paths.library_root, &staged_library)?;
            }
            if database_changes {
                fs::create_dir_all(&staged_database_dir)?;
                let source = connection
                    .lock()
                    .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
                source.backup(DatabaseName::Main, &staged_database, None)?;
                drop(source);
                if library_changes {
                    let mut copied = Connection::open(&staged_database)?;
                    rewrite_copied_library_paths(
                        &mut copied,
                        &current_paths.library_root,
                        &new_library,
                    )?;
                    let integrity: String =
                        copied.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
                    if integrity != "ok" {
                        return Err(ApiError::new(
                            "storage_integrity_failed",
                            "迁移后的数据库完整性检查未通过。",
                        ));
                    }
                }
            }
            if library_changes {
                fs::rename(&staged_library, &new_library)?;
            }
            if database_changes {
                fs::rename(&staged_database_dir, &new_database_dir)?;
            }
            if let Some(parent) = config_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(
                &config_path,
                serde_json::to_vec_pretty(&StorageConfig {
                    library_root: new_library.to_string_lossy().into_owned(),
                    database_path: new_database.to_string_lossy().into_owned(),
                })
                .map_err(|error| {
                    ApiError::new(
                        "storage_config_failed",
                        format!("存储位置配置生成失败：{error}"),
                    )
                })?,
            )?;
            Ok(())
        })();
        if migration.is_err() {
            let _ = fs::remove_dir_all(&staged_library);
            let _ = fs::remove_dir_all(&staged_database_dir);
        }
        migration?;
        Ok(RelocateStorageResult {
            library_path: new_library.to_string_lossy().into_owned(),
            database_path: new_database.to_string_lossy().into_owned(),
            restart_required: true,
        })
    })
    .await
    .map_err(|error| ApiError::new("storage_task_failed", format!("存储迁移异常终止：{error}")))?
}

#[tauri::command]
fn create_backup(state: State<'_, AppState>) -> Result<BackupInfo, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let backup = create_retained_database_backup(&connection, &state.paths, "manual", &[])?;
    let _ = db::record_operation(
        &connection,
        "create_backup",
        "database",
        None,
        &format!("创建数据库备份：{}", backup.file_name),
        "{}",
    );
    Ok(backup)
}

#[tauri::command]
fn list_backups(state: State<'_, AppState>) -> Result<Vec<BackupInfo>, ApiError> {
    backup_files(&state.paths)
}

fn read_auto_backup_settings(connection: &Connection) -> Result<AutoBackupSettings, ApiError> {
    let value = connection
        .query_row(
            "SELECT value_json FROM settings WHERE key = 'auto_backup'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    match value {
        Some(value) => serde_json::from_str(&value).map_err(|error| {
            ApiError::new(
                "invalid_auto_backup_settings",
                format!("自动备份设置损坏：{error}"),
            )
        }),
        None => Ok(AutoBackupSettings {
            frequency: "off".to_owned(),
            last_backup_at: None,
        }),
    }
}

fn write_auto_backup_settings(
    connection: &Connection,
    settings: &AutoBackupSettings,
) -> Result<(), ApiError> {
    connection.execute(
        r#"
        INSERT INTO settings(key, value_json, updated_at) VALUES ('auto_backup', ?, ?)
        ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at
        "#,
        rusqlite::params![
            serde_json::to_string(settings).map_err(|error| ApiError::new(
                "serialize_settings_failed",
                format!("自动备份设置保存失败：{error}")
            ))?,
            chrono::Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(())
}

#[tauri::command]
fn get_auto_backup_settings(state: State<'_, AppState>) -> Result<AutoBackupSettings, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    read_auto_backup_settings(&connection)
}

#[tauri::command]
fn update_auto_backup_settings(
    state: State<'_, AppState>,
    frequency: String,
) -> Result<AutoBackupSettings, ApiError> {
    if !matches!(frequency.as_str(), "off" | "daily" | "weekly") {
        return Err(ApiError::new("invalid_frequency", "自动备份频率无效。"));
    }
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let mut settings = read_auto_backup_settings(&connection)?;
    settings.frequency = frequency;
    write_auto_backup_settings(&connection, &settings)?;
    Ok(settings)
}

#[tauri::command]
fn check_auto_backup(state: State<'_, AppState>) -> Result<Option<BackupInfo>, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let mut settings = read_auto_backup_settings(&connection)?;
    let interval_hours = match settings.frequency.as_str() {
        "daily" => 24,
        "weekly" => 24 * 7,
        _ => return Ok(None),
    };
    let due = settings
        .last_backup_at
        .as_deref()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .map(|last| {
            chrono::Utc::now()
                .signed_duration_since(last.with_timezone(&chrono::Utc))
                .num_hours()
                >= interval_hours
        })
        .unwrap_or(true);
    if !due {
        return Ok(None);
    }
    let backup = create_retained_database_backup(&connection, &state.paths, "auto", &[])?;
    settings.last_backup_at = Some(chrono::Utc::now().to_rfc3339());
    write_auto_backup_settings(&connection, &settings)?;
    let _ = db::record_operation(
        &connection,
        "create_backup",
        "database",
        None,
        &format!("自动创建数据库备份：{}", backup.file_name),
        &serde_json::json!({ "frequency": settings.frequency }).to_string(),
    );
    Ok(Some(backup))
}

#[tauri::command]
fn preview_backup_restore(
    state: State<'_, AppState>,
    file_name: String,
) -> Result<RestorePreview, ApiError> {
    let backup_path = validated_backup_path(&state.paths, &file_name)?;
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    build_restore_preview(&connection, &backup_path, &file_name)
}

#[tauri::command]
fn delete_backup(state: State<'_, AppState>, file_name: String) -> Result<(), ApiError> {
    let path = validated_backup_path(&state.paths, &file_name)?;
    fs::remove_file(&path)?;
    if let Ok(connection) = state.connection.lock() {
        let _ = db::record_operation(
            &connection,
            "delete_backup",
            "database",
            None,
            &format!("删除数据库备份：{file_name}"),
            "{}",
        );
    }
    Ok(())
}

#[tauri::command]
fn restore_backup(state: State<'_, AppState>, file_name: String) -> Result<LibraryInfo, ApiError> {
    let backup_path = validated_backup_path(&state.paths, &file_name)?;
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    build_restore_preview(&connection, &backup_path, &file_name)?;
    create_retained_database_backup(
        &connection,
        &state.paths,
        "before-restore",
        std::slice::from_ref(&backup_path),
    )?;
    let source = Connection::open(&backup_path)?;
    source.query_row("PRAGMA integrity_check", [], |row| {
        let result: String = row.get(0)?;
        if result == "ok" {
            Ok(())
        } else {
            Err(rusqlite::Error::InvalidQuery)
        }
    })?;
    connection.restore(
        DatabaseName::Main,
        &backup_path,
        None::<fn(rusqlite::backup::Progress)>,
    )?;
    connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA wal_checkpoint(TRUNCATE);")?;
    db::migrate(&connection)?;
    let _ = db::record_operation(
        &connection,
        "restore_backup",
        "database",
        None,
        &format!("恢复数据库备份：{file_name}"),
        "{}",
    );
    db::library_info(
        &connection,
        &state.paths.library_root,
        &state.paths.database_path,
    )
}

#[tauri::command]
fn reveal_document(state: State<'_, AppState>, public_id: String) -> Result<(), ApiError> {
    let path = {
        let connection = state
            .connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        db::path_for_public_id(&connection, &public_id)?
    }
    .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))?;

    reveal_in_file_manager(PathBuf::from(path))
}

#[tauri::command]
fn open_document(state: State<'_, AppState>, public_id: String) -> Result<(), ApiError> {
    let path = document_path(&state, &public_id)?;
    open_with_default_application(path)
}

#[tauri::command]
fn update_document(
    state: State<'_, AppState>,
    input: UpdateDocumentInput,
) -> Result<DocumentItem, ApiError> {
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    db::update_document(&mut connection, &input)
}

#[tauri::command]
fn trash_document(state: State<'_, AppState>, public_id: String) -> Result<DocumentItem, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let target = db::removal_target(&connection, &public_id)?;
    if target.deleted_at.is_some() {
        return Err(ApiError::new(
            "document_already_trashed",
            "这项资料已经在回收站中。",
        ));
    }

    let mut moved: Option<(PathBuf, PathBuf)> = None;
    let trash_path = if target.source_mode == "managed" {
        if let Some(managed_path) = target.managed_path.as_deref() {
            let source = PathBuf::from(managed_path);
            if source.is_file() {
                ensure_path_inside(
                    &source,
                    &state.paths.library_root,
                    "托管文件不在知识库目录中。",
                )?;
                let destination = unique_trash_path(&state.paths, &target.file_name)?;
                fs::rename(&source, &destination)?;
                moved = Some((source, destination.clone()));
                Some(destination.to_string_lossy().into_owned())
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    match db::mark_document_trashed(&connection, &target.public_id, trash_path.as_deref()) {
        Ok(document) => {
            let _ = db::record_operation(
                &connection,
                "trash_document",
                "document",
                Some(&target.public_id),
                &format!("移入回收站：{}", target.file_name),
                &serde_json::json!({ "sourceMode": target.source_mode }).to_string(),
            );
            Ok(document)
        }
        Err(error) => {
            if let Some((source, destination)) = moved {
                let _ = fs::rename(destination, source);
            }
            Err(error)
        }
    }
}

#[tauri::command]
fn restore_document(
    state: State<'_, AppState>,
    public_id: String,
) -> Result<DocumentItem, ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let target = db::removal_target(&connection, &public_id)?;
    if target.deleted_at.is_none() {
        return Err(ApiError::new(
            "document_not_trashed",
            "这项资料不在回收站中。",
        ));
    }

    let mut moved: Option<(PathBuf, PathBuf)> = None;
    let restored_path = if target.source_mode == "managed" {
        match (target.trash_path.as_deref(), target.managed_path.as_deref()) {
            (Some(trash_path), Some(managed_path)) if Path::new(trash_path).is_file() => {
                let source = PathBuf::from(trash_path);
                ensure_path_inside(
                    &source,
                    &trash_directory(&state.paths),
                    "回收站文件路径无效。",
                )?;
                let destination = unique_restore_path(Path::new(managed_path));
                if let Some(parent) = destination.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(&source, &destination)?;
                moved = Some((source, destination.clone()));
                Some(destination.to_string_lossy().into_owned())
            }
            _ => None,
        }
    } else {
        None
    };

    match db::restore_document_metadata(&connection, &public_id, restored_path.as_deref()) {
        Ok(document) => {
            let _ = db::record_operation(
                &connection,
                "restore_document",
                "document",
                Some(&public_id),
                &format!("从回收站恢复：{}", target.file_name),
                "{}",
            );
            Ok(document)
        }
        Err(error) => {
            if let Some((source, destination)) = moved {
                let _ = fs::rename(destination, source);
            }
            Err(error)
        }
    }
}

#[tauri::command]
fn permanently_delete_document(
    state: State<'_, AppState>,
    public_id: String,
) -> Result<(), ApiError> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
    let target = db::removal_target(&connection, &public_id)?;
    if target.deleted_at.is_none() {
        return Err(ApiError::new(
            "document_not_trashed",
            "只有回收站中的资料才能永久删除。",
        ));
    }

    let mut tombstone: Option<(PathBuf, PathBuf)> = None;
    if target.source_mode == "managed" {
        if let Some(trash_path) = target.trash_path.as_deref() {
            let source = PathBuf::from(trash_path);
            if source.is_file() {
                ensure_path_inside(
                    &source,
                    &trash_directory(&state.paths),
                    "回收站文件路径无效。",
                )?;
                let staged = trash_directory(&state.paths)
                    .join(format!(".deleting-{}", uuid::Uuid::new_v4()));
                fs::rename(&source, &staged)?;
                tombstone = Some((source, staged));
            }
        }
    }

    if let Err(error) = db::permanently_delete_document(&connection, &public_id) {
        if let Some((source, staged)) = tombstone {
            let _ = fs::rename(staged, source);
        }
        return Err(error);
    }
    if let Some((_, staged)) = tombstone {
        fs::remove_file(staged)?;
    }
    let _ = db::record_operation(
        &connection,
        "permanently_delete_document",
        "document",
        Some(&public_id),
        &format!("永久删除：{}", target.file_name),
        &serde_json::json!({ "sourceMode": target.source_mode }).to_string(),
    );
    Ok(())
}

fn document_path(state: &AppState, public_id: &str) -> Result<PathBuf, ApiError> {
    let path = {
        let connection = state
            .connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "本地数据库暂时不可用。"))?;
        db::path_for_public_id(&connection, public_id)?
    }
    .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))?;
    let path = PathBuf::from(path);
    if !path.exists() {
        return Err(ApiError::new(
            "file_missing",
            "本地文件不存在或已经被移动。",
        ));
    }
    Ok(path)
}

fn trash_directory(paths: &AppPaths) -> PathBuf {
    paths.library_root.join("Trash")
}

fn unique_trash_path(paths: &AppPaths, file_name: &str) -> Result<PathBuf, ApiError> {
    let directory = trash_directory(paths)
        .join(chrono::Local::now().format("%Y").to_string())
        .join(chrono::Local::now().format("%m").to_string());
    fs::create_dir_all(&directory)?;
    let safe_name = Path::new(file_name)
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .unwrap_or("document");
    Ok(directory.join(format!(
        "{}-{safe_name}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    )))
}

fn unique_restore_path(desired: &Path) -> PathBuf {
    if !desired.exists() {
        return desired.to_path_buf();
    }
    let parent = desired.parent().unwrap_or_else(|| Path::new("."));
    let stem = desired
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("document");
    let extension = desired.extension().and_then(|value| value.to_str());
    for index in 1..=10_000 {
        let name = match extension {
            Some(extension) => format!("{stem}-restored-{index}.{extension}"),
            None => format!("{stem}-restored-{index}"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}-restored-{}", uuid::Uuid::new_v4()))
}

fn ensure_path_inside(path: &Path, root: &Path, message: &str) -> Result<(), ApiError> {
    let canonical_path = path.canonicalize()?;
    let canonical_root = root.canonicalize()?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(ApiError::new("unsafe_path", message));
    }
    Ok(())
}

fn backups_directory(paths: &AppPaths) -> PathBuf {
    paths.library_root.join("Backups")
}

fn is_catalog_backup(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("catalog-"))
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("sqlite"))
        && fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.file_type().is_symlink())
}

fn create_database_backup(
    connection: &Connection,
    paths: &AppPaths,
    label: &str,
) -> Result<BackupInfo, ApiError> {
    let directory = backups_directory(paths);
    fs::create_dir_all(&directory)?;
    let file_name = format!(
        "catalog-{}-{}-{}.sqlite",
        label,
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        &uuid::Uuid::new_v4().simple().to_string()[..6]
    );
    let path = directory.join(&file_name);
    connection.backup(DatabaseName::Main, &path, None)?;
    backup_info_from_path(path)
}

fn create_retained_database_backup(
    connection: &Connection,
    paths: &AppPaths,
    label: &str,
    additionally_protected: &[PathBuf],
) -> Result<BackupInfo, ApiError> {
    let backup = create_database_backup(connection, paths, label)?;
    let mut protected = additionally_protected.to_vec();
    protected.push(PathBuf::from(&backup.path));
    prune_old_backups(paths, &protected)?;
    Ok(backup)
}

fn prune_old_backups(paths: &AppPaths, protected: &[PathBuf]) -> Result<usize, ApiError> {
    let directory = backups_directory(paths);
    if !directory.exists() {
        return Ok(0);
    }
    let mut files = fs::read_dir(&directory)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_catalog_backup(path) && path.parent() == Some(directory.as_path()))
        .collect::<Vec<_>>();
    if files.len() <= MAX_BACKUP_FILES {
        return Ok(0);
    }
    files.sort_by(|left, right| {
        let left_modified = fs::metadata(left)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let right_modified = fs::metadata(right)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        right_modified
            .cmp(&left_modified)
            .then_with(|| right.file_name().cmp(&left.file_name()))
    });

    let protected = protected.iter().collect::<std::collections::HashSet<_>>();
    let mut kept = files.iter().filter(|path| protected.contains(path)).count();
    let mut removed = 0;
    for path in files {
        if protected.contains(&path) {
            continue;
        }
        if kept < MAX_BACKUP_FILES {
            kept += 1;
            continue;
        }
        fs::remove_file(path)?;
        removed += 1;
    }
    Ok(removed)
}

fn backup_files(paths: &AppPaths) -> Result<Vec<BackupInfo>, ApiError> {
    let directory = backups_directory(paths);
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut backups = fs::read_dir(directory)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_catalog_backup(path))
        .filter_map(|path| backup_info_from_path(path).ok())
        .collect::<Vec<_>>();
    backups.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(backups)
}

fn validated_backup_path(paths: &AppPaths, file_name: &str) -> Result<PathBuf, ApiError> {
    let candidate = std::path::Path::new(file_name);
    if candidate.components().count() != 1 || candidate.file_name().is_none() {
        return Err(ApiError::new("invalid_backup", "备份文件名称无效。"));
    }
    let path = backups_directory(paths).join(candidate);
    if !path.is_file() {
        return Err(ApiError::new("backup_not_found", "没有找到这个本地备份。"));
    }
    if !is_catalog_backup(&path) {
        return Err(ApiError::new(
            "invalid_backup",
            "只能操作由 PKB 创建的普通数据库备份文件。",
        ));
    }
    ensure_path_inside(
        &path,
        &backups_directory(paths),
        "备份必须位于本地备份目录。",
    )?;
    Ok(path)
}

fn has_column(connection: &Connection, table: &str, column: &str) -> Result<bool, ApiError> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = statement.query_map([], |row| row.get::<_, String>(1))?;
    for name in columns {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn document_snapshot(connection: &Connection) -> Result<BTreeMap<String, String>, ApiError> {
    let has_deleted_at = has_column(connection, "documents", "deleted_at")?;
    let content_role = if has_column(connection, "documents", "content_role")? {
        "COALESCE(content_role, 'other')"
    } else {
        "'other'"
    };
    let query = format!(
        "SELECT public_id, title, file_name, checksum_sha256, status, summary, kind, {content_role} \
         FROM documents {} ORDER BY public_id",
        if has_deleted_at { "WHERE deleted_at IS NULL" } else { "" }
    );
    let mut statement = connection.prepare(&query)?;
    let rows = statement.query_map([], |row| {
        let public_id: String = row.get(0)?;
        let fields = (1..8)
            .map(|index| row.get::<_, String>(index))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((public_id, fields.join("\u{1f}")))
    })?;
    rows.collect::<Result<BTreeMap<_, _>, _>>()
        .map_err(Into::into)
}

fn category_snapshot(connection: &Connection) -> Result<BTreeMap<String, String>, ApiError> {
    let archived = if has_column(connection, "categories", "is_archived")? {
        "COALESCE(c.is_archived, 0)"
    } else {
        "0"
    };
    let query = format!(
        "SELECT c.public_id, c.name, COALESCE(parent.public_id, ''), {archived} \
         FROM categories c LEFT JOIN categories parent ON parent.id = c.parent_id ORDER BY c.public_id"
    );
    let mut statement = connection.prepare(&query)?;
    let rows = statement.query_map([], |row| {
        let public_id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let parent: String = row.get(2)?;
        let is_archived: i64 = row.get(3)?;
        Ok((
            public_id,
            format!("{name}\u{1f}{parent}\u{1f}{is_archived}"),
        ))
    })?;
    rows.collect::<Result<BTreeMap<_, _>, _>>()
        .map_err(Into::into)
}

fn count_missing_backup_files(connection: &Connection) -> Result<usize, ApiError> {
    let has_deleted_at = has_column(connection, "documents", "deleted_at")?;
    let query = format!(
        "SELECT source_mode, source_path, managed_path FROM documents {}",
        if has_deleted_at {
            "WHERE deleted_at IS NULL"
        } else {
            ""
        }
    );
    let mut statement = connection.prepare(&query)?;
    let rows = statement.query_map([], |row| {
        let mode: String = row.get(0)?;
        let source_path: String = row.get(1)?;
        let managed_path: Option<String> = row.get(2)?;
        Ok(if mode == "managed" {
            managed_path.unwrap_or(source_path)
        } else {
            source_path
        })
    })?;
    let mut missing = 0;
    for path in rows {
        if !Path::new(&path?).is_file() {
            missing += 1;
        }
    }
    Ok(missing)
}

fn changed_entries(left: &BTreeMap<String, String>, right: &BTreeMap<String, String>) -> usize {
    left.iter()
        .filter(|(key, value)| right.get(*key).is_some_and(|other| other != *value))
        .count()
}

fn build_restore_preview(
    current: &Connection,
    backup_path: &Path,
    file_name: &str,
) -> Result<RestorePreview, ApiError> {
    let backup = Connection::open_with_flags(backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = backup.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(ApiError::new(
            "backup_integrity_failed",
            format!("备份完整性检查失败：{integrity}"),
        ));
    }
    let schema_version: i64 = backup.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;
    if !(1..=6).contains(&schema_version) {
        return Err(ApiError::new(
            "unsupported_backup",
            "此备份来自不兼容的软件版本，未修改当前数据库。",
        ));
    }
    let current_documents = document_snapshot(current)?;
    let backup_documents = document_snapshot(&backup)?;
    let current_categories = category_snapshot(current)?;
    let backup_categories = category_snapshot(&backup)?;
    let documents_added = backup_documents
        .keys()
        .filter(|key| !current_documents.contains_key(*key))
        .count();
    let documents_removed = current_documents
        .keys()
        .filter(|key| !backup_documents.contains_key(*key))
        .count();
    let categories_changed = current_categories
        .keys()
        .filter(|key| !backup_categories.contains_key(*key))
        .count()
        + backup_categories
            .keys()
            .filter(|key| !current_categories.contains_key(*key))
            .count()
        + changed_entries(&current_categories, &backup_categories);
    Ok(RestorePreview {
        file_name: file_name.to_owned(),
        integrity_ok: true,
        current_documents: current_documents.len(),
        backup_documents: backup_documents.len(),
        documents_added,
        documents_removed,
        documents_changed: changed_entries(&current_documents, &backup_documents),
        current_categories: current_categories.len(),
        backup_categories: backup_categories.len(),
        categories_changed,
        missing_files: count_missing_backup_files(&backup)?,
    })
}

fn backup_info_from_path(path: PathBuf) -> Result<BackupInfo, ApiError> {
    let metadata = fs::metadata(&path)?;
    let created_at: chrono::DateTime<chrono::Utc> = metadata
        .modified()
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        .into();
    Ok(BackupInfo {
        file_name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: path.to_string_lossy().into_owned(),
        size_bytes: metadata.len(),
        created_at: created_at.to_rfc3339(),
    })
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use rusqlite::DatabaseName;

    use super::{
        backup_files, build_restore_preview, create_database_backup, create_markdown_note,
        create_retained_database_backup, db, ensure_path_inside, read_auto_backup_settings,
        safe_note_file_stem, unique_restore_path, unique_trash_path, update_markdown_note,
        validated_backup_path, write_auto_backup_settings, AppPaths, AutoBackupSettings,
        CreateNoteInput, MAX_BACKUP_FILES,
    };

    #[test]
    fn creates_and_restores_a_local_database_backup() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-backup-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let mut connection =
            db::initialize(&paths.database_path).expect("database should initialize");
        connection
            .execute(
                "INSERT INTO settings(key, value_json, updated_at) VALUES ('test', 'one', CURRENT_TIMESTAMP)",
                [],
            )
            .expect("fixture should insert");

        let backup =
            create_database_backup(&connection, &paths, "test").expect("backup should be created");
        connection
            .execute(
                "UPDATE settings SET value_json = 'two' WHERE key = 'test'",
                [],
            )
            .expect("fixture should change");
        connection
            .restore(
                DatabaseName::Main,
                &backup.path,
                None::<fn(rusqlite::backup::Progress)>,
            )
            .expect("backup should restore");
        let value: String = connection
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'test'",
                [],
                |row| row.get(0),
            )
            .expect("restored value should exist");
        assert_eq!(value, "one");
        assert_eq!(backup_files(&paths).expect("backups should list").len(), 1);

        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary backup workspace should be removable");
    }

    #[test]
    fn rejects_invalid_or_missing_backup_names() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-backup-path-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        fs::create_dir_all(paths.library_root.join("Backups"))
            .expect("backup directory should exist");

        for invalid_name in ["../catalog.sqlite", "nested/catalog.sqlite", ""] {
            let error = validated_backup_path(&paths, invalid_name)
                .expect_err("path traversal and empty names must be rejected");
            assert_eq!(error.code, "invalid_backup");
        }
        let missing = validated_backup_path(&paths, "missing.sqlite")
            .expect_err("missing backup must be rejected");
        assert_eq!(missing.code, "backup_not_found");

        fs::remove_dir_all(workspace).expect("temporary path workspace should be removable");
    }

    #[test]
    fn rejects_a_corrupted_backup_without_changing_the_current_database() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-corrupt-backup-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let connection = db::initialize(&paths.database_path).expect("database should initialize");
        connection
            .execute(
                "INSERT INTO settings(key, value_json, updated_at) VALUES ('sentinel', 'safe', CURRENT_TIMESTAMP)",
                [],
            )
            .expect("sentinel should insert");
        let backup_directory = paths.library_root.join("Backups");
        fs::create_dir_all(&backup_directory).expect("backup directory should exist");
        let corrupted = backup_directory.join("corrupted.sqlite");
        fs::write(&corrupted, b"this is not a sqlite database")
            .expect("corrupted fixture should write");

        build_restore_preview(&connection, &corrupted, "corrupted.sqlite")
            .expect_err("corrupted backup must be rejected");
        let sentinel: String = connection
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'sentinel'",
                [],
                |row| row.get(0),
            )
            .expect("current database should remain readable");
        assert_eq!(sentinel, "safe");

        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary corrupt workspace should be removable");
    }

    #[test]
    fn retains_fifteen_backups_and_protects_the_restore_target() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-retention-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let connection = db::initialize(&paths.database_path).expect("database should initialize");
        let backup_directory = paths.library_root.join("Backups");
        fs::create_dir_all(&backup_directory).expect("backup directory should exist");
        let unrelated = backup_directory.join("readme.txt");
        fs::write(&unrelated, b"do not delete").expect("unrelated fixture should write");
        let unrelated_database = backup_directory.join("personal.sqlite");
        fs::write(&unrelated_database, b"not a PKB backup").unwrap();

        for index in 0..(MAX_BACKUP_FILES + 3) {
            connection
                .execute(
                    "INSERT OR REPLACE INTO settings(key, value_json, updated_at) VALUES ('retention', ?, CURRENT_TIMESTAMP)",
                    [index.to_string()],
                )
                .expect("fixture should update");
            create_retained_database_backup(&connection, &paths, "retention", &[])
                .expect("retained backup should be created");
        }
        let backups = backup_files(&paths).expect("backups should list");
        assert_eq!(backups.len(), MAX_BACKUP_FILES);

        let restore_target = PathBuf::from(
            &backups
                .last()
                .expect("an oldest retained backup should exist")
                .path,
        );
        let newest = create_retained_database_backup(
            &connection,
            &paths,
            "before-restore-test",
            std::slice::from_ref(&restore_target),
        )
        .expect("protected backup should be created");
        assert_eq!(
            backup_files(&paths)
                .expect("retained backups should list")
                .len(),
            MAX_BACKUP_FILES
        );
        assert!(restore_target.exists());
        assert!(PathBuf::from(newest.path).exists());
        assert!(unrelated.exists());
        assert!(unrelated_database.exists());

        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary retention workspace should be removable");
    }

    #[test]
    fn moves_a_managed_document_to_trash_and_restores_it() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-trash-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let inbox = paths.library_root.join("Inbox");
        fs::create_dir_all(&inbox).expect("inbox should exist");
        fs::create_dir_all(paths.library_root.join("Trash")).expect("trash should exist");
        let managed_path = inbox.join("recoverable.md");
        fs::write(&managed_path, b"recoverable knowledge").expect("fixture should write");
        let connection = db::initialize(&paths.database_path).expect("database should initialize");
        let managed_path_string = managed_path.to_string_lossy().into_owned();
        db::insert_document(
            &connection,
            &db::NewDocument {
                public_id: "trash-document",
                title: "Recoverable",
                file_name: "recoverable.md",
                extension: "md",
                mime_type: "text/markdown",
                kind: "markdown",
                content_role: "note",
                source_path: "C:\\source\\recoverable.md",
                managed_path: Some(&managed_path_string),
                source_mode: "managed",
                checksum_sha256: "trash-checksum",
                size_bytes: 21,
                modified_at: "2026-12-16T00:00:00Z",
                imported_at: "2026-12-16T00:00:00Z",
                status: "ready",
                summary: "",
                extracted_text: "recoverable knowledge",
                extraction_status: "ready",
            },
        )
        .expect("document should insert");

        ensure_path_inside(&managed_path, &paths.library_root, "unsafe")
            .expect("managed path should be safe");
        let trash_path = unique_trash_path(&paths, "recoverable.md")
            .expect("trash destination should be created");
        fs::rename(&managed_path, &trash_path).expect("file should move to trash");
        let trash_path_string = trash_path.to_string_lossy().into_owned();
        let trashed =
            db::mark_document_trashed(&connection, "trash-document", Some(&trash_path_string))
                .expect("metadata should enter trash");
        assert!(trashed.deleted_at.is_some());
        assert!(!managed_path.exists());
        assert!(trash_path.exists());

        let restore_path = unique_restore_path(&managed_path);
        fs::rename(&trash_path, &restore_path).expect("file should restore");
        let restore_path_string = restore_path.to_string_lossy().into_owned();
        let restored = db::restore_document_metadata(
            &connection,
            "trash-document",
            Some(&restore_path_string),
        )
        .expect("metadata should restore");
        assert!(restored.deleted_at.is_none());
        assert_eq!(
            fs::read(&restore_path).expect("restored file should read"),
            b"recoverable knowledge"
        );

        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary trash workspace should be removable");
    }

    #[test]
    fn previews_restore_differences_without_changing_the_database() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-preview-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let inbox = paths.library_root.join("Inbox");
        fs::create_dir_all(&inbox).expect("inbox should exist");
        let first_path = inbox.join("first.md");
        fs::write(&first_path, b"first").expect("first fixture should write");
        let first_path_string = first_path.to_string_lossy().into_owned();
        let connection = db::initialize(&paths.database_path).expect("database should initialize");
        db::insert_document(
            &connection,
            &db::NewDocument {
                public_id: "preview-first",
                title: "First",
                file_name: "first.md",
                extension: "md",
                mime_type: "text/markdown",
                kind: "markdown",
                content_role: "note",
                source_path: &first_path_string,
                managed_path: Some(&first_path_string),
                source_mode: "managed",
                checksum_sha256: "preview-first-checksum",
                size_bytes: 5,
                modified_at: "2026-12-17T00:00:00Z",
                imported_at: "2026-12-17T00:00:00Z",
                status: "ready",
                summary: "",
                extracted_text: "first",
                extraction_status: "ready",
            },
        )
        .expect("first document should insert");
        let backup =
            create_database_backup(&connection, &paths, "preview").expect("backup should exist");
        connection
            .execute(
                "UPDATE documents SET title = 'First changed' WHERE public_id = 'preview-first'",
                [],
            )
            .expect("first document should change");
        let second_path = inbox.join("second.md");
        fs::write(&second_path, b"second").expect("second fixture should write");
        let second_path_string = second_path.to_string_lossy().into_owned();
        db::insert_document(
            &connection,
            &db::NewDocument {
                public_id: "preview-second",
                title: "Second",
                file_name: "second.md",
                extension: "md",
                mime_type: "text/markdown",
                kind: "markdown",
                content_role: "note",
                source_path: &second_path_string,
                managed_path: Some(&second_path_string),
                source_mode: "managed",
                checksum_sha256: "preview-second-checksum",
                size_bytes: 6,
                modified_at: "2026-12-17T00:00:00Z",
                imported_at: "2026-12-17T00:00:00Z",
                status: "ready",
                summary: "",
                extracted_text: "second",
                extraction_status: "ready",
            },
        )
        .expect("second document should insert");

        let preview = build_restore_preview(
            &connection,
            PathBuf::from(&backup.path).as_path(),
            &backup.file_name,
        )
        .expect("preview should succeed");
        assert!(preview.integrity_ok);
        assert_eq!(preview.current_documents, 2);
        assert_eq!(preview.backup_documents, 1);
        assert_eq!(preview.documents_removed, 1);
        assert_eq!(preview.documents_added, 0);
        assert_eq!(preview.documents_changed, 1);
        assert_eq!(preview.missing_files, 0);
        let unchanged_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))
            .expect("current database should remain readable");
        assert_eq!(unchanged_count, 2);

        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary preview workspace should be removable");
    }

    #[test]
    fn stores_auto_backup_preferences_and_operation_logs() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-settings-test-{}", uuid::Uuid::new_v4()));
        let database_path = workspace.join("catalog.sqlite");
        let connection = db::initialize(&database_path).expect("database should initialize");
        let defaults = read_auto_backup_settings(&connection).expect("defaults should read");
        assert_eq!(defaults.frequency, "off");
        let settings = AutoBackupSettings {
            frequency: "daily".to_owned(),
            last_backup_at: Some("2026-12-17T00:00:00Z".to_owned()),
        };
        write_auto_backup_settings(&connection, &settings).expect("settings should write");
        assert_eq!(
            read_auto_backup_settings(&connection)
                .expect("saved settings should read")
                .frequency,
            "daily"
        );
        db::record_operation(
            &connection,
            "test_action",
            "database",
            None,
            "测试操作",
            "{}",
        )
        .expect("operation should record");
        let logs = db::list_operation_logs(&connection, 10).expect("logs should list");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].summary, "测试操作");

        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary settings workspace should be removable");
    }

    #[test]
    fn creates_a_portable_markdown_note_and_indexes_it() {
        assert_eq!(safe_note_file_stem("CON"), "_CON");
        let workspace =
            std::env::temp_dir().join(format!("pkb-note-test-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let mut connection =
            db::initialize(&paths.database_path).expect("database should initialize");
        let input = CreateNoteInput {
            title: "Rust: 所有权/借用?".to_owned(),
            content: "记录 ownership 与 borrowing 的关键区别。".to_owned(),
            asset_type: None,
        };
        let note =
            create_markdown_note(&connection, &paths, &input).expect("markdown note should create");
        assert_eq!(note.kind, "markdown");
        assert_eq!(note.content_role, "note");
        assert_eq!(note.status, "inbox");
        assert!(note.file_name.ends_with(".md"));
        assert!(!note.file_name.contains(':'));
        assert!(Path::new(
            note.managed_path
                .as_deref()
                .expect("managed path should exist")
        )
        .is_file());
        let saved = fs::read_to_string(note.managed_path.as_deref().unwrap())
            .expect("markdown file should read");
        assert!(saved.starts_with("# Rust: 所有权/借用?"));
        assert!(saved.contains("ownership"));
        let duplicate = create_markdown_note(&connection, &paths, &input)
            .expect_err("same note content should deduplicate");
        assert_eq!(duplicate.code, "duplicate_content");
        let updated_content = "# Rust 所有权\n\n更新后的 borrow checker 检索词。";
        let updated =
            update_markdown_note(&mut connection, &paths, &note.public_id, updated_content)
                .expect("note should update atomically");
        assert_eq!(
            fs::read_to_string(updated.managed_path.as_deref().unwrap())
                .expect("updated note should read"),
            updated_content
        );
        let search = db::list_documents(
            &connection,
            &crate::models::ListDocumentsInput {
                query: Some("borrow checker".to_owned()),
                kind: None,
                status: None,
                category_public_id: None,
                content_role: None,
                source_mode: None,
                sort_by: None,
                sort_direction: None,
                unclassified: None,
                trashed: None,
                limit: Some(10),
                offset: None,
            },
        )
        .expect("updated note should be searchable");
        assert_eq!(search.len(), 1);
        let prompt = create_markdown_note(
            &connection,
            &paths,
            &CreateNoteInput {
                title: "代码审查".to_owned(),
                content: "请检查阻断性问题并引用代码行。".to_owned(),
                asset_type: Some("prompt".to_owned()),
            },
        )
        .expect("prompt should create");
        assert_eq!(prompt.kind, "prompt");
        assert_eq!(prompt.content_role, "prompt");
        assert!(prompt.file_name.ends_with(".prompt.md"));
        assert!(prompt
            .managed_path
            .as_deref()
            .is_some_and(|path| path.contains("Prompts")));
        update_markdown_note(
            &mut connection,
            &paths,
            &prompt.public_id,
            "# 代码审查\n\n更新 Prompt 正文。",
        )
        .expect("prompt should update");
        drop(connection);
        fs::remove_dir_all(workspace).expect("temporary note workspace should be removable");
    }
}

#[cfg(target_os = "windows")]
fn open_with_default_application(path: PathBuf) -> Result<(), ApiError> {
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(Into::into)
}

#[cfg(target_os = "macos")]
fn open_with_default_application(path: PathBuf) -> Result<(), ApiError> {
    Command::new("open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(Into::into)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_with_default_application(path: PathBuf) -> Result<(), ApiError> {
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(Into::into)
}

#[cfg(target_os = "windows")]
fn reveal_in_file_manager(path: PathBuf) -> Result<(), ApiError> {
    Command::new("explorer.exe")
        .arg(format!("/select,{}", path.to_string_lossy()))
        .spawn()
        .map(|_| ())
        .map_err(Into::into)
}

#[cfg(target_os = "macos")]
fn reveal_in_file_manager(path: PathBuf) -> Result<(), ApiError> {
    Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(Into::into)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn reveal_in_file_manager(path: PathBuf) -> Result<(), ApiError> {
    let parent = path.parent().unwrap_or(&path);
    Command::new("xdg-open")
        .arg(parent)
        .spawn()
        .map(|_| ())
        .map_err(Into::into)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let app_data = app.path().app_local_data_dir()?;
            let app_config = app.path().app_config_dir()?;
            let documents = app.path().document_dir()?;
            let config_path = app_config.join("storage-location.json");
            let configured = if config_path.is_file() {
                let bytes = fs::read(&config_path)?;
                Some(
                    serde_json::from_slice::<StorageConfig>(&bytes)
                        .map_err(|error| format!("存储位置配置损坏：{error}"))?,
                )
            } else {
                None
            };
            if let Some(config) = &configured {
                if !Path::new(&config.database_path).is_file() || !Path::new(&config.library_root).is_dir() {
                    return Err(format!(
                        "已配置的资料目录或数据库暂不可用。请连接原磁盘，或将恢复副本按恢复说明放回原位置。为避免误建空知识库，启动已停止。资料目录：{}；数据库：{}",
                        config.library_root, config.database_path,
                    ).into());
                }
            }
            let library_root = configured
                .as_ref()
                .map(|config| PathBuf::from(&config.library_root))
                .unwrap_or_else(|| documents.join("PersonalKnowledgeBase"));
            fs::create_dir_all(library_root.join("Inbox"))?;
            fs::create_dir_all(library_root.join("Notes"))?;
            fs::create_dir_all(library_root.join("Prompts"))?;
            fs::create_dir_all(library_root.join("Exports"))?;
            fs::create_dir_all(library_root.join("Backups"))?;
            fs::create_dir_all(library_root.join("Trash"))?;

            let database_path = configured
                .as_ref()
                .map(|config| PathBuf::from(&config.database_path))
                .unwrap_or_else(|| app_data.join("catalog.sqlite"));
            if let Some(parent) = database_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let connection = db::initialize(&database_path)
                .map_err(|error| format!("{}: {}", error.code, error.message))?;
            app.manage(AppState {
                connection: Arc::new(Mutex::new(connection)),
                paths: AppPaths {
                    library_root,
                    database_path,
                },
                config_path,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            updates::check_for_updates,
            updates::open_update_download,
            recovery::create_recovery_snapshot,
            recovery::open_recovery_folder,
            get_library_info,
            list_documents,
            list_related_documents,
            list_categories,
            list_operation_logs,
            create_category,
            update_category,
            delete_category,
            batch_classify,
            suggest_classification,
            import_paths,
            create_note,
            get_note_content,
            update_note_content,
            relocate_storage,
            check_document_availability,
            refresh_document,
            refresh_all_documents,
            relink_reference_document,
            create_backup,
            list_backups,
            get_auto_backup_settings,
            update_auto_backup_settings,
            check_auto_backup,
            preview_backup_restore,
            delete_backup,
            restore_backup,
            reveal_document,
            open_document,
            update_document,
            trash_document,
            restore_document,
            permanently_delete_document
        ])
        .run(tauri::generate_context!())
        .expect("failed to run PKB desktop application");
}
