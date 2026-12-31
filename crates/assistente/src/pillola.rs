//! La pillola: umore, aspetto (riposo, puntino, allargata che chiama) e ritaglio della finestra.
//!
//! La finestra della pillola è sempre grande quanto la pillola più grande (la bloccante) e la
//! pillola le sta al centro, attaccata in alto, quindi cambiando aspetto nulla si sposta. Per non
//! rubare clic, la finestra è ritagliata alla pillola con le orecchie (pulsanti compresi): il
//! ritaglio cresce subito quando la pillola cresce e cala solo a fine animazione.

use crate::arbitro::{Attivita, Fatto, Mostra, Rovescia};
use crate::attenzione::{livello_massimo, pixel_riempiti, Attese, AspettoPillola, Fonte, Livello, Pulsante, Voce, PULSANTE_APRI};
use crate::claude::{durata_breve, durata_parlata};
use crate::ponte::scrivi_se_cambia;
use crate::umore::Umore;
use crate::{finestre, pannello, AspettoPillolaUi, LivelloUi, Pillola, PulsanteUi, StatoPillolaUi, TonoModuloUi, UmoreUi};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// L'animazione di larghezza e altezza in pillola.slint dura 220 ms: il ritaglio cala dopo, con
/// un margine.
const DOPO_ANIMAZIONE: Duration = Duration::from_millis(260);

thread_local! {
    /// Larghezza e altezza logiche del ritaglio in vigore (le riapplica chi cambia schermo o DPI).
    static RITAGLIO: Cell<(f32, f32)> = const { Cell::new((0.0, 0.0)) };
    /// Conta i cambi d'aspetto: un restringimento rimandato vale solo se nel frattempo non ne è
    /// arrivato un altro.
    static GIRO: Cell<u64> = const { Cell::new(0) };
    /// Vero mentre la pillola è ritirata (linea): ogni ritaglio va alla linea.
    static LINEA: Cell<bool> = const { Cell::new(false) };
}

/// Tutto ciò che la pillola mostra: si riscrive solo quando cambia. Nasce dalla scelta
/// dell'arbitro (`da_mostra`, ridisegno F4, Task 6).
#[derive(Debug, Clone, PartialEq)]
pub struct VistaPillola {
    pub umore: Umore,
    /// Che cosa ha scelto l'arbitro: dà lo stato (e il tono) della pillola e la destinazione del
    /// clic (`Ponte::apertura_dalla_pillola`).
    pub mostra: Mostra,
    /// La forma per `aspetto` e `ferma`: allargata per bloccante e attenzione, col puntino se
    /// qualcosa aspetta (anche sotto l'attività o il fatto, come prima), altrimenti a riposo.
    pub aspetto: AspettoPillola,
    /// Livello del puntino o della voce allargata.
    pub livello: Livello,
    pub fonte: Fonte,
    pub testo: String,
    /// Il resto dell'attenzione, in grigio dopo il fatto (`messaggio-resto`): la prima riga del
    /// dettaglio della voce. Vuoto per le altre.
    pub resto: String,
    /// « +N» quando ci sono altri bloccanti oltre a quello mostrato (fuori dal testo tagliato).
    pub altri: String,
    /// La voce che la pillola allargata chiama (vuota altrimenti).
    pub voce_id: String,
    pub pulsanti: Vec<Pulsante>,
    /// Il permesso nella pillola allargata (ridisegno F4, Task 5): il nome della sessione e il
    /// comando (lo strumento se Claude non ha dato il riassunto). Vuoti per le altre voci.
    pub sessione: String,
    pub comando: String,
    /// Attività e fatto (ridisegno F4, Task 4 e 6): il modulo (icona e pagina del clic), il nome
    /// in grassetto e il resto in grigio, da quando lavora (cronometro) o quanto ha lavorato (il
    /// fatto), se il fatto è già stato guardato (la luce sfuma).
    pub modulo: &'static str,
    pub nome: String,
    pub dettaglio: String,
    pub dal: Option<Instant>,
    pub durata: Option<Duration>,
    pub fatto_visto: bool,
    /// G1.5: l'attività mostra la copertina al posto dell'icona del modulo (dall'attività: la
    /// Musica con un brano che ce l'ha). L'immagine la scrive il ponte, che la tiene.
    pub copertina: bool,
    /// G1.5: il nome per Narrator della copertina, che nell'attività della Musica è un pulsante
    /// (avvia/pausa): «Pausa, Yellow». Lo scrive il ponte; vuoto fuori dalla Musica, e allora la
    /// copertina non ha una zona di clic sua.
    pub nome_copertina: String,
    /// La capsula «+N» (senza spazio): gli altri bloccanti o le altre attività. `nome_altre`: le
    /// altre attività a parole, per Narrator («altre 2 attività: blog, conti»).
    pub altre: String,
    pub nome_altre: String,
    /// «Non disturbare» acceso (giro grafico, Task 4, tavola 11A): a riposo gli occhi sono
    /// socchiusi e senza bagliore, fermi. Lo scrive chi sceglie la vista (`Ponte::scegli_pillola`).
    pub non_disturbare: bool,
    /// G2 (D4, C2): il conto alla rovescia dell'attività (il Focus), copiato dall'attività: il
    /// cronometro mostra il tempo che resta invece di quello trascorso. `None` per tutto il resto.
    pub rovescia: Option<Rovescia>,
    /// H1 (D19): il fatto mostrato è di una sessione che aspetta una risposta dall'isola; il nome
    /// per Narrator lo dice («Invio per rispondere»). Lo scrive chi sceglie la vista
    /// (`Ponte::scegli_pillola`).
    pub rispondi: bool,
}

impl VistaPillola {
    pub fn riposo(umore: Umore) -> VistaPillola {
        VistaPillola {
            umore,
            mostra: Mostra::Riposo { puntino: None },
            aspetto: AspettoPillola::Riposo,
            livello: Livello::Informazione,
            fonte: Fonte::Prova,
            testo: String::new(),
            resto: String::new(),
            altri: String::new(),
            voce_id: String::new(),
            pulsanti: vec![],
            sessione: String::new(),
            comando: String::new(),
            modulo: "",
            nome: String::new(),
            dettaglio: String::new(),
            dal: None,
            durata: None,
            fatto_visto: false,
            copertina: false,
            nome_copertina: String::new(),
            altre: String::new(),
            nome_altre: String::new(),
            non_disturbare: false,
            rovescia: None,
            rispondi: false,
        }
    }

    /// Il resto del fatto senza la durata («ha finito in 3:12» → «ha finito»), per dirla a parole.
    fn resto_senza_durata(&self) -> &str {
        match (&self.mostra, self.durata) {
            (Mostra::Fatto { .. }, Some(d)) => self.dettaglio.strip_suffix(&format!(" in {}", durata_breve(d))).unwrap_or(&self.dettaglio),
            _ => &self.dettaglio,
        }
    }

    /// La voce che la pillola allargata sta chiamando.
    pub fn voce_allargata(&self) -> Option<&str> {
        match &self.aspetto {
            AspettoPillola::Allargata { voce_id, .. } => Some(voce_id),
            _ => None,
        }
    }

    /// Il puntino del livello più urgente fra le voci in attesa (nessuna: niente puntino).
    fn col_puntino(&mut self, attese: &Attese, livello: Option<Livello>) {
        if let Some(l) = livello {
            self.aspetto = AspettoPillola::Puntino;
            self.livello = l;
            self.fonte = attese.piu_urgente().map_or(Fonte::Prova, |v| v.fonte);
        }
    }

    /// La voce `v` nella pillola allargata (`ferma`: il bloccante).
    fn allargata(&mut self, v: &Voce, ferma: bool) {
        self.aspetto = AspettoPillola::Allargata { voce_id: v.id.clone(), ferma };
        self.livello = v.livello;
        self.fonte = v.fonte;
        self.testo = v.titolo.clone();
        self.voce_id = v.id.clone();
        self.pulsanti = v.pulsanti.clone();
        if let Some(d) = &v.permesso {
            self.sessione = d.sessione.clone();
            self.comando = if d.comando.is_empty() { d.strumento.clone() } else { d.comando.clone() };
        }
    }
}

/// Che cosa mostra la pillola per la scelta dell'arbitro `m`, con queste voci, attività e fatti
/// (gli stessi passati a `Arbitro::scegli`) e questo umore. Se l'elemento scelto non si trova (mai:
/// la scelta viene da questi stessi dati) la pillola resta a riposo.
pub fn da_mostra(umore: Umore, m: &Mostra, attese: &Attese, attivita: &[Attivita], fatti: &[Fatto]) -> VistaPillola {
    let mut v = VistaPillola::riposo(umore);
    let mut trovato = true;
    match m {
        Mostra::Riposo { puntino } => v.col_puntino(attese, *puntino),
        Mostra::Bloccante { voce_id, altri } => match attese.voce(voce_id) {
            Some(x) => {
                v.allargata(x, true);
                if *altri > 0 {
                    v.altri = format!(" +{altri}");
                    v.altre = format!("+{altri}");
                }
            }
            None => trovato = false,
        },
        Mostra::Attenzione { voce_id } => match attese.voce(voce_id) {
            Some(x) => {
                v.allargata(x, false);
                v.resto = x.dettaglio.lines().next().unwrap_or_default().trim().to_owned();
            }
            None => trovato = false,
        },
        Mostra::Fatto { id, visto_alle } => match fatti.iter().find(|f| &f.id == id && f.visto_alle == *visto_alle) {
            Some(f) => {
                v.modulo = f.modulo;
                v.nome = f.nome.clone();
                // «ha finito in 3:12»: senza «in», «3:12» accanto si legge come un'ora (UX A23).
                v.dettaglio = match f.durata {
                    Some(d) => format!("{} in {}", f.resto, durata_breve(d)),
                    None => f.resto.clone(),
                };
                v.durata = f.durata;
                v.fatto_visto = visto_alle.is_some();
                v.col_puntino(attese, livello_massimo(attese));
            }
            None => trovato = false,
        },
        Mostra::Attivita { id, altre } => match attivita.iter().find(|a| &a.id == id) {
            Some(a) => {
                v.modulo = a.modulo;
                v.nome = a.nome.clone();
                v.dettaglio = a.resto.clone();
                v.dal = a.dal;
                v.copertina = a.copertina;
                v.rovescia = a.rovescia;
                if !altre.is_empty() {
                    v.altre = format!("+{}", altre.len());
                    v.nome_altre = nome_altre(altre);
                }
                v.col_puntino(attese, livello_massimo(attese));
            }
            None => trovato = false,
        },
    }
    if trovato {
        v.mostra = m.clone();
    } else {
        v = VistaPillola::riposo(umore);
        v.mostra = Mostra::Riposo { puntino: livello_massimo(attese) };
        v.col_puntino(attese, livello_massimo(attese));
    }
    v
}

/// Le altre attività a parole, per Narrator: «un'altra attività: blog», «altre 2 attività: blog,
/// conti» (dalla più recente, come le dà l'arbitro).
pub fn nome_altre(altre: &[String]) -> String {
    match altre {
        [] => String::new(),
        [una] => format!("un'altra attività: {una}"),
        _ => format!("altre {} attività: {}", altre.len(), altre.join(", ")),
    }
}

/// Quanto resta di un conto alla rovescia all'istante `ora`, coi secondi **per eccesso** (Ruling 8:
/// mentre corre mai «0:00»); dopo la fine zero.
fn rimasto(r: Rovescia, ora: Instant) -> Duration {
    let d = match r {
        Rovescia::Fino(fine) => fine.saturating_duration_since(ora),
        Rovescia::Fermo(d) => d,
    };
    Duration::from_secs(d.as_secs() + u64::from(d.subsec_nanos() > 0))
}

/// Il cronometro dell'attività («3:12», da `dal` a `ora`; col conto alla rovescia del Focus il tempo
/// che resta, «42:10», fermo in pausa) e nient'altro negli altri stati: la durata del fatto è nel
/// suo testo («ha finito in 3:12»).
pub fn cronometro(v: &VistaPillola, ora: Instant) -> String {
    match v.mostra {
        Mostra::Attivita { .. } => match v.rovescia {
            Some(r) => durata_breve(rimasto(r, ora)),
            None => v.dal.map(|d| durata_breve(ora.saturating_duration_since(d))).unwrap_or_default(),
        },
        // La durata del fatto sta nel suo testo («ha finito in 3:12»), non da sola a destra.
        _ => String::new(),
    }
}

/// Il cronometro va ridisegnato al secondo (C2): la vista mostra un'attività che conta alla
/// rovescia e scorre (`Rovescia::Fino`) e la pillola si vede (`visibile`: né ritirata né nascosta).
/// Su tutti i sistemi (il Focus c'è ovunque); il passo della Musica resta `prossimo_ridisegno`.
pub fn al_secondo(v: &VistaPillola, visibile: bool) -> bool {
    visibile && matches!(v.mostra, Mostra::Attivita { .. }) && matches!(v.rovescia, Some(Rovescia::Fino(_)))
}

/// Il nome di attività e fatto per Narrator: «my-shop, Modifica, 3 minuti», «blog, ha finito»
/// (con la durata se il fatto la sa). Col conto alla rovescia (C3, composto solo qui): il nome del
/// modulo, la modalità, «in pausa» se è ferma e quanto manca, «Focus, Lavoro, mancano 42 minuti».
/// Cambia una volta al minuto, non a ogni secondo; vuoto negli altri stati.
pub fn nome_parlato(v: &VistaPillola, ora: Instant) -> String {
    if let (Mostra::Attivita { .. }, Some(r)) = (&v.mostra, v.rovescia) {
        let modulo = crate::moduli::disponibili().iter().find(|m| m.id == v.modulo).map_or(v.modulo, |m| m.nome);
        let resto = if v.dettaglio.is_empty() { String::new() } else { format!("{}, ", v.dettaglio) };
        return format!("{modulo}, {}, {resto}mancano {}", v.nome, durata_parlata(rimasto(r, ora)));
    }
    // H1 (D19): il fatto di una sessione che aspetta una risposta dall'isola dice come rispondere.
    if matches!(v.mostra, Mostra::Fatto { .. }) && v.rispondi {
        return format!("Claude ha finito, {}. Invio per rispondere.", v.nome);
    }
    let durata = match v.mostra {
        Mostra::Attivita { .. } => v.dal.map(|d| ora.saturating_duration_since(d)),
        Mostra::Fatto { .. } => v.durata,
        _ => return String::new(),
    };
    match durata {
        Some(d) if matches!(v.mostra, Mostra::Fatto { .. }) => format!("{}, {} in {}", v.nome, v.resto_senza_durata(), durata_parlata(d)),
        Some(d) => format!("{}, {}, {}", v.nome, v.dettaglio, durata_parlata(d)),
        None => format!("{}, {}", v.nome, v.dettaglio),
    }
}

/// Cronometro e nome per Narrator sulla pillola, solo se cambiano: al cambio di stato (subito,
/// non dopo un secondo) e, nell'attività, a ogni giro di `timer_attivita`.
pub fn scrivi_tempo(ui: &Pillola, v: &VistaPillola, ora: Instant) {
    scrivi_se_cambia(ui.get_cronometro(), cronometro(v, ora).into(), |t| ui.set_cronometro(t));
    scrivi_se_cambia(ui.get_nome_attivita(), nome_parlato(v, ora).into(), |t| ui.set_nome_attivita(t));
}

/// Il passo dell'avanzamento nella pillola (G1.5, D5): la linea si ridisegna al più ogni 2 s, e
/// solo mentre la Musica mostrata scorre e la pillola si vede.
#[cfg(any(windows, test))]
pub const PASSO_AVANZAMENTO: Duration = Duration::from_secs(2);

/// La vista mostra l'attività della Musica (non un suo fatto, non un'altra attività).
#[cfg(any(windows, test))]
pub fn mostra_musica(v: &VistaPillola) -> bool {
    matches!(v.mostra, Mostra::Attivita { .. }) && v.modulo == crate::moduli::MUSICA.id
}

/// L'avanzamento da scrivere nella pillola (`avanzamento`, 0..1): la `misura` della Musica solo se
/// la vista mostra la sua attività; altrimenti, o senza durata, −1 (nessuna linea).
#[cfg(any(windows, test))]
pub fn avanzamento(v: &VistaPillola, misura: Option<f32>) -> f32 {
    misura.filter(|_| mostra_musica(v)).unwrap_or(-1.0)
}

/// Fra quanto ridisegnare la linea dell'avanzamento: `PASSO_AVANZAMENTO` se la vista mostra la
/// Musica, la musica scorre (`musica::scorre`: suona con una durata) e la pillola si vede
/// (`visibile`: né ritirata né nascosta); altrimenti `None`, nessun timer.
#[cfg(any(windows, test))]
pub fn prossimo_ridisegno(v: &VistaPillola, scorre: bool, visibile: bool) -> Option<Duration> {
    (mostra_musica(v) && scorre && visibile).then_some(PASSO_AVANZAMENTO)
}

/// I pixel logici della linea dell'avanzamento larga `frazione` della pillola d'attività (−1 per
/// nessuna linea): si riscrive solo se cambiano.
#[cfg(any(windows, test))]
pub fn pixel_avanzamento(frazione: f32) -> i32 {
    if frazione < 0.0 {
        return -1;
    }
    (frazione.min(1.0) * crate::finestre::LARGHEZZA_ATTIVITA).round() as i32
}

/// L'icona di chi chiama.
pub fn icona_fonte(f: Fonte) -> Image {
    pannello::icona(match f {
        Fonte::Casa => "casa",
        Fonte::Pc => "pc",
        // L'icona di Agenti, `>_`: la stessa della barra, della carta e della pillola (A3);
        // la stella di Claude non identifica più il modulo.
        Fonte::Claude => "agenti",
        Fonte::Google | Fonte::Mail => "mail",
        Fonte::Agenda => "agenda",
        Fonte::Disco => "disco",
        Fonte::Isola | Fonte::Prova => "avviso",
    })
}

/// Il minimo garantito al nome della sessione nel bloccante, in px (come `minimo-nome-bloccante`
/// in `pillola.slint`; li confronta `geometria_bloccante_ferma_e_nome_col_minimo`). Il nome si accorcia per primo, ma non sotto questo:
/// da lì si accorcia il comando.
pub const MINIMO_NOME_BLOCCANTE: f32 = 88.0;
/// Lo spazio fra il nome e il comando nel bloccante (`fra-nome-e-resto-allerta`).
pub const SPAZIO_NOME_COMANDO: f32 = 8.0;

/// Divide lo spazio di testo `largo` (px, fra gli occhi e i pulsanti o la capsula «+N») fra il
/// nome della sessione e il comando del bloccante (decisione di Paolo, 05/12): il nome cede per
/// primo ma ne restano `MINIMO_NOME_BLOCCANTE` (ellissi solo oltre), poi cede il comando.
/// Restituisce nome e comando come si vedrebbero (accorciati con «…»; in produzione li disegna
/// Slint, qui servono ai test e all'interfaccia pattuita) e `taglia_comando`: vero se il comando
/// non ci sta intero, l'unica ragione per cui «Consenti» diventa «Apri». La misura è quella dei
/// caratteri incorporati, senza crenatura: `MARGINE` la rende prudente (in dubbio, «Apri»). La
/// garanzia vera per «Consenti» è la misura di Slint sullo stesso elemento che disegna il
/// comando (`testo-tagliato`); `imposta` le mette in OR, quindi Rust può solo aggiungere «Apri».
pub fn dividi_testo_bloccante(nome: &str, comando: &str, largo: f32) -> (String, String, bool) {
    use crate::moduli::misura::{accorcia, larghezza, Stile, MARGINE};
    let fra = if comando.is_empty() { 0.0 } else { SPAZIO_NOME_COMANDO };
    let (l_nome, l_comando) = (larghezza(nome, Stile::NomeBloccante), larghezza(comando, Stile::ComandoBloccante));
    // Al comando si tiene anche il margine di misura: nome lungo e comando che ci sta davvero
    // non danno «Apri» per un soffio di arrotondamento.
    let al_nome = l_nome.min((largo - fra - l_comando - MARGINE).max(MINIMO_NOME_BLOCCANTE.min(largo)));
    let al_comando = (largo - al_nome - fra).max(0.0);
    let taglia_comando = l_comando + MARGINE > al_comando + 0.01;
    (
        accorcia(nome, Stile::NomeBloccante, al_nome),
        accorcia(comando, Stile::ComandoBloccante, al_comando),
        taglia_comando,
    )
}

/// I pulsanti della pillola allargata: quelli della voce, ma con il testo tagliato un consenso
/// (pulsante delicato) diventa «Apri» (pannello su quella voce, testo intero, lì si decide). Nel
/// bloccante conta solo il comando (il nome della sessione può accorciarsi: non decide nulla),
/// vedi `dividi_testo_bloccante`.
pub fn pulsanti_pillola(pulsanti: &[Pulsante], testo_tagliato: bool) -> Vec<Pulsante> {
    pulsanti
        .iter()
        .map(|p| if p.delicato && testo_tagliato { Pulsante::new(PULSANTE_APRI, "Apri") } else { p.clone() })
        .collect()
}

pub fn pulsanti_ui(p: &[Pulsante]) -> ModelRc<PulsanteUi> {
    let voci: Vec<PulsanteUi> = p
        .iter()
        .map(|p| PulsanteUi { id: p.id.as_str().into(), testo: p.testo.as_str().into(), delicato: p.delicato })
        .collect();
    ModelRc::new(VecModel::from(voci))
}

fn ritaglia(ui: &Pillola, visibile: (f32, f32)) {
    RITAGLIO.with(|r| r.set(visibile));
    applica_ritaglio(ui);
}

/// Il ritaglio in vigore: la linea se ritirata, altrimenti la fascia della pillola.
fn applica_ritaglio(ui: &Pillola) {
    if LINEA.with(Cell::get) {
        finestre::ritaglia_a_linea(ui.window());
    } else {
        finestre::ritaglia_alla_pillola(ui.window(), RITAGLIO.with(Cell::get));
    }
}

/// Ritirata: la pillola diventa la linea, con clic passanti. `livello`: il più urgente in
/// attesa o dell'avanzamento (colore della linea), `None` = neutra; poi quanto è riempita (vedi
/// `attenzione::riempimento_linea`). Prima di mostrarla, così nasce già linea.
pub fn mostra_linea(ui: &Pillola, riempimento: (Option<Livello>, f32)) {
    colora_linea(ui, riempimento);
    if LINEA.with(|l| l.replace(true)) {
        return;
    }
    ui.set_ritirata(true);
    applica_ritaglio(ui);
    finestre::clic_passanti(ui.window(), true);
}

/// Colore e riempimento della linea: ognuno si riscrive solo se cambia, e il riempimento solo se
/// cambiano i pixel riempiti (un avanzamento lento non ridisegna a ogni centesimo).
pub fn colora_linea(ui: &Pillola, (livello, frazione): (Option<Livello>, f32)) {
    let colore = livello.map_or(LivelloUi::Nessuno, livello_ui);
    if ui.get_livello_linea() != colore {
        ui.set_livello_linea(colore);
    }
    if pixel_riempiti(ui.get_riempimento_linea()) != pixel_riempiti(frazione) {
        ui.set_riempimento_linea(frazione);
    }
}

/// L'umore come lo conosce l'interfaccia (pillola e pannello).
pub fn umore_ui(u: Umore) -> UmoreUi {
    match u {
        Umore::Tranquillo => UmoreUi::Tranquillo,
        Umore::Pensa => UmoreUi::Pensa,
        Umore::TiCerca => UmoreUi::TiCerca,
        Umore::Contento => UmoreUi::Contento,
        Umore::Dorme => UmoreUi::Dorme,
    }
}

/// Il livello di una voce come lo conosce l'interfaccia (colori e forme).
pub fn livello_ui(l: Livello) -> LivelloUi {
    match l {
        Livello::Bloccante => LivelloUi::Bloccante,
        Livello::Attenzione => LivelloUi::Attenzione,
        Livello::Informazione => LivelloUi::Informazione,
    }
}

/// Fine della ritirata: di nuovo la pillola, che prende i clic.
pub fn togli_linea(ui: &Pillola) {
    if !LINEA.with(|l| l.replace(false)) {
        return;
    }
    // Togliendo `WS_EX_LAYERED` Windows butta la superficie della finestra, ma Slint ridisegna
    // solo le zone cambiate (linea e pillola): ai lati della pillola, nel margine trasparente,
    // restavano due rettangoli chiari. Nascosta e rimostrata, la finestra si ridisegna tutta.
    let _ = ui.hide();
    finestre::clic_passanti(ui.window(), false);
    ui.set_ritirata(false);
    applica_ritaglio(ui);
    let _ = ui.show();
}

/// Scrive nella pillola la vista `v` (la scelta dell'arbitro): ogni proprietà solo se cambia.
/// Cronometro e nome per Narrator li scrive `scrivi_tempo`, che conosce l'ora.
pub fn imposta(ui: &Pillola, v: &VistaPillola) {
    let prima = RITAGLIO.with(Cell::get);
    let (aspetto, ferma) = match &v.aspetto {
        AspettoPillola::Riposo => (AspettoPillolaUi::Riposo, false),
        AspettoPillola::Puntino => (AspettoPillolaUi::Puntino, false),
        AspettoPillola::Allargata { ferma, .. } => (AspettoPillolaUi::Allargata, *ferma),
    };
    let allargata = aspetto == AspettoPillolaUi::Allargata;
    let testo = |s: &str| slint::SharedString::from(s);
    scrivi_se_cambia(ui.get_umore(), umore_ui(v.umore), |x| ui.set_umore(x));
    scrivi_se_cambia(ui.get_aspetto(), aspetto, |x| ui.set_aspetto(x));
    scrivi_se_cambia(ui.get_ferma(), ferma, |x| ui.set_ferma(x));
    scrivi_se_cambia(ui.get_livello(), livello_ui(v.livello), |x| ui.set_livello(x));
    scrivi_se_cambia(ui.get_messaggio(), testo(&v.testo), |x| ui.set_messaggio(x));
    scrivi_se_cambia(ui.get_messaggio_resto(), testo(&v.resto), |x| ui.set_messaggio_resto(x));
    scrivi_se_cambia(ui.get_altri(), testo(&v.altri), |x| ui.set_altri(x));
    // La capsula «+N» (gli altri bloccanti, o le altre attività), sessione e comando del permesso.
    // Prima dei pulsanti: `testo-tagliato` li misura.
    scrivi_se_cambia(ui.get_altre(), testo(&v.altre), |x| ui.set_altre(x));
    scrivi_se_cambia(ui.get_nome_altre(), testo(&v.nome_altre), |x| ui.set_nome_altre(x));
    scrivi_se_cambia(ui.get_sessione(), testo(&v.sessione), |x| ui.set_sessione(x));
    scrivi_se_cambia(ui.get_comando(), testo(&v.comando), |x| ui.set_comando(x));
    if allargata {
        scrivi_se_cambia(ui.get_icona_fonte(), icona_fonte(v.fonte), |x| ui.set_icona_fonte(x));
    }
    scrivi_se_cambia(ui.get_voce_id(), testo(&v.voce_id), |x| ui.set_voce_id(x));
    // Attività e fatto: nome, resto, icona del modulo (solo se c'è un modulo) e se il fatto è già
    // stato guardato (un fatto nuovo riparte non visto, con la luce blu).
    scrivi_se_cambia(ui.get_testo_nome(), testo(&v.nome), |x| ui.set_testo_nome(x));
    scrivi_se_cambia(ui.get_testo_resto(), testo(&v.dettaglio), |x| ui.set_testo_resto(x));
    if !v.modulo.is_empty() {
        scrivi_se_cambia(ui.get_icona_modulo(), pannello::icona(v.modulo), |x| ui.set_icona_modulo(x));
    }
    scrivi_se_cambia(ui.get_fatto_visto(), v.fatto_visto, |x| ui.set_fatto_visto(x));
    // La copertina della Musica (G1.5): se c'è e il nome per Narrator della sua zona di clic.
    scrivi_se_cambia(ui.get_con_copertina(), v.copertina, |x| ui.set_con_copertina(x));
    scrivi_se_cambia(ui.get_nome_copertina(), testo(&v.nome_copertina), |x| ui.set_nome_copertina(x));
    scrivi_se_cambia(ui.get_non_disturbare(), v.non_disturbare, |x| ui.set_non_disturbare(x));
    scrivi_pulsanti(ui, &v.pulsanti);
    // Con i pulsanti della voce la riga sa se il testo ci sta (misura sulle larghezze finali, non
    // su quelle animate): se no, il consenso diventa «Apri». Nel bloccante decide solo il
    // comando: lo dicono insieme la misura di Slint (`testo-tagliato`) e quella di Rust coi
    // caratteri incorporati (`dividi_testo_bloccante`, con margine); basta una.
    if allargata {
        let comando_tagliato = ferma && !v.sessione.is_empty() && dividi_testo_bloccante(&v.sessione, &v.comando, ui.get_spazio_allerta_testo()).2;
        scrivi_pulsanti(ui, &pulsanti_pillola(&v.pulsanti, ui.get_testo_tagliato() || comando_tagliato));
    }
    scrivi_stato(ui, stato_ui(&v.mostra));

    ritaglia_dopo_il_cambio(ui, prima);
}

/// I pulsanti della pillola, solo se diversi da quelli scritti.
fn scrivi_pulsanti(ui: &Pillola, p: &[Pulsante]) {
    let scritti = ui.get_pulsanti();
    let uguali = scritti.row_count() == p.len()
        && scritti.iter().zip(p).all(|(s, p)| s.id == p.id.as_str() && s.testo == p.testo.as_str() && s.delicato == p.delicato);
    if !uguali {
        ui.set_pulsanti(pulsanti_ui(p));
    }
}

/// I lati della pillola sono cambiati (M2, Task 4): se la pillola si allarga o si stringe, il
/// ritaglio segue come per un cambio d'aspetto (cresce subito, cala a fine animazione).
pub fn lati_cambiati(ui: &Pillola) {
    let prima = RITAGLIO.with(Cell::get);
    if prima != visibile(ui) {
        ritaglia_dopo_il_cambio(ui, prima);
    }
}

/// Dal ritaglio `prima` a quello della pillola di adesso: subito il più grande, a fine animazione
/// quello giusto (solo se nel frattempo non è arrivato un altro cambio).
fn ritaglia_dopo_il_cambio(ui: &Pillola, prima: (f32, f32)) {
    let dopo = visibile(ui);
    let giro = GIRO.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let (subito, poi) = ritagli(prima, dopo);
    ritaglia(ui, subito);
    if let Some(poi) = poi {
        let debole = ui.as_weak();
        slint::Timer::single_shot(DOPO_ANIMAZIONE, move || {
            if GIRO.with(Cell::get) != giro {
                return;
            }
            if let Some(ui) = debole.upgrade() {
                ritaglia(&ui, poi);
            }
        });
    }
}

/// Che cosa dice la pillola, dalla scelta dell'arbitro (ridisegno F4, Task 6). Il puntino è il
/// riposo.
pub fn stato_ui(m: &Mostra) -> StatoPillolaUi {
    match m {
        Mostra::Riposo { .. } => StatoPillolaUi::Riposo,
        Mostra::Bloccante { .. } => StatoPillolaUi::Bloccante,
        Mostra::Attenzione { .. } => StatoPillolaUi::Attenzione,
        Mostra::Fatto { .. } => StatoPillolaUi::Fatto,
        Mostra::Attivita { .. } => StatoPillolaUi::Attivita,
    }
}

/// Il tono della luce dal basso per uno stato: bloccante = ti aspetta (ambra), attenzione =
/// guarda presto (blu), attività = al lavoro (arancio), fatto = fatto; riposo = calmo (nessuna
/// luce).
pub fn tono_ui(stato: StatoPillolaUi) -> TonoModuloUi {
    match stato {
        StatoPillolaUi::Bloccante => TonoModuloUi::Aspetta,
        StatoPillolaUi::Attenzione => TonoModuloUi::Guarda,
        StatoPillolaUi::Attivita => TonoModuloUi::Attivo,
        StatoPillolaUi::Fatto => TonoModuloUi::Fatto,
        StatoPillolaUi::Riposo => TonoModuloUi::Calmo,
    }
}

/// Scrive `stato` e il suo `tono` nella pillola, solo se cambiano (da `imposta`).
pub fn scrivi_stato(ui: &Pillola, stato: StatoPillolaUi) {
    scrivi_se_cambia(ui.get_stato(), stato, |s| ui.set_stato(s));
    scrivi_se_cambia(ui.get_tono(), tono_ui(stato), |t| ui.set_tono(t));
}

/// Larghezza e altezza logiche della pillola con le orecchie, a fine animazione.
fn visibile(ui: &Pillola) -> (f32, f32) {
    (ui.get_larghezza_visibile(), ui.get_altezza_visibile())
}

/// Passando dal ritaglio `prima` a `dopo`: quello da applicare subito (abbastanza grande per
/// tutta l'animazione, in ogni direzione) e, se la pillola cala, quello da applicare a fine
/// animazione.
fn ritagli(prima: (f32, f32), dopo: (f32, f32)) -> ((f32, f32), Option<(f32, f32)>) {
    let subito = (prima.0.max(dopo.0), prima.1.max(dopo.1));
    (subito, (subito != dopo).then_some(dopo))
}

/// Finestra appena nata, spostata, DPI o monitor cambiati: posizione e ritaglio di nuovo.
pub fn al_cambio_schermo(ui: &Pillola) {
    finestre::scrivi_scala(&ui.global::<crate::Tema>(), ui.window().scale_factor());
    finestre::posiziona_pillola(ui.window());
    applica_ritaglio(ui);
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::arbitro::{Arbitro, Rovescia};
    use crate::attenzione::test::voce;

    /// La vista della pillola per queste voci (senza attività né fatti), dalla scelta dell'arbitro
    /// (ridisegno F4, Task 6: `vista` di prima non c'è più).
    fn vista(umore: Umore, attese: &Attese, ora: Instant) -> VistaPillola {
        let m = Arbitro::default().scegli(attese, &[], &[], &["agenti"], false, ora);
        da_mostra(umore, &m, attese, &[], &[])
    }

    #[test]
    fn la_pillola_allargata_mostra_titolo_e_pulsanti_della_voce() {
        let t = Instant::now();
        let mut a = Attese::default();
        let mut v = voce("b", Livello::Bloccante, t);
        v.pulsanti = vec![Pulsante::new("nega", "Nega"), Pulsante::new("consenti", "Consenti")];
        a.metti(v);
        a.metti(voce("i", Livello::Informazione, t));
        let vp = vista(Umore::TiCerca, &a, t);
        assert_eq!(vp.voce_allargata(), Some("b"));
        assert_eq!(vp.testo, "Titolo b");
        assert_eq!(vp.pulsanti.len(), 2);
        assert_eq!(vp.livello, Livello::Bloccante);
        // Il puntino prende il colore della voce più urgente, senza testo né pulsanti.
        a.togli("b");
        let vp = vista(Umore::Tranquillo, &a, t);
        assert_eq!(vp.aspetto, AspettoPillola::Puntino);
        assert_eq!(vp.livello, Livello::Informazione);
        assert!(vp.testo.is_empty() && vp.pulsanti.is_empty());
        assert_eq!(vista(Umore::Tranquillo, &Attese::default(), t), VistaPillola::riposo(Umore::Tranquillo));
    }

    #[test]
    fn permesso_col_testo_tagliato_nega_e_apri() {
        // Decisione A di Paolo: se il testo non si legge tutto, dalla pillola non si consente.
        let permesso = vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")];
        let tagliato = pulsanti_pillola(&permesso, true);
        assert_eq!(tagliato, vec![Pulsante::new("nega", "Nega"), Pulsante::new(PULSANTE_APRI, "Apri")]);
        assert!(tagliato.iter().all(|p| !p.delicato), "nessun consenso possibile dalla pillola");
        // Il testo ci sta: «Nega» / «Consenti» come sono.
        assert_eq!(pulsanti_pillola(&permesso, false), permesso);
        // Senza un pulsante delicato (Riprova, Archivia…) nulla cambia, tagliato o no.
        let riprova = vec![Pulsante::new("riprova", "Riprova")];
        assert_eq!(pulsanti_pillola(&riprova, true), riprova);
        assert!(pulsanti_pillola(&[], true).is_empty());
    }

    #[test]
    fn la_frazione_si_riscrive_solo_se_cambiano_i_pixel() {
        crate::test_ui::piattaforma_di_prova();
        let ui = Pillola::new().expect("pillola creata col backend di prova");
        // Linea piena di partenza (come in M1).
        assert_eq!(ui.get_riempimento_linea(), 1.0);
        colora_linea(&ui, (None, 0.5));
        assert_eq!(ui.get_riempimento_linea(), 0.5);
        // 0.5004 sono ancora 150 px: la proprieta' non si tocca.
        colora_linea(&ui, (None, 0.5004));
        assert_eq!(ui.get_riempimento_linea(), 0.5);
        // 0.51 sono 153 px: si riscrive.
        colora_linea(&ui, (None, 0.51));
        assert_eq!(ui.get_riempimento_linea(), 0.51);
    }

    #[test]
    fn stato_e_tono_dalla_scelta_dell_arbitro() {
        // Ridisegno F4, Task 6: lo stato viene dall'arbitro (prima dall'aspetto, Task 3).
        let fatto = Mostra::Fatto { id: "f".into(), visto_alle: None };
        let attivita = Mostra::Attivita { id: "x".into(), altre: vec![] };
        assert_eq!(stato_ui(&Mostra::Riposo { puntino: None }), StatoPillolaUi::Riposo);
        assert_eq!(stato_ui(&Mostra::Riposo { puntino: Some(Livello::Attenzione) }), StatoPillolaUi::Riposo, "il puntino è il riposo");
        assert_eq!(stato_ui(&Mostra::Bloccante { voce_id: "b".into(), altri: 1 }), StatoPillolaUi::Bloccante);
        assert_eq!(stato_ui(&Mostra::Attenzione { voce_id: "a".into() }), StatoPillolaUi::Attenzione);
        assert_eq!(stato_ui(&fatto), StatoPillolaUi::Fatto);
        assert_eq!(stato_ui(&attivita), StatoPillolaUi::Attivita);
        assert_eq!(tono_ui(StatoPillolaUi::Riposo), TonoModuloUi::Calmo);
        assert_eq!(tono_ui(StatoPillolaUi::Attivita), TonoModuloUi::Attivo);
        assert_eq!(tono_ui(StatoPillolaUi::Attenzione), TonoModuloUi::Guarda);
        assert_eq!(tono_ui(StatoPillolaUi::Bloccante), TonoModuloUi::Aspetta);
        assert_eq!(tono_ui(StatoPillolaUi::Fatto), TonoModuloUi::Fatto);
    }

    #[test]
    fn stato_e_tono_scritti_sulla_pillola() {
        crate::test_ui::piattaforma_di_prova();
        let ui = Pillola::new().expect("pillola creata col backend di prova");
        let t = Instant::now();
        imposta(&ui, &VistaPillola::riposo(Umore::Tranquillo));
        assert_eq!((ui.get_stato(), ui.get_tono()), (StatoPillolaUi::Riposo, TonoModuloUi::Calmo));
        let mut a = Attese::default();
        let mut v = voce("b", Livello::Bloccante, t);
        v.pulsanti = vec![Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")];
        a.metti(v);
        imposta(&ui, &vista(Umore::TiCerca, &a, t));
        assert_eq!((ui.get_stato(), ui.get_tono()), (StatoPillolaUi::Bloccante, TonoModuloUi::Aspetta));
        // L'attività scelta dall'arbitro (ridisegno F4, Task 6).
        imposta(&ui, &VistaPillola::riposo(Umore::Tranquillo));
        let at = [attivita("x", "my-shop", t)];
        let m = Arbitro::default().scegli(&Attese::default(), &at, &[], &["agenti"], false, t);
        imposta(&ui, &da_mostra(Umore::Tranquillo, &m, &Attese::default(), &at, &[]));
        assert_eq!((ui.get_stato(), ui.get_tono()), (StatoPillolaUi::Attivita, TonoModuloUi::Attivo));
    }

    fn attivita(id: &str, nome: &str, dal: Instant) -> Attivita {
        Attivita { modulo: "agenti", id: id.into(), nome: nome.into(), resto: "Modifica".into(), dal: Some(dal), iniziata: dal, copertina: false, rovescia: None }
    }

    /// G1.5: l'avanzamento della pillola vale solo per l'attività della Musica mostrata (altrimenti
    /// −1, nessuna linea); il ridisegno al passo di `PASSO_AVANZAMENTO` serve solo se la musica
    /// scorre (suona e ha una durata) e la pillola si vede; altrimenti nessun timer. La copertina
    /// della vista viene dall'attività.
    #[test]
    fn avanzamento_solo_se_visibile() {
        let t = Instant::now();
        let musica = Attivita { modulo: "musica", id: "musica".into(), nome: "Yellow".into(), resto: "Queen".into(), dal: None, iniziata: t, copertina: true, rovescia: None };
        let m = Arbitro::default().scegli(&Attese::default(), std::slice::from_ref(&musica), &[], &["agenti", "musica"], false, t);
        let v = da_mostra(Umore::Tranquillo, &m, &Attese::default(), std::slice::from_ref(&musica), &[]);
        assert!(v.copertina, "la copertina viene dall'attività");
        assert_eq!(avanzamento(&v, Some(0.25)), 0.25);
        assert_eq!(avanzamento(&v, None), -1.0, "senza durata nessuna linea (assenza ≠ zero)");
        assert_eq!(prossimo_ridisegno(&v, true, true), Some(PASSO_AVANZAMENTO));
        assert_eq!(prossimo_ridisegno(&v, true, false), None, "ritirata o nascosta: fermo");
        assert_eq!(prossimo_ridisegno(&v, false, true), None, "in pausa o senza durata: fermo");
        assert_eq!(PASSO_AVANZAMENTO, Duration::from_secs(2));

        // Un'altra attività (Claude) o il riposo: niente avanzamento, niente ridisegno.
        let at = [attivita("x", "my-shop", t)];
        let m = Arbitro::default().scegli(&Attese::default(), &at, &[], &["agenti"], false, t);
        let claude = da_mostra(Umore::Tranquillo, &m, &Attese::default(), &at, &[]);
        assert!(!claude.copertina);
        assert_eq!(avanzamento(&claude, Some(0.25)), -1.0);
        assert_eq!(prossimo_ridisegno(&claude, true, true), None);
        let riposo = VistaPillola::riposo(Umore::Tranquillo);
        assert_eq!(avanzamento(&riposo, Some(0.25)), -1.0);
        assert_eq!(prossimo_ridisegno(&riposo, true, true), None);
        // Il fatto di un modulo che si chiamasse «musica» non è l'attività: nessuna linea.
        let mut fatto = v.clone();
        fatto.mostra = Mostra::Fatto { id: "musica".into(), visto_alle: None };
        assert_eq!(avanzamento(&fatto, Some(0.25)), -1.0);
        assert_eq!(prossimo_ridisegno(&fatto, true, true), None);
    }

    /// L'attività del Focus come la dà `moduli::focus::attivita`: nome = modalità, resto vuoto in
    /// corsa e «in pausa» in pausa, il conto alla rovescia in `rovescia`.
    fn vista_focus(rovescia: Rovescia, t: Instant) -> VistaPillola {
        let resto = if matches!(rovescia, Rovescia::Fermo(_)) { "in pausa" } else { "" };
        let a = Attivita {
            modulo: "focus",
            id: "focus".into(),
            nome: "Lavoro".into(),
            resto: resto.into(),
            dal: None,
            iniziata: t,
            copertina: false,
            rovescia: Some(rovescia),
        };
        let m = Arbitro::default().scegli(&Attese::default(), std::slice::from_ref(&a), &[], &["agenti", "focus"], false, t);
        da_mostra(Umore::Tranquillo, &m, &Attese::default(), std::slice::from_ref(&a), &[])
    }

    /// C2 e Ruling 8: col conto alla rovescia il cronometro mostra il tempo che resta, coi secondi
    /// per eccesso (mai «0:00» mentre corre); fermo in pausa. Il ridisegno al secondo serve solo con
    /// la corsa che scorre mostrata e la pillola visibile; `prossimo_ridisegno` non cambia.
    #[test]
    fn rovescia_nel_cronometro() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let corre = vista_focus(Rovescia::Fino(t + s(42 * 60 + 10)), t);
        assert_eq!(corre.rovescia, Some(Rovescia::Fino(t + s(42 * 60 + 10))), "copiato da `da_mostra`");
        assert_eq!(cronometro(&corre, t), "42:10");
        assert_eq!(cronometro(&corre, t + Duration::from_millis(500)), "42:10", "per eccesso");
        assert_eq!(cronometro(&corre, t + s(42 * 60 + 10) - Duration::from_millis(300)), "0:01", "mai «0:00» mentre corre");
        assert_eq!(cronometro(&corre, t + s(43 * 60)), "0:00", "dopo la fine nulla di negativo");
        assert!(al_secondo(&corre, true));
        assert!(!al_secondo(&corre, false), "ritirata o nascosta: fermo");
        let ferma = vista_focus(Rovescia::Fermo(s(42 * 60)), t);
        assert_eq!(cronometro(&ferma, t + s(30)), "42:00");
        assert!(!al_secondo(&ferma, true), "in pausa non scorre");
        // Le altre viste non hanno conto alla rovescia: il cronometro di Claude resta com'era.
        let claude = {
            let at = [attivita("x", "my-shop", t)];
            let m = Arbitro::default().scegli(&Attese::default(), &at, &[], &["agenti"], false, t);
            da_mostra(Umore::Tranquillo, &m, &Attese::default(), &at, &[])
        };
        assert_eq!((claude.rovescia, cronometro(&claude, t + s(5))), (None, "0:05".to_owned()));
        assert!(!al_secondo(&claude, true));
        assert!(!al_secondo(&VistaPillola::riposo(Umore::Tranquillo), true));
        // Un fatto con `rovescia` scritto a mano non conta: solo l'attività.
        let mut fatto = corre.clone();
        fatto.mostra = Mostra::Fatto { id: "focus".into(), visto_alle: None };
        assert!(!al_secondo(&fatto, true));
        assert_eq!(cronometro(&fatto, t), "");
        // Il passo della linea della Musica non cambia.
        assert_eq!(prossimo_ridisegno(&corre, true, true), None);
    }

    /// C3: il nome per Narrator del Focus si compone qui: «Focus, Lavoro, mancano 42 minuti»; in
    /// pausa «Focus, Lavoro, in pausa, mancano 42 minuti».
    #[test]
    fn nome_parlato_del_focus() {
        let t = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(nome_parlato(&vista_focus(Rovescia::Fino(t + s(42 * 60)), t), t), "Focus, Lavoro, mancano 42 minuti");
        assert_eq!(nome_parlato(&vista_focus(Rovescia::Fermo(s(42 * 60)), t), t), "Focus, Lavoro, in pausa, mancano 42 minuti");
        assert_eq!(nome_parlato(&vista_focus(Rovescia::Fino(t + s(30)), t), t), "Focus, Lavoro, mancano meno di un minuto");
    }

    fn fatto(id: &str, nome: &str, finito: Instant, visto_alle: Option<Instant>) -> Fatto {
        Fatto { modulo: "agenti", id: id.into(), nome: nome.into(), resto: "ha finito".into(), durata: None, finito, visto_alle }
    }

    /// Ridisegno F4, Task 6: l'attività scelta dall'arbitro porta nella vista nome, resto, modulo,
    /// «+N» e le altre a parole (Narrator); il puntino resta se qualcosa aspetta. Cronometro e nome
    /// per Narrator vengono da `dal` (la durata parlata cambia una volta al minuto).
    #[test]
    fn attivita_dall_arbitro_con_altre_e_puntino() {
        let t = Instant::now();
        let at = [attivita("a", "blog", t), attivita("b", "conti", t + Duration::from_secs(1)), attivita("c", "my-shop", t + Duration::from_secs(2))];
        let mut a = Attese::default();
        a.metti(voce("i", Livello::Informazione, t));
        let ora = t + Duration::from_secs(194);
        let m = Arbitro::default().scegli(&a, &at, &[], &["agenti"], false, ora);
        let v = da_mostra(Umore::Tranquillo, &m, &a, &at, &[]);
        assert_eq!((v.nome.as_str(), v.dettaglio.as_str(), v.modulo), ("my-shop", "Modifica", "agenti"));
        assert_eq!((v.altre.as_str(), v.nome_altre.as_str()), ("+2", "altre 2 attività: conti, blog"));
        assert!(v.altri.is_empty(), "« +N» del bloccante vuoto nell'attività");
        assert_eq!((v.aspetto.clone(), v.livello), (AspettoPillola::Puntino, Livello::Informazione), "il puntino resta");
        assert_eq!(cronometro(&v, ora), "3:12");
        assert_eq!(nome_parlato(&v, ora), "my-shop, Modifica, 3 minuti");
        assert_eq!(nome_altre(&["blog".to_owned()]), "un'altra attività: blog");
        assert_eq!(nome_altre(&[]), "");
    }

    /// Ridisegno F4, Task 6: il fatto ha il suo nome per Narrator («blog, ha finito»), nessun
    /// cronometro senza durata (con la durata la mostra), e `fatto_visto` dice se è già guardato.
    #[test]
    fn fatto_dall_arbitro_nome_e_visto() {
        let t = Instant::now();
        let f = [fatto("f", "blog", t, None)];
        let m = Arbitro::default().scegli(&Attese::default(), &[], &f, &["agenti"], false, t);
        let v = da_mostra(Umore::Tranquillo, &m, &Attese::default(), &[], &f);
        assert_eq!(stato_ui(&v.mostra), StatoPillolaUi::Fatto);
        assert_eq!((v.nome.as_str(), v.dettaglio.as_str(), v.fatto_visto), ("blog", "ha finito", false));
        assert_eq!((cronometro(&v, t), nome_parlato(&v, t)), (String::new(), "blog, ha finito".to_owned()));
        let visto = [fatto("f", "blog", t, Some(t))];
        let m = Arbitro::default().scegli(&Attese::default(), &[], &visto, &["agenti"], false, t);
        assert!(da_mostra(Umore::Tranquillo, &m, &Attese::default(), &[], &visto).fatto_visto);
        let con_durata = [Fatto { durata: Some(Duration::from_secs(254)), ..fatto("f", "blog", t, None) }];
        let m = Arbitro::default().scegli(&Attese::default(), &[], &con_durata, &["agenti"], false, t);
        let v = da_mostra(Umore::Tranquillo, &m, &Attese::default(), &[], &con_durata);
        // UX A23: «ha finito in 4:14», la durata nel testo e non da sola a destra.
        assert_eq!(v.dettaglio, "ha finito in 4:14");
        assert_eq!((cronometro(&v, t), nome_parlato(&v, t)), (String::new(), "blog, ha finito in 4 minuti".to_owned()));
    }

    /// H1, D19: il fatto di una sessione che aspetta una risposta dall'isola lo dice a Narrator;
    /// senza `rispondi` la frase resta quella di sempre.
    #[test]
    fn nome_parlato_con_risposta() {
        let t = Instant::now();
        let f = [fatto("f", "my-shop", t, None)];
        let m = Arbitro::default().scegli(&Attese::default(), &[], &f, &["agenti"], false, t);
        let mut v = da_mostra(Umore::Tranquillo, &m, &Attese::default(), &[], &f);
        assert!(!v.rispondi, "di serie no");
        assert_eq!(nome_parlato(&v, t), "my-shop, ha finito");
        v.rispondi = true;
        assert_eq!(nome_parlato(&v, t), "Claude ha finito, my-shop. Invio per rispondere.");
    }

    /// Giro grafico, Task 4 (A4): il nome della sessione ha un minimo garantito (88 px, ellissi
    /// solo oltre) e cede per primo; il comando prende il resto.
    #[test]
    fn nome_ha_un_minimo_garantito() {
        use crate::moduli::misura::{larghezza, Stile};
        // Spazio abbondante: tutto intero, niente «Apri».
        let (n, c, taglia) = dividi_testo_bloccante("progetto-alfa", "npm test", 302.0);
        assert_eq!((n.as_str(), c.as_str(), taglia), ("progetto-alfa", "npm test", false));
        // Poco spazio: il nome cede ma resta almeno MINIMO_NOME_BLOCCANTE (quando ne ha tanti),
        // il comando prende il resto.
        let lungo = "progetto-con-un-nome-molto-lungo";
        let (n, _, _) = dividi_testo_bloccante(lungo, "ls", 120.0);
        assert!(larghezza(&n, Stile::NomeBloccante) >= MINIMO_NOME_BLOCCANTE - 8.0, "il nome ha il suo minimo: {n}");
        assert!(n.ends_with('…'), "ellissi solo oltre: {n}");
        // Un comando che ci sta con il nome al minimo: nome accorciato, comando intero, «Consenti».
        let comando = "npm test -- app";
        let (n, c, taglia) = dividi_testo_bloccante(lungo, comando, 230.0);
        assert_eq!((c.as_str(), taglia), (comando, false));
        assert!(larghezza(&n, Stile::NomeBloccante) >= MINIMO_NOME_BLOCCANTE - 8.0, "{n}");
    }

    /// «Apri» solo se è il comando a non starci (decisione di Paolo, 05/12).
    #[test]
    fn apri_solo_se_il_comando_non_ci_sta() {
        let lungo = "x".repeat(80);
        let (_, c, taglia) = dividi_testo_bloccante("blog", &lungo, 302.0);
        assert!(taglia && c.ends_with('…'), "un comando di 80 caratteri non ci sta: {c}");
        let permesso = [Pulsante::new("nega", "Nega"), Pulsante::delicato("consenti", "Consenti")];
        let p = pulsanti_pillola(&permesso, taglia);
        assert_eq!(p[1], Pulsante::new(PULSANTE_APRI, "Apri"));
        // Un nome lunghissimo con un comando corto: il nome si taglia, il comando ci sta.
        let (n, c, taglia) = dividi_testo_bloccante(&"n".repeat(60), "ls", 302.0);
        assert!(n.ends_with('…') && c == "ls" && !taglia);
        assert_eq!(pulsanti_pillola(&permesso, taglia)[1].testo, "Consenti");
        // Senza spazio non c'è nulla da dire e il comando non ci sta.
        assert!(dividi_testo_bloccante("blog", "ls", 0.0).2);
    }

    /// «Non disturbare» e il fatto «in» (Task 4): la vista riposa senza segno finché Ponte non
    /// lo scrive, e `imposta` lo porta a Slint solo se cambia.
    #[test]
    fn non_disturbare_nella_vista() {
        let mut v = VistaPillola::riposo(Umore::Tranquillo);
        assert!(!v.non_disturbare);
        v.non_disturbare = true;
        crate::test_ui::piattaforma_di_prova();
        let ui = Pillola::new().expect("pillola creata col backend di prova");
        imposta(&ui, &v);
        assert!(ui.get_non_disturbare());
        imposta(&ui, &VistaPillola::riposo(Umore::Tranquillo));
        assert!(!ui.get_non_disturbare());
    }

    /// Il nome della sessione (col titolo, se c'è) è il nome dell'attività e di Narrator (prima in
    /// `claude::nome_attivita`, test `il_nome_per_narrator_dice_il_titolo_solo_se_c_e`).
    #[test]
    fn il_nome_per_narrator_dice_il_titolo_della_sessione() {
        use claude_hook::evento::{EventoHook, TipoEvento};
        let t = Instant::now();
        let mut s = claude_hook::sessioni::Sessioni::new();
        let e = EventoHook {
            sessione: "a".into(),
            tipo: TipoEvento::PreToolUse,
            cartella: "bin".into(),
            strumento: Some("Edit".into()),
            notifica: None,
            errore: None,
            riassunto: None,
        };
        let _ = s.ricevi(&e, t);
        let ora = t + Duration::from_secs(192);
        let nome = |s: &claude_hook::sessioni::Sessioni| {
            let at = crate::claude::attivita_di_agenti(s, ora);
            let m = Arbitro::default().scegli(&Attese::default(), &at, &[], &["agenti"], false, ora);
            nome_parlato(&da_mostra(Umore::Tranquillo, &m, &Attese::default(), &at, &[]), ora)
        };
        assert_eq!(nome(&s), "bin, Modifica, 3 minuti");
        s.imposta_titolo("a", Some("Sistemare il restyle"));
        assert_eq!(nome(&s), "Sistemare il restyle, Modifica, 3 minuti");
    }

    #[test]
    fn il_ritaglio_cresce_subito_e_cala_a_fine_animazione() {
        // A riposo → che chiama: cresce subito in tutte e due le direzioni.
        assert_eq!(ritagli((140.0, 48.0), (416.0, 52.0)), ((416.0, 52.0), None));
        // Che chiama → riposo: resta grande per l'animazione, poi cala.
        assert_eq!(ritagli((416.0, 52.0), (140.0, 48.0)), ((416.0, 52.0), Some((140.0, 48.0))));
        // Uguale: nulla da rimandare.
        assert_eq!(ritagli((140.0, 48.0), (140.0, 48.0)), ((140.0, 48.0), None));
        // Più larga ma più bassa: subito la più grande in ogni direzione, poi quella giusta.
        assert_eq!(ritagli((140.0, 56.0), (416.0, 52.0)), ((416.0, 56.0), Some((416.0, 52.0))));
    }
}
