//! Complete translated log messages shared by workers and the log demo.
use ltbox_core::i18n::format_template;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tone {
    Error,
    Warning,
    Success,
    Section,
}

/// Classify incoming log text, including native worker output and localized messages.
pub(crate) fn tone(line: &str) -> Option<Tone> {
    let lower = line.trim().to_lowercase();
    if lower.starts_with("====") {
        return Some(Tone::Section);
    }
    let contains = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if contains(&[
        "thất bại",
        "lỗi:",
        "lỗi khi",
        "không thành công",
        "unsuccessful",
        "[lỗi]",
        "không thể",
        "timeout",
        "timed out",
        "denied",
        "erreur :",
        "ошибка",
        "エラー",
        "오류",
        "错误",
        "失敗",
        "失败",
        "실패",
        "✗",
        "❌",
    ]) || (!lower.starts_with("0 errors")
        && !contains(&["no errors", "no error", "error: 0"])
        && lower.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word,
                "error" | "errors" | "fatal" | "failed" | "failure" | "fail" | "panic" | "err"
            )
        }))
    {
        Some(Tone::Error)
    } else if contains(&[
        "[warn]",
        "warning",
        "warn:",
        "cảnh báo",
        "chú ý",
        "avertissement",
        "警告",
        "경고",
        "предупреждение",
        "⚠",
    ]) {
        Some(Tone::Warning)
    } else if contains(&[
        "[ok]",
        "success",
        "completed",
        "thành công",
        "hoàn tất",
        "sẵn sàng",
        "réussi",
        "成功",
        "성공",
        "успешно",
        "✓",
        "✅",
    ]) || matches!(lower.as_str(), "ok" | "done" | "ready")
    {
        Some(Tone::Success)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LiveLabels {
    pub(crate) closing_dump: String,
    pub(crate) flash_completed: String,
    pub(crate) adb_no_kver: String,
    backup_saved: String,
    root_resolved: String,
    root_backup_copy: String,
}

impl LiveLabels {
    pub(crate) fn new(t: impl Fn(&str) -> String) -> Self {
        Self {
            closing_dump: t("live_closing_dump_session"),
            flash_completed: t("live_flash_completed"),
            adb_no_kver: t("live_adb_no_kver"),
            backup_saved: t("live_backup_saved"),
            root_resolved: t("live_root_resolved"),
            root_backup_copy: t("live_root_backup_copy"),
        }
    }
    pub(crate) fn backup_saved(&self, path: &Path) -> String {
        format_template(&self.backup_saved, &[("path", path.display().to_string())])
    }
    pub(crate) fn root_resolved(&self, partitions: &str, lun: u8) -> String {
        format_template(
            &self.root_resolved,
            &[("partitions", partitions.into()), ("lun", lun.to_string())],
        )
    }
    pub(crate) fn root_backup_copy(&self, images: &str, path: &Path) -> String {
        format_template(
            &self.root_backup_copy,
            &[
                ("images", images.into()),
                ("path", path.display().to_string()),
            ],
        )
    }
}
