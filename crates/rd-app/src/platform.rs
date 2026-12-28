use rd_core::settings::WhenDone;
use rd_core::util::command;
use std::path::Path;

pub fn open(path: impl AsRef<std::ffi::OsStr>) {
    let _ = open::that_detached(path);
}

pub fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if path.exists() {
            let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
            return;
        }
    }
    #[cfg(target_os = "macos")]
    if path.exists() {
        let _ = command("open").arg("-R").arg(path).spawn();
        return;
    }
    if let Some(p) = path.parent() {
        open(p);
    }
}

pub fn notify(title: &str, body: &str) {
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || {
        let _ = notify_rust::Notification::new().appname("rustydownload").summary(&title).body(&body).show();
    });
}

pub fn power(action: WhenDone) {
    #[cfg(windows)]
    match action {
        WhenDone::Shutdown => drop(command("shutdown").args(["/s", "/t", "0"]).spawn()),
        WhenDone::Hibernate => drop(command("shutdown").args(["/h"]).spawn()),
        WhenDone::Sleep => unsafe {
            windows_sys::Win32::System::Power::SetSuspendState(0, 0, 0);
        },
        _ => {}
    }
    #[cfg(target_os = "macos")]
    match action {
        WhenDone::Shutdown => drop(command("osascript").args(["-e", "tell app \"System Events\" to shut down"]).spawn()),
        WhenDone::Sleep | WhenDone::Hibernate => drop(command("pmset").arg("sleepnow").spawn()),
        _ => {}
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    match action {
        WhenDone::Shutdown => drop(command("systemctl").arg("poweroff").spawn()),
        WhenDone::Sleep => drop(command("systemctl").arg("suspend").spawn()),
        WhenDone::Hibernate => drop(command("systemctl").arg("hibernate").spawn()),
        _ => {}
    }
}

pub fn set_autostart(on: bool) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    {
        let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey_with_flags("Software\\Microsoft\\Windows\\CurrentVersion\\Run", winreg::enums::KEY_SET_VALUE)?;
        if on {
            key.set_value("rustydownload", &format!("\"{}\" --minimized", exe.display()))?;
        } else {
            let _ = key.delete_value("rustydownload");
        }
    }
    #[cfg(target_os = "macos")]
    {
        let p = std::path::PathBuf::from(std::env::var("HOME")?).join("Library/LaunchAgents/app.rustydownload.plist");
        if on {
            std::fs::create_dir_all(p.parent().unwrap())?;
            std::fs::write(p, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>Label</key><string>app.rustydownload</string><key>ProgramArguments</key><array><string>{}</string><string>--minimized</string></array><key>RunAtLoad</key><true/></dict></plist>", exe.display()))?;
        } else {
            let _ = std::fs::remove_file(p);
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let p = std::path::PathBuf::from(std::env::var("HOME")?).join(".config/autostart/rustydownload.desktop");
        if on {
            std::fs::create_dir_all(p.parent().unwrap())?;
            std::fs::write(p, format!("[Desktop Entry]\nType=Application\nName=rustydownload\nExec=\"{}\" --minimized\n", exe.display()))?;
        } else {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(())
}

/// Registers magnet: and .torrent handling for the current user.
pub fn register_handlers() -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let exe = std::env::current_exe()?.display().to_string();
        let classes = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Software\\Classes")?.0;
        let cmd = format!("\"{exe}\" \"%1\"");
        let m = classes.create_subkey("magnet")?.0;
        m.set_value("", &"URL:Magnet link")?;
        m.set_value("URL Protocol", &"")?;
        m.create_subkey("shell\\open\\command")?.0.set_value("", &cmd)?;
        let p = classes.create_subkey("rustydownload.torrent")?.0;
        p.set_value("", &"Torrent file")?;
        p.create_subkey("shell\\open\\command")?.0.set_value("", &cmd)?;
        classes.create_subkey(".torrent")?.0.set_value("", &"rustydownload.torrent")?;
        Ok(())
    }
    #[cfg(not(windows))]
    anyhow::bail!("Set rustydownload as the default for magnet links in your system settings")
}

pub fn awake(on: bool, slot: &mut Option<keepawake::KeepAwake>) {
    if on && slot.is_none() {
        *slot = keepawake::Builder::default().idle(true).reason("Downloads in progress").app_name("rustydownload").app_reverse_domain("app.rustydownload").create().ok();
    } else if !on {
        *slot = None;
    }
}

/// The app icon, drawn in code: an orange rounded square with a download arrow.
pub fn app_icon(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let r = 0.22;
            let dx = (fx - 0.5).abs() - (0.5 - r);
            let dy = (fy - 0.5).abs() - (0.5 - r);
            let d = (dx.max(0.0).hypot(dy.max(0.0))) - r;
            let a = (0.5 - d * s).clamp(0.0, 1.0);
            let seg = |ax: f32, ay: f32, bx: f32, by: f32| {
                let (vx, vy) = (bx - ax, by - ay);
                let t = (((fx - ax) * vx + (fy - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                (fx - ax - vx * t).hypot(fy - ay - vy * t)
            };
            let g = [seg(0.5, 0.22, 0.5, 0.62), seg(0.33, 0.46, 0.5, 0.63), seg(0.67, 0.46, 0.5, 0.63), seg(0.27, 0.78, 0.73, 0.78)]
                .into_iter()
                .fold(1.0f32, f32::min);
            let w = (0.5 - (g - 0.055) * s).clamp(0.0, 1.0);
            let base = [255.0 - fy * 30.0, 120.0 - fy * 40.0, 40.0 - fy * 20.0];
            let i = ((y * size + x) * 4) as usize;
            for c in 0..3 {
                px[i + c] = (base[c] + (255.0 - base[c]) * w) as u8;
            }
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    px
}

/// Gives the frameless window the system's rounded corners, border and shadow.
#[cfg(windows)]
pub mod frame {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, IsZoomed, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_NCCALCSIZE};

    fn set(hwnd: isize, attr: i32, v: u32) {
        unsafe { DwmSetWindowAttribute(hwnd as HWND, attr as _, (&v as *const u32).cast(), 4) };
    }

    unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        unsafe {
            if msg == WM_NCCALCSIZE && w != 0 && IsZoomed(h) == 0 {
                let p = &mut *(l as *mut NCCALCSIZE_PARAMS);
                let top = p.rgrc[0].top;
                // Keep the system's side and bottom frame, and draw over the caption.
                DefWindowProcW(h, msg, w, l);
                p.rgrc[0].top = top;
                return 0;
            }
            DefSubclassProc(h, msg, w, l)
        }
    }

    pub fn apply(hwnd: isize) {
        unsafe {
            SetWindowSubclass(hwnd as HWND, Some(proc), 1, 0);
            SetWindowPos(hwnd as HWND, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        style(hwnd);
    }

    fn style(hwnd: isize) {
        set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
        set(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT);
    }

    pub fn theme(hwnd: isize, dark: bool) {
        set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
        style(hwnd);
    }
}

#[cfg(windows)]
pub mod tray {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOMOVE,
        SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos, ShowWindow,
    };

    pub struct Tray {
        _icon: TrayIcon,
        pub hwnd: isize,
        pub quit: Arc<AtomicBool>,
    }

    pub fn show(hwnd: isize) {
        unsafe {
            let h = hwnd as _;
            ShowWindow(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW });
            // Windows only lets the foreground thread hand over focus, so join it briefly.
            let me = GetCurrentThreadId();
            let fg = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
            let joined = fg != 0 && fg != me && AttachThreadInput(me, fg, 1) != 0;
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, flags);
            SetWindowPos(h, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
            BringWindowToTop(h);
            SetForegroundWindow(h);
            if joined {
                AttachThreadInput(me, fg, 0);
            }
        }
    }
    pub fn hide(hwnd: isize) {
        unsafe { ShowWindow(hwnd as _, SW_HIDE) };
    }

    pub fn create(hwnd: isize, ctx: eframe::egui::Context, engine: rd_core::Engine) -> Option<Tray> {
        let menu = Menu::new();
        let open = MenuItem::new("Open rustydownload", true, None);
        let resume = MenuItem::new("Resume all", true, None);
        let pause = MenuItem::new("Pause all", true, None);
        let quit = MenuItem::new("Quit", true, None);
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &resume, &pause, &PredefinedMenuItem::separator(), &quit]).ok()?;
        let icon = tray_icon::Icon::from_rgba(super::app_icon(32), 32, 32).ok()?;
        let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("rustydownload").with_icon(icon).with_menu_on_left_click(false).build().ok()?;
        let c = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(hwnd);
                c.request_repaint();
            }
        }));
        let flag = Arc::new(AtomicBool::new(false));
        let f = flag.clone();
        let (o, r, p, q) = (open.id().clone(), resume.id().clone(), pause.id().clone(), quit.id().clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if e.id == o {
                show(hwnd);
            } else if e.id == r {
                engine.resume_all();
            } else if e.id == p {
                engine.pause_all();
            } else if e.id == q {
                f.store(true, Ordering::Relaxed);
                show(hwnd);
            }
            ctx.request_repaint();
        }));
        Some(Tray { _icon: tray, hwnd, quit: flag })
    }
}
