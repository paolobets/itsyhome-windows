//! Per le prove che avviano o sostituiscono eseguibili, di questo crate e di isola (che lo accende con
//! la funzione `prove`, solo fra le dipendenze di sviluppo). NON è codice di prodotto.

use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

/// Queste prove girano solo su GitHub Actions, che imposta `CI`: su un PC con un antivirus che guarda i
/// comportamenti possono sembrare un attacco (è successo il 27/12/2026). `None` = saltata. Scrive su
/// stderr senza passare da `eprintln!`, che `cargo test` nasconde quando la prova riesce: nel log si
/// deve vedere che cosa è girato.
pub fn solo_su_github() -> Option<()> {
    let gira = std::env::var_os("CI").is_some();
    let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (avvia e sostituisce eseguibili)" };
    // In una scrittura sola e su una riga sua: le altre prove scrivono insieme.
    let riga = format!("\n{che_cosa}: {}\n", std::thread::current().name().unwrap_or_default());
    let _ = io::stderr().write_all(riga.as_bytes());
    gira.then_some(())
}

/// L'esempio `nuovo_finto`, trovato come `aiutante_prova` in `claude-hook`: `cargo test --workspace` lo
/// compila, `--lib` o `--bin` da soli no. Se la prova deve girare e lui manca, fallisce.
pub fn nuovo_finto() -> Option<Vec<u8>> {
    solo_su_github()?;
    let test = std::env::current_exe().unwrap();
    let trovato = test.ancestors().map(|d| d.join("examples").join("nuovo_finto.exe")).find(|p| p.exists());
    Some(std::fs::read(trovato.expect("examples/nuovo_finto.exe non compilato")).unwrap())
}

/// Un nome di evento che nessun altro usa.
pub fn evento_unico() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!(r"Local\isola-sano-test-{}-{}-{ora}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// Un processo della prova: fermato con la sua maniglia comunque vada.
pub struct Figlio(pub Child);

impl Drop for Figlio {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn avvia(exe: &Path) -> Figlio {
    Figlio(Command::new(exe).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
}
