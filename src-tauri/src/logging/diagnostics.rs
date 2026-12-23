#![cfg_attr(not(windows), allow(dead_code))]

/// Critical diagnostics fallback that does not depend on the tracing subscriber.
pub fn critical(message: &str) {
    emit_debug_string(message);
}

#[cfg(windows)]
fn emit_debug_string(message: &str) {
    use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;

    let wide: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        OutputDebugStringW(wide.as_ptr());
    }
}

#[cfg(not(windows))]
fn emit_debug_string(message: &str) {
    eprintln!("EasyGit: {message}");
}
