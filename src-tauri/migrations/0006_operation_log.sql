CREATE TABLE operation_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    public_id TEXT NOT NULL UNIQUE,
    action TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_public_id TEXT,
    summary TEXT NOT NULL,
    details_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);

CREATE INDEX idx_operation_logs_created_at
ON operation_logs(created_at DESC, id DESC);

INSERT INTO schema_migrations(version, applied_at)
VALUES (6, CURRENT_TIMESTAMP);
