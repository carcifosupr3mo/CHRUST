//! Windows Hello behind a trait (mockable). The real verifier runs on its own thread: the
//! WinRT call is awaited there so the UI thread never blocks and the Hello dialog still gets
//! the main window handle (`IUserConsentVerifierInterop`).

use std::sync::mpsc::Sender;

pub trait UserVerifier: Send + Sync {
    /// True when the device can verify the user (Hello configured).
    fn available(&self) -> bool;
    /// Asks the user to verify. `hwnd` is the main window. Blocks until answered: call it from
    /// a worker thread.
    fn verify(&self, hwnd: isize, reason: &str) -> bool;
}

/// Spawns the verification on a worker thread; the answer arrives on `tx`.
pub fn verify_async(
    v: std::sync::Arc<dyn UserVerifier>,
    hwnd: isize,
    reason: String,
    tx: Sender<bool>,
    wake: impl Fn() + Send + 'static,
) {
    std::thread::Builder::new()
        .name("hello".into())
        .spawn(move || {
            let ok = v.verify(hwnd, &reason);
            let _ = tx.send(ok);
            wake();
        })
        .ok();
}

pub struct WindowsHello;

impl UserVerifier for WindowsHello {
    fn available(&self) -> bool {
        use windows::Security::Credentials::UI::{
            UserConsentVerifier, UserConsentVerifierAvailability,
        };
        UserConsentVerifier::CheckAvailabilityAsync()
            .and_then(|op| op.join())
            .map(|a| a == UserConsentVerifierAvailability::Available)
            .unwrap_or(false)
    }

    fn verify(&self, hwnd: isize, reason: &str) -> bool {
        use windows::Security::Credentials::UI::{
            UserConsentVerificationResult, UserConsentVerifier,
        };
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
        use windows::core::{HSTRING, factory};
        let run = || -> windows::core::Result<bool> {
            let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
            // SAFETY: `hwnd` is the live main window handle supplied by the application.
            let op = unsafe {
                interop.RequestVerificationForWindowAsync::<windows_future::IAsyncOperation<UserConsentVerificationResult>>(
                    HWND(hwnd as *mut _),
                    &HSTRING::from(reason),
                )?
            };
            Ok(op.join()? == UserConsentVerificationResult::Verified)
        };
        run().unwrap_or(false)
    }
}

/// Test double.
pub struct MockVerifier {
    pub available: bool,
    pub answer: bool,
}

impl UserVerifier for MockVerifier {
    fn available(&self) -> bool {
        self.available
    }
    fn verify(&self, _hwnd: isize, _reason: &str) -> bool {
        self.answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_verify_async_delivers_answer() {
        let (tx, rx) = std::sync::mpsc::channel();
        verify_async(
            std::sync::Arc::new(MockVerifier {
                available: true,
                answer: true,
            }),
            0,
            "x".into(),
            tx,
            || {},
        );
        assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
        let m = MockVerifier {
            available: false,
            answer: false,
        };
        assert!(!m.available() && !m.verify(0, ""));
    }
}
