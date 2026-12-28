//! The byte link over the socket that `BlueZ` hands over.
//!
//! Responsibilities: timeouts and the mapping of I/O errors to
//! [`TransportError`].
//!
//! Does not own: how the socket was made.
//!
//! Dependencies: `aa-platform` and `std::os::unix::net`, whose stream type
//! reads, writes and times out on any stream socket, a Bluetooth one too.
//!
//! Constraints: blocking sockets.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use aa_platform::{Transport, TransportError, TransportReader, TransportWriter};

/// Returns the link over the connected stream socket `fd`, which the link
/// owns. The socket is made blocking. It closes when both halves are dropped.
///
/// # Errors
///
/// [`TransportError::Io`] if `fd` cannot be set up; that it is a socket is
/// not checked.
///
/// Satisfies: F-13, DS-12
pub fn transport(fd: OwnedFd) -> Result<Transport, TransportError> {
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(false).map_err(map_error)?;
    let writer = stream.try_clone().map_err(map_error)?;
    Ok(Transport {
        reader: Box::new(Reader(stream)),
        writer: Box::new(Writer(writer)),
    })
}

/// Receiving half: the only user of the socket's read timeout.
struct Reader(UnixStream);

impl TransportReader for Reader {
    /// See [`TransportReader::read`].
    ///
    /// # Errors
    ///
    /// As specified by the trait.
    ///
    /// Satisfies: F-13, DS-12
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize, TransportError> {
        if buf.is_empty() {
            return Ok(0);
        }
        let start = Instant::now();
        loop {
            let left = remaining(start, timeout)?;
            self.0.set_read_timeout(Some(left)).map_err(map_error)?;
            match self.0.read(buf) {
                Ok(0) => return Err(TransportError::Closed),
                Ok(len) => return Ok(len),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(map_error(error)),
            }
        }
    }
}

/// Sending half: the only user of the socket's write timeout.
struct Writer(UnixStream);

impl TransportWriter for Writer {
    /// See [`TransportWriter::write_all`].
    ///
    /// # Errors
    ///
    /// As specified by the trait.
    ///
    /// Satisfies: F-13, DS-12
    fn write_all(&mut self, mut data: &[u8], timeout: Duration) -> Result<(), TransportError> {
        let start = Instant::now();
        while !data.is_empty() {
            let left = remaining(start, timeout)?;
            self.0.set_write_timeout(Some(left)).map_err(map_error)?;
            match self.0.write(data) {
                Ok(0) => return Err(TransportError::Closed),
                Ok(len) => data = &data[len..],
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(map_error(error)),
            }
        }
        Ok(())
    }
}

/// Returns the non-zero part of `timeout` left since `start`, or
/// [`TransportError::Timeout`] if none is left.
///
/// Satisfies: F-13, DS-12
fn remaining(start: Instant, timeout: Duration) -> Result<Duration, TransportError> {
    timeout
        .checked_sub(start.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or(TransportError::Timeout)
}

/// Maps a socket error, taking ownership. A Bluetooth link that the radio
/// gives up on reports a timeout of the connection, which is not the expiry of
/// a socket timeout (`WouldBlock`).
///
/// Satisfies: F-13, DS-12
fn map_error(error: io::Error) -> TransportError {
    match error.kind() {
        ErrorKind::WouldBlock => TransportError::Timeout,
        ErrorKind::TimedOut
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe => TransportError::Closed,
        ErrorKind::PermissionDenied => TransportError::PermissionDenied,
        _ => TransportError::Io(error),
    }
}
