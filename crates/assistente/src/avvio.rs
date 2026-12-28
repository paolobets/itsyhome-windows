//! Dove sta la configurazione e, al primo avvio, l'import dalla v2.

use crate::ponte::con_benvenuto::DA_FARE;
use casa_core::config::{cartella_config, file_config_v2, importa_v2, ConfigStore, FILE_ROTTO};
use casa_core::segreti::Segreti;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Cartella di configurazione alternativa (prove locali). Quando c'è, l'import dalla v2 è spento:
/// una prova non deve mai leggere il file vero della v2 né toccare i suoi token.
pub const VAR_CARTELLA: &str = "ITSYHOME_ASSISTENTE_DIR";

/// La cartella della configurazione e il file v2 da importare (assente in prova).
pub fn cartelle(var: Option<OsString>) -> (PathBuf, Option<PathBuf>) {
    match var.filter(|v| !v.is_empty()) {
        Some(v) => (PathBuf::from(v), None),
        None => (cartella_config(), file_config_v2()),
    }
}

/// La cartella dei dati locali (H1, Task 8; P20): lo storico dei lavori di Claude. Con la variabile
/// di prova la stessa cartella di prova (una prova non tocca mai `%LOCALAPPDATA%`); senza, quella
/// dei dati locali di isola (non Roaming: D20). Ci sta anche `aggiornamento.json` (H4).
pub fn cartella_locale(var: Option<OsString>) -> PathBuf {
    match var.filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => casa_core::config::cartella_dati_locali(),
    }
}

/// Se questa è un'installazione nuova: né `assistente.json` né quello messo da parte perché rotto. Va chiesto
/// prima dell'import dalla v2 e di ogni scrittura della configurazione. Se non si riesce a sapere, no.
pub fn installazione_nuova(dir: &Path) -> bool {
    ["assistente.json", FILE_ROTTO].iter().all(|nome| matches!(dir.join(nome).try_exists(), Ok(false)))
}

/// Importa la v2 solo se `assistente.json` non esiste ancora e il file v2 c'è; il risultato si
/// salva subito. Restituisce l'errore da mostrare nelle Impostazioni: in quel caso non si scrive
/// nulla e si parte con la configurazione vuota (al prossimo avvio l'import si ritenta).
/// Con `assistente.json.rotto` (un file illeggibile messo da parte) non si importa: la v2
/// riscriverebbe configurazione e token del portachiavi al posto di quelli buoni (pre-flight P13).
/// Per lo stesso motivo non si importa se non si riesce a sapere se i due file ci sono.
pub fn importa_se_serve(dir: &Path, v2: Option<&Path>, segreti: &dyn Segreti) -> Option<String> {
    let v2 = v2?;
    if !installazione_nuova(dir) {
        return None;
    }
    match importa_v2(v2, segreti) {
        Ok(Some(mut config)) => {
            // Insieme al resto: se isola si interrompe qui, al prossimo avvio il giro di benvenuto (H4) è ancora
            // da fare, anche se l'installazione non è più nuova.
            config.benvenuto = DA_FARE.to_owned();
            ConfigStore::apri(dir).salva(&config).err().map(|e| format!("configurazione importata ma non salvata: {e}"))
        }
        Ok(None) => None,
        Err(e) => Some(format!("import dalla versione precedente non riuscito: {e}")),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use casa_core::segreti::MemoriaSegreti;

    fn fixture(nome: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../casa-core/tests/fixture").join(nome)
    }

    #[test]
    fn la_variabile_sceglie_la_cartella_e_spegne_l_import() {
        let (dir, v2) = cartelle(Some("C:/prova/assistente".into()));
        assert_eq!(dir, PathBuf::from("C:/prova/assistente"));
        assert_eq!(v2, None);
        let (dir, _) = cartelle(Some("".into()));
        assert_eq!(dir, cartella_config());
    }

    /// H1, D20 (P20, P21): con la variabile la cartella di prova, ovunque; senza, su Windows quella
    /// dei dati locali di isola, diversa dalla configurazione (Roaming).
    #[test]
    fn cartella_locale_segue_la_prova() {
        assert_eq!(cartella_locale(Some("X".into())), PathBuf::from("X"));
        assert_eq!(cartella_locale(Some("C:/prova/assistente".into())), PathBuf::from("C:/prova/assistente"));
        #[cfg(windows)]
        {
            let vera = cartella_locale(None);
            assert!(vera.to_string_lossy().to_lowercase().contains("itsyhome"), "{}", vera.display());
            assert_ne!(vera, cartella_config());
            assert_eq!(cartella_locale(Some("".into())), vera, "vuota vale come assente");
        }
    }

    #[test]
    fn primo_avvio_importa_e_salva() {
        let dir = tempfile::tempdir().unwrap();
        let segreti = MemoriaSegreti::new();
        assert_eq!(importa_se_serve(dir.path(), Some(&fixture("v2-completa.json")), &segreti), None);
        let c = ConfigStore::apri(dir.path()).leggi();
        assert!(c.importata_da_v2);
        assert_eq!(c.favorites, ["light.a", "switch.b"]);
        assert_eq!(segreti.leggi("env2").unwrap().as_deref(), Some("tok-finto-2"));
    }

    /// H3, Task 4b: se non si sa se `assistente.json` c'è (qui un percorso che il sistema rifiuta) non
    /// si importa: la v2 riscriverebbe i token del portachiavi.
    #[test]
    fn se_non_si_sa_se_c_e_non_importa() {
        let dir = tempfile::tempdir().unwrap();
        let segreti = MemoriaSegreti::new();
        let esito = importa_se_serve(&dir.path().join("a\0b"), Some(&fixture("v2-completa.json")), &segreti);
        assert_eq!(segreti.leggi("env2").unwrap(), None);
        assert_eq!(esito, None);
    }

    #[test]
    fn con_la_configurazione_gia_presente_non_importa() {
        let dir = tempfile::tempdir().unwrap();
        ConfigStore::apri(dir.path()).salva(&Default::default()).unwrap();
        let segreti = MemoriaSegreti::new();
        assert_eq!(importa_se_serve(dir.path(), Some(&fixture("v2-completa.json")), &segreti), None);
        assert!(!ConfigStore::apri(dir.path()).leggi().importata_da_v2);
        assert_eq!(segreti.leggi("env2").unwrap(), None);
    }

    #[test]
    fn import_fallito_lascia_l_errore_e_nessun_file() {
        let dir = tempfile::tempdir().unwrap();
        let errore = importa_se_serve(dir.path(), Some(&fixture("v2-corrotta.json")), &MemoriaSegreti::new());
        assert!(errore.unwrap().starts_with("import dalla versione precedente non riuscito"));
        assert!(!dir.path().join("assistente.json").exists());
    }

    /// H1, pre-flight P13: dopo un `assistente.json` illeggibile messo da parte come `.rotto`, il
    /// file della configurazione manca; al riavvio la v2 non deve riscrivere configurazione e token.
    #[test]
    fn niente_import_dopo_un_file_rotto() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("assistente.json.rotto"), "{ rotto").unwrap();
        let segreti = MemoriaSegreti::new();
        assert_eq!(importa_se_serve(dir.path(), Some(&fixture("v2-completa.json")), &segreti), None);
        assert!(!dir.path().join("assistente.json").exists());
        assert_eq!(segreti.leggi("env1").unwrap(), None);
        assert_eq!(segreti.leggi("env2").unwrap(), None);
        assert_eq!(std::fs::read_to_string(dir.path().join("assistente.json.rotto")).unwrap(), "{ rotto");
    }

    /// H4, D17: nuova prima dell'import dalla v2, che scrive la configurazione; dopo non lo è più.
    #[test]
    fn installazione_nuova_prima_dell_import() {
        let dir = tempfile::tempdir().unwrap();
        assert!(installazione_nuova(dir.path()));
        assert!(installazione_nuova(&dir.path().join("cartella-che-manca")));
        assert_eq!(importa_se_serve(dir.path(), Some(&fixture("v2-completa.json")), &MemoriaSegreti::new()), None);
        assert!(!installazione_nuova(dir.path()));
        assert!(!installazione_nuova(&dir.path().join("a\0b")), "se non si sa, no");
    }

    #[test]
    fn con_la_configurazione_niente_giro() {
        let dir = tempfile::tempdir().unwrap();
        assert!(installazione_nuova(dir.path()));
        // Anche vuota o illeggibile: c'è.
        std::fs::write(dir.path().join("assistente.json"), "").unwrap();
        assert!(!installazione_nuova(dir.path()));
    }

    #[test]
    fn con_il_file_rotto_niente_giro() {
        let dir = tempfile::tempdir().unwrap();
        assert!(installazione_nuova(dir.path()));
        std::fs::write(dir.path().join(FILE_ROTTO), "{ rotto").unwrap();
        assert!(!installazione_nuova(dir.path()));
    }

    #[test]
    fn senza_file_v2_non_fa_nulla() {
        let dir = tempfile::tempdir().unwrap();
        let segreti = MemoriaSegreti::new();
        assert_eq!(importa_se_serve(dir.path(), None, &segreti), None);
        assert_eq!(importa_se_serve(dir.path(), Some(&dir.path().join("manca.json")), &segreti), None);
        assert!(!dir.path().join("assistente.json").exists());
    }
}
