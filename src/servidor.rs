//! Bucle de servicio HTTP/1.1 propio (en lugar de `axum::serve`).
//!
//! `axum::serve` no deja tocar nada de cada conexión: detecta HTTP/2 en todas
//! (aquí solo llega HTTP/1.1, de Traefik), no pone ningún tiempo máximo y
//! guarda para siempre las conexiones quietas. Aquí, con las mismas piezas
//! de hyper que usa axum por dentro:
//!
//! - **Solo HTTP/1.1.**
//! - **Tiempo para mandar la petición** (`espera`): quien abre y no manda la
//!   cabecera completa a tiempo, sea un ataque lento (slowloris) o una
//!   conexión keep-alive que nadie usa, se cierra y deja su plaza libre.
//!   Cada conexión ocupa una plaza del tope (`conexiones.rs`) y ~25 KB.
//! - **Apagado ordenado**: al recibir la señal deja de aceptar, termina lo
//!   que está en curso (como mucho `GRACIA`) y sale.

use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use tower::ServiceExt;

use crate::conexiones::Limitado;

/// Segundos sin petición antes de cerrar una conexión si no se dice otra
/// cosa (`LANDING_ESPERA_CABECERAS`): quien no interactúa con la página no
/// ocupa plaza. Tiene que ser mayor que lo que el proxy guarda una conexión
/// quieta hacia la web (Traefik, 5 s), para que no use una que la web está
/// cerrando.
pub const ESPERA_POR_DEFECTO: Duration = Duration::from_secs(10);

/// Lo que se espera a las peticiones en curso al apagar.
const GRACIA: Duration = Duration::from_secs(10);

pub async fn servir(
    mut escucha: Limitado,
    router: Router,
    espera: Duration,
    apagar: impl Future<Output = ()>,
) {
    let mut h1 = http1::Builder::new();
    h1.timer(TokioTimer::new())
        .header_read_timeout(espera)
        .keep_alive(true);
    let ordenado = GracefulShutdown::new();
    let mut apagar = std::pin::pin!(apagar);

    loop {
        let (mut con, addr) = tokio::select! {
            c = axum::serve::Listener::accept(&mut escucha) => c,
            () = &mut apagar => break,
        };
        con.sin_nagle();
        let router = router.clone();
        // La IP del otro extremo, como la deja axum::serve (ConnectInfo).
        let servicio =
            hyper::service::service_fn(move |mut peticion: axum::http::Request<Incoming>| {
                peticion
                    .extensions_mut()
                    .insert(ConnectInfo::<SocketAddr>(addr));
                let router = router.clone();
                async move {
                    Ok::<_, Infallible>(
                        router
                            .oneshot(peticion)
                            .await
                            .unwrap_or_else(|e| match e {}),
                    )
                }
            });
        let conexion = ordenado.watch(h1.serve_connection(TokioIo::new(con), servicio));
        tokio::spawn(async move {
            if let Err(e) = conexion.await {
                // Clientes que cortan a medias, cabeceras que no llegan a
                // tiempo...: normales en internet, sin ruido en el registro.
                tracing::trace!(error = %e, "conexión terminada con error");
            }
        });
    }

    drop(escucha);
    tokio::select! {
        () = ordenado.shutdown() => {}
        () = tokio::time::sleep(GRACIA) => {
            tracing::warn!("apagado: quedaban conexiones en curso tras la espera");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    async fn arrancar(espera: Duration) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = tcp.local_addr().unwrap();
        let router = Router::new().route(
            "/",
            get(|ConnectInfo(p): ConnectInfo<SocketAddr>| async move { p.ip().to_string() }),
        );
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(servir(Limitado::new(tcp, 16), router, espera, async {
            rx.await.ok();
        }));
        (addr, tx)
    }

    async fn leer_todo(s: &mut TcpStream) -> String {
        let mut b = Vec::new();
        s.read_to_end(&mut b).await.unwrap();
        String::from_utf8_lossy(&b).into_owned()
    }

    #[tokio::test]
    async fn responde_con_la_ip_del_cliente() {
        let (addr, _tx) = arrancar(Duration::from_secs(5)).await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let r = leer_todo(&mut s).await;
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
        assert!(r.ends_with("127.0.0.1"), "{r}");
    }

    #[tokio::test]
    async fn cierra_quien_no_termina_la_cabecera() {
        let (addr, _tx) = arrancar(Duration::from_millis(300)).await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        // Ataque lento: empieza la petición y no la acaba nunca.
        s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n").await.unwrap();
        let r = tokio::time::timeout(Duration::from_secs(3), leer_todo(&mut s))
            .await
            .expect("la web cierra la conexión");
        assert!(!r.contains("200 OK"), "{r}");
    }

    #[tokio::test]
    async fn cierra_la_conexion_quieta_tras_la_espera() {
        let (addr, _tx) = arrancar(Duration::from_millis(300)).await;
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        // Keep-alive: tras la respuesta nadie pide nada más.
        let r = tokio::time::timeout(Duration::from_secs(3), leer_todo(&mut s))
            .await
            .expect("la web cierra la conexión quieta");
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    }

    #[tokio::test]
    async fn al_apagar_deja_de_aceptar() {
        let (addr, tx) = arrancar(Duration::from_secs(5)).await;
        tx.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(TcpStream::connect(addr).await.is_err());
    }
}
