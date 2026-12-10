//! Port of `gui/desktop_notify.py` — desktop push notification for
//! batch-complete events. Falls through each backend silently: notifying must
//! never be able to crash a finished translation run.
//!
//! On Linux the freedesktop notification daemon is the path (`notify-send`,
//! then `dbus-send`). On other platforms (and when neither binary exists) this
//! is a no-op — the Qt tray balloon has no egui equivalent, and the batch
//! summary in the status bar/toast carries the same information.

/// Send a desktop notification. Never panics, never blocks meaningfully.
pub fn send_notification(title: &str, body: &str, timeout_ms: u32) {
    if try_notify_send(title, body, timeout_ms) {
        return;
    }
    try_dbus_send(title, body, timeout_ms);
}

fn try_notify_send(title: &str, body: &str, timeout_ms: u32) -> bool {
    run(
        "notify-send",
        &[
            "-t",
            &timeout_ms.to_string(),
            title,
            body,
        ],
    )
}

fn try_dbus_send(title: &str, body: &str, timeout_ms: u32) -> bool {
    // dbus-send with a 2000 ms reply timeout keeps a stuck daemon from hanging
    // the caller
    run(
        "dbus-send",
        &[
            "--session",
            "--type=method_call",
            "--print-reply",
            "--reply-timeout=2000",
            "--dest=org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications.Notify",
            "string:bethesda-strings-editor",
            "uint32:0",
            "string:",
            &format!("string:{title}"),
            "string:",
            &format!("string:{body}"),
            "array:string:",
            &format!("int32:{timeout_ms}"),
        ],
    )
}

fn run(binary: &str, args: &[&str]) -> bool {
    match std::process::Command::new(binary).args(args).output() {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_never_panics_on_a_missing_backend() {
        // a binary name that cannot exist must return false rather than
        // panicking or hanging; a machine with notify-send installed may
        // legitimately report true, so that is not asserted
        assert!(!run("definitely-not-a-binary-3f8a", &["x"]));
    }

    #[test]
    fn send_notification_is_silent_when_everything_is_absent() {
        // on CI (no notification daemon) this must simply do nothing
        send_notification("Batch complete", "12 strings", 500);
    }
}
