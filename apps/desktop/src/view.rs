use onlydiffs_core::contract::{ChangeStatus, FileChange};
use rune::color::hex;
use rune::tok::type_;
use rune::{
    Color, Cx, El, GrowthSpec, ScrollSpec, TextStyle, col, el, icon, rich, row, text, text_input,
};

use crate::State;
use crate::agents::{LineReference, SessionChoice};
use crate::engine::{Line, Row, RowKind, SplitRow};
use crate::projects::folder_name;
use crate::review::{Patch, Text};

pub const TOOLBAR_HEIGHT: f32 = 36.0;
const CONTROL_HEIGHT: f32 = 24.0;
const ROW_HEIGHT: f32 = 19.0;
const FILE_ROW_HEIGHT: f32 = 23.0;
const PROJECT_BAR_HEIGHT: f32 = 34.0;
const SIDEBAR_WIDTH: f32 = 216.0;
const PANEL_RADIUS: f32 = 8.0;
const PANEL_INSET: f32 = 6.0;
const SMALL: TextStyle = TextStyle::new(11.0, 500.0);
const CODE: TextStyle = TextStyle::new(12.0, 400.0).mono();
const FILE_ICON: TextStyle = TextStyle::new(13.0, 400.0).mono();

#[derive(Clone, Copy)]
struct Palette {
    base: Color,
    surface: Color,
    border: Color,
    input: Color,
    selected: Color,
    hover: Color,
    text: Color,
    muted: Color,
    accent: Color,
    accent_hover: Color,
    on_accent: Color,
    selection: Color,
    added: Color,
    added_bg: Color,
    removed: Color,
    removed_bg: Color,
    focus: Color,
    theme: &'static crate::themes::Theme,
}

impl Palette {
    /// The palette of the theme chosen in settings.
    fn of(s: &State) -> Self {
        let theme = crate::themes::find(s.settings.theme.as_deref().unwrap_or(crate::themes::VESPER));
        let color = |value: &str| hex(value).unwrap_or(Color::WHITE);
        let accent = color(&theme.accent);
        Self {
            base: color(&theme.base),
            surface: color(&theme.surface),
            border: color(&theme.border),
            input: color(&theme.input),
            selected: color(&theme.selected),
            hover: color(&theme.hover),
            text: color(&theme.text),
            muted: color(&theme.muted),
            accent,
            accent_hover: color(&theme.accent_hover),
            on_accent: color(&theme.on_accent),
            selection: color(&theme.selection),
            added: color(&theme.added),
            added_bg: color(&theme.added_bg),
            removed: color(&theme.removed),
            removed_bg: color(&theme.removed_bg),
            focus: Color { a: 0.33, ..accent },
            theme,
        }
    }
}

enum ButtonStyle {
    Selected,
    Plain,
}

fn button(
    key: &str,
    label: &str,
    style: ButtonStyle,
    p: Palette,
    press: impl Fn(&mut State) + 'static,
) -> El {
    let (fill, hover, text_color) = match style {
        ButtonStyle::Selected => (p.selected, p.hover, p.accent),
        ButtonStyle::Plain => (p.surface, p.hover, p.text),
    };
    el().key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(8.0)
        .center()
        .radius(4.0)
        .fill(fill)
        .hover(hover)
        .child(text(label).font(SMALL).color(text_color))
        .on_press(press)
}

fn label(value: impl Into<String>, color: Color) -> El {
    text(value).font(SMALL).color(color)
}

fn path_input(s: &State, p: Palette) -> El {
    text_input(&s.path, CODE)
        .key("repo-path")
        .label("Repository path")
        .placeholder("/path/to/repository", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.path)
        .on_submit(|s: &mut State, _| s.open())
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let screen = screen(s, cx);
    el().key("root")
        .w_full()
        .h_full()
        .child(screen)
        .children(s.palette.as_ref().map(|open| command_palette(s, open, Palette::of(s))))
        .children(s.commit_dialog.as_ref().map(|dialog| commit_dialog(s, dialog, Palette::of(s))))
}

fn screen(s: &State, cx: &mut Cx<State>) -> El {
    let p = Palette::of(s);
    let [top, right, bottom, left] = cx.safe_area();
    let chrome = cx.chrome_insets();
    cx.caption_color(p.text);
    let mut toolbar = row()
        .key("toolbar")
        .h(TOOLBAR_HEIGHT)
        .pl(chrome.leading + 8.0)
        .pr(chrome.trailing + 6.0)
        .gap(5.0)
        .center_y()
        .fill(p.base)
        .window_drag()
        .child(home_button(s, p))
        .child(el().grow(1.0));
    let settings_button = button(
        "settings",
        "Settings",
        if s.settings_open { ButtonStyle::Selected } else { ButtonStyle::Plain },
        p,
        |s| if s.settings_open { s.close_settings() } else { s.open_settings() },
    )
    .help("Settings  ⌘,");
    if let Some(repo) = s.repo.as_ref().filter(|_| !s.home) {
        toolbar = toolbar
            .child(
                label(repo.repo_path.clone(), p.muted)
                    .grow(2.0)
                    .truncate_middle(),
            )
            .child(claude_status(s, p))
            .children(commit_note(s, p))
            .children((!repo.files.is_empty()).then(|| commit_button(s, p)))
            .child(button(
                "refresh",
                "Refresh",
                ButtonStyle::Plain,
                p,
                State::refresh,
            ));
    }
    toolbar = toolbar.children(update_status(s, p)).child(settings_button);

    let mut window = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .fill(p.base)
        .child(toolbar);
    if s.opening {
        window = window.child(
            label("Reading repository…", p.accent)
                .key("loading-repository")
                .px(8.0)
                .py(2.0),
        );
    }
    if let Some(error) = &s.error {
        window = window.child(
            label(error.clone(), p.removed)
                .key("repository-error")
                .px(8.0)
                .py(2.0)
                .truncate(),
        );
    }
    let Some(repo) = s.repo.as_ref().filter(|_| !s.home) else {
        if s.settings_open {
            return window.child(
                row()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(PANEL_INSET)
                    .pb(PANEL_INSET)
                    .child(settings_page(s, p)),
            );
        }
        return window.child(project_picker(s, cx, p));
    };
    let project = s.current_project();
    let repo_name = project.map_or_else(|| folder_name(&repo.repo_path), |project| &project.name);
    let sidebar = col()
        .key("sidebar")
        .w(SIDEBAR_WIDTH)
        .h_full()
        .min_h(0.0)
        .fill(p.base)
        .child(
            col()
                .px(8.0)
                .pt(4.0)
                .pb(8.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(5.0)
                        .center_y()
                        .child(
                            icon(&crate::icons::PROJECT, 14.0)
                                .color(p.text)
                                .a11y_hidden(),
                        )
                        .child(
                            text(repo_name)
                                .font(type_::TITLE)
                                .color(p.text)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(label(format!("{} changed", repo.files.len()), p.muted)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(5.0)
                        .center_y()
                        .child(
                            icon(&crate::icons::BRANCH, 14.0)
                                .color(p.accent)
                                .a11y_hidden(),
                        )
                        .child(
                            text(repo.branch.clone())
                                .font(SMALL.mono())
                                .color(p.accent)
                                .grow(1.0)
                                .truncate(),
                        ),
                ),
        )
        .children(
            project
                .filter(|project| project.folders.len() > 1)
                .map(|project| {
                    let folders = project.folders.iter().map(|path| {
                        let active = repo.repo_path == *path;
                        let path = path.clone();
                        row()
                            .key(format!("folder/{path}"))
                            .role("button")
                            .label(format!("Review folder {path}"))
                            .help(path.clone())
                            .checked(active)
                            .focusable(true)
                            .press_on_return()
                            .focus_ring(1.0, -1.0, p.accent)
                            .w_full()
                            .h(21.0)
                            .px(5.0)
                            .gap(5.0)
                            .radius(4.0)
                            .center_y()
                            .fill(if active { p.selected } else { p.base })
                            .hover(p.hover)
                            .child(
                                text("\u{ea83}")
                                    .font(FILE_ICON)
                                    .color(p.muted)
                                    .a11y_hidden(),
                            )
                            .child(
                                label(folder_name(&path), if active { p.accent } else { p.text })
                                    .grow(1.0)
                                    .truncate_middle(),
                            )
                            .on_press(move |s: &mut State| s.open_folder(&path))
                    });
                    col()
                        .key("project-folders")
                        .w_full()
                        .px(3.0)
                        .pb(4.0)
                        .child(label("Folders", p.muted).px(5.0).py(2.0))
                        .child(
                            col()
                                .key("folder-list")
                                .w_full()
                                .max_h(106.0)
                                .scroll(ScrollSpec::default())
                                .children(folders),
                        )
                        .child(el().w_full().h(1.0).fill(p.border))
                }),
        )
        .child(
            col()
                .key("files")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(3.0)
                .gap(1.0)
                .scroll(ScrollSpec::default())
                .children(
                    repo.files
                        .iter()
                        .enumerate()
                        .map(|(i, file)| file_button(i, file, s.selected == Some(i), p)),
                ),
        );
    let file = s.selected.and_then(|index| repo.files.get(index));
    let main = match file {
        Some(file) => review_panel(p)
            .child(
                pane_header(file.path.clone(), p)
                    .child(accept_button(s, file, p))
                    .children((!s.panes.is_empty()).then(|| zoom_button(s, crate::panes::MAIN, p))),
            )
            .child(el().w_full().h(1.0).fill(p.border))
            .child(diff(s, Shown::Main(file), p))
            .children((!s.references.is_empty()).then(|| composer(s, p))),
        None => review_panel(p).child(message(
            "Working tree clean",
            "Staged, unstaged, and untracked files appear here when they change.",
            p,
        )),
    };
    let review = if s.settings_open { settings_page(s, p) } else { panes(s, main, p) };
    window
        .child(
            row()
                .key("workspace")
                .w_full()
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .gap(3.0)
                .pl(PANEL_INSET)
                .pr(PANEL_INSET)
                .pb(PANEL_INSET)
                .child(sidebar)
                .child(review),
        )
        .child(project_tabs(s, p))
}

/// The app name; inside a project it is the way back to all projects.
fn home_button(s: &State, p: Palette) -> El {
    let title = text("onlydiffs").font(type_::TITLE).color(p.text);
    if s.home {
        return title.pr(3.0);
    }
    el().key("project-home")
        .role("button")
        .label("All projects")
        .help("All projects")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(5.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(title)
        .on_press(State::projects)
}

fn project_tabs(s: &State, p: Palette) -> El {
    let tabs = s.projects.iter().map(|project| {
        let active = s.active_project.as_deref() == Some(project.id.as_str());
        let id = project.id.clone();
        row()
            .key(format!("project-tab/{id}"))
            .role("tab")
            .checked(active)
            .help(project.name.clone())
            .focusable(true)
            .press_on_return()
            .h(CONTROL_HEIGHT)
            .px(8.0)
            .radius(4.0)
            .center_y()
            .fill(if active { p.selected } else { p.base })
            .border(1.0, if active { p.border } else { p.base })
            .focus_ring(1.0, 1.0, p.accent)
            .hover(p.hover)
            .child(
                label(
                    project.name.clone(),
                    if active { p.accent } else { p.muted },
                )
                .max_w(160.0)
                .truncate(),
            )
            .on_press(move |state: &mut State| state.open_project(&id))
    });
    col()
        .key("project-bar")
        .w_full()
        .h(PROJECT_BAR_HEIGHT)
        .fill(p.base)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .px(4.0)
                .center_y()
                .gap(4.0)
                .child(
                    row()
                        .key("project-tabs")
                        .role("tablist")
                        .label("Projects")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .center_y()
                        .scroll_x()
                        .child(row().h_full().center_y().gap(3.0).pr(4.0).children(tabs)),
                ),
        )
}

fn project_name_input(s: &State, p: Palette) -> El {
    text_input(&s.project_name, type_::LABEL)
        .key("project-name")
        .label("Project name")
        .placeholder("Project name (optional)", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.project_name)
}

fn project_picker(s: &State, cx: &Cx<State>, p: Palette) -> El {
    let browse = el()
        .key("choose-folders")
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(8.0)
        .radius(4.0)
        .center()
        .fill(p.accent)
        .hover(p.accent_hover)
        .child(label("Choose folders…", p.on_accent))
        .on_press_tx(State::choose_folders);
    let heading = TextStyle::new(24.0, 600.0);
    let mut list = col().gap(2.0).w_full().min_w(0.0);
    if s.projects.is_empty() {
        list = list.child(label(
            "No projects yet. Open a repository to add one.",
            p.muted,
        ));
    }
    for project in &s.projects {
        let current = s.active_project.as_deref() == Some(project.id.as_str());
        let id = project.id.clone();
        let detail = match project.folders.as_slice() {
            [path] => path.clone(),
            folders => format!("{} folders", folders.len()),
        };
        list = list.child(
            row()
                .key(format!("project/{id}"))
                .role("button")
                .label(format!("Open project {}", project.name))
                .help(project.folders.join("\n"))
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, -1.0, p.accent)
                .w_full()
                .h(29.0)
                .gap(8.0)
                .px(7.0)
                .radius(4.0)
                .center_y()
                .fill(if current { p.selected } else { p.surface })
                .hover(p.hover)
                .child(
                    text(project.name.clone())
                        .font(type_::LABEL)
                        .color(p.text)
                        .w(124.0)
                        .truncate(),
                )
                .child(
                    text(detail)
                        .font(SMALL.mono())
                        .color(p.muted)
                        .grow(1.0)
                        .truncate_middle(),
                )
                .children(current.then(|| label("Open", p.accent)))
                .on_press(move |s: &mut State| s.open_project(&id)),
        );
    }
    let controls = col()
        .key("project-controls")
        .w_full()
        .max_w(520.0)
        .min_w(0.0)
        .gap(9.0)
        .child(text("Projects").font(heading).color(p.text))
        .child(label(
            "Choose one or more Git folders to create a project.",
            p.muted,
        ))
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(project_name_input(s, p))
                .child(browse),
        )
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(path_input(s, p))
                .child(button(
                    "open",
                    "Open folder",
                    ButtonStyle::Plain,
                    p,
                    State::open,
                )),
        )
        .child(row().w_full().h(1.0).fill(p.border))
        .child(label(
            format!("LOCAL PROJECTS  ·  {}", s.projects.len()),
            p.muted,
        ))
        .child(list);
    let art = crate::ascii_wake::view(s, cx.is_reduced_motion() || cx.system_reduced_motion());
    col()
        .key("project-picker")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .center_y()
                .padding(8.0)
                .gap(6.0)
                .child(art)
                .child(controls),
        )
}

fn review_panel(p: Palette) -> El {
    col()
        .key("review-panel")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .min_w(0.0)
        .radius(PANEL_RADIUS)
        .clip_rounded(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .border_layout()
}

fn file_button(index: usize, file: &FileChange, selected: bool, p: Palette) -> El {
    let (status, color) = match file.status {
        ChangeStatus::Added => ("A", p.added),
        ChangeStatus::Modified => ("M", p.accent),
        ChangeStatus::Deleted => ("D", p.removed),
        ChangeStatus::Renamed => ("R", p.accent),
        ChangeStatus::Untracked => ("?", p.muted),
    };
    let stage = if file.staged { "Staged" } else { "Unstaged" };
    row()
        .key(format!("file/{}", file.id))
        .role("button")
        .label(format!("{stage}: {}", file.path))
        .help(format!("{stage}: {}", file.path))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, -1.0, p.accent)
        .w_full()
        .h(FILE_ROW_HEIGHT)
        .px(5.0)
        .gap(4.0)
        .center_y()
        .radius(4.0)
        .fill(if selected { p.selected } else { p.base })
        .hover(p.hover)
        .child(
            text(crate::file_icon::for_path(&file.path))
                .font(FILE_ICON)
                .color(if selected { p.accent } else { p.muted })
                .w(13.0)
                .a11y_hidden(),
        )
        .child(
            text(file.path.clone())
                .font(type_::LABEL)
                .color(if selected { p.accent } else { p.text })
                .grow(1.0)
                .truncate_middle(),
        )
        .child(text(status).font(SMALL.mono()).color(color))
        .children(file.staged.then(|| label("S", p.accent)))
        .children((file.additions > 0).then(|| label(format!("+{}", file.additions), p.added)))
        .children((file.deletions > 0).then(|| label(format!("−{}", file.deletions), p.removed)))
        .on_press(move |s: &mut State| s.select(index))
        .on_secondary_press(move |s: &mut State, at, tx| s.file_menu(index, at, tx))
}

fn message(title: &str, detail: &str, p: Palette) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .center()
        .gap(3.0)
        .padding(8.0)
        .child(text(title).font(type_::TITLE).color(p.text))
        .child(label(detail, p.muted).truncate())
}

/// Which diff a pane draws: the main review's, or extra pane `index`'s.
#[derive(Clone, Copy)]
enum Shown<'a> {
    Main(&'a FileChange),
    Pane(usize),
}

/// The patch, the path and a key prefix for what `shown` draws.
fn shown_patch<'a>(s: &'a State, shown: Shown) -> Option<(&'a Option<Result<Patch, String>>, &'a str, String, u64)> {
    match shown {
        Shown::Main(_) => {
            let path = s.selected.and_then(|index| s.repo.as_ref()?.files.get(index))?;
            Some((&s.patch, path.path.as_str(), String::new(), s.generation))
        }
        Shown::Pane(index) => {
            let pane = s.panes.get(index)?;
            Some((&pane.patch, pane.path.as_str(), format!("pane{}/", pane.id), pane.generation))
        }
    }
}

/// A pane's bottom corners, just inside its 1 point border.
const BOTTOM_CORNERS: [f32; 4] = [0.0, 0.0, PANEL_RADIUS - 1.0, PANEL_RADIUS - 1.0];

fn diff(s: &State, shown: Shown, p: Palette) -> El {
    let round_bottom = !matches!(shown, Shown::Main(_)) || s.references.is_empty();
    let Some((patch, _, prefix, generation)) = shown_patch(s, shown) else {
        return el();
    };
    let id = match shown {
        Shown::Main(file) => file.id.clone(),
        Shown::Pane(index) => s.panes[index].file_id.clone(),
    };
    let patch = match patch {
        Some(Ok(Patch::Text(patch))) if patch.rows.is_empty() => {
            return message(
                "No text changes",
                "The file may have changed in mode or name only.",
                p,
            );
        }
        Some(Ok(Patch::Text(patch))) => patch,
        Some(Ok(Patch::Binary)) => {
            return message("Binary file", "A text diff is not available.", p);
        }
        Some(Err(error)) => return message("Couldn't load diff", error, p),
        None => return message("Loading diff…", "Reading both versions of this file.", p),
    };
    let split = s.split();
    let pane = match shown {
        Shown::Main(_) => None,
        Shown::Pane(index) => Some(index),
    };
    let count = if split {
        patch.split.len()
    } else {
        patch.rows.len()
    };
    let rows = col()
        .key(format!("{prefix}diff-rows"))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows_version((generation, split))
        .virtual_rows(
            count,
            ROW_HEIGHT,
            |_: &State, i| format!("diff-row/{i}").into(),
            move |s: &State, i| {
                // The main pane's file is looked up again: rows outlive this frame's borrow.
                let shown = match pane {
                    Some(index) => Shown::Pane(index),
                    None => match s.selected.and_then(|index| s.repo.as_ref()?.files.get(index)) {
                        Some(file) => Shown::Main(file),
                        None => return el(),
                    },
                };
                let Some((Some(Ok(Patch::Text(patch))), path, _, _)) = shown_patch(s, shown) else {
                    return el();
                };
                let at = Target {
                    path,
                    current: &s.references,
                    patch,
                };
                if split {
                    match patch.split.get(i) {
                        Some(SplitRow::Pair { left, right }) => row()
                            .w_full()
                            .h(ROW_HEIGHT)
                            .child(line(left.as_ref(), true, at, p).grow(1.0))
                            .child(el().w(1.0).h_full().fill(p.border))
                            .child(line(right.as_ref(), false, at, p).grow(1.0)),
                        Some(SplitRow::Fold { hidden }) => fold(*hidden, p),
                        None => el(),
                    }
                } else {
                    match patch.rows.get(i) {
                        Some(Row::Line(value)) => row()
                            .w_full()
                            .h(ROW_HEIGHT)
                            .child(line(Some(value), false, at, p).grow(1.0)),
                        Some(Row::Fold { hidden }) => fold(*hidden, p),
                        None => el(),
                    }
                }
            },
        );
    // Code text is selectable: a drag picks part of a line, or a run of lines, and adds it to
    // the composer as a chip once the press lets go. A click still refers to the whole line.
    let rows = rows.selection_group(true).on_selection_change(move |s: &mut State, change, _| {
        if change.dragging() {
            return;
        }
        let (Some(selection), Some(range)) = (change.selection(), change.virtual_document_selection()) else {
            return;
        };
        // The path starts at the line's own row, keyed `line/<label>/<left side>` (escaped).
        let left = range.start().child_path().split('/').next().is_some_and(|row| row.ends_with("%2Ftrue"));
        s.reference_selection(pane, range.start().row_index(), range.end().row_index(), left, selection.text());
    });
    col()
        .key(format!("{prefix}diff/{id}/{split}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        // The pane's rounded clip doesn't reach into a scroll view, so rows would paint over
        // its bottom corners; round them here, inside the pane's border. With the composer
        // under it, the composer is the bottom and rounds them instead.
        .clip_corners(if round_bottom { BOTTOM_CORNERS } else { [0.0; 4] })
        .child(rows)
}

fn fold(hidden: u32, p: Palette) -> El {
    row()
        .h(ROW_HEIGHT)
        .w_full()
        .px(7.0)
        .center_y()
        .fill(p.surface)
        .child(label(
            format!(
                "···  {hidden} unchanged {}",
                if hidden == 1 { "line" } else { "lines" }
            ),
            p.muted,
        ))
}

/// The file a diff row belongs to, and the line the composer is open on.
#[derive(Clone, Copy)]
struct Target<'a> {
    path: &'a str,
    /// What the composer holds; lines inside any of it are lit.
    current: &'a [LineReference],
    patch: &'a Text,
}

/// What clicking `value` refers to: a removed line by its old number, any other by its new one.
fn reference_for(value: &Line, path: &str) -> Option<LineReference> {
    let removed = value.kind == RowKind::Removed;
    let line = if removed {
        value.old_number
    } else {
        value.new_number.or(value.old_number)
    }?;
    Some(LineReference {
        path: path.to_owned(),
        line: Some(line),
        end: None,
        removed,
        text: value.text.clone(),
        excerpt: None,
    })
}

/// Whether `reference` takes in the line `clicked` refers to.
fn covers(reference: &LineReference, clicked: &LineReference) -> bool {
    let (Some(first), Some(line)) = (reference.line, clicked.line) else { return false };
    reference.path == clicked.path
        && reference.removed == clicked.removed
        && (first..=reference.end.unwrap_or(first)).contains(&line)
}

fn line(value: Option<&Line>, left_side: bool, at: Target, p: Palette) -> El {
    let Some(value) = value else {
        // The same padding as a line: a grown half gets its share plus its padding, so
        // halves that pad differently split a row unevenly.
        return el().h(ROW_HEIGHT).min_w(0.0).px(6.0).fill(p.surface);
    };
    let reference = reference_for(value, at.path);
    let current = reference
        .as_ref()
        .is_some_and(|reference| at.current.iter().any(|held| covers(held, reference)));
    let (mark, foreground, background) = match value.kind {
        RowKind::Added => ("+", p.added, p.added_bg),
        RowKind::Removed => ("−", p.removed, p.removed_bg),
        RowKind::Context => (" ", p.muted, p.surface),
    };
    let number = if left_side {
        value.old_number
    } else {
        value.new_number.or(value.old_number)
    };
    let mut line_row = row()
        .h(ROW_HEIGHT)
        .min_w(0.0)
        .px(6.0)
        .center_y()
        .gap(4.0)
        .fill(if current { p.selection } else { background });
    if let Some(reference) = reference {
        let label = reference.label();
        line_row = line_row
            .key(format!("line/{label}/{left_side}"))
            .role("button")
            .label(format!("Message Claude about {label}"))
            .hover(p.selection)
            .on_press(move |s: &mut State| s.compose(reference.clone()));
    }
    line_row
        .child(
            row().w(32.0).justify_end().child(
                text(number.map(|n| n.to_string()).unwrap_or_default())
                    .font(SMALL.mono())
                    .color(p.muted),
            ),
        )
        .child(text(mark).font(SMALL.mono()).color(foreground).w(8.0))
        .child(code(value, at.patch, p))
}

fn tone_color(ready: bool, any: bool, p: Palette) -> Color {
    if ready {
        p.added
    } else if any {
        p.accent
    } else {
        p.muted
    }
}

pub fn session_name(choice: &SessionChoice) -> String {
    choice
        .tie
        .title
        .clone()
        .unwrap_or_else(|| choice.tie.folder())
}

/// The toolbar's word on Claude: whether a message sent now would land, and where.
fn claude_status(s: &State, p: Palette) -> El {
    let claude: Vec<_> = s
        .sessions
        .iter()
        .flatten()
        .filter(|choice| choice.tie.agent == crate::Agent::Claude)
        .collect();
    let ready = s.ready_sessions();
    let (label, detail) = match (&s.sessions, s.target(), ready.len()) {
        (None, _, _) => ("Claude · checking…".to_owned(), String::new()),
        (_, Some(target), _) => (
            format!("Claude · {}", session_name(target)),
            format!(
                "Messages go to pid {} in {}, {}.",
                target.tie.pid,
                target.tie.folder(),
                if target.channel {
                    "over the onlydiffs channel"
                } else {
                    "typed into its Rex pane"
                }
            ),
        ),
        (_, None, 0) => match claude.first() {
            Some(choice) => (
                "Claude · not reachable".to_owned(),
                format!(
                    "{}\n\n{}",
                    choice.unavailable.unwrap_or_default(),
                    crate::agents::claude::explain_unreachable(&[])
                ),
            ),
            None => (
                "No Claude session".to_owned(),
                crate::agents::claude::explain_unreachable(&[]),
            ),
        },
        (_, None, count) => (
            format!("Claude · {count} sessions"),
            "Pick one in the composer.".to_owned(),
        ),
    };
    row()
        .key("claude-status")
        .role("status")
        .label(label.clone())
        .help(detail)
        .gap(5.0)
        .px(4.0)
        .center_y()
        .child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(tone_color(!ready.is_empty(), !claude.is_empty(), p)),
        )
        .child(label_text(label, p.muted))
}

fn label_text(value: String, color: Color) -> El {
    label(value, color)
}

fn composer(s: &State, p: Palette) -> El {
    let ready = s.ready_sessions();
    let target = s.target();
    let chips = (ready.len() > 1).then(|| {
        row().gap(3.0).children(ready.iter().map(|choice| {
            let pid = choice.tie.pid;
            let picked = target.is_some_and(|target| target.tie.pid == pid);
            el().key(format!("session/{pid}"))
                .role("radio")
                .checked(picked)
                .help(format!(
                    "pid {} in {}, via {}",
                    pid,
                    choice.tie.folder(),
                    choice.route()
                ))
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, p.accent)
                .h(20.0)
                .px(6.0)
                .radius(4.0)
                .center()
                .fill(if picked { p.selected } else { p.surface })
                .border(1.0, if picked { p.accent } else { p.border })
                .hover(p.hover)
                .child(label(
                    session_name(choice),
                    if picked { p.accent } else { p.muted },
                ))
                .on_press(move |s: &mut State| s.chosen = Some(pid))
        }))
    });
    let can_send = target.is_some() && !s.sending;
    let send = el()
        .key("send")
        .role("button")
        .label("Send to Claude")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(10.0)
        .radius(4.0)
        .center()
        .fill(if can_send { p.accent } else { p.selected })
        .hover(if can_send { p.accent_hover } else { p.selected })
        .child(label(
            if s.sending { "Sending…" } else { "Send" },
            if can_send { p.on_accent } else { p.muted },
        ))
        .on_press(State::send);
    let input = text_input(&s.draft, type_::LABEL)
        .key("composer-input")
        .label("Message about the referenced code")
        .placeholder("Ask Claude about this line…", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .grow(1.0)
        .min_w(0.0)
        .max_h(96.0)
        .px(7.0)
        .py(4.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, _| s.send());
    let note = s.sent.as_ref().map(|result| match result {
        Ok(to) => label(format!("Sent to {to}"), p.added).key("sent"),
        Err(error) => label(error.clone(), p.removed).key("send-error").truncate(),
    });
    let references = row().key("composer-chips").w_full().gap(4.0).wrap().children(
        s.references.iter().enumerate().map(|(index, reference)| reference_chip(index, reference, p)),
    );
    col()
        .key("composer")
        .clip_corners(BOTTOM_CORNERS)
        .w_full()
        .px(7.0)
        .py(6.0)
        .gap(5.0)
        .fill(p.base)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
        .on_escape(|s: &mut State, _| s.close_composer())
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(references.grow(1.0).min_w(0.0))
                .children(chips),
        )
        .child(row().w_full().gap(5.0).child(input).child(send))
        .children(note)
}

/// A line of code in the theme's syntax colours, its tabs drawn as four spaces.
fn code(value: &Line, patch: &Text, p: Palette) -> El {
    let (highlights, number) = if value.kind == RowKind::Removed {
        (patch.old.as_deref(), value.old_number)
    } else {
        (patch.new.as_deref(), value.new_number)
    };
    let spans = highlights
        .zip(number)
        .and_then(|(highlights, number)| highlights.lines.get(number.checked_sub(1)? as usize));
    let source = value.text.as_str();
    // Where each byte of the line lands once tabs are expanded.
    let mut shown = String::with_capacity(source.len());
    let mut at = vec![0; source.len() + 1];
    for (index, ch) in source.char_indices() {
        at[index] = shown.len();
        if ch == '\t' {
            shown.push_str("    ");
        } else {
            shown.push(ch);
        }
    }
    at[source.len()] = shown.len();
    let spans = spans
        .into_iter()
        .flatten()
        .filter(|span| span.range.start < span.range.end && span.range.end <= source.len())
        .map(|span| {
            let (color, italic) = crate::syntax::theme::style(span.id, &p.theme.syntax);
            let styled = rune::Span::new(at[span.range.start], at[span.range.end]).color(color);
            if italic { styled.italic() } else { styled }
        })
        .collect();
    rich(shown, spans)
        .font(CODE)
        .color(p.text)
        .selectable(true)
        .selection_color(p.selection)
        .grow(1.0)
        .min_w(0.0)
        .truncate()
}

/// The ⌘K palette over a dimmed window: a search field, then the matching rows by section.
fn command_palette(s: &State, open: &crate::palette::Open, p: Palette) -> El {
    let rows = s.palette_rows();
    let input = text_input(&open.query, type_::LABEL)
        .key("palette-input")
        .label("Search files, projects and commands")
        .placeholder("Search files, or run a command…", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .autofocus()
        .single_line()
        .w_full()
        .px(12.0)
        .py(10.0)
        .on_edit(|s: &mut State| &mut s.palette.as_mut().expect("the palette is open").query)
        .on_input_change(|s: &mut State, _| s.palette_edited())
        .on_input_key(|s: &mut State, key, tx| s.palette_key(key, tx))
        .on_submit(|s: &mut State, tx| {
            let highlight = s.palette.as_ref().map_or(0, |open| open.highlight);
            s.run_palette_tx(highlight, tx);
        });
    let mut list = col().key("palette-list").w_full().max_h(360.0).px(5.0).pb(5.0).gap(1.0);
    let mut section = "";
    for (index, item) in rows.iter().enumerate() {
        if item.section != section {
            section = item.section;
            list = list.child(
                text(section)
                    .font(SMALL)
                    .color(p.muted)
                    .px(7.0)
                    .pt(8.0)
                    .pb(3.0),
            );
        }
        let lit = index == open.highlight;
        let mut line = row()
            .key(crate::palette::row_key(index))
            .role("option")
            .label(item.label.clone())
            .h(28.0)
            .px(7.0)
            .gap(6.0)
            .center_y()
            .radius(4.0)
            .fill(if lit { p.selected } else { p.surface })
            .hover(p.hover)
            .on_press_tx(move |s: &mut State, tx| s.run_palette_tx(index, tx));
        if let crate::palette::Command::OpenFile(_) = item.command {
            line = line.child(
                text(crate::file_icon::for_path(&item.label))
                    .font(FILE_ICON)
                    .color(if lit { p.accent } else { p.muted })
                    .w(13.0)
                    .a11y_hidden(),
            );
        }
        list = list.child(
            line.child(
                text(item.label.clone())
                    .font(type_::LABEL)
                    .color(if lit { p.accent } else { p.text })
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate_middle(),
            )
            .children((!item.hint.is_empty()).then(|| label(item.hint.clone(), p.muted))),
        );
    }
    if rows.is_empty() {
        list = list.child(label("Nothing matches.", p.muted).px(7.0).py(8.0));
    }
    let panel = col()
        .key("palette")
        .role("dialog")
        .label("Command palette")
        .w(520.0)
        .radius(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .clip_rounded(PANEL_RADIUS)
        .modal(true, State::close_palette)
        .child(input)
        .child(el().w_full().h(1.0).fill(p.border))
        .child(list.scroll(ScrollSpec::default()));
    col()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .pt(84.0)
        .fill(hex("#00000066").expect("a valid scrim colour"))
        .child(panel)
}

/// A pane's title bar: the file's icon and path.
fn pane_header(path: String, p: Palette) -> El {
    row()
        .w_full()
        .h(32.0)
        .px(7.0)
        .gap(3.0)
        .center_y()
        .child(
            text(crate::file_icon::for_path(&path))
                .font(FILE_ICON)
                .color(p.accent)
                .w(14.0)
                .a11y_hidden(),
        )
        .child(text(path).font(CODE).color(p.text).grow(1.0).min_w(0.0).truncate_middle())
}

/// An extra pane: its file, a close button, and the diff.
fn extra_pane(s: &State, index: usize, p: Palette) -> El {
    let pane = &s.panes[index];
    let id = pane.id;
    let close = el()
        .key(format!("close-pane/{id}"))
        .role("button")
        .label("Close this pane")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(label("×".to_owned(), p.muted))
        .on_press(move |s: &mut State| s.close_pane(id));
    let body = if pane.gone {
        message("No longer changed", "This file left the change list.", p)
    } else {
        diff(s, Shown::Pane(index), p)
    };
    let focused = s.focused_pane == id;
    focus_on_press(review_panel(p), id)
        .key(format!("pane/{id}"))
        .border(1.0, if focused { p.focus } else { p.border })
        .child(
            pane_header(pane.path.clone(), p)
                .children(
                    s.repo
                        .as_ref()
                        .and_then(|repo| repo.files.iter().find(|file| file.id == pane.file_id))
                        .filter(|_| !pane.gone)
                        .map(|file| accept_button(s, file, p)),
                )
                .child(zoom_button(s, id, p))
                .child(close),
        )
        .child(el().w_full().h(1.0).fill(p.border))
        .child(body)
}

/// The panes as the layout tree has them, each divider draggable.
fn panes(s: &State, main: El, p: Palette) -> El {
    let kit = rune_kit::Kit::neutral(true);
    let mut main = Some(main);
    match s.zoomed_pane() {
        Some(id) => node(s, &crate::panes::Node::Leaf(id), &mut main, &kit, p),
        None => node(s, &s.layout, &mut main, &kit, p),
    }
}

fn node(s: &State, at: &crate::panes::Node, main: &mut Option<El>, kit: &rune_kit::Kit, p: Palette) -> El {
    match at {
        crate::panes::Node::Leaf(crate::panes::MAIN) => {
            let main = main.take().unwrap_or_else(el);
            if s.panes.is_empty() {
                main
            } else {
                let border = if s.focused_pane == crate::panes::MAIN { p.focus } else { p.border };
                focus_on_press(main.border(1.0, border), crate::panes::MAIN)
            }
        }
        crate::panes::Node::Leaf(id) => match s.panes.iter().position(|pane| pane.id == *id) {
            Some(index) => extra_pane(s, index, p),
            None => el(),
        },
        crate::panes::Node::Split { id, axis, ratio, first, second } => {
            let split = *id;
            let first = node(s, first, main, kit, p);
            let second = node(s, second, main, kit, p);
            rune_kit::SplitPane::new(*axis, *ratio, first, second)
                .key(format!("pane-split/{split}"))
                .min_sizes(180.0, 180.0)
                .divider_width(6.0)
                .divider_color(p.base)
                .active_color(p.accent)
                .on_change(move |s: &mut State, ratio| s.set_split_ratio(split, ratio))
                .build(kit)
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .w_full()
                .h_full()
        }
    }
}

/// The settings page, in place of the review: the diff layout is set here and nowhere else.
fn settings_page(s: &State, p: Palette) -> El {
    let current = s.settings.diff_layout;
    let choices = row().gap(3.0).children(crate::settings::DiffLayout::ALL.iter().map(|&layout| {
        let picked = layout == current;
        el().key(format!("layout/{}", layout.id()))
            .role("radio")
            .label(format!("{} diffs", layout.label()))
            .checked(picked)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(CONTROL_HEIGHT)
            .px(10.0)
            .radius(4.0)
            .center()
            .fill(if picked { p.selected } else { p.surface })
            .border(1.0, if picked { p.accent } else { p.border })
            .hover(p.hover)
            .child(label(layout.label(), if picked { p.accent } else { p.text }))
            .on_press(move |s: &mut State| s.set_layout(layout))
    }));
    let setting = |name: &str, detail: &str, control: El| {
        row()
            .w_full()
            .py(10.0)
            .gap(12.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(name.to_owned()).font(type_::LABEL).color(p.text))
                    .child(text(detail.to_owned()).font(SMALL).color(p.muted).wrap().w_full()),
            )
            .child(control)
    };
    review_panel(p)
        .key("settings-page")
        .on_escape(|s: &mut State, _| s.close_settings())
        .child(
            row()
                .w_full()
                .h(32.0)
                .px(12.0)
                .center_y()
                .child(text("Settings").font(type_::LABEL).color(p.text).grow(1.0))
                .child(button("close-settings", "Done", ButtonStyle::Plain, p, State::close_settings)),
        )
        .child(el().w_full().h(1.0).fill(p.border))
        .child(
            col()
                .w_full()
                .max_w(560.0)
                .px(16.0)
                .pt(14.0)
                .child(text("Appearance").font(SMALL).color(p.muted).pt(14.0).pb(2.0))
                .child(setting(
                    "Theme",
                    "Vesper, or one of the themes from Rex. New installs start in the theme Rex is set to.",
                    theme_choice(p),
                ))
                .child(text("Diffs").font(SMALL).color(p.muted).pt(14.0).pb(2.0))
                .child(setting(
                    "Layout",
                    "Unified puts removed lines above the lines that replace them; Split puts the old version on the left.",
                    choices,
                )),
        )
}

/// The button that opens the theme menu, showing the theme in use.
fn theme_choice(p: Palette) -> El {
    row()
        .key("theme-choice")
        .role("button")
        .label(format!("Theme: {}", p.theme.name))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(10.0)
        .gap(6.0)
        .radius(4.0)
        .center_y()
        .fill(p.surface)
        .border(1.0, p.border)
        .hover(p.hover)
        .child(el().size(10.0, 10.0).radius(5.0).fill(p.accent))
        .child(label(p.theme.name.clone(), p.text))
        .child(label("▾", p.muted))
        .on_press_tx(|s: &mut State, tx| s.choose_theme(tx))
}

/// Any press inside the pane, on a diff line included, focuses it; the press still does what
/// it does.
fn focus_on_press(pane: El, id: u64) -> El {
    pane.on_any_press(move |s: &mut State, _, at: rune::PointerEvent, _| {
        if at.x >= 0.0 && at.y >= 0.0 && at.x <= at.w && at.y <= at.h {
            s.focus_pane(id);
        }
    })
}

/// Zoom: the pane takes the whole review area, the others staying open behind it. Restore
/// puts the layout back as it was.
fn zoom_button(s: &State, id: u64, p: Palette) -> El {
    let zoomed = s.zoomed_pane() == Some(id);
    let (glyph, name) = if zoomed {
        (&crate::icons::RESTORE, "Restore pane")
    } else {
        (&crate::icons::ZOOM, "Zoom pane")
    };
    el().key(format!("zoom-pane/{id}"))
        .role("button")
        .label(name)
        .help(name)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(icon(glyph, 12.0).color(if zoomed { p.accent } else { p.muted }))
        .on_press(move |s: &mut State| s.toggle_zoom(id))
}

/// The updater in the toolbar: quiet until there is something to say, then "Restart to
/// Update" once a new version is in place.
fn update_status(s: &State, p: Palette) -> Option<El> {
    use crate::update::Status;
    let percent = |progress: Option<f32>| progress.map_or(String::new(), |f| format!(" {:.0}%", f * 100.0));
    Some(match &s.update {
        Status::Idle => return None,
        Status::Checking => label("Checking for updates…", p.muted).key("update-status"),
        Status::Downloading { version, progress } => {
            label(format!("Downloading {version}…{}", percent(*progress)), p.muted).key("update-status")
        }
        Status::Installing { version } => label(format!("Installing {version}…"), p.muted).key("update-status"),
        Status::UpToDate => label("onlydiffs is up to date", p.muted).key("update-status"),
        Status::Errored(error) => label(format!("Update failed: {error}"), p.removed)
            .key("update-status")
            .help(error.clone())
            .max_w(320.0)
            .truncate(),
        Status::Updated { version } => el()
            .key("restart-to-update")
            .role("button")
            .label(format!("Restart to update to {version}"))
            .help(format!("{version} is installed; restart to run it"))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent)
            .h(CONTROL_HEIGHT)
            .px(10.0)
            .radius(4.0)
            .center()
            .fill(p.accent)
            .hover(p.accent_hover)
            .child(label("Restart to Update", p.on_accent))
            .on_press_tx(|_: &mut State, tx| tx.relaunch()),
    })
}

/// Commit: asks the connected Claude session to commit everything, or opens the dialog.
fn commit_button(s: &State, p: Palette) -> El {
    let help = match s.target() {
        Some(target) => format!("Ask {} to commit all changes with a meaningful message", session_name(target)),
        None if s.ready_sessions().len() > 1 => "Choose which Claude session commits, or write the message yourself".into(),
        None => "Commit all changes with a message you write".into(),
    };
    el().key("commit")
        .role("button")
        .label("Commit")
        .help(help)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(10.0)
        .radius(4.0)
        .center()
        .fill(p.accent)
        .hover(p.accent_hover)
        .child(label(if s.committing { "Committing…" } else { "Commit" }, p.on_accent))
        .on_press_tx(|s: &mut State, tx| s.commit(tx))
}

/// What the last commit did, for a few seconds.
fn commit_note(s: &State, p: Palette) -> Option<El> {
    use crate::commit::Outcome;
    let (outcome, _) = s.commit_note.as_ref()?;
    Some(match outcome {
        Ok(Outcome::Asked(to)) => label(format!("Asked {to} to commit"), p.added).key("commit-note"),
        Ok(Outcome::Sent(to)) => label(format!("Sent to {to}"), p.added).key("commit-note"),
        Ok(Outcome::Committed { hash, subject }) => {
            label(format!("Committed {hash} · {subject}"), p.added).key("commit-note").max_w(280.0).truncate()
        }
        Err(error) => label(error.clone(), p.removed).key("commit-note").help(error.clone()).max_w(280.0).truncate(),
    })
}

/// The commit message dialog, for when no agent writes it.
fn commit_dialog(s: &State, dialog: &crate::commit::Dialog, p: Palette) -> El {
    let explain = dialog
        .reason
        .clone()
        .unwrap_or_else(|| "No Claude session is connected, so write the message yourself.".into());
    let input = text_input(&dialog.message, type_::LABEL)
        .key("commit-message")
        .label("Commit message")
        .placeholder("What changed, and why", p.muted)
        .color(p.text)
        .caret(p.text, p.selection)
        .focus_ring(1.0, 1.0, p.accent)
        .autofocus()
        .w_full()
        .min_h(64.0)
        .max_h(160.0)
        .px(8.0)
        .py(6.0)
        .radius(4.0)
        .fill(p.input)
        .on_edit(|s: &mut State| &mut s.commit_dialog.as_mut().expect("the dialog is open").message)
        .on_submit(|s: &mut State, _| s.commit_with_message());
    let ready = !dialog.message.text.trim().is_empty() && !s.committing;
    let commit = el()
        .key("commit-confirm")
        .role("button")
        .label("Commit all changes")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(CONTROL_HEIGHT)
        .px(12.0)
        .radius(4.0)
        .center()
        .fill(if ready { p.accent } else { p.selected })
        .hover(if ready { p.accent_hover } else { p.selected })
        .child(label(if s.committing { "Committing…" } else { "Commit" }, if ready { p.on_accent } else { p.muted }))
        .on_press(State::commit_with_message);
    let panel = col()
        .key("commit-dialog")
        .role("dialog")
        .label("Commit all changes")
        .w(460.0)
        .px(14.0)
        .py(14.0)
        .gap(10.0)
        .radius(PANEL_RADIUS)
        .fill(p.surface)
        .border(1.0, p.border)
        .modal(true, State::close_commit_dialog)
        .child(text("Commit all changes").font(type_::LABEL).color(p.text))
        .child(label(explain, p.muted).wrap())
        .child(input)
        .children(dialog.error.clone().map(|error| label(error, p.removed).key("commit-error").wrap()))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(el().grow(1.0))
                .child(button("commit-cancel", "Cancel", ButtonStyle::Plain, p, State::close_commit_dialog))
                .child(commit),
        );
    col()
        .key("commit-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .pt(120.0)
        .fill(hex("#00000066").expect("a valid scrim colour"))
        .child(panel)
}

/// Accept, at the right of a file's title bar: stages the file. On a staged file it reads
/// Accepted and takes it back out.
fn accept_button(s: &State, file: &onlydiffs_core::contract::FileChange, p: Palette) -> El {
    let id = file.id.clone();
    let busy = s.accepting.as_deref() == Some(file.id.as_str());
    let (title, help) = if file.staged {
        ("Accepted", format!("{} is staged. Press to take it back out.", file.path))
    } else {
        ("Accept", format!("Mark {} reviewed and stage it", file.path))
    };
    let mut button = row()
        .key(format!("accept/{}", file.id))
        .role("button")
        .label(format!("{title} {}", file.path))
        .help(help)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .radius(4.0)
        .center()
        .on_press(move |s: &mut State| s.toggle_accept(&id));
    button = if file.staged {
        button
            .border(1.0, p.border)
            .hover(p.hover)
            .child(label("✓", p.added))
            .child(label(title, p.muted))
    } else {
        button
            .fill(p.accent)
            .hover(p.accent_hover)
            .child(label(if busy { "Accepting…" } else { title }, p.on_accent))
    };
    button
}

/// One reference in the composer: what it points at, and a × that takes just it off.
fn reference_chip(index: usize, reference: &LineReference, p: Palette) -> El {
    let name = reference.label();
    let shown = match &reference.excerpt {
        Some(excerpt) => {
            let first = excerpt.lines().next().unwrap_or_default().trim();
            let short: String = first.chars().take(24).collect();
            let more = first.chars().count() > 24 || excerpt.lines().count() > 1;
            format!("{name} “{short}{}”", if more { "…" } else { "" })
        }
        None => name.clone(),
    };
    row()
        .key(format!("chip/{index}"))
        .role("group")
        .label(shown.clone())
        .help(reference.excerpt.clone().unwrap_or_else(|| name.clone()))
        .h(22.0)
        .pl(7.0)
        .pr(2.0)
        .gap(3.0)
        .center_y()
        .radius(4.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .child(
            text(crate::file_icon::for_path(&reference.path))
                .font(FILE_ICON)
                .color(p.accent)
                .w(12.0)
                .a11y_hidden(),
        )
        .child(text(shown).font(SMALL.mono()).color(p.text).max_w(260.0).truncate_middle())
        .child(
            el().key(format!("chip-remove/{index}"))
                .role("button")
                .label(format!("Remove {name}"))
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, p.accent)
                .size(18.0, 18.0)
                .radius(3.0)
                .center()
                .hover(p.hover)
                .child(label("×", p.muted))
                .on_press(move |s: &mut State| s.remove_reference(index)),
        )
}
