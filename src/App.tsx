import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  batchClassify,
  checkAutoBackup,
  checkForUpdates,
  createRecoverySnapshot,
  openRecoveryFolder,
  openUpdateDownload,
  checkDocumentAvailability,
  createBackup,
  createCategory,
  createNote,
  deleteBackup,
  deleteCategory,
  getLibraryInfo,
  getAutoBackupSettings,
  getNoteContent,
  importPaths,
  isDesktopRuntime,
  listCategories,
  listBackups,
  listDocuments,
  listOperationLogs,
  listRelatedDocuments,
  openDocument,
  permanentlyDeleteDocument,
  previewBackupRestore,
  revealDocument,
  refreshAllDocuments,
  refreshDocument,
  relinkReferenceDocument,
  relocateStorage,
  restoreBackup,
  restoreDocument,
  suggestClassification,
  trashDocument,
  updateCategory,
  updateAutoBackupSettings,
  updateDocument,
  updateNoteContent,
} from "./lib/api";
import type { UpdateInfo, RecoverySnapshot } from "./lib/api";
import type {
  BackupInfo,
  AutoBackupSettings,
  CategoryItem,
  ClassificationSuggestion,
  ContentRole,
  DocumentItem,
  DocumentKind,
  DocumentStatus,
  ImportBatchResult,
  LibraryInfo,
  OperationLogItem,
  RestorePreview,
  SourceMode,
} from "./lib/types";

type View = "overview" | "library" | "inbox" | "trash" | "categories" | "settings";

type DangerAction =
  | { kind: "delete-category"; publicId: string; name: string; strategy: "detach" | "move"; targetPublicId: string | null; explanation: string }
  | { kind: "trash-document"; publicId: string; title: string; sourceMode: SourceMode }
  | { kind: "batch-trash"; publicIds: string[]; count: number; managedCount: number }
  | { kind: "permanent-delete"; publicId: string; title: string; sourceMode: SourceMode }
  | { kind: "batch-permanent-delete"; publicIds: string[]; count: number; managedCount: number }
  | { kind: "delete-backup"; backup: BackupInfo }
  | { kind: "restore-backup"; backup: BackupInfo; preview: RestorePreview };

const navItems: Array<{ id: View; label: string; glyph: string }> = [
  { id: "overview", label: "概览", glyph: "⌂" },
  { id: "library", label: "资料库", glyph: "▦" },
  { id: "inbox", label: "待整理", glyph: "↓" },
  { id: "trash", label: "回收站", glyph: "♲" },
  { id: "settings", label: "设置与备份", glyph: "⚙" },
  { id: "categories", label: "全部分类", glyph: "◇" },
];

const kindFilters: Array<{ id: string; label: string }> = [
  { id: "all", label: "全部" },
  { id: "pdf", label: "PDF" },
  { id: "markdown", label: "笔记" },
  { id: "code", label: "代码" },
  { id: "prompt", label: "Prompt" },
  { id: "document", label: "文档" },
];

const fileGlyphs: Record<DocumentKind, string> = {
  pdf: "PDF",
  markdown: "MD",
  code: "</>",
  document: "DOC",
  image: "IMG",
  prompt: "AI",
  other: "FILE",
};

const contentRoles: Array<{ id: ContentRole | "all"; label: string }> = [
  { id: "all", label: "全部角色" },
  { id: "note", label: "笔记" },
  { id: "reference", label: "技术说明" },
  { id: "tutorial", label: "教程" },
  { id: "code", label: "代码" },
  { id: "troubleshooting", label: "排错记录" },
  { id: "project", label: "项目资料" },
  { id: "prompt", label: "Prompt" },
  { id: "other", label: "其他" },
];

function roleLabel(role: ContentRole) {
  return contentRoles.find((item) => item.id === role)?.label ?? "其他";
}

type OrderedCategory = CategoryItem & { depth: number; hasChildren: boolean };

function orderCategoryTree(categories: CategoryItem[], collapsed = new Set<string>()) {
  const children = new Map<string | null, CategoryItem[]>();
  for (const category of categories) {
    const parent = category.parentPublicId ?? null;
    children.set(parent, [...(children.get(parent) ?? []), category]);
  }
  for (const items of children.values()) {
    items.sort((a, b) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name, "zh-CN"));
  }
  const result: OrderedCategory[] = [];
  function visit(parent: string | null, depth: number) {
    for (const item of children.get(parent) ?? []) {
      const hasChildren = (children.get(item.publicId)?.length ?? 0) > 0;
      result.push({ ...item, depth, hasChildren });
      if (!collapsed.has(item.publicId)) visit(item.publicId, depth + 1);
    }
  }
  visit(null, 0);
  return result;
}

function categoryPathLabel(categories: CategoryItem[], publicId: string) {
  return buildCategoryPath(categories, publicId).map((item) => item.name).join(" / ");
}

function buildCategoryPath(categories: CategoryItem[], publicId: string | null) {
  if (!publicId) return [];
  const byId = new Map(categories.map((category) => [category.publicId, category]));
  const path: CategoryItem[] = [];
  const visited = new Set<string>();
  let current = byId.get(publicId);
  while (current && !visited.has(current.publicId)) {
    path.unshift(current);
    visited.add(current.publicId);
    current = current.parentPublicId ? byId.get(current.parentPublicId) : undefined;
  }
  return path;
}

function initialRecentCategoryIds() {
  try {
    const value = JSON.parse(window.localStorage.getItem("pkb-recent-categories") ?? "[]");
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string").slice(0, 3) : [];
  } catch {
    return [];
  }
}

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}

function relativeDate(value: string) {
  const date = new Date(value);
  const diff = Date.now() - date.getTime();
  const days = Math.floor(diff / 86_400_000);
  if (days <= 0) return "今天";
  if (days === 1) return "昨天";
  if (days < 7) return `${days} 天前`;
  return new Intl.DateTimeFormat("zh-CN", { month: "short", day: "numeric" }).format(date);
}

function statusLabel(item: DocumentItem) {
  if (item.deletedAt) return "回收站";
  if (item.status === "inbox") return "待整理";
  if (item.status === "ready") return item.extractionStatus === "unsupported" ? "已整理 · 仅元数据" : "已整理";
  if (item.status === "missing") return "源文件丢失";
  if (item.status === "error") return "处理失败";
  if (item.extractionStatus === "unsupported") return "仅元数据";
  return "已索引";
}

function relationReason(source: DocumentItem, candidate: DocumentItem) {
  const sourceCategoryIds = new Set(source.categories.map((category) => category.publicId));
  const sharedCategories = candidate.categories
    .filter((category) => sourceCategoryIds.has(category.publicId))
    .map((category) => category.name);
  const sourceTags = new Set(source.tags.map((tag) => tag.toLocaleLowerCase()));
  const sharedTags = candidate.tags.filter((tag) => sourceTags.has(tag.toLocaleLowerCase()));
  return [
    sharedCategories.length > 0 ? `同分类：${sharedCategories.slice(0, 2).join("、")}` : "",
    sharedTags.length > 0 ? `同标签：${sharedTags.slice(0, 2).join("、")}` : "",
  ].filter(Boolean).join(" · ");
}

function App() {
  const [activeView, setActiveView] = useState<View>("overview");
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState("all");
  const [contentRole, setContentRole] = useState<ContentRole | "all">("all");
  const [statusFilter, setStatusFilter] = useState<DocumentStatus | "all">("all");
  const [sourceModeFilter, setSourceModeFilter] = useState<SourceMode | "all">("all");
  const [unclassifiedOnly, setUnclassifiedOnly] = useState(false);
  const [sortBy, setSortBy] = useState<"imported" | "modified" | "title" | "size">("imported");
  const [sortDirection, setSortDirection] = useState<"asc" | "desc">("desc");
  const [documents, setDocuments] = useState<DocumentItem[]>([]);
  const [categories, setCategories] = useState<CategoryItem[]>([]);
  const [selectedCategoryId, setSelectedCategoryId] = useState<string | null>(null);
  const [recentCategoryIds, setRecentCategoryIds] = useState<string[]>(initialRecentCategoryIds);
  const [categoryQuery, setCategoryQuery] = useState("");
  const [newCategoryName, setNewCategoryName] = useState("");
  const [newCategoryParent, setNewCategoryParent] = useState<string>("");
  const [collapsedCategoryIds, setCollapsedCategoryIds] = useState<Set<string>>(new Set());
  const [showArchivedCategories, setShowArchivedCategories] = useState(false);
  const [categoryEditName, setCategoryEditName] = useState("");
  const [categoryEditParent, setCategoryEditParent] = useState("");
  const [libraryInfo, setLibraryInfo] = useState<LibraryInfo | null>(null);
  const [storageLibraryParent, setStorageLibraryParent] = useState("");
  const [storageDatabaseParent, setStorageDatabaseParent] = useState("");
  const [storageMigrating, setStorageMigrating] = useState(false);
  const [storageRestartRequired, setStorageRestartRequired] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [hasMore, setHasMore] = useState(false);
  const [importing, setImporting] = useState(false);
  const [importMode, setImportMode] = useState<SourceMode>("managed");
  const [noteEditorOpen, setNoteEditorOpen] = useState(false);
  const [textAssetType, setTextAssetType] = useState<"note" | "prompt">("note");
  const [noteTitle, setNoteTitle] = useState("");
  const [noteContent, setNoteContent] = useState("");
  const [noteSaving, setNoteSaving] = useState(false);
  const [editingNoteId, setEditingNoteId] = useState<string | null>(null);
  const [editingNoteTitle, setEditingNoteTitle] = useState("");
  const [editingNoteContent, setEditingNoteContent] = useState("");
  const [editingNoteOriginal, setEditingNoteOriginal] = useState("");
  const [editingNoteBusy, setEditingNoteBusy] = useState(false);
  const [discardEditorTarget, setDiscardEditorTarget] = useState<"create" | "edit" | null>(null);
  const [lastImportResult, setLastImportResult] = useState<ImportBatchResult | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [draftTitle, setDraftTitle] = useState("");
  const [draftSummary, setDraftSummary] = useState("");
  const [draftTags, setDraftTags] = useState("");
  const [draftStatus, setDraftStatus] = useState<DocumentStatus>("inbox");
  const [draftContentRole, setDraftContentRole] = useState<ContentRole>("other");
  const [draftCategoryIds, setDraftCategoryIds] = useState<string[]>([]);
  const [draftPrimaryCategoryId, setDraftPrimaryCategoryId] = useState<string | null>(null);
  const [suggestion, setSuggestion] = useState<ClassificationSuggestion | null>(null);
  const [suggesting, setSuggesting] = useState(false);
  const [selectedDocumentIds, setSelectedDocumentIds] = useState<Set<string>>(new Set());
  const [batchCategoryId, setBatchCategoryId] = useState("");
  const [batchContentRole, setBatchContentRole] = useState<ContentRole | "">("");
  const [batchMarkReady, setBatchMarkReady] = useState(false);
  const [batchSaving, setBatchSaving] = useState(false);
  const [backups, setBackups] = useState<BackupInfo[]>([]);
  const [autoBackupSettings, setAutoBackupSettings] = useState<AutoBackupSettings>({ frequency: "off", lastBackupAt: null });
  const [autoBackupBusy, setAutoBackupBusy] = useState(false);
  const [operationLogs, setOperationLogs] = useState<OperationLogItem[]>([]);
  const [relatedDocuments, setRelatedDocuments] = useState<DocumentItem[]>([]);
  const [relatedLoading, setRelatedLoading] = useState(false);
  const [backupBusy, setBackupBusy] = useState(false);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateMessage, setUpdateMessage] = useState("");
  const [recoveryBusy, setRecoveryBusy] = useState(false);
  const [recoverySnapshot, setRecoverySnapshot] = useState<RecoverySnapshot | null>(null);
  const recoveryLock = useRef(false);
  const [backupConfirmOpen, setBackupConfirmOpen] = useState(false);
  const [backupPreviewing, setBackupPreviewing] = useState<string | null>(null);
  const [checkingFiles, setCheckingFiles] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshingAll, setRefreshingAll] = useState(false);
  const [relinking, setRelinking] = useState(false);
  const [destructiveBusy, setDestructiveBusy] = useState(false);
  const [categoryDeleteOpen, setCategoryDeleteOpen] = useState(false);
  const [categoryDeleteStrategy, setCategoryDeleteStrategy] = useState<"detach" | "move">("detach");
  const [categoryDeleteTarget, setCategoryDeleteTarget] = useState("");
  const [dangerAction, setDangerAction] = useState<DangerAction | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const loadRequestRef = useRef(0);

  const availableCategories = useMemo(
    () => categories.filter((category) => showArchivedCategories || !category.isArchived),
    [categories, showArchivedCategories],
  );
  const editableCategories = useMemo(
    () => categories.filter((category) => !category.isArchived),
    [categories],
  );
  const orderedCategories = useMemo(() => orderCategoryTree(editableCategories), [editableCategories]);
  const displayCategoryTree = useMemo(
    () => orderCategoryTree(availableCategories, categoryQuery.trim() ? new Set<string>() : collapsedCategoryIds),
    [availableCategories, categoryQuery, collapsedCategoryIds],
  );
  const selectedCategoryPath = useMemo(
    () => buildCategoryPath(categories, selectedCategoryId),
    [categories, selectedCategoryId],
  );
  const recentCategories = useMemo(
    () => recentCategoryIds
      .map((publicId) => categories.find((category) => category.publicId === publicId))
      .filter((category): category is CategoryItem => category !== undefined && !category.isPinned && !category.isArchived)
      .slice(0, 3),
    [categories, recentCategoryIds],
  );
  const visibleCategories = useMemo(() => {
    const needle = categoryQuery.trim().toLocaleLowerCase();
    return needle
      ? displayCategoryTree.filter((item) => categoryPathLabel(categories, item.publicId).toLocaleLowerCase().includes(needle))
      : displayCategoryTree;
  }, [categoryQuery, categories, displayCategoryTree]);

  const selected = documents.find((item) => item.publicId === selectedId) ?? null;

  const load = useCallback(async () => {
    const requestId = ++loadRequestRef.current;
    setLoading(true);
    try {
      const pageLimit = activeView === "overview" ? 6 : activeView === "settings" ? 1 : 100;
      const [info, categoryItems, items] = await Promise.all([
        getLibraryInfo(),
        listCategories(),
        listDocuments({
          query,
          kind,
          status: activeView === "inbox" ? "inbox" : statusFilter === "all" ? undefined : statusFilter,
          categoryPublicId: activeView === "categories" ? selectedCategoryId ?? undefined : undefined,
          contentRole: contentRole === "all" ? undefined : contentRole,
          sourceMode: sourceModeFilter === "all" ? undefined : sourceModeFilter,
          sortBy,
          sortDirection,
          unclassified: unclassifiedOnly || undefined,
          trashed: activeView === "trash" || undefined,
          limit: pageLimit,
          offset: 0,
        }),
      ]);
      if (requestId !== loadRequestRef.current) return;
      setLibraryInfo(info);
      setCategories(categoryItems);
      setDocuments(items);
      setHasMore(activeView !== "overview" && activeView !== "settings" && items.length === pageLimit);
      setSelectedDocumentIds((current) => new Set([...current].filter((id) => items.some((item) => item.publicId === id))));
      setSelectedId((current) =>
        current && items.some((item) => item.publicId === current)
          ? current
          : items[0]?.publicId ?? null,
      );
    } catch (error) {
      if (requestId !== loadRequestRef.current) return;
      setToast(error instanceof Error ? error.message : "载入资料库失败");
    } finally {
      if (requestId === loadRequestRef.current) setLoading(false);
    }
  }, [activeView, contentRole, kind, query, selectedCategoryId, sortBy, sortDirection, sourceModeFilter, statusFilter, unclassifiedOnly]);

  async function loadMoreDocuments() {
    if (loadingMore || !hasMore) return;
    setLoadingMore(true);
    try {
      const items = await listDocuments({
        query,
        kind,
        status: activeView === "inbox" ? "inbox" : statusFilter === "all" ? undefined : statusFilter,
        categoryPublicId: activeView === "categories" ? selectedCategoryId ?? undefined : undefined,
        contentRole: contentRole === "all" ? undefined : contentRole,
        sourceMode: sourceModeFilter === "all" ? undefined : sourceModeFilter,
        sortBy,
        sortDirection,
        unclassified: unclassifiedOnly || undefined,
        trashed: activeView === "trash" || undefined,
        limit: 100,
        offset: documents.length,
      });
      setDocuments((current) => {
        const existing = new Set(current.map((item) => item.publicId));
        return [...current, ...items.filter((item) => !existing.has(item.publicId))];
      });
      setHasMore(items.length === 100);
    } catch (error) {
      setToast(error instanceof Error ? error.message : "加载更多资料失败");
    } finally {
      setLoadingMore(false);
    }
  }

  useEffect(() => {
    const timer = window.setTimeout(load, 180);
    return () => window.clearTimeout(timer);
  }, [load]);

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), 3600);
    return () => window.clearTimeout(timer);
  }, [toast]);

  useEffect(() => {
    if (!selected) return;
    setDraftTitle(selected.title);
    setDraftSummary(selected.summary);
    setDraftTags(selected.tags.join(", "));
    setDraftStatus(selected.status);
    setDraftContentRole(selected.contentRole);
    setDraftCategoryIds(selected.categories.map((category) => category.publicId));
    setDraftPrimaryCategoryId(
      selected.categories.find((category) => category.isPrimary)?.publicId
        ?? selected.categories[0]?.publicId
        ?? null,
    );
    setEditing(false);
  }, [selected?.publicId]);

  useEffect(() => {
    if (!selected || activeView === "trash") {
      setRelatedDocuments([]);
      setRelatedLoading(false);
      return;
    }
    let cancelled = false;
    setRelatedLoading(true);
    listRelatedDocuments(selected.publicId, 6)
      .then((items) => { if (!cancelled) setRelatedDocuments(items); })
      .catch(() => { if (!cancelled) setRelatedDocuments([]); })
      .finally(() => { if (!cancelled) setRelatedLoading(false); });
    return () => { cancelled = true; };
  }, [activeView, selected?.publicId, selected?.categories.map((item) => item.publicId).join("|"), selected?.tags.join("|")]);

  useEffect(() => {
    const category = categories.find((item) => item.publicId === selectedCategoryId);
    setCategoryEditName(category?.name ?? "");
    setCategoryEditParent(category?.parentPublicId ?? "");
    setCategoryDeleteOpen(false);
    setCategoryDeleteStrategy("detach");
    setCategoryDeleteTarget("");
  }, [categories, selectedCategoryId]);

  useEffect(() => {
    if (activeView !== "overview" && activeView !== "settings") return;
    Promise.all([listBackups(), listOperationLogs(activeView === "settings" ? 50 : 6)])
      .then(([backupItems, logs]) => { setBackups(backupItems); setOperationLogs(logs); })
      .catch(() => { setBackups([]); setOperationLogs([]); });
  }, [activeView]);

  useEffect(() => {
    if (!isDesktopRuntime()) return;
    getAutoBackupSettings()
      .then((settings) => {
        setAutoBackupSettings(settings);
        return checkAutoBackup();
      })
      .then((backup) => {
        if (!backup) return;
        setToast(`已按计划自动备份：${backup.fileName}`);
        return listBackups().then(setBackups);
      })
      .catch((error) => setToast(error instanceof Error ? error.message : "自动备份检查失败"));
  }, []);

  useEffect(() => {
    if (!selected || (activeView !== "inbox" && !editing)) {
      setSuggestion(null);
      return;
    }
    let cancelled = false;
    setSuggesting(true);
    suggestClassification(selected.publicId)
      .then((result) => { if (!cancelled) setSuggestion(result); })
      .catch(() => { if (!cancelled) setSuggestion(null); })
      .finally(() => { if (!cancelled) setSuggesting(false); });
    return () => { cancelled = true; };
  }, [activeView, editing, selected?.publicId]);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        searchRef.current?.focus();
      }
      if (event.key !== "Escape") return;

      if (discardEditorTarget) {
        setDiscardEditorTarget(null);
      } else if (dangerAction && !destructiveBusy) {
        setDangerAction(null);
      } else if (noteEditorOpen && !noteSaving) {
        requestCloseTextEditor("create");
      } else if (editingNoteId && !editingNoteBusy) {
        requestCloseTextEditor("edit");
      } else if (backupConfirmOpen && !backupBusy) {
        setBackupConfirmOpen(false);
      } else if (lastImportResult) {
        setLastImportResult(null);
      } else if (editing) {
        setEditing(false);
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    backupBusy,
    backupConfirmOpen,
    dangerAction,
    destructiveBusy,
    discardEditorTarget,
    editing,
    editingNoteBusy,
    editingNoteId,
    lastImportResult,
    noteEditorOpen,
    noteSaving,
  ]);

  async function handleImport(directory = false) {
    if (!isDesktopRuntime()) {
      setToast("这是界面预览模式；启动 Tauri 桌面版后即可选择本地文件。");
      return;
    }
    const picked = await open({ multiple: !directory, directory });
    if (!picked) return;
    const paths = Array.isArray(picked) ? picked : [picked];
    setImporting(true);
    try {
      const result: ImportBatchResult = await importPaths({ paths, mode: importMode });
      setLastImportResult(result);
      setToast(`已导入 ${result.imported} 项，重复 ${result.duplicates} 项，失败 ${result.failed} 项`);
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "导入失败");
    } finally {
      setImporting(false);
    }
  }

  async function handleCreateNote() {
    if (!noteTitle.trim()) return;
    setNoteSaving(true);
    try {
      const document = await createNote({ title: noteTitle, content: noteContent, assetType: textAssetType });
      setNoteEditorOpen(false);
      setNoteTitle("");
      setNoteContent("");
      setToast(textAssetType === "prompt" ? "Prompt 已保存到本地 Prompts 目录，并加入待整理" : "Markdown 笔记已保存到本地 Notes 目录，并加入待整理");
      selectView("inbox");
      setSelectedId(document.publicId);
    } catch (error) {
      setToast(error instanceof Error ? error.message : "新建笔记失败");
    } finally {
      setNoteSaving(false);
    }
  }

  async function handleOpenNoteEditor() {
    if (!selected) return;
    setEditingNoteBusy(true);
    try {
      const content = await getNoteContent(selected.publicId);
      setEditingNoteId(selected.publicId);
      setEditingNoteTitle(selected.title);
      setEditingNoteContent(content);
      setEditingNoteOriginal(content);
    } catch (error) {
      setToast(error instanceof Error ? error.message : "读取笔记正文失败");
    } finally {
      setEditingNoteBusy(false);
    }
  }

  async function handleUpdateNoteContent() {
    if (!editingNoteId) return;
    setEditingNoteBusy(true);
    try {
      await updateNoteContent(editingNoteId, editingNoteContent);
      setEditingNoteId(null);
      setEditingNoteOriginal("");
      setToast("正文和全文索引已更新");
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "保存笔记正文失败");
    } finally {
      setEditingNoteBusy(false);
    }
  }

  function requestCloseTextEditor(target: "create" | "edit") {
    const hasChanges = target === "create"
      ? Boolean(noteTitle.trim() || noteContent.trim())
      : editingNoteContent !== editingNoteOriginal;
    if (hasChanges) {
      setDiscardEditorTarget(target);
      return;
    }
    if (target === "create") setNoteEditorOpen(false);
    else setEditingNoteId(null);
  }

  function confirmDiscardEditorChanges() {
    if (discardEditorTarget === "create") {
      setNoteEditorOpen(false);
      setNoteTitle("");
      setNoteContent("");
    } else if (discardEditorTarget === "edit") {
      setEditingNoteId(null);
      setEditingNoteContent("");
      setEditingNoteOriginal("");
    }
    setDiscardEditorTarget(null);
  }

  function selectView(view: View) {
    loadRequestRef.current += 1;
    setLoading(true);
    setActiveView(view);
    setKind("all");
    setContentRole("all");
    setStatusFilter("all");
    setSourceModeFilter("all");
    setUnclassifiedOnly(false);
    setSelectedDocumentIds(new Set());
    setDocuments([]);
    setSelectedId(null);
    if (view !== "categories") setSelectedCategoryId(null);
    setSidebarOpen(false);
  }

  function selectCategory(publicId: string | null) {
    loadRequestRef.current += 1;
    setLoading(true);
    setActiveView("categories");
    setSelectedCategoryId(publicId);
    setDocuments([]);
    setSelectedId(null);
    if (publicId) {
      setRecentCategoryIds((current) => {
        const next = [publicId, ...current.filter((item) => item !== publicId)].slice(0, 3);
        try {
          window.localStorage.setItem("pkb-recent-categories", JSON.stringify(next));
        } catch {
          // The in-memory list still works if local storage is unavailable.
        }
        return next;
      });
    }
    setKind("all");
    setContentRole("all");
    setSidebarOpen(false);
  }

  function openRelatedDocument(document: DocumentItem) {
    selectView("library");
    setQuery(document.title);
    setSelectedId(document.publicId);
  }

  async function handleSaveDocument(statusOverride?: DocumentStatus) {
    if (!selected) return;
    if (statusOverride === "ready" && draftCategoryIds.length === 0) {
      setToast("完成整理前请至少选择一个领域分类。");
      return;
    }
    setSaving(true);
    try {
      await updateDocument({
        publicId: selected.publicId,
        title: draftTitle,
        summary: draftSummary,
        status: statusOverride ?? draftStatus,
        contentRole: draftContentRole,
        tags: draftTags.split(/[,，]/).map((tag) => tag.trim()).filter(Boolean),
        categoryPublicIds: draftCategoryIds,
        primaryCategoryPublicId: draftPrimaryCategoryId,
      });
      setToast(statusOverride === "ready" ? "已完成整理，正在打开下一项" : "资料信息已保存");
      setEditing(false);
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "保存资料失败");
    } finally {
      setSaving(false);
    }
  }

  async function handleCreateCategory() {
    if (!newCategoryName.trim()) return;
    try {
      const created = await createCategory({
        name: newCategoryName,
        parentPublicId: newCategoryParent || null,
      });
      setNewCategoryName("");
      setToast(`已创建分类“${created.name}”`);
      setSelectedCategoryId(created.publicId);
      setActiveView("categories");
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "创建分类失败");
    }
  }

  async function handleTogglePinned(category: CategoryItem) {
    try {
      await updateCategory({
        publicId: category.publicId,
        name: category.name,
        parentPublicId: category.parentPublicId ?? null,
        isPinned: !category.isPinned,
        isArchived: category.isArchived,
      });
      setToast(category.isPinned ? "已取消置顶" : "已置顶分类");
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "更新分类失败");
    }
  }

  function toggleCategoryCollapsed(publicId: string) {
    setCollapsedCategoryIds((current) => {
      const next = new Set(current);
      if (next.has(publicId)) next.delete(publicId);
      else next.add(publicId);
      return next;
    });
  }

  async function handleUpdateSelectedCategory(archive?: boolean) {
    const category = categories.find((item) => item.publicId === selectedCategoryId);
    if (!category || !categoryEditName.trim()) return;
    try {
      const isArchived = archive ?? category.isArchived;
      await updateCategory({
        publicId: category.publicId,
        name: categoryEditName,
        parentPublicId: categoryEditParent || null,
        isPinned: isArchived ? false : category.isPinned,
        isArchived,
      });
      setToast(isArchived ? "分类已归档，资料不会被删除" : "分类信息已更新");
      if (isArchived && !showArchivedCategories) setSelectedCategoryId(null);
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "更新分类失败");
    }
  }

  function handleDeleteSelectedCategory() {
    const category = categories.find((item) => item.publicId === selectedCategoryId);
    if (!category) return;
    if (categoryDeleteStrategy === "move" && !categoryDeleteTarget) {
      setToast("请选择接收资料和子分类的目标分类");
      return;
    }
    const action = categoryDeleteStrategy === "move"
      ? "资料关系和子分类将移动到目标分类"
      : "资料会保留，子分类将提升到上一级";
    setDangerAction({
      kind: "delete-category",
      publicId: category.publicId,
      name: category.name,
      strategy: categoryDeleteStrategy,
      targetPublicId: categoryDeleteStrategy === "move" ? categoryDeleteTarget : null,
      explanation: action,
    });
  }

  function handleTrashDocument() {
    if (!selected) return;
    setDangerAction({ kind: "trash-document", publicId: selected.publicId, title: selected.title, sourceMode: selected.sourceMode });
  }

  async function handleRestoreDocument() {
    if (!selected) return;
    setDestructiveBusy(true);
    try {
      await restoreDocument(selected.publicId);
      setToast("资料已从回收站恢复");
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "恢复资料失败");
    } finally {
      setDestructiveBusy(false);
    }
  }

  function handlePermanentDeleteDocument() {
    if (!selected) return;
    setDangerAction({ kind: "permanent-delete", publicId: selected.publicId, title: selected.title, sourceMode: selected.sourceMode });
  }

  async function executeDangerAction() {
    if (!dangerAction) return;
    const action = dangerAction;
    setDangerAction(null);
    setDestructiveBusy(true);
    try {
      if (action.kind === "delete-category") {
        const result = await deleteCategory({ publicId: action.publicId, strategy: action.strategy, targetPublicId: action.targetPublicId });
        setRecentCategoryIds((current) => current.filter((id) => id !== action.publicId));
        setSelectedCategoryId(null);
        setCategoryDeleteOpen(false);
        setToast(`分类已删除；处理 ${result.affectedDocuments} 项资料关系、${result.movedChildren} 个子分类`);
      } else if (action.kind === "trash-document") {
        await trashDocument(action.publicId);
        setToast("资料已移入回收站");
      } else if (action.kind === "batch-trash") {
        const results = await Promise.allSettled(action.publicIds.map((publicId) => trashDocument(publicId)));
        const succeeded = results.filter((result) => result.status === "fulfilled").length;
        const failed = results.length - succeeded;
        setSelectedDocumentIds(new Set());
        setToast(`已将 ${succeeded} 项移入回收站${failed ? `，失败 ${failed} 项` : ""}`);
      } else if (action.kind === "permanent-delete") {
        await permanentlyDeleteDocument(action.publicId);
        setToast(action.sourceMode === "managed" ? "托管资料已永久删除" : "知识库记录已永久删除，原文件保持不变");
      } else if (action.kind === "batch-permanent-delete") {
        const results = await Promise.allSettled(action.publicIds.map((publicId) => permanentlyDeleteDocument(publicId)));
        const succeeded = results.filter((result) => result.status === "fulfilled").length;
        const failed = results.length - succeeded;
        setSelectedDocumentIds(new Set());
        setToast(`已永久删除 ${succeeded} 项${failed ? `，失败 ${failed} 项` : ""}`);
      } else if (action.kind === "delete-backup") {
        await deleteBackup(action.backup.fileName);
        setBackups(await listBackups());
        setToast(`已删除数据库备份：${action.backup.fileName}`);
      } else {
        setBackupBusy(true);
        await restoreBackup(action.backup.fileName);
        setToast("备份已恢复；恢复前的数据库已自动保存为安全备份");
        setBackups(await listBackups());
      }
      await load();
      if (activeView === "overview" || activeView === "settings") {
        setOperationLogs(await listOperationLogs(activeView === "settings" ? 50 : 6));
      }
    } catch (error) {
      setToast(error instanceof Error ? error.message : "操作失败");
    } finally {
      setDestructiveBusy(false);
      setBackupBusy(false);
    }
  }

  async function handleBatchRestoreDocuments() {
    const publicIds = [...selectedDocumentIds];
    if (publicIds.length === 0) return;
    setDestructiveBusy(true);
    try {
      const results = await Promise.allSettled(publicIds.map((publicId) => restoreDocument(publicId)));
      const succeeded = results.filter((result) => result.status === "fulfilled").length;
      const failed = results.length - succeeded;
      setSelectedDocumentIds(new Set());
      setToast(`已恢复 ${succeeded} 项${failed ? `，失败 ${failed} 项` : ""}`);
      await load();
    } finally {
      setDestructiveBusy(false);
    }
  }

  function requestBatchPermanentDelete() {
    const selectedItems = documents.filter((item) => selectedDocumentIds.has(item.publicId));
    if (selectedItems.length === 0) return;
    setDangerAction({
      kind: "batch-permanent-delete",
      publicIds: selectedItems.map((item) => item.publicId),
      count: selectedItems.length,
      managedCount: selectedItems.filter((item) => item.sourceMode === "managed").length,
    });
  }

  function requestBatchTrash() {
    const selectedItems = documents.filter((item) => selectedDocumentIds.has(item.publicId));
    if (selectedItems.length === 0) return;
    setDangerAction({
      kind: "batch-trash",
      publicIds: selectedItems.map((item) => item.publicId),
      count: selectedItems.length,
      managedCount: selectedItems.filter((item) => item.sourceMode === "managed").length,
    });
  }

  function toggleSelectAllVisible() {
    const visibleIds = documents.map((item) => item.publicId);
    const allSelected = visibleIds.length > 0 && visibleIds.every((id) => selectedDocumentIds.has(id));
    setSelectedDocumentIds((current) => {
      const next = new Set(current);
      for (const id of visibleIds) {
        if (allSelected) next.delete(id);
        else next.add(id);
      }
      return next;
    });
  }

  function applySuggestion() {
    if (!suggestion) return;
    if (suggestion.contentRole) setDraftContentRole(suggestion.contentRole);
    const suggestedIds = suggestion.categories.map((category) => category.publicId);
    setDraftCategoryIds((current) => [...new Set([...current, ...suggestedIds])]);
    if (!draftPrimaryCategoryId && suggestedIds[0]) setDraftPrimaryCategoryId(suggestedIds[0]);
    const currentTags = draftTags.split(/[,，]/).map((tag) => tag.trim()).filter(Boolean);
    setDraftTags([...new Set([...currentTags, ...suggestion.tags])].join(", "));
    setToast("建议已填入表单，请确认后保存");
  }

  function toggleDocumentSelection(publicId: string) {
    setSelectedDocumentIds((current) => {
      const next = new Set(current);
      if (next.has(publicId)) next.delete(publicId);
      else next.add(publicId);
      return next;
    });
  }

  async function handleBatchClassify() {
    if (!batchCategoryId || selectedDocumentIds.size === 0) return;
    setBatchSaving(true);
    try {
      const result = await batchClassify({
        publicIds: [...selectedDocumentIds],
        categoryPublicId: batchCategoryId,
        contentRole: batchContentRole || null,
        markReady: batchMarkReady,
      });
      setToast(`已批量更新 ${result.updated} 项资料`);
      setSelectedDocumentIds(new Set());
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "批量归类失败");
    } finally {
      setBatchSaving(false);
    }
  }

  async function handleCheckFiles(publicIds?: string[]) {
    setCheckingFiles(true);
    try {
      const result = await checkDocumentAvailability({ publicIds: publicIds ?? null });
      setToast(`已检查 ${result.checked} 项：缺失 ${result.missing} 项，恢复 ${result.restored} 项`);
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "文件检查失败");
    } finally {
      setCheckingFiles(false);
    }
  }

  async function handleRefreshDocument() {
    if (!selected) return;
    setRefreshing(true);
    try {
      await refreshDocument(selected.publicId);
      setToast("正文和全文索引已刷新");
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "刷新索引失败");
    } finally {
      setRefreshing(false);
    }
  }

  async function handleRefreshAllDocuments() {
    setRefreshingAll(true);
    try {
      const result = await refreshAllDocuments();
      setToast(`索引维护完成：成功 ${result.refreshed}/${result.total}，缺失 ${result.missing}，失败 ${result.failed}`);
      await load();
      setOperationLogs(await listOperationLogs(activeView === "settings" ? 50 : 6));
    } catch (error) {
      setToast(error instanceof Error ? error.message : "刷新全部索引失败");
    } finally {
      setRefreshingAll(false);
    }
  }

  async function handleRelinkReference() {
    if (!selected || selected.sourceMode !== "reference") return;
    const picked = await open({ multiple: false, directory: false, title: "选择移动后的原文件" });
    if (!picked) return;
    const newPath = Array.isArray(picked) ? picked[0] : picked;
    if (!newPath) return;
    setRelinking(true);
    try {
      await relinkReferenceDocument(selected.publicId, newPath);
      setToast("引用文件已重新定位，元数据和全文索引已刷新");
      await load();
    } catch (error) {
      setToast(error instanceof Error ? error.message : "重新定位引用文件失败");
    } finally {
      setRelinking(false);
    }
  }

  async function chooseStorageParent(target: "library" | "database") {
    const picked = await open({
      multiple: false,
      directory: true,
      title: target === "library" ? "选择知识库资料的上级文件夹" : "选择数据库的上级文件夹",
    });
    if (!picked) return;
    const path = Array.isArray(picked) ? picked[0] : picked;
    if (!path) return;
    if (target === "library") setStorageLibraryParent(path);
    else setStorageDatabaseParent(path);
  }

  async function handleRelocateStorage() {
    if (!storageLibraryParent || !storageDatabaseParent) return;
    setStorageMigrating(true);
    try {
      const result = await relocateStorage({
        libraryParent: storageLibraryParent,
        databaseParent: storageDatabaseParent,
      });
      setStorageRestartRequired(result.restartRequired);
      setToast("数据已安全复制到新位置；关闭并重新打开软件后生效，旧数据仍保留。 ");
    } catch (error) {
      setToast(error instanceof Error ? error.message : "迁移存储位置失败");
    } finally {
      setStorageMigrating(false);
    }
  }

  function maintenanceError(error: unknown): string {
    if (error && typeof error === "object" && "message" in error) return String(error.message);
    return String(error);
  }

  async function handleCheckUpdates() {
    setUpdateBusy(true);
    setUpdateInfo(null);
    setUpdateMessage("正在连接 GitHub…");
    try {
      const result = await checkForUpdates();
      setUpdateInfo(result);
      setUpdateMessage(result.updateAvailable ? `发现新版本 v${result.latestVersion}` : `当前 v${result.currentVersion} 已是最新或更新版本。`);
    } catch (error) { setUpdateMessage(maintenanceError(error)); }
    finally { setUpdateBusy(false); }
  }

  async function handleRecoverySnapshot(downloadVersion?: string) {
    if (recoveryLock.current) return;
    if (downloadVersion && ((editingNoteId && editingNoteContent !== editingNoteOriginal) || (noteEditorOpen && (noteTitle.trim() || noteContent.trim())))) {
      setToast("请先保存或关闭正在编辑的笔记，再备份并下载更新。");
      return;
    }
    recoveryLock.current = true;
    setRecoveryBusy(true);
    try {
      const snapshot = await createRecoverySnapshot();
      setRecoverySnapshot(snapshot);
      setToast(`恢复副本已校验保存，包含 ${snapshot.files} 个托管文件。`);
      if (downloadVersion) await openUpdateDownload(downloadVersion);
    } catch (error) { setToast(maintenanceError(error)); }
    finally { recoveryLock.current = false; setRecoveryBusy(false); }
  }

  async function handleCreateBackup() {
    setBackupConfirmOpen(false);
    setBackupBusy(true);
    try {
      const backup = await createBackup();
      setToast(`已创建本地备份：${backup.fileName}；仅保留最近 15 份`);
      setBackups(await listBackups());
      setOperationLogs(await listOperationLogs(activeView === "settings" ? 50 : 6));
    } catch (error) {
      setToast(error instanceof Error ? error.message : "创建备份失败");
    } finally {
      setBackupBusy(false);
    }
  }

  async function handleRestoreBackup(backup: BackupInfo) {
    setBackupPreviewing(backup.fileName);
    try {
      const preview = await previewBackupRestore(backup.fileName);
      setDangerAction({ kind: "restore-backup", backup, preview });
    } catch (error) {
      setToast(error instanceof Error ? error.message : "备份预检失败，未执行恢复");
    } finally {
      setBackupPreviewing(null);
    }
  }

  async function handleAutoBackupFrequency(frequency: AutoBackupSettings["frequency"]) {
    setAutoBackupBusy(true);
    try {
      const settings = await updateAutoBackupSettings(frequency);
      setAutoBackupSettings(settings);
      if (frequency === "off") {
        setToast("自动数据库备份已关闭；手动备份仍可使用");
        return;
      }
      const backup = await checkAutoBackup();
      const refreshed = await getAutoBackupSettings();
      setAutoBackupSettings(refreshed);
      if (backup) {
        setBackups(await listBackups());
        setToast(`自动备份已启用，并创建首份备份：${backup.fileName}`);
      } else {
        setToast(frequency === "daily" ? "已设为每天自动备份" : "已设为每周自动备份");
      }
    } catch (error) {
      setToast(error instanceof Error ? error.message : "自动备份设置失败");
    } finally {
      setAutoBackupBusy(false);
    }
  }

  function toggleDraftCategory(publicId: string) {
    setDraftCategoryIds((current) => {
      if (current.includes(publicId)) {
        const next = current.filter((id) => id !== publicId);
        if (draftPrimaryCategoryId === publicId) setDraftPrimaryCategoryId(next[0] ?? null);
        return next;
      }
      const next = [...current, publicId];
      if (!draftPrimaryCategoryId) setDraftPrimaryCategoryId(publicId);
      return next;
    });
  }

  return (
    <div className="app-shell">
      <aside className={`sidebar ${sidebarOpen ? "sidebar-open" : ""}`}>
        <div className="brand">
          <div className="brand-mark"><span>P</span></div>
          <div>
            <strong>PKB</strong>
            <small>Personal knowledge</small>
          </div>
        </div>

        <nav className="main-nav" aria-label="主导航">
          <div className="nav-section-label">工作区</div>
          {navItems.filter((item) => item.id !== "categories").map((item) => (
            <button
              key={item.id}
              className={activeView === item.id ? "nav-item active" : "nav-item"}
              onClick={() => selectView(item.id)}
            >
              <span className="nav-glyph">{item.glyph}</span>
              <span>{item.label}</span>
              {item.id === "inbox" && Boolean(libraryInfo?.inboxDocuments) && (
                <span className="nav-count">{libraryInfo?.inboxDocuments}</span>
              )}
              {item.id === "trash" && Boolean(libraryInfo?.trashedDocuments) && (
                <span className="nav-count">{libraryInfo?.trashedDocuments}</span>
              )}
            </button>
          ))}

          <div className="nav-section-label nav-spacer">分类</div>
          <button
            className={activeView === "categories" && !selectedCategoryId ? "nav-item active" : "nav-item"}
            onClick={() => selectCategory(null)}
          >
            <span className="nav-glyph">◇</span>
            <span>全部分类</span>
          </button>
          {categories.filter((item) => item.isPinned && !item.isArchived).slice(0, 5).map((category) => (
            <button
              key={category.publicId}
              className={selectedCategoryId === category.publicId ? "nav-item active" : "nav-item"}
              onClick={() => selectCategory(category.publicId)}
            >
              <span className="nav-glyph">⌁</span>
              <span className="nav-category-name">{category.name}</span>
              <span className="nav-category-count">{category.documentCount}</span>
            </button>
          ))}
          {recentCategories.length > 0 && (
            <div className="nav-section-label nav-recent-label">最近使用</div>
          )}
          {recentCategories.map((category) => (
            <button
              key={`recent-${category.publicId}`}
              className={selectedCategoryId === category.publicId ? "nav-item active" : "nav-item"}
              onClick={() => selectCategory(category.publicId)}
            >
              <span className="nav-glyph">↻</span>
              <span className="nav-category-name">{category.name}</span>
              <span className="nav-category-count">{category.documentCount}</span>
            </button>
          ))}
        </nav>

        <div className="sidebar-footer">
          <div className="storage-row">
            <span>本地资料</span>
            <span>{formatBytes(libraryInfo?.totalBytes ?? 0)}</span>
          </div>
          <div className="storage-track"><span style={{ width: "28%" }} /></div>
          <button
            className="settings-button"
            onClick={() => selectView("settings")}
          ><span>⚙</span> 数据位置</button>
        </div>
      </aside>

      {sidebarOpen && <button className="sidebar-scrim" onClick={() => setSidebarOpen(false)} />}

      <main className="main-area">
        <header className="topbar">
          <button className="mobile-menu" onClick={() => setSidebarOpen(true)} aria-label="打开导航">☰</button>
          <div className="search-box">
            <span className="search-icon">⌕</span>
            <input
              ref={searchRef}
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                if (activeView === "overview" && event.target.value) setActiveView("library");
              }}
              placeholder="搜索标题、内容、标签或文件名…"
              aria-label="搜索知识库"
            />
            <kbd>Ctrl K</kbd>
          </div>
          <div className="top-actions">
            <select
              className="mode-select"
              value={importMode}
              onChange={(event) => setImportMode(event.target.value as SourceMode)}
              aria-label="导入模式"
            >
              <option value="managed">复制到知识库</option>
              <option value="reference">引用原文件</option>
            </select>
            <button
              className="folder-import-button"
              onClick={() => handleImport(true)}
              disabled={importing}
              title="递归导入文件夹（最多 5000 个文件）"
            >文件夹</button>
            <button className="note-create-button" onClick={() => { setTextAssetType("note"); setNoteEditorOpen(true); }} disabled={!isDesktopRuntime()}>新建笔记</button>
            <button className="note-create-button prompt-create-button" onClick={() => { setTextAssetType("prompt"); setNoteEditorOpen(true); }} disabled={!isDesktopRuntime()}>新建 Prompt</button>
            <button className="import-button" onClick={() => handleImport(false)} disabled={importing}>
              <span>＋</span>{importing ? "导入中…" : "导入资料"}
            </button>
          </div>
        </header>

        <section className="content-header">
          <div>
            <div className="eyebrow">LOCAL KNOWLEDGE</div>
            <h1>{activeView === "categories"
              ? selectedCategoryId
                ? categories.find((item) => item.publicId === selectedCategoryId)?.name ?? "分类"
                : "全部分类"
              : navItems.find((item) => item.id === activeView)?.label}</h1>
            {activeView === "categories" && selectedCategoryPath.length > 0 && (
              <div className="category-breadcrumb" aria-label="分类路径">
                <button onClick={() => selectCategory(null)}>全部分类</button>
                {selectedCategoryPath.map((category) => (
                  <span key={category.publicId}>
                    <i>/</i>
                    <button onClick={() => selectCategory(category.publicId)}>{category.name}</button>
                  </span>
                ))}
              </div>
            )}
            {(query || activeView !== "overview") && <p>{query
              ? `正在搜索“${query}” · 标题和文件名优先，所选排序用于相关度相同的结果`
              : activeView === "library"
                  ? "浏览、筛选、排序和批量管理全部资料。"
                  : activeView === "inbox"
                    ? "为新资料补充分类和角色，完成后自动进入下一项。"
                    : activeView === "trash"
                      ? "恢复误删资料，或永久清理知识库中的内容。"
                    : activeView === "settings"
                      ? "查看本地数据位置，创建、恢复和管理数据库备份。"
              : activeView === "categories"
                ? "按领域组织资料，再用内容角色和文件格式精确筛选。"
                : "把散落的资料变成随时能找回的知识。"}</p>}
          </div>
          <div className="summary-cards">
            <div className="summary-card">
              <span>资料</span><strong>{libraryInfo?.totalDocuments ?? 0}</strong>
            </div>
            <div className="summary-card accent">
              <span>已索引</span><strong>{libraryInfo?.indexedDocuments ?? 0}</strong>
            </div>
            <div className="summary-card warm">
              <span>待整理</span><strong>{libraryInfo?.inboxDocuments ?? 0}</strong>
            </div>
          </div>
        </section>

        {activeView === "overview" ? (
          <section className="overview-dashboard">
            <div className="overview-grid">
              <button className="overview-card" onClick={() => selectView("library")}>
                <span>全部资料</span><strong>{libraryInfo?.totalDocuments ?? 0}</strong><small>进入资料库管理全部内容</small>
              </button>
              <button className="overview-card warm" onClick={() => selectView("inbox")}>
                <span>等待整理</span><strong>{libraryInfo?.inboxDocuments ?? 0}</strong><small>补充分类、角色和标签</small>
              </button>
              <button className="overview-card" onClick={() => { selectView("library"); setStatusFilter("missing"); }}>
                <span>文件缺失</span><strong>{libraryInfo?.missingDocuments ?? 0}</strong><small>检查被移动的引用文件</small>
              </button>
              <button className="overview-card" onClick={() => { selectView("library"); setUnclassifiedOnly(true); }}>
                <span>尚未分类</span><strong>{libraryInfo?.unclassifiedDocuments ?? 0}</strong><small>完善知识结构</small>
              </button>
            </div>

            <div className="overview-columns">
              <section className="overview-panel recent-panel">
                <div className="panel-heading">
                  <div><strong>最近导入</strong><span>最新 {documents.length} 项</span></div>
                  <button onClick={() => selectView("library")}>查看全部</button>
                </div>
                <div className="recent-list">
                  {documents.length === 0 ? <p className="panel-empty">还没有导入资料。</p> : documents.map((item) => (
                    <button key={item.publicId} onClick={() => { selectView("library"); setSelectedId(item.publicId); }}>
                      <span className={`file-badge kind-${item.kind}`}>{fileGlyphs[item.kind]}</span>
                      <span><strong>{item.title}</strong><small>{relativeDate(item.importedAt)} · {roleLabel(item.contentRole)}</small></span>
                      <i className={`status-dot ${item.status}`} />
                    </button>
                  ))}
                </div>
              </section>

              <section className="overview-panel category-overview">
                <div className="panel-heading">
                  <div><strong>分类分布</strong><span>资料最多的领域</span></div>
                  <button onClick={() => selectCategory(null)}>管理分类</button>
                </div>
                <div className="category-bars">
                  {categories.filter((item) => !item.parentPublicId && !item.isArchived).slice(0, 6).map((category) => (
                    <button key={category.publicId} onClick={() => selectCategory(category.publicId)}>
                      <span>{category.name}</span>
                      <i><b style={{ width: `${Math.min(100, category.documentCount / Math.max(1, libraryInfo?.totalDocuments ?? 1) * 100)}%` }} /></i>
                      <strong>{category.documentCount}</strong>
                    </button>
                  ))}
                </div>
              </section>

              <section className="overview-panel health-panel">
                <div className="panel-heading"><div><strong>本地数据健康</strong></div></div>
                <div className="health-actions">
                  <button onClick={() => handleCheckFiles()} disabled={checkingFiles}>
                    <strong>{checkingFiles ? "检查中…" : "检查全部文件"}</strong>
                  </button>
                  <button onClick={handleRefreshAllDocuments} disabled={refreshingAll || !isDesktopRuntime()}>
                    <strong>{refreshingAll ? "刷新中…" : "刷新全部索引"}</strong><span>重新读取正文、哈希和修改时间</span>
                  </button>
                  <button onClick={() => setBackupConfirmOpen(true)} disabled={backupBusy || !isDesktopRuntime()}>
                    <strong>{backupBusy ? "处理中…" : "立即备份数据库"}</strong><span>最多保留最近 15 份</span>
                  </button>
                </div>
              </section>

              <section className="overview-panel backup-panel">
                <div className="panel-heading"><div><strong>本地备份</strong><span>恢复前自动备份，超出 15 份清理最旧项</span></div></div>
                <div className="backup-list">
                  {backups.length === 0 ? <p className="panel-empty">尚未创建数据库备份。</p> : backups.slice(0, 4).map((backup) => (
                    <div key={backup.fileName}>
                      <span><strong>{backup.fileName}</strong><small>{relativeDate(backup.createdAt)} · {formatBytes(backup.sizeBytes)}</small></span>
                      <button onClick={() => handleRestoreBackup(backup)} disabled={backupBusy || backupPreviewing !== null}>
                        {backupPreviewing === backup.fileName ? "预检中…" : "恢复"}
                      </button>
                    </div>
                  ))}
                </div>
              </section>

              <section className="overview-panel operation-panel">
                <div className="panel-heading"><div><strong>最近操作</strong><span>删除、恢复与数据库备份记录</span></div></div>
                <div className="operation-list">
                  {operationLogs.length === 0 ? <p className="panel-empty">还没有需要追踪的操作。</p> : operationLogs.map((item) => (
                    <div key={item.publicId}>
                      <i className={`operation-icon operation-${item.action}`}>{item.action.includes("backup") ? "DB" : item.action.includes("restore") ? "↶" : "!"}</i>
                      <span><strong>{item.summary}</strong><small>{relativeDate(item.createdAt)} · {new Date(item.createdAt).toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" })}</small></span>
                    </div>
                  ))}
                </div>
              </section>
            </div>
          </section>
        ) : activeView === "settings" ? (
          <section className="settings-page">
            <section className="settings-card update-recovery-card">
              <div className="settings-card-head"><div><strong>软件更新与资料找回</strong><span>当前版本 v{updateInfo?.currentVersion ?? "1.0.0"} · 手动检查 GitHub 发布</span></div></div>
              <div className="maintenance-actions">
                <button className="save-button" onClick={handleCheckUpdates} disabled={updateBusy || recoveryBusy || !isDesktopRuntime()}>{updateBusy ? "检查中…" : "检查更新"}</button>
                <button onClick={() => handleRecoverySnapshot()} disabled={recoveryBusy || storageMigrating || !isDesktopRuntime()}>{recoveryBusy ? "正在复制并校验，请稍候…" : "创建资料恢复副本"}</button>
                <button onClick={() => openRecoveryFolder().catch((error) => setToast(maintenanceError(error)))} disabled={!isDesktopRuntime()}>打开恢复目录</button>
                {updateInfo?.updateAvailable && <button className="save-button" onClick={() => handleRecoverySnapshot(updateInfo.latestVersion)} disabled={recoveryBusy || storageMigrating}>备份资料并前往下载</button>}
              </div>
              <p role="status" aria-live="polite">{updateMessage}</p>
              <p>更新前先保存正在编辑的笔记。恢复副本包含索引数据库、笔记、Prompt、托管资料及回收站，保存于知识库 Exports/Recovery，保留恢复说明，不自动清理。引用模式的外部原文件需另行备份。</p>
              {recoverySnapshot && <p className="recovery-location">最近副本：{recoverySnapshot.path}（{recoverySnapshot.files} 个文件）</p>}
              <p>找回误删资料请打开左侧“回收站”；找回分类、标签和记录可使用下方数据库备份的“恢复”。请将恢复副本定期复制到另一块磁盘。</p>
            </section>
            <div className="settings-grid">
              <section className="settings-card data-location-card">
                <div className="settings-card-head"><div><strong>本地数据位置</strong><span>资料文件和索引数据库彼此独立</span></div><i>LOCAL</i></div>
                <dl>
                  <div><dt>资料目录</dt><dd title={libraryInfo?.libraryPath}>{libraryInfo?.libraryPath ?? "正在读取…"}</dd></div>
                  <div><dt>索引数据库</dt><dd title={libraryInfo?.databasePath}>{libraryInfo?.databasePath ?? "正在读取…"}</dd></div>
                  <div><dt>资料文件大小</dt><dd>{formatBytes(libraryInfo?.totalBytes ?? 0)}</dd></div>
                </dl>
                <div className="storage-location-controls">
                  <div>
                    <span><strong>新的知识库上级目录</strong><small title={storageLibraryParent}>{storageLibraryParent || "尚未选择"}</small></span>
                    <button onClick={() => chooseStorageParent("library")} disabled={storageMigrating}>选择目录</button>
                  </div>
                  <div>
                    <span><strong>新的数据库上级目录</strong><small title={storageDatabaseParent}>{storageDatabaseParent || "尚未选择"}</small></span>
                    <button onClick={() => chooseStorageParent("database")} disabled={storageMigrating}>选择目录</button>
                  </div>
                  <button className="save-button storage-migrate-button" onClick={handleRelocateStorage} disabled={storageMigrating || !storageLibraryParent || !storageDatabaseParent || storageRestartRequired}>
                    {storageMigrating ? "正在复制和校验…" : storageRestartRequired ? "迁移完成，请重启软件" : "复制数据并切换位置"}
                  </button>
                  <small className="storage-safety-note">新位置分别创建 PersonalKnowledgeBase 和 PersonalKnowledgeBaseDatabase；迁移不会删除旧目录，重启软件后生效。</small>
                </div>
              </section>

              <section className="settings-card retention-card">
                <div className="settings-card-head"><div><strong>备份保留策略</strong><span>本地自动清理已启用</span></div><i>{backups.length}/15</i></div>
                <div className="retention-meter"><span style={{ width: `${Math.min(100, backups.length / 15 * 100)}%` }} /></div>
                <p>手动备份与恢复前安全备份合计最多保留 15 份。超过上限时只删除 Backups 目录中最旧的 `.sqlite` 文件。</p>
                <label className="auto-backup-control">
                  <span>自动备份</span>
                  <select value={autoBackupSettings.frequency} onChange={(event) => handleAutoBackupFrequency(event.target.value as AutoBackupSettings["frequency"])} disabled={autoBackupBusy}>
                    <option value="off">关闭</option>
                    <option value="daily">每天（打开软件时检查）</option>
                    <option value="weekly">每周（打开软件时检查）</option>
                  </select>
                </label>
                <small className="auto-backup-status">{autoBackupSettings.lastBackupAt ? `上次自动备份：${new Date(autoBackupSettings.lastBackupAt).toLocaleString("zh-CN")}` : "启用后会立即创建首份备份；软件未运行时不会在后台启动。"}</small>
                <button className="save-button" onClick={() => setBackupConfirmOpen(true)} disabled={backupBusy || !isDesktopRuntime()}>{backupBusy ? "处理中…" : "立即创建备份"}</button>
              </section>
            </div>

            <section className="settings-card backup-manager">
              <div className="settings-card-head">
                <div><strong>全部数据库备份</strong><span>{backups.length} 份 · 共 {formatBytes(backups.reduce((total, item) => total + item.sizeBytes, 0))}</span></div>
              </div>
              <div className="backup-manager-list">
                {backups.length === 0 ? <div className="settings-empty">尚未创建数据库备份。</div> : backups.map((backup) => (
                  <div key={backup.fileName}>
                    <i>DB</i>
                    <span><strong>{backup.fileName}</strong><small>{new Date(backup.createdAt).toLocaleString("zh-CN")} · {formatBytes(backup.sizeBytes)}</small></span>
                    <button onClick={() => handleRestoreBackup(backup)} disabled={backupBusy || backupPreviewing !== null}>{backupPreviewing === backup.fileName ? "预检中…" : "恢复"}</button>
                    <button className="danger-outline" onClick={() => setDangerAction({ kind: "delete-backup", backup })} disabled={backupBusy}>删除</button>
                  </div>
                ))}
              </div>
            </section>

            <section className="settings-card operation-history">
              <div className="settings-card-head"><div><strong>操作记录</strong><span>最近 {operationLogs.length} 条安全与维护操作</span></div><i>LOG</i></div>
              <div className="operation-history-list">
                {operationLogs.length === 0 ? <div className="settings-empty">还没有需要追踪的操作。</div> : operationLogs.map((item) => (
                  <div key={item.publicId}>
                    <i className={`operation-icon operation-${item.action}`}>{item.action.includes("backup") ? "DB" : item.action.includes("restore") || item.action.includes("relink") ? "↶" : "!"}</i>
                    <span><strong>{item.summary}</strong><small>{new Date(item.createdAt).toLocaleString("zh-CN")}</small></span>
                    <code>{item.entityType}</code>
                  </div>
                ))}
              </div>
            </section>
          </section>
        ) : (
        <section className="workspace">
          <div className="list-pane">
            {activeView === "categories" && (
              <div className="category-browser">
                <div className="category-browser-head">
                  <div>
                    <strong>分类浏览器</strong>
                    <span>{availableCategories.length} 个分类</span>
                  </div>
                  <div className="category-browser-tools">
                    <label><input type="checkbox" checked={showArchivedCategories} onChange={(event) => setShowArchivedCategories(event.target.checked)} /> 显示已归档</label>
                    <input
                      value={categoryQuery}
                      onChange={(event) => setCategoryQuery(event.target.value)}
                      placeholder="搜索分类路径…"
                      aria-label="搜索分类"
                    />
                  </div>
                </div>
                <div className="category-create-row">
                  <input
                    value={newCategoryName}
                    onChange={(event) => setNewCategoryName(event.target.value)}
                    onKeyDown={(event) => { if (event.key === "Enter") handleCreateCategory(); }}
                    placeholder="新分类名称"
                    aria-label="新分类名称"
                  />
                  <select
                    value={newCategoryParent}
                    onChange={(event) => setNewCategoryParent(event.target.value)}
                    aria-label="父分类"
                  >
                    <option value="">顶层分类</option>
                    {orderedCategories.map((category) => (
                      <option key={category.publicId} value={category.publicId}>
                        {"　".repeat(category.depth)}{category.name}
                      </option>
                    ))}
                  </select>
                  <button onClick={handleCreateCategory} disabled={!newCategoryName.trim()}>新建</button>
                </div>
                {selectedCategoryId && categories.find((item) => item.publicId === selectedCategoryId) && (
                  <>
                    <div className="category-edit-row">
                      <input value={categoryEditName} onChange={(event) => setCategoryEditName(event.target.value)} aria-label="分类名称" />
                      <select value={categoryEditParent} onChange={(event) => setCategoryEditParent(event.target.value)} aria-label="移动到父分类">
                        <option value="">顶层分类</option>
                        {orderedCategories.filter((item) => item.publicId !== selectedCategoryId).map((category) => (
                          <option key={category.publicId} value={category.publicId}>{"　".repeat(category.depth)}{category.name}</option>
                        ))}
                      </select>
                      <button onClick={() => handleUpdateSelectedCategory(false)}>保存分类</button>
                      <button className="archive-category-button" onClick={() => handleUpdateSelectedCategory(!categories.find((item) => item.publicId === selectedCategoryId)?.isArchived)}>
                        {categories.find((item) => item.publicId === selectedCategoryId)?.isArchived ? "恢复分类" : "归档分类"}
                      </button>
                      <button className="danger-outline" onClick={() => setCategoryDeleteOpen((value) => !value)}>删除分类</button>
                    </div>
                    {categoryDeleteOpen && (
                      <div className="category-delete-panel">
                        <strong>删除分类不会删除资料文件</strong>
                        <label>
                          <input type="radio" checked={categoryDeleteStrategy === "detach"} onChange={() => setCategoryDeleteStrategy("detach")} />
                          仅删除分类；资料保留，子分类提升到上一级
                        </label>
                        <label>
                          <input type="radio" checked={categoryDeleteStrategy === "move"} onChange={() => setCategoryDeleteStrategy("move")} />
                          将资料关系和子分类移动到：
                        </label>
                        {categoryDeleteStrategy === "move" && (
                          <select value={categoryDeleteTarget} onChange={(event) => setCategoryDeleteTarget(event.target.value)} aria-label="删除分类后的目标分类">
                            <option value="">选择目标分类</option>
                            {orderedCategories.filter((item) => item.publicId !== selectedCategoryId).map((category) => (
                              <option key={category.publicId} value={category.publicId}>{"　".repeat(category.depth)}{category.name}</option>
                            ))}
                          </select>
                        )}
                        <div>
                          <button onClick={() => setCategoryDeleteOpen(false)}>取消</button>
                          <button className="danger-button" onClick={handleDeleteSelectedCategory} disabled={destructiveBusy || (categoryDeleteStrategy === "move" && !categoryDeleteTarget)}>
                            {destructiveBusy ? "处理中…" : "确认删除分类"}
                          </button>
                        </div>
                      </div>
                    )}
                  </>
                )}
                <div className="category-tree" role="tree">
                  <button
                    className={!selectedCategoryId ? "category-tree-row active" : "category-tree-row"}
                    onClick={() => selectCategory(null)}
                  >
                    <span>全部分类</span><small>{libraryInfo?.totalDocuments ?? 0}</small>
                  </button>
                  {visibleCategories.map((category) => (
                    <div className="category-tree-item" key={category.publicId} style={{ paddingLeft: `${category.depth * 18}px` }}>
                      <button
                        className="collapse-category"
                        onClick={() => toggleCategoryCollapsed(category.publicId)}
                        disabled={!category.hasChildren || Boolean(categoryQuery.trim())}
                        title={collapsedCategoryIds.has(category.publicId) ? "展开子分类" : "折叠子分类"}
                      >{category.hasChildren ? collapsedCategoryIds.has(category.publicId) ? "▸" : "▾" : "·"}</button>
                      <button
                        className={selectedCategoryId === category.publicId ? "category-tree-row active" : "category-tree-row"}
                        onClick={() => selectCategory(category.publicId)}
                        title={categoryPathLabel(categories, category.publicId)}
                      >
                        <span>{category.isArchived ? "[已归档] " : ""}{categoryQuery.trim() ? categoryPathLabel(categories, category.publicId) : category.name}</span>
                        <small>{category.documentCount}</small>
                      </button>
                      <button
                        className={category.isPinned ? "pin-category active" : "pin-category"}
                        onClick={() => handleTogglePinned(category)}
                        disabled={category.isArchived}
                        title={category.isPinned ? "取消置顶" : "置顶到左侧"}
                      >{category.isPinned ? "★" : "☆"}</button>
                    </div>
                  ))}
                </div>
              </div>
            )}
            <div className="list-toolbar">
              <div className="filter-chips">
                {kindFilters.map((filter) => (
                  <button
                    key={filter.id}
                    className={kind === filter.id ? "chip active" : "chip"}
                    onClick={() => setKind(filter.id)}
                  >
                    {filter.label}
                  </button>
                ))}
              </div>
              <div className="toolbar-right">
                {documents.length > 0 && <label className="select-all-filter"><input type="checkbox" checked={documents.every((item) => selectedDocumentIds.has(item.publicId))} onChange={toggleSelectAllVisible} /> 全选当前</label>}
                <select
                  value={contentRole}
                  onChange={(event) => setContentRole(event.target.value as ContentRole | "all")}
                  aria-label="内容角色筛选"
                >
                  {contentRoles.map((role) => <option key={role.id} value={role.id}>{role.label}</option>)}
                </select>
                {activeView !== "inbox" && activeView !== "trash" && (
                  <select value={statusFilter} onChange={(event) => setStatusFilter(event.target.value as DocumentStatus | "all")} aria-label="整理状态筛选">
                    <option value="all">全部状态</option>
                    <option value="inbox">待整理</option>
                    <option value="ready">已整理</option>
                    <option value="missing">文件缺失</option>
                    <option value="error">处理失败</option>
                  </select>
                )}
                <select value={sourceModeFilter} onChange={(event) => setSourceModeFilter(event.target.value as SourceMode | "all")} aria-label="存储方式筛选">
                  <option value="all">全部存储</option>
                  <option value="managed">知识库托管</option>
                  <option value="reference">引用原文件</option>
                </select>
                <select value={`${sortBy}:${sortDirection}`} onChange={(event) => {
                  const [nextSort, nextDirection] = event.target.value.split(":");
                  setSortBy(nextSort as typeof sortBy);
                  setSortDirection(nextDirection as typeof sortDirection);
                }} aria-label="资料排序">
                  <option value="imported:desc">最近导入</option>
                  <option value="imported:asc">最早导入</option>
                  <option value="modified:desc">最近修改</option>
                  <option value="title:asc">标题 A–Z</option>
                  <option value="size:desc">文件从大到小</option>
                </select>
                {activeView !== "trash" && <label className="unclassified-filter"><input type="checkbox" checked={unclassifiedOnly} onChange={(event) => setUnclassifiedOnly(event.target.checked)} /> 未分类</label>}
                <div className="result-meta">已加载 {documents.length} 项{hasMore ? " +" : ""}</div>
              </div>
            </div>

            {activeView !== "trash" && selectedDocumentIds.size > 0 && (
              <div className="batch-toolbar">
                <strong>已选择 {selectedDocumentIds.size} 项</strong>
                <select value={batchCategoryId} onChange={(event) => setBatchCategoryId(event.target.value)} aria-label="批量目标分类">
                  <option value="">选择目标分类</option>
                  {orderedCategories.map((category) => (
                    <option key={category.publicId} value={category.publicId}>{"　".repeat(category.depth)}{category.name}</option>
                  ))}
                </select>
                <select value={batchContentRole} onChange={(event) => setBatchContentRole(event.target.value as ContentRole | "")} aria-label="批量内容角色">
                  <option value="">保留现有角色</option>
                  {contentRoles.filter((role) => role.id !== "all").map((role) => <option key={role.id} value={role.id}>{role.label}</option>)}
                </select>
                <label><input type="checkbox" checked={batchMarkReady} onChange={(event) => setBatchMarkReady(event.target.checked)} /> 同时完成整理</label>
                <button onClick={handleBatchClassify} disabled={!batchCategoryId || batchSaving}>{batchSaving ? "处理中…" : "确认批量归类"}</button>
                <button className="danger-outline" onClick={requestBatchTrash} disabled={batchSaving || destructiveBusy}>移入回收站</button>
                <button className="batch-clear" onClick={() => setSelectedDocumentIds(new Set())}>取消选择</button>
              </div>
            )}

            {activeView === "trash" && selectedDocumentIds.size > 0 && (
              <div className="batch-toolbar trash-batch-toolbar">
                <strong>已选择 {selectedDocumentIds.size} 项</strong>
                <button onClick={handleBatchRestoreDocuments} disabled={destructiveBusy}>{destructiveBusy ? "处理中…" : "恢复所选"}</button>
                <button className="danger-button" onClick={requestBatchPermanentDelete} disabled={destructiveBusy}>永久删除所选</button>
                <button className="batch-clear" onClick={() => setSelectedDocumentIds(new Set())}>取消选择</button>
              </div>
            )}

            <div className="document-list" aria-busy={loading}>
              {loading ? (
                <div className="loading-state">
                  <span className="spinner" />正在读取本地资料库…
                </div>
              ) : documents.length === 0 ? (
                <div className="empty-state">
                  <div className="empty-mark">⌕</div>
                  <h3>{activeView === "trash" ? "回收站为空" : "没有找到相关资料"}</h3>
                  <p>{activeView === "trash" ? "从资料库移除的资料会先出现在这里。" : "尝试更换关键词或筛选条件，也可以导入新的本地文件。"}</p>
                  <button onClick={() => { setQuery(""); setKind("all"); }}>清除筛选</button>
                </div>
              ) : documents.map((item) => (
                <div className={selectedId === item.publicId ? "document-row selected" : "document-row"} key={item.publicId}>
                  <label className="document-select" title={activeView === "trash" ? "选择用于批量处理" : "选择用于批量归类"}>
                    <input type="checkbox" checked={selectedDocumentIds.has(item.publicId)} onChange={() => toggleDocumentSelection(item.publicId)} />
                  </label>
                  <button className="document-row-main" onClick={() => setSelectedId(item.publicId)}>
                  <span className={`file-badge kind-${item.kind}`}>{fileGlyphs[item.kind]}</span>
                  <span className="document-main">
                    <span className="document-title-line">
                      <strong>{item.title}</strong>
                      {item.sourceMode === "reference" && <span className="reference-dot" title="引用原文件">↗</span>}
                    </span>
                    <span className="document-snippet">{item.snippet || item.summary}</span>
                    <span className="tag-line">
                      {item.categories.slice(0, 2).map((category) => <span className="category-tag" key={category.publicId}>◇{category.name}</span>)}
                      {item.tags.slice(0, 3).map((tag) => <span key={tag}>#{tag}</span>)}
                    </span>
                  </span>
                  <span className="document-side">
                    <time>{relativeDate(item.importedAt)}</time>
                    <span className={`state ${item.deletedAt ? "state-trash" : `state-${item.status}`}`}>{statusLabel(item)}</span>
                    <span>{formatBytes(item.sizeBytes)}</span>
                  </span>
                  </button>
                </div>
              ))}
              {!loading && hasMore && documents.length > 0 && (
                <button className="load-more-button" onClick={loadMoreDocuments} disabled={loadingMore}>{loadingMore ? "加载中…" : "加载更多资料"}</button>
              )}
            </div>
          </div>

          <aside className={`detail-pane ${selected ? "has-selection" : ""}`}>
            {selected ? (
              <>
                <div className="detail-topline">
                  <span className={`file-badge large kind-${selected.kind}`}>{fileGlyphs[selected.kind]}</span>
                  <div className="detail-actions">
                    {activeView !== "inbox" && activeView !== "trash" && <button title="编辑资料" onClick={() => setEditing((value) => !value)}>✎</button>}
                  </div>
                </div>
                {(editing || activeView === "inbox") && activeView !== "trash" ? (
                  <div className="detail-editor">
                    <div className="organize-heading">
                      <strong>{activeView === "inbox" ? "整理这项资料" : "编辑资料信息"}</strong>
                      {activeView === "inbox" && <span>选择分类并确认本地规则建议，完成后自动进入下一项。</span>}
                    </div>
                    <div className="suggestion-card">
                      <div>
                        <strong>本地规则建议</strong>
                        <span>{suggesting ? "正在分析文件名、扩展名和来源路径…" : suggestion?.summary ?? "没有可用建议。"}</span>
                      </div>
                      {suggestion && (
                        <>
                          <div className="suggestion-details">
                            {suggestion.contentRole && <span>角色：{roleLabel(suggestion.contentRole)}</span>}
                            {suggestion.categories.map((category) => <span key={category.publicId}>分类：{category.name} · {Math.round(category.confidence * 100)}%</span>)}
                            {suggestion.tags.map((tag) => <span key={tag}>标签：{tag}</span>)}
                          </div>
                          <ul>
                            {suggestion.roleReason && <li>{suggestion.roleReason}</li>}
                            {suggestion.categories.map((category) => <li key={category.publicId}>{category.reason}</li>)}
                          </ul>
                          <button onClick={applySuggestion}>采用建议到表单</button>
                        </>
                      )}
                    </div>
                    <label>
                      <span>标题</span>
                      <input value={draftTitle} onChange={(event) => setDraftTitle(event.target.value)} />
                    </label>
                    <label>
                      <span>摘要</span>
                      <textarea rows={5} value={draftSummary} onChange={(event) => setDraftSummary(event.target.value)} />
                    </label>
                    <label>
                      <span>标签（逗号分隔）</span>
                      <input value={draftTags} onChange={(event) => setDraftTags(event.target.value)} placeholder="Rust, 编程经验" />
                    </label>
                    <label>
                      <span>内容角色</span>
                      <select value={draftContentRole} onChange={(event) => setDraftContentRole(event.target.value as ContentRole)}>
                        {contentRoles.filter((role) => role.id !== "all").map((role) => (
                          <option key={role.id} value={role.id}>{role.label}</option>
                        ))}
                      </select>
                    </label>
                    <div className="editor-category-field">
                      <span>领域分类（可多选）</span>
                      <div className="editor-category-list">
                        {orderedCategories.map((category) => (
                          <label key={category.publicId} style={{ paddingLeft: `${category.depth * 13}px` }}>
                            <input
                              type="checkbox"
                              checked={draftCategoryIds.includes(category.publicId)}
                              onChange={() => toggleDraftCategory(category.publicId)}
                            />
                            <span>{category.name}</span>
                            {draftCategoryIds.includes(category.publicId) && (
                              <input
                                type="radio"
                                name="primary-category"
                                checked={draftPrimaryCategoryId === category.publicId}
                                onChange={() => setDraftPrimaryCategoryId(category.publicId)}
                                title="设为主分类"
                              />
                            )}
                          </label>
                        ))}
                      </div>
                    </div>
                    <label>
                      <span>整理状态</span>
                      <select value={draftStatus} onChange={(event) => setDraftStatus(event.target.value as DocumentStatus)}>
                        <option value="inbox">待整理</option>
                        <option value="ready">已整理</option>
                        <option value="missing">源文件丢失</option>
                        <option value="error">处理失败</option>
                      </select>
                    </label>
                    <div className="editor-actions">
                      {activeView !== "inbox" && <button onClick={() => setEditing(false)} disabled={saving}>取消</button>}
                      <button onClick={() => handleSaveDocument()} disabled={saving || !draftTitle.trim()}>
                        {saving ? "保存中…" : "保存修改"}
                      </button>
                      {activeView === "inbox" && (
                        <button className="save-button" onClick={() => handleSaveDocument("ready")} disabled={saving || !draftTitle.trim() || draftCategoryIds.length === 0}>
                          {saving ? "整理中…" : "完成整理并打开下一项"}
                        </button>
                      )}
                    </div>
                  </div>
                ) : (
                  <>
                    <h2>{selected.title}</h2>
                    <div className="detail-filename">{selected.fileName}</div>
                    <div className="detail-classification">
                      <span className="role-pill">{roleLabel(selected.contentRole)}</span>
                      {selected.categories.map((category) => (
                        <button key={category.publicId} onClick={() => selectCategory(category.publicId)}>
                          ◇ {category.name}{category.isPrimary ? " · 主" : ""}
                        </button>
                      ))}
                    </div>
                    <div className="detail-tags">
                      {selected.tags.map((tag) => <span key={tag}>{tag}</span>)}
                      {activeView !== "trash" && <button onClick={() => setEditing(true)}>＋</button>}
                    </div>
                  </>
                )}

                {!editing && activeView !== "inbox" && <div className="detail-section">
                  <div className="detail-section-title"><span>摘要</span>{activeView !== "trash" && <button onClick={() => setEditing(true)}>编辑</button>}</div>
                  <p>{selected.summary || "还没有摘要。"}</p>
                </div>}

                {activeView !== "trash" && (relatedLoading || relatedDocuments.length > 0) && (
                  <div className="detail-section related-section">
                    <div className="detail-section-title"><span>相关资料</span><small>按共同分类和标签</small></div>
                    {relatedLoading ? (
                      <div className="related-loading">正在查找本地关联…</div>
                    ) : (
                      <div className="related-list">
                        {relatedDocuments.map((document) => (
                          <button key={document.publicId} onClick={() => openRelatedDocument(document)}>
                            <span className={`file-badge kind-${document.kind}`}>{fileGlyphs[document.kind]}</span>
                            <span><strong>{document.title}</strong><small>{relationReason(selected, document)}</small></span>
                            <i>›</i>
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                )}

                {activeView === "trash" && (
                  <div className="trash-notice">
                    <strong>这项资料在回收站中</strong>
                    <span>{selected.sourceMode === "managed" ? "托管副本已移入知识库 Trash 目录。" : "原始引用文件保持在原位置，没有被移动。"}</span>
                  </div>
                )}

                {activeView !== "trash" && selected.status === "missing" && (
                  <div className="missing-file-notice">
                    <div><strong>本地文件已丢失或被移动</strong><span>{selected.sourceMode === "reference" ? "选择移动后的文件即可保留现有分类、标签和摘要。" : "请把托管副本放回原位置，或从回收站/备份中恢复。"}</span></div>
                    {selected.sourceMode === "reference" && <button onClick={handleRelinkReference} disabled={relinking}>{relinking ? "重新定位中…" : "重新定位文件"}</button>}
                  </div>
                )}

                <div className="detail-section">
                  <div className="detail-section-title"><span>资料信息</span></div>
                  <dl className="metadata-grid">
                    <div><dt>状态</dt><dd><i className={`status-dot ${selected.deletedAt ? "trash" : selected.status}`} />{statusLabel(selected)}</dd></div>
                    <div><dt>类型</dt><dd>{selected.mimeType}</dd></div>
                    <div><dt>角色</dt><dd>{roleLabel(selected.contentRole)}</dd></div>
                    <div><dt>大小</dt><dd>{formatBytes(selected.sizeBytes)}</dd></div>
                    <div><dt>存储</dt><dd>{selected.sourceMode === "managed" ? "知识库托管" : "引用原文件"}</dd></div>
                    <div><dt>导入</dt><dd>{new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium" }).format(new Date(selected.importedAt))}</dd></div>
                  </dl>
                </div>

                {activeView === "trash" && selected.trashPath ? (
                  <div className="detail-section path-section">
                    <div className="detail-section-title"><span>回收站位置</span></div>
                    <code title={selected.trashPath}>{selected.trashPath}</code>
                  </div>
                ) : selected.sourceMode === "reference" ? (
                  <div className="detail-section path-section">
                    <div className="detail-section-title"><span>本地位置</span></div>
                    <code title={selected.sourcePath}>{selected.sourcePath}</code>
                  </div>
                ) : (
                  <>
                    {selected.sourceAvailable && selected.sourcePath !== selected.managedPath && (
                      <div className="detail-section path-section">
                        <div className="detail-section-title"><span>原始本地位置</span></div>
                        <code title={selected.sourcePath}>{selected.sourcePath}</code>
                      </div>
                    )}
                    {selected.managedPath && (
                      <div className="detail-section path-section">
                        <div className="detail-section-title"><span>知识库保存位置</span></div>
                        <code title={selected.managedPath}>{selected.managedPath}</code>
                      </div>
                    )}
                  </>
                )}

                {activeView === "trash" ? (
                  <div className="detail-bottom-actions trash-actions">
                    <button className="primary-action" onClick={handleRestoreDocument} disabled={destructiveBusy}>{destructiveBusy ? "处理中…" : "恢复资料"}</button>
                    <button className="danger-button" onClick={handlePermanentDeleteDocument} disabled={destructiveBusy}>永久删除</button>
                  </div>
                ) : (
                  <div className="detail-bottom-actions">
                    {(selected.kind === "markdown" || selected.kind === "prompt") && selected.sourceMode === "managed" && selected.managedPath === selected.sourcePath && (
                      <button className="primary-action" onClick={handleOpenNoteEditor} disabled={editingNoteBusy}>{editingNoteBusy ? "读取中…" : selected.kind === "prompt" ? "编辑 Prompt 正文" : "编辑笔记正文"}</button>
                    )}
                    <button className="secondary-action" onClick={handleRefreshDocument} disabled={refreshing}>{refreshing ? "刷新中…" : "刷新正文索引"}</button>
                    <button className="secondary-action" onClick={() => handleCheckFiles([selected.publicId])} disabled={checkingFiles}>{checkingFiles ? "检查中…" : "检查文件"}</button>
                    {selected.sourceMode === "reference" && selected.status === "missing" && <button className="secondary-action" onClick={handleRelinkReference} disabled={relinking}>{relinking ? "定位中…" : "重新定位"}</button>}
                    <button className="secondary-action" onClick={() => revealDocument(selected.publicId)}>在文件夹中显示</button>
                    <button className="primary-action" onClick={() => openDocument(selected.publicId)}>打开资料</button>
                    <button className="danger-outline" onClick={handleTrashDocument} disabled={destructiveBusy}>{destructiveBusy ? "处理中…" : "移入回收站"}</button>
                  </div>
                )}

                <div className="local-note"><span>●</span> 数据仅保存在本机</div>
              </>
            ) : (
              <div className="no-selection">选择一项资料查看详情</div>
            )}
          </aside>
        </section>
        )}

        <footer className="statusbar">
          <span><i className="online-dot" /> 本地资料库已连接</span>
          <span className="status-path" title={libraryInfo?.libraryPath}>{libraryInfo?.libraryPath}</span>
          {!isDesktopRuntime() && <span className="preview-pill">界面预览模式</span>}
        </footer>
      </main>

      {lastImportResult && (
        <div className="modal-backdrop" role="presentation">
          <section className="import-report" role="dialog" aria-modal="true" aria-label="导入结果">
            <div className="import-report-head">
              <div><strong>导入结果</strong><span>成功 {lastImportResult.imported} · 重复 {lastImportResult.duplicates} · 失败 {lastImportResult.failed}</span></div>
              <button onClick={() => setLastImportResult(null)}>×</button>
            </div>
            <div className="import-report-items">
              {lastImportResult.items.map((item, index) => (
                <div key={`${item.inputPath}-${index}`} className={`import-result-${item.state}`}>
                  <span className="import-result-state">{item.state === "imported" ? "已导入" : item.state === "duplicate" ? "重复" : "失败"}</span>
                  <span><strong>{item.document?.title ?? item.inputPath.split(/[\\/]/).pop()}</strong><small>{item.message ?? item.inputPath}</small></span>
                  {item.document && <button onClick={() => { setLastImportResult(null); selectView(item.document?.deletedAt ? "trash" : item.document?.status === "inbox" ? "inbox" : "library"); setSelectedId(item.document?.publicId ?? null); }}>查看</button>}
                </div>
              ))}
            </div>
            <div className="import-report-actions">
              <button onClick={() => setLastImportResult(null)}>关闭</button>
              {lastImportResult.imported > 0 && <button className="save-button" onClick={() => { setLastImportResult(null); selectView("inbox"); }}>开始整理新资料</button>}
            </div>
          </section>
        </div>
      )}
      {backupConfirmOpen && (
        <div className="modal-backdrop" role="presentation">
          <section className="backup-confirm" role="dialog" aria-modal="true" aria-label="确认创建数据库备份">
            <div className="backup-confirm-icon">DB</div>
            <div>
              <strong>创建本地数据库备份？</strong>
              <p>备份目录最多保留最近 15 份。创建成功后，软件会自动清理最旧的超额数据库备份。</p>
              <small>只清理 Backups 目录中的旧 `.sqlite` 备份，不会删除资料文件、回收站内容或其他文件。</small>
            </div>
            <div className="backup-confirm-actions">
              <button onClick={() => setBackupConfirmOpen(false)} disabled={backupBusy}>取消</button>
              <button className="save-button" onClick={handleCreateBackup} disabled={backupBusy}>{backupBusy ? "备份中…" : "确认并开始备份"}</button>
            </div>
          </section>
        </div>
      )}
      {noteEditorOpen && (
        <div className="modal-backdrop" role="presentation">
          <section className="note-editor-modal" role="dialog" aria-modal="true" aria-label={textAssetType === "prompt" ? "新建 Prompt" : "新建 Markdown 笔记"}>
            <div className="note-editor-head">
              <div><strong>{textAssetType === "prompt" ? "新建 Prompt" : "新建 Markdown 笔记"}</strong><span>文件将保存到本地 {textAssetType === "prompt" ? "Prompts" : "Notes"}/YYYY/MM，并进入待整理。</span></div>
              <button onClick={() => requestCloseTextEditor("create")} disabled={noteSaving}>×</button>
            </div>
            <label><span>标题</span><input value={noteTitle} onChange={(event) => setNoteTitle(event.target.value)} maxLength={120} autoFocus placeholder={textAssetType === "prompt" ? "例如：代码审查 Prompt" : "例如：Rust 所有权复习笔记"} /></label>
            <label><span>{textAssetType === "prompt" ? "Prompt 正文（Markdown）" : "正文（Markdown）"}</span><textarea value={noteContent} onChange={(event) => setNoteContent(event.target.value)} rows={14} placeholder="支持普通 Markdown 文本。标题会自动写为一级标题。" /></label>
            <div className="note-editor-foot">
              <small>{new Blob([noteContent]).size < 1024 ? `${new Blob([noteContent]).size} B` : `${(new Blob([noteContent]).size / 1024).toFixed(1)} KB`} / 2 MB</small>
              <button onClick={() => requestCloseTextEditor("create")} disabled={noteSaving}>取消</button>
              <button className="save-button" onClick={handleCreateNote} disabled={noteSaving || !noteTitle.trim() || new Blob([noteContent]).size > 2 * 1024 * 1024}>{noteSaving ? "保存中…" : textAssetType === "prompt" ? "保存 Prompt" : "保存笔记"}</button>
            </div>
          </section>
        </div>
      )}
      {editingNoteId && (
        <div className="modal-backdrop" role="presentation">
          <section className="note-editor-modal" role="dialog" aria-modal="true" aria-label="编辑 Markdown 正文">
            <div className="note-editor-head">
              <div><strong>编辑 Markdown 正文</strong><span>{editingNoteTitle} · 保存时会原子替换本地文件并刷新全文索引。</span></div>
              <button onClick={() => requestCloseTextEditor("edit")} disabled={editingNoteBusy}>×</button>
            </div>
            <label><span>完整 Markdown 文件</span><textarea value={editingNoteContent} onChange={(event) => setEditingNoteContent(event.target.value)} rows={18} autoFocus /></label>
            <div className="note-editor-foot">
              <small>{new Blob([editingNoteContent]).size < 1024 ? `${new Blob([editingNoteContent]).size} B` : `${(new Blob([editingNoteContent]).size / 1024).toFixed(1)} KB`} / 2 MB</small>
              <button onClick={() => requestCloseTextEditor("edit")} disabled={editingNoteBusy}>取消</button>
              <button className="save-button" onClick={handleUpdateNoteContent} disabled={editingNoteBusy || new Blob([editingNoteContent]).size > 2 * 1024 * 1024}>{editingNoteBusy ? "保存中…" : "保存正文"}</button>
            </div>
          </section>
        </div>
      )}
      {dangerAction && (
        <div className="modal-backdrop" role="presentation">
          <section className={`danger-confirm ${dangerAction.kind === "restore-backup" ? "restore-confirm" : ""}`} role="dialog" aria-modal="true" aria-label="确认高风险操作">
            <div className="danger-confirm-icon">{dangerAction.kind === "restore-backup" ? "DB" : "!"}</div>
            <div className="danger-confirm-content">
              <strong>
                {dangerAction.kind === "delete-category" && `删除分类“${dangerAction.name}”？`}
                {dangerAction.kind === "trash-document" && `将“${dangerAction.title}”移入回收站？`}
                {dangerAction.kind === "batch-trash" && `将所选 ${dangerAction.count} 项资料移入回收站？`}
                {dangerAction.kind === "permanent-delete" && `永久删除“${dangerAction.title}”？`}
                {dangerAction.kind === "batch-permanent-delete" && `永久删除所选 ${dangerAction.count} 项资料？`}
                {dangerAction.kind === "delete-backup" && "删除这份数据库备份？"}
                {dangerAction.kind === "restore-backup" && "确认用此备份替换当前数据库？"}
              </strong>
              {dangerAction.kind === "delete-category" && (
                <><p>{dangerAction.explanation}。此操作不会删除任何资料文件。</p><small>分类结构和资料关联会立即改变。</small></>
              )}
              {dangerAction.kind === "trash-document" && (
                <p>{dangerAction.sourceMode === "managed" ? "托管副本会移入知识库 Trash 目录，之后可以恢复。" : "只移除知识库记录，原始引用文件不会被移动或删除。"}</p>
              )}
              {dangerAction.kind === "batch-trash" && (
                <p>其中 {dangerAction.managedCount} 项托管副本会移入 Trash 目录，其余引用资料只隐藏知识库记录；所有成功项都可从回收站恢复。</p>
              )}
              {dangerAction.kind === "permanent-delete" && (
                <><p>{dangerAction.sourceMode === "managed" ? "托管副本和知识库记录都会被永久删除。" : "知识库记录会被永久删除，但原始引用文件不会被删除。"}</p><small className="danger-warning">此操作无法撤销。</small></>
              )}
              {dangerAction.kind === "batch-permanent-delete" && (
                <><p>其中 {dangerAction.managedCount} 项包含知识库托管副本；这些副本与全部所选数据库记录都会永久删除。引用模式的原始文件保持不变。</p><small className="danger-warning">批量永久删除无法撤销，失败项会保留在回收站中。</small></>
              )}
              {dangerAction.kind === "delete-backup" && (
                <><p>{dangerAction.backup.fileName} · {formatBytes(dangerAction.backup.sizeBytes)}</p><small className="danger-warning">只删除这份 `.sqlite` 备份，不影响当前数据库和资料文件；删除后无法恢复。</small></>
              )}
              {dangerAction.kind === "restore-backup" && (
                <>
                  <p className="restore-file-name">{dangerAction.backup.fileName}</p>
                  <div className="restore-preview-grid">
                    <span><small>资料总数</small><strong>{dangerAction.preview.currentDocuments} → {dangerAction.preview.backupDocuments}</strong></span>
                    <span><small>恢复后新增</small><strong>+{dangerAction.preview.documentsAdded}</strong></span>
                    <span><small>恢复后消失</small><strong className={dangerAction.preview.documentsRemoved ? "negative" : ""}>-{dangerAction.preview.documentsRemoved}</strong></span>
                    <span><small>内容有变化</small><strong>{dangerAction.preview.documentsChanged}</strong></span>
                    <span><small>分类变化</small><strong>{dangerAction.preview.categoriesChanged}</strong></span>
                    <span><small>备份内缺失文件</small><strong className={dangerAction.preview.missingFiles ? "negative" : ""}>{dangerAction.preview.missingFiles}</strong></span>
                  </div>
                  <small className="integrity-ok">✓ SQLite 完整性检查通过。执行前会自动创建安全备份，最多保留 15 份。</small>
                </>
              )}
            </div>
            <div className="danger-confirm-actions">
              <button onClick={() => setDangerAction(null)} disabled={destructiveBusy}>取消</button>
              <button
                className={dangerAction.kind === "trash-document" || dangerAction.kind === "batch-trash" || dangerAction.kind === "restore-backup" ? "save-button" : "danger-button"}
                onClick={executeDangerAction}
                disabled={destructiveBusy}
              >
                {destructiveBusy ? "处理中…" : dangerAction.kind === "restore-backup" ? "确认恢复" : dangerAction.kind === "trash-document" || dangerAction.kind === "batch-trash" ? "移入回收站" : dangerAction.kind === "delete-category" ? "删除分类" : dangerAction.kind === "batch-permanent-delete" ? `永久删除 ${dangerAction.count} 项` : dangerAction.kind === "delete-backup" ? "删除备份" : "永久删除"}
              </button>
            </div>
          </section>
        </div>
      )}
      {discardEditorTarget && (
        <div className="modal-backdrop modal-front" role="presentation">
          <section className="danger-confirm" role="dialog" aria-modal="true" aria-label="确认放弃未保存修改">
            <div className="danger-confirm-icon">!</div>
            <div className="danger-confirm-content">
              <strong>放弃尚未保存的内容？</strong>
              <p>{discardEditorTarget === "create" ? "当前新建内容还没有写入本地文件。" : "当前正文修改还没有写入 Markdown 文件。"}</p>
              <small className="danger-warning">关闭后，这些未保存内容无法恢复。</small>
            </div>
            <div className="danger-confirm-actions">
              <button onClick={() => setDiscardEditorTarget(null)}>继续编辑</button>
              <button className="danger-button" onClick={confirmDiscardEditorChanges}>放弃修改</button>
            </div>
          </section>
        </div>
      )}
      {toast && <div className="toast" role="status">{toast}<button onClick={() => setToast(null)}>×</button></div>}
    </div>
  );
}

export default App;
