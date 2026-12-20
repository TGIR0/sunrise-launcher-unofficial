//! Editing an instance's choices, and keeping its build choice in step with its profile.
use super::*;

pub(super) fn apply_committed_choice(
    data: &Path,
    meta: &mut Meta,
    choice: &crate::managed_play::CommittedBuildChoice,
    base_tag: Option<&str>,
) -> bool {
    if meta.reflects_build_choice(choice.id) {
        return false;
    }
    meta.version = choice.version.clone();
    if let Some(channel) = choice.channel {
        meta.channel = Some(channel);
    }
    let line_of = |tag: &str| crate::managed_play::installed_game_line_at(data, tag);
    if let Some(line) = base_tag
        .and_then(line_of)
        .or_else(|| choice.version.as_deref().and_then(line_of))
    {
        meta.game_line = Some(line);
    }
    meta.note_build_choice(choice.id);
    true
}

pub(super) fn active_at(data: &Path, home: &Path) -> Option<crate::managed_play::Active> {
    crate::managed_play::try_display_active_at(data, home)
        .ok()
        .flatten()
}

pub(super) fn pending_build_choice(
    data: &Path,
    home: &Path,
) -> Option<(crate::managed_play::CommittedBuildChoice, String)> {
    let active = active_at(data, home)?;
    Some((active.build_choice()?.clone(), active.base().to_owned()))
}

/// Persists a switch's already-committed channel or pin choice into `instances.json`.
pub(crate) fn sync_build_choice(
    id: &str,
    home: &Path,
    choice: &crate::managed_play::CommittedBuildChoice,
) -> Result<(), String> {
    let data = backend::data_dir();
    let base_tag = active_at(&data, home)
        .filter(|active| active.build_choice().is_some_and(|c| c.id == choice.id))
        .map(|active| active.base().to_owned());
    Store::mutate(&data, |store| {
        let meta = store
            .instances
            .entry(id.to_owned())
            .or_insert_with(|| initial_choices(home).unwrap_or_default());
        apply_committed_choice(&data, meta, choice, base_tag.as_deref());
        Ok(())
    })
}

/// Changes what the player chose about an instance: its name, icon or group. No folder moves.
pub fn edit(query: &str, change: impl FnOnce(&mut Meta)) -> Result<Instance, String> {
    let game_home = backend::game_home();
    let data = backend::data_dir();
    register_profile_names(&list_in(&game_home, &data));
    let mut proposed_name = None;
    let result = edit_in(&game_home, &data, query, |meta| {
        change(meta);
        proposed_name = meta.name.clone();
    });
    if let Some(name) = proposed_name {
        crate::launcher_log::hide_profile_name(&name);
    }
    if let Ok(instance) = &result {
        register_profile(instance);
    }
    result
}

pub(super) fn edit_in(
    game_home: &Path,
    data: &Path,
    query: &str,
    change: impl FnOnce(&mut Meta),
) -> Result<Instance, String> {
    let all = list_in(game_home, data);
    let instance = find_in(&all, query)?;
    Store::mutate(data, |store| {
        let meta = store
            .instances
            .entry(instance.id.clone())
            .or_insert_with(|| initial_choices(&instance.home).unwrap_or_default());
        if instance.kind != Kind::Pack {
            if let Some((choice, base_tag)) = pending_build_choice(data, &instance.home) {
                apply_committed_choice(data, meta, &choice, Some(&base_tag));
            }
        }
        change(meta);
        meta.name = meta.name.take().map(|n| n.trim().to_string());
        meta.group = meta
            .group
            .take()
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty());
        if let Some(name) = meta.name.clone() {
            if name.is_empty() {
                return Err(crate::i18n::tr("A profile needs a name.").into());
            }
            // Only a new name is checked: an import can share a name, and changing anything
            // else about it must still work.
            let renamed = !name.eq_ignore_ascii_case(&instance.name);
            if renamed
                && all.iter().any(|i| {
                    i.id != instance.id
                        && store
                            .instances
                            .get(&i.id)
                            .and_then(|m| m.name.as_deref())
                            .unwrap_or(&i.name)
                            .eq_ignore_ascii_case(&name)
                })
            {
                return Err(name_taken(&name));
            }
        }
        Ok(())
    })?;
    find_in(&list_in(game_home, data), &instance.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_imported(data: &Path, tag: &str, base: &str, mc_version: &str) {
        let dir = data.join("versions").join(tag);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(crate::build_import::RECORD),
            serde_json::json!({ "base": base, "file": "sunrise-client" }).to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("research-lock.json"),
            serde_json::json!({ "minecraft": { "version": mc_version } }).to_string(),
        )
        .unwrap();
    }

    #[test]
    fn apply_committed_choice_resolves_imported_build_game_line_from_metadata() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let home = root.path().join("home");
        let tag = "imported-2026-12-20-2b3c4d5";
        write_imported(&data, tag, "26.4.1-0.1.0", "26.4.1");

        let mut meta = Meta::default();
        meta.game_line = GameLine::parse("26.4");
        let choice =
            crate::managed_play::CommittedBuildChoice::new(None, Some(tag.to_owned())).unwrap();
        assert!(apply_committed_choice(&data, &mut meta, &choice, Some(tag)));
        assert_eq!(meta.game_line, GameLine::parse("26.4.1"));

        let opaque_tag = "imported-2026-12-20-9a8b7c6";
        write_imported(&data, opaque_tag, "dev-local", "26.4.1");
        let mut opaque_meta = Meta::default();
        opaque_meta.game_line = GameLine::parse("26.4");
        let opaque_choice =
            crate::managed_play::CommittedBuildChoice::new(None, Some(opaque_tag.to_owned()))
                .unwrap();
        assert!(apply_committed_choice(
            &data,
            &mut opaque_meta,
            &opaque_choice,
            Some(opaque_tag),
        ));
        assert_eq!(opaque_meta.game_line, GameLine::parse("26.4.1"));

        let instance_home = home.join("instances/imported-2641");
        fs::create_dir_all(instance_home.join("mod-browser")).unwrap();
        let mut active: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/active-build-v1.2.0.json"
        ))
        .unwrap();
        active["base"]["tag"] = serde_json::json!(tag);
        active["executable"]["tag"] = serde_json::json!(tag);
        fs::write(
            instance_home.join("mod-browser/active-build.json"),
            serde_json::to_vec(&active).unwrap(),
        )
        .unwrap();
        let listed = list_in(&home, &data);
        let found = find_in(&listed, "imported-2641").unwrap();
        assert_eq!(found.game_line.as_str(), "26.4.1");
    }
}
