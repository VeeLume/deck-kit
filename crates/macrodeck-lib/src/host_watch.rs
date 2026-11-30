//! A managed plugin stops itself when the host process that launched it is gone (ADR 0029).

use std::time::Duration;

use crate::capability::actions::CancelToken;

const INTERVAL: Duration = Duration::from_secs(2);

/// Watch `pid` on a thread of its own and set `shutdown` once it is gone.
pub fn spawn(pid: u32, shutdown: CancelToken) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("macrodeck-host-watch".into())
        .spawn(move || {
            // `wait` returns true when the plugin is stopping for another reason.
            while !shutdown.wait(INTERVAL) {
                if !alive(pid) {
                    tracing::warn!(pid, "host process is gone, shutting down");
                    shutdown.cancel();
                    return;
                }
            }
        })
        .map(|_| ())
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

#[cfg(not(windows))]
fn alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}
