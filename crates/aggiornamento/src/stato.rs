//! `aggiornamento.json`, nella cartella dei dati: che cosa isola ricorda dei propri aggiornamenti.
//!
//! Un file rovinato non ferma isola: un campo illeggibile vale zero e gli altri restano, un file che
//! non è un oggetto JSON vale tutto zero. Le chiavi sconosciute si conservano (`extra`, spec §1.7).
//!
//! Scrive un processo per volta: durante la prova di una versione nuova, solo il sorvegliante. Chi non
//! tiene già il lucchetto dello scambio scrive con `Stato::aggiorna_da_solo`; `Stato::aggiorna` è per chi
//! lo tiene.

use crate::lucchetto::{Lucchetto, NonPreso};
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
    /// Quelle fra le `escluse` che non sono partite: può non essere colpa loro, e Paolo può riprovarle.
    #[serde(deserialize_with = "lista_tollerante", skip_serializing_if = "Vec::is_empty")]
    pub non_partite: Vec<Versione>,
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
    /// L'ultima versione scartata perché non valida: si dice a Paolo una volta sola.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub scartata: Option<Versione>,
    /// L'ultima versione installata di cui si è detto a Paolo che i file non sono quelli del rilascio.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub diversa_detta: Option<Versione>,
    /// Un aggiornamento che non è rimasto e che Paolo non ha ancora letto: vedi `salva_esito`.
    #[serde(deserialize_with = "o_zero", skip_serializing_if = "Option::is_none")]
    pub ultimo_esito: Option<UltimoEsito>,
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

/// Perché `Stato::aggiorna_da_solo` non ha scritto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NonScritto {
    /// Un altro sta scambiando o scrivendo: si può riprovare.
    Occupato,
    /// Il disco non legge o non scrive.
    Disco,
}

/// Quale versione non è rimasta, e perché.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UltimoEsito {
    pub versione: Versione,
    /// Una parola dell'elenco di isola; questo crate non la interpreta.
    pub motivo: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Lascia l'esito a chi lo potrà mostrare: chi lo sa può dover uscire subito, perché l'istanza unica è di
/// un'altra isola. Sotto il lucchetto dello scambio: se un altro sta scambiando non si scrive, e l'esito
/// che conta è il suo. Falso se non è stato scritto.
pub fn salva_esito(cartella_dati: &Path, versione: Versione, motivo: &str) -> bool {
    let esito = UltimoEsito { versione, motivo: motivo.to_owned(), extra: Map::new() };
    Stato::aggiorna_da_solo(cartella_dati, |s| s.ultimo_esito = Some(esito)).is_ok()
}

/// L'esito lasciato, che da qui in poi non c'è più. `None` anche se non si riesce a toglierlo, o se
/// qualcuno sta scambiando: resta per la prossima volta, e nessuno lo legge due volte.
pub fn prendi_esito(cartella_dati: &Path) -> Option<UltimoEsito> {
    // Quasi sempre non c'è: allora non si crea nemmeno il file del lucchetto.
    Stato::leggi(cartella_dati).ultimo_esito?;
    let mut esito = None;
    Stato::aggiorna_da_solo(cartella_dati, |s| esito = s.ultimo_esito.take()).ok()?;
    esito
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

    /// Scrittura atomica: un temporaneo, sul disco, poi la rinomina. Il temporaneo ha il numero del
    /// processo nel nome: due processi non scrivono mai nello stesso.
    pub fn salva(&self, cartella_dati: &Path) -> io::Result<()> {
        std::fs::create_dir_all(cartella_dati)?;
        let json = serde_json::to_vec_pretty(self)?;
        let parte = cartella_dati.join(format!("{NOME}.{}.tmp", std::process::id()));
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

    /// Come `aggiorna`, ma prende il lucchetto dello scambio, senza aspettarlo. **Non** per chi lo tiene
    /// già: lo troverebbe occupato.
    pub fn aggiorna_da_solo(cartella_dati: &Path, cambia: impl FnOnce(&mut Stato)) -> Result<(), NonScritto> {
        let _mio = Lucchetto::prendi(cartella_dati).map_err(|e| match e {
            NonPreso::Occupato => NonScritto::Occupato,
            NonPreso::Errore => NonScritto::Disco,
        })?;
        togli_temporanei(cartella_dati);
        Stato::aggiorna(cartella_dati, cambia).map_err(|_| NonScritto::Disco)
    }
}

/// I temporanei rimasti da chi è morto mentre scriveva. Solo col lucchetto: se no potrebbero essere di
/// chi sta scrivendo.
fn togli_temporanei(cartella_dati: &Path) {
    for voce in std::fs::read_dir(cartella_dati).into_iter().flatten().flatten() {
        let nome = voce.file_name();
        if nome.to_str().is_some_and(|n| n.starts_with(NOME) && n.ends_with(".tmp")) {
            let _ = std::fs::remove_file(voce.path());
        }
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
            "nonPartite": ["3.0.9"],
            "scambio": { "da": "3.0.0", "a": "3.1.0", "impronte": { "assistente.exe": "ab12" }, "domani": [1] },
            "ritorno": "2.9.0",
            "propriaVerificata": "3.0.0",
            "scartata": "3.0.7",
            "diversaDetta": "2.8.0",
            "ultimoEsito": { "versione": "3.0.9", "motivo": "file", "domani": true },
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
        assert_eq!(letto.non_partite, [v("3.0.9")]);
        let scambio = letto.scambio.clone().unwrap();
        assert_eq!((scambio.da, scambio.a), (v("3.0.0"), v("3.1.0")));
        assert_eq!(scambio.impronte, [("assistente.exe".to_owned(), "ab12".to_owned())].into());
        assert_eq!((letto.ritorno, letto.scartata), (Some(v("2.9.0")), Some(v("3.0.7"))));
        let esito = letto.ultimo_esito.clone().unwrap();
        assert_eq!((esito.versione, esito.motivo.as_str(), esito.extra.len()), (v("3.0.9"), "file", 1));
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
        let casi: [Caso; 16] = [
            ("ultimoControllo", json!("ieri"), |s| s.ultimo_controllo = None),
            ("pronta", json!("3.1"), |s| s.pronta = None),
            ("pronta", json!(31), |s| s.pronta = None),
            ("alProssimoAvvio", json!("v3.1.0"), |s| s.al_prossimo_avvio = None),
            ("escluse", json!("3.0.9"), |s| s.escluse.clear()),
            ("escluse", json!(["3.0.8", "3.x", 7, "3.0.9"]), |_| {}),
            ("nonPartite", json!("3.0.9"), |s| s.non_partite.clear()),
            ("nonPartite", json!([{}, "3.0.9"]), |_| {}),
            ("scambio", json!({ "da": "3.0.0" }), |s| s.scambio = None),
            ("scambio", json!({ "da": "3.0.0", "a": "../..", "impronte": {} }), |s| s.scambio = None),
            // Senza le impronte non si saprebbe che cosa rimettere.
            ("scambio", json!({ "da": "3.0.0", "a": "3.1.0" }), |s| s.scambio = None),
            ("ritorno", json!("indietro"), |s| s.ritorno = None),
            ("propriaVerificata", json!({}), |s| s.propria_verificata = None),
            ("scartata", json!("3"), |s| s.scartata = None),
            ("ultimoEsito", json!("3.0.9"), |s| s.ultimo_esito = None),
            ("ultimoEsito", json!({ "versione": "../..", "motivo": "file" }), |s| s.ultimo_esito = None),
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

    /// Uno stato di prima che questi campi ci fossero si legge e si riscrive uguale.
    #[test]
    fn stato_senza_i_campi_nuovi() {
        let dati = tempfile::tempdir().unwrap();
        let mut di_prima = pieno();
        for campo in ["scartata", "ultimoEsito", "nonPartite"] {
            di_prima.as_object_mut().unwrap().remove(campo);
        }
        scrivi(dati.path(), &di_prima.to_string());
        assert_eq!(prendi_esito(dati.path()), None);
        Stato::aggiorna(dati.path(), |_| ()).unwrap();
        assert_eq!(sul_disco(dati.path()), di_prima);
    }

    #[test]
    fn esito_letto_una_volta() {
        let dati = tempfile::tempdir().unwrap();
        let mut senza = pieno();
        senza.as_object_mut().unwrap().remove("ultimoEsito");
        scrivi(dati.path(), &senza.to_string());
        assert!(salva_esito(dati.path(), v("3.1.0"), "sorvegliante"));
        let atteso = UltimoEsito { versione: v("3.1.0"), motivo: "sorvegliante".into(), extra: Map::new() };
        assert_eq!(prendi_esito(dati.path()), Some(atteso));
        assert_eq!(prendi_esito(dati.path()), None);
        assert_eq!(sul_disco(dati.path()), senza, "gli altri campi restano");
    }

    /// Mentre un altro scambia non si scrive e non si toglie niente.
    #[test]
    fn esito_e_lucchetto_dello_scambio() {
        let dati = tempfile::tempdir().unwrap();
        assert!(salva_esito(dati.path(), v("3.1.0"), "file"));
        let altrui = crate::lucchetto::Lucchetto::prendi(dati.path()).unwrap();
        assert!(!salva_esito(dati.path(), v("3.2.0"), "registro"));
        assert_eq!(prendi_esito(dati.path()), None);
        drop(altrui);
        assert_eq!(prendi_esito(dati.path()).unwrap().versione, v("3.1.0"));
    }

    /// Chi non tiene già il lucchetto non scrive mentre lo tiene un altro, e lo sa.
    #[test]
    fn da_solo_rispetta_il_lucchetto() {
        let dati = tempfile::tempdir().unwrap();
        scrivi(dati.path(), &pieno().to_string());
        let altrui = Lucchetto::prendi(dati.path()).unwrap();
        let mut chiamata = false;
        assert_eq!(Stato::aggiorna_da_solo(dati.path(), |_| chiamata = true), Err(NonScritto::Occupato));
        assert!(!chiamata);
        drop(altrui);
        assert_eq!(Stato::aggiorna_da_solo(dati.path(), |s| s.pronta = None), Ok(()));
        assert!(Lucchetto::prendi(dati.path()).is_ok(), "non l'ha lasciato");
        let letto = Stato::leggi(dati.path());
        assert_eq!((letto.pronta, letto.escluse.len()), (None, 2));
        std::fs::remove_file(dati.path().join("aggiornamento.json")).unwrap();
        std::fs::create_dir(dati.path().join("aggiornamento.json")).unwrap();
        assert_eq!(Stato::aggiorna_da_solo(dati.path(), |_| ()), Err(NonScritto::Disco));
    }

    /// Ognuno ha il suo temporaneo; quelli rimasti da un processo morto li toglie chi scrive da solo.
    #[test]
    fn temporanei_propri_e_ripuliti() {
        let dati = tempfile::tempdir().unwrap();
        let altrui = ["aggiornamento.json.tmp", "aggiornamento.json.1.tmp"].map(|n| dati.path().join(n));
        for t in &altrui {
            std::fs::write(t, "mezzo").unwrap();
        }
        std::fs::write(dati.path().join("altro.tmp"), "").unwrap();
        Stato::aggiorna(dati.path(), |s| s.pronta = Some(v("3.1.0"))).unwrap();
        assert!(altrui.iter().all(|t| std::fs::read_to_string(t).is_ok_and(|t| t == "mezzo")), "può essere di chi sta scrivendo");
        Stato::aggiorna_da_solo(dati.path(), |_| ()).unwrap();
        let mut nomi: Vec<_> = std::fs::read_dir(dati.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        nomi.sort();
        assert_eq!(nomi, ["aggiornamento.json", "aggiornamento.lock", "altro.tmp"]);
    }

    /// Se non si può togliere non si dà: si ripeterebbe a ogni avvio.
    #[test]
    fn esito_che_non_si_toglie() {
        let dati = tempfile::tempdir().unwrap();
        assert!(salva_esito(dati.path(), v("3.1.0"), "file"));
        let temporaneo = dati.path().join(format!("aggiornamento.json.{}.tmp", std::process::id()));
        std::fs::create_dir(&temporaneo).unwrap();
        assert_eq!(prendi_esito(dati.path()), None);
        std::fs::remove_dir(&temporaneo).unwrap();
        assert!(prendi_esito(dati.path()).is_some());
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
