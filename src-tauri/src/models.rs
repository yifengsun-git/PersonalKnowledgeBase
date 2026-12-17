use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    pub library_path: String,
    pub database_path: String,
    pub total_documents: i64,
    pub inbox_documents: i64,
    pub indexed_documents: i64,
    pub ready_documents: i64,
    pub missing_documents: i64,
    pub unclassified_documents: i64,
    pub trashed_documents: i64,
    pub total_bytes: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocateStorageInput {
    pub library_parent: Option<String>,
    pub database_parent: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocateStorageResult {
    pub library_path: String,
    pub database_path: String,
    pub restart_required: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentItem {
    pub public_id: String,
    pub title: String,
    pub file_name: String,
    pub extension: String,
    pub mime_type: String,
    pub source_path: String,
    pub managed_path: Option<String>,
    pub source_available: bool,
    pub managed_available: bool,
    pub source_mode: String,
    pub checksum_sha256: String,
    pub size_bytes: i64,
    pub modified_at: String,
    pub imported_at: String,
    pub status: String,
    pub summary: String,
    pub extraction_status: String,
    pub kind: String,
    pub content_role: String,
    pub deleted_at: Option<String>,
    pub trash_path: Option<String>,
    pub tags: Vec<String>,
    pub categories: Vec<CategoryRef>,
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryRef {
    pub public_id: String,
    pub name: String,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryItem {
    pub public_id: String,
    pub name: String,
    pub parent_public_id: Option<String>,
    pub sort_order: i64,
    pub is_pinned: bool,
    pub is_archived: bool,
    pub document_count: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDocumentsInput {
    pub query: Option<String>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub category_public_id: Option<String>,
    pub content_role: Option<String>,
    pub source_mode: Option<String>,
    pub sort_by: Option<String>,
    pub sort_direction: Option<String>,
    pub unclassified: Option<bool>,
    pub trashed: Option<bool>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPathsInput {
    pub paths: Vec<String>,
    pub mode: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateNoteInput {
    pub title: String,
    pub content: String,
    pub asset_type: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportItemResult {
    pub input_path: String,
    pub state: String,
    pub document: Option<DocumentItem>,
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBatchResult {
    pub imported: usize,
    pub duplicates: usize,
    pub failed: usize,
    pub items: Vec<ImportItemResult>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDocumentInput {
    pub public_id: String,
    pub title: String,
    pub summary: String,
    pub status: String,
    pub content_role: String,
    pub tags: Vec<String>,
    pub category_public_ids: Vec<String>,
    pub primary_category_public_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCategoryInput {
    pub name: String,
    pub parent_public_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCategoryInput {
    pub public_id: String,
    pub name: String,
    pub parent_public_id: Option<String>,
    pub is_pinned: bool,
    pub is_archived: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCategoryInput {
    pub public_id: String,
    pub strategy: String,
    pub target_public_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCategoryResult {
    pub affected_documents: usize,
    pub moved_children: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchClassifyInput {
    pub public_ids: Vec<String>,
    pub category_public_id: String,
    pub content_role: Option<String>,
    pub mark_ready: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchClassifyResult {
    pub updated: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckAvailabilityInput {
    pub public_ids: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckAvailabilityResult {
    pub checked: usize,
    pub missing: usize,
    pub restored: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshAllResult {
    pub total: usize,
    pub refreshed: usize,
    pub missing: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub file_name: String,
    pub integrity_ok: bool,
    pub current_documents: usize,
    pub backup_documents: usize,
    pub documents_added: usize,
    pub documents_removed: usize,
    pub documents_changed: usize,
    pub current_categories: usize,
    pub backup_categories: usize,
    pub categories_changed: usize,
    pub missing_files: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationLogItem {
    pub public_id: String,
    pub action: String,
    pub entity_type: String,
    pub entity_public_id: Option<String>,
    pub summary: String,
    pub details_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBackupSettings {
    pub frequency: String,
    pub last_backup_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedCategory {
    pub public_id: String,
    pub name: String,
    pub confidence: f32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassificationSuggestion {
    pub content_role: Option<String>,
    pub role_reason: Option<String>,
    pub categories: Vec<SuggestedCategory>,
    pub tags: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(value: rusqlite::Error) -> Self {
        Self::new("database_error", format!("本地数据库操作失败：{value}"))
    }
}

impl From<std::io::Error> for ApiError {
    fn from(value: std::io::Error) -> Self {
        Self::new("filesystem_error", format!("本地文件操作失败：{value}"))
    }
}
