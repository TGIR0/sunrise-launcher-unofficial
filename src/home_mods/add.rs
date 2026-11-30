//! The tabs' Add file button and their empty states. On the Mods tab a file is a `.smod`, read
//! and installed through the Add from source sheet (so the unreviewed-code warning comes
//! first); on the Packs and Shaders tabs it is a pack, copied into the profile's pack folder.
use super::*;

impl Launcher {
    /// The header's action: a compact secondary with a plus.
    pub(super) fn add_file_button(
        &self,
        collection: Collection,
        id: &'static str,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        tabs::action(id, tr("Add file"), "plus-sign", compact).on_click(cx.listener(
            move |this, _: &ClickEvent, _, cx| {
                match collection.pack_kind() {
                    Some(kind) => this.add_pack_files(kind, cx),
                    None => this.add_smod_file(cx),
                }
                cx.notify();
            },
        ))
    }

    /// A tab with nothing in it: what it is for, over Install and Add file (`actions`), which
    /// leave the tab row while it is empty, as Worlds does with its buttons.
    pub(super) fn home_installed_empty(
        &mut self,
        collection: Collection,
        actions: Stateful<Div>,
    ) -> Div {
        let (title, line) = match collection {
            Collection::Resource => (
                tr("No resource packs yet"),
                tr("Resource packs you add to this profile show up here."),
            ),
            Collection::Shader => (
                tr("No shaders yet"),
                tr("Shader packs you add to this profile show up here."),
            ),
            Collection::Mods => (
                tr("No mods yet"),
                tr("Mods you add to this profile show up here."),
            ),
        };
        crate::widgets::feedback::empty_state(title, line, Some(actions.into_any_element()))
    }
}
