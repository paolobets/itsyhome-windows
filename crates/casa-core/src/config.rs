//! Configurazione dell'assistente (`assistente.json`) e import dalla v2 Tauri.
//!
//! Regole della lettura (H1, Task 1; spec §1.7):
//! - ogni struttura salvata ha come ultimo campo `extra` ([`Extra`], `#[serde(flatten)]`): le chiavi
//!   che questa versione non conosce si rileggono e si riscrivono tali e quali, così tornare a una
//!   versione precedente non cancella le impostazioni nuove;
//! - ogni campo noto si legge da solo ([`o_predefinito`], [`o_vero`], [`lista_tollerante`]): un tipo
//!   sbagliato vale il valore di serie di quel campo, mai di tutto il file (che al primo salvataggio
//!   si perderebbe). Fanno eccezione le voci di `focus.modalita`, `focus.corsa` e `focus.oggi`, che
//!   si scartano intere (regola di G2/G3, T11: una regola o una corsa a metà non vale);
//! - un file che non è un oggetto JSON si mette da parte come `assistente.json.rotto`;
//! - un file che c'è ma non si legge, che è rovinato e non si riesce a mettere da parte, o che
//!   ricompare dopo che non c'era, non si sovrascrive per tutta la sessione
//!   ([`ErroreSalva::NonLetta`]; H3, Task 4b);
//! - le chiavi tolte nel tempo ([`CHIAVI_DISMESSE`], [`CHIAVI_DISMESSE_CLAUDE`]) non entrano in `extra`;
//! - le chiavi segrete note ([`CHIAVI_SEGRETE`], H1-bis) non stanno in nessun `extra`, né leggendo
//!   né scrivendo.
use crate::segreti::Segreti;
use crate::types::HaEnvironment;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// Le chiavi di una struttura salvata che questa versione non conosce (scritte da una versione
/// più nuova): si conservano e si riscrivono. L'ordine può cambiare (D3).
pub type Extra = serde_json::Map<String, Value>;

/// Le chiavi della radice tolte nel tempo, scartate da `extra` alla lettura. Elenco chiuso, da
/// `git log -S` sui campi tolti da questo file: `ultimoLayout`, `quadranti`, `massimiQuadranti`
/// (bf6e40a, ridisegno F1: via layout e quadranti).
const CHIAVI_DISMESSE: &[&str] = &["ultimoLayout", "quadranti", "massimiQuadranti"];

/// Le chiavi di `claude` tolte nel tempo: `porta` (cfaf64a, M3 7A: il canale è il tubo).
const CHIAVI_DISMESSE_CLAUDE: &[&str] = &["porta"];

/// Le chiavi segrete note, che non si conservano mai in `extra` (ASVS V8), a nessun livello (la
/// radice, gli ambienti, `claude` e ogni altra struttura con `extra`), né leggendo né scrivendo:
/// anche se qualcuno le scrive a mano o le copia dalla v2. Elenco chiuso, dalle chiavi segrete
/// della v2 Tauri: `haToken` (il token di Home Assistant, in un ambiente o alla radice con la
/// regola legacy, che `importa_v2` legge da sé: sta nel portachiavi) e `notifRegistration`
/// (`webhookId` e `pushSecret` delle notifiche della v2, che la v3 non usa); per l'account Google
/// (H3) i nomi che un token o il segreto del client avrebbero qui, anche come li scrive Google
/// (`client_secret`): stanno solo nella cassaforte, l'access token solo in memoria. Le altre chiavi
/// segrete della v3 (la chiave da amministratore, il segreto degli hook) stanno solo nel
/// portachiavi e non hanno mai avuto una chiave in questo file.
const CHIAVI_SEGRETE: &[&str] = &[
    "haToken",
    "notifRegistration",
    "refreshToken",
    "accessToken",
    "clientSecret",
    "refresh_token",
    "access_token",
    "client_secret",
];

/// Toglie le [`CHIAVI_SEGRETE`] da ogni `extra` della configurazione.
fn togli_segreti(c: &mut Config) {
    let togli = |e: &mut Extra| {
        for chiave in CHIAVI_SEGRETE {
            e.remove(*chiave);
        }
    };
    togli(&mut c.extra);
    togli(&mut c.claude.extra);
    for l in [&mut c.claude.ultimo_cinque_ore, &mut c.claude.ultimo_sette_giorni].into_iter().flatten() {
        togli(&mut l.extra);
    }
    c.environments.iter_mut().for_each(|e| togli(&mut e.extra));
    c.moduli.iter_mut().for_each(|m| togli(&mut m.extra));
    c.collegamenti.iter_mut().for_each(|x| togli(&mut x.extra));
    togli(&mut c.focus.extra);
    togli(&mut c.focus.guardiano.extra);
    togli(&mut c.focus.oggi.extra);
    if let Some(corsa) = &mut c.focus.corsa {
        togli(&mut corsa.extra);
    }
    c.focus.modalita.iter_mut().for_each(|m| togli(&mut m.extra));
    togli(&mut c.avvisi.extra);
    c.avvisi.regole.retain(|k, _| !CHIAVI_SEGRETE.contains(&k.as_str()));
    c.avvisi.regole.values_mut().for_each(|r| togli(&mut r.extra));
    togli(&mut c.google.extra);
}

/// Le voci di un elenco ricostruito da capo (`nuove`) più quelle di `vecchie` che questa versione
/// non conosce (`sconosciuta`), tali e quali e al loro posto: ognuna subito dopo l'ultima voce nota
/// che la precedeva in `vecchie` e che c'è ancora in `nuove` (cercata per `chiave`), in testa se non
/// ce n'è nessuna. Serve a chi riscrive un elenco salvato (spec §1.7: un modulo o una modalità
/// di una versione più nuova non si perdono).
pub fn conserva_sconosciute<T: Clone>(
    nuove: &mut Vec<T>,
    vecchie: &[T],
    chiave: impl Fn(&T) -> &str,
    sconosciuta: impl Fn(&T) -> bool,
) {
    let mut cursore = 0;
    for v in vecchie {
        if sconosciuta(v) {
            nuove.insert(cursore, v.clone());
            cursore += 1;
        } else if let Some(i) = nuove.iter().position(|n| chiave(n) == chiave(v)) {
            cursore = i + 1;
        }
    }
}

/// Il file della configurazione illeggibile messo da parte (D1). Finché c'è, la v2 non si
/// reimporta (`assistente::avvio::importa_se_serve`).
pub const FILE_ROTTO: &str = "assistente.json.rotto";

/// Legge un campo; se il valore non è del tipo giusto vale `T::default()` (il resto si legge).
pub fn o_predefinito<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// Come [`o_predefinito`] per un campo vero di serie.
pub fn o_vero<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(v.as_bool().unwrap_or(true))
}

/// Un elenco in cui si scarta solo l'elemento illeggibile; un valore che non è un elenco vale vuoto.
pub fn lista_tollerante<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Array(a) => a.into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect(),
        _ => Vec::new(),
    })
}

/// La soglia dei limiti di serie (80 %), anche quando il valore salvato è illeggibile.
const SOGLIA_LIMITE: u8 = 80;

fn soglia_limite() -> u8 {
    SOGLIA_LIMITE
}

fn o_soglia_limite<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or(SOGLIA_LIMITE))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    #[serde(deserialize_with = "lista_tollerante")]
    pub environments: Vec<HaEnvironment>,
    #[serde(deserialize_with = "o_predefinito")]
    pub active_env_id: Option<String>,
    #[serde(deserialize_with = "lista_tollerante")]
    pub favorites: Vec<String>,
    #[serde(deserialize_with = "lista_tollerante")]
    pub hidden_entities: Vec<String>,
    #[serde(deserialize_with = "lista_tollerante")]
    pub room_order: Vec<String>,
    #[serde(deserialize_with = "o_predefinito")]
    pub device_order: HashMap<String, Vec<String>>,
    #[serde(deserialize_with = "o_predefinito")]
    pub area_icons: HashMap<String, String>,
    #[serde(deserialize_with = "o_predefinito")]
    pub cameras_enabled: bool,
    #[serde(deserialize_with = "o_predefinito")]
    pub launch_at_login: bool,
    /// L'icona nell'area di notifica (spenta di serie: il menu sta nel «⋯» del pannello).
    #[serde(deserialize_with = "o_predefinito")]
    pub mostra_icona_barra: bool,
    // `ultimoLayout`, `quadranti` e `massimiQuadranti` di un file di prima (layout Orologio e
    // Quadranti, tolti col ridisegno F1) si scartano leggendo (`CHIAVI_DISMESSE`) e spariscono al
    // primo salvataggio.
    #[serde(deserialize_with = "o_predefinito")]
    pub importata_da_v2: bool,
    /// I collegamenti veloci (Task 14f): pagine web delle gestioni, nell'ordine scelto. Un file di
    /// prima, senza la chiave, si legge con l'elenco vuoto.
    #[serde(deserialize_with = "lista_tollerante")]
    pub collegamenti: Vec<Collegamento>,
    /// L'entità `weather.*` scelta per il meteo; `None` = automatico (la prima disponibile).
    #[serde(deserialize_with = "o_predefinito")]
    pub meteo_entita: Option<String>,
    /// Che cosa mostra la pillola a sinistra e a destra degli occhi (M2, Task 4): le stringhe di
    /// `assistente::lati::Lato` («ora», «cpu», «sensore:<entity_id>»…); `""` = niente. Un file di
    /// prima, senza le chiavi, si legge con niente / niente.
    #[serde(deserialize_with = "o_predefinito")]
    pub lato_sinistro: String,
    #[serde(deserialize_with = "o_predefinito")]
    pub lato_destro: String,
    /// Il monitor su cui stanno pillola e pannello (M2, Task 6): il nome come lo dà winit
    /// (`MonitorHandle::name()`); `None` = il principale. Resta salvato anche mentre il monitor
    /// non c'è. Un file di prima, senza la chiave, si legge con `None`.
    #[serde(deserialize_with = "o_predefinito")]
    pub schermo: Option<String>,
    /// La rotella sulla pillola cambia il volume del PC (M2, Task 7, solo Windows): accesa di
    /// serie (D2), anche per un file di prima senza la chiave.
    #[serde(default = "vero", deserialize_with = "o_vero")]
    pub volume_rotella: bool,
    /// Avvisa quando le cuffie (o un altro dispositivo) Bluetooth sono scariche (M2, Task 9, solo
    /// Windows): acceso di serie, anche per un file di prima senza la chiave.
    #[serde(default = "vero", deserialize_with = "o_vero")]
    pub avvisi_bt: bool,
    /// I dispositivi Bluetooth già avvisati: impronta (FNV-1a 64 bit del contenitore
    /// del dispositivo fisico, o dell'id di istanza del nodo se il contenitore manca; mai
    /// l'indirizzo in chiaro) → data dell'avviso («2026-11-15»); così l'avviso è uno al giorno
    /// anche dopo un riavvio dell'app. Le impronte più vecchie di 7 giorni si tolgono quando
    /// si salva un nuovo avviso (non a ogni salvataggio: il file resta limitato lo stesso, senza
    /// riscrivere la configurazione per questo). Un file di prima, senza la chiave, si legge vuoto.
    #[serde(deserialize_with = "o_predefinito")]
    pub bt_avvisati: HashMap<String, String>,
    /// Claude Code (M3): collegamento e soglie. Un file di M2, senza la chiave, si legge
    /// scollegato.
    #[serde(deserialize_with = "o_predefinito")]
    pub claude: ConfigClaude,
    /// L'ordine dei moduli del pannello (ridisegno F1) e quali sono fissati nella barra. Vuoto o
    /// mancante = l'ordine del registro, tutti fissati. L'id `claude` di prima si legge come
    /// `agenti` (lo fa il registro dell'assistente).
    #[serde(deserialize_with = "lista_tollerante")]
    pub moduli: Vec<ConfigModulo>,
    /// La modalità della Panoramica (ridisegno F1, Task 9): «griglia» o «orologio». Vuota (un
    /// file di prima, senza la chiave) o con un altro valore = Griglia; lo decide l'assistente
    /// (`ModoPanoramica::da_config`).
    #[serde(deserialize_with = "o_predefinito")]
    pub panoramica: String,
    /// Il Focus (G2.2): la modalità scelta, le regole cambiate e la corsa in corso. Un file di
    /// prima, senza la chiave, si legge vuoto (tutto di serie, nessuna corsa).
    #[serde(deserialize_with = "focus_tollerante")]
    pub focus: ConfigFocus,
    /// Le regole degli avvisi (H2): un file di prima, senza la chiave, si legge di serie.
    #[serde(deserialize_with = "o_predefinito")]
    pub avvisi: ConfigAvvisi,
    /// L'account Google (H3): un file di prima, senza la chiave, si legge scollegato.
    #[serde(deserialize_with = "o_predefinito")]
    pub google: ConfigGoogle,
    /// Il giro di benvenuto (H4, §5.11): `""` mai chiesto, `da-fare`, `completato`, `saltato`; ogni altro
    /// valore vale come `""`. Lo decide l'assistente (`ponte::con_benvenuto`).
    #[serde(deserialize_with = "o_predefinito")]
    pub benvenuto: String,
    /// L'agente disco (I2) è già stato configurato una volta: da lì in poi, se `disco.json` manca, il modulo si ferma
    /// invece di ripartire di serie.
    #[serde(deserialize_with = "o_predefinito")]
    pub disco_configurato: bool,
    /// Le chiavi della radice che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// La configurazione del Focus. `casa-core` legge e scrive e basta: i limiti dei valori li applica
/// l'assistente (`moduli::focus::*_da_config`), perché il file si può scrivere anche a mano (T11).
/// Ciò che G3 aggiunge (guardiano, conteggi del giorno) sta accanto e si legge con la sua chiave.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigFocus {
    /// La modalità scelta da fermo: `lavoro`, `studio`, `sonno` o `gioco`; vuota o altro = Lavoro.
    pub scelta: String,
    /// Le sole modalità con regole diverse da quelle di serie.
    pub modalita: Vec<ConfigModalita>,
    /// La corsa in corso (che corre o in pausa), per riprenderla dopo un riavvio.
    pub corsa: Option<ConfigCorsa>,
    /// Il guardiano (G3.1): liste, parole, respiro e «apri comunque». `in_config` del Focus non
    /// lo scrive (C7).
    pub guardiano: ConfigGuardiano,
    /// I conteggi del giorno del guardiano (G3.1, D20). Mai titoli, siti o app aperti.
    pub oggi: ConfigOggi,
    /// Le chiavi di `focus` che questa versione non conosce (H1.a): le raccoglie `focus_tollerante`.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Le scelte del guardiano. `casa-core` legge e basta: `respiro` fuori da 3/5/10 e `permesso_min`
/// fuori da 5/15/30 li riporta a 5 `Guardiano::da_config` dell'assistente (C17, T11).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigGuardiano {
    /// «Guardiano sempre acceso», anche fuori dalle modalità con «Blocca».
    pub sempre: bool,
    /// Gli id dei siti e delle app accesi; `None` = tutti quelli della lista (di serie).
    pub siti: Option<Vec<String>>,
    /// Le parole proprie dell'utente, come le ha scritte (separate da virgola).
    pub parole: String,
    /// Secondi del respiro prima di «Apri comunque».
    pub respiro: u32,
    /// Minuti per cui «Apri comunque» vale.
    pub permesso_min: u32,
    /// Le chiavi del guardiano che questa versione non conosce (H1.a): le raccoglie
    /// `guardiano_tollerante`.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for ConfigGuardiano {
    fn default() -> ConfigGuardiano {
        ConfigGuardiano {
            sempre: false,
            siti: None,
            parole: String::new(),
            respiro: 5,
            permesso_min: 5,
            extra: Extra::new(),
        }
    }
}

/// I conteggi di un giorno (data locale «AAAA-MM-GG»): fermate, volte tornato indietro, aperture
/// comunque. Un giorno diverso da oggi vale zero (lo decide l'assistente).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigOggi {
    pub data: String,
    pub fermate: u32,
    pub indietro: u32,
    pub comunque: u32,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// Le chiavi dei campi di `ConfigFocus`, lette da `focus_tollerante`: le altre vanno in `extra`.
const CHIAVI_FOCUS: &[&str] = &["scelta", "modalita", "corsa", "guardiano", "oggi"];

/// Le chiavi dei campi di `ConfigGuardiano`, lette da `guardiano_tollerante`.
const CHIAVI_GUARDIANO: &[&str] = &["sempre", "siti", "parole", "respiro", "permessoMin"];

/// Legge la sezione `focus` senza mai far fallire il resto della configurazione (T11): un valore
/// illeggibile (tipo sbagliato, fuori intervallo, `"focus": "boh"`) ripiega sul default di quella
/// sola parte: la sezione, `scelta`, la `corsa`, la singola voce di `modalita`, il singolo campo
/// del `guardiano` o i conteggi di `oggi` (G3.1). Ogni chiave nuova di `ConfigFocus` va letta anche
/// qui e aggiunta a `CHIAVI_FOCUS`, o finirebbe in `extra` accanto al campo (chiave doppia).
/// Le chiavi che non conosce le tiene in `extra` (H1.a).
fn focus_tollerante<'de, D: Deserializer<'de>>(d: D) -> Result<ConfigFocus, D::Error> {
    let v = Value::deserialize(d)?;
    let Some(o) = v.as_object() else { return Ok(ConfigFocus::default()) };
    Ok(ConfigFocus {
        scelta: o.get("scelta").and_then(Value::as_str).unwrap_or_default().to_owned(),
        modalita: o
            .get("modalita")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect())
            .unwrap_or_default(),
        corsa: o.get("corsa").and_then(|c| serde_json::from_value(c.clone()).ok()),
        guardiano: o.get("guardiano").map(guardiano_tollerante).unwrap_or_default(),
        oggi: o.get("oggi").and_then(|g| serde_json::from_value(g.clone()).ok()).unwrap_or_default(),
        extra: sconosciute(o, CHIAVI_FOCUS),
    })
}

/// Le chiavi di `o` fuori da `note`, con i loro valori.
fn sconosciute(o: &Extra, note: &[&str]) -> Extra {
    o.iter().filter(|(k, _)| !note.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Il guardiano campo per campo (T11): un campo illeggibile torna al suo predefinito da solo, così
/// parole e siti scritti dall'utente non si perdono per un altro campo rotto (né al primo
/// salvataggio). In `siti` si scarta solo l'elemento che non è una stringa; un `siti` che non è
/// una lista vale `None` (tutti). Le chiavi che non conosce le tiene in `extra` (H1.a).
fn guardiano_tollerante(v: &Value) -> ConfigGuardiano {
    let di_serie = ConfigGuardiano::default();
    let Some(g) = v.as_object() else { return di_serie };
    let numero = |chiave: &str, ripiego: u32| {
        g.get(chiave).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(ripiego)
    };
    ConfigGuardiano {
        sempre: g.get("sempre").and_then(Value::as_bool).unwrap_or(di_serie.sempre),
        siti: g
            .get("siti")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()),
        parole: g.get("parole").and_then(Value::as_str).unwrap_or_default().to_owned(),
        respiro: numero("respiro", di_serie.respiro),
        permesso_min: numero("permessoMin", di_serie.permesso_min),
        extra: sconosciute(g, CHIAVI_GUARDIANO),
    }
}

/// Le regole salvate di una modalità: `minuti` oppure `fino_alle` (minuti da 0:00, il Sonno).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigModalita {
    pub id: String,
    pub minuti: Option<u32>,
    pub fino_alle: Option<u32>,
    pub blocca: bool,
    pub solo_claude: bool,
    pub musica: bool,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// Una corsa salvata: o `fine_ms` (ms Unix, corre) o `rimasto_ms` (in pausa). Mai titoli né altro
/// che dica cosa fa l'utente.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigCorsa {
    pub id: String,
    pub fine_ms: Option<i64>,
    pub rimasto_ms: Option<i64>,
    pub durata_ms: i64,
    pub blocca: bool,
    pub solo_claude: bool,
    pub musica: bool,
    pub minuti: Option<u32>,
    pub fino_alle: Option<u32>,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// Un modulo nell'ordine scelto dall'utente. Ogni campo ha un valore di serie, anche quando è
/// scritto male: una voce si legge (e il registro scarta un id sconosciuto) invece di far
/// rileggere tutta la configurazione come nuova.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigModulo {
    #[serde(default, deserialize_with = "o_predefinito")]
    pub id: String,
    #[serde(default = "vero", deserialize_with = "o_vero")]
    pub fissato: bool,
    /// Il modulo è acceso (G1, D4: si spengono solo i moduli nuovi, la Musica e poi il Focus; il
    /// registro ignora il campo per gli altri). Vero di serie, e si scrive solo se falso: un file di
    /// prima e uno con il modulo acceso dicono la stessa cosa.
    #[serde(default = "vero", deserialize_with = "o_vero", skip_serializing_if = "e_vero")]
    pub attivo: bool,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// Le regole degli avvisi (H2). `casa-core` legge e scrive e basta: i valori li interpreta
/// l'assistente (`avvisi::Regole::da_config`). Un tipo o un valore sconosciuto resta com'è.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigAvvisi {
    /// Le notifiche di Windows, l'interruttore generale (acceso di serie).
    #[serde(default = "vero", deserialize_with = "o_vero")]
    pub notifiche_windows: bool,
    /// I suoni, l'interruttore generale (spento di serie).
    #[serde(deserialize_with = "o_predefinito")]
    pub suoni: bool,
    /// Tipo di avviso (id) → regola. Un id sconosciuto resta sul disco.
    #[serde(deserialize_with = "regole_tolleranti")]
    pub regole: BTreeMap<String, ConfigRegola>,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for ConfigAvvisi {
    fn default() -> ConfigAvvisi {
        ConfigAvvisi { notifiche_windows: true, suoni: false, regole: BTreeMap::new(), extra: Extra::new() }
    }
}

/// La regola di un tipo di avviso, in stringhe e numeri: `None` = la predefinita del tipo. I
/// valori fuori elenco si conservano (li interpreta l'assistente); un valore del tipo sbagliato
/// si legge come assente.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigRegola {
    #[serde(default, deserialize_with = "o_predefinito", skip_serializing_if = "Option::is_none")]
    pub dove: Option<String>,
    #[serde(default, deserialize_with = "o_predefinito", skip_serializing_if = "Option::is_none")]
    pub secondi: Option<u32>,
    #[serde(default, deserialize_with = "o_predefinito", skip_serializing_if = "Option::is_none")]
    pub suono: Option<bool>,
    #[serde(default, deserialize_with = "o_predefinito", skip_serializing_if = "Option::is_none")]
    pub focus: Option<bool>,
    #[serde(default, deserialize_with = "o_predefinito", skip_serializing_if = "Option::is_none")]
    pub testo: Option<String>,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// L'account Google (H3). Nessun segreto: il refresh token e il segreto del client stanno nella
/// cassaforte, l'access token solo in memoria.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigGoogle {
    /// Dal file del client scelto da Paolo; vuoto = nessun file.
    #[serde(deserialize_with = "o_predefinito")]
    pub client_id: String,
    #[serde(deserialize_with = "o_predefinito")]
    pub collegato: bool,
    /// Solo per mostrarla; vuota se scollegato.
    #[serde(deserialize_with = "o_predefinito")]
    pub email: String,
    /// Chi è l'account per Google (il `sub` dell'`id_token`): decide se un accesso si può revocare. Mai
    /// mostrato né nei log; vuoto = non si sa.
    #[serde(deserialize_with = "o_predefinito")]
    pub sub: String,
    /// Ciò che Google ha concesso davvero (D6).
    #[serde(deserialize_with = "o_predefinito")]
    pub agenda: bool,
    #[serde(deserialize_with = "o_predefinito")]
    pub mail: bool,
    /// Secondi Unix dell'ultimo collegamento.
    #[serde(deserialize_with = "o_predefinito")]
    pub collegato_il: i64,
    /// Quanti minuti prima di un impegno si avvisa: 0, 5, 10 o 15; ogni altro valore è 10.
    #[serde(deserialize_with = "o_avviso_min")]
    pub avviso_min: u32,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// I minuti di preavviso di serie, anche quando il valore salvato non è fra quelli ammessi.
const AVVISO_MIN: u32 = 10;

fn o_avviso_min<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok().filter(|m| matches!(m, 0 | 5 | 10 | 15)).unwrap_or(AVVISO_MIN))
}

impl Default for ConfigGoogle {
    fn default() -> ConfigGoogle {
        ConfigGoogle {
            client_id: String::new(),
            collegato: false,
            email: String::new(),
            sub: String::new(),
            agenda: false,
            mail: false,
            collegato_il: 0,
            avviso_min: AVVISO_MIN,
            extra: Extra::new(),
        }
    }
}

/// A mano (H3, D20): email e `sub` sono dati personali, e in `extra` non si sa che cosa ci sia.
impl std::fmt::Debug for ConfigGoogle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigGoogle")
            .field("collegato", &self.collegato)
            .field("agenda", &self.agenda)
            .field("mail", &self.mail)
            .field("avviso_min", &self.avviso_min)
            .finish_non_exhaustive()
    }
}

/// Una mappa id → regola in cui si scarta solo la voce che non è un oggetto; un valore che non è
/// una mappa vale vuoto.
fn regole_tolleranti<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, ConfigRegola>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Object(m) => m
            .into_iter()
            .filter_map(|(id, r)| serde_json::from_value::<ConfigRegola>(r).ok().map(|r| (id, r)))
            .collect(),
        _ => BTreeMap::new(),
    })
}

/// Le scelte su Claude Code (M3). Nessun segreto e nessuna porta: il canale è il tubo protetto.
/// La chiave `porta` di un file di prima si scarta leggendo (`CHIAVI_DISMESSE_CLAUDE`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigClaude {
    /// Gli hook sono collegati: l'assistente ascolta sul tubo.
    #[serde(deserialize_with = "o_predefinito")]
    pub collegato: bool,
    /// Percentuale dei limiti dell'abbonamento oltre la quale si avvisa (predefinita 80).
    #[serde(default = "soglia_limite", deserialize_with = "o_soglia_limite")]
    pub soglia_limite: u8,
    /// Spesa del mese (dollari) oltre la quale si avvisa; `None` = nessuna soglia.
    #[serde(deserialize_with = "o_predefinito")]
    pub soglia_spesa: Option<f64>,
    /// Finestra di limite (chiave) → fine della finestra già avvisata (secondi Unix).
    #[serde(deserialize_with = "o_predefinito")]
    pub limiti_avvisati: HashMap<String, i64>,
    /// Mese («2026-11») → ultima soglia di spesa già avvisata (percentuale).
    #[serde(deserialize_with = "o_predefinito")]
    pub spesa_avvisata: HashMap<String, u8>,
    /// Il giorno («2026-11-17») dell'ultimo avviso di spesa insolita.
    #[serde(deserialize_with = "o_predefinito")]
    pub insolita_avvisata: Option<String>,
    /// L'utente ha detto «Ho capito» alla voce «il collegamento va aggiornato»: all'avvio non si
    /// ripete finché non collega o scollega di nuovo (la sezione Claude lo dice comunque).
    #[serde(deserialize_with = "o_predefinito")]
    pub aggiornamento_ignorato: bool,
    /// L'ultimo valore noto del limite delle 5 ore e di quello dei 7 giorni (RC-56): dopo un
    /// riavvio la vista Claude li mostra attenuati, con «dalle…», finché non arriva un dato
    /// nuovo. Scritti solo quando il valore cambia e al massimo una volta al minuto.
    #[serde(deserialize_with = "o_predefinito")]
    pub ultimo_cinque_ore: Option<LimiteVisto>,
    #[serde(deserialize_with = "o_predefinito")]
    pub ultimo_sette_giorni: Option<LimiteVisto>,
    /// «Rispondi dall'isola» (H1, D18): una sessione ferma si può riprendere scrivendo nella
    /// pagina Agenti. Acceso di serie; spento, nessuna attesa si apre e `settings.json` non si
    /// tocca.
    #[serde(default = "vero", deserialize_with = "o_vero")]
    pub rispondi: bool,
    /// Lo storico dei lavori finiti (H1, D18): acceso di serie.
    #[serde(default = "vero", deserialize_with = "o_vero")]
    pub storico: bool,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// Un limite dell'abbonamento com'era l'ultima volta che lo si è visto. Non è `Copy`: `extra` non
/// lo permette.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct LimiteVisto {
    /// Quanto era pieno (0..100).
    #[serde(default, deserialize_with = "o_predefinito")]
    pub percentuale: f32,
    /// Quando si azzera (secondi Unix): passato, il valore non si mostra più.
    #[serde(default, deserialize_with = "o_predefinito")]
    pub azzera_alle: i64,
    /// Quando è stato visto (secondi Unix).
    #[serde(default, deserialize_with = "o_predefinito")]
    pub visto_alle: i64,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for ConfigClaude {
    fn default() -> ConfigClaude {
        ConfigClaude {
            collegato: false,
            soglia_limite: SOGLIA_LIMITE,
            soglia_spesa: None,
            limiti_avvisati: HashMap::new(),
            spesa_avvisata: HashMap::new(),
            insolita_avvisata: None,
            aggiornamento_ignorato: false,
            ultimo_cinque_ore: None,
            ultimo_sette_giorni: None,
            rispondi: true,
            storico: true,
            extra: Extra::new(),
        }
    }
}

fn vero() -> bool {
    true
}

/// Per `skip_serializing_if`: un valore vero di serie non si scrive.
fn e_vero(b: &bool) -> bool {
    *b
}

/// Come il `Default` derivato (tutto vuoto, falso, `None`), salvo `volume_rotella` acceso: una
/// configurazione nuova e un file senza la chiave dicono la stessa cosa.
impl Default for Config {
    fn default() -> Config {
        Config {
            environments: Vec::new(),
            active_env_id: None,
            favorites: Vec::new(),
            hidden_entities: Vec::new(),
            room_order: Vec::new(),
            device_order: HashMap::new(),
            area_icons: HashMap::new(),
            cameras_enabled: false,
            launch_at_login: false,
            mostra_icona_barra: false,
            importata_da_v2: false,
            collegamenti: Vec::new(),
            meteo_entita: None,
            lato_sinistro: String::new(),
            lato_destro: String::new(),
            schermo: None,
            volume_rotella: vero(),
            avvisi_bt: vero(),
            bt_avvisati: HashMap::new(),
            claude: ConfigClaude::default(),
            moduli: Vec::new(),
            panoramica: String::new(),
            focus: ConfigFocus::default(),
            avvisi: ConfigAvvisi::default(),
            google: ConfigGoogle::default(),
            benvenuto: String::new(),
            disco_configurato: false,
            extra: Extra::new(),
        }
    }
}

/// Il prefisso di una fonte che è un sensore di Home Assistant («sensore:sensor.sala_t»).
pub const PREFISSO_SENSORE: &str = "sensore:";

impl Config {
    /// I sensori di Home Assistant scelti per i lati della pillola: il servizio li segue sempre
    /// (`subscribe_entities`), anche se un giorno non fossero più fra quelli mostrati.
    pub fn sensori_scelti(&self) -> BTreeSet<String> {
        [&self.lato_sinistro, &self.lato_destro]
            .into_iter()
            .filter_map(|f| f.strip_prefix(PREFISSO_SENSORE))
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Un collegamento veloce: si apre nel browser predefinito. `url` è già controllato e
/// normalizzato dalle Impostazioni (solo http/https), ma chi lo apre lo ricontrolla: il file si
/// può scrivere anche a mano.
///
/// `lanci` e `ultimo_lancio` sono gli unici dati nuovi del ridisegno F1: quante volte il
/// collegamento è stato aperto dal pannello e quando l'ultima (secondi Unix). Restano solo nella
/// configurazione locale, mai in rete; un file di prima, senza le chiavi, li legge a zero.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Collegamento {
    #[serde(default, deserialize_with = "o_predefinito")]
    pub id: String,
    #[serde(default, deserialize_with = "o_predefinito")]
    pub nome: String,
    #[serde(default, deserialize_with = "o_predefinito")]
    pub url: String,
    #[serde(default, deserialize_with = "o_predefinito")]
    pub lanci: u32,
    #[serde(default, deserialize_with = "o_predefinito")]
    pub ultimo_lancio: i64,
    /// Le chiavi che questa versione non conosce (H1.a).
    #[serde(flatten)]
    pub extra: Extra,
}

/// Ciò che Paolo legge quando `assistente.json` c'è ma non si è potuto leggere: fissa, senza percorsi.
pub const FRASE_NON_LETTA: &str = "Non riesco a leggere le impostazioni: uso quelle di serie e non salvo nulla, per non perdere le tue. Chiudi e riapri isola.";

/// Una configurazione è un oggetto JSON con i tipi giusti; ogni altra cosa è un file rovinato.
fn interpreta(byte: &[u8]) -> Option<Config> {
    let v = serde_json::from_slice::<Value>(byte).ok().filter(Value::is_object)?;
    serde_json::from_value(v).ok()
}

/// Come si leggono i byte del file: `std::fs::read`; i test ne passano una che fallisce.
type Lettore = Box<dyn Fn(&Path) -> io::Result<Vec<u8>> + Send + Sync>;

/// Un file che c'è ma non si legge si riprova così tante volte, a questa distanza: mezzo secondo in
/// tutto, quanto basta a un antivirus o a una sincronizzazione per lasciarlo.
const RIPROVE: usize = 5;
const FRA_LE_RIPROVE: Duration = Duration::from_millis(100);

/// I byte di un file; `None` se non c'è. Dopo un errore si riprova, e lì anche «non c'è» è un errore: chi sostituisce il
/// file può farlo sparire per un attimo.
pub fn leggi_riprovando(leggi: impl Fn() -> io::Result<Vec<u8>>) -> io::Result<Option<Vec<u8>>> {
    let mut errore = match leggi() {
        Ok(b) => return Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => e,
    };
    for _ in 0..RIPROVE {
        std::thread::sleep(FRA_LE_RIPROVE);
        match leggi() {
            Ok(b) => return Ok(Some(b)),
            Err(e) => errore = e,
        }
    }
    Err(errore)
}

/// Scrive tutto il file in modo atomico: un temporaneo accanto (`<nome>.tmp`), sul disco, poi la rinomina. La cartella
/// deve esserci. Due scritture insieme dello stesso file userebbero lo stesso temporaneo: ci pensa chi chiama.
pub fn scrivi_atomico(file: &Path, byte: &[u8]) -> io::Result<()> {
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let scrivi = || {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(byte)?;
        // Sul disco prima della rinomina: uno spegnimento non deve lasciare un file vuoto al
        // posto di quello di prima.
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, file)
    };
    scrivi().inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

/// Perché un salvataggio non è riuscito.
#[derive(Debug)]
pub enum ErroreSalva {
    /// `assistente.json` c'era ma non si è letto e non ce n'è una copia: non si tocca (vedi
    /// [`ConfigStore::leggi`]).
    NonLetta,
    Disco(io::Error),
}

impl std::fmt::Display for ErroreSalva {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErroreSalva::NonLetta => f.write_str(FRASE_NON_LETTA),
            ErroreSalva::Disco(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ErroreSalva {}

impl From<io::Error> for ErroreSalva {
    fn from(e: io::Error) -> ErroreSalva {
        ErroreSalva::Disco(e)
    }
}

pub struct ConfigStore {
    file: PathBuf,
    lettore: Lettore,
    /// Una volta acceso non si spegne più: ciò che sta sul disco vale più di ciò che si ha in memoria.
    non_letta: AtomicBool,
    /// `leggi` ha lasciato la cartella senza `assistente.json` e nessun salvataggio l'ha ancora scritto:
    /// se compare, non è nostro. Il primo salvataggio tiene il lucchetto finché non ha finito, così
    /// `non_letta` non scambia il file appena scritto per uno ricomparso.
    mancava: Mutex<bool>,
    /// `leggi` ha messo da parte un file rovinato.
    rovinata: AtomicBool,
    /// Chiamata all'inizio di ogni scrittura: dice al test se il lucchetto di `mancava` è libero.
    #[cfg(test)]
    in_scrittura: Option<Box<dyn Fn(bool) + Send + Sync>>,
}

impl ConfigStore {
    pub fn apri(dir: &Path) -> ConfigStore {
        ConfigStore::apri_con(dir, Box::new(|f| std::fs::read(f)))
    }

    fn apri_con(dir: &Path, lettore: Lettore) -> ConfigStore {
        ConfigStore {
            file: dir.join("assistente.json"),
            lettore,
            non_letta: AtomicBool::new(false),
            mancava: Mutex::new(false),
            rovinata: AtomicBool::new(false),
            #[cfg(test)]
            in_scrittura: None,
        }
    }

    /// Vero se sul disco ci sono impostazioni che nessuno ha letto né messo da parte: fino al riavvio
    /// `salva` rifiuta sempre. Lo si scopre in `leggi`, oppure qui se il file ricompare.
    pub fn non_letta(&self) -> bool {
        self.controlla(&self.mancava())
    }

    /// Vero se `leggi` ha messo da parte ora, in [`FILE_ROTTO`], un file rovinato.
    pub fn rovinata(&self) -> bool {
        self.rovinata.load(Ordering::SeqCst)
    }

    fn mancava(&self) -> MutexGuard<'_, bool> {
        self.mancava.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Se il file doveva mancare e c'è (o non si riesce a saperlo) non lo si è letto.
    fn controlla(&self, mancava: &MutexGuard<'_, bool>) -> bool {
        if **mancava && !matches!(self.file.try_exists(), Ok(false)) {
            self.non_letta.store(true, Ordering::SeqCst);
        }
        self.non_letta.load(Ordering::SeqCst)
    }

    /// I byte del file: vedi [`leggi_riprovando`].
    fn byte(&self) -> io::Result<Option<Vec<u8>>> {
        leggi_riprovando(|| (self.lettore)(&self.file))
    }

    /// Se `leggi` troverebbe le impostazioni di Paolo, o nessun file. Guarda soltanto: un file rovinato
    /// resta dov'è. Falso anche se il file c'è e non si riesce a leggere.
    pub fn si_legge(&self) -> bool {
        match self.byte() {
            Ok(Some(byte)) => interpreta(&byte).is_some(),
            Ok(None) => true,
            Err(_) => false,
        }
    }

    /// File assente: configurazione di default. Un file che c'è ma non si legge si riprova per mezzo
    /// secondo ([`RIPROVE`]); se non passa, configurazione di default e da lì `salva` rifiuta. Un file
    /// che non è un oggetto JSON si rinomina `assistente.json.rotto` (sovrascrivendo quello di prima)
    /// e si riparte di serie (D1); se non si riesce né a rinominarlo né a copiarlo, `salva` rifiuta.
    /// Le chiavi dismesse non entrano in `extra` (D2).
    pub fn leggi(&self) -> Config {
        let mut mancava = self.mancava();
        *mancava = false;
        let byte = match self.byte() {
            Ok(Some(b)) => b,
            Ok(None) => {
                *mancava = true;
                return Config::default();
            }
            Err(_) => {
                self.non_letta.store(true, Ordering::SeqCst);
                return Config::default();
            }
        };
        let Some(mut config) = interpreta(&byte) else {
            let rotto = self.file.with_file_name(FILE_ROTTO);
            // Rinomina impedita (file aperto da un altro programma, permessi): almeno una copia,
            // perché il primo salvataggio riscriverà `assistente.json`. Senza copia non lo riscrive.
            // Un file che non si sposta si ritrova al prossimo avvio: con la copia già fatta non è una
            // novità, e non la si ridice.
            let gia_da_parte = std::fs::read(&rotto).is_ok_and(|b| b == byte);
            if std::fs::rename(&self.file, &rotto).is_ok() {
                *mancava = true;
                if !gia_da_parte {
                    self.rovinata.store(true, Ordering::SeqCst);
                }
            } else if !gia_da_parte {
                let copiata = std::fs::copy(&self.file, &rotto).is_ok();
                if copiata { &self.rovinata } else { &self.non_letta }.store(true, Ordering::SeqCst);
            }
            return Config::default();
        };
        for chiave in CHIAVI_DISMESSE {
            config.extra.remove(*chiave);
        }
        for chiave in CHIAVI_DISMESSE_CLAUDE {
            config.claude.extra.remove(*chiave);
        }
        // Un ambiente senza id non si può usare (né avere un token): non si tiene. Un token scritto a
        // mano non resta in chiaro in `extra` (sta nel portachiavi), a nessun livello.
        config.environments.retain(|e| !e.id.is_empty());
        togli_segreti(&mut config);
        config
    }

    /// Scrittura atomica: `.tmp`, sul disco, poi rename. Con impostazioni non lette sul disco
    /// ([`ConfigStore::non_letta`]) non scrive nulla: [`ErroreSalva::NonLetta`]. Le
    /// [`CHIAVI_SEGRETE`] non si scrivono mai, anche se qualcuno le ha messe in `extra` dopo la
    /// lettura (si toglie da una copia). Due salvataggi insieme userebbero lo stesso temporaneo: salva
    /// solo il thread del servizio.
    pub fn salva(&self, config: &Config) -> Result<(), ErroreSalva> {
        let mut mancava = self.mancava();
        if self.controlla(&mancava) {
            return Err(ErroreSalva::NonLetta);
        }
        if !*mancava {
            // Il file è già il nostro: chi chiede `non_letta` non aspetta il disco.
            drop(mancava);
            return self.scrivi(config);
        }
        self.scrivi(config)?;
        *mancava = false;
        Ok(())
    }

    fn scrivi(&self, config: &Config) -> Result<(), ErroreSalva> {
        #[cfg(test)]
        if let Some(dillo) = &self.in_scrittura {
            dillo(self.mancava.try_lock().is_ok());
        }
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut pulita = config.clone();
        togli_segreti(&mut pulita);
        let json = serde_json::to_string_pretty(&pulita)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        scrivi_atomico(&self.file, json.as_bytes()).map_err(ErroreSalva::Disco)
    }
}

pub fn cartella_config() -> PathBuf {
    directories::ProjectDirs::from("com", "itsyhome", "assistente")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// La cartella dei dati locali (H1, D20): su Windows `%LOCALAPPDATA%`, non Roaming (lo storico di
/// Claude non deve viaggiare col profilo di dominio).
pub fn cartella_dati_locali() -> PathBuf {
    directories::ProjectDirs::from("com", "itsyhome", "assistente")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn file_config_v2() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| {
        d.config_dir().join("com.itsyhome.app").join("itsyhome-config.json")
    })
}

fn stringa(v: &Value, chiave: &str) -> String {
    v.get(chiave).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn lista(v: &Value, chiave: &str) -> Vec<String> {
    v.get(chiave)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn mappa<T>(v: &Value, chiave: &str, f: impl Fn(&Value) -> Option<T>) -> HashMap<String, T> {
    v.get(chiave)
        .and_then(Value::as_object)
        .map(|o| o.iter().filter_map(|(k, x)| f(x).map(|t| (k.clone(), t))).collect())
        .unwrap_or_default()
}

/// Importa la configurazione v2 senza mai scriverla. I token finiscono in `segreti`.
/// Non salva il risultato: lo fa il chiamante.
/// Se il portachiavi fallisce, i token già salvati vengono cancellati (rollback sugli env_id coinvolti).
pub fn importa_v2(v2: &Path, segreti: &dyn Segreti) -> Result<Option<Config>, String> {
    if !v2.exists() {
        return Ok(None);
    }
    let testo = std::fs::read_to_string(v2).map_err(|e| format!("lettura file v2: {e}"))?;
    let v: Value = serde_json::from_str(testo.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("file v2 non valido: {e}"))?;
    if !v.is_object() {
        return Err("file v2 non valido: radice non è un oggetto".into());
    }

    let mut envs: Vec<HaEnvironment> = Vec::new();
    let mut token: Vec<(String, String)> = Vec::new();
    if let Some(arr) = v.get("environments").and_then(Value::as_array) {
        for e in arr {
            let id = stringa(e, "id");
            if id.is_empty() {
                continue;
            }
            // Campo per campo, mai con serde: `haToken` finirebbe in `extra`, in chiaro.
            envs.push(HaEnvironment {
                id: id.clone(),
                name: stringa(e, "name"),
                ha_url: stringa(e, "haUrl"),
                extra: Extra::new(),
            });
            let t = stringa(e, "haToken");
            if !t.is_empty() {
                token.push((id, t));
            }
        }
    }
    let mut attivo = v.get("activeEnvId").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);

    // Regola legacy di store.rs: haUrl/haToken top-level con environments vuoto.
    let (lurl, ltok) = (stringa(&v, "haUrl"), stringa(&v, "haToken"));
    if envs.is_empty() && (!lurl.is_empty() || !ltok.is_empty()) {
        let id = "home".to_owned();
        envs.push(HaEnvironment { id: id.clone(), name: "Home".into(), ha_url: lurl, extra: Extra::new() });
        if !ltok.is_empty() {
            token.push((id.clone(), ltok));
        }
        attivo = Some(id);
    }

    // Token nel portachiavi; al primo errore si annulla quanto già salvato.
    let mut salvati: Vec<&str> = Vec::new();
    for (id, t) in &token {
        if let Err(e) = segreti.salva(id, t) {
            for s in &salvati {
                let _ = segreti.cancella(s);
            }
            return Err(format!("portachiavi non disponibile: {e}"));
        }
        salvati.push(id);
    }

    Ok(Some(Config {
        environments: envs,
        active_env_id: attivo,
        favorites: lista(&v, "favorites"),
        hidden_entities: lista(&v, "hiddenEntities"),
        room_order: lista(&v, "roomOrder"),
        device_order: mappa(&v, "deviceOrder", |x| {
            x.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        }),
        area_icons: mappa(&v, "areaIcons", |x| x.as_str().map(str::to_owned)),
        cameras_enabled: v.get("camerasEnabled").and_then(Value::as_bool).unwrap_or(false),
        launch_at_login: v.get("launchAtLogin").and_then(Value::as_bool).unwrap_or(false),
        // La v2 viveva nella barra; la v3 di serie no (decisione di Paolo del 15/11).
        mostra_icona_barra: false,
        importata_da_v2: true,
        // La v2 non aveva collegamenti.
        collegamenti: Vec::new(),
        // La v2 non aveva il meteo: automatico.
        meteo_entita: None,
        // Né i lati della pillola: niente / niente.
        lato_sinistro: String::new(),
        lato_destro: String::new(),
        // La v2 non sceglieva il monitor.
        schermo: None,
        // Né il volume: la rotella sulla pillola accesa, come di serie.
        volume_rotella: vero(),
        // Né i Bluetooth: l'avviso acceso, come di serie, e nessun dispositivo già avvisato.
        avvisi_bt: vero(),
        bt_avvisati: HashMap::new(),
        // La v2 non aveva Claude Code: scollegato.
        claude: ConfigClaude::default(),
        // Né i moduli del pannello: l'ordine del registro.
        moduli: Vec::new(),
        // Né la scelta della Panoramica: la Griglia di serie.
        panoramica: String::new(),
        // Né il Focus: tutto di serie.
        focus: ConfigFocus::default(),
        // Né l'account Google né le regole degli avvisi: di serie.
        google: ConfigGoogle::default(),
        // Il giro di benvenuto lo decide chi avvia (H4).
        benvenuto: String::new(),
        // Né l'agente disco: mai acceso.
        disco_configurato: false,
        avvisi: ConfigAvvisi::default(),
        // Nessuna chiave della v2 si porta in `assistente.json` (i token restano fuori).
        extra: Extra::new(),
    }))
}

#[cfg(test)]
mod test {
    use super::*;
    use serde_json::json;

    /// La chiave in più di una versione futura, uguale a ogni livello.
    fn futuro() -> Value {
        json!({ "a": [1, "x"] })
    }

    /// Scrive `json` come `assistente.json`, lo legge, lo salva e lo rilegge come `Value`.
    fn giro(json: &Value) -> (Config, Value) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("assistente.json"), json.to_string()).unwrap();
        let st = ConfigStore::apri(d.path());
        let c = st.leggi();
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
        (c, serde_json::from_str(&testo).unwrap())
    }

    /// Ogni chiave di `a` c'è in `b` con lo stesso valore (gli oggetti si confrontano chiave per
    /// chiave, gli elenchi voce per voce): `b` può avere in più i valori di serie.
    fn contenuto(a: &Value, b: &Value, dove: &str) {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                for (k, v) in a {
                    let dentro = b.get(k).unwrap_or_else(|| panic!("{dove}/{k} mancante in {b:?}"));
                    contenuto(v, dentro, &format!("{dove}/{k}"));
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                assert_eq!(a.len(), b.len(), "{dove}: {b:?}");
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    contenuto(x, y, &format!("{dove}/{i}"));
                }
            }
            _ => assert_eq!(a, b, "{dove}"),
        }
    }

    fn chiavi(v: &Value) -> BTreeSet<String> {
        v.as_object().unwrap().keys().cloned().collect()
    }

    const LIVELLI: [&str; 12] = [
        "",
        "/claude",
        "/claude/ultimoCinqueOre",
        "/moduli/0",
        "/collegamenti/0",
        "/environments/0",
        "/focus",
        "/focus/guardiano",
        "/focus/oggi",
        "/focus/corsa",
        "/focus/modalita/0",
        "/google",
    ];

    /// H1-15: una versione più nuova ha scritto chiavi che questa non conosce; leggere e salvare
    /// le riscrive tali e quali, a ogni livello, e i campi noti restano quelli di prima.
    #[test]
    fn versione_futura_conserva_i_campi_sconosciuti() {
        let mut json = json!({
            "favorites": ["light.a"],
            "latoSinistro": "cpu",
            "volumeRotella": false,
            "claude": {
                "collegato": true,
                "sogliaLimite": 70,
                "ultimoCinqueOre": { "percentuale": 87.0, "azzeraAlle": 1_700_000_000, "vistoAlle": 1_699_990_000 }
            },
            "moduli": [{ "id": "agenti", "fissato": false }],
            "collegamenti": [{ "id": "nas", "nome": "NAS", "url": "https://nas.lan/", "lanci": 3, "ultimoLancio": 9 }],
            "environments": [{ "id": "casa", "name": "Casa", "haUrl": "http://ha.lan:8123" }],
            "focus": {
                "scelta": "studio",
                "guardiano": { "sempre": true, "parole": "serie", "respiro": 10 },
                "oggi": { "data": "2026-12-16", "fermate": 2 },
                "corsa": { "id": "studio", "fineMs": 1_000, "durataMs": 500 },
                "modalita": [{ "id": "lavoro", "minuti": 90, "blocca": true }]
            },
            "google": { "clientId": "123.apps.googleusercontent.com", "collegato": true, "avvisoMin": 15 }
        });
        for livello in LIVELLI {
            json.pointer_mut(livello).unwrap().as_object_mut().unwrap().insert("futuro".into(), futuro());
        }
        let (c, salvato) = giro(&json);
        assert_eq!(c.favorites, ["light.a"], "letto davvero, non il predefinito");
        for livello in LIVELLI {
            assert_eq!(salvato.pointer(&format!("{livello}/futuro")), Some(&futuro()), "{livello}: {salvato:#}");
        }
        contenuto(&json, &salvato, "");
    }

    /// H1-16: un campo noto col tipo sbagliato vale il suo valore di serie, da solo: il resto del
    /// file (e le chiavi sconosciute) restano.
    #[test]
    fn campo_noto_storto_vale_il_default_e_tiene_il_resto() {
        let json = json!({
            "favorites": ["light.a"],
            "volumeRotella": "boh",
            "avvisiBt": 3,
            "environments": 5,
            "claude": { "sogliaLimite": "x", "collegato": true, "futuro": futuro() },
            "moduli": [{ "id": 3, "fissato": false }, { "id": "casa", "fissato": "x", "futuro": futuro() }],
            "collegamenti": [
                7,
                { "id": "nas", "nome": "NAS", "url": "https://nas.lan/", "lanci": "x", "futuro": futuro() },
                { "id": "pve", "nome": "Proxmox", "url": "https://pve.lan/", "lanci": 4 }
            ],
            "futuro": futuro()
        });
        let (c, salvato) = giro(&json);
        assert_eq!(c.favorites, ["light.a"], "il resto si legge");
        assert!(c.volume_rotella && c.avvisi_bt, "veri di serie");
        assert!(c.environments.is_empty());
        assert_eq!(c.claude.soglia_limite, 80);
        assert!(c.claude.collegato);
        assert_eq!(c.moduli.len(), 2);
        assert_eq!((c.moduli[0].id.as_str(), c.moduli[0].fissato), ("", false));
        assert_eq!((c.moduli[1].id.as_str(), c.moduli[1].fissato), ("casa", true));
        let collegamenti: Vec<(&str, u32)> = c.collegamenti.iter().map(|x| (x.id.as_str(), x.lanci)).collect();
        assert_eq!(collegamenti, [("nas", 0), ("pve", 4)], "solo l'elemento illeggibile si scarta");
        for livello in ["", "/claude", "/moduli/1", "/collegamenti/0"] {
            assert_eq!(salvato.pointer(&format!("{livello}/futuro")), Some(&futuro()), "{livello}: {salvato:#}");
        }
    }

    /// D2: le chiavi tolte nel tempo (bf6e40a: layout e quadranti; cfaf64a: `porta`) non tornano
    /// a vivere in `extra`.
    #[test]
    fn chiavi_dismesse_non_tornano() {
        let json = json!({
            "favorites": ["light.a"],
            "ultimoLayout": "quadranti",
            "quadranti": ["ram"],
            "massimiQuadranti": { "sensore:sensor.fv": 4500.0 },
            "claude": { "collegato": true, "porta": 51234 },
            "futuro": futuro()
        });
        let (c, salvato) = giro(&json);
        assert_eq!(c.favorites, ["light.a"]);
        for chiave in ["/ultimoLayout", "/quadranti", "/massimiQuadranti", "/claude/porta"] {
            assert_eq!(salvato.pointer(chiave), None, "{chiave}: {salvato:#}");
        }
        assert_eq!(salvato.pointer("/futuro"), Some(&futuro()), "le altre chiavi sconosciute restano");
    }

    /// Una configurazione nuova scrive le chiavi di sempre e nessuna in più. Il Task 5 aggiunge
    /// `rispondi` e `storico` sotto `claude`.
    #[test]
    fn configurazione_nuova_senza_chiavi_in_piu() {
        let v = serde_json::to_value(Config::default()).unwrap();
        let attese = |elenco: &[&str]| elenco.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
        assert_eq!(
            chiavi(&v),
            attese(&[
                "environments", "activeEnvId", "favorites", "hiddenEntities", "roomOrder", "deviceOrder",
                "areaIcons", "camerasEnabled", "launchAtLogin", "mostraIconaBarra", "importataDaV2",
                "collegamenti", "meteoEntita", "latoSinistro", "latoDestro", "schermo", "volumeRotella",
                "avvisiBt", "btAvvisati", "claude", "moduli", "panoramica", "focus", "avvisi", "google",
                "benvenuto", "discoConfigurato",
            ])
        );
        assert_eq!(chiavi(&v["avvisi"]), attese(&["notificheWindows", "suoni", "regole"]));
        assert_eq!(chiavi(&v["google"]), attese(&["clientId", "collegato", "email", "sub", "agenda", "mail", "collegatoIl", "avvisoMin"]));
        assert_eq!(
            chiavi(&v["claude"]),
            attese(&[
                "collegato", "sogliaLimite", "sogliaSpesa", "limitiAvvisati", "spesaAvvisata",
                "insolitaAvvisata", "aggiornamentoIgnorato", "ultimoCinqueOre", "ultimoSetteGiorni",
                "rispondi", "storico",
            ])
        );
        assert_eq!(chiavi(&v["focus"]), attese(&["scelta", "modalita", "corsa", "guardiano", "oggi"]));
        assert_eq!(chiavi(&v["focus"]["guardiano"]), attese(&["sempre", "siti", "parole", "respiro", "permessoMin"]));
        assert_eq!(chiavi(&v["focus"]["oggi"]), attese(&["data", "fermate", "indietro", "comunque"]));
    }

    /// H1, D18: «Rispondi dall'isola» e lo storico sono accesi di serie, anche per un file di prima
    /// senza le chiavi e con un valore storto.
    #[test]
    fn rispondi_e_storico_di_serie() {
        let c = ConfigClaude::default();
        assert!(c.rispondi && c.storico, "di serie");
        let letta: ConfigClaude = serde_json::from_value(json!({ "collegato": true })).unwrap();
        assert!(letta.rispondi && letta.storico, "assenti: veri");
        let storta: ConfigClaude = serde_json::from_value(json!({ "rispondi": "x", "storico": 3 })).unwrap();
        assert!(storta.rispondi && storta.storico, "storti: veri");
        let spenta: ConfigClaude = serde_json::from_value(json!({ "rispondi": false, "storico": false })).unwrap();
        assert!(!spenta.rispondi && !spenta.storico);
    }

    /// H1-16 (D1): un file che non è un oggetto JSON si mette da parte come `assistente.json.rotto`
    /// (sovrascrivendo quello di prima) e si riparte di serie; il salvataggio dopo non lo tocca.
    #[test]
    fn file_illeggibile_messo_da_parte() {
        let casi: [&[u8]; 3] = [b"{ rotto", b"[1]", &[0xff, 0xfe, b'{', 0x80]];
        for byte in casi {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("assistente.json");
            let rotto = d.path().join("assistente.json.rotto");
            std::fs::write(&rotto, "un rotto di prima").unwrap();
            std::fs::write(&file, byte).unwrap();
            let st = ConfigStore::apri(d.path());
            assert_eq!(st.leggi(), Config::default(), "{byte:?}");
            assert_eq!(std::fs::read(&rotto).unwrap(), byte, "i byte di prima, tali e quali");
            assert!(!file.exists(), "{byte:?}");
            let c = Config { favorites: vec!["light.a".into()], ..Config::default() };
            st.salva(&c).unwrap();
            assert_eq!(st.leggi(), c);
            assert_eq!(std::fs::read(&rotto).unwrap(), byte, "il salvataggio non tocca `.rotto`");
        }
    }

    /// Una cartella con impostazioni vere sul disco; restituisce anche i loro byte.
    fn impostazioni_vere() -> (tempfile::TempDir, Vec<u8>) {
        let d = tempfile::tempdir().unwrap();
        ConfigStore::apri(d.path()).salva(&preferita("light.vera")).unwrap();
        let byte = std::fs::read(d.path().join("assistente.json")).unwrap();
        (d, byte)
    }

    fn preferita(id: &str) -> Config {
        Config { favorites: vec![id.into()], ..Config::default() }
    }

    /// H3, Task 4b: il salvataggio è rifiutato con la frase per Paolo e nella cartella non cambia nulla.
    fn rifiuta(st: &ConfigStore, d: &Path, byte: &[u8]) {
        let esito = st.salva(&preferita("light.nuova"));
        let ora = std::fs::read(d.join("assistente.json")).unwrap();
        assert!(ora == byte, "il file non si tocca, ora è: {}", String::from_utf8_lossy(&ora));
        let errore = esito.expect_err("rifiutato");
        assert!(matches!(errore, ErroreSalva::NonLetta), "{errore:?}");
        assert_eq!(errore.to_string(), FRASE_NON_LETTA);
        assert!(!d.join("assistente.json.tmp").exists(), "nessun temporaneo");
    }

    /// Una lettura che risponde «accesso negato» le prime `quante` volte.
    fn negata(quante: usize) -> Lettore {
        let fatte = std::sync::atomic::AtomicUsize::new(0);
        Box::new(move |f| match fatte.fetch_add(1, Ordering::SeqCst) < quante {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => std::fs::read(f),
        })
    }

    #[test]
    fn assente_e_di_serie() {
        let d = tempfile::tempdir().unwrap();
        let st = ConfigStore::apri(d.path());
        assert_eq!(st.leggi(), Config::default());
        st.salva(&preferita("light.a")).unwrap();
        assert_eq!(ConfigStore::apri(d.path()).leggi(), preferita("light.a"));
    }

    #[test]
    fn illeggibile_non_si_sovrascrive() {
        let (d, byte) = impostazioni_vere();
        let st = ConfigStore::apri_con(d.path(), negata(usize::MAX));
        assert_eq!(st.leggi(), Config::default());
        rifiuta(&st, d.path(), &byte);
        assert!(!d.path().join(FILE_ROTTO).exists(), "non è rovinato: non si sposta");
    }

    /// H4: chi vuole solo sapere se si leggono non tocca niente. Dice lo stesso che direbbe `leggi`.
    #[test]
    fn si_legge_guarda_soltanto() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("assistente.json");
        assert!(ConfigStore::apri(d.path()).si_legge(), "non c'è: primo avvio");
        for (testo, atteso) in [("{}", true), ("{ rotto", false), ("[]", false), ("", false)] {
            std::fs::write(&file, testo).unwrap();
            let st = ConfigStore::apri(d.path());
            assert_eq!(st.si_legge(), atteso, "{testo:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), testo);
            assert!(!d.path().join(FILE_ROTTO).exists() && !st.rovinata());
        }
        let (d, _) = impostazioni_vere();
        assert!(!ConfigStore::apri_con(d.path(), negata(usize::MAX)).si_legge(), "c'è e non si legge");
    }

    #[test]
    fn blocco_passeggero_si_supera() {
        let (d, _) = impostazioni_vere();
        let st = ConfigStore::apri_con(d.path(), negata(2));
        assert_eq!(st.leggi(), preferita("light.vera"));
        st.salva(&preferita("light.nuova")).unwrap();
        assert_eq!(ConfigStore::apri(d.path()).leggi(), preferita("light.nuova"));
    }

    /// Chi sostituisce il file (sincronizzazione, backup) può farlo sparire per un attimo: dopo un
    /// errore di lettura «non c'è» non vuol dire primo avvio.
    #[test]
    fn sparito_dopo_un_errore_non_e_il_primo_avvio() {
        let (d, byte) = impostazioni_vere();
        let prima = AtomicBool::new(true);
        let lettore: Lettore = Box::new(move |_| {
            let prima = prima.swap(false, Ordering::SeqCst);
            Err(if prima { io::ErrorKind::PermissionDenied } else { io::ErrorKind::NotFound }.into())
        });
        let st = ConfigStore::apri_con(d.path(), lettore);
        assert_eq!(st.leggi(), Config::default());
        rifiuta(&st, d.path(), &byte);
    }

    /// «Non c'è» alla lettura (primo avvio, o rovinato e messo da parte), ma prima del primo
    /// salvataggio il file ricompare: è di Paolo e nessuno l'ha letto.
    #[test]
    fn ricomparso_prima_del_primo_salvataggio() {
        for rovinato in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("assistente.json");
            if rovinato {
                std::fs::write(&file, "{ rotto").unwrap();
            }
            let st = ConfigStore::apri(d.path());
            assert_eq!(st.leggi(), Config::default());
            std::fs::write(&file, "{}").unwrap();
            rifiuta(&st, d.path(), b"{}");
        }
    }

    /// Dopo il primo salvataggio il file è il nostro: si riscrive come sempre.
    #[test]
    fn dopo_il_primo_salvataggio_si_continua() {
        let d = tempfile::tempdir().unwrap();
        let st = ConfigStore::apri(d.path());
        st.leggi();
        for id in ["light.a", "light.b"] {
            st.salva(&preferita(id)).unwrap();
            assert_eq!(st.leggi(), preferita(id));
        }
    }

    /// Solo il primo salvataggio dopo «non c'è» tiene il lucchetto: `non_letta` si chiede dal thread
    /// dell'interfaccia, che non deve aspettare il disco a ogni salvataggio.
    #[test]
    fn solo_il_primo_salvataggio_tiene_il_lucchetto() {
        let d = tempfile::tempdir().unwrap();
        let libero = std::sync::Arc::new(Mutex::new(Vec::new()));
        let visto = libero.clone();
        let mut st = ConfigStore::apri(d.path());
        st.in_scrittura = Some(Box::new(move |l| visto.lock().unwrap().push(l)));
        st.leggi();
        for id in ["light.a", "light.b", "light.c"] {
            st.salva(&preferita(id)).unwrap();
        }
        assert_eq!(*libero.lock().unwrap(), [false, true, true]);
    }

    /// La copia era già riuscita e detta in un avvio di prima, dove il file non si spostava: quando
    /// finalmente si sposta non è una novità.
    #[test]
    fn rovinato_gia_da_parte_non_si_ridice() {
        for (rotto, novita) in [(&b"{ rotto"[..], false), (b"{ di un'altra volta", true)] {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("assistente.json");
            std::fs::write(&file, "{ rotto").unwrap();
            std::fs::write(d.path().join(FILE_ROTTO), rotto).unwrap();
            let st = ConfigStore::apri(d.path());
            assert_eq!(st.leggi(), Config::default());
            assert!(!file.exists(), "messo da parte");
            assert_eq!(st.rovinata(), novita);
        }
    }

    #[test]
    fn resta_bloccata_per_la_sessione() {
        let (d, byte) = impostazioni_vere();
        let bloccato = std::sync::Arc::new(AtomicBool::new(true));
        let b = bloccato.clone();
        let lettore: Lettore = Box::new(move |f| match b.load(Ordering::SeqCst) {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => std::fs::read(f),
        });
        let st = ConfigStore::apri_con(d.path(), lettore);
        assert_eq!(st.leggi(), Config::default());
        bloccato.store(false, Ordering::SeqCst);
        rifiuta(&st, d.path(), &byte);
        assert_eq!(st.leggi(), preferita("light.vera"));
        rifiuta(&st, d.path(), &byte);

        let riavviata = ConfigStore::apri(d.path());
        assert_eq!(riavviata.leggi(), preferita("light.vera"));
        riavviata.salva(&preferita("light.nuova")).unwrap();
        assert_eq!(riavviata.leggi(), preferita("light.nuova"));
    }

    /// Né rinomina né copia (qui `.rotto` è una cartella): il file rovinato resta l'unica traccia.
    #[test]
    fn rovinato_senza_copia_non_si_sovrascrive() {
        for byte in [&b"{ rotto"[..], b""] {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("assistente.json"), byte).unwrap();
            std::fs::create_dir(d.path().join(FILE_ROTTO)).unwrap();
            let st = ConfigStore::apri(d.path());
            assert_eq!(st.leggi(), Config::default());
            rifiuta(&st, d.path(), byte);
        }
    }

    #[test]
    fn rovinato_con_copia() {
        for byte in [&b"{ rotto"[..], b""] {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("assistente.json"), byte).unwrap();
            let st = ConfigStore::apri(d.path());
            assert_eq!(st.leggi(), Config::default());
            st.salva(&preferita("light.nuova")).unwrap();
            assert_eq!(st.leggi(), preferita("light.nuova"));
            assert_eq!(std::fs::read(d.path().join(FILE_ROTTO)).unwrap(), byte);
        }
    }

    /// Una rinomina non riuscita (qui al posto del file c'è una cartella) non lascia il temporaneo.
    #[test]
    fn salvataggio_non_riuscito_senza_temporaneo() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("assistente.json")).unwrap();
        assert!(ConfigStore::apri(d.path()).salva(&Config::default()).is_err());
        assert!(!d.path().join("assistente.json.tmp").exists());
    }

    /// Il blocco vero di Windows: il file aperto in esclusiva da un altro programma.
    #[cfg(windows)]
    #[test]
    fn aperto_in_esclusiva_non_si_sovrascrive() {
        use std::os::windows::fs::OpenOptionsExt;
        let (d, byte) = impostazioni_vere();
        let altro = std::fs::OpenOptions::new().read(true).share_mode(0).open(d.path().join("assistente.json")).unwrap();
        let st = ConfigStore::apri(d.path());
        assert_eq!(st.leggi(), Config::default());
        // Lasciato: da qui la sostituzione riuscirebbe.
        drop(altro);
        rifiuta(&st, d.path(), &byte);
        assert_eq!(ConfigStore::apri(d.path()).leggi(), preferita("light.vera"));
    }

    /// Giro 1 (M3, M4): un ambiente senza `id` leggibile non si tiene (nessuna voce senza nome né
    /// chiave vuota nel portachiavi) e un `haToken` scritto a mano in un ambiente non resta in
    /// chiaro in `extra`; le altre chiavi sconosciute sì.
    #[test]
    fn ambienti_senza_id_o_col_token_ripuliti() {
        let json = json!({ "environments": [
            { "id": 5, "name": null },
            { "id": "casa", "name": "Casa", "haUrl": "http://ha.lan:8123", "haToken": "tok-finto", "futuro": futuro() }
        ] });
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("assistente.json"), json.to_string()).unwrap();
        let st = ConfigStore::apri(d.path());
        let c = st.leggi();
        assert_eq!(c.environments.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["casa"]);
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
        assert!(!testo.contains("haToken") && !testo.contains("tok-finto"), "{testo}");
        let salvato: Value = serde_json::from_str(&testo).unwrap();
        assert_eq!(salvato.pointer("/environments/0/futuro"), Some(&futuro()));
    }

    /// H1-bis (AP1): un `haToken` alla radice (copiato dalla v2 o scritto a mano) con gli ambienti
    /// non vuoti non entra in `extra`: dopo lettura e scrittura il file non ha né la chiave né il
    /// valore, e il `Debug` della configurazione letta non ha il valore. Lo stesso per le chiavi
    /// segrete a ogni livello con `extra` e per `notifRegistration` della v2 (`pushSecret`,
    /// `webhookId`); le altre chiavi sconosciute restano.
    #[test]
    fn chiavi_segrete_mai_in_extra() {
        let mut json = json!({
            "haToken": "tok-radice-finto",
            "notifRegistration": { "webhookId": "wh-finto", "pushSecret": "push-finto", "deviceName": "pc", "port": 8123 },
            "claude": { "collegato": true, "ultimoCinqueOre": { "percentuale": 1.0 } },
            "moduli": [{ "id": "agenti", "fissato": false }],
            "collegamenti": [{ "id": "nas", "nome": "NAS", "url": "https://nas.lan/" }],
            "environments": [{ "id": "casa", "name": "Casa", "haUrl": "http://ha.lan:8123" }],
            "focus": {
                "guardiano": { "sempre": true },
                "oggi": { "data": "2026-12-25" },
                "corsa": { "id": "studio", "fineMs": 1_000, "durataMs": 500 },
                "modalita": [{ "id": "lavoro", "minuti": 90 }]
            },
            "google": { "collegato": true },
            "futuro": futuro()
        });
        for livello in LIVELLI.iter().filter(|l| !l.is_empty()) {
            let o = json.pointer_mut(livello).unwrap().as_object_mut().unwrap();
            o.insert("haToken".into(), json!(format!("tok{livello}-finto")));
            o.insert("notifRegistration".into(), json!({ "pushSecret": "push-finto" }));
        }
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("assistente.json"), json.to_string()).unwrap();
        let st = ConfigStore::apri(d.path());
        let c = st.leggi();
        assert_eq!(c.environments.len(), 1, "ambienti non vuoti");
        let debug = format!("{c:?}");
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
        let mut sbagliati: Vec<String> = Vec::new();
        for vietata in ["haToken", "tok-", "notifRegistration", "push-finto", "wh-finto"] {
            if testo.contains(vietata) {
                sbagliati.push(format!("file: {vietata}"));
            }
            if debug.contains(vietata) {
                sbagliati.push(format!("Debug: {vietata}"));
            }
        }
        assert!(sbagliati.is_empty(), "{sbagliati:?}\n{testo}");
        let salvato: Value = serde_json::from_str(&testo).unwrap();
        assert_eq!(salvato.pointer("/futuro"), Some(&futuro()), "le altre chiavi sconosciute restano");
        assert_eq!(salvato.pointer("/claude/collegato"), Some(&json!(true)));
    }

    /// H4, Task 8: il benvenuto si salva e si rilegge, ciò che non è un testo vale come mai chiesto, e le
    /// chiavi sconosciute restano.
    #[test]
    fn benvenuto_conserva_extra() {
        let (c, salvato) = giro(&json!({ "benvenuto": "da-fare", "futuro": futuro() }));
        assert_eq!(c.benvenuto, "da-fare");
        assert_eq!((&salvato["benvenuto"], &salvato["futuro"]), (&json!("da-fare"), &futuro()));
        let (c, salvato) = giro(&json!({ "benvenuto": 7, "favorites": ["light.a"], "futuro": futuro() }));
        assert_eq!((c.benvenuto.as_str(), c.favorites.len()), ("", 1));
        assert_eq!(salvato["futuro"], futuro());
        assert_eq!(Config::default().benvenuto, "");
    }

    /// H2, Task 1: senza la chiave `avvisi` le regole sono di serie (notifiche di Windows accese,
    /// suoni spenti, nessuna regola) e una configurazione nuova scrive solo le tre chiavi.
    #[test]
    fn avvisi_di_serie() {
        let c: Config = serde_json::from_value(json!({ "favorites": ["light.a"] })).unwrap();
        assert!(c.avvisi.notifiche_windows);
        assert!(!c.avvisi.suoni);
        assert!(c.avvisi.regole.is_empty());
        assert_eq!(c.avvisi, ConfigAvvisi::default());
        let v = serde_json::to_value(ConfigAvvisi::default()).unwrap();
        assert_eq!(chiavi(&v), ["notificheWindows", "regole", "suoni"].iter().map(|s| (*s).to_owned()).collect());
    }

    /// H2-3, Review 5: valori storti si leggono come di serie, ciò che questa versione non conosce
    /// (un tipo di domani, una chiave nuova in una regola o in `avvisi`) resta sul disco, una voce
    /// delle regole che non è un oggetto si scarta, e un `avvisi` che non è un oggetto vale di serie
    /// senza toccare il resto del file.
    #[test]
    fn avvisi_tolleranti_e_conservati() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("assistente.json");
        std::fs::write(
            &file,
            json!({
                "favorites": ["light.a"],
                "avvisi": {
                    "notificheWindows": "x",
                    "suoni": 3,
                    "regole": {
                        "claude-aspetta": { "dove": "pillola", "secondi": "venti", "focus": true, "futuro": 1 },
                        "tipo-del-2030": { "dove": "ologramma" },
                        "rotto": 7
                    },
                    "altro": [1]
                }
            })
            .to_string(),
        )
        .unwrap();
        let st = ConfigStore::apri(d.path());
        let c = st.leggi();
        assert!(c.avvisi.notifiche_windows, "valore storto: vero di serie");
        assert!(!c.avvisi.suoni, "valore storto: falso di serie");
        assert_eq!(c.avvisi.regole.len(), 2, "la voce che non è un oggetto si scarta");
        st.salva(&c).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["avvisi"]["notificheWindows"], json!(true));
        assert_eq!(v["avvisi"]["suoni"], json!(false));
        let aspetta = &v["avvisi"]["regole"]["claude-aspetta"];
        assert_eq!(aspetta["dove"], json!("pillola"));
        assert_eq!(aspetta.get("secondi"), None, "un valore del tipo sbagliato si perde");
        assert_eq!(aspetta["focus"], json!(true));
        assert_eq!(aspetta["futuro"], json!(1), "la chiave sconosciuta resta");
        assert_eq!(v["avvisi"]["regole"]["tipo-del-2030"], json!({ "dove": "ologramma" }), "intatto");
        assert_eq!(v["avvisi"]["regole"].get("rotto"), None);
        assert_eq!(v["avvisi"]["altro"], json!([1]));

        // `avvisi` che non è un oggetto: di serie, il resto del file non si tocca.
        std::fs::write(&file, json!({ "favorites": ["light.b"], "avvisi": 5 }).to_string()).unwrap();
        let c = st.leggi();
        assert_eq!(c.avvisi, ConfigAvvisi::default());
        assert_eq!(c.favorites, ["light.b"]);
        // Anche `regole` che non è una mappa vale vuoto.
        std::fs::write(&file, json!({ "avvisi": { "regole": [1], "suoni": true } }).to_string()).unwrap();
        let c = st.leggi();
        assert!(c.avvisi.regole.is_empty() && c.avvisi.suoni);
    }

    /// H2, P2 (ASVS V8): un `haToken` messo nelle strutture degli avvisi, in `avvisi` o in una
    /// regola, non resta in `extra` leggendo e non si scrive mai, nemmeno se messo in memoria
    /// dopo la lettura; le altre chiavi sconosciute restano.
    #[test]
    fn chiavi_segrete_mai_negli_avvisi() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("assistente.json");
        std::fs::write(
            &file,
            json!({
                "avvisi": {
                    "haToken": "tok-avvisi-finto",
                    "notifRegistration": { "pushSecret": "push-finto" },
                    "futuro": 1,
                    "regole": { "claude-aspetta": { "dove": "pillola", "haToken": "tok-regola-finto", "futuro": 2 } }
                }
            })
            .to_string(),
        )
        .unwrap();
        let st = ConfigStore::apri(d.path());
        let mut c = st.leggi();
        let debug = format!("{c:?}");
        for vietata in ["haToken", "tok-", "notifRegistration", "push-finto"] {
            assert!(!debug.contains(vietata), "Debug: {vietata}");
        }
        // Messi in memoria dopo la lettura: `salva` li toglie da una copia.
        c.avvisi.extra.insert("haToken".into(), json!("tok-memoria-finto"));
        c.avvisi.regole.get_mut("claude-aspetta").unwrap().extra.insert("haToken".into(), json!("tok-memoria-finto"));
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(&file).unwrap();
        for vietata in ["haToken", "tok-", "notifRegistration", "push-finto"] {
            assert!(!testo.contains(vietata), "file: {vietata}\n{testo}");
        }
        let v: Value = serde_json::from_str(&testo).unwrap();
        assert_eq!(v["avvisi"]["futuro"], json!(1));
        assert_eq!(v["avvisi"]["regole"]["claude-aspetta"]["futuro"], json!(2));
        assert_eq!(v["avvisi"]["regole"]["claude-aspetta"]["dove"], json!("pillola"));
    }

    /// Revisione finale H2 (m0): una chiave segreta usata come id di regola non diventa una
    /// regola: né la chiave né i valori restano in memoria o su disco dopo lettura e salvataggio.
    #[test]
    fn chiave_segreta_non_diventa_una_regola() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("assistente.json");
        std::fs::write(
            &file,
            json!({
                "avvisi": { "regole": {
                    "notifRegistration": { "webhookId": "wh-finto", "pushSecret": "push-finto" },
                    "haToken": { "dove": "pillola", "futuro": "tok-finto" },
                    "claude-aspetta": { "dove": "pillola" }
                } }
            })
            .to_string(),
        )
        .unwrap();
        let st = ConfigStore::apri(d.path());
        let c = st.leggi();
        assert!(!c.avvisi.regole.contains_key("notifRegistration") && !c.avvisi.regole.contains_key("haToken"));
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(&file).unwrap();
        for vietata in ["notifRegistration", "haToken", "wh-finto", "push-finto", "tok-finto"] {
            assert!(!testo.contains(vietata), "file: {vietata}\n{testo}");
        }
        assert!(testo.contains("claude-aspetta"));
    }

    /// H1-bis (AP1): una chiave segreta messa in `extra` in memoria (a ogni livello) non si scrive
    /// su disco nemmeno se la configurazione non viene da `leggi`.
    #[test]
    fn chiavi_segrete_mai_scritte() {
        let mut c = Config {
            environments: vec![HaEnvironment { id: "casa".into(), ..HaEnvironment::default() }],
            moduli: vec![ConfigModulo { id: "agenti".into(), fissato: true, attivo: true, extra: Extra::new() }],
            collegamenti: vec![Collegamento { id: "nas".into(), ..Collegamento::default() }],
            ..Config::default()
        };
        c.claude.ultimo_cinque_ore = Some(LimiteVisto::default());
        c.focus.corsa = Some(ConfigCorsa::default());
        c.focus.modalita = vec![ConfigModalita::default()];
        let segreto = || json!("tok-in-memoria-finto");
        let mut livelli: Vec<&mut Extra> = vec![
            &mut c.extra,
            &mut c.claude.extra,
            &mut c.environments[0].extra,
            &mut c.moduli[0].extra,
            &mut c.collegamenti[0].extra,
            &mut c.focus.extra,
            &mut c.focus.guardiano.extra,
            &mut c.focus.oggi.extra,
            &mut c.focus.modalita[0].extra,
            &mut c.google.extra,
        ];
        for e in &mut livelli {
            e.insert("haToken".into(), segreto());
        }
        c.claude.ultimo_cinque_ore.as_mut().unwrap().extra.insert("haToken".into(), segreto());
        c.focus.corsa.as_mut().unwrap().extra.insert("haToken".into(), segreto());
        c.extra.insert("futuro".into(), futuro());
        let d = tempfile::tempdir().unwrap();
        let st = ConfigStore::apri(d.path());
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
        assert!(!testo.contains("haToken") && !testo.contains("tok-in-memoria"), "{testo}");
        assert!(testo.contains("futuro"), "{testo}");
        assert_eq!(c.extra.get("haToken"), Some(&segreto()), "`salva` non cambia la configurazione in memoria");
    }

    /// H3, Task 4: ogni campo di `google` si legge da solo, i minuti fuori da 0/5/10/15 valgono 10,
    /// le chiavi sconosciute restano.
    #[test]
    fn google_tollerante_e_conservato() {
        let (c, _) = giro(&json!({ "favorites": ["light.a"] }));
        assert_eq!(c.google, ConfigGoogle::default());
        assert_eq!((c.google.avviso_min, c.google.collegato, c.google.client_id.as_str()), (10, false, ""));
        let (c, salvato) = giro(&json!({ "google": {
            "clientId": 7, "collegato": "si", "email": ["x"], "sub": 12, "agenda": 1, "mail": true, "collegatoIl": "ieri",
            "avvisoMin": 7, "futuro": futuro()
        } }));
        assert_eq!(c.google, ConfigGoogle { mail: true, extra: c.google.extra.clone(), ..ConfigGoogle::default() });
        assert_eq!(salvato.pointer("/google/futuro"), Some(&futuro()));
        assert_eq!(salvato.pointer("/google/avvisoMin"), Some(&json!(10)));
        for (scritto, letto) in [(json!(0), 0), (json!(5), 5), (json!(10), 10), (json!(15), 15), (json!(-5), 10), (json!("5"), 10), (json!(5.5), 10), (json!(null), 10)] {
            assert_eq!(giro(&json!({ "google": { "avvisoMin": scritto } })).0.google.avviso_min, letto, "{scritto}");
        }
        let (c, _) = giro(&json!({ "google": 5, "favorites": ["light.a"] }));
        assert_eq!((c.google, c.favorites.len()), (ConfigGoogle::default(), 1));
    }

    /// H3-5: un token o un segreto scritto a mano in `google` sparisce al salvataggio.
    #[test]
    fn google_senza_chiavi_segrete() {
        let (_, salvato) = giro(&json!({ "google": {
            "clientId": "123.apps.googleusercontent.com", "refreshToken": "tok-finto", "accessToken": "tok-finto",
            "clientSecret": "tok-finto", "refresh_token": "tok-finto", "access_token": "tok-finto",
            "client_secret": "tok-finto", "futuro": 1
        } }));
        assert!(!salvato.to_string().contains("tok-finto"), "{salvato:#}");
        assert_eq!(salvato.pointer("/google/futuro"), Some(&json!(1)));
        assert_eq!(salvato.pointer("/google/clientId"), Some(&json!("123.apps.googleusercontent.com")));
        // Messe in memoria dopo la lettura.
        let mut c = Config::default();
        for chiave in ["refreshToken", "accessToken", "clientSecret", "refresh_token", "access_token", "client_secret"] {
            c.google.extra.insert(chiave.into(), json!("tok-finto"));
        }
        let d = tempfile::tempdir().unwrap();
        ConfigStore::apri(d.path()).salva(&c).unwrap();
        assert!(!std::fs::read_to_string(d.path().join("assistente.json")).unwrap().contains("tok-finto"));
    }

    /// H3, D20: email e `sub` non escono dal `Debug`, né da soli né con tutta la configurazione.
    #[test]
    fn debug_config_senza_email() {
        let google = ConfigGoogle { email: "paolo@example.com".into(), sub: "sub-finto".into(), client_id: "123-finto".into(), collegato: true, ..ConfigGoogle::default() };
        let mut c = Config { google, ..Config::default() };
        c.google.extra.insert("futuro".into(), json!("ignoto-finto"));
        for testo in [format!("{c:?}"), format!("{:#?}", c.google)] {
            assert!(testo.contains("ConfigGoogle") && testo.contains("collegato: true"), "{testo}");
            for no in ["paolo", "example.com", "sub-finto", "123-finto", "ignoto-finto"] {
                assert!(!testo.contains(no), "{no}");
            }
        }
    }

    /// Giro 1 (M5): gli elenchi delle chiavi note di `focus_tollerante` e `guardiano_tollerante`
    /// sono le chiavi dei campi: un campo nuovo dimenticato nell'elenco si scriverebbe due volte.
    #[test]
    fn chiavi_note_del_focus_allineate_ai_campi() {
        let insieme = |s: &[&str]| s.iter().map(|k| (*k).to_owned()).collect::<BTreeSet<_>>();
        assert_eq!(chiavi(&serde_json::to_value(ConfigFocus::default()).unwrap()), insieme(CHIAVI_FOCUS));
        assert_eq!(chiavi(&serde_json::to_value(ConfigGuardiano::default()).unwrap()), insieme(CHIAVI_GUARDIANO));
    }

    /// H1-15 nel Focus: le chiavi sconosciute di `focus` e del guardiano si conservano anche con un
    /// campo noto storto accanto, che torna al suo valore di serie.
    #[test]
    fn focus_conserva_i_campi_sconosciuti() {
        let json = json!({
            "focus": {
                "scelta": "studio",
                "futuroFocus": { "x": 1 },
                "guardiano": { "parole": "serie", "respiro": "x", "futuroGuardiano": [true] }
            }
        });
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("assistente.json"), json.to_string()).unwrap();
        let st = ConfigStore::apri(d.path());
        let c = st.leggi();
        assert_eq!(c.focus.scelta, "studio");
        assert_eq!((c.focus.guardiano.parole.as_str(), c.focus.guardiano.respiro), ("serie", 5));
        st.salva(&c).unwrap();
        let testo = std::fs::read_to_string(d.path().join("assistente.json")).unwrap();
        let salvato: Value = serde_json::from_str(&testo).unwrap();
        assert_eq!(salvato.pointer("/focus/futuroFocus"), Some(&json!({ "x": 1 })), "{testo}");
        assert_eq!(salvato.pointer("/focus/guardiano/futuroGuardiano"), Some(&json!([true])), "{testo}");
        assert_eq!(salvato.pointer("/focus/guardiano/respiro"), Some(&json!(5)));
        assert_eq!(testo.matches("\"respiro\"").count(), 1, "nessuna chiave doppia: {testo}");
        assert_eq!(st.leggi(), c, "riletto uguale");
    }
}