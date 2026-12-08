//! Singleplayer: the game client hosts the world itself, so the shroudlink core can run
//! inside `enshrouded.exe`. If `shroudlink_core.dll` lies next to the game, the addon
//! loads it as soon as the game code is decrypted; the core then hooks the client's copy
//! of the server functions and loads `shroudlink_mods/` like a dedicated server does.
//! Without the file nothing changes: the addon only talks to servers.

use std::os::windows::ffi::OsStrExt;

use chestsort_common::log;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

/// The core's file name next to `enshrouded.exe` (the same DLL a server installs as
/// `steam_api64.dll`; under this name it does not act as a Steam proxy).
pub const CORE_FILE: &str = "shroudlink_core.dll";

/// Loads the core once per process, if it is installed.
pub fn load_core() {
    let path = chestsort_common::game_dir().join(CORE_FILE);
    if !path.exists() {
        return;
    }
    // a hot-reloaded addon copy must not load the core a second time
    if std::env::var_os("SHROUDLINK_CORE_LOADED").is_some() {
        return;
    }
    std::env::set_var("SHROUDLINK_CORE_LOADED", "1");
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        log!("singleplayer: could not load {} (error {})", path.display(), std::io::Error::last_os_error());
    } else {
        log!("singleplayer: loaded the shroudlink core from {}", path.display());
    }
}

/// The core's module handle (0: not loaded).
pub fn core_module() -> usize {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let name: Vec<u16> = CORE_FILE.encode_utf16().chain(Some(0)).collect();
    unsafe { GetModuleHandleW(name.as_ptr()) as usize }
}

/// Calls an export of the core (None without a core or the export). `name` ends in a NUL.
pub fn core_export<T>(name: &[u8]) -> Option<T> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let module = core_module();
    if module == 0 {
        return None;
    }
    unsafe { GetProcAddress(module as _, name.as_ptr()).map(|f| std::mem::transmute::<_, extern "C" fn() -> T>(f)()) }
}

/// How long hooks wait for the core to place its own.
const CORE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Runs `f` once the core has placed its hooks (at once without a core). The core scans
/// the game's code on its own thread and hooks some functions the addon hooks too: if the
/// addon came first, the core would find our jump instead of the game's code and switch
/// that feature off. Addresses are found before the core loads; hooks go on afterwards.
pub fn after_core(what: &'static str, f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        if core_module() != 0 {
            let start = std::time::Instant::now();
            let ready = || core_export::<bool>(b"shroudlink_core_ready\0").unwrap_or(false);
            while !ready() && start.elapsed() < CORE_WAIT {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if !ready() {
                log!("{what}: the core did not report its hooks; hooking anyway");
            }
        }
        f();
    });
}

