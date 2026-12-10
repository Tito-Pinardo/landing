//! Rutas y estado compartido.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Form, Json, Router,
    body::Body,
    extract::{ConnectInfo, FromRequest, Path, Query, RawQuery, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use bytes::Bytes;
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::Notify;
use tower_http::{
    compression::CompressionLayer, limit::RequestBodyLimitLayer, timeout::TimeoutLayer,
    trace::TraceLayer,
};

use crate::{
    aitrap,
    config::Config,
    contact::{self, ContactForm},
    content::{Content, Lang},
    live::Live,
    render::{self, Page},
    security,
};

#[derive(Embed)]
#[folder = "static/"]
struct Assets;

/// CSS y JS minificados una vez, al arrancar (ver `minify`): (ruta, cuerpo,
/// etag). El resto de ficheros se sirve tal cual.
/// Todos los ficheros de `static/` tal como se sirven: los CSS y JS
/// minificados y el resto sin tocar (para `landing dump-site`).
pub fn served_assets() -> Vec<(String, Bytes)> {
    let mut min: std::collections::HashMap<String, Bytes> = minified_assets()
        .into_iter()
        .map(|(n, b, _)| (n, b))
        .collect();
    Assets::iter()
        .filter_map(|name| {
            let name = name.into_owned();
            let body = match min.remove(&name) {
                Some(b) => b,
                None => Bytes::from(Assets::get(&name)?.data.into_owned()),
            };
            Some((name, body))
        })
        .collect()
}

pub fn minified_assets() -> Vec<(String, Bytes, String)> {
    Assets::iter()
        .filter_map(|name| {
            // Lo ya minificado por su herramienta (el rack 3D) va tal cual.
            let min = if name.ends_with(".min.js") {
                return None;
            } else if name.ends_with(".css") {
                crate::minify::css
            } else if name.ends_with(".js") {
                crate::minify::js
            } else {
                return None;
            };
            let file = Assets::get(&name)?;
            let body = min(std::str::from_utf8(&file.data).ok()?);
            let etag = format!(
                "\"{}\"",
                &hex::encode(Sha256::digest(body.as_bytes()))[..16]
            );
            Some((name.into_owned(), Bytes::from(body), etag))
        })
        .collect()
}

/// Lo que se sirve comprimido de `static/`: CSS y JS minificados (los
/// `.min.js` ya lo vienen) y SVG, cada uno comprimido una vez.
fn precompressed_assets() -> std::collections::HashMap<String, Page> {
    let mut out: std::collections::HashMap<String, Page> = minified_assets()
        .into_iter()
        .map(|(name, body, _)| (name, Page::from_bytes(body)))
        .collect();
    for name in Assets::iter() {
        if (name.ends_with(".min.js") || name.ends_with(".svg"))
            && !out.contains_key(&*name)
            && let Some(f) = Assets::get(&name)
        {
            out.insert(
                name.into_owned(),
                Page::from_bytes(Bytes::from(f.data.into_owned())),
            );
        }
    }
    out
}

/// (fecha de la actividad con la que se pintó, página).
type ReposCached = (Option<time::OffsetDateTime>, Page);

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    cfg: Config,
    content: Content,
    asset_v: String,
    /// CSS, JS y SVG ya minificados y comprimidos: ruta → página.
    min_assets: std::collections::HashMap<String, Page>,
    pages: [Page; 2],
    /// Unidades del rack: (id, página en cada idioma).
    units: Vec<(String, [Page; 2])>,
    blog: [Page; 2],
    /// Índice de búsqueda del blog (JSON), por idioma.
    blog_index: [Page; 2],
    /// Artículos: (slug, fecha, página en cada idioma).
    articles: Vec<(String, String, [Page; 2])>,
    not_found: [Page; 2],
    /// Palabra clave de la nota oculta del formulario (ver `aitrap`).
    canary: String,
    db: PgPool,
    http: reqwest::Client,
    live: Live,
    wake_notifier: Arc<Notify>,
    /// Límites del formulario ya superados, para no preguntar a la base.
    contact_blocked: contact::Blocked,
    /// Visitas contadas en memoria, pendientes de volcar a la base.
    visits: Arc<crate::visits::Visits>,
    /// Imágenes para compartir: se dibujan al pedirlas y se quedan aquí.
    og: crate::og::Og,
    og_cache: crate::og::Cache,
    /// Turno para dibujar imágenes para compartir (una a la vez).
    og_render: tokio::sync::Mutex<()>,
    /// Página /repos/ de cada idioma con la fecha de la actividad con la que
    /// se pintó: se repinta cuando el host publica otra.
    repos: std::sync::RwLock<[Option<ReposCached>; 2]>,
}

impl AppState {
    pub fn new(
        cfg: Config,
        db: PgPool,
        http: reqwest::Client,
        live: Live,
        wake_notifier: Arc<Notify>,
    ) -> anyhow::Result<Self> {
        let content = Content::embedded()?;
        // La actividad de los repos de GitLab la deja el host junto al estado del homelab.
        if let Some(path) = &cfg.homelab_status_file {
            let list = content
                .site
                .forge
                .iter()
                .map(|f| (f.id.clone(), f.log))
                .collect();
            live.spawn_forja(path.with_file_name("forja.json"), list);
        }
        let asset_v = asset_version();
        let site_key = cfg.turnstile.as_ref().map(|t| t.site_key.as_str());
        let canary = aitrap::canary(&cfg.ip_hash_salt);
        let pages = [
            render::index(
                &content,
                Lang::Es,
                &asset_v,
                &cfg.public_url,
                site_key,
                &canary,
            )?,
            render::index(
                &content,
                Lang::En,
                &asset_v,
                &cfg.public_url,
                site_key,
                &canary,
            )?,
        ];
        let units = content
            .units
            .iter()
            .map(|u| {
                let page = |lang| render::unit(&content, u, lang, &asset_v, &cfg.public_url);
                Ok((u.id.clone(), [page(Lang::Es)?, page(Lang::En)?]))
            })
            .collect::<anyhow::Result<_>>()?;
        let blog_index = [
            Page::from_bytes(render::blog_index(&content, Lang::Es)?),
            Page::from_bytes(render::blog_index(&content, Lang::En)?),
        ];
        let blog = [
            render::blog(&content, Lang::Es, &asset_v, &cfg.public_url)?,
            render::blog(&content, Lang::En, &asset_v, &cfg.public_url)?,
        ];
        let articles = content
            .articles
            .iter()
            .map(|a| {
                let page = |lang| render::article(&content, a, lang, &asset_v, &cfg.public_url);
                Ok((
                    a.slug.clone(),
                    a.date.clone(),
                    [page(Lang::Es)?, page(Lang::En)?],
                ))
            })
            .collect::<anyhow::Result<_>>()?;
        let not_found = Lang::ALL.map(|lang| {
            use askama::Template;
            let c = render::ctx(&content, lang, &asset_v, &cfg.public_url);
            Page::new(render::NotFoundTpl { c }.render().expect("plantilla 404"))
        });
        Ok(AppState(Arc::new(Inner {
            cfg,
            content,
            asset_v,
            pages,
            units,
            blog,
            blog_index,
            repos: std::sync::RwLock::new([None, None]),
            min_assets: precompressed_assets(),
            articles,
            not_found,
            canary,
            db,
            http,
            live,
            wake_notifier,
            visits: Default::default(),
            contact_blocked: Default::default(),
            og: crate::og::Og::new(),
            og_cache: Default::default(),
            og_render: Default::default(),
        })))
    }

    /// Comprime todas las páginas y recursos fijos (al arrancar, en un hilo
    /// aparte; ninguna petición espera por ello). Primero gzip de todo (un
    /// par de segundos), luego las imágenes og y al final brotli 11 (medio
    /// minuto con 2 núcleos): mientras, se sirve lo que ya esté.
    pub fn warm(&self) {
        for page in self.fixed_pages() {
            page.warm_gz();
        }
        self.warm_og();
        for page in self.fixed_pages() {
            page.warm_br();
        }
    }

    /// Solo las páginas y recursos fijos, sin imágenes og (pruebas).
    #[cfg(test)]
    pub fn warm_pages(&self) {
        for page in self.fixed_pages() {
            page.warm();
        }
    }

    fn fixed_pages(&self) -> impl Iterator<Item = &Page> {
        let i = &self.0;
        i.pages
            .iter()
            .chain(i.units.iter().flat_map(|(_, p)| p.iter()))
            .chain(i.blog.iter())
            .chain(i.blog_index.iter())
            .chain(i.articles.iter().flat_map(|(_, _, p)| p.iter()))
            .chain(i.not_found.iter())
            .chain(i.min_assets.values())
    }

    fn warm_og(&self) {
        let i = &self.0;
        // Y las imágenes para compartir de cada unidad y artículo.
        let c = &i.content;
        let ids = c
            .units
            .iter()
            .map(|u| ("unit", u.id.as_str()))
            .chain(c.articles.iter().map(|a| ("blog", a.slug.as_str())));
        for (kind, id) in ids {
            for lang in Lang::ALL {
                let key = format!("{}/{kind}/{id}.png", lang.code());
                if i.og_cache.lock().is_ok_and(|c| c.contains_key(&key)) {
                    continue;
                }
                if let Some(card) = crate::og::Card::of(c, lang, kind, id)
                    && let Ok(png) = i.og.png(&card)
                    && let Ok(mut cache) = i.og_cache.lock()
                {
                    cache.insert(key, Bytes::from(png));
                }
            }
        }
    }

    /// El contador de visitas, para volcarlo a la base (`main`).
    pub fn visits(&self) -> Arc<crate::visits::Visits> {
        self.0.visits.clone()
    }

    fn page(&self, lang: Lang) -> &Page {
        &self.0.pages[lang as usize]
    }

    fn article(&self, slug: &str, lang: Lang) -> Option<&Page> {
        self.0
            .articles
            .iter()
            .find(|(s, _, _)| s == slug)
            .map(|(_, _, p)| &p[lang as usize])
    }

    fn unit(&self, id: &str, lang: Lang) -> Option<&Page> {
        self.0
            .units
            .iter()
            .find(|(u, _)| u == id)
            .map(|(_, p)| &p[lang as usize])
    }
}

pub fn router(state: AppState) -> Router {
    let csp = security::content_security_policy(state.0.cfg.turnstile.is_some());
    Router::new()
        .route("/", get(root))
        .route("/{lang}", get(lang_no_slash))
        .route("/{lang}/", get(page))
        .route("/{lang}/contact", post(contact_form))
        .route("/{lang}/blog", get(blog_no_slash))
        .route("/{lang}/blog/", get(blog_page))
        .route("/{lang}/blog/index.json", get(blog_index))
        .route("/{lang}/blog/{slug}", get(article_no_slash))
        .route("/{lang}/blog/{slug}/", get(article_page))
        .route("/{lang}/repos", get(repos_no_slash))
        .route("/{lang}/repos/", get(repos_page))
        .route("/{lang}/{unit}", get(unit_no_slash))
        .route("/{lang}/{unit}/", get(unit_page))
        .route("/api/contact", post(contact_json))
        .route("/api/status", get(status))
        .route("/api/flags", get(flag_counts).post(flag_submit))
        .route("/api/visita", post(visit_step))
        .route("/api/visitas", get(visit_counts))
        .route("/healthz", get(healthz))
        .route("/static/{*path}", get(asset))
        .route("/og/{lang}/{kind}/{file}", get(og_image))
        .route("/robots.txt", get(robots))
        .route("/sitemap.xml", get(sitemap))
        .fallback(not_found)
        .layer(RequestBodyLimitLayer::new(16 * 1024))
        .layer(CompressionLayer::new())
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(15),
        ))
        .layer(axum::middleware::from_fn(move |req, next| {
            security::headers(csp.clone(), req, next)
        }))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

// ---------------------------------------------------------------------------
// Páginas
// ---------------------------------------------------------------------------

/// Idioma preferido según `Accept-Language`: el primero de es/en con más
/// peso. Si no aparece ninguno, inglés (visitante de fuera); sin cabecera,
/// español.
pub fn preferred_lang(headers: &HeaderMap) -> Lang {
    let Some(raw) = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
    else {
        return Lang::Es;
    };
    let mut best: Option<(f32, Lang)> = None;
    for part in raw.split(',') {
        let mut it = part.trim().split(';');
        let tag = it.next().unwrap_or_default().trim().to_ascii_lowercase();
        let q = it
            .find_map(|p| p.trim().strip_prefix("q="))
            .and_then(|q| q.parse::<f32>().ok())
            .unwrap_or(1.0);
        let primary = tag.split('-').next().unwrap_or_default();
        if let Some(lang) = Lang::from_code(primary)
            && best.is_none_or(|(bq, _)| q > bq)
        {
            best = Some((q, lang));
        }
    }
    best.map_or(Lang::En, |(_, l)| l)
}

async fn root(headers: HeaderMap) -> Response {
    let lang = preferred_lang(&headers);
    let mut res = Redirect::to(&format!("/{}/", lang.code())).into_response();
    res.headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Accept-Language"));
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=0"),
    );
    res
}

async fn lang_no_slash(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang) {
        Some(l) => Redirect::permanent(&format!("/{}/", l.code())).into_response(),
        None => not_found(State(st), headers).await,
    }
}

async fn page(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(lang) = Lang::from_code(&lang) else {
        return not_found(State(st), headers).await;
    };
    serve_page(st.page(lang), &headers, "public, max-age=300, s-maxage=600")
}

async fn unit_page(
    State(st): State<AppState>,
    Path((lang, unit)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang).and_then(|l| st.unit(&unit, l)) {
        Some(page) => serve_page(page, &headers, "public, max-age=300, s-maxage=600"),
        None => match renamed_unit(&lang, &unit) {
            Some(r) => r,
            None => not_found(State(st), headers).await,
        },
    }
}

/// La URL de una unidad que cambió de id ([`crate::unit::RENAMED`]) lleva
/// a la nueva, con o sin barra final.
fn renamed_unit(lang: &str, unit: &str) -> Option<Response> {
    let l = Lang::from_code(lang)?;
    let (_, new) = crate::unit::RENAMED.iter().find(|(old, _)| *old == unit)?;
    Some(Redirect::permanent(&format!("/{}/{new}/", l.code())).into_response())
}

async fn blog_no_slash(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang) {
        Some(l) => Redirect::permanent(&format!("/{}/blog/", l.code())).into_response(),
        None => not_found(State(st), headers).await,
    }
}

async fn blog_page(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang) {
        Some(l) => serve_page(
            &st.0.blog[l as usize],
            &headers,
            "public, max-age=300, s-maxage=600",
        ),
        None => not_found(State(st), headers).await,
    }
}

async fn blog_index(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang) {
        Some(l) => {
            let mut res = serve_page(
                &st.0.blog_index[l as usize],
                &headers,
                "public, max-age=300, s-maxage=600",
            );
            res.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            res
        }
        None => not_found(State(st), headers).await,
    }
}

async fn article_page(
    State(st): State<AppState>,
    Path((lang, slug)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang).and_then(|l| st.article(&slug, l)) {
        Some(page) => serve_page(page, &headers, "public, max-age=300, s-maxage=600"),
        None => not_found(State(st), headers).await,
    }
}

async fn article_no_slash(
    State(st): State<AppState>,
    Path((lang, slug)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang).filter(|l| st.article(&slug, *l).is_some()) {
        Some(l) => Redirect::permanent(&format!("/{}/blog/{slug}/", l.code())).into_response(),
        None => not_found(State(st), headers).await,
    }
}

async fn unit_no_slash(
    State(st): State<AppState>,
    Path((lang, unit)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang).filter(|l| st.unit(&unit, *l).is_some()) {
        Some(l) => Redirect::permanent(&format!("/{}/{unit}/", l.code())).into_response(),
        None => match renamed_unit(&lang, &unit) {
            Some(r) => r,
            None => not_found(State(st), headers).await,
        },
    }
}

async fn repos_no_slash(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    match Lang::from_code(&lang) {
        Some(l) => Redirect::permanent(&format!("/{}/repos/", l.code())).into_response(),
        None => not_found(State(st), headers).await,
    }
}

async fn repos_page(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(l) = Lang::from_code(&lang) else {
        return not_found(State(st), headers).await;
    };
    let forja = st.0.live.forja();
    let stamp = forja.as_ref().map(|f| f.updated_at);
    {
        let cache = st.0.repos.read().expect("lock");
        if let Some((s, page)) = &cache[l as usize]
            && *s == stamp
        {
            return serve_page(page, &headers, "public, max-age=120, s-maxage=300");
        }
    }
    let page = match render::repos(
        &st.0.content,
        l,
        &st.0.asset_v,
        &st.0.cfg.public_url,
        forja.as_ref(),
        time::OffsetDateTime::now_utc(),
    ) {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(error = %e, "pintando /repos/");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    page.warm_gz();
    let res = serve_page(&page, &headers, "public, max-age=120, s-maxage=300");
    st.0.repos.write().expect("lock")[l as usize] = Some((stamp, page));
    res
}

fn serve_page(page: &Page, req: &HeaderMap, cache: &'static str) -> Response {
    serve_precompressed(
        page,
        req,
        HeaderValue::from_static("text/html; charset=utf-8"),
        cache,
    )
}

/// Respuesta de algo ya comprimido al crearlo (`Page`): la variante que
/// acepte el cliente, o 304 si ya la tiene. La capa de compresión no toca
/// lo que ya lleva `Content-Encoding`.
fn serve_precompressed(
    page: &Page,
    req: &HeaderMap,
    mime: HeaderValue,
    cache: &'static str,
) -> Response {
    let accept = req
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok());
    let (body, encoding, etag) = page.variant(render::Encoding::pick(accept));
    let mut res = if req.get(header::IF_NONE_MATCH) == Some(&etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mut r = ([(header::CONTENT_TYPE, mime)], body).into_response();
        if let Some(e) = encoding {
            r.headers_mut()
                .insert(header::CONTENT_ENCODING, HeaderValue::from_static(e));
        }
        r
    };
    let h = res.headers_mut();
    h.insert(header::ETAG, etag);
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    res
}

async fn not_found(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let page = &st.0.not_found[preferred_lang(&headers) as usize];
    let mut res = serve_page(page, &headers, "public, max-age=60");
    *res.status_mut() = StatusCode::NOT_FOUND;
    res
}

// ---------------------------------------------------------------------------
// Ficheros estáticos
// ---------------------------------------------------------------------------

/// Versión de los recursos: cambia cuando cambia el CSS o el JS, así se
/// pueden cachear "para siempre" con `?v=`.
fn asset_version() -> String {
    let mut h = Sha256::new();
    // Todos los CSS y JS, en orden: uno nuevo nunca se queda fuera.
    let mut names: Vec<_> = Assets::iter()
        .filter(|n| n.ends_with(".css") || n.ends_with(".js"))
        .collect();
    names.sort();
    for name in names {
        if let Some(f) = Assets::get(&name) {
            h.update(f.metadata.sha256_hash());
        }
    }
    hex::encode(h.finalize())[..12].to_owned()
}

async fn asset(
    Path(path): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    State(st): State<AppState>,
) -> Response {
    let Some(file) = Assets::get(&path) else {
        return not_found(State(st), headers).await;
    };
    let versioned = query.is_some_and(|q| q.starts_with("v="));
    let cache = if versioned {
        "public, max-age=31536000, immutable"
    } else if path.ends_with(".pdf") {
        "public, max-age=86400"
    } else {
        "public, max-age=3600"
    };
    // CSS, JS y SVG: ya minificados y comprimidos al arrancar.
    if let Some(page) = st.0.min_assets.get(&path) {
        let mime = HeaderValue::from_str(file.metadata.mimetype())
            .unwrap_or(HeaderValue::from_static("application/octet-stream"));
        return serve_precompressed(page, &headers, mime, cache);
    }
    // El resto (imágenes, PDF), tal cual.
    let etag = format!("\"{}\"", &hex::encode(file.metadata.sha256_hash())[..16]);
    let etag = HeaderValue::from_str(&etag).expect("etag");
    let mut res = if headers.get(header::IF_NONE_MATCH) == Some(&etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mime = file.metadata.mimetype();
        (
            [(header::CONTENT_TYPE, mime.to_owned())],
            Body::from(file.data.into_owned()),
        )
            .into_response()
    };
    res.headers_mut().insert(header::ETAG, etag);
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

/// Imagen para compartir de una unidad o un artículo (`/og/es/unit/amp.png`).
/// Solo existen las del contenido: lo demás es 404 y no entra en la caché.
async fn og_image(
    Path((lang, kind, file)): Path<(String, String, String)>,
    headers: HeaderMap,
    State(st): State<AppState>,
) -> Response {
    let card = Lang::from_code(&lang)
        .zip(file.strip_suffix(".png"))
        .and_then(|(l, id)| crate::og::Card::of(&st.0.content, l, &kind, id));
    let Some(card) = card else {
        return not_found(State(st), headers).await;
    };
    let key = format!("{lang}/{kind}/{file}");
    let cached = st.0.og_cache.lock().ok().and_then(|c| c.get(&key).cloned());
    let png = match cached {
        Some(png) => png,
        None => {
            // De una en una: si llegan muchas a la vez sin caché, la primera
            // dibuja y las demás la recogen hecha (antes la dibujaban todas a
            // la vez y la CPU se iba al 200 %, prueba de carga con k6).
            let _turno = st.0.og_render.lock().await;
            let cached = st.0.og_cache.lock().ok().and_then(|c| c.get(&key).cloned());
            match cached {
                Some(png) => png,
                None => {
                    let st2 = st.clone();
                    // Dibujar cuesta unos milisegundos de CPU: fuera del bucle de tokio.
                    match tokio::task::spawn_blocking(move || st2.0.og.png(&card)).await {
                        Ok(Ok(png)) => {
                            let png = Bytes::from(png);
                            if let Ok(mut c) = st.0.og_cache.lock() {
                                c.insert(key, png.clone());
                            }
                            png
                        }
                        other => {
                            tracing::error!(?other, "imagen para compartir");
                            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                        }
                    }
                }
            }
        }
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            // Cambia cuando cambia el texto (cada despliegue): un día basta.
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        Body::from(png),
    )
        .into_response()
}

async fn robots(State(st): State<AppState>) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        format!(
            "User-agent: *\nAllow: /\nDisallow: /api/\nSitemap: {}/sitemap.xml\n",
            st.0.cfg.public_url
        ),
    )
}

async fn sitemap(State(st): State<AppState>) -> impl IntoResponse {
    let u = &st.0.cfg.public_url;
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n",
    );
    // (ruta dentro del idioma, fecha de última modificación si se sabe)
    let newest = st.0.articles.first().map(|(_, d, _)| d.as_str());
    let paths = std::iter::once((String::new(), None))
        .chain(st.0.units.iter().map(|(id, _)| (format!("{id}/"), None)))
        .chain(std::iter::once(("blog/".to_owned(), newest)))
        .chain(std::iter::once(("repos/".to_owned(), None)))
        .chain(
            st.0.articles
                .iter()
                .map(|(slug, date, _)| (format!("blog/{slug}/"), Some(date.as_str()))),
        );
    for (path, lastmod) in paths {
        let lastmod = lastmod
            .map(|d| format!("<lastmod>{d}</lastmod>"))
            .unwrap_or_default();
        for lang in Lang::ALL {
            xml.push_str(&format!(
                "<url><loc>{u}/{l}/{path}</loc>{lastmod}<xhtml:link rel=\"alternate\" hreflang=\"es\" href=\"{u}/es/{path}\"/><xhtml:link rel=\"alternate\" hreflang=\"en\" href=\"{u}/en/{path}\"/></url>\n",
                l = lang.code()
            ));
        }
    }
    xml.push_str("</urlset>\n");
    (
        [
            (header::CONTENT_TYPE, "application/xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        xml,
    )
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

async fn status(State(st): State<AppState>) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "public, max-age=60"),
        ],
        st.0.live.json(),
    )
}

/// Cuántos visitantes han resuelto cada reto de bandera.
async fn flag_counts(State(st): State<AppState>) -> Response {
    let rows = sqlx::query!(r#"SELECT flag, count(*) AS "n!" FROM flag_solves GROUP BY flag"#)
        .fetch_all(&st.0.db)
        .await;
    match rows {
        Ok(rows) => {
            let mut out = serde_json::Map::new();
            for f in &st.0.content.site.flags {
                let n = rows.iter().find(|r| r.flag == f.id).map_or(0, |r| r.n);
                out.insert(f.id.clone(), n.into());
            }
            (
                [(header::CACHE_CONTROL, "public, max-age=60")],
                Json(serde_json::Value::Object(out)),
            )
                .into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "no se pudieron contar los retos");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

// ---- medida anónima de visitas
//
// Solo contadores por día, paso y modo: ninguna fila por visitante, ni IP ni
// su hash. La página manda cada paso una vez por pestaña y nada si el
// navegador pide no ser rastreado (DNT/GPC).

/// Pasos del recorrido de una visita que se cuentan.
pub const VISIT_STEPS: &[&str] = &[
    "entrada",        // la página lleva unos segundos a la vista
    "toca",           // primera vez que toca algo de la sala 3D
    "hoja",           // abre una zona (nota del tablero, laboratorio…)
    "unidad",         // entra en la página de una unidad del rack
    "recorrido",      // reproduce un recorrido
    "detective",      // empieza un caso del modo detective
    "detective_ok",   // lo resuelve
    "mision",         // empieza la misión de 1 minuto
    "mision_ok",      // la termina
    "visita_guiada",  // la visita guiada
    "rapida",         // pasa a la vista rápida
    "cv",             // descarga el CV
    "contacto",       // abre el contacto
    "contacto_envia", // envía el formulario
    "blog",           // va al blog
    "repos",          // va a la página de repos
];
const VISIT_MODES: &[&str] = &["sala", "pagina", "movil"];

#[derive(Deserialize)]
struct VisitStep {
    step: String,
    mode: String,
}

async fn visit_step(State(st): State<AppState>, JsonApi(body): JsonApi<VisitStep>) -> Response {
    if !VISIT_STEPS.contains(&body.step.as_str()) || !VISIT_MODES.contains(&body.mode.as_str()) {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    // Solo suma en memoria: la base la ve cada pocos segundos (`visits`).
    let step = VISIT_STEPS.iter().find(|s| **s == body.step);
    let mode = VISIT_MODES.iter().find(|m| **m == body.mode);
    if let (Some(step), Some(mode)) = (step, mode) {
        st.0.visits.add(step, mode);
    }
    (
        [(header::CACHE_CONTROL, "no-store")],
        StatusCode::NO_CONTENT,
    )
        .into_response()
}

#[derive(Deserialize)]
struct VisitQuery {
    dias: Option<i32>,
}

/// Lectura de la medida (privada): con la llave cuyo SHA-256 está en
/// site.toml. Devuelve los contadores de los últimos `dias` (30 por defecto).
async fn visit_counts(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<VisitQuery>,
) -> Response {
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let got = hex::encode(Sha256::digest(key.as_bytes()));
    let want = &st.0.content.site.visits_key_sha256;
    // Comparación sin atajos (mismo tiempo acierte o no)
    let same = got.len() == want.len()
        && got
            .bytes()
            .zip(want.to_ascii_lowercase().bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if key.is_empty() || !same {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let dias = q.dias.unwrap_or(30).clamp(1, 366);
    let rows: Result<Vec<(String, String, String, i32)>, _> = sqlx::query_as(
        "SELECT to_char(day, 'YYYY-MM-DD'), step, mode, n FROM visit_steps \
         WHERE day > current_date - $1 ORDER BY day, step, mode",
    )
    .bind(dias)
    .fetch_all(&st.0.db)
    .await;
    match rows {
        Ok(rows) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "pasos": VISIT_STEPS,
                "filas": rows.iter().map(|(d, s, m, n)| serde_json::json!([d, s, m, n])).collect::<Vec<_>>(),
            })),
        )
            .into_response(),
        Err(e) => {
            tracing::error!(error = %e, "no se pudo leer la medida de visitas");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

#[derive(Deserialize)]
struct FlagSubmit {
    flag: String,
}

/// `Json` de axum que, si el cuerpo no vale, responde lo mismo para todo
/// (`{"ok":false,"error":"invalid"}`) con el código de axum (400, 415,
/// 422, 413). El de serie devuelve en texto el error del analizador, con
/// nombres de campos, tipos y posición: no hace daño, pero no le sirve a
/// nadie más que a quien tantea la API.
struct JsonApi<T>(T);

impl<S, T> FromRequest<S> for JsonApi<T>
where
    Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(Self(v)),
            Err(rejection) => Err((
                rejection.status(),
                [(header::CACHE_CONTROL, "no-store")],
                Json(serde_json::json!({ "ok": false, "error": "invalid" })),
            )
                .into_response()),
        }
    }
}

/// Entrega de una bandera: el servidor también la comprueba (con su hash)
/// antes de contarla, así el recuento no se infla mandando ids a mano.
async fn flag_submit(
    State(st): State<AppState>,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    JsonApi(body): JsonApi<FlagSubmit>,
) -> Response {
    let hash = hex::encode(Sha256::digest(body.flag.trim().as_bytes()));
    let Some(flag) = st.0.content.site.flags.iter().find(|f| f.sha256 == hash) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "ok": false })),
        )
            .into_response();
    };
    let cfg = &st.0.cfg;
    let ip = security::client_ip(&headers, Some(&peer), cfg.trust_proxy_headers);
    let ip_hash = security::ip_hash(&cfg.ip_hash_salt, ip);
    let res = sqlx::query!(
        "INSERT INTO flag_solves (flag, ip_hash) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        flag.id,
        &ip_hash[..],
    )
    .execute(&st.0.db)
    .await;
    match res {
        Ok(r) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "ok": true, "id": flag.id, "new": r.rows_affected() == 1 })),
        )
            .into_response(),
        Err(e) => {
            tracing::error!(error = %e, "no se pudo guardar el reto");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

async fn healthz(State(st): State<AppState>) -> Response {
    match sqlx::query_scalar!("SELECT 1 AS \"ok!\"")
        .fetch_one(&st.0.db)
        .await
    {
        Ok(_) => ([(header::CACHE_CONTROL, "no-store")], "ok").into_response(),
        Err(e) => {
            tracing::error!(error = %e, "healthz: base de datos no disponible");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::CACHE_CONTROL, "no-store")],
                "db",
            )
                .into_response()
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    Invalid(Vec<&'static str>),
    RateLimited,
    Captcha,
    /// Mandado desde una página de otra web (ver `security::same_origin`).
    CrossSite,
    Error,
}

async fn submit(
    st: &AppState,
    lang: Lang,
    form: ContactForm,
    headers: &HeaderMap,
    peer: Option<&ConnectInfo<SocketAddr>>,
) -> Outcome {
    let cfg = &st.0.cfg;
    if !security::same_origin(headers, &cfg.public_url) {
        tracing::info!("contacto rechazado: viene de otra web");
        return Outcome::CrossSite;
    }
    let signals = aitrap::detect(&form, &st.0.canary);
    // A un bot no se le dice que le hemos pillado. Si además ha seguido la
    // nota para asistentes, no es un bot de spam sino una IA mandando un
    // mensaje: ese sí llega, marcado.
    if form.is_spam_trap() && !aitrap::is_ai(&signals) {
        tracing::info!("contacto descartado por el campo trampa");
        return Outcome::Sent;
    }
    if !signals.is_empty() {
        tracing::info!(senales = ?signals, "contacto con señales de IA");
    }
    let signal_codes: Vec<&str> = signals.iter().map(|s| s.code()).collect();
    let msg = match form.validate() {
        Ok(m) => m,
        Err(errs) => return Outcome::Invalid(errs.iter().map(|e| e.field()).collect()),
    };
    let ip = security::client_ip(headers, peer, cfg.trust_proxy_headers);
    if let Some(ts) = &cfg.turnstile {
        match contact::verify_turnstile(&st.0.http, &ts.secret, &form.turnstile_token, ip).await {
            Ok(true) => {}
            Ok(false) => return Outcome::Captcha,
            Err(e) => {
                tracing::error!(error = %e, "Turnstile no responde");
                return Outcome::Error;
            }
        }
    }
    let ip_hash = security::ip_hash(&cfg.ip_hash_salt, ip);
    if st.0.contact_blocked.known(&ip_hash) {
        return Outcome::RateLimited;
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok());
    match contact::insert_within_limits(&st.0.db, lang, &msg, &ip_hash, ua, &signal_codes).await {
        Ok(Ok(id)) => {
            tracing::info!(%id, "mensaje de contacto guardado");
            st.0.wake_notifier.notify_one();
            Outcome::Sent
        }
        Ok(Err(limit)) => {
            st.0.contact_blocked.remember(&ip_hash, &limit);
            Outcome::RateLimited
        }
        Err(e) => {
            tracing::error!(error = %e, "no se pudo guardar el mensaje");
            Outcome::Error
        }
    }
}

#[derive(Deserialize)]
pub struct LangQuery {
    lang: Option<String>,
}

#[derive(Serialize)]
struct ContactReply {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<&'static str>,
}

async fn contact_json(
    State(st): State<AppState>,
    Query(q): Query<LangQuery>,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    JsonApi(form): JsonApi<ContactForm>,
) -> Response {
    let lang = q
        .lang
        .as_deref()
        .and_then(Lang::from_code)
        .unwrap_or(Lang::Es);
    let (status, reply) = match submit(&st, lang, form, &headers, Some(&peer)).await {
        Outcome::Sent => (
            StatusCode::OK,
            ContactReply {
                ok: true,
                error: None,
                fields: vec![],
            },
        ),
        Outcome::Invalid(fields) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            ContactReply {
                ok: false,
                error: Some("invalid"),
                fields,
            },
        ),
        Outcome::RateLimited => (
            StatusCode::TOO_MANY_REQUESTS,
            ContactReply {
                ok: false,
                error: Some("rate_limited"),
                fields: vec![],
            },
        ),
        Outcome::Captcha => (
            StatusCode::FORBIDDEN,
            ContactReply {
                ok: false,
                error: Some("captcha"),
                fields: vec![],
            },
        ),
        Outcome::CrossSite => (
            StatusCode::FORBIDDEN,
            ContactReply {
                ok: false,
                error: Some("forbidden"),
                fields: vec![],
            },
        ),
        Outcome::Error => (
            StatusCode::SERVICE_UNAVAILABLE,
            ContactReply {
                ok: false,
                error: Some("error"),
                fields: vec![],
            },
        ),
    };
    (status, [(header::CACHE_CONTROL, "no-store")], Json(reply)).into_response()
}

/// Envío sin JavaScript: responde con una página HTML.
async fn contact_form(
    State(st): State<AppState>,
    Path(lang): Path<String>,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<ContactForm>,
) -> Response {
    use askama::Template;
    let Some(lang) = Lang::from_code(&lang) else {
        return not_found(State(st), headers).await;
    };
    let outcome = submit(&st, lang, form, &headers, Some(&peer)).await;
    let c = render::ctx(&st.0.content, lang, &st.0.asset_v, &st.0.cfg.public_url);
    let (status, key) = match &outcome {
        Outcome::Sent => (StatusCode::OK, "ok"),
        Outcome::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
        Outcome::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
        Outcome::Captcha | Outcome::CrossSite => (StatusCode::FORBIDDEN, "error"),
        Outcome::Error => (StatusCode::SERVICE_UNAVAILABLE, "error"),
    };
    let message = c.contact(key);
    let html = render::ResultTpl {
        ok: outcome == Outcome::Sent,
        message,
        c: render::ctx(&st.0.content, lang, &st.0.asset_v, &st.0.cfg.public_url),
    }
    .render()
    .unwrap_or_default();
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn al(v: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_str(v).unwrap());
        h
    }

    #[test]
    fn language_negotiation() {
        assert_eq!(preferred_lang(&HeaderMap::new()), Lang::Es);
        assert_eq!(preferred_lang(&al("es-ES,es;q=0.9,en;q=0.8")), Lang::Es);
        assert_eq!(preferred_lang(&al("en-GB,en;q=0.9")), Lang::En);
        assert_eq!(preferred_lang(&al("de-DE,de;q=0.9")), Lang::En);
        assert_eq!(preferred_lang(&al("de;q=1,en;q=0.5,es;q=0.7")), Lang::Es);
        assert_eq!(preferred_lang(&al("garbage;;;,,")), Lang::En);
    }
}
