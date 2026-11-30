//! The open menu's rows: the items in their order, the row that makes a typed name a choice,
//! "New …" under the list, and what a filter that leaves nothing says.
use super::*;

/// The rows of `items` in `order`, onto `rows`: each picks itself and closes the menu (`pick`,
/// `close`), with a rule after one that asks for it unless a filter is typed. Where the current
/// one landed, if one is current.
pub(super) fn item_rows(
    key: &SharedString,
    items: Vec<Item>,
    order: Vec<usize>,
    (pick, close): (&Pick, &Close),
    filtering: bool,
    rows: &mut Vec<AnyElement>,
) -> Option<usize> {
    let mut at: Option<usize> = None;
    let mut items: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    for n in order {
        let item = items[n].take().expect("each index is listed once");
        if item.current && at.is_none() {
            at = Some(rows.len());
        }
        let line = row_when(
            ElementId::from((key.clone(), n)),
            item.label,
            item.sub,
            item.current,
            item.enabled,
        );
        let line = if item.enabled {
            let (pick, close) = (pick.clone(), close.clone());
            line.on_click(move |_, window, cx| {
                pick(n, window, cx);
                close(window, cx);
            })
        } else {
            line
        };
        rows.push(line.into_any_element());
        if item.rule_after && !filtering {
            rows.push(rule());
        }
    }
    at
}

/// "New …" under a list that can make a choice (`made`): it offers a name to type over in the
/// filter, or runs the caller's own way of making one.
pub(super) fn make_row(
    key: &SharedString,
    id: &SharedString,
    made: &Create,
    close: &Close,
) -> AnyElement {
    let close = close.clone();
    let naming = id.clone();
    // The offer's words without their "…" are the name to type over.
    let seed = tr(made.offer).trim_end_matches('…').trim().to_string();
    let (offered, shut) = (made.offered.clone(), close);
    let owner = Owner::default();
    let redraw = owner.clone();
    let p = palette();
    div()
        .id(ElementId::from((key.clone(), CREATE_ROW - 1)))
        .reach()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .min_h(px(ROW_H))
        .rounded(tokens::r(tokens::R_SMALL))
        .cursor_pointer()
        .hover(move |s| s.bg(c(p.hover)))
        .text_size(px(tokens::BODY))
        .text_color(c(p.accent_ink))
        .child(owner.noting())
        .child(crate::widgets::icons::line(
            "plus-sign",
            16.,
            c(p.accent_ink),
        ))
        .child(tr(made.offer))
        // The name is typed where the filter is: it starts as a name to type over.
        .on_click(move |_, window, cx| {
            if let Some(offered) = &offered {
                offered(window, cx);
                shut(window, cx);
                return;
            }
            NAMING.with_borrow_mut(|n| {
                n.insert(naming.clone());
            });
            with_filter(&naming, |e| {
                e.set(seed.clone());
                e.select_all();
            });
            redraw.redraw(window, cx);
        })
        .into_any_element()
}

/// What a filtered menu says when no row is left.
pub(super) fn no_matches_row() -> AnyElement {
    div()
        .px(px(10.))
        .min_h(px(ROW_H))
        .flex()
        .items_center()
        .text_size(px(tokens::BODY))
        .text_color(c(palette().muted))
        .child(tr("No matches"))
        .into_any_element()
}

/// The order the menu lists `items` in: as given, or ranked by how well each matches the typed
/// `text` when the menu filters.
pub(super) fn menu_order(items: &[Item], filterable: bool, text: &str) -> Vec<usize> {
    if !filterable {
        return (0..items.len()).collect();
    }
    let names: Vec<(String, Option<String>)> = items
        .iter()
        .map(|i| (i.label.to_string(), i.sub.as_ref().map(|s| s.to_string())))
        .collect();
    ranked(&names, text)
}

/// What a pick does: `pick`, and for the made-up row a menu that can `create` makes the typed
/// `name` instead.
pub(super) fn picking(create: Option<&Create>, pick: Pick, name: &str) -> Pick {
    match create {
        Some(Create { made, .. }) => {
            let (made, name) = (made.clone(), name.to_owned());
            Rc::new(move |n, window, cx| {
                if n == CREATE_ROW {
                    made(name.clone(), window, cx);
                } else {
                    pick(n, window, cx);
                }
            })
        }
        None => pick,
    }
}

/// The row that makes the typed `name` a new choice, heading the list.
pub(super) fn create_row(
    key: &SharedString,
    made: &Create,
    name: &str,
    (pick, close): (&Pick, &Close),
) -> AnyElement {
    let (pick, close) = (pick.clone(), close.clone());
    row_when(
        ElementId::from((key.clone(), CREATE_ROW)),
        (made.label)(name),
        None,
        false,
        true,
    )
    .on_click(move |_, window, cx| {
        pick(CREATE_ROW, window, cx);
        close(window, cx);
    })
    .into_any_element()
}
