//! Diario en SQLite: cada paso se apunta antes y después. Con él se sabe qué quedó a medias tras un
//! corte, y sirve de historial.

use super::{conseguida, Desenlace, Fin, Orden, Real};
use crate::datos::{Datos, Resultado1};
use crate::modelo::Aviso;
use crate::util::ahora;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const TABLAS: &str = "
    CREATE TABLE IF NOT EXISTS lotes(id INTEGER PRIMARY KEY AUTOINCREMENT, inicio INTEGER NOT NULL, fin INTEGER);
    CREATE TABLE IF NOT EXISTS pasos(lote INTEGER NOT NULL REFERENCES lotes(id), n INTEGER NOT NULL, orden TEXT NOT NULL, paso TEXT NOT NULL, fin TEXT, momento INTEGER NOT NULL, PRIMARY KEY(lote, n)) WITHOUT ROWID;";

/// Lotes que se conservan en el historial.
const LOTES: i64 = 200;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Paso {
    Pendiente,
    Descargando,
    Descargada,
    Instalando,
    Terminada,
}

impl Paso {
    fn texto(self) -> &'static str {
        match self {
            Self::Pendiente => "pendiente",
            Self::Descargando => "descargando",
            Self::Descargada => "descargada",
            Self::Instalando => "instalando",
            Self::Terminada => "terminada",
        }
    }
    fn leer(t: &str) -> Self {
        match t {
            "pendiente" => Self::Pendiente,
            "descargando" => Self::Descargando,
            "descargada" => Self::Descargada,
            "terminada" => Self::Terminada,
            // Ante un valor raro, lo más prudente: pudo quedar a medio instalar.
            _ => Self::Instalando,
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Registro {
    pub n: usize,
    pub orden: Orden,
    pub paso: Paso,
    pub fin: Option<Fin>,
    pub momento: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct LoteGuardado {
    pub id: i64,
    pub inicio: i64,
    pub fin: Option<i64>,
    pub pasos: Vec<Registro>,
}

fn json(v: &impl Serialize) -> String {
    serde_json::to_string(v).expect("los tipos propios siempre se pueden guardar")
}

impl Datos {
    /// Apunta el lote entero antes de empezar nada.
    pub fn abrir_lote(&mut self, ordenes: &[Orden]) -> Resultado1<i64> {
        let t = self.c.transaction()?;
        t.execute("INSERT INTO lotes(inicio) VALUES(?1)", [ahora()])?;
        let lote = t.last_insert_rowid();
        for (n, o) in ordenes.iter().enumerate() {
            t.execute("INSERT INTO pasos VALUES(?1,?2,?3,'pendiente',NULL,?4)", params![lote, n as i64, json(o), ahora()])?;
        }
        t.execute("DELETE FROM pasos WHERE lote <= ?1", [lote - LOTES])?;
        t.execute("DELETE FROM lotes WHERE id <= ?1", [lote - LOTES])?;
        t.commit()?;
        Ok(lote)
    }

    pub fn anotar_paso(&self, lote: i64, n: usize, paso: Paso) -> Resultado1<()> {
        self.cambiar_paso(lote, n, paso, None)
    }

    pub fn anotar_fin(&self, lote: i64, n: usize, fin: &Fin) -> Resultado1<()> {
        self.cambiar_paso(lote, n, Paso::Terminada, Some(json(fin)))
    }

    fn cambiar_paso(&self, lote: i64, n: usize, paso: Paso, fin: Option<String>) -> Resultado1<()> {
        match self.c.execute("UPDATE pasos SET paso=?3, fin=?4, momento=?5 WHERE lote=?1 AND n=?2", params![lote, n as i64, paso.texto(), fin, ahora()])? {
            1 => Ok(()),
            _ => Err(rusqlite::Error::QueryReturnedNoRows),
        }
    }

    pub fn cerrar_lote(&self, lote: i64) -> Resultado1<()> {
        self.c.execute("UPDATE lotes SET fin=?2 WHERE id=?1", params![lote, ahora()]).map(|_| ())
    }

    /// Del más reciente al más antiguo.
    pub fn historial(&self, maximo: usize) -> Resultado1<Vec<LoteGuardado>> {
        let mut s = self.c.prepare("SELECT id,inicio,fin FROM lotes ORDER BY id DESC LIMIT ?1")?;
        let lotes = s.query_map([maximo as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Resultado1<Vec<(i64, i64, Option<i64>)>>>()?;
        lotes.into_iter().map(|(id, inicio, fin)| Ok(LoteGuardado { id, inicio, fin, pasos: self.pasos(id)? })).collect()
    }

    fn pasos(&self, lote: i64) -> Resultado1<Vec<Registro>> {
        let mut s = self.c.prepare("SELECT n,orden,paso,fin,momento FROM pasos WHERE lote=?1 ORDER BY n")?;
        let filas = s.query_map([lote], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, i64>(4)?)))?;
        let mut v = vec![];
        for f in filas {
            let (n, orden, paso, fin, momento) = f?;
            let Ok(orden) = serde_json::from_str(&orden) else { continue };
            v.push(Registro { n: n as usize, orden, paso: Paso::leer(&paso), fin: fin.and_then(|f| serde_json::from_str(&f).ok()), momento });
        }
        Ok(v)
    }

    /// El último lote, si no llegó a cerrarse.
    pub fn lote_interrumpido(&self) -> Resultado1<Option<LoteGuardado>> {
        let l: Option<(i64, i64)> = self.c.query_row("SELECT id,inicio FROM lotes WHERE fin IS NULL ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        l.map(|(id, inicio)| Ok(LoteGuardado { id, inicio, fin: None, pasos: self.pasos(id)? })).transpose()
    }

    /// Tras un corte: mira el equipo, cierra ese lote y devuelve lo que aún se puede ofrecer.
    /// Lo que no se pueda aclarar queda como incierto y no se ofrece.
    pub fn recuperar(&self, real: &dyn Fn(&Orden) -> Real) -> Resultado1<Vec<Orden>> {
        let mut quedan = vec![];
        while let Some(l) = self.lote_interrumpido()? {
            for p in l.pasos.iter().filter(|p| p.paso != Paso::Terminada) {
                let cortada = Fin::por(Desenlace::Cancelada, Aviso::new("interrumpida"));
                let fin = match (conseguida(&p.orden, &real(&p.orden)), p.paso) {
                    (Some(true), Paso::Instalando) => Fin::new(Desenlace::Hecha),
                    (Some(true), _) => Fin::new(Desenlace::YaEstaba),
                    (None, Paso::Instalando) => Fin::por(Desenlace::Incierta, Aviso::new("interrumpida_incierta")),
                    _ => {
                        quedan.push(p.orden.clone());
                        cortada
                    }
                };
                self.anotar_fin(l.id, p.n, &fin)?;
            }
            self.cerrar_lote(l.id)?;
        }
        Ok(quedan)
    }

    /// Tras reiniciar: confirma lo que estaba esperando. `arranque` es cuándo se encendió Windows.
    pub fn revisar_reinicios(&self, arranque: i64, real: &dyn Fn(&Orden) -> Real) -> Resultado1<usize> {
        let mut revisadas = 0;
        for l in self.historial(LOTES as usize)? {
            for p in l.pasos.iter().filter(|p| p.momento < arranque && p.fin.as_ref().is_some_and(|f| f.desenlace == Desenlace::PendienteDeReiniciar)) {
                let fin = match conseguida(&p.orden, &real(&p.orden)) {
                    Some(true) => Fin::new(Desenlace::Hecha),
                    Some(false) => Fin::por(Desenlace::Fallida, Aviso::new("no_quedo_tras_reiniciar")),
                    None => Fin::por(Desenlace::Incierta, Aviso::new("sin_confirmar")),
                };
                self.anotar_fin(l.id, p.n, &fin)?;
                revisadas += 1;
            }
        }
        Ok(revisadas)
    }
}
