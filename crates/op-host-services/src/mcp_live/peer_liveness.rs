//! Is the client still there?
//!
//! A request that waited for a document's turn may outlive its client: the
//! client timed out, closed the socket and (usually) sent the same call again.
//! Running the abandoned copy would do the work twice and, for a write without
//! an `operationId`, apply it minutes late. The connection checks this before a
//! queued request starts, and while it waits.
//!
//! The check is a one-byte `MSG_PEEK` with `MSG_DONTWAIT` on the socket: it
//! consumes nothing and does not change the socket's blocking mode (which the
//! response write relies on).

/// Whether the peer of a connection is still connected.
pub(super) trait PeerLiveness: Sync {
    fn peer_open(&self) -> bool;
}

/// A connection that cannot tell (an in-memory stream): always open.
pub(super) struct AlwaysOpen;

impl PeerLiveness for AlwaysOpen {
    fn peer_open(&self) -> bool {
        true
    }
}

/// The real socket, by file descriptor. Valid only while the stream it was
/// taken from is alive, which the connection thread guarantees by owning both.
#[cfg(unix)]
pub(super) struct SocketPeer(std::os::unix::io::RawFd);

#[cfg(unix)]
impl SocketPeer {
    pub(super) fn of(stream: &std::net::TcpStream) -> Self {
        use std::os::unix::io::AsRawFd;
        Self(stream.as_raw_fd())
    }
}

#[cfg(unix)]
impl PeerLiveness for SocketPeer {
    fn peer_open(&self) -> bool {
        let mut byte = 0u8;
        // SAFETY: `byte` is a valid one-byte buffer for the duration of the
        // call, and `recv` with MSG_PEEK reads nothing out of the socket.
        let received = unsafe {
            libc::recv(
                self.0,
                (&mut byte as *mut u8).cast(),
                1,
                libc::MSG_PEEK | libc::MSG_DONTWAIT,
            )
        };
        if received > 0 {
            return true;
        }
        if received == 0 {
            // End of stream: the client closed its side.
            return false;
        }
        match std::io::Error::last_os_error().kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted => true,
            // A reset, a broken pipe or anything else fatal: gone.
            _ => false,
        }
    }
}

/// Non-unix hosts cannot peek the same way: treat the client as present.
#[cfg(not(unix))]
pub(super) struct SocketPeer;

#[cfg(not(unix))]
impl SocketPeer {
    pub(super) fn of(_stream: &std::net::TcpStream) -> Self {
        Self
    }
}

#[cfg(not(unix))]
impl PeerLiveness for SocketPeer {
    fn peer_open(&self) -> bool {
        true
    }
}
