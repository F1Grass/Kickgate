//! Native window behaviour, so Kickgate feels like a desktop app and not a web page:
//! real fullscreen (hides the Windows taskbar, like YouTube), and on Windows the
//! browser bits of WebView2 are switched off (right-click "Back/Reload/Inspect" menu,
//! Ctrl+R / F5 reload, Ctrl+F find, Ctrl+P print, zoom, the link status bar).
//! Set KICKGATE_DEVTOOLS=1 before starting to keep them for debugging.

use tauri::{Manager, WebviewWindow};

/// Real fullscreen for the main window: no title bar, no taskbar.
#[tauri::command]
pub fn set_fullscreen(window: WebviewWindow, on: bool) -> Result<(), String> {
    window.set_fullscreen(on).map_err(|e| e.to_string())?;
    if !on {
        let _ = window.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub fn is_fullscreen(window: WebviewWindow) -> bool {
    window.is_fullscreen().unwrap_or(false)
}

/// Called once at start-up.
pub fn setup(app: &tauri::App) {
    let Some(window) = app.get_webview_window("main") else { return };
    if std::env::var_os("KICKGATE_DEVTOOLS").is_some() {
        return;
    }
    #[cfg(windows)]
    {
        let _ = window.with_webview(|webview| unsafe {
            if let Err(e) = windows_impl::app_like(&webview.controller()) {
                eprintln!("[native] could not turn off browser features: {e}");
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
mod windows_impl {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller, ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2Settings6,
    };
    use windows_core::Interface;

    pub unsafe fn app_like(controller: &ICoreWebView2Controller) -> windows_core::Result<()> {
        let settings = controller.CoreWebView2()?.Settings()?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        // Ctrl+R, F5, Ctrl+F, Ctrl+P, F12...; copy/paste in text fields keep working
        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            s3.SetAreBrowserAcceleratorKeysEnabled(false)?;
        }
        // no "save password / address" bubbles in the search box
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            s4.SetIsGeneralAutofillEnabled(false)?;
            s4.SetIsPasswordAutosaveEnabled(false)?;
        }
        // no two-finger swipe back/forward on touchpads
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            s6.SetIsSwipeNavigationEnabled(false)?;
        }
        Ok(())
    }
}
