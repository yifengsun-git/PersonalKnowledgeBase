import { invoke } from "@tauri-apps/api/core";
import type {
  BackupInfo,
  AutoBackupSettings,
  BatchClassifyInput,
  BatchClassifyResult,
  CategoryItem,
  CheckAvailabilityInput,
  CheckAvailabilityResult,
  ClassificationSuggestion,
  CreateCategoryInput,
  CreateNoteInput,
  DeleteCategoryInput,
  DeleteCategoryResult,
  DocumentItem,
  ImportBatchResult,
  ImportPathsInput,
  LibraryInfo,
  ListDocumentsInput,
  OperationLogItem,
  RefreshAllResult,
  RelocateStorageInput,
  RelocateStorageResult,
  RestorePreview,
  UpdateDocumentInput,
  UpdateCategoryInput,
} from "./types";

export const isDesktopRuntime = () => "__TAURI_INTERNALS__" in window;

export interface UpdateInfo {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  releaseUrl: string;
}

export interface RecoverySnapshot { path: string; files: number }

export async function checkForUpdates(): Promise<UpdateInfo> {
  if (!isDesktopRuntime()) throw new Error("请在桌面软件中检查更新。");
  return invoke<UpdateInfo>("check_for_updates");
}

export async function createRecoverySnapshot(): Promise<RecoverySnapshot> {
  if (!isDesktopRuntime()) throw new Error("恢复副本需要在桌面软件中创建。");
  return invoke<RecoverySnapshot>("create_recovery_snapshot");
}

export async function openRecoveryFolder(): Promise<void> {
  return invoke("open_recovery_folder");
}

export async function openUpdateDownload(version: string): Promise<void> {
  return invoke("open_update_download", { version });
}

const mockDocuments: DocumentItem[] = [
  {
    publicId: "demo-rag-notes",
    title: "RAG 检索增强生成学习笔记",
    fileName: "RAG-学习笔记.md",
    extension: "md",
    mimeType: "text/markdown",
    sourcePath: "D:\\Knowledge\\AI\\RAG-学习笔记.md",
    managedPath: "D:\\PersonalKnowledgeBase\\Inbox\\2026\\12\\RAG-学习笔记.md",
    sourceMode: "managed",
    checksumSha256: "demo-001",
    sizeBytes: 42890,
    modifiedAt: "2026-12-14T08:12:00Z",
    importedAt: "2026-12-14T08:16:00Z",
    status: "ready",
    summary: "整理了 RAG 的索引、召回、重排和引用生成流程，并记录了混合检索的实现要点。",
    extractionStatus: "ready",
    kind: "markdown",
    contentRole: "note",
    tags: ["AI", "RAG", "学习笔记"],
    categories: [{ publicId: "category-learning", name: "学习", isPrimary: true }],
    snippet: "混合检索同时使用全文匹配和向量相似度，再通过重排模型选择最终上下文……",
  },
  {
    publicId: "demo-rust",
    title: "Rust 所有权常见错误与解决方法",
    fileName: "rust-ownership-errors.md",
    extension: "md",
    mimeType: "text/markdown",
    sourcePath: "D:\\Projects\\notes\\rust-ownership-errors.md",
    sourceMode: "reference",
    checksumSha256: "demo-002",
    sizeBytes: 18320,
    modifiedAt: "2026-12-12T13:24:00Z",
    importedAt: "2026-12-13T02:30:00Z",
    status: "ready",
    summary: "按编译错误分类记录所有权、借用和生命周期问题，包含最小复现代码。",
    extractionStatus: "ready",
    kind: "code",
    contentRole: "troubleshooting",
    tags: ["Rust", "编程经验"],
    categories: [{ publicId: "category-rust", name: "Rust", isPrimary: true }],
    snippet: "当闭包需要比当前作用域存活更久时，可以使用 move 转移捕获变量的所有权……",
  },
  {
    publicId: "demo-paper",
    title: "Attention Is All You Need",
    fileName: "attention-is-all-you-need.pdf",
    extension: "pdf",
    mimeType: "application/pdf",
    sourcePath: "C:\\Users\\sunyi\\Downloads\\attention-is-all-you-need.pdf",
    managedPath: "D:\\PersonalKnowledgeBase\\Inbox\\2026\\12\\attention-is-all-you-need.pdf",
    sourceMode: "managed",
    checksumSha256: "demo-003",
    sizeBytes: 2210300,
    modifiedAt: "2026-12-10T09:00:00Z",
    importedAt: "2026-12-12T11:05:00Z",
    status: "inbox",
    summary: "尚未生成摘要。PDF 文本提取将在下一阶段加入。",
    extractionStatus: "unsupported",
    kind: "pdf",
    contentRole: "reference",
    tags: ["论文", "Transformer"],
    categories: [{ publicId: "category-learning", name: "学习", isPrimary: true }],
    snippet: "待处理 · 尚未建立正文索引",
  },
  {
    publicId: "demo-prompt",
    title: "代码审查助手 Prompt",
    fileName: "code-review-prompt.md",
    extension: "md",
    mimeType: "text/markdown",
    sourcePath: "D:\\Prompts\\code-review-prompt.md",
    managedPath: "D:\\PersonalKnowledgeBase\\Prompts\\code-review-prompt.md",
    sourceMode: "managed",
    checksumSha256: "demo-004",
    sizeBytes: 7210,
    modifiedAt: "2026-12-08T06:18:00Z",
    importedAt: "2026-12-09T03:40:00Z",
    status: "ready",
    summary: "用于审查代码正确性、可维护性与安全风险，预留语言和代码变量。",
    extractionStatus: "ready",
    kind: "prompt",
    contentRole: "prompt",
    tags: ["Prompt", "代码审查"],
    categories: [{ publicId: "category-prompts", name: "Prompts", isPrimary: true }],
    snippet: "你是一名严谨的代码审查员。请首先识别阻断性问题，然后给出可以直接执行的修改建议……",
  },
  {
    publicId: "demo-sqlite",
    title: "SQLite FTS5 实现全文搜索",
    fileName: "sqlite-fts5.rs",
    extension: "rs",
    mimeType: "text/x-rust",
    sourcePath: "D:\\Projects\\pkb\\examples\\sqlite-fts5.rs",
    sourceMode: "reference",
    checksumSha256: "demo-005",
    sizeBytes: 12440,
    modifiedAt: "2026-12-13T17:18:00Z",
    importedAt: "2026-12-13T17:20:00Z",
    status: "ready",
    summary: "SQLite FTS5 外部内容表、同步触发器和 BM25 查询示例。",
    extractionStatus: "ready",
    kind: "code",
    contentRole: "code",
    tags: ["SQLite", "搜索", "Rust"],
    categories: [{ publicId: "category-rust", name: "Rust", isPrimary: true }],
    snippet: "SELECT d.*, bm25(documents_fts) AS score FROM documents_fts JOIN documents d……",
  },
];

const mockCategories: CategoryItem[] = [
  { publicId: "category-learning", name: "学习", parentPublicId: null, sortOrder: 10, isPinned: true, isArchived: false, documentCount: 2 },
  { publicId: "category-programming", name: "编程", parentPublicId: null, sortOrder: 20, isPinned: true, isArchived: false, documentCount: 2 },
  { publicId: "category-python", name: "Python", parentPublicId: "category-programming", sortOrder: 10, isPinned: false, isArchived: false, documentCount: 0 },
  { publicId: "category-rust", name: "Rust", parentPublicId: "category-programming", sortOrder: 20, isPinned: false, isArchived: false, documentCount: 2 },
  { publicId: "category-prompts", name: "Prompts", parentPublicId: null, sortOrder: 30, isPinned: true, isArchived: false, documentCount: 1 },
];

const mockInfo: LibraryInfo = {
  libraryPath: "D:\\PersonalKnowledgeBase",
  databasePath: "%LOCALAPPDATA%\\com.pkb.desktop\\catalog.sqlite",
  totalDocuments: mockDocuments.length,
  inboxDocuments: mockDocuments.filter((item) => item.status === "inbox").length,
  indexedDocuments: mockDocuments.filter((item) => item.extractionStatus === "ready").length,
  readyDocuments: mockDocuments.filter((item) => item.status === "ready").length,
  missingDocuments: mockDocuments.filter((item) => item.status === "missing").length,
  unclassifiedDocuments: mockDocuments.filter((item) => item.categories.length === 0).length,
  trashedDocuments: mockDocuments.filter((item) => Boolean(item.deletedAt)).length,
  totalBytes: mockDocuments.reduce((total, item) => total + item.sizeBytes, 0),
};

export async function getLibraryInfo(): Promise<LibraryInfo> {
  if (!isDesktopRuntime()) return mockInfo;
  return invoke<LibraryInfo>("get_library_info");
}

export async function listDocuments(input: ListDocumentsInput): Promise<DocumentItem[]> {
  if (isDesktopRuntime()) return invoke<DocumentItem[]>("list_documents", { input });

  const query = input.query?.trim().toLocaleLowerCase() ?? "";
  const filtered = mockDocuments.filter((item) => {
    const matchesKind = !input.kind || input.kind === "all" || item.kind === input.kind;
    const matchesRole = !input.contentRole || input.contentRole === "all" || item.contentRole === input.contentRole;
    const matchesStatus = !input.status || input.status === "all" || item.status === input.status;
    const matchesSource = !input.sourceMode || input.sourceMode === "all" || item.sourceMode === input.sourceMode;
    const matchesClassification = !input.unclassified || item.categories.length === 0;
    const matchesTrash = input.trashed ? Boolean(item.deletedAt) : !item.deletedAt;
    const matchesCategory = !input.categoryPublicId || item.categories.some((category) => {
      if (category.publicId === input.categoryPublicId) return true;
      let parent = mockCategories.find((candidate) => candidate.publicId === category.publicId)?.parentPublicId;
      while (parent) {
        if (parent === input.categoryPublicId) return true;
        parent = mockCategories.find((candidate) => candidate.publicId === parent)?.parentPublicId;
      }
      return false;
    });
    const haystack = [item.title, item.fileName, item.summary, item.snippet, ...item.tags]
      .filter(Boolean)
      .join(" ")
      .toLocaleLowerCase();
    return matchesKind && matchesRole && matchesStatus && matchesSource && matchesClassification && matchesTrash && matchesCategory && (!query || haystack.includes(query));
  });
  const direction = input.sortDirection === "asc" ? 1 : -1;
  filtered.sort((a, b) => {
    if (input.sortBy === "title") return direction * a.title.localeCompare(b.title, "zh-CN");
    if (input.sortBy === "size") return direction * (a.sizeBytes - b.sizeBytes);
    const left = input.sortBy === "modified" ? a.modifiedAt : a.importedAt;
    const right = input.sortBy === "modified" ? b.modifiedAt : b.importedAt;
    return direction * left.localeCompare(right);
  });
  return filtered.slice(input.offset ?? 0, (input.offset ?? 0) + (input.limit ?? 100));
}

export async function listCategories(): Promise<CategoryItem[]> {
  if (!isDesktopRuntime()) return mockCategories;
  return invoke<CategoryItem[]>("list_categories");
}

export async function relocateStorage(input: RelocateStorageInput): Promise<RelocateStorageResult> {
  if (!isDesktopRuntime()) throw new Error("存储位置迁移需要在 Tauri 桌面窗口中进行。");
  return invoke<RelocateStorageResult>("relocate_storage", { input });
}

export async function listRelatedDocuments(publicId: string, limit = 6): Promise<DocumentItem[]> {
  if (!isDesktopRuntime()) {
    const source = mockDocuments.find((item) => item.publicId === publicId);
    if (!source) return [];
    const sourceCategories = new Set(source.categories.map((category) => category.publicId));
    const sourceTags = new Set(source.tags.map((tag) => tag.toLocaleLowerCase()));
    return mockDocuments
      .filter((item) => item.publicId !== publicId)
      .map((item) => ({
        item,
        categoryScore: item.categories.filter((category) => sourceCategories.has(category.publicId)).length,
        tagScore: item.tags.filter((tag) => sourceTags.has(tag.toLocaleLowerCase())).length,
      }))
      .filter(({ categoryScore, tagScore }) => categoryScore > 0 || tagScore > 0)
      .sort((left, right) => right.categoryScore - left.categoryScore || right.tagScore - left.tagScore)
      .slice(0, limit)
      .map(({ item }) => item);
  }
  return invoke<DocumentItem[]>("list_related_documents", { publicId, limit });
}

export async function createCategory(input: CreateCategoryInput): Promise<CategoryItem> {
  if (!isDesktopRuntime()) throw new Error("创建分类需要在 Tauri 桌面窗口中进行。");
  return invoke<CategoryItem>("create_category", { input });
}

export async function updateCategory(input: UpdateCategoryInput): Promise<CategoryItem> {
  if (!isDesktopRuntime()) throw new Error("修改分类需要在 Tauri 桌面窗口中进行。");
  return invoke<CategoryItem>("update_category", { input });
}

export async function deleteCategory(input: DeleteCategoryInput): Promise<DeleteCategoryResult> {
  if (!isDesktopRuntime()) throw new Error("删除分类需要在 Tauri 桌面窗口中进行。");
  return invoke<DeleteCategoryResult>("delete_category", { input });
}

export async function importPaths(input: ImportPathsInput): Promise<ImportBatchResult> {
  if (!isDesktopRuntime()) {
    throw new Error("当前为浏览器预览模式。请通过 Tauri 桌面窗口使用本地文件导入。");
  }
  return invoke<ImportBatchResult>("import_paths", { input });
}

export async function createNote(input: CreateNoteInput): Promise<DocumentItem> {
  if (!isDesktopRuntime()) throw new Error("新建本地笔记需要在 Tauri 桌面窗口中进行。");
  return invoke<DocumentItem>("create_note", { input });
}

export async function getNoteContent(publicId: string): Promise<string> {
  if (!isDesktopRuntime()) throw new Error("读取笔记需要在 Tauri 桌面窗口中进行。");
  return invoke<string>("get_note_content", { publicId });
}

export async function updateNoteContent(publicId: string, content: string): Promise<DocumentItem> {
  if (!isDesktopRuntime()) throw new Error("编辑笔记需要在 Tauri 桌面窗口中进行。");
  return invoke<DocumentItem>("update_note_content", { publicId, content });
}

export async function revealDocument(publicId: string): Promise<void> {
  if (!isDesktopRuntime()) return;
  await invoke("reveal_document", { publicId });
}

export async function openDocument(publicId: string): Promise<void> {
  if (!isDesktopRuntime()) return;
  await invoke("open_document", { publicId });
}

export async function updateDocument(input: UpdateDocumentInput): Promise<DocumentItem> {
  if (!isDesktopRuntime()) {
    throw new Error("编辑资料信息需要在 Tauri 桌面窗口中进行。");
  }
  return invoke<DocumentItem>("update_document", { input });
}

export async function trashDocument(publicId: string): Promise<DocumentItem> {
  if (!isDesktopRuntime()) throw new Error("移除资料需要在 Tauri 桌面窗口中进行。");
  return invoke<DocumentItem>("trash_document", { publicId });
}

export async function restoreDocument(publicId: string): Promise<DocumentItem> {
  if (!isDesktopRuntime()) throw new Error("恢复资料需要在 Tauri 桌面窗口中进行。");
  return invoke<DocumentItem>("restore_document", { publicId });
}

export async function permanentlyDeleteDocument(publicId: string): Promise<void> {
  if (!isDesktopRuntime()) throw new Error("永久删除需要在 Tauri 桌面窗口中进行。");
  await invoke("permanently_delete_document", { publicId });
}

export async function batchClassify(input: BatchClassifyInput): Promise<BatchClassifyResult> {
  if (!isDesktopRuntime()) return { updated: input.publicIds.length };
  return invoke<BatchClassifyResult>("batch_classify", { input });
}

export async function checkDocumentAvailability(input: CheckAvailabilityInput): Promise<CheckAvailabilityResult> {
  if (!isDesktopRuntime()) return { checked: input.publicIds?.length ?? mockDocuments.length, missing: 0, restored: 0 };
  return invoke<CheckAvailabilityResult>("check_document_availability", { input });
}

export async function refreshDocument(publicId: string): Promise<DocumentItem> {
  if (!isDesktopRuntime()) {
    const document = mockDocuments.find((item) => item.publicId === publicId);
    if (!document) throw new Error("没有找到这项资料。");
    return document;
  }
  return invoke<DocumentItem>("refresh_document", { publicId });
}

export async function refreshAllDocuments(): Promise<RefreshAllResult> {
  if (!isDesktopRuntime()) {
    return { total: mockDocuments.length, refreshed: mockDocuments.length, missing: 0, failed: 0 };
  }
  return invoke<RefreshAllResult>("refresh_all_documents");
}

export async function relinkReferenceDocument(publicId: string, newPath: string): Promise<DocumentItem> {
  if (!isDesktopRuntime()) throw new Error("重新定位需要在 Tauri 桌面窗口中进行。");
  return invoke<DocumentItem>("relink_reference_document", { publicId, newPath });
}

export async function createBackup(): Promise<BackupInfo> {
  if (!isDesktopRuntime()) throw new Error("本地备份需要在 Tauri 桌面窗口中进行。");
  return invoke<BackupInfo>("create_backup");
}

export async function listBackups(): Promise<BackupInfo[]> {
  if (!isDesktopRuntime()) return [];
  return invoke<BackupInfo[]>("list_backups");
}

export async function listOperationLogs(limit = 20): Promise<OperationLogItem[]> {
  if (!isDesktopRuntime()) return [];
  return invoke<OperationLogItem[]>("list_operation_logs", { limit });
}

export async function previewBackupRestore(fileName: string): Promise<RestorePreview> {
  if (!isDesktopRuntime()) throw new Error("恢复预检需要在 Tauri 桌面窗口中进行。");
  return invoke<RestorePreview>("preview_backup_restore", { fileName });
}

export async function deleteBackup(fileName: string): Promise<void> {
  if (!isDesktopRuntime()) throw new Error("删除备份需要在 Tauri 桌面窗口中进行。");
  await invoke("delete_backup", { fileName });
}

export async function getAutoBackupSettings(): Promise<AutoBackupSettings> {
  if (!isDesktopRuntime()) return { frequency: "off", lastBackupAt: null };
  return invoke<AutoBackupSettings>("get_auto_backup_settings");
}

export async function updateAutoBackupSettings(frequency: AutoBackupSettings["frequency"]): Promise<AutoBackupSettings> {
  if (!isDesktopRuntime()) return { frequency, lastBackupAt: null };
  return invoke<AutoBackupSettings>("update_auto_backup_settings", { frequency });
}

export async function checkAutoBackup(): Promise<BackupInfo | null> {
  if (!isDesktopRuntime()) return null;
  return invoke<BackupInfo | null>("check_auto_backup");
}

export async function restoreBackup(fileName: string): Promise<LibraryInfo> {
  if (!isDesktopRuntime()) throw new Error("恢复备份需要在 Tauri 桌面窗口中进行。");
  return invoke<LibraryInfo>("restore_backup", { fileName });
}

export async function suggestClassification(publicId: string): Promise<ClassificationSuggestion> {
  if (!isDesktopRuntime()) {
    const document = mockDocuments.find((item) => item.publicId === publicId);
    if (!document) throw new Error("没有找到这项资料。");
    return {
      contentRole: document.contentRole,
      roleReason: "根据文件扩展名生成的本地规则建议",
      categories: document.categories.map((category) => ({
        publicId: category.publicId,
        name: category.name,
        confidence: 0.88,
        reason: "标题或来源路径中包含分类名称",
      })),
      tags: document.tags.slice(0, 2),
      summary: "这是本地规则建议，采用后仍需手动保存。",
    };
  }
  return invoke<ClassificationSuggestion>("suggest_classification", { publicId });
}
