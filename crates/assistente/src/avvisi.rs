//! Regole degli avvisi per tipo (H2, spec §3). Logica pura: il tempo arriva dal chiamante.
//!
//! Un avviso ha un **tipo** (elenco chiuso, `TipoAvviso`) e il tipo ha una **regola**: dove compare
//! (`Dove`), per quanto la pillola resta larga (`DurataLarga`), se suona, se passa durante il Focus
//! e quanto testo va nella notifica di Windows (`Testo`). `esito` mette insieme regola e contesto
//! e dice cosa fare di una voce nuova. Con le regole di serie (`predefinita`) isola si comporta
//! come prima di H2. Il permesso di Claude è fisso: sempre in Coda e in pillola ferma, con ogni
//! regola e con ogni Non disturbare (H2-1).

use crate::arbitro::{Ammessi, ALLARGATA_PER};
use crate::attenzione::{self, Livello, Voce};
use crate::claude;
use casa_core::config::{ConfigAvvisi, ConfigRegola};
use std::time::{Duration, Instant};

/// Il tipo di un avviso: l'elenco è chiuso e in quest'ordine sono le righe delle Impostazioni.
/// Il tipo non si ricava mai dal testo: lo dà `tipo_di` (elenco chiuso di id) o chi mette la voce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TipoAvviso {
    Permesso,
    ClaudeAspetta,
    ClaudeFinito,
    ClaudeErrore,
    ClaudeLimiti,
    ClaudeSpesa,
    ClaudeSpesaInsolita,
    CollegamentoAttenzione,
    CollegamentoInformazione,
    NotificheCasa,
    CasaIrraggiungibile,
    BatteriaScarica,
    BatteriaBassa,
    Cuffie,
    FocusFinito,
    Scorciatoia,
    AggiornamentoPronto,
    AggiornamentoFallito,
    GoogleRicollega,
    AgendaEvento,
    MailNuove,
    DiscoProposte,
    DiscoSpazio,
    DocumentiRevisione,
}

/// Tutti i tipi, nell'ordine delle righe.
pub const TUTTI: [TipoAvviso; 24] = {
    use TipoAvviso::*;
    [
        Permesso,
        ClaudeAspetta,
        ClaudeFinito,
        ClaudeErrore,
        ClaudeLimiti,
        ClaudeSpesa,
        ClaudeSpesaInsolita,
        CollegamentoAttenzione,
        CollegamentoInformazione,
        NotificheCasa,
        CasaIrraggiungibile,
        BatteriaScarica,
        BatteriaBassa,
        Cuffie,
        FocusFinito,
        Scorciatoia,
        AggiornamentoPronto,
        AggiornamentoFallito,
        GoogleRicollega,
        AgendaEvento,
        MailNuove,
        DiscoProposte,
        DiscoSpazio,
        DocumentiRevisione,
    ]
};

impl TipoAvviso {
    /// Il posto del tipo in `TUTTI` (e in `Regole::per_tipo`).
    fn indice(self) -> usize {
        self as usize
    }

    /// L'id stabile, minuscolo: la chiave salvata in configurazione.
    pub fn id(self) -> &'static str {
        use TipoAvviso::*;
        match self {
            Permesso => "permesso",
            ClaudeAspetta => "claude-aspetta",
            ClaudeFinito => "claude-finito",
            ClaudeErrore => "claude-errore",
            ClaudeLimiti => "claude-limiti",
            ClaudeSpesa => "claude-spesa",
            ClaudeSpesaInsolita => "claude-spesa-insolita",
            CollegamentoAttenzione => "claude-collegamento",
            CollegamentoInformazione => "claude-collegamento-info",
            NotificheCasa => "casa-notifiche",
            CasaIrraggiungibile => "casa-irraggiungibile",
            BatteriaScarica => "pc-batteria-scarica",
            BatteriaBassa => "pc-batteria-bassa",
            Cuffie => "pc-cuffie",
            FocusFinito => "focus-finito",
            Scorciatoia => "sistema-scorciatoia",
            AggiornamentoPronto => "aggiornamento-pronto",
            AggiornamentoFallito => "aggiornamento-fallito",
            GoogleRicollega => "google-ricollega",
            AgendaEvento => "agenda-evento",
            MailNuove => "mail-nuove",
            DiscoProposte => "disco-proposte",
            DiscoSpazio => "disco-spazio",
            DocumentiRevisione => "documenti-revisione",
        }
    }

    pub fn da_id(s: &str) -> Option<TipoAvviso> {
        TUTTI.iter().copied().find(|t| t.id() == s)
    }

    /// Il nome per Paolo: titolo della riga e testo della notifica «solo la fonte».
    pub fn nome(self) -> &'static str {
        use TipoAvviso::*;
        match self {
            Permesso => "Permesso di Claude",
            ClaudeAspetta => "Claude ti aspetta",
            ClaudeFinito => "Claude ha finito",
            ClaudeErrore => "Errore di Claude",
            ClaudeLimiti => "Limiti dell'abbonamento",
            ClaudeSpesa => "Spesa API",
            ClaudeSpesaInsolita => "Spesa API insolita",
            CollegamentoAttenzione => "Collegamento con Claude non disponibile",
            CollegamentoInformazione => "Collegamento con Claude, informazioni",
            NotificheCasa => "Notifiche di Home Assistant",
            CasaIrraggiungibile => "Casa irraggiungibile",
            BatteriaScarica => "Batteria quasi scarica",
            BatteriaBassa => "Batteria bassa",
            Cuffie => "Cuffie scariche",
            FocusFinito => "Focus finito",
            Scorciatoia => "Scorciatoia occupata",
            AggiornamentoPronto => "Aggiornamento pronto",
            AggiornamentoFallito => "Aggiornamento non riuscito",
            GoogleRicollega => "Ricollega Google",
            AgendaEvento => "Impegno tra poco",
            MailNuove => "Nuove mail",
            DiscoProposte => "Proposte di Disco",
            DiscoSpazio => "Spazio in esaurimento",
            DocumentiRevisione => "Revisione pronta",
        }
    }

    /// Il gruppo di righe nelle Impostazioni.
    pub fn gruppo(self) -> &'static str {
        use TipoAvviso::*;
        match self {
            Permesso | ClaudeAspetta | ClaudeFinito | ClaudeErrore | ClaudeLimiti | ClaudeSpesa | ClaudeSpesaInsolita
            | CollegamentoAttenzione | CollegamentoInformazione => "AGENTI",
            NotificheCasa | CasaIrraggiungibile => "CASA",
            BatteriaScarica | BatteriaBassa | Cuffie => "PC",
            FocusFinito => "FOCUS",
            Scorciatoia | AggiornamentoPronto | AggiornamentoFallito => "SISTEMA",
            GoogleRicollega => "ACCOUNT GOOGLE",
            AgendaEvento => "AGENDA",
            MailNuove => "MAIL",
            DiscoProposte | DiscoSpazio => "DISCO",
            DocumentiRevisione => "DOCUMENTI",
        }
    }

    /// Il modulo a cui il tipo appartiene (come `Fonte::modulo` e i fatti dell'arbitro).
    pub fn modulo(self) -> &'static str {
        use TipoAvviso::*;
        match self {
            Permesso | ClaudeAspetta | ClaudeFinito | ClaudeErrore | ClaudeLimiti | ClaudeSpesa | ClaudeSpesaInsolita
            | CollegamentoAttenzione | CollegamentoInformazione => "agenti",
            NotificheCasa | CasaIrraggiungibile => "casa",
            BatteriaScarica | BatteriaBassa | Cuffie => "pc",
            FocusFinito => "focus",
            Scorciatoia => "sistema",
            AggiornamentoPronto | AggiornamentoFallito => "isola",
            GoogleRicollega => "google",
            AgendaEvento => "agenda",
            MailNuove => "mail",
            DiscoProposte | DiscoSpazio => "disco",
            DocumentiRevisione => "documenti",
        }
    }

    /// Il livello delle voci di questo tipo.
    pub fn livello(self) -> Livello {
        use TipoAvviso::*;
        match self {
            Permesso => Livello::Bloccante,
            ClaudeAspetta | ClaudeErrore | ClaudeLimiti | ClaudeSpesa | CollegamentoAttenzione | CasaIrraggiungibile
            | BatteriaScarica | AggiornamentoFallito | GoogleRicollega | AgendaEvento | DiscoSpazio => Livello::Attenzione,
            ClaudeFinito | ClaudeSpesaInsolita | CollegamentoInformazione | NotificheCasa | BatteriaBassa | Cuffie
            | FocusFinito | Scorciatoia | AggiornamentoPronto | MailNuove | DiscoProposte | DocumentiRevisione => Livello::Informazione,
        }
    }

    /// Il tipo è un fatto (un lavoro finito) e non solo una voce.
    pub fn e_fatto(self) -> bool {
        matches!(self, TipoAvviso::ClaudeFinito | TipoAvviso::FocusFinito)
    }

    /// Falso per il tipo di H5 (D6), che la sua fetta non ha ancora acceso: niente riga nelle
    /// Impostazioni, nessuna voce. Non guarda il sistema.
    pub fn disponibile(self) -> bool {
        self != TipoAvviso::DocumentiRevisione
    }

    /// Le sorgenti di questi tipi esistono solo su Windows.
    pub fn solo_windows(self) -> bool {
        use TipoAvviso::*;
        matches!(self, Cuffie | Scorciatoia | AggiornamentoPronto | AggiornamentoFallito | GoogleRicollega | AgendaEvento | MailNuove | DiscoProposte | DiscoSpazio)
    }
}

/// Dove compare un avviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dove {
    PillolaWindows,
    Pillola,
    Windows,
    Coda,
    Niente,
}

impl Dove {
    pub const TUTTE: [Dove; 5] = [Dove::PillolaWindows, Dove::Pillola, Dove::Windows, Dove::Coda, Dove::Niente];

    pub fn id(self) -> &'static str {
        match self {
            Dove::PillolaWindows => "pillola-windows",
            Dove::Pillola => "pillola",
            Dove::Windows => "windows",
            Dove::Coda => "coda",
            Dove::Niente => "niente",
        }
    }

    pub fn da_id(s: &str) -> Option<Dove> {
        Dove::TUTTE.into_iter().find(|d| d.id() == s)
    }

    /// La parola per Paolo.
    pub fn parola(self) -> &'static str {
        match self {
            Dove::PillolaWindows => "Pillola e Windows",
            Dove::Pillola => "Solo pillola",
            Dove::Windows => "Solo Windows",
            Dove::Coda => "Solo Coda",
            Dove::Niente => "Niente",
        }
    }

    fn in_pillola(self) -> bool {
        matches!(self, Dove::PillolaWindows | Dove::Pillola)
    }

    fn in_windows(self) -> bool {
        matches!(self, Dove::PillolaWindows | Dove::Windows)
    }
}

/// Per quanto la pillola resta larga: l'elenco chiuso delle scelte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurataLarga {
    S5,
    S10,
    S20,
    S30,
}

impl DurataLarga {
    pub const TUTTE: [DurataLarga; 4] = [DurataLarga::S5, DurataLarga::S10, DurataLarga::S20, DurataLarga::S30];

    pub fn secondi(self) -> u32 {
        match self {
            DurataLarga::S5 => 5,
            DurataLarga::S10 => 10,
            DurataLarga::S20 => 20,
            DurataLarga::S30 => 30,
        }
    }

    pub fn da_secondi(s: u32) -> Option<DurataLarga> {
        DurataLarga::TUTTE.into_iter().find(|d| d.secondi() == s)
    }

    /// La durata vera; i 20 s sono `ALLARGATA_PER`, la fonte unica di quella di serie.
    pub fn durata(self) -> Duration {
        match self {
            DurataLarga::S20 => ALLARGATA_PER,
            altra => Duration::from_secs(u64::from(altra.secondi())),
        }
    }
}

/// Quanto testo va nella notifica di Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Testo {
    Completo,
    Fonte,
}

impl Testo {
    pub fn id(self) -> &'static str {
        match self {
            Testo::Completo => "completo",
            Testo::Fonte => "fonte",
        }
    }

    pub fn da_id(s: &str) -> Option<Testo> {
        [Testo::Completo, Testo::Fonte].into_iter().find(|t| t.id() == s)
    }
}

/// La regola di un tipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Regola {
    pub dove: Dove,
    pub per: DurataLarga,
    pub suono: bool,
    pub focus: bool,
    pub testo: Testo,
}

/// La regola di serie di un tipo: il comportamento di prima di H2 (`suono` sempre no, `testo` sempre
/// Completo). La durata vale solo dove «Dove» ha la pillola.
pub fn predefinita(t: TipoAvviso) -> Regola {
    use TipoAvviso::*;
    let dove = match t {
        Permesso | ClaudeAspetta | ClaudeErrore | ClaudeLimiti | ClaudeSpesa | CollegamentoAttenzione | CasaIrraggiungibile
        | BatteriaScarica | AggiornamentoFallito | GoogleRicollega | AgendaEvento | DiscoSpazio => Dove::PillolaWindows,
        ClaudeFinito | FocusFinito | MailNuove | DocumentiRevisione => Dove::Pillola,
        NotificheCasa => Dove::Windows,
        ClaudeSpesaInsolita | CollegamentoInformazione | BatteriaBassa | Cuffie | Scorciatoia | AggiornamentoPronto | DiscoProposte => Dove::Coda,
    };
    let per = match t {
        MailNuove => DurataLarga::S5,
        DocumentiRevisione => DurataLarga::S10,
        _ => DurataLarga::S20,
    };
    Regola { dove, per, suono: false, focus: matches!(t, Permesso | FocusFinito), testo: Testo::Completo }
}

/// Le scelte di «Dove» che un tipo offre.
pub fn scelte_dove(t: TipoAvviso) -> &'static [Dove] {
    match t {
        TipoAvviso::Permesso => &[Dove::PillolaWindows],
        TipoAvviso::FocusFinito => &[Dove::Pillola, Dove::Niente],
        _ => &Dove::TUTTE,
    }
}

/// Le regole in uso: gli interruttori generali e una regola per tipo.
#[derive(Debug, Clone, PartialEq)]
pub struct Regole {
    pub notifiche_windows: bool,
    pub suoni: bool,
    per_tipo: [Regola; 24],
}

impl Default for Regole {
    fn default() -> Regole {
        Regole::da_config(&ConfigAvvisi::default())
    }
}

impl Regole {
    /// Interpreta la configurazione: un id sconosciuto si ignora; un campo fuori elenco, o una
    /// scelta che il tipo non offre, vale la predefinita di quel campo (H2-3). Il permesso è fisso:
    /// qualunque cosa dica il file, resta «Pillola e Windows» e passa sempre (H2-1); anche «Focus
    /// finito» passa sempre durante il Focus.
    pub fn da_config(c: &ConfigAvvisi) -> Regole {
        let per_tipo = TUTTI.map(|t| {
            let d = predefinita(t);
            let Some(s) = c.regole.get(t.id()) else { return d };
            let mut r = Regola {
                dove: s.dove.as_deref().and_then(Dove::da_id).filter(|x| scelte_dove(t).contains(x)).unwrap_or(d.dove),
                per: s.secondi.and_then(DurataLarga::da_secondi).unwrap_or(d.per),
                suono: s.suono.unwrap_or(d.suono),
                focus: s.focus.unwrap_or(d.focus),
                testo: s.testo.as_deref().and_then(Testo::da_id).unwrap_or(d.testo),
            };
            if t == TipoAvviso::Permesso {
                r.dove = Dove::PillolaWindows;
            }
            if matches!(t, TipoAvviso::Permesso | TipoAvviso::FocusFinito) {
                r.focus = true;
            }
            r
        });
        Regole { notifiche_windows: c.notifiche_windows, suoni: c.suoni, per_tipo }
    }

    pub fn regola(&self, t: TipoAvviso) -> Regola {
        self.per_tipo[t.indice()]
    }

    /// La regola di una voce: quella del suo tipo; senza tipo, quella del suo livello (il bloccante
    /// vale come il permesso, l'attenzione come di sempre, l'informazione resta in Coda).
    pub fn regola_per(&self, t: Option<TipoAvviso>, l: Livello) -> Regola {
        if let Some(t) = t {
            return self.regola(t);
        }
        match l {
            Livello::Bloccante => predefinita(TipoAvviso::Permesso),
            Livello::Attenzione => Regola {
                dove: Dove::PillolaWindows,
                per: DurataLarga::S20,
                suono: false,
                focus: false,
                testo: Testo::Completo,
            },
            Livello::Informazione => Regola { dove: Dove::Coda, per: DurataLarga::S20, suono: false, focus: false, testo: Testo::Completo },
        }
    }

    /// Scrive in `c` la regola intera di `t`, tenendo le chiavi che questa versione non conosce
    /// della voce già salvata. Le voci degli altri tipi non si toccano.
    pub fn scrivi_in(&self, t: TipoAvviso, c: &mut ConfigAvvisi) {
        let r = self.regola(t);
        let voce: &mut ConfigRegola = c.regole.entry(t.id().to_owned()).or_default();
        voce.dove = Some(r.dove.id().to_owned());
        voce.secondi = Some(r.per.secondi());
        voce.suono = Some(r.suono);
        voce.focus = Some(r.focus);
        voce.testo = Some(r.testo.id().to_owned());
    }

    /// Una scelta fatta nelle Impostazioni: `campo` è uno di `CAMPI`, `indice` la posizione fra le
    /// scelte che la riga del tipo offre (per gli interruttori 0 spento, 1 acceso). Vero se la
    /// regola è cambiata davvero. Tutto ciò che la riga non offre (un tipo spento o sconosciuto,
    /// «Dove» del permesso, «Per quanto» di un fatto, un indice fuori elenco) si ignora (H2-1, H2-3).
    pub fn cambia(&mut self, t: TipoAvviso, campo: &str, indice: i32, windows: bool) -> bool {
        if !CAMPI.contains(&campo) || !t.disponibile() || (t.solo_windows() && !windows) {
            return false;
        }
        let Ok(i) = usize::try_from(indice) else { return false };
        let acceso = match i {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        let mut r = self.regola(t);
        match campo {
            "dove" if t != TipoAvviso::Permesso => match scelte_dove(t).get(i) {
                Some(d) => r.dove = *d,
                None => return false,
            },
            "durata" if ha_durata(t) => match DurataLarga::TUTTE.get(i) {
                Some(d) => r.per = *d,
                None => return false,
            },
            "suono" if windows => match acceso {
                Some(a) => r.suono = a,
                None => return false,
            },
            "focus" if ha_focus(t) => match acceso {
                Some(a) => r.focus = a,
                None => return false,
            },
            "testo" => match [Testo::Completo, Testo::Fonte].get(i) {
                Some(x) => r.testo = *x,
                None => return false,
            },
            _ => return false,
        }
        if r == self.regola(t) {
            return false;
        }
        self.per_tipo[t.indice()] = r;
        true
    }
}

/// Il tipo ha la riga «Per quanto» (quando «Dove» ha la pillola): non il permesso, che resta largo
/// e fermo, né i fatti, che hanno la loro durata (D12).
fn ha_durata(t: TipoAvviso) -> bool {
    t != TipoAvviso::Permesso && !t.e_fatto()
}

/// Il tipo ha la riga «Anche durante il Focus»: non il permesso né «Focus finito», che passano
/// sempre (D12).
fn ha_focus(t: TipoAvviso) -> bool {
    !matches!(t, TipoAvviso::Permesso | TipoAvviso::FocusFinito)
}

/// I campi di una riga, come li nomina la finestra in `cambia-avviso`.
pub const CAMPI: [&str; 5] = ["dove", "durata", "suono", "focus", "testo"];

/// Una riga di Impostazioni › Avvisi (Task 5): il tipo, l'intestazione del gruppo sulla prima riga
/// di ogni gruppo, il riassunto e quali controlli la riga aperta mostra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigaAvviso {
    pub tipo: TipoAvviso,
    pub intestazione: Option<&'static str>,
    pub riassunto: String,
    pub aperta: bool,
    pub con_durata: bool,
    pub con_suono: bool,
    pub con_focus: bool,
    pub con_testo: bool,
}

/// Le righe delle Impostazioni, nell'ordine di `TUTTI`: solo i tipi accesi (`disponibile`), quelli
/// solo Windows solo con `windows`, e solo se il loro modulo c'è (`presente`). `windows` vale anche
/// per il suono (P7): fuori da Windows la riga «Suono» non c'è.
pub fn righe(regole: &Regole, presente: impl Fn(TipoAvviso) -> bool, aperta: Option<TipoAvviso>, windows: bool) -> Vec<RigaAvviso> {
    let mut gruppo_prima: Option<&'static str> = None;
    TUTTI
        .iter()
        .copied()
        .filter(|t| t.disponibile() && (!t.solo_windows() || windows) && presente(*t))
        .map(|t| {
            let r = regole.regola(t);
            let gruppo = t.gruppo();
            let intestazione = (gruppo_prima != Some(gruppo)).then_some(gruppo);
            gruppo_prima = Some(gruppo);
            RigaAvviso {
                tipo: t,
                intestazione,
                riassunto: riassunto(t, &r, windows),
                aperta: aperta == Some(t),
                con_durata: ha_durata(t) && r.dove.in_pillola(),
                con_suono: windows,
                con_focus: ha_focus(t),
                con_testo: r.dove.in_windows(),
            }
        })
        .collect()
}

/// Il riassunto di una regola, come lo mostra la riga chiusa: la parola di «Dove», poi « · N s»
/// (con la pillola, per un tipo che ha la durata), « · suono» (se il sistema lo regge) e « · anche
/// nel Focus» (dove la riga lo offre). Il permesso: «Pillola, sempre · Windows» (spec §3.6).
pub fn riassunto(t: TipoAvviso, r: &Regola, suoni_possibili: bool) -> String {
    // Con «Niente» non suona e non passa mai: il riassunto non promette altro.
    if t != TipoAvviso::Permesso && r.dove == Dove::Niente {
        return r.dove.parola().to_owned();
    }
    let mut s = if t == TipoAvviso::Permesso {
        "Pillola, sempre · Windows".to_owned()
    } else {
        r.dove.parola().to_owned()
    };
    if ha_durata(t) && r.dove.in_pillola() {
        s.push_str(&format!(" · {} s", r.per.secondi()));
    }
    if r.suono && suoni_possibili {
        s.push_str(" · suono");
    }
    if r.focus && ha_focus(t) {
        s.push_str(" · anche nel Focus");
    }
    s
}

/// Da dove viene il Non disturbare: `Focus` solo se il Focus è l'unica fonte (D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FonteNd {
    Focus,
    Altro,
}

/// Ciò che `esito` deve sapere del momento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContestoAvviso {
    pub pannello_aperto: bool,
    pub non_disturbare: Option<FonteNd>,
    /// Il sistema regge i suoni (in produzione solo Windows).
    pub suoni_possibili: bool,
}

/// Cosa fa la pillola con la voce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Larga {
    Niente,
    /// Larga per questo tempo, poi il puntino.
    Per(Duration),
    /// Larga e ferma finché la voce c'è (il bloccante).
    Ferma,
}

/// Cosa fare di una voce nuova.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EsitoAvviso {
    pub coda: bool,
    pub pillola: Larga,
    pub windows: bool,
    pub suono: bool,
    /// La notifica porta titolo e dettaglio della voce (sennò solo la fonte).
    pub testo_pieno: bool,
}

/// Il tipo di una voce di oggi, dal suo id: l'unico punto in cui il prefisso dice il tipo, ed è un
/// elenco chiuso. Mai uno dei tipi di H3, H4 e H5 (D6): quelle voci portano il tipo esplicito.
pub fn tipo_di(v: &Voce) -> Option<TipoAvviso> {
    use TipoAvviso::*;
    let id = v.id.as_str();
    if id.starts_with(claude::PREFISSO_PERMESSO) {
        return Some(Permesso);
    }
    if claude::impronta_da_voce(id).is_some() {
        return Some(match id.rsplit('.').next() {
            Some("aspetta") => ClaudeAspetta,
            Some("errore") => ClaudeErrore,
            _ => ClaudeFinito,
        });
    }
    match id {
        claude::ID_LIMITE_5H | claude::ID_LIMITE_7G => Some(ClaudeLimiti),
        claude::ID_SPESA => Some(ClaudeSpesa),
        claude::ID_SPESA_INSOLITA => Some(ClaudeSpesaInsolita),
        claude::ID_COLLEGAMENTO => Some(CollegamentoAttenzione),
        claude::ID_AGGIORNA | claude::ID_TERMINALE_MANCANTE | claude::ID_DECISIONE_TARDIVA => Some(CollegamentoInformazione),
        attenzione::ID_CASA_OFFLINE | attenzione::ID_CASA_TOKEN => Some(CasaIrraggiungibile),
        attenzione::ID_BATTERIA if v.livello == Livello::Attenzione => Some(BatteriaScarica),
        attenzione::ID_BATTERIA => Some(BatteriaBassa),
        _ if id.starts_with(attenzione::PREFISSO_NOTIFICA) => Some(NotificheCasa),
        _ if id.starts_with(attenzione::PREFISSO_BT) => Some(Cuffie),
        // Senza tipo: vale il livello (pillola e notifica). Le regole salvate non si sono lette.
        attenzione::ID_IMPOSTAZIONI => None,
        _ if id.starts_with(attenzione::PREFISSO_SISTEMA) => Some(Scorciatoia),
        _ => None,
    }
}

/// Il tipo del fatto di un modulo: «Claude ha finito» per Agenti, «Focus finito» per il Focus.
pub fn tipo_di_fatto(modulo: &str) -> Option<TipoAvviso> {
    match modulo {
        "agenti" => Some(TipoAvviso::ClaudeFinito),
        "focus" => Some(TipoAvviso::FocusFinito),
        _ => None,
    }
}

/// L'esito di una voce nuova. Le regole fisse stanno qui dentro e nessun ramo le scavalca:
/// - il bloccante, e il tipo Permesso a qualunque livello, va sempre in Coda e in pillola ferma;
///   la notifica di Windows segue solo l'interruttore generale e il pannello, e il suono (se scelto)
///   passa ogni Non disturbare (H2-1);
/// - «Niente» non entra da nessuna parte;
/// - per il resto: Coda sempre; pillola e notifica secondo «Dove». Il Non disturbare di isola non
///   spegne la notifica di Windows (D7: oggi non lo fa, e il Non disturbare di Windows la tiene già
///   nel Centro notifiche); per la pillola lo applica l'arbitro (D9); per il suono qui.
pub fn esito(tipo: Option<TipoAvviso>, livello: Livello, regole: &Regole, c: &ContestoAvviso) -> EsitoAvviso {
    let r = regole.regola_per(tipo, livello);
    let suono_scelto = r.suono && regole.suoni && c.suoni_possibili && !c.pannello_aperto;
    let testo_pieno = r.testo == Testo::Completo;
    if livello == Livello::Bloccante || tipo == Some(TipoAvviso::Permesso) {
        return EsitoAvviso {
            coda: true,
            pillola: Larga::Ferma,
            windows: regole.notifiche_windows && !c.pannello_aperto,
            suono: suono_scelto,
            testo_pieno,
        };
    }
    if r.dove == Dove::Niente {
        return EsitoAvviso { coda: false, pillola: Larga::Niente, windows: false, suono: false, testo_pieno: true };
    }
    let passa_nd = match c.non_disturbare {
        None => true,
        Some(FonteNd::Focus) => r.focus,
        Some(FonteNd::Altro) => false,
    };
    EsitoAvviso {
        coda: true,
        pillola: if r.dove.in_pillola() { Larga::Per(r.per.durata()) } else { Larga::Niente },
        windows: r.dove.in_windows() && regole.notifiche_windows && !c.pannello_aperto,
        suono: suono_scelto && passa_nd,
        testo_pieno,
    }
}

/// Il fatto di un modulo va in pillola? Solo se la regola del suo tipo ha la pillola; un modulo
/// senza tipo come prima.
pub fn fatto_in_pillola(regole: &Regole, modulo: &str) -> bool {
    tipo_di_fatto(modulo).is_none_or(|t| regole.regola(t).dove.in_pillola())
}

/// I tipi ammessi con il Non disturbare (D9, che riproduce D25 di G2): con il Focus acceso passa
/// la sua attività e il suo «Focus finito»; col Non disturbare del solo Focus passano in più i tipi
/// con «anche durante il Focus» (mai il permesso, che passa dal passo 1 dell'arbitro, e mai un tipo
/// su «Niente»).
pub fn ammessi(regole: &Regole, nd: Option<FonteNd>, focus_passa: bool) -> Ammessi {
    let mut a = Ammessi::default();
    if focus_passa {
        a.attivita = Some("focus");
        if regole.regola(TipoAvviso::FocusFinito).dove != Dove::Niente {
            a.tipi.push(TipoAvviso::FocusFinito);
        }
    }
    if nd == Some(FonteNd::Focus) {
        for t in TUTTI {
            let r = regole.regola(t);
            if r.focus && r.dove != Dove::Niente && !matches!(t, TipoAvviso::Permesso | TipoAvviso::FocusFinito) {
                a.tipi.push(t);
            }
        }
    }
    a
}

/// Il testo della notifica di Windows (H2-2). Con `pieno`, o senza tipo, quello di sempre (il comando
/// di un permesso non c'è mai); altrimenti solo la fonte: («isola», nome del tipo). Per il tipo
/// Permesso decide il tipo, non l'id: una voce di quel tipo che non è un permesso vero di Claude
/// (id `claude.permesso.`, che `testo_notifica` sa scrivere senza il comando), come la «Prova» del
/// Task 6, dice solo la fonte anche con «Completo» (revisione del Task 2, H2-5).
pub fn testo_notifica_con(v: &Voce, tipo: Option<TipoAvviso>, pieno: bool) -> (String, String) {
    let permesso_non_vero = tipo == Some(TipoAvviso::Permesso) && !v.id.starts_with(claude::PREFISSO_PERMESSO);
    match tipo {
        Some(t) if !pieno || permesso_non_vero => ("isola".to_owned(), t.nome().to_owned()),
        _ => attenzione::testo_notifica(v),
    }
}

/// Ogni quanto può suonare qualcosa: un suono ogni 10 secondi in tutto (H2-4).
pub const SUONO_OGNI: Duration = Duration::from_secs(10);

/// Il limite dei suoni: il tempo lo dà il chiamante.
#[derive(Debug, Default)]
pub struct Suonatore {
    ultimo: Option<Instant>,
}

impl Suonatore {
    /// Vero se nessun suono è partito negli ultimi 10 secondi; allora lo registra. Un rifiuto non
    /// sposta la finestra.
    pub fn concedi(&mut self, ora: Instant) -> bool {
        if self.ultimo.is_some_and(|u| ora.saturating_duration_since(u) < SUONO_OGNI) {
            return false;
        }
        self.ultimo = Some(ora);
        true
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::arbitro::{Ammessi, ALLARGATA_PER};
    use crate::attenzione::{self, Fonte, Livello, Pulsante, SorveglianzaBatteria, SorveglianzaCasa, Voce};
    use crate::claude;
    use crate::pc_stats::{LetturaBatteria, StatoBatteria};
    use crate::sistema::{batterie_bt, scorciatoie};
    use casa_core::config::{ConfigAvvisi, ConfigRegola};
    use casa_core::eventi::StatoConnessione;
    use claude_hook::evento::{EventoHook, TipoEvento};
    use claude_hook::sessioni::Sessioni;
    use claude_hook::Limite;
    use std::time::{Duration, Instant};

    /// Le voci dei costruttori veri, ciascuna col tipo che la tabella le dà (P16: comprese quelle
    /// di `ID_COLLEGAMENTO` e `ID_AGGIORNA`, che il ponte costruisce da sé: qui si ripete la forma).
    pub(crate) fn voci_vere_con_tipi() -> Vec<(Voce, TipoAvviso)> {
        use TipoAvviso::*;
        let t = Instant::now();
        let ev = |tipo: TipoEvento, errore: Option<&str>| EventoHook {
            sessione: "s".into(),
            tipo,
            cartella: "progetto".into(),
            strumento: None,
            notifica: None,
            errore: errore.map(Into::into),
            riassunto: None,
        };
        let mut sessioni = Sessioni::new();
        let mut sessione = |tipo: TipoEvento, errore: Option<&str>| {
            sessioni.ricevi(&ev(tipo, errore), t);
            claude::voce_sessione(sessioni.elenco()[0], t).expect("lo stato ha una voce")
        };
        let aspetta = sessione(TipoEvento::PermissionRequest, None);
        let errore = sessione(TipoEvento::StopFailure, Some("rate_limit"));
        let fatto = sessione(TipoEvento::Stop, None);

        let ora = 1_000_i64;
        let limite = |p: f32| Limite { percentuale: p, azzera_alle: ora + 3600 };
        let dollari = |s: &str| api_claude::importo_da(s).expect("importo valido");

        let mut casa = SorveglianzaCasa::new(t);
        casa.ricevi(&StatoConnessione::InConnessione, t);
        let offline = casa.voce(t + attenzione::CASA_OFFLINE_DOPO).expect("dopo 5 minuti c'è la voce");
        casa.ricevi(&StatoConnessione::TokenNonValido, t);
        let token = casa.voce(t).expect("il token rifiutato ha subito la sua voce");

        let mut batteria = SorveglianzaBatteria::default();
        let scarica = |p: f32| LetturaBatteria { percentuale: p, stato: StatoBatteria::Scarica };
        let quasi_scarica = batteria.osserva(&scarica(9.0), None, t).expect("al 9% attenzione");
        let bassa = batteria.osserva(&scarica(15.0), None, t).expect("al 15% informazione");

        let cuffie = batterie_bt::LetturaBt { impronta: "0123456789abcdef".into(), nome: "Cuffie".into(), percentuale: 12, connesso: true };
        let da_ponte = |id: &str, livello: Livello, titolo: &str| Voce {
            id: id.into(),
            livello,
            fonte: Fonte::Claude,
            titolo: titolo.into(),
            dettaglio: String::new(),
            pulsanti: vec![Pulsante::new(attenzione::PULSANTE_IMPOSTAZIONI, "Impostazioni")],
            creata: t,
            permesso: None,
            destinazione: "agenti",
            raggruppa_come: None,
        };

        vec![
            (claude::voce_permesso(1, &ev(TipoEvento::PermissionRequest, None), "", t, 0), Permesso),
            (aspetta, ClaudeAspetta),
            (fatto, ClaudeFinito),
            (errore, ClaudeErrore),
            (claude::avviso_limite(claude::Finestra::CinqueOre, &limite(82.0), 80, None, ora).expect("limite"), ClaudeLimiti),
            (claude::avviso_limite(claude::Finestra::SetteGiorni, &limite(61.0), 50, None, ora).expect("limite"), ClaudeLimiti),
            (claude::avviso_spesa(&dollari("20000"), 250.0, "2026-11", None).expect("spesa").1, ClaudeSpesa),
            (claude::voce_insolita(&dollari("4000"), chrono::NaiveDate::from_ymd_opt(2026, 11, 17).unwrap()), ClaudeSpesaInsolita),
            (da_ponte(claude::ID_COLLEGAMENTO, Livello::Attenzione, "Collegamento con Claude Code non disponibile"), CollegamentoAttenzione),
            (da_ponte(claude::ID_AGGIORNA, Livello::Informazione, claude::TITOLO_AGGIORNA), CollegamentoInformazione),
            (claude::voce_terminale_mancante(t), CollegamentoInformazione),
            (claude::voce_decisione_tardiva(t), CollegamentoInformazione),
            (attenzione::voce_notifica("lavatrice", "Lavatrice", "Finita", t), NotificheCasa),
            (offline, CasaIrraggiungibile),
            (token, CasaIrraggiungibile),
            (quasi_scarica, BatteriaScarica),
            (bassa, BatteriaBassa),
            (batterie_bt::voce_bt(&cuffie, t), Cuffie),
            (scorciatoie::voce_non_attiva(scorciatoie::Scorciatoia::Apri, true, t), Scorciatoia),
        ]
    }

    pub(crate) fn voci_vere() -> Vec<Voce> {
        voci_vere_con_tipi().into_iter().map(|(v, _)| v).collect()
    }

    fn voce_generica(id: &str, livello: Livello) -> Voce {
        Voce {
            id: id.into(),
            livello,
            fonte: Fonte::Prova,
            titolo: "Titolo segreto".into(),
            dettaglio: "Dettaglio segreto".into(),
            pulsanti: vec![],
            creata: Instant::now(),
            permesso: None,
            destinazione: "coda",
            raggruppa_come: None,
        }
    }

    fn con_regola(id: &str, r: ConfigRegola) -> Regole {
        let mut c = ConfigAvvisi::default();
        c.regole.insert(id.into(), r);
        Regole::da_config(&c)
    }

    fn contesto() -> ContestoAvviso {
        ContestoAvviso { pannello_aperto: false, non_disturbare: None, suoni_possibili: true }
    }

    const FONTI_ND: [Option<FonteNd>; 3] = [None, Some(FonteNd::Focus), Some(FonteNd::Altro)];

    /// I2: le proposte solo in Coda, lo spazio nella pillola per 20 s e in Windows.
    #[test]
    fn regole_di_serie_di_disco() {
        let regola = |t| (predefinita(t).dove, predefinita(t).per.durata().as_secs());
        assert_eq!(regola(TipoAvviso::DiscoProposte).0, Dove::Coda);
        assert_eq!(regola(TipoAvviso::DiscoSpazio), (Dove::PillolaWindows, 20));
    }

    #[test]
    fn elenco_chiuso_e_id_stabili() {
        let attesi = [
            "permesso",
            "claude-aspetta",
            "claude-finito",
            "claude-errore",
            "claude-limiti",
            "claude-spesa",
            "claude-spesa-insolita",
            "claude-collegamento",
            "claude-collegamento-info",
            "casa-notifiche",
            "casa-irraggiungibile",
            "pc-batteria-scarica",
            "pc-batteria-bassa",
            "pc-cuffie",
            "focus-finito",
            "sistema-scorciatoia",
            "aggiornamento-pronto",
            "aggiornamento-fallito",
            "google-ricollega",
            "agenda-evento",
            "mail-nuove",
            "disco-proposte",
            "disco-spazio",
            "documenti-revisione",
        ];
        assert_eq!(TUTTI.len(), 24);
        let id: Vec<&str> = TUTTI.iter().map(|t| t.id()).collect();
        assert_eq!(id, attesi);
        for (i, t) in TUTTI.iter().enumerate() {
            assert_eq!(TipoAvviso::da_id(t.id()), Some(*t));
            assert!(!TUTTI[..i].contains(t), "tipi tutti diversi");
        }
        assert_eq!(TipoAvviso::da_id("PERMESSO"), None);
        assert_eq!(TipoAvviso::da_id(""), None);
        assert_eq!(TipoAvviso::da_id("avviso"), None);
    }

    #[test]
    fn nomi_gruppi_e_moduli_come_da_tabella() {
        assert_eq!(TipoAvviso::Permesso.nome(), "Permesso di Claude");
        assert_eq!(TipoAvviso::CollegamentoAttenzione.nome(), "Collegamento con Claude non disponibile");
        assert_eq!(TipoAvviso::BatteriaBassa.nome(), "Batteria bassa");
        assert_eq!(TipoAvviso::DocumentiRevisione.nome(), "Revisione pronta");
        for t in TUTTI {
            assert!(!t.nome().is_empty() && !t.gruppo().is_empty() && !t.modulo().is_empty());
        }
        let gruppi: Vec<&str> = [
            TipoAvviso::Permesso,
            TipoAvviso::NotificheCasa,
            TipoAvviso::Cuffie,
            TipoAvviso::FocusFinito,
            TipoAvviso::Scorciatoia,
            TipoAvviso::GoogleRicollega,
            TipoAvviso::AgendaEvento,
            TipoAvviso::MailNuove,
            TipoAvviso::DiscoProposte,
            TipoAvviso::DocumentiRevisione,
        ]
        .iter()
        .map(|t| t.gruppo())
        .collect();
        assert_eq!(gruppi, ["AGENTI", "CASA", "PC", "FOCUS", "SISTEMA", "ACCOUNT GOOGLE", "AGENDA", "MAIL", "DISCO", "DOCUMENTI"]);
        let moduli: Vec<&str> = [TipoAvviso::Permesso, TipoAvviso::FocusFinito, TipoAvviso::Scorciatoia, TipoAvviso::AggiornamentoPronto, TipoAvviso::GoogleRicollega]
            .iter()
            .map(|t| t.modulo())
            .collect();
        assert_eq!(moduli, ["agenti", "focus", "sistema", "isola", "google"]);
        // I fatti sono due; i tipi solo Windows nove (H3: Google e i suoi; H4: l'aggiornamento; I2: Disco); non
        // ancora acceso uno.
        assert_eq!(TUTTI.iter().filter(|t| t.e_fatto()).count(), 2);
        assert!(TipoAvviso::ClaudeFinito.e_fatto() && TipoAvviso::FocusFinito.e_fatto());
        let solo_windows: Vec<TipoAvviso> = TUTTI.iter().copied().filter(|t| t.solo_windows()).collect();
        assert_eq!(
            solo_windows,
            [
                TipoAvviso::Cuffie,
                TipoAvviso::Scorciatoia,
                TipoAvviso::AggiornamentoPronto,
                TipoAvviso::AggiornamentoFallito,
                TipoAvviso::GoogleRicollega,
                TipoAvviso::AgendaEvento,
                TipoAvviso::MailNuove,
                TipoAvviso::DiscoProposte,
                TipoAvviso::DiscoSpazio
            ]
        );
        assert_eq!(TUTTI.iter().filter(|t| !t.disponibile()).count(), 1);
    }

    #[test]
    fn tipo_di_dalle_voci_vere() {
        let voci = voci_vere_con_tipi();
        for (v, atteso) in &voci {
            assert_eq!(tipo_di(v), Some(*atteso), "{}", v.id);
            assert_eq!(v.livello, atteso.livello(), "il livello del tipo è quello della voce: {}", v.id);
        }
        // Ogni tipo acceso che si ricava da una voce è coperto. Focus finito nasce da un fatto; i tipi di
        // Google, Agenda, Mail, Disco e aggiornamento li dice chi mette la voce (H3, D18).
        let detti = [
            TipoAvviso::FocusFinito,
            TipoAvviso::AggiornamentoPronto,
            TipoAvviso::AggiornamentoFallito,
            TipoAvviso::GoogleRicollega,
            TipoAvviso::AgendaEvento,
            TipoAvviso::MailNuove,
            TipoAvviso::DiscoProposte,
            TipoAvviso::DiscoSpazio,
        ];
        for t in TUTTI.iter().filter(|t| t.disponibile() && !detti.contains(t)) {
            assert!(voci.iter().any(|(_, a)| a == t), "nessuna voce vera per {:?}", t);
        }
        assert_eq!(tipo_di(&voce_generica("prova.avviso", Livello::Bloccante)), None);
        assert_eq!(tipo_di(&voce_generica("casa.garage", Livello::Informazione)), None);
    }

    /// H3, Task 4b: la voce sulle impostazioni non è una scorciatoia (solo Coda): senza tipo va in
    /// pillola e in notifica come ogni attenzione.
    #[test]
    fn impostazioni_non_lette_in_pillola_e_in_notifica() {
        let v = voce_generica(attenzione::ID_IMPOSTAZIONI, Livello::Attenzione);
        assert_eq!(tipo_di(&v), None);
        let c = ContestoAvviso { pannello_aperto: false, non_disturbare: None, suoni_possibili: true };
        let e = esito(tipo_di(&v), v.livello, &Regole::default(), &c);
        assert!(e.coda && e.windows && !e.suono);
        assert_eq!(e.pillola, Larga::Per(ALLARGATA_PER));
    }

    #[test]
    fn tipo_di_fatto_per_modulo() {
        assert_eq!(tipo_di_fatto("agenti"), Some(TipoAvviso::ClaudeFinito));
        assert_eq!(tipo_di_fatto("focus"), Some(TipoAvviso::FocusFinito));
        assert_eq!(tipo_di_fatto("musica"), None);
        assert_eq!(tipo_di_fatto(""), None);
    }

    /// D6: i tipi di H3, H4 e H5 non si ricavano mai dal prefisso di un id.
    #[test]
    fn tipi_nuovi_mai_dal_prefisso() {
        let nuovi = [
            TipoAvviso::DiscoProposte,
            TipoAvviso::DiscoSpazio,
            TipoAvviso::AggiornamentoPronto,
            TipoAvviso::AggiornamentoFallito,
            TipoAvviso::GoogleRicollega,
            TipoAvviso::AgendaEvento,
            TipoAvviso::MailNuove,
            TipoAvviso::DocumentiRevisione,
        ];
        let mut id: Vec<String> = ["isola.aggiornamento", "isola.aggiornamento-fallito", "aggiornamento.x", "google.x", "agenda.x", "mail.x", "disco.proposte", "disco.x", "documenti.x"].iter().map(|s| (*s).to_owned()).collect();
        id.extend(TUTTI.iter().map(|t| t.id().to_owned()));
        for i in &id {
            for livello in [Livello::Bloccante, Livello::Attenzione, Livello::Informazione] {
                let tipo = tipo_di(&voce_generica(i, livello));
                assert!(tipo.is_none_or(|t| !nuovi.contains(&t)), "{i}: {tipo:?}");
            }
        }
        // Quelli di H3 e H4 sono accesi, e solo su Windows; quello di H5 aspetta la sua fetta.
        for t in nuovi {
            let acceso = t != TipoAvviso::DocumentiRevisione;
            assert_eq!((t.disponibile(), t.solo_windows()), (acceso, acceso), "{t:?}");
        }
    }

    /// C4: nessuna attenzione va di serie «Solo Coda» o «Niente».
    #[test]
    fn nessuna_attenzione_solo_coda_di_serie() {
        for t in TUTTI.iter().filter(|t| t.livello() == Livello::Attenzione) {
            let dove = predefinita(*t).dove;
            assert!(dove != Dove::Coda && dove != Dove::Niente, "{t:?}: {dove:?}");
        }
    }

    /// §3.4: la tabella di serie è il comportamento di oggi.
    #[test]
    fn predefinite_come_oggi() {
        let mut voci = voci_vere();
        for livello in [Livello::Bloccante, Livello::Attenzione, Livello::Informazione] {
            voci.push(voce_generica("ignoto.x", livello));
        }
        let regole = Regole::default();
        for v in &voci {
            for aperto in [false, true] {
                for nd in FONTI_ND {
                    let c = ContestoAvviso { pannello_aperto: aperto, non_disturbare: nd, suoni_possibili: true };
                    let e = esito(tipo_di(v), v.livello, &regole, &c);
                    let chi = format!("{} aperto={aperto} nd={nd:?}", v.id);
                    assert_eq!(e.windows, attenzione::toast(v, aperto), "{chi}");
                    assert!(e.coda && !e.suono, "{chi}");
                    let atteso = match (v.livello, tipo_di(v)) {
                        (Livello::Bloccante, _) => Larga::Ferma,
                        (Livello::Attenzione, _) => Larga::Per(ALLARGATA_PER),
                        // La pillola di «Claude ha finito» la usa il suo fatto, non la voce.
                        (Livello::Informazione, Some(TipoAvviso::ClaudeFinito)) => Larga::Per(Duration::from_secs(20)),
                        (Livello::Informazione, _) => Larga::Niente,
                    };
                    assert_eq!(e.pillola, atteso, "{chi}");
                    assert!(e.testo_pieno, "{chi}");
                }
            }
        }
    }

    #[test]
    fn regola_per_senza_tipo() {
        let r = Regole::default();
        assert_eq!(r.regola_per(None, Livello::Bloccante), predefinita(TipoAvviso::Permesso));
        let attenzione = r.regola_per(None, Livello::Attenzione);
        assert_eq!((attenzione.dove, attenzione.per), (Dove::PillolaWindows, DurataLarga::S20));
        assert_eq!(r.regola_per(None, Livello::Informazione).dove, Dove::Coda);
        assert_eq!(r.regola_per(Some(TipoAvviso::MailNuove), Livello::Attenzione), r.regola(TipoAvviso::MailNuove));
        assert_eq!(r, Regole::da_config(&ConfigAvvisi::default()));
        assert!(r.notifiche_windows && !r.suoni);
    }

    #[test]
    fn scelte_e_parole_come_da_tabella() {
        assert_eq!(scelte_dove(TipoAvviso::Permesso), [Dove::PillolaWindows]);
        assert_eq!(scelte_dove(TipoAvviso::FocusFinito), [Dove::Pillola, Dove::Niente]);
        assert_eq!(scelte_dove(TipoAvviso::MailNuove), Dove::TUTTE);
        for d in Dove::TUTTE {
            assert_eq!(Dove::da_id(d.id()), Some(d));
        }
        let id: Vec<&str> = Dove::TUTTE.iter().map(|d| d.id()).collect();
        assert_eq!(id, ["pillola-windows", "pillola", "windows", "coda", "niente"]);
        let parole: Vec<&str> = Dove::TUTTE.iter().map(|d| d.parola()).collect();
        assert_eq!(parole, ["Pillola e Windows", "Solo pillola", "Solo Windows", "Solo Coda", "Niente"]);
        assert_eq!(Dove::da_id("Coda"), None);
        let secondi: Vec<u32> = DurataLarga::TUTTE.iter().map(|d| d.secondi()).collect();
        assert_eq!(secondi, [5, 10, 20, 30]);
        for d in DurataLarga::TUTTE {
            assert_eq!(DurataLarga::da_secondi(d.secondi()), Some(d));
        }
        assert_eq!(DurataLarga::S20.durata(), ALLARGATA_PER);
        assert_eq!(DurataLarga::da_secondi(7), None);
        assert_eq!(DurataLarga::da_secondi(0), None);
        assert_eq!(Testo::da_id("completo"), Some(Testo::Completo));
        assert_eq!(Testo::da_id("fonte"), Some(Testo::Fonte));
        assert_eq!(Testo::da_id("tutto"), None);
        let mail = predefinita(TipoAvviso::MailNuove);
        assert_eq!((mail.dove, mail.per), (Dove::Pillola, DurataLarga::S5));
        assert_eq!(predefinita(TipoAvviso::DocumentiRevisione).per, DurataLarga::S10);
        let permesso = predefinita(TipoAvviso::Permesso);
        assert_eq!((permesso.dove, permesso.focus, permesso.suono, permesso.testo), (Dove::PillolaWindows, true, false, Testo::Completo));
        assert!(predefinita(TipoAvviso::FocusFinito).focus);
        assert!(!predefinita(TipoAvviso::ClaudeAspetta).focus);
    }

    /// H2-1: qualunque regola scritta per il permesso, o per un bloccante senza tipo, lo lascia in
    /// pillola ferma e in Coda, con ogni Non disturbare.
    #[test]
    fn permesso_sempre_in_pillola_con_ogni_regola() {
        for dove in Dove::TUTTE {
            for per in DurataLarga::TUTTE {
                for suono in [false, true] {
                    for focus in [false, true] {
                        for testo in [Testo::Completo, Testo::Fonte] {
                            let regola = ConfigRegola {
                                dove: Some(dove.id().into()),
                                secondi: Some(per.secondi()),
                                suono: Some(suono),
                                focus: Some(focus),
                                testo: Some(testo.id().into()),
                                ..ConfigRegola::default()
                            };
                            for windows in [false, true] {
                                let mut c = ConfigAvvisi { notifiche_windows: windows, suoni: true, ..ConfigAvvisi::default() };
                                c.regole.insert("permesso".into(), regola.clone());
                                let regole = Regole::da_config(&c);
                                assert_eq!(regole.regola(TipoAvviso::Permesso).dove, Dove::PillolaWindows);
                                for aperto in [false, true] {
                                    for nd in FONTI_ND {
                                        let cx = ContestoAvviso { pannello_aperto: aperto, non_disturbare: nd, suoni_possibili: true };
                                        let voci = [
                                            (Some(TipoAvviso::Permesso), Livello::Bloccante),
                                            (Some(TipoAvviso::Permesso), Livello::Informazione),
                                            (None, Livello::Bloccante),
                                        ];
                                        for (tipo, livello) in voci {
                                            let e = esito(tipo, livello, &regole, &cx);
                                            assert_eq!((e.pillola, e.coda), (Larga::Ferma, true), "{tipo:?} {livello:?} {regola:?}");
                                            assert_eq!(e.windows, windows && !aperto);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// H2-3: un valore fuori elenco vale la predefinita di quel campo, gli altri campi si tengono.
    #[test]
    fn regole_fuori_elenco_valgono_la_predefinita() {
        let r = con_regola(
            "claude-aspetta",
            ConfigRegola {
                dove: Some("ologramma".into()),
                secondi: Some(7),
                suono: Some(true),
                testo: Some("tutto".into()),
                ..ConfigRegola::default()
            },
        );
        let attesa = Regola { suono: true, ..predefinita(TipoAvviso::ClaudeAspetta) };
        assert_eq!(r.regola(TipoAvviso::ClaudeAspetta), attesa);
        let r = con_regola("claude-aspetta", ConfigRegola { secondi: Some(0), focus: Some(true), dove: Some("coda".into()), ..ConfigRegola::default() });
        let attesa = Regola { focus: true, dove: Dove::Coda, ..predefinita(TipoAvviso::ClaudeAspetta) };
        assert_eq!(r.regola(TipoAvviso::ClaudeAspetta), attesa);
        // Una scelta che il tipo non offre vale la predefinita.
        let r = con_regola("focus-finito", ConfigRegola { dove: Some("coda".into()), ..ConfigRegola::default() });
        assert_eq!(r.regola(TipoAvviso::FocusFinito).dove, Dove::Pillola);
        let r = con_regola("focus-finito", ConfigRegola { dove: Some("niente".into()), ..ConfigRegola::default() });
        assert_eq!(r.regola(TipoAvviso::FocusFinito).dove, Dove::Niente);
        // Un id sconosciuto non cambia nessuna regola.
        let r = con_regola("tipo-del-2030", ConfigRegola { dove: Some("niente".into()), suono: Some(true), ..ConfigRegola::default() });
        assert_eq!(r, Regole::default());
        // Gli interruttori generali si leggono.
        let c = ConfigAvvisi { notifiche_windows: false, suoni: true, ..ConfigAvvisi::default() };
        let r = Regole::da_config(&c);
        assert!(!r.notifiche_windows && r.suoni);
    }

    #[test]
    fn scrivi_in_conserva_l_extra() {
        let mut c = ConfigAvvisi::default();
        c.regole.insert("claude-errore".into(), serde_json::from_value(serde_json::json!({ "dove": "coda", "futuro": 1 })).unwrap());
        c.regole.insert("tipo-del-2030".into(), ConfigRegola { dove: Some("niente".into()), ..ConfigRegola::default() });
        let r = Regole::da_config(&c);
        assert_eq!(r.regola(TipoAvviso::ClaudeErrore).dove, Dove::Coda);
        r.scrivi_in(TipoAvviso::ClaudeErrore, &mut c);
        let scritta = &c.regole["claude-errore"];
        assert_eq!(scritta.extra.get("futuro"), Some(&serde_json::json!(1)), "il campo che non conosco resta");
        assert_eq!(scritta.dove.as_deref(), Some("coda"));
        assert_eq!(scritta.secondi, Some(20));
        assert_eq!((scritta.suono, scritta.focus), (Some(false), Some(false)));
        assert_eq!(scritta.testo.as_deref(), Some("completo"));
        assert!(c.regole.contains_key("tipo-del-2030"), "il tipo di domani resta");
        // Un tipo senza voce salvata ne ottiene una intera.
        r.scrivi_in(TipoAvviso::MailNuove, &mut c);
        assert_eq!(c.regole["mail-nuove"].secondi, Some(5));
        assert_eq!(c.regole["mail-nuove"].dove.as_deref(), Some("pillola"));
    }

    #[test]
    fn niente_non_entra_da_nessuna_parte() {
        let r = con_regola("claude-aspetta", ConfigRegola { dove: Some("niente".into()), suono: Some(true), ..ConfigRegola::default() });
        let r = Regole { suoni: true, ..r };
        let e = esito(Some(TipoAvviso::ClaudeAspetta), Livello::Attenzione, &r, &contesto());
        assert_eq!(e, EsitoAvviso { coda: false, pillola: Larga::Niente, windows: false, suono: false, testo_pieno: true });
    }

    #[test]
    fn suono_solo_con_le_due_scelte_e_fuori_dal_non_disturbare() {
        let mut c = ConfigAvvisi { suoni: true, ..ConfigAvvisi::default() };
        c.regole.insert("claude-aspetta".into(), ConfigRegola { suono: Some(true), ..ConfigRegola::default() });
        let regole = Regole::da_config(&c);
        let suona = |r: &Regole, cx: &ContestoAvviso| esito(Some(TipoAvviso::ClaudeAspetta), Livello::Attenzione, r, cx).suono;
        assert!(suona(&regole, &contesto()));
        // Interruttore generale spento.
        assert!(!suona(&Regole { suoni: false, ..regole.clone() }, &contesto()));
        // Suono del tipo spento.
        assert!(!suona(&Regole::default(), &contesto()));
        assert!(!suona(&Regole { suoni: true, ..Regole::default() }, &contesto()));
        // Il sistema non lo regge, o il pannello è aperto.
        assert!(!suona(&regole, &ContestoAvviso { suoni_possibili: false, ..contesto() }));
        assert!(!suona(&regole, &ContestoAvviso { pannello_aperto: true, ..contesto() }));
        // Non disturbare: un'altra fonte lo zittisce, il Focus solo se la regola lo dice.
        assert!(!suona(&regole, &ContestoAvviso { non_disturbare: Some(FonteNd::Altro), ..contesto() }));
        assert!(!suona(&regole, &ContestoAvviso { non_disturbare: Some(FonteNd::Focus), ..contesto() }));
        c.regole.insert("claude-aspetta".into(), ConfigRegola { suono: Some(true), focus: Some(true), ..ConfigRegola::default() });
        let col_focus = Regole::da_config(&c);
        assert!(suona(&col_focus, &ContestoAvviso { non_disturbare: Some(FonteNd::Focus), ..contesto() }));
        assert!(!suona(&col_focus, &ContestoAvviso { non_disturbare: Some(FonteNd::Altro), ..contesto() }));
        // Il permesso passa ogni Non disturbare, ma non a pannello aperto.
        c.regole.insert("permesso".into(), ConfigRegola { suono: Some(true), ..ConfigRegola::default() });
        let regole = Regole::da_config(&c);
        let permesso = |cx: &ContestoAvviso| esito(Some(TipoAvviso::Permesso), Livello::Bloccante, &regole, cx).suono;
        assert!(permesso(&ContestoAvviso { non_disturbare: Some(FonteNd::Altro), ..contesto() }));
        assert!(permesso(&ContestoAvviso { non_disturbare: Some(FonteNd::Focus), ..contesto() }));
        assert!(!permesso(&ContestoAvviso { pannello_aperto: true, ..contesto() }));
        assert!(!permesso(&ContestoAvviso { suoni_possibili: false, ..contesto() }));
    }

    #[test]
    fn windows_non_dipende_dal_non_disturbare_di_isola() {
        // D7: il toast segue solo l'interruttore generale e il pannello.
        let r = Regole::default();
        for nd in FONTI_ND {
            let cx = ContestoAvviso { non_disturbare: nd, ..contesto() };
            assert!(esito(Some(TipoAvviso::ClaudeErrore), Livello::Attenzione, &r, &cx).windows);
        }
        let spento = Regole { notifiche_windows: false, ..Regole::default() };
        assert!(!esito(Some(TipoAvviso::ClaudeErrore), Livello::Attenzione, &spento, &contesto()).windows);
        assert!(!esito(Some(TipoAvviso::Permesso), Livello::Bloccante, &spento, &contesto()).windows);
        // «Solo pillola» e «Solo Coda» non fanno il toast; «Solo Windows» sì ma senza pillola.
        let solo_windows = con_regola("claude-errore", ConfigRegola { dove: Some("windows".into()), ..ConfigRegola::default() });
        let e = esito(Some(TipoAvviso::ClaudeErrore), Livello::Attenzione, &solo_windows, &contesto());
        assert_eq!((e.coda, e.pillola, e.windows), (true, Larga::Niente, true));
        let solo_pillola = con_regola("claude-errore", ConfigRegola { dove: Some("pillola".into()), secondi: Some(30), ..ConfigRegola::default() });
        let e = esito(Some(TipoAvviso::ClaudeErrore), Livello::Attenzione, &solo_pillola, &contesto());
        assert_eq!((e.coda, e.pillola, e.windows), (true, Larga::Per(Duration::from_secs(30)), false));
    }

    /// H2-2: «solo la fonte» è («isola», nome del tipo); il comando di un permesso non c'è mai.
    #[test]
    fn testo_notifica_per_ogni_tipo_e_scelta() {
        for t in TUTTI {
            let v = voce_generica(t.id(), t.livello());
            let (titolo, messaggio) = testo_notifica_con(&v, Some(t), false);
            assert_eq!((titolo.as_str(), messaggio.as_str()), ("isola", t.nome()));
            assert!(!titolo.contains("segreto") && !messaggio.contains("segreto"));
            // H2, Task 6: una voce di tipo Permesso che non è un permesso vero dice solo la fonte
            // anche con «Completo» (`notifica_di_tipo_permesso_mai_col_comando`).
            let pieno = if t == TipoAvviso::Permesso { ("isola".to_owned(), t.nome().to_owned()) } else { attenzione::testo_notifica(&v) };
            assert_eq!(testo_notifica_con(&v, Some(t), true), pieno);
            assert_eq!(testo_notifica_con(&v, None, false), attenzione::testo_notifica(&v), "senza tipo, il testo di sempre");
        }
        let evento = EventoHook {
            sessione: "s".into(),
            tipo: TipoEvento::PermissionRequest,
            cartella: "progetto".into(),
            strumento: Some("Bash".into()),
            notifica: None,
            errore: None,
            riassunto: Some("rm -rf segreto".into()),
        };
        let permesso = claude::voce_permesso(1, &evento, "", Instant::now(), 0);
        for pieno in [false, true] {
            let (titolo, messaggio) = testo_notifica_con(&permesso, tipo_di(&permesso), pieno);
            assert!(!titolo.contains("rm -rf") && !messaggio.contains("rm -rf") && !messaggio.contains("segreto"), "pieno={pieno}");
        }
    }

    /// Revisione del Task 2, H2-5: una voce di tipo Permesso che non è un permesso vero di Claude (la
    /// «Prova», o una voce ostile col comando nel testo e nei dati del permesso) non porta nella
    /// notifica né il comando né i dati del permesso, con ogni «Testo nella notifica»: per il tipo
    /// Permesso decide il tipo, non l'id.
    #[test]
    fn notifica_di_tipo_permesso_mai_col_comando() {
        let prova = attenzione::voce_di_prova_tipo(TipoAvviso::Permesso, Instant::now());
        let ostile = Voce {
            titolo: "rm -rf segreto".into(),
            dettaglio: "Sessione: segreto".into(),
            permesso: Some(attenzione::DatiPermesso {
                sessione: "segreto".into(),
                comando: "rm -rf segreto".into(),
                cartella: "segreto".into(),
                ..attenzione::DatiPermesso::default()
            }),
            ..prova.clone()
        };
        for (chi, v) in [("prova", &prova), ("ostile", &ostile)] {
            for pieno in [true, false] {
                let (titolo, messaggio) = testo_notifica_con(v, Some(TipoAvviso::Permesso), pieno);
                assert_eq!((titolo.as_str(), messaggio.as_str()), ("isola", "Permesso di Claude"), "{chi} pieno={pieno}");
            }
        }
    }

    /// H2-4: al più un suono ogni 10 secondi.
    #[test]
    fn un_suono_ogni_dieci_secondi() {
        let t = Instant::now();
        let mut s = Suonatore::default();
        assert!(s.concedi(t));
        let mut vere = 0;
        for k in 1..=99 {
            if s.concedi(t + Duration::from_millis(k * 100)) {
                vere += 1;
            }
        }
        assert_eq!(vere, 0, "dieci chiamate nel primo secondo, e fino a 9,9 s: nessun altro suono");
        assert!(s.concedi(t + Duration::from_secs(10)));
        // Un rifiuto non sposta la finestra: la finestra parte dall'ultimo suono concesso.
        assert!(!s.concedi(t + Duration::from_secs(19)));
        assert!(s.concedi(t + Duration::from_secs(20)));
        assert_eq!(SUONO_OGNI, Duration::from_secs(10));
    }

    #[test]
    fn fatti_in_pillola() {
        let r = Regole::default();
        assert!(fatto_in_pillola(&r, "agenti"));
        assert!(fatto_in_pillola(&r, "focus"));
        assert!(fatto_in_pillola(&r, "musica"), "un modulo senza tipo come oggi");
        for dove in ["coda", "windows", "niente"] {
            let r = con_regola("claude-finito", ConfigRegola { dove: Some(dove.into()), ..ConfigRegola::default() });
            assert!(!fatto_in_pillola(&r, "agenti"), "{dove}");
            assert!(fatto_in_pillola(&r, "focus"));
        }
        for dove in ["pillola-windows", "pillola"] {
            let r = con_regola("claude-finito", ConfigRegola { dove: Some(dove.into()), ..ConfigRegola::default() });
            assert!(fatto_in_pillola(&r, "agenti"), "{dove}");
        }
        let r = con_regola("focus-finito", ConfigRegola { dove: Some("niente".into()), ..ConfigRegola::default() });
        assert!(!fatto_in_pillola(&r, "focus"));
    }

    /// D9: l'insieme dei tipi ammessi nel Focus riproduce D25 e aggiunge le scelte «anche durante
    /// il Focus».
    #[test]
    fn ammessi_come_d25() {
        let r = Regole::default();
        assert_eq!(ammessi(&r, None, true), Ammessi::del_focus());
        assert_eq!(ammessi(&r, Some(FonteNd::Altro), true), Ammessi::del_focus());
        assert_eq!(ammessi(&r, Some(FonteNd::Altro), false), Ammessi::default());
        assert_eq!(ammessi(&r, None, false), Ammessi::default());
        // Di serie «Claude ti aspetta» non passa nel Focus.
        assert_eq!(ammessi(&r, Some(FonteNd::Focus), true), Ammessi::del_focus());
        let mut c = ConfigAvvisi::default();
        c.regole.insert("claude-aspetta".into(), ConfigRegola { focus: Some(true), ..ConfigRegola::default() });
        c.regole.insert("claude-errore".into(), ConfigRegola { focus: Some(true), dove: Some("niente".into()), ..ConfigRegola::default() });
        c.regole.insert("permesso".into(), ConfigRegola { focus: Some(false), ..ConfigRegola::default() });
        let r = Regole::da_config(&c);
        let a = ammessi(&r, Some(FonteNd::Focus), true);
        assert_eq!(a.attivita, Some("focus"));
        assert!(a.tipi.contains(&TipoAvviso::ClaudeAspetta));
        assert!(a.tipi.contains(&TipoAvviso::FocusFinito));
        assert!(!a.tipi.contains(&TipoAvviso::Permesso), "il permesso passa per il passo 1 dell'arbitro, non da qui");
        assert!(!a.tipi.contains(&TipoAvviso::ClaudeErrore), "un tipo «Niente» non passa da nessuna parte");
        for t in &a.tipi {
            assert_ne!(r.regola(*t).dove, Dove::Niente, "{t:?}");
        }
        // Un altro Non disturbare, anche col Focus acceso, non apre nulla in più.
        assert_eq!(ammessi(&r, Some(FonteNd::Altro), true), Ammessi::del_focus());
        // «Focus finito» su «Niente» non passa: non entra da nessuna parte.
        let r = con_regola("focus-finito", ConfigRegola { dove: Some("niente".into()), ..ConfigRegola::default() });
        assert!(ammessi(&r, None, true).tipi.is_empty());
    }

    // ─── Impostazioni › Avvisi (H2, Task 5) ──────────────────────────────────

    /// Le righe di serie: l'ordine di `TUTTI` senza il tipo non ancora acceso (H5),
    /// l'intestazione solo sulla prima riga di ogni gruppo; il Focus spento toglie il suo gruppo;
    /// fuori da Windows spariscono i tipi solo Windows (e i gruppi SISTEMA, ACCOUNT GOOGLE, AGENDA e MAIL
    /// con loro), non «Focus finito».
    #[test]
    fn righe_per_gruppo_e_presenza() {
        use TipoAvviso::*;
        let r = Regole::default();
        let tutti_presenti = |_: TipoAvviso| true;
        let righe_su_windows = righe(&r, tutti_presenti, None, true);
        let tipi: Vec<TipoAvviso> = righe_su_windows.iter().map(|x| x.tipo).collect();
        let attesi: Vec<TipoAvviso> = TUTTI.iter().copied().filter(|t| t.disponibile()).collect();
        assert_eq!(attesi.len(), 23);
        assert_eq!(tipi, attesi);
        let intestazioni: Vec<(TipoAvviso, &str)> = righe_su_windows.iter().filter_map(|x| x.intestazione.map(|i| (x.tipo, i))).collect();
        assert_eq!(
            intestazioni,
            [
                (Permesso, "AGENTI"),
                (NotificheCasa, "CASA"),
                (BatteriaScarica, "PC"),
                (FocusFinito, "FOCUS"),
                (Scorciatoia, "SISTEMA"),
                (GoogleRicollega, "ACCOUNT GOOGLE"),
                (AgendaEvento, "AGENDA"),
                (MailNuove, "MAIL"),
                (DiscoProposte, "DISCO")
            ]
        );
        assert!(righe_su_windows.iter().all(|x| !x.aperta), "nessuna riga aperta");
        // Il Focus spento: niente «Focus finito» né gruppo FOCUS.
        let senza_focus = righe(&r, |t| t.modulo() != "focus", None, true);
        assert!(senza_focus.iter().all(|x| x.tipo != FocusFinito && x.intestazione != Some("FOCUS")));
        assert_eq!(senza_focus.len(), 22);
        // Fuori da Windows: niente cuffie, scorciatoia, Google, Agenda né Mail, ma il Focus esiste ovunque.
        let altrove = righe(&r, tutti_presenti, None, false);
        let tipi: Vec<TipoAvviso> = altrove.iter().map(|x| x.tipo).collect();
        assert!(!tipi.contains(&Cuffie) && !tipi.contains(&Scorciatoia));
        assert!(!tipi.contains(&AggiornamentoPronto) && !tipi.contains(&AggiornamentoFallito));
        assert!(!tipi.contains(&GoogleRicollega) && !tipi.contains(&AgendaEvento) && !tipi.contains(&MailNuove));
        assert!(!tipi.contains(&DiscoProposte) && !tipi.contains(&DiscoSpazio));
        assert!(tipi.contains(&FocusFinito));
        assert!(altrove.iter().all(|x| x.intestazione != Some("SISTEMA") && !x.con_suono), "fuori da Windows nessun «Suono»");
        // La riga aperta e i controlli che mostra.
        let aperte = righe(&r, tutti_presenti, Some(ClaudeAspetta), true);
        let riga = |t: TipoAvviso| aperte.iter().find(|x| x.tipo == t).expect("la riga").clone();
        assert_eq!(aperte.iter().filter(|x| x.aperta).count(), 1);
        let aspetta = riga(ClaudeAspetta);
        assert!(aspetta.aperta);
        assert_eq!((aspetta.con_durata, aspetta.con_suono, aspetta.con_focus, aspetta.con_testo), (true, true, true, true));
        let permesso = riga(Permesso);
        assert_eq!((permesso.con_durata, permesso.con_suono, permesso.con_focus, permesso.con_testo), (false, true, false, true), "D12");
        let finito = riga(ClaudeFinito);
        assert_eq!((finito.con_durata, finito.con_focus, finito.con_testo), (false, true, false), "un fatto non ha «Per quanto»; Solo pillola, niente testo");
        let focus = riga(FocusFinito);
        assert_eq!((focus.con_durata, focus.con_focus, focus.con_testo), (false, false, false), "D12: passa sempre");
        let casa = riga(NotificheCasa);
        assert_eq!((casa.con_durata, casa.con_testo), (false, true), "Solo Windows: niente pillola");
        // «Per quanto» solo dove «Dove» ha la pillola.
        let solo_coda = con_regola("claude-errore", ConfigRegola { dove: Some("coda".into()), ..ConfigRegola::default() });
        let errore = righe(&solo_coda, tutti_presenti, None, true).into_iter().find(|x| x.tipo == ClaudeErrore).expect("errore");
        assert_eq!((errore.con_durata, errore.con_testo), (false, false));
    }

    /// I riassunti: la parola di «Dove», poi i secondi (con la pillola e un tipo che li ha), il
    /// suono (se il sistema lo regge) e «anche nel Focus»; il permesso dice «Pillola, sempre».
    #[test]
    fn riassunti_esatti() {
        use TipoAvviso::*;
        let r = Regole::default();
        let di = |t: TipoAvviso, regole: &Regole, suoni: bool| riassunto(t, &regole.regola(t), suoni);
        assert_eq!(di(ClaudeAspetta, &r, true), "Pillola e Windows · 20 s");
        assert_eq!(di(ClaudeFinito, &r, true), "Solo pillola");
        assert_eq!(di(NotificheCasa, &r, true), "Solo Windows");
        assert_eq!(di(Cuffie, &r, true), "Solo Coda");
        assert_eq!(di(Permesso, &r, true), "Pillola, sempre · Windows");
        assert_eq!(di(FocusFinito, &r, true), "Solo pillola", "passa sempre nel Focus, ma la riga non lo offre");
        let mut c = ConfigAvvisi::default();
        c.regole.insert("claude-aspetta".into(), ConfigRegola { secondi: Some(10), suono: Some(true), focus: Some(true), ..ConfigRegola::default() });
        c.regole.insert("permesso".into(), ConfigRegola { suono: Some(true), ..ConfigRegola::default() });
        let con_suono = Regole::da_config(&c);
        assert_eq!(di(ClaudeAspetta, &con_suono, true), "Pillola e Windows · 10 s · suono · anche nel Focus");
        assert_eq!(di(Permesso, &con_suono, true), "Pillola, sempre · Windows · suono");
        // Senza suoni possibili nessun « · suono».
        assert_eq!(di(ClaudeAspetta, &con_suono, false), "Pillola e Windows · 10 s · anche nel Focus");
        assert_eq!(di(Permesso, &con_suono, false), "Pillola, sempre · Windows");
        // Le righe portano il riassunto della loro regola.
        let righe_con_suono = righe(&con_suono, |_| true, None, true);
        assert_eq!(righe_con_suono[1].riassunto, "Pillola e Windows · 10 s · suono · anche nel Focus");
        assert_eq!(CAMPI, ["dove", "durata", "suono", "focus", "testo"]);
    }

    /// Revisione finale H2 (m1): con «Niente» il riassunto dice solo «Niente», anche con suono e
    /// Focus accesi nella regola (con «Niente» non suona e non passa mai).
    #[test]
    fn riassunto_niente_senza_promesse() {
        use TipoAvviso::*;
        let mut c = ConfigAvvisi::default();
        c.regole.insert(
            "claude-errore".into(),
            ConfigRegola { dove: Some("niente".into()), suono: Some(true), focus: Some(true), ..ConfigRegola::default() },
        );
        let r = Regole::da_config(&c);
        assert_eq!(r.regola(ClaudeErrore).dove, Dove::Niente);
        assert_eq!(riassunto(ClaudeErrore, &r.regola(ClaudeErrore), true), "Niente");
        assert_eq!(riassunto(ClaudeErrore, &r.regola(ClaudeErrore), false), "Niente");
    }

    /// H2-1, H2-3: dalle Impostazioni si cambia solo ciò che la riga offre, con un indice in
    /// elenco; tutto il resto si ignora e le regole restano identiche.
    #[test]
    fn cambia_solo_le_scelte_offerte() {
        use TipoAvviso::*;
        let di_serie = Regole::default();
        let mut r = di_serie.clone();
        // «Dove» per indice fra le scelte del tipo: per Focus finito l'indice 1 è «Niente».
        assert!(r.cambia(ClaudeAspetta, "dove", 2, true));
        assert_eq!(r.regola(ClaudeAspetta).dove, Dove::Windows);
        assert!(r.cambia(FocusFinito, "dove", 1, true));
        assert_eq!(r.regola(FocusFinito).dove, Dove::Niente);
        assert!(r.cambia(ClaudeErrore, "durata", 0, true));
        assert_eq!(r.regola(ClaudeErrore).per, DurataLarga::S5);
        assert!(r.cambia(ClaudeErrore, "suono", 1, true) && r.regola(ClaudeErrore).suono);
        assert!(r.cambia(ClaudeErrore, "focus", 1, true) && r.regola(ClaudeErrore).focus);
        assert!(r.cambia(ClaudeErrore, "testo", 1, true));
        assert_eq!(r.regola(ClaudeErrore).testo, Testo::Fonte);
        assert!(r.cambia(Permesso, "suono", 1, true) && r.regola(Permesso).suono, "il suono del permesso si sceglie");
        assert!(r.cambia(Permesso, "testo", 1, true));
        // Una scelta uguale non è un cambio.
        assert!(!r.cambia(ClaudeErrore, "testo", 1, true));
        // Ciò che la riga non offre.
        let prima = r.clone();
        let rifiutate: [(TipoAvviso, &str, i32); 16] = [
            (Permesso, "dove", 0),
            (Permesso, "dove", 3),
            (Permesso, "durata", 0),
            (Permesso, "focus", 0),
            (FocusFinito, "focus", 0),
            (FocusFinito, "durata", 0),
            (FocusFinito, "dove", 2),
            (ClaudeFinito, "durata", 0),
            (DocumentiRevisione, "dove", 0),
            (ClaudeAspetta, "colore", 0),
            (ClaudeAspetta, "dove", 5),
            (ClaudeAspetta, "dove", -1),
            (ClaudeAspetta, "durata", 4),
            (ClaudeAspetta, "suono", 2),
            (ClaudeAspetta, "testo", 9),
            (Cuffie, "dove", 0),
        ];
        for (t, campo, indice) in rifiutate {
            let windows = t != Cuffie;
            assert!(!r.cambia(t, campo, indice, windows), "{t:?} {campo} {indice}");
            assert_eq!(r, prima, "{t:?} {campo} {indice}");
        }
        // Fuori da Windows il suono non si sceglie.
        assert!(!r.cambia(ClaudeAspetta, "suono", 1, false));
        assert_eq!(r, prima);
        assert_ne!(r, di_serie);
    }

    #[test]
    fn ammessi_passa_per_tipo_e_per_fatto() {
        let nessuno = Ammessi::default();
        assert!(!nessuno.passa(Some(TipoAvviso::ClaudeAspetta)) && !nessuno.passa(None));
        assert!(!nessuno.passa_fatto("focus") && !nessuno.passa_fatto("agenti"));
        let focus = Ammessi::del_focus();
        assert_eq!(focus.attivita, Some("focus"));
        assert_eq!(focus.tipi, [TipoAvviso::FocusFinito]);
        assert!(focus.passa(Some(TipoAvviso::FocusFinito)));
        assert!(!focus.passa(Some(TipoAvviso::ClaudeFinito)) && !focus.passa(None));
        assert!(focus.passa_fatto("focus"));
        assert!(!focus.passa_fatto("agenti"), "il fatto di Claude è un altro tipo");
        assert!(!focus.passa_fatto("musica"), "un modulo senza tipo non passa");
    }
}
