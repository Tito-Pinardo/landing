//! Servidor de titopinardogutierrez.com.

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod aitrap;
mod app;
#[cfg(test)]
mod app_tests;
mod article;
mod conexiones;
mod config;
mod contact;
mod content;
mod forge;
mod live;
mod minify;
mod notify;
mod og;
mod render;
mod security;
mod unit;
mod visits;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::Notify;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn,sqlx=warn".into()),
        )
        .json()
        .init();

    // `landing check` valida el contenido sin arrancar (lo usa CI).
    if std::env::args().nth(1).as_deref() == Some("check") {
        content::Content::embedded()?;
        println!("contenido válido");
        return Ok(());
    }
    // `landing dump-assets <dir>` escribe el CSS y el JS tal como se sirven
    // (minificados), para comprobarlos con `node --check` (lo usa CI).
    if std::env::args().nth(1).as_deref() == Some("dump-assets") {
        let dir = std::path::PathBuf::from(std::env::args().nth(2).context("falta el directorio")?);
        std::fs::create_dir_all(&dir)?;
        for (name, body, _) in app::minified_assets() {
            std::fs::write(dir.join(&name), &body)?;
        }
        println!("escrito en {}", dir.display());
        return Ok(());
    }
    // `landing dump-site <dir>` escribe la portada (es y en) y `static/` tal
    // como se sirven, para probarla sin base de datos (banco de pruebas de
    // experiencia, tools/ux). Los formularios no funcionan ahí.
    if std::env::args().nth(1).as_deref() == Some("dump-site") {
        let dir = std::path::PathBuf::from(std::env::args().nth(2).context("falta el directorio")?);
        let c = content::Content::embedded()?;
        let url = "http://127.0.0.1:8099";
        let write = |rel: std::path::PathBuf, body: &[u8]| -> anyhow::Result<()> {
            let path = dir.join(rel);
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(path, body)?;
            Ok(())
        };
        // Actividad de ejemplo para /repos/ (FORJA_JSON=fichero); sin él, la
        // página como queda cuando el host no ha publicado nada.
        let list: Vec<(String, bool)> =
            c.site.forge.iter().map(|f| (f.id.clone(), f.log)).collect();
        let forja = match std::env::var("FORJA_JSON") {
            Ok(p) if !p.is_empty() => Some(forge::parse(
                &std::fs::read(&p).with_context(|| p.clone())?,
                &list,
            )?),
            _ => None,
        };
        let now = forja
            .as_ref()
            .map_or_else(time::OffsetDateTime::now_utc, |f| f.updated_at);
        for (lang, code) in [(content::Lang::Es, "es"), (content::Lang::En, "en")] {
            let page = render::repos(&c, lang, "dev", url, forja.as_ref(), now)?;
            write([code, "repos", "index.html"].iter().collect(), &page.body)?;
            let page = render::index(&c, lang, "dev", url, None, "banco")?;
            write([code, "index.html"].iter().collect(), &page.body)?;
            // Unidades, blog (con su índice de búsqueda) y artículos
            for u in &c.units {
                let page = render::unit(&c, u, lang, "dev", url)?;
                write([code, &u.id, "index.html"].iter().collect(), &page.body)?;
            }
            write(
                [code, "blog", "index.html"].iter().collect(),
                &render::blog(&c, lang, "dev", url)?.body,
            )?;
            write(
                [code, "blog", "index.json"].iter().collect(),
                &render::blog_index(&c, lang)?,
            )?;
            for a in &c.articles {
                let page = render::article(&c, a, lang, "dev", url)?;
                write(
                    [code, "blog", &a.slug, "index.html"].iter().collect(),
                    &page.body,
                )?;
            }
        }
        for (name, body) in app::served_assets() {
            let path = dir.join("static").join(&name);
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(path, &body)?;
        }
        println!("escrito en {}", dir.display());
        return Ok(());
    }
    // `landing dump-og <dir>` escribe la imagen para compartir de cada unidad
    // y artículo, para verlas todas de un vistazo.
    if std::env::args().nth(1).as_deref() == Some("dump-og") {
        let dir = std::path::PathBuf::from(std::env::args().nth(2).context("falta el directorio")?);
        let c = content::Content::embedded()?;
        let og = og::Og::new();
        for lang in content::Lang::ALL {
            let ids = c.units.iter().map(|u| ("unit", u.id.as_str()));
            let slugs = c.articles.iter().map(|a| ("blog", a.slug.as_str()));
            for (kind, id) in ids.chain(slugs) {
                let card = og::Card::of(&c, lang, kind, id).context("tarjeta")?;
                let path = dir.join(lang.code()).join(kind).join(format!("{id}.png"));
                std::fs::create_dir_all(path.parent().context("ruta")?)?;
                std::fs::write(path, og.png(&card)?)?;
            }
        }
        println!("escrito en {}", dir.display());
        return Ok(());
    }
    // `landing check-article <fichero>` valida un borrador de artículo (el
    // resumen semanal) sin tener que recompilar la web.
    if std::env::args().nth(1).as_deref() == Some("check-article") {
        let path = std::env::args().nth(2).context("falta el fichero")?;
        let src = std::fs::read_to_string(&path).with_context(|| path.clone())?;
        let a = content::Content::embedded()?.check_article(&src)?;
        println!("artículo válido: {}", a.slug);
        return Ok(());
    }

    let cfg = config::Config::from_env()?;
    tracing::info!(bind = %cfg.bind, matrix = cfg.matrix.is_some(), turnstile = cfg.turnstile.is_some(), "arrancando");

    let db = PgPoolOptions::new()
        .max_connections(cfg.db_max_connections)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(3))
        .idle_timeout(Duration::from_secs(600))
        .connect(&cfg.database_url)
        .await
        .context("conectando a PostgreSQL")?;
    sqlx::migrate!().run(&db).await.context("migraciones")?;

    let http = reqwest::Client::builder()
        // Un User-Agent propio: el proxy de Matrix rechaza los genéricos.
        .user_agent(concat!(
            "titopinardogutierrez.com/",
            env!("CARGO_PKG_VERSION")
        ))
        .timeout(Duration::from_secs(10))
        .build()?;

    let live = live::Live::default();
    if let Some(user) = cfg.github_user.clone() {
        live.spawn_github(http.clone(), user);
    }
    if let Some(path) = cfg.homelab_status_file.clone() {
        live.spawn_homelab(path);
    }

    let wake = Arc::new(Notify::new());
    if let Some(matrix) = cfg.matrix.clone() {
        tokio::spawn(notify::run(db.clone(), http.clone(), matrix, wake.clone()));
    } else {
        tracing::warn!("Matrix sin configurar: los mensajes se guardan pero no se avisan");
    }

    // Purga diaria de mensajes antiguos.
    {
        let db = db.clone();
        tokio::spawn(async move {
            loop {
                match contact::purge_old(&db).await {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(borrados = n, "mensajes antiguos purgados"),
                    Err(e) => tracing::error!(error = %e, "fallo purgando mensajes"),
                }
                tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            }
        });
    }

    let bind = cfg.bind;
    let state = app::AppState::new(cfg, db.clone(), http, live, wake)?;
    let visits = state.visits();
    {
        let state = state.clone();
        tokio::task::spawn_blocking(move || {
            let t = std::time::Instant::now();
            state.warm();
            tracing::info!(ms = t.elapsed().as_millis() as u64, "páginas comprimidas");
        });
    }
    {
        let (visits, db) = (visits.clone(), db.clone());
        tokio::spawn(async move { visits.run(db).await });
    }
    let router = app::router(state);
    let max_conexiones = std::env::var("LANDING_MAX_CONEXIONES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(conexiones::POR_DEFECTO);
    // tap_io: además de quitar Nagle, hace que axum sepa sacar la IP del
    // cliente (ConnectInfo) de una escucha que no es un TcpListener a secas.
    let listener = axum::serve::ListenerExt::tap_io(
        conexiones::Limitado::new(
            listen(bind).with_context(|| format!("escuchando en {bind}"))?,
            max_conexiones,
        ),
        |c: &mut conexiones::Conexion| c.sin_nagle(),
    );
    tracing::info!(%bind, max_conexiones, "listo");
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    if let Err(e) = visits.flush(&db).await {
        tracing::error!(error = %e, "no se pudieron guardar las últimas visitas");
    }
    tracing::info!("parado");
    Ok(())
}

/// Escucha con una cola de 4096 conexiones por aceptar. `TcpListener::bind`
/// deja 128 y en una ráfaga el kernel tira las que no caben (el cliente
/// reintenta al segundo): se vio en la prueba de carga con k6.
fn listen(addr: SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let socket = if addr.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    socket.set_reuseaddr(true)?;
    socket.bind(addr)?;
    socket.listen(4096)
}

async fn shutdown() {
    let ctrl_c = async { tokio::signal::ctrl_c().await.ok() };
    let term = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM")
            .recv()
            .await
    };
    tokio::select! {
        _ = ctrl_c => {}
        _ = term => {}
    }
}
