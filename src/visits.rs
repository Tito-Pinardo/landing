//! Medida anónima de visitas: contadores por día, paso y modo
//! (`visit_steps`).
//!
//! Cada `POST /api/visita` solo suma en memoria; una tarea lo vuelca a la
//! base cada [`EVERY`] con un único UPSERT. Antes cada visita era una
//! escritura con su espera a disco sobre la misma fila: a unas 100 por
//! segundo se agotaban las conexiones de la base y con ellas el resto de la
//! web (prueba de carga con k6, `tools/carga/`). Si el proceso muere de
//! golpe se pierden como mucho unos segundos de cuenta; al pararse bien
//! vuelca lo que tenga.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use sqlx::PgPool;

/// Cada cuánto se vuelca a la base.
pub const EVERY: Duration = Duration::from_secs(5);

/// Tope por fila y día: si alguien se pone a inflar la cuenta, no crece sin
/// fin (y se nota en el salto).
pub const CAP: i32 = 100_000;

#[derive(Default)]
pub struct Visits {
    pending: Mutex<HashMap<(&'static str, &'static str), i32>>,
}

impl Visits {
    /// Suma una visita. `step` y `mode` son de las listas fijas de la web.
    pub fn add(&self, step: &'static str, mode: &'static str) {
        self.merge([((step, mode), 1)]);
    }

    fn merge(&self, counts: impl IntoIterator<Item = ((&'static str, &'static str), i32)>) {
        let mut p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        for (k, n) in counts {
            let v = p.entry(k).or_insert(0);
            *v = v.saturating_add(n).min(CAP);
        }
    }

    /// Vuelca lo pendiente en una sola sentencia. Si falla, lo devuelve a
    /// memoria para la próxima vez.
    pub async fn flush(&self, db: &PgPool) -> sqlx::Result<()> {
        let batch: Vec<_> = {
            let mut p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            p.drain().collect()
        };
        if batch.is_empty() {
            return Ok(());
        }
        let steps: Vec<&str> = batch.iter().map(|((s, _), _)| *s).collect();
        let modes: Vec<&str> = batch.iter().map(|((_, m), _)| *m).collect();
        let ns: Vec<i32> = batch.iter().map(|(_, n)| *n).collect();
        let res = sqlx::query(
            "INSERT INTO visit_steps (step, mode, n) \
             SELECT * FROM UNNEST($1::text[], $2::text[], $3::int[]) \
             ON CONFLICT (day, step, mode) DO UPDATE \
             SET n = LEAST(visit_steps.n::bigint + EXCLUDED.n, $4)::int",
        )
        .bind(&steps)
        .bind(&modes)
        .bind(&ns)
        .bind(CAP)
        .execute(db)
        .await;
        if res.is_err() {
            self.merge(batch);
        }
        res.map(|_| ())
    }

    /// Vuelca cada [`EVERY`] para siempre.
    pub async fn run(&self, db: PgPool) {
        let mut tick = tokio::time::interval(EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = self.flush(&db).await {
                tracing::error!(error = %e, "no se pudieron guardar las visitas (se reintenta)");
            }
        }
    }
}
