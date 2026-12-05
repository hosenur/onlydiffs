use onlydiffs_core::contract::{ChangeStatus, FileChange};
use rune::color::hex;
use rune::tok::type_;
use rune::{
    Color, Cx, El, GrowthSpec, ScrollSpec, TextStyle, col, el, icon, row, text, text_input,
};

use crate::State;
use crate::agents::{LineReference, SessionChoice};
use crate::engine::{Line, Row, RowKind, SplitRow};
use crate::projects::folder_name;
use crate::review::Patch;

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
}

impl Palette {
    fn vesper() -> Self {
        // https://github.com/raunofreiberg/vesper/blob/main/themes/Vesper-dark-color-theme.json
        let color = |value| hex(value).expect("valid Vesper color");
        Self {
            base: color("#101010"),
            surface: color("#161616"),
            border: color("#1c1c1c"),
            input: color("#1c1c1c"),
            selected: color("#232323"),
            hover: color("#282828"),
            text: color("#fff"),
            muted: color("#a0a0a0"),
            accent: color("#ffc799"),
            accent_hover: color("#ffcfa8"),
            on_accent: color("#000"),
            selection: color("#ffffff25"),
            added: color("#99ffe4"),
            added_bg: color("#99ffe415"),
            removed: color("#ff8080"),
            removed_bg: color("#ff808015"),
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
    let p = Palette::vesper();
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
    if let Some(repo) = s.repo.as_ref().filter(|_| !s.home) {
        toolbar = toolbar
            .child(
                label(repo.repo_path.clone(), p.muted)
                    .grow(2.0)
                    .truncate_middle(),
            )
            .child(claude_status(s, p))
            .child(button(
                "refresh",
                "Refresh",
                ButtonStyle::Plain,
                p,
                State::refresh,
            ));
    }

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
                            icon(&crate::icons::FOLDER, 14.0)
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
    let panel = review_panel(p);
    let review = match file {
        Some(file) => panel
            .child(
                row()
                    .w_full()
                    .h(32.0)
                    .px(7.0)
                    .gap(3.0)
                    .center_y()
                    .child(
                        text(file.path.clone())
                            .font(CODE)
                            .color(p.text)
                            .grow(1.0)
                            .truncate_middle(),
                    )
                    .child(button(
                        "unified",
                        "Unified",
                        if s.split {
                            ButtonStyle::Plain
                        } else {
                            ButtonStyle::Selected
                        },
                        p,
                        |s| s.split = false,
                    ))
                    .child(button(
                        "split",
                        "Split",
                        if s.split {
                            ButtonStyle::Selected
                        } else {
                            ButtonStyle::Plain
                        },
                        p,
                        |s| s.split = true,
                    )),
            )
            .child(el().w_full().h(1.0).fill(p.border))
            .child(diff(s, file, p))
            .children(s.reference.as_ref().map(|reference| composer(s, reference, p))),
        None => panel.child(message(
            "Working tree clean",
            "Staged, unstaged, and untracked files appear here when they change.",
            p,
        )),
    };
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

fn diff(s: &State, file: &FileChange, p: Palette) -> El {
    let patch = match &s.patch {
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
    let split = s.split;
    let count = if split {
        patch.split.len()
    } else {
        patch.rows.len()
    };
    let rows = col()
        .key("diff-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows_version((s.generation, split))
        .virtual_rows(
            count,
            ROW_HEIGHT,
            |_: &State, i| format!("diff-row/{i}").into(),
            move |s: &State, i| {
                let Some(Ok(Patch::Text(patch))) = &s.patch else {
                    return el();
                };
                let Some(path) = s
                    .selected
                    .and_then(|index| s.repo.as_ref()?.files.get(index))
                    .map(|file| file.path.as_str())
                else {
                    return el();
                };
                let at = Target {
                    path,
                    current: s.reference.as_ref(),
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
    col()
        .key(format!("diff/{}/{split}", file.id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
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
    current: Option<&'a LineReference>,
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
        removed,
        text: value.text.clone(),
    })
}

fn line(value: Option<&Line>, left_side: bool, at: Target, p: Palette) -> El {
    let Some(value) = value else {
        return el().h(ROW_HEIGHT).min_w(0.0).fill(p.surface);
    };
    let reference = reference_for(value, at.path);
    let current = reference.is_some() && reference.as_ref() == at.current;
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
        .child(
            text(value.text.replace('\t', "    "))
                .font(CODE)
                .color(p.text)
                .grow(1.0)
                .truncate(),
        )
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

fn session_name(choice: &SessionChoice) -> String {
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
                "Messages go to pid {} in {}.",
                target.tie.pid,
                target.tie.folder()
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

fn composer(s: &State, reference: &LineReference, p: Palette) -> El {
    let ready = s.ready_sessions();
    let target = s.target();
    let chips = (ready.len() > 1).then(|| {
        row().gap(3.0).children(ready.iter().map(|choice| {
            let pid = choice.tie.pid;
            let picked = target.is_some_and(|target| target.tie.pid == pid);
            el().key(format!("session/{pid}"))
                .role("radio")
                .checked(picked)
                .help(format!("pid {} in {}", pid, choice.tie.folder()))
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
        .label(format!("Message about {}", reference.label()))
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
    let close = el()
        .key("close-composer")
        .role("button")
        .label("Close the composer")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent)
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .hover(p.hover)
        .child(label("×".to_owned(), p.muted))
        .on_press(State::close_composer);
    col()
        .key("composer")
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
                .child(
                    text(reference.label())
                        .font(SMALL.mono())
                        .color(p.accent)
                        .min_w(0.0)
                        .truncate_middle(),
                )
                .child(el().grow(1.0))
                .children(chips)
                .child(close),
        )
        .child(row().w_full().gap(5.0).child(input).child(send))
        .children(note)
}
