//! Il processo delle azioni in un processo suo, per le prove di `assistente`. NON è codice di prodotto e non si distribuisce.
//!
//! `--prova <cartella>`: senza cartelle di sistema da evitare, perché quelle temporanee stanno in `AppData`, e senza guardare
//! niente fuori da quella cartella. La shell e il Cestino invece sono quelli veri: sul PC di chi sviluppa si usa solo con
//! ordini che non ci arrivano. Sono quelli che si rifiutano prima, e gli spostamenti fra cartelle, andata e ritorno.

#[cfg(windows)]
fn main() {
    use std::io::{self, BufReader};
    let argomenti: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(match &argomenti[..] {
        [come, base] if come == "--prova" => disco_azioni::ciclo::esegui_in_prova(BufReader::new(io::stdin()), io::stdout().lock(), base.into()),
        _ => 64,
    });
}

#[cfg(not(windows))]
fn main() {}
