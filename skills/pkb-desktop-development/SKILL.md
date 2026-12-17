---
name: pkb-desktop-development
description: Develop and maintain this repository's local-first desktop personal knowledge base using Tauri, React, TypeScript, Rust, and SQLite. Use for product, architecture, UI, import, indexing, search, and local AI work in this repository; do not use for unrelated applications.
---

# PKB Desktop Development

Build thin, end-to-end product slices for the local-first personal knowledge base. Before changing behavior, read the relevant files in `docs/`, especially `PRODUCT_V1.md`, `ARCHITECTURE.md`, and `DATA_MODEL.md`.

## Product invariants

- Version 1 is desktop-only and has no cloud backup or multi-device synchronization.
- User files are local. Importing never deletes or moves the source file; managed imports copy it, referenced imports keep it in place.
- Keep user-authored knowledge portable. Original files and Markdown remain usable without this application; derived indexes and caches must be rebuildable.
- Do not let the webview access arbitrary filesystem paths directly. Route filesystem and database operations through typed Tauri commands.
- Never let AI silently delete, move, merge, or overwrite user material. AI output is a suggestion with provenance and an undoable confirmation step.
- Search must work without AI. Prefer exact metadata and FTS results, then add semantic retrieval as an enhancement.

## Technical boundaries

- Use React and TypeScript for presentation and interaction state.
- Use Tauri 2 and Rust for filesystem access, importing, hashing, SQLite transactions, indexing, backups, and OS integration.
- Use SQLite as the local metadata store and FTS5 for lexical search. Keep schema changes in numbered migrations.
- Keep thumbnails, extracted text, embeddings, and other derived artifacts separate from irreplaceable user content.
- Treat paths as opaque OS paths. Avoid string concatenation for path construction and never assume UTF-8 filenames.
- Long-running imports and indexing must expose progress, errors, and cancellation rather than blocking the UI.

## Working workflow

1. Confirm the requested work belongs to the current V1 scope in `docs/PRODUCT_V1.md`.
2. Inspect the current schema and command contracts before editing either side of the Tauri boundary.
3. Implement the smallest complete slice: UI state, typed command, Rust behavior, persistence, and failure feedback.
4. Add tests around user-data invariants, deduplication, search behavior, and path handling when those areas change.
5. Run the available TypeScript build, Rust formatting/checks, and focused tests. If a required toolchain is unavailable, report the exact unverified boundary.
6. Update `docs/IMPLEMENTATION_STATUS.md` when a milestone or known limitation changes materially.

## Definition of done

A feature is done only when its empty, loading, success, and failure states are understandable; local data remains recoverable; the command contract is typed; and the relevant build or test has been run. Visual completion alone is not sufficient for persistence features.
