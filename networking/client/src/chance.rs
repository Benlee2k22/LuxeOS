//! Random numbers for the encryption. The libraries call this function, because
//! `.cargo/config.toml` tells them to.

use getrandom::Error;

/// # Safety
///
/// `into` must point to `length` bytes that can be written.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(into: *mut u8, length: usize) -> Result<(), Error> {
    let mut done = 0;
    while done < length {
        let mut piece = [0; 64];
        let count = (length - done).min(piece.len());
        luxe_sdk::system::random(&mut piece[..count]).map_err(|_| Error::UNSUPPORTED)?;
        // SAFETY: guaranteed by the caller, and `count` never leads beyond the end.
        unsafe { into.add(done).copy_from_nonoverlapping(piece.as_ptr(), count) };
        done += count;
    }
    Ok(())
}
