//! Minimal platform FFI for APIs std does not expose (flock, fcntl, mkfifo,
//! poll/WSAPoll, recv/send, getrandom/BCryptGenRandom, signals, getuid).
//!
//! Every unsafe block here is a direct, checked system call with fixed
//! constants for the target platform; no memory owned by Rust is handed to C
//! except live buffers/slices whose length is passed alongside.

use std::io;
use std::net::{TcpStream, UdpSocket};
use std::os::raw::{c_int, c_short};

#[cfg(unix)]
use std::ffi::CString;
#[cfg(unix)]
use std::os::raw::{c_char, c_uint, c_ulong, c_void};
#[cfg(unix)]
use std::os::unix::io::FromRawFd;
#[cfg(unix)]
use std::path::Path;

#[cfg(windows)]
use std::os::raw::{c_char, c_ulong, c_void};
#[cfg(windows)]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(windows)]
use std::sync::Once;

#[cfg(unix)]
pub const LOCK_EX: c_int = 2;
#[cfg(unix)]
pub const LOCK_NB: c_int = 4;
#[cfg(unix)]
pub const LOCK_UN: c_int = 8;

#[cfg(unix)]
pub const F_GETFL: c_int = 3;
#[cfg(unix)]
pub const F_SETFL: c_int = 4;
#[cfg(unix)]
pub const F_SETPIPE_SZ: c_int = 1031;
#[cfg(unix)]
pub const O_NONBLOCK: c_int = 0o4000;

pub const POLLIN: c_short = 0x001;
pub const POLLOUT: c_short = 0x004;
pub const POLLERR: c_short = 0x008;
pub const POLLHUP: c_short = 0x010;
pub const POLLNVAL: c_short = 0x020;
pub const POLLRDHUP: c_short = 0x2000;

#[cfg(unix)]
pub const MSG_NOSIGNAL: c_int = 0x4000;

#[cfg(unix)]
pub const EAGAIN: c_int = 11;
#[cfg(unix)]
pub const EWOULDBLOCK: c_int = 11;
#[cfg(unix)]
pub const EINTR: c_int = 4;

#[cfg(windows)]
pub const ERROR_LOCK_VIOLATION: c_int = 33;

pub const SIGINT: c_int = 2;
pub const SIGTERM: c_int = 15;

#[cfg(unix)]
pub type SocketFd = c_int;
#[cfg(windows)]
pub type SocketFd = usize;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PollFd {
    pub fd: SocketFd,
    pub events: c_short,
    pub revents: c_short,
}

// ---------------------------------------------------------------------------
// Unix implementation
// ---------------------------------------------------------------------------

#[cfg(unix)]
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

#[cfg(unix)]
pub fn uid() -> u32 {
    // Safe: getuid has no preconditions and no failure mode on Linux.
    unsafe { getuid() }
}

#[cfg(unix)]
pub fn file_lock(fd: SocketFd, operation: c_int) -> io::Result<()> {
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

#[cfg(unix)]
pub fn set_nonblocking(fd: SocketFd, nonblocking: bool) -> io::Result<()> {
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

#[cfg(unix)]
pub fn set_pipe_size(fd: SocketFd, size: c_int) -> io::Result<()> {
    // Safe: fcntl(F_SETPIPE_SZ) takes only an fd and an integer size.
    let rc = unsafe { fcntl(fd, F_SETPIPE_SZ, size) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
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
#[cfg(unix)]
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
#[cfg(unix)]
pub fn poll_fd(fd: SocketFd, events: c_short, timeout_ms: c_int) -> io::Result<c_short> {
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

#[cfg(unix)]
#[allow(dead_code)]
pub fn raw_recv(fd: SocketFd, buf: &mut [u8]) -> io::Result<isize> {
    // Safe: buf is a live mutable slice; recv writes at most buf.len bytes.
    let rc = unsafe { recv(fd, buf.as_mut_ptr() as *mut c_void, buf.len(), 0) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

#[cfg(unix)]
#[allow(dead_code)]
pub fn raw_send(fd: SocketFd, buf: &[u8]) -> io::Result<isize> {
    // Safe: buf is a live slice; MSG_NOSIGNAL avoids SIGPIPE.
    let rc = unsafe { send(fd, buf.as_ptr() as *const c_void, buf.len(), MSG_NOSIGNAL) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

/// Fills `buf` with cryptographically secure random bytes from getrandom.
#[cfg(unix)]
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
#[cfg(unix)]
pub fn install_signal(signum: c_int, handler: usize) {
    // Safe: caller passes a valid extern "C" fn pointer that only touches
    // atomics. Return value (previous handler) is intentionally ignored.
    unsafe {
        signal(signum, handler);
    }
}

#[cfg(unix)]
pub const AF_INET: c_int = 2;
#[cfg(unix)]
pub const SOCK_DGRAM: c_int = 2;
#[cfg(unix)]
pub const SOL_SOCKET: c_int = 1;
#[cfg(unix)]
pub const SO_REUSEADDR: c_int = 2;
#[cfg(unix)]
pub const SO_REUSEPORT: c_int = 15;

#[cfg(unix)]
#[repr(C)]
struct SockAddrIn {
    sin_family: u16,
    sin_port: u16,
    sin_addr: [u8; 4],
    sin_zero: [u8; 8],
}

#[cfg(unix)]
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
#[cfg(unix)]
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

/// Reports whether the peer has closed `stream` (readable EOF or hangup).
/// On Unix this is a single non-blocking poll of hangup/read-close events.
#[cfg(unix)]
pub fn peer_closed(fd: SocketFd, _stream: &TcpStream) -> bool {
    wait_peer_closed(fd, _stream, 0).unwrap_or(true)
}

/// Waits up to `timeout_ms` for `stream`'s peer to close. Returns Ok(false)
/// on timeout or when only unread data is pending.
#[cfg(unix)]
pub fn wait_peer_closed(fd: SocketFd, _stream: &TcpStream, timeout_ms: c_int) -> io::Result<bool> {
    let rev = poll_fd(fd, POLLRDHUP | POLLHUP | POLLERR | POLLNVAL, timeout_ms)?;
    Ok(rev & (POLLRDHUP | POLLHUP | POLLERR | POLLNVAL) != 0)
}

// ---------------------------------------------------------------------------
// Windows implementation
// ---------------------------------------------------------------------------

#[cfg(windows)]
const INVALID_SOCKET: usize = usize::MAX;
#[cfg(windows)]
const WSAEINTR: c_int = 10004;
#[cfg(windows)]
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
#[cfg(windows)]
const WSA_AF_INET: c_int = 2;
#[cfg(windows)]
const WSA_SOCK_DGRAM: c_int = 2;
#[cfg(windows)]
const WSA_IPPROTO_UDP: c_int = 17;
#[cfg(windows)]
const WSA_SOL_SOCKET: c_int = 0xffff;
#[cfg(windows)]
const WSA_SO_REUSEADDR: c_int = 4;

#[cfg(windows)]
const WSA_POLLERR: c_short = 0x0001;
#[cfg(windows)]
const WSA_POLLHUP: c_short = 0x0002;
#[cfg(windows)]
const WSA_POLLNVAL: c_short = 0x0004;
#[cfg(windows)]
const WSA_POLLWRNORM: c_short = 0x0010;
#[cfg(windows)]
const WSA_POLLRDNORM: c_short = 0x0100;
#[cfg(windows)]
const WSA_POLLRDBAND: c_short = 0x0200;

#[cfg(windows)]
const CTRL_C_EVENT: u32 = 0;
#[cfg(windows)]
const CTRL_BREAK_EVENT: u32 = 1;
#[cfg(windows)]
const CTRL_CLOSE_EVENT: u32 = 2;
#[cfg(windows)]
const CTRL_LOGOFF_EVENT: u32 = 5;
#[cfg(windows)]
const CTRL_SHUTDOWN_EVENT: u32 = 6;

#[cfg(windows)]
#[repr(C, align(8))]
struct WsaData {
    data: [u8; 512],
}

#[cfg(windows)]
#[repr(C)]
struct WsaPollFd {
    fd: usize,
    events: c_short,
    revents: c_short,
}

#[cfg(windows)]
#[repr(C)]
struct WsaSockAddrIn {
    sin_family: u16,
    sin_port: u16,
    sin_addr: [u8; 4],
    sin_zero: [u8; 8],
}

#[cfg(windows)]
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    h_event: *mut c_void,
}

#[cfg(windows)]
extern "system" {
    fn WSAStartup(w_version_requested: u16, wsa_data: *mut WsaData) -> c_int;
    fn socket(domain: c_int, ty: c_int, protocol: c_int) -> usize;
    fn setsockopt(
        fd: usize,
        level: c_int,
        optname: c_int,
        optval: *const c_char,
        optlen: c_int,
    ) -> c_int;
    fn bind(fd: usize, addr: *const WsaSockAddrIn, addrlen: c_int) -> c_int;
    fn closesocket(fd: usize) -> c_int;
    fn WSAGetLastError() -> c_int;
    fn WSAPoll(fd_array: *mut WsaPollFd, fds: c_ulong, timeout: c_int) -> c_int;
    fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, len: u32, flags: u32) -> c_int;
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
    fn LockFileEx(
        file: *mut c_void,
        flags: u32,
        reserved: u32,
        bytes_low: u32,
        bytes_high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn UnlockFileEx(
        file: *mut c_void,
        reserved: u32,
        bytes_low: u32,
        bytes_high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetLastError() -> u32;
}

#[cfg(windows)]
fn wsa_last_error() -> io::Error {
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

/// Initializes Winsock 2.2 exactly once for this process.
#[cfg(windows)]
pub fn ensure_winsock() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let mut data: WsaData = unsafe { std::mem::zeroed() };
        // Safe: WSAStartup writes into the live, sufficiently sized buffer.
        let _ = unsafe { WSAStartup(0x0202, &mut data) };
    });
}

/// Fills `buf` with cryptographically secure random bytes from the OS.
#[cfg(windows)]
pub fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    let mut filled = 0usize;
    while filled < buf.len() {
        let remaining = buf.len() - filled;
        let chunk = remaining.min(u32::MAX as usize);
        // Safe: BCryptGenRandom writes exactly `chunk` bytes into the live
        // slice tail and uses the system-preferred RNG (NULL algorithm).
        let rc = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf[filled..].as_mut_ptr(),
                chunk as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if rc < 0 {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("BCryptGenRandom failed: 0x{:08x}", rc as u32),
            ));
        }
        filled += chunk;
    }
    Ok(())
}

#[cfg(windows)]
static SIGNAL_HANDLER: AtomicUsize = AtomicUsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> i32 {
    match ctrl_type {
        CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT
        | CTRL_SHUTDOWN_EVENT => {
            let handler = SIGNAL_HANDLER.load(Ordering::SeqCst);
            if handler != 0 {
                // Safe: install_signal stores the address of an extern "C"
                // fn(c_int) that only touches atomics.
                let f: extern "C" fn(c_int) = std::mem::transmute(handler);
                let signum = if ctrl_type == CTRL_C_EVENT || ctrl_type == CTRL_BREAK_EVENT {
                    SIGINT
                } else {
                    SIGTERM
                };
                f(signum);
            }
            1
        }
        _ => 0,
    }
}

/// Installs a console control handler that invokes the signal handler for
/// Ctrl-C, Ctrl-Break, close, logoff and shutdown events.
#[cfg(windows)]
pub fn install_signal(_signum: c_int, handler: usize) {
    static INSTALLED: Once = Once::new();
    SIGNAL_HANDLER.store(handler, Ordering::SeqCst);
    INSTALLED.call_once(|| {
        // Safe: callback is a valid extern "system" fn; Windows calls it on
        // its control thread while the process is alive.
        unsafe {
            SetConsoleCtrlHandler(Some(console_ctrl_handler), 1);
        }
    });
}

/// Acquires a non-blocking exclusive lock on the first byte of `file`.
/// ERROR_LOCK_VIOLATION (33) is returned when another process holds it.
#[cfg(windows)]
pub fn lock_file_exclusive_nonblocking(file: &std::fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x1;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x2;
    let mut overlapped = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: std::ptr::null_mut(),
    };
    // Safe: file handle is valid for the duration of the call; overlapped is
    // a live zeroed struct describing byte range 0..1.
    let rc = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if rc == 0 {
        let code = unsafe { GetLastError() } as c_int;
        Err(io::Error::from_raw_os_error(code))
    } else {
        Ok(())
    }
}

/// Releases the byte-range lock acquired by `lock_file_exclusive_nonblocking`.
#[cfg(windows)]
pub fn unlock_file(file: &std::fs::File) {
    use std::os::windows::io::AsRawHandle;
    let mut overlapped = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: std::ptr::null_mut(),
    };
    // Safe: best-effort unlock on the live file handle for range 0..1.
    unsafe {
        UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut overlapped);
    }
}

#[cfg(windows)]
fn wsa_events_from(events: c_short) -> c_short {
    let mut out = 0;
    if events & (POLLIN | POLLRDHUP) != 0 {
        out |= WSA_POLLRDNORM;
    }
    if events & POLLOUT != 0 {
        out |= WSA_POLLWRNORM;
    }
    out
}

#[cfg(windows)]
fn events_from_wsa(revents: c_short, requested: c_short) -> c_short {
    let mut out = 0;
    if revents & (WSA_POLLRDNORM | WSA_POLLRDBAND) != 0 {
        out |= POLLIN;
    }
    if revents & (WSA_POLLWRNORM | 0x0020) != 0 {
        out |= POLLOUT;
    }
    if revents & WSA_POLLERR != 0 {
        out |= POLLERR;
    }
    if revents & WSA_POLLHUP != 0 {
        out |= POLLHUP;
    }
    if revents & WSA_POLLNVAL != 0 {
        out |= POLLNVAL;
    }
    if requested & POLLRDHUP != 0
        && revents & (WSA_POLLRDNORM | WSA_POLLRDBAND | WSA_POLLHUP | WSA_POLLERR) != 0
    {
        out |= POLLRDHUP;
    }
    out
}

/// Polls multiple sockets via WSAPoll, translating to the public poll bits.
#[cfg(windows)]
pub fn poll_fds(fds: &mut [PollFd], timeout_ms: c_int) -> io::Result<c_int> {
    ensure_winsock();
    if fds.is_empty() {
        return Ok(0);
    }
    let mut wsa: Vec<WsaPollFd> = fds
        .iter()
        .map(|p| WsaPollFd {
            fd: p.fd,
            events: wsa_events_from(p.events),
            revents: 0,
        })
        .collect();
    loop {
        // Safe: wsa is a live mutable slice of WSAPOLLFD-compatible structs.
        let rc = unsafe { WSAPoll(wsa.as_mut_ptr(), wsa.len() as c_ulong, timeout_ms) };
        if rc < 0 {
            let err = wsa_last_error();
            if err.raw_os_error() == Some(WSAEINTR) {
                continue;
            }
            return Err(err);
        }
        for (dst, src) in fds.iter_mut().zip(wsa.iter()) {
            dst.revents = events_from_wsa(src.revents, dst.events);
        }
        return Ok(rc);
    }
}

/// Waits up to `timeout_ms` for `events` on `fd`. Returns revents bits.
#[cfg(windows)]
pub fn poll_fd(fd: SocketFd, events: c_short, timeout_ms: c_int) -> io::Result<c_short> {
    let mut pfd = PollFd {
        fd,
        events,
        revents: 0,
    };
    poll_fds(std::slice::from_mut(&mut pfd), timeout_ms)?;
    Ok(pfd.revents)
}

/// Reports whether the peer has closed `stream`. WSAPoll reports readable
/// sockets for both pending data and peer close, so readable sockets are
/// checked with a non-consuming MSG_PEEK.
#[cfg(windows)]
pub fn peer_closed(fd: SocketFd, stream: &TcpStream) -> bool {
    wait_peer_closed(fd, stream, 0).unwrap_or(true)
}

/// Waits up to `timeout_ms` for `stream`'s peer to close. Returns Ok(false)
/// on timeout or when only unread data is pending.
#[cfg(windows)]
pub fn wait_peer_closed(fd: SocketFd, stream: &TcpStream, timeout_ms: c_int) -> io::Result<bool> {
    let rev = poll_fd(
        fd,
        POLLIN | POLLRDHUP | POLLHUP | POLLERR | POLLNVAL,
        timeout_ms,
    )?;
    if rev == 0 {
        return Ok(false);
    }
    if rev & (POLLHUP | POLLERR | POLLNVAL) != 0 {
        return Ok(true);
    }
    if rev & (POLLIN | POLLRDHUP) == 0 {
        return Ok(false);
    }
    let mut byte = [0u8; 1];
    match stream.peek(&mut byte) {
        Ok(0) => Ok(true),
        Ok(_) => Ok(false),
        Err(e)
            if e.kind() == io::ErrorKind::WouldBlock
                || e.kind() == io::ErrorKind::TimedOut
                || e.kind() == io::ErrorKind::Interrupted =>
        {
            Ok(false)
        }
        Err(_) => Ok(true),
    }
}

/// Binds an IPv4 UDP socket on `port` with SO_REUSEADDR (Windows has no
/// SO_REUSEPORT; reuse for multicast responders needs only SO_REUSEADDR).
#[cfg(windows)]
pub fn bind_udp_v4_reuse(port: u16) -> io::Result<UdpSocket> {
    use std::os::windows::io::FromRawSocket;
    ensure_winsock();
    // Safe: socket() creates a fresh Winsock SOCKET owned by this function.
    let s = unsafe { socket(WSA_AF_INET, WSA_SOCK_DGRAM, WSA_IPPROTO_UDP) };
    if s == INVALID_SOCKET {
        return Err(wsa_last_error());
    }
    let one: c_int = 1;
    // Safe: setsockopt reads one int from a live stack variable.
    let rc = unsafe {
        setsockopt(
            s,
            WSA_SOL_SOCKET,
            WSA_SO_REUSEADDR,
            &one as *const c_int as *const c_char,
            std::mem::size_of::<c_int>() as c_int,
        )
    };
    if rc != 0 {
        let err = wsa_last_error();
        // Safe: closes the fresh socket before returning the error.
        unsafe {
            closesocket(s);
        }
        return Err(err);
    }
    let addr = WsaSockAddrIn {
        sin_family: WSA_AF_INET as u16,
        sin_port: port.to_be(),
        sin_addr: [0, 0, 0, 0],
        sin_zero: [0; 8],
    };
    // Safe: bind reads the live 16-byte sockaddr and returns 0 or SOCKET_ERROR.
    let rc = unsafe {
        bind(
            s,
            &addr as *const WsaSockAddrIn,
            std::mem::size_of::<WsaSockAddrIn>() as c_int,
        )
    };
    if rc != 0 {
        let err = wsa_last_error();
        // Safe: closes the fresh socket before returning the error.
        unsafe {
            closesocket(s);
        }
        return Err(err);
    }
    // Safe: s is a fresh valid UDP socket; ownership moves to UdpSocket.
    Ok(unsafe { UdpSocket::from_raw_socket(s as _) })
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;

    #[test]
    fn pipe_size_is_settable() {
        use std::os::unix::io::AsRawFd;
        let file = tempfile_in_memory();
        let fd = file.as_raw_fd();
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
}
