//! L'aggiornamento firmato di isola (H4).
//!
//! - `versione`: la versione `X.Y.Z` e il tag del rilascio.
//! - `manifest`: il manifest del rilascio, letto solo dopo la verifica della firma.
//! - `chiavi`: le chiavi pubbliche incorporate.
//! - `impronta`: lo SHA-256 di un file, con la dimensione attesa come tetto.
//! - `client`: l'unico punto che usa la rete, con l'elenco chiuso delle richieste a GitHub.
//! - `scarica`: i file del rilascio su disco, verificati mentre arrivano.
//! - `stato`: `aggiornamento.json`.
//! - `lucchetto`: uno scambio per volta, anche fra processi.
//! - `scambio`: i file nuovi al posto di quelli installati, e ritorno, anche dopo un'interruzione.
//! - `sorvegliante`: avvia la versione nuova e la ritira se non dice di essere sana.

pub mod chiavi;
pub mod client;
pub mod impronta;
mod lucchetto;
pub mod manifest;
#[cfg(all(windows, any(test, feature = "prove")))]
pub mod processi_di_prova;
pub mod scambio;
pub mod scarica;
pub mod sorvegliante;
pub mod stato;
pub mod versione;

pub use chiavi::CHIAVI;
pub use client::{finto, github, Client, Elenco, ErroreAggiornamento, ErroreRete, REPO};
pub use impronta::{impronta_file, ErroreFile};
pub use manifest::{ammessa, ripulite, verifica, ErroreManifest, FileManifest, Firmato, Manifest, NonAmmessa, NOTE_MASSIME};
pub use scambio::{
    di_sviluppo, prepara_ritorno, pulisci, riprendi, scrivibile, togli_pronta, verifica_cartella, Cartelle, ErroreScambio, EsitoInstalla, Installazione, Rinomina, RinominaVera, Ripresa,
};
pub use scarica::{completa_propria, scarica, spazio_libero};
pub use sorvegliante::{installa, EventoSano, ARGOMENTO};
pub use stato::{prendi_esito, salva_esito, NonScritto, ScambioInCorso, Stato, UltimoEsito};
pub use versione::{nome_zip, Versione, FILE, FIRMA, MANIFEST, TETTO_FILE, TETTO_MANIFEST, TETTO_TOTALE};

#[cfg(any(test, feature = "prove"))]
pub mod server_finto;

/// La coppia di chiavi di prova, da un seme fisso, e un rilascio finto: esistono solo nei test, qui e
/// in isola (che li accende con la funzione `prove`, solo fra le dipendenze di sviluppo).
#[cfg(any(test, feature = "prove"))]
pub mod prova {
    use crate::server_finto::Risposta;
    use crate::versione::{nome_zip, Versione, FILE, FIRMA, MANIFEST};
    use base64::Engine;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    pub const SEME: [u8; 32] = [7; 32];
    pub const ALTRO_SEME: [u8; 32] = [8; 32];

    fn coppia(seme: &[u8; 32]) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(seme).unwrap()
    }

    pub fn pubblica(seme: &[u8; 32]) -> [u8; 32] {
        coppia(seme).public_key().as_ref().try_into().unwrap()
    }

    pub fn firma(seme: &[u8; 32], byte: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(coppia(seme).sign(byte))
    }

    /// Un rilascio finto, firmato con `SEME`: tre eseguibili e lo zip, tutti diversi.
    #[derive(Clone)]
    pub struct Rilascio {
        pub versione: Versione,
        /// Nell'ordine di `FILE`.
        pub file: [Vec<u8>; 3],
        pub zip: Vec<u8>,
        pub manifest: Vec<u8>,
        pub firma: Vec<u8>,
    }

    impl Rilascio {
        pub fn nuovo(versione: &str) -> Rilascio {
            // Il terzo supera un pezzo di lettura (64 KB).
            Rilascio::con_file(versione, [vec![1; 10], (0..5_000u32).map(|n| n as u8).collect(), (0..200_000u32).map(|n| (n / 7) as u8).collect()])
        }

        /// Con questi tre eseguibili, nell'ordine di `FILE`.
        pub fn con_file(versione: &str, file: [Vec<u8>; 3]) -> Rilascio {
            Rilascio::con_zip(versione, file, vec![9; 3_000])
        }

        /// Anche con questi byte al posto dello zip.
        pub fn con_zip(versione: &str, file: [Vec<u8>; 3], zip: Vec<u8>) -> Rilascio {
            let versione = Versione::leggi(versione).unwrap();
            let voce = |nome: &str, byte: &[u8]| {
                let impronta: String = ring::digest::digest(&ring::digest::SHA256, byte).as_ref().iter().map(|b| format!("{b:02x}")).collect();
                serde_json::json!({ "nome": nome, "dimensione": byte.len(), "sha256": impronta })
            };
            let manifest = serde_json::json!({
                "formato": 1, "prodotto": "isola", "piattaforma": "windows-x86_64",
                "versione": versione.to_string(), "pubblicata": "2026-12-20", "minima": "3.0.0",
                "file": [voce(FILE[0], &file[0]), voce(FILE[1], &file[1]), voce(FILE[2], &file[2])],
                "zip": voce(&nome_zip(versione), &zip),
                "note": "Prova."
            })
            .to_string()
            .into_bytes();
            let firma = format!("{}\n", firma(&SEME, &manifest)).into_bytes();
            Rilascio { versione, file, zip, manifest, firma }
        }

        /// Il percorso su GitHub di un file di questo rilascio.
        pub fn percorso(&self, nome: &str) -> String {
            format!("/paolobets/itsyhome-windows/releases/download/v{}/{nome}", self.versione)
        }

        /// Il file a quel percorso di GitHub, o 404.
        pub fn risposta(&self, percorso: &str) -> Risposta {
            let zip = nome_zip(self.versione);
            let nomi = [(FILE[0], &self.file[0]), (FILE[1], &self.file[1]), (FILE[2], &self.file[2]), (MANIFEST, &self.manifest), (FIRMA, &self.firma), (&zip, &self.zip)];
            match nomi.iter().find(|(nome, _)| self.percorso(nome) == percorso) {
                Some((_, byte)) => Risposta::ok(byte.as_slice()),
                None => Risposta::nuova(404, "Not Found"),
            }
        }
    }
}

#[cfg(test)]
mod test {
    /// Spec §1.4: in `client.rs` c'è una sola lettura e nessun altro metodo, e nessun altro file del
    /// crate usa il client HTTP. Le parole cercate sono composte con `concat!` così questo file non
    /// le contiene.
    #[test]
    fn sorgente_una_sola_lettura() {
        let sorgente = include_str!("client.rs");
        for vietata in [
            concat!(".po", "st("),
            concat!(".p", "ut("),
            concat!(".pa", "tch("),
            concat!(".del", "ete("),
            concat!(".he", "ad("),
            concat!(".opt", "ions("),
            concat!(".r", "un("),
            concat!(".req", "uest("),
            concat!(".se", "nd"),
            concat!("Meth", "od"),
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
        ] {
            assert!(!sorgente.contains(vietata), "client.rs contiene {vietata}");
        }
        for unica in [concat!(".g", "et("), concat!(".ca", "ll(")] {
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
        assert!(visti >= 10, "gli altri file del crate: {visti}");
    }
}
