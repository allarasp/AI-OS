//! Async TCP stream on top of a smoltcp socket, implementing
//! `embedded_io_async::{Read, Write}` so TLS can run over it.

use super::{NetError, NET};
use core::task::Poll;
use smoltcp::iface::SocketHandle;
use smoltcp::socket::tcp::Socket;

pub struct TcpStream {
    pub(super) h: SocketHandle,
    pub(super) closed: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct IoError(pub NetError);

impl embedded_io_async::Error for IoError {
    fn kind(&self) -> embedded_io_async::ErrorKind {
        match self.0 {
            NetError::Timeout => embedded_io_async::ErrorKind::TimedOut,
            NetError::Closed => embedded_io_async::ErrorKind::ConnectionReset,
            _ => embedded_io_async::ErrorKind::Other,
        }
    }
}

impl core::fmt::Display for IoError {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl core::error::Error for IoError {}

impl embedded_io_async::ErrorType for TcpStream {
    type Error = IoError;
}

impl embedded_io_async::Read for TcpStream {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoError> {
        let h = self.h;
        core::future::poll_fn(|_| {
            let mut g = NET.lock();
            let Some(n) = g.as_mut() else { return Poll::Ready(Err(IoError(NetError::NoNetwork))) };
            let s = n.sockets.get_mut::<Socket>(h);
            if s.can_recv() {
                Poll::Ready(s.recv_slice(buf).map_err(|_| IoError(NetError::Closed)))
            } else if !s.may_recv() {
                Poll::Ready(Ok(0))
            } else {
                Poll::Pending
            }
        })
        .await
    }
}

impl embedded_io_async::Write for TcpStream {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, IoError> {
        let h = self.h;
        core::future::poll_fn(|_| {
            let mut g = NET.lock();
            let Some(n) = g.as_mut() else { return Poll::Ready(Err(IoError(NetError::NoNetwork))) };
            let s = n.sockets.get_mut::<Socket>(h);
            if !s.may_send() {
                Poll::Ready(Err(IoError(NetError::Closed)))
            } else if s.can_send() {
                Poll::Ready(s.send_slice(buf).map_err(|_| IoError(NetError::Closed)))
            } else {
                Poll::Pending
            }
        })
        .await
    }

    async fn flush(&mut self) -> Result<(), IoError> {
        let h = self.h;
        core::future::poll_fn(|_| {
            let mut g = NET.lock();
            let Some(n) = g.as_mut() else { return Poll::Ready(Err(IoError(NetError::NoNetwork))) };
            let s = n.sockets.get_mut::<Socket>(h);
            if s.send_queue() == 0 || !s.may_send() {
                Poll::Ready(Ok(()))
            } else {
                Poll::Pending
            }
        })
        .await
    }
}

impl Drop for TcpStream {
    fn drop(&mut self) {
        if let Some(n) = NET.lock().as_mut() {
            // graceful FIN; the stack reaps the socket once it is closed
            n.sockets.get_mut::<Socket>(self.h).close();
            n.graveyard.push((self.h, crate::time::uptime_ms() + 5000));
        }
        self.closed = true;
    }
}
