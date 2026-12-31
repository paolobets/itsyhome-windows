//! Attenzione: le voci «In attesa» di tutte le fonti, con i 3 livelli uguali per tutte
//! (spec §3bis e «Precisazioni»), e come la pillola le mostra. Logica pura: il tempo arriva
//! sempre dal chiamante.
//!
//! - *bloccante* (rosso, aspetta te): pillola larga e **ferma** finché la voce c'è;
//! - *attenzione* (ambra, guarda presto): pillola larga per 20 s (o finché non la vedi aprendo il
//!   pannello), poi un **puntino** sotto gli occhi finché la voce è in attesa;
//! - *informazione* (blu, quando vuoi): solo il puntino, l'umore non cambia.
//!
//! Fonti di M1: notifiche persistenti di Home Assistant (informazione, «Archivia»), batteria del PC
//! sotto il 10% e scollegata (attenzione; da M2 anche sotto il 20%: informazione con «Archivia»), Home Assistant irraggiungibile da oltre 5 minuti
//! (attenzione, «Riprova»), token di Home Assistant rifiutato o mancante (attenzione, subito,
//! «Impostazioni»), e `--prova-avviso <livello>`.

use crate::avvisi::{EsitoAvviso, Larga, TipoAvviso};
use crate::pc_stats::{LetturaBatteria, SOGLIA_BATTERIA_INFO, SOGLIA_BATTERIA_INFO_FINE};
use casa_core::eventi::StatoConnessione;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Livello {
    Bloccante,
    Attenzione,
    Informazione,
}

impl Livello {
    /// Più alto = più urgente.
    fn peso(self) -> u8 {
        match self {
            Livello::Bloccante => 3,
            Livello::Attenzione => 2,
            Livello::Informazione => 1,
        }
    }

    /// La parola per l'utente (decisione B).
    pub fn parola(self) -> &'static str {
        match self {
            Livello::Bloccante => "Aspetta te",
            Livello::Attenzione => "Guarda presto",
            Livello::Informazione => "Quando vuoi",
        }
    }

    pub fn da_str(s: &str) -> Option<Livello> {
        match s {
            "bloccante" => Some(Livello::Bloccante),
            "attenzione" => Some(Livello::Attenzione),
            "informazione" => Some(Livello::Informazione),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fonte {
    Casa,
    Pc,
    /// Claude Code (M3).
    Claude,
    /// L'account Google (H3, D18): solo su Windows, come Agenda e Mail.
    #[cfg_attr(not(windows), allow(dead_code))]
    Google,
    #[cfg_attr(not(windows), allow(dead_code))]
    Agenda,
    #[cfg_attr(not(windows), allow(dead_code))]
    Mail,
    /// L'agente disco (I2): solo su Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    Disco,
    /// Isola stessa (H4, D16): il suo aggiornamento.
    #[cfg_attr(not(windows), allow(dead_code))]
    Isola,
    Prova,
}

impl Fonte {
    /// Il modulo del pannello a cui la voce appartiene (`moduli::disponibili`): il suo nome va sotto le
    /// voci «In attesa» («Aspetta te · Agenti») e la voce alza il tono della sua carta. «google»,
    /// «isola» e «prova» non sono moduli (`Registro::nome` dice «Google», «isola» e «Prova»).
    pub fn modulo(self) -> &'static str {
        match self {
            Fonte::Casa => "casa",
            Fonte::Pc => "pc",
            Fonte::Claude => "agenti",
            Fonte::Google => "google",
            Fonte::Agenda => "agenda",
            Fonte::Mail => "mail",
            Fonte::Disco => "disco",
            Fonte::Isola => "isola",
            Fonte::Prova => "prova",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulsante {
    pub id: String,
    pub testo: String,
    /// Concede un permesso («Consenti»): nel pannello mai con Invio da solo, solo Ctrl+Invio o
    /// clic; nella pillola solo se il testo della richiesta si legge tutto (decisione A).
    pub delicato: bool,
}

impl Pulsante {
    pub fn new(id: &str, testo: &str) -> Pulsante {
        Pulsante { id: id.into(), testo: testo.into(), delicato: false }
    }

    pub fn delicato(id: &str, testo: &str) -> Pulsante {
        Pulsante { delicato: true, ..Pulsante::new(id, testo) }
    }
}

/// I dati di un permesso di Claude Code, divisi per il componente del guscio (F2): chi chiede,
/// con quale strumento, cosa vuole fare e da quale cartella. Tutto testo non fidato già ripulito;
/// vive solo in memoria (minimizzazione di M3: nessun testo di prompt, niente su disco) e il
/// comando non va mai nella notifica di Windows (`testo_notifica` non lo legge).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DatiPermesso {
    /// Il nome visto della sessione: titolo della scheda di Claude Code, altrimenti la cartella.
    pub sessione: String,
    /// Lo strumento in italiano («Comando», «Modifica»…).
    pub strumento: String,
    /// L'etichetta sopra il testo, dal nome vero dello strumento: «TERMINALE», «FILE»,
    /// «INDIRIZZO», «RICERCA»; vuota per gli altri (`claude::campo_del_permesso`).
    pub campo: String,
    /// Il riassunto di cosa Claude sta per fare, ripulito; vuoto se Claude non l'ha dato.
    pub comando: String,
    /// Il nome finale della cartella di lavoro, ripulito; vuoto se manca.
    pub cartella: String,
    /// Quando è arrivata la richiesta, in secondi Unix (per «chiesto alle HH:MM»).
    pub alle: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Voce {
    pub id: String,
    pub livello: Livello,
    pub fonte: Fonte,
    pub titolo: String,
    pub dettaglio: String,
    pub pulsanti: Vec<Pulsante>,
    pub creata: Instant,
    /// Solo per i permessi di Claude Code: i dati divisi per il componente del permesso.
    pub permesso: Option<DatiPermesso>,
    /// La vista del pannello a cui «vai» porta (e dove si apre un clic sulla pillola): «casa», «pc»,
    /// «agenti», «coda»… (ridisegno F5, Task 4). Prima la ricavava dalla fonte la pillola.
    pub destinazione: &'static str,
    /// Le voci con la stessa chiave si raggruppano nella Coda quando sono più di due (D3):
    /// `casa.notifica`, `pc.bt`, `sistema.scorciatoia`. `None` = mai raggruppata. Un permesso non si
    /// raggruppa comunque (`coda::righe` lo controlla da sé).
    pub raggruppa_come: Option<String>,
}

/// Chiave di raggruppamento delle notifiche persistenti di Home Assistant.
pub const RAGGRUPPA_NOTIFICA: &str = "casa.notifica";
/// Chiave di raggruppamento dei dispositivi Bluetooth scarichi.
pub const RAGGRUPPA_BT: &str = "pc.bt";
/// Chiave di raggruppamento delle scorciatoie non attive.
pub const RAGGRUPPA_SCORCIATOIA: &str = "sistema.scorciatoia";

/// Pulsanti di una voce: stanno anche nella pillola, quindi al massimo due.
pub const MASSIMO_PULSANTI: usize = 2;

/// Ciò che sta accanto a una voce in attesa (H2, D1): il suo tipo, per quanto allarga la pillola
/// (`None` = mai) e se è nascosta (regola «Niente», D3: resta come stato ma non si mostra). Si
/// calcola quando la voce arriva come novità; non porta contenuti (il `Debug` derivato non dice
/// nulla della voce).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accanto {
    pub tipo: Option<TipoAvviso>,
    pub larga: Option<Duration>,
    pub nascosta: bool,
}

impl Accanto {
    /// La regola di prima di H2: il tipo da `tipo_di`, `ALLARGATA_PER` per l'attenzione, niente per
    /// gli altri livelli, mai nascosta. Riferimento del comportamento di prima (H2): lo usa
    /// `Attese::metti` e lo confronta `accanto_di_serie_uguale_a_oggi`.
    #[cfg(test)]
    pub fn di_oggi(v: &Voce) -> Accanto {
        Accanto {
            tipo: crate::avvisi::tipo_di(v),
            larga: (v.livello == Livello::Attenzione).then_some(crate::arbitro::ALLARGATA_PER),
            nascosta: false,
        }
    }

    /// Dall'esito: `larga` = `Per(d)` → `Some(d)`, altrimenti `None`; la voce di un fatto non si
    /// allarga (la pillola mostra il fatto, D11). `nascosta` = la voce non va in Coda.
    pub fn da_esito(tipo: Option<TipoAvviso>, e: &EsitoAvviso, fatto: bool) -> Accanto {
        let larga = match e.pillola {
            Larga::Per(d) if !fatto => Some(d),
            _ => None,
        };
        Accanto { tipo, larga, nascosta: !e.coda }
    }
}

/// Le voci in attesa. `metti` con un id già presente aggiorna la voce e ne tiene l'ora di
/// creazione (un aggiornamento non fa ripartire i 20 s della pillola larga); ma se il livello
/// **sale** (informazione → attenzione, attenzione → bloccante) la voce conta come nuova: riparte
/// l'ora di creazione e non è più «vista», così pillola larga, notifica e suono valgono come per
/// una voce appena arrivata (vale per ogni fonte che riusa lo stesso id fra livelli diversi).
///
/// H2: accanto a ogni voce c'è il suo `Accanto` (tipo, durata della pillola larga, nascosta). Le
/// voci nascoste stanno qui come stato (`voce`, `contiene`, `e_novita`, `ids_con_prefisso` le
/// vedono) ma `ordinate` le salta: così spariscono da Coda, conteggi, puntino, pillola e umore.
#[derive(Debug, Default)]
pub struct Attese {
    voci: Vec<Voce>,
    /// Voci viste aprendo il pannello: un'attenzione vista non allarga più la pillola.
    viste: HashSet<String>,
    /// Ciò che sta accanto a ogni voce, per id.
    accanto: HashMap<String, Accanto>,
}

impl Attese {
    /// Mette la voce con l'accanto di prima di H2 (`Accanto::di_oggi`). Riferimento del
    /// comportamento di prima (H2): lo usano i test, protetti compresi; il ponte usa `metti_con`.
    #[cfg(test)]
    pub fn metti(&mut self, v: Voce) {
        let a = Accanto::di_oggi(&v);
        self.metti_con(v, a);
    }

    /// Mette (o aggiorna) la voce. Una novità (id nuovo o livello che sale) prende `a`; un
    /// aggiornamento allo stesso livello tiene l'accanto di prima (D2: una regola cambiata vale
    /// dalla voce successiva). Un livello che scende rifà l'accanto per il tipo nuovo (tipo e
    /// nascosta), ma non è una novità: ora di creazione e «vista» restano e la pillola non si
    /// allarga mai (`larga: None`, P18). Un bloccante non è mai nascosto (H2-1).
    pub fn metti_con(&mut self, mut v: Voce, mut a: Accanto) {
        v.pulsanti.truncate(MASSIMO_PULSANTI);
        if v.livello == Livello::Bloccante {
            a.nascosta = false;
        }
        match self.voci.iter_mut().find(|x| x.id == v.id) {
            Some(x) => {
                let (nuovo, vecchio) = (v.livello.peso(), x.livello.peso());
                if nuovo > vecchio {
                    self.viste.remove(&v.id);
                } else {
                    v.creata = x.creata;
                }
                if nuovo > vecchio {
                    self.accanto.insert(v.id.clone(), a);
                } else if nuovo < vecchio {
                    // Un calo non è una novità: mai una pillola nuova (P18).
                    self.accanto.insert(v.id.clone(), Accanto { larga: None, ..a });
                }
                *x = v;
            }
            None => {
                self.accanto.insert(v.id.clone(), a);
                self.voci.push(v);
            }
        }
    }

    /// Vera se `v` arriverebbe come novità: id non presente, o livello più alto di quello presente.
    pub fn e_novita(&self, v: &Voce) -> bool {
        self.voce(&v.id).is_none_or(|x| v.livello.peso() > x.livello.peso())
    }

    pub fn togli(&mut self, id: &str) {
        self.voci.retain(|v| v.id != id);
        self.viste.remove(id);
        self.accanto.remove(id);
    }

    /// Le voci che si mostrano: bloccanti, poi attenzione, poi informazione; a pari livello la più
    /// recente prima. Le nascoste (D3) non ci sono: chi cerca la propria voce come stato usa
    /// `voce`, `contiene` o `ids_con_prefisso`.
    /// Fra i bloccanti, la «Prova» di un tipo sta dopo gli altri (giro 1 del Task 6, H2-1): Coda,
    /// pannello e Panoramica, che guardano la prima voce, mostrano prima il permesso vero.
    pub fn ordinate(&self) -> Vec<&Voce> {
        let dietro = |v: &Voce| v.livello == Livello::Bloccante && v.fonte == Fonte::Prova && prova_di_un_tipo(&v.id);
        let mut v: Vec<&Voce> = self.voci.iter().filter(|v| !self.nascosta(&v.id)).collect();
        v.sort_by(|a, b| b.livello.peso().cmp(&a.livello.peso()).then(dietro(a).cmp(&dietro(b))).then(b.creata.cmp(&a.creata)));
        v
    }

    fn nascosta(&self, id: &str) -> bool {
        self.accanto.get(id).is_some_and(|a| a.nascosta)
    }

    /// Il tipo della voce (dal suo accanto).
    pub fn tipo(&self, id: &str) -> Option<TipoAvviso> {
        self.accanto.get(id).and_then(|a| a.tipo)
    }

    /// Per quanto la voce allarga la pillola dalla sua creazione; `None` = mai (D10).
    pub fn larga(&self, id: &str) -> Option<Duration> {
        self.accanto.get(id).and_then(|a| a.larga)
    }

    /// Gli id delle voci che cominciano per `prefisso`, nascoste comprese (D3: chi tiene le proprie
    /// voci come stato, come le cuffie, deve vederle tutte per toglierle).
    #[cfg(any(windows, test))]
    pub fn ids_con_prefisso(&self, prefisso: &str) -> Vec<String> {
        self.voci.iter().filter(|v| v.id.starts_with(prefisso)).map(|v| v.id.clone()).collect()
    }

    pub fn piu_urgente(&self) -> Option<&Voce> {
        self.ordinate().into_iter().next()
    }

    pub fn voce(&self, id: &str) -> Option<&Voce> {
        self.voci.iter().find(|v| v.id == id)
    }

    pub fn contiene(&self, id: &str) -> bool {
        self.voce(id).is_some()
    }

    /// Il pannello si è aperto: tutte le voci di adesso sono viste.
    pub fn segna_viste(&mut self) {
        self.viste.extend(self.voci.iter().map(|v| v.id.clone()));
    }

    pub(crate) fn vista(&self, id: &str) -> bool {
        self.viste.contains(id)
    }
}

/// Come sta la pillola (spec §3bis, precisazioni): la forma che ne segue dalla scelta
/// dell'arbitro (`arbitro::Mostra`, ridisegno F4, Task 6), per le proprietà `aspetto` e `ferma`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AspettoPillola {
    Riposo,
    Puntino,
    Allargata { voce_id: String, ferma: bool },
}

/// Il livello più urgente in attesa (per l'umore).
pub fn livello_massimo(attese: &Attese) -> Option<Livello> {
    attese.piu_urgente().map(|v| v.livello)
}

/// Un lavoro in corso (Claude Code, Focus, la prova): la linea della ritirata si riempie con la
/// sua frazione. In M2 lo usa solo `--prova-avanzamento`.
#[derive(Debug, Clone, PartialEq)]
pub struct Avanzamento {
    pub id: String,
    /// 0..1 (fuori scala si ritaglia).
    pub frazione: f32,
    pub livello: Livello,
}

/// Fra gli avanzamenti, quello che la linea mostra: il più urgente, a pari livello il più vecchio.
pub fn avanzamento_mostrato(avanzamenti: &[Avanzamento]) -> Option<&Avanzamento> {
    avanzamenti.iter().fold(None, |scelto: Option<&Avanzamento>, a| match scelto {
        Some(s) if s.livello.peso() >= a.livello.peso() => Some(s),
        _ => Some(a),
    })
}

/// Colore e riempimento della linea della ritirata: il colore è il livello più urgente fra voci
/// e avanzamento (nessuno: neutro); il riempimento è la frazione dell'avanzamento (ritagliata a
/// 0..1), oppure 1.0 (linea piena, come in M1) se non ce n'è uno.
pub fn riempimento_linea(livello_massimo: Option<Livello>, avanzamento: Option<&Avanzamento>) -> (Option<Livello>, f32) {
    let Some(a) = avanzamento else { return (livello_massimo, 1.0) };
    let livello = match livello_massimo {
        Some(l) if l.peso() >= a.livello.peso() => l,
        _ => a.livello,
    };
    // Un NaN non deve arrivare all'interfaccia: vale «vuota».
    let frazione = if a.frazione.is_nan() { 0.0 } else { a.frazione.clamp(0.0, 1.0) };
    (Some(livello), frazione)
}

/// Pixel logici riempiti della linea: la frazione si riscrive in Slint solo se questo cambia.
pub fn pixel_riempiti(frazione: f32) -> u32 {
    (frazione.clamp(0.0, 1.0) * crate::sistema::ritirata::LARGHEZZA_LINEA).round() as u32
}

/// `--prova-avanzamento <secondi>`: la durata della prova.
pub fn avanzamento_di_prova(mut argomenti: impl Iterator<Item = String>) -> Option<u64> {
    while let Some(a) = argomenti.next() {
        if a == "--prova-avanzamento" {
            return argomenti.next()?.parse().ok().filter(|s| *s > 0);
        }
    }
    None
}

// ─── Fonti di M1 ─────────────────────────────────────────────────────────────

pub const ID_CASA_OFFLINE: &str = "casa.connessione";
pub const PULSANTE_RIPROVA: &str = "riprova";
/// Token rifiutato da Home Assistant o assente: si sistema solo nelle Impostazioni.
pub const ID_CASA_TOKEN: &str = "casa.token";
pub const PULSANTE_IMPOSTAZIONI: &str = "impostazioni";
pub const ID_BATTERIA: &str = "pc.batteria";
pub const PULSANTE_ARCHIVIA: &str = "archivia";
/// Prefisso delle voci delle notifiche persistenti di HA: `casa.notifica.<notification_id>`.
pub const PREFISSO_NOTIFICA: &str = "casa.notifica.";
pub const ID_PROVA: &str = "prova.avviso";
/// Prefisso delle voci di prova: `prova.avviso` di `--prova-avviso` e `prova.<id del tipo>` della
/// «Prova» di Impostazioni › Avvisi (H2, D19).
pub const PREFISSO_PROVA: &str = "prova.";

/// La voce è la «Prova» di un tipo (`prova.<id di un TipoAvviso>`, H2 D19); non `prova.avviso` di
/// `--prova-avviso` né le altre voci di fonte Prova.
pub fn prova_di_un_tipo(id: &str) -> bool {
    id.strip_prefix(PREFISSO_PROVA).and_then(TipoAvviso::da_id).is_some()
}
/// Pulsante della pillola al posto di un consenso col testo tagliato: apre il pannello sulla voce.
pub const PULSANTE_APRI: &str = "apri";
/// Voci di sistema (scorciatoia occupata, impostazioni non lette): «Archivia» le toglie.
pub const PREFISSO_SISTEMA: &str = "sistema.";
/// La voce su `assistente.json` che non si è letto o era rovinato (H3, Task 4b).
pub const ID_IMPOSTAZIONI: &str = "sistema.impostazioni";
pub const PULSANTE_HO_CAPITO: &str = "ho-capito";
/// Prefisso dell'id delle voci dei dispositivi Bluetooth scarichi («pc.bt.<impronta>»).
pub const PREFISSO_BT: &str = "pc.bt.";

/// Dopo quanto tempo senza Home Assistant la cosa diventa un'attenzione.
pub const CASA_OFFLINE_DOPO: Duration = Duration::from_secs(5 * 60);
/// Batteria sotto questa percentuale e scollegata = attenzione.
pub const SOGLIA_BATTERIA: f32 = 10.0;
/// Una voce della batteria già presente sparisce solo sopra questa percentuale.
pub const SOGLIA_BATTERIA_FINE: f32 = 12.0;

/// Tiene il conto di da quanto Home Assistant non è connesso (dall'avvio, se non lo è mai stato)
/// e decide la voce della casa:
/// - irraggiungibile da oltre 5 minuti (errori, tentativi): «Casa non raggiungibile» (nell'assistente
///   la casa si chiama sempre «Casa»; «Home Assistant» solo nelle Impostazioni e per il token);
/// - token rifiutato o mancante: subito una voce sua (aspettare non serve, si sistema solo nelle
///   Impostazioni);
/// - «Disconnetti» voluto o nessun ambiente configurato: nessuna voce.
#[derive(Debug)]
pub struct SorveglianzaCasa {
    non_connessa_da: Option<Instant>,
    /// Falso dopo un «Disconnetti» voluto o senza ambiente: non c'è nulla da sorvegliare.
    sorvegliata: bool,
    token: Option<ProblemaToken>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProblemaToken {
    NonValido,
    Mancante,
}

impl SorveglianzaCasa {
    pub fn new(ora: Instant) -> Self {
        SorveglianzaCasa { non_connessa_da: Some(ora), sorvegliata: true, token: None }
    }

    /// Da quando la casa non è connessa (dall'avvio, se non lo è mai stata): la pagina Casa fuori
    /// servizio dice «da 6 min». `None` se è connessa o non c'è nulla da sorvegliare.
    pub fn non_connessa_da(&self) -> Option<Instant> {
        self.non_connessa_da.filter(|_| self.sorvegliata)
    }

    pub fn ricevi(&mut self, s: &StatoConnessione, ora: Instant) {
        // Il tempo passato col token rotto non conta per i 5 minuti: uscendo da un problema di
        // token (token sistemato, nuovo tentativo) il conto riparte da adesso.
        let usciva_dal_token = self.token.is_some();
        self.token = match s {
            StatoConnessione::TokenNonValido => Some(ProblemaToken::NonValido),
            StatoConnessione::TokenMancante => Some(ProblemaToken::Mancante),
            _ => None,
        };
        match s {
            StatoConnessione::Connesso => self.non_connessa_da = None,
            StatoConnessione::Disconnesso | StatoConnessione::NonConfigurato => {
                self.sorvegliata = false;
                self.non_connessa_da = None;
            }
            StatoConnessione::InConnessione | StatoConnessione::Errore(_) => {
                self.sorvegliata = true;
                if usciva_dal_token {
                    self.non_connessa_da = Some(ora);
                } else {
                    self.non_connessa_da.get_or_insert(ora);
                }
            }
            StatoConnessione::TokenNonValido | StatoConnessione::TokenMancante => {
                self.sorvegliata = true;
                self.non_connessa_da.get_or_insert(ora);
            }
        }
    }

    pub fn voce(&self, ora: Instant) -> Option<Voce> {
        if let Some(problema) = self.token {
            let (titolo, dettaglio) = match problema {
                ProblemaToken::NonValido => (
                    "Token di Home Assistant non valido",
                    "Home Assistant ha rifiutato il token di accesso. Creane uno nuovo nel tuo profilo di Home Assistant e scrivilo in Impostazioni › Casa.",
                ),
                ProblemaToken::Mancante => (
                    "Token di Home Assistant mancante",
                    "Per questa casa non c'è un token di accesso salvato. Scrivilo in Impostazioni › Casa.",
                ),
            };
            return Some(Voce {
                id: ID_CASA_TOKEN.into(),
                livello: Livello::Attenzione,
                fonte: Fonte::Casa,
                titolo: titolo.into(),
                dettaglio: dettaglio.into(),
                pulsanti: vec![Pulsante::new(PULSANTE_IMPOSTAZIONI, "Impostazioni")],
                creata: self.non_connessa_da.unwrap_or(ora),
                permesso: None,
                destinazione: "casa",
                raggruppa_come: None,
            });
        }
        let da = self.non_connessa_da.filter(|_| self.sorvegliata)?;
        (ora.saturating_duration_since(da) >= CASA_OFFLINE_DOPO).then(|| Voce {
            id: ID_CASA_OFFLINE.into(),
            livello: Livello::Attenzione,
            fonte: Fonte::Casa,
            titolo: "Casa non raggiungibile".into(),
            dettaglio: "La casa non risponde da più di 5 minuti. Riprovo da solo; puoi anche riprovare adesso.".into(),
            pulsanti: vec![Pulsante::new(PULSANTE_RIPROVA, "Riprova")],
            creata: da + CASA_OFFLINE_DOPO,
            permesso: None,
            destinazione: "casa",
            raggruppa_come: None,
        })
    }

    /// Fra quanto comparirà la voce «non raggiungibile»; `None` se è già comparsa o non comparirà.
    pub fn scadenza(&self, ora: Instant) -> Option<Duration> {
        if self.token.is_some() {
            return None;
        }
        let da = self.non_connessa_da.filter(|_| self.sorvegliata)?;
        let fine = da + CASA_OFFLINE_DOPO;
        (fine > ora).then(|| fine - ora)
    }
}

/// La voce della batteria del PC, con due livelli sullo stesso `ID_BATTERIA`:
/// - scollegata sotto il 10% (12% se la voce è già un'attenzione): *attenzione*, senza pulsanti;
/// - scollegata sotto il 20% (22% se la voce è già presente) e non zittita: *informazione*, con
///   «Archivia» (zittisce fino alla ricarica);
/// - in carica, piena o da 22% in su: nessuna voce, e l'«Archivia» si dimentica.
///
/// Le due isteresi evitano che una batteria che oscilla attorno alla soglia faccia comparire e
/// sparire la voce ogni minuto.
#[derive(Debug, Default)]
pub struct SorveglianzaBatteria {
    zittita: bool,
}

impl SorveglianzaBatteria {
    /// `presente`: il livello con cui la voce sta ora tra le attese (`None` se non c'è).
    pub fn osserva(&mut self, l: &LetturaBatteria, presente: Option<Livello>, ora: Instant) -> Option<Voce> {
        let p = l.percentuale;
        // Stato sconosciuto (es. portatile con limite di carica che non sta caricando): nessuna
        // voce, ma l'«Archivia» resta: se lo stato oscilla fra Scarica e Sconosciuto l'avviso non
        // rinasce. L'«Archivia» si dimentica solo con alimentatore sicuramente collegato o ≥ 22%.
        if l.collegata() || p >= SOGLIA_BATTERIA_INFO_FINE {
            self.zittita = false;
            return None;
        }
        if !l.scollegata() {
            return None;
        }
        let soglia_attenzione = if presente == Some(Livello::Attenzione) { SOGLIA_BATTERIA_FINE } else { SOGLIA_BATTERIA };
        let soglia_info = if presente.is_some() { SOGLIA_BATTERIA_INFO_FINE } else { SOGLIA_BATTERIA_INFO };
        let titolo = format!("Batteria al {}%", p.round() as i32);
        if p < soglia_attenzione {
            return Some(Voce {
                id: ID_BATTERIA.into(),
                livello: Livello::Attenzione,
                fonte: Fonte::Pc,
                titolo,
                dettaglio: "Collega l'alimentatore: il PC si spegnerà presto.".into(),
                pulsanti: vec![],
                creata: ora,
                permesso: None,
                destinazione: "pc",
                raggruppa_come: None,
            });
        }
        (p < soglia_info && !self.zittita).then(|| Voce {
            id: ID_BATTERIA.into(),
            livello: Livello::Informazione,
            fonte: Fonte::Pc,
            titolo,
            dettaglio: "Collega l'alimentatore quando puoi.".into(),
            pulsanti: vec![Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)],
            creata: ora,
            permesso: None,
            destinazione: "pc",
            raggruppa_come: None,
        })
    }

    /// «Archivia»: niente più voce informativa finché la batteria non torna in carica (o ≥ 22%).
    pub fn zittisci(&mut self) {
        self.zittita = true;
    }
}

/// Una notifica persistente di Home Assistant: informazione, con «Archivia».
pub fn voce_notifica(id: &str, titolo: &str, messaggio: &str, ora: Instant) -> Voce {
    Voce {
        id: format!("{PREFISSO_NOTIFICA}{id}"),
        livello: Livello::Informazione,
        fonte: Fonte::Casa,
        titolo: titolo.into(),
        dettaglio: messaggio.into(),
        pulsanti: vec![Pulsante::new(PULSANTE_ARCHIVIA, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        destinazione: "casa",
        raggruppa_come: Some(RAGGRUPPA_NOTIFICA.into()),
    }
}

/// La voce «Ricollega Google» (H3, D18): il tipo lo dice chi la mette (`TipoAvviso::GoogleRicollega`).
#[cfg(any(windows, test))]
pub const ID_GOOGLE_RICOLLEGA: &str = "google.ricollega";
/// «Ricollega»: apre Impostazioni › Account Google sul pulsante che collega.
#[cfg(any(windows, test))]
pub const PULSANTE_RICOLLEGA: &str = "ricollega";

/// L'accesso a Google non vale più (H3-13): si ricollega dalle Impostazioni.
#[cfg(any(windows, test))]
pub fn voce_google_ricollega(ora: Instant) -> Voce {
    Voce {
        id: ID_GOOGLE_RICOLLEGA.into(),
        livello: Livello::Attenzione,
        fonte: Fonte::Google,
        titolo: "Ricollega Google".into(),
        dettaglio: "isola non riesce più a usare l'accesso a Google.".into(),
        pulsanti: vec![Pulsante::new(PULSANTE_RICOLLEGA, "Ricollega"), Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        destinazione: "coda",
        raggruppa_come: None,
    }
}

/// L'aggiornamento pronto, o scartato perché non valido (H4).
#[cfg(any(windows, test))]
pub const ID_AGGIORNAMENTO: &str = "isola.aggiornamento";
/// Un aggiornamento che non è rimasto, o una copia che non è quella del rilascio (H4).
#[cfg(any(windows, test))]
pub const ID_AGGIORNAMENTO_FALLITO: &str = "isola.aggiornamento-fallito";
#[cfg(any(windows, test))]
pub const PULSANTE_INSTALLA: &str = "installa";
/// «Note»: apre Impostazioni › Informazioni (D15).
#[cfg(any(windows, test))]
pub const PULSANTE_NOTE: &str = "note";

/// Una versione è pronta. Senza `installabile` (Claude aspetta un permesso, impostazioni non lette)
/// resta solo «Note»: il perché lo dice Informazioni.
#[cfg(any(windows, test))]
pub fn voce_aggiornamento_pronto(versione: &str, installabile: bool, ora: Instant) -> Voce {
    let installa = installabile.then(|| Pulsante::new(PULSANTE_INSTALLA, "Installa"));
    Voce {
        id: ID_AGGIORNAMENTO.into(),
        livello: Livello::Informazione,
        fonte: Fonte::Isola,
        titolo: format!("isola {versione} è pronta"),
        dettaglio: String::new(),
        pulsanti: installa.into_iter().chain([Pulsante::new(PULSANTE_NOTE, "Note")]).collect(),
        creata: ora,
        permesso: None,
        destinazione: "coda",
        raggruppa_come: None,
    }
}

/// Una notizia sull'aggiornamento che si può solo archiviare. `id`: `ID_AGGIORNAMENTO` (informazione) o
/// `ID_AGGIORNAMENTO_FALLITO` (attenzione).
#[cfg(any(windows, test))]
pub fn voce_aggiornamento(id: &str, titolo: String, dettaglio: &str, ora: Instant) -> Voce {
    Voce {
        id: id.into(),
        livello: if id == ID_AGGIORNAMENTO_FALLITO { Livello::Attenzione } else { Livello::Informazione },
        fonte: Fonte::Isola,
        titolo,
        dettaglio: dettaglio.into(),
        pulsanti: vec![Pulsante::new(PULSANTE_ARCHIVIA, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        destinazione: "coda",
        raggruppa_come: None,
    }
}

/// Le voci «Impegno tra poco» (H3, D18): `agenda.evento.<n>`, col numero dell'impegno e nient'altro (D19).
#[cfg(any(windows, test))]
pub const PREFISSO_AGENDA: &str = "agenda.evento.";
/// «Apri» l'impegno in Google Calendar. Non è [`PULSANTE_APRI`], che dalla pillola apre il pannello.
#[cfg(any(windows, test))]
pub const PULSANTE_APRI_EVENTO: &str = "apri-evento";

/// Un impegno sta per cominciare; il tipo lo dice chi la mette (`TipoAvviso::AgendaEvento`).
#[cfg(any(windows, test))]
pub fn voce_agenda(n: u32, titolo: String, dettaglio: String, con_link: bool, ora: Instant) -> Voce {
    let apri = con_link.then(|| Pulsante::new(PULSANTE_APRI_EVENTO, "Apri"));
    Voce {
        id: format!("{PREFISSO_AGENDA}{n}"),
        livello: Livello::Attenzione,
        fonte: Fonte::Agenda,
        titolo,
        dettaglio,
        pulsanti: apri.into_iter().chain([Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)]).collect(),
        creata: ora,
        permesso: None,
        destinazione: "agenda",
        raggruppa_come: None,
    }
}

/// «3 nuove mail» (H3, D18): una sola, porta solo il numero.
#[cfg(any(windows, test))]
pub const ID_MAIL: &str = "mail.nuove";
/// «Apri Gmail»: l'indirizzo lo compone chi la apre (D19).
#[cfg(any(windows, test))]
pub const PULSANTE_APRI_GMAIL: &str = "apri-gmail";

/// Sono arrivate mail; `dove`: in Principale o nella Posta in arrivo. Il tipo lo dice chi la mette (`TipoAvviso::MailNuove`).
#[cfg(any(windows, test))]
pub fn voce_mail(titolo: String, dove: &str, ora: Instant) -> Voce {
    Voce {
        id: ID_MAIL.into(),
        livello: Livello::Informazione,
        fonte: Fonte::Mail,
        titolo,
        dettaglio: dove.into(),
        pulsanti: vec![Pulsante::new(PULSANTE_APRI_GMAIL, "Apri Gmail"), Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        destinazione: "panoramica",
        raggruppa_come: None,
    }
}

/// Il riepilogo di un giro dell'agente disco (I2): una voce sola, che il giro dopo sostituisce.
#[cfg(windows)]
pub const ID_DISCO_PROPOSTE: &str = "disco.proposte";
#[cfg(windows)]
pub const ID_DISCO_SPAZIO: &str = "disco.spazio";
/// A modulo spento: un'azione rimasta a metà è stata ritrovata.
#[cfg(windows)]
pub const ID_DISCO_RITROVATO: &str = "disco.ritrovato";
#[cfg(windows)]
pub const PREFISSO_DISCO: &str = "disco.";

/// Una voce dell'agente disco. Mai nomi di file né percorsi, e nessun pulsante che approvi qualcosa: si apre la pagina.
#[cfg(windows)]
pub fn voce_disco(id: &str, livello: Livello, titolo: String, dettaglio: String, ora: Instant) -> Voce {
    let apri = if id == ID_DISCO_RITROVATO { Pulsante::new(PULSANTE_IMPOSTAZIONI, "Impostazioni") } else { Pulsante::new(PULSANTE_APRI, "Apri") };
    Voce {
        id: id.into(),
        livello,
        fonte: Fonte::Disco,
        titolo,
        dettaglio,
        pulsanti: vec![apri, Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        destinazione: "disco",
        raggruppa_come: None,
    }
}

/// Perché le impostazioni non sono quelle di Paolo (H3, Task 4b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImpostazioniPerse {
    /// Sul disco, non lette: fino al riavvio non si salva nulla.
    NonLette,
    /// Rovinate e messe da parte.
    Rovinate,
}

pub fn voce_impostazioni(perche: ImpostazioniPerse, ora: Instant) -> Voce {
    let (titolo, dettaglio) = match perche {
        ImpostazioniPerse::NonLette => ("Impostazioni non lette", casa_core::config::FRASE_NON_LETTA),
        ImpostazioniPerse::Rovinate => {
            ("Impostazioni rovinate", "Riparto da quelle di serie. Le tue sono da parte, in assistente.json.rotto.")
        }
    };
    Voce {
        id: ID_IMPOSTAZIONI.into(),
        livello: Livello::Attenzione,
        fonte: Fonte::Pc,
        titolo: titolo.into(),
        dettaglio: dettaglio.into(),
        pulsanti: vec![Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        destinazione: "coda",
        raggruppa_come: None,
    }
}

/// `--prova-avviso <livello> [--lungo]`: una voce finta che chiede un permesso con 2 pulsanti
/// finti (entrambi la tolgono). `lungo`: titolo che non sta nella pillola (lì «Nega» + «Apri») e
/// testo più lungo dello spazio del permesso aperto nella Coda (si scorre).
pub fn voce_di_prova(livello: Livello, lungo: bool, ora: Instant) -> Voce {
    let (titolo, dettaglio) = if lungo {
        (
            format!("Avviso di prova ({}): consentire a un programma di prova di cancellare la cartella dist e tutto il suo contenuto?", livello.parola().to_lowercase()),
            "Questo è un avviso di prova lungo, creato con --prova-avviso e --lungo. I due pulsanti non fanno nulla: lo tolgono soltanto.\n\nServe a provare che un testo più lungo dello spazio del permesso aperto nella Coda si legge tutto: con la rotella del mouse o con le frecce ↑ e ↓ quando il fuoco è sul permesso, il testo scorre.\n\nNella pillola il titolo è tagliato: per questo al posto di «Consenti» c'è «Apri», che porta qui, dove il testo si legge intero e si decide.\n\nRiga in più per lo scorrimento.\n\nUltima riga dell'avviso di prova.".to_owned(),
        )
    } else {
        (
            format!("Avviso di prova: {}", livello.parola().to_lowercase()),
            "Questo è un avviso di prova creato con --prova-avviso. I due pulsanti non fanno nulla: lo tolgono soltanto.".to_owned(),
        )
    };
    Voce {
        id: ID_PROVA.into(),
        livello,
        fonte: Fonte::Prova,
        titolo,
        dettaglio,
        pulsanti: vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")],
        creata: ora,
        // La voce di prova non porta i dati di un permesso: il componente mostra titolo e dettaglio.
        permesso: None,
        // Le voci di prova non hanno una pagina: la Coda le mostra.
        destinazione: "coda",
        raggruppa_come: None,
    }
}

/// La voce di prova di un tipo (D19, H2-5): fonte Prova, id `prova.<id del tipo>`, livello del tipo,
/// destinazione "coda", solo «Archivia», mai dati di permesso.
pub fn voce_di_prova_tipo(t: TipoAvviso, ora: Instant) -> Voce {
    Voce {
        id: format!("{PREFISSO_PROVA}{}", t.id()),
        livello: t.livello(),
        fonte: Fonte::Prova,
        titolo: format!("Prova · {}", t.nome()),
        dettaglio: "Così arriva un avviso di questo tipo. Archivialo quando vuoi.".into(),
        // Solo «Archivia», mai un pulsante delicato: la prova non finge un permesso (H2-5).
        pulsanti: vec![Pulsante::new(PULSANTE_ARCHIVIA, crate::coda::VERBO_TOGLI)],
        creata: ora,
        permesso: None,
        // Le voci di prova non hanno una pagina: la Coda le mostra.
        destinazione: "coda",
        raggruppa_come: None,
    }
}

/// `--prova-avviso <bloccante|attenzione|informazione>`.
pub fn avviso_di_prova(mut argomenti: impl Iterator<Item = String>) -> Option<Livello> {
    while let Some(a) = argomenti.next() {
        if a == "--prova-avviso" {
            return Livello::da_str(&argomenti.next()?);
        }
    }
    None
}

/// `--dopo <s>`: l'avviso di prova arriva dopo `s` secondi.
pub fn secondi_dopo(mut argomenti: impl Iterator<Item = String>) -> Option<u64> {
    while let Some(a) = argomenti.next() {
        if a == "--dopo" {
            return argomenti.next()?.parse().ok();
        }
    }
    None
}

/// La notifica di sistema (toast, `notify-rust`) di una voce nuova, quando l'esito delle regole la
/// vuole (H2): col testo intero o con la sola fonte (`avvisi::testo_notifica_con`, H2-2) e col
/// suono delle notifiche se `suono` (già concesso dal `Suonatore` del ponte, H2-4).
pub fn notifica_sistema_con(v: &Voce, tipo: Option<TipoAvviso>, pieno: bool, suono: bool) {
    let (titolo, dettaglio) = crate::avvisi::testo_notifica_con(v, tipo, pieno);
    crate::sistema::notifiche::mostra_con_suono(&titolo, &dettaglio, suono);
}

/// Il testo della notifica di sistema. Windows può conservarla nel centro notifiche: per un
/// permesso di Claude Code non porta mai il comando o il percorso, solo la sessione.
pub fn testo_notifica(v: &Voce) -> (String, String) {
    if v.id.starts_with(crate::claude::PREFISSO_PERMESSO) {
        let cartella = v.dettaglio.rsplit_once("Sessione: ").map_or("Claude", |(_, c)| c);
        return (format!("Claude chiede un permesso · {cartella}"), String::new());
    }
    (v.titolo.clone(), v.dettaglio.clone())
}

/// La notifica di sistema spetta a bloccante e attenzione, e alle notifiche di Home Assistant
/// (come ItsyHome v2); non alle altre informazioni. Riferimento del comportamento di prima (H2):
/// lo confronta `predefinite_come_oggi`; il ponte decide con `avvisi::esito`.
#[cfg(test)]
pub fn merita_notifica_di_sistema(v: &Voce) -> bool {
    v.livello != Livello::Informazione || v.id.starts_with(PREFISSO_NOTIFICA)
}

/// Una voce nuova fa il toast se lo merita e se il pannello è chiuso: a pannello aperto la voce
/// compare subito nella riga «In attesa», che si sta già guardando. Riferimento del comportamento
/// di prima (H2): lo confronta `predefinite_come_oggi`; il ponte decide con `avvisi::esito`.
#[cfg(test)]
pub fn toast(v: &Voce, pannello_aperto: bool) -> bool {
    !pannello_aperto && merita_notifica_di_sistema(v)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::arbitro::{Arbitro, Mostra, ALLARGATA_PER};

    /// L'aspetto della pillola per queste voci, come lo sceglie l'arbitro (ridisegno F4, Task 6:
    /// `aspetto_pillola` di prima non c'è più; i test della pillola passano dall'arbitro, che ha
    /// la stessa precedenza fra voci).
    fn aspetto_pillola(a: &Attese, ora: Instant) -> AspettoPillola {
        match Arbitro::default().scegli(a, &[], &[], &["agenti"], false, ora) {
            Mostra::Bloccante { voce_id, .. } => AspettoPillola::Allargata { voce_id, ferma: true },
            Mostra::Attenzione { voce_id } => AspettoPillola::Allargata { voce_id, ferma: false },
            Mostra::Riposo { puntino: Some(_) } => AspettoPillola::Puntino,
            _ => AspettoPillola::Riposo,
        }
    }

    /// Quanti bloccanti ci sono oltre a quello che la pillola mostra (il `altri` dell'arbitro).
    fn altri_bloccanti(a: &Attese) -> usize {
        match Arbitro::default().scegli(a, &[], &[], &["agenti"], false, Instant::now()) {
            Mostra::Bloccante { altri, .. } => altri,
            _ => 0,
        }
    }

    fn avanzamento(frazione: f32, livello: Livello) -> Avanzamento {
        Avanzamento { id: "prova".into(), frazione, livello }
    }

    #[test]
    fn linea_piena_senza_avanzamento() {
        assert_eq!(riempimento_linea(Some(Livello::Attenzione), None), (Some(Livello::Attenzione), 1.0));
        assert_eq!(riempimento_linea(None, None), (None, 1.0));
    }

    #[test]
    fn linea_con_avanzamento() {
        let a = avanzamento(0.4, Livello::Informazione);
        assert_eq!(riempimento_linea(None, Some(&a)), (Some(Livello::Informazione), 0.4));
        assert_eq!(riempimento_linea(Some(Livello::Bloccante), Some(&a)), (Some(Livello::Bloccante), 0.4));
        // Voce meno urgente dell'avanzamento: vince l'avanzamento.
        let b = avanzamento(0.4, Livello::Attenzione);
        assert_eq!(riempimento_linea(Some(Livello::Informazione), Some(&b)), (Some(Livello::Attenzione), 0.4));
    }

    #[test]
    fn frazione_fuori_scala_ritagliata() {
        assert_eq!(riempimento_linea(None, Some(&avanzamento(1.7, Livello::Informazione))).1, 1.0);
        assert_eq!(riempimento_linea(None, Some(&avanzamento(-0.2, Livello::Informazione))).1, 0.0);
        assert_eq!(riempimento_linea(None, Some(&avanzamento(f32::NAN, Livello::Informazione))).1, 0.0);
    }

    #[test]
    fn pixel_riempiti_al_pixel() {
        assert_eq!(pixel_riempiti(0.5), 150);
        assert_eq!(pixel_riempiti(0.001), 0);
        assert_eq!(pixel_riempiti(1.0), 300);
        assert_eq!(pixel_riempiti(2.0), 300);
    }

    #[test]
    fn avanzamento_mostrato_il_piu_urgente_poi_il_piu_vecchio() {
        assert_eq!(avanzamento_mostrato(&[]), None);
        let (a, b, c) = (
            Avanzamento { id: "a".into(), ..avanzamento(0.1, Livello::Informazione) },
            Avanzamento { id: "b".into(), ..avanzamento(0.2, Livello::Attenzione) },
            Avanzamento { id: "c".into(), ..avanzamento(0.3, Livello::Attenzione) },
        );
        assert_eq!(avanzamento_mostrato(&[a, b.clone(), c]).map(|x| x.id.as_str()), Some("b"));
    }

    #[test]
    fn flag_prova_avanzamento() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter();
        assert_eq!(avanzamento_di_prova(args(&["--prova-avanzamento", "20"])), Some(20));
        assert_eq!(avanzamento_di_prova(args(&["--prova-avanzamento", "0"])), None);
        assert_eq!(avanzamento_di_prova(args(&["--prova-avanzamento", "x"])), None);
        assert_eq!(avanzamento_di_prova(args(&[])), None);
    }

    #[test]
    fn a_pannello_aperto_niente_toast() {
        let t = Instant::now();
        let b = voce("b", Livello::Bloccante, t);
        assert!(toast(&b, false));
        assert!(!toast(&b, true));
        let ha = voce_notifica("lav", "Lavatrice", "Finita", t);
        assert!(toast(&ha, false));
        assert!(!toast(&ha, true));
        assert!(!toast(&voce("i", Livello::Informazione, t), false));
    }

    pub fn voce(id: &str, livello: Livello, creata: Instant) -> Voce {
        Voce {
            id: id.into(),
            livello,
            fonte: Fonte::Prova,
            titolo: format!("Titolo {id}"),
            dettaglio: String::new(),
            pulsanti: vec![],
            creata,
            permesso: None,
            destinazione: "coda",
            raggruppa_come: None,
        }
    }

    fn ids(a: &Attese) -> Vec<&str> {
        a.ordinate().iter().map(|v| v.id.as_str()).collect()
    }

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn ordine_per_livello_poi_recenti() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("info", Livello::Informazione, t + S(5)));
        a.metti(voce("att-vecchia", Livello::Attenzione, t));
        a.metti(voce("blocca", Livello::Bloccante, t));
        a.metti(voce("att-nuova", Livello::Attenzione, t + S(1)));
        assert_eq!(ids(&a), ["blocca", "att-nuova", "att-vecchia", "info"]);
        assert_eq!(a.piu_urgente().map(|v| v.id.as_str()), Some("blocca"));
        a.togli("blocca");
        assert_eq!(a.piu_urgente().map(|v| v.id.as_str()), Some("att-nuova"));
    }

    #[test]
    fn stesso_id_aggiorna_non_duplica() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("x", Livello::Attenzione, t));
        let mut nuova = voce("x", Livello::Attenzione, t + S(30));
        nuova.titolo = "Aggiornata".into();
        a.metti(nuova);
        assert_eq!(a.ordinate().len(), 1);
        assert_eq!(a.ordinate()[0].titolo, "Aggiornata");
    }

    #[test]
    fn bloccante_allarga_ferma_finche_ce() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("info", Livello::Informazione, t));
        a.metti(voce("b", Livello::Bloccante, t));
        let attesa = AspettoPillola::Allargata { voce_id: "b".into(), ferma: true };
        assert_eq!(aspetto_pillola(&a, t), attesa);
        assert_eq!(aspetto_pillola(&a, t + S(10 * 60)), attesa);
        a.togli("b");
        assert_eq!(aspetto_pillola(&a, t + S(10 * 60)), AspettoPillola::Puntino);
    }

    #[test]
    fn la_notifica_di_un_permesso_non_ha_il_comando() {
        let mut e = claude_hook::evento::EventoHook {
            sessione: "a".into(),
            tipo: claude_hook::evento::TipoEvento::PermissionRequest,
            cartella: "progetto".into(),
            strumento: Some("PowerShell".into()),
            notifica: None,
            errore: None,
            riassunto: Some("rm -rf\n segreto".into()),
        };
        let v = crate::claude::voce_permesso(3, &e, "", Instant::now(), 0);
        assert!(v.titolo.contains("segreto") && v.dettaglio.contains("segreto"), "la voce in pillola resta completa");
        // F2, Task 2: il comando diviso della voce (M3 §10) non arriva mai alla notifica di Windows.
        let comando = v.permesso.as_ref().expect("la voce del permesso porta i suoi dati").comando.clone();
        assert_eq!(comando, "rm -rf segreto");
        let (titolo, dettaglio) = testo_notifica(&v);
        assert_eq!(titolo, "Claude chiede un permesso · progetto");
        for t in [&titolo, &dettaglio] {
            assert!(!t.contains(&comando) && !t.contains("rm -rf") && !t.contains("segreto"), "{t:?}");
        }
        e.cartella.clear();
        let v = crate::claude::voce_permesso(3, &e, "", Instant::now(), 0);
        assert_eq!(testo_notifica(&v).0, "Claude chiede un permesso · Claude");
        // Con il titolo della sessione la notifica dice quello, non la cartella (il nome della sessione c'è).
        let v = crate::claude::voce_permesso(3, &e, "Sistemare il restyle", Instant::now(), 0);
        let (titolo, dettaglio) = testo_notifica(&v);
        assert_eq!(titolo, "Claude chiede un permesso · Sistemare il restyle");
        assert!(titolo.contains(&v.permesso.as_ref().unwrap().sessione));
        assert!(!titolo.contains("segreto") && !dettaglio.contains("segreto"));
        // Le altre voci non cambiano.
        let altra = voce("x", Livello::Attenzione, Instant::now());
        assert_eq!(testo_notifica(&altra), (altra.titolo.clone(), altra.dettaglio.clone()));
    }

    #[test]
    fn pillola_col_bloccante_piu_vecchio_e_piu_n() {
        let t = Instant::now();
        let mut a = Attese::default();
        assert_eq!(altri_bloccanti(&a), 0);
        a.metti(voce("media", Livello::Bloccante, t + S(5)));
        a.metti(voce("vecchia", Livello::Bloccante, t));
        a.metti(voce("nuova", Livello::Bloccante, t + S(9)));
        a.metti(voce("att", Livello::Attenzione, t));
        assert_eq!(aspetto_pillola(&a, t + S(10)), AspettoPillola::Allargata { voce_id: "vecchia".into(), ferma: true });
        assert_eq!(altri_bloccanti(&a), 2, "gli altri due bloccanti, non l'attenzione");
        // Il pannello resta nell'ordine di `ordinate`: la più recente prima.
        assert_eq!(ids(&a), ["nuova", "media", "vecchia", "att"]);
        a.togli("vecchia");
        assert_eq!(aspetto_pillola(&a, t + S(10)), AspettoPillola::Allargata { voce_id: "media".into(), ferma: true });
        assert_eq!(altri_bloccanti(&a), 1);
        a.togli("media");
        assert_eq!(altri_bloccanti(&a), 0);
    }

    #[test]
    fn attenzione_allarga_venti_secondi_poi_puntino() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("a", Livello::Attenzione, t));
        assert_eq!(
            aspetto_pillola(&a, t + Duration::from_millis(19_900)),
            AspettoPillola::Allargata { voce_id: "a".into(), ferma: false }
        );
        assert_eq!(aspetto_pillola(&a, t + Duration::from_millis(20_100)), AspettoPillola::Puntino);
    }

    #[test]
    fn sola_informazione_puntino() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("i", Livello::Informazione, t));
        assert_eq!(aspetto_pillola(&a, t), AspettoPillola::Puntino);
    }

    #[test]
    fn vuoto_riposo() {
        assert_eq!(aspetto_pillola(&Attese::default(), Instant::now()), AspettoPillola::Riposo);
    }

    #[test]
    fn al_massimo_due_pulsanti() {
        let t = Instant::now();
        let mut v = voce("p", Livello::Bloccante, t);
        v.pulsanti = ["Uno", "Due", "Tre"]
            .iter()
            .map(|s| Pulsante::new(&s.to_lowercase(), s))
            .collect();
        let mut a = Attese::default();
        a.metti(v);
        let testi: Vec<&str> = a.ordinate()[0].pulsanti.iter().map(|p| p.testo.as_str()).collect();
        assert_eq!(testi, ["Uno", "Due"]);
    }

    #[test]
    fn livelli_con_le_parole_per_l_utente() {
        // Decisione B: nell'interfaccia le parole, nel codice i nomi interni.
        assert_eq!(Livello::Bloccante.parola(), "Aspetta te");
        assert_eq!(Livello::Attenzione.parola(), "Guarda presto");
        assert_eq!(Livello::Informazione.parola(), "Quando vuoi");
        assert_eq!(voce_di_prova(Livello::Bloccante, false, Instant::now()).titolo, "Avviso di prova: aspetta te");
    }

    /// H2-5 (test nuovo accanto a quelli di `voce_di_prova`, che restano identici): la «Prova» di
    /// ogni tipo non finge un permesso. Fonte Prova, nessun dato di permesso, il solo «Archivia»
    /// (nessun pulsante delicato), id `prova.<id>` (mai `claude.permesso.`), destinazione Coda e il
    /// livello del tipo. «Focus finito» non ha voce (solo il fatto, nel ponte).
    #[test]
    fn prova_di_ogni_tipo_senza_permesso_ne_consenti() {
        let t = Instant::now();
        for tipo in crate::avvisi::TUTTI.into_iter().filter(|x| *x != TipoAvviso::FocusFinito) {
            let v = voce_di_prova_tipo(tipo, t);
            let chi = format!("{tipo:?}");
            assert_eq!(v.fonte, Fonte::Prova, "{chi}");
            assert_eq!(v.permesso, None, "{chi}");
            assert_eq!(v.pulsanti, [Pulsante::new(PULSANTE_ARCHIVIA, "Archivia")], "{chi}");
            assert!(v.pulsanti.iter().all(|p| !p.delicato), "{chi}");
            assert_eq!(v.id, format!("prova.{}", tipo.id()), "{chi}");
            assert!(v.id.starts_with(PREFISSO_PROVA) && !v.id.starts_with(crate::claude::PREFISSO_PERMESSO), "{chi}");
            assert_eq!(v.destinazione, "coda", "{chi}");
            assert_eq!(v.livello, tipo.livello(), "{chi}");
            assert_eq!(v.titolo, format!("Prova · {}", tipo.nome()), "{chi}");
            assert_eq!(v.dettaglio, "Così arriva un avviso di questo tipo. Archivialo quando vuoi.", "{chi}");
            assert_eq!((v.creata, v.raggruppa_come.as_deref()), (t, None), "{chi}");
        }
        // Quella del Permesso è bloccante, e il suo toast non dice «chiede un permesso».
        let permesso = voce_di_prova_tipo(TipoAvviso::Permesso, t);
        assert_eq!(permesso.livello, Livello::Bloccante);
        let (titolo, dettaglio) = testo_notifica(&permesso);
        assert_eq!(titolo, "Prova · Permesso di Claude");
        assert!(!titolo.contains("chiede un permesso") && !dettaglio.contains("chiede un permesso"));
        for pieno in [true, false] {
            let (titolo, dettaglio) = crate::avvisi::testo_notifica_con(&permesso, Some(TipoAvviso::Permesso), pieno);
            assert!(!titolo.contains("chiede un permesso") && !dettaglio.contains("chiede un permesso"), "pieno={pieno}");
        }
    }

    #[test]
    fn ha_offline_cinque_minuti_diventa_attenzione() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::Connesso, t);
        s.ricevi(&StatoConnessione::Errore("connessione non riuscita".into()), t);
        assert_eq!(s.voce(t + S(4 * 60 + 59)), None);
        let v = s.voce(t + S(5 * 60 + 1)).expect("voce dopo 5 minuti");
        assert_eq!(v.titolo, "Casa non raggiungibile");
        assert_eq!(v.livello, Livello::Attenzione);
        assert_eq!(v.fonte, Fonte::Casa);
        assert_eq!(v.id, ID_CASA_OFFLINE);
        assert_eq!(v.pulsanti.iter().map(|p| p.testo.as_str()).collect::<Vec<_>>(), ["Riprova"]);
        // Connessione tornata: la voce sparisce.
        s.ricevi(&StatoConnessione::Connesso, t + S(6 * 60));
        assert_eq!(s.voce(t + S(20 * 60)), None);
    }

    #[test]
    fn disconnetti_voluto_nessuna_voce() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::Connesso, t);
        s.ricevi(&StatoConnessione::Disconnesso, t + S(1));
        assert_eq!(s.voce(t + S(30 * 60)), None);
        assert_eq!(s.scadenza(t + S(2)), None);
        // Riconnettendosi la sorveglianza riparte da lì.
        s.ricevi(&StatoConnessione::InConnessione, t + S(60));
        s.ricevi(&StatoConnessione::Errore("Home Assistant non risponde".into()), t + S(61));
        assert_eq!(s.voce(t + S(60 + 4 * 60)), None);
        assert!(s.voce(t + S(60 + 5 * 60 + 1)).is_some());
    }

    #[test]
    fn senza_ambiente_nessuna_voce() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::NonConfigurato, t);
        assert_eq!(s.voce(t + S(30 * 60)), None);
        assert_eq!(s.scadenza(t), None);
    }

    #[test]
    fn token_non_valido_voce_subito_con_parole_sue() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::InConnessione, t);
        s.ricevi(&StatoConnessione::TokenNonValido, t + S(1));
        let v = s.voce(t + S(1)).expect("voce subito, senza aspettare 5 minuti");
        assert_eq!(v.id, ID_CASA_TOKEN);
        assert_eq!(v.titolo, "Token di Home Assistant non valido");
        assert_eq!(v.livello, Livello::Attenzione);
        assert_eq!(v.pulsanti.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), [PULSANTE_IMPOSTAZIONI]);
        // Mai «non raggiungibile» per un token, nemmeno dopo 5 minuti.
        assert_eq!(s.voce(t + S(10 * 60)).map(|v| v.id), Some(ID_CASA_TOKEN.to_owned()));
        assert_eq!(s.scadenza(t + S(2)), None);
        s.ricevi(&StatoConnessione::Connesso, t + S(20));
        assert_eq!(s.voce(t + S(20)), None);
    }

    #[test]
    fn token_mancante_voce_subito() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::TokenMancante, t);
        let v = s.voce(t).expect("voce subito");
        assert_eq!(v.id, ID_CASA_TOKEN);
        assert_eq!(v.titolo, "Token di Home Assistant mancante");
        // Disconnesso apposta: niente voce.
        s.ricevi(&StatoConnessione::Disconnesso, t + S(1));
        assert_eq!(s.voce(t + S(1)), None);
    }

    #[test]
    fn il_tempo_col_token_rotto_non_conta_per_i_cinque_minuti() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::TokenMancante, t);
        // Token sistemato dopo 6 minuti: si riconnette, nessuna «non raggiungibile» subito.
        s.ricevi(&StatoConnessione::InConnessione, t + S(6 * 60));
        assert_eq!(s.voce(t + S(6 * 60)), None);
        assert_eq!(s.scadenza(t + S(6 * 60)), Some(CASA_OFFLINE_DOPO));
    }

    #[test]
    fn dopo_il_token_un_errore_aspetta_i_suoi_cinque_minuti() {
        let t = Instant::now();
        let mut s = SorveglianzaCasa::new(t);
        s.ricevi(&StatoConnessione::TokenNonValido, t);
        s.ricevi(&StatoConnessione::Errore("Home Assistant non risponde".into()), t + S(6 * 60));
        assert_eq!(s.voce(t + S(6 * 60)), None);
        assert_eq!(s.voce(t + S(11 * 60) - Duration::from_millis(1)), None);
        assert_eq!(s.voce(t + S(11 * 60)).map(|v| v.id), Some(ID_CASA_OFFLINE.to_owned()));
    }

    use crate::pc_stats::StatoBatteria;

    fn lettura(percentuale: f32, stato: StatoBatteria) -> LetturaBatteria {
        LetturaBatteria { percentuale, stato }
    }

    #[test]
    fn batteria_sotto_dieci_scollegata() {
        let t = Instant::now();
        let mut s = SorveglianzaBatteria::default();
        let v = s.osserva(&lettura(9.0, StatoBatteria::Scarica), None, t).expect("9% scollegata");
        assert_eq!(v.livello, Livello::Attenzione);
        assert_eq!(v.fonte, Fonte::Pc);
        assert!(v.titolo.contains("9%"), "{}", v.titolo);
        assert_eq!(s.osserva(&lettura(9.0, StatoBatteria::InCarica), None, t), None);
        // L'11% non è più attenzione: da M2 è l'informazione sotto il 20%.
        let v = s.osserva(&lettura(11.0, StatoBatteria::Scarica), None, t).expect("11% scollegata");
        assert_eq!(v.livello, Livello::Informazione);
    }

    #[test]
    fn batteria_con_isteresi() {
        let t = Instant::now();
        let mut s = SorveglianzaBatteria::default();
        let scarica = |p| lettura(p, StatoBatteria::Scarica);
        // Già un'attenzione: resta all'11% scollegata, sopra il 12% scende a informazione.
        let v = s.osserva(&scarica(11.0), Some(Livello::Attenzione), t).expect("11% già attenzione");
        assert_eq!(v.livello, Livello::Attenzione);
        let v = s.osserva(&scarica(12.5), Some(Livello::Attenzione), t).expect("12,5% già attenzione");
        assert_eq!(v.livello, Livello::Informazione);
        assert_eq!(s.osserva(&lettura(5.0, StatoBatteria::InCarica), Some(Livello::Attenzione), t), None);
        // Non presente: l'attenzione compare solo sotto il 10%.
        let v = s.osserva(&scarica(11.0), None, t).expect("11% nuova");
        assert_eq!(v.livello, Livello::Informazione);
    }

    #[test]
    fn venti_per_cento_e_informazione_con_ho_capito() {
        let mut s = SorveglianzaBatteria::default();
        let v = s.osserva(&lettura(19.0, StatoBatteria::Scarica), None, Instant::now()).expect("19% scollegata");
        assert_eq!(v.livello, Livello::Informazione);
        assert_eq!(v.id, ID_BATTERIA);
        assert_eq!(v.pulsanti, vec![Pulsante::new(PULSANTE_HO_CAPITO, crate::coda::VERBO_TOGLI)]);
        assert_eq!(v.titolo, "Batteria al 19%");
        assert_eq!(v.dettaglio, "Collega l'alimentatore quando puoi.");
        // A 20% esatti la voce non parte (il glifo sì).
        assert_eq!(s.osserva(&lettura(20.0, StatoBatteria::Scarica), None, Instant::now()), None);
    }

    #[test]
    fn dieci_per_cento_resta_attenzione() {
        let mut s = SorveglianzaBatteria::default();
        let v = s.osserva(&lettura(9.0, StatoBatteria::Scarica), None, Instant::now()).expect("9% scollegata");
        assert_eq!(v.livello, Livello::Attenzione);
        assert!(v.pulsanti.is_empty());
        // A 10% esatti non è più attenzione (come in M1: «sotto» il 10%).
        let v = s.osserva(&lettura(10.0, StatoBatteria::Scarica), None, Instant::now()).expect("10% scollegata");
        assert_eq!(v.livello, Livello::Informazione);
    }

    #[test]
    fn ho_capito_zittisce_fino_alla_ricarica() {
        let t = Instant::now();
        let mut s = SorveglianzaBatteria::default();
        s.zittisci();
        assert_eq!(s.osserva(&lettura(18.0, StatoBatteria::Scarica), None, t), None);
        let v = s.osserva(&lettura(9.0, StatoBatteria::Scarica), None, t).expect("l'attenzione non si zittisce");
        assert_eq!(v.livello, Livello::Attenzione);
        assert_eq!(s.osserva(&lettura(9.0, StatoBatteria::InCarica), None, t), None);
        let v = s.osserva(&lettura(19.0, StatoBatteria::Scarica), None, t).expect("dopo la ricarica torna");
        assert_eq!(v.livello, Livello::Informazione);
    }

    #[test]
    fn stato_sconosciuto_non_dimentica_il_ho_capito() {
        let t = Instant::now();
        let mut s = SorveglianzaBatteria::default();
        s.zittisci();
        assert_eq!(s.osserva(&lettura(18.0, StatoBatteria::Sconosciuto), None, t), None);
        // Tornata a scaricarsi: resta zittita.
        assert_eq!(s.osserva(&lettura(17.0, StatoBatteria::Scarica), None, t), None);
        // Solo l'alimentatore sicuramente collegato la riattiva.
        assert_eq!(s.osserva(&lettura(17.0, StatoBatteria::Piena), None, t), None);
        assert!(s.osserva(&lettura(17.0, StatoBatteria::Scarica), None, t).is_some());
    }

    /// Giro 1 della revisione: 19% (informazione, non zittita) → 9% sullo stesso id: per la
    /// pillola, la notifica e il suono è una voce nuova, come in M1.
    #[test]
    fn dal_venti_al_dieci_per_cento_arriva_come_voce_nuova() {
        let t = Instant::now();
        let mut s = SorveglianzaBatteria::default();
        let mut a = Attese::default();
        let info = s.osserva(&lettura(19.0, StatoBatteria::Scarica), None, t).expect("19%");
        assert!(a.e_novita(&info));
        a.metti(info);
        // Passa del tempo e il pannello viene aperto: la voce informativa è vista e «vecchia».
        a.segna_viste();
        let dopo = t + Duration::from_secs(30 * 60);
        assert_eq!(aspetto_pillola(&a, dopo), AspettoPillola::Puntino);

        let attenzione = s
            .osserva(&lettura(9.0, StatoBatteria::Scarica), a.voce(ID_BATTERIA).map(|v| v.livello), dopo)
            .expect("9%");
        assert_eq!(attenzione.livello, Livello::Attenzione);
        // È una novità: il ponte manda la notifica (`toast`) e `voce_arrivata` solo se lo è.
        assert!(a.e_novita(&attenzione));
        assert!(toast(&attenzione, false));
        a.metti(attenzione);
        assert_eq!(
            aspetto_pillola(&a, dopo),
            AspettoPillola::Allargata { voce_id: ID_BATTERIA.into(), ferma: false },
            "la pillola si allarga come per una voce nuova"
        );
        assert_eq!(aspetto_pillola(&a, dopo + ALLARGATA_PER + Duration::from_secs(1)), AspettoPillola::Puntino);
        // Un aggiornamento dello stesso livello non è una novità e non riparte.
        let ancora = s.osserva(&lettura(8.0, StatoBatteria::Scarica), Some(Livello::Attenzione), dopo).expect("8%");
        assert!(!a.e_novita(&ancora));
    }

    #[test]
    fn la_discesa_di_livello_non_e_una_novita() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("x", Livello::Attenzione, t));
        let giu = voce("x", Livello::Informazione, t + Duration::from_secs(5));
        assert!(!a.e_novita(&giu));
        a.metti(giu);
        assert_eq!(a.voce("x").map(|v| v.creata), Some(t), "l'ora di creazione resta");
    }

    #[test]
    fn isteresi_ventidue() {
        let t = Instant::now();
        let mut s = SorveglianzaBatteria::default();
        let scarica = |p| lettura(p, StatoBatteria::Scarica);
        assert!(s.osserva(&scarica(21.5), Some(Livello::Informazione), t).is_some());
        assert_eq!(s.osserva(&scarica(22.0), Some(Livello::Informazione), t), None);
        assert_eq!(s.osserva(&scarica(21.0), None, t), None);
    }

    // ─── H2, Task 3: ciò che sta accanto alla voce ──────────────────────────

    use crate::avvisi::{self, TipoAvviso};

    fn accanto(tipo: Option<TipoAvviso>, larga: Option<Duration>, nascosta: bool) -> Accanto {
        Accanto { tipo, larga, nascosta }
    }

    /// D3: una voce nascosta («Niente») resta come stato (`voce`, `contiene`) ma non si mostra:
    /// `ordinate`, `piu_urgente` e `livello_massimo` non la vedono; `togli` la toglie tutta.
    #[test]
    fn nascosta_fuori_da_ordinate_ma_presente() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(voce("info", Livello::Informazione, t));
        a.metti_con(voce("n", Livello::Attenzione, t + S(1)), accanto(Some(TipoAvviso::ClaudeErrore), Some(S(20)), true));
        assert_eq!(ids(&a), ["info"]);
        assert_eq!(a.piu_urgente().map(|v| v.id.as_str()), Some("info"));
        assert_eq!(livello_massimo(&a), Some(Livello::Informazione));
        assert!(a.contiene("n"));
        assert_eq!(a.voce("n").map(|v| v.livello), Some(Livello::Attenzione));
        assert_eq!(a.tipo("n"), Some(TipoAvviso::ClaudeErrore), "lo stato tiene anche il tipo");
        a.togli("n");
        assert!(!a.contiene("n"));
        assert_eq!((a.tipo("n"), a.larga("n")), (None, None), "via anche ciò che stava accanto");
        // Tornata dopo essere stata tolta è una novità e prende la regola di adesso.
        let v = voce("n", Livello::Attenzione, t + S(2));
        assert!(a.e_novita(&v));
        a.metti_con(v, accanto(None, None, false));
        assert_eq!(ids(&a), ["n", "info"]);
        // Solo nascoste: nulla da mostrare.
        let mut b = Attese::default();
        b.metti_con(voce("x", Livello::Attenzione, t), accanto(None, Some(S(20)), true));
        assert!(b.ordinate().is_empty() && b.piu_urgente().is_none() && livello_massimo(&b).is_none());
    }

    /// D2: un aggiornamento con lo stesso id e lo stesso livello tiene l'accanto di prima (la regola
    /// cambiata vale dalla voce successiva); un livello che sale prende quello nuovo.
    #[test]
    fn aggiornamento_tiene_l_accanto() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti_con(voce("x", Livello::Informazione, t), accanto(Some(TipoAvviso::ClaudeErrore), Some(S(5)), false));
        let mut agg = voce("x", Livello::Informazione, t + S(3));
        agg.titolo = "Aggiornata".into();
        a.metti_con(agg, accanto(None, None, true));
        assert_eq!((a.tipo("x"), a.larga("x")), (Some(TipoAvviso::ClaudeErrore), Some(S(5))));
        assert_eq!(ids(&a), ["x"], "resta visibile");
        assert_eq!(a.voce("x").map(|v| (v.titolo.as_str(), v.creata)), Some(("Aggiornata", t)));
        // Il livello sale: vale il nuovo, e l'ora riparte.
        a.metti_con(voce("x", Livello::Attenzione, t + S(4)), accanto(Some(TipoAvviso::ClaudeAspetta), Some(S(10)), false));
        assert_eq!((a.tipo("x"), a.larga("x")), (Some(TipoAvviso::ClaudeAspetta), Some(S(10))));
        assert_eq!(a.voce("x").map(|v| v.creata), Some(t + S(4)));
        a.metti_con(voce("x", Livello::Attenzione, t + S(5)), accanto(Some(TipoAvviso::ClaudeAspetta), None, true));
        assert_eq!(ids(&a), ["x"]);
        // Sale nascosta: vale anche questo (la regola di adesso è «Niente»).
        a.metti_con(voce("y", Livello::Informazione, t), accanto(None, None, false));
        a.metti_con(voce("y", Livello::Attenzione, t + S(6)), accanto(Some(TipoAvviso::ClaudeErrore), None, true));
        assert!(a.contiene("y") && !ids(&a).contains(&"y"));
    }

    /// P18: un livello che scende con lo stesso id (la batteria dal 9 % al 15 %) rifà l'accanto per
    /// il tipo nuovo, ma non è una novità: l'ora di creazione e «vista» restano.
    #[test]
    fn livello_che_scende_rifa_l_accanto_senza_novita() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti_con(voce(ID_BATTERIA, Livello::Attenzione, t), accanto(Some(TipoAvviso::BatteriaScarica), Some(S(20)), true));
        assert!(ids(&a).is_empty(), "«Niente» su «Batteria quasi scarica»");
        a.segna_viste();
        let giu = voce(ID_BATTERIA, Livello::Informazione, t + S(30));
        assert!(!a.e_novita(&giu));
        a.metti_con(giu, accanto(Some(TipoAvviso::BatteriaBassa), None, false));
        assert_eq!((a.tipo(ID_BATTERIA), a.larga(ID_BATTERIA)), (Some(TipoAvviso::BatteriaBassa), None));
        assert_eq!(ids(&a), [ID_BATTERIA], "«Batteria bassa» segue la sua regola: Solo Coda");
        assert_eq!(a.voce(ID_BATTERIA).map(|v| v.creata), Some(t), "l'ora resta");
        assert!(a.vista(ID_BATTERIA), "vista resta");
        // Al contrario: scende verso un tipo su «Niente».
        let mut b = Attese::default();
        b.metti_con(voce("z", Livello::Attenzione, t), accanto(Some(TipoAvviso::BatteriaScarica), Some(S(20)), false));
        b.metti_con(voce("z", Livello::Informazione, t + S(1)), accanto(Some(TipoAvviso::BatteriaBassa), None, true));
        assert!(b.contiene("z") && ids(&b).is_empty());
        assert_eq!(b.larga("z"), None, "la voce che scende non resta larga coi 20 s dell'attenzione");
    }

    /// P18 (decisione del controllore): un calo di livello non allarga mai la pillola, anche se il
    /// tipo più basso ha una regola «Solo pillola»: allargare sarebbe una pillola nuova.
    #[test]
    fn calo_di_livello_non_allarga_la_pillola() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti_con(voce(ID_BATTERIA, Livello::Attenzione, t), accanto(Some(TipoAvviso::BatteriaScarica), Some(S(20)), false));
        // «Batteria bassa» su «Solo pillola · 30 s»: l'esito darebbe `larga: Some(30 s)`.
        a.metti_con(voce(ID_BATTERIA, Livello::Informazione, t + S(1)), accanto(Some(TipoAvviso::BatteriaBassa), Some(S(30)), false));
        assert_eq!(a.larga(ID_BATTERIA), None, "il calo non allarga");
        assert_eq!(a.tipo(ID_BATTERIA), Some(TipoAvviso::BatteriaBassa));
        assert_eq!(ids(&a), [ID_BATTERIA]);
        let m = crate::arbitro::Arbitro::default().scegli(&a, &[], &[], &["agenti"], false, t + S(2));
        assert_eq!(m, Mostra::Riposo { puntino: Some(Livello::Informazione) });
    }

    /// H2-1 (difesa in più): un bloccante non è mai nascosto, qualunque accanto arrivi.
    #[test]
    fn bloccante_mai_nascosto() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti_con(voce("b", Livello::Bloccante, t), accanto(None, None, true));
        assert_eq!(ids(&a), ["b"]);
        a.metti_con(voce("i", Livello::Informazione, t), accanto(None, None, true));
        a.metti_con(voce("i", Livello::Bloccante, t + S(1)), accanto(None, None, true));
        assert_eq!(ids(&a), ["i", "b"]);
    }

    /// `metti` senza accanto è la regola di prima: tipo da `tipo_di`, 20 s per l'attenzione.
    #[test]
    fn accanto_di_serie_uguale_a_oggi() {
        let mut voci = avvisi::test::voci_vere();
        let t = Instant::now();
        for l in [Livello::Bloccante, Livello::Attenzione, Livello::Informazione] {
            voci.push(voce("ignoto.x", l, t));
        }
        let regole = avvisi::Regole::default();
        let c = avvisi::ContestoAvviso { pannello_aperto: false, non_disturbare: None, suoni_possibili: true };
        for v in &voci {
            let tipo = avvisi::tipo_di(v);
            let e = avvisi::esito(tipo, v.livello, &regole, &c);
            assert_eq!(Accanto::da_esito(tipo, &e, tipo.is_some_and(TipoAvviso::e_fatto)), Accanto::di_oggi(v), "{}", v.id);
        }
        let di_oggi = |l| Accanto::di_oggi(&voce("ignoto.x", l, t));
        assert_eq!(di_oggi(Livello::Attenzione), accanto(None, Some(S(20)), false));
        assert_eq!(di_oggi(Livello::Informazione), accanto(None, None, false));
        assert_eq!(di_oggi(Livello::Bloccante), accanto(None, None, false));
    }
}
