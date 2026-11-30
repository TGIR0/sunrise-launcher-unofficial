//! Copying: the clipboard write every copy goes through, and the toast that says what it copied.

use gpui::App;

/// How a copy is said: with the text copied, or none for a picture.
type SayCopy = fn(Option<&str>);

thread_local! {
    /// What says a copy was made, with its text (none for a picture): the window's toast, handed
    /// in once as the window starts (`say_copies_with`). The toasts sit above this module, so it
    /// doesn't name them.
    static SAY: std::cell::Cell<Option<SayCopy>> = const { std::cell::Cell::new(None) };
}

/// Sets what says a copy was made: the window's toast.
pub(crate) fn say_copies_with(say: SayCopy) {
    SAY.set(Some(say));
}

/// Says that `text` (none for a picture) was copied, when the window has said how.
pub(crate) fn say_copied(text: Option<&str>) {
    if let Some(say) = SAY.get() {
        say(text);
    }
}

/// Copies to the clipboard, or into `SUNRISE_LAUNCHER_CLIPBOARD` when a test run sets it
/// (`sunrise_launcher::desktop_seams`).
pub(crate) fn copy_to_clipboard(cx: &mut App, item: gpui::ClipboardItem) {
    say_copied(item.text().as_deref());
    copy_quietly(cx, item);
}

/// Copies like [`copy_to_clipboard`] without its toast, for a button that shows the copy itself.
pub(crate) fn copy_quietly(cx: &mut App, item: gpui::ClipboardItem) {
    if let Some(file) = sunrise_launcher::desktop_seams::clipboard_file() {
        let bytes = match item.entries().first() {
            Some(gpui::ClipboardEntry::Image(image)) => image.bytes.clone(),
            _ => item.text().unwrap_or_default().into_bytes(),
        };
        if let Err(e) = std::fs::write(&file, bytes) {
            sunrise_launcher::elog!("{}: {e}", file.display());
        }
        return;
    }
    cx.write_to_clipboard(item);
}
