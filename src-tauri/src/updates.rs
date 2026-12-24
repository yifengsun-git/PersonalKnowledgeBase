use crate::models::ApiError;
use serde::{Deserialize, Serialize};
use std::time::Duration;

// Keep this aligned with the release tag, installer and frontend version.
pub const RELEASE_VERSION: &str = "1.0.1";
const RELEASES: &str =
    "https://api.github.com/repos/yifengsun-git/PersonalKnowledgeBase/releases?per_page=100";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    current_version: String,
    latest_version: String,
    update_available: bool,
    release_url: String,
}

fn select_update(current: &str, releases: &[Release]) -> Result<UpdateInfo, ApiError> {
    let current = semver::Version::parse(current)
        .map_err(|_| ApiError::new("invalid_version", "当前软件版本无效。"))?;
    let latest = releases
        .iter()
        .filter(|r| !r.draft)
        .filter(|r| !current.pre.is_empty() || !r.prerelease)
        .filter_map(|r| {
            semver::Version::parse(r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name)).ok()
        })
        .filter(|v| !current.pre.is_empty() || v.pre.is_empty())
        .max()
        .ok_or_else(|| ApiError::new("no_release", "暂时没有可用的发布版本，请稍后再试。"))?;
    Ok(UpdateInfo {
        current_version: current.to_string(),
        latest_version: latest.to_string(),
        update_available: latest > current,
        release_url: format!(
            "https://github.com/yifengsun-git/PersonalKnowledgeBase/releases/tag/v{latest}"
        ),
    })
}

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateInfo, ApiError> {
    let result = async {
        let client = reqwest::Client::builder()
            .user_agent("PKB-update-check")
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .build()?;
        let releases = client
            .get(RELEASES)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json::<Vec<Release>>()
            .await?;
        Ok::<_, reqwest::Error>(releases)
    }
    .await
    .map_err(|_| {
        ApiError::new(
            "update_check_failed",
            "检查更新失败：请检查网络，或稍后重试（GitHub 可能限流）。本地资料不受影响。",
        )
    })?;
    select_update(RELEASE_VERSION, &result)
}

#[tauri::command]
pub fn open_update_download(version: String) -> Result<(), ApiError> {
    let parsed = semver::Version::parse(&version)
        .map_err(|_| ApiError::new("invalid_version", "发布版本无效。"))?;
    let url =
        format!("https://github.com/yifengsun-git/PersonalKnowledgeBase/releases/tag/v{parsed}");
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("explorer.exe").arg(&url).spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(&url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(&url).spawn();
    result.map(|_| ()).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires GitHub network access"]
    fn checks_the_public_github_release_endpoint() {
        let info = tauri::async_runtime::block_on(check_for_updates()).unwrap();
        assert_eq!(info.current_version, RELEASE_VERSION);
        assert!(info
            .release_url
            .starts_with("https://github.com/yifengsun-git/PersonalKnowledgeBase/releases/tag/v"));
    }
    fn release(tag: &str, draft: bool, prerelease: bool) -> Release {
        Release {
            tag_name: tag.into(),
            draft,
            prerelease,
        }
    }
    #[test]
    fn compares_beta_revisions_and_ignores_drafts_and_invalid_tags() {
        let list = vec![
            release("v0.1.0-beta.2", false, true),
            release("v0.1.0-beta.10", false, true),
            release("v9.0.0", true, false),
            release("bad", false, false),
        ];
        let result = select_update("0.1.0-beta.3", &list).unwrap();
        assert!(result.update_available);
        assert_eq!(result.latest_version, "0.1.0-beta.10");
    }
    #[test]
    fn stable_channel_excludes_betas_and_does_not_downgrade() {
        let list = vec![
            release("v0.2.0-beta.1", false, true),
            release("v0.1.0", false, false),
        ];
        assert!(!select_update("0.1.0", &list).unwrap().update_available);
        assert!(!select_update("0.2.0", &list).unwrap().update_available);
        assert!(
            select_update("0.1.0-beta.3", &list)
                .unwrap()
                .update_available
        );
        assert!(select_update("0.1.0", &[]).is_err());
    }
}
