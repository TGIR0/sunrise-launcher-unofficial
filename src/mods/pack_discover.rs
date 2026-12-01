//! Packs › Discover: resource, shader and data packs from Modrinth, installed through the
//! browser's checked path (`browser::installed`: checksum before anything is put in place).
//!
//! **Scope.** Only packs of the chosen kind: no mods or modpacks come from here, and a hit of
//! any other kind is dropped ([`keep`]).
//!
//! **Where a pack goes.** A resource or shader pack goes into the selected setup's folder. A
//! data pack goes into the worlds the player ticks in the world picker (`data_packs`): there is
//! no default world. Each world is checked again in the worker, under the setup's lock
//! ([`check_world`]).
//!
//! **Nothing else changes.** Installing never turns a pack on, starts the game or edits options;
//! it stays blocked while the game or another change runs, and holds Play and setup changes
//! through the shared busy flag (`mutating`).
use super::discover::{
    filter_column, menu_parts, FilterColumn, FilterRow, KindTab, MenuOption, Pick,
};
use super::state::Menu;
use super::ui::{added_mark, browse_tile, c, card, dim, muted, pack_foot, tile_columns, TileText};
use super::*;
use crate::paint::palette;
use crate::widgets::button::secondary;
use std::path::Path;
use sunrise_launcher::browser::details::{category_label, Sort};
use sunrise_launcher::browser::{self, images, installed, Kind, Project, Query, Source as _};
use sunrise_launcher::worlds;

/// How many hits one search asks for.
const LIMIT: usize = 24;
/// The longest search text sent.
const TEXT_MAX: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Scope {
    #[default]
    Resource,
    /// Iris-format zips from Modrinth.
    Shader,
    Data,
}

impl Scope {
    /// The kind searched for.
    fn kind(self) -> Kind {
        match self {
            Scope::Resource => Kind::ResourcePack,
            Scope::Data => Kind::DataPack,
            Scope::Shader => Kind::Shader,
        }
    }
}

/// The filter row's choices, the same three Mods › Discover has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PackFilters {
    /// One of the scope's categories, or all.
    pub(super) category: Option<String>,
    /// Off: only packs made for the game Sunrise plays. On: every pack of the kind, each marked
    /// with how well it runs.
    pub(super) show_all: bool,
    /// None: by relevance with search text, else by downloads.
    pub(super) sort: Option<Sort>,
}

pub(super) enum Status {
    Idle,
    Searching,
    Done,
    Failed(String),
}

pub(super) struct PackState {
    pub(super) scope: Scope,
    pub(super) filters: PackFilters,
    /// The categories Modrinth offers for the scope, once they have been read.
    pub(super) categories: Option<(Scope, Vec<String>)>,
    pub(super) results: Vec<Project>,
    pub(super) status: Status,
    /// The number of the latest search: only its answer is taken.
    pub(super) seq: u64,
    /// The world "Find data packs" was pressed for: the picker opens with it ticked.
    pub(super) hint: Option<PathBuf>,
    /// The grid keeps its place while a pack's page is open.
    pub(super) scroll: gpui::ScrollHandle,
    /// The pack whose page is open.
    pub(super) open: Option<super::pack_project::PackOpen>,
    /// The "?" beside what Sunrise runs of a data pack: under the pointer, pressed open.
    help: (bool, bool),
}

impl Default for PackState {
    fn default() -> Self {
        Self {
            scope: Scope::Resource,
            filters: PackFilters::default(),
            categories: None,
            results: Vec::new(),
            status: Status::Idle,
            seq: 0,
            hint: None,
            scroll: gpui::ScrollHandle::new(),
            open: None,
            help: (false, false),
        }
    }
}

/// The restricted Modrinth query for `scope`: its one kind, what runs on `game` unless Show all
/// is on, the chosen category and sort, a bounded text and page.
pub(super) fn query(scope: Scope, text: &str, game: &str, filters: &PackFilters) -> Query {
    let mut q = Query::new(text, scope.kind());
    q.text = q.text.chars().take(TEXT_MAX).collect();
    q.game = game.to_owned();
    q.everything = filters.show_all;
    q.filters.categories = filters.category.iter().cloned().collect();
    q.filters.sort = filters.sort;
    q.limit = LIMIT;
    q
}

/// The hits a scope shows: Modrinth's, of the scope's kind only (a mod, modpack or other kind
/// that a source answered anyway is dropped), each project once.
pub(super) fn keep(scope: Scope, hits: Vec<Project>) -> Vec<Project> {
    let kind = scope.kind();
    let mut seen = std::collections::HashSet::new();
    hits.into_iter()
        .filter(|p| p.kind == kind && p.source == SourceId::Modrinth)
        .filter(|p| seen.insert((p.source, p.id.clone())))
        .collect()
}

/// Whether `world` is, right now, an existing world of the setup whose game folder is `home`:
/// a real folder directly in `saves/`, with neither it, `saves/` nor `datapacks/` a link to
/// somewhere else. Gives the world's name.
pub(super) fn check_world(home: &Path, world: &Path) -> Result<String, String> {
    let stale = || tr("That world is no longer in this profile.");
    let plain_dir = |p: &Path| {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
    };
    let saves = home.join("saves");
    if world.parent() != Some(saves.as_path()) || !plain_dir(&saves) || !plain_dir(world) {
        return Err(stale().to_string());
    }
    let datapacks = world.join("datapacks");
    match std::fs::symlink_metadata(&datapacks) {
        Ok(m) if !m.is_dir() || m.file_type().is_symlink() => {
            return Err(tr("This world's datapacks folder isn't a plain folder.").to_string());
        }
        _ => {}
    }
    worlds::list(home)
        .into_iter()
        .find(|w| w.path == world)
        .map(|w| w.name)
        .ok_or_else(|| stale().to_string())
}

impl Launcher {
    /// The selected setup that packs may go into: a Sunrise one, with its folder readable.
    fn pack_setup(&self) -> Option<(String, PathBuf)> {
        self.selected_instance()
            .filter(|_| !self.location_unavailable)
            .map(|i| (i.id.clone(), i.home.clone()))
    }

    /// Switches Discover to `scope`.
    pub(super) fn pack_scope(&mut self, scope: Scope) {
        let p = &mut self.mods_state.packs;
        if p.scope == scope && !matches!(p.status, Status::Idle) {
            return;
        }
        p.scope = scope;
        // Each kind has its own categories.
        p.filters.category = None;
        p.hint = None;
        p.results.clear();
        p.status = Status::Idle;
        p.seq += 1;
        self.mods_state.menu = None;
        self.pack_search();
    }

    /// "Find data packs" on a world: Discover's data packs, with that world ticked in the
    /// picker. Changes no file.
    pub(super) fn find_data_packs(&mut self, world: Option<PathBuf>) {
        self.choose_view(Page::PackFind);
        self.pack_scope(Scope::Data);
        self.mods_state.packs.hint = world;
    }

    /// The setup changed: nothing chosen for the old one carries over.
    pub(super) fn pack_setup_moved(&mut self) {
        let p = &mut self.mods_state.packs;
        p.hint = None;
        p.open = None;
        p.results.clear();
        p.status = Status::Idle;
        p.seq += 1;
    }

    /// Searches Modrinth for the scope's kind with the header's text, in a worker.
    pub(super) fn pack_search(&mut self) {
        let text = self.mods_state.find.text().to_owned();
        let game = self.mods_game();
        let p = &mut self.mods_state.packs;
        let q = query(p.scope, &text, &game, &p.filters);
        p.seq += 1;
        p.status = Status::Searching;
        let read_categories = p.categories.as_ref().is_none_or(|(s, _)| *s != p.scope);
        let (seq, scope, tx) = (p.seq, p.scope, self.mods_state.tx.clone());
        std::thread::spawn(move || {
            let result = browser::modrinth::Modrinth
                .search(&q)
                .map(|hits| keep(scope, hits));
            let _ = tx.send(Event::Packs(seq, result));
            if read_categories {
                // Without them the menu offers only "All categories".
                let found = browser::modrinth::categories(scope.kind()).unwrap_or_default();
                let _ = tx.send(Event::PackCategories(scope, found));
            }
        });
    }

    pub(super) fn pack_categories(&mut self, scope: Scope, found: Vec<String>) {
        self.mods_state.packs.categories = Some((scope, found));
    }

    /// The scope's categories, once Modrinth has given them.
    /// Whether this kind's categories have arrived from Modrinth.
    fn pack_categories_known(&self) -> bool {
        let p = &self.mods_state.packs;
        matches!(&p.categories, Some((scope, _)) if *scope == p.scope)
    }

    fn pack_category_keys(&self) -> Vec<String> {
        let p = &self.mods_state.packs;
        match &p.categories {
            Some((scope, found)) if *scope == p.scope => found.clone(),
            _ => Vec::new(),
        }
    }

    /// The sort dropdown. Each choice searches again.
    fn pack_sort_menu(&self, cx: &mut Context<Self>) -> Div {
        let sort_now = browser::details::Filters {
            sort: self.mods_state.packs.filters.sort,
            ..Default::default()
        }
        .sort(self.mods_state.find.text());
        let options: Vec<MenuOption> = Sort::ALL
            .into_iter()
            .map(|s| {
                (
                    tr(s.label()).into(),
                    sort_now == s,
                    Box::new(move |this: &mut Launcher| {
                        this.mods_state.packs.filters.sort = Some(s);
                        this.pack_search();
                    }) as Pick,
                )
            })
            .collect();
        let (items, picks) = menu_parts(options);
        self.discover_menu("alt-sort-menu", Menu::Sort, items, picks, None, cx)
    }

    /// The filter row of a narrow window, the one Mods › Discover draws: a category of the
    /// scope, Show all, sort. Each choice searches again.
    fn pack_filter_bar(&self, search: Stateful<Div>, cx: &mut Context<Self>) -> Div {
        let current = self.mods_state.packs.filters.category.clone();
        let options: Vec<MenuOption> = std::iter::once((
            tr("All categories").into(),
            current.is_none(),
            pack_pick(None),
        ))
        .chain(self.pack_category_keys().into_iter().map(|k| {
            (
                category_label(&k).into(),
                current.as_ref() == Some(&k),
                pack_pick(Some(k)),
            )
        }))
        .collect();
        let (items, picks) = menu_parts(options);
        let category_menu = self.discover_menu(
            "alt-category-menu",
            Menu::Category,
            items,
            picks,
            Some(220.),
            cx,
        );
        self.filter_bar(
            search,
            category_menu,
            self.mods_state.packs.filters.show_all,
            flip_pack_fit,
            self.pack_sort_menu(cx),
            cx,
        )
    }

    /// The filter column of a wide window, the one Mods › Discover draws: All, the scope's
    /// categories (uncounted: Modrinth is searched, not a list read here), the fit switch.
    fn pack_sidebar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let f = &self.mods_state.packs.filters;
        let all = match self.mods_state.packs.scope {
            Scope::Resource => tr("All resource packs"),
            Scope::Shader => tr("All shader packs"),
            Scope::Data => tr("All data packs"),
        };
        let categories = self
            .pack_category_keys()
            .into_iter()
            .map(|k| FilterRow {
                label: category_label(&k),
                count: None,
                on: f.category.as_ref() == Some(&k),
                pick: pack_pick(Some(k)),
            })
            .collect();
        filter_column(
            FilterColumn {
                all: FilterRow {
                    label: all.to_owned(),
                    count: None,
                    on: f.category.is_none(),
                    pick: pack_pick(None),
                },
                categories,
                fit_label: tr("Only packs that fit"),
                fit_on: !f.show_all,
                flip_fit: flip_pack_fit,
                loading: !self.pack_categories_known(),
            },
            cx,
        )
    }

    pub(super) fn pack_answer(&mut self, seq: u64, result: Result<Vec<Project>, String>) {
        let p = &mut self.mods_state.packs;
        if seq != p.seq {
            return;
        }
        match result {
            Ok(found) => {
                p.results = found;
                p.status = Status::Done;
            }
            // The source being down doesn't take away the packs already found: the page says
            // why above them, so the rest of the list stays usable.
            Err(e) => p.status = Status::Failed(e),
        }
    }

    /// A pack install ended: its words; what lists packs is read again.
    pub(super) fn pack_installed(&mut self, result: Result<String, String>) {
        self.mods_state.busy = None;
        self.mods_state.notice = Some(result);
        self.game_packs.stale();
        self.world_packs.reread();
        self.mods_state.data.reread();
    }

    /// Add on a result: a data pack asks which worlds; a resource or shader pack is checked
    /// against the scope and the selected setup, then installed in a worker.
    pub(super) fn pack_install(&mut self, source: SourceId, id: &str) {
        let scope = self.mods_state.packs.scope;
        let Some(project) = self
            .mods_state
            .packs
            .results
            .iter()
            .find(|p| p.source == source && p.id == id && p.kind == scope.kind())
            .cloned()
        else {
            return;
        };
        if project.kind == Kind::DataPack {
            let hint = self.mods_state.packs.hint.clone();
            self.pick_worlds(super::data_packs::What::Project(project), hint);
            return;
        }
        if !self.guard() {
            return;
        }
        let Some((_, home)) = self.pack_setup() else {
            self.mods_state.notice = Some(Err(tr("Select a Sunrise profile first.").to_string()));
            return;
        };
        self.dismiss_notice();
        self.mods_state.busy = Some((tr("Checking the pack…").into(), 0.));
        let (tx, game) = (self.mods_state.tx.clone(), self.mods_game());
        std::thread::spawn(move || {
            let result = install(&project, &home, &game, &|line, f| {
                let _ = tx.send(Event::Progress(line.to_owned(), f));
            });
            let _ = tx.send(Event::PackDone(result));
        });
    }

    /// Where data packs come from and how much of one Sunrise runs, said once for every card:
    /// the short of it, and the whole list behind a "?".
    fn data_pack_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let (over, pinned) = self.mods_state.packs.help;
        let help = div()
            .id("alt-data-help")
            .tab_index(0)
            .seen()
            .flex_none()
            .size(px(16.))
            .rounded_full()
            .border_1()
            .border_color(c(if pinned {
                palette().text
            } else {
                palette().line
            }))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(tokens::CAPTION))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(if pinned {
                palette().text
            } else {
                palette().muted
            }))
            .cursor_pointer()
            .focus_visible(|s| s.border_color(c(palette().focus)))
            // One line the size of the ring's inside, its text centred: the "?" sits in the
            // middle both ways, whatever width its text element measures.
            .child(
                div()
                    .w_full()
                    .text_center()
                    .line_height(px(16. - 2.))
                    .child("?"),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.mods_state.packs.help.0 = *over;
                cx.notify();
            }))
            // A press pins it open, for keyboards and touch; another press closes it.
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let pinned = &mut this.mods_state.packs.help.1;
                *pinned = !*pinned;
                cx.notify();
            }));
        let said = (over || pinned).then(|| {
            gpui::deferred(
                div()
                    .absolute()
                    .top(px(24.))
                    .right_0()
                    .w(px(360.))
                    .max_w(px(self.content_width()))
                    .p(px(12.))
                    .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
                    .border_1()
                    .border_color(palette().input_edge())
                    .bg(c(palette().raised))
                    .shadow_lg()
                    .occlude()
                    .child(muted(browser::datapack_support())),
            )
            .with_priority(10)
        });
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(muted(tr(
                "From Modrinth, into the worlds you choose. Sunrise runs most of what a data pack does.",
            )))
            .child(div().relative().flex_none().child(help).children(said))
            .into_any_element()
    }

    /// Where the scope's packs come from, and under it the note every pack found shares.
    fn pack_from(&self, scope: Scope, shared: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let from: AnyElement = match scope {
            Scope::Data => self.data_pack_line(cx),
            Scope::Shader => muted(tr(
                "From Sunrise's registry and Modrinth, into this profile's shader packs.",
            ))
            .into_any_element(),
            Scope::Resource => {
                muted(tr("From Modrinth, into this profile's resource packs.")).into_any_element()
            }
        };
        let Some(note) = shared else {
            return from;
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(from)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(crate::widgets::icons::line(
                        "information-circle",
                        14.,
                        c(palette().muted),
                    ))
                    .child(muted(note.to_owned())),
            )
            .into_any_element()
    }

    /// Packs › Discover: the header Mods has, the three kinds, where they come from, then the
    /// filters and the tiles, laid out as Mods › Discover lays them out.
    pub(super) fn pack_find(
        &mut self,
        window: &mut Window,
        focus: &FocusHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(self.mods_state.packs.status, Status::Idle) {
            self.pack_search();
        }
        let scope = self.mods_state.packs.scope;
        // A note every pack found shares (shader packs: how Iris-format packs run) is said once,
        // under where they come from, not on every tile: the tiles stay one height.
        let shared = (scope != Scope::Data)
            .then(|| shared_reason(&self.mods_state.packs.results, &self.mods_game()))
            .flatten();
        let from = self.pack_from(scope, shared.as_deref(), cx);
        if scope == Scope::Data {
            self.data_list(cx);
        }
        let search = self.discover_search(KindTab::from_scope(scope), focus, window, cx);
        let page = self
            .discover_shell(KindTab::from_scope(scope), cx)
            .child(from);
        let wide = self.discover_sidebar_shown();
        let filter_row = if wide {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(search.max_w(px(640.)))
                .child(self.pack_sort_menu(cx))
        } else {
            self.pack_filter_bar(search, cx)
        };
        let body = self.pack_body(shared.as_deref(), cx);
        crate::widgets::scrolls::scrolls_with(&self.mods_state.packs.scroll);
        let list = crate::scrollbar::wrap_handle(
            "pack-discover",
            self.mods_state.packs.scroll.clone(),
            div()
                .id("alt-pack-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
            &self.theme,
        );
        let results = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(filter_row)
            .child(list);
        if !wide {
            return page.child(results).into_any_element();
        }
        page.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(20.))
                .child(self.pack_sidebar(cx))
                .child(results),
        )
        .into_any_element()
    }

    /// What the list shows for the search's state: placeholders, why it failed, nothing found,
    /// or the tiles. A failed search keeps its reason above the packs it already found, so one
    /// source being unreachable never hides everything else.
    fn pack_body(&mut self, shared: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let cols = tile_columns(self.discover_list_width());
        if matches!(
            self.mods_state.packs.status,
            Status::Searching | Status::Idle
        ) {
            return crate::widgets::feedback::skeleton_tiles(cols, 4);
        }
        let failure = match &self.mods_state.packs.status {
            Status::Failed(error) => Some(error.clone()),
            _ => None,
        };
        if self.mods_state.packs.results.is_empty() {
            return match failure {
                Some(error) => self.pack_failure(&error, false, cx).into_any_element(),
                None => muted(tr("Nothing found. Try another search.")).into_any_element(),
            };
        }
        let grid = self.pack_grid(cols, shared, cx);
        match failure {
            Some(error) => div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(self.pack_failure(&error, true, cx))
                .child(grid)
                .into_any_element(),
            None => grid,
        }
    }

    /// Why a pack search failed, with Try again. `kept` says the list under it still shows the
    /// last packs it found.
    fn pack_failure(&self, error: &str, kept: bool, cx: &mut Context<Self>) -> Div {
        card()
            .p(px(20.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("Modrinth can't be reached")),
            )
            .child(muted(error.to_owned()))
            .when(kept, |card| {
                card.child(muted(tr("Showing the last results.")))
            })
            .child(
                secondary("alt-pack-retry", tr("Try again")).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.pack_search();
                        cx.notify();
                    },
                )),
            )
    }

    /// The tiles, `cols` to a row, culled so a long list draws only the rows near the view.
    fn pack_grid(
        &mut self,
        cols: usize,
        shared: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let added: HashSet<(SourceId, String)> = self
            .mods_state
            .snapshot
            .as_ref()
            .map(|s| {
                s.entries
                    .iter()
                    .map(|e| (e.source, e.project.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let game = self.mods_game();
        let seen = Seen {
            game: &game,
            added: &added,
            shared,
            working: self.mods_state.busy.is_some(),
        };
        let results = self.mods_state.packs.results.clone();
        let cull = self.mods.pack_discover_list.clone();
        cull.items({
            use std::hash::{Hash, Hasher};
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            cols.hash(&mut hash);
            for p in &results {
                (p.source as u8, p.id.as_str()).hash(&mut hash);
            }
            hash.finish()
        });
        let scroll = self.mods_state.packs.scroll.clone();
        cull.column(
            &scroll,
            results.len().div_ceil(cols),
            12.,
            |_| false,
            |row_idx| {
                let start = row_idx * cols;
                let end = (start + cols).min(results.len());
                let mut row = div().grid().grid_cols(cols as u16).gap(px(12.));
                for (offset, p) in results[start..end].iter().enumerate() {
                    row = row.child(self.pack_tile(start + offset, p, &seen, cx));
                }
                row
            },
        )
        .into_any_element()
    }

    /// One pack's tile: its icon, name, author and summary, how well it runs and its downloads,
    /// Add (a data pack's "Add…" asks which worlds first) or Installed. A press opens its page.
    fn pack_tile(
        &mut self,
        n: usize,
        p: &Project,
        seen: &Seen<'_>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picture = p
            .icon
            .clone()
            .and_then(|url| self.mods_image(&url, images::ICON));
        let support = p.support(seen.game);
        let data = p.kind == Kind::DataPack;
        let is_added = seen.added.contains(&(p.source, p.id.clone())) && !data;
        let control = if is_added {
            Some(added_mark())
        } else if !support.installable() {
            None
        } else {
            let label = if data { tr("Add…") } else { tr("Add") };
            let b = secondary(format!("alt-pack-add-{}", n), label);
            Some(if seen.working {
                dim(b).into_any_element()
            } else {
                let (source, id) = (p.source, p.id.clone());
                b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.pack_install(source, &id);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .into_any_element()
            })
        };
        // How well it runs here, in the source's words. What Sunrise runs of any data pack, and a
        // note every pack shares, are said once, above the list.
        let common = (data && support.reason() == Some(browser::datapack_support()))
            || (seen.shared.is_some() && support.reason() == seen.shared);
        let note = support.reason().filter(|_| !common).map(str::to_owned);
        let works = matches!(support, browser::Support::Works);
        let label = (!works && !common).then(|| tr(support.label()));
        let worlds = if data {
            self.mods_state.data.worlds_with(p.source, &p.id)
        } else {
            0
        };
        let (source, id) = (p.source, p.id.clone());
        browse_tile(
            ElementId::named_usize("alt-pack-card", n),
            picture,
            TileText {
                project: &p.id,
                name: &p.title,
                author: &p.author,
                summary: &p.summary,
            },
            pack_foot(works, label, p.downloads, worlds),
            control,
            note,
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.pack_show(source, &id);
            cx.notify();
        }))
    }
}

/// What every tile of one list is drawn against: the game, what the profile holds, the note the
/// list shares and whether a change is running.
struct Seen<'a> {
    game: &'a str,
    added: &'a HashSet<(SourceId, String)>,
    shared: Option<&'a str>,
    working: bool,
}

/// A category pick in the column or the dropdown: `category` (None: all), then search again.
fn pack_pick(category: Option<String>) -> Pick {
    Box::new(move |this: &mut Launcher| {
        this.mods_state.packs.filters.category = category.clone();
        this.pack_search();
    })
}

/// The fit switch: on keeps to packs made for the game Sunrise plays; off is Show all.
fn flip_pack_fit(this: &mut Launcher) {
    let filters = &mut this.mods_state.packs.filters;
    filters.show_all = !filters.show_all;
    this.pack_search();
}

/// The words a card and a pack's page name a source by.
pub(super) fn source_label(source: SourceId) -> &'static str {
    match source {
        SourceId::Sunrise => tr("Sunrise registry"),
        other => other.label(),
    }
}

/// Puts a resource or shader pack in place with the browser's checked install, under the
/// setup's lock. Nothing is turned on.
fn install(
    project: &Project,
    home: &Path,
    game: &str,
    progress: &dyn Fn(&str, f32),
) -> Result<String, String> {
    let source = browser::modrinth::Modrinth;
    let _lock = browser::try_lock_home(home).ok_or_else(|| {
        tr("This profile is busy. Try again when the operation finishes.").to_string()
    })?;
    match project.kind {
        Kind::ResourcePack | Kind::Shader => {
            let done = installed::install(&source, project, false, home, game, progress)?;
            let names: Vec<String> = done
                .iter()
                .map(|e| format!("{} {}", e.title, e.number))
                .collect();
            Ok(trf(
                "Installed {mods}, checksums checked. Turn it on under Installed.",
                &[("mods", &names.join(", "))],
            ))
        }
        _ => Err(tr("Only resource, data and shader packs install from here.").to_string()),
    }
}

#[cfg(test)]
mod tests;

/// The note every one of `found` shares (`Support::reason`), when they all have the same one.
fn shared_reason(found: &[Project], game: &str) -> Option<String> {
    let mut reasons = found
        .iter()
        .map(|p| p.support(game).reason().map(str::to_owned));
    let first = reasons.next().flatten()?;
    reasons
        .all(|reason| reason.as_deref() == Some(first.as_str()))
        .then_some(first)
}
