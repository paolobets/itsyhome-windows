//! L'aggiornamento firmato di isola (H4).
//!
//! - `versione`: la versione `X.Y.Z` e il tag del rilascio.
//! - `manifest`: il manifest del rilascio, letto solo dopo la verifica della firma.
//! - `chiavi`: le chiavi pubbliche incorporate.
//! - `impronta`: lo SHA-256 di un file, con la dimensione attesa come tetto.

pub mod chiavi;
pub mod impronta;
pub mod manifest;
pub mod versione;

pub use chiavi::CHIAVI;
pub use impronta::{impronta_file, ErroreFile};
pub use manifest::{ammessa, verifica, ErroreManifest, FileManifest, Firmato, Manifest, NonAmmessa};
pub use versione::{nome_zip, Versione, FILE, FIRMA, MANIFEST, TETTO_FILE, TETTO_MANIFEST, TETTO_TOTALE};

/// La coppia di chiavi di prova, da un seme fisso: esiste solo nei test.
#[cfg(test)]
pub(crate) mod prova {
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
}
