use crate::{models::ApiError, AppPaths, AppState};
use rusqlite::{Connection, DatabaseName};
use serde::Serialize;
use std::{fs, path::PathBuf, sync::Arc};
use tauri::State;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverySnapshot {
    path: String,
    files: usize,
}

fn snapshot(connection: &Connection, paths: &AppPaths) -> Result<RecoverySnapshot, ApiError> {
    let mut managed = connection.prepare("SELECT CASE WHEN deleted_at IS NOT NULL THEN COALESCE(trash_path, managed_path) ELSE managed_path END FROM documents WHERE source_mode = 'managed'")?;
    for path in managed.query_map([], |row| row.get::<_, Option<String>>(0))? {
        let path = path?.ok_or_else(|| {
            ApiError::new(
                "snapshot_missing_file",
                "有托管资料缺少路径，请先修复后再备份。",
            )
        })?;
        if !std::path::Path::new(&path).is_file() {
            return Err(ApiError::new(
                "snapshot_missing_file",
                format!("托管文件缺失，请先找回再创建恢复副本：{path}"),
            ));
        }
        crate::ensure_path_inside(
            std::path::Path::new(&path),
            &paths.library_root,
            "托管文件位于知识库之外，请先修复资料路径。",
        )?;
        let relative = std::path::Path::new(&path)
            .strip_prefix(&paths.library_root)
            .map_err(|_| ApiError::new("unsafe_path", "托管文件路径无效。"))?;
        if !["Inbox", "Notes", "Prompts", "Trash"]
            .iter()
            .any(|name| relative.starts_with(name))
        {
            return Err(ApiError::new(
                "snapshot_unsupported_path",
                format!("托管文件不在标准资料目录，请先迁回：{path}"),
            ));
        }
    }
    let root = paths.library_root.join("Exports").join("Recovery");
    fs::create_dir_all(&root)?;
    // Windows extended-length paths are required for SQLite under deep library roots.
    let root = fs::canonicalize(root)?;
    let id = format!(
        "{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let staging = root.join(format!(".incomplete-{id}"));
    fs::create_dir(&staging)?;
    // On error retain the incomplete directory for diagnosis; never touch source files.
    connection.backup(DatabaseName::Main, staging.join("catalog.sqlite"), None)?;
    let saved = Connection::open(staging.join("catalog.sqlite"))?;
    let integrity: String = saved.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(ApiError::new(
            "snapshot_invalid_database",
            "恢复副本中的数据库完整性检查失败。",
        ));
    }
    drop(saved);
    let mut files = 0;
    for name in ["Inbox", "Notes", "Prompts", "Trash"] {
        let source = paths.library_root.join(name);
        if !source.exists() {
            continue;
        }
        for entry in walkdir::WalkDir::new(&source).follow_links(false) {
            let entry = entry.map_err(|e| ApiError::new("snapshot_read_failed", e.to_string()))?;
            let relative = entry
                .path()
                .strip_prefix(&paths.library_root)
                .map_err(|_| ApiError::new("unsafe_path", "恢复副本路径无效。"))?;
            let destination = staging.join("files").join(relative);
            if entry.file_type().is_symlink() {
                return Err(ApiError::new(
                    "snapshot_symlink",
                    "资料目录包含符号链接，请先将其转换为普通文件后备份。",
                ));
            }
            if entry.file_type().is_dir() {
                fs::create_dir_all(&destination)?;
            } else if entry.file_type().is_file() {
                fs::copy(entry.path(), &destination)?;
                if crate::importer::hash_file(entry.path())?
                    != crate::importer::hash_file(&destination)?
                {
                    return Err(ApiError::new(
                        "snapshot_verify_failed",
                        "文件在备份中发生变化，校验失败，请重试。",
                    ));
                }
                files += 1;
            }
        }
    }
    let mut statement =
        connection.prepare("SELECT source_path FROM documents WHERE source_mode = 'reference'")?;
    let references = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let manifest = serde_json::json!({
        "version": crate::updates::RELEASE_VERSION,
        "libraryRoot": paths.library_root,
        "databasePath": paths.database_path,
        "referenceFilesNotIncluded": references,
        "files": files,
    });
    fs::write(
        staging.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)
            .map_err(|e| ApiError::new("manifest_failed", e.to_string()))?,
    )?;
    fs::write(staging.join("恢复说明.txt"), format!(
        "PKB 升级前恢复副本\n\n先退出 PKB。请保留当前资料目录和数据库的副本。\n将 files 下的 Inbox、Notes、Prompts、Trash 目录复制回原资料目录：{}\n将 catalog.sqlite 复制到原数据库位置：{}\n如存在旧数据库的 -wal、-shm 文件，先一同移到其他目录保留，再放入此数据库。重新启动 PKB。\n\nmanifest.json 记录原位置及引用文件清单。引用模式的外部原文件不包含在副本中，请另外备份。\n恢复副本不受 15 份数据库备份清理影响，请定期复制到其他磁盘。\n", paths.library_root.display(), paths.database_path.display()))?;
    let completed = root.join(id);
    fs::rename(&staging, &completed)?;
    Ok(RecoverySnapshot {
        path: completed.to_string_lossy().into_owned(),
        files,
    })
}

#[tauri::command]
pub async fn create_recovery_snapshot(
    state: State<'_, AppState>,
) -> Result<RecoverySnapshot, ApiError> {
    let connection = Arc::clone(&state.connection);
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = connection
            .lock()
            .map_err(|_| ApiError::new("database_locked", "数据库暂时不可用。"))?;
        snapshot(&connection, &paths)
    })
    .await
    .map_err(|e| ApiError::new("snapshot_failed", e.to_string()))?
}

#[tauri::command]
pub fn open_recovery_folder(state: State<'_, AppState>) -> Result<(), ApiError> {
    let root: PathBuf = state.paths.library_root.join("Exports").join("Recovery");
    fs::create_dir_all(&root)?;
    crate::open_with_default_application(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_preserves_files_trash_database_and_reference_manifest() {
        let workspace = std::env::temp_dir().join(format!("pkb-recovery-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths {
            library_root: workspace.join("知识库"),
            database_path: workspace.join("db/catalog.sqlite"),
        };
        let connection = crate::db::initialize(&paths.database_path).unwrap();
        for name in ["Notes", "Inbox", "Trash", "Prompts"] {
            fs::create_dir_all(paths.library_root.join(name)).unwrap();
            fs::write(
                paths.library_root.join(name).join("中文.md"),
                format!("资料-{name}"),
            )
            .unwrap();
        }
        let note = crate::create_markdown_note(
            &connection,
            &paths,
            &crate::models::CreateNoteInput {
                title: "可找回的笔记".into(),
                content: "recovery searchable sentinel".into(),
                asset_type: None,
            },
        )
        .unwrap();
        let reference = workspace.join("external.md");
        fs::write(&reference, "external reference preserved").unwrap();
        let imported = crate::importer::import_paths(
            &connection,
            &paths,
            crate::models::ImportPathsInput {
                paths: vec![reference.to_string_lossy().into_owned()],
                mode: "reference".into(),
            },
        )
        .unwrap();
        assert_eq!(imported.imported, 1);
        let result = snapshot(&connection, &paths).unwrap();
        let destination = PathBuf::from(result.path);
        assert_eq!(result.files, 5);
        for name in ["Notes", "Inbox", "Trash", "Prompts"] {
            assert_eq!(
                fs::read(destination.join("files").join(name).join("中文.md")).unwrap(),
                fs::read(paths.library_root.join(name).join("中文.md")).unwrap()
            );
        }
        let backup = Connection::open(destination.join("catalog.sqlite")).unwrap();
        let integrity: String = backup
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        assert!(destination.join("恢复说明.txt").is_file());
        assert!(destination.join("manifest.json").is_file());
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(destination.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(
            manifest["referenceFilesNotIncluded"][0],
            reference.to_string_lossy().as_ref()
        );
        let recovered_note = crate::db::find_by_public_id(&backup, &note.public_id)
            .unwrap()
            .unwrap();
        assert_eq!(recovered_note.title, "可找回的笔记");
        let note_path = PathBuf::from(note.managed_path.unwrap());
        let relative = note_path.strip_prefix(&paths.library_root).unwrap();
        let original = fs::read(&note_path).unwrap();
        fs::remove_file(&note_path).unwrap();
        fs::copy(destination.join("files").join(relative), &note_path).unwrap();
        assert_eq!(fs::read(&note_path).unwrap(), original);
        assert!(reference.is_file());
        fs::remove_file(&note_path).unwrap();
        assert_eq!(
            snapshot(&connection, &paths).unwrap_err().code,
            "snapshot_missing_file"
        );
        drop(backup);
        drop(connection);
        fs::remove_dir_all(workspace).unwrap();
    }
}
