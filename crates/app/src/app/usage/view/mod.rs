//! The usage view's page: view switcher, status line, and the four-dimension section layout.
//!
//! All data comes from the [`super::super::usage`] background scan (`App::usage`); this module only draws.
//! Aggregation and formatting live in [`super::aggregate`] as unit-testable pure logic, the table primitive in
//! [`table`], and the dimension tables in [`dimension`].
//!
//! The dimension-switch buttons reuse the top-bar tab selected style (`widgets.hovered.bg_fill` + 2px border);
//! colors always come from `crate::theme::semantics(ui)` — nothing hard-coded.

mod dimension;
mod table;

use super::aggregate::{self, Dimension};
use super::range::Range;
use crate::app::App;
use crate::usage::SessionSnapshot;
use dimension::{agent_table, model_table, session_table, TableRows};
use eframe::egui;
use table::TableAction;
// Only the state is part of the view's surface (`App::usage_sort`); the key enum stays internal to the tables.
pub(in crate::app) use table::SortState;

/// Two side-by-side tables: Agents / Models.
///
/// The session table is not side-by-side: it has the most columns (name / id / Agent / model /
/// project / usage / status / actions) and squeezing it into half width turns every column into
/// ellipses, so it takes a full row (per user request).
const SIDE_BY_SIDE: [Dimension; 2] = [Dimension::Agent, Dimension::Model];

impl App {
    /// View switch: `[Provider Management] [Usage]`, one of two.
    ///
    /// The two buttons swapped positions (user request): provider management first. Painted right of the agent tabs.
    pub(in crate::app) fn ui_view_switch(&mut self, ui: &mut egui::Ui) {
        let views = [
            super::super::MainView::Providers,
            super::super::MainView::Usage,
        ];
        for view in views {
            if self.view_switch_button(ui, view) {
                self.main_view = view;
            }
        }
    }

    /// One view-switch button: selected = hover-tinted fill + 2px border (same set as the top-bar tabs).
    fn view_switch_button(&self, ui: &mut egui::Ui, view: super::super::MainView) -> bool {
        super::chip(ui, self.main_view == view, view.label(), 72.0)
    }

    /// The usage view's body: a single-column vertical flow.
    ///
    /// Layout (user request): the overview (trend chart + heatmap) takes full width → Agent and Models side
    /// by side → the session table takes a full row. No more left/right split; each table gets more column width.
    ///
    /// The status line (with the range switch) is not here: it's pinned above the scroll area, not scrolling
    /// with the page (user request), painted first by [`App::update`].
    pub(in crate::app) fn ui_usage_section(&mut self, ui: &mut egui::Ui) {
        let sessions: Vec<SessionSnapshot> = self.usage_sessions().to_vec();
        let daily = self.usage_daily_filtered();
        if sessions.is_empty() && daily.is_empty() {
            self.ui_usage_empty(ui);
            return;
        }
        // The overview (overview card + trend chart + heatmap) takes full width.
        self.ui_usage_overview(ui);
        ui.add_space(crate::theme::SPACE_5);

        let now_ms = unix_now_ms();
        let today = self.usage_today();
        let range = self.usage_range;
        let sort = self.usage_sort;
        let pending_delete = self.usage_delete_pending.clone();

        // Tables draw inside their own closures where `self` can't be borrowed: interactions (sort / delete) are
        // collected via `RefCell` and processed together after painting. Two interactions can't happen in the
        // same frame, so handling them one by one suffices.
        let collected: std::cell::RefCell<Vec<TableAction>> = std::cell::RefCell::new(Vec::new());
        let record = |result: Option<TableAction>| {
            if let Some(action) = result {
                collected.borrow_mut().push(action);
            }
        };

        // The side-by-side tables' row sets are computed first: body height locks to the taller side's row count,
        // so both cards bottom-align (user request: the Agent card matches the Models card height).
        let side: Vec<TableRows> = SIDE_BY_SIDE
            .iter()
            .copied()
            .map(|dimension| TableRows::of(dimension, &sessions, &daily, range, today))
            .collect();
        let side_rows = side.iter().map(TableRows::len).max().unwrap_or(0);
        let side_body = super::component::body_height(side_rows, super::component::BODY_MAX_HEIGHT);

        // Agent and Models side by side, half each: spacing stays out of the ratio.
        let gap = crate::theme::SPACE_4;
        let half = ((ui.available_width() - gap) / 2.0).max(1.0);
        ui.horizontal_top(|ui| {
            for (index, rows) in side.iter().enumerate() {
                if index > 0 {
                    ui.add_space(gap);
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(half, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(half);
                        // Lift the inner height limit: allocate_ui_with_layout's 0-height expectation squashes every internal
                        // ScrollArea's viewport to the "remaining available height", leaving the body unable to fill the card
                        // (user feedback: lists must fill the component).
                        ui.set_max_height(f32::INFINITY);
                        record(self.ui_dimension_table(
                            ui,
                            rows,
                            now_ms,
                            range,
                            sort,
                            side_body,
                            pending_delete.as_deref(),
                        ));
                    },
                );
            }
        });
        ui.add_space(crate::theme::SPACE_5);
        // The session table takes a full row: it has the most columns, and half width turns every column into ellipses.
        let session_rows = TableRows::of(Dimension::Session, &sessions, &daily, range, today);
        record(self.ui_dimension_table(
            ui,
            &session_rows,
            now_ms,
            range,
            sort,
            // The table body is three times the other tables' height (user request). Locked the same way: with only a
            // cap, the viewport gets squeezed by the page's remaining height, and a short window hides the 3x rows.
            super::component::body_height(
                session_rows.len(),
                super::component::SESSION_BODY_HEIGHT,
            ),
            pending_delete.as_deref(),
        ));

        let frame_time = ui.input(|input| input.time);
        self.handle_table_actions(collected.into_inner(), frame_time);
    }

    /// Handle this round's table interactions: sorts apply immediately; deletes go through two-step confirmation
    /// (first click arms, clicking the same row again really deletes).
    fn handle_table_actions(&mut self, actions: Vec<TableAction>, frame_time: f64) {
        for action in actions {
            match action {
                TableAction::Sort(key) => self.usage_sort = self.usage_sort.toggled(key),
                TableAction::DeleteSession(key) => {
                    if self.usage_delete_pending.as_deref() == Some(key.as_str()) {
                        self.forget_usage_session(&key, frame_time);
                    } else {
                        self.usage_delete_pending = Some(key);
                    }
                }
            }
        }
    }

    /// The top status line: filter / scan progress / data freshness / errors + the range switch on the far right.
    ///
    /// This line is painted by [`App::update`] above the scroll area, so it stays fixed (user request): even
    /// deep in a long table, the current range and filter remain visible.
    ///
    /// Layout: the left text fills "the row minus the range control's width", the range switch hugs the right
    /// edge; both cells top-align, and the row's height takes the taller of the two.
    pub(in crate::app) fn ui_usage_status(&mut self, ui: &mut egui::Ui) {
        let semantics = crate::theme::semantics(ui);
        let now_ms = unix_now_ms();
        let frame_time = ui.input(|input| input.time);
        // Extract the data to paint first: `self` still needs a mutable borrow later (dimension switching),
        // so ending the `self.usage` borrow early keeps things simple.
        let report = match self.usage.result.as_ref() {
            Some(Ok(report)) => Some((
                report.sessions.len(),
                report.message_count,
                report.scan_ms,
                report.scanned_at,
            )),
            _ => None,
        };
        let error = match self.usage.result.as_ref() {
            Some(Err(err)) => Some(err.clone()),
            _ => None,
        };
        let ledger_archived = self.usage.ledger_archived_len();
        let scanning = self.usage.scanning();
        let cached_saved_at = self.usage.cached_saved_at();
        let filter = self.usage_filter_label();
        let weak = ui.visuals().weak_text_color();

        // Layout: the left text fills the remaining width, the range switch hugs the right (user request).
        //
        // Each cell gets a dead-rect child `Ui`: `allocate_ui_with_layout` only hands the actually-used width
        // (`min_rect`) back to the parent, so short filter text would drag the whole range-button group leftward.
        // Pin both cells' positions first, then hand the row's height back to the parent (the taller cell's).
        let chips_width = Self::usage_range_chips_width();
        let row = ui.available_rect_before_wrap();
        let left_width = (row.width() - crate::theme::SPACE_3 - chips_width).max(1.0);

        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(
                    row.min,
                    egui::vec2(left_width, 0.0),
                ))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        // The text may wrap, or grow an error / ledger line: the child `Ui`'s remaining height can't serve as the
        // cap, or the second line would be squeezed to zero.
        left.set_max_height(f32::INFINITY);
        self.usage_status_text(
            &mut left,
            &filter,
            cached_saved_at,
            report.as_ref(),
            error.as_deref(),
            now_ms,
            frame_time,
            scanning,
            ledger_archived,
            semantics,
            weak,
        );
        let left_height = left.min_rect().height();

        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_size(
                    egui::pos2(row.max.x - chips_width, row.min.y),
                    egui::vec2(chips_width, 0.0),
                ))
                // Keep `Align::Min` for horizontal alignment: `Max` in a vertical layout satisfies
                // `prefer_right_to_left()`, reversing the `ui.horizontal` inside `chip_group`,
                // and the four buttons would read "All … Today" right-to-left.
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        right.set_max_height(f32::INFINITY);
        self.ui_usage_range_chips(&mut right);
        let right_height = right.min_rect().height();

        // Hand the row's height back to the parent: `new_child` only paints, never reserves — the parent's cursor
        // still sits at the line start, and without advancing it the following `ScrollArea` paints from the status
        // line's top, covering the whole row (exactly how the covered-first-column defect arose).
        // `expand_to_include_rect` merges only `min_rect`/`max_rect` and never moves the cursor, so the
        // cursor-advancing variant is required here.
        ui.advance_cursor_after_rect(egui::Rect::from_min_max(
            row.min,
            egui::pos2(row.max.x, row.min.y + left_height.max(right_height)),
        ));
    }

    /// The status line's left text: filter / cache or scan freshness / errors / ledger-archive note.
    #[allow(clippy::too_many_arguments)]
    fn usage_status_text(
        &mut self,
        ui: &mut egui::Ui,
        filter: &str,
        cached_saved_at: Option<i64>,
        report: Option<&(usize, usize, u32, f64)>,
        error: Option<&str>,
        now_ms: i64,
        frame_time: f64,
        scanning: bool,
        ledger_archived: usize,
        semantics: crate::theme::Semantics,
        weak: egui::Color32,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(filter)
                    .size(crate::theme::TEXT_BODY)
                    .strong(),
            );
            if let Some(saved_ms) = cached_saved_at {
                // Instant cache display: ledger data surfaces first (auto-replaced when the background scan finishes).
                // State the data's age clearly so minutes-old numbers aren't mistaken for live ones; past 5 minutes, warning color.
                let sessions = report.map_or(0, |(sessions, _, _, _)| *sessions);
                let stale = now_ms - saved_ms > aggregate::CACHED_STALE_MS;
                ui.label(
                    egui::RichText::new(aggregate::cached_status_line(
                        sessions,
                        Some(saved_ms),
                        now_ms,
                        scanning,
                    ))
                    .size(crate::theme::TEXT_CAPTION)
                    .color(if stale { semantics.warn } else { weak }),
                );
                if scanning {
                    ui.spinner();
                }
            } else if let Some((sessions, messages, _scan_ms, scanned_at)) = report {
                // "Updated N seconds ago": convert the scan moment on egui's timeline into elapsed time.
                let age_ms = ((frame_time - scanned_at).max(0.0) * 1_000.0) as i64;
                ui.label(
                    egui::RichText::new(format!(
                        "{sessions} 个会话 · {messages} 条消息 · 更新于 {}",
                        aggregate::relative_time(now_ms - age_ms, now_ms)
                    ))
                    .size(crate::theme::TEXT_CAPTION)
                    .color(weak),
                );
            } else {
                ui.label(
                    egui::RichText::new("还没有扫描结果")
                        .size(crate::theme::TEXT_CAPTION)
                        .color(semantics.warn),
                );
                if scanning {
                    // First open, scan still on the way: show a "scanning" indicator (user feedback: needed right after opening).
                    // Once data exists it stops painting, so it doesn't sit beside the numbers permanently
                    // (it was removed once before on user feedback).
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("扫描中…")
                            .size(crate::theme::TEXT_CAPTION)
                            .color(weak),
                    );
                }
            }
        });
        if let Some(err) = error {
            ui.label(egui::RichText::new(format!("上次扫描失败：{err}")).color(semantics.err));
        }
        // Source-side deletion failure (process running / write failed): state clearly whether the statistics half
        // was also handled. A fully blocked deletion must not read "removed from statistics", or the user
        // would believe it succeeded.
        if let Some(err) = self.usage_source_error.clone() {
            ui.label(egui::RichText::new(err).color(semantics.err));
        }
        // The ledger line only says "history exceeds what's on disk": whether that means "vanished from the
        // sources" is an implementation detail — what the user cares about is why the numbers exceed what the
        // source directory shows.
        if ledger_archived > 0 {
            ui.label(
                egui::RichText::new(format!(
                    "含 {ledger_archived} 条已从 agent 库里消失的历史会话（只在合计里，不占上表）"
                ))
                .size(crate::theme::TEXT_CAPTION)
                .color(weak),
            );
        }
    }

    /// Draw one dimension's table (with section title); returns its interaction result.
    ///
    /// Titles use `Dimension::label`: with four tables on screen, unlabeled ones are indistinguishable.
    /// `body` comes from the caller: the side-by-side pair shares one budget so both cards stay equal height.
    /// `pending_delete` only matters for the session table: it marks the row awaiting second confirmation.
    #[allow(clippy::too_many_arguments)]
    fn ui_dimension_table(
        &self,
        ui: &mut egui::Ui,
        rows: &TableRows,
        now_ms: i64,
        range: Range,
        sort: SortState,
        body: f32,
        pending_delete: Option<&str>,
    ) -> Option<TableAction> {
        // The title paints **inside** the card: consistent with the trend chart / heatmap component shells.
        super::component::card(ui, |ui| {
            super::component::heading(ui, rows.dimension().label());
            ui.add_space(crate::theme::SPACE_2);
            match rows {
                TableRows::Agent(rows) => agent_table(ui, rows, sort, body),
                TableRows::Model(rows) => model_table(ui, rows, sort, body),
                TableRows::Session(rows) => {
                    session_table(ui, rows, now_ms, range, sort, body, pending_delete)
                }
            }
        })
    }

    /// Empty state: one explanatory line + one line on "how to make numbers appear".
    fn ui_usage_empty(&self, ui: &mut egui::Ui) {
        let semantics = crate::theme::semantics(ui);
        crate::ui::empty_state(
            ui,
            "没有找到本机用量数据。",
            "统计的是各 agent 自己写在磁盘上的会话账本（pi / opencode / workbuddy / dsh 等）。\
             先用其中任意一个跑一轮对话，数字就会出现在这里。",
            Some(semantics.warn),
            None,
        );
    }
}

/// Current time (Unix millis).
fn unix_now_ms() -> i64 {
    super::unix_now_secs().saturating_mul(1_000)
}
