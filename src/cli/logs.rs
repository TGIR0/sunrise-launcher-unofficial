//! `logs`, `share-log`, `unshare-log` and `bug-report`: the game's log, shared privately or not.
use super::*;

pub(super) fn show(lines: usize, crash: bool, as_json: bool) -> Result<(), Error> {
    let (path, text) = backend::read_logs(lines, crash)?;
    if as_json {
        json(serde_json::json!({ "path": path, "text": text }));
    } else {
        print!("{text}");
    }
    Ok(())
}

pub(super) fn share(instance: Option<String>, as_json: bool) -> Result<(), Error> {
    use sunrise_launcher::game_log::{self, store};
    let i = match instance {
        Some(name) => instances::find(&name)?,
        None => instances::selection()?,
    };
    let path = i.home.join("logs/latest.log");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let names = game_log::names(&[&i.home, &backend::game_home()]);
    let text = game_log::private(&text, dirs::home_dir().as_deref(), &names);
    let shared = game_log::share(&game_log::api(), &text)?;
    // Keep the delete token where the window's "Shared" popover finds it too; the link is
    // already shared, so a store that can't be written is no reason to fail.
    let _ = store::record(
        &store::path(),
        store::Entry::new(&shared, store::now(), &i.name, "latest.log"),
    );
    if as_json {
        json(serde_json::json!({
            "url": shared.url, "delete": format!("{}:{}", shared.id, shared.token),
        }));
    } else {
        println!("{}", shared.url);
        println!(
            "Delete it: sunrise-launcher unshare-log {}:{}",
            shared.id, shared.token
        );
    }
    Ok(())
}

pub(super) fn unshare(shared: String) -> Result<(), Error> {
    use sunrise_launcher::game_log::{self, store};
    let path = store::path();
    // A bare id is looked up among the logs this launcher shared; `<id>:<token>` works as before.
    let (id, token) = match shared.split_once(':') {
        Some((id, token)) => (id.to_string(), token.to_string()),
        None => {
            let kept = store::load(&path);
            let entry = kept
                .iter()
                .find(|e| e.id == shared)
                .ok_or("Give the \"<id>:<token>\" share-log printed.")?;
            (entry.id.clone(), entry.token.clone())
        }
    };
    let done = game_log::unshare(
        &game_log::api(),
        &game_log::Shared {
            url: String::new(),
            id: id.clone(),
            token,
        },
    );
    store::forget_if_deleted(&path, &id, &done)?;
    done?;
    println!("Deleted the shared log {id}.");
    Ok(())
}

pub(super) fn bug_report(text: String, log: bool, as_json: bool) -> Result<(), Error> {
    let path = sunrise_launcher::bug_report::write(&text, log)?;
    if as_json {
        json(serde_json::json!({ "path": path }));
    } else {
        println!(
            "Wrote {}: read it, then attach it to your issue.",
            path.display()
        );
    }
    Ok(())
}
