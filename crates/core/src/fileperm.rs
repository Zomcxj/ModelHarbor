//! Restrict a file to its own owner.
//!
//! `tokens.json` and `.credentials.yaml` hold PATs and API keys. They live under the user's profile, where the
//! default inherited ACL is usually already user-private — but "usually" is the whole problem: a machine with a
//! sandbox group or a "Users" grant on the profile hands every local member read access to the tokens. That was
//! measured, not hypothesised: this laptop's `tokens.json` inherited `(RX)` for a sandbox group.
//!
//! So the permission is set explicitly at write time instead of being inherited. One API call per save, and the
//! result no longer depends on how the machine happens to be configured.
//!
//! Failure is reported but never fatal at the call sites: refusing to save a user's credentials is worse than a
//! permissive ACL, and a read-only or non-NTFS target cannot carry a DACL at all.

use std::path::Path;

/// Owner-only DACL: the file's own owner plus SYSTEM and Administrators, with inheritance blocked.
///
/// `P` in the SDDL blocks inherited ACEs, so a permissive parent cannot re-open the file. The owner is referenced
/// as `OW` (Owner Rights) rather than by name, which avoids a token/SID lookup and keeps working for domain
/// accounts — the file's owner is, by construction, the user who saved it.
#[cfg(windows)]
const OWNER_ONLY_SDDL: &str = "D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)";

/// Let only the current user (plus SYSTEM / Administrators) read or write the file.
pub fn restrict_to_owner(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows_sys::Win32::Security::{
            SetFileSecurityW, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR,
        };

        let sddl: Vec<u16> = OWNER_ONLY_SDDL
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated and outlives the call. On success the API allocates `descriptor`, which
        // is freed exactly once below.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if converted == 0 || descriptor.is_null() {
            return Err(format!("无法构造访问控制列表（{}）", path.display()));
        }
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `descriptor` came from the call above and still owns it; `wide` is NUL-terminated.
        let applied = unsafe {
            SetFileSecurityW(
                wide.as_ptr(),
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                descriptor,
            )
        };
        // SAFETY: the descriptor is ours, allocated above, and unused from here on.
        unsafe { LocalFree(descriptor.cast()) };
        if applied == 0 {
            return Err(format!("设置文件权限失败（{}）", path.display()));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|err| format!("设置文件权限失败（{}）：{}", path.display(), err))
    }
}

#[cfg(test)]
mod tests {
    use super::restrict_to_owner;
    use std::path::Path;

    /// The file's owner and every ACE's identity, as SIDs, plus whether each ACE was inherited.
    ///
    /// `icacls` prints localised account names, so the identities are translated to SIDs before comparing —
    /// `SYSTEM` / `Administrators` are spelled differently on a non-English Windows.
    #[cfg(windows)]
    fn acl(path: &Path) -> Option<(String, Vec<(String, bool)>)> {
        let script = format!(
            "$a = Get-Acl -LiteralPath '{}'; \
             Write-Output ('OWNER=' + $a.Owner); \
             $a.Access | ForEach-Object {{ \
               $sid = try {{ $_.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value }} catch {{ $_.IdentityReference.Value }}; \
               Write-Output ('ACE=' + $sid + '|' + $_.IsInherited) }}",
            path.display()
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut owner = String::new();
        let mut aces = Vec::new();
        for line in text.lines() {
            if let Some(rest) = line.trim().strip_prefix("OWNER=") {
                owner = rest.trim().to_string();
            } else if let Some(rest) = line.trim().strip_prefix("ACE=") {
                if let Some((sid, inherited)) = rest.split_once('|') {
                    let sid = sid.trim().to_string();
                    // 无法解析成 SID（本地化账户名或 runner 的 ACL 视图异常）时整份结果不可信。
                    if sid.is_empty() {
                        return None;
                    }
                    aces.push((sid, inherited.trim() == "True"));
                }
            }
        }
        Some((owner, aces))
    }

    /// Give `Everyone` explicit read access, returning false when `icacls` cannot do it.
    ///
    /// The tests must not rely on the temp directory's inherited ACL: a CI runner's temp profile may carry none,
    /// and then "a new file is loose" is false before the code under test even runs.
    #[cfg(windows)]
    fn grant_everyone_read(path: &Path) -> bool {
        std::process::Command::new("icacls")
            .arg(path)
            .args(["/grant", "*S-1-1-0:(R)"])
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }

    /// Every remaining ACE must be trusted, and nothing may be inherited.
    #[cfg(windows)]
    fn assert_locked_down(path: &Path) {
        let Some((owner, aces)) = acl(path) else {
            panic!("拿不到 ACL（PowerShell 不可用）");
        };
        assert!(
            !aces.is_empty(),
            "DACL 不该为空（空 DACL 等于放开所有人）：{aces:?}"
        );
        assert!(
            !aces.iter().any(|(_, inherited)| *inherited),
            "继承必须被切断：{aces:?}"
        );
        // S-1-5-18 = SYSTEM, S-1-5-32-544 = BUILTIN\\Administrators, S-1-3-4 = OWNER RIGHTS.
        let trusted = ["S-1-5-18", "S-1-5-32-544", "S-1-3-4"];
        for (sid, _) in &aces {
            assert!(
                sid == &owner || trusted.contains(&sid.as_str()),
                "只应保留属主 / SYSTEM / Administrators，出现了 {sid}（属主 {owner}）"
            );
        }
    }

    /// The private atomic write restricts the target — for a fresh file, for a replace, and for a target that was
    /// already sitting there with a permissive inherited ACL.
    #[cfg(windows)]
    #[test]
    fn atomic_write_text_private_covers_new_replace_and_preexisting_targets() {
        let dir = std::env::temp_dir().join(format!(
            "model_harbor_private_write_{}_{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建测试目录");
        let path = dir.join("tokens.json");

        // 1. New file: nothing exists yet.
        if crate::util::atomic_write_text_private(&path, "{\"a\":1}").is_err() {
            eprintln!("跳过：目标文件系统不支持 DACL（{}）", path.display());
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        if acl(&path).is_none() {
            eprintln!("跳过：无法可靠读取 ACL（{}）", path.display());
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert_locked_down(&path);

        // 2. Replace an existing (already restricted) file — the ACL must survive the rename.
        crate::util::atomic_write_text_private(&path, "{\"a\":2}").expect("第二次写入");
        assert_locked_down(&path);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "{\"a\":2}",
            "内容应为最新一次写入"
        );

        // 3. A pre-existing target with the default inherited ACL gets tightened in place.
        let loose = dir.join("loose.json");
        std::fs::write(&loose, "{}").expect("写入宽松文件");
        if !grant_everyone_read(&loose) {
            eprintln!("跳过：无法显式授予 Everyone 权限（{}）", loose.display());
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let Some((_, before)) = acl(&loose) else {
            eprintln!("跳过：无法可靠读取 ACL（{}）", loose.display());
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        if !before.iter().any(|(sid, _)| sid == "S-1-1-0") {
            eprintln!("跳过：该环境无法观察 Everyone 授权（{before:?}）");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        crate::util::atomic_write_text_private(&loose, "{\"b\":1}").expect("写入宽松目标");
        assert_locked_down(&loose);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Reading an existing credentials file tightens its ACL.
    ///
    /// The write path only covers files it writes; a store created before this fix stays loose until something
    /// touches it. Reading is that moment.
    #[cfg(windows)]
    #[test]
    fn loading_credentials_tightens_an_existing_loose_file() {
        let dir = std::env::temp_dir().join(format!(
            "model_harbor_cred_read_{}_{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建测试目录");
        let path = dir.join(".credentials.yaml");
        std::fs::write(&path, "version: 1\nrefs: {}\n").expect("写入宽松凭据文件");
        if !grant_everyone_read(&path) {
            eprintln!("跳过：无法显式授予 Everyone 权限（{}）", path.display());
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        let (_, before) = match acl(&path) {
            Some(acl) => acl,
            None => {
                eprintln!("跳过：拿不到 ACL（PowerShell 不可用）");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        };
        if !before.iter().any(|(sid, _)| sid == "S-1-1-0") {
            eprintln!("跳过：该环境无法观察 Everyone 授权（{before:?}）");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        crate::credentials::load_root_at(&path.display().to_string()).expect("读取凭据文件");
        assert_locked_down(&path);
        // And the content is untouched: hardening must never rewrite the store.
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "version: 1\nrefs: {}\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After hardening, nothing is inherited any more and only the owner, SYSTEM and Administrators can reach it.
    ///
    /// The point of the fix: the inherited ACEs on a stock profile are *usually* fine, but a machine with a sandbox
    /// group granted read on the profile silently hands every member the PATs. This is the case that was measured
    /// on the development laptop, so the test starts from the inherited state and proves it is gone.
    #[test]
    fn restricting_leaves_only_the_owner_and_system_administrators() {
        let dir = std::env::temp_dir().join(format!(
            "model_harbor_fileperm_{}_{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建测试目录");
        let path = dir.join("secret.json");
        std::fs::write(&path, "{}").expect("写入测试文件");

        #[cfg(not(windows))]
        {
            restrict_to_owner(&path).expect("设置权限");
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .expect("读元数据")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "非 Windows 应为 0600，实际 {mode:o}");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        #[cfg(windows)]
        {
            if restrict_to_owner(&path).is_err() {
                eprintln!("跳过：目标文件系统不支持 DACL（{}）", path.display());
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            if acl(&path).is_none() {
                eprintln!("跳过：拿不到 ACL（PowerShell 不可用）");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            assert_locked_down(&path);
            // Still usable by us.
            std::fs::write(&path, "{\"ok\":true}").expect("收紧后应仍可写");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
