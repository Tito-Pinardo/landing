//! Tope de conexiones abiertas a la vez.
//!
//! Cada conexión gasta memoria (búferes de hyper, la petición en curso y los
//! del kernel, ~25 KB en total): en la prueba de carga, 4000 conexiones a la
//! vez llevaron el servicio a su `MemoryMax` de entonces (256M) y el kernel
//! lo mató. Con el tope, las que sobran esperan en la cola del kernel
//! (`listen(4096)`) hasta que se cierre otra, en vez de tumbarlo.
//!
//! El tope es alto a propósito: una conexión abierta sin peticiones (un
//! navegador o un proxy que la guarda para la siguiente) también ocupa
//! plaza, y con 1024 la prueba atendía la mitad de lo que podía. 8192 caben
//! de sobra en la memoria de la unidad y solo frenan a quien abre miles.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Conexiones a la vez si no se dice otra cosa (`LANDING_MAX_CONEXIONES`).
pub const POR_DEFECTO: usize = 8192;

pub struct Limitado {
    inner: TcpListener,
    libres: Arc<Semaphore>,
}

impl Limitado {
    pub fn new(inner: TcpListener, max: usize) -> Self {
        Self {
            inner,
            libres: Arc::new(Semaphore::new(max.max(1))),
        }
    }
}

/// Una conexión con su plaza: al soltarla, la plaza queda libre.
pub struct Conexion {
    io: TcpStream,
    _plaza: OwnedSemaphorePermit,
}

impl Conexion {
    /// Sin el algoritmo de Nagle: las respuestas salen sin esperar.
    pub fn sin_nagle(&mut self) {
        if let Err(e) = self.io.set_nodelay(true) {
            tracing::trace!(error = %e, "TCP_NODELAY");
        }
    }
}

impl axum::serve::Listener for Limitado {
    type Io = Conexion;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let plaza = self
            .libres
            .clone()
            .acquire_owned()
            .await
            .expect("el semáforo no se cierra");
        let (io, addr) = axum::serve::Listener::accept(&mut self.inner).await;
        (Conexion { io, _plaza: plaza }, addr)
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

impl AsyncRead for Conexion {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl AsyncWrite for Conexion {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::serve::Listener;
    use std::time::Duration;

    #[tokio::test]
    async fn la_que_sobra_espera_a_que_se_cierre_otra() {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = tcp.local_addr().unwrap();
        let mut l = Limitado::new(tcp, 1);
        let _a = TcpStream::connect(addr).await.unwrap();
        let _b = TcpStream::connect(addr).await.unwrap();
        let (primera, _) = l.accept().await;
        // La segunda está en la cola del kernel, pero no se acepta aún.
        assert!(
            tokio::time::timeout(Duration::from_millis(200), l.accept())
                .await
                .is_err()
        );
        drop(primera);
        tokio::time::timeout(Duration::from_secs(2), l.accept())
            .await
            .expect("al cerrar la primera entra la segunda");
    }
}
