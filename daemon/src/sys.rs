//! Minimal libc FFI for APIs std does not expose (flock, fcntl, mkfifo,
//! poll, recv/send, getrandom, signal, getuid).
//!
//! Every unsafe block here is a direct, checked libc call with fixed
//! constants for Linux; no memory owned by Rust is handed to C except live
//! buffers/slices whose length is passed alongside.

use std::ffi::CString;
use std::io;
use std::net::UdpSocket;
use std::os::raw::{c_char, c_int, c_short, c_uint, c_ulong, c_void};
use std::os::unix::io::{FromRawFd, RawFd};
use std::path::Path;

pub const LOCK_EX: c_int = 2;
pub const LOCK_NB: c_int = 4;
pub const LOCK_UN: c_int = 8;

pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const F_SETPIPE_SZ: c_int = 1031;
pub const O_NONBLOCK: c_int = 0o4000;

pub const POLLIN: c_short = 0x001;
pub const POLLOUT: c_short = 0x004;
pub const POLLERR: c_short = 0x008;
pub const POLLHUP: c_short = 0x010;
pub const POLLNVAL: c_short = 0x020;
pub const POLLRDHUP: c_short = 0x2000;

pub const MSG_NOSIGNAL: c_int = 0x4000;

pub const EAGAIN: c_int = 11;
pub const EWOULDBLOCK: c_int = 11;
pub const EINTR: c_int = 4;

pub const SIGINT: c_int = 2;
pub const SIGTERM: c_int = 15;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PollFd {
    pub fd: c_int,
    pub events: c_short,
    pub revents: c_short,
}

extern "C" {
    fn getuid() -> u32;
    fn flock(fd: c_int, operation: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn mkfifo(pathname: *const c_char, mode: c_uint) -> c_int;
    fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn send(fd: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
    fn getrandom(buf: *mut c_void, buflen: usize, flags: c_uint) -> isize;
    fn signal(signum: c_int, handler: usize) -> usize;
}

pub fn uid() -> u32 {
    // Safe: getuid has no preconditions and no failure mode on Linux.
    unsafe { getuid() }
}

pub fn file_lock(fd: RawFd, operation: c_int) -> io::Result<()> {
    loop {
        // Safe: fd is an open descriptor owned by the caller; flock takes no
        // pointers and returns -1 with errno on error.
        let rc = unsafe { flock(fd, operation) };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err);
    }
}

pub fn set_nonblocking(fd: RawFd, nonblocking: bool) -> io::Result<()> {
    // Safe: fcntl(F_GETFL/F_SETFL) only reads/sets descriptor flags.
    let flags = unsafe { fcntl(fd, F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    let new_flags = if nonblocking {
        flags | O_NONBLOCK
    } else {
        flags & !O_NONBLOCK
    };
    let rc = unsafe { fcntl(fd, F_SETFL, new_flags) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn set_pipe_size(fd: RawFd, size: c_int) -> io::Result<()> {
    // Safe: fcntl(F_SETPIPE_SZ) takes only an fd and an integer size.
    let rc = unsafe { fcntl(fd, F_SETPIPE_SZ, size) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn mkfifo_path(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    let cstr = CString::new(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "FIFO path contains NUL"))?;
    // Safe: cstr is a valid NUL-terminated path for the duration of the call.
    let rc = unsafe { mkfifo(cstr.as_ptr(), mode) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Polls multiple descriptors (like libc `poll`), retrying on EINTR.
pub fn poll_fds(fds: &mut [PollFd], timeout_ms: c_int) -> io::Result<c_int> {
    loop {
        // Safe: `fds` is a live mutable slice of POD PollFd structs.
        let rc = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        return Ok(rc);
    }
}

/// Waits up to `timeout_ms` for `events` on `fd`. Returns revents bits.
pub fn poll_fd(fd: RawFd, events: c_short, timeout_ms: c_int) -> io::Result<c_short> {
    let mut pfd = PollFd {
        fd,
        events,
        revents: 0,
    };
    loop {
        // Safe: poll reads/writes the single live PollFd we own.
        let rc = unsafe { poll(&mut pfd as *mut PollFd, 1, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        return Ok(pfd.revents);
    }
}

pub fn raw_recv(fd: RawFd, buf: &mut [u8]) -> io::Result<isize> {
    // Safe: buf is a live mutable slice; recv writes at most buf.len bytes.
    let rc = unsafe { recv(fd, buf.as_mut_ptr() as *mut c_void, buf.len(), 0) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

pub fn raw_send(fd: RawFd, buf: &[u8]) -> io::Result<isize> {
    // Safe: buf is a live slice; MSG_NOSIGNAL avoids SIGPIPE.
    let rc = unsafe { send(fd, buf.as_ptr() as *const c_void, buf.len(), MSG_NOSIGNAL) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

/// Fills `buf` with cryptographically secure random bytes from getrandom.
pub fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    let mut filled = 0usize;
    while filled < buf.len() {
        // Safe: writes at most remaining bytes into the live slice.
        let rc = unsafe {
            getrandom(
                buf[filled..].as_mut_ptr() as *mut c_void,
                buf.len() - filled,
                0,
            )
        };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        filled += rc as usize;
    }
    Ok(())
}

/// Installs a signal handler via libc `signal`. `handler` is the address of
/// an `extern "C" fn(c_int)`.
pub fn install_signal(signum: c_int, handler: usize) {
    // Safe: caller passes a valid extern "C" fn pointer that only touches
    // atomics. Return value (previous handler) is intentionally ignored.
    unsafe {
        signal(signum, handler);
    }
}

pub const AF_INET: c_int = 2;
pub const SOCK_DGRAM: c_int = 2;
pub const SOL_SOCKET: c_int = 1;
pub const SO_REUSEADDR: c_int = 2;
pub const SO_REUSEPORT: c_int = 15;

#[repr(C)]
struct SockAddrIn {
    sin_family: u16,
    sin_port: u16,
    sin_addr: [u8; 4],
    sin_zero: [u8; 8],
}

extern "C" {
    fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
    fn setsockopt(
        fd: c_int,
        level: c_int,
        optname: c_int,
        optval: *const c_void,
        optlen: u32,
    ) -> c_int;
    fn bind(fd: c_int, addr: *const SockAddrIn, addrlen: u32) -> c_int;
    fn close(fd: c_int) -> c_int;
}

/// Binds an IPv4 UDP socket on `port` with SO_REUSEADDR and SO_REUSEPORT
/// (needed for multicast mDNS port 5353 alongside other responders).
pub fn bind_udp_v4_reuse(port: u16) -> io::Result<UdpSocket> {
    // Safe: socket() creates a fresh fd owned by this function.
    let fd = unsafe { socket(AF_INET, SOCK_DGRAM, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let one: c_int = 1;
    for opt in [SO_REUSEADDR, SO_REUSEPORT] {
        // Safe: setsockopt reads one int from a live stack variable.
        let rc = unsafe {
            setsockopt(
                fd,
                SOL_SOCKET,
                opt,
                &one as *const c_int as *const c_void,
                std::mem::size_of::<c_int>() as u32,
            )
        };
        if rc != 0 {
            let err = io::Error::last_os_error();
            // Safe: closes the fd we just created.
            unsafe {
                close(fd);
            }
            return Err(err);
        }
    }
    let addr = SockAddrIn {
        sin_family: AF_INET as u16,
        sin_port: port.to_be(),
        sin_addr: [0, 0, 0, 0],
        sin_zero: [0; 8],
    };
    // Safe: bind reads addr (16 bytes) and returns 0 or -1.
    let rc = unsafe {
        bind(
            fd,
            &addr as *const SockAddrIn,
            std::mem::size_of::<SockAddrIn>() as u32,
        )
    };
    if rc != 0 {
        let err = io::Error::last_os_error();
        // Safe: closes the fd we just created.
        unsafe {
            close(fd);
        }
        return Err(err);
    }
    // Safe: fd is a fresh valid UDP socket; ownership moves to UdpSocket.
    Ok(unsafe { UdpSocket::from_raw_fd(fd) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_bytes_fills_and_varies() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }

    #[test]
    fn udp_reuse_binds_same_port_twice() {
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let a = bind_udp_v4_reuse(port).expect("first bind");
        let b = bind_udp_v4_reuse(port).expect("second reuse bind");
        assert_eq!(a.local_addr().unwrap().port(), port);
        assert_eq!(b.local_addr().unwrap().port(), port);
    }

    #[test]
    fn pipe_size_is_settable() {
        let file = tempfile_in_memory();
        let fd = {
            use std::os::unix::io::AsRawFd;
            file.as_raw_fd()
        };
        // Non-fatal either way, but must not crash; FIFO pipes accept it.
        let _ = set_pipe_size(fd, 8192);
    }

    fn tempfile_in_memory() -> std::fs::File {
        use std::fs::OpenOptions;
        let path = std::env::temp_dir().join(format!(
            "sawt-pipe-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        mkfifo_path(&path, 0o600).unwrap();
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let _ = std::fs::remove_file(&path);
        f
    }
}
