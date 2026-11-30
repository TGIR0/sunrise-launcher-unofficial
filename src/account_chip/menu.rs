//! The account menu as drawn: the card under the chip, one row per account, and the submenu that
//! opens beside a row with that account's actions.
//!
//! The card is the shared menu look (`widgets::dropdown`, the profile menu): raised fill, line
//! border, `R_CONTROL` corners, 4 px padding, 32 px rows filled on hover. Each account row starts
//! with a chevron pointing left, the way its submenu opens; the pointer resting on the row, or a
//! press on the chevron, opens the submenu to the
//! left of the card (the card hangs from the window's right edge). It fades and slides in on
//! `QUICK`, and closes a moment after the pointer has left both the row and the submenu, so a path
//! across the gap between them doesn't lose it.
use super::*;
use crate::widgets::dropdown;
use gpui::{MouseButton, MouseDownEvent};
use std::time::Duration;

/// An account row: its face, and the name with its status right under it.
const ACCOUNT_ROW: f32 = 40.;
/// The most the card grows before its accounts scroll.
const CARD_MAX: f32 = 380.;
/// The submenu's width, and how far it sits from the card.
const SUB_WIDTH: f32 = 208.;
const SUB_GAP: f32 = 2.;
/// How long the pointer may be away from the row and the submenu before the submenu closes.
const LEAVE_DELAY: Duration = Duration::from_millis(220);
/// How far the submenu slides while it fades in.
const SLIDE: f32 = 4.;

/// One 32 px row: an icon and a label, filled on hover, a Tab stop.
fn item(id: impl Into<ElementId>, icon: &'static str, label: &str, ink: u32) -> Stateful<Div> {
    div()
        .id(id)
        .reach()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(MENU_ROW))
        .px(px(8.))
        .cursor_pointer()
        .text_size(px(tokens::LABEL))
        .text_color(rgb(ink))
        .hover(|s| s.bg(rgb(palette().hover)))
        .child(crate::widgets::icons::line(icon, 16., rgb(ink).into()))
        .child(label.to_string())
}

/// One of an account's actions as a menu row (`account_entries`), drawn the same wherever the
/// account's menu opens.
pub(crate) fn entry_item(entry: &Entry, id: impl Into<ElementId>) -> Stateful<Div> {
    let p = palette();
    item(
        id,
        entry.icon,
        entry.label,
        if entry.danger { p.danger } else { p.text },
    )
}

/// The shared menu card: raised fill, line border, 4 px padding.
pub(crate) fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .p(px(4.))
        .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
        .border_1()
        .border_color(palette().input_edge())
        .bg(rgb(palette().raised))
        .text_color(rgb(palette().text))
        .shadow_lg()
        .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
            cx.stop_propagation()
        })
}

impl Menu {
    /// The pointer entered `uuid`'s row: its submenu opens. Whether the open one changed.
    pub(super) fn hover_row(&mut self, uuid: &str) -> bool {
        self.row_hovered = Some(uuid.to_owned());
        self.open_submenu(uuid)
    }

    /// The pointer left `uuid`'s row. `Some(leaves)` when neither a row nor the submenu is hovered
    /// any more, so the caller starts a close timer with that count (GPUI can deliver the new
    /// row's enter before the old row's leave, and then nothing must close).
    pub(super) fn unhover_row(&mut self, uuid: &str) -> Option<u64> {
        if self.row_hovered.as_deref() == Some(uuid) {
            self.row_hovered = None;
        }
        self.leave()
    }

    /// The pointer entered `uuid`'s submenu.
    pub(super) fn hover_submenu(&mut self, uuid: &str) -> bool {
        self.sub_hovered = Some(uuid.to_owned());
        self.open_submenu(uuid)
    }

    /// The pointer left `uuid`'s submenu.
    pub(super) fn unhover_submenu(&mut self, uuid: &str) -> Option<u64> {
        if self.sub_hovered.as_deref() == Some(uuid) {
            self.sub_hovered = None;
        }
        self.leave()
    }

    /// `uuid`'s submenu is open, and no close timer still running may shut it. Whether the open
    /// one changed.
    fn open_submenu(&mut self, uuid: &str) -> bool {
        self.leaves += 1;
        if self.sub.as_deref() != Some(uuid) {
            self.sub = Some(uuid.to_owned());
            true
        } else {
            false
        }
    }

    /// Nothing is hovered: a close may be scheduled. `Some(leaves)` names that attempt.
    fn leave(&mut self) -> Option<u64> {
        if self.row_hovered.is_none() && self.sub_hovered.is_none() {
            self.leaves += 1;
            Some(self.leaves)
        } else {
            None
        }
    }

    /// The timer `leaves` started: closes only if nothing has been hovered since. Whether the
    /// open submenu went.
    pub(super) fn close_if_still_left(&mut self, leaves: u64) -> bool {
        self.leaves == leaves
            && self.row_hovered.is_none()
            && self.sub_hovered.is_none()
            && self.sub.take().is_some()
    }

    /// The pointer is on a row that has no submenu: the open one goes at once. Whether it went.
    pub(super) fn close_now(&mut self) -> bool {
        self.leaves += 1;
        self.row_hovered = None;
        self.sub_hovered = None;
        self.sub.take().is_some()
    }
}

impl Launcher {
    /// The pointer entered `uuid`'s row: open its submenu and cancel any pending close.
    fn row_enter(&mut self, uuid: &str, cx: &mut Context<Self>) {
        if self.account_menu.hover_row(uuid) {
            cx.notify();
        }
    }

    /// The pointer left `uuid`'s row: only schedule a close if neither a row nor the submenu is
    /// still hovered.
    fn row_leave(&mut self, uuid: &str, cx: &mut Context<Self>) {
        if let Some(leaves) = self.account_menu.unhover_row(uuid) {
            self.close_submenu_after(leaves, cx);
        }
    }

    /// The pointer entered `uuid`'s submenu.
    fn submenu_enter(&mut self, uuid: &str, cx: &mut Context<Self>) {
        if self.account_menu.hover_submenu(uuid) {
            cx.notify();
        }
    }

    /// The pointer left `uuid`'s submenu.
    fn submenu_leave(&mut self, uuid: &str, cx: &mut Context<Self>) {
        if let Some(leaves) = self.account_menu.unhover_submenu(uuid) {
            self.close_submenu_after(leaves, cx);
        }
    }

    /// The pointer is on a row that has no submenu: the open one goes at once.
    fn sub_close_now(&mut self, cx: &mut Context<Self>) {
        if self.account_menu.close_now() {
            cx.notify();
        }
    }

    /// The pointer left both the row and the submenu: close after a short while, unless the
    /// pointer has come back to either by then.
    fn close_submenu_after(&mut self, leaves: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LEAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.account_menu.close_if_still_left(leaves) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// One account's row: the chevron opens its submenu; press the face and name to play as it.
    fn account_row(&self, n: usize, row: Row, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = palette();
        let open = self.account_menu.sub.as_deref() == Some(row.uuid.as_str());
        let seen = self.account_menu.rows.clone();
        let (key, play, enter, toggle) = (
            row.uuid.clone(),
            row.uuid.clone(),
            row.uuid.clone(),
            row.uuid.clone(),
        );
        let main = div()
            .id(ElementId::named_usize("account-menu-play-as", n))
            .reach()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(6.))
            .cursor_pointer()
            .child(self.face(&row.uuid, FACE))
            .child(crate::widgets::label::name_over(
                row.name,
                tokens::LABEL,
                row.signed_out
                    .then(|| (SharedString::from(tr("Signed out")), p.warning)),
            ))
            .children(
                row.plays
                    .then(|| crate::widgets::icons::line("tick-02", 16., rgb(p.accent_ink).into())),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.account_action(Action::PlayAs(play.clone()));
                cx.notify();
            }));
        let chevron = div()
            .id(ElementId::named_usize("account-menu-more", n))
            .reach()
            .flex_none()
            .w(px(22.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(crate::widgets::icons::line(
                "arrow-left-01",
                14.,
                rgb(if open { p.text } else { p.muted }).into(),
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.account_menu.leaves += 1;
                let shut = this.account_menu.sub.as_deref() == Some(toggle.as_str());
                this.account_menu.sub = (!shut).then(|| toggle.clone());
                cx.notify();
            }));
        div()
            .id(ElementId::named_usize("account-menu-row", n))
            .flex_none()
            .flex()
            .items_center()
            .h(px(ACCOUNT_ROW))
            .pl(px(2.))
            .pr(px(4.))
            .rounded(crate::tokens::r(crate::tokens::R_SMALL))
            .when(open, |d| d.bg(rgb(p.hover)))
            .hover(|s| s.bg(rgb(p.hover)))
            .child(
                gpui::canvas(
                    move |bounds, _, _| {
                        seen.borrow_mut().insert(key.clone(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(chevron)
            .child(main)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.row_enter(&enter, cx);
                } else {
                    this.row_leave(&enter, cx);
                }
            }))
    }

    /// The actions for `row`'s account, in a card beside the menu. None until a row is open.
    fn account_submenu(&self, right: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette();
        let uuid = self.account_menu.sub.clone()?;
        let listed = rows(&self.accounts, &self.auth_status);
        let total = listed.len();
        let index = listed.iter().position(|r| r.uuid == uuid)?;
        let row = listed.into_iter().nth(index)?;
        let at = self.account_menu.rows.borrow().get(&uuid).copied()?;
        let top = f32::from(at.top()) - 4.;
        let base = right + MENU_WIDTH + SUB_GAP;
        let mut list = card()
            .id("account-submenu")
            .absolute()
            .w(px(SUB_WIDTH))
            .child(
                div()
                    .flex_none()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(2.))
                    .truncate()
                    .text_size(px(tokens::SMALL))
                    .text_color(rgb(p.muted))
                    .child(row.name.clone()),
            );
        for entry in account_entries(&row, index, total) {
            if entry.rule_before {
                list = list.child(dropdown::rule());
            }
            let action = entry.action.clone();
            list = list.child(entry_item(&entry, entry.id).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.account_entry(action.clone(), cx);
                    cx.notify();
                },
            )));
        }
        let list = list
            .on_hover(cx.listener({
                let uuid = uuid.clone();
                move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.submenu_enter(&uuid, cx);
                    } else {
                        this.submenu_leave(&uuid, cx);
                    }
                }
            }))
            .with_animation(
                SharedString::from(format!("account-sub-in-{uuid}")),
                crate::motion::eased(sunrise_launcher_theme::QUICK),
                move |d, t| d.opacity(t).top(px(top)).right(px(base - SLIDE * (1. - t))),
            )
            .into_any_element();
        Some(list)
    }

    /// The menu, as the layer the frame draws over the page; none while it is closed or the
    /// sign-in it started is in front.
    pub(crate) fn account_menu(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !shows(self.ui.sheet, self.sign_in_screen.open) {
            self.account_menu.sub = None;
            self.account_menu.row_hovered = None;
            self.account_menu.sub_hovered = None;
            return None;
        }
        let (top, right) = place(self.account_menu.chip.get(), self.window_width);
        let mut list = div()
            .id("account-menu-list")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&crate::widgets::scrolls::scrolls("account-menu"));
        for (n, row) in rows(&self.accounts, &self.auth_status)
            .into_iter()
            .enumerate()
        {
            list = list.child(self.account_row(n, row, cx));
        }
        let submenu = self.account_submenu(right, cx);
        let act = |id: &'static str, icon: &'static str, label: &str, action: Action| {
            item(id, icon, label, palette().text)
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.sub_close_now(cx);
                    }
                }))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.account_action(action.clone());
                    cx.notify();
                }))
        };
        let card = card()
            .id("account-menu-card")
            .absolute()
            .top(px(top))
            .right(px(right))
            .w(px(MENU_WIDTH))
            .max_w(px((self.window_width - 2. * EDGE).max(0.)))
            .max_h(px((self.window_height - top - EDGE).clamp(0., CARD_MAX)))
            .child(
                div()
                    .flex_none()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(2.))
                    .text_size(px(tokens::SMALL))
                    .text_color(rgb(palette().muted))
                    .child(tr("Play as")),
            )
            .child(list)
            .child(dropdown::rule())
            .child(act(
                "account-menu-add",
                "plus-sign",
                tr("Add another account"),
                Action::Add,
            ))
            .child(act(
                "account-menu-manage",
                "user",
                tr("Manage accounts"),
                Action::Manage,
            ))
            .child(act(
                "account-menu-settings",
                "settings-01",
                tr("Settings"),
                Action::Settings,
            ))
            // As the dropdown's menu: it fades in from 4 px nearer the chip.
            .with_animation(
                "account-menu-in",
                crate::motion::eased(sunrise_launcher_theme::QUICK),
                move |d, t| d.opacity(t).top(px(top - SLIDE * (1. - t))),
            );
        Some(
            div()
                .id("account-menu")
                .absolute()
                .inset_0()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                // On the layer, which has the keyboard until a row does.
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    let back = match ev.keystroke.key.as_str() {
                        "down" => false,
                        "up" => true,
                        _ => return,
                    };
                    this.step_in_layer(back, window, cx);
                    cx.stop_propagation();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_sheet();
                        cx.notify();
                    }),
                )
                .child(card)
                .children(submenu),
        )
    }
}
