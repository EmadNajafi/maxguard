//! Windows-specific helpers: job objects, system proxy, elevation.

#[cfg(windows)]
mod imp {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Networking::WinInet::{InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use winreg::enums::*;
    use winreg::RegKey;

    /// A job object that kills its processes when the handle closes
    /// (including when this app crashes).
    pub struct Job(HANDLE);
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> Option<Job> {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Job(h))
            }
        }
        pub fn assign(&self, child: &Child) -> bool {
            unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) != 0 }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    const INET: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    const BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

    fn notify() {
        unsafe {
            InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null(), 0);
            InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);
        }
    }

    /// Where the user's own proxy settings are kept while we are connected.
    /// Debug builds use their own names, so running one can't disturb the
    /// installed app's connection.
    const BACKUP: &str = if cfg!(debug_assertions) { r"Software\Pol-debug\ProxyBackup" } else { r"Software\Pol\ProxyBackup" };
    const RUNONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
    const RUNONCE_NAME: &str = if cfg!(debug_assertions) { "PolRestoreProxyDebug" } else { "PolRestoreProxy" };

    pub fn set_system_proxy(port: u16) -> std::io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu.create_subkey(INET)?;
        // Save the user's settings once (a reconnect must not overwrite the
        // original backup with our own values).
        if hkcu.open_subkey(BACKUP).is_err() {
            let (b, _) = hkcu.create_subkey(BACKUP)?;
            b.set_value("Enable", &key.get_value::<u32, _>("ProxyEnable").unwrap_or(0))?;
            b.set_value("Server", &key.get_value::<String, _>("ProxyServer").unwrap_or_default())?;
            b.set_value("Override", &key.get_value::<String, _>("ProxyOverride").unwrap_or_default())?;
        }
        if let Ok((b, _)) = hkcu.create_subkey(BACKUP) {
            b.set_value("OurServer", &format!("127.0.0.1:{port}"))?;
        }
        // If the app is killed or Windows shuts down while connected, this
        // puts the user's settings back at the next sign-in.
        if let (Ok(exe), Ok((ro, _))) = (std::env::current_exe(), hkcu.create_subkey(RUNONCE)) {
            let _ = ro.set_value(RUNONCE_NAME, &format!("\"{}\" --restore-proxy", exe.display()));
        }
        key.set_value("ProxyServer", &format!("127.0.0.1:{port}"))?;
        key.set_value("ProxyOverride", &BYPASS)?;
        key.set_value("ProxyEnable", &1u32)?;
        notify();
        Ok(())
    }

    /// Puts back the user's proxy settings saved by `set_system_proxy`, but
    /// only if the system proxy still points at us (so changes the user or
    /// another app made since are left alone).
    pub fn restore_system_proxy() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(ro) = hkcu.open_subkey_with_flags(RUNONCE, KEY_WRITE) {
            let _ = ro.delete_value(RUNONCE_NAME);
        }
        let Ok(b) = hkcu.open_subkey(BACKUP) else { return };
        let ours: String = b.get_value("OurServer").unwrap_or_default();
        if let Ok(key) = hkcu.open_subkey_with_flags(INET, KEY_READ | KEY_WRITE) {
            let server: String = key.get_value("ProxyServer").unwrap_or_default();
            if !ours.is_empty() && server.trim() == ours {
                let _ = key.set_value("ProxyEnable", &b.get_value::<u32, _>("Enable").unwrap_or(0));
                let _ = key.set_value("ProxyServer", &b.get_value::<String, _>("Server").unwrap_or_default());
                let _ = key.set_value("ProxyOverride", &b.get_value::<String, _>("Override").unwrap_or_default());
                notify();
            }
        }
        drop(b);
        let _ = hkcu.delete_subkey_all(BACKUP);
    }

    pub fn is_elevated() -> bool {
        unsafe { IsUserAnAdmin() != 0 }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Starts this exe again with a UAC prompt. Returns false if the user
    /// declined or it failed.
    pub fn relaunch_elevated(args: &str) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let exe = wide(&exe.to_string_lossy());
        let verb = wide("runas");
        let params = wide(args);
        let r = unsafe {
            ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), params.as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
        };
        (r as isize) > 32
    }
}

#[cfg(windows)]
pub use imp::*;

/// Android and other systems: no Windows proxy or administrator rights.
#[cfg(not(windows))]
mod other {
    /// Windows kills the cores with the app through a job object; Android
    /// kills the app's whole process group itself.
    pub struct Job;
    impl Job {
        pub fn new() -> Option<Job> {
            None
        }
        pub fn assign(&self, _child: &std::process::Child) -> bool {
            false
        }
    }
    pub fn set_system_proxy(_port: u16) -> std::io::Result<()> {
        Ok(())
    }
    pub fn restore_system_proxy() {}
    pub fn is_elevated() -> bool {
        true
    }
    pub fn relaunch_elevated(_args: &str) -> bool {
        false
    }
}
#[cfg(not(windows))]
pub use other::*;
