ALTER TABLE documents
ADD COLUMN content_role TEXT NOT NULL DEFAULT 'other'
CHECK (content_role IN ('note', 'reference', 'tutorial', 'code', 'troubleshooting', 'project', 'prompt', 'other'));

CREATE TABLE categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    public_id TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    normalized_name TEXT NOT NULL,
    parent_id INTEGER REFERENCES categories(id) ON DELETE RESTRICT,
    sort_order INTEGER NOT NULL DEFAULT 0,
    is_pinned INTEGER NOT NULL DEFAULT 0 CHECK (is_pinned IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX idx_categories_sibling_name
ON categories(COALESCE(parent_id, 0), normalized_name);

CREATE INDEX idx_categories_parent_sort
ON categories(parent_id, sort_order, name COLLATE NOCASE);

CREATE TABLE document_categories (
    document_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    is_primary INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    created_at TEXT NOT NULL,
    PRIMARY KEY(document_id, category_id)
);

CREATE UNIQUE INDEX idx_document_primary_category
ON document_categories(document_id)
WHERE is_primary = 1;

CREATE INDEX idx_document_categories_category
ON document_categories(category_id, document_id);

INSERT INTO categories(public_id, name, normalized_name, parent_id, sort_order, is_pinned, created_at, updated_at)
VALUES
    ('category-learning', '学习', '学习', NULL, 10, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('category-programming', '编程', '编程', NULL, 20, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('category-prompts', 'Prompts', 'prompts', NULL, 30, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);

INSERT INTO categories(public_id, name, normalized_name, parent_id, sort_order, is_pinned, created_at, updated_at)
VALUES
    ('category-python', 'Python', 'python', (SELECT id FROM categories WHERE public_id = 'category-programming'), 10, 0, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('category-rust', 'Rust', 'rust', (SELECT id FROM categories WHERE public_id = 'category-programming'), 20, 0, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);

INSERT INTO schema_migrations(version, applied_at)
VALUES (2, CURRENT_TIMESTAMP);
