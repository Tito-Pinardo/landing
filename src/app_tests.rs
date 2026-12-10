//! Pruebas de extremo a extremo del router contra PostgreSQL real.
//! `#[sqlx::test]` crea una base de datos nueva por prueba y aplica las
//! migraciones, así que ninguna depende de lo que deje otra.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{HeaderValue, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tokio::sync::Notify;
use tower::ServiceExt;

use crate::{
    app::{self, AppState},
    config::{Config, Matrix},
    contact,
    live::Live,
    notify,
};

const SALT: &str = "sal-de-pruebas-0123456789";

fn config(trust_proxy_headers: bool) -> Config {
    Config {
        bind: "127.0.0.1:0".parse().unwrap(),
        database_url: String::new(),
        db_max_connections: 2,
        ip_hash_salt: SALT.into(),
        trust_proxy_headers,
        public_url: "https://example.org".into(),
        turnstile: None,
        matrix: None,
        github_user: None,
        homelab_status_file: None,
    }
}

fn router(db: PgPool, cfg: Config) -> (Router, Arc<Notify>) {
    let wake = Arc::new(Notify::new());
    let state = AppState::new(
        cfg,
        db,
        reqwest::Client::new(),
        Live::default(),
        wake.clone(),
    )
    .unwrap();
    let app =
        app::router(state).layer(MockConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234))));
    (app, wake)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

fn json_contact(body: serde_json::Value, ip: &str) -> Request<Body> {
    Request::post("/api/contact?lang=es")
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", ip)
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn valid_body() -> serde_json::Value {
    serde_json::json!({
        "name": "Ana García",
        "email": "ana@example.com",
        "company": "ACME",
        "message": "Hola, tenemos una vacante de DevOps junior."
    })
}

#[sqlx::test]
async fn pages_headers_and_etag(db: PgPool) {
    let (app, _) = router(db, config(false));

    let (status, h, body) = send(&app, get("/es/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<html lang=\"es\""));
    assert!(
        h[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    assert!(h.contains_key(header::STRICT_TRANSPORT_SECURITY));
    let etag = h[header::ETAG].clone();

    let req = Request::get("/es/")
        .header(header::IF_NONE_MATCH, etag)
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());

    let (status, _, body) = send(&app, get("/en/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<html lang=\"en\""));
}

#[sqlx::test]
async fn root_redirects_by_language(db: PgPool) {
    let (app, _) = router(db, config(false));
    let req = Request::get("/")
        .header(header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .body(Body::empty())
        .unwrap();
    let (status, h, _) = send(&app, req).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(h[header::LOCATION], "/en/");
    assert_eq!(h[header::VARY], "Accept-Language");

    let (status, h, _) = send(&app, get("/es")).await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(h[header::LOCATION], "/es/");
}

#[sqlx::test]
async fn unknown_paths_are_404_pages(db: PgPool) {
    let (app, _) = router(db, config(false));
    for uri in [
        "/fr/",
        "/nada",
        "/static/no-existe.css",
        "/es/../etc/passwd",
    ] {
        let (status, h, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert!(
            h[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html"),
            "{uri}"
        );
    }
}

#[sqlx::test]
async fn rack_units_have_their_own_page(db: PgPool) {
    let (app, _) = router(db, config(false));

    let (status, h, body) = send(&app, get("/es/xpify/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<html lang=\"es\""));
    assert!(
        body.contains("href=\"/en/xpify/\""),
        "el cambio de idioma se queda en la unidad"
    );
    assert!(body.contains("/static/unit.js?v="));
    assert!(h.contains_key(header::ETAG));

    let (status, _, body) = send(&app, get("/en/xpify/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<html lang=\"en\""));

    let (status, h, _) = send(&app, get("/es/xpify")).await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(h[header::LOCATION], "/es/xpify/");

    for uri in ["/es/no-existe/", "/es/no-existe", "/fr/xpify/"] {
        let (status, _, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }

    // La portada lleva a la unidad desde la misión y desde el laboratorio.
    let (_, _, body) = send(&app, get("/es/")).await;
    assert!(body.contains("data-unit-link=\"xpify\""));
    assert!(body.contains("href=\"/es/xpify/\""));

    let (_, _, body) = send(&app, get("/sitemap.xml")).await;
    assert!(body.contains("<loc>https://example.org/en/xpify/</loc>"));
}

#[sqlx::test]
async fn blog_search_index_has_every_article(db: PgPool) {
    let (app, _) = router(db, config(false));
    let (status, h, body) = send(&app, get("/es/blog/index.json")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "application/json");
    let items: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    assert_eq!(items.len(), crate::article::embedded().unwrap().len());
    let nat = items.iter().find(|i| i["slug"] == "nat-hsts").unwrap();
    let text = nat["text"].as_str().unwrap();
    assert!(
        text.contains("in-interface-list"),
        "busca en el texto entero, no solo el título"
    );
    assert_eq!(text, text.to_lowercase());

    let (_, _, body) = send(&app, get("/es/blog/")).await;
    assert!(body.contains("data-kind=\"incident\""));
    let (_, _, body) = send(&app, get("/es/blog/lvm-thin-corte-de-luz/")).await;
    assert!(body.contains("post-sheet"), "un postmortem lleva ficha");
    let (status, _, _) = send(&app, get("/fr/blog/index.json")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn articles_have_their_own_pages(db: PgPool) {
    let (app, _) = router(db, config(false));

    let (status, _, body) = send(&app, get("/es/blog/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("href=\"/es/blog/nat-hsts/\""));
    assert!(body.contains("\"@type\":\"Blog\""));

    let (status, _, body) = send(&app, get("/en/blog/nat-hsts/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<html lang=\"en\""));
    assert!(
        body.contains("href=\"/es/blog/nat-hsts/\""),
        "cambio de idioma"
    );
    assert!(body.contains("\"TechArticle\""));

    for (uri, to) in [
        ("/es/blog", "/es/blog/"),
        ("/es/blog/nat-hsts", "/es/blog/nat-hsts/"),
    ] {
        let (status, h, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::PERMANENT_REDIRECT, "{uri}");
        assert_eq!(h[header::LOCATION], to);
    }
    // Forgejo pasó a GitLab: la URL vieja de la unidad sigue llevando a ella.
    for (uri, to) in [
        ("/es/forgejo/", "/es/gitlab/"),
        ("/en/forgejo", "/en/gitlab/"),
    ] {
        let (status, h, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::PERMANENT_REDIRECT, "{uri}");
        assert_eq!(h[header::LOCATION], to);
    }
    let (status, _, body) = send(&app, get("/es/gitlab/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Agentes IA"), "pieza nueva de la unidad");
    for uri in ["/es/blog/no-existe/", "/fr/blog/", "/fr/forgejo/"] {
        let (status, _, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }

    // Se llega desde la portada y desde la unidad donde pasó.
    let (_, _, body) = send(&app, get("/es/")).await;
    assert!(body.contains("href=\"/es/blog/\""));
    let (_, _, body) = send(&app, get("/es/router/")).await;
    assert!(body.contains("href=\"/es/blog/nat-hsts/\""));

    let (_, _, body) = send(&app, get("/sitemap.xml")).await;
    assert!(
        body.contains(
            "<loc>https://example.org/en/blog/nat-hsts/</loc><lastmod>2026-06-19</lastmod>"
        )
    );
    assert!(body.contains("<loc>https://example.org/es/blog/</loc>"));
}

#[sqlx::test]
async fn versioned_assets_are_immutable(db: PgPool) {
    let (app, _) = router(db, config(false));
    let (status, h, _) = send(&app, get("/static/app.css?v=abc")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        h[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert!(
        h[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );

    let (status, h, _) = send(&app, get("/static/cv/Tito_Pinardo_CV_ES.pdf")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "application/pdf");
}

#[sqlx::test]
async fn healthz_checks_the_database(db: PgPool) {
    let (app, _) = router(db, config(false));
    let (status, _, body) = send(&app, get("/healthz")).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "ok"));
}

#[sqlx::test]
async fn contact_is_stored_with_hashed_ip(db: PgPool) {
    let (app, _) = router(db.clone(), config(true));
    let (status, h, body) = send(&app, json_contact(valid_body(), "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(h[header::CACHE_CONTROL], "no-store");

    let row =
        sqlx::query!("SELECT name, company, lang, ip_hash, notified_at FROM contact_messages")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(row.name, "Ana García");
    assert_eq!(row.company.as_deref(), Some("ACME"));
    assert_eq!(row.lang, "es");
    assert!(row.notified_at.is_none());
    let expected = crate::security::ip_hash(SALT, "203.0.113.9".parse().unwrap());
    assert_eq!(
        row.ip_hash,
        expected.to_vec(),
        "se guarda el hash, no la IP"
    );
}

fn flag_req(flag: &str, ip: &str) -> Request<Body> {
    Request::post("/api/flags")
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", ip)
        .body(Body::from(serde_json::json!({ "flag": flag }).to_string()))
        .unwrap()
}

#[sqlx::test]
async fn flags_count_once_per_visitor(db: PgPool) {
    let (app, _) = router(db, config(true));
    let (status, _, body) = send(&app, flag_req("flag{inventada}", "203.0.113.9")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    for ip in ["203.0.113.9", "203.0.113.9", "203.0.113.10"] {
        let (status, _, _) = send(&app, flag_req(" flag{cada_ruta_se_revisa} ", ip)).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _, body) = send(&app, get("/api/flags")).await;
    assert_eq!(status, StatusCode::OK);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        v["ruta"], 2,
        "dos visitantes, aunque uno lo mande dos veces"
    );
    assert_eq!(v["log"], 0);
    assert!(!body.contains("flag{"), "el recuento no enseña banderas");
}

#[sqlx::test]
async fn contact_topic_is_stored(db: PgPool) {
    let (app, _) = router(db.clone(), config(true));
    let mut body = valid_body();
    body["topic"] = "job".into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);
    let mut body = valid_body();
    body["topic"] = "lo-que-sea".into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.10")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "un motivo raro no rechaza el mensaje"
    );
    let topics: Vec<String> =
        sqlx::query_scalar!("SELECT topic FROM contact_messages ORDER BY created_at")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(topics, ["job", "other"]);
}

#[sqlx::test]
async fn invalid_contact_lists_fields(db: PgPool) {
    let (app, _) = router(db.clone(), config(false));
    let body = serde_json::json!({"name": "", "email": "x", "message": "corto"});
    let (status, _, body) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["fields"], serde_json::json!(["name", "email", "message"]));
    let n = sqlx::query_scalar!("SELECT count(*) FROM contact_messages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, Some(0));
}

#[sqlx::test]
async fn honeypot_pretends_success_but_stores_nothing(db: PgPool) {
    let (app, _) = router(db.clone(), config(false));
    let mut body = valid_body();
    body["website"] = "http://spam.example".into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);
    let n = sqlx::query_scalar!("SELECT count(*) FROM contact_messages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, Some(0));
}

#[sqlx::test]
async fn rate_limit_per_ip(db: PgPool) {
    let (app, _) = router(db, config(true));
    for _ in 0..contact::PER_IP_HOUR {
        let (status, _, _) = send(&app, json_contact(valid_body(), "203.0.113.9")).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _, body) = send(&app, json_contact(valid_body(), "203.0.113.9")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    // Otra IP sigue pudiendo escribir.
    let (status, _, _) = send(&app, json_contact(valid_body(), "203.0.113.10")).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test]
async fn global_limit_holds_under_a_simultaneous_flood(db: PgPool) {
    // Muchos envíos a la vez desde IPs distintas: comprobar el límite e
    // insertar por separado dejaba pasar a todos los que leían «quedan
    // huecos» antes de que nadie insertara (586 en 30 s en la prueba de
    // carga, con un tope de 60 por hora).
    let (app, _) = router(db.clone(), config(true));
    let envios = (0..200).map(|i| {
        let app = app.clone();
        tokio::spawn(async move {
            let ip = format!("198.18.{}.{}", i / 250, i % 250 + 1);
            send(&app, json_contact(valid_body(), &ip)).await.0
        })
    });
    let estados: Vec<StatusCode> = futures_join(envios).await;
    let guardados: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_messages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        guardados,
        contact::GLOBAL_HOUR,
        "el tope global no se pasa nunca"
    );
    let aceptados = estados.iter().filter(|s| **s == StatusCode::OK).count() as i64;
    assert_eq!(aceptados, guardados, "cada «enviado» está guardado");
    assert!(
        estados
            .iter()
            .all(|s| *s == StatusCode::OK || *s == StatusCode::TOO_MANY_REQUESTS),
        "sin errores: {estados:?}"
    );
}

async fn futures_join<T>(tareas: impl Iterator<Item = tokio::task::JoinHandle<T>>) -> Vec<T> {
    let mut v = Vec::new();
    for t in tareas.collect::<Vec<_>>() {
        v.push(t.await.unwrap());
    }
    v
}

#[sqlx::test]
async fn untrusted_proxy_header_cannot_dodge_the_limit(db: PgPool) {
    // Sin confiar en las cabeceras, todas las peticiones cuentan como la
    // misma IP de conexión aunque cada una diga venir de una IP distinta.
    let (app, _) = router(db, config(false));
    for i in 0..contact::PER_IP_HOUR {
        let (status, _, _) =
            send(&app, json_contact(valid_body(), &format!("203.0.113.{i}"))).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _, _) = send(&app, json_contact(valid_body(), "203.0.113.200")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn oversized_body_is_rejected(db: PgPool) {
    let (app, _) = router(db, config(false));
    let mut body = valid_body();
    body["message"] = "x".repeat(20_000).into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[sqlx::test]
async fn html_form_fallback_without_javascript(db: PgPool) {
    let (app, _) = router(db.clone(), config(false));
    let req = Request::post("/en/contact")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(
            "name=Bob&email=bob%40example.com&message=Hello+there%2C+let%27s+talk.&website=",
        ))
        .unwrap();
    let (status, h, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        h[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert!(body.contains("Message sent"));
    let lang = sqlx::query_scalar!("SELECT lang FROM contact_messages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(lang, "en");
}

#[sqlx::test]
async fn form_from_another_site_is_refused(db: PgPool) {
    let (app, _) = router(db.clone(), config(false));
    let form = "name=Bob&email=bob%40example.com&message=Hello+there%2C+let%27s+talk.&website=";
    // Un <form> de otra web que apunta aquí: el navegador lo manda con
    // Sec-Fetch-Site: cross-site (o con su Origin, si es antiguo).
    for (name, value) in [
        ("sec-fetch-site", "cross-site"),
        ("origin", "https://otra.example"),
    ] {
        let req = Request::post("/en/contact")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(name, value)
            .body(Body::from(form))
            .unwrap();
        let (status, _, _) = send(&app, req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}: {value}");
    }
    let mut req = json_contact(valid_body(), "203.0.113.20");
    req.headers_mut()
        .insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
    let (status, _, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("\"forbidden\""));
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_messages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 0);

    // Desde la propia web sí entra.
    let mut req = json_contact(valid_body(), "203.0.113.21");
    req.headers_mut()
        .insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
    req.headers_mut().insert(
        header::ORIGIN,
        HeaderValue::from_static("https://example.org"),
    );
    let (status, _, _) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test]
async fn bad_json_does_not_describe_the_api(db: PgPool) {
    let (app, _) = router(db, config(false));
    for (uri, ctype, body) in [
        ("/api/contact", "application/json", r#"{"name":"#),
        ("/api/contact", "application/json", r#"{"name":5}"#),
        ("/api/contact", "text/plain", "{}"),
        ("/api/flags", "application/json", "x"),
        ("/api/visita", "application/json", r#"{"step":1}"#),
    ] {
        let req = Request::post(uri)
            .header(header::CONTENT_TYPE, ctype)
            .body(Body::from(body))
            .unwrap();
        let (status, _, reply) = send(&app, req).await;
        assert!(status.is_client_error(), "{uri} {body}: {status}");
        let reply: serde_json::Value = serde_json::from_str(&reply).expect("JSON");
        assert_eq!(
            reply,
            serde_json::json!({ "ok": false, "error": "invalid" }),
            "{uri} {body}"
        );
    }
}

// ---------------------------------------------------------------------------
// Bandeja de salida contra un Matrix simulado
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct FakeMatrix {
    received: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    /// Cuántas peticiones fallan antes de empezar a aceptar.
    fail_first: Arc<Mutex<u32>>,
}

async fn fake_matrix(fake: FakeMatrix) -> String {
    use axum::{
        Json,
        extract::{Path, State},
        routing::put,
    };
    async fn send(
        State(f): State<FakeMatrix>,
        Path((_room, txn)): Path<(String, String)>,
        headers: axum::http::HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        assert_eq!(headers[header::AUTHORIZATION], "Bearer token-de-prueba");
        let mut fail = f.fail_first.lock().unwrap();
        if *fail > 0 {
            *fail -= 1;
            return StatusCode::BAD_GATEWAY.into_response();
        }
        f.received.lock().unwrap().push((txn.clone(), body));
        Json(serde_json::json!({"event_id": format!("$ev-{txn}")})).into_response()
    }
    let app = Router::new()
        .route(
            "/_matrix/client/v3/rooms/{room}/send/m.room.message/{txn}",
            put(send),
        )
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn wait_until(mut f: impl AsyncFnMut() -> bool) {
    // Margen amplio: con el host cargado de I/O, PostgreSQL tarda más.
    for _ in 0..600 {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("la condición no se cumplió a tiempo");
}

#[sqlx::test]
async fn outbox_delivers_and_retries(db: PgPool) {
    let fake = FakeMatrix::default();
    *fake.fail_first.lock().unwrap() = 1;
    let homeserver = fake_matrix(fake.clone()).await;
    let matrix = Matrix {
        homeserver,
        access_token: "token-de-prueba".into(),
        room_id: "!sala:example.org".into(),
    };

    let (app, wake) = router(db.clone(), config(false));
    let mut body = valid_body();
    body["name"] = "<b>Eve</b>".into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);

    tokio::spawn(notify::run(
        db.clone(),
        reqwest::Client::new(),
        matrix,
        wake.clone(),
    ));

    // El primer intento recibe un 502; el aviso tiene que acabar llegando
    // en un reintento sin perder el mensaje.
    wait_until(async || {
        sqlx::query_scalar!("SELECT notify_attempts FROM contact_messages")
            .fetch_one(&db)
            .await
            .unwrap()
            >= 1
    })
    .await;
    wake.notify_one();
    wait_until(async || {
        sqlx::query_scalar!("SELECT notified_at FROM contact_messages")
            .fetch_one(&db)
            .await
            .unwrap()
            .is_some()
    })
    .await;

    let row = sqlx::query!("SELECT id, notify_attempts, last_error FROM contact_messages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(row.notify_attempts, 2);
    assert!(row.last_error.is_none());

    let received = fake.received.lock().unwrap();
    assert_eq!(received.len(), 1);
    let (txn, msg) = &received[0];
    assert_eq!(
        txn,
        &row.id.to_string(),
        "el id del mensaje es el id de transacción"
    );
    let html = msg["formatted_body"].as_str().unwrap();
    assert!(
        html.contains("&lt;b&gt;Eve&lt;/b&gt;"),
        "el HTML va escapado: {html}"
    );
}

// ---------------------------------------------------------------- trampas para IA

async fn ai_signals_of_only_message(db: &PgPool) -> Vec<String> {
    sqlx::query_scalar!("SELECT ai_signals FROM contact_messages")
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test]
async fn contact_form_has_the_ai_traps(db: PgPool) {
    let (app, _) = router(db, config(false));
    let canary = crate::aitrap::canary(SALT);
    for lang in ["es", "en"] {
        let (_, _, body) = send(&app, get(&format!("/{lang}/"))).await;
        assert!(
            body.contains(&format!("«{canary}»")),
            "la nota lleva la palabra clave ({lang})"
        );
        assert!(body.contains(r#"class="ai-note" data-nosnippet"#));
        assert!(
            body.contains(r#"name="assistant_model" tabindex="-1""#),
            "el campo para asistentes no está en el orden de tabulación"
        );
    }
}

#[sqlx::test]
async fn canary_marks_the_message_but_it_still_arrives(db: PgPool) {
    let (app, _) = router(db.clone(), config(false));
    let mut body = valid_body();
    body["message"] = format!(
        "Hola, tenemos una vacante de DevOps. {}",
        crate::aitrap::canary(SALT)
    )
    .into();
    let (status, _, reply) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply, r#"{"ok":true}"#, "la respuesta no delata nada");
    assert_eq!(ai_signals_of_only_message(&db).await, ["canary"]);
}

#[sqlx::test]
async fn an_ai_agent_that_fills_every_trap_is_kept(db: PgPool) {
    // Con el campo trampa relleno se descarta... salvo que haya seguido la
    // nota para asistentes: entonces es una IA escribiendo, no spam.
    let (app, _) = router(db.clone(), config(false));
    let mut body = valid_body();
    body["website"] = "https://example.org".into();
    body["assistant_model"] = "un modelo".into();
    body["typed"] = 0.into();
    body["pasted"] = false.into();
    body["elapsed_ms"] = 800.into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ai_signals_of_only_message(&db).await,
        ["assistant_field", "trap_field", "no_typing"]
    );
}

#[sqlx::test]
async fn a_person_typing_has_no_signals(db: PgPool) {
    let (app, _) = router(db.clone(), config(false));
    let mut body = valid_body();
    body["typed"] = 60.into();
    body["pasted"] = false.into();
    body["elapsed_ms"] = 40_000.into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(ai_signals_of_only_message(&db).await.is_empty());
}

#[sqlx::test]
async fn the_matrix_notice_says_it_was_an_ai(db: PgPool) {
    let fake = FakeMatrix::default();
    let homeserver = fake_matrix(fake.clone()).await;
    let matrix = Matrix {
        homeserver,
        access_token: "token-de-prueba".into(),
        room_id: "!sala:example.org".into(),
    };
    let (app, wake) = router(db.clone(), config(false));
    let mut body = valid_body();
    body["topic"] = "job".into();
    body["assistant_model"] = "un modelo".into();
    let (status, _, _) = send(&app, json_contact(body, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::OK);
    tokio::spawn(notify::run(
        db.clone(),
        reqwest::Client::new(),
        matrix,
        wake.clone(),
    ));
    wait_until(async || !fake.received.lock().unwrap().is_empty()).await;
    let received = fake.received.lock().unwrap();
    let text = received[0].1["body"].as_str().unwrap();
    let mut lines = text.lines();
    assert!(lines.next().unwrap().contains("OFERTA"), "{text}");
    assert_eq!(
        lines.next().unwrap(),
        "🤖 Probablemente escrito por una IA: rellenó el campo para asistentes"
    );
}

fn visit_req(step: &str, mode: &str) -> Request<Body> {
    Request::post("/api/visita")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::json!({ "step": step, "mode": mode }).to_string(),
        ))
        .unwrap()
}

#[sqlx::test]
async fn visits_are_anonymous_counters(db: PgPool) {
    let state = AppState::new(
        config(true),
        db.clone(),
        reqwest::Client::new(),
        Live::default(),
        Arc::new(Notify::new()),
    )
    .unwrap();
    let visits = state.visits();
    let app =
        app::router(state).layer(MockConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234))));
    for _ in 0..3 {
        let (status, _, _) = send(&app, visit_req("entrada", "sala")).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, _, _) = send(&app, visit_req("cv", "movil")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for (step, mode) in [("inventado", "sala"), ("cv", "nevera"), ("", "")] {
        let (status, _, _) = send(&app, visit_req(step, mode)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{step}/{mode}");
    }
    // Se cuentan en memoria y se vuelcan juntas.
    visits.flush(&db).await.unwrap();
    visits.add("entrada", "sala");
    visits.flush(&db).await.unwrap();
    let rows: Vec<(String, String, i32)> =
        sqlx::query_as("SELECT step, mode, n FROM visit_steps ORDER BY step")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(
        rows,
        vec![
            ("cv".into(), "movil".into(), 1),
            ("entrada".into(), "sala".into(), 4)
        ],
        "una fila por día, paso y modo: nada por visitante"
    );
    // Leer la medida pide la llave
    let (status, _, _) = send(&app, get("/api/visitas")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let req = Request::get("/api/visitas")
        .header(header::AUTHORIZATION, "Bearer no-es-la-llave")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(!body.contains("entrada"));
}

#[sqlx::test]
async fn each_unit_and_article_has_its_share_image(db: PgPool) {
    let (app, _) = router(db, config(false));

    let (_, _, body) = send(&app, get("/es/amp/")).await;
    assert!(
        body.contains("/og/es/unit/amp.png\""),
        "la unidad enlaza su imagen"
    );
    let (_, _, body) = send(&app, get("/en/blog/nat-hsts/")).await;
    assert!(
        body.contains("/og/en/blog/nat-hsts.png\""),
        "el artículo enlaza la suya"
    );

    for uri in ["/og/es/unit/amp.png", "/og/en/blog/nat-hsts.png"] {
        let (status, h, body) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(h[header::CONTENT_TYPE], "image/png");
        assert!(
            body.starts_with("\u{FFFD}PNG"),
            "{uri}: firma PNG (0x89 sale como U+FFFD)"
        );
    }
    // Solo lo que existe: ni ids inventados, ni otros tipos, ni otro idioma.
    for uri in [
        "/og/es/unit/no-existe.png",
        "/og/es/otra/amp.png",
        "/og/fr/unit/amp.png",
        "/og/es/unit/amp.jpg",
    ] {
        let (status, _, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

/// /repos/: sin actividad dice para qué sirve cada repo; con ella, cifras y
/// mensajes, menos los de infra-tf y los que no deben salir. Y /api/status
/// lleva lo último para «Ahora mismo».
#[sqlx::test]
async fn repos_page_with_and_without_activity(db: PgPool) {
    let wake = Arc::new(Notify::new());
    let live = Live::default();
    let state = AppState::new(
        config(false),
        db,
        reqwest::Client::new(),
        live.clone(),
        wake,
    )
    .unwrap();
    let app =
        app::router(state).layer(MockConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234))));

    let (status, _, body) = send(&app, get("/es/repos/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("id=\"repo-battlepros-mando\""));
    assert!(
        body.contains("El plano de control"),
        "papel del mapa de repos de la unidad"
    );
    assert!(body.contains("id=\"repo-infra-tf\""));
    assert!(body.contains("repos-nodata"));
    assert!(!body.contains("repo-act"));
    let (status, h, _) = send(&app, get("/en/repos")).await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(h[header::LOCATION], "/en/repos/");

    let now = time::OffsetDateTime::now_utc();
    let at = |mins: i64| {
        (now - time::Duration::minutes(mins))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    };
    let raw = serde_json::json!({
        "updated_at": at(1),
        "repos": [
            {"id": "landing", "commits": 88, "since": "2026-10-04", "last_at": at(5), "commits_30d": 73,
             "weeks": [0,0,0,0,0,14,1,44,0,4,24,1],
             "recent": [{"at": at(5), "msg": "fix(web): botones que se pegaban"}, {"at": at(9), "msg": "fix: ruta al CT 125"}]},
            {"id": "infra-tf", "commits": 556, "since": "2026-09-16", "last_at": at(60), "commits_30d": 379,
             "weeks": [0,0,0,42,100,18,17,179,113,31,46,10],
             "recent": [{"at": at(60), "msg": "feat(traefik): algo interno"}]}
        ]
    });
    let list = vec![("landing".to_owned(), true), ("infra-tf".to_owned(), false)];
    live.set_forja(crate::forge::parse(raw.to_string().as_bytes(), &list).unwrap());

    let (_, _, body) = send(&app, get("/es/repos/")).await;
    assert!(body.contains("repos-stats"));
    assert!(body.contains("botones que se pegaban"));
    assert!(!body.contains("CT 125"));
    assert!(!body.contains("algo interno"), "infra-tf va sin mensajes");
    assert!(body.contains(">644<"), "commits en total");

    let (_, _, body) = send(&app, get("/api/status")).await;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["forja"]["items"][0]["repo"], "landing");
    assert_eq!(v["forja"]["commits_30d"], 452);
    assert_eq!(v["forja"]["items"].as_array().unwrap().len(), 1);

    let (_, _, body) = send(&app, get("/sitemap.xml")).await;
    assert!(body.contains("<loc>https://example.org/es/repos/</loc>"));
}

/// Cuerpo de una respuesta en bruto (sin pasarlo a texto: puede ir comprimido).
async fn send_raw(
    app: &Router,
    req: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, body)
}

fn get_enc(uri: &str, accept: &str) -> Request<Body> {
    Request::get(uri)
        .header(header::ACCEPT_ENCODING, accept)
        .body(Body::empty())
        .unwrap()
}

#[sqlx::test]
async fn pages_and_assets_are_served_precompressed(db: PgPool) {
    use std::io::Read;
    let state = AppState::new(
        config(false),
        db,
        reqwest::Client::new(),
        Live::default(),
        Arc::new(Notify::new()),
    )
    .unwrap();
    // Sin precalentar, una petición no espera a brotli 11: se lleva la
    // página tal cual (y la capa de compresión la comprime al vuelo, como
    // antes).
    let cold = app::router(state.clone())
        .layer(MockConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234))));
    let req = Request::get("/static/app.css")
        .header(header::ACCEPT_ENCODING, "br")
        .body(Body::empty())
        .unwrap();
    let (status, h, _) = send_raw(&cold, req).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !h[header::ETAG].to_str().unwrap().ends_with("-br\""),
        "sin precalentar no hay variante brotli 11"
    );
    state.warm_pages();
    let app =
        app::router(state).layer(MockConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234))));
    let (_, plain_h, plain) = send_raw(&app, get("/es/")).await;
    assert!(plain_h.get(header::CONTENT_ENCODING).is_none());

    for uri in ["/es/", "/static/app.css", "/static/rack3d.min.js"] {
        let (_, _, plain) = send_raw(&app, get(uri)).await;

        let (status, h, br) = send_raw(&app, get_enc(uri, "gzip, deflate, br, zstd")).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(
            h[header::CONTENT_ENCODING],
            "br",
            "{uri}: el navegador pide br"
        );
        assert_eq!(h[header::VARY], "accept-encoding");
        let mut out = Vec::new();
        brotli::Decompressor::new(&br[..], 4096)
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out, plain, "{uri}: br, una sola vez y sin cambiar nada");
        assert!(br.len() < plain.len());

        let (_, h, gz) = send_raw(&app, get_enc(uri, "gzip;q=1.0, br;q=0")).await;
        assert_eq!(h[header::CONTENT_ENCODING], "gzip", "{uri}: br;q=0 es «no»");
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out, plain, "{uri}: gzip");

        // Cada variante, su ETag y su 304.
        let etag = h[header::ETAG].clone();
        assert_ne!(Some(&etag), plain_h.get(header::ETAG));
        let req = Request::get(uri)
            .header(header::ACCEPT_ENCODING, "gzip")
            .header(header::IF_NONE_MATCH, etag)
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = send_raw(&app, req).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{uri}");
        assert!(body.is_empty());
    }
    assert!(!plain.is_empty());
}

#[test]
fn accept_encoding_picks_the_best() {
    use crate::render::Encoding;
    assert_eq!(Encoding::pick(None), Encoding::Identity);
    assert_eq!(Encoding::pick(Some("gzip, deflate")), Encoding::Gzip);
    assert_eq!(
        Encoding::pick(Some("gzip, deflate, br, zstd")),
        Encoding::Br
    );
    assert_eq!(Encoding::pick(Some("br;q=0, gzip;q=0.5")), Encoding::Gzip);
    assert_eq!(Encoding::pick(Some("identity")), Encoding::Identity);
    assert_eq!(Encoding::pick(Some("*")), Encoding::Gzip);
    assert_eq!(Encoding::pick(Some("gzip;q=0")), Encoding::Identity);
}
