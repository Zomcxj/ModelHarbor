//! Configuration snapshots, restores and retention policy.
//!
//! Kept separate from profile-directory management: snapshots are general-purpose copies of any config file, while
//! `ProfileStore` owns named profile folders and their active marker.

use crate::prefs::Prefs;
use crate::util::atomic_write_text;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds per day (retention policy counts in days).
pub(super) const DAY_SECS: u64 = 86_400;

/// Current Unix seconds (0 when the system clock is unavailable; only affects timestamp records).
pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Snapshot tag: marks where this backup came from; also the retention policy's grouping key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapshotTag {
    /// The automatic snapshot triggered by schedules / external modification.
    Auto,
    /// The user's manual snapshot.
    Manual,
    /// The safety snapshot before switching profiles.
    PreSwitch,
    /// The safety snapshot of the current file before a restore (keeping further rollback reversible).
    BeforeRestore,
}

impl SnapshotTag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::PreSwitch => "preswitch",
            Self::BeforeRestore => "beforerestore",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "auto" => Some(Self::Auto),
            "manual" => Some(Self::Manual),
            "preswitch" => Some(Self::PreSwitch),
            "beforerestore" => Some(Self::BeforeRestore),
            _ => None,
        }
    }
}

/// Default snapshot directory: `backups/` under the config dir.
pub fn default_backups_root() -> PathBuf {
    Prefs::config_dir().join("backups")
}

/// Snapshot to the default directory (`backups/` under the config dir).
pub fn snapshot(target_path: &Path, tag: SnapshotTag) -> Result<PathBuf, String> {
    snapshot_into(&default_backups_root(), target_path, tag)
}

/// Copy target_path into backups_root and return the backup file path.
///
/// Naming: `{target filename}.{YYYYMMDD_HHMMSS}.{tag}.bak` (UTC timestamp; the target filename is kept
/// whole including its extension so same-named json / yml configs can't overwrite each other in the
/// backup dir). Multiple snapshots of the same target within one second bump the seconds to avoid name
/// collisions. The target must exist and be UTF-8 text (config files are text; binaries are not
/// snapshotted). Disk writes go through [`atomic_write_text`].
pub fn snapshot_into(
    backups_root: &Path,
    target_path: &Path,
    tag: SnapshotTag,
) -> Result<PathBuf, String> {
    let target_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("目标路径没有可用文件名：{}", target_path.display()))?
        .to_string();
    let content = fs::read_to_string(target_path)
        .map_err(|err| format!("读取目标文件失败（{}）：{}", target_path.display(), err))?;
    let start = now_secs();
    let mut ts = start;
    let dest = loop {
        let candidate = backups_root.join(backup_name(&target_name, ts, tag, false));
        if !candidate.exists() {
            break candidate;
        }
        ts += 1;
        if ts - start > DAY_SECS {
            return Err(format!(
                "备份重名过多，无法生成快照名：{}",
                target_path.display()
            ));
        }
    };
    atomic_write_text(&dest, &content)?;
    Ok(dest)
}

/// Restore a backup onto target_path.
///
/// Before restoring, the current target is first backed up as BeforeRestore (into the backup's own
/// directory), keeping a further rollback reversible; the final write is atomic — on failure the
/// current file stays untouched. When the target doesn't exist, the safety snapshot is skipped and
/// the restore proceeds directly.
pub fn restore(backup_path: &Path, target_path: &Path) -> Result<(), String> {
    let content = fs::read_to_string(backup_path)
        .map_err(|err| format!("读取备份失败（{}）：{}", backup_path.display(), err))?;
    if target_path.exists() {
        // The safety snapshot joins the restored backup's own directory, keeping the whole rollback chain in one place.
        let backups_root = backup_path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(default_backups_root);
        snapshot_into(&backups_root, target_path, SnapshotTag::BeforeRestore)?;
    }
    atomic_write_text(target_path, &content)
}

/// FNV-1a 64-bit digest of file content (16 hex characters).
///
/// The only purpose is "detect external modification": different hashes before and after = the file
/// was changed. Not a secure digest and used for nothing beyond content comparison.
pub fn content_hash(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(fnv1a_hex(&bytes))
}

/// Hex text of the FNV-1a 64-bit digest (same algorithm family as prefs::config_identity).
fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// External-modification detection: auto-snapshot (Auto tag) only when the current hash differs from `last_hash`.
///
/// An empty `last_hash` means "never snapshotted" — any existing file gets snapshotted. Missing file
/// or failed snapshot both return None — detection must never interrupt the main flow.
pub fn snapshot_if_changed(target_path: &Path, last_hash: &str) -> Option<PathBuf> {
    snapshot_if_changed_into(&default_backups_root(), target_path, last_hash)
}

/// Same as [`snapshot_if_changed`], but the snapshot goes to a given directory (unit tests / custom dirs).
pub fn snapshot_if_changed_into(
    backups_root: &Path,
    target_path: &Path,
    last_hash: &str,
) -> Option<PathBuf> {
    let current = content_hash(target_path)?;
    if !last_hash.is_empty() && current == last_hash {
        return None;
    }
    snapshot_into(backups_root, target_path, SnapshotTag::Auto).ok()
}

/// Retention policy: prune per tag ([`prune`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrunePolicy {
    /// Manual snapshots' retention days: older ones prune; anything with `.pin.` never prunes.
    pub manual_keep_days: u64,
    /// Auto snapshots' retention count (keeping the most recent).
    pub auto_keep: usize,
    /// BeforeRestore snapshots' retention count (keeping the most recent).
    pub before_restore_keep: usize,
}

impl Default for PrunePolicy {
    fn default() -> Self {
        Self {
            manual_keep_days: 30,
            auto_keep: 20,
            before_restore_keep: 2,
        }
    }
}

/// Prune a backup directory by retention policy; returns the number of deleted files.
///
/// Only recognizes `*.bak` files named by this module; files whose tag / timestamp can't be parsed
/// are left alone; a missing directory means nothing to prune. PreSwitch has no retention policy yet
/// and is untouched.
pub fn prune(backups_root: &Path, policy: PrunePolicy) -> Result<usize, String> {
    let Ok(entries) = fs::read_dir(backups_root) else {
        return Ok(0);
    };
    let mut by_tag: BTreeMap<SnapshotTag, Vec<(u64, PathBuf, bool)>> = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(parsed) = parse_backup_name(name) else {
            continue;
        };
        by_tag
            .entry(parsed.tag)
            .or_default()
            .push((parsed.ts, path, parsed.pinned));
    }
    let now = now_secs();
    let mut removed = 0usize;
    for (tag, mut items) in by_tag {
        // Newest timestamps first; "keep the latest N" means skipping everything past the first N.
        items.sort_by_key(|item| std::cmp::Reverse(item.0));
        let doomed: Vec<PathBuf> = match tag {
            SnapshotTag::Auto => items
                .into_iter()
                .skip(policy.auto_keep)
                .map(|(_, path, _)| path)
                .collect(),
            SnapshotTag::BeforeRestore => items
                .into_iter()
                .skip(policy.before_restore_keep)
                .map(|(_, path, _)| path)
                .collect(),
            SnapshotTag::Manual => {
                let cutoff = now.saturating_sub(policy.manual_keep_days * DAY_SECS);
                items
                    .into_iter()
                    .filter(|(ts, _, pinned)| !*pinned && *ts < cutoff)
                    .map(|(_, path, _)| path)
                    .collect()
            }
            SnapshotTag::PreSwitch => Vec::new(),
        };
        for path in doomed {
            fs::remove_file(&path)
                .map_err(|err| format!("删除备份失败（{}）：{}", path.display(), err))?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Backup file name: `{target filename}.{YYYYMMDD_HHMMSS}.{tag}.bak`;
/// pinned backups insert `.pin` before `.bak` (the retention policy keys on that name).
pub(super) fn backup_name(target_name: &str, ts: u64, tag: SnapshotTag, pinned: bool) -> String {
    let pin = if pinned { ".pin" } else { "" };
    format!(
        "{}.{}.{}{}.bak",
        target_name,
        format_timestamp(ts),
        tag.as_str(),
        pin
    )
}

/// Parsed backup file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ParsedBackupName {
    pub(super) ts: u64,
    pub(super) tag: SnapshotTag,
    pub(super) pinned: bool,
}

/// Parse `{stem}.{YYYYMMDD_HHMMSS}.{tag}[.pin].bak`; returns None for anything else.
/// The stem may contain dots (the target filename is kept whole), so only the tag and timestamp are
/// stripped from the right.
pub(super) fn parse_backup_name(name: &str) -> Option<ParsedBackupName> {
    let without_bak = name.strip_suffix(".bak")?;
    let (without_pin, pinned) = match without_bak.strip_suffix(".pin") {
        Some(rest) => (rest, true),
        None => (without_bak, false),
    };
    let tag_dot = without_pin.rfind('.')?;
    let tag = SnapshotTag::parse(&without_pin[tag_dot + 1..])?;
    let before_tag = &without_pin[..tag_dot];
    let ts_dot = before_tag.rfind('.')?;
    if ts_dot == 0 {
        return None; // stem can't be empty
    }
    let ts = parse_timestamp(&before_tag[ts_dot + 1..])?;
    Some(ParsedBackupName { ts, tag, pinned })
}

/// Unix seconds → `YYYYMMDD_HHMMSS` (UTC). Used for snapshot naming; no local timezone involved.
pub(super) fn format_timestamp(unix: u64) -> String {
    let seconds_of_day = unix % DAY_SECS;
    let (year, month, day) = civil_from_days((unix / DAY_SECS) as i64);
    let (hh, mm, ss) = (
        seconds_of_day / 3_600,
        seconds_of_day % 3_600 / 60,
        seconds_of_day % 60,
    );
    format!("{year:04}{month:02}{day:02}_{hh:02}{mm:02}{ss:02}")
}

/// `YYYYMMDD_HHMMSS` (UTC) → Unix seconds. Only parses this module's own format.
pub(super) fn parse_timestamp(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() != 15 || bytes[8] != b'_' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 8 || b.is_ascii_digit())
    {
        return None;
    }
    let num = |range: std::ops::Range<usize>| text[range].parse::<u64>().ok();
    let (year, month, day) = (num(0..4)? as i64, num(4..6)? as u32, num(6..8)? as u32);
    let (hh, mm, ss) = (num(9..11)?, num(11..13)?, num(13..15)?);
    // Validation is lenient: refuse only clear violations (this module's own names never violate).
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    Some((days_from_civil(year, month, day) as u64) * DAY_SECS + hh * 3_600 + mm * 60 + ss)
}

/// Days since epoch (1970-01-01 = 0) → (year, month, day). Howard Hinnant's civil_from_days.
pub(super) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (year + i64::from(month <= 2), month, day)
}

/// (year, month, day) → days since epoch (1970-01-01 = 0). Inverse of civil_from_days.
pub(super) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let mp = if month > 2 { month - 3 } else { month + 9 } as u64; // [0, 11]
    let doy = (153 * mp + 2) / 5 + u64::from(day) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe as i64 - 719_468
}
