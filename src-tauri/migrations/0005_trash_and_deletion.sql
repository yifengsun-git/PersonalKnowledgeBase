ALTER TABLE documents
ADD COLUMN deleted_at TEXT;

ALTER TABLE documents
ADD COLUMN trash_path TEXT;

ALTER TABLE documents
ADD COLUMN status_before_trash TEXT
CHECK (status_before_trash IS NULL OR status_before_trash IN ('inbox', 'ready', 'missing', 'error'));

CREATE INDEX idx_documents_deleted_at
ON documents(deleted_at, imported_at DESC);

INSERT INTO schema_migrations(version, applied_at)
VALUES (5, CURRENT_TIMESTAMP);
