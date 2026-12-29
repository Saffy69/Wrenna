//! The browser describes one directory. It is independent of the expanded
//! project tree, and only constructs GPUI controls for the visible rows.
use super::*;
use gpui::{Keystroke, ScrollStrategy, UniformListScrollHandle, uniform_list};
use gpui_component::scroll::Scrollbar;
use std::{cell::Cell, io, path::Path};

const SCAN_LIMIT: usize = 30_000;

struct Item {
    path: PathBuf,
    folder: bool,
    bytes: Option<u64>,
}
impl Item {
    fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    fn kind(&self) -> String {
        if self.folder {
            return "Folder".into();
        }
        self.path
            .extension()
            .map(|ext| ext.to_string_lossy().to_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "File".into())
    }
    fn size(&self) -> String {
        match self.bytes {
            Some(n) if n >= 1 << 30 => format!("{:.1} GiB", n as f64 / (1u64 << 30) as f64),
            Some(n) if n >= 1 << 20 => format!("{:.1} MiB", n as f64 / (1u64 << 20) as f64),
            Some(n) if n >= 1024 => format!("{:.1} KiB", n as f64 / 1024.),
            Some(n) => format!("{n} B"),
            None => "—".into(),
        }
    }
}

#[derive(Default)]
struct Listing {
    items: Vec<Item>,
    limited: bool,
    skipped: usize,
}

impl Listing {
    fn read(root: &Path, dir: &Path, cancelled: impl Fn() -> bool) -> io::Result<Self> {
        let mut listing = Self::default();
        for (i, entry) in editor::read_folder(root, dir)?.enumerate() {
            if cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if i == SCAN_LIMIT {
                listing.limited = true;
                break;
            }
            let Ok(entry) = entry else {
                listing.skipped += 1;
                continue;
            };
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                listing.skipped += 1;
                continue;
            };
            if !kind.is_dir() && !kind.is_file() {
                continue;
            }
            let bytes = if kind.is_file() {
                entry.metadata().ok().map(|m| m.len())
            } else {
                None
            };
            listing.items.push(Item {
                path: dir.join(name),
                folder: kind.is_dir(),
                bytes,
            });
        }
        listing
            .items
            .sort_by_cached_key(|item| item.name().to_lowercase());
        Ok(listing)
    }

    fn sample(dir: &Path) -> Self {
        let mut items: Vec<_> = editor::sample_children(dir)
            .into_iter()
            .map(|(path, folder)| Item {
                path,
                folder,
                bytes: None,
            })
            .collect();
        items.sort_by_cached_key(|item| item.name().to_lowercase());
        Self {
            items,
            ..Default::default()
        }
    }

    fn summary(&self) -> String {
        let count = self.items.len();
        let mut label = format!("{count} {}", if count == 1 { "item" } else { "items" });
        if self.limited {
            label.push_str("  ·  First 30,000 entries scanned");
        }
        if self.skipped != 0 {
            label.push_str(&format!("  ·  {} unreadable", self.skipped));
        }
        label
    }
}

#[derive(Default)]
pub(super) struct Browser {
    dir: PathBuf,
    request: Arc<()>,
    message: Option<String>,
    listing: Listing,
    order: Vec<usize>,
    selected: Option<usize>,
    columns: Cell<usize>,
    scroll: UniformListScrollHandle,
}

impl Browser {
    fn item(&self, index: usize) -> &Item {
        &self.listing.items[self.order[index]]
    }

    fn reorder(&mut self, by_name: bool, reveal: Option<&Path>) {
        let items = &self.listing.items;
        self.order = (0..items.len()).collect();
        // The background scan sorted the names. A stable partition keeps
        // that order within the two groups without touching the filesystem.
        if !by_name {
            self.order.sort_by_key(|i| !items[*i].folder);
        }
        self.selected =
            reveal.and_then(|path| self.order.iter().position(|i| items[*i].path == path));
        self.scroll = Default::default();
        self.columns.set(0);
    }

    fn show_selected(&self) {
        if let Some(index) = self.selected {
            self.scroll
                .scroll_to_item(index / self.columns.get().max(1), ScrollStrategy::Nearest);
        }
    }

    fn navigate(&mut self, key: &str) {
        let columns = self.columns.get().max(1);
        let rows = self.order.len().div_ceil(columns);
        let page = self
            .scroll
            .0
            .borrow()
            .last_item_size
            .filter(|s| s.contents.height > px(0.))
            .map_or(1, |s| {
                ((s.item.height / s.contents.height) * rows as f32).floor() as usize
            });
        self.selected = selection(self.selected, self.order.len(), columns, page, key);
        self.show_selected();
    }
}

fn selection(
    current: Option<usize>,
    count: usize,
    columns: usize,
    page: usize,
    key: &str,
) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let step = page.max(1) * columns;
    Some(
        match (current, key) {
            (_, "home") => 0,
            (_, "end") | (None, "up" | "left" | "pageup") => last,
            (None, _) => 0,
            (Some(i), "left") => i.saturating_sub(1),
            (Some(i), "right") => i + 1,
            (Some(i), "up") => {
                if i < columns {
                    i
                } else {
                    i - columns
                }
            }
            (Some(i), "down") => {
                if i / columns == last / columns {
                    i
                } else {
                    i + columns
                }
            }
            (Some(i), "pageup") => i.saturating_sub(step),
            (Some(i), "pagedown") => i + step,
            (Some(i), _) => i,
        }
        .min(last),
    )
}

impl ForgeShell {
    pub(super) fn browse(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let reveal = self.ui.browser.as_ref().and_then(|previous| {
            if previous.dir == dir {
                previous.selected.map(|i| previous.item(i).path.clone())
            } else {
                previous
                    .dir
                    .ancestors()
                    .find(|p| p.parent() == Some(&dir))
                    .map(Path::to_owned)
            }
        });
        self.ui.preview_expanded = false;
        let mut view = Browser {
            dir: dir.clone(),
            ..Default::default()
        };
        let Some(root) = self.workspace.root.clone() else {
            if self.workspace.compass {
                view.listing = Listing::sample(&dir);
            }
            view.reorder(self.ui.sort_files, reveal.as_deref());
            self.ui.browser = Some(view);
            return;
        };
        view.message = Some("Reading folder…".into());
        let token = Arc::downgrade(&view.request);
        self.ui.browser = Some(view);
        cx.spawn(async move |this, cx| {
            let request = token.clone();
            let result = cx
                .background_executor()
                .spawn(async move { Listing::read(&root, &dir, || request.strong_count() == 0) })
                .await;
            if token.upgrade().is_none() {
                return;
            }
            let _ = this.update(cx, |shell, cx| {
                let Some(browser) = &mut shell.ui.browser else {
                    return;
                };
                if !token.ptr_eq(&Arc::downgrade(&browser.request)) {
                    return;
                }
                match result {
                    Ok(listing) => {
                        browser.listing = listing;
                        browser.message = None;
                        browser.reorder(shell.ui.sort_files, reveal.as_deref());
                    }
                    Err(error) => {
                        browser.message = Some(format!("Unable to read folder · {error}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browser_parent(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.ui.browser.as_ref().and_then(|b| b.dir.parent()) {
            self.browse(parent.to_owned(), cx);
        }
    }

    fn browser_reload(&mut self, cx: &mut Context<Self>) {
        if let Some(browser) = &self.ui.browser {
            self.browse(browser.dir.clone(), cx);
            self.workspace.refresh();
        }
    }

    fn open_browser_item(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(browser) = &self.ui.browser else {
            return;
        };
        if index >= browser.order.len() {
            return;
        }
        let item = browser.item(index);
        if item.folder {
            self.browse(item.path.clone(), cx);
        } else {
            self.workspace.select(&item.path, false);
            self.run_command("env.editor", cx);
        }
    }

    pub(super) fn browser_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let ctrl = key.modifiers.control || key.modifiers.platform;
        let Some(browser) = &mut self.ui.browser else {
            return false;
        };
        match key.key.as_str() {
            "r" if ctrl => self.browser_reload(cx),
            "+" | "=" if ctrl && !self.ui.list_files => {
                self.ui.browser_scale = (self.ui.browser_scale + 1).min(2)
            }
            "-" if ctrl && !self.ui.list_files => {
                self.ui.browser_scale = (self.ui.browser_scale - 1).max(-2)
            }
            "0" if ctrl => self.ui.browser_scale = 0,
            "up" if key.modifiers.alt => self.browser_parent(cx),
            "backspace" if !ctrl => self.browser_parent(cx),
            "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" if !ctrl => {
                browser.navigate(&key.key)
            }
            "enter" if !ctrl => {
                if let Some(index) = browser.selected {
                    self.open_browser_item(index, cx);
                }
            }
            _ => return false,
        }
        true
    }

    fn browser_toolbar(&self, u: &Ui, folder: &Path, width: f32, cx: &mut Context<Self>) -> Div {
        let mut crumbs = row().flex_1().min_w_0().overflow_hidden().gap(u.p(5.));
        let mut path: Vec<_> = folder
            .ancestors()
            .take(if width < 800. { 2 } else { 3 })
            .collect();
        path.reverse();
        for (i, dir) in path.into_iter().enumerate() {
            let title = dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.workspace.name());
            let hint = if dir.as_os_str().is_empty() {
                title.clone()
            } else {
                dir.display().to_string()
            };
            let target = dir.to_owned();
            crumbs = crumbs.when(i > 0, |d| d.child(u.icon("right", 11.))).child(
                u.hit(format!("directory-{i}"), cx, move |s, cx| {
                    s.browse(target.clone(), cx)
                })
                .gap(u.p(7.))
                .p(u.p(5.))
                .min_w_0()
                .tooltip(u.hint(hint))
                .child(u.folder(dir, false, 20.))
                .child(u.text(title).text_ellipsis_middle().max_w(u.p(185.))),
            );
        }
        let list = self.ui.list_files;
        let by_name = self.ui.sort_files;
        row()
            .flex_none()
            .gap(u.p(5.))
            .h(u.p(53.))
            .px(u.p(16.))
            .border_b_1()
            .border_color(u.hairline())
            .bg(u.bg_surface)
            .child(
                u.button("files-parent", "up", cx, Self::browser_parent)
                    .when(folder.as_os_str().is_empty(), |d| {
                        d.opacity(0.35).cursor_default()
                    })
                    .aria_label("Parent folder")
                    .tooltip(u.hint("Parent folder  ·  Alt ↑")),
            )
            .child(crumbs)
            .child(
                u.button("grid-mode", "grid", cx, |s, _| s.ui.list_files = false)
                    .when(!list, |d| d.bg(u.select()))
                    .aria_label("Icon view")
                    .aria_selected(!list)
                    .tooltip(u.hint("Icon view")),
            )
            .child(
                u.button("list-mode", "list", cx, |s, _| s.ui.list_files = true)
                    .when(list, |d| d.bg(u.select()))
                    .aria_label("List view")
                    .aria_selected(list)
                    .tooltip(u.hint("List view")),
            )
            .child(
                u.button("sort-files", "sort", cx, |s, _| {
                    s.ui.sort_files = !s.ui.sort_files;
                    if let Some(b) = &mut s.ui.browser {
                        let current = b.selected.map(|i| b.item(i).path.clone());
                        b.reorder(s.ui.sort_files, current.as_deref());
                    }
                })
                .when(by_name, |d| d.bg(u.select()))
                .aria_label("Sort by name")
                .aria_selected(by_name)
                .tooltip(u.hint(if by_name {
                    "Show folders first"
                } else {
                    "Sort all items by name"
                })),
            )
            .child(
                u.button("reload-folder", "refresh", cx, Self::browser_reload)
                    .aria_label("Refresh folder")
                    .tooltip(u.hint("Refresh folder  ·  Ctrl R")),
            )
            .child(
                u.button("find-file", "search", cx, |s, _| s.open(Some(Sheet::Files)))
                    .aria_label("Find a file")
                    .tooltip(u.hint("Find a file  ·  Ctrl P")),
            )
            .child(u.separator())
            .child(
                u.button("close-browser", "close", cx, |s, _| s.ui.browser = None)
                    .aria_label("Return to editor")
                    .tooltip(u.hint("Return to editor  ·  Esc")),
            )
    }

    fn browser_row(&self, u: &Ui, row_index: usize, layout: Layout, cx: &mut Context<Self>) -> Div {
        let mut items = row().w_full().h(u.p(layout.height));
        let Some(browser) = &self.ui.browser else {
            return items;
        };
        let start = row_index * layout.columns;
        for i in start..(start + layout.columns).min(browser.order.len()) {
            let item = browser.item(i);
            let selected = browser.selected == Some(i);
            let size = if layout.list { 25. } else { layout.icon };
            let image = if item.folder {
                u.folder(&item.path, false, size)
            } else {
                u.document(&item.path, size)
            };
            let name = item.name();
            items = items.child(
                u.choice(
                    format!("browse-item-{i}"),
                    selected.then(|| u.select()),
                    cx,
                    move |s, cx| {
                        s.open_browser_item(i, cx);
                    },
                )
                .flex_none()
                .gap(u.p(9.))
                .rounded(u.p(9.))
                .px(u.p(12.))
                .aria_label(name.clone())
                .aria_selected(selected)
                .tooltip(u.hint(item.path.display().to_string()))
                .when(layout.list, |d| {
                    d.w_full()
                        .h(u.p(layout.height - 2.))
                        .when(!selected && i % 2 == 1, |d| {
                            d.bg(u.text_primary.opacity(0.036))
                        })
                })
                .when(!layout.list, |d| {
                    d.w(gpui::relative(1. / layout.columns as f32))
                        .h(u.p(layout.height - 6.))
                        .flex_col()
                        .justify_center()
                })
                .child(image)
                .child(
                    u.text(name)
                        .text_ellipsis_middle()
                        .when(layout.list, |d| d.flex_1())
                        .when(!layout.list, |d| d.max_w(u.p(layout.cell - 25.)))
                        .when(selected, |d| {
                            d.text_color(u.active()).font_weight(FontWeight::MEDIUM)
                        }),
                )
                .when(layout.list, |d| {
                    d.child(u.sub(item.kind()).w(u.p(92.)))
                        .child(u.sub(item.size()).w(u.p(102.)).text_right())
                        .child(u.icon("right", 12.))
                }),
            );
        }
        items
    }

    pub(super) fn file_browser(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(browser) = &self.ui.browser else {
            return col();
        };
        let layout = Layout::new(
            width,
            self.ui.list_files,
            self.ui.browser_scale,
            u.type_scale,
        );
        let rows = browser.order.len().div_ceil(layout.columns);
        if browser.columns.replace(layout.columns) != layout.columns {
            browser.show_selected();
        }
        let name = browser
            .dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Project files".into());
        let header = row()
            .flex_none()
            .h(u.p(66.))
            .gap(u.p(12.))
            .px(u.p(28.))
            .child(
                u.label(name, 21., u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis_middle(),
            )
            .child(space())
            .child(
                u.sub(if self.ui.sort_files {
                    "By name"
                } else {
                    "Folders first"
                })
                .flex_none(),
            );
        let mut area = col()
            .flex_1()
            .w_full()
            .px(u.p(19.))
            .pb(u.p(10.))
            .overflow_hidden();
        if let Some(message) = &browser.message {
            area = area
                .items_center()
                .justify_center()
                .child(u.sub(message.clone()));
        } else if rows == 0 {
            area = area
                .items_center()
                .justify_center()
                .gap(u.p(12.))
                .child(u.folder(&browser.dir, true, 72.))
                .child(u.title("No visible files in this folder"));
        } else {
            if layout.list {
                area = area
                    .child(
                        row()
                            .h(u.p(32.))
                            .flex_none()
                            .px(u.p(12.))
                            .gap(u.p(9.))
                            .child(u.sub("Name").flex_1())
                            .child(u.sub("Kind").w(u.p(92.)))
                            .child(u.sub("Size").text_right().w(u.p(102.)))
                            .child(div().w(u.p(12.))),
                    )
                    .child(u.line().mb(u.p(4.)));
            }
            let style = u.clone();
            let list = uniform_list(
                "browser-rows",
                rows,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|index| s.browser_row(&style, index, layout, cx))
                        .collect()
                }),
            )
            .track_scroll(&browser.scroll)
            .size_full();
            area = area.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .child(list)
                    .child(Scrollbar::vertical(&browser.scroll)),
            );
        }
        let footer = row()
            .h(u.p(44.))
            .flex_none()
            .px(u.p(18.))
            .gap(u.p(8.))
            .border_t_1()
            .border_color(u.hairline())
            .child(u.sub(browser.listing.summary()))
            .when_some(browser.selected, |d, i| {
                d.child(u.separator()).child(
                    u.hit("browser-open", cx, move |s, cx| s.open_browser_item(i, cx))
                        .min_w_0()
                        .px(u.p(6.))
                        .h(u.p(30.))
                        .gap(u.p(7.))
                        .tooltip(u.hint("Open selection  ·  Enter"))
                        .child(
                            u.sub(browser.item(i).name())
                                .text_ellipsis_middle()
                                .max_w(u.p((width * 0.38).min(460.))),
                        )
                        .child(u.icon("return", 15.)),
                )
            })
            .child(space())
            .when(!layout.list, |d| {
                d.child(
                    u.button("shrink-icons", "minus", cx, |s, _| {
                        s.ui.browser_scale = (s.ui.browser_scale - 1).max(-2)
                    })
                    .when(self.ui.browser_scale == -2, |d| d.opacity(0.4))
                    .aria_label("Smaller icons")
                    .tooltip(u.hint("Smaller icons  ·  Ctrl −")),
                )
                .child(
                    u.hit("reset-icons", cx, |s, _| s.ui.browser_scale = 0)
                        .justify_center()
                        .w(u.p(62.))
                        .h(u.p(30.))
                        .tooltip(u.hint("Reset icon size  ·  Ctrl 0"))
                        .child(u.sub(format!("{} px", layout.icon))),
                )
                .child(
                    u.button("grow-icons", "plus", cx, |s, _| {
                        s.ui.browser_scale = (s.ui.browser_scale + 1).min(2)
                    })
                    .when(self.ui.browser_scale == 2, |d| d.opacity(0.4))
                    .aria_label("Larger icons")
                    .tooltip(u.hint("Larger icons  ·  Ctrl +")),
                )
            });
        col()
            .h_full()
            .flex_1()
            .bg(u.bg_canvas)
            .child(self.browser_toolbar(u, &browser.dir, width, cx))
            .child(header)
            .child(area)
            .child(footer)
    }
}

#[derive(Clone, Copy)]
struct Layout {
    list: bool,
    icon: f32,
    columns: usize,
    cell: f32,
    height: f32,
}
impl Layout {
    fn new(width: f32, list: bool, scale: i32, text: f32) -> Self {
        let icon = 64. + scale as f32 * 12.;
        let available = width - 38.;
        let columns = if list {
            1
        } else {
            (available / (icon + 76. * text.max(1.))).floor().max(1.) as usize
        };
        let height = if list {
            41.
        } else {
            icon + 65. + 20. * (text - 1.).max(0.)
        };
        Self {
            list,
            icon,
            columns,
            height,
            cell: available / columns as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn list_is_independent_of_the_tree_and_sorting_keeps_the_selection() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("more")).unwrap();
        for i in 1..=290 {
            fs::write(root.join(format!("file-{i:03}.txt")), "entry").unwrap();
        }
        fs::write(root.join(".hidden"), "not shown").unwrap();
        let listing = Listing::read(&root, Path::new(""), || false).unwrap();
        assert_eq!(listing.summary(), "291 items");
        let mut browser = Browser {
            listing,
            ..Default::default()
        };
        let target = Path::new("file-290.txt");
        browser.reorder(false, Some(target));
        assert_eq!(browser.selected, Some(290));
        assert!(browser.item(0).folder);
        browser.reorder(true, Some(target));
        assert_eq!(browser.selected, Some(289));
        assert_eq!(browser.item(289).size(), "5 B");
        assert_eq!(browser.item(289).path, target);
        assert!(!browser.item(0).folder);
        assert!(Listing::read(&root, Path::new(""), || true).is_err());
    }

    #[test]
    fn navigation_handles_partial_rows_empty_folders_and_list_mode() {
        assert_eq!(selection(None, 0, 4, 3, "down"), None);
        assert_eq!(selection(None, 11, 4, 3, "down"), Some(0));
        assert_eq!(selection(Some(7), 11, 4, 3, "down"), Some(10));
        assert_eq!(selection(Some(8), 11, 4, 3, "down"), Some(8));
        assert_eq!(selection(Some(8), 11, 4, 3, "up"), Some(4));
        assert_eq!(selection(Some(5), 11, 4, 3, "pageup"), Some(0));
        assert_eq!(selection(Some(5), 11, 1, 2, "pagedown"), Some(7));
        assert_eq!(selection(Some(9), 11, 1, 2, "end"), Some(10));
    }

    #[test]
    fn directory_reader_stays_in_visible_project_folders() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join(".hidden")).unwrap();
        for dir in [Path::new(".."), Path::new(".hidden"), &root] {
            assert!(Listing::read(&root, dir, || false).is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join(".hidden"), root.join("link")).unwrap();
            assert!(Listing::read(&root, Path::new("link"), || false).is_err());
            assert!(
                Listing::read(&root, Path::new(""), || false)
                    .unwrap()
                    .items
                    .is_empty()
            );
        }
    }
}
