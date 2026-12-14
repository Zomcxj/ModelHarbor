#![windows_subsystem = "windows"]

use eframe::egui;
use model_harbor_app::app::App;

const ICON_BYTES: &[u8] = include_bytes!("../assets/icon_rgba.bin");
const ICON_W: u32 = 256;
const ICON_H: u32 = 256;

/// Append a panic's location and message to `<config dir>/crash.log`.
///
/// If it can't be written, give up quietly.
fn install_crash_logger() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<未知位置>".to_string());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<无消息>".to_string());
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        model_harbor_core::prefs::append_crash_log(&format!(
            "[unix {stamp}] panic at {location}\n{payload}\n\n"
        ));
    }));
}

fn main() -> eframe::Result {
    // 单实例：常驻托盘时再次启动只唤醒已有窗口，不再起第二个进程。
    #[cfg(target_os = "windows")]
    if !model_harbor_app::single_instance::acquire(model_harbor_app::single_instance::MUTEX_NAME) {
        model_harbor_app::single_instance::restore_existing();
        return Ok(());
    }

    install_crash_logger();
    // Tighten credential files written before the ACL fix. Permission-only, runs once, best-effort.
    model_harbor_core::tokens::StationTokens::harden_existing_permissions();
    model_harbor_core::backends::deepseek_harness::harden_existing_credential_stores();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1250.0, 820.0])
            .with_min_inner_size([970.0, 660.0])
            .with_title("ModelHarbor")
            // Always a transparent window: the acrylic tier needs an alpha channel, and eframe's glow backend reads
            // `transparent` only at window creation; with acrylic off, an opaque clear color fills it.
            .with_transparent(true)
            .with_icon(egui::IconData {
                rgba: ICON_BYTES.to_vec(),
                width: ICON_W,
                height: ICON_H,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "ModelHarbor",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_fonts(build_cjk_fonts());
            // The theme isn't hard-coded here; App's first frame applies the theme saved in prefs.
            #[cfg(target_os = "windows")]
            {
                use raw_window_handle::HasWindowHandle;
                if let Ok(handle) = cc.window_handle() {
                    if let raw_window_handle::RawWindowHandle::Win32(w) = handle.as_raw() {
                        unsafe {
                            let hwnd = w.hwnd.get() as *mut core::ffi::c_void;
                            model_harbor_app::cursor::init_cursors(hwnd);
                        }
                        // Window appearance (DWM backdrop / corners) needs the handle — registered once here.
                        model_harbor_app::windowfx::set_main_hwnd(w.hwnd.get());
                        model_harbor_app::windowfx::set_rounded_corners();
                    }
                }
            }
            Ok(Box::new(App::default()))
        }),
    )
}

fn build_cjk_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for path in [
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\msjh.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("cjk".to_owned());
            }
            break;
        }
    }
    fonts
}
