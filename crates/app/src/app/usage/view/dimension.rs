//! The three dimension tables: Agent / Model / Session, plus their row sets.
//!
//! Row sets are computed before drawing so the side-by-side pair can agree on a body height (both cards
//! bottom-align); the tables themselves only paint.

use super::super::aggregate::{self, AgentUsage, Dimension, ModelUsage};
use super::super::range::Range;
use super::table::{
    cell_number, cell_text, fit_columns, paint_in_cell, sort_rows, table, table_action, Column,
    SortKey, SortState, TableAction, CELL_HEIGHT, NUM_W,
};
use crate::usage::SessionSnapshot;
use eframe::egui;

/// Max characters shown for a session id in the table.
const SESSION_ID_CHARS: usize = 20;

/// A table's row set.
///
/// The three dimensions have different row types, gathered into one enum: the two side-by-side tables
/// count their rows first and lock the table body height to the taller side so both cards bottom-align
/// (user request: the Agent card must match the Models card height). Row sets are computed before
/// drawing so height can't drift with paint order.
pub(super) enum TableRows {
    Agent(Vec<AgentUsage>),
    Model(Vec<ModelUsage>),
    Session(Vec<SessionSnapshot>),
}

impl TableRows {
    /// Aggregate rows by dimension and range.
    ///
    /// The session dimension must also honor the range: using lifetime totals as "this month" overstates
    /// (one session can span dozens of days).
    pub(super) fn of(
        dimension: Dimension,
        sessions: &[SessionSnapshot],
        daily: &crate::usage::DailyMap,
        range: Range,
        today: i64,
    ) -> Self {
        match dimension {
            Dimension::Agent => Self::Agent(aggregate::by_agent_in_range(daily, range, today)),
            Dimension::Model => Self::Model(aggregate::by_model_in_range(daily, range, today)),
            Dimension::Session => Self::Session(aggregate::session_rows_in_range(
                sessions, daily, range, today,
            )),
        }
    }

    /// Which dimension these rows belong to: the card title and interactions both follow it.
    pub(super) fn dimension(&self) -> Dimension {
        match self {
            Self::Agent(_) => Dimension::Agent,
            Self::Model(_) => Dimension::Model,
            Self::Session(_) => Dimension::Session,
        }
    }

    /// Row count: the side-by-side pair takes the larger as their shared height budget.
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Agent(rows) => rows.len(),
            Self::Model(rows) => rows.len(),
            Self::Session(rows) => rows.len(),
        }
    }
}
/// Agent dimension table: Agent / total / input / output / cache read / share.
///
/// No session count column: one session can span many days, and summing "session count" over a
/// range would double-count.
pub(super) fn agent_table(
    ui: &mut egui::Ui,
    rows: &[AgentUsage],
    sort: SortState,
    body: f32,
) -> Option<TableAction> {
    let columns = fit_columns(
        &[
            Column::sorted_text("Agent", 130.0, SortKey::Name),
            Column::number("合计", NUM_W, SortKey::Total),
            Column::number("输入", NUM_W, SortKey::Input),
            Column::number("输出", NUM_W, SortKey::Output),
            Column::number("缓存读", NUM_W, SortKey::CacheRead),
            Column::text("占比", 52.0),
        ],
        ui.available_width(),
    );
    // The share's denominator = all agents' total within the range.
    let grand: i64 = rows.iter().map(|row| row.totals.total()).sum();
    let mut rows: Vec<AgentUsage> = rows.to_vec();
    sort_rows(
        &mut rows,
        sort,
        |row| row.client.label().to_string(),
        |row, key| match key {
            SortKey::Input => row.totals.input,
            SortKey::Output => row.totals.output,
            SortKey::CacheRead => row.totals.cache_read,
            _ => row.totals.total(),
        },
    );
    let items: Vec<_> = rows
        .iter()
        .map(|row| {
            let client = row.client;
            let totals = row.totals;
            move |ui: &mut egui::Ui| {
                cell_text(ui, &columns, 0, client.label(), true);
                cell_number(
                    ui,
                    &columns,
                    1,
                    &aggregate::format_tokens(totals.total()),
                    true,
                );
                cell_number(
                    ui,
                    &columns,
                    2,
                    &aggregate::format_tokens(totals.input),
                    false,
                );
                cell_number(
                    ui,
                    &columns,
                    3,
                    &aggregate::format_tokens(totals.output),
                    false,
                );
                cell_number(
                    ui,
                    &columns,
                    4,
                    &aggregate::format_tokens(totals.cache_read),
                    false,
                );
                cell_number(
                    ui,
                    &columns,
                    5,
                    &super::super::overview::percent_of(totals.total(), grand),
                    false,
                );
            }
        })
        .collect();
    let clicked = table(ui, "agent-table", &columns, sort, body, items);
    table_action(clicked)
}

/// Model dimension table: Model / total / input / output / cache read / share.
pub(super) fn model_table(
    ui: &mut egui::Ui,
    rows: &[ModelUsage],
    sort: SortState,
    body: f32,
) -> Option<TableAction> {
    let columns = fit_columns(
        &[
            Column::sorted_text("模型", 130.0, SortKey::Name),
            Column::number("合计", NUM_W, SortKey::Total),
            Column::number("输入", NUM_W, SortKey::Input),
            Column::number("输出", NUM_W, SortKey::Output),
            Column::number("缓存读", NUM_W, SortKey::CacheRead),
            Column::text("占比", 52.0),
        ],
        ui.available_width(),
    );
    // The share's denominator = all models' total within the range.
    let grand: i64 = rows.iter().map(|row| row.totals.total()).sum();
    let mut rows: Vec<ModelUsage> = rows.to_vec();
    sort_rows(
        &mut rows,
        sort,
        |row| row.model_id.clone(),
        |row, key| match key {
            SortKey::Input => row.totals.input,
            SortKey::Output => row.totals.output,
            SortKey::CacheRead => row.totals.cache_read,
            _ => row.totals.total(),
        },
    );
    let items: Vec<_> = rows
        .iter()
        .map(|row| {
            let model_id = row.model_id.clone();
            let totals = row.totals;
            move |ui: &mut egui::Ui| {
                cell_text(ui, &columns, 0, &model_id, true);
                cell_number(
                    ui,
                    &columns,
                    1,
                    &aggregate::format_tokens(totals.total()),
                    true,
                );
                cell_number(
                    ui,
                    &columns,
                    2,
                    &aggregate::format_tokens(totals.input),
                    false,
                );
                cell_number(
                    ui,
                    &columns,
                    3,
                    &aggregate::format_tokens(totals.output),
                    false,
                );
                cell_number(
                    ui,
                    &columns,
                    4,
                    &aggregate::format_tokens(totals.cache_read),
                    false,
                );
                cell_number(
                    ui,
                    &columns,
                    5,
                    &super::super::overview::percent_of(totals.total(), grand),
                    false,
                );
            }
        })
        .collect();
    let clicked = table(ui, "model-table", &columns, sort, body, items);
    table_action(clicked)
}

/// Session dimension table: name / session / Agent / model / project / in-range usage / status / actions.
///
/// When the range isn't "all", the usage column shows the session's in-range portion, not its
/// lifetime total. Name and project may be missing (sources may store no name; old ledger entries
/// lack projects) — missing values render as "—". The action column is two-step delete: first click
/// arms confirmation, clicking the same row again really deletes (see [`delete_cell`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn session_table(
    ui: &mut egui::Ui,
    rows: &[SessionSnapshot],
    now_ms: i64,
    range: Range,
    sort: SortState,
    body: f32,
    pending_delete: Option<&str>,
) -> Option<TableAction> {
    // The header is `&'static str`: one of two per range, never dynamically assembled.
    let total_column = if range == Range::All {
        Column::number("合计", NUM_W, SortKey::Total)
    } else {
        Column::number("区间内", NUM_W, SortKey::Total)
    };
    let columns = fit_columns(
        &[
            Column::text("会话名", 210.0),
            Column::text("会话", 150.0),
            Column::sorted_text("Agent", 100.0, SortKey::Name),
            Column::text("模型", 170.0),
            Column::text("项目", 110.0),
            total_column,
            Column::text("状态", 88.0),
            Column::fixed("操作", 52.0),
        ],
        ui.available_width(),
    );
    let mut rows: Vec<SessionSnapshot> = rows.to_vec();
    sort_rows(
        &mut rows,
        sort,
        // Named sessions sort by name, unnamed fall back to session id; the prefix stays the Agent,
        // keeping one agent's sessions grouped together.
        |row| {
            format!(
                "{}:{}",
                row.client.label(),
                row.title.as_deref().unwrap_or(&row.session_id)
            )
        },
        |row, key| match key {
            SortKey::Input => row.input,
            SortKey::Output => row.output,
            SortKey::CacheRead => row.cache_read,
            _ => row.total(),
        },
    );
    // Row closures can't take the mutable borrow: delete events collect in a `RefCell`, first one wins after painting.
    let deletions: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let items: Vec<_> = rows
        .iter()
        .map(|row| {
            let title = row.title.clone().unwrap_or_else(|| "—".to_string());
            let short = aggregate::short_session_id(&row.session_id, SESSION_ID_CHARS);
            let client = row.client;
            let model_id = row.model_id.clone();
            let project = row.project.clone().unwrap_or_else(|| "—".to_string());
            let total = row.total();
            let last_seen_ms = row.last_seen_ms;
            let key = SessionSnapshot::key(client, &row.session_id);
            let confirming = pending_delete == Some(key.as_str());
            let deletions = &deletions;
            move |ui: &mut egui::Ui| {
                // The session name bolds as the primary identifier; the session id demotes to a secondary column (user request to add names).
                cell_text(ui, &columns, 0, &title, true);
                cell_text(ui, &columns, 1, &short, false);
                cell_text(ui, &columns, 2, client.label(), false);
                cell_text(ui, &columns, 3, &model_id, false);
                cell_text(ui, &columns, 4, &project, false);
                cell_number(ui, &columns, 5, &aggregate::format_tokens(total), true);
                // The status column only shows the latest activity: sessions gone from the sources never enter the list (see
                // [`crate::usage::Ledger::view`]), so there is no "archived" status.
                let when = aggregate::relative_time(last_seen_ms, now_ms);
                cell_text(ui, &columns, 6, &when, false);
                delete_cell(ui, &columns, 7, &key, confirming, deletions);
            }
        })
        .collect();
    let clicked = table(ui, "session-table", &columns, sort, body, items);
    let deleted = deletions.into_inner().into_iter().next();
    if let Some(key) = deleted {
        // Delete wins: one cell can't sort and delete in the same frame.
        return Some(TableAction::DeleteSession(key));
    }
    table_action(clicked)
}

/// The session table's delete cell: two-step confirmation against mis-clicks in a dense table.
///
/// First click marks the row as pending (button turns "confirm", red); a second click on the same
/// row really deletes. Pending state lives in `App::usage_delete_pending` and moves if another
/// row is clicked.
fn delete_cell(
    ui: &mut egui::Ui,
    columns: &[Column],
    index: usize,
    key: &str,
    confirming: bool,
    deletions: &std::cell::RefCell<Vec<String>>,
) {
    let column = columns[index];
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(column.width, CELL_HEIGHT), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            ui.visuals().widgets.inactive.corner_radius,
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    let (label, color) = if confirming {
        ("确认", crate::theme::semantics(ui).err)
    } else {
        ("删", ui.visuals().weak_text_color())
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(crate::theme::TEXT_CAPTION),
        color,
    );
    paint_in_cell(ui, rect, galley, false);
    if response.clicked() {
        deletions.borrow_mut().push(key.to_string());
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if confirming {
            "再点一次确认删除：会话从 agent 的库里真删掉，不能撤销"
        } else {
            "删除该会话（从 agent 的库里真删；已计入的用量保留在统计里）"
        });
}
