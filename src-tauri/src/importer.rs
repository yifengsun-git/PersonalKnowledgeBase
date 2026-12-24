use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

use chrono::{DateTime, Datelike, Utc};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use walkdir::WalkDir;

use crate::{
    db::{self, NewDocument, RefreshedDocument, RelinkedReference},
    models::{
        ApiError, DocumentItem, ImportBatchResult, ImportItemResult, ImportPathsInput,
        RefreshAllResult,
    },
    AppPaths,
};

const MAX_IMPORT_FILES: usize = 5_000;
const MAX_EXTRACTED_BYTES: u64 = 4 * 1024 * 1024;

pub fn import_paths(
    connection: &Connection,
    app_paths: &AppPaths,
    input: ImportPathsInput,
) -> Result<ImportBatchResult, ApiError> {
    if input.mode != "managed" && input.mode != "reference" {
        return Err(ApiError::new(
            "invalid_import_mode",
            "导入模式必须是 managed 或 reference。",
        ));
    }

    let expanded = expand_paths(&input.paths);
    let mut items = Vec::with_capacity(expanded.len());

    for path in expanded {
        let input_path = path.to_string_lossy().into_owned();
        let result = match import_one(connection, app_paths, &path, &input.mode) {
            Ok(ImportOutcome::Imported(document)) => ImportItemResult {
                input_path,
                state: "imported".into(),
                document: Some(document),
                message: None,
            },
            Ok(ImportOutcome::Duplicate(document)) => ImportItemResult {
                input_path,
                state: "duplicate".into(),
                message: Some(if document.deleted_at.is_some() {
                    "相同内容位于回收站，可先恢复原资料。".into()
                } else {
                    "相同内容已存在于资料库中。".into()
                }),
                document: Some(document),
            },
            Err(error) => ImportItemResult {
                input_path,
                state: "failed".into(),
                document: None,
                message: Some(error.message),
            },
        };
        items.push(result);
    }

    Ok(ImportBatchResult {
        imported: items.iter().filter(|item| item.state == "imported").count(),
        duplicates: items
            .iter()
            .filter(|item| item.state == "duplicate")
            .count(),
        failed: items.iter().filter(|item| item.state == "failed").count(),
        items,
    })
}

pub fn refresh_document(
    connection: &mut Connection,
    public_id: &str,
) -> Result<DocumentItem, ApiError> {
    let document = db::find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))?;
    let path = PathBuf::from(
        document
            .managed_path
            .as_deref()
            .unwrap_or(&document.source_path),
    );
    if !path.is_file() {
        let targets = db::availability_targets(connection, Some(&[public_id.to_owned()]))?;
        let results = targets
            .into_iter()
            .map(|target| (target, false))
            .collect::<Vec<_>>();
        db::apply_availability_results(connection, &results)?;
        return Err(ApiError::new(
            "file_missing",
            "本地文件不存在或已经被移动。",
        ));
    }

    let metadata = fs::metadata(&path)?;
    let checksum = hash_file(&path)?;
    let (extracted_text, extraction_status) = extract_text(&path, &document.extension)?;
    let modified_at: DateTime<Utc> = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH).into();
    db::update_extracted_content(
        connection,
        public_id,
        &RefreshedDocument {
            checksum_sha256: &checksum,
            size_bytes: metadata.len() as i64,
            modified_at: &modified_at.to_rfc3339(),
            extracted_text: &extracted_text,
            extraction_status,
        },
    )
}

pub fn refresh_all_documents(connection: &mut Connection) -> Result<RefreshAllResult, ApiError> {
    let targets = db::availability_targets(connection, None)?;
    let total = targets.len();
    let mut refreshed = 0;
    let mut missing = 0;
    let mut failed = 0;
    for target in targets {
        match refresh_document(connection, &target.public_id) {
            Ok(_) => refreshed += 1,
            Err(error) if error.code == "file_missing" => missing += 1,
            Err(_) => failed += 1,
        }
    }
    Ok(RefreshAllResult {
        total,
        refreshed,
        missing,
        failed,
    })
}

pub fn relink_reference_document(
    connection: &mut Connection,
    public_id: &str,
    new_path: &Path,
) -> Result<DocumentItem, ApiError> {
    if !new_path.is_file() {
        return Err(ApiError::new("not_a_file", "请选择一个存在的普通文件。"));
    }
    let document = db::find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))?;
    if document.source_mode != "reference" || document.deleted_at.is_some() {
        return Err(ApiError::new(
            "reference_not_relinkable",
            "只有未删除的引用资料可以重新定位。",
        ));
    }
    let metadata = fs::metadata(new_path)?;
    let file_name = new_path
        .file_name()
        .ok_or_else(|| ApiError::new("invalid_file_name", "文件没有有效名称。"))?
        .to_string_lossy()
        .into_owned();
    let extension = new_path
        .extension()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mime_type = mime_guess::from_path(new_path)
        .first_or_octet_stream()
        .essence_str()
        .to_owned();
    let kind = kind_for_path(new_path, &extension);
    let checksum = hash_file(new_path)?;
    let (extracted_text, extraction_status) = extract_text(new_path, &extension)?;
    let modified_at: DateTime<Utc> = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH).into();
    let source_path = new_path.to_string_lossy().into_owned();
    db::relink_reference_file(
        connection,
        public_id,
        &RelinkedReference {
            source_path: &source_path,
            file_name: &file_name,
            extension: &extension,
            mime_type: &mime_type,
            kind,
            checksum_sha256: &checksum,
            size_bytes: metadata.len() as i64,
            modified_at: &modified_at.to_rfc3339(),
            extracted_text: &extracted_text,
            extraction_status,
        },
    )
}

enum ImportOutcome {
    Imported(crate::models::DocumentItem),
    Duplicate(crate::models::DocumentItem),
}

fn import_one(
    connection: &Connection,
    app_paths: &AppPaths,
    source: &Path,
    mode: &str,
) -> Result<ImportOutcome, ApiError> {
    let metadata = fs::metadata(source)?;
    if !metadata.is_file() {
        return Err(ApiError::new("not_a_file", "只能导入普通文件。"));
    }

    let checksum = hash_file(source)?;
    if let Some(existing) = db::find_by_checksum(connection, &checksum)? {
        return Ok(ImportOutcome::Duplicate(existing));
    }

    let file_name = source
        .file_name()
        .ok_or_else(|| ApiError::new("invalid_file_name", "文件没有有效名称。"))?
        .to_string_lossy()
        .into_owned();
    let extension = source
        .extension()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let title = source
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.clone());
    let mime_type = mime_guess::from_path(source)
        .first_or_octet_stream()
        .essence_str()
        .to_owned();
    let kind = kind_for_path(source, &extension);
    let imported_at = Utc::now();
    let modified_at: DateTime<Utc> = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH).into();
    let (extracted_text, extraction_status) = extract_text(source, &extension)?;

    let managed_path = if mode == "managed" {
        Some(copy_to_library(
            source,
            &app_paths.library_root,
            imported_at,
        )?)
    } else {
        None
    };
    let managed_path_string = managed_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let source_path = source.to_string_lossy().into_owned();
    let summary = default_summary(kind, extraction_status);
    let public_id = Uuid::new_v4().to_string();

    let new_document = NewDocument {
        public_id: &public_id,
        title: &title,
        file_name: &file_name,
        extension: &extension,
        mime_type: &mime_type,
        kind,
        content_role: content_role_for_kind(kind),
        source_path: &source_path,
        managed_path: managed_path_string.as_deref(),
        source_mode: mode,
        checksum_sha256: &checksum,
        size_bytes: metadata.len() as i64,
        modified_at: &modified_at.to_rfc3339(),
        imported_at: &imported_at.to_rfc3339(),
        status: "inbox",
        summary,
        extracted_text: &extracted_text,
        extraction_status,
    };

    match db::insert_document(connection, &new_document) {
        Ok(document) => Ok(ImportOutcome::Imported(document)),
        Err(error) => {
            if let Some(path) = managed_path {
                let _ = fs::remove_file(path);
            }
            Err(error)
        }
    }
}

fn content_role_for_kind(kind: &str) -> &'static str {
    match kind {
        "code" => "code",
        "prompt" => "prompt",
        "markdown" => "note",
        "pdf" | "document" => "reference",
        _ => "other",
    }
}

fn expand_paths(paths: &[String]) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for raw_path in paths {
        if result.len() >= MAX_IMPORT_FILES {
            break;
        }
        let path = PathBuf::from(raw_path);
        if path.is_file() {
            result.push(path);
        } else if path.is_dir() {
            for entry in WalkDir::new(path)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| entry.file_name() != ".git")
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_file())
            {
                result.push(entry.into_path());
                if result.len() >= MAX_IMPORT_FILES {
                    break;
                }
            }
        } else {
            result.push(path);
        }
    }
    result
}

pub(crate) fn hash_file(path: &Path) -> Result<String, ApiError> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn copy_to_library(
    source: &Path,
    library_root: &Path,
    now: DateTime<Utc>,
) -> Result<PathBuf, ApiError> {
    let destination_dir = library_root
        .join("Inbox")
        .join(now.year().to_string())
        .join(format!("{:02}", now.month()));
    fs::create_dir_all(&destination_dir)?;

    let file_name = source
        .file_name()
        .ok_or_else(|| ApiError::new("invalid_file_name", "文件没有有效名称。"))?;
    let mut destination = destination_dir.join(file_name);
    if destination.exists() {
        let stem = source
            .file_stem()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        let suffix = &Uuid::new_v4().simple().to_string()[..8];
        let renamed = match source.extension() {
            Some(extension) => format!("{stem}-{suffix}.{}", extension.to_string_lossy()),
            None => format!("{stem}-{suffix}"),
        };
        destination = destination_dir.join(renamed);
    }

    let temporary = destination.with_extension(format!(
        "{}.pkb-import",
        destination
            .extension()
            .map(|value| value.to_string_lossy())
            .unwrap_or_default()
    ));
    fs::copy(source, &temporary)?;
    fs::rename(&temporary, &destination)?;
    Ok(destination)
}

pub(crate) fn extract_text(
    path: &Path,
    extension: &str,
) -> Result<(String, &'static str), ApiError> {
    if !is_text_extension(extension) {
        return Ok((String::new(), "unsupported"));
    }
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_EXTRACTED_BYTES).read_to_end(&mut bytes)?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), "ready"))
}

fn is_text_extension(extension: &str) -> bool {
    matches!(
        extension,
        "txt"
            | "md"
            | "markdown"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "py"
            | "java"
            | "kt"
            | "go"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cs"
            | "html"
            | "css"
            | "scss"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "sql"
            | "sh"
            | "ps1"
            | "log"
    )
}

fn kind_for_extension(extension: &str) -> &'static str {
    match extension {
        "pdf" => "pdf",
        "md" | "markdown" => "markdown",
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "java" | "kt" | "go" | "c" | "h" | "cpp"
        | "hpp" | "cs" | "sql" | "sh" | "ps1" => "code",
        "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "odt" | "rtf" | "txt" => "document",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" => "image",
        _ => "other",
    }
}

pub(crate) fn kind_for_path(path: &Path, extension: &str) -> &'static str {
    let file_name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if extension == "prompt"
        || file_name.ends_with(".prompt.md")
        || file_name.ends_with(".prompt.txt")
    {
        "prompt"
    } else {
        kind_for_extension(extension)
    }
}

fn default_summary(kind: &str, extraction_status: &str) -> &'static str {
    if extraction_status == "ready" {
        "已提取文本并加入本地全文索引。"
    } else if kind == "pdf" {
        "PDF 已保存；正文提取和页码定位将在下一阶段加入。"
    } else if kind == "image" {
        "图片已保存；OCR 文本识别将在下一阶段加入。"
    } else {
        "已保存文件元数据，当前格式暂不支持正文提取。"
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{import_paths, kind_for_path, refresh_all_documents, relink_reference_document};
    use crate::{db, models::ImportPathsInput, AppPaths};

    #[test]
    fn recognizes_prompt_file_conventions() {
        assert_eq!(
            kind_for_path(std::path::Path::new("review.prompt.md"), "md"),
            "prompt"
        );
        assert_eq!(
            kind_for_path(std::path::Path::new("review.prompt"), "prompt"),
            "prompt"
        );
        assert_eq!(
            kind_for_path(std::path::Path::new("notes.md"), "md"),
            "markdown"
        );
    }

    #[test]
    fn imports_one_thousand_files_reopens_and_refreshes_without_losing_records() {
        let workspace = std::env::temp_dir().join(format!("pkb-scale-{}", uuid::Uuid::new_v4()));
        let source = workspace.join("中文资料");
        fs::create_dir_all(&source).unwrap();
        for index in 0..1000 {
            fs::write(
                source.join(format!("笔记-{index}.md")),
                format!("# 稳定性资料 {index}\nsearchable unique knowledge {index}"),
            )
            .unwrap();
        }
        let paths = AppPaths {
            library_root: workspace.join("library"),
            database_path: workspace.join("catalog.sqlite"),
        };
        let connection = db::initialize(&paths.database_path).unwrap();
        let input = ImportPathsInput {
            paths: vec![source.to_string_lossy().into_owned()],
            mode: "managed".into(),
        };
        let imported = import_paths(&connection, &paths, input.clone()).unwrap();
        assert_eq!((imported.imported, imported.failed), (1000, 0));
        drop(connection);
        let mut connection = db::initialize(&paths.database_path).unwrap();
        let repeated = import_paths(&connection, &paths, input).unwrap();
        assert_eq!(
            (repeated.imported, repeated.duplicates, repeated.failed),
            (0, 1000, 0)
        );
        let refreshed = refresh_all_documents(&mut connection).unwrap();
        assert_eq!(
            (
                refreshed.total,
                refreshed.refreshed,
                refreshed.failed,
                refreshed.missing
            ),
            (1000, 1000, 0, 0)
        );
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM documents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1000);
        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        drop(connection);
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn imports_a_directory_as_managed_files_and_deduplicates_it() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-import-test-{}", uuid::Uuid::new_v4()));
        let source = workspace.join("source");
        let library_root = workspace.join("library");
        let database_path = workspace.join("catalog.sqlite");
        fs::create_dir_all(source.join("nested")).expect("source directory should exist");
        fs::write(source.join("alpha.md"), "unique alpha knowledge")
            .expect("first fixture should be written");
        fs::write(
            source.join("nested").join("review.prompt.md"),
            "prompt body beta",
        )
        .expect("second fixture should be written");

        let connection = db::initialize(&database_path).expect("database should initialize");
        let app_paths = AppPaths {
            library_root: library_root.clone(),
            database_path,
        };
        let input = ImportPathsInput {
            paths: vec![source.to_string_lossy().into_owned()],
            mode: "managed".into(),
        };

        let first = import_paths(&connection, &app_paths, input.clone())
            .expect("directory import should succeed");
        assert_eq!(first.imported, 2);
        assert_eq!(first.duplicates, 0);
        assert_eq!(first.failed, 0);
        assert!(first.items.iter().all(|item| {
            item.document
                .as_ref()
                .and_then(|document| document.managed_path.as_ref())
                .is_some_and(|path| std::path::Path::new(path).exists())
        }));
        assert!(first.items.iter().any(|item| {
            item.document
                .as_ref()
                .is_some_and(|document| document.kind == "prompt")
        }));

        let second = import_paths(&connection, &app_paths, input)
            .expect("repeat directory import should succeed");
        assert_eq!(second.imported, 0);
        assert_eq!(second.duplicates, 2);
        assert_eq!(second.failed, 0);

        drop(connection);
        fs::remove_dir_all(&workspace).expect("temporary import workspace should be removable");
    }

    #[test]
    fn relinks_a_moved_reference_and_refreshes_its_index() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-relink-test-{}", uuid::Uuid::new_v4()));
        let source = workspace.join("source.md");
        let moved = workspace.join("moved.prompt.md");
        fs::create_dir_all(&workspace).expect("workspace should exist");
        fs::write(&source, "original searchable text").expect("source fixture should write");
        let database_path = workspace.join("catalog.sqlite");
        let mut connection = db::initialize(&database_path).expect("database should initialize");
        let app_paths = AppPaths {
            library_root: workspace.join("library"),
            database_path,
        };
        let imported = import_paths(
            &connection,
            &app_paths,
            ImportPathsInput {
                paths: vec![source.to_string_lossy().into_owned()],
                mode: "reference".into(),
            },
        )
        .expect("reference import should succeed");
        let public_id = imported.items[0]
            .document
            .as_ref()
            .expect("imported document should exist")
            .public_id
            .clone();
        fs::rename(&source, &moved).expect("source should move");
        fs::write(&moved, "updated searchable prompt text").expect("moved fixture should update");

        let relinked = relink_reference_document(&mut connection, &public_id, &moved)
            .expect("reference should relink");
        assert_eq!(relinked.source_path, moved.to_string_lossy());
        assert_eq!(relinked.file_name, "moved.prompt.md");
        assert_eq!(relinked.kind, "prompt");
        assert_ne!(relinked.checksum_sha256, "");
        let results = db::list_documents(
            &connection,
            &crate::models::ListDocumentsInput {
                query: Some("updated searchable prompt".into()),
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
        .expect("relinked text should search");
        assert_eq!(results.len(), 1);

        drop(connection);
        fs::remove_dir_all(&workspace).expect("temporary relink workspace should be removable");
    }

    #[test]
    fn refreshes_all_active_documents_and_reports_missing_files() {
        let workspace =
            std::env::temp_dir().join(format!("pkb-refresh-all-test-{}", uuid::Uuid::new_v4()));
        let available = workspace.join("available.md");
        let missing = workspace.join("missing.md");
        fs::create_dir_all(&workspace).expect("workspace should exist");
        fs::write(&available, "available original text").expect("available fixture should write");
        fs::write(&missing, "missing original text").expect("missing fixture should write");
        let database_path = workspace.join("catalog.sqlite");
        let mut connection = db::initialize(&database_path).expect("database should initialize");
        let app_paths = AppPaths {
            library_root: workspace.join("library"),
            database_path,
        };
        let imported = import_paths(
            &connection,
            &app_paths,
            ImportPathsInput {
                paths: vec![
                    available.to_string_lossy().into_owned(),
                    missing.to_string_lossy().into_owned(),
                ],
                mode: "reference".into(),
            },
        )
        .expect("reference import should succeed");
        assert_eq!(imported.imported, 2);
        fs::write(&available, "available refreshed searchable text")
            .expect("available fixture should update");
        fs::remove_file(&missing).expect("missing fixture should be removed");

        let result = refresh_all_documents(&mut connection)
            .expect("all active documents should be processed");
        assert_eq!(result.total, 2);
        assert_eq!(result.refreshed, 1);
        assert_eq!(result.missing, 1);
        assert_eq!(result.failed, 0);
        let search = db::list_documents(
            &connection,
            &crate::models::ListDocumentsInput {
                query: Some("refreshed searchable".into()),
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
        .expect("refreshed text should search");
        assert_eq!(search.len(), 1);

        drop(connection);
        fs::remove_dir_all(&workspace).expect("temporary refresh workspace should be removable");
    }
}
