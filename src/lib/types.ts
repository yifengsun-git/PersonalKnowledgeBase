export type SourceMode = "managed" | "reference";
export type DocumentStatus = "inbox" | "ready" | "missing" | "error";
export type ExtractionStatus = "pending" | "ready" | "unsupported" | "error";
export type DocumentKind = "pdf" | "markdown" | "code" | "document" | "image" | "prompt" | "other";
export type ContentRole = "note" | "reference" | "tutorial" | "code" | "troubleshooting" | "project" | "prompt" | "other";

export interface CategoryRef {
  publicId: string;
  name: string;
  isPrimary: boolean;
}

export interface CategoryItem {
  publicId: string;
  name: string;
  parentPublicId?: string | null;
  sortOrder: number;
  isPinned: boolean;
  isArchived: boolean;
  documentCount: number;
}

export interface DocumentItem {
  publicId: string;
  title: string;
  fileName: string;
  extension: string;
  mimeType: string;
  sourcePath: string;
  managedPath?: string | null;
  sourceAvailable?: boolean;
  managedAvailable?: boolean;
  sourceMode: SourceMode;
  checksumSha256: string;
  sizeBytes: number;
  modifiedAt: string;
  importedAt: string;
  status: DocumentStatus;
  summary: string;
  extractionStatus: ExtractionStatus;
  kind: DocumentKind;
  contentRole: ContentRole;
  deletedAt?: string | null;
  trashPath?: string | null;
  tags: string[];
  categories: CategoryRef[];
  snippet?: string | null;
}

export interface LibraryInfo {
  libraryPath: string;
  databasePath: string;
  totalDocuments: number;
  inboxDocuments: number;
  indexedDocuments: number;
  readyDocuments: number;
  missingDocuments: number;
  unclassifiedDocuments: number;
  trashedDocuments: number;
  totalBytes: number;
}

export interface RelocateStorageInput {
  libraryParent: string;
  databaseParent: string;
}

export interface RelocateStorageResult {
  libraryPath: string;
  databasePath: string;
  restartRequired: boolean;
}

export interface ListDocumentsInput {
  query?: string;
  kind?: string;
  status?: string;
  categoryPublicId?: string;
  contentRole?: string;
  sourceMode?: SourceMode | "all";
  sortBy?: "imported" | "modified" | "title" | "size";
  sortDirection?: "asc" | "desc";
  unclassified?: boolean;
  trashed?: boolean;
  limit?: number;
  offset?: number;
}

export interface ImportPathsInput {
  paths: string[];
  mode: SourceMode;
}

export interface ImportItemResult {
  inputPath: string;
  state: "imported" | "duplicate" | "failed";
  document?: DocumentItem | null;
  message?: string | null;
}

export interface ImportBatchResult {
  imported: number;
  duplicates: number;
  failed: number;
  items: ImportItemResult[];
}

export interface CreateNoteInput {
  title: string;
  content: string;
  assetType?: "note" | "prompt";
}

export interface UpdateDocumentInput {
  publicId: string;
  title: string;
  summary: string;
  status: DocumentStatus;
  contentRole: ContentRole;
  tags: string[];
  categoryPublicIds: string[];
  primaryCategoryPublicId?: string | null;
}

export interface CreateCategoryInput {
  name: string;
  parentPublicId?: string | null;
}

export interface UpdateCategoryInput {
  publicId: string;
  name: string;
  parentPublicId?: string | null;
  isPinned: boolean;
  isArchived: boolean;
}

export interface DeleteCategoryInput {
  publicId: string;
  strategy: "detach" | "move";
  targetPublicId?: string | null;
}

export interface DeleteCategoryResult {
  affectedDocuments: number;
  movedChildren: number;
}

export interface BatchClassifyInput {
  publicIds: string[];
  categoryPublicId: string;
  contentRole?: ContentRole | null;
  markReady: boolean;
}

export interface BatchClassifyResult {
  updated: number;
}

export interface CheckAvailabilityInput {
  publicIds?: string[] | null;
}

export interface CheckAvailabilityResult {
  checked: number;
  missing: number;
  restored: number;
}

export interface RefreshAllResult {
  total: number;
  refreshed: number;
  missing: number;
  failed: number;
}

export interface BackupInfo {
  fileName: string;
  path: string;
  sizeBytes: number;
  createdAt: string;
}

export interface RestorePreview {
  fileName: string;
  integrityOk: boolean;
  currentDocuments: number;
  backupDocuments: number;
  documentsAdded: number;
  documentsRemoved: number;
  documentsChanged: number;
  currentCategories: number;
  backupCategories: number;
  categoriesChanged: number;
  missingFiles: number;
}

export interface OperationLogItem {
  publicId: string;
  action: string;
  entityType: string;
  entityPublicId?: string | null;
  summary: string;
  detailsJson: string;
  createdAt: string;
}

export interface AutoBackupSettings {
  frequency: "off" | "daily" | "weekly";
  lastBackupAt?: string | null;
}

export interface SuggestedCategory {
  publicId: string;
  name: string;
  confidence: number;
  reason: string;
}

export interface ClassificationSuggestion {
  contentRole?: ContentRole | null;
  roleReason?: string | null;
  categories: SuggestedCategory[];
  tags: string[];
  summary: string;
}
