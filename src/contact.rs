//! Formulario de contacto: validación, límites de envío y guardado.

use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::content::Lang;

/// Envíos permitidos por IP en una hora y en un día.
pub const PER_IP_HOUR: i64 = 3;
pub const PER_IP_DAY: i64 = 10;
/// Tope global por hora: frena una inundación desde muchas IPs.
pub const GLOBAL_HOUR: i64 = 60;

#[derive(Debug, Deserialize)]
pub struct ContactForm {
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub company: String,
    pub message: String,
    /// Motivo: `job`, `project`, `homelab` u `other`.
    #[serde(default)]
    pub topic: String,
    /// Campo trampa: invisible para personas, los bots lo rellenan.
    #[serde(default)]
    pub website: String,
    /// Campo para asistentes de IA: invisible, pide el nombre del modelo
    /// (ver `aitrap`).
    #[serde(default)]
    pub assistant_model: String,
    /// Medidas del navegador, solo con JavaScript: teclas pulsadas en el
    /// formulario, si se pegó algo y milisegundos desde la primera vez que se
    /// entró en un campo hasta el envío.
    #[serde(default)]
    pub typed: Option<u32>,
    #[serde(default)]
    pub pasted: Option<bool>,
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
    /// Token de Turnstile (lo añade el widget de Cloudflare).
    #[serde(default, rename = "cf-turnstile-response")]
    pub turnstile_token: String,
}

/// Mensaje ya validado y normalizado.
#[derive(Debug, PartialEq, Eq)]
pub struct NewMessage {
    pub name: String,
    pub email: String,
    pub company: Option<String>,
    pub message: String,
    pub topic: Topic,
}

/// Por qué escribe: decide cómo llega el aviso a Matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Job,
    Project,
    Homelab,
    Other,
}

impl Topic {
    pub const ALL: [Topic; 4] = [Topic::Job, Topic::Project, Topic::Homelab, Topic::Other];

    pub fn code(self) -> &'static str {
        match self {
            Topic::Job => "job",
            Topic::Project => "project",
            Topic::Homelab => "homelab",
            Topic::Other => "other",
        }
    }

    /// Lo que no se reconoce cuenta como «otro»: el motivo es una ayuda, no
    /// un motivo para rechazar un mensaje.
    pub fn parse(s: &str) -> Topic {
        Topic::ALL
            .into_iter()
            .find(|t| t.code() == s.trim())
            .unwrap_or(Topic::Other)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Name,
    Email,
    Company,
    Message,
}

impl Invalid {
    pub fn field(&self) -> &'static str {
        match self {
            Invalid::Name => "name",
            Invalid::Email => "email",
            Invalid::Company => "company",
            Invalid::Message => "message",
        }
    }
}

impl ContactForm {
    pub fn is_spam_trap(&self) -> bool {
        !self.website.trim().is_empty()
    }

    pub fn validate(&self) -> Result<NewMessage, Vec<Invalid>> {
        let name = clean_line(&self.name);
        let email = self.email.trim().to_owned();
        let company = clean_line(&self.company);
        let message = self.message.trim().replace("\r\n", "\n");

        let mut errors = Vec::new();
        if !(1..=100).contains(&name.chars().count()) {
            errors.push(Invalid::Name);
        }
        if !valid_email(&email) {
            errors.push(Invalid::Email);
        }
        if company.chars().count() > 120 {
            errors.push(Invalid::Company);
        }
        if !(10..=5000).contains(&message.chars().count()) {
            errors.push(Invalid::Message);
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(NewMessage {
            name,
            email,
            company: (!company.is_empty()).then_some(company),
            message,
            topic: Topic::parse(&self.topic),
        })
    }
}

/// Una línea: sin saltos ni caracteres de control, espacios colapsados.
fn clean_line(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Comprobación deliberadamente sencilla: la única validación real de un
/// correo es contestarlo. Esto solo descarta lo que seguro no lo es.
fn valid_email(email: &str) -> bool {
    if email.len() > 254 || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((local, domain)) = email.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}

#[derive(Debug, PartialEq, Eq)]
pub enum Limit {
    Ok,
    /// Esta IP ya ha mandado lo que puede.
    Ip,
    /// Entre todas, el tope de la hora.
    Global,
}

/// Cerrojo de la base para guardar mensajes de uno en uno (ver
/// `insert_within_limits`). Un número cualquiera, solo tiene que ser fijo.
const LIMITS_LOCK: i64 = 0x636f_6e74_6163_746f; // "contacto"

/// Fila de escritura dentro del proceso: quien espera para guardar no tiene
/// una conexión de la base cogida mientras tanto (el pool es pequeño).
static ESCRITURA: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Comprueba los límites y guarda el mensaje como una sola operación.
///
/// Comprobar y luego insertar por separado tiene una carrera: con muchos
/// envíos a la vez todos leen «quedan huecos» antes de que ninguno inserte,
/// y el tope global se pasaba (586 en 30 s en la prueba de carga, con un tope
/// de 60 por hora). Por eso la decisión final va en una transacción con un
/// cerrojo de la base (`pg_advisory_xact_lock`): los envíos pasan de uno en
/// uno, también entre procesos y tras un reinicio, y el cerrojo se suelta
/// solo al acabar la transacción. Los que no caben no escriben nada.
///
/// Antes, dos filtros para que una inundación no haga cola en la base:
/// una comprobación sin cerrojo (en paralelo; si ya no cabe, fuera) y la
/// fila del proceso, que no ocupa conexiones de la base mientras espera.
/// La comprobación buena es siempre la de dentro del cerrojo.
pub async fn insert_within_limits(
    db: &PgPool,
    lang: Lang,
    msg: &NewMessage,
    ip_hash: &[u8],
    user_agent: Option<&str>,
    ai_signals: &[&str],
) -> sqlx::Result<Result<Uuid, Limit>> {
    let previa = check_limits(db, ip_hash).await?;
    if !matches!(previa, Limit::Ok) {
        return Ok(Err(previa));
    }
    let _turno = ESCRITURA.lock().await;
    let mut tx = db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(LIMITS_LOCK)
        .execute(&mut *tx)
        .await?;
    let limit = check_limits(&mut *tx, ip_hash).await?;
    if !matches!(limit, Limit::Ok) {
        tx.rollback().await?;
        return Ok(Err(limit));
    }
    let id = insert(&mut *tx, lang, msg, ip_hash, user_agent, ai_signals).await?;
    tx.commit().await?;
    Ok(Ok(id))
}

/// Comprueba los límites con una sola consulta (usa los índices por
/// `(ip_hash, created_at)` y por `created_at`).
async fn check_limits<'e>(db: impl sqlx::PgExecutor<'e>, ip_hash: &[u8]) -> sqlx::Result<Limit> {
    let row = sqlx::query!(
        r#"
        SELECT
            count(*) FILTER (WHERE ip_hash = $1 AND created_at > now() - interval '1 hour') AS "ip_hour!",
            count(*) FILTER (WHERE ip_hash = $1)                                           AS "ip_day!",
            count(*) FILTER (WHERE created_at > now() - interval '1 hour')                AS "global_hour!"
        FROM contact_messages
        WHERE created_at > now() - interval '1 day'
        "#,
        ip_hash,
    )
    .fetch_one(db)
    .await?;

    Ok(if row.global_hour >= GLOBAL_HOUR {
        Limit::Global
    } else if row.ip_hour >= PER_IP_HOUR || row.ip_day >= PER_IP_DAY {
        Limit::Ip
    } else {
        Limit::Ok
    })
}

async fn insert<'e>(
    db: impl sqlx::PgExecutor<'e>,
    lang: Lang,
    msg: &NewMessage,
    ip_hash: &[u8],
    user_agent: Option<&str>,
    ai_signals: &[&str],
) -> sqlx::Result<Uuid> {
    let id = Uuid::new_v4();
    let user_agent = user_agent.map(|ua| ua.chars().take(300).collect::<String>());
    let ai_signals: Vec<String> = ai_signals.iter().map(|s| s.to_string()).collect();
    sqlx::query!(
        r#"
        INSERT INTO contact_messages (id, lang, name, email, company, message, ip_hash, user_agent, topic, ai_signals)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        "#,
        id,
        lang.code(),
        msg.name,
        msg.email,
        msg.company,
        msg.message,
        ip_hash,
        user_agent,
        msg.topic.code(),
        &ai_signals,
    )
    .execute(db)
    .await?;
    Ok(id)
}

/// Borra los mensajes de más de un año que ya se avisaron: no guardo datos
/// personales más tiempo del necesario.
pub async fn purge_old(db: &PgPool) -> sqlx::Result<u64> {
    let res = sqlx::query!(
        "DELETE FROM contact_messages WHERE created_at < now() - interval '365 days' AND notified_at IS NOT NULL"
    )
    .execute(db)
    .await?;
    Ok(res.rows_affected())
}

/// Verifica el token de Turnstile con la API de Cloudflare.
pub async fn verify_turnstile(
    http: &reqwest::Client,
    secret: &str,
    token: &str,
    ip: std::net::IpAddr,
) -> Result<bool, reqwest::Error> {
    #[derive(Deserialize)]
    struct Verify {
        success: bool,
    }
    if token.is_empty() || token.len() > 2048 {
        return Ok(false);
    }
    let res: Verify = http
        .post("https://challenges.cloudflare.com/turnstile/v0/siteverify")
        .form(&[
            ("secret", secret),
            ("response", token),
            ("remoteip", &ip.to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(res.success)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(name: &str, email: &str, message: &str) -> ContactForm {
        ContactForm {
            name: name.into(),
            email: email.into(),
            company: String::new(),
            message: message.into(),
            topic: String::new(),
            website: String::new(),
            assistant_model: String::new(),
            typed: None,
            pasted: None,
            elapsed_ms: None,
            turnstile_token: String::new(),
        }
    }

    #[test]
    fn valid_message_is_normalised() {
        let mut f = form(
            "  Ana \n  García ",
            " ana@example.com ",
            "Hola, tenemos una vacante para ti.\r\n",
        );
        f.company = "  ACME\tS.L. ".into();
        let m = f.validate().unwrap();
        assert_eq!(m.name, "Ana García");
        assert_eq!(m.email, "ana@example.com");
        assert_eq!(m.company.as_deref(), Some("ACME S.L."));
        assert_eq!(m.message, "Hola, tenemos una vacante para ti.");
    }

    #[test]
    fn empty_company_is_none() {
        let m = form("Ana", "ana@example.com", "Mensaje suficientemente largo")
            .validate()
            .unwrap();
        assert_eq!(m.company, None);
    }

    #[test]
    fn invalid_fields_are_all_reported() {
        let errs = form("", "no-es-un-correo", "corto").validate().unwrap_err();
        assert_eq!(errs, vec![Invalid::Name, Invalid::Email, Invalid::Message]);
    }

    #[test]
    fn email_checks() {
        for ok in ["a@b.co", "nombre.apellido+tag@empresa.es"] {
            assert!(valid_email(ok), "{ok}");
        }
        for bad in [
            "", "a@b", "@b.co", "a@.co", "a@b.", "a@b..co", "a b@c.co", "a@b.co\n",
        ] {
            assert!(!valid_email(bad), "{bad:?}");
        }
    }

    #[test]
    fn limits_are_measured_in_chars_not_bytes() {
        let name = "ñ".repeat(100);
        assert!(
            form(&name, "a@b.co", "Mensaje suficientemente largo")
                .validate()
                .is_ok()
        );
        let name = "ñ".repeat(101);
        assert_eq!(
            form(&name, "a@b.co", "Mensaje suficientemente largo")
                .validate()
                .unwrap_err(),
            vec![Invalid::Name]
        );
    }

    #[test]
    fn topic_falls_back_to_other() {
        let mut f = form("Ana", "a@b.co", "Mensaje suficientemente largo");
        assert_eq!(f.validate().unwrap().topic, Topic::Other);
        f.topic = "job".into();
        assert_eq!(f.validate().unwrap().topic, Topic::Job);
        f.topic = "<script>".into();
        assert_eq!(f.validate().unwrap().topic, Topic::Other);
    }

    #[test]
    fn honeypot() {
        let mut f = form("Ana", "a@b.co", "Mensaje suficientemente largo");
        assert!(!f.is_spam_trap());
        f.website = "http://spam".into();
        assert!(f.is_spam_trap());
    }
}

/// Lo último que dijo la base sobre los límites, para no preguntarle otra
/// vez lo mismo: si una IP (o todas) ya estaba en el tope, los envíos de los
/// próximos [`Blocked::FOR`] se rechazan sin consultarla. Una inundación de
/// formularios ya no le cuesta una consulta por envío a la base (prueba de
/// carga con k6). La base sigue mandando: lo que no está aquí se le
/// pregunta.
#[derive(Default)]
pub struct Blocked {
    inner: std::sync::Mutex<BlockedInner>,
}

#[derive(Default)]
struct BlockedInner {
    global_until: Option<std::time::Instant>,
    ips: std::collections::HashMap<[u8; 32], std::time::Instant>,
}

impl Blocked {
    pub const FOR: std::time::Duration = std::time::Duration::from_secs(60);
    /// Tope de IPs recordadas (una inundación desde muchas IPs no hace
    /// crecer esto sin fin).
    const MAX_IPS: usize = 10_000;

    /// ¿Se sabe ya que este envío no cabe?
    pub fn known(&self, ip_hash: &[u8; 32]) -> bool {
        let now = std::time::Instant::now();
        let mut b = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if b.global_until.is_some_and(|t| t > now) {
            return true;
        }
        match b.ips.get(ip_hash) {
            Some(t) if *t > now => true,
            Some(_) => {
                b.ips.remove(ip_hash);
                false
            }
            None => false,
        }
    }

    /// Apunta lo que ha dicho la base.
    pub fn remember(&self, ip_hash: &[u8; 32], limit: &Limit) {
        let until = std::time::Instant::now() + Self::FOR;
        let mut b = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match limit {
            Limit::Ok => {}
            Limit::Global => b.global_until = Some(until),
            Limit::Ip => {
                if b.ips.len() >= Self::MAX_IPS {
                    let now = std::time::Instant::now();
                    b.ips.retain(|_, t| *t > now);
                }
                if b.ips.len() < Self::MAX_IPS {
                    b.ips.insert(*ip_hash, until);
                }
            }
        }
    }
}

#[cfg(test)]
mod blocked_tests {
    use super::{Blocked, Limit};

    #[test]
    fn remembers_what_the_database_said() {
        let b = Blocked::default();
        let (a, z) = ([1u8; 32], [2u8; 32]);
        assert!(!b.known(&a), "sin saber nada, se pregunta a la base");
        b.remember(&a, &Limit::Ok);
        assert!(!b.known(&a));
        b.remember(&a, &Limit::Ip);
        assert!(b.known(&a), "esa IP ya está en el tope");
        assert!(!b.known(&z), "otra IP no");
        b.remember(&z, &Limit::Global);
        assert!(b.known(&[3u8; 32]), "con el tope global, nadie");
    }
}
