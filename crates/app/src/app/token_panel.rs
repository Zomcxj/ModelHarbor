//! Transient state owned by the station-token popover.
//!
//! The persisted credentials themselves (`StationTokens`) remain on `App`: balances and provider rendering read
//! them independently of whether this window is open. This struct owns only the popover lifecycle and its unsaved UI
//! drafts.

use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct TokenPanelState {
    pub(super) is_open: bool,
    pub(super) draft: HashMap<String, String>,
    pub(super) user_id_draft: HashMap<String, String>,
    pub(super) revealed: HashSet<String>,
}

impl TokenPanelState {
    /// Open the popover and discard drafts from its previous visit. Reveal choices persist, matching existing UI
    /// behavior; they are independent of unsaved token text.
    pub(super) fn open(&mut self) {
        self.is_open = true;
        self.draft.clear();
        self.user_id_draft.clear();
    }

    /// Toggle from the toolbar: opening starts a fresh edit, closing keeps drafts until the next open.
    pub(super) fn toggle(&mut self) {
        if self.is_open {
            self.close();
        } else {
            self.open();
        }
    }

    /// Close the popover without changing saved tokens or discarding the current draft yet.
    pub(super) fn close(&mut self) {
        self.is_open = false;
    }

    /// Toggle one station's per-row reveal state.
    pub(super) fn toggle_reveal(&mut self, origin: String) {
        if !self.revealed.remove(&origin) {
            self.revealed.insert(origin);
        }
    }

    /// Discard the two drafts for a station that was removed.
    pub(super) fn remove_drafts(&mut self, origin: &str) {
        self.draft.remove(origin);
        self.user_id_draft.remove(origin);
    }
}

#[cfg(test)]
mod tests {
    use super::TokenPanelState;

    /// Closing preserves an edit; reopening starts a clean draft, while row-reveal preferences stay independent.
    #[test]
    fn reopen_discards_drafts_but_preserves_reveal_choices() {
        let mut state = TokenPanelState::default();
        state.revealed.insert("https://station.example".into());
        state.open();
        state
            .draft
            .insert("https://station.example".into(), "未保存令牌".into());
        state
            .user_id_draft
            .insert("https://station.example".into(), "42".into());

        state.close();
        assert!(!state.is_open, "关闭弹窗后状态应关闭");
        assert_eq!(
            state.draft.get("https://station.example").unwrap(),
            "未保存令牌"
        );
        assert_eq!(
            state.user_id_draft.get("https://station.example").unwrap(),
            "42"
        );

        state.open();
        assert!(state.is_open, "重新打开后状态应打开");
        assert!(state.draft.is_empty(), "重新打开时令牌草稿应从已保存值重载");
        assert!(
            state.user_id_draft.is_empty(),
            "重新打开时用户 ID 草稿应从已保存值重载"
        );
        assert!(
            state.revealed.contains("https://station.example"),
            "逐行显隐状态与草稿无关，应按原行为保留"
        );
    }

    /// Toolbar toggles close without clearing drafts, then reopen with a fresh edit.
    #[test]
    fn toolbar_toggle_uses_the_same_open_close_lifecycle() {
        let mut state = TokenPanelState::default();
        assert!(!state.is_open, "令牌面板默认应关闭");
        state.toggle();
        state.draft.insert("站点".into(), "未保存令牌".into());
        state.toggle();
        assert!(!state.is_open, "第二次切换应关闭");
        assert_eq!(
            state.draft.get("站点").map(String::as_str),
            Some("未保存令牌")
        );
        state.toggle();
        assert!(state.is_open, "第三次切换应重新打开");
        assert!(state.draft.is_empty(), "重新打开应清除旧草稿");
    }

    /// Row reveal toggles are local to one station and independent of the drafts.
    #[test]
    fn reveal_toggle_is_station_scoped() {
        let mut state = TokenPanelState::default();
        state.draft.insert("站点甲".into(), "未保存令牌".into());
        state.toggle_reveal("站点甲".into());
        state.toggle_reveal("站点乙".into());
        state.toggle_reveal("站点甲".into());
        assert!(!state.revealed.contains("站点甲"), "同一站点再次点击应隐藏");
        assert!(state.revealed.contains("站点乙"), "不应改变其他站点的显隐");
        assert_eq!(
            state.draft.get("站点甲").map(String::as_str),
            Some("未保存令牌")
        );
    }

    /// Removing a station clears only its two drafts and leaves every other station intact.
    #[test]
    fn removing_station_discards_only_its_drafts() {
        let mut state = TokenPanelState::default();
        state.draft.insert("a".into(), "令牌 A".into());
        state.draft.insert("b".into(), "令牌 B".into());
        state.user_id_draft.insert("a".into(), "1".into());
        state.user_id_draft.insert("b".into(), "2".into());

        state.remove_drafts("a");

        assert!(!state.draft.contains_key("a"), "已删除站点的令牌草稿应清除");
        assert!(
            !state.user_id_draft.contains_key("a"),
            "已删除站点的用户 ID 草稿应清除"
        );
        assert_eq!(state.draft.get("b").map(String::as_str), Some("令牌 B"));
        assert_eq!(state.user_id_draft.get("b").map(String::as_str), Some("2"));
    }
}
