//! Unir a mano con un paquete de WinGet un programa que se ha quedado sin fuente. Solo consulta y
//! guarda la elección: si WinGet no reconoce la instalación, el núcleo solo avisa.

use super::*;
use nucleo::politicas::Enlace;
use nucleo::proveedores::{github, winget};

pub fn conectar(v: &Ventana) {
    v.on_elegir_sin_fuente(|clave| con_app(|a| a.elegir_sin_fuente(&clave)));
    v.on_buscar_winget(|| con_app(App::buscar_winget));
    v.on_unir(|id| con_app(|a| a.unir(&id)));
    v.on_quitar_enlace(|clave| con_app(|a| a.quitar_enlace(&clave)));
    v.on_unir_github(|| con_app(App::unir_github));
    con_app(App::pintar_enlaces);
}

pub fn pintar_sin_fuente(v: &Ventana, r: &Resultado) {
    let c = &r.cobertura;
    let version = |n: usize| c.versiones_sin_fuente.get(n).filter(|v| !v.is_empty()).map(|v| con("ui.tienes_la", &[v])).unwrap_or_default();
    let filas: Vec<AccionUi> = c.claves_sin_fuente.iter().zip(&c.lista_sin_fuente).enumerate().map(|(n, (id, nombre))| AccionUi { id: id.into(), texto: nombre.into(), nota: version(n).into() }).collect();
    v.set_sin_fuente(ModelRc::new(VecModel::from(filas)));
}

/// «RSI Launcher 2.10.3 (x64)» → «RSI Launcher»: WinGet no lleva la versión en el nombre.
pub fn sin_version(nombre: &str) -> String {
    let palabras: Vec<&str> = nombre.split_whitespace().take_while(|p| !p.chars().any(|c| c.is_ascii_digit()) && !p.starts_with('(')).collect();
    if palabras.is_empty() { nombre.trim().to_string() } else { palabras.join(" ") }
}

impl App {
    fn elegir_sin_fuente(&mut self, clave: &str) {
        let Some(v) = self.ventana.upgrade() else { return };
        let c = self.resultado.as_ref().map(|r| &r.cobertura);
        let Some(nombre) = c.and_then(|c| c.claves_sin_fuente.iter().position(|x| x == clave).map(|n| c.lista_sin_fuente[n].clone())) else { return };
        v.set_elegido(con("ui.unir_elegido", &[nombre.clone()]).into());
        v.set_texto_winget(sin_version(&nombre).into());
        self.elegido = Some((clave.to_string(), nombre));
        self.buscar_winget();
    }

    fn buscar_winget(&mut self) {
        let Some(v) = self.ventana.upgrade() else { return };
        let texto = v.get_texto_winget().to_string();
        v.set_nota_winget(t("ui.buscando_en_winget").into());
        v.set_en_winget(Default::default());
        lote::aparte(
            move || winget::buscar_por_nombre(&Default::default(), &texto).map_err(|e| winget::explicar(&e)),
            |a, r| {
                let Some(v) = a.ventana.upgrade() else { return };
                match r {
                    Ok(lista) if lista.is_empty() => v.set_nota_winget(t("ui.nada_en_winget").into()),
                    Ok(lista) => {
                        v.set_nota_winget(Default::default());
                        let filas: Vec<AccionUi> = lista.into_iter().map(|(id, nombre)| AccionUi { texto: nombre.into(), nota: id.clone().into(), id: id.into() }).collect();
                        v.set_en_winget(ModelRc::new(VecModel::from(filas)));
                    }
                    Err(e) => v.set_nota_winget(textos::aviso(&e).into()),
                }
            },
        );
    }

    fn cambiar_enlaces(&mut self, cambiar: impl FnOnce(&mut Vec<Enlace>)) {
        let Some(d) = &self.datos else { return };
        let mut a = d.ajustes();
        cambiar(&mut a.enlaces);
        if d.guardar_ajustes(&a).is_err() {
            return self.mostrar_error(Err(Aviso::new("no_se_pudo_guardar")));
        }
        self.pintar_enlaces();
        // Lo guardado no vale: WinGet tiene que mirar con lo nuevo.
        self.buscar(true);
    }

    fn unir(&mut self, id: &str) {
        let Some((clave, nombre)) = self.elegido.take() else { return };
        let winget = id.to_string();
        self.cambiar_enlaces(|v| {
            v.retain(|e| e.clave != clave);
            v.push(Enlace { clave, nombre, winget, github: String::new() });
        });
        if let Some(v) = self.ventana.upgrade() {
            v.set_elegido(Default::default());
            v.set_en_winget(Default::default());
            v.set_nota_winget(t("ui.unido").into());
        }
    }

    /// Antes de guardarlo se mira que el proyecto exista y tenga alguna versión publicada.
    fn unir_github(&mut self) {
        let Some(v) = self.ventana.upgrade() else { return };
        let Some((clave, nombre)) = self.elegido.clone() else { return };
        let Some(proyecto) = github::proyecto(&v.get_texto_github()) else {
            return v.set_nota_winget(textos::aviso(&Aviso::new("github_no_valido")).into());
        };
        v.set_nota_winget(t("ui.mirando_github").into());
        let p = proyecto.clone();
        lote::aparte(
            move || nucleo::red::pedir("api.github.com", 443, &github::ruta(&p)).map_err(github::limite).map(|d| github::interpretar(&d)),
            move |a, r| {
                let Some(v) = a.ventana.upgrade() else { return };
                let version = match r {
                    Ok(Some(x)) => x.version,
                    Ok(None) => return v.set_nota_winget(textos::aviso(&Aviso::new("github_sin_versiones")).into()),
                    Err(e) => return v.set_nota_winget(textos::aviso(&e).into()),
                };
                a.elegido = None;
                a.cambiar_enlaces(|l| {
                    l.retain(|e| e.clave != clave);
                    l.push(Enlace { clave, nombre, winget: String::new(), github: proyecto });
                });
                v.set_elegido(Default::default());
                v.set_texto_github(Default::default());
                v.set_nota_winget(con("ui.unido_github", &[version]).into());
            },
        );
    }

    fn quitar_enlace(&mut self, clave: &str) {
        self.cambiar_enlaces(|v| v.retain(|e| e.clave != clave));
    }

    pub fn pintar_enlaces(&mut self) {
        let (Some(v), Some(d)) = (self.ventana.upgrade(), &self.datos) else { return };
        // Con la versión que se tiene y, si la hay, la nueva.
        let filas_resultado = self.resultado.as_ref().map(|r| &r.filas[..]).unwrap_or_default();
        let version = |clave: &str| {
            let f = filas_resultado.iter().find(|f| f.clave_instalado.as_deref() == Some(clave));
            f.map(|f| a_la_vista(f.instalada.as_deref(), f.disponible.as_deref().filter(|d| Some(*d) != f.instalada.as_deref()))).unwrap_or_default()
        };
        let filas: Vec<AccionUi> = d
            .ajustes()
            .enlaces
            .iter()
            .map(|e| {
                let v = version(&e.clave);
                let nota = if v.is_empty() { e.fuente() } else { format!("{v} · {}", e.fuente()) };
                AccionUi { id: e.clave.clone().into(), texto: e.nombre.clone().into(), nota: nota.into() }
            })
            .collect();
        v.set_enlaces(ModelRc::new(VecModel::from(filas)));
    }
}
