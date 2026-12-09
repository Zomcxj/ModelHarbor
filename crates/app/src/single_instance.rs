//! 单实例守卫：常驻托盘后再次启动只唤醒已有窗口，不再起第二个进程。
//!
//! 判定用命名互斥体：`Local\` 前缀限定当前登录会话，进程退出时由系统自动释放，
//! 不像锁文件那样在崩溃后留下残骸。

/// 互斥体名（`Local\` 限定当前会话，多用户登录互不干扰）。
pub const MUTEX_NAME: &str = r"Local\ModelHarbor.SingleInstance";

/// 主窗口标题，与 `main.rs` 的 `with_title` 一致；第二实例靠它找回已有窗口。
#[cfg(target_os = "windows")]
const WINDOW_TITLE: &str = "ModelHarbor";

#[cfg(target_os = "windows")]
mod imp {
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
    };

    /// 持有的互斥体句柄：进程存活期间必须一直持有，否则后来的实例会误判为可启动。
    static MUTEX: OnceLock<usize> = OnceLock::new();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 尝试成为唯一实例；已有同名实例返回 `false`。
    pub fn acquire(name: &str) -> bool {
        let name = wide(name);
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // 建不出来（权限异常等）时放行：宁可多开一个，也不要打不开。
            return true;
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return false;
        }
        let _ = MUTEX.set(handle as usize);
        true
    }

    /// 唤醒已有实例：托盘隐藏时先恢复显示，再尝试提到前台。
    ///
    /// `SetForegroundWindow` 受前台锁约束，可能静默失败；窗口恢复显示本身已满足需求。
    pub fn restore_existing() {
        let title = wide(super::WINDOW_TITLE);
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if hwnd.is_null() {
            return;
        }
        unsafe {
            ShowWindowAsync(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{acquire, restore_existing};

#[cfg(not(target_os = "windows"))]
pub fn acquire(_name: &str) -> bool {
    true
}

#[cfg(not(target_os = "windows"))]
pub fn restore_existing() {}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_reports_an_existing_instance() {
        let name = r"Local\ModelHarbor.Test.SingleInstance";
        assert!(acquire(name), "首次获取应成为唯一实例");
        assert!(!acquire(name), "同名互斥体已存在时应判定为第二实例");
    }
}
