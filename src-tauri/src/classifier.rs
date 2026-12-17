use crate::{
    db,
    models::{ApiError, ClassificationSuggestion, SuggestedCategory},
};
use rusqlite::Connection;

pub fn suggest_classification(
    connection: &Connection,
    public_id: &str,
) -> Result<ClassificationSuggestion, ApiError> {
    let document = db::find_by_public_id(connection, public_id)?
        .ok_or_else(|| ApiError::new("document_not_found", "没有找到这项资料。"))?;
    let categories = db::list_categories(connection)?;
    let haystack = format!(
        "{} {} {} {}",
        document.title, document.file_name, document.source_path, document.extension
    )
    .to_lowercase();

    let (content_role, role_reason) = role_suggestion(&document.kind, &document.extension);
    let mut suggestions = Vec::new();
    for category in categories.into_iter().filter(|item| !item.is_archived) {
        let normalized = category.name.to_lowercase();
        let (confidence, reason) =
            if language_category_match(&normalized, &document.extension, &document.kind) {
                (
                    0.96,
                    format!(
                        "文件扩展名 .{} 与“{}”匹配",
                        document.extension, category.name
                    ),
                )
            } else if normalized.chars().count() >= 2 && haystack.contains(&normalized) {
                (
                    0.84,
                    format!("标题、文件名或来源路径中出现“{}”", category.name),
                )
            } else {
                continue;
            };
        suggestions.push(SuggestedCategory {
            public_id: category.public_id,
            name: category.name,
            confidence,
            reason,
        });
    }
    suggestions.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name))
    });
    suggestions.truncate(4);

    let tags = tag_suggestions(&document.extension, &document.kind);
    let summary = if suggestions.is_empty() {
        "没有发现可靠的领域分类线索；可以手动选择分类。".to_owned()
    } else {
        format!(
            "根据本地文件名、扩展名和来源路径生成了 {} 条分类建议。",
            suggestions.len()
        )
    };

    Ok(ClassificationSuggestion {
        content_role: Some(content_role.to_owned()),
        role_reason: Some(role_reason.to_owned()),
        categories: suggestions,
        tags,
        summary,
    })
}

fn role_suggestion(kind: &str, extension: &str) -> (&'static str, &'static str) {
    match kind {
        "code" => ("code", "源代码扩展名通常表示代码或代码片段"),
        "prompt" => ("prompt", "文件名符合 Prompt 文件约定"),
        "markdown" => ("note", "Markdown 通常用于笔记或说明"),
        "pdf" | "document" => ("reference", "文档格式通常作为参考资料"),
        _ if matches!(extension, "log") => ("troubleshooting", "日志文件通常用于排错记录"),
        _ => ("other", "当前格式没有更明确的内容角色规则"),
    }
}

fn language_category_match(category: &str, extension: &str, kind: &str) -> bool {
    matches!(
        (category, extension),
        ("rust", "rs")
            | ("python", "py")
            | ("javascript", "js")
            | ("javascript", "jsx")
            | ("typescript", "ts")
            | ("typescript", "tsx")
            | ("java", "java")
            | ("go", "go")
            | ("sqlite", "sql")
    ) || (kind == "prompt" && matches!(category, "prompts" | "prompt"))
}

fn tag_suggestions(extension: &str, kind: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let language = match extension {
        "rs" => Some("Rust"),
        "py" => Some("Python"),
        "ts" | "tsx" => Some("TypeScript"),
        "js" | "jsx" => Some("JavaScript"),
        "java" => Some("Java"),
        "go" => Some("Go"),
        "sql" => Some("SQL"),
        _ => None,
    };
    if let Some(language) = language {
        tags.push(language.to_owned());
    }
    if kind == "prompt" {
        tags.push("Prompt".to_owned());
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::{language_category_match, role_suggestion, tag_suggestions};

    #[test]
    fn suggests_roles_languages_and_tags_without_ai() {
        assert_eq!(role_suggestion("code", "rs").0, "code");
        assert!(language_category_match("rust", "rs", "code"));
        assert!(language_category_match("prompts", "md", "prompt"));
        assert_eq!(tag_suggestions("py", "code"), vec!["Python"]);
    }
}
