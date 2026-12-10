//! Peticiones HTTP enteras (método, ruta, cabeceras y cuerpo) contra el
//! router de verdad, con una base que no existe: lo que la necesite da 503.
//! Falla si algo entra en pánico o responde 500 (un error no previsto).
#![no_main]

use std::{
    net::SocketAddr,
    sync::{Arc, OnceLock},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use landing::{
    app::{self, AppState},
    config::Config,
    live::Live,
};
use libfuzzer_sys::fuzz_target;
use tower::ServiceExt;

struct Banco {
    rt: tokio::runtime::Runtime,
    app: Router,
}

fn banco() -> &'static Banco {
    static B: OnceLock<Banco> = OnceLock::new();
    B.get_or_init(|| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let app = rt.block_on(async {
            let db = sqlx::postgres::PgPoolOptions::new()
                .acquire_timeout(Duration::from_millis(20))
                .connect_lazy("postgres://nadie@127.0.0.1:1/nada")
                .unwrap();
            let cfg = Config {
                bind: "127.0.0.1:0".parse().unwrap(),
                database_url: String::new(),
                db_max_connections: 1,
                ip_hash_salt: "sal-de-fuzzing-0123456789".into(),
                trust_proxy_headers: true,
                public_url: "https://example.org".into(),
                turnstile: None,
                matrix: None,
                github_user: None,
                homelab_status_file: None,
            };
            let state = AppState::new(
                cfg,
                db,
                reqwest::Client::new(),
                Live::default(),
                Arc::new(tokio::sync::Notify::new()),
            )
            .unwrap();
            app::router(state).layer(MockConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234))))
        });
        Banco { rt, app }
    })
}

const METODOS: [Method; 6] = [
    Method::GET,
    Method::POST,
    Method::HEAD,
    Method::PUT,
    Method::OPTIONS,
    Method::DELETE,
];

const TIPOS: [&str; 4] = [
    "application/json",
    "application/x-www-form-urlencoded",
    "text/plain",
    "multipart/form-data; boundary=x",
];

fuzz_target!(|data: &[u8]| {
    // Formato: [método][tipo][largo de la ruta][ruta][cabecera libre \n][cuerpo]
    let [m, t, n, resto @ ..] = data else { return };
    let n = (*n as usize).min(resto.len());
    let (ruta, resto) = resto.split_at(n);
    let Ok(ruta) = std::str::from_utf8(ruta) else { return };
    let (extra, cuerpo) = match resto.iter().position(|b| *b == b'\n') {
        Some(i) => (&resto[..i], &resto[i + 1..]),
        None => (&[][..], resto),
    };
    let mut req = Request::builder()
        .method(METODOS[*m as usize % METODOS.len()].clone())
        .uri(format!("/{}", ruta.trim_start_matches('/')))
        .header("content-type", TIPOS[*t as usize % TIPOS.len()]);
    if let Some(i) = extra.iter().position(|b| *b == b':') {
        req = req.header(&extra[..i], &extra[i + 1..]);
    }
    let Ok(req) = req.body(Body::from(cuerpo.to_vec())) else { return };
    let b = banco();
    let status = b.rt.block_on(async {
        let res = b.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let _ = res.into_body().collect().await;
        status
    });
    assert_ne!(status, StatusCode::INTERNAL_SERVER_ERROR, "500 con {data:?}");
});
