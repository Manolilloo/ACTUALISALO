//! Actualizar e historial. Sin `--si` no se instala nada: solo se enseña lo que se haría.

use super::*;
use nucleo::actualizar::ejecutor::Avance;
use nucleo::actualizar::lote::{self, Pedido};
use nucleo::actualizar::Desenlace;
use nucleo::modelo::Aviso;

const SIN_ACABAR: u8 = 2;

pub fn actualizar(opciones: &[&str], mut datos: Datos) -> Salida {
    let (mut p, mut si, mut eventos, mut recomendadas, mut con_abiertas) = (Pedido::default(), false, false, false, false);
    let mut o = opciones.iter();
    while let Some(x) = o.next() {
        let mut valor = || o.next().map(|v| v.to_string()).ok_or(format!("falta un valor tras {x}"));
        match *x {
            "--si" => si = true,
            "--eventos" => eventos = true,
            "--recomendadas" => recomendadas = true,
            "--con-abiertas" => con_abiertas = true,
            "--sin-punto" => p.sin_punto = true,
            "--omitir" => p.omitir.push(valor()?),
            "--salto" => {
                let id = valor()?;
                p.saltos.push(id.clone());
                p.elegidas.push(id);
            }
            x if x.starts_with("--") => return Err(format!("opción desconocida: {x}")),
            id => p.elegidas.push(id.into()),
        }
    }
    let error = |a: Aviso| textos::aviso(&a);
    let r = ultimo(&datos).ok_or_else(|| error(Aviso::new("sin_resultado")))?;
    if recomendadas {
        p.elegidas.extend(r.filas.iter().filter(|f| f.marcada).map(|f| f.id.clone()));
    }
    let inventario = nucleo::inventario::leer(&Default::default()).elementos;
    let mut plan = lote::preparar(&r, &inventario, &p);
    if con_abiertas && !plan.abiertas.is_empty() {
        p.aunque_abiertas = plan.abiertas.iter().map(|a| a.id.clone()).collect();
        plan = lote::preparar(&r, &inventario, &p);
    }
    let mut v = json!(plan);
    v["textos"] = json!({
        "avisos": plan.avisos.iter().map(textos::aviso).collect::<Vec<_>>(),
        "rechazadas": plan.rechazadas.iter().map(|(id, a)| format!("{id}: {}", textos::aviso(a))).collect::<Vec<_>>(),
    });
    if !si || plan.ordenes.is_empty() {
        let nada = si && !plan.rechazadas.is_empty();
        return Ok((Some(json!({ "plan": v })), if nada { SIN_ACABAR } else { BIEN }));
    }
    if !plan.abiertas.is_empty() && !con_abiertas {
        let lista: Vec<_> = plan.abiertas.iter().map(|a| format!("{} ({})", a.nombre, a.procesos.join(", "))).collect();
        return Err(format!("ciérralas, o usa --omitir <id> o --con-abiertas: {}", lista.join("; ")));
    }
    let cancelar = CANCELAR.get_or_init(Cancelacion::default).clone();
    let _ = unsafe { windows::Win32::System::Console::SetConsoleCtrlHandler(Some(al_pulsar_ctrl_c), true) };
    let t = std::time::Instant::now();
    let mut emitir = |a: &[Avance]| {
        if eventos {
            let p: Vec<_> = a.iter().map(linea).collect();
            println!("{}", json!({ "ms": t.elapsed().as_millis() as u64, "pasos": p }));
        }
    };
    let fin = plan.ejecutar(&mut datos, cancelar.clone(), &mut emitir).map_err(error)?;
    let codigo = match fin.iter().all(|a| a.fin.as_ref().is_some_and(|f| f.desenlace.bien())) {
        true => BIEN,
        false if cancelar.cancelado() => CANCELADA,
        false => SIN_ACABAR,
    };
    let reinicio = fin.iter().any(|a| a.fin.as_ref().is_some_and(|f| f.desenlace == Desenlace::PendienteDeReiniciar));
    Ok((Some(json!({ "resultado": fin, "textos": fin.iter().map(linea).collect::<Vec<_>>(), "pendiente_de_reiniciar": reinicio })), codigo))
}

fn linea(a: &Avance) -> String {
    format!("{}: {}", a.orden.nombre, textos::marcha(a.paso, a.porcentaje, a.fin.as_ref()))
}

pub fn historial(datos: &Datos, n: usize) -> Salida {
    Ok((Some(json!(datos.historial(n).map_err(|e| e.to_string())?)), BIEN))
}

/// Aclara lo que quedó a medias o esperando un reinicio. No instala.
pub fn pendiente(datos: &Datos) -> Salida {
    if !lote::hay_pendiente(datos) {
        return Ok((Some(json!({ "habia": false, "continuar": [] })), BIEN));
    }
    let quedan = lote::ponerse_al_dia(datos).map_err(|a| textos::aviso(&a))?;
    Ok((Some(json!({ "habia": true, "continuar": quedan.iter().map(|o| &o.id).collect::<Vec<_>>() })), BIEN))
}
