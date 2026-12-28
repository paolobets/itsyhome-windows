//! Una «versione nuova» **di prova** per il sorvegliante: i test la copiano col nome di
//! `assistente.exe` in una cartella temporanea. NON è codice di prodotto e non si distribuisce.
//!
//! Che cosa fare lo legge da `comportamento.txt` accanto a sé:
//! - `sano` e, alla riga dopo, il nome dell'evento: lo segnala e resta aperto;
//! - `esce` e, alla riga dopo, il codice: esce subito;
//! - `muto`: resta aperto senza dire nulla.
//!
//! Gli argomenti ricevuti li scrive in `argomenti.txt`. Da aperto finisce quando accanto compare
//! `basta.txt`, e comunque dopo `VITA`: nessuna prova lascia un processo dietro di sé.

use std::time::{Duration, Instant};

const VITA: Duration = Duration::from_secs(30);

fn main() {
    let inizio = Instant::now();
    let exe = std::env::current_exe().expect("il proprio percorso");
    let cartella = exe.parent().expect("la propria cartella");
    let argomenti: Vec<String> = std::env::args().skip(1).collect();
    let _ = std::fs::write(cartella.join("argomenti.txt"), argomenti.join("\n"));
    let testo = std::fs::read_to_string(cartella.join("comportamento.txt")).unwrap_or_default();
    let mut righe = testo.lines();
    match (righe.next(), righe.next()) {
        (Some("sano"), Some(evento)) => {
            aggiornamento::EventoSano::segnala(evento);
        }
        (Some("esce"), Some(codice)) => std::process::exit(codice.parse().unwrap_or(99)),
        (Some("muto"), _) => {}
        _ => std::process::exit(98),
    }
    while inizio.elapsed() < VITA && !cartella.join("basta.txt").exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
}
