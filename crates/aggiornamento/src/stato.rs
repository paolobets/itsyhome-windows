//! `aggiornamento.json`, nella cartella dei dati: che cosa isola ricorda dei propri aggiornamenti.
//!
//! Un file rovinato non ferma isola: un campo illeggibile vale zero e gli altri restano, un file che
//! non è un oggetto JSON vale tutto zero. Le chiavi sconosciute si conservano (`extra`, spec §1.7).
//!
//! Scrive un processo per volta: durante la prova di una versione nuova, solo il sorvegliante.

use crate::versione::Versione;
use serde::de::{DeserializeOwned, Deserializer, Error};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;

const NOME: &str = "aggiornamento.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stato {
    /// Ora Unix dell'ultimo controllo riuscito.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub ultimo_controllo: Option<i64>,
    /// La versione scaricata e verificata, da proporre.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub pronta: Option<Versione>,
    /// Il segnaposto lasciato da «Esci»: da installare all'avvio dopo.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub al_prossimo_avvio: Option<Versione>,
    /// Le versioni che non si ripropongono: non partite, o abbandonate da Paolo.
    #[serde(deserialize_with = "lista_tollerante", skip_serializing_if = "Vec::is_empty")]
    pub escluse: Vec<Versione>,
    /// Il registro dello scambio (D9): c'è da prima della prima rinomina finché l'esito non è deciso.
    /// È quello che regge la ripresa.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub scambio: Option<ScambioInCorso>,
    /// Il ritorno manuale chiesto e non ancora riuscito: i file di questa versione stanno in
    /// `.precedente` o fra le versioni pronte, e sono l'unica copia.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub ritorno: Option<Versione>,
    /// L'ultima versione i cui file installati sono risultati quelli del rilascio.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub propria_verificata: Option<Versione>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScambioInCorso {
    pub da: Versione,
    pub a: Versione,
    /// Lo SHA-256 (esadecimale) di ogni file installato prima dello scambio, per nome. Manifest e
    /// firma mancano se la versione di prima non li aveva.
    pub impronte: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Serialize for Versione {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Versione {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Versione::leggi(&String::deserialize(d)?).ok_or_else(|| D::Error::custom("versione malformata"))
    }
}

/// Come `casa_core::config::o_predefinito` (da cui questo crate non dipende): un valore del tipo
/// sbagliato vale zero, il resto si legge.
fn o_zero<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// Un elenco in cui si scarta solo l'elemento illeggibile.
fn lista_tollerante<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(voci) => voci.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        _ => Vec::new(),
    })
}

impl Stato {
    /// Lo stato sul disco; tutto a zero se il file non c'è o non si legge.
    pub fn leggi(cartella_dati: &Path) -> Stato {
        Stato::carica(cartella_dati).unwrap_or_default()
    }

    /// Come `leggi`, ma un file che c'è e non si riesce a leggere è un errore: chi poi riscrive
    /// perderebbe quello che contiene.
    pub(crate) fn carica(cartella_dati: &Path) -> io::Result<Stato> {
        match std::fs::read(cartella_dati.join(NOME)) {
            // Prima un valore qualunque: con una chiave ripetuta vale l'ultima, non è un errore.
            Ok(byte) => Ok(serde_json::from_slice(&byte).ok().filter(Value::is_object).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Stato::default()),
            Err(e) => Err(e),
        }
    }

    /// Scrittura atomica: un temporaneo, sul disco, poi la rinomina.
    pub fn salva(&self, cartella_dati: &Path) -> io::Result<()> {
        std::fs::create_dir_all(cartella_dati)?;
        let json = serde_json::to_vec_pretty(self)?;
        let parte = cartella_dati.join(format!("{NOME}.tmp"));
        let scrivi = || {
            let mut file = std::fs::File::create(&parte)?;
            file.write_all(&json)?;
            // Sul disco prima della rinomina: il registro serve proprio dopo uno spegnimento.
            file.sync_all()?;
            drop(file);
            std::fs::rename(&parte, cartella_dati.join(NOME))
        };
        scrivi().inspect_err(|_| drop(std::fs::remove_file(&parte)))
    }

    /// Rilegge il file, cambia quello che dice `cambia` e lo riscrive: è il modo di scrivere solo i
    /// propri campi. Se il file non si riesce a leggere non scrive.
    pub fn aggiorna(cartella_dati: &Path, cambia: impl FnOnce(&mut Stato)) -> io::Result<()> {
        let mut stato = Stato::carica(cartella_dati)?;
        cambia(&mut stato);
        stato.salva(cartella_dati)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use serde_json::json;

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    fn scrivi(dati: &Path, testo: &str) {
        std::fs::write(dati.join("aggiornamento.json"), testo).unwrap();
    }

    fn sul_disco(dati: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(dati.join("aggiornamento.json")).unwrap()).unwrap()
    }

    fn pieno() -> Value {
        json!({
            "ultimoControllo": 1_766_800_000,
            "pronta": "3.1.0",
            "alProssimoAvvio": "3.1.0",
            "escluse": ["3.0.8", "3.0.9"],
            "scambio": { "da": "3.0.0", "a": "3.1.0", "impronte": { "assistente.exe": "ab12" }, "domani": [1] },
            "ritorno": "2.9.0",
            "propriaVerificata": "3.0.0",
            "canale": { "nome": "prova", "n": 1.5 }
        })
    }

    #[test]
    fn andata_e_ritorno_con_extra() {
        let base = tempfile::tempdir().unwrap();
        let dati = base.path().join("non").join("ancora");
        std::fs::create_dir_all(&dati).unwrap();
        scrivi(&dati, &pieno().to_string());
        let letto = Stato::leggi(&dati);
        assert_eq!(letto.ultimo_controllo, Some(1_766_800_000));
        assert_eq!((letto.pronta, letto.al_prossimo_avvio, letto.propria_verificata), (Some(v("3.1.0")), Some(v("3.1.0")), Some(v("3.0.0"))));
        assert_eq!(letto.escluse, [v("3.0.8"), v("3.0.9")]);
        let scambio = letto.scambio.clone().unwrap();
        assert_eq!((scambio.da, scambio.a), (v("3.0.0"), v("3.1.0")));
        assert_eq!(scambio.impronte, [("assistente.exe".to_owned(), "ab12".to_owned())].into());
        assert_eq!(letto.ritorno, Some(v("2.9.0")));
        // In un'altra cartella, che `salva` crea.
        let altra = base.path().join("altra").join("dati");
        letto.salva(&altra).unwrap();
        assert_eq!(sul_disco(&altra), pieno());
        assert_eq!(Stato::leggi(&altra), letto);
        assert_eq!(std::fs::read_dir(&altra).unwrap().count(), 1, "nessun temporaneo resta");
    }

    #[test]
    fn stato_rovinato_parte_lo_stesso() {
        let dati = tempfile::tempdir().unwrap();
        let dati = dati.path();
        assert_eq!(Stato::leggi(dati), Stato::default(), "file assente");
        assert_eq!(Stato::leggi(&dati.join("manca")), Stato::default(), "cartella assente");
        for rotto in ["", "non json", "{\"pronta\":\"3.1.0\"", "[1]", "null", "\"3.1.0\""] {
            scrivi(dati, rotto);
            assert_eq!(Stato::leggi(dati), Stato::default(), "{rotto:?}");
        }
        // Un campo solo alla volta: quello vale zero, gli altri restano.
        scrivi(dati, &pieno().to_string());
        let buono = Stato::leggi(dati);
        assert_ne!(buono, Stato::default());
        type Caso = (&'static str, Value, fn(&mut Stato));
        let casi: [Caso; 11] = [
            ("ultimoControllo", json!("ieri"), |s| s.ultimo_controllo = None),
            ("pronta", json!("3.1"), |s| s.pronta = None),
            ("pronta", json!(31), |s| s.pronta = None),
            ("alProssimoAvvio", json!("v3.1.0"), |s| s.al_prossimo_avvio = None),
            ("escluse", json!("3.0.9"), |s| s.escluse.clear()),
            ("escluse", json!(["3.0.8", "3.x", 7, "3.0.9"]), |_| {}),
            ("scambio", json!({ "da": "3.0.0" }), |s| s.scambio = None),
            ("scambio", json!({ "da": "3.0.0", "a": "../..", "impronte": {} }), |s| s.scambio = None),
            // Senza le impronte non si saprebbe che cosa rimettere.
            ("scambio", json!({ "da": "3.0.0", "a": "3.1.0" }), |s| s.scambio = None),
            ("ritorno", json!("indietro"), |s| s.ritorno = None),
            ("propriaVerificata", json!({}), |s| s.propria_verificata = None),
        ];
        for (campo, valore, a_zero) in casi {
            let mut rotto = pieno();
            rotto[campo] = valore.clone();
            scrivi(dati, &rotto.to_string());
            let mut atteso = buono.clone();
            a_zero(&mut atteso);
            assert_eq!(Stato::leggi(dati), atteso, "{campo}: {valore}");
        }
    }

    #[test]
    fn aggiorna_cambia_solo_i_propri_campi() {
        let dati = tempfile::tempdir().unwrap();
        scrivi(dati.path(), &pieno().to_string());
        Stato::aggiorna(dati.path(), |s| s.pronta = None).unwrap();
        let mut atteso = pieno();
        atteso.as_object_mut().unwrap().remove("pronta");
        assert_eq!(sul_disco(dati.path()), atteso);
        // Senza file si parte da zero.
        let vuota = tempfile::tempdir().unwrap();
        Stato::aggiorna(vuota.path(), |s| s.escluse.push(v("3.1.0"))).unwrap();
        assert_eq!(sul_disco(vuota.path()), json!({ "escluse": ["3.1.0"] }));
    }

    /// Un file che c'è ma non si legge non si riscrive: perderebbe versioni escluse e registro. Qui
    /// al suo posto c'è una cartella, che nessun sistema legge come un file.
    #[test]
    fn illeggibile_non_si_riscrive() {
        let dati = tempfile::tempdir().unwrap();
        std::fs::create_dir(dati.path().join("aggiornamento.json")).unwrap();
        let mut chiamata = false;
        assert!(Stato::aggiorna(dati.path(), |_| chiamata = true).is_err());
        assert!(!chiamata, "cambia uno stato che non ha letto");
        assert_eq!(Stato::leggi(dati.path()), Stato::default());
        assert_eq!(std::fs::read_dir(dati.path()).unwrap().count(), 1);
    }
}
