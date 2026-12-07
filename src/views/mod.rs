use super::*;
use crate::controls::{Button, Input, KeyboardFocus, OneLine, field_fill, readable};
use std::rc::Rc;
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    animation::ease_out_cubic,
    slider::Slider,
    button::ButtonVariants,
    menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    popover::Popover,
    input::{IndentInline, OutdentInline, Textarea},
    scroll::{Scrollable, ScrollableElement, Scrollbar},
};

mod branches;
mod changes;
mod chrome;
mod history;
mod pulls;
mod settings;
mod xray;

/// How long a menu or a dialog takes to arrive, on the ease-out curve the
/// component library gives its own dropdowns. The animation element lands on its
/// final value at once when the system asks for reduced motion.
const ENTER: Duration = Duration::from_millis(150);
/// Ink of a floating layer's hairline ring, as a fraction of the foreground —
/// `POPOVER_RING_INK` upstream in gpui-component, whose shadow helpers are private.
const SURFACE_RING: f32 = 0.1;

/// Sizes in this file are written in pixels at the default text size and drawn in rems, so
/// the whole window grows with the text size chosen in Settings. `gpui::px` stays for the
/// few sizes that must not scale.
fn px(pixels: f32) -> Rems {
    rems(pixels / BASE_TEXT)
}

/// The same length in real pixels at the current text size, for measuring and comparing.
fn scaled(pixels: f32, cx: &App) -> Pixels {
    cx.theme().font_size * (pixels / BASE_TEXT)
}

/// The display face: headings and the fields of the top bar.
const DISPLAY: &str = "Archivo";
/// Height of one row in every list.
const ROW: f32 = 35.;
/// Text size and row height of code in a diff.
const CODE_SIZE: f32 = 13.;
/// 24px, so each line's staging box is a 24px target.
const CODE_ROW: f32 = 24.;
/// The summary line Git tools show in full.
const SUMMARY_LENGTH: usize = 72;
/// Right padding of a scrolling list, so nothing sits under its scrollbar.
const GUTTER: f32 = 22.;

fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn column() -> Div {
    div().flex().flex_col()
}
fn grouped_count(value: usize) -> String {
    let mut digits = value.to_string();
    let length = digits.len();
    for offset in (3..length).step_by(3) {
        digits.insert(length - offset, ',');
    }
    digits
}
pub(crate) fn plural(count: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        grouped_count(count),
        if count == 1 { one } else { many }
    )
}

fn heading(label: impl Into<SharedString>) -> Div {
    let label = label.into();
    div()
        .font_family(DISPLAY)
        .text_size(px(20.))
        .line_height(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(readable(format!("heading-{label}"), label))
}
/// A line about one of GitHub's rules for the branch, edged in the warning colour, or in the
/// danger colour when it stops the commit.
fn rule_note(id: impl Into<SharedString>, text: String, stops: bool, cx: &App) -> Div {
    column()
        .gap_1()
        .items_start()
        .pl_2()
        .border_l_2()
        .border_color(if stops { cx.theme().danger } else { cx.theme().warning })
        .text_size(px(13.))
        .line_height(px(18.))
        .child(readable(id, text))
}

fn caption(label: impl Into<SharedString>, cx: &App) -> Div {
    let value = label.into();
    div()
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(cx.theme().muted_foreground)
        .child(readable(format!("caption-{value}"), value))
}
#[track_caller]
fn scroller(id: &'static str) -> Scrollable<Stateful<Div>> {
    column().id(id).flex_1().min_h_0().overflow_y_scrollbar()
}
/// A heading inside a list or a pane, or the one line an empty list shows.
fn section(label: impl Into<SharedString>, cx: &App) -> Div {
    let label = label.into();
    div()
        .px_3()
        .pt_3()
        .pb_1()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.))
        .text_color(cx.theme().muted_foreground)
        .child(readable(format!("heading-{label}"), label))
}
fn empty(title: &str, help: &str, cx: &App) -> Div {
    column()
        .p_6()
        .gap_1()
        .child(heading(title.to_owned()))
        .child(caption(help.to_owned(), cx))
}
/// The structural rule between regions, drawn in the ink itself.
fn rule(cx: &App) -> Hsla {
    cx.theme().foreground.opacity(0.16)
}
/// Text colours of a list row: its ink and the quieter one, the same selected or not.
fn row_inks(_selected: bool, cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    (theme.foreground, theme.muted_foreground)
}
fn list_style(button: Button, selected: bool, cx: &App) -> Button {
    let theme = cx.theme();
    let (fill, hover) = if selected {
        (theme.muted, theme.muted)
    } else {
        (theme.transparent, theme.accent)
    };
    painted(button, fill, row_inks(selected, cx).0, hover, cx)
}
/// A button in colours of its own. The library paints a custom colour as a faint tint of
/// itself, so the solid fill goes on the button directly.
fn painted(button: Button, fill: Hsla, ink: Hsla, hover: Hsla, cx: &App) -> Button {
    button
        .custom(
            gpui_component::button::ButtonCustomVariant::new(cx)
                .color(fill)
                .foreground(ink)
                .hover(hover)
                .active(hover),
        )
        .bg(fill)
}
/// One soft offset shadow under a floating layer — DESIGN.md's single elevation — copied
/// from shadcn/ui's popup shadow, whose recipe gpui-component keeps private
/// (`src/styled.rs`): a 1px ring standing in for a border, then two blurred layers whose
/// radii are Tailwind's halved, as a CSS box-shadow's blur is defined.
fn surface_shadow(ring: Hsla, strength: f32) -> Vec<BoxShadow> {
    let strength = strength.clamp(0., 1.);
    let ink = hsla(0., 0., 0., 0.1 * strength);
    vec![
        BoxShadow::new(gpui::px(0.), gpui::px(0.), ring.alpha(ring.a * strength))
            .blur_radius(gpui::px(0.))
            .spread_radius(gpui::px(1.)),
        BoxShadow::new(gpui::px(0.), gpui::px(4.), ink)
            .blur_radius(gpui::px(3.))
            .spread_radius(gpui::px(-1.)),
        BoxShadow::new(gpui::px(0.), gpui::px(2.), ink)
            .blur_radius(gpui::px(2.))
            .spread_radius(gpui::px(-2.)),
    ]
}

/// A dialog over dimmed paper, fading in as one layer over ENTER: the dimming, the
/// card and its shadow together, since GPUI has no group compositing to fade a card
/// separately from its own shadow. The card itself rises the last 8px into place.
/// Focus trapping and Escape live on the card, which each caller builds.
fn modal_layer(
    key: &'static str,
    title: &str,
    card: impl Styled + IntoElement + 'static,
    cx: &App,
) -> AnyElement {
    let ring = cx.theme().foreground.alpha(SURFACE_RING);
    let card = card.relative().shadow(surface_shadow(ring, 1.)).with_animation(
        ElementId::Name(format!("modal-rise-{key}").into()),
        Animation::new(ENTER).with_easing(ease_out_cubic),
        move |card, delta| card.top(px(8. * (1. - delta))),
    );
    let backdrop = div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().background.opacity(0.75))
        .p_4()
        .child(card);
    let layer = backdrop.with_animation(
        ElementId::Name(format!("modal-open-{key}").into()),
        Animation::new(ENTER).with_easing(ease_out_cubic),
        |layer, delta| layer.opacity(delta),
    );
    crate::accessibility::modal(layer, title)
}
/// Width of the list column every page leads with.
fn list_width(compact: bool) -> f32 {
    if compact { 300. } else { 388. }
}
/// The list column itself.
fn sidebar(compact: bool, cx: &App) -> Div {
    column()
        .w(px(list_width(compact)))
        .flex_shrink_0()
        .border_r_2()
        .border_color(rule(cx))
}
/// Room for a list row's text. A button sizes itself to what it holds, so text inside one
/// only truncates when it is given its width: the column, less its rule and `taken`.
fn row_text(compact: bool, taken: f32) -> f32 {
    list_width(compact) - 2. - taken
}
/// Width of [`line_counts`]. The code face advances 0.6 em, so its text can be measured here.
fn line_counts_width(lines: git::LineCount) -> f32 {
    let advance = 12. * 0.6;
    let width = |count: u32| (grouped_count(count as usize).len() + 1) as f32 * advance;
    (width(lines.0) + if lines.1 > 0 { 8. + width(lines.1) } else { 0. }).ceil()
}
const RECENT_BRANCHES: &str = "Recent branches";
const LOCAL_BRANCHES: &str = "Local branches";
const REMOTE_BRANCHES: &str = "Remote branches";

/// One line of the branch list. A branch is named by its group and its place in that group.
/// Every line is a row tall, so the list builds only the lines in view.
enum RefLine {
    Heading(SharedString),
    Branch { group: &'static str, remote: bool, index: usize },
    Worktree(usize),
    Stash(usize),
}

/// One line of a page's list: a hairline below it, a surface step while it is the selected one.
fn list_row(selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let (ink, _) = row_inks(selected, cx);
    let hover = theme.accent;
    row()
        .min_h(px(ROW))
        .flex_shrink_0()
        .pr_3()
        .gap_2()
        .border_b_1()
        .border_color(theme.border)
        .text_color(ink)
        .when(selected, |line| line.bg(theme.muted))
        .when(!selected, |line| line.hover(move |style| style.bg(hover)))
}
/// A button inside a list row. The row paints hover and selection, so the button stays clear.
fn clear_style(button: Button, selected: bool, cx: &App) -> Button {
    let clear = cx.theme().transparent;
    painted(button, clear, row_inks(selected, cx).0, clear, cx)
}
/// A stop on the track: filled once the commit has reached the remote, hollow while it is
/// still local.
fn stop(size: f32, filled: bool, color: Hsla) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .border_2()
        .border_color(color)
        .when(filled, |stop| stop.bg(color))
}
/// The name of whatever a detail pane is showing.
fn title(label: impl Into<SharedString>, narrow: bool) -> Div {
    let label = label.into();
    div()
        .min_w_0()
        .font_family(DISPLAY)
        .text_size(px(if narrow { 20. } else { 24. }))
        .line_height(px(if narrow { 24. } else { 28. }))
        .font_weight(FontWeight::SEMIBOLD)
        .child(readable(format!("heading-{label}"), label))
}
/// A named group of related actions in a detail pane. The names share one column.
fn action_group(label: &'static str, buttons: Div, cx: &App) -> Div {
    row()
        .items_start()
        .px_5()
        .py_2()
        .gap_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(px(88.))
                .flex_shrink_0()
                .pt(px(7.))
                .text_size(px(13.))
                .text_color(cx.theme().muted_foreground)
                .child(readable(format!("group-{label}"), label)),
        )
        .child(buttons.flex_1().min_w_0().flex_wrap().gap_2())
}
/// The frame around a set of choices where exactly one is on. The chosen one is inverted.
fn segmented(cx: &App) -> Div {
    row()
        .gap_0()
        .flex_shrink_0()
        .border_1()
        .border_color(cx.theme().input)
        .rounded(cx.theme().radius)
        .overflow_hidden()
}
/// A bordered button that opens a menu.
fn checkbox(checked: bool, selected: bool, cx: &App) -> Div {
    let (ink, _) = row_inks(selected, cx);
    let paper = cx.theme().background;
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(px(2.))
        .border_1()
        .border_color(ink)
        .bg(if checked { ink } else { paper })
        .when(checked, |d| d.child(icons::glyph(icons::Glyph::Check, paper)))
}
/// Lines added and removed, in the two colours that mean only that.
fn line_counts(lines: git::LineCount, selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    // An inverted row has the other theme's background, so it takes the other theme's pair.
    let pair = usize::from(selected != theme.is_dark());
    let (added, removed) = (ADDED[pair], REMOVED[pair]);
    row()
        .gap_2()
        .flex_shrink_0()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(12.))
        .child(
            div()
                .text_color(rgb(added))
                .child(format!("+{}", grouped_count(lines.0 as usize))),
        )
        .when(lines.1 > 0, |r| {
            r.child(
                div()
                    .text_color(rgb(removed))
                    .child(format!("\u{2212}{}", grouped_count(lines.1 as usize))),
            )
        })
}
/// The names of the two versions over a side-by-side diff.
fn side_labels(labels: [&'static str; 2], cx: &App) -> Div {
    row()
        .gap_0()
        .h(px(26.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(cx.theme().border)
        .children(labels.into_iter().map(|label| {
            div()
                .w_1_2()
                .px_3()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(readable(format!("diff-side-{label}"), label))
        }))
}
/// The last part of a path: the folder's own name.
fn folder_name(path: &str) -> String {
    let path = Path::new(path);
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
/// Commits being dragged in History, newest first.
#[derive(Clone)]
pub(super) struct DraggedCommits {
    ids: Vec<String>,
    label: SharedString,
}

impl Render for DraggedCommits {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded(px(6.))
            .bg(cx.theme().foreground)
            .text_color(cx.theme().background)
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.label.clone())
    }
}

/// Where commits dropped onto another commit go.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Landing {
    Above,
    Into,
    Below,
}

/// One line of an action menu; `None` is a rule between groups.
type MenuEntry = Option<(SharedString, Rc<dyn Fn(&mut GitDesk, &mut Window, &mut Context<GitDesk>)>)>;

/// The entry that adds the commit before the oldest of `run` to History's selection, as a
/// click with Shift held does. `run` is newest first.
fn grow_entry(repo: &git::Snapshot, run: &[&git::Commit]) -> Option<MenuEntry> {
    let (newest, oldest) = (run.first()?, run.last()?);
    let [before] = oldest.parents.as_slice() else {
        return None;
    };
    repo.commits.iter().any(|commit| commit.id == *before).then(|| {
        let (from, to) = (newest.id.clone(), before.clone());
        entry("Also select previous commit", move |app, w, cx| app.select_run(&from, &to, w, cx))
    })
}

/// Entries that repeat `run`, given newest first, on each of the other local branches.
/// shortcut: one entry for every branch, so a repository with dozens of them needs a
/// branch picker here instead.
fn pick_entries(repo: &git::Snapshot, run: &[&git::Commit]) -> Vec<MenuEntry> {
    // A merge has no one change to repeat, and a branch is not left in the middle of an operation.
    if repo.operation.is_some() || run.iter().any(|commit| commit.parents.len() > 1) {
        return Vec::new();
    }
    let commits: Vec<_> = run.iter().rev().map(|commit| commit.id.clone()).collect();
    repo.local
        .iter()
        .filter(|branch| **branch != repo.branch)
        .map(|branch| {
            let (branch, commits) = (branch.clone(), commits.clone());
            entry(format!("Cherry-pick onto {branch}"), move |app, w, cx| {
                app.pick_onto(branch.clone(), commits.clone(), w, cx)
            })
        })
        .collect()
}

fn entry(
    label: impl Into<SharedString>,
    run: impl Fn(&mut GitDesk, &mut Window, &mut Context<GitDesk>) + 'static,
) -> MenuEntry {
    Some((label.into(), Rc::new(run)))
}

/// The entries as a right-click menu.
fn popup(mut menu: PopupMenu, view: &WeakEntity<GitDesk>, entries: Vec<MenuEntry>) -> PopupMenu {
    for entry in entries {
        menu = match entry {
            Some((label, run)) => {
                let view = view.clone();
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |app, cx| run(app, window, cx));
                }))
            }
            None => menu.separator(),
        };
    }
    menu
}

/// Moves focus to the next or previous stop inside `scope`, wrapping at its ends.
pub fn step_focus(scope: &FocusHandle, back: bool, window: &mut Window, cx: &mut App) {
    let mut first = None;
    loop {
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        let Some(focus) = window.focused(cx) else {
            break;
        };
        if scope.contains_focused(window, cx) || first.as_ref() == Some(&focus) {
            break;
        }
        first.get_or_insert(focus);
    }
}

/// Actions for one row of the changed files list, shared by its right-click menu and the
/// File actions button. `count` is how many selected rows the group actions cover.
fn file_menu(
    file: &git::FileChange,
    staged: bool,
    count: usize,
    editors: &[editors::Editor],
    skip_blame: bool,
) -> Vec<MenuEntry> {
    let mut menu = Vec::new();
    let path = file.path.clone();
    if !file.has_conflict() {
        let label = match (staged, count) {
            (false, 1) => "Include in commit".to_owned(),
            (true, 1) => "Exclude from commit".to_owned(),
            (false, _) => format!("Include {count} selected files"),
            (true, _) => format!("Exclude {count} selected files"),
        };
        let target = file.clone();
        menu.push(entry(label, move |app, w, cx| {
            app.include(&target, staged, w, cx)
        }));
        let label = if count == 1 {
            "Discard changes…".to_owned()
        } else {
            format!("Discard {count} selected changes…")
        };
        let target = file.clone();
        menu.push(entry(label, move |app, w, cx| {
            app.discard_file(&target, staged, w, cx)
        }));
        let label = if count == 1 {
            "Stash this change…".to_owned()
        } else {
            format!("Stash {count} selected changes…")
        };
        let target = file.clone();
        menu.push(entry(label, move |app, w, cx| {
            app.stash_file(&target, staged, w, cx)
        }));
        menu.push(None);
    }
    if file.index == '?' {
        let mut patterns = vec![("Ignore file".to_owned(), git::ignore_pattern(&path))];
        if let Some(extension) = Path::new(&path).extension().and_then(|e| e.to_str()) {
            patterns.push((
                format!("Ignore all .{extension} files"),
                format!("*.{extension}"),
            ));
        }
        for (label, pattern) in patterns {
            menu.push(entry(label, move |app, w, cx| {
                let pattern = pattern.clone();
                app.mutate("Updating .gitignore…", w, cx, move |root| {
                    git::ignore(root, &pattern)
                })
            }));
        }
        menu.push(None);
    }
    for (label, absolute) in [("Copy file path", true), ("Copy relative path", false)] {
        let path = path.clone();
        menu.push(entry(label, move |app, _, cx| {
            let Some(root) = app.root() else {
                return;
            };
            let text = if absolute {
                root.join(&path)
            } else {
                PathBuf::from(&path)
            };
            cx.write_to_clipboard(ClipboardItem::new_string(native(&text)));
        }));
    }
    let blame_path = path.clone();
    menu.push(None);
    if skip_blame {
        let path = path.clone();
        menu.push(entry("Show blame, skipping formatting", move |app, w, cx| {
            let path = path.clone();
            app.inspect(format!("Blame · {path}"), w, cx, move |root| {
                git::blame(root, &path, true).map(String::from)
            });
        }));
    }
    menu.push(entry(
        if skip_blame { "Show blame in full" } else { "Show blame" },
        move |app, w, cx| {
            let path = blame_path.clone();
            app.inspect(format!("Blame · {path}"), w, cx, move |root| {
                git::blame(root, &path, false).map(String::from)
            });
        },
    ));
    let reveal = path.clone();
    menu.push(None);
    menu.push(entry(REVEAL, move |app, w, cx| {
        app.reveal(Some(reveal.clone()), w, cx)
    }));
    if file.work_tree == 'D' || file.index == 'D' {
        return menu;
    }
    for editor in editors {
        let label = format!("Open in {}", editor.name);
        let (editor, path) = (editor.path.clone(), path.clone());
        menu.push(entry(label, move |app, w, cx| {
            if let Some(root) = app.root() {
                app.launch_editor(Some(editor.clone()), root.join(&path), w, cx);
            }
        }));
    }
    menu.push(entry("Open with default program", move |app, w, cx| {
        let path = path.clone();
        app.external("Opening file…", w, cx, move |root| {
            open_local(&root.join(path))
        });
    }));
    menu
}
/// The word, the letter and the colour of a change. Only new, deleted and conflicted files are
/// coloured, so the common case stays quiet.
fn file_status(change: char, cx: &App) -> (&'static str, &'static str, Hsla) {
    let theme = cx.theme();
    match change {
        'D' => ("Deleted", "D", theme.danger),
        '?' => ("New", "N", theme.success),
        'A' => ("Added", "A", theme.success),
        'M' => ("Modified", "M", theme.foreground),
        'T' => ("Type change", "T", theme.foreground),
        'R' => ("Renamed", "R", theme.foreground),
        'C' => ("Copied", "C", theme.foreground),
        'U' => ("Conflict", "U", theme.danger),
        _ => ("Changed", "M", theme.foreground),
    }
}
/// The boxed status letter every file list leads with. A conflict is the one filled box.
fn status_box(change: char, cx: &App) -> Div {
    let (_, letter, color) = file_status(change, cx);
    let filled = change == 'U';
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(18.))
        .rounded(px(2.))
        .border_1()
        .border_color(color)
        .when(filled, |d| d.bg(color))
        .text_color(if filled { cx.theme().background } else { color })
        .font_family(cx.theme().mono_font_family.clone())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(11.))
        .line_height(px(14.))
        .child(letter)
}
/// A file's bytes as a picture, when they begin as one of the kinds GitDesk draws.
pub(super) fn picture(bytes: Vec<u8>) -> Option<std::sync::Arc<Image>> {
    let format = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xff, 0xd8, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::Gif,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ImageFormat::Webp,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        _ => return None,
    };
    Some(std::sync::Arc::new(Image::from_bytes(format, bytes)))
}
/// The width and height of a picture, read from its header alone.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    ::image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// Where two pictures differ, as a picture: black where they agree, brighter the more they
/// differ. They are laid over each other from the top left corner.
pub(super) fn difference(before: &[u8], after: &[u8]) -> Option<std::sync::Arc<Image>> {
    use ::image::{Rgba, RgbaImage};
    let [before, after] =
        [before, after].map(|bytes| ::image::load_from_memory(bytes).ok().map(|picture| picture.to_rgba8()));
    let (before, after) = (before?, after?);
    // Colour is weighed by how opaque it is, so a transparent pixel reads as no colour.
    let at = |picture: &RgbaImage, x: u32, y: u32| {
        let Some(&Rgba([r, g, b, a])) = picture.get_pixel_checked(x, y) else {
            return [0u16; 3];
        };
        [r, g, b].map(|channel| u16::from(channel) * u16::from(a) / 255)
    };
    let width = before.width().max(after.width());
    let height = before.height().max(after.height());
    let difference = RgbaImage::from_fn(width, height, |x, y| {
        let (old, new) = (at(&before, x, y), at(&after, x, y));
        let [r, g, b] = [0, 1, 2].map(|c| old[c].abs_diff(new[c]) as u8);
        Rgba([r, g, b, 255])
    });
    let mut bytes = Vec::new();
    difference.write_to(&mut std::io::Cursor::new(&mut bytes), ::image::ImageFormat::Png).ok()?;
    picture(bytes)
}

/// The ways to show a picture that changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageView {
    #[default]
    Sides,
    /// The new picture wiped over the old.
    Swipe,
    /// The new picture faded in over the old.
    Onion,
    Difference,
}

/// Background of a diff line and the colour of its sign.
fn diff_colors(prefix: char, cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    let background = match prefix {
        '+' => ADDED_ROW[usize::from(theme.is_dark())],
        '-' => REMOVED_ROW[usize::from(theme.is_dark())],
        _ => return (theme.background, theme.muted_foreground),
    };
    (
        rgb(background).into(),
        if prefix == '+' {
            theme.success
        } else {
            theme.danger
        },
    )
}

impl GitDesk {

    /// Asks GitHub for the rules on the open branch, once for each repository and branch.
    /// shortcut: a lookup that fails is not tried again until the branch or repository
    /// changes; retry on the next fetch if that proves too sticky.
    pub(crate) fn want_rules(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wanted = self.repo.as_ref().filter(|repo| !repo.branch.is_empty()).and_then(|repo| {
            Some((self.session()?, self.github_slug()?, repo.branch.clone(), repo.root.clone()))
        });
        let Some((session, slug, branch, root)) = wanted else {
            self.rules_for = None;
            self.rules = None;
            self.rules_task = None;
            return;
        };
        let key = (slug, branch);
        if self.rules_for.as_ref() == Some(&key) {
            return;
        }
        self.rules_for = Some(key.clone());
        self.rules = None;
        let (slug, branch) = key.clone();
        let work = cx.background_executor().spawn(async move {
            let found = github::branch_rules(&session, &slug, &branch)?;
            let config = |args: &[&str]| git::git(&root, args).map(|value| value.trim().to_owned()).unwrap_or_default();
            Ok::<_, String>(BranchCheck {
                found,
                email: config(&["config", "--get", "user.email"]),
                signs: config(&["config", "--type=bool", "--get", "commit.gpgsign"]) == "true",
            })
        });
        self.rules_task = Some(cx.spawn_in(window, async move |view, cx| {
            let check = work.await;
            let _ = view.update(cx, |app, cx| {
                if app.rules_for.as_ref() == Some(&key) {
                    app.rules = check.ok();
                    app.rules_task = None;
                    cx.notify();
                }
            });
        }));
    }

    /// The commit message as `commit` writes it: the summary, then the description and any
    /// co-author. Nothing until there is a summary.
    pub(crate) fn commit_message(&self, cx: &App) -> String {
        let mut message = self.message.read(cx).value().trim().to_owned();
        if message.is_empty() {
            return message;
        }
        let mut body = self.description.read(cx).value().trim().to_owned();
        let coauthor = self.coauthor.read(cx).value();
        if !coauthor.trim().is_empty() {
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(&format!("Co-authored-by: {}", coauthor.trim()));
        }
        if !body.is_empty() {
            message.push_str("\n\n");
            message.push_str(&body);
        }
        message
    }

    /// The rulesets' patterns that the commit as it stands breaks, on its message or on the
    /// email Git commits with.
    pub(crate) fn rule_breaks(&self, cx: &App) -> Vec<String> {
        let Some(check) = &self.rules else {
            return Vec::new();
        };
        let message = self.commit_message(cx);
        check
            .found
            .patterns
            .iter()
            .filter(|pattern| {
                let text = match pattern.of {
                    github::Subject::Message => &message,
                    _ => &check.email,
                };
                !text.is_empty() && pattern.broken_by(text)
            })
            .map(github::Pattern::describe)
            .collect()
    }

    pub(crate) fn load_pulls(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        if self.pull_task.is_some() {
            return;
        }
        let (session, slug) = (self.session(), self.github_slug());
        let work = cx.background_executor().spawn(async move {
            let requests = match (session, slug) {
                (None, _) => Err("Sign in to GitHub to see this repository's pull requests.".into()),
                (_, None) => Err("The origin remote of this repository is not on github.com.".into()),
                (Some(session), Some(slug)) => github::pull_requests(&session, &slug),
            };
            (root, requests)
        });
        self.pull_task = Some(cx.spawn_in(window, async move |view, cx| {
            let (root, result) = work.await;
            let _ = view.update_in(cx, |app, window, cx| {
                if app.root().as_ref() != Some(&root) {
                    return;
                }
                app.pr_selection = result.as_ref().ok().and_then(|items| {
                    app.pr_selection
                        .as_ref()
                        .and_then(|old| items.iter().find(|pr| pr.number == old.number))
                        .or(items.first())
                        .cloned()
                });
                app.pull_requests = Some(result);
                app.pull_task = None;
                if app.page == Page::PullRequests {
                    app.details = Details::default();
                    if !app.busy
                        && let Some(pr) = app.pr_selection.clone()
                    {
                        app.inspect_pr_checks(&pr, window, cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn external(
        &mut self,
        label: &str,
        window: &Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Path) -> git::Result<String> + Send + 'static,
    ) {
        let root = self.root().or_else(|| std::env::current_dir().ok());
        if let Some(root) = root {
            self.job(
                label,
                window,
                cx,
                move || run(&root),
                |app, output, _, cx| {
                    app.report(
                        if output.trim().is_empty() {
                            "Done.".into()
                        } else {
                            output
                        },
                        false,
                        cx,
                    );
                },
            );
        }
    }
}

impl Render for GitDesk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.want_rules(window, cx);
        if self.page == Page::Changes
            && let Some(repo) = self.repo.as_mut()
            && repo.files.filter(self.filter.read(cx).value().as_ref())
        {
            // A group must not keep rows the new filter hides.
            self.selected.clear();
            self.file_scroll
                .scroll_to_item_strict(0, ScrollStrategy::Top);
        }
        let welcome = self.wants_sign_in();
        let page = match (self.page, self.repo.as_ref()) {
            _ if welcome => self.welcome(cx),
            (Page::Repositories, _) => self.repositories(cx),
            (Page::Settings, _) => self.settings(window.viewport_size().width < scaled(990., cx), cx),
            (_, None) => empty(
                "Open a repository",
                "Use Open repository to select a Git working tree.",
                cx,
            ),
            (Page::Changes, Some(repo)) => self.changes(repo, window, cx),
            (Page::History, Some(repo)) => {
                self.history(repo, window.viewport_size().width < scaled(990., cx), cx)
            }
            (Page::Xray, Some(repo)) => {
                self.xray(repo, window.viewport_size().width < scaled(990., cx), cx)
            }
            (Page::Branches, Some(repo)) => {
                self.branches(repo, window.viewport_size().width < scaled(990., cx), cx)
            }
            (Page::PullRequests, Some(repo)) => {
                self.pulls(repo, window.viewport_size().width < scaled(990., cx), cx)
            }
        };
        // What Git last reported from a fetch, pull, push or clone that is still running.
        let transfer = self
            .busy
            .then(|| git::latest(&self.progress))
            .flatten();
        // The status bar is always there, so the window does not jump when a message arrives.
        let route = self.repo.as_ref().map(|repo| {
            if repo.upstream.is_empty() {
                "No upstream".to_owned()
            } else if repo.ahead == 0 && repo.behind == 0 {
                format!("{} · up to date", repo.upstream)
            } else {
                format!(
                    "{} · {} ahead · {} behind",
                    repo.upstream, repo.ahead, repo.behind
                )
            }
        });
        let footer = row()
            .px_4()
            .gap_3()
            .min_h(px(28.))
            .flex_shrink_0()
            .text_size(px(13.))
            .border_t_1()
            .border_color(rule(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_h(px(100.))
                    .id("status")
                    .overflow_y_scrollbar()
                    .h_auto()
                    .text_color(if self.error {
                        cx.theme().danger
                    } else {
                        cx.theme().foreground
                    })
                    .child(readable(
                        "status-message",
                        match &transfer {
                            Some(transfer) => format!("{} {}", self.status, transfer.text),
                            None => self.status.to_string(),
                        },
                    )),
            )
            .children(self.undo_offer().map(|what| {
                self.action("undo-move", format!("Undo {what}"), false, false, cx, |app, w, cx| {
                    app.undo_move(w, cx)
                })
                .small()
                    .h(px(22.))
            }))
            .children(self.transfer_meter(cx))
            // A fetch, pull, push or clone waits on the network for as long as it takes.
            .children(self.meter.is_some().then(|| {
                Button::new("cancel-transfer")
                    .label("Cancel")
                    // Named in full: a dialog on screen has a Cancel of its own.
                    .named("Cancel transfer")
                    .small()
                    .h(px(22.))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.background_executor()
                            .spawn(async { git::cancel() })
                            .detach()
                    }))
            }))
            .children(route.map(|route| {
                div()
                    .flex_shrink_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(readable("status-route", route))
            }));
        let form = (self.page != Page::Repositories)
            .then(|| self.form_view(cx))
            .flatten();
        // Keys need a focused element inside the window to reach Tab and the shortcuts. When
        // the focused control has gone, the window itself takes focus.
        if window.focused(cx).is_none() {
            self.window_focus.focus(window, cx);
        }
        let mut layout = div()
            .id("window")
            .track_focus(&self.window_focus)
            .on_action(cx.listener(Self::fix_spelling))
            .on_drop(cx.listener(|app, dropped: &ExternalPaths, window, cx| {
                app.open_dropped(dropped.paths(), window, cx)
            }))
            .capture_any_mouse_down(|_, window, cx| {
                if cx.global::<KeyboardFocus>().0 {
                    cx.set_global(KeyboardFocus(false));
                    window.refresh();
                }
            })
            .relative()
            .flex()
            .size_full()
            .text_size(px(14.))
            .line_height(px(20.))
            .font_family(cx.theme().font_family.clone())
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .flex()
                    .flex_1()
                    // Without it, one long unwrapped line makes the page wider than the window.
                    .min_w_0()
                    .min_h_0()
                    .when(self.repo.is_some() && !welcome, |rail| {
                        rail.child(self.rail(window, cx))
                    })
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(self.toolbar(window.viewport_size().width < scaled(1100., cx), cx))
                            .children(form)
                            .child(column().flex_1().min_h_0().overflow_hidden().child(page))
                            .child(footer),
                    ),
            );
        if self.menu.is_some() {
            layout = layout.on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    app.close_menu(window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        }
        if self.page == Page::Repositories
            && let Some(form) = self.form_view(cx)
        {
            let scope = self.dialog_focus.clone();
            let card = column()
                .id("repo-dialog")
                .track_focus(&scope)
                .tab_group()
                .tab_stop(false)
                .capture_key_down(cx.listener(move |app, event: &KeyDownEvent, w, cx| {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            app.dismiss_form(w, cx);
                        }
                        "tab" => {
                            step_focus(&scope, event.keystroke.modifiers.shift, w, cx);
                        }
                        _ => return,
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                }))
                .w_full()
                .max_w(px(520.))
                .max_h(relative(1.))
                .overflow_y_scrollbar()
                .h_auto()
                .border_1()
                .border_color(rule(cx))
                .rounded(px(12.))
                .bg(cx.theme().background)
                .child(form);
            layout = layout.child(modal_layer(
                "repo-dialog",
                self.form.as_ref().unwrap().title(),
                card,
                cx,
            ));
        }
        if let Some(confirm) = &self.confirm {
            let scope = self.confirm_focus.clone();
            let card = column()
                .id("confirm-dialog")
                .track_focus(&scope)
                .tab_group()
                .tab_stop(false)
                .capture_key_down(cx.listener(move |app, event: &KeyDownEvent, w, cx| {
                    match event.keystroke.key.as_str() {
                        "escape" => app.answer(false, w, cx),
                        "tab" => step_focus(&scope, event.keystroke.modifiers.shift, w, cx),
                        _ => return,
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                }))
                .w(px(460.))
                .max_w_full()
                .border_1()
                .border_color(rule(cx))
                .rounded(px(12.))
                .bg(cx.theme().background)
                .p_5()
                .gap_3()
                        .child(heading(confirm.message.clone()))
                        .child(caption(confirm.detail.clone(), cx).text_size(px(14.)).line_height(px(20.)))
                    .child(
                        row()
                            .flex_wrap()
                            .justify_end()
                            .pt_2()
                            .child(self.action(
                                "confirm-cancel",
                                "Cancel",
                                false,
                                false,
                                cx,
                                |app, w, cx| app.answer(false, w, cx),
                            ))
                            .children(confirm.other.as_ref().map(|(label, _)| {
                                self.action("confirm-other", label.clone(), false, false, cx, |app, w, cx| {
                                    app.answer_other(w, cx)
                                })
                            }))
                            .child(self.action(
                                "confirm-accept",
                                confirm.accept.clone(),
                                true,
                                false,
                                cx,
                                |app, w, cx| app.answer(true, w, cx),
                            )),
                    );
            layout = layout.child(modal_layer("confirm-dialog", &confirm.message, card, cx));
        }
        crate::accessibility::frame(layout)
    }
}

/// What showing a file in its folder is called on this system.
pub(crate) const REVEAL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else {
    "Show in file manager"
};

fn words(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

fn open_local(path: &Path) -> git::Result<String> {
    let directory = path.parent().unwrap_or(path);
    let executable = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    git::process(executable, directory)
        .arg(native(path))
        .spawn()
        .map_err(|error| error.to_string())?;
    Ok(String::new())
}

/// The path as the platform's own tools expect it. Git reports forward slashes on Windows.
fn native(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.into_owned()
    }
}

/// Opens the containing folder with the file selected where the file manager supports it.
fn reveal_local(path: &Path) -> git::Result<String> {
    let directory = path.parent().unwrap_or(path);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut command = git::process("explorer", directory);
        command.raw_arg(format!("/select,\"{}\"", native(path)));
        command
    };
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = git::process("open", directory);
        command.arg("-R").arg(path);
        command
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let command = {
        let mut command = git::process("xdg-open", directory);
        command.arg(directory);
        command
    };
    let mut command = command;
    command.spawn().map_err(|error| error.to_string())?;
    Ok(String::new())
}

fn open_terminal(root: &Path) -> git::Result<String> {
    let candidates: &[(&str, &[&str])] = if cfg!(windows) {
        &[("wt", &["-d", "."]), ("cmd", &["/c", "start", "cmd"])]
    } else if cfg!(target_os = "macos") {
        &[("open", &["-a", "Terminal", "."])]
    } else {
        &[
            ("x-terminal-emulator", &[]),
            ("gnome-terminal", &[]),
            ("konsole", &[]),
            ("xfce4-terminal", &[]),
            ("kitty", &[]),
            ("alacritty", &[]),
            ("xterm", &[]),
        ]
    };
    for (program, args) in candidates {
        if git::process(program, root).args(*args).spawn().is_ok() {
            return Ok(String::new());
        }
    }
    Err("No terminal application was found.".into())
}

#[derive(Default)]
pub(super) struct PatchIndex {
    lines: Vec<PatchLine>,
    hunks: Vec<std::ops::Range<usize>>,
    pairs: Vec<(Option<usize>, Option<usize>)>,
    lists: Option<[ListState; 2]>,
    first_visible: usize,
    longest_columns: usize,
    horizontal: [ScrollHandle; 2],
    single_file: bool,
    binary: bool,
    truncated: bool,
}

struct PatchLine {
    bytes: std::ops::Range<usize>,
    hunk: Option<usize>,
    /// What the line is written in, when it is a line of a file GitDesk can colour.
    language: Option<&'static syntax::Language>,
    /// What the old and the new file have open as the line starts: a comment or a string.
    open: [syntax::Open; 2],
    old: Option<u32>,
    new: Option<u32>,
}

impl PatchIndex {
    pub(crate) fn new(preview: &git::Preview) -> Self {
        let mut index = Self {
            truncated: preview.truncated,
            ..Self::default()
        };
        let mut offset = 0;
        let (mut old, mut new) = (0u32, 0u32);
        let mut current = None;
        let mut language = None;
        let mut files = 0;
        // What the old and the new file have open at the start of the next line.
        let mut sides = [syntax::Open::Code; 2];
        for (i, line) in preview.text.split_inclusive('\n').enumerate() {
            if i == git::PREVIEW_LINES {
                index.truncated = true;
                break;
            }
            if line.starts_with("diff --git ") {
                files += 1;
                current = None;
            }
            if line.starts_with("diff --") {
                // The line ends with the file's name, and only the end of a name is read.
                language = syntax::language(line.trim_end().trim_end_matches('"'));
            }
            if line.starts_with("@@ ") && files > 0 {
                current = Some(index.hunks.len());
                index.hunks.push(i..i + 1);
                (old, new) = git::hunk_numbers(line);
                sides = preview.starts.get(index.hunks.len() - 1).copied().unwrap_or_default();
            }
            let a = (current.is_some() && line.starts_with([' ', '-'])).then_some(old);
            let b = (current.is_some() && line.starts_with([' ', '+'])).then_some(new);
            old = old.saturating_add(a.is_some() as u32);
            new = new.saturating_add(b.is_some() as u32);
            if let Some(h) = current {
                index.hunks[h].end = i + 1;
            }
            let open = sides;
            if let Some(language) = current.and(language).filter(|language| language.spans_lines()) {
                let code = line.get(1..).unwrap_or_default().trim_end_matches(['\r', '\n']);
                for (side, on) in [a.is_some(), b.is_some()].into_iter().enumerate() {
                    if on {
                        syntax::tokens(code, language, &mut sides[side]);
                    }
                }
            }
            index.lines.push(PatchLine {
                bytes: offset..offset + line.len(),
                hunk: current,
                language: current.and(language),
                open,
                old: a,
                new: b,
            });
            offset += line.len();
        }
        index.single_file = files == 1 && preview.text.starts_with("diff --git ");
        index.binary = index.single_file
            && index.hunks.is_empty()
            && preview.text.lines().any(|line| {
                (line.starts_with("Binary files ") && line.ends_with(" differ"))
                    || line == "GIT binary patch"
            });
        if index.single_file
            && let Some(first) = index.hunks.first()
        {
            index.first_visible = first.start;
        }
        index.longest_columns = index.lines[index.first_visible..]
            .iter()
            .map(|line| {
                preview.text[line.bytes.clone()]
                    .trim_end_matches(['\r', '\n'])
                    .chars()
                    .map(|ch| if ch == '\t' { 4 } else { 1 })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let mut i = index.first_visible;
        while i < index.lines.len() {
            index.pairs.push((Some(i), Some(i)));
            if let Some(h) = index.lines[i].hunk {
                let start = i + 1;
                let end = index.hunks[h].end;
                let prefixes: Vec<_> = index.lines[start..end]
                    .iter()
                    .map(|l| preview.text.as_bytes()[l.bytes.start])
                    .collect();
                index.pairs.extend(
                    split_rows(&prefixes)
                        .into_iter()
                        .map(|(a, b)| (a.map(|n| n + start), b.map(|n| n + start))),
                );
                i = end;
            } else {
                i += 1;
            }
        }
        if !index.lines.is_empty() {
            index.lists = Some(
                [index.lines.len() - index.first_visible, index.pairs.len()]
                    .map(|n| ListState::new(n, ListAlignment::Top, gpui::px(64.))),
            );
        }
        index
    }

    pub(crate) fn stage_patch(&self, text: &str, h: usize, offset: Option<usize>, discard: bool) -> Option<String> {
        let range = self.hunks.get(h)?;
        if !self.single_file || (self.truncated && h + 1 == self.hunks.len()) {
            return None;
        }
        let header = &text[..self.lines[self.hunks[0].start].bytes.start];
        let hunk = &text[self.lines[range.start].bytes.start..self.lines[range.end - 1].bytes.end];
        match offset {
            Some(i) => git::line_patch(header, hunk, i, discard),
            None => Some(format!("{header}{hunk}")),
        }
    }
}

// Each cell retains its source patch index for independent line staging.
fn split_rows(prefixes: &[u8]) -> Vec<(Option<usize>, Option<usize>)> {
    let mut rows = Vec::with_capacity(prefixes.len());
    let mut pos = 0;
    while pos < prefixes.len() {
        if !matches!(prefixes[pos], b'+' | b'-') {
            rows.push((Some(pos), Some(pos)));
            pos += 1;
            continue;
        }
        let start = pos;
        while prefixes.get(pos) == Some(&b'-') {
            pos += 1;
        }
        let additions = pos;
        while prefixes.get(pos) == Some(&b'+') {
            pos += 1;
        }
        for i in 0..(additions - start).max(pos - additions) {
            rows.push((
                (i < additions - start).then_some(start + i),
                (i < pos - additions).then_some(additions + i),
            ));
        }
    }
    rows
}

#[cfg(test)]
mod diff_tests {
    use super::{PatchIndex, split_rows};
    use crate::git::Preview;

    #[test]
    pub(crate) fn two_pictures_are_compared_pixel_by_pixel() {
        use ::image::{ImageFormat, Rgba, RgbaImage};
        let png = |picture: RgbaImage| {
            let mut bytes = Vec::new();
            picture.write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png).unwrap();
            bytes
        };
        // The new picture is a pixel wider, and its first pixel turned from red to yellow.
        let before = png(RgbaImage::from_pixel(2, 1, Rgba([255, 0, 0, 255])));
        let mut wider = RgbaImage::from_pixel(3, 1, Rgba([255, 0, 0, 255]));
        wider.put_pixel(0, 0, Rgba([255, 255, 0, 255]));
        let after = png(wider);
        assert_eq!(super::dimensions(&after), Some((3, 1)));
        let difference = super::difference(&before, &after).unwrap();
        let read = ::image::load_from_memory(&difference.bytes).unwrap().to_rgba8();
        assert_eq!(read.dimensions(), (3, 1));
        assert_eq!(read.get_pixel(0, 0), &Rgba([0, 255, 0, 255]));
        assert_eq!(read.get_pixel(1, 0), &Rgba([0, 0, 0, 255]));
        // Where only the new picture is, all of it differs.
        assert_eq!(read.get_pixel(2, 0), &Rgba([255, 0, 0, 255]));
        assert!(super::difference(b"not a picture", &after).is_none());
    }

    #[test]
    pub(crate) fn only_complete_hunks_can_stage_from_a_limited_preview() {
        let header = "diff --git a/x b/x\n--- a/x\n+++ b/x\n";
        let first = "@@ -1,2 +1,3 @@\n a\n+added\n b\n";
        let partial = "@@ -20,1 +21,4 @@\n x\n+one\n";
        let preview = Preview {
            text: format!("{header}{first}{partial}"),
            truncated: true,
            images: None,
            starts: Vec::new(),
        };
        let index = PatchIndex::new(&preview);
        assert_eq!(
            index.stage_patch(&preview.text, 0, None, false),
            Some(format!("{header}{first}"))
        );
        assert!(index.stage_patch(&preview.text, 0, Some(1), false).is_some());
        assert!(index.stage_patch(&preview.text, 1, None, false).is_none());
        assert!(index.stage_patch(&preview.text, 1, Some(1), false).is_none());
    }

    #[test]
    pub(crate) fn replacements_preserve_patch_indices_in_each_column() {
        assert_eq!(
            split_rows(b" --+ ++-"),
            vec![
                (Some(0), Some(0)),
                (Some(1), Some(3)),
                (Some(2), None),
                (Some(4), Some(4)),
                (None, Some(5)),
                (None, Some(6)),
                (Some(7), None)
            ]
        );
    }
}

fn diff_row(line: String, gutters: &[Option<u32>], cx: &App) -> Div {
    diff_row_pair(line, gutters, None, None, syntax::Open::Code, cx)
}

fn diff_row_pair(
    line: String,
    gutters: &[Option<u32>],
    paired: Option<&str>,
    language: Option<&syntax::Language>,
    mut open: syntax::Open,
    cx: &App,
) -> Div {
    let line = line.replace('\t', "    ");
    let mut highlight = None;
    if let Some(other) = paired {
        let other = other.replace('\t', "    ");
        let value = &line[1..];
        let other = &other[1..];
        let start: usize = value
            .chars()
            .zip(other.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum();
        let tail: usize = value[start..]
            .chars()
            .rev()
            .zip(other[start..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum();
        if start < value.len() - tail {
            highlight = Some(1 + start..line.len() - tail);
        }
    }
    let prefix = line.chars().next().unwrap_or(' ');
    let (bg, sign) = diff_colors(prefix, cx);
    let number = |value: Option<u32>| {
        div()
            .w(px(43.))
            .flex_shrink_0()
            .text_right()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child(value.map(|value| value.to_string()).unwrap_or_default())
    };
    // Past the sign, the line is code.
    let dark = usize::from(cx.theme().is_dark());
    let code = language
        .filter(|_| matches!(prefix, ' ' | '+' | '-'))
        .and_then(|language| Some(syntax::tokens(line.get(1..)?, language, &mut open)))
        .unwrap_or_default()
        .into_iter()
        .map(|(range, token)| {
            let color = match token {
                syntax::Token::Comment => cx.theme().muted_foreground,
                syntax::Token::String => rgb(STRING[dark]).into(),
                syntax::Token::Number => rgb(NUMBER[dark]).into(),
                syntax::Token::Keyword => rgb(KEYWORD[dark]).into(),
                syntax::Token::Type => rgb(TYPE[dark]).into(),
                syntax::Token::Function => rgb(FUNCTION[dark]).into(),
                syntax::Token::Operator => rgb(OPERATOR[dark]).into(),
            };
            (range.start + 1..range.end + 1, HighlightStyle::color(color))
        })
        .collect::<Vec<_>>();
    let line: SharedString = line.into();
    // The sign carries the colour of the change; the code keeps its own.
    let marked = matches!(prefix, '+' | '-').then(|| {
        (
            0..1,
            HighlightStyle {
                color: Some(sign),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    });
    let changed = marked.into_iter().chain(highlight.into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                background_color: Some(sign.opacity(0.26)),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    }));
    let content =
        StyledText::new(line.clone()).with_highlights(combine_highlights(changed, code));
    let content =
        crate::accessibility::label(content, format!("diff-line-{gutters:?}").into(), line);
    row()
        .gap_2()
        .px_2()
        .min_h(px(CODE_ROW))
        .text_size(px(CODE_SIZE))
        .line_height(px(CODE_ROW))
        .bg(bg)
        .text_color(if prefix == '@' {
            cx.theme().muted_foreground
        } else {
            cx.theme().foreground
        })
        .children(gutters.iter().copied().map(number))
        .child(div().min_w_0().flex_1().child(content))
}
