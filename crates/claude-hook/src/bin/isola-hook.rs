//! `isola-hook.exe`: l'aiutante che Claude Code lancia come hook `command` (spec M3 §10).
//!
//! - `isola-hook evento`: legge lo stdin dell'hook, lo riduce, lo manda a isola per il tubo
//!   protetto **dopo** aver verificato che il server sia isola (proprietario del tubo, utente,
//!   integrità, `assistente.exe` nella stessa cartella). Stampa qualcosa solo per un
//!   `PermissionRequest` deciso da isola.
//!   Dopo uno `Stop` a cui isola dice `Attendi`, resta in attesa della risposta dell'utente (al più
//!   30 min, sotto i 1810 s di `timeout` della voce `Stop`): se l'utente risponde dall'isola,
//!   scrive il testo su stderr ed esce con 2, e Claude Code, per l'`asyncRewake` della voce
//!   `Stop`, si sveglia con quel testo.
//! - `isola-hook barra`: la riga della barra di stato, poi i soli `DatiBarra` a isola.
//!
//! Stderr si usa **solo** per il risveglio (testo da `messaggio::testo_risveglio`, codice 2). Ogni
//! errore: uscita 0, niente su stdout, niente su stderr. La destinazione è sempre quella vera
//! (`Destinazione::reale`): nessuna variabile d'ambiente, nessun argomento la cambia.

use claude_hook::tubo::Destinazione;

fn main() {
    // Un panico non deve scrivere su stderr (Claude Code potrebbe mostrarlo): si esce con 0.
    std::panic::set_hook(Box::new(|_| {}));
    let codice = std::panic::catch_unwind(|| {
        let comando = std::env::args().nth(1);
        // `principale` svuota stdout e stderr prima di restituire: `exit` non lo fa.
        claude_hook::aiutante::principale(
            comando.as_deref(),
            std::io::stdin().lock(),
            std::io::stdout().lock(),
            std::io::stderr().lock(),
            Destinazione::reale().as_ref(),
        )
    })
    .unwrap_or(0);
    std::process::exit(codice);
}
