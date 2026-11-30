//! The order the player gave the profiles in the sidebar, within their group.
use super::*;

/// Moves the profile `query` one place up or down among the profiles of its group, in the order
/// the sidebar shows them. The default profile moves like any other; a profile already at the end
/// it is sent to stays where it is.
pub fn move_profile(query: &str, up: bool) -> Result<(), ProfileError> {
    move_profile_in(&backend::game_home(), &backend::data_dir(), query, up)
}

/// Whether `target` has a place above and below it among the profiles of its group in `list`, the
/// order the sidebar shows. The default profile is no different from the rest; a profile alone in
/// its group has nowhere to go.
pub fn move_options(list: &[Instance], target: &Instance) -> (bool, bool) {
    let group: Vec<&Instance> = list.iter().filter(|i| i.group == target.group).collect();
    let at = group.iter().position(|i| i.id == target.id);
    (
        at.is_some_and(|n| n > 0),
        at.is_some_and(|n| n + 1 < group.len()),
    )
}

pub(super) fn move_profile_in(
    game_home: &Path,
    data: &Path,
    query: &str,
    up: bool,
) -> Result<(), ProfileError> {
    let all = list_in(game_home, data);
    let instance = find_in(&all, query)?;
    // The whole group is written back with its places, the default profile's too, so a profile
    // that was never moved keeps the place the list showed it in until now.
    let mut group: Vec<&Instance> = all.iter().filter(|i| i.group == instance.group).collect();
    let Some(at) = group.iter().position(|i| i.id == instance.id) else {
        return Ok(());
    };
    let Some(with) =
        (if up { at.checked_sub(1) } else { Some(at + 1) }).filter(|n| *n < group.len())
    else {
        return Ok(());
    };
    group.swap(at, with);
    Store::mutate(data, |store| {
        for (place, member) in group.iter().enumerate() {
            let meta = store
                .instances
                .entry(member.id.clone())
                .or_insert_with(|| initial_choices(&member.home).unwrap_or_default());
            meta.order = Some(u32::try_from(place).unwrap_or(u32::MAX));
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests;
