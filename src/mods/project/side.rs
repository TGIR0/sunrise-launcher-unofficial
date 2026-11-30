//! The side column of a registry mod's page: one action card (the version and whether it fits,
//! the install button, the links), the plain facts, who reviewed it and where its code lives, and
//! the ratings.
use super::look::{action_card, muted};
use super::model::discover_v2::V2Page;
use super::model::SourceLink;
use super::*;
use crate::widgets::button::{button, Look, Size, Style};
use gpui::Hsla;

/// A hairline between two parts of the column.
fn rule() -> Div {
    div().h(px(1.)).w_full().flex_none().bg(palette().rule())
}

/// One fact of a page's Details: its label, its value, and the value in full when it may be
/// cut short (a long licence), shown as the row's tooltip.
pub(in crate::mods) struct Fact {
    pub label: &'static str,
    pub value: Div,
    pub full: Option<String>,
}

impl Fact {
    pub(in crate::mods) fn text(label: &'static str, value: impl Into<String>) -> Fact {
        let value = value.into();
        Fact {
            label,
            value: div().child(crate::selectable::selectable(value.clone())),
            full: Some(value),
        }
    }
}

/// One fact: its muted label on the left and its value on the right, cut short with the whole
/// value as the tooltip.
fn fact_row(n: usize, fact: Fact) -> Stateful<Div> {
    div()
        .id(("project-fact", n))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .text_size(px(tokens::LABEL))
        .child(
            div()
                .flex_none()
                .text_color(c(palette().muted))
                .child(crate::selectable::selectable(fact.label)),
        )
        .child(fact.value.min_w_0().truncate())
        .when_some(fact.full, |d, full| {
            d.tooltip(crate::widgets::tooltip::tip(full))
        })
}

/// A page's Details: a small heading over its facts, a hairline between each two. Mod and pack
/// pages share it.
pub(in crate::mods) fn details_list(facts: Vec<Fact>) -> Div {
    let mut list = div().flex().flex_col();
    for (n, fact) in facts.into_iter().enumerate() {
        if n > 0 {
            list = list.child(rule());
        }
        list = list.child(fact_row(n, fact));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(tokens::SMALL))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(palette().muted))
                .child(crate::selectable::selectable(tr("Details"))),
        )
        .child(list)
}

/// A small outlined button that opens `url`, as wide as its neighbours.
pub(in crate::mods) fn link_button(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    url: String,
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    button(
        id,
        label,
        Look::new(Style::Secondary, Size::Small).icon(icon),
    )
    .flex_1()
    .min_w_0()
    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
        Launcher::open_url(&url, cx);
    }))
}

/// A pill: `text` in `ink` on a faint tint of the same colour.
pub(in crate::mods) fn pill(icon: &'static str, text: String, ink: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(10.))
        .py(px(3.))
        .min_w_0()
        .rounded_full()
        .bg(ink.opacity(0.12))
        .text_size(px(tokens::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .child(crate::widgets::icons::line(icon, 13., ink))
        .child(div().min_w_0().child(crate::selectable::selectable(text)))
}

fn link_url(link: &Option<SourceLink>) -> Option<String> {
    link.as_ref().map(|link| match link {
        SourceLink::GitHub(url) | SourceLink::Other(url) => url.clone(),
    })
}

/// "Today", "3 days ago", else the date; the text as it came when it isn't a date.
fn updated_ago(published: &str) -> String {
    use chrono::TimeZone;
    let when = chrono::DateTime::parse_from_rfc3339(published)
        .ok()
        .map(std::time::SystemTime::from)
        .or_else(|| {
            let day = chrono::NaiveDate::parse_from_str(published.get(..10)?, "%Y-%m-%d").ok()?;
            let noon = day.and_hms_opt(12, 0, 0)?;
            chrono::Local
                .from_local_datetime(&noon)
                .single()
                .map(std::time::SystemTime::from)
        });
    let Some(when) = when else {
        return published.to_owned();
    };
    let text = crate::worlds_page::ago(when);
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

impl Launcher {
    /// The side column. `action` is the page's one install control, `installed_id` and `controls`
    /// belong to an installed copy of the mod.
    pub(super) fn project_side(
        &self,
        vp: &V2Page,
        action: AnyElement,
        installed_id: Option<&str>,
        controls: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette();
        let card = self.action_card_for(vp, action, installed_id, controls, cx);
        let mut facts = vec![Fact {
            label: tr("In-game ID"),
            value: div()
                .font_family(crate::theme::MONO)
                .child(crate::selectable::selectable(vp.mod_id.clone())),
            full: None,
        }];
        if !vp.updated.is_empty() {
            facts.push(Fact::text(tr("Updated"), updated_ago(&vp.updated)));
        }
        if !vp.license.is_empty() {
            facts.push(Fact::text(tr("Licence"), vp.license.clone()));
        }
        let mut kind = vp.make.label().to_owned();
        if let Some(category) = vp.categories.first() {
            kind = format!(
                "{kind} · {}",
                sunrise_launcher::browser::details::category_label(category)
            );
        }
        facts.push(Fact::text(tr("Kind"), kind));
        // Who reviewed it, and where its code lives, as facts like the rest.
        facts.push(Fact {
            label: tr("Reviewed"),
            value: div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(crate::widgets::icons::line(
                    "shield-check",
                    15.,
                    c(p.success),
                ))
                .child(crate::selectable::selectable(tr("By Sunrise"))),
            full: None,
        });
        let repository = link_url(&vp.repository_url).or_else(|| link_url(&vp.source));
        if let Some(url) = repository.filter(|_| !vp.repository_name.is_empty()) {
            facts.push(Fact {
                label: tr("Code"),
                value: div().child(
                    div()
                        .id("alt-v2-source-open")
                        .reach()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.text_color(c(p.accent_ink)))
                        .child(crate::widgets::icons::line("github", 15., c(p.muted)))
                        .child(div().min_w_0().truncate().child(vp.repository_name.clone()))
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                            Launcher::open_url(&url, cx);
                        })),
                ),
                full: Some(vp.repository_name.clone()),
            });
        }
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(card)
            .child(details_list(facts))
            .child(
                div()
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(p.rule())
                    .child(self.rating_row(&vp.id, cx)),
            )
    }

    /// The action card: the release Install picks and whether it fits, the page's one action at
    /// full width, what the action did, the controls of an installed mod, then the links.
    fn action_card_for(
        &self,
        vp: &V2Page,
        action: AnyElement,
        installed_id: Option<&str>,
        controls: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette();
        let mut top = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(10.))
            .gap_y(px(6.));
        let mut has_top = false;
        if let Some(line) = &vp.will_install {
            has_top = true;
            top = top
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::BOLD)
                                .child(crate::selectable::selectable(line.version.clone())),
                        )
                        .child(muted(model::size(line.size))),
                )
                .child(pill(
                    "tick-02",
                    tr("Fits this build").to_owned(),
                    c(p.success),
                ));
        } else if let Some(reason) = vp.fit.reason() {
            has_top = true;
            top = top.child(pill("alert-circle", reason, c(p.warning)));
        }

        let source = link_url(&vp.source).or_else(|| link_url(&vp.repository_url));
        let mut links: Vec<Stateful<Div>> = Vec::new();
        if let Some(url) = source {
            links.push(link_button(
                "alt-v2-source-link",
                "github",
                tr("Source"),
                url,
                cx,
            ));
        }
        if let Some(url) = link_url(&vp.homepage) {
            links.push(link_button(
                "alt-v2-homepage",
                "globe-02",
                tr("Website"),
                url,
                cx,
            ));
        }
        if let Some(url) = link_url(&vp.issues) {
            links.push(link_button(
                "alt-v2-issues",
                "alert-circle",
                tr("Issues"),
                url,
                cx,
            ));
        }

        // The release and its fit, the one action, what it did and an installed copy's
        // controls; the links last, under a hairline.
        action_card()
            .when(has_top, |d| d.child(top))
            .child(action)
            .children(self.registry_card_outcome(&vp.id, cx))
            .children(installed_id.and_then(|id| self.registry_card_outcome(id, cx)))
            .children(controls)
            .when(!links.is_empty(), |d| d.child(card_links(links)))
    }
}

/// An action card's links: a hairline, then the small buttons side by side.
pub(in crate::mods) fn card_links(links: Vec<Stateful<Div>>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(rule())
        .child(div().flex().items_center().gap(px(8.)).children(links))
}
