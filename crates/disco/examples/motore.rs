//! Il motore in un processo suo, per `tests/processo.rs`. NON è codice di prodotto e non si distribuisce.
//!
//! - senza argomenti: quello vero, come lo avvia `assistente.exe --motore-disco`;
//! - `--prova`: senza cartelle di sistema da evitare, perché quelle temporanee stanno in `AppData`;
//! - `--panico`: quello vero con uno stdin che va in panico, per vedere che cosa finisce su stderr.

use std::io::{self, BufReader, Read};

/// Il messaggio del panico porta un percorso, come può succedere davvero.
struct Guasto;

impl Read for Guasto {
    fn read(&mut self, _dove: &mut [u8]) -> io::Result<usize> {
        panic!(r"C:\segreto\nome.pdf")
    }
}

fn main() {
    let uscita = io::stdout().lock();
    std::process::exit(match std::env::args().nth(1).as_deref() {
        None => disco::motore::esegui(BufReader::new(io::stdin()), uscita),
        Some("--prova") => disco::motore::esegui_in_prova(BufReader::new(io::stdin()), uscita),
        Some("--panico") => disco::motore::esegui(BufReader::new(Guasto), uscita),
        Some(_) => 64,
    });
}
