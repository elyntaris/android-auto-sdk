//! `aa-adapter-tcp`: the transport interface of `aa-platform` over TCP.
//!
//! Responsibilities: connecting as a TCP client, accepting a connection,
//! timeouts and the mapping of I/O errors to [`TransportError`].
//!
//! Does not own: name resolution, reconnection or protocol parsing.
//!
//! Dependencies: `aa-platform` and `std::net`.
//!
//! Constraints: blocking sockets; no `unsafe` code.

#![forbid(unsafe_code)]

use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use aa_platform::{Transport, TransportError, TransportReader, TransportWriter};

/// Pause between two looks for a waiting connection; short against the time a
/// phone takes to connect.
///
/// Satisfies: F-13, DS-12
const ACCEPT_POLL: Duration = Duration::from_millis(50);

/// Connects to `addr` and returns the link, whose halves share one socket.
/// The socket closes when both halves are dropped.
///
/// Blocks until the connection is established or refused, or `timeout`
/// passes. There is no other cancellation.
///
/// # Errors
///
/// - [`TransportError::Timeout`]: no connection in time, or `timeout` is zero.
/// - [`TransportError::PermissionDenied`]: the platform forbids the
///   connection.
/// - [`TransportError::Closed`]: the peer reset the connection while it was
///   being set up.
/// - [`TransportError::Io`]: any other failure, such as a refused connection.
///
/// # Thread safety
///
/// Safe to call from any thread. The halves are `Send` and can read and write
/// at the same time.
///
/// # Examples
///
/// ```
/// use std::net::{Ipv4Addr, TcpListener};
/// use std::time::Duration;
///
/// let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
/// let timeout = Duration::from_secs(1);
///
/// let mut link = aa_adapter_tcp::connect(listener.local_addr()?, timeout)?;
/// link.writer.write_all(b"hello", timeout)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Satisfies: F-02, DS-03
pub fn connect(addr: SocketAddr, timeout: Duration) -> Result<Transport, TransportError> {
    // std rejects a zero timeout as invalid input.
    if timeout.is_zero() {
        return Err(TransportError::Timeout);
    }
    link(open(addr, timeout)?)
}

/// A socket that waits for connections, made by [`listen`].
///
/// Satisfies: F-13, DS-12
#[derive(Debug)]
pub struct Listener(TcpListener);

/// Listens on `addr`; port 0 takes a free one. Does not block.
///
/// # Errors
///
/// [`TransportError::PermissionDenied`] if the platform forbids it, or
/// [`TransportError::Io`] for any other failure, such as an address that no
/// interface has or a port in use.
///
/// Satisfies: F-13, DS-12
pub fn listen(addr: SocketAddr) -> Result<Listener, TransportError> {
    let listener = TcpListener::bind(addr).map_err(map_error)?;
    // std has no accept with a timeout, so `accept` polls.
    listener.set_nonblocking(true).map_err(map_error)?;
    Ok(Listener(listener))
}

impl Listener {
    /// Returns the address listened on, with the port that was taken.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] if the platform cannot tell it.
    ///
    /// Satisfies: F-13, DS-12
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        self.0.local_addr().map_err(map_error)
    }

    /// Returns the next connection, as [`connect`] returns one. Blocks until
    /// one arrives or `timeout` passes; there is no other cancellation. Any
    /// peer that reaches the address is accepted. A zero `timeout` takes a
    /// connection that already waits.
    ///
    /// # Errors
    ///
    /// [`TransportError::Timeout`] if none arrived in time,
    /// [`TransportError::Closed`] if the peer gave the connection up, or as
    /// [`listen`]. The listener stays usable.
    ///
    /// Satisfies: F-13, DS-12
    pub fn accept(&self, timeout: Duration) -> Result<Transport, TransportError> {
        let start = Instant::now();
        loop {
            match self.0.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).map_err(map_error)?;
                    stream.set_nodelay(true).map_err(map_error)?;
                    return link(stream);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(remaining(start, timeout)?.min(ACCEPT_POLL));
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(map_error(error)),
            }
        }
    }
}

/// Returns the link over `stream`, which its halves share.
///
/// # Errors
///
/// [`TransportError::Io`] if the platform cannot duplicate the handle.
///
/// Satisfies: F-02, DS-03
fn link(stream: TcpStream) -> Result<Transport, TransportError> {
    // Both handles refer to one socket. The read and write timeouts are
    // separate socket options, so the halves do not disturb each other.
    let writer = stream.try_clone().map_err(map_error)?;
    Ok(Transport {
        reader: Box::new(Reader(stream)),
        writer: Box::new(Writer(writer)),
    })
}

/// Returns a connected socket that sends each write at once. Frames are small
/// and timely, such as touches, and the kernel would otherwise hold one back
/// until the peer acknowledges the one before it.
///
/// # Errors
///
/// As [`connect`].
fn open(addr: SocketAddr, timeout: Duration) -> Result<TcpStream, TransportError> {
    let stream = TcpStream::connect_timeout(&addr, timeout).map_err(map_error)?;
    stream.set_nodelay(true).map_err(map_error)?;
    Ok(stream)
}

/// Receiving half: the only user of the socket's read timeout.
struct Reader(TcpStream);

impl TransportReader for Reader {
    /// See [`TransportReader::read`].
    ///
    /// # Errors
    ///
    /// As specified by the trait.
    ///
    /// Satisfies: F-02, DS-03
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize, TransportError> {
        if buf.is_empty() {
            return Ok(0);
        }
        let start = Instant::now();
        loop {
            let left = remaining(start, timeout)?;
            self.0.set_read_timeout(Some(left)).map_err(map_error)?;
            match self.0.read(buf) {
                // End of stream: the peer closed its side.
                Ok(0) => return Err(TransportError::Closed),
                Ok(len) => return Ok(len),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(map_stream_error(error)),
            }
        }
    }
}

/// Sending half: the only user of the socket's write timeout.
struct Writer(TcpStream);

impl TransportWriter for Writer {
    /// See [`TransportWriter::write_all`].
    ///
    /// # Errors
    ///
    /// As specified by the trait.
    ///
    /// Satisfies: F-02, DS-03
    fn write_all(&mut self, mut data: &[u8], timeout: Duration) -> Result<(), TransportError> {
        let start = Instant::now();
        // Not `Write::write_all`: the socket timeout applies to each system
        // call, so it must shrink as the deadline gets closer.
        while !data.is_empty() {
            let left = remaining(start, timeout)?;
            self.0.set_write_timeout(Some(left)).map_err(map_error)?;
            match self.0.write(data) {
                Ok(0) => return Err(TransportError::Closed),
                Ok(len) => data = &data[len..],
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(map_stream_error(error)),
            }
        }
        Ok(())
    }
}

/// Returns the non-zero part of `timeout` left since `start`, or
/// [`TransportError::Timeout`] if none is left. Subtracting, instead of adding
/// to `start`, cannot overflow.
fn remaining(start: Instant, timeout: Duration) -> Result<Duration, TransportError> {
    timeout
        .checked_sub(start.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or(TransportError::Timeout)
}

/// Maps an error of connecting or setting up the socket, taking ownership.
fn map_error(error: io::Error) -> TransportError {
    match error.kind() {
        // Unix reports an expired socket timeout as `WouldBlock`.
        ErrorKind::WouldBlock | ErrorKind::TimedOut => TransportError::Timeout,
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
            TransportError::Closed
        }
        ErrorKind::PermissionDenied => TransportError::PermissionDenied,
        _ => TransportError::Io(error),
    }
}

/// Maps an error of a read or write on a connected socket, taking ownership.
fn map_stream_error(error: io::Error) -> TransportError {
    match error.kind() {
        // ETIMEDOUT: the kernel gave up on the peer, so the link is dead. An
        // expired socket timeout is `WouldBlock` on Unix, not this.
        ErrorKind::TimedOut => TransportError::Closed,
        _ => map_error(error),
    }
}

#[cfg(test)]
mod tests {
    //! Unit tests of the error mapping and the socket options; a dead link
    //! cannot be produced on loopback.

    use std::net::{Ipv4Addr, TcpListener};

    use super::*;

    /// On a connected socket, a kernel timeout is a dead link, while an
    /// expired socket timeout is not; while connecting, both are timeouts.
    ///
    /// Test case: TC-033
    /// Verifies: F-02
    #[test]
    fn kernel_timeout_on_a_stream_is_closed() {
        let stream = |kind: ErrorKind| map_stream_error(kind.into());

        assert!(matches!(
            stream(ErrorKind::TimedOut),
            TransportError::Closed
        ));
        assert!(matches!(
            stream(ErrorKind::WouldBlock),
            TransportError::Timeout
        ));
        assert!(matches!(
            stream(ErrorKind::BrokenPipe),
            TransportError::Closed
        ));
        let connecting = map_error(ErrorKind::TimedOut.into());
        assert!(matches!(connecting, TransportError::Timeout));
    }

    /// The socket does not hold small writes back.
    ///
    /// Test case: TC-293
    /// Verifies: F-02
    #[test]
    fn writes_are_not_delayed() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let address = listener.local_addr().expect("address");
        let stream = open(address, Duration::from_secs(10)).expect("connect");
        assert!(stream.nodelay().expect("option"));
    }
}
