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

    /// Una lettura del servizio media all'istante `ora`. Il brano prende titolo e artista (ripuliti
    /// e corti, `musica::testo_del_brano`), l'id dell'app così com'è (D7 lo controlla da sé),
    /// riproduzione e tempo; `dal` cambia solo se cambia la riproduzione (o se prima non c'era
    /// nulla). Una lettura di passaggio (Windows cambia sorgente: `riproduzione` vale `None`) tiene
    /// la riproduzione di prima solo se l'app è la stessa (fermo se non c'era un brano o se l'app è
    /// un'altra) e, se il brano è lo stesso, anche il tempo: la carta non passa a «Riproduci», la pillola non perde l'attività e l'avanzamento non
    /// riparte (revisione finale M1). Una copertina nuova si converte una volta; un brano senza
    /// copertina non tiene quella di prima.
    pub fn leggi(&mut self, lettura: Option<LetturaMedia>, ora: Instant) {
        self.letto = true;
        let Some(l) = lettura else {
            self.brano = None;
            self.copertina = None;
            return;
        };
        // Testi di altre app (e di qualunque sito): ripuliti e corti prima di ogni uso (I2).
        let (titolo, artista) = (musica::testo_del_brano(&l.titolo), musica::testo_del_brano(&l.artista));
        let tempo = l.tempo.map(|(posizione, durata)| Tempo { posizione, durata, letto_alle: ora });
        let (riproduzione, tempo) = match (l.riproduzione, &self.brano) {
            (Some(r), _) => (r, tempo),
            // Il passaggio vale solo per la stessa app (revisione delle correzioni M2): un'altra app
            // non eredita la riproduzione di quella di prima.
            (None, Some(b)) if b.app_id == l.app_id => {
                let stesso = b.titolo == titolo && b.artista == artista;
                (b.riproduzione, if stesso { b.tempo } else { tempo })
            }
            (None, _) => (musica::Riproduzione::Ferma, tempo),
        };
        let dal = match &self.brano {
            Some(b) if b.riproduzione == riproduzione => b.dal,
            _ => ora,
        };
        self.copertina = match l.copertina {
            Some(c) => match self.copertina.take() {
                Some((vecchia, immagine)) if vecchia == c => Some((vecchia, immagine)),
                _ => immagine(&c).map(|i| (c, i)),
            },
            None => None,
        };
        self.brano = Some(Brano {
            titolo,
            artista,
            app_id: l.app_id,
            riproduzione,
            dal,
            tempo,
            copertina: self.copertina.is_some(),
        });
    }

    /// La copertina del brano di adesso, se ce l'ha (per la pillola, G1.5).
    pub fn copertina(&self) -> Option<slint::Image> {
        self.brano.as_ref().filter(|b| b.copertina)?;
        self.copertina.as_ref().map(|(_, i)| i.clone())
    }

    /// Il nome per Narrator della copertina nella pillola («Pausa, Yellow»), se c'è un brano.
    pub fn nome_copertina(&self) -> Option<String> {
        self.brano.as_ref().map(musica::nome_copertina)
    }

    /// Quanto del brano è passato all'istante `ora` (0..1), se Windows ne dice la durata.
    pub fn avanzamento(&self, ora: Instant) -> Option<f32> {
        let b = self.brano.as_ref()?;
        b.tempo.as_ref().and_then(|t| musica::avanzamento(t, b.riproduzione == musica::Riproduzione::Suona, ora))
    }

    /// Il brano avanza da solo (suona con una durata): la linea della pillola va ridisegnata.
    pub fn scorre(&self) -> bool {
        self.brano.as_ref().is_some_and(musica::scorre)
    }

    /// L'id dell'app che suona (o suonava), se c'è un brano.
    pub fn app_id(&self) -> Option<&str> {
        self.brano.as_ref().map(|b| b.app_id.as_str())
    }

    /// G2.4, D6: solo pausa, e solo se il brano suona e il servizio è acceso (avvia/pausa è un
    /// commutatore e farebbe partire una musica ferma). L'esito torna con la lettura seguente.
    pub fn pausa(&self) {
        if let (Some(s), Some(b)) = (&self.servizio, &self.brano) {
            if b.riproduzione == musica::Riproduzione::Suona {
                s.comanda(ComandoMedia::Pausa);
            }
        }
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

    /// G2.4: la pausa della musica chiesta da una modalità del Focus (il Sonno), solo se il brano
    /// suona; con la Musica spenta o senza sessione nulla. La chiama `EffettiIsola`, fuori da ogni
    /// prestito di `moduli_vivi` (D26).
    pub(crate) fn musica_pausa(&self) {
        if let Some(m) = self.musica() {
            m.pausa();
        }
    }

    /// La copertina del brano di adesso (per la pillola, G1.5).
    pub fn musica_copertina(&self) -> Option<slint::Image> {
        let mut m = self.musica()?;
        m.dimentica_se_vecchio(Instant::now());
        m.copertina()
    }

    /// G1.5: il clic (o l'azione di Narrator) sulla copertina della pillola. Lo stesso comando del
    /// bottone della carta, uno per clic; va chiamata solo subito dopo il gesto dell'utente.
    pub fn copertina_premuta(&self) {
        self.azione_modulo(MUSICA.id, AVVIA_PAUSA);
    }

    /// Il nome per Narrator della copertina nella pillola (vuoto senza brano).
    pub(super) fn musica_nome_copertina(&self) -> String {
        self.musica().and_then(|m| m.nome_copertina()).unwrap_or_default()
    }

    /// La copertina nella pillola (G1.5), solo se cambia: quella del brano se la vista la mostra,
    /// altrimenti nessuna (l'immagine vecchia non resta in memoria nella pillola). La pillola
    /// nascosta non si tocca: si riscrive quando ricompare.
    pub(super) fn scrivi_copertina_pillola(&self) {
        let Some(ui) = self.pillola.upgrade().filter(|p| p.get_attiva()) else { return };
        let con = self.mostrato.borrow().as_ref().is_some_and(|v| v.copertina);
        let immagine = if con { self.musica_copertina().unwrap_or_default() } else { slint::Image::default() };
        // Per Slint due immagini vuote non sono mai uguali (`ImageInner::None`): «nessuna» contro
        // «nessuna» non si riscrive.
        let vuota = |i: &slint::Image| i.size().width == 0;
        let attuale = ui.get_copertina();
        if !(vuota(&attuale) && vuota(&immagine)) {
            super::scrivi_se_cambia(attuale, immagine, |i| ui.set_copertina(i));
        }
    }

    /// Il passo del timer dell'attività per l'avanzamento della Musica (G1.5, D5): `PASSO_AVANZAMENTO`
    /// (col margine delle sveglie) se la pillola mostra la Musica, la musica scorre e la pillola si
    /// vede; altrimenti `None`.
    pub(super) fn passo_avanzamento(&self) -> Option<Duration> {
        let scorre = self.musica().is_some_and(|m| m.scorre());
        let v = self.mostrato.borrow();
        crate::pillola::prossimo_ridisegno(v.as_ref()?, scorre, self.pillola_mostrata.get()).map(|p| p + super::MARGINE_SVEGLIA)
    }

    /// L'avanzamento nella pillola (G1.5, D5), solo se cambiano i pixel della linea: subito se la
    /// linea compare o sparisce o se è appena cambiata la vista (`avanzamento_alle` vuoto); per il
    /// solo scorrere del tempo (timer o letture del servizio media) al più ogni `PASSO_AVANZAMENTO`.
    pub(super) fn scrivi_avanzamento_pillola(&self, ui: &crate::Pillola, ora: Instant) {
        use crate::pillola::{avanzamento, mostra_musica, pixel_avanzamento, PASSO_AVANZAMENTO};
        let nuovo = {
            let v = self.mostrato.borrow();
            let Some(v) = v.as_ref() else { return };
            let misura = if mostra_musica(v) { self.musica().and_then(|m| m.avanzamento(ora)) } else { None };
            avanzamento(v, misura)
        };
        let vecchio = ui.get_avanzamento();
        if pixel_avanzamento(vecchio) == pixel_avanzamento(nuovo) {
            return;
        }
        let solo_tempo = vecchio >= 0.0 && nuovo >= 0.0;
        let recente = self.avanzamento_alle.get().is_some_and(|t| ora.saturating_duration_since(t) < PASSO_AVANZAMENTO);
        if solo_tempo && recente {
            return;
        }
        ui.set_avanzamento(nuovo);
        self.avanzamento_alle.set(Some(ora));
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
    use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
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

    /// I moduli di Windows, uguali su ogni sistema (C4: il Focus dopo Agenti).
    fn registro_con_musica() -> crate::moduli::registro::Registro {
        crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &FOCUS, &MUSICA, &CASA, &PC, &COLLEGAMENTI])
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
            riproduzione: Some(riproduzione),
            tempo: None,
            copertina: None,
        }
    }

    /// Una lettura presa mentre Windows cambia la sorgente (Changing).
    fn in_cambio(titolo: &str) -> LetturaMedia {
        LetturaMedia { riproduzione: None, ..lettura(titolo, Riproduzione::Ferma) }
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
        // Nel registro c'è anche il Focus (C4), che qui non è installato e aspetta.
        assert_eq!(p.registro().in_attesa_di_dati(), 2, "la Musica non ha ancora letto");
        p.musica_letta(None);
        assert_eq!(p.registro().in_attesa_di_dati(), 1, "una lettura senza sessione è un dato");
        assert_eq!(pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| m.sec.to_string()).as_deref(), Some("Niente in riproduzione"));
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        assert_eq!(titolo_carta(&pn, "musica").as_deref(), Some("Yellow"));
        assert_eq!(p.registro().ordine_id()[..3], ["agenti", "focus", "musica"]);
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "musica"), "{:?}", mostra(&p));
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.nome.as_str(), v.dettaglio.as_str()), ("musica", "Yellow", "Queen"));
        // La Musica non ha pagina: il clic sulla pillola apre la Panoramica, dove sta la sua carta.
        assert_eq!(p.apertura_dalla_pillola(true), crate::ponte::DallaPillola::Panoramica);
    }

    /// Revisione finale, I2: titolo e artista vengono da altre app e da qualunque sito
    /// (`navigator.mediaSession`): a capo, direzione del testo e larghezza zero non arrivano né alla
    /// carta né alla pillola né ai nomi per Narrator, e un titolo enorme si taglia.
    #[test]
    fn titolo_e_artista_ripuliti_e_corti() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let pn = pannello(&p);
        let carta = |pn: &Pannello| pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| (m.titolo.to_string(), m.sec.to_string(), m.narratore.to_string())).expect("la carta");
        let sporco = |t: &str| t.chars().any(|c| c.is_control() || matches!(c, '\u{202E}' | '\u{200B}'));
        p.musica_letta(Some(LetturaMedia { artista: "Qu\u{200B}een\r\n".into(), ..lettura("A\nB\u{202E}C", Riproduzione::Suona) }));
        let (titolo, sec, narratore) = carta(&pn);
        assert_eq!((titolo.as_str(), sec.as_str()), ("A BC", "Queen · Spotify"));
        assert!(!sporco(&narratore) && narratore.contains("A BC"), "{narratore:?}");
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.nome.as_str(), v.dettaglio.as_str()), ("A BC", "Queen"));
        assert_eq!(pillola.get_nome_copertina(), "Pausa, A BC");

        p.musica_letta(Some(LetturaMedia { artista: "y".repeat(10_000), ..lettura(&"x".repeat(10_000), Riproduzione::Suona) }));
        let (_, _, narratore) = carta(&pn);
        assert!(narratore.chars().count() < 600, "nome per Narrator corto: {}", narratore.chars().count());
        assert!(pillola.get_nome_copertina().chars().count() <= "Pausa, ".len() + crate::moduli::musica::LUNGHEZZA_TESTO);

        // Un titolo di soli caratteri invisibili è un titolo che manca.
        p.musica_letta(Some(lettura("\u{200B}\u{202E}\n", Riproduzione::Suona)));
        assert_eq!(pillola.get_nome_copertina(), "Pausa, Brano senza titolo");
    }

    /// Revisione finale M1, prova automatica (punti 1 e 2): alla sostituzione della sorgente Windows
    /// passa per Changing (~340 ms), prima col titolo vecchio e poi con quello nuovo. Carta e pillola
    /// tengono la riproduzione di prima: mai «Riproduci», l'attività resta, `dal` non riparte e,
    /// finché il brano è lo stesso, nemmeno l'avanzamento (la linea del tempo di Windows in quel
    /// momento può valere zero).
    #[test]
    fn cambio_di_sorgente_tiene_la_riproduzione() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let pn = pannello(&p);
        let s = Duration::from_secs;
        let t = Instant::now();
        let azione = |pn: &Pannello| pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| m.azione_testo.to_string());
        let dal = |p: &Ponte| p.musica().and_then(|m| m.brano.as_ref().map(|b| (b.riproduzione, b.dal)));
        let tempo = |p: &Ponte| p.musica().and_then(|m| m.brano.as_ref().and_then(|b| b.tempo));
        p.musica_letta_alle(Some(LetturaMedia { tempo: Some((s(60), s(240))), ..lettura("A", Riproduzione::Suona) }), t);
        let (prima, tempo_prima) = (dal(&p), tempo(&p));
        assert_eq!(azione(&pn).as_deref(), Some("Pausa"));
        let nuovo = LetturaMedia { tempo: Some((s(0), s(360))), ..in_cambio("C") };
        for (passo, l) in [(1, in_cambio("A")), (2, nuovo)] {
            p.musica_letta_alle(Some(l), t + Duration::from_millis(100 * passo));
            assert_eq!(azione(&pn).as_deref(), Some("Pausa"), "passo {passo}: mai «Riproduci»");
            assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "musica"), "passo {passo}: {:?}", mostra(&p));
            assert_eq!(dal(&p), prima, "passo {passo}: suona dallo stesso istante");
            if passo == 1 {
                assert_eq!(tempo(&p), tempo_prima, "stesso brano: l'avanzamento non riparte");
            } else {
                // Brano diverso: il tempo è quello della lettura, non quello del brano di prima.
                let t = tempo(&p).expect("il tempo della lettura");
                assert_eq!((t.posizione, t.durata), (s(0), s(360)), "passo {passo}: non il tempo di A");
            }
        }
        assert_eq!(titolo_carta(&pn, "musica").as_deref(), Some("C"), "il titolo nuovo arriva lo stesso");
        p.musica_letta_alle(Some(lettura("C", Riproduzione::Suona)), t + s(1));
        assert_eq!(dal(&p), prima);
        // Senza un brano di prima, un Changing non suona: è fermo.
        p.musica_letta(None);
        p.musica_letta(Some(in_cambio("D")));
        assert_eq!(dal(&p).map(|(r, _)| r), Some(Riproduzione::Ferma));
        assert_eq!(azione(&pn).as_deref(), Some("Riproduci"));
    }

    /// Revisione delle correzioni M2: lo stato di passaggio di un'altra app non eredita la
    /// riproduzione di quella di prima: vale fermo.
    #[test]
    fn changing_di_un_altra_app_vale_fermo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let pn = pannello(&p);
        let t = Instant::now();
        p.musica_letta_alle(Some(lettura("A", Riproduzione::Suona)), t);
        let altra = LetturaMedia { app_id: "Altra.exe".into(), ..in_cambio("A") };
        p.musica_letta_alle(Some(altra), t + Duration::from_millis(100));
        let b = p.musica().and_then(|m| m.brano.as_ref().map(|b| b.riproduzione));
        assert_eq!(b, Some(Riproduzione::Ferma), "un'altra app: Changing non eredita «suona»");
        let azione = pn.get_moduli().iter().find(|m| m.id == "musica").map(|m| m.azione_testo.to_string());
        assert_eq!(azione.as_deref(), Some("Riproduci"));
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

    /// G2.4, D6: la pausa del Focus va al servizio solo se il brano suona: in pausa, fermo, senza
    /// sessione o con la Musica spenta nessun comando (mai un avvia/pausa).
    #[test]
    fn pausa_solo_se_suona() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let fatti = con_musica(&p);
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        p.musica_pausa();
        assert_eq!(*fatti.borrow(), ["avvia", "Pausa"]);
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Pausa)));
        p.musica_pausa();
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Ferma)));
        p.musica_pausa();
        p.musica_letta(None);
        p.musica_pausa();
        assert_eq!(*fatti.borrow(), ["avvia", "Pausa"], "in pausa, fermo o senza sessione nulla");
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        p.cambia_modulo_attivo("musica", false);
        p.musica_pausa();
        assert_eq!(*fatti.borrow(), ["avvia", "Pausa", "ferma"], "Musica spenta: nulla");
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
        p.pannello_chiuso();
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

    /// G1.5: la pillola sull'attività della Musica ha la copertina (l'immagine del ponte) e il nome
    /// per Narrator della copertina, composto in Rust con la parola dell'azione della carta
    /// («Pausa, Yellow» mentre suona, «Riproduci, Yellow» in pausa). Un brano nuovo con un'altra
    /// copertina la cambia anche se la vista resta «con copertina»; un brano senza la toglie.
    #[test]
    fn copertina_e_nome_nella_pillola() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        p.musica_letta(Some(LetturaMedia { copertina: Some(copertina()), ..lettura("Yellow", Riproduzione::Suona) }));
        assert!(pillola.get_con_copertina());
        let c = pillola.get_copertina();
        assert_eq!((c.size().width, c.size().height), (64, 64));
        assert_eq!(pillola.get_nome_copertina(), "Pausa, Yellow");
        p.musica_letta(Some(LetturaMedia { copertina: Some(copertina()), ..lettura("Yellow", Riproduzione::Pausa) }));
        assert_eq!(pillola.get_nome_copertina(), "Riproduci, Yellow", "in pausa il clic riprende");
        // Stesso titolo, copertina diversa: l'immagine si riscrive.
        let prima = pillola.get_copertina();
        let altra = Copertina { lato: 64, bgra: vec![10; 64 * 64 * 4] };
        p.musica_letta(Some(LetturaMedia { copertina: Some(altra), ..lettura("Yellow", Riproduzione::Pausa) }));
        assert!(pillola.get_copertina() != prima, "la copertina nuova arriva nella pillola");
        p.musica_letta(Some(lettura("B", Riproduzione::Suona)));
        assert!(!pillola.get_con_copertina(), "B non ha copertina");
        assert_eq!(pillola.get_copertina().size().width, 0, "e quella di prima non resta in memoria nella pillola");
        assert_eq!(pillola.get_nome_copertina(), "Pausa, B");
        // A riposo nessun nome per la copertina.
        p.musica_letta(None);
        assert_eq!(pillola.get_nome_copertina(), "");
    }

    /// G1.5: il clic sulla copertina della pillola passa dallo stesso comando della carta, uno per
    /// clic.
    #[test]
    fn copertina_premuta_un_comando() {
        let (_s, p, pillola, _d) = ponte_di_prova();
        let fatti = con_musica(&p);
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        pillola.invoke_copertina_premuta();
        assert_eq!(*fatti.borrow(), ["avvia", "AvviaPausa"], "un clic, un comando");
        pillola.invoke_copertina_premuta();
        assert_eq!(*fatti.borrow(), ["avvia", "AvviaPausa", "AvviaPausa"]);
    }

    /// G1.5, D5: l'avanzamento della pillola si scrive subito al cambio (brano nuovo, pausa, la
    /// pillola che ricompare) e, per le sole letture del tempo, al più ogni `PASSO_AVANZAMENTO`.
    /// Senza durata nessuna linea.
    #[test]
    fn avanzamento_nella_pillola_al_passo() {
        use crate::pillola::PASSO_AVANZAMENTO;
        let (_s, p, pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let s = Duration::from_secs;
        let t = Instant::now();
        let con_tempo = |titolo: &str, pos: u64, r: Riproduzione| LetturaMedia { tempo: Some((s(pos), s(200))), ..lettura(titolo, r) };
        p.musica_letta_alle(Some(con_tempo("Yellow", 50, Riproduzione::Suona)), t);
        assert_eq!(pillola.get_avanzamento(), 0.25);
        p.musica_letta_alle(Some(con_tempo("Yellow", 100, Riproduzione::Suona)), t + s(1));
        assert_eq!(pillola.get_avanzamento(), 0.25, "entro 2 s una lettura del tempo non ridisegna");
        p.segui_attivita(t + PASSO_AVANZAMENTO);
        assert_eq!(pillola.get_avanzamento(), 0.505, "al passo sì (100 s letti a t + 1, più 1 s che suona)");
        p.musica_letta_alle(Some(con_tempo("Altro", 100, Riproduzione::Suona)), t + PASSO_AVANZAMENTO + s(1));
        assert_eq!(pillola.get_avanzamento(), 0.5, "brano nuovo: subito");
        p.musica_letta_alle(Some(con_tempo("Altro", 120, Riproduzione::Pausa)), t + PASSO_AVANZAMENTO + s(1));
        assert_eq!(pillola.get_avanzamento(), 0.6, "pausa: subito");
        // La pillola nascosta non si tocca; ricomparsa, si riscrive subito.
        p.pillola_visibile(false);
        p.musica_letta_alle(Some(con_tempo("Altro", 160, Riproduzione::Pausa)), t + PASSO_AVANZAMENTO + s(2));
        assert_eq!(pillola.get_avanzamento(), 0.6, "nascosta: niente");
        p.pillola_visibile(true);
        assert_eq!(pillola.get_avanzamento(), 0.8, "ricomparsa: subito");
        p.musica_letta(Some(lettura("Senza durata", Riproduzione::Suona)));
        assert_eq!(pillola.get_avanzamento(), -1.0, "senza durata nessuna linea");
    }

    /// G1.5, D5: lo stesso timer dell'attività fa il passo dell'avanzamento: 2 s (col margine)
    /// mentre la Musica mostrata scorre e la pillola si vede; fermo in pausa, senza durata,
    /// ritirata o nascosta; 1 s quando la pillola torna sul cronometro di Claude.
    #[test]
    fn timer_dell_avanzamento_solo_se_serve() {
        use crate::pillola::PASSO_AVANZAMENTO;
        use claude_hook::evento::{EventoHook, TipoEvento};
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _fatti = con_musica(&p);
        let s = Duration::from_secs;
        let con_tempo = |r: Riproduzione| LetturaMedia { tempo: Some((s(50), s(200))), ..lettura("Yellow", r) };
        assert!(!p.timer_attivita.running(), "niente che suona: nessun timer");
        p.musica_letta(Some(con_tempo(Riproduzione::Suona)));
        assert!(p.timer_attivita.running());
        assert_eq!(p.timer_attivita.interval(), PASSO_AVANZAMENTO + MARGINE_SVEGLIA);
        p.musica_letta(Some(con_tempo(Riproduzione::Pausa)));
        assert!(!p.timer_attivita.running(), "in pausa la linea non si muove");
        p.musica_letta(Some(lettura("Yellow", Riproduzione::Suona)));
        assert!(!p.timer_attivita.running(), "senza durata non c'è linea");
        p.musica_letta(Some(con_tempo(Riproduzione::Suona)));
        assert!(p.timer_attivita.running());
        p.pillola_visibile(false);
        assert!(!p.timer_attivita.running(), "ritirata o nascosta: fermo");
        p.pillola_visibile(true);
        assert!(p.timer_attivita.running());

        // Claude al lavoro passa davanti (ordine predefinito): il cronometro al secondo; finita la
        // sessione la Musica torna, col suo passo.
        let ev = |tipo| EventoHook {
            sessione: "a".into(),
            tipo,
            cartella: "cartella-a".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        };
        p.claude_evento(ev(TipoEvento::UserPromptSubmit), 1, Instant::now());
        assert_eq!(p.timer_attivita.interval(), Duration::from_secs(1), "il cronometro di Claude");
        p.claude_evento(ev(TipoEvento::SessionEnd), 2, Instant::now());
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "musica"), "{:?}", mostra(&p));
        assert!(p.timer_attivita.running());
        assert_eq!(p.timer_attivita.interval(), PASSO_AVANZAMENTO + MARGINE_SVEGLIA, "di nuovo il passo della Musica");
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
