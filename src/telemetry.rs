use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::Path;

pub fn status() -> Value {
    json!({
        "enabled": false,
        "setting": false,
        "off_because": "disabled_in_build",
        "sends": false,
        "endpoint": "",
        "draft": null,
        "queued": [],
        "last_sent": null,
    })
}

pub fn purge_legacy_usage(app_dir: &Path) {
    if let Err(error) = std::fs::remove_dir_all(app_dir.join("telemetry"))
        && error.kind() != ErrorKind::NotFound
    {
        tracing::warn!("could not remove legacy usage data: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_status_reports_no_collection_or_sending() {
        let status = status();
        assert_eq!(status["enabled"], false);
        assert_eq!(status["setting"], false);
        assert_eq!(status["off_because"], "disabled_in_build");
        assert_eq!(status["sends"], false);
        assert_eq!(status["endpoint"], "");
        assert!(status["draft"].is_null());
        assert_eq!(status["queued"], json!([]));
        assert!(status["last_sent"].is_null());
    }

    #[test]
    fn purge_removes_only_legacy_usage_files() {
        let app_dir =
            std::env::temp_dir().join(format!("herdr-app-purge-usage-{}", std::process::id()));
        let usage_dir = app_dir.join("telemetry");
        let feedback_dir = app_dir.join("data/frame-feedback");
        std::fs::create_dir_all(usage_dir.join("queue")).unwrap();
        std::fs::create_dir_all(&feedback_dir).unwrap();
        for path in [
            "id",
            "today.json",
            "queue/2026-10-19.json",
            "last-sent.json",
            "running",
            "frozen",
        ] {
            std::fs::write(usage_dir.join(path), "old data").unwrap();
        }
        let settings = app_dir.join("settings.json");
        std::fs::write(&settings, r#"{"telemetry":true}"#).unwrap();
        let screenshot = feedback_dir.join("shot-test.png");
        std::fs::write(&screenshot, "feedback").unwrap();

        purge_legacy_usage(&app_dir);
        purge_legacy_usage(&app_dir);

        assert!(!usage_dir.exists());
        assert_eq!(
            std::fs::read_to_string(settings).unwrap(),
            r#"{"telemetry":true}"#
        );
        assert_eq!(std::fs::read_to_string(screenshot).unwrap(), "feedback");
        assert_eq!(status()["enabled"], false);
        assert_eq!(status()["sends"], false);
        std::fs::remove_dir_all(app_dir).unwrap();
    }
}
