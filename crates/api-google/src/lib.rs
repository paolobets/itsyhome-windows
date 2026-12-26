//! Google per l'assistente «isola» (H3): calendario, etichette di Gmail e accesso.
//!
//! - `segreto`: i byte segreti (token, codici), mai stampabili.
//! - `chiamate`: l'elenco chiuso delle richieste: metodo, host, percorso, parametri e tetto.
//! - `client`: l'unico punto che usa la rete.
//! - `modello`: le risposte, nei soli campi che servono.
//! - `file_client`: il file JSON del client, scelto da Paolo.
//! - `collegamento`: il consenso nel browser, il ritorno su 127.0.0.1 e l'access token in memoria.

pub mod chiamate;
pub mod client;
pub mod collegamento;
pub mod file_client;
pub mod modello;
pub mod segreto;

pub use chiamate::{Chiamata, Client, Etichetta, IdCalendario};
pub use client::{finto, google, ClientGoogle, ErroreGoogle};
pub use collegamento::{collega, Accesso, Attesa, Codice, Collegato, ErroreCollegamento, Limiti, NonCollegato, Scartato};
pub use file_client::{leggi_file_client, ErroreFile};
pub use modello::{CalendarioLetto, EventoLetto, QuandoLetto, RispostaToken};
pub use segreto::Segreto;

#[cfg(test)]
mod server_finto;

#[cfg(test)]
mod prove;

#[cfg(test)]
mod test {
    /// H3-6: in `client.rs` ci sono una sola lettura e una sola POST, nessun altro metodo, e nessun
    /// altro file del crate usa il client HTTP. Le parole cercate sono composte con `concat!` così
    /// questo file non le contiene. Che la POST accetti solo le tre chiamate dell'accesso lo
    /// controlla `chiamate::test::post_solo_per_l_accesso`.
    #[test]
    fn sorgente_senza_scritture() {
        let sorgente = include_str!("client.rs");
        for vietata in [
            concat!(".p", "ut("),
            concat!(".pa", "tch("),
            concat!(".del", "ete("),
            concat!("Meth", "od::"),
            concat!(".r", "un("),
            concat!(".req", "uest("),
            concat!(".he", "ad("),
            concat!(".opt", "ions("),
            // Le funzioni libere del crate HTTP userebbero la sua configurazione di serie:
            // reindirizzamenti seguiti e proxy dall'ambiente.
            concat!("::g", "et("),
            concat!("::po", "st("),
            concat!("::p", "ut("),
            concat!("::pa", "tch("),
            concat!("::del", "ete("),
            concat!("::r", "un("),
            concat!("::ag", "ent("),
            concat!("with_def", "aults("),
            concat!(".se", "nd_"),
        ] {
            assert!(!sorgente.contains(vietata), "client.rs contiene {vietata}");
        }
        for unica in [concat!(".g", "et("), concat!(".po", "st("), concat!(".ca", "ll("), concat!(".se", "nd(")] {
            assert_eq!(sorgente.matches(unica).count(), 1, "{unica} in client.rs");
        }
        let mut visti = 0;
        for voce in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let file = voce.unwrap().path();
            if file.file_name().unwrap() == "client.rs" {
                continue;
            }
            let testo = std::fs::read_to_string(&file).unwrap();
            assert!(!testo.contains(concat!("ur", "eq")), "{} usa la rete", file.display());
            visti += 1;
        }
        assert!(visti >= 5, "gli altri file del crate: {visti}");
    }
}
