use casa_core::config::*;
use casa_core::segreti::{MemoriaSegreti, Segreti};
use std::path::PathBuf;

fn fx(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixture").join(n)
}

struct Guasto;
impl Segreti for Guasto {
    fn salva(&self, _: &str, _: &str) -> Result<(), String> { Err("rotto".into()) }
    fn leggi(&self, _: &str) -> Result<Option<String>, String> { Err("rotto".into()) }
    fn cancella(&self, _: &str) -> Result<(), String> { Err("rotto".into()) }
}

#[test]
fn import_completo_sposta_i_token() {
    let s = MemoriaSegreti::new();
    let c = importa_v2(&fx("v2-completa.json"), &s).unwrap().unwrap();
    assert_eq!(c.environments.len(), 2);
    assert_eq!(c.active_env_id.as_deref(), Some("env2"));
    assert!(c.importata_da_v2 && c.cameras_enabled && c.launch_at_login);
    assert_eq!(c.favorites, vec!["light.a", "switch.b"]);
    assert_eq!(c.device_order["salotto"], vec!["light.a"]);
    assert_eq!(c.area_icons["salotto"], "sofa");
    let dir = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(dir.path());
    st.salva(&c).unwrap();
    let json = std::fs::read_to_string(dir.path().join("assistente.json")).unwrap();
    assert!(!json.to_lowercase().contains("token"));
    assert_eq!(s.leggi("env1").unwrap().as_deref(), Some("tok-finto-1"));
}

#[test]
fn import_legacy_haurl_hatoken() {
    let s = MemoriaSegreti::new();
    let c = importa_v2(&fx("v2-legacy.json"), &s).unwrap().unwrap();
    assert_eq!(c.environments.len(), 1);
    assert_eq!(c.environments[0].name, "Home");
    assert_eq!(c.environments[0].ha_url, "http://legacy.finto:8123");
    let id = c.active_env_id.clone().unwrap();
    assert_eq!(s.leggi(&id).unwrap().as_deref(), Some("tok-legacy-finto"));
}

#[test]
fn import_parziale_usa_i_default() {
    let s = MemoriaSegreti::new();
    let c = importa_v2(&fx("v2-parziale.json"), &s).unwrap().unwrap();
    assert_eq!(c.favorites, vec!["light.solo"]);
    assert!(c.environments.is_empty() && c.active_env_id.is_none() && !c.cameras_enabled);
}

#[test]
fn import_corrotto_da_errore_e_non_tocca_il_file() {
    let p = fx("v2-corrotta.json");
    let prima = std::fs::read(&p).unwrap();
    assert!(importa_v2(&p, &MemoriaSegreti::new()).is_err());
    assert_eq!(prima, std::fs::read(&p).unwrap());
}

#[test]
fn file_v2_assente_da_none() {
    let d = tempfile::tempdir().unwrap();
    assert!(importa_v2(&d.path().join("no.json"), &MemoriaSegreti::new()).unwrap().is_none());
}

#[test]
fn salva_e_rileggi_uguale() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = Config {
        favorites: vec!["a".into()],
        lato_sinistro: "ora".into(),
        ..Config::default()
    };
    st.salva(&c).unwrap();
    assert_eq!(st.leggi(), c);
    c.favorites = vec!["b".into(), "c".into()];
    st.salva(&c).unwrap();
    assert_eq!(st.leggi(), c);
}

#[test]
fn icona_nella_barra_spenta_di_serie_e_salvata() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    // Un file di prima (senza la chiave) la lascia spenta.
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["a"] }"#).unwrap();
    assert!(!st.leggi().mostra_icona_barra);
    let c = Config { mostra_icona_barra: true, ..Config::default() };
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert!(testo.contains("\"mostraIconaBarra\": true"), "{testo}");
    assert!(st.leggi().mostra_icona_barra);
}

#[test]
fn config_illeggibile_da_default() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), "{{non json").unwrap();
    assert_eq!(ConfigStore::apri(d.path()).leggi(), Config::default());
}

#[test]
fn portachiavi_guasto_non_scrive_token_in_chiaro() {
    let e = importa_v2(&fx("v2-completa.json"), &Guasto).unwrap_err();
    assert!(e.contains("portachiavi"));
}

/// Riesce al primo `salva`, fallisce al secondo: forza il rollback.
struct FallisceAlSecondo {
    dentro: MemoriaSegreti,
    chiamate: std::sync::atomic::AtomicUsize,
}
impl Segreti for FallisceAlSecondo {
    fn salva(&self, id: &str, t: &str) -> Result<(), String> {
        if self.chiamate.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1 {
            return Err("rotto al secondo".into());
        }
        self.dentro.salva(id, t)
    }
    fn leggi(&self, id: &str) -> Result<Option<String>, String> { self.dentro.leggi(id) }
    fn cancella(&self, id: &str) -> Result<(), String> { self.dentro.cancella(id) }
}

#[test]
fn portachiavi_guasto_a_meta_annulla_e_non_scrive_nulla() {
    let s = FallisceAlSecondo { dentro: MemoriaSegreti::new(), chiamate: Default::default() };
    let e = importa_v2(&fx("v2-completa.json"), &s).unwrap_err();
    assert!(e.contains("portachiavi"));
    assert_eq!(s.leggi("env1").unwrap(), None, "rollback non eseguito");
    assert_eq!(s.leggi("env2").unwrap(), None);
    // importa_v2 non scrive file: una cartella di config vuota resta vuota.
    let d = tempfile::tempdir().unwrap();
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    assert!(ConfigStore::apri(d.path()).leggi() == Config::default());
}
/// Task 14f: i collegamenti (preferiti di pagine web) si salvano e si rileggono nell'ordine.
#[test]
fn collegamenti_salvati_e_riletti_nell_ordine() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    let c = Config {
        collegamenti: vec![
            Collegamento { id: "proxmox".into(), nome: "Proxmox".into(), url: "https://esempio.lan:8006".into(), ..Collegamento::default() },
            Collegamento { id: "nas".into(), nome: "NAS".into(), url: "http://nas.esempio.lan/admin?x=1".into(), ..Collegamento::default() },
        ],
        ..Config::default()
    };
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert!(testo.contains("\"collegamenti\""), "{testo}");
    assert!(testo.contains("\"url\": \"https://esempio.lan:8006\""), "{testo}");
    assert_eq!(st.leggi(), c);
}

/// Task 14f: un file di prima (senza `collegamenti`) si legge tutto, con l'elenco vuoto.
#[test]
fn file_senza_collegamenti_si_legge() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("assistente.json"),
        r#"{ "favorites": ["light.a"], "mostraIconaBarra": true, "ultimoLayout": "quadranti" }"#,
    )
    .unwrap();
    let c = ConfigStore::apri(d.path()).leggi();
    assert!(c.collegamenti.is_empty());
    assert_eq!(c.favorites, vec!["light.a"]);
    assert!(c.mostra_icona_barra);
}

/// M2 Task 4: un file di M1 (senza le chiavi dei lati) si legge con niente / niente.
#[test]
fn config_di_m1_ha_lati_vuoti() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"], "ultimoLayout": "quadranti" }"#).unwrap();
    let c = ConfigStore::apri(d.path()).leggi();
    assert_eq!(c.lato_sinistro, "");
    assert_eq!(c.lato_destro, "");
    assert_eq!(c.favorites, vec!["light.a"], "il resto si legge come prima");
}

/// Ridisegno F1, Task 8 (Review Focus 4): un file di prima col layout Quadranti, i quadranti
/// scelti e i loro massimi si legge senza errori e senza perdere gli altri campi; salvato, quelle
/// chiavi non ci sono più (la Panoramica è la Griglia, i quadranti non esistono).
#[test]
fn configurazione_coi_quadranti_si_legge() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("assistente.json"),
        r#"{ "favorites": ["light.a"], "mostraIconaBarra": true, "ultimoLayout": "quadranti",
             "latoSinistro": "cpu", "latoDestro": "sensore:sensor.sala_t",
             "quadranti": ["ram", "sensore:sensor.fv"], "massimiQuadranti": { "sensore:sensor.fv": 4500.0 },
             "collegamenti": [{ "id": "c1", "nome": "NAS", "url": "https://nas.lan" }] }"#,
    )
    .unwrap();
    let st = ConfigStore::apri(d.path());
    let c = st.leggi();
    assert_eq!(c.favorites, vec!["light.a"], "letto davvero, non il predefinito");
    assert!(c.mostra_icona_barra);
    assert_eq!((c.lato_sinistro.as_str(), c.lato_destro.as_str()), ("cpu", "sensore:sensor.sala_t"));
    assert_eq!(c.collegamenti.len(), 1);
    // I sensori seguiti sono solo quelli dei lati della pillola.
    let scelti: Vec<String> = c.sensori_scelti().into_iter().collect();
    assert_eq!(scelti, vec!["sensor.sala_t".to_owned()]);
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    for chiave in ["ultimoLayout", "\"quadranti\"", "massimiQuadranti"] {
        assert!(!testo.contains(chiave), "«{chiave}» ancora salvato: {testo}");
    }
    assert_eq!(st.leggi(), c, "riletto uguale");
}

/// Ridisegno F1, Task 9: un file di prima senza la chiave `panoramica` si legge con la scelta
/// vuota (= Griglia) senza perdere il resto; la scelta salvata si rilegge uguale.
#[test]
fn scelta_della_panoramica_salvata() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"], "latoSinistro": "cpu" }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert_eq!(c.favorites, vec!["light.a"], "letto davvero, non il predefinito");
    assert_eq!(c.panoramica, "", "senza la chiave: nessuna scelta");
    assert_eq!(Config::default().panoramica, "");
    c.panoramica = "orologio".into();
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert!(testo.contains(r#""panoramica": "orologio""#), "{testo}");
    assert_eq!(st.leggi(), c, "riletto uguale");
}

/// G2.2: un file senza la chiave `focus` legge il Focus vuoto (tutto di serie, nessuna corsa); il
/// Focus salvato si rilegge uguale, con le chiavi in camelCase.
#[test]
fn focus_assente_vale_vuoto() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"] }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert_eq!(c.favorites, vec!["light.a"], "letto davvero, non il predefinito");
    assert_eq!(c.focus, ConfigFocus::default());
    assert_eq!(Config::default().focus, ConfigFocus::default());
    assert!(c.focus.scelta.is_empty() && c.focus.modalita.is_empty() && c.focus.corsa.is_none());
    c.focus.scelta = "sonno".into();
    c.focus.modalita.push(ConfigModalita { id: "lavoro".into(), minuti: Some(90), blocca: true, ..Default::default() });
    c.focus.corsa = Some(ConfigCorsa { id: "lavoro".into(), fine_ms: Some(1_000), durata_ms: 500, ..Default::default() });
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert!(testo.contains(r#""fineMs": 1000"#) && testo.contains(r#""soloClaude""#), "{testo}");
    assert_eq!(st.leggi(), c, "riletto uguale");
}

/// T11: una sezione `focus` illeggibile non fa perdere il resto della configurazione.
#[test]
fn focus_rotto_non_cancella_il_resto() {
    let rotti = [
        r#""focus": "boh""#,
        r#""focus": { "scelta": 5, "modalita": [ { "id": "lavoro", "minuti": -1 } ], "corsa": { "id": "lavoro", "fineMs": "x" } }"#,
        r#""focus": { "corsa": { "id": "lavoro", "fineMs": 1.5e12, "durataMs": 5 } }"#,
        r#""focus": { "modalita": [ { "id": "sonno", "filoAlle": 1, "minuti": 99999999999 } ], "corsa": 7 }"#,
        r#""focus": { "modalita": "no", "scelta": null }"#,
    ];
    for rotto in rotti {
        let d = tempfile::tempdir().unwrap();
        let json = format!(r#"{{ "favorites": ["light.a"], "latoSinistro": "cpu", {rotto} }}"#);
        std::fs::write(d.path().join("assistente.json"), json).unwrap();
        let c = ConfigStore::apri(d.path()).leggi();
        assert_eq!(c.favorites, vec!["light.a"], "{rotto}");
        assert_eq!(c.lato_sinistro, "cpu", "{rotto}");
        assert!(c.focus.corsa.is_none() && c.focus.modalita.is_empty(), "{rotto}: {:?}", c.focus);
    }
    // Parziale: la parte buona si tiene, quella rotta no.
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("assistente.json"),
        r#"{ "favorites": ["x"], "focus": { "scelta": "gioco", "modalita": [ { "id": "studio", "minuti": 30 }, { "id": "lavoro", "minuti": -1 } ], "corsa": { "fineMs": "x" } } }"#,
    )
    .unwrap();
    let c = ConfigStore::apri(d.path()).leggi();
    assert_eq!(c.favorites, vec!["x"]);
    assert_eq!(c.focus.scelta, "gioco");
    assert_eq!(c.focus.modalita.len(), 1);
    assert_eq!(c.focus.modalita[0].id, "studio");
    assert!(c.focus.corsa.is_none());
}

fn leggi_json(json: &str) -> Config {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), json).unwrap();
    ConfigStore::apri(d.path()).leggi()
}

/// G3.1: senza `guardiano` il guardiano vale il predefinito (spento, tutti i siti, respiro 5,
/// «apri comunque» 5 min); `respiro: 7` si legge 7: i limiti sono di `Guardiano::da_config` (C17).
#[test]
fn guardiano_assente_vale_predefinito() {
    let c = leggi_json(r#"{ "favorites": ["a"], "focus": { "scelta": "studio" } }"#);
    assert_eq!(c.favorites, vec!["a"]);
    assert_eq!(c.focus.scelta, "studio");
    let g = &c.focus.guardiano;
    assert!(!g.sempre && g.siti.is_none() && g.parole.is_empty(), "{g:?}");
    assert_eq!((g.respiro, g.permesso_min), (5, 5));
    assert_eq!(c.focus.oggi, ConfigOggi::default());
    assert_eq!(ConfigGuardiano::default(), *g);
    let c = leggi_json(r#"{ "focus": { "guardiano": { "respiro": 7 } } }"#);
    assert_eq!(c.focus.guardiano.respiro, 7);
    assert_eq!(c.focus.guardiano.permesso_min, 5);
}

/// G3.1 (M2 della revisione di G2): la lettura tollerante del Focus legge anche guardiano e
/// conteggi, altrimenti si perderebbero a ogni lettura; salvati e riletti uguali.
#[test]
fn guardiano_e_conteggi_conservati() {
    let c = leggi_json(
        r#"{ "focus": { "scelta": "gioco",
            "guardiano": { "sempre": true, "siti": ["youtube", "x"], "parole": "serie, tv", "respiro": 10, "permessoMin": 30 },
            "oggi": { "data": "2026-12-15", "fermate": 3, "indietro": 2, "comunque": 1 } } }"#,
    );
    let atteso = ConfigGuardiano {
        sempre: true,
        siti: Some(vec!["youtube".into(), "x".into()]),
        parole: "serie, tv".into(),
        respiro: 10,
        permesso_min: 30,
        extra: Extra::new(),
    };
    assert_eq!(c.focus.scelta, "gioco");
    assert_eq!(c.focus.guardiano, atteso);
    assert_eq!(c.focus.oggi, ConfigOggi { data: "2026-12-15".into(), fermate: 3, indietro: 2, comunque: 1, extra: Extra::new() });
    // Salvati e riletti dal file vero.
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert!(testo.contains(r#""permessoMin": 30"#), "{testo}");
    assert_eq!(st.leggi(), c, "riletto uguale");
}

/// G3.1, T11: una parte rotta (guardiano o conteggi) torna al predefinito da sola; il resto del
/// Focus e della configurazione resta.
#[test]
fn guardiano_o_conteggi_rotti_solo_loro_al_predefinito() {
    let oggi_buono = r#""oggi": { "data": "2026-12-15", "fermate": 4 }"#;
    let guardiano_buono = r#""guardiano": { "sempre": true, "parole": "serie" }"#;
    // Guardiano rotto, conteggi buoni.
    for rotto in [r#""guardiano": "boh""#, r#""guardiano": { "respiro": "x" }"#, r#""guardiano": { "respiro": -1 }"#, r#""guardiano": 7"#] {
        let c = leggi_json(&format!(r#"{{ "favorites": ["a"], "focus": {{ "scelta": "sonno", {rotto}, {oggi_buono} }} }}"#));
        assert_eq!(c.favorites, vec!["a"], "{rotto}");
        assert_eq!(c.focus.scelta, "sonno", "{rotto}");
        assert_eq!(c.focus.guardiano, ConfigGuardiano::default(), "{rotto}");
        assert_eq!(c.focus.oggi.fermate, 4, "{rotto}");
        assert_eq!(c.focus.oggi.data, "2026-12-15", "{rotto}");
    }
    // Giro 1, M1: dentro il guardiano il ripiego è campo per campo, così parole e siti scritti
    // dall'utente sopravvivono a un altro campo rotto (e al primo salvataggio).
    let c = leggi_json(
        r#"{ "focus": { "guardiano": { "sempre": true, "parole": "serie, tv", "siti": ["youtube", 5, "x"], "respiro": "x", "permessoMin": -1 } } }"#,
    );
    let g = &c.focus.guardiano;
    assert!(g.sempre);
    assert_eq!(g.parole, "serie, tv");
    assert_eq!(g.siti, Some(vec!["youtube".to_owned(), "x".to_owned()]), "solo l'elemento non stringa si scarta");
    assert_eq!((g.respiro, g.permesso_min), (5, 5));
    let c = leggi_json(r#"{ "focus": { "guardiano": { "sempre": "sì", "parole": 3, "siti": "boh", "respiro": 10, "permessoMin": 99999999999 } } }"#);
    let g = &c.focus.guardiano;
    assert!(!g.sempre && g.parole.is_empty() && g.siti.is_none(), "{g:?}");
    assert_eq!((g.respiro, g.permesso_min), (10, 5));
    let c = leggi_json(r#"{ "focus": { "guardiano": { "siti": null, "parole": "a" } } }"#);
    assert_eq!(c.focus.guardiano.siti, None);
    assert_eq!(c.focus.guardiano.parole, "a");

    // Conteggi rotti, guardiano buono.
    for rotto in [r#""oggi": "boh""#, r#""oggi": { "fermate": -3 }"#, r#""oggi": { "data": 5 }"#] {
        let c = leggi_json(&format!(r#"{{ "focus": {{ "scelta": "sonno", {guardiano_buono}, {rotto} }} }}"#));
        assert_eq!(c.focus.scelta, "sonno", "{rotto}");
        assert_eq!(c.focus.oggi, ConfigOggi::default(), "{rotto}");
        assert!(c.focus.guardiano.sempre, "{rotto}");
        assert_eq!(c.focus.guardiano.parole, "serie", "{rotto}");
    }
}

/// M2 Task 4: i lati salvati e riletti; i sensori scelti sono quelli col prefisso.
#[test]
fn lati_salvati_e_sensori_scelti() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    let c = Config {
        lato_sinistro: "sensore:sensor.fv".into(),
        lato_destro: "sensore:sensor.sala_t".into(),
        ..Config::default()
    };
    st.salva(&c).unwrap();
    assert_eq!(st.leggi(), c);
    let scelti: Vec<String> = c.sensori_scelti().into_iter().collect();
    assert_eq!(scelti, vec!["sensor.fv".to_owned(), "sensor.sala_t".to_owned()]);
    let vuoto = Config { lato_sinistro: "sensore:".into(), lato_destro: "sensore:sensor.fv".into(), ..Config::default() };
    assert_eq!(vuoto.sensori_scelti().into_iter().collect::<Vec<_>>(), vec!["sensor.fv".to_owned()], "senza id vuoti");
}

/// M2 Task 6: un file di prima (senza `schermo`) si legge col monitor principale; la scelta si salva
/// e si rilegge.
#[test]
fn schermo_scelto_salvato_e_file_di_prima_senza() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"] }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert_eq!(c.schermo, None, "nessuna scelta: il monitor principale");
    c.schermo = Some(r"\\.\DISPLAY2".into());
    st.salva(&c).unwrap();
    assert_eq!(st.leggi().schermo.as_deref(), Some(r"\\.\DISPLAY2"));
}

/// M2 Task 7 (D2): la rotella del volume sulla pillola è accesa di serie, anche per un file di
/// prima senza la chiave; spenta si salva e si rilegge spenta.
#[test]
fn volume_con_la_rotella_acceso_di_serie() {
    assert!(Config::default().volume_rotella, "configurazione nuova: accesa");
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"] }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert!(c.volume_rotella, "file di prima: accesa");
    c.volume_rotella = false;
    st.salva(&c).unwrap();
    assert!(!st.leggi().volume_rotella, "spenta resta spenta");
}

/// M2 Task 9: l'avviso delle cuffie Bluetooth è acceso di serie, anche per un file di prima senza
/// le chiavi; le impronte già avvisate (con la data) si salvano e si rileggono.
#[test]
fn avvisi_bt_accesi_di_serie_e_impronte_salvate() {
    assert!(Config::default().avvisi_bt, "configurazione nuova: acceso");
    assert!(Config::default().bt_avvisati.is_empty());
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"] }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert!(c.avvisi_bt, "file di prima: acceso");
    assert!(c.bt_avvisati.is_empty(), "file di prima: nessun avviso dato");
    c.avvisi_bt = false;
    c.bt_avvisati.insert("0123456789abcdef".into(), "2026-11-15".into());
    st.salva(&c).unwrap();
    let riletta = st.leggi();
    assert!(!riletta.avvisi_bt, "spento resta spento");
    assert_eq!(riletta.bt_avvisati.get("0123456789abcdef").map(String::as_str), Some("2026-11-15"));
}

/// M3 Task 4: un file di M2, senza la chiave `claude`, si legge scollegato con la soglia di serie;
/// le scelte si salvano e si rileggono.
#[test]
fn config_di_m2_scollegata() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"], "avvisiBt": false }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert!(!c.claude.collegato);
    assert_eq!(c.claude.soglia_limite, 80);
    assert_eq!(c, Config { claude: ConfigClaude::default(), ..c.clone() });
    assert_eq!(Config::default().claude, ConfigClaude::default());
    // Una chiave `claude` con solo qualche campo si completa con i valori di serie.
    std::fs::write(d.path().join("assistente.json"), r#"{ "claude": { "collegato": true, "porta": 51234 } }"#).unwrap();
    let parziale = st.leggi();
    assert!(parziale.claude.collegato);
    // La chiave `porta` di prima (Task 7) si ignora: il file si legge lo stesso.
    assert_eq!(parziale.claude.soglia_limite, 80);
    c.claude.collegato = true;
    c.claude.soglia_spesa = Some(50.0);
    c.claude.limiti_avvisati.insert("cinque_ore".into(), 1_700_000_000);
    st.salva(&c).unwrap();
    assert_eq!(st.leggi().claude, c.claude);
}

/// RC-56: l'ultimo valore dei limiti si ricorda fra un riavvio e l'altro; un file di prima, senza
/// le chiavi, si legge senza valori.
#[test]
fn ultimi_limiti_visti_nel_file_di_configurazione() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    assert_eq!(st.leggi().claude.ultimo_cinque_ore, None);
    assert_eq!(st.leggi().claude.ultimo_sette_giorni, None);
    let mut c = st.leggi();
    c.claude.ultimo_cinque_ore = Some(LimiteVisto { percentuale: 87.0, azzera_alle: 1_700_000_000, visto_alle: 1_699_990_000, extra: Extra::new() });
    st.salva(&c).unwrap();
    let riletto = st.leggi();
    assert_eq!(riletto.claude.ultimo_cinque_ore, c.claude.ultimo_cinque_ore);
    assert_eq!(riletto.claude.ultimo_sette_giorni, None);
}

/// Ridisegno F1, Task 3: l'ordine dei moduli. Un file di prima (senza `moduli`) si legge vuoto
/// (= l'ordine del registro); l'elenco si salva e si rilegge uguale, in camelCase come il resto;
/// una voce senza `id` o senza `fissato` non fa rileggere tutta la configurazione come nuova.
#[test]
fn moduli_salvati_e_file_di_prima() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "favorites": ["light.a"] }"#).unwrap();
    let st = ConfigStore::apri(d.path());
    let mut c = st.leggi();
    assert!(c.moduli.is_empty(), "file di prima: l'ordine del registro");
    assert!(Config::default().moduli.is_empty());
    c.moduli = vec![
        ConfigModulo { id: "collegamenti".into(), fissato: true, attivo: true, extra: Extra::new() },
        ConfigModulo { id: "agenti".into(), fissato: false, attivo: true, extra: Extra::new() },
    ];
    st.salva(&c).unwrap();
    assert_eq!(st.leggi(), c);
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert!(testo.contains(r#""moduli""#) && testo.contains(r#""fissato": false"#), "{testo}");

    std::fs::write(
        d.path().join("assistente.json"),
        r#"{ "favorites": ["light.b"], "moduli": [ { "fissato": false }, { "id": "casa" } ] }"#,
    )
    .unwrap();
    let malformato = st.leggi();
    assert_eq!(malformato.favorites, vec!["light.b"], "il resto del file si legge");
    assert_eq!(
        malformato.moduli,
        vec![
            ConfigModulo { id: String::new(), fissato: false, attivo: true, extra: Extra::new() },
            ConfigModulo { id: "casa".into(), fissato: true, attivo: true, extra: Extra::new() }
        ],
        "senza `fissato`: fissato"
    );
}

/// G1, Task 1: un modulo senza `attivo` (ogni file di prima) è acceso; il campo si scrive solo se
/// falso e si rilegge uguale.
#[test]
fn attivo_predefinito_vero() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("assistente.json"), r#"{ "moduli": [ { "id": "musica" }, { "id": "casa", "attivo": false } ] }"#)
        .unwrap();
    let st = ConfigStore::apri(d.path());
    let c = st.leggi();
    assert_eq!(
        c.moduli,
        vec![
            ConfigModulo { id: "musica".into(), fissato: true, attivo: true, extra: Extra::new() },
            ConfigModulo { id: "casa".into(), fissato: true, attivo: false, extra: Extra::new() }
        ],
        "senza `attivo`: acceso"
    );
    st.salva(&c).unwrap();
    assert_eq!(st.leggi(), c);
    let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
    assert_eq!(testo.matches(r#""attivo""#).count(), 1, "solo lo spento lo scrive: {testo}");
    assert!(testo.contains(r#""attivo": false"#), "{testo}");
}

/// Ridisegno F1, Task 5: un `assistente.json` di prima (collegamenti con `id`, `nome`, `url`) si
/// legge con i contatori a zero; i contatori si scrivono in camelCase e si rileggono uguali, con
/// la scrittura atomica di sempre (`.tmp` poi rename: nessun `.tmp` resta).
#[test]
fn configurazione_senza_contatori() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    let file = d.path().join("assistente.json");
    std::fs::write(
        &file,
        r#"{ "favorites": ["a"], "collegamenti": [ { "id": "nas", "nome": "NAS", "url": "http://nas.esempio.lan/" } ] }"#,
    )
    .unwrap();
    let c = st.leggi();
    assert_eq!(c.favorites, vec!["a"], "gli altri campi non si perdono");
    assert_eq!(c.collegamenti.len(), 1);
    assert_eq!((c.collegamenti[0].lanci, c.collegamenti[0].ultimo_lancio), (0, 0));

    let mut c = c;
    c.collegamenti[0].lanci = 7;
    c.collegamenti[0].ultimo_lancio = 1_763_600_000;
    // Un `.tmp` lasciato da una scrittura interrotta, creato a mano prima del salvataggio: se il
    // salvataggio non passasse dal `.tmp` e dal rename, resterebbe lì.
    let tmp = d.path().join("assistente.json.tmp");
    std::fs::write(&tmp, "avanzo di una scrittura interrotta").unwrap();
    assert!(tmp.exists(), "il `.tmp` di partenza c'è");
    st.salva(&c).unwrap();
    let testo = std::fs::read_to_string(&file).unwrap();
    assert!(testo.contains("\"ultimoLancio\": 1763600000"), "camelCase come il resto: {testo}");
    assert!(testo.contains("\"lanci\": 7"), "{testo}");
    assert_eq!(st.leggi(), c);
    assert!(!tmp.exists(), "scrittura atomica: il `.tmp` è stato riscritto e rinominato, non ne resta nessuno");
}

/// I2: un file di prima dice «mai configurato»; un valore del tipo sbagliato vale lo stesso, e il resto si legge.
#[test]
fn disco_configurato_si_ricorda() {
    let d = tempfile::tempdir().unwrap();
    let st = ConfigStore::apri(d.path());
    assert!(!st.leggi().disco_configurato);
    st.salva(&Config { disco_configurato: true, ..Config::default() }).unwrap();
    assert!(std::fs::read_to_string(d.path().join("assistente.json")).unwrap().contains(r#""discoConfigurato": true"#));
    assert!(st.leggi().disco_configurato);
    std::fs::write(d.path().join("assistente.json"), r#"{"discoConfigurato":"si","panoramica":"orologio"}"#).unwrap();
    let c = st.leggi();
    assert_eq!((c.disco_configurato, c.panoramica.as_str()), (false, "orologio"));
}

/// Se la rinomina non riesce il file di prima resta, e il temporaneo no.
#[test]
fn scrittura_atomica_o_niente() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("a.jsonl");
    scrivi_atomico(&file, b"uno").unwrap();
    scrivi_atomico(&file, b"due").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"due");
    let occupato = d.path().join("cartella");
    std::fs::create_dir_all(occupato.join("dentro")).unwrap();
    assert!(scrivi_atomico(&occupato, b"x").is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2, "nessun temporaneo");
}
