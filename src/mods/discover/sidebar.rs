//! Discover's filter column, for mods and packs alike: All, every category (with how many it
//! holds, when that is known), and the switch that keeps to what fits the profile's build. Below
//! `WIDE` of content it gives way to the category dropdown and the Show all switch in the filter
//! row.
use super::*;

/// The content width from which the column shows.
const WIDE: f32 = 720.;
/// The column's width, and the room it takes from the grid with its gap.
const COLUMN: f32 = 196.;
const GAP: f32 = 20.;

/// One row of the column: its name, how many it holds (None: not counted), whether it is the
/// pick, and what a press does.
pub(in crate::mods) struct FilterRow {
    pub label: String,
    pub count: Option<usize>,
    pub on: bool,
    pub pick: Pick,
}

/// What the column shows: the All row, the categories, and the fit switch (its words, whether it
/// is on, and what flipping it does).
pub(in crate::mods) struct FilterColumn {
    pub all: FilterRow,
    pub categories: Vec<FilterRow>,
    pub fit_label: &'static str,
    pub fit_on: bool,
    pub flip_fit: fn(&mut Launcher),
    /// The categories haven't arrived yet: placeholder lines stand where they will be.
    pub loading: bool,
}

impl Launcher {
    pub(in crate::mods) fn discover_sidebar_shown(&self) -> bool {
        self.content_width() >= WIDE
    }

    /// How wide the grid is: the content, less the filter column when it shows.
    pub(in crate::mods) fn discover_list_width(&self) -> f32 {
        let width = self.content_width();
        if self.discover_sidebar_shown() {
            width - COLUMN - GAP
        } else {
            width
        }
    }

    /// Mods' column: All mods, the categories that hold a mod (the picked one always), most
    /// first, then the fit switch.
    pub(in crate::mods) fn discover_sidebar(
        &self,
        all: usize,
        mut counts: Vec<(String, usize)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let f = &self.mods_state.filters;
        counts.retain(|(k, n)| *n > 0 || f.category.as_ref() == Some(k));
        counts.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let pick = |key: Option<String>| -> Pick {
            Box::new(move |this: &mut Launcher| {
                this.mods_state.filters.category = key.clone();
                this.mods_state.limit = 0;
            })
        };
        let categories = counts
            .into_iter()
            .map(|(key, count)| FilterRow {
                label: category_label(&key),
                count: Some(count),
                on: f.category.as_ref() == Some(&key),
                pick: pick(Some(key)),
            })
            .collect();
        let column = FilterColumn {
            all: FilterRow {
                label: tr("All mods").to_owned(),
                count: Some(all),
                on: f.category.is_none(),
                pick: pick(None),
            },
            categories,
            fit_label: tr("Only mods that fit"),
            fit_on: !f.show_all,
            flip_fit: |this| {
                this.mods_state.filters.show_all = !this.mods_state.filters.show_all;
                this.mods_state.limit = 0;
            },
            // The registry's categories come with its list: the column draws once it is read.
            loading: false,
        };
        filter_column(column, cx)
    }
}

/// The column `rows` describe: All, the categories under their heading, then the fit switch.
pub(in crate::mods) fn filter_column(
    rows: FilterColumn,
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    let FilterColumn {
        all,
        categories,
        fit_label,
        fit_on,
        flip_fit,
        loading,
    } = rows;
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .pb(px(16.))
        .child(category_row(("discover-category-all", 0), all, cx))
        .child(heading(tr("Categories")))
        .when(loading, |d| {
            d.child(crate::widgets::feedback::skeleton_lines(8))
        });
    for (n, row) in categories.into_iter().enumerate() {
        column = column.child(category_row(("discover-category", n), row, cx));
    }
    let column = column
        .child(heading(tr("Show")))
        .child(fit_switch(fit_label, fit_on, flip_fit, cx));
    // A long list of categories scrolls in its own column, beside the results' own scroll.
    div()
        .id("discover-filter-column")
        .flex_none()
        .w(px(COLUMN))
        .h_full()
        .min_h_0()
        .overflow_y_scroll()
        .child(column)
}

/// The switch that keeps to what fits: on keeps the list to the build's; off is Show all.
fn fit_switch(
    label: &'static str,
    on: bool,
    flip: fn(&mut Launcher),
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    div()
        .id("discover-fit-only")
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(10.))
        .py(px(6.))
        .cursor_pointer()
        .text_size(px(tokens::LABEL))
        .text_color(c(palette().muted))
        .child(div().min_w_0().child(label))
        .child(switch("discover-fit-only-switch", on).tab_stop(false))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            flip(this);
            cx.notify();
        }))
}

fn heading(label: &str) -> Div {
    div()
        .px(px(10.))
        .pt(px(14.))
        .pb(px(4.))
        .text_size(px(tokens::SMALL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(palette().muted))
        .child(label.to_owned())
}

/// One row of the column: its name and count, filled when it is the pick.
fn category_row(
    id: (&'static str, usize),
    row: FilterRow,
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    let FilterRow {
        label,
        count,
        on,
        pick,
    } = row;
    let p = palette();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(10.))
        .py(px(6.))
        .rounded(tokens::r(tokens::R_CONTROL))
        .cursor_pointer()
        .text_size(px(tokens::LABEL))
        .text_color(c(if on { p.text } else { p.muted }))
        .when(on, |d| d.bg(c(p.selected)))
        .when(!on, |d| d.hover(|s| s.bg(c(p.hover)).text_color(c(p.text))))
        .tab_index(0)
        .focus_visible(|s| s.border_1().border_color(c(p.focus)))
        .child(div().min_w_0().truncate().child(label))
        .children(count.map(|count| {
            div()
                .flex_none()
                .text_size(px(tokens::SMALL))
                .child(count.to_string())
        }))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            pick(this);
            cx.notify();
        }))
}
