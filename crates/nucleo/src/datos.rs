//! SQLite en la carpeta de datos del usuario: preferencias, políticas, caché y último resultado.

use crate::modelo::{Instalado, Respuesta, Resultado, FORMATO};
use crate::politicas::{Ajustes, Politica, Politicas};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const ESQUEMA: i32 = 2;
/// Resultados que se conservan.
const HISTORICO: i64 = 10;

pub type Resultado1<T> = rusqlite::Result<T>;

/// `%LOCALAPPDATA%\ACTUALISALO`, o la que indique `ACTUALISALO_DATOS`.
pub fn carpeta() -> PathBuf {
    if let Some(d) = std::env::var_os("ACTUALISALO_DATOS") {
        return d.into();
    }
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ACTUALISALO")
}

pub struct Datos {
    pub(crate) c: Connection,
    carpeta: PathBuf,
}

impl Datos {
    /// Abre la base. Si está dañada la aparta con otro nombre y empieza una nueva.
    pub fn abrir(carpeta: &Path) -> Resultado1<Self> {
        let _ = std::fs::create_dir_all(carpeta);
        let ruta = carpeta.join("datos.db");
        match Self::preparar(&ruta) {
            Ok(c) => Ok(Self { c, carpeta: carpeta.into() }),
            Err(rusqlite::Error::SqliteFailure(e, _)) if matches!(e.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt) => {
                let _ = std::fs::rename(&ruta, carpeta.join(format!("datos-danada-{}.db", crate::util::ahora())));
                Self::preparar(&ruta).map(|c| Self { c, carpeta: carpeta.into() })
            }
            Err(e) => Err(e),
        }
    }

    fn preparar(ruta: &Path) -> Resultado1<Connection> {
        let c = Connection::open(ruta)?;
        c.busy_timeout(std::time::Duration::from_secs(3))?;
        let v: i32 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v > ESQUEMA {
            // De una versión futura de la app: no se toca.
            return Err(rusqlite::Error::InvalidQuery);
        }
        if v < ESQUEMA {
            c.execute_batch(&format!(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS ajustes(clave TEXT PRIMARY KEY, valor TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS politicas(clave TEXT PRIMARY KEY, valor TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS inventario(clave TEXT PRIMARY KEY, marca INTEGER NOT NULL, valor TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS respuestas(proveedor TEXT PRIMARY KEY, momento INTEGER NOT NULL, huella INTEGER NOT NULL, valor TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS resultados(id INTEGER PRIMARY KEY, momento INTEGER NOT NULL, formato INTEGER NOT NULL, valor TEXT NOT NULL);
                 {}
                 PRAGMA user_version={ESQUEMA};
                 COMMIT;",
                crate::actualizar::diario::TABLAS
            ))?;
        }
        Ok(c)
    }

    pub fn carpeta(&self) -> &Path {
        &self.carpeta
    }

    // --- preferencias ---

    pub fn ajustes(&self) -> Ajustes {
        self.leer("SELECT valor FROM ajustes WHERE clave='ajustes'").unwrap_or_default()
    }
    pub fn guardar_ajustes(&self, a: &Ajustes) -> Resultado1<()> {
        self.c.execute("INSERT OR REPLACE INTO ajustes VALUES('ajustes',?1)", [json(a)]).map(|_| ())
    }

    pub fn politicas(&self) -> Politicas {
        let leer = || -> Resultado1<Politicas> {
            let mut s = self.c.prepare("SELECT clave,valor FROM politicas")?;
            let filas = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            Ok(filas.flatten().filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?))).collect())
        };
        leer().unwrap_or_default()
    }
    pub fn guardar_politica(&self, clave: &str, p: &Politica) -> Resultado1<()> {
        if p.vacia() {
            self.c.execute("DELETE FROM politicas WHERE clave=?1", [clave])
        } else {
            self.c.execute("INSERT OR REPLACE INTO politicas VALUES(?1,?2)", params![clave, json(p)])
        }
        .map(|_| ())
    }

    // --- caché de inventario: solo se vuelve a leer lo que cambia ---

    pub fn cache_inventario(&self) -> HashMap<String, (u64, Instalado)> {
        let leer = || -> Resultado1<HashMap<String, (u64, Instalado)>> {
            let mut s = self.c.prepare("SELECT clave,marca,valor FROM inventario")?;
            let filas = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
            Ok(filas.flatten().filter_map(|(k, m, v)| Some((k, (m as u64, serde_json::from_str(&v).ok()?)))).collect())
        };
        leer().unwrap_or_default()
    }
    pub fn guardar_inventario(&mut self, cache: &HashMap<String, (u64, Instalado)>) -> Resultado1<()> {
        let t = self.c.transaction()?;
        t.execute("DELETE FROM inventario", [])?;
        {
            let mut s = t.prepare("INSERT INTO inventario VALUES(?1,?2,?3)")?;
            for (k, (m, i)) in cache {
                s.execute(params![k, *m as i64, json(i)])?;
            }
        }
        t.commit()
    }

    // --- respuestas recientes ---

    pub fn respuesta_reciente(&self, proveedor: &str, huella: u64, desde: i64) -> Option<(i64, Respuesta)> {
        let (m, v): (i64, String) = self
            .c
            .query_row("SELECT momento,valor FROM respuestas WHERE proveedor=?1 AND huella=?2 AND momento>=?3 AND momento<=?4", params![proveedor, huella as i64, desde, crate::util::ahora()], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .ok()??;
        Some((m, serde_json::from_str(&v).ok()?))
    }
    pub fn guardar_respuesta(&self, proveedor: &str, huella: u64, momento: i64, r: &Respuesta) -> Resultado1<()> {
        self.c.execute("INSERT OR REPLACE INTO respuestas VALUES(?1,?2,?3,?4)", params![proveedor, momento, huella as i64, json(r)]).map(|_| ())
    }

    // --- último resultado ---

    pub fn ultimo(&self) -> Option<Resultado> {
        self.leer(&format!("SELECT valor FROM resultados WHERE formato={FORMATO} ORDER BY id DESC LIMIT 1"))
    }
    pub fn guardar_resultado(&self, r: &Resultado) -> Resultado1<()> {
        self.c.execute("INSERT INTO resultados(momento,formato,valor) VALUES(?1,?2,?3)", params![r.fin.unwrap_or(r.inicio), r.formato, json(r)])?;
        self.c.execute("DELETE FROM resultados WHERE id <= (SELECT MAX(id) FROM resultados) - ?1", [HISTORICO]).map(|_| ())
    }

    fn leer<T: DeserializeOwned>(&self, sql: &str) -> Option<T> {
        let v: String = self.c.query_row(sql, [], |r| r.get(0)).optional().ok()??;
        serde_json::from_str(&v).ok()
    }
}

fn json(v: &impl Serialize) -> String {
    serde_json::to_string(v).expect("los tipos propios siempre se pueden guardar")
}
