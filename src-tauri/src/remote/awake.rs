//! Keeps the PC from going to sleep while a phone is using the remote.
//!
//! On Windows this is a named power request, the same mechanism a video player
//! uses: Windows lists it in `powercfg /requests` under SYSTEM with our
//! reason string, and drops it on its own if BRUTAL exits. It only blocks
//! idle sleep. The screen still turns off, and closing a laptop lid or
//! picking Sleep from the Start menu still works. Elsewhere it is a no-op.

/// A power request, held while `set(true)`. Released on drop.
pub struct PowerRequest {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    /// Kept alive for as long as the request exists.
    #[cfg(windows)]
    _reason: Vec<u16>,
    held: bool,
}

// The handle is a process-wide kernel handle: any thread may use or close it.
#[cfg(windows)]
unsafe impl Send for PowerRequest {}

impl PowerRequest {
    /// None if Windows refused to create the request (or off Windows).
    #[cfg(windows)]
    pub fn new(reason: &str) -> Option<PowerRequest> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Power::PowerCreateRequest;
        use windows_sys::Win32::System::Threading::{
            POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
        };
        let mut wide: Vec<u16> = reason.encode_utf16().chain(Some(0)).collect();
        let ctx = REASON_CONTEXT {
            Version: 0, // POWER_REQUEST_CONTEXT_VERSION
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: wide.as_mut_ptr() },
        };
        // SAFETY: ctx and the string it points at outlive the call.
        let handle = unsafe { PowerCreateRequest(&ctx) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        Some(PowerRequest { handle, _reason: wide, held: false })
    }

    #[cfg(not(windows))]
    pub fn new(_reason: &str) -> Option<PowerRequest> {
        None
    }

    /// Hold (true) or release (false) the request. Returns whether it is held.
    pub fn set(&mut self, on: bool) -> bool {
        if on != self.held && self.apply(on) {
            self.held = on;
        }
        self.held
    }

    #[cfg(windows)]
    fn apply(&self, on: bool) -> bool {
        use windows_sys::Win32::System::Power::{
            PowerClearRequest, PowerRequestSystemRequired, PowerSetRequest,
        };
        // SAFETY: self.handle came from PowerCreateRequest and is still open.
        let ok = unsafe {
            if on {
                PowerSetRequest(self.handle, PowerRequestSystemRequired)
            } else {
                PowerClearRequest(self.handle, PowerRequestSystemRequired)
            }
        };
        ok != 0
    }

    #[cfg(not(windows))]
    fn apply(&self, _on: bool) -> bool {
        false
    }
}

impl Drop for PowerRequest {
    fn drop(&mut self) {
        self.set(false);
        #[cfg(windows)]
        // SAFETY: the handle is ours and closed exactly once, here.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn holds_and_releases_a_power_request() {
        let mut req = PowerRequest::new("BRUTAL test").expect("power request");
        assert!(req.set(true));
        assert!(req.set(true), "holding twice is fine");
        assert!(!req.set(false));
        assert!(req.set(true));
        drop(req); // releases and closes without panicking
    }
}
