//! L'aggiornamento visto da `main` (H4, spec §5.5): che cosa fare all'avvio, all'uscita, e quando la
//! versione nuova può dire di essere sana. Lo scambio dei file è nel crate `aggiornamento`; qui ci
//! sono le decisioni, e `main` le mette in fila.
//!
//! **All'avvio**, presa l'istanza unica e prima di ogni finestra: si chiude lo scambio rimasto aperto,
//! poi si installa la versione lasciata per il prossimo avvio. Chi trova uno scambio in corso esce:
//! un'isola la sta già aprendo chi scambia.
//!
//! **All'uscita**, a servizi spenti: se è stato chiesto si installa; se la versione nuova non resta si
//! riavvia quella di prima, che dagli argomenti sa che cosa è successo.
//!
//! **La versione in prova** (`--dopo-aggiornamento`) non tocca né i file né `aggiornamento.json`:
//! comanda chi l'ha avviata, finché lei non ha detto di essere sana e per 5 secondi ancora.
//!
//! Tutto questo è spento, senza leggere né scrivere niente, quando `inerte` dà un motivo: senza
//! chiavi pubbliche, in prova, per una copia di sviluppo e fuori da Windows.

use super::istanza::{self, Istanza};
use crate::avvio::cartella_locale;
use casa_core::config::{cartella_config, ConfigStore};
use aggiornamento::{
    di_sviluppo, pulisci, riprendi, salva_esito, Cartelle, ErroreScambio, EsitoInstalla, EventoSano,
    Installazione, NonScritto, RinominaVera, Ripresa, Stato, Versione, ARGOMENTO, CHIAVI, FILE, FIRMA, MANIFEST,
};
use std::cell::Cell;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Con questo la versione vecchia sa che quella nuova non è rimasta, e quale era.
const FALLITO: &str = "--aggiornamento-fallito";
/// Accanto a `FALLITO`: perché, come parola di `MOTIVI`.
const MOTIVO: &str = "--motivo";
/// Accanto a `FALLITO`: la versione nuova non si è lasciata fermare.
const NUOVA_VIVA: &str = "--nuova-viva";

/// Quanto si aspetta che la versione nuova si dica sana (spec §5.5, 4f).
const LIMITE: Duration = Duration::from_secs(90);
/// Da quando si vede la pillola al primo controllo della versione nuova.
const PRIMA_DI_DIRSI_SANA: Duration = Duration::from_secs(20);
/// Se al primo controllo non sta bene si riguarda: a ogni controllo `main` riprova anche ad aprire il
/// tubo di Claude, che può essere stato occupato per un momento. Le impostazioni no: non lette o
/// rovinate restano tali per tutta la sessione, e lì tutti i controlli dicono no.
const FRA_I_CONTROLLI: Duration = Duration::from_secs(5);
/// Dopo questo tempo dal suo avvio non si controlla più: 15 secondi prima che chi sorveglia rinunci.
const ULTIMO_CONTROLLO: Duration = Duration::from_secs(LIMITE.as_secs() - 15);
/// Dopo che si è detta sana, il tempo perché chi la sorveglia chiuda lo scambio e scriva lo stato.
const CHIUDE_LO_SCAMBIO: Duration = Duration::from_secs(5);
/// Quanto si aspettano i processi dell'agente disco prima di installare (R39). Poi si riapre la versione di prima.
pub const ATTESA_PROCESSI: Duration = Duration::from_secs(3 * 60);
/// Quanto si aspetta l'istanza unica quando si sa che chi la tiene se ne sta andando.
pub const ATTESA_ISTANZA: Duration = Duration::from_secs(5);

/// Perché isola è partita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Avvio {
    Normale,
    /// È la versione nuova, in prova.
    DopoAggiornamento,
    /// È quella di prima: questa versione non è rimasta.
    Fallito(Versione),
}

pub fn avvio(argomenti: &[String]) -> Avvio {
    if argomenti.iter().any(|a| a == ARGOMENTO) {
        return Avvio::DopoAggiornamento;
    }
    valore(argomenti, FALLITO).and_then(Versione::leggi).map_or(Avvio::Normale, Avvio::Fallito)
}

/// Quello che segue `nome`.
fn valore<'a>(argomenti: &'a [String], nome: &str) -> Option<&'a str> {
    let i = argomenti.iter().position(|a| a == nome)?;
    argomenti.get(i + 1).map(String::as_str)
}

/// Un aggiornamento che non è rimasto, da dire a Paolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))] // le voci ci sono solo su Windows
pub struct NonRiuscito {
    /// Manca se si tratta di uno scambio di un avvio precedente.
    pub versione: Option<Versione>,
    pub motivo: Motivo,
}

/// Come `ErroreScambio`, senza i dettagli: deve passare per un argomento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motivo {
    /// La versione nuova non ha detto di essere sana.
    NonPartita,
    /// I file scaricati non sono quelli firmati.
    Verifica,
    TroppoVecchia,
    Registro,
    File,
    InSospeso,
    Incompleto,
    Sorvegliante,
    InCorso,
    /// Un processo dell'agente disco non ha finito in tempo: può avere un file in mano.
    AlLavoro,
}

const MOTIVI: [(Motivo, &str); 10] = [
    (Motivo::NonPartita, "non-partita"),
    (Motivo::Verifica, "verifica"),
    (Motivo::TroppoVecchia, "troppo-vecchia"),
    (Motivo::Registro, "registro"),
    (Motivo::File, "file"),
    (Motivo::InSospeso, "in-sospeso"),
    (Motivo::Incompleto, "incompleto"),
    (Motivo::Sorvegliante, "sorvegliante"),
    (Motivo::InCorso, "in-corso"),
    (Motivo::AlLavoro, "al-lavoro"),
];

impl Motivo {
    /// `None` se la versione nuova è rimasta.
    fn di(esito: EsitoInstalla) -> Option<Motivo> {
        let errore = match esito {
            EsitoInstalla::Sano => return None,
            EsitoInstalla::TornatoIndietro { .. } => return Some(Motivo::NonPartita),
            EsitoInstalla::NonFatto(e) => e,
        };
        Some(errore.into())
    }

    fn parola(self) -> &'static str {
        MOTIVI.iter().find(|(m, _)| *m == self).map_or("", |(_, p)| p)
    }

    /// Una parola che questa versione non conosce non nasconde la notizia.
    pub fn da_parola(parola: &str) -> Motivo {
        MOTIVI.iter().find(|(_, p)| *p == parola).map_or(Motivo::NonPartita, |(m, _)| *m)
    }

    #[cfg(test)]
    pub const TUTTI: [Motivo; 10] = {
        let mut tutti = [Motivo::NonPartita; 10];
        let mut i = 0;
        while i < tutti.len() {
            tutti[i] = MOTIVI[i].0;
            i += 1;
        }
        tutti
    };
}

impl From<ErroreScambio> for Motivo {
    fn from(errore: ErroreScambio) -> Motivo {
        match errore {
            ErroreScambio::Verifica(_) => Motivo::Verifica,
            ErroreScambio::TroppoVecchia => Motivo::TroppoVecchia,
            ErroreScambio::Registro => Motivo::Registro,
            ErroreScambio::File => Motivo::File,
            ErroreScambio::InSospeso => Motivo::InSospeso,
            ErroreScambio::RitornoIncompleto { .. } => Motivo::Incompleto,
            ErroreScambio::Sorvegliante => Motivo::Sorvegliante,
            ErroreScambio::InCorso => Motivo::InCorso,
        }
    }
}

/// Se la versione nuova gira ancora, anche se i file sono di nuovo quelli di prima.
fn viva(esito: EsitoInstalla) -> bool {
    use EsitoInstalla::{NonFatto, TornatoIndietro};
    matches!(esito, TornatoIndietro { viva: true, .. } | NonFatto(ErroreScambio::RitornoIncompleto { viva: true }))
}

/// Che cosa dicono gli argomenti a chi è stato riavviato. Se è rimasta proprio la versione che si voleva
/// (il ritorno non è riuscito e lei parte) non c'è niente da dire.
pub fn detto_da_prima(argomenti: &[String], propria: Versione) -> Option<NonRiuscito> {
    let Avvio::Fallito(v) = avvio(argomenti) else { return None };
    let motivo = Motivo::da_parola(valore(argomenti, MOTIVO).unwrap_or_default());
    (v != propria).then_some(NonRiuscito { versione: Some(v), motivo })
}

/// Dopo un'installazione chiesta con isola aperta: gli argomenti con cui riavviare isola, o `None` se la
/// versione nuova è già lì. Anche se qualcun altro sta scambiando: la nuova isola se ne accorge da sé.
pub fn argomenti_di_riavvio(v: Versione, esito: EsitoInstalla) -> Option<Vec<String>> {
    let mut argomenti = non_rimasta(v, Motivo::di(esito)?);
    if viva(esito) {
        argomenti.push(NUOVA_VIVA.to_owned());
    }
    Some(argomenti)
}

fn non_rimasta(v: Versione, motivo: Motivo) -> Vec<String> {
    vec![FALLITO.to_owned(), v.to_string(), MOTIVO.to_owned(), motivo.parola().to_owned()]
}

/// L'istanza unica, secondo il perché si parte. La versione nuova e quella riavviata aspettano un poco:
/// chi le ha precedute può starsene andando.
///
/// Se la nuova non si è lasciata fermare può tenere l'istanza ancora a lungo, o non rispondere più:
/// allora la vecchia parte comunque. Meglio due isole per un po' che nessuna.
///
/// `attesa`: `ATTESA_ISTANZA`, più corta nelle prove.
pub fn prendi_istanza(nome: &str, argomenti: &[String], attesa: Duration) -> Option<Istanza> {
    match avvio(argomenti) {
        Avvio::Normale => istanza::prendi_entro(nome, Duration::ZERO, false),
        Avvio::DopoAggiornamento => istanza::prendi_entro(nome, attesa, false),
        Avvio::Fallito(_) => istanza::prendi_entro(nome, attesa, argomenti.iter().any(|a| a == NUOVA_VIVA)),
    }
}

/// Perché questa copia non si aggiorna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inerte {
    FuoriDaWindows,
    SenzaChiavi,
    InProva,
    DiSviluppo,
}

/// Il primo motivo che vale (D3, D11); `None`: si aggiorna. Il disco si guarda per ultimo. Le chiavi
/// prima della copia di sviluppo: finché non ce ne sono non è vero che «si aggiorna solo quella
/// installata», perché non si aggiorna nessuna.
fn inerte(chiavi: &[[u8; 32]], in_prova: bool, app: &Path) -> Option<Inerte> {
    if !cfg!(windows) {
        Some(Inerte::FuoriDaWindows)
    } else if chiavi.is_empty() {
        Some(Inerte::SenzaChiavi)
    } else if in_prova {
        Some(Inerte::InProva)
    } else {
        di_sviluppo(app).then_some(Inerte::DiSviluppo)
    }
}

fn in_prova(cartella_prova: Option<&OsStr>) -> bool {
    cartella_prova.is_some_and(|c| !c.is_empty())
}

/// La versione di questo programma.
pub fn propria() -> Versione {
    Versione::leggi(env!("CARGO_PKG_VERSION")).expect("la versione del pacchetto è X.Y.Z")
}

/// Dove e con che cosa si aggiorna questa copia. Si calcola una volta, all'avvio: dopo uno scambio il
/// programma che gira può non essere più al suo posto.
pub struct Contesto {
    pub cartelle: Cartelle,
    /// La cartella di `aggiornamento.json`.
    pub dati: PathBuf,
    /// La cartella di `assistente.json`.
    impostazioni: PathBuf,
    pub propria: Versione,
    pub chiavi: &'static [[u8; 32]],
    /// `None` se il nome non si può calcolare: allora non si installa.
    evento: Option<String>,
}

impl Contesto {
    /// `Err` se questa copia non si aggiorna: chi chiama non deve fare niente.
    pub fn di_questa_copia(cartella_prova: Option<&OsStr>) -> Result<Contesto, Inerte> {
        // Senza sapere dove sta il programma non si può aggiornare: come una copia fuori posto.
        let app = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned)).ok_or(Inerte::DiSviluppo)?;
        match inerte(CHIAVI, in_prova(cartella_prova), &app) {
            Some(perche) => Err(perche),
            None => Ok(Contesto {
                cartelle: Cartelle::nuova(app),
                dati: cartella_locale(None),
                impostazioni: cartella_config(),
                propria: propria(),
                chiavi: CHIAVI,
                evento: nome_evento_sano(None),
            }),
        }
    }

    /// Lascia scritto perché `v` non è rimasta, per l'isola che lo potrà dire: chi lo sa ora può dover
    /// uscire, se l'istanza unica è di un'altra.
    pub fn annota(&self, v: Versione, motivo: Motivo) {
        salva_esito(&self.dati, v, motivo.parola());
    }

    /// Scambia i file e aspetta l'esito della versione nuova. `lascia` libera l'istanza unica, quando
    /// lo scambio è nostro: vedi `aggiornamento::installa`.
    pub fn installa(&self, v: Versione, lascia: &mut dyn FnMut()) -> EsitoInstalla {
        let Some(evento) = &self.evento else { return EsitoInstalla::NonFatto(ErroreScambio::Sorvegliante) };
        let installazione = Installazione {
            cartelle: &self.cartelle,
            dati: &self.dati,
            da: self.propria,
            a: v,
            chiavi: self.chiavi,
            evento,
            limite: LIMITE,
            rinomina: &RinominaVera,
        };
        aggiornamento::installa(&installazione, lascia)
    }

    /// Avvia l'isola che c'è ora nella cartella. Un file appena rimesso può essere tenuto fermo per un
    /// momento da chi lo controlla (un antivirus): si insiste per due secondi.
    pub fn riavvia(&self, argomenti: &[String]) {
        for _ in 0..10 {
            if comando_di_riavvio(&self.cartelle, argomenti).spawn().is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        eprintln!("isola non riavviata dopo l'aggiornamento");
    }
}

/// L'isola installata, senza le uscite di questo processo.
fn comando_di_riavvio(c: &Cartelle, argomenti: &[String]) -> Command {
    let mut isola = Command::new(c.app().join(FILE[2]));
    isola.args(argomenti).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    isola
}

/// Come va avanti l'avvio.
pub enum Inizio {
    /// Un'isola c'è già, o la sta aprendo un altro processo.
    Esci,
    Parti {
        istanza: Istanza,
        non_riuscito: Option<NonRiuscito>,
    },
}

/// Prima di ogni finestra: riprende lo scambio rimasto aperto e installa la versione lasciata per
/// questo avvio. Nessun errore impedisce di partire.
///
/// `installa` e `riprendi_istanza` sono gli effetti: il primo riceve anche come lasciare l'istanza (se
/// non la lascia resta nostra), il secondo se la versione nuova gira ancora. `al_lavoro` dice se è rimasto un processo delle
/// azioni da un'altra apertura: allora si parte senza installare, e il segnaposto resta per il prossimo avvio.
pub fn inizia(
    c: Option<&Contesto>,
    argomenti: &[String],
    istanza: Istanza,
    al_lavoro: impl FnOnce() -> bool,
    installa: impl FnOnce(Versione, &mut dyn FnMut()) -> EsitoInstalla,
    riprendi_istanza: impl FnOnce(bool) -> Option<Istanza>,
) -> Inizio {
    let avvio = avvio(argomenti);
    let da_prima = detto_da_prima(argomenti, propria());
    let c = match c {
        Some(c) if avvio != Avvio::DopoAggiornamento => c,
        _ => return Inizio::Parti { istanza, non_riuscito: da_prima },
    };
    match riprendi(&c.cartelle, &c.dati, c.propria, &RinominaVera) {
        Ripresa::InCorso => return Inizio::Esci,
        Ripresa::NonRiuscita => {
            // Il segnaposto resta per quando lo scambio di prima sarà chiuso.
            let sospeso = NonRiuscito { versione: None, motivo: Motivo::InSospeso };
            return Inizio::Parti { istanza, non_riuscito: da_prima.or(Some(sospeso)) };
        }
        Ripresa::Niente | Ripresa::RimessoAPosto | Ripresa::Completato => {}
    }
    if avvio != Avvio::Normale {
        return Inizio::Parti { istanza, non_riuscito: da_prima };
    }
    let stato = Stato::leggi(&c.dati);
    if let Some(v) = da_installare_all_avvio(&stato, c.propria, &c.cartelle) {
        if al_lavoro() {
            return Inizio::Parti { istanza, non_riuscito: Some(NonRiuscito { versione: Some(v), motivo: Motivo::AlLavoro }) };
        }
    }
    let v = match togli_segnaposto(c) {
        Segnaposto::Installa(v) => v,
        Segnaposto::Niente => {
            pulisci(&c.cartelle, &c.dati, Stato::leggi(&c.dati).pronta);
            return Inizio::Parti { istanza, non_riuscito: None };
        }
        // Chi tiene il lucchetto sta usando gli stessi file: niente pulizia.
        Segnaposto::Rimandato => return Inizio::Parti { istanza, non_riuscito: None },
        Segnaposto::NonTolto(v) => return Inizio::Parti { istanza, non_riuscito: Some(NonRiuscito { versione: Some(v), motivo: Motivo::Registro }) },
    };
    let mut mia = Some(istanza);
    let esito = installa(v, &mut || lascia(&mut mia));
    let motivo = match Motivo::di(esito) {
        None | Some(Motivo::InCorso) => return Inizio::Esci,
        Some(m) => m,
    };
    // Questo processo è ancora la versione di prima, qualunque file ci sia sul disco: parte lui.
    match mia.or_else(|| riprendi_istanza(viva(esito))) {
        Some(istanza) => Inizio::Parti { istanza, non_riuscito: Some(NonRiuscito { versione: Some(v), motivo }) },
        // Nel frattempo Paolo ha aperto isola da sé: lo dirà lei.
        None => {
            c.annota(v, motivo);
            Inizio::Esci
        }
    }
}

fn lascia(istanza: &mut Option<Istanza>) {
    if let Some(mia) = istanza.take() {
        mia.rilascia();
    }
}

/// «Installa», a isola già spenta. L'istanza si lascia quando lo dice `installa`, e in ogni caso prima
/// di riavviare: l'isola nuova la trova libera.
///
/// `chiudi` chiude i processi dell'agente disco e dice se non ce n'è più nessuno: usano lo stesso programma, e uno può avere
/// un file in mano. A ogni giro aspetta lei, al più quanto le si dice. Finché non sono usciti non si installa; scaduto `entro`
/// (`ATTESA_PROCESSI`) si riapre questa versione, e quella nuova resta pronta: isola non deve restare chiusa.
pub fn installa_all_uscita(
    v: Versione,
    istanza: Istanza,
    entro: Duration,
    mut chiudi: impl FnMut(Duration) -> bool,
    installa: impl FnOnce(Versione, &mut dyn FnMut()) -> EsitoInstalla,
    annota: impl FnOnce(Versione, Motivo),
    riavvia: impl FnOnce(&[String]),
) {
    let mut mia = Some(istanza);
    let da = Instant::now();
    loop {
        let resta = entro.saturating_sub(da.elapsed());
        if chiudi(resta) {
            break;
        }
        if resta.is_zero() {
            lascia(&mut mia);
            annota(v, Motivo::AlLavoro);
            return riavvia(&non_rimasta(v, Motivo::AlLavoro));
        }
    }
    let esito = installa(v, &mut || lascia(&mut mia));
    lascia(&mut mia);
    // Prima di riavviare: chi parte può trovare l'istanza presa da un'altra isola, o non partire affatto.
    if let Some(motivo) = Motivo::di(esito) {
        annota(v, motivo);
    }
    if let Some(argomenti) = argomenti_di_riavvio(v, esito) {
        riavvia(&argomenti);
    }
}

/// `riprendi_istanza` per `main`.
pub fn di_nuovo(nome: &str, comunque: bool) -> Option<Istanza> {
    istanza::prendi_entro(nome, ATTESA_ISTANZA, comunque)
}

/// Che cosa si è trovato all'avvio.
#[derive(Debug, PartialEq, Eq)]
enum Segnaposto {
    /// Niente da installare ora.
    Niente,
    /// Un altro tiene il lucchetto dello scambio: il segnaposto resta per il prossimo avvio.
    Rimandato,
    Installa(Versione),
    /// C'era ma non si lascia togliere: allora non si installa.
    NonTolto(Versione),
}

/// Toglie il segnaposto, **prima** di scambiare: se la versione nuova facesse cadere tutto, al prossimo
/// avvio non si riproverebbe. Lo stato si scrive col lucchetto dello scambio, senza aspettarlo.
///
/// Con le impostazioni rovinate nemmeno si installa: la versione nuova le metterebbe da parte, non si
/// direbbe sana e resterebbe esclusa senza colpa. Il segnaposto resta, e questo avvio, che è normale,
/// mette da parte il file rovinato: si installa al prossimo. Non è un ciclo, perché nessuno riavvia.
fn togli_segnaposto(c: &Contesto) -> Segnaposto {
    let stato = Stato::leggi(&c.dati);
    if stato.al_prossimo_avvio.is_none() {
        return Segnaposto::Niente;
    }
    let v = da_installare_all_avvio(&stato, c.propria, &c.cartelle);
    if v.is_some() && !ConfigStore::apri(&c.impostazioni).si_legge() {
        return Segnaposto::Niente;
    }
    match (Stato::aggiorna_da_solo(&c.dati, |s| s.al_prossimo_avvio = None), v) {
        (Err(NonScritto::Occupato), _) => Segnaposto::Rimandato,
        (Ok(()), Some(v)) => Segnaposto::Installa(v),
        (Err(NonScritto::Disco), Some(v)) => Segnaposto::NonTolto(v),
        (_, None) => Segnaposto::Niente,
    }
}

/// La versione del segnaposto, se è più nuova di `propria`, non è esclusa e i suoi file ci sono tutti.
/// Firma e impronte le rifà `installa`, che prima di averle controllate non tocca niente: qui si
/// leggerebbero due volte.
pub fn da_installare_all_avvio(s: &Stato, propria: Versione, c: &Cartelle) -> Option<Versione> {
    let v = s.al_prossimo_avvio.filter(|v| *v > propria && !s.escluse.contains(v))?;
    let pronta = c.pronta(v);
    FILE.into_iter().chain([MANIFEST, FIRMA]).all(|nome| pronta.join(nome).is_file()).then_some(v)
}

/// Il nome dell'evento con cui la versione nuova dice di essere sana: uno per utente, e in prova uno per
/// cartella. `None` se il SID dell'utente non si legge, e fuori da Windows.
pub fn nome_evento_sano(cartella_prova: Option<&OsStr>) -> Option<String> {
    claude_hook::verifica::sid_utente().map(|sid| nome_evento_sano_di(&sid, cartella_prova))
}

fn nome_evento_sano_di(sid: &str, cartella_prova: Option<&OsStr>) -> String {
    match cartella_prova.filter(|c| !c.is_empty()) {
        None => format!(r"Local\isola-sano-{sid}"),
        Some(c) => format!(r"Local\isola-sano-{sid}-prova-{}", istanza::impronta(c)),
    }
}

/// Se la versione nuova può dirsi sana: ha letto la configurazione e, se Claude è collegato, il suo tubo
/// è in ascolto. La pillola la mostra `main`, prima di contare i 20 secondi.
pub fn sta_bene(config_letta: bool, claude_collegato: bool, tubo_in_ascolto: bool) -> bool {
    config_letta && (!claude_collegato || tubo_in_ascolto)
}

/// Con che cosa si accende l'evento: nel prodotto `EventoSano::segnala`.
type Segnala = Box<dyn Fn(&str) -> bool>;

/// Dice a chi sorveglia che la versione nuova è sana, una volta sola. In ogni altro avvio non dice
/// niente.
pub struct Sano {
    /// Il nome dell'evento da accendere; vuoto quando è stato detto, o se non c'è niente da dire.
    evento: Cell<Option<String>>,
    segnala: Segnala,
    in_prova: bool,
    detto: Cell<Option<Instant>>,
}

impl Sano {
    pub fn nuovo(argomenti: &[String], cartella_prova: Option<&OsStr>) -> Sano {
        let avvio = avvio(argomenti);
        // In un avvio normale non c'è niente da dire, e il nome non si calcola nemmeno.
        let evento = if avvio == Avvio::DopoAggiornamento { nome_evento_sano(cartella_prova) } else { None };
        Sano::con(avvio, evento, Box::new(EventoSano::segnala))
    }

    fn con(avvio: Avvio, evento: Option<String>, segnala: Segnala) -> Sano {
        let in_prova = avvio == Avvio::DopoAggiornamento;
        Sano { evento: Cell::new(evento.filter(|_| in_prova)), segnala, in_prova, detto: Cell::new(None) }
    }

    /// Se nessuno ascolta più, da qui in poi questa isola non scrive lo stato per tutta la sessione. Può
    /// essere stata tolta mentre gira ancora, o chi la sorvegliava può essere morto: l'evento non
    /// c'è in nessuno dei due casi, e non li distingue. Fra i due si sceglie quello sicuro: una versione
    /// tolta non deve scrivere insieme a quella di prima. Una buona non resta ferma per sempre: al
    /// prossimo avvio, che è normale, `riprendi` chiude lo scambio come completato.
    pub fn pronta(&self) {
        if let Some(evento) = self.evento.take() {
            if (self.segnala)(&evento) {
                self.detto.set(Some(Instant::now()));
            }
        }
    }

    /// D10: «Esci» durante la prova vale «sano». Isola ha risposto a un gesto di Paolo; tacere la farebbe
    /// tornare alla versione di prima.
    pub fn all_uscita(&self) {
        self.pronta();
    }

    /// Se questa isola può scrivere `aggiornamento.json` e toccare le sue cartelle. Durante la prova lo
    /// fa solo chi sorveglia, e ancora per 5 secondi dopo che la versione nuova si è detta sana e lui
    /// l'ha potuto sentire.
    #[cfg_attr(not(windows), allow(dead_code))] // chi scrive c'è solo su Windows
    pub fn si_puo_scrivere(&self, ora: Instant) -> bool {
        !self.in_prova || self.detto.get().is_some_and(|d| ora.saturating_duration_since(d) >= CHIUDE_LO_SCAMBIO)
    }
}

/// Con la versione in prova: dopo 20 secondi, e poi ogni 5 finché non sta bene, guarda come sta; appena
/// sta bene lo dice e non guarda più. Se non sta mai bene tace, e chi sorveglia la toglie. `passato`:
/// quanto è passato dal suo avvio. In ogni altro avvio non fa niente.
pub fn controlla(sano: Rc<Sano>, passato: Duration, sta_bene: impl Fn() -> bool + 'static) {
    if sano.in_prova {
        controlla_fra(PRIMA_DI_DIRSI_SANA, sano, passato, sta_bene);
    }
}

fn controlla_fra(attesa: Duration, sano: Rc<Sano>, passato: Duration, sta_bene: impl Fn() -> bool + 'static) {
    slint::Timer::single_shot(attesa, move || {
        let passato = passato + attesa;
        if sta_bene() {
            sano.pronta();
        } else if passato + FRA_I_CONTROLLI <= ULTIMO_CONTROLLO {
            controlla_fra(FRA_I_CONTROLLI, sano, passato, sta_bene);
        }
    });
}

thread_local! {
    /// Sul thread dell'interfaccia, che è quello di `main`.
    static RICHIESTA: Cell<Option<Versione>> = const { Cell::new(None) };
}

/// Chiede di installare `v` appena isola si chiude: chi chiama poi ferma il ciclo eventi.
#[cfg_attr(not(windows), allow(dead_code))] // lo chiede solo il ponte, su Windows
pub fn chiedi_installazione(v: Versione) {
    RICHIESTA.set(Some(v));
}

/// La versione chiesta, una volta sola.
pub fn richiesta() -> Option<Versione> {
    RICHIESTA.take()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use aggiornamento::{ErroreAggiornamento, ScambioInCorso};
    use std::cell::RefCell;

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    fn parole(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    fn unico(prova: &str) -> String {
        istanza::nome(Some(OsStr::new(&format!("test-aggiorna-{prova}-{}", std::process::id()))))
    }

    /// Installata la versione di questo programma, pronta e lasciata per il prossimo avvio la 3.99.0.
    /// Nessun file è un eseguibile e nessuna firma è vera: `installa` qui è sempre finta.
    struct Banco {
        c: Contesto,
        _base: tempfile::TempDir,
    }

    const NUOVA: &str = "3.99.0";

    /// Un contesto in cartelle dentro `base`, per chi deve solo guardarlo.
    pub(crate) fn contesto_finto(base: &Path) -> Contesto {
        Contesto { cartelle: Cartelle::nuova(base.join("isola")), dati: base.join("dati"), impostazioni: base.join("impostazioni"), propria: propria(), chiavi: &[], evento: None }
    }

    impl Banco {
        fn nuovo() -> Banco {
            let base = tempfile::tempdir().unwrap();
            let cartelle = Cartelle::nuova(base.path().join("isola"));
            for (dove, che_cosa) in [(cartelle.app().to_owned(), "vecchio"), (cartelle.pronta(v(NUOVA)), "nuovo")] {
                std::fs::create_dir_all(&dove).unwrap();
                for nome in FILE.into_iter().chain([MANIFEST, FIRMA]) {
                    std::fs::write(dove.join(nome), che_cosa).unwrap();
                }
            }
            let c = contesto_finto(base.path());
            Stato { pronta: Some(v(NUOVA)), al_prossimo_avvio: Some(v(NUOVA)), ..Stato::default() }.salva(&c.dati).unwrap();
            Banco { c, _base: base }
        }

        fn stato(&self) -> Stato {
            Stato::leggi(&self.c.dati)
        }

        /// Lascia aperto lo scambio da `da` a `a`, senza che nessun file sia stato spostato.
        fn apri_scambio(&self, da: &str, a: &str) {
            let scambio = ScambioInCorso { da: v(da), a: v(a), impronte: Default::default(), extra: Default::default() };
            Stato::aggiorna(&self.c.dati, |s| s.scambio = Some(scambio)).unwrap();
        }

        /// Tutto quello che c'è nella cartella dei dati, coi contenuti.
        fn dati(&self) -> Vec<(PathBuf, Vec<u8>)> {
            let voci = std::fs::read_dir(&self.c.dati).unwrap().map(|x| x.unwrap().path());
            voci.map(|p| (p.clone(), std::fs::read(p).unwrap())).collect()
        }

        fn inizia(&self, argomenti: &str, nome: &str, esito: EsitoInstalla) -> (Inizio, Vec<Versione>) {
            let argomenti = parole(argomenti);
            let mut installate = Vec::new();
            let mia = istanza::prendi(nome).expect("il nome è libero");
            let inizio = inizia(
                Some(&self.c),
                &argomenti,
                mia,
                || false,
                |v, lascia| {
                    installate.push(v);
                    if esito != EsitoInstalla::NonFatto(ErroreScambio::InCorso) {
                        lascia();
                    }
                    esito
                },
                |comunque| istanza::prendi_entro(nome, Duration::ZERO, comunque),
            );
            (inizio, installate)
        }
    }

    const TORNATO: EsitoInstalla = EsitoInstalla::TornatoIndietro { esclusa: true, viva: false };

    fn non_riuscito(i: &Inizio) -> Option<NonRiuscito> {
        match i {
            Inizio::Parti { non_riuscito, .. } => *non_riuscito,
            Inizio::Esci => panic!("esce"),
        }
    }

    #[test]
    fn argomenti_di_avvio() {
        for (argomenti, atteso) in [
            ("", Avvio::Normale),
            ("--apri --umore calm", Avvio::Normale),
            ("--dopo-aggiornamento", Avvio::DopoAggiornamento),
            ("--apri --dopo-aggiornamento", Avvio::DopoAggiornamento),
            ("--aggiornamento-fallito 3.1.0", Avvio::Fallito(v("3.1.0"))),
            ("--apri --aggiornamento-fallito 3.1.0 --motivo file", Avvio::Fallito(v("3.1.0"))),
            ("--aggiornamento-fallito", Avvio::Normale),
            ("--aggiornamento-fallito 3.1", Avvio::Normale),
            ("--aggiornamento-fallito v3.1.0", Avvio::Normale),
            ("--aggiornamento-fallito ../../x", Avvio::Normale),
            ("--aggiornamento-fallito --apri 3.1.0", Avvio::Normale),
        ] {
            assert_eq!(avvio(&parole(argomenti)), atteso, "{argomenti:?}");
        }
        // Il sorvegliante e isola devono dire la stessa parola.
        assert_eq!(ARGOMENTO, "--dopo-aggiornamento");
    }

    /// Quello che è successo arriva intero a chi viene riavviato.
    #[test]
    fn riavvio_dice_che_cosa_e_successo() {
        assert_eq!(argomenti_di_riavvio(v("3.1.0"), EsitoInstalla::Sano), None);
        let casi = [
            (TORNATO, Motivo::NonPartita),
            (EsitoInstalla::NonFatto(ErroreScambio::Verifica(ErroreAggiornamento::NonValido)), Motivo::Verifica),
            (EsitoInstalla::NonFatto(ErroreScambio::TroppoVecchia), Motivo::TroppoVecchia),
            (EsitoInstalla::NonFatto(ErroreScambio::Registro), Motivo::Registro),
            (EsitoInstalla::NonFatto(ErroreScambio::File), Motivo::File),
            (EsitoInstalla::NonFatto(ErroreScambio::InSospeso), Motivo::InSospeso),
            (EsitoInstalla::NonFatto(ErroreScambio::RitornoIncompleto { viva: false }), Motivo::Incompleto),
            (EsitoInstalla::NonFatto(ErroreScambio::Sorvegliante), Motivo::Sorvegliante),
            (EsitoInstalla::NonFatto(ErroreScambio::InCorso), Motivo::InCorso),
        ];
        for (esito, motivo) in casi {
            let argomenti = argomenti_di_riavvio(v("3.1.0"), esito).unwrap();
            assert_eq!(avvio(&argomenti), Avvio::Fallito(v("3.1.0")));
            assert_eq!(detto_da_prima(&argomenti, v("3.0.0")), Some(NonRiuscito { versione: Some(v("3.1.0")), motivo }));
            assert!(!argomenti.iter().any(|a| a == "--nuova-viva"), "{motivo:?}");
            // Il ritorno non è riuscito ed è ripartita proprio lei: l'aggiornamento c'è.
            assert_eq!(detto_da_prima(&argomenti, v("3.1.0")), None);
        }
        for viva in [
            EsitoInstalla::TornatoIndietro { esclusa: true, viva: true },
            EsitoInstalla::NonFatto(ErroreScambio::RitornoIncompleto { viva: true }),
        ] {
            assert!(argomenti_di_riavvio(v("3.1.0"), viva).unwrap().iter().any(|a| a == "--nuova-viva"));
        }
        // Un motivo sconosciuto o assente non nasconde la notizia.
        for argomenti in ["--aggiornamento-fallito 3.1.0", "--aggiornamento-fallito 3.1.0 --motivo boh"] {
            assert_eq!(detto_da_prima(&parole(argomenti), v("3.0.0")).unwrap().motivo, Motivo::NonPartita);
        }
        assert_eq!(detto_da_prima(&parole("--motivo file"), v("3.0.0")), None);
    }

    /// La nuova non si è lasciata fermare e tiene l'istanza: la vecchia parte lo stesso. Senza
    /// quell'avviso no: l'istanza è di un'isola che Paolo ha aperto da sé.
    #[cfg(windows)]
    #[test]
    fn con_la_nuova_viva_si_parte_lo_stesso() {
        let nome = unico("viva");
        let _altrui = istanza::prendi(&nome).unwrap();
        let poco = Duration::from_millis(100);
        assert!(prendi_istanza(&nome, &parole("--aggiornamento-fallito 3.1.0 --nuova-viva"), poco).is_some());
        let (inizio, molto) = (Instant::now(), Duration::from_secs(10));
        assert!(prendi_istanza(&nome, &parole("--nuova-viva"), molto).is_none(), "in un avvio normale non vale");
        assert!(inizio.elapsed() < molto, "un doppio clic non aspetta");
        assert!(prendi_istanza(&nome, &parole("--aggiornamento-fallito 3.1.0"), poco).is_none());
    }

    /// Chi sa che l'altro se ne sta andando lo aspetta: la versione nuova, se no, uscirebbe subito e
    /// passerebbe per fallita.
    #[cfg(windows)]
    #[test]
    fn chi_segue_un_aggiornamento_aspetta_l_istanza() {
        for argomenti in ["--dopo-aggiornamento", "--aggiornamento-fallito 3.1.0"] {
            let nome = unico("pazienza");
            let altrui = istanza::prendi(&nome).unwrap();
            let lascia = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                altrui.rilascia();
            });
            let mia = prendi_istanza(&nome, &parole(argomenti), Duration::from_secs(20));
            lascia.join().unwrap();
            assert!(mia.is_some(), "{argomenti}");
        }
    }

    /// Si riavvia l'isola installata, con gli argomenti dati. Il comando si guarda, non si lancia.
    #[test]
    fn si_riavvia_l_isola_installata() {
        let c = Cartelle::nuova(PathBuf::from("isola"));
        let comando = comando_di_riavvio(&c, &parole("--aggiornamento-fallito 3.1.0"));
        assert_eq!(comando.get_program(), Path::new("isola").join("assistente.exe"));
        assert_eq!(comando.get_args().collect::<Vec<_>>(), ["--aggiornamento-fallito", "3.1.0"]);
    }

    /// D3, D11: basta una di queste cose perché non si tocchi niente. Qui una alla volta.
    #[test]
    fn quando_non_si_aggiorna() {
        let app = tempfile::tempdir().unwrap();
        let chiave = [[1; 32]];
        assert_eq!(inerte(&chiave, false, app.path()).is_none(), cfg!(windows));
        assert!(inerte(&[], false, app.path()).is_some(), "senza chiavi");
        assert!(inerte(&chiave, true, app.path()).is_some(), "in prova");
        std::fs::write(app.path().join(".cargo-lock"), "").unwrap();
        assert!(inerte(&chiave, false, app.path()).is_some(), "copia di sviluppo");
        #[cfg(windows)]
        assert_eq!(
            [inerte(&[], false, app.path()), inerte(&chiave, true, app.path()), inerte(&chiave, false, app.path())],
            [Some(Inerte::SenzaChiavi), Some(Inerte::InProva), Some(Inerte::DiSviluppo)]
        );
        assert!(in_prova(Some(OsStr::new("x"))) && !in_prova(Some(OsStr::new(""))) && !in_prova(None));
    }

    #[test]
    fn copia_che_non_si_aggiorna_parte_e_basta() {
        let mai = |_, _: &mut dyn FnMut()| -> EsitoInstalla { panic!("installa") };
        let nome = unico("inerte");
        let inizio = inizia(None, &[], istanza::prendi(&nome).unwrap(), || panic!("guarda le azioni"), mai, |_| panic!("riprende l'istanza"));
        assert_eq!(non_riuscito(&inizio), None);
    }

    #[test]
    fn nome_del_sano_diverso_in_prova() {
        let vero = nome_evento_sano_di("S-1-5-21-1", None);
        assert_eq!(vero, r"Local\isola-sano-S-1-5-21-1");
        assert_eq!(nome_evento_sano_di("S-1-5-21-1", Some(OsStr::new(""))), vero);
        let [a, b] = ["a", "b"].map(|c| nome_evento_sano_di("S-1-5-21-1", Some(OsStr::new(c))));
        assert!(a != vero && b != vero && a != b);
        assert_eq!(a, nome_evento_sano_di("S-1-5-21-1", Some(OsStr::new("a"))));
        // Un nome di evento non ammette altre barre rovesciate dopo `Local\`.
        assert_eq!(nome_evento_sano_di("S-1", Some(OsStr::new(r"C:\x\y"))).matches('\\').count(), 1);
        match nome_evento_sano(None) {
            Some(nome) => assert!(cfg!(windows) && nome.starts_with(r"Local\isola-sano-S-1-"), "{nome}"),
            None if cfg!(windows) => panic!("il SID dell'utente non si legge"),
            None => {}
        }
    }

    /// Sullo stesso banco si installa; togliendo un file solo, uno qualunque, no.
    #[test]
    fn segnaposto_senza_file() {
        let b = Banco::nuovo();
        let da = || da_installare_all_avvio(&b.stato(), b.c.propria, &b.c.cartelle);
        assert_eq!(da(), Some(v(NUOVA)));
        for nome in FILE.into_iter().chain([MANIFEST, FIRMA]) {
            let file = b.c.cartelle.pronta(v(NUOVA)).join(nome);
            std::fs::remove_file(&file).unwrap();
            assert_eq!(da(), None, "{nome}");
            std::fs::write(&file, "nuovo").unwrap();
        }
        assert_eq!(da(), Some(v(NUOVA)));
        assert_eq!(da_installare_all_avvio(&Stato { al_prossimo_avvio: None, ..b.stato() }, b.c.propria, &b.c.cartelle), None);
    }

    /// Né quella che gira già né una più vecchia: Paolo può averne messa una più nuova a mano.
    #[test]
    fn segnaposto_della_versione_attuale() {
        let b = Banco::nuovo();
        for (propria, atteso) in [("3.98.9", Some(v(NUOVA))), (NUOVA, None), ("3.99.1", None)] {
            assert_eq!(da_installare_all_avvio(&b.stato(), v(propria), &b.c.cartelle), atteso, "{propria}");
        }
    }

    #[test]
    fn segnaposto_escluso() {
        let b = Banco::nuovo();
        for (esclusa, atteso) in [("3.98.0", Some(v(NUOVA))), (NUOVA, None)] {
            let stato = Stato { escluse: vec![v(esclusa)], ..b.stato() };
            assert_eq!(da_installare_all_avvio(&stato, b.c.propria, &b.c.cartelle), atteso, "{esclusa}");
        }
    }

    /// Il segnaposto non c'è più quando si comincia a scambiare, e l'istanza è libera per la versione
    /// nuova. Se lei è sana questo processo ha finito.
    #[test]
    fn segnaposto_tolto_prima_di_scambiare() {
        let b = Banco::nuovo();
        let nome = unico("segnaposto");
        let mut installata = None;
        let inizio = inizia(
            Some(&b.c),
            &[],
            istanza::prendi(&nome).unwrap(),
            || false,
            |quale, lascia| {
                installata = Some(quale);
                #[cfg(windows)]
                assert!(istanza::prendi(&nome).is_none(), "l'istanza è stata lasciata prima che lo scambio fosse nostro");
                lascia();
                assert_eq!(b.stato(), Stato { pronta: Some(v(NUOVA)), ..Stato::default() });
                assert!(istanza::prendi(&nome).is_some(), "la versione nuova uscirebbe subito");
                EsitoInstalla::Sano
            },
            |_| panic!("riprende l'istanza"),
        );
        assert!(matches!(inizio, Inizio::Esci));
        assert_eq!(installata, Some(v(NUOVA)));
        // All'avvio dopo non si riprova.
        let (inizio, installate) = b.inizia("", &nome, TORNATO);
        assert_eq!((non_riuscito(&inizio), installate), (None, vec![]));
    }

    /// Non installata: parte la versione di prima, con l'istanza, e sa che cosa è successo.
    #[test]
    fn non_installata_si_parte_lo_stesso() {
        for (esito, motivo) in [(TORNATO, Motivo::NonPartita), (EsitoInstalla::NonFatto(ErroreScambio::File), Motivo::File)] {
            let b = Banco::nuovo();
            let nome = unico("non-installata");
            let (inizio, installate) = b.inizia("", &nome, esito);
            assert_eq!(installate, [v(NUOVA)]);
            assert_eq!(non_riuscito(&inizio), Some(NonRiuscito { versione: Some(v(NUOVA)), motivo }));
            #[cfg(windows)]
            assert!(istanza::prendi(&nome).is_none(), "l'istanza non è stata ripresa");
        }
    }

    /// Durante lo scambio Paolo ha aperto isola da sé: non se ne aprono due. Se invece a tenere
    /// l'istanza è la versione nuova che non si ferma, si parte.
    #[cfg(windows)]
    #[test]
    fn istanza_presa_da_altri_durante_lo_scambio() {
        for viva in [false, true] {
            let b = Banco::nuovo();
            let nome = unico("altri");
            let mut altrui = None;
            let inizio = inizia(
                Some(&b.c),
                &[],
                istanza::prendi(&nome).unwrap(),
                || false,
                |_, lascia| {
                    lascia();
                    altrui = istanza::prendi(&nome);
                    EsitoInstalla::TornatoIndietro { esclusa: true, viva }
                },
                |comunque| istanza::prendi_entro(&nome, Duration::ZERO, comunque),
            );
            assert!(altrui.is_some());
            assert_eq!(matches!(inizio, Inizio::Parti { .. }), viva);
            // Chi esce non lo può dire: lo lascia all'isola che c'è (Task 5). Chi parte lo dice da sé.
            let lasciato = b.stato().ultimo_esito.map(|e| (e.versione, e.motivo));
            assert_eq!(lasciato, (!viva).then(|| (v(NUOVA), "non-partita".to_owned())));
        }
    }

    /// Lo scambio non è cominciato nemmeno: l'istanza è ancora la nostra e non la si riprende.
    #[test]
    fn istanza_mai_lasciata_resta_nostra() {
        let b = Banco::nuovo();
        let nome = unico("mai-lasciata");
        let installa = |_, _: &mut dyn FnMut()| EsitoInstalla::NonFatto(ErroreScambio::Registro);
        let inizio = inizia(Some(&b.c), &[], istanza::prendi(&nome).unwrap(), || false, installa, |_| panic!("riprende l'istanza"));
        assert_eq!(non_riuscito(&inizio).unwrap().motivo, Motivo::Registro);
        #[cfg(windows)]
        assert!(istanza::prendi(&nome).is_none());
    }

    /// I3: un'azione di un'altra apertura è ancora in corso. Isola parte subito, non installa, e al prossimo avvio riprova.
    #[test]
    fn con_un_azione_in_corso_non_si_installa_all_avvio() {
        let b = Banco::nuovo();
        let (nome, prima) = (unico("al-lavoro"), b.stato());
        {
            let inizio = inizia(Some(&b.c), &[], istanza::prendi(&nome).unwrap(), || true, |_, _| panic!("installa"), |_| panic!("riprende l'istanza"));
            assert_eq!(non_riuscito(&inizio), Some(NonRiuscito { versione: Some(v(NUOVA)), motivo: Motivo::AlLavoro }));
            assert_eq!(b.stato(), prima);
        }
        assert_eq!(b.inizia("", &unico("al-lavoro-dopo"), TORNATO).1, [v(NUOVA)]);
        // Senza niente da installare non lo si chiede nemmeno.
        let inizio = inizia(Some(&b.c), &[], istanza::prendi(&unico("niente")).unwrap(), || panic!("guarda"), |_, _| panic!("installa"), |_| panic!("riprende"));
        assert_eq!(non_riuscito(&inizio), None);
    }

    /// R39: scaduto il tempo non si installa, e isola torna aperta sapendo perché.
    #[test]
    fn all_uscita_non_si_aspetta_per_sempre() {
        let nome = unico("per-sempre");
        let (mut annotato, mut argomenti, mut volte) = (None, None, 0);
        installa_all_uscita(
            v(NUOVA),
            istanza::prendi(&nome).unwrap(),
            Duration::ZERO,
            |resta| {
                volte += 1;
                assert!(volte < 10 && resta.is_zero(), "aspetta ancora");
                false
            },
            |_, _| panic!("installa con un'azione in corso"),
            |quale, motivo| annotato = Some((quale, motivo)),
            |a| {
                assert!(istanza::prendi(&nome).is_some(), "l'isola riavviata uscirebbe");
                argomenti = Some(a.to_vec());
            },
        );
        assert_eq!((annotato, volte), (Some((v(NUOVA), Motivo::AlLavoro)), 1));
        assert_eq!(detto_da_prima(&argomenti.unwrap(), v("3.0.0")), Some(NonRiuscito { versione: Some(v(NUOVA)), motivo: Motivo::AlLavoro }));
    }

    /// All'uscita: l'istanza resta nostra finché `installa` non la fa lasciare, ed è libera quando si
    /// riavvia, che l'abbia lasciata o no.
    #[test]
    fn installa_all_uscita_e_istanza() {
        for (esito, lasciata, riavviata) in [
            (EsitoInstalla::Sano, true, false),
            (TORNATO, true, true),
            (EsitoInstalla::NonFatto(ErroreScambio::InCorso), false, true),
        ] {
            let nome = unico("uscita");
            let mut argomenti = None;
            let mut annotato = None;
            // Un'azione sui file ancora in corso: l'aggiornamento aspetta.
            let ancora = std::cell::Cell::new(3);
            installa_all_uscita(
                v(NUOVA),
                istanza::prendi(&nome).unwrap(),
                Duration::from_secs(60),
                |_| {
                    ancora.set(ancora.get() - 1);
                    ancora.get() == 0
                },
                |quale, lascia| {
                    assert_eq!(ancora.get(), 0, "installato con un'azione in corso");
                    assert_eq!(quale, v(NUOVA));
                    #[cfg(windows)]
                    assert!(istanza::prendi(&nome).is_none(), "lasciata prima che lo scambio fosse nostro");
                    if lasciata {
                        lascia();
                        assert!(istanza::prendi(&nome).is_some(), "la versione nuova uscirebbe");
                    }
                    esito
                },
                |quale, motivo| annotato = Some((quale, motivo)),
                |a| {
                    assert!(istanza::prendi(&nome).is_some(), "l'isola riavviata uscirebbe");
                    argomenti = Some(a.to_vec());
                },
            );
            assert_eq!(argomenti, argomenti_di_riavvio(v(NUOVA), esito));
            assert_eq!(argomenti.is_some(), riavviata);
            // Se chi viene riavviato non trova libera l'istanza, il motivo non si perde.
            assert_eq!(annotato, Motivo::di(esito).map(|m| (v(NUOVA), m)));
        }
    }

    /// Le impostazioni ci sono ma sono rovinate: si parte e basta, senza bruciare la versione nuova. Al
    /// prossimo avvio, coi file a posto, si installa.
    #[test]
    fn impostazioni_rovinate_non_si_installa() {
        let b = Banco::nuovo();
        std::fs::create_dir_all(&b.c.impostazioni).unwrap();
        let file = b.c.impostazioni.join("assistente.json");
        std::fs::write(&file, "{ rotto").unwrap();
        let stato = b.stato();
        let (inizio, installate) = b.inizia("", &unico("rovinate"), EsitoInstalla::Sano);
        assert_eq!((non_riuscito(&inizio), installate), (None, vec![]));
        assert_eq!(b.stato(), stato, "il segnaposto resta");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ rotto", "le mette da parte chi parte");
        std::fs::write(&file, "{}").unwrap();
        let (_, installate) = b.inizia("", &unico("rovinate-dopo"), EsitoInstalla::Sano);
        assert_eq!(installate, [v(NUOVA)]);
        assert_eq!(b.stato().al_prossimo_avvio, None);
    }

    /// Se il segnaposto non si lascia togliere non si installa: si rifarebbe a ogni avvio.
    #[test]
    fn segnaposto_che_non_si_toglie() {
        let b = Banco::nuovo();
        // Al posto del temporaneo c'è una cartella: lo stato si legge e non si scrive.
        std::fs::create_dir(b.c.dati.join(format!("aggiornamento.json.{}.tmp", std::process::id()))).unwrap();
        let (inizio, installate) = b.inizia("", &unico("fermo"), EsitoInstalla::Sano);
        assert_eq!(installate, []);
        assert_eq!(non_riuscito(&inizio), Some(NonRiuscito { versione: Some(v(NUOVA)), motivo: Motivo::Registro }));
    }

    /// Il lucchetto preso da un altro dopo la ripresa: si parte senza installare e senza pulire (l'altro sta
    /// usando gli stessi file), e il segnaposto resta per il prossimo avvio.
    #[test]
    fn segnaposto_col_lucchetto_altrui() {
        let b = Banco::nuovo();
        let altrui = std::fs::File::create(b.c.dati.join("aggiornamento.lock")).unwrap();
        altrui.try_lock().unwrap();
        let stato = b.stato();
        assert_eq!(togli_segnaposto(&b.c), Segnaposto::Rimandato);
        assert_eq!(b.stato(), stato);
        drop(altrui);
        assert_eq!(togli_segnaposto(&b.c), Segnaposto::Installa(v(NUOVA)));
        assert_eq!(b.stato().al_prossimo_avvio, None);
    }

    /// Uno scambio rimasto aperto che non si riesce a chiudere: isola parte, lo sa, e non ne comincia un
    /// altro. Il segnaposto resta per dopo.
    #[test]
    fn ripresa_non_riuscita_non_blocca() {
        let b = Banco::nuovo();
        // Nessuna impronta: per la ripresa mancano gli eseguibili da rimettere.
        b.apri_scambio(&b.c.propria.to_string(), NUOVA);
        let prima = b.stato();
        let (inizio, installate) = b.inizia("", &unico("sospeso"), EsitoInstalla::Sano);
        assert_eq!(installate, []);
        assert_eq!(non_riuscito(&inizio), Some(NonRiuscito { versione: None, motivo: Motivo::InSospeso }));
        assert_eq!(b.stato(), prima);
        // Chi è stato riavviato dopo quel ritorno dice la cosa più precisa che sa.
        let (inizio, _) = b.inizia("--aggiornamento-fallito 3.99.0 --motivo incompleto", &unico("sospeso-riavviata"), EsitoInstalla::Sano);
        assert_eq!(non_riuscito(&inizio), Some(NonRiuscito { versione: Some(v(NUOVA)), motivo: Motivo::Incompleto }));
    }

    /// Un doppio clic mentre un altro processo scambia: si esce, senza toccare niente e senza tenersi
    /// l'istanza, che serve alla versione nuova.
    #[test]
    fn scambio_in_corso_si_esce() {
        let b = Banco::nuovo();
        let blocco = std::fs::File::create(b.c.dati.join("aggiornamento.lock")).unwrap();
        blocco.lock().unwrap();
        let stato = b.stato();
        let nome = unico("in-corso");
        let (inizio, installate) = b.inizia("", &nome, EsitoInstalla::Sano);
        assert!(matches!(inizio, Inizio::Esci));
        assert_eq!((installate, b.stato()), (vec![], stato));
        assert!(istanza::prendi(&nome).is_some());
        drop(blocco);
        // Lo stesso se l'altro comincia un attimo dopo.
        let (inizio, installate) = b.inizia("", &nome, EsitoInstalla::NonFatto(ErroreScambio::InCorso));
        assert!(matches!(inizio, Inizio::Esci));
        assert_eq!(installate.len(), 1);
    }

    /// La pulizia si fa in un avvio normale, a stato chiuso, e tiene la versione pronta.
    #[test]
    fn pulizia_solo_in_un_avvio_normale() {
        for (argomenti, pulita) in [("", true), ("--dopo-aggiornamento", false), ("--aggiornamento-fallito 3.99.0", false)] {
            let b = Banco::nuovo();
            Stato::aggiorna(&b.c.dati, |s| s.al_prossimo_avvio = None).unwrap();
            let vecchia = b.c.cartelle.pronta(v("3.0.1"));
            std::fs::create_dir_all(&vecchia).unwrap();
            std::fs::write(vecchia.join(FILE[0]), "x").unwrap();
            let (inizio, _) = b.inizia(argomenti, &unico("pulizia"), EsitoInstalla::Sano);
            assert!(matches!(inizio, Inizio::Parti { .. }));
            assert_eq!(!vecchia.exists(), pulita, "{argomenti:?}");
            assert!(b.c.cartelle.pronta(v(NUOVA)).join(FILE[2]).exists(), "{argomenti:?}: la pronta resta");
        }
    }

    /// La versione in prova: né ripresa, né segnaposto, né un byte in `aggiornamento.json`, finché non
    /// sono passati 5 secondi da quando si è detta sana.
    #[test]
    fn in_prova_non_scrive_lo_stato() {
        let b = Banco::nuovo();
        b.apri_scambio("3.0.1", &b.c.propria.to_string());
        let prima = b.dati();
        let (inizio, installate) = b.inizia("--dopo-aggiornamento", &unico("in-prova"), EsitoInstalla::Sano);
        assert_eq!((non_riuscito(&inizio), installate), (None, vec![]));
        assert!(b.dati() == prima);
        // In un avvio normale lo stesso stato si riprende: la prova di sopra poteva fallire.
        b.inizia("", &unico("in-prova-normale"), EsitoInstalla::Sano);
        assert!(b.dati() != prima);

        let (sano, _) = sano_finto(Avvio::DopoAggiornamento);
        let fra = |s: u64| Instant::now() + Duration::from_secs(s);
        assert!(!sano.si_puo_scrivere(fra(3600)), "non ha ancora detto niente");
        sano.pronta();
        assert!(!sano.si_puo_scrivere(fra(0)) && !sano.si_puo_scrivere(fra(4)));
        assert!(sano.si_puo_scrivere(fra(5)));
        for avvio in [Avvio::Normale, Avvio::Fallito(v(NUOVA))] {
            assert!(sano_finto(avvio).0.si_puo_scrivere(fra(0)), "{avvio:?}");
        }
    }

    /// Un `Sano` che scrive in un elenco gli eventi che accende.
    pub(crate) fn sano_finto(avvio: Avvio) -> (Sano, Rc<RefCell<Vec<String>>>) {
        let accesi = Rc::new(RefCell::new(Vec::new()));
        let suoi = accesi.clone();
        let segnala = move |nome: &str| {
            suoi.borrow_mut().push(nome.to_owned());
            true
        };
        (Sano::con(avvio, Some("evento".into()), Box::new(segnala)), accesi)
    }

    /// Review Focus 4 (D10), e una volta sola in qualunque ordine.
    #[test]
    fn esci_in_prova_vale_sano() {
        let (sano, accesi) = sano_finto(Avvio::DopoAggiornamento);
        assert!(accesi.borrow().is_empty());
        sano.all_uscita();
        assert_eq!(*accesi.borrow(), ["evento"]);
        sano.pronta();
        assert_eq!(accesi.borrow().len(), 1);
        let (sano, accesi) = sano_finto(Avvio::DopoAggiornamento);
        sano.pronta();
        sano.all_uscita();
        assert_eq!(accesi.borrow().len(), 1);
    }

    #[test]
    fn senza_argomento_non_segnala() {
        for avvio in [Avvio::Normale, Avvio::Fallito(v("3.1.0"))] {
            let (sano, accesi) = sano_finto(avvio);
            sano.pronta();
            sano.all_uscita();
            assert!(accesi.borrow().is_empty(), "{avvio:?}");
        }
    }

    /// Nessuno ascolta più: la versione è stata tolta mentre rispondeva, o chi la sorvegliava è morto. Non
    /// scrive per tutta la sessione, e non lo ridice.
    #[test]
    fn se_nessuno_ascolta_non_scrive() {
        for ascoltata in [true, false] {
            let volte = Rc::new(Cell::new(0));
            let v = volte.clone();
            let segnala = move |_: &str| {
                v.set(v.get() + 1);
                ascoltata
            };
            let sano = Sano::con(Avvio::DopoAggiornamento, Some("evento".into()), Box::new(segnala));
            sano.pronta();
            sano.all_uscita();
            assert_eq!(volte.get(), 1);
            assert_eq!(sano.si_puo_scrivere(Instant::now() + Duration::from_secs(3600)), ascoltata);
        }
    }

    /// I controlli della versione in prova, al secondo: `da` è quando comincia a stare bene.
    fn controlli(avvio: Avvio, passato: u64, da: Option<u64>) -> (Vec<u64>, usize) {
        crate::test_ui::piattaforma_di_prova();
        let (sano, accesi) = sano_finto(avvio);
        let secondo = Rc::new(Cell::new(0));
        let quando = Rc::new(RefCell::new(Vec::new()));
        let (s, q) = (secondo.clone(), quando.clone());
        controlla(Rc::new(sano), Duration::from_secs(passato), move || {
            q.borrow_mut().push(s.get());
            da.is_some_and(|da| s.get() >= da)
        });
        for ora in 1..=200 {
            secondo.set(ora);
            i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
        }
        let accesi = accesi.borrow().len();
        (quando.take(), accesi)
    }

    /// Sana subito: un controllo, a 20 secondi. Sana più tardi: lo dice al controllo dopo, e non guarda
    /// più. Mai sana: tace, e l'ultimo controllo è con margine prima del limite di chi sorveglia, anche
    /// se l'avvio è stato lento.
    #[test]
    fn si_ricontrolla_finche_sta_bene() {
        assert_eq!(controlli(Avvio::DopoAggiornamento, 0, Some(0)), (vec![20], 1));
        assert_eq!(controlli(Avvio::DopoAggiornamento, 0, Some(27)), (vec![20, 25, 30], 1));
        let (quando, accesi) = controlli(Avvio::DopoAggiornamento, 0, None);
        assert_eq!((quando.first(), quando.last(), quando.len(), accesi), (Some(&20), Some(&75), 12, 0));
        assert!(LIMITE.as_secs() - 75 >= 15);
        let (quando, _) = controlli(Avvio::DopoAggiornamento, 12, None);
        assert_eq!(quando.last(), Some(&60), "da 12 secondi prima: 72");
        assert_eq!(controlli(Avvio::DopoAggiornamento, 100, None).0, [20], "almeno una volta");
        for avvio in [Avvio::Normale, Avvio::Fallito(v(NUOVA))] {
            assert_eq!(controlli(avvio, 0, Some(0)), (vec![], 0), "{avvio:?}");
        }
    }

    /// Con l'evento vero, dagli argomenti veri: il sorvegliante lo vede acceso.
    #[cfg(windows)]
    #[test]
    fn sano_accende_l_evento_vero() {
        let cartella = format!("test-sano-{}", std::process::id());
        let cartella = Some(OsStr::new(&cartella));
        let evento = EventoSano::crea(&nome_evento_sano(cartella).unwrap()).unwrap();
        Sano::nuovo(&[], cartella).pronta();
        assert!(!evento.acceso());
        Sano::nuovo(&parole("--dopo-aggiornamento"), cartella).pronta();
        assert!(evento.acceso());
    }

    #[test]
    fn quando_sta_bene() {
        for (letta, collegato, tubo, atteso) in [
            (true, false, false, true),
            (true, true, true, true),
            (true, true, false, false),
            (false, false, false, false),
            (false, true, true, false),
        ] {
            assert_eq!(sta_bene(letta, collegato, tubo), atteso, "{letta} {collegato} {tubo}");
        }
    }

    #[test]
    fn richiesta_letta_una_volta() {
        assert_eq!(richiesta(), None);
        chiedi_installazione(v("3.1.0"));
        chiedi_installazione(v("3.2.0"));
        assert_eq!(richiesta(), Some(v("3.2.0")), "vale l'ultima");
        assert_eq!(richiesta(), None);
    }

    /// Review Focus 1 con due processi veri: finché questo tiene l'istanza la versione nuova esce,
    /// quando la lascia parte e segnala. Solo su GitHub Actions.
    #[cfg(windows)]
    #[test]
    fn la_nuova_parte_solo_se_si_rilascia() {
        use aggiornamento::processi_di_prova::{avvia, evento_unico, nuovo_finto};
        let Some(exe) = nuovo_finto() else { return };
        let cartella = tempfile::tempdir().unwrap();
        let nuova = cartella.path().join(FILE[2]);
        std::fs::write(&nuova, exe).unwrap();
        let (sano, nome) = (evento_unico(), unico("due-processi"));
        std::fs::write(cartella.path().join("comportamento.txt"), format!("istanza\n{sano}\n{nome}")).unwrap();
        let evento = EventoSano::crea(&sano).unwrap();
        let mut mia = istanza::prendi(&nome).unwrap();
        mia.su_richiamo(|| {});

        let mut figlio = avvia(&nuova);
        assert_eq!(figlio.0.wait().unwrap().code(), Some(3), "l'istanza è occupata");
        assert!(!evento.acceso());

        mia.rilascia();
        let mut figlio = avvia(&nuova);
        let inizio = Instant::now();
        while !evento.acceso() {
            assert_eq!(figlio.0.try_wait().unwrap(), None, "è uscita");
            assert!(inizio.elapsed() < Duration::from_secs(20), "non segnala");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(istanza::prendi(&nome).is_none(), "l'istanza ora è sua");
        drop(figlio);
        assert!(istanza::prendi_entro(&nome, Duration::from_secs(10), false).is_some(), "finita lei, il nome si libera");
    }
}
