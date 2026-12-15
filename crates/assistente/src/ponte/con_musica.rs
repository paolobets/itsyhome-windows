//! La Musica nel ponte (G1, Task 4; spec Focus + Musica §5 e §6): il modulo con una vita sua
//! (`ModuloMusica`, che implementa `moduli::modulo::Modulo`), le letture del servizio media
//! (`sistema::media`, thread `media`) consegnate al ciclo eventi, il comando avvia/pausa della
//! carta e il clic sul corpo della carta, che porta in primo piano l'app che suona (D7).
//!
//! Le parti generiche (riassunto, attività per l'arbitro, sveglia singola, misura della carta)
//! passano dal contratto `Modulo` in `con_moduli`, `con_claude::attivita_e_fatti` e `ponte`: qui
//! solo ciò che è della Musica.
//!
//! Il servizio media sta dietro `ServizioMedia`: in produzione `sistema::media::Media` (solo
//! Windows), nei test un finto che annota avvio, comandi e fermata. Nessun test avvia, ferma o
//! comanda la musica vera del PC.
//!
//! Documentazione Microsoft letta prima di scrivere (learn.microsoft.com, 11/12/2026), per D7:
//!
//! - `ShellExecuteW` (shellapi.h): col verbo «open» e un file `shell:AppsFolder\<AUMID>` la shell
//!   avvia (o porta davanti) l'app impacchettata con quell'id; riuscito se restituisce più di 32.
//!   L'AUMID arriva da Windows (`SourceAppUserModelId`): qui si accetta solo se non ha caratteri di
//!   controllo, virgolette né spazi (`uri_app`), come difesa da un id strano.
//! - `EnumWindows`, `IsWindowVisible`, `GetWindow(GW_OWNER)`, `GetWindowThreadProcessId`,
//!   `CreateToolhelp32Snapshot` e `SetForegroundWindow`: le stesse pagine e gli stessi vincoli di
//!   `sistema::terminale` (riusato qui: `processi`, `finestre_visibili`, `porta_davanti`). In
//!   particolare `SetForegroundWindow` funziona solo subito dopo un gesto dell'utente: la si chiama
//!   solo dal clic (o Invio) sulla carta.

use super::Ponte;
use crate::arbitro::Attivita;
use crate::moduli::modulo::Modulo;
use crate::moduli::musica::{self, Brano, Tempo, AVVIA_PAUSA};
use crate::moduli::registro::MOTIVO_AVVIO;
use crate::moduli::{Identita, Riassunto, MUSICA};
use crate::sistema::media::{ComandoMedia, Copertina, LetturaMedia};
use std::any::Any;
use std::cell::RefMut;
use std::time::{Duration, Instant};

/// Il servizio media visto dal modulo: i comandi; lasciarlo cadere lo ferma (il `Drop` di `Media`
/// chiude il thread `media`).
pub trait ServizioMedia {
    fn comanda(&self, c: ComandoMedia);
}

#[cfg(windows)]
impl ServizioMedia for crate::sistema::media::Media {
    fn comanda(&self, c: ComandoMedia) {
        crate::sistema::media::Media::comanda(self, c);
    }
}

/// Chi avvia il servizio media (in produzione `Media::avvia` con la consegna al ponte).
pub type AvviaMedia = Box<dyn Fn() -> Box<dyn ServizioMedia>>;

/// La Musica: il servizio media acceso (solo a modulo acceso), il brano dell'ultima lettura e la
/// sua copertina, già pronta per Slint.
pub struct ModuloMusica {
    avvia_servizio: AvviaMedia,
    servizio: Option<Box<dyn ServizioMedia>>,
    /// È arrivata almeno una lettura (anche «nessuna sessione») da quando il servizio è acceso:
    /// prima la carta è «In attesa di dati», non «Niente in riproduzione».
    letto: bool,
    brano: Option<Brano>,
    copertina: Option<(Copertina, slint::Image)>,
}

impl ModuloMusica {
    pub fn nuovo(avvia_servizio: AvviaMedia) -> ModuloMusica {
        ModuloMusica { avvia_servizio, servizio: None, letto: false, brano: None, copertina: None }
    }

    /// Il servizio media è acceso (il modulo è avviato e non fermato).
    pub fn acceso(&self) -> bool {
        self.servizio.is_some()
    }

    /// Una lettura del servizio media all'istante `ora`. Il brano prende titolo, artista, app,
    /// riproduzione e tempo; `dal` cambia solo se cambia la riproduzione (o se prima non c'era
    /// nulla). Una copertina nuova si converte una volta; un brano senza copertina non tiene quella
    /// di prima.
    pub fn leggi(&mut self, lettura: Option<LetturaMedia>, ora: Instant) {
        self.letto = true;
        let Some(l) = lettura else {
            self.brano = None;
            self.copertina = None;
            return;
        };
        let dal = match &self.brano {
            Some(b) if b.riproduzione == l.riproduzione => b.dal,
            _ => ora,
        };
        let tempo = l.tempo.map(|(posizione, durata)| Tempo { posizione, durata, letto_alle: ora });
        self.copertina = match l.copertina {
            Some(c) => match self.copertina.take() {
                Some((vecchia, immagine)) if vecchia == c => Some((vecchia, immagine)),
                _ => immagine(&c).map(|i| (c, i)),
            },
            None => None,
        };
        self.brano = Some(Brano {
            titolo: l.titolo,
            artista: l.artista,
            app_id: l.app_id,
            riproduzione: l.riproduzione,
            dal,
            tempo,
            copertina: self.copertina.is_some(),
        });
    }

    /// La copertina del brano di adesso, se ce l'ha.
    // La chiede la pillola da G1.5 (`Ponte::musica_copertina`): fino ad allora solo i test. Si
    // toglie in G1.5.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn copertina(&self) -> Option<slint::Image> {
        self.brano.as_ref().filter(|b| b.copertina)?;
        self.copertina.as_ref().map(|(_, i)| i.clone())
    }

    /// L'id dell'app che suona (o suonava), se c'è un brano.
    pub fn app_id(&self) -> Option<&str> {
        self.brano.as_ref().map(|b| b.app_id.as_str())
    }

    /// Passato `DIMENTICA_DOPO` senza nulla che suona (la carta dice «Niente in riproduzione») il
    /// brano e la copertina si dimenticano davvero: niente app vecchia davanti, niente copertina.
    pub fn dimentica_se_vecchio(&mut self, ora: Instant) {
        if self.brano.is_some() && musica::presente(self.brano.as_ref(), ora).is_none() {
            self.brano = None;
            self.copertina = None;
        }
    }
}

/// La copertina 64 × 64 BGRA (alfa diritta) come immagine di Slint (RGBA, alfa diritta). `None`
/// se i byte non tornano col lato.
fn immagine(c: &Copertina) -> Option<slint::Image> {
    let lato = usize::try_from(c.lato).ok()?;
    if lato == 0 || c.bgra.len() != lato * lato * 4 {
        return None;
    }
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(c.lato, c.lato);
    let (pixel, _) = c.bgra.as_chunks::<4>();
    for (p, b) in buffer.make_mut_slice().iter_mut().zip(pixel) {
        *p = slint::Rgba8Pixel { r: b[2], g: b[1], b: b[0], a: b[3] };
    }
    Some(slint::Image::from_rgba8(buffer))
}

impl Modulo for ModuloMusica {
    fn identita(&self) -> &'static Identita {
        &MUSICA
    }

    fn avvia(&mut self) {
        if self.servizio.is_none() {
            self.servizio = Some((self.avvia_servizio)());
        }
    }

    /// Lascia il servizio (il thread `media` si chiude) e dimentica brano e copertina: nessuna
    /// carta né attività resta di una Musica spenta.
    fn ferma(&mut self) {
        self.servizio = None;
        self.letto = false;
        self.brano = None;
        self.copertina = None;
    }

    fn riassunto(&self, ora: Instant) -> Riassunto {
        if !self.letto {
            return Riassunto::primo_avvio(MOTIVO_AVVIO);
        }
        musica::riassunto(self.brano.as_ref(), ora)
    }

    /// Avvia/pausa va alla sessione di adesso, solo se c'è un brano e il servizio è acceso: senza
    /// sessione non parte nessun comando. L'esito torna con la lettura seguente.
    fn azione(&mut self, id: &str) -> bool {
        if id != AVVIA_PAUSA {
            return false;
        }
        if let (Some(s), Some(_)) = (&self.servizio, &self.brano) {
            s.comanda(ComandoMedia::AvviaPausa);
        }
        true
    }

    fn attivita(&self, ora: Instant) -> Vec<Attivita> {
        musica::attivita(self.brano.as_ref(), ora).into_iter().collect()
    }

    fn prossimo_cambio(&self, ora: Instant) -> Option<Duration> {
        musica::prossimo_cambio(self.brano.as_ref(), ora)
    }
}

/// Dove D7 porta il clic sul corpo della carta: un'app impacchettata (AUMID, con «!») si apre con
/// la shell; un `nome.exe` (o un nome senza «!») è la prima finestra visibile del processo con quel
/// nome; un id vuoto o strano, niente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrimoPiano {
    App(String),
    Finestra(String),
    Niente,
}

/// Parte pura di D7: dall'id di Windows a cosa portare davanti. Solo alfabeti stretti: un AUMID
/// (`browser::aumid_valido`) o un nome di processo di lettere e cifre ASCII, «.», «_», «-» e spazi;
/// niente separatori di percorso, «:» o «%»: un id strano non porta davanti nulla.
pub fn primo_piano(app_id: &str) -> PrimoPiano {
    let id = app_id.trim();
    if id.contains('!') {
        return if crate::sistema::browser::aumid_valido(id) {
            PrimoPiano::App(format!("shell:AppsFolder\\{id}"))
        } else {
            PrimoPiano::Niente
        };
    }
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ')) {
        return PrimoPiano::Niente;
    }
    let nome = match id.len().checked_sub(4).filter(|&i| id.is_char_boundary(i)) {
        Some(i) if id[i..].eq_ignore_ascii_case(".exe") => &id[..i],
        _ => id,
    };
    if nome.is_empty() {
        return PrimoPiano::Niente;
    }
    PrimoPiano::Finestra(if nome.len() < id.len() { id.to_owned() } else { format!("{id}.exe") })
}

/// Parte pura di D7: la prima finestra (nell'ordine di `finestre`, quello di `EnumWindows`) di un
/// processo che si chiama `exe` (senza badare alle maiuscole).
pub fn finestra_del_processo(exe: &str, processi: &[crate::sistema::terminale::Processo], finestre: &[(u32, isize)]) -> Option<isize> {
    finestre
        .iter()
        .find(|(pid, _)| processi.iter().any(|p| p.pid == *pid && p.exe.eq_ignore_ascii_case(exe)))
        .map(|&(_, h)| h)
}

/// Esegue D7; vero se qualcosa è venuto davanti.
#[cfg(all(windows, not(test)))]
fn esegui_primo_piano(cosa: &PrimoPiano) -> bool {
    use crate::sistema::terminale;
    match cosa {
        PrimoPiano::App(uri) => match crate::sistema::browser::apri_app(uri) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("musica: app non aperta: {e}");
                false
            }
        },
        PrimoPiano::Finestra(exe) => {
            finestra_del_processo(exe, &terminale::processi(), &terminale::finestre_visibili()).is_some_and(terminale::porta_davanti)
        }
        PrimoPiano::Niente => false,
    }
}

// Nei test nessuna finestra si tocca: si annota cosa sarebbe venuto davanti, e l'esito lo decide
// il test.
#[cfg(test)]
thread_local! {
    static PRIMO_PIANO_CHIESTO: std::cell::RefCell<Vec<PrimoPiano>> = const { std::cell::RefCell::new(Vec::new()) };
    static PRIMO_PIANO_RIESCE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(test)]
fn esegui_primo_piano(cosa: &PrimoPiano) -> bool {
    PRIMO_PIANO_CHIESTO.with(|v| v.borrow_mut().push(cosa.clone()));
    *cosa != PrimoPiano::Niente && PRIMO_PIANO_RIESCE.with(std::cell::Cell::get)
}

/// La consegna del thread `media`: accodata al ciclo eventi, poi al ponte.
#[cfg(windows)]
fn consegna(lettura: Option<LetturaMedia>) {
    // Dopo la fine del ciclo eventi non c'è più nessuno a cui consegnare: si ignora.
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(p) = super::ponte() {
            p.musica_letta(lettura);
        }
    });
}

impl Ponte {
    /// All'avvio (solo Windows, da `main`): la Musica entra fra i moduli vivi, col servizio media
    /// vero; si avvia solo se è accesa nella configurazione (e se esiste su questo sistema).
    #[cfg(windows)]
    pub fn avvia_musica(&self) {
        if !self.registro.borrow().moduli().iter().any(|m| m.id == MUSICA.id) {
            return;
        }
        let mut m = ModuloMusica::nuovo(Box::new(|| {
            Box::new(crate::sistema::media::Media::avvia(consegna)) as Box<dyn ServizioMedia>
        }));
        if self.casa.con_config(|c| crate::moduli::modulo::attivo(&c.moduli, MUSICA.id)) {
            m.avvia();
        }
        self.moduli_vivi.borrow_mut().push(Box::new(m));
    }

    /// La Musica fra i moduli vivi, se c'è.
    fn musica(&self) -> Option<RefMut<'_, ModuloMusica>> {
        RefMut::filter_map(self.moduli_vivi.borrow_mut(), |vivi| {
            vivi.iter_mut().find_map(|m| (m.as_mut() as &mut dyn Any).downcast_mut::<ModuloMusica>())
        })
        .ok()
    }

    /// Una lettura del servizio media (dal thread `media`, via il ciclo eventi).
    pub fn musica_letta(&self, lettura: Option<LetturaMedia>) {
        self.musica_letta_alle(lettura, Instant::now());
    }

    /// `musica_letta` all'istante `ora`. Una lettura arrivata a Musica spenta o a servizio fermato
    /// (il thread staccato dopo il `Drop` può ancora consegnare) si ignora: niente carta, attività
    /// o copertina che ricompare. Altrimenti brano, carta (solo se il riassunto cambia), pillola e
    /// sveglia singola.
    pub(crate) fn musica_letta_alle(&self, lettura: Option<LetturaMedia>, ora: Instant) {
        {
            let Some(mut m) = self.musica() else { return };
            if !m.acceso() {
                return;
            }
            m.leggi(lettura, ora);
        }
        self.moduli_aggiorna(MUSICA.id);
        self.aggiorna_umore_a(ora);
        self.arma_sveglia_moduli(ora);
    }

    /// Il brano della Musica si dimentica se è passato `DIMENTICA_DOPO` (alla sveglia d'oblio e
    /// prima di usarlo).
    pub(super) fn musica_dimentica_alle(&self, ora: Instant) {
        if let Some(mut m) = self.musica() {
            m.dimentica_se_vecchio(ora);
        }
    }

    /// La copertina del brano di adesso (per la pillola, G1.5).
    // La pillola la usa da G1.5: fino ad allora solo i test. Si toglie in G1.5.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn musica_copertina(&self) -> Option<slint::Image> {
        let mut m = self.musica()?;
        m.dimentica_se_vecchio(Instant::now());
        m.copertina()
    }

    /// D7: il clic sul corpo della carta porta davanti l'app che suona; se è venuta, il pannello si
    /// chiude; se nulla corrisponde non succede niente e il pannello resta aperto. Va chiamata solo
    /// subito dopo il gesto dell'utente (`SetForegroundWindow`).
    pub fn musica_in_primo_piano(&self) {
        self.musica_in_primo_piano_alle(Instant::now());
    }

    /// `musica_in_primo_piano` all'istante `ora`: un brano dimenticato non porta davanti nulla.
    pub(crate) fn musica_in_primo_piano_alle(&self, ora: Instant) {
        self.musica_dimentica_alle(ora);
        let cosa = match self.musica() {
            Some(m) if m.acceso() => m.app_id().map_or(PrimoPiano::Niente, primo_piano),
            _ => PrimoPiano::Niente,
        };
        if cosa == PrimoPiano::Niente {
            return;
        }
        if esegui_primo_piano(&cosa) {
            if let Some(chiudi) = self.chiudi_pannello.borrow().as_ref() {
                chiudi();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::super::MARGINE_SVEGLIA;
    use super::*;
    use crate::arbitro::Mostra;
    use crate::moduli::musica::{Riproduzione, PAUSA_SPARISCE};
    use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, PC};
    use crate::ponte::test::ponte_di_prova;
    use crate::Pannello;
    use slint::Model;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Il finto servizio media: annota «avvia», i comandi e «ferma» (al `Drop`, come `Media`).
    struct Finto(Rc<RefCell<Vec<String>>>);
    impl ServizioMedia for Finto {
        fn comanda(&self, c: ComandoMedia) {
            self.0.borrow_mut().push(format!("{c:?}"));
        }
    }
    impl Drop for Finto {
        fn drop(&mut self) {
            self.0.borrow_mut().push("ferma".into());
        }
    }

    /// I moduli di Windows, uguali su ogni sistema.
    fn registro_con_musica() -> crate::moduli::registro::Registro {
        crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI])
    }

    /// La Musica accesa nel ponte di prova col finto servizio; dà il registro di ciò che il finto
    /// ha fatto.
    pub(crate) fn con_musica(p: &Ponte) -> Rc<RefCell<Vec<String>>> {
        p.usa_registro(registro_con_musica());
        let fatti = Rc::new(RefCell::new(Vec::new()));
        let f = fatti.clone();
        let mut m = ModuloMusica::nuovo(Box::new(move || {
            f.borrow_mut().push("avvia".into());
            Box::new(Finto(f.clone())) as Box<dyn ServizioMedia>
        }));
        m.avvia();
        p.usa_modulo_vivo(Box::new(m));
        fatti
    }

    fn lettura(titolo: &str, riproduzione: Riproduzione) -> LetturaMedia {
        LetturaMedia {
            titolo: titolo.into(),
            artista: "Queen".into(),
            app_id: "Spotify.exe".into(),
            riproduzione,
            tempo: None,
            copertina: None,
        }
    }

    fn copertina() -> Copertina {
        Copertina { lato: 64, bgra: vec![200; 64 * 64 * 4] }
    }

    fn mostra(p: &Ponte) -> Option<Mostra> {
        p.mostrato.borrow().as_ref().map(|v| v.mostra.clone())
    }

    fn titolo_carta(p: &Pannello, id: &str) -> Option<String> {
        p.get_moduli().iter().find(|m| m.id == id).map(|m| m.titolo.to_string())
    }

    fn pannello(p: &Ponte) -> Pannello {
        let pannello = Pannello::new().expect("pannello");
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        pannello
    }

    /// Una lettura «suona»: la carta Musica col titolo, la pillola sull'attività della Musica
    /// (nessuna sessione di Claude). Prima della lettura la carta è «In attesa di dati»; una prima
    /// lettura senza sessione è già un riassunto vero («Niente in riproduzione»).
    #[test]
    fn lettura_aggiorna_carta_e_pillola() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let pn = pannello(&p);
        assert_eq!(p.registro().in_attesa_di_dati(), 1, "la Musica non ha ancora letto");
        p.musica_letta(None);
        assert_eq!(p.registro().in_attesa_di_dati(), 0, "una lettura senza sessione è un dato");
        assert_eq!(pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| m.sec.to_string()).as_deref(), Some("Niente in riproduzione"));
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        assert_eq!(titolo_carta(&pn, "musica").as_deref(), Some("Yellow"));
        assert_eq!(p.registro().ordine_id()[..2], ["agenti", "musica"]);
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "musica"), "{:?}", mostra(&p));
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.nome.as_str(), v.dettaglio.as_str()), ("musica", "Yellow", "Queen"));
        // La Musica non ha pagina: il clic sulla pillola apre la Panoramica, dove sta la sua carta.
        assert_eq!(p.apertura_dalla_pillola(true), crate::ponte::DallaPillola::Panoramica);
    }

    /// Ordine predefinito (Agenti prima della Musica): Claude al lavoro e la Musica che suona → la
    /// pillola mostra Claude con «+1».
    #[test]
    fn claude_prima_della_musica() {
        use claude_hook::evento::{EventoHook, TipoEvento};
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        let e = EventoHook {
            sessione: "a".into(),
            tipo: TipoEvento::UserPromptSubmit,
            cartella: "cartella-a".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        };
        p.claude_evento(e, 1, Instant::now());
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!(v.modulo, "agenti", "{:?}", v.mostra);
        assert_eq!(v.altre, "+1");
    }

    /// Brano A con la copertina, poi brano B senza: la copertina del ponte non resta.
    #[test]
    fn copertina_vecchia_non_resta() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        assert!(p.musica_copertina().is_none());
        p.musica_letta(Some(LetturaMedia { copertina: Some(copertina()), ..lettura("A", Riproduzione::Suona) }));
        let c = p.musica_copertina().expect("la copertina di A");
        assert_eq!((c.size().width, c.size().height), (64, 64));
        p.musica_letta(Some(lettura("B", Riproduzione::Suona)));
        assert!(p.musica_copertina().is_none(), "B non ha copertina: quella di A non resta");
    }

    /// Avvia/pausa con l'ultima lettura `None` (nessuna sessione): nessun comando. Con un brano sì.
    #[test]
    fn comando_senza_sessione_ignorato() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let fatti = con_musica(&p);
        p.musica_letta(None);
        p.azione_modulo("musica", AVVIA_PAUSA);
        assert_eq!(*fatti.borrow(), ["avvia"], "senza sessione nessun comando");
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        p.azione_modulo("musica", AVVIA_PAUSA);
        assert_eq!(*fatti.borrow(), ["avvia", "AvviaPausa"]);
    }

    /// Con la Musica che suona, spegnerla dalle Impostazioni ferma il servizio: niente attività,
    /// niente carta; riaccesa riparte.
    #[test]
    fn spegnere_la_musica_ferma_il_thread() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let fatti = con_musica(&p);
        let pn = pannello(&p);
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { .. })));
        p.cambia_modulo_attivo("musica", false);
        assert_eq!(*fatti.borrow(), ["avvia", "ferma"]);
        assert!(p.attivita_e_fatti(Instant::now()).0.is_empty(), "nessuna attività");
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }), "la pillola torna a riposo");
        assert_eq!(titolo_carta(&pn, "musica"), None, "nessuna carta");
        assert!(!p.sveglia_moduli.running());
        p.cambia_modulo_attivo("musica", true);
        assert_eq!(*fatti.borrow(), ["avvia", "ferma", "avvia"]);
    }

    /// Revisione di G1.3: dopo lo spegnimento il thread staccato può ancora consegnare. La lettura
    /// si ignora: nessuna carta, attività o copertina che ricompare.
    #[test]
    fn consegna_dopo_lo_spegnimento_ignorata() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        p.cambia_modulo_attivo("musica", false);
        p.musica_letta(Some(LetturaMedia { copertina: Some(copertina()), ..lettura("Tardi", Riproduzione::Suona) }));
        assert!(p.attivita_e_fatti(Instant::now()).0.is_empty());
        assert!(p.musica_copertina().is_none());
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        // Riaccesa, la vecchia lettura non c'è: la carta aspetta la prima lettura nuova.
        p.cambia_modulo_attivo("musica", true);
        assert!(p.attivita_e_fatti(Instant::now()).0.is_empty());
        assert_eq!(p.registro().riassunto("musica").map(|r| r.sec.as_str()), Some("In attesa di dati"));
        // Revisione di G1.4: lo dice anche il modulo stesso (`ferma` ha dimenticato la lettura), non
        // solo il registro rifatto.
        assert_eq!(p.riassunto_di("musica").map(|r| r.sec), Some("In attesa di dati".to_owned()));
        // Una lettura vera, poi spenta e riaccesa: `ferma` deve azzerare `letto`, altrimenti la carta
        // mostrerebbe «Niente in riproduzione» invece di aspettare i dati nuovi.
        p.musica_letta(Some(lettura("Vera", Riproduzione::Suona)));
        assert_ne!(p.riassunto_di("musica").map(|r| r.sec), Some("In attesa di dati".to_owned()));
        p.cambia_modulo_attivo("musica", false);
        p.cambia_modulo_attivo("musica", true);
        assert_eq!(p.riassunto_di("musica").map(|r| r.sec), Some("In attesa di dati".to_owned()), "letto azzerato da ferma");
    }

    /// Revisione di G1.4: la pillola si calcola all'istante della lettura, non a quello del
    /// calcolo. Una pausa letta 6 s fa, consegnata adesso con quell'istante, è ancora un'attività.
    #[test]
    fn lettura_all_istante_dato() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let t = Instant::now().checked_sub(Duration::from_secs(6)).expect("orologio");
        p.musica_letta_alle(Some(lettura("Yellow", Riproduzione::Pausa)), t);
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { .. })), "{:?}", mostra(&p));
    }

    /// Revisione di G1.4: passato `DIMENTICA_DOPO` il brano si dimentica davvero: il clic sul corpo
    /// non porta davanti un'app che non suona più e la copertina non resta. Sia allo scatto della
    /// sveglia d'oblio, sia se il clic arriva prima della sveglia.
    #[test]
    fn brano_dimenticato_dopo_dieci_minuti() {
        use crate::moduli::musica::DIMENTICA_DOPO;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let chiesti = || PRIMO_PIANO_CHIESTO.with(|v| std::mem::take(&mut *v.borrow_mut()));
        let t = Instant::now();
        let in_pausa = || Some(LetturaMedia { copertina: Some(copertina()), ..lettura("Yellow", Riproduzione::Pausa) });
        p.musica_letta_alle(in_pausa(), t);
        p.sveglia_moduli_scattata_alle(t + DIMENTICA_DOPO);
        assert!(p.musica_copertina().is_none(), "dimenticata alla sveglia");
        p.corpo_carta("musica");
        assert!(chiesti().is_empty(), "nessuna app davanti dopo l'oblio");

        p.musica_letta_alle(Some(lettura("Altro", Riproduzione::Suona)), t);
        p.musica_letta_alle(in_pausa(), t);
        p.musica_in_primo_piano_alle(t + DIMENTICA_DOPO);
        assert!(chiesti().is_empty(), "anche senza la sveglia: il brano è vecchio");
        assert!(p.musica_copertina().is_none());
    }

    /// In pausa il ponte arma una sveglia singola a `PAUSA_SPARISCE`; allo scatto la pillola torna
    /// a riposo (e la sveglia si riarma per l'oblio della carta).
    #[test]
    fn sveglia_dopo_la_pausa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let t = Instant::now();
        p.musica_letta_alle(Some(lettura("Yellow", Riproduzione::Suona)), t);
        assert!(!p.sveglia_moduli.running(), "mentre suona nessuna sveglia");
        p.musica_letta_alle(Some(lettura("Yellow", Riproduzione::Pausa)), t);
        assert!(p.sveglia_moduli.running());
        let intervallo = p.sveglia_moduli.interval();
        assert!(intervallo <= PAUSA_SPARISCE + MARGINE_SVEGLIA && intervallo > PAUSA_SPARISCE - Duration::from_millis(500), "{intervallo:?}");
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { .. })), "in pausa da poco c'è ancora");
        p.sveglia_moduli_scattata_alle(t + PAUSA_SPARISCE);
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }), "passata la pausa: riposo");
        assert!(p.sveglia_moduli.running(), "la prossima: l'oblio della carta");
    }

    /// D5: la misura della carta non cambia più di una volta ogni 5 s per le sole letture del tempo;
    /// il resto della carta sì.
    #[test]
    fn misura_al_piu_ogni_cinque_secondi() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let pn = pannello(&p);
        // Al centesimo: fra la lettura e il calcolo passa qualche microsecondo di musica.
        let misura = |pn: &Pannello| pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| (m.misura * 100.0).round() / 100.0);
        let s = Duration::from_secs;
        let con_tempo = |pos: u64| LetturaMedia { tempo: Some((s(pos), s(200))), ..lettura("Yellow", Riproduzione::Suona) };
        p.musica_letta(Some(con_tempo(50)));
        assert_eq!(misura(&pn), Some(0.25));
        p.musica_letta(Some(con_tempo(100)));
        assert_eq!(misura(&pn), Some(0.25), "entro 5 s la misura resta");
        p.musica_letta(Some(LetturaMedia { titolo: "Altro".into(), ..con_tempo(100) }));
        assert_eq!((titolo_carta(&pn, "musica").as_deref(), misura(&pn)), (Some("Altro"), Some(0.5)), "brano nuovo: tutto subito");
    }

    /// D5: il ricalcolo periodico della misura c'è solo a pannello aperto sulla Panoramica, con la
    /// carta visibile e la musica che suona con una durata.
    #[test]
    fn ricalcolo_della_misura_solo_se_visibile() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let s = Duration::from_secs;
        p.musica_letta(Some(LetturaMedia { tempo: Some((s(50), s(200))), ..lettura("Yellow", Riproduzione::Suona) }));
        assert!(!p.sveglia_misura.running(), "pannello chiuso");
        let pn = pannello(&p);
        assert_eq!(pn.get_vista().as_str(), "panoramica");
        assert!(p.sveglia_misura.running(), "Panoramica aperta, carta visibile");
        pn.set_vista("pc".into());
        p.vista_cambiata(&pn);
        assert!(!p.sveglia_misura.running(), "un'altra vista");
        pn.set_vista("panoramica".into());
        p.vista_cambiata(&pn);
        assert!(p.sveglia_misura.running());
        p.musica_letta(Some(LetturaMedia { tempo: Some((s(50), s(200))), ..lettura("Yellow", Riproduzione::Pausa) }));
        assert!(!p.sveglia_misura.running(), "in pausa la misura non si muove");
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        assert!(!p.sveglia_misura.running(), "senza durata non c'è misura");
        p.musica_letta(Some(LetturaMedia { tempo: Some((s(50), s(200))), ..lettura("Yellow", Riproduzione::Suona) }));
        assert!(p.sveglia_misura.running());
        p.pannello_chiuso();
        assert!(!p.sveglia_misura.running(), "pannello chiuso");
    }

    /// D7: il clic sul corpo della carta porta davanti l'app che suona e chiude il pannello; se nulla
    /// corrisponde il pannello resta aperto.
    #[test]
    fn clic_sul_corpo_porta_davanti_l_app() {
        use std::cell::Cell;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let chiusure = Rc::new(Cell::new(0));
        let c = chiusure.clone();
        p.su_chiudi_pannello(move || c.set(c.get() + 1));
        let chiesti = || PRIMO_PIANO_CHIESTO.with(|v| std::mem::take(&mut *v.borrow_mut()));
        p.corpo_carta("musica");
        assert!(chiesti().is_empty(), "nessun brano: nulla");
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        p.corpo_carta("musica");
        assert_eq!(chiesti(), [PrimoPiano::Finestra("Spotify.exe".into())]);
        assert_eq!(chiusure.get(), 1, "venuta davanti: il pannello si chiude");
        PRIMO_PIANO_RIESCE.with(|r| r.set(false));
        p.musica_letta(Some(LetturaMedia { app_id: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(), ..lettura("Yellow", Riproduzione::Suona) }));
        p.corpo_carta("musica");
        assert_eq!(chiesti(), [PrimoPiano::App("shell:AppsFolder\\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into())]);
        assert_eq!(chiusure.get(), 1, "nulla corrisponde: il pannello resta aperto");
        PRIMO_PIANO_RIESCE.with(|r| r.set(true));
        p.corpo_carta("casa");
        assert!(chiesti().is_empty(), "le altre carte non c'entrano");
    }

    /// Il corpo della carta Musica nel pannello vero (Narrator: azione predefinita della carta) arriva
    /// a D7 attraverso `corpo-carta`.
    #[test]
    fn corpo_della_carta_dal_pannello() {
        use i_slint_backend_testing::ElementHandle;
        use slint::ComponentHandle;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let pn = pannello(&p);
        pn.set_aperto(true);
        pn.show().expect("pannello mostrato");
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        let nome = pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| m.narratore.to_string()).expect("la carta");
        ElementHandle::find_by_accessible_label(&pn, &nome).next().unwrap_or_else(|| panic!("«{nome}»")).invoke_accessible_default_action();
        assert_eq!(PRIMO_PIANO_CHIESTO.with(|v| std::mem::take(&mut *v.borrow_mut())), [PrimoPiano::Finestra("Spotify.exe".into())]);
    }

    #[test]
    fn primo_piano_dall_id() {
        assert_eq!(primo_piano("Spotify.exe"), PrimoPiano::Finestra("Spotify.exe".into()));
        assert_eq!(primo_piano("vlc"), PrimoPiano::Finestra("vlc.exe".into()));
        assert_eq!(primo_piano("FOOBAR.EXE"), PrimoPiano::Finestra("FOOBAR.EXE".into()));
        assert_eq!(primo_piano("A!B"), PrimoPiano::App("shell:AppsFolder\\A!B".into()));
        for strano in ["", "  ", "a\"b", "a b!c", "a\u{0}b", ".exe", ".EXE"] {
            assert_eq!(primo_piano(strano), PrimoPiano::Niente, "«{strano}»");
        }
        // Revisione di G1.4: solo l'alfabeto di un AUMID (con un solo «!») o di un nome di processo,
        // niente separatori di percorso.
        for strano in ["a!b\\..\\..\\x", "a!b:c", "%TEMP%!x", "a!!b", "..\\x.exe", "C:\\x.exe", "a/b.exe", "a:b", "%TEMP%.exe"] {
            assert_eq!(primo_piano(strano), PrimoPiano::Niente, "«{strano}»");
        }
        assert_eq!(primo_piano("Mio Lettore.exe"), PrimoPiano::Finestra("Mio Lettore.exe".into()), "lo spazio in un nome di processo sì");
        assert_eq!(primo_piano("İ.exe"), PrimoPiano::Niente, "nessun panic");
    }

    #[test]
    fn finestra_del_processo_per_nome() {
        use crate::sistema::terminale::Processo;
        let processi = [
            Processo { pid: 10, genitore: 1, exe: "explorer.exe".into() },
            Processo { pid: 20, genitore: 1, exe: "Spotify.exe".into() },
            Processo { pid: 21, genitore: 20, exe: "Spotify.exe".into() },
        ];
        let finestre = [(10, 100), (21, 210), (20, 200)];
        assert_eq!(finestra_del_processo("spotify.exe", &processi, &finestre), Some(210), "la prima, senza maiuscole");
        assert_eq!(finestra_del_processo("vlc.exe", &processi, &finestre), None);
        assert_eq!(finestra_del_processo("Spotify.exe", &processi, &[]), None);
    }
}
