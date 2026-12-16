//! Il guardiano del Focus (G3, spec §8.1): una **pausa gentile**, mai un blocco vero. Tutto puro:
//! le liste, la corrispondenza fra la finestra davanti e un sito o un'app, lo stato del velo
//! («Torna indietro», «Apri comunque» dopo il respiro, chiusura senza scelta), l'anti-ripetizione
//! di 2,5 s e i conteggi del giorno. Gli effetti (velo, riduzione a icona) li fa il ponte (G3.3).
//!
//! Titolo ed eseguibile della finestra vivono **solo in memoria** (T10): nessuna voce qui si salva,
//! e `Finestra` non li mostra nemmeno in `Debug`.

use casa_core::config::{ConfigGuardiano, ConfigOggi};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub use super::focus::{Sito, SITI};

/// Non si richiede la stessa voce prima di 2,5 s dall'ultima richiesta (`Apri`) di quella voce
/// (C18): la finestra sfarfalla mentre si apre.
pub const NON_RICHIEDERE: Duration = Duration::from_millis(2500);
/// Un velo senza scelta si chiude da solo dopo 120 s, senza contare nulla (D18, T1).
pub const VELO_MASSIMO: Duration = Duration::from_secs(120);
/// I secondi del respiro ammessi.
pub const RESPIRI: [u32; 3] = [3, 5, 10];
/// I minuti di «Apri comunque» ammessi.
pub const PERMESSI_MIN: [u32; 3] = [5, 15, 30];

/// La finestra davanti, come la legge `sistema::primo_piano` (G3.2). Solo in memoria.
#[derive(Clone, PartialEq, Eq)]
pub struct Finestra {
    pub hwnd: isize,
    pub pid: u32,
    pub exe: String,
    pub titolo: String,
}

/// Il `Debug` non mostra titolo né eseguibile (T10): un messaggio di errore o un `eprintln!` non
/// li porta mai fuori dalla memoria.
impl std::fmt::Debug for Finestra {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Finestra").field("hwnd", &self.hwnd).field("pid", &self.pid).finish_non_exhaustive()
    }
}

/// Ciò che ha fatto scattare il guardiano: un sito o un'app della lista («youtube»/«YouTube») o
/// una parola dell'utente («parola:serie»/«Serie»). Il nome è quello che il velo mostra (T5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voce {
    pub id: String,
    pub nome: String,
}

/// Che cosa fare della finestra appena arrivata davanti.
#[derive(Debug, Clone, PartialEq)]
pub enum Decisione {
    Niente,
    Apri { voce: Voce, finestra: Finestra },
}

/// Che cosa contare nei conteggi del giorno (D20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conteggio {
    Fermata,
    Indietro,
    Comunque,
}

/// I programmi dei browser (D19), senza cartella né «.exe», in minuscolo.
const BROWSER: [&str; 14] = [
    "chrome", "msedge", "firefox", "brave", "opera", "opera_gx", "vivaldi", "arc", "librewolf", "waterfox", "thorium",
    "floorp", "zen", "iexplore",
];

/// Il nome che i browser scrivono in coda al titolo della scheda, dopo uno dei `SEPARATORI`.
/// Edge scrive «Microsoft​ Edge» con uno spazio a larghezza zero (U+200B) in mezzo.
const NOMI_BROWSER: [&str; 16] = [
    "Google Chrome",
    "Microsoft Edge",
    "Microsoft\u{200b} Edge",
    "Mozilla Firefox",
    "Firefox",
    "Brave",
    "Opera",
    "Vivaldi",
    "Arc",
    "LibreWolf",
    "Waterfox",
    "Thorium",
    "Floorp",
    "Zen Browser",
    "Zen",
    "Internet Explorer",
];
const SEPARATORI: [&str; 3] = [" - ", " — ", " – "];

/// Le sole voci della lista che si riconoscono anche dal programma (D19).
const APP: [&str; 2] = ["netflix", "discord"];

/// Le parole proprie: al più 20, di almeno 2 caratteri, su al più 300 caratteri in tutto (D21).
pub const PAROLE_MAX: usize = 20;
pub const PAROLA_MIN: usize = 2;
pub const CARATTERI_MAX: usize = 300;

/// Il nome del programma senza cartella né «.exe», in minuscolo.
fn programma(exe: &str) -> String {
    let nome = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    match nome.strip_suffix(".exe") {
        Some(senza) => senza.to_owned(),
        None => nome,
    }
}

/// Il programma è un browser della lista (D19).
pub fn e_browser(exe: &str) -> bool {
    BROWSER.contains(&programma(exe).as_str())
}

/// `testo` comincia col nome `nome` (maiuscole a parte) seguito dalla fine o da uno spazio.
fn inizia_col_nome(testo: &str, nome: &str) -> bool {
    testo.get(..nome.len()).is_some_and(|testa| testa.eq_ignore_ascii_case(nome))
        && testo.get(nome.len()..).is_some_and(|resto| resto.is_empty() || resto.starts_with(' '))
}

/// `testo` finisce col nome `nome` (maiuscole a parte) preceduto dall'inizio o da uno spazio.
fn finisce_col_nome(testo: &str, nome: &str) -> bool {
    let Some(i) = testo.len().checked_sub(nome.len()) else { return false };
    match (testo.get(..i), testo.get(i..)) {
        (Some(prima), Some(coda)) => coda.eq_ignore_ascii_case(nome) && (prima.is_empty() || prima.ends_with(' ')),
        _ => false,
    }
}

/// Il titolo senza il nome del browser in coda (« - Google Chrome», « — Mozilla Firefox»…). Si
/// taglia all'**ultimo** separatore dopo il quale il resto del titolo comincia o finisce con un nome
/// di browser: così si toglie anche ciò che sta in mezzo («Mozilla Firefox Private Browsing»,
/// «Navigazione anonima di Mozilla Firefox»). Il profilo di Edge («- Personale -») e «e altre N
/// pagine» restano, perché non si distinguono da un titolo con un trattino: li regge la regola di X.
/// Un titolo fatto del solo nome del browser (la scheda nuova) diventa vuoto. Indici e confronti
/// sempre sul titolo **originale** (mai su una copia in minuscolo, che può avere un'altra
/// lunghezza: T6), solo su confini di carattere.
pub fn titolo_senza_browser(titolo: &str) -> &str {
    let t = titolo.trim_end();
    if NOMI_BROWSER.iter().any(|n| t.eq_ignore_ascii_case(n)) {
        return "";
    }
    let mut tagli: Vec<(usize, usize)> =
        SEPARATORI.iter().flat_map(|sep| t.match_indices(sep).map(|(i, s)| (i, s.len()))).collect();
    tagli.sort_unstable_by_key(|&(i, _)| std::cmp::Reverse(i));
    for (i, lungo) in tagli {
        let resto = &t[i + lungo..];
        if NOMI_BROWSER.iter().any(|n| inizia_col_nome(resto, n) || finisce_col_nome(resto, n)) {
            return t[..i].trim_end();
        }
    }
    t
}

/// `id` compare in `testo` come parola intera: prima e dopo, l'inizio, la fine o un carattere che
/// non è una lettera né una cifra (Unicode). «redditi» non è Reddit, «discordia» non è Discord;
/// «reddit.com», «r/italy - reddit» e «(3) youtube» sì.
fn parola_intera(testo: &str, id: &str) -> bool {
    testo.match_indices(id).any(|(i, _)| {
        let prima = testo[..i].chars().next_back();
        let dopo = testo[i + id.len()..].chars().next();
        !prima.is_some_and(char::is_alphanumeric) && !dopo.is_some_and(char::is_alphanumeric)
    })
}

/// « / x» alla fine del titolo, o seguito da un separatore o da « e altre »/« and » (Edge con più
/// schede o col profilo: «Home / X e altre 2 pagine - Personale»).
fn x_in_coda(titolo: &str) -> bool {
    titolo.match_indices(" / x").any(|(i, m)| {
        let resto = &titolo[i + m.len()..];
        resto.is_empty()
            || SEPARATORI.iter().any(|s| resto.starts_with(s))
            || resto.starts_with(" e altre ")
            || resto.starts_with(" and ")
    })
}

/// Un sito della lista nel titolo (già senza browser, in minuscolo), a parola intera. X solo da
/// « / X» in coda o da «twitter» (D19), perché «x» compare ovunque.
fn sito_nel_titolo(s: &Sito, titolo: &str) -> bool {
    if s.id == "x" {
        x_in_coda(titolo) || parola_intera(titolo, "twitter")
    } else {
        parola_intera(titolo, s.id)
    }
}

fn voce_sito(s: &Sito) -> Voce {
    Voce { id: s.id.to_owned(), nome: s.nome.to_owned() }
}

/// La voce di una parola: id «parola:serie», nome con l'iniziale maiuscola («Serie»).
fn voce_parola(p: &str) -> Voce {
    let mut c = p.chars();
    let nome = c.next().map(|prima| prima.to_uppercase().chain(c).collect()).unwrap_or_default();
    Voce { id: format!("parola:{p}"), nome }
}

/// La voce che la finestra fa scattare, se c'è. Un **sito** conta solo dentro un browser, dal
/// titolo senza il nome del browser; un'**app** (Netflix, Discord) dal programma. Le parole
/// dell'utente cercano nel titolo dentro un browser e nel programma fuori (spec §8.1): mai nel
/// programma del browser, o una parola come «edge» fermerebbe ogni finestra di Edge. La lista viene
/// prima delle parole. `siti` sono gli id accesi; `parole` sono già normalizzate da `parole()`
/// (minuscole, senza spazi ai lati): qui non si rifanno a ogni evento. Le parole cercano per
/// sottostringa (scelta dell'utente, da dire nell'aiuto di G3.5), i siti a parola intera.
pub fn corrisponde(f: &Finestra, siti: &[&str], parole: &[String]) -> Option<Voce> {
    let accesi = || SITI.iter().filter(|s| siti.contains(&s.id));
    let mut parole = parole.iter().map(String::as_str).filter(|p| !p.is_empty());
    if e_browser(&f.exe) {
        let titolo = titolo_senza_browser(&f.titolo).to_lowercase();
        if let Some(s) = accesi().find(|s| sito_nel_titolo(s, &titolo)) {
            return Some(voce_sito(s));
        }
        parole.find(|p| titolo.contains(p)).map(voce_parola)
    } else {
        let prog = programma(&f.exe);
        if let Some(s) = accesi().find(|s| APP.contains(&s.id) && prog.starts_with(s.id)) {
            return Some(voce_sito(s));
        }
        parole.find(|p| prog.contains(p)).map(voce_parola)
    }
}

/// Le parole proprie dal testo dell'utente (separate da virgola), in minuscolo e senza doppioni,
/// e se qualcuna è stata ignorata (troppo corta, senza lettere né cifre, oltre la ventesima, oltre
/// i 300 caratteri: D21). Oltre i 300 caratteri la parola tagliata a metà si scarta: il suo
/// moncone non diventa una parola che l'utente non ha mai scritto.
pub fn parole(testo: &str) -> (Vec<String>, bool) {
    let (testo, tagliato) = entro_il_limite(testo);
    let mut ignorate = tagliato;
    let mut fuori: Vec<String> = Vec::new();
    for pezzo in testo.split(',') {
        let p = pezzo.trim().to_lowercase();
        if p.is_empty() || fuori.contains(&p) {
            continue;
        }
        let valida = p.chars().count() >= PAROLA_MIN && p.chars().any(char::is_alphanumeric);
        if !valida || fuori.len() == PAROLE_MAX {
            ignorate = true;
            continue;
        }
        fuori.push(p);
    }
    (fuori, ignorate)
}

/// Il testo dell'utente entro `CARATTERI_MAX` caratteri, e se è stato tagliato. Tagliato a metà di
/// una parola, la parola si scarta fino alla virgola prima: il suo moncone non diventa una parola
/// che l'utente non ha mai scritto (M2 di G3.1). Una sola regola per `parole()` e per ciò che le
/// Impostazioni salvano (`parole_da_salvare`).
fn entro_il_limite(testo: &str) -> (String, bool) {
    // Il primo carattere oltre il limite: `None` se il testo ci sta tutto.
    let dopo = testo.chars().nth(CARATTERI_MAX);
    let mut dentro: String = testo.chars().take(CARATTERI_MAX).collect();
    if dopo.is_some_and(|c| c != ',' && !c.is_whitespace()) {
        dentro.truncate(dentro.rfind(',').unwrap_or(0));
    }
    (dentro, dopo.is_some())
}

/// Le parole come le Impostazioni le salvano (G3.5, D21): il testo dell'utente così com'è, ma
/// entro 300 caratteri e senza il moncone dell'ultima parola tagliata; spazi e virgole in fondo
/// tolti. Rileggendole, `parole()` dà le stesse parole del testo originale.
pub fn parole_da_salvare(testo: &str) -> String {
    let (dentro, _) = entro_il_limite(testo);
    dentro.trim_end_matches(|c: char| c == ',' || c.is_whitespace()).to_owned()
}

/// Il respiro in secondi riportato fra quelli ammessi (`RESPIRI`): fuori → 5 (C17, T11).
pub fn respiro_nei_limiti(secondi: u32) -> u32 {
    if RESPIRI.contains(&secondi) { secondi } else { RIPIEGO }
}

/// I minuti di «Apri comunque» riportati fra quelli ammessi (`PERMESSI_MIN`): fuori → 5 (C17, T11).
pub fn permesso_nei_limiti(minuti: u32) -> u32 {
    if PERMESSI_MIN.contains(&minuti) { minuti } else { RIPIEGO }
}

/// Lo stato del guardiano: se guarda, che cosa, e il velo aperto.
pub struct Guardiano {
    acceso_sempre: bool,
    acceso_focus: bool,
    modulo: bool,
    siti: Vec<&'static str>,
    parole: Vec<String>,
    respiro: Duration,
    permesso: Duration,
    /// Il velo aperto (C23, M2: le Impostazioni cambiate a velo aperto non spostano «Apri comunque»
    /// né i minuti che il velo dice).
    aperta: Option<Aperta>,
    chiesto: HashMap<String, Instant>,
    permessi: HashMap<String, Instant>,
}

/// Il velo aperto: la voce, la finestra, l'istante dell'apertura, e il respiro e i minuti di «Apri
/// comunque» fissati in quell'istante.
struct Aperta {
    voce: Voce,
    finestra: Finestra,
    dal: Instant,
    respiro: Duration,
    permesso: Duration,
}

/// Il valore di serie del respiro e dei minuti di «Apri comunque» quando la configurazione ne ha
/// uno fuori da quelli ammessi (C17, T11).
const RIPIEGO: u32 = 5;

impl Guardiano {
    /// Dalla configurazione, coi limiti (C17): respiro fuori da `RESPIRI` e minuti fuori da
    /// `PERMESSI_MIN` → 5; `siti: None` = tutti, gli id sconosciuti si ignorano; le parole come
    /// `parole()`. Il modulo vale acceso, il Focus spento: li dice il ponte.
    pub fn da_config(c: &ConfigGuardiano) -> Guardiano {
        let siti = super::focus::siti_accesi(c.siti.as_deref()).map(|s| s.id).collect();
        let respiro = respiro_nei_limiti(c.respiro);
        let permesso = permesso_nei_limiti(c.permesso_min);
        Guardiano {
            acceso_sempre: c.sempre,
            acceso_focus: false,
            modulo: true,
            siti,
            parole: parole(&c.parole).0,
            respiro: Duration::from_secs(u64::from(respiro)),
            permesso: Duration::from_secs(u64::from(permesso) * 60),
            aperta: None,
            chiesto: HashMap::new(),
            permessi: HashMap::new(),
        }
    }

    /// C23: le Impostazioni cambiate (G3.5). Si aggiornano sul posto «sempre», liste e durate, coi
    /// limiti di `da_config`; il modulo, il Focus, il velo aperto (col suo respiro), i «comunque» in
    /// corso e le attese restano (ricostruire con `da_config` li perderebbe).
    pub fn aggiorna_da_config(&mut self, c: &ConfigGuardiano) {
        let nuovo = Guardiano::da_config(c);
        self.acceso_sempre = nuovo.acceso_sempre;
        self.siti = nuovo.siti;
        self.parole = nuovo.parole;
        self.respiro = nuovo.respiro;
        self.permesso = nuovo.permesso;
    }

    /// I secondi del respiro di un velo nuovo.
    pub fn respiro(&self) -> Duration {
        self.respiro
    }

    /// Quanto vale «Apri comunque» per un velo nuovo.
    pub fn permesso(&self) -> Duration {
        self.permesso
    }

    /// C'è un velo aperto.
    pub fn velo_aperto(&self) -> bool {
        self.aperta.is_some()
    }

    /// Guarda solo col Focus acceso in MODULI, e o «sempre» o una modalità con «Blocca» (D22, C16).
    pub fn acceso(&self) -> bool {
        self.modulo && (self.acceso_sempre || self.acceso_focus)
    }

    /// Una modalità con «Blocca» è partita (vero) o finita (falso).
    pub fn imposta_focus(&mut self, acceso: bool) {
        self.acceso_focus = acceso;
    }

    /// Il Focus acceso o spento in Impostazioni › Isola › MODULI (C16).
    pub fn imposta_modulo(&mut self, attivo: bool) {
        self.modulo = attivo;
    }

    /// La finestra `f` è arrivata davanti (o ha cambiato titolo). `Apri` solo se il guardiano è
    /// acceso, nessun permesso bloccante aspetta, nessun velo è già aperto (T1), la finestra
    /// corrisponde, la voce non ha un «apri comunque» in corso e non è stata richiesta negli ultimi
    /// 2,5 s (C18, T12). Solo un `Apri` segna la richiesta: un `Niente` non sposta l'attesa.
    pub fn davanti(&mut self, f: Finestra, bloccante: bool, ora: Instant) -> Decisione {
        if !self.acceso() || bloccante || self.aperta.is_some() {
            return Decisione::Niente;
        }
        let Some(voce) = corrisponde(&f, &self.siti, &self.parole) else { return Decisione::Niente };
        if self.permessi.get(&voce.id).is_some_and(|&fine| ora <= fine) {
            return Decisione::Niente;
        }
        if self.chiesto.get(&voce.id).is_some_and(|&t| ora.saturating_duration_since(t) < NON_RICHIEDERE) {
            return Decisione::Niente;
        }
        self.permessi.retain(|_, fine| ora <= *fine);
        self.chiesto.insert(voce.id.clone(), ora);
        self.aperta = Some(Aperta { voce: voce.clone(), finestra: f.clone(), dal: ora, respiro: self.respiro, permesso: self.permesso });
        Decisione::Apri { voce, finestra: f }
    }

    /// «Torna indietro»: chiude il velo e dà la finestra da ridurre a icona (D23 la controlla).
    pub fn indietro(&mut self) -> Option<Finestra> {
        self.aperta.take().map(|a| a.finestra)
    }

    /// «Apri comunque»: vale solo a respiro finito; chiude il velo e lascia stare quella voce per i
    /// minuti scelti (solo in memoria: il riavvio lo dimentica, D19). Prima del respiro non fa nulla
    /// e il velo resta aperto.
    pub fn comunque(&mut self, ora: Instant) -> bool {
        if !self.respiro_finito(ora) {
            return false;
        }
        let Some(a) = self.aperta.take() else { return false };
        self.permessi.insert(a.voce.id, ora.checked_add(a.permesso).unwrap_or(ora));
        true
    }

    /// Chiude il velo senza scelta (permesso bloccante, `VELO_MASSIMO`): la voce si può richiedere
    /// subito, la prossima volta che la finestra torna davanti.
    pub fn chiudi_senza_scelta(&mut self) {
        if let Some(a) = self.aperta.take() {
            self.chiesto.remove(&a.voce.id);
        }
    }

    /// Il velo deciso non è nato (fondo o card non creati: M2 della revisione finale): niente velo
    /// aperto, ma la richiesta resta segnata, così la stessa voce non si riprova a ogni evento
    /// prima di `NON_RICHIEDERE` (un velo che fallisce non lampeggia di continuo).
    pub fn annulla_apertura(&mut self) {
        self.aperta = None;
    }

    /// Il respiro del velo aperto è finito («Apri comunque» abilitato). Senza velo: falso.
    pub fn respiro_finito(&self, ora: Instant) -> bool {
        self.aperta.as_ref().is_some_and(|a| ora.saturating_duration_since(a.dal) >= a.respiro)
    }

    /// Fra quanto il ponte deve richiamare: la fine del respiro (quello con cui il velo si è
    /// aperto), poi `VELO_MASSIMO` dall'apertura. Senza velo nessuna sveglia.
    pub fn scadenza(&self, ora: Instant) -> Option<Duration> {
        self.aperta.as_ref().map(|a| {
            let passato = ora.saturating_duration_since(a.dal);
            if passato < a.respiro {
                a.respiro - passato
            } else {
                VELO_MASSIMO.saturating_sub(passato)
            }
        })
    }
}

/// Conta una fermata, un «Torna indietro» o un «Apri comunque» del giorno `data` (locale,
/// «AAAA-MM-GG»): un giorno nuovo azzera i conteggi prima di contare (D20).
pub fn conta(oggi: &mut ConfigOggi, data: &str, cosa: Conteggio) {
    if oggi.data != data {
        // Giorno nuovo: ripartono anche le chiavi sconosciute (`extra`). Sono conteggi del giorno
        // di una versione più nuova, e valgono solo per quel giorno, come gli altri.
        *oggi = ConfigOggi { data: data.to_owned(), ..ConfigOggi::default() };
    }
    let n = match cosa {
        Conteggio::Fermata => &mut oggi.fermate,
        Conteggio::Indietro => &mut oggi.indietro,
        Conteggio::Comunque => &mut oggi.comunque,
    };
    *n = n.saturating_add(1);
}

/// I conteggi (fermate, indietro, comunque) del giorno `data`: di un altro giorno valgono zero.
pub fn conteggi_di(oggi: &ConfigOggi, data: &str) -> (u32, u32, u32) {
    if oggi.data == data {
        (oggi.fermate, oggi.indietro, oggi.comunque)
    } else {
        (0, 0, 0)
    }
}

/// Il numero più grande che la riga dei conteggi mostra.
const MOSTRATI_MAX: u32 = 9999;

/// La riga in fondo al dettaglio del Focus (D20): «Oggi: 3 fermate · 2 volte indietro», con
/// « · 1 aperta comunque» solo se ce n'è; nessuna riga senza fermate.
pub fn riga_conteggi(fermate: u32, indietro: u32, comunque: u32) -> Option<String> {
    if fermate == 0 {
        return None;
    }
    // Un file manomesso non allunga la riga oltre il piede del dettaglio (T11).
    let (fermate, indietro, comunque) = (fermate.min(MOSTRATI_MAX), indietro.min(MOSTRATI_MAX), comunque.min(MOSTRATI_MAX));
    let fermata = if fermate == 1 { "fermata" } else { "fermate" };
    let volta = if indietro == 1 { "volta" } else { "volte" };
    let mut riga = format!("Oggi: {fermate} {fermata} · {indietro} {volta} indietro");
    if comunque > 0 {
        let aperta = if comunque == 1 { "aperta" } else { "aperte" };
        riga.push_str(&format!(" · {comunque} {aperta} comunque"));
    }
    Some(riga)
}

#[cfg(test)]
mod test {
    use super::*;
    use casa_core::config::Extra;

    fn fin(exe: &str, titolo: &str) -> Finestra {
        Finestra { hwnd: 10, pid: 20, exe: exe.into(), titolo: titolo.into() }
    }

    fn tutti() -> Vec<&'static str> {
        SITI.iter().map(|s| s.id).collect()
    }

    fn voce(id: &str, nome: &str) -> Option<Voce> {
        Some(Voce { id: id.into(), nome: nome.into() })
    }

    fn acceso() -> Guardiano {
        Guardiano::da_config(&ConfigGuardiano { sempre: true, ..Default::default() })
    }

    fn youtube() -> Finestra {
        fin("chrome.exe", "YouTube - Google Chrome")
    }

    fn apre(d: &Decisione) -> bool {
        matches!(d, Decisione::Apri { .. })
    }

    /// T10 (M4 della revisione finale di G3): il `Debug` di `Finestra` (anche col `{:#?}` e dentro
    /// una `Decisione`) non porta fuori titolo né eseguibile; hwnd e pid sì.
    #[test]
    fn debug_senza_titolo_ne_eseguibile() {
        let f = Finestra { hwnd: 4242, pid: 77, exe: r"C:\Segreta\browsersegreto.exe".into(), titolo: "Titolo riservatissimo".into() };
        let d = Decisione::Apri { voce: Voce { id: "youtube".into(), nome: "YouTube".into() }, finestra: f.clone() };
        for testo in [format!("{f:?}"), format!("{f:#?}"), format!("{d:?}")] {
            for vietato in ["riservatissimo", "Titolo", "browsersegreto", "Segreta", ".exe"] {
                assert!(!testo.contains(vietato), "{vietato} in {testo}");
            }
            assert!(testo.contains("4242") && testo.contains("77"), "hwnd e pid restano: {testo}");
        }
    }

    /// M2 della revisione finale di G3: un velo che non è nato si annulla senza perdere
    /// l'anti-ripetizione (a differenza di `chiudi_senza_scelta`): la stessa voce non si richiede
    /// prima di `NON_RICHIEDERE` dalla richiesta, dopo sì.
    #[test]
    fn apertura_annullata_tiene_l_attesa() {
        let mut g = acceso();
        let t = Instant::now();
        assert!(apre(&g.davanti(youtube(), false, t)));
        g.annulla_apertura();
        assert!(!g.velo_aperto());
        assert_eq!(g.scadenza(t), None, "nessuna sveglia");
        assert!(!apre(&g.davanti(youtube(), false, t + Duration::from_secs(1))), "entro 2,5 s non si riprova");
        assert!(apre(&g.davanti(youtube(), false, t + NON_RICHIEDERE)));
        // Senza velo aperto non fa nulla.
        g.annulla_apertura();
        g.annulla_apertura();
        assert!(!g.velo_aperto());
    }

    #[test]
    fn sito_solo_nel_browser() {
        let siti = tutti();
        assert_eq!(corrisponde(&youtube(), &siti, &[]), voce("youtube", "YouTube"));
        assert_eq!(corrisponde(&fin("notepad.exe", "youtube.txt - Blocco note"), &siti, &[]), None);
        // Un sito spento non scatta.
        assert_eq!(corrisponde(&youtube(), &["reddit"], &[]), None);
        // Titoli non ASCII (T6: il titolo è dato non fidato): nessun panico, e il confronto in
        // minuscolo regge le lettere che cambiano lunghezza.
        assert_eq!(corrisponde(&fin("chrome.exe", "İstanbul ✓ YouTube — straße - Google Chrome"), &siti, &[]), voce("youtube", "YouTube"));
        assert_eq!(corrisponde(&fin("chrome.exe", "Ünïcødé ✓ — straße - Google Chrome"), &siti, &[]), None);
        assert_eq!(titolo_senza_browser("İİİ - Google Chrome"), "İİİ");
        assert_eq!(titolo_senza_browser("é"), "é");
        assert_eq!(titolo_senza_browser(""), "");
        // Il programma col percorso e in maiuscolo è lo stesso browser.
        assert!(e_browser("C:\\Program Files\\Google\\Chrome\\Application\\CHROME.EXE"));
        assert!(e_browser("opera_gx.exe") && e_browser("msedge") && e_browser("zen.exe"));
        assert!(!e_browser("notepad.exe") && !e_browser("") && !e_browser("chromium-updater.exe"));
    }

    #[test]
    fn app_dal_programma() {
        let siti = tutti();
        assert_eq!(corrisponde(&fin("Discord.exe", "#generale | Amici"), &siti, &[]), voce("discord", "Discord"));
        assert_eq!(corrisponde(&fin("netflix.exe", ""), &siti, &[]), voce("netflix", "Netflix"));
        assert_eq!(corrisponde(&fin("C:\\Users\\a\\AppData\\Local\\Discord\\app-1.0\\Discord.exe", "x"), &siti, &[]), voce("discord", "Discord"));
        // Le altre app della lista non si riconoscono dal programma (D19): solo dal browser.
        assert_eq!(corrisponde(&fin("youtube.exe", "YouTube"), &siti, &[]), None);
        // L'app spenta non scatta.
        assert_eq!(corrisponde(&fin("Discord.exe", "x"), &["youtube"], &[]), None);
    }

    #[test]
    fn x_solo_dal_suffisso() {
        let siti = tutti();
        let x = voce("x", "X");
        assert_eq!(corrisponde(&fin("msedge.exe", "Home / X - Microsoft Edge"), &siti, &[]), x);
        // Edge scrive «Microsoft​ Edge» con uno spazio a larghezza zero.
        assert_eq!(corrisponde(&fin("msedge.exe", "(3) Home / X - Microsoft\u{200b} Edge"), &siti, &[]), x);
        assert_eq!(corrisponde(&fin("msedge.exe", "Xbox - Microsoft Edge"), &siti, &[]), None);
        assert_eq!(corrisponde(&fin("chrome.exe", "Max / Xavier - Google Chrome"), &siti, &[]), None);
        assert_eq!(corrisponde(&fin("chrome.exe", "Che cosa dice Twitter oggi - Google Chrome"), &siti, &[]), x);
        // Giro 1, I1: testo fra il titolo e il nome del browser (profilo di Edge, più schede,
        // finestra privata di Firefox).
        for titolo in [
            "Home / X - Personale - Microsoft\u{200b} Edge",
            "Home / X e altre 2 pagine - Personale - Microsoft\u{200b} Edge",
            "Home / X and 2 more pages - Work - Microsoft Edge",
            "Home / X — Mozilla Firefox Private Browsing",
            "Home / X — Navigazione anonima di Mozilla Firefox",
        ] {
            let exe = if titolo.contains("Firefox") { "firefox.exe" } else { "msedge.exe" };
            assert_eq!(corrisponde(&fin(exe, titolo), &siti, &[]), x, "{titolo}");
        }
        assert_eq!(corrisponde(&fin("msedge.exe", "Xbox e altre 2 pagine - Personale - Microsoft Edge"), &siti, &[]), None);
        assert_eq!(corrisponde(&fin("msedge.exe", "Home / Xenia - Microsoft Edge"), &siti, &[]), None);
    }

    /// Giro 1, I2: i siti si cercano a parola intera (confine Unicode), non come sottostringa.
    #[test]
    fn sito_a_parola_intera() {
        let siti = tutti();
        for titolo in [
            "Modello Redditi PF 2026 - Agenzia delle Entrate - Google Chrome",
            "Reddito di cittadinanza - INPS - Google Chrome",
            "La discordia nella maggioranza - Corriere - Microsoft Edge",
            "Discordanza dei dati - Google Chrome",
            "Netflixiani è redditizio - Google Chrome",
            "àyoutubeè - Google Chrome",
        ] {
            assert_eq!(corrisponde(&fin("chrome.exe", titolo), &siti, &[]), None, "{titolo}");
        }
        for (titolo, id, nome) in [
            ("Reddit - Dive into anything - Google Chrome", "reddit", "Reddit"),
            ("r/italy - Reddit - Google Chrome", "reddit", "Reddit"),
            ("reddit.com - Google Chrome", "reddit", "Reddit"),
            ("(3) YouTube - Google Chrome", "youtube", "YouTube"),
            ("#generale | Amici - Discord - Google Chrome", "discord", "Discord"),
            ("Chi segue @isola su Twitter? - Google Chrome", "x", "X"),
        ] {
            assert_eq!(corrisponde(&fin("chrome.exe", titolo), &siti, &[]), voce(id, nome), "{titolo}");
        }
        assert_eq!(corrisponde(&fin("chrome.exe", "Twitterati - Google Chrome"), &siti, &[]), None);
    }

    #[test]
    fn nome_del_browser_tolto() {
        assert_eq!(titolo_senza_browser("Reddit — Mozilla Firefox"), "Reddit");
        assert_eq!(titolo_senza_browser("YouTube - Google Chrome"), "YouTube");
        assert_eq!(titolo_senza_browser("Home / X - Microsoft\u{200b} Edge"), "Home / X");
        assert_eq!(titolo_senza_browser("Nota senza browser"), "Nota senza browser");
        let siti = tutti();
        assert_eq!(corrisponde(&fin("firefox.exe", "Reddit — Mozilla Firefox"), &siti, &[]), voce("reddit", "Reddit"));
        // Una parola che si chiama come il browser non scatta dal suffisso.
        let firefox = vec!["firefox".to_owned()];
        assert_eq!(corrisponde(&fin("firefox.exe", "Notizie — Mozilla Firefox"), &siti, &firefox), None);
        let chrome = vec!["chrome".to_owned()];
        assert_eq!(corrisponde(&fin("chrome.exe", "Notizie - Google Chrome"), &siti, &chrome), None);
        // …e nemmeno dal programma del browser: nel browser le parole guardano solo il titolo.
        let edge = vec!["msedge".to_owned()];
        assert_eq!(corrisponde(&fin("msedge.exe", "Notizie - Microsoft Edge"), &siti, &edge), None);
        // Giro 1: il trattino medio, la finestra privata, il nome da solo (M3), Opera GX.
        assert_eq!(titolo_senza_browser("Reddit – Brave"), "Reddit");
        assert_eq!(titolo_senza_browser("Reddit — Mozilla Firefox Private Browsing"), "Reddit");
        assert_eq!(titolo_senza_browser("Reddit — Navigazione anonima di Mozilla Firefox"), "Reddit");
        assert_eq!(titolo_senza_browser("Reddit - Opera GX"), "Reddit");
        assert_eq!(titolo_senza_browser("Mozilla Firefox"), "");
        assert_eq!(titolo_senza_browser("Google Chrome "), "");
        // Si toglie solo l'ultimo nome di browser: il titolo che ne parla resta.
        assert_eq!(titolo_senza_browser("Firefox e Chrome a confronto - Google Chrome"), "Firefox e Chrome a confronto");
        let mozilla = vec!["mozilla".to_owned()];
        assert_eq!(corrisponde(&fin("firefox.exe", "Mozilla Firefox"), &siti, &mozilla), None, "scheda nuova");
    }

    /// G3.5, D21: le Impostazioni salvano il testo com'è, entro 300 caratteri e senza il moncone
    /// dell'ultima parola: riletto, `parole()` dà le stesse parole dell'originale (M2 di G3.1).
    #[test]
    fn parole_salvate_entro_il_limite() {
        assert_eq!(parole_da_salvare("Serie, TV"), "Serie, TV", "com'è scritto");
        assert_eq!(parole_da_salvare("serie, tv, "), "serie, tv");
        for originale in [
            format!("{}, discorsi", "a".repeat(295)),
            format!("serie, {}", "é".repeat(301)),
            format!("{}, tv,zz", "b".repeat(296)),
            format!("{}, tv", "b".repeat(296)),
            (1..=80).map(|n| format!("p{n}")).collect::<Vec<_>>().join(", "),
        ] {
            let salvato = parole_da_salvare(&originale);
            assert!(salvato.chars().count() <= CARATTERI_MAX, "{} caratteri", salvato.chars().count());
            assert_eq!(parole(&salvato).0, parole(&originale).0, "stesse parole");
        }
        assert_eq!(parole_da_salvare(&format!("{}, discorsi", "a".repeat(295))), "a".repeat(295));
        // Respiro e minuti nei limiti (C17, T11).
        assert_eq!(RESPIRI.map(respiro_nei_limiti), RESPIRI);
        assert_eq!((respiro_nei_limiti(0), respiro_nei_limiti(7), respiro_nei_limiti(u32::MAX)), (5, 5, 5));
        assert_eq!(PERMESSI_MIN.map(permesso_nei_limiti), PERMESSI_MIN);
        assert_eq!((permesso_nei_limiti(1), permesso_nei_limiti(60)), (5, 5));
    }

    #[test]
    fn parole_dell_utente() {
        assert_eq!(parole("serie, a, ,tv "), (vec!["serie".to_owned(), "tv".to_owned()], true));
        assert_eq!(parole("Serie, TV"), (vec!["serie".to_owned(), "tv".to_owned()], false));
        assert_eq!(parole(""), (vec![], false));
        assert_eq!(parole("tv, TV,"), (vec!["tv".to_owned()], false), "doppioni e virgola in fondo");
        let tante: Vec<String> = (1..=25).map(|n| format!("p{n:02}")).collect();
        let (p, ignorate) = parole(&tante.join(","));
        assert_eq!(p.len(), 20);
        assert!(ignorate);
        assert_eq!(p[19], "p20");
        // Al più 300 caratteri (caratteri, non byte): l'ultima parola tagliata non diventa una
        // parola nuova (giro 1, M2).
        let (p, ignorate) = parole(&format!("serie, {}", "é".repeat(301)));
        assert_eq!(p, vec!["serie".to_owned()]);
        assert!(ignorate);
        let (p, ignorate) = parole(&format!("{}, discorsi", "a".repeat(295)));
        assert_eq!(p, vec!["a".repeat(295)], "niente moncone «di»");
        assert!(ignorate);
        // Il taglio cade esattamente dopo una parola intera: la parola resta.
        let (p, ignorate) = parole(&format!("{}, tv", "b".repeat(296)));
        assert_eq!(p, vec!["b".repeat(296), "tv".to_owned()]);
        assert!(!ignorate);
        let (p, ignorate) = parole(&format!("{}, tv,zz", "b".repeat(296)));
        assert_eq!(p, vec!["b".repeat(296), "tv".to_owned()]);
        assert!(ignorate);
        // Senza alcuna lettera o cifra non è una parola (M6).
        assert_eq!(parole("--, !!, ok"), (vec!["ok".to_owned()], true));

        let serie = parole("serie").0;
        let siti = tutti();
        assert_eq!(corrisponde(&fin("chrome.exe", "Serie A - Google Chrome"), &siti, &serie), voce("parola:serie", "Serie"));
        assert_eq!(corrisponde(&fin("serie.exe", "qualunque"), &siti, &serie), voce("parola:serie", "Serie"));
        // Fuori dal browser la parola non si cerca nel titolo.
        assert_eq!(corrisponde(&fin("notepad.exe", "serie.txt - Blocco note"), &siti, &serie), None);
        // La lista viene prima delle parole.
        let you = parole("you").0;
        assert_eq!(corrisponde(&youtube(), &siti, &you), voce("youtube", "YouTube"));
        assert_eq!(corrisponde(&youtube(), &[], &you), voce("parola:you", "You"));
        // Il nome di una parola che inizia con una lettera non ASCII.
        let ele = parole("èlite").0;
        assert_eq!(corrisponde(&fin("chrome.exe", "Èlite - Google Chrome"), &[], &ele), voce("parola:èlite", "Èlite"));
    }

    #[test]
    fn non_chiede_due_volte_entro_due_secondi_e_mezzo() {
        let mut g = acceso();
        let t = Instant::now();
        assert_eq!(g.davanti(youtube(), false, t), Decisione::Apri { voce: voce("youtube", "YouTube").unwrap(), finestra: youtube() });
        assert_eq!(g.indietro(), Some(youtube()), "velo chiuso: il Niente che segue non viene dal velo");
        assert_eq!(g.indietro(), None);
        assert_eq!(g.davanti(youtube(), false, t + Duration::from_secs(1)), Decisione::Niente);
        // Un'altra voce non aspetta.
        assert!(apre(&g.davanti(fin("Discord.exe", "x"), false, t + Duration::from_secs(1))));
        g.indietro();
        // Il Niente di t + 1 s non ha spostato l'attesa: si conta dall'ultima richiesta (C18).
        assert!(apre(&g.davanti(youtube(), false, t + Duration::from_millis(2600))));
    }

    #[test]
    fn un_velo_alla_volta() {
        let mut g = acceso();
        let t = Instant::now();
        assert!(apre(&g.davanti(youtube(), false, t)));
        assert_eq!(g.davanti(fin("Discord.exe", "x"), false, t + Duration::from_secs(3)), Decisione::Niente);
        assert_eq!(g.davanti(youtube(), false, t + Duration::from_secs(3)), Decisione::Niente);
        assert_eq!(g.indietro(), Some(youtube()), "il velo è ancora quello di YouTube");
        // Una finestra che non corrisponde non apre nulla.
        assert_eq!(g.davanti(fin("notepad.exe", "Nota"), false, t + Duration::from_secs(4)), Decisione::Niente);
    }

    #[test]
    fn apri_comunque_vale_per_minuti() {
        let mut g = acceso();
        let t = Instant::now();
        assert!(!g.comunque(t), "nessun velo aperto");
        assert!(apre(&g.davanti(youtube(), false, t)));
        assert!(!g.comunque(t + Duration::from_secs(4)), "prima della fine del respiro");
        assert!(!g.respiro_finito(t + Duration::from_secs(4)));
        assert!(g.respiro_finito(t + Duration::from_secs(5)), "il velo è rimasto aperto");
        let tc = t + Duration::from_secs(5);
        assert!(g.comunque(tc));
        assert!(!g.comunque(tc), "il velo è chiuso");
        let cinque = Duration::from_secs(5 * 60);
        assert_eq!(g.davanti(youtube(), false, tc + Duration::from_secs(3)), Decisione::Niente);
        assert_eq!(g.davanti(youtube(), false, tc + cinque), Decisione::Niente);
        // Le altre voci si fermano lo stesso.
        assert!(apre(&g.davanti(fin("Discord.exe", "x"), false, tc + Duration::from_secs(10))));
        g.indietro();
        assert!(apre(&g.davanti(youtube(), false, tc + cinque + Duration::from_secs(1))));
    }

    #[test]
    fn mai_col_permesso() {
        let mut g = acceso();
        let t = Instant::now();
        assert_eq!(g.davanti(youtube(), true, t), Decisione::Niente);
        // Il Niente del permesso non conta come richiesta.
        assert!(apre(&g.davanti(youtube(), false, t)));
        g.chiudi_senza_scelta();
        assert_eq!(g.indietro(), None, "velo chiuso");
        assert!(!g.comunque(t + Duration::from_secs(60)));
        // La voce si può richiedere subito.
        assert!(apre(&g.davanti(youtube(), false, t + Duration::from_millis(100))));
    }

    #[test]
    fn spento_non_guarda() {
        let t = Instant::now();
        let mut g = Guardiano::da_config(&ConfigGuardiano::default());
        assert!(!g.acceso());
        for f in [youtube(), fin("Discord.exe", "x"), fin("msedge.exe", "Home / X - Microsoft Edge")] {
            assert_eq!(g.davanti(f, false, t), Decisione::Niente);
        }
        g.imposta_focus(true);
        assert!(g.acceso());
        g.imposta_focus(false);
        assert!(!g.acceso());

        let mut g = acceso();
        assert!(g.acceso());
        g.imposta_modulo(false);
        assert!(!g.acceso(), "Focus spento in MODULI: guardiano spento anche se «sempre» (D22, C16)");
        g.imposta_focus(true);
        assert!(!g.acceso());
        assert_eq!(g.davanti(youtube(), false, t), Decisione::Niente);
        g.imposta_modulo(true);
        assert!(g.acceso());
        assert!(apre(&g.davanti(youtube(), false, t)));
        // Contratto per G3.3 (giro 1, M7): spegnere non chiude il velo aperto; lo chiude il ponte
        // con `chiudi_senza_scelta`.
        g.imposta_modulo(false);
        assert!(g.respiro_finito(t + Duration::from_secs(5)), "il velo è ancora aperto");
        g.imposta_modulo(true);
        g.imposta_focus(false);
        let mut solo_focus = Guardiano::da_config(&ConfigGuardiano::default());
        solo_focus.imposta_focus(true);
        assert!(apre(&solo_focus.davanti(youtube(), false, t)));
        solo_focus.imposta_focus(false);
        assert_eq!(solo_focus.indietro(), Some(youtube()), "il velo è ancora aperto");
    }

    #[test]
    fn limiti_della_configurazione() {
        let con = |respiro, permesso_min| {
            Guardiano::da_config(&ConfigGuardiano { sempre: true, respiro, permesso_min, ..Default::default() })
        };
        let g = con(7, 12);
        assert_eq!((g.respiro, g.permesso), (Duration::from_secs(5), Duration::from_secs(5 * 60)));
        let g = con(0, u32::MAX);
        assert_eq!((g.respiro, g.permesso), (Duration::from_secs(5), Duration::from_secs(5 * 60)));
        let g = con(3, 15);
        assert_eq!((g.respiro, g.permesso), (Duration::from_secs(3), Duration::from_secs(15 * 60)));
        let g = con(10, 30);
        assert_eq!((g.respiro, g.permesso), (Duration::from_secs(10), Duration::from_secs(30 * 60)));
        // Siti: `None` = tutti; un id sconosciuto si ignora; parole come `parole()`.
        let g = Guardiano::da_config(&ConfigGuardiano::default());
        assert_eq!(g.siti, tutti());
        assert!(g.modulo && !g.acceso_focus && !g.acceso_sempre);
        let g = Guardiano::da_config(&ConfigGuardiano {
            siti: Some(vec!["discord".into(), "boh".into(), "youtube".into()]),
            parole: "Serie, a".into(),
            ..Default::default()
        });
        assert_eq!(g.siti, vec!["youtube", "discord"]);
        assert_eq!(g.parole, vec!["serie"]);
        let g = Guardiano::da_config(&ConfigGuardiano { siti: Some(vec![]), ..Default::default() });
        assert!(g.siti.is_empty(), "lista vuota = nessun sito");
    }

    #[test]
    fn respiro_e_scadenza() {
        let mut g = acceso();
        let t = Instant::now();
        assert_eq!(g.scadenza(t), None, "nessun velo, nessuna sveglia");
        assert!(!g.respiro_finito(t));
        assert!(apre(&g.davanti(youtube(), false, t)));
        assert_eq!(g.scadenza(t + Duration::from_secs(1)), Some(Duration::from_secs(4)), "la fine del respiro");
        assert_eq!(g.scadenza(t + Duration::from_secs(5)), Some(Duration::from_secs(115)), "poi VELO_MASSIMO");
        assert_eq!(g.scadenza(t + Duration::from_secs(200)), Some(Duration::ZERO));
        g.chiudi_senza_scelta();
        assert_eq!(g.scadenza(t + Duration::from_secs(200)), None);
    }

    /// C23 (G3.3) e nota di G3.1 per G3.5: le Impostazioni cambiate aggiornano liste e durate sul
    /// posto. Il velo aperto resta, col respiro con cui si è aperto; i «comunque» in corso, le
    /// attese, il modulo e il Focus restano.
    #[test]
    fn config_aggiornata_tiene_il_velo() {
        let mut g = acceso();
        g.imposta_focus(true);
        let t = Instant::now();
        assert!(apre(&g.davanti(fin("Discord.exe", "x"), false, t)));
        assert!(g.comunque(t + Duration::from_secs(5)));
        assert!(apre(&g.davanti(youtube(), false, t + Duration::from_secs(6))));
        assert!(g.velo_aperto());
        let nuova = ConfigGuardiano { sempre: false, respiro: 10, permesso_min: 15, ..Default::default() };
        g.aggiorna_da_config(&nuova);
        assert!(g.acceso(), "il Focus resta acceso: guarda ancora");
        g.imposta_focus(false);
        assert!(!g.acceso(), "«sempre» spento");
        assert!(g.velo_aperto(), "il velo resta aperto");
        assert_eq!((g.respiro(), g.permesso()), (Duration::from_secs(10), Duration::from_secs(15 * 60)));
        assert!(g.respiro_finito(t + Duration::from_secs(11)), "il respiro del velo aperto resta 5 s");
        assert_eq!(g.scadenza(t + Duration::from_secs(7)), Some(Duration::from_secs(4)));
        assert!(g.comunque(t + Duration::from_secs(11)));
        g.aggiorna_da_config(&ConfigGuardiano { sempre: true, ..Default::default() });
        assert_eq!(g.davanti(fin("Discord.exe", "x"), false, t + Duration::from_secs(12)), Decisione::Niente, "il «comunque» resta");
        // M2 (revisione di G3.3): YouTube vale i 5 minuti che il velo diceva all'apertura, non i
        // 15 arrivati dopo.
        assert!(apre(&g.davanti(youtube(), false, t + Duration::from_secs(11 + 5 * 60 + 1))), "«Apri comunque» vale 5 minuti");
        g.chiudi_senza_scelta();
        // Un velo nuovo prende il respiro nuovo.
        g.aggiorna_da_config(&ConfigGuardiano { sempre: true, respiro: 3, ..Default::default() });
        assert!(apre(&g.davanti(fin("chrome.exe", "Reddit - Google Chrome"), false, t + Duration::from_secs(20))));
        assert!(g.respiro_finito(t + Duration::from_secs(23)));
        // Il modulo spento resta spento.
        g.imposta_modulo(false);
        g.aggiorna_da_config(&ConfigGuardiano { sempre: true, ..Default::default() });
        assert!(!g.acceso());
        // Siti e parole presi dalla configurazione nuova.
        let mut g = acceso();
        g.aggiorna_da_config(&ConfigGuardiano { sempre: true, siti: Some(vec![]), parole: "serie".into(), ..Default::default() });
        assert_eq!(g.davanti(youtube(), false, t), Decisione::Niente);
        assert!(apre(&g.davanti(fin("chrome.exe", "Serie A - Google Chrome"), false, t)));
    }

    #[test]
    fn conteggi_azzerati_al_cambio_di_giorno() {
        let mut oggi = ConfigOggi::default();
        assert_eq!(conteggi_di(&oggi, "2026-12-15"), (0, 0, 0));
        conta(&mut oggi, "2026-12-15", Conteggio::Fermata);
        conta(&mut oggi, "2026-12-15", Conteggio::Indietro);
        conta(&mut oggi, "2026-12-15", Conteggio::Comunque);
        assert_eq!(conteggi_di(&oggi, "2026-12-15"), (1, 1, 1));
        conta(&mut oggi, "2026-12-16", Conteggio::Fermata);
        assert_eq!(conteggi_di(&oggi, "2026-12-16"), (1, 0, 0));
        assert_eq!(oggi.data, "2026-12-16");
        assert_eq!(conteggi_di(&oggi, "2026-12-17"), (0, 0, 0), "letti un altro giorno");
        let mut ieri = ConfigOggi { data: "2026-12-15".into(), fermate: 4, indietro: 2, comunque: 1, extra: Extra::new() };
        assert_eq!(conteggi_di(&ieri, "2026-12-16"), (0, 0, 0));
        conta(&mut ieri, "2026-12-15", Conteggio::Indietro);
        assert_eq!(conteggi_di(&ieri, "2026-12-15"), (4, 3, 1));
        let mut pieno = ConfigOggi { data: "2026-12-15".into(), fermate: u32::MAX, ..Default::default() };
        conta(&mut pieno, "2026-12-15", Conteggio::Fermata);
        assert_eq!(pieno.fermate, u32::MAX, "nessun traboccamento");

        assert_eq!(riga_conteggi(3, 2, 0).as_deref(), Some("Oggi: 3 fermate · 2 volte indietro"));
        assert_eq!(riga_conteggi(1, 1, 1).as_deref(), Some("Oggi: 1 fermata · 1 volta indietro · 1 aperta comunque"));
        assert_eq!(riga_conteggi(5, 0, 2).as_deref(), Some("Oggi: 5 fermate · 0 volte indietro · 2 aperte comunque"));
        assert_eq!(riga_conteggi(0, 0, 0), None);
        assert_eq!(riga_conteggi(0, 3, 1), None);
        // Valori manomessi enormi: il testo resta corto (giro 1, M4).
        assert_eq!(
            riga_conteggi(u32::MAX, 10_000, 9_999).as_deref(),
            Some("Oggi: 9999 fermate · 9999 volte indietro · 9999 aperte comunque")
        );
    }
}
