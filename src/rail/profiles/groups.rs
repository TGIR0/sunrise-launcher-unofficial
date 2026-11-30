//! A group's heading in the sidebar's list: its name, how many it holds when folded, and the
//! buttons that slide in under the pointer (a new profile in the group, the group's menu).
use super::*;

/// What a group heading's button is: its `key`, the heading `hover_id` whose pointer brings it
/// in, how far its right edge is from the heading's (`right`), its tooltip `tip`, and whether
/// what it opened is up (`busy`: the tooltip stays away).
struct GroupButton<'a> {
    key: SharedString,
    hover_id: &'a SharedString,
    right: f32,
    busy: bool,
    tip: SharedString,
}

/// A group button's size.
const GROUP_BUTTON: (f32, f32) = (24., 22.);

/// One small button on a group's heading: `mark` slides in from the right and fades in while the
/// pointer is on the heading (see `track_hover`), as a profile's dots do, and the button itself
/// is over it, clear until the keyboard has it. `press` runs on a click, which never reaches the
/// heading (that folds the group).
fn group_button(
    button: GroupButton<'_>,
    mark: impl Fn() -> AnyElement + Clone + 'static,
    press: impl Fn(gpui::Bounds<gpui::Pixels>, &mut Launcher, &mut Context<Launcher>) + 'static,
    cx: &mut Context<Launcher>,
) -> Vec<AnyElement> {
    let (wide, high) = GROUP_BUTTON;
    let GroupButton {
        key,
        hover_id,
        right,
        busy,
        tip,
    } = button;
    let fade = group_button_fade(&key, hover_id, right, mark.clone());
    let bounds = Rc::new(Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
    let read_bounds = bounds.clone();
    let pressed = div()
        .id(key)
        .reach()
        .absolute()
        .top_0()
        .right(px(right))
        .w(px(wide))
        .h(px(high))
        .opacity(0.)
        .focus(|s| s.text_bg(crate::widgets::focus::focus_mark()).opacity(1.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
        .tooltip(crate::widgets::tooltip::tip_unless(busy, tip))
        .child(mark())
        .child(
            gpui::canvas(move |at, _, _| bounds.set(at), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, _, cx| {
            press(read_bounds.get(), this, cx);
            cx.notify();
        }));
    vec![fade, pressed.into_any_element()]
}

/// A group button's `mark` on its lit plate, sliding in from the right and fading in while the
/// pointer is on the heading `hover_id`. It sits in its own keyed box, so two on one heading play
/// under their own animation ids.
fn group_button_fade(
    key: &SharedString,
    hover_id: &SharedString,
    right: f32,
    mark: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    let (wide, high) = GROUP_BUTTON;
    let hover = rgb(palette().hover);
    let plate = SharedString::from(format!("{key}-plate"));
    let fade = crate::widgets::hover_fade(
        hover_id,
        || {
            div()
                .absolute()
                .top_0()
                .w(px(wide))
                .h(px(high))
                .flex()
                .items_center()
                .justify_center()
                .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
        },
        move |d, v| {
            let v = v.clamp(0., 1.);
            d.right(px(right - DOTS_SLIDE * (1. - v)))
                .opacity(v)
                .child(
                    div()
                        .id(plate.clone())
                        .absolute()
                        .inset_0()
                        .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
                        .hover(move |d| d.bg(hover)),
                )
                .child(mark())
        },
    );
    div()
        .id(SharedString::from(format!("{key}-fade")))
        .absolute()
        .inset_0()
        .child(fade)
        .into_any_element()
}

/// The buttons of a group's heading, which slide in from the right: a plus (a new profile in the
/// group, which the "…" menu no longer lists) and the dots, which open the group's menu under
/// them.
fn group_actions(
    group: &str,
    hover_id: &SharedString,
    busy: bool,
    locked: Option<&'static str>,
    cx: &mut Context<Launcher>,
) -> Vec<AnyElement> {
    let ink = rgb(crate::paint::palette().chrome_text);
    let named = group.to_owned();
    let mut buttons = group_button(
        GroupButton {
            key: SharedString::from(format!("group-actions-{group}")),
            hover_id,
            right: 4.,
            busy,
            tip: tr("Group actions").into(),
        },
        move || dots_mark(ink).into_any_element(),
        move |button, this, _| this.open_group_menu_under(&named, button),
        cx,
    );
    let added = group.to_owned();
    let plus = group_button(
        GroupButton {
            key: SharedString::from(format!("group-add-{group}")),
            hover_id,
            right: 4. + 24. + 2.,
            busy,
            tip: locked
                .unwrap_or_else(|| tr("New profile in this group"))
                .into(),
        },
        move || crate::widgets::icons::line("plus-sign", 14., ink.into()).into_any_element(),
        move |_, this, cx| {
            if this.profile_lock().is_none() {
                this.close_profile_action();
                this.new_profile_in_group(&added, cx);
            }
        },
        cx,
    );
    buttons.extend(plus);
    buttons
}

impl Launcher {
    /// A group's heading: its name (and how many profiles it holds when it is folded), over its
    /// first profile; pressing it folds the group. With the sidebar folded, a short rule that
    /// still marks where a group begins. The pointer on it slides in the button that opens the
    /// group's menu, as the pointer on a profile does.
    pub(super) fn group_heading(
        &self,
        look: Look,
        group: &str,
        members: usize,
        open: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = palette();
        let labelled = look.open > 0.;
        let hover_id = SharedString::from(format!("group-entry-{group}"));
        let busy = self.group_busy_with(group);
        let dots = labelled && actions_shown(look.open) && !self.location_unavailable;
        let mut heading = div()
            .id(hover_id.clone())
            .relative()
            .flex_none()
            .h(px(22.))
            .mt(px(6.))
            .px(px(9.))
            .flex()
            .items_end()
            .truncate()
            .text_size(px(crate::tokens::SMALL))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(p.chrome_muted))
            .opacity(label_opacity(look.open))
            .when(!labelled, |d| {
                d.h(px(1.))
                    .mt(px(4.))
                    .mx(px(8.))
                    .bg(rgb(p.chrome_muted))
                    .opacity(0.5)
            });
        if !labelled {
            return heading;
        }
        let toggled = group.to_owned();
        heading = heading
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(&toggled, cx)))
            .child(div().min_w_0().truncate().child(group.to_owned()))
            // How many it holds fades in as the group folds and out as it opens.
            .when(open < 1., |d| {
                d.child(
                    div()
                        .flex_none()
                        .ml(px(6.))
                        .opacity(0.7 * (1. - open))
                        .child(members.to_string()),
                )
            });
        if dots {
            heading = crate::widgets::track_hover(heading, hover_id.clone())
                .pr(px(56.))
                .children(group_actions(
                    group,
                    &hover_id,
                    busy,
                    self.profile_lock(),
                    cx,
                ));
            // The dots stay out while the menu they opened, or a dialog it led to, is open.
            crate::widgets::pin_hover(&hover_id, busy);
        }
        heading
    }
}
