ALTER TABLE documents
ADD COLUMN status_before_missing TEXT
CHECK (status_before_missing IS NULL OR status_before_missing IN ('inbox', 'ready', 'error'));

ALTER TABLE documents
ADD COLUMN last_checked_at TEXT;

ALTER TABLE categories
ADD COLUMN is_archived INTEGER NOT NULL DEFAULT 0
CHECK (is_archived IN (0, 1));

CREATE INDEX idx_categories_archived_parent
ON categories(is_archived, parent_id, sort_order);

INSERT INTO schema_migrations(version, applied_at)
VALUES (4, CURRENT_TIMESTAMP);
