//! Column-aligned table primitive shared by the usage view's four dimensions.
//!
//! Header, sort state and the cell painters live here; the dimension tables only declare columns and fill rows.
//! The layout rules that make the columns line up are explained at the primitive itself, further down.

use eframe::egui;

/// Lower ratio bound for text columns: any narrower and only ellipses remain, carrying no information.
const MIN_TEXT_SCALE: f32 = 0.35;

/// Fit declared column widths into the available width.
///
/// Number columns keep their declared width (a truncated `123.4M` is harder to read than a truncated
/// name); text columns scale proportionally to their declared width. In the two-column layout each
/// table only gets the second column's width, so fixed widths would overflow. The scale cap is 1.0 —
/// text columns don't widen just because the container is wide; stable column widths are what keeps
/// columns aligned.
pub(super) fn fit_columns<const N: usize>(columns: &[Column; N], available: f32) -> [Column; N] {
    let fixed: f32 = columns
        .iter()
        .filter(|column| column.numeric)
        .map(|column| column.width)
        .sum();
    let text: f32 = columns
        .iter()
        .filter(|column| !column.numeric)
        .map(|column| column.width)
        .sum();
    if text <= 0.0 {
        return *columns;
    }
    let mut out = *columns;
    if available >= fixed + text {
        // Wide windows (user feedback: table width should follow): all columns stretch proportionally and the
        // table fills the card — number columns also get slack, otherwise all spare width piles onto the name column.
        let scale = available / (fixed + text);
        for column in out.iter_mut() {
            column.width *= scale;
        }
    } else {
        // Narrow windows: only text columns compress (number columns keep readability), down to the floor.
        let scale = ((available - fixed) / text).clamp(MIN_TEXT_SCALE, 1.0);
        for column in out.iter_mut() {
            if !column.numeric {
                column.width *= scale;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Table: column-aligned layout primitive
// ---------------------------------------------------------------------------
//
// Layout follows the reference (tokscale's `tui-daily.png`): de-emphasized headers,
// **right-aligned numbers**, fixed column widths. `egui::Grid` is not used because it lacks
// per-column alignment (stated in `grid.rs`: "Grid not yet available for right-to-left layouts"),
// so numbers would be left-aligned and mixed-digit values would stagger — exactly where the
// ugliness came from.
//
// The key is that **every column must occupy exactly its declared width**. `allocate_ui_with_layout`
// can't do that: it only hands back the actually-used width (`min_rect`) to the parent `Ui` (see
// egui `ui.rs`, `allocate_ui_with_layout_dyn`: "the amount of space actually used (min_rect) will be
// allocated"), so columns after narrow content shift left and stop aligning. This uses
// `allocate_exact_size` instead: it reserves exactly the requested size, making widths dead-strict.

/// Row height (also each cell's height).
/// Row height 21 + spacing 4 = 25px (user-set spacing): a 5-row budget = 125px.
pub(super) const CELL_HEIGHT: f32 = 21.0;

/// Typical width for number columns: `123.4M` is at most 6-7 characters.
pub(super) const NUM_W: f32 = 68.0;

/// Horizontal cell padding: with fixed column widths, leave this much on both sides of the content,
/// otherwise numbers touch the next column's header (a flush edge looks glued together).
const CELL_PAD_X: f32 = 6.0;

/// A column definition.
#[derive(Clone, Copy)]
pub(super) struct Column {
    /// Header text.
    pub(super) header: &'static str,
    /// Column width (points).
    pub(super) width: f32,
    /// Number column: right-aligned + monospace font.
    pub(super) numeric: bool,
    /// Sort key: `None` = not sortable (text columns like session id, model name).
    pub(super) sort: Option<SortKey>,
}

impl Column {
    /// Text column (left-aligned, unsortable).
    pub(super) const fn text(header: &'static str, width: f32) -> Self {
        Self {
            header,
            width,
            numeric: false,
            sort: None,
        }
    }

    /// Number column (right-aligned + monospace), clickable header to sort.
    pub(super) const fn number(header: &'static str, width: f32, sort: SortKey) -> Self {
        Self {
            header,
            width,
            numeric: true,
            sort: Some(sort),
        }
    }

    /// Fixed-width column: excluded from stretching.
    ///
    /// Reuses the `numeric` flag: `fit_columns` treats it as "keep declared width". For interactive columns
    /// like the delete button — squashing them would make them unclickable.
    pub(super) const fn fixed(header: &'static str, width: f32) -> Self {
        Self {
            header,
            width,
            numeric: true,
            sort: None,
        }
    }

    /// Text column + sortable (for dates, Agent names, etc.).
    pub(super) const fn sorted_text(header: &'static str, width: f32, sort: SortKey) -> Self {
        Self {
            header,
            width,
            numeric: false,
            sort: Some(sort),
        }
    }
}

/// Sortable keys.
///
/// Only the genuinely meaningful ones: every dimension sorts by "usage" and "name"; the time
/// dimension is inherently time-ordered. More options would just be quiz questions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::app) enum SortKey {
    /// Name / model id / date.
    Name,
    /// Total tokens.
    Total,
    /// Input tokens.
    Input,
    /// Output tokens.
    Output,
    /// Cache-read tokens.
    CacheRead,
}

/// Sort state: current key + descending flag.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct SortState {
    pub(super) key: SortKey,
    /// `true` = larger first. Number columns default descending (usage is what you scan for), name columns ascending.
    pub(super) descending: bool,
}

impl SortState {
    /// Default: total descending ("who used the most" is what users care about).
    pub(in crate::app) const fn by_total() -> Self {
        Self {
            key: SortKey::Total,
            descending: true,
        }
    }

    /// Header click: same key flips direction, a new key takes that key's default direction.
    pub(in crate::app) fn toggled(self, key: SortKey) -> Self {
        if self.key == key {
            Self {
                key,
                descending: !self.descending,
            }
        } else {
            Self {
                key,
                // Names ascending (A→Z reads naturally), everything else descending (larger first).
                descending: key != SortKey::Name,
            }
        }
    }

    /// The sort direction arrow.
    fn arrow(self, key: SortKey) -> &'static str {
        if self.key != key {
            return "";
        }
        if self.descending {
            " ▼"
        } else {
            " ▲"
        }
    }
}

/// Sort by current key and direction; ties fall back to ascending name so the UI doesn't jump.
pub(super) fn sort_rows<T>(
    rows: &mut [T],
    state: SortState,
    name: impl Fn(&T) -> String,
    value: impl Fn(&T, SortKey) -> i64,
) {
    let name_of = |row: &T| name(row);
    rows.sort_by(|a, b| {
        let ord = if state.key == SortKey::Name {
            name_of(a).cmp(&name_of(b))
        } else {
            value(a, state.key).cmp(&value(b, state.key))
        };
        let ord = if state.descending { ord.reverse() } else { ord };
        ord.then_with(|| name_of(a).cmp(&name_of(b)))
    });
}

/// Table: header + rows, columns laid out at fixed widths.
///
/// Each row is a closure that fills cells into the current row (via [`cell_text`] / [`cell_number`]);
/// all four dimensions share one set of width/alignment rules instead of restating the layout.
///
/// Row background: a very faint fill on alternate rows (zebra stripes), plus a hover tint on the row
/// under the pointer — with fixed widths and 16pt rows, missing cues make rows easy to misread.
///
/// Returns the clicked header column (`None` if none).
pub(super) fn table<F>(
    ui: &mut egui::Ui,
    id: &str,
    columns: &[Column],
    sort: SortState,
    body: f32,
    rows: impl IntoIterator<Item = F>,
) -> Option<SortKey>
where
    F: FnOnce(&mut egui::Ui),
{
    // Row spacing is self-managed from the **header** on: the default item_spacing stacks onto add_space,
    // leaving an ~11px dead zone between header and first row. "5 rows" means 5 **data rows**,
    // excluding the section title and header.
    ui.spacing_mut().item_spacing.y = 0.0;
    let clicked = table_header(ui, columns, sort);
    ui.add_space(crate::theme::SPACE_1);
    let faint = ui.visuals().faint_bg_color;
    let hover = ui.visuals().widgets.hovered.weak_bg_fill;
    let row_width: f32 = columns.iter().map(|column| column.width).sum();
    // The row region scrolls inside the component (header fixed): any row count leaves the page length alone.
    super::super::component::scroll_body(ui, id, body, |ui| {
        for (index, row) in rows.into_iter().enumerate() {
            // Reserve first to get this row's rect, then paint the background beneath the content.
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(row_width, CELL_HEIGHT), egui::Sense::hover());
            let corner = ui.visuals().widgets.inactive.corner_radius;
            let base = if index % 2 == 1 {
                faint
            } else {
                egui::Color32::TRANSPARENT
            };
            // The highlight fades in rather than snapping: crossing rows with the pointer used to strobe.
            // Keyed by position, so the highlight follows the row under the pointer across re-sorts.
            let t =
                crate::motion::hover_t(ui.ctx(), egui::Id::new((id, index)), response.hovered());
            let fill = crate::motion::lerp_color(base, hover, t);
            if fill != egui::Color32::TRANSPARENT {
                ui.painter().rect_filled(rect, corner, fill);
            }
            // Content paints inside the reserved rect: a fresh child `Ui`, cursor starting at the line's head.
            let mut row_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            row_ui.spacing_mut().item_spacing.x = 0.0;
            row(&mut row_ui);
            ui.add_space(crate::theme::SPACE_1);
        }
    });
    clicked
}

/// Header: de-emphasized, same width and alignment as its data column so it sits exactly above the numbers.
///
/// Sortable columns render as clickable buttons (pointer cursor on hover); the active sort column
/// carries a ▲/▼ indicator.
pub(super) fn table_header(
    ui: &mut egui::Ui,
    columns: &[Column],
    sort: SortState,
) -> Option<SortKey> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for column in columns {
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(column.width, CELL_HEIGHT),
                if column.sort.is_some() {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                },
            );
            let header = match column.sort {
                Some(key) => format!("{}{}", column.header, sort.arrow(key)),
                None => column.header.to_string(),
            };
            let color = if column.sort.is_some_and(|key| key == sort.key) {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            let galley = ui.painter().layout_no_wrap(
                header,
                egui::FontId::proportional(crate::theme::TEXT_CAPTION),
                color,
            );
            paint_in_cell(ui, rect, galley, column.numeric);
            if let Some(key) = column.sort {
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    clicked = Some(key);
                }
            }
        }
    });
    clicked
}

/// Place a galley in its cell per the column's alignment: numbers flush right, text flush left, vertically centered.
pub(super) fn paint_in_cell(
    ui: &egui::Ui,
    rect: egui::Rect,
    galley: std::sync::Arc<egui::Galley>,
    right: bool,
) {
    let x = if right {
        rect.right() - CELL_PAD_X - galley.size().x
    } else {
        rect.left() + CELL_PAD_X
    };
    let y = rect.center().y - galley.size().y / 2.0;
    ui.painter()
        .galley(egui::pos2(x, y), galley, egui::Color32::PLACEHOLDER);
}

/// Text cell (left-aligned; truncates long text, full text on hover).
pub(super) fn cell_text(
    ui: &mut egui::Ui,
    columns: &[Column],
    index: usize,
    text: &str,
    strong: bool,
) {
    let column = columns[index];
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(column.width, CELL_HEIGHT), egui::Sense::hover());
    let color = if strong {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    // Over-wide truncates to ellipses (`max_rows = 1`); full text on hover.
    let mut job = egui::text::LayoutJob::simple(
        text.to_string(),
        egui::FontId::proportional(crate::theme::TEXT_SMALL),
        color,
        column.width - CELL_PAD_X * 2.0,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let elided = galley.elided;
    paint_in_cell(ui, rect, galley, false);
    if elided || strong {
        response.on_hover_text(text);
    }
}

/// Number cell (right-aligned + monospace so mixed-digit values still align).
pub(super) fn cell_number(
    ui: &mut egui::Ui,
    columns: &[Column],
    index: usize,
    text: &str,
    strong: bool,
) {
    let column = columns[index];
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(column.width, CELL_HEIGHT), egui::Sense::hover());
    // The emphasized state gets a different color for the "total" column, **not bold**: bolding a monospace
    // face changes glyph widths, and within one column the bold and regular numbers' right edges misalign.
    let color = if strong {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::monospace(crate::theme::TEXT_SMALL),
        color,
    );
    paint_in_cell(ui, rect, galley, true);
}

/// Result of table interaction.
pub(super) enum TableAction {
    /// A header was clicked: toggle sorting.
    Sort(SortKey),
    /// A session row's delete was clicked (two-step: whether it's already armed is the caller's call).
    DeleteSession(String),
}

/// Combine header clicks into one action.
pub(super) fn table_action(clicked: Option<SortKey>) -> Option<TableAction> {
    clicked.map(TableAction::Sort)
}
