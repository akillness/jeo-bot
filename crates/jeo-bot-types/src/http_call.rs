//! One place that sends an HTTP request without letting the HTTP library panic.

use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Runs `send` and turns a panic inside it into a transport error.
///
/// `ureq` 2 reads a short answer at once and then puts the connection back into its pool. If that
/// fails, it panics (`failed to read exact buffer length from stream`). macOS lets it fail when the
/// server has reset the connection, as a server does that closes without reading the whole request.
/// Such a server must cost one request, not the thread that serves the owner.
pub fn http_call<T, E: From<io::Error>>(send: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    catch_unwind(AssertUnwindSafe(send)).unwrap_or_else(|_| {
        Err(E::from(io::Error::new(
            io::ErrorKind::ConnectionReset,
            "the server closed the connection too early",
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_an_error_and_results_pass_through() {
        assert_eq!(http_call::<_, io::Error>(|| Ok(7)).unwrap(), 7);
        let refused = http_call::<(), io::Error>(|| Err(io::ErrorKind::ConnectionRefused.into()));
        assert_eq!(
            refused.unwrap_err().kind(),
            io::ErrorKind::ConnectionRefused
        );
        let broken = http_call::<(), io::Error>(|| panic!("inside the library"));
        assert_eq!(broken.unwrap_err().kind(), io::ErrorKind::ConnectionReset);
    }
}
