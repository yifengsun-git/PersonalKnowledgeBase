UPDATE categories
SET parent_id = (SELECT id FROM categories WHERE public_id = 'category-programming'),
    updated_at = CURRENT_TIMESTAMP
WHERE public_id IN ('category-python', 'category-rust')
  AND parent_id IS NULL;

INSERT INTO schema_migrations(version, applied_at)
VALUES (3, CURRENT_TIMESTAMP);
