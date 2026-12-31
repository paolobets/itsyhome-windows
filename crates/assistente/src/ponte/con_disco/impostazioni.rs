//! Impostazioni › Disco (I2, Task 9): le cartelle, le destinazioni, le categorie, le soglie, e la prima accensione. Solo Windows.
//!
//! **Nessun comando di qui sposta o elimina file**: cambia solo `disco.json`.
//!
//! **Ciò che è a schermo è ciò che è salvato.** Ogni modifica passa dal thread dei lavori: rilegge le impostazioni, guarda che
//! siano ancora quelle che la persona aveva davanti ([`Visto`]), prova la cartella, salva solo quel cambio, e rilegge. Se qualcosa
//! non riesce si mostra com'è davvero, e perché.
//!
//! **Il segno.** Ogni comando a schermo ha il suo: dice che cosa fa, a quale voce, e di quali impostazioni. Dall'interfaccia
//! torna solo quello, mai un percorso, e vale solo se è ancora a schermo.
//!
//! **Prima accensione**: finché la persona non preme «Comincia» si lavora su una bozza in memoria. Una rilettura non cancella ciò
//! che la persona ha cambiato lì, nemmeno chiudendo la finestra; se la bozza va rifatta lo si dice. A modulo spento qui non si
//! legge niente, nemmeno `disco.json`.
//!
//! **Solo «Comincia» dice che Disco è impostato.** Anche da un `disco.json` che c'era già e non si può usare si esce così: si
//! sceglie da dove ripartire, si vedono le cartelle, e «Comincia» lo sostituisce.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use slint::{ComponentHandle, ModelRc, VecModel};

use super::{Lavoro, Mezzi, Notizia, Stato};
use crate::agente_disco::config::{
    a_caso, a_meta, allinea_confermata, di_prima, escluse_consigliate, leggi_con, non_si_leggono, presente, salva_con, si_trova, sostituisci, sotto_valida,
    valida_cartella, valida_destinazione, Categoria, ConfigDisco, Destinazione, Elenco, Letta, Lettura, MotivoFermo, NonSiLegge, Visto, DOPPIONI_KB,
    MINUTI, SPAZIO_PERCENTO,
};
use crate::agente_disco::proposte::{nome_a_schermo, pulisci, quanto};
use crate::agente_disco::{ErroreDati, Sistema};
use crate::moduli::disco::{self as carta, percorso_pulito};
use crate::moduli::modulo::attivo;
use crate::moduli::{pagina_disco as vista, DISCO};
use crate::ponte::Ponte;
use crate::sistema::risorse::Spazio;
use crate::{DiscoImp, DiscoImpCampo, DiscoImpRiga, FinestraImpostazioni};

const CAMBIATE: &str = "Intanto le impostazioni sono cambiate: guarda come sono adesso, e riprova.";
/// Prima di «Comincia»: il `disco.json` che c'è è cambiato ancora, e ancora non si può usare.
const SCEGLI_ANCORA: &str = "Intanto le impostazioni sono cambiate: scegli da dove ripartire.";
const SCEGLI_DI_NUOVO: &str = "Intanto le impostazioni sono cambiate: scegli da dove ripartire. Ciò che avevi scelto qui va rifatto.";
const NON_SALVATE: &str = "Non sono riuscito a salvare: le impostazioni sono rimaste com'erano.";
const SALVATE_A_META: &str = "Non sono riuscito a salvare tutto: guarda come sono adesso.";
const NON_SO_SE_SALVATE: &str = "Non so se ho salvato: guarda come sono adesso.";
const NON_FUNZIONA: &str = "Qualcosa non ha funzionato: riprova.";
const NON_PROVATA: &str = "Non ho finito di guardarla: scegli di nuovo la cartella.";
const NON_C_E_PIU: &str = "Non c'è più: guarda come sono adesso.";
pub(super) const GIA_APERTA: &str = "C'è già una finestra aperta per scegliere una cartella.";
pub(super) const NON_SI_USA: &str = "Questa cartella non si può usare.";

// ─── Il lavoro sul disco ─────────────────────────────────────────────────────────────────────────

/// Una modifica, con ciò che serve per farla e niente di più.
#[derive(Clone)]
pub(super) enum Cambio {
    Aggiungi(Elenco, String),
    Togli(Elenco, String),
    /// La seconda al posto della prima.
    Sostituisci(Elenco, String, String),
    /// Nuova, o al posto di quella con lo stesso `id`.
    Destinazione(Destinazione, bool),
    TogliDestinazione(String),
    Categoria(Categoria, bool),
    TogliCategoria(String),
    Soglie(u32, u8),
    Quando(u16, bool),
}

impl Cambio {
    /// Cambia che cosa si legge o che cosa è protetto: il giro in corso si ferma, e si ricontrolla.
    fn cartelle(&self) -> bool {
        matches!(self, Self::Aggiungi(..) | Self::Togli(..) | Self::Sostituisci(..))
    }

    /// Fa la modifica in `c`. Dà ciò che c'è da dire in più.
    fn applica(&self, c: &mut ConfigDisco, s: &dyn Sistema) -> Result<String, String> {
        let via = |elenco: &mut Vec<String>, quale: &String| {
            let prima = elenco.len();
            elenco.retain(|p| p != quale);
            if elenco.len() < prima { Ok(()) } else { Err(NON_C_E_PIU.to_owned()) }
        };
        match self {
            Self::Aggiungi(quale, p) => {
                let p = valida_cartella(p, *quale, c, s)?;
                let mut detto = String::new();
                if *quale == Elenco::Guarda {
                    // Le cartelle delicate di chi guarda tutta la sua cartella: escluse subito, e si vedono fra le escluse.
                    let nuove: Vec<String> = escluse_consigliate(&p, s).into_iter().filter(|e| !c.escluse.contains(e)).collect();
                    if !nuove.is_empty() {
                        detto = format!("Dentro ci sono cartelle delicate, e le ho escluse: {}.", elenca(&nuove.iter().map(|e| nome_a_schermo(e)).collect::<Vec<_>>()));
                    }
                    c.escluse.extend(nuove);
                }
                c.elenco_mut(*quale).push(p);
                Ok(detto)
            }
            Self::Togli(quale, p) => via(c.elenco_mut(*quale), p).map(|()| String::new()),
            Self::Sostituisci(quale, vecchia, nuova) => {
                let posto = c.elenco(*quale).iter().position(|p| p == vecchia).ok_or(NON_C_E_PIU)?;
                via(c.elenco_mut(*quale), vecchia)?;
                let nuova = valida_cartella(nuova, *quale, c, s)?;
                c.elenco_mut(*quale).insert(posto, nuova);
                Ok(String::new())
            }
            Self::Destinazione(d, nuova) => {
                metti(&mut c.destinazioni, d, *nuova, |d| &d.id)?;
                Ok(String::new())
            }
            Self::TogliDestinazione(id) => {
                let prima = c.destinazioni.len();
                c.destinazioni.retain(|d| d.id != *id);
                if c.destinazioni.len() == prima {
                    return Err(NON_C_E_PIU.into());
                }
                let mut senza = Vec::new();
                for g in c.categorie.iter_mut().filter(|g| g.destinazione.as_ref() == Some(id)) {
                    g.destinazione = None;
                    senza.push(pulisci(&g.nome));
                }
                Ok(match senza.len() {
                    0 => String::new(),
                    1 => format!("{} adesso non ha una destinazione.", senza[0]),
                    _ => format!("{} adesso non hanno una destinazione.", elenca(&senza)),
                })
            }
            Self::Categoria(g, nuova) => {
                metti(&mut c.categorie, g, *nuova, |g| &g.id)?;
                Ok(String::new())
            }
            Self::TogliCategoria(id) => {
                let prima = c.categorie.len();
                c.categorie.retain(|g| g.id != *id);
                if c.categorie.len() < prima { Ok(String::new()) } else { Err(NON_C_E_PIU.into()) }
            }
            Self::Soglie(kb, percento) => {
                (c.soglie.doppioni_kb, c.soglie.spazio_percento) = (*kb, *percento);
                Ok(String::new())
            }
            Self::Quando(minuti, corrente) => {
                (c.quando.inattivo_minuti, c.quando.solo_a_corrente) = (*minuti, *corrente);
                Ok(String::new())
            }
        }
    }
}

/// Aggiunge in fondo, o al posto di quella con lo stesso `id`.
fn metti<T: Clone>(elenco: &mut Vec<T>, voce: &T, nuova: bool, id: fn(&T) -> &String) -> Result<(), String> {
    if nuova {
        elenco.push(voce.clone());
        return Ok(());
    }
    let posto = elenco.iter().position(|v| id(v) == id(voce)).ok_or(NON_C_E_PIU)?;
    elenco[posto] = voce.clone();
    Ok(())
}

/// Che cosa aveva davanti chi ha chiesto la modifica.
#[derive(Clone)]
pub(super) enum Davanti {
    /// Tutte le impostazioni: devono essere ancora quelle.
    Tutto(Visto),
    /// Solo la cartella che la modifica nomina, nella pagina Disco: dev'esserci ancora.
    SoloLei,
    /// La bozza della prima accensione, mai salvata.
    Bozza(Box<Quadro>),
}

pub(super) enum Cosa {
    Leggi,
    Cambia(Cambio, Davanti),
    /// Prova una cartella come destinazione, senza salvare. `Some` = al posto di quella con questo `id`.
    Prova(String, Option<String>, Davanti),
    /// Una bozza nuova al posto di un `disco.json` che non si può usare: vero = dalle ultime confermate. Non scrive niente.
    Riparti(bool),
    /// Il primo salvataggio, di questa bozza.
    Comincia(Box<Quadro>),
}

/// Il numero delle modifiche chieste dalla pagina Disco: com'è andata lo dice lei.
pub(super) const DALLA_PAGINA: u64 = 0;

/// Ciò che si chiede. Niente `Debug`: ha dei percorsi.
pub(super) struct Domanda {
    pub(super) numero: u64,
    configurato: bool,
    cosa: Cosa,
    /// Falso se intanto la persona ha chiuso, o scelto altro: ciò che era ancora da provare non si salva.
    serve: Arc<AtomicBool>,
    /// A chi si risponde, e di quale accensione è.
    a: Option<(Arc<Mezzi>, u64)>,
}

impl Domanda {
    pub(super) fn rispondi(mut self, r: Risultato) {
        self.di(r);
    }

    fn di(&mut self, r: Risultato) {
        if let Some((m, accensione)) = self.a.take() {
            (m.torna)(accensione, Notizia::Impostazioni(self.numero, Box::new(r)));
        }
    }
}

/// Se il thread che doveva rispondere muore, o non parte, lo si dice: se no si aspetterebbe per sempre.
impl Drop for Domanda {
    fn drop(&mut self) {
        self.di(Risultato { perso: true, errore: NON_SO_SE_SALVATE.into(), ..Default::default() });
    }
}

/// Una cartella della prima accensione, spenta o accesa.
#[derive(Clone)]
struct Cartella {
    percorso: String,
    accesa: bool,
    non_si_legge: Option<NonSiLegge>,
}

/// Le impostazioni come sono, con ciò che si è visto guardando i dischi.
#[derive(Clone)]
pub(super) struct Quadro {
    config: ConfigDisco,
    /// `None`: non sono su disco.
    visto: Option<Visto>,
    /// Manca ancora il primo «Comincia».
    da_cominciare: bool,
    /// Prima di «Comincia»: il `disco.json` che c'è non si può usare, e questa ne prende il posto.
    al_posto: bool,
    /// Prima di «Comincia»: da che scelta viene, se c'è stata, per poterci tornare. Vero = dalle ultime confermate.
    ripresa: Option<bool>,
    /// Prima di «Comincia»: le cartelle nell'ordine in cui si vedono, sempre lo stesso. `config.guarda` sono quelle accese.
    cartelle: Vec<Cartella>,
    non_si_leggono: Vec<Option<NonSiLegge>>,
    /// Le escluse e quelle nel cloud che non si trovano.
    mancano: [Vec<bool>; 2],
    /// Quanto spazio c'è in ogni destinazione; `None` se non c'è lei.
    destinazioni: Vec<Option<Option<Spazio>>>,
    /// Di quali impostazioni sono i comandi a schermo.
    base: String,
}

#[derive(Clone, Default)]
enum Letto {
    #[default]
    Niente,
    Quadro(Box<Quadro>),
    /// Prima c'è da scegliere nella pagina Disco.
    Ferma,
    /// Non si è mai cominciato, e il `disco.json` che c'è non si può usare: si sceglie da dove ripartire.
    DaRiprendere(DaRiprendere),
    SenzaDati(ErroreDati),
}

impl Letto {
    /// Una bozza che viene da questa scelta.
    fn dalla_scelta(mut self, ripresa: Option<bool>) -> Self {
        if let Self::Quadro(q) = &mut self {
            q.ripresa = ripresa;
        }
        self
    }
}

#[derive(Clone)]
struct DaRiprendere {
    perche: String,
    visto: Visto,
    /// Falso se è di una versione più nuova: non si tocca.
    si_sostituisce: bool,
    /// Le ultime confermate si leggono ancora.
    di_prima: bool,
}

/// Com'è andata. `Debug` non mostra percorsi.
#[derive(Default)]
pub struct Risultato {
    letto: Letto,
    errore: String,
    detto: String,
    /// `Some`: qualcosa sul disco è cambiato; vero se sono le cartelle.
    pub(super) scritto: Option<bool>,
    cominciato: bool,
    /// «Comincia» ha scritto `disco.json` e non la confermata: che cosa c'è adesso, e se va sostituito, per riprovare.
    a_meta: Option<(Visto, bool)>,
    /// Nessuno ha risposto: non si sa com'è andata.
    perso: bool,
    /// La destinazione provata, e quanto spazio ha.
    prova: Option<Result<(Destinazione, Option<Spazio>), String>>,
}

impl fmt::Debug for Risultato {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Risultato").field("errore", &!self.errore.is_empty()).field("scritto", &self.scritto).field("cominciato", &self.cominciato).finish_non_exhaustive()
    }
}

/// Una cartella scelta nella finestra di Windows; `None` se si è annullato. `Debug` non la mostra.
pub struct CartellaScelta(pub(super) Option<PathBuf>);

impl fmt::Debug for CartellaScelta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CartellaScelta").field(&self.0.is_some()).finish()
    }
}

impl Quadro {
    /// Ciò che si ricava dalle cartelle accese e spente: l'unico elenco è quello.
    fn accorda(&mut self) {
        let accese = || self.cartelle.iter().filter(|c| c.accesa);
        (self.config.guarda, self.non_si_leggono) = accese().map(|c| (c.percorso.clone(), c.non_si_legge.clone())).unzip();
        self.base = base(&self.config, self.visto.as_ref());
    }
}

fn base(config: &ConfigDisco, visto: Option<&Visto>) -> String {
    vista::impronta(&(visto, serde_json::to_string(config).unwrap_or_default()))
}

/// Una bozza: queste cartelle, accese o spente, e il resto di `config`.
fn bozza(m: &Mezzi, s: &dyn Sistema, mut config: ConfigDisco, cartelle: Vec<(String, bool)>, letta: Option<&Letta>, visto: Option<Visto>, al_posto: bool) -> Letto {
    // Anche delle spente: riaccesa, una deve dire subito se non si legge.
    config.guarda = cartelle.iter().map(|(p, _)| p.clone()).collect();
    let mut q = quadro(m, s, config, letta, visto);
    q.cartelle = cartelle.into_iter().zip(std::mem::take(&mut q.non_si_leggono)).map(|((percorso, accesa), non_si_legge)| Cartella { percorso, accesa, non_si_legge }).collect();
    (q.da_cominciare, q.al_posto) = (true, al_posto);
    q.accorda();
    Letto::Quadro(q)
}

/// Le cartelle da proporre, tutte accese.
fn accese(config: &ConfigDisco) -> Vec<(String, bool)> {
    config.guarda.iter().map(|p| (p.clone(), true)).collect()
}

/// L'elenco di prima dopo una modifica alle cartelle da guardare: nessuna cambia posto, le nuove vanno in fondo, e una spenta
/// riaggiunta si riaccende dov'è.
fn accordate(prima: &[Cartella], guarda: &[String]) -> Vec<(String, bool)> {
    let stessa = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let restano = prima.iter().filter_map(|c| match guarda.iter().find(|g| stessa(g, &c.percorso)) {
        Some(g) => Some((g.clone(), true)),
        // Tolta dall'elenco, se era accesa.
        None => (!c.accesa).then(|| (c.percorso.clone(), false)),
    });
    let nuove = guarda.iter().filter(|g| !prima.iter().any(|c| stessa(g, &c.percorso))).map(|g| (g.clone(), true));
    restano.chain(nuove).collect()
}

fn quadro(m: &Mezzi, s: &dyn Sistema, config: ConfigDisco, letta: Option<&Letta>, visto: Option<Visto>) -> Box<Quadro> {
    let manca = |elenco: &[String]| elenco.iter().map(|p| !si_trova(p, s)).collect();
    Box::new(Quadro {
        non_si_leggono: non_si_leggono(&config, letta, s),
        mancano: [manca(&config.escluse), manca(&config.cloud)],
        destinazioni: config.destinazioni.iter().map(|d| presente(d, s).then(|| (m.spazio)(Path::new(&d.percorso)))).collect(),
        base: base(&config, visto.as_ref()),
        config,
        visto,
        da_cominciare: false,
        al_posto: false,
        ripresa: None,
        cartelle: Vec::new(),
    })
}

/// Rilegge, e dà anche ciò che ha letto per chi deve cambiarlo.
fn rileggi(m: &Mezzi, dati: &Path, s: &dyn Sistema, configurato: bool) -> (Letto, Option<Letta>) {
    match leggi_con(dati, configurato, s) {
        Lettura::Pronta(l) => {
            // Prima di «Comincia» la persona non ha confermato niente.
            if configurato {
                let _ = allinea_confermata(dati, &l);
            }
            let (c, visto) = (l.config().clone(), Some(l.visto().clone()));
            let letto = if configurato { Letto::Quadro(quadro(m, s, c, Some(&l), visto)) } else { bozza(m, s, c.clone(), accese(&c), Some(&l), visto, false) };
            (letto, Some(l))
        }
        Lettura::MaiConfigurato => {
            let c = ConfigDisco::di_serie(s);
            (bozza(m, s, c.clone(), accese(&c), None, None, false), None)
        }
        Lettura::Ferma(..) if configurato => (Letto::Ferma, None),
        // Le conferma «Comincia», dopo averle fatte vedere.
        Lettura::Ferma(MotivoFermo::NonConfermata(c), visto) => (bozza(m, s, (*c).clone(), accese(&c), None, Some(visto), true), None),
        Lettura::Ferma(motivo, visto) => {
            let si_sostituisce = motivo != MotivoFermo::VersioneNuova;
            (Letto::DaRiprendere(DaRiprendere { perche: carta::perche_da_riprendere(&motivo), visto, si_sostituisce, di_prima: di_prima(dati, s).is_some() }), None)
        }
    }
}

/// Fa ciò che si chiede. Sul thread dei lavori, o su uno suo se quello non c'è: mai su tutti e due insieme.
pub(super) fn svolgi(m: &Mezzi, dati: &Path, d: &Domanda) -> Risultato {
    let s = (m.sistema)();
    let s = &*s;
    let mut r = Risultato::default();
    let rileggi = || rileggi(m, dati, s, d.configurato);
    // La configurazione da cui partire, se è ancora quella che si vedeva.
    let da_cui = |davanti: &Davanti, letta: Option<&Letta>| match (davanti, letta) {
        (Davanti::Bozza(q), _) => Some(q.config.clone()),
        (Davanti::Tutto(v), Some(l)) if l.visto() == v => Some(l.config().clone()),
        (Davanti::SoloLei, Some(l)) => Some(l.config().clone()),
        _ => None,
    };
    match &d.cosa {
        Cosa::Leggi => r.letto = rileggi().0,
        Cosa::Cambia(cambio, davanti) => {
            let in_bozza = if let Davanti::Bozza(q) = davanti { Some(q) } else { None };
            let (adesso, letta) = if in_bozza.is_some() { (Letto::Niente, None) } else { rileggi() };
            r.letto = adesso;
            let Some(mut c) = da_cui(davanti, letta.as_ref()) else {
                r.errore = CAMBIATE.into();
                return r;
            };
            match cambio.applica(&mut c, s) {
                Ok(detto) => r.detto = detto,
                Err(e) => {
                    // La bozza a schermo resta com'è.
                    r.errore = e;
                    return r;
                }
            }
            if let Some(q) = in_bozza {
                let cartelle = accordate(&q.cartelle, &c.guarda);
                r.letto = bozza(m, s, c, cartelle, None, q.visto.clone(), q.al_posto).dalla_scelta(q.ripresa);
                return r;
            }
            // Provare una cartella può durare: se intanto la persona se n'è andata non si aggiunge.
            if matches!(cambio, Cambio::Aggiungi(..)) && !d.serve.load(Ordering::SeqCst) {
                return r;
            }
            let salvata = salva_con(dati, &c, s).is_ok();
            let (dopo, nuova) = rileggi();
            let com_era = letta.as_ref().zip(nuova.as_ref()).is_some_and(|(a, b)| a.visto() == b.visto());
            r.letto = dopo;
            if salvata || !com_era {
                r.scritto = Some(cambio.cartelle());
            }
            if !salvata {
                (r.errore, r.detto) = (if com_era { NON_SALVATE } else { SALVATE_A_META }.into(), String::new());
            }
        }
        Cosa::Prova(p, al_posto_di, davanti) => {
            let (adesso, letta) = if matches!(davanti, Davanti::Bozza(..)) { (Letto::Niente, None) } else { rileggi() };
            let Some(c) = da_cui(davanti, letta.as_ref()) else {
                (r.letto, r.errore) = (adesso, CAMBIATE.into());
                return r;
            };
            r.prova = Some(valida_destinazione(p, &c, letta.as_ref(), s).and_then(|mut nuova| {
                let altre = c.destinazioni.iter().filter(|a| Some(&a.id) != al_posto_di.as_ref());
                if let Some(gia) = altre.into_iter().find(|a| a.percorso == nuova.percorso) {
                    return Err(format!("Questa cartella è già la destinazione «{}».", pulisci(&gia.nome)));
                }
                if let Some(id) = al_posto_di {
                    nuova.id.clone_from(id);
                }
                let spazio = (m.spazio)(Path::new(&nuova.percorso));
                Ok((nuova, spazio))
            }));
        }
        Cosa::Riparti(da_prima) => match leggi_con(dati, d.configurato, s) {
            Lettura::Ferma(motivo, visto) if motivo != MotivoFermo::VersioneNuova => {
                match if *da_prima { di_prima(dati, s) } else { Some(ConfigDisco::di_serie(s)) } {
                    Some(c) => {
                        r.detto = if *da_prima { "Sono le cartelle di prima." } else { "Riparto da queste. Quando premi «Comincia» tengo una copia di quelle di prima." }.into();
                        r.letto = bozza(m, s, c.clone(), accese(&c), None, Some(visto), true).dalla_scelta(Some(*da_prima));
                    }
                    None => (r.letto, r.errore) = (rileggi().0, CAMBIATE.into()),
                }
            }
            _ => (r.letto, r.errore) = (rileggi().0, CAMBIATE.into()),
        },
        Cosa::Comincia(q) => {
            let ancora = match (leggi_con(dati, d.configurato, s), &q.visto) {
                (Lettura::MaiConfigurato, None) => true,
                (Lettura::Pronta(l), Some(v)) => !q.al_posto && l.visto() == v,
                (Lettura::Ferma(_, adesso), Some(v)) => q.al_posto && adesso == *v,
                _ => false,
            };
            if !ancora {
                (r.letto, r.errore) = (rileggi().0, CAMBIATE.into());
                return r;
            }
            r.cominciato = if q.al_posto { sostituisci(dati, &q.config, s) } else { salva_con(dati, &q.config, s) }.is_ok();
            if r.cominciato {
                r.letto = self::rileggi(m, dati, s, true).0;
            } else {
                // La bozza resta: si può riprovare, anche se `disco.json` è già scritto.
                r.a_meta = a_meta(dati, &q.config, s).and_then(|l| match l {
                    Lettura::Pronta(l) => Some((l.visto().clone(), false)),
                    Lettura::Ferma(_, visto) => Some((visto, true)),
                    Lettura::MaiConfigurato => None,
                });
                let che = if r.a_meta.is_some() { "salvare tutto" } else { "salvare" };
                r.errore = format!("Non sono riuscito a {che}: non ho cominciato niente. Riprova.");
            }
        }
    }
    r
}

// ─── Che cosa si guarda ──────────────────────────────────────────────────────────────────────────

/// Una pagina delle impostazioni di Disco.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Dove {
    #[default]
    Principale,
    /// La prima accensione.
    Inizio,
    Cartelle(Elenco),
    Destinazioni,
    Categorie,
}

/// Ciò che si può togliere.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Voce {
    Cartella(Elenco, String),
    Destinazione(String),
    Categoria(String),
}

/// Che cosa fa un comando a schermo. Niente `Debug`: ha dei percorsi.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Comando {
    Vai(Dove),
    Aggiungi(Elenco),
    /// Chiede conferma.
    Togli(Voce),
    /// La conferma.
    TogliSi(Voce),
    Annulla,
    /// Prima accensione: guardarla o no.
    Commuta(String),
    Comincia,
    Modulo(Che),
    LasciaModulo,
    Sfoglia,
    Corrente,
    /// La destinazione della categoria nel modulo aperto, e di una nell'elenco.
    DoveModulo,
    DoveVa(String),
    Salva,
    PaginaDisco,
    /// Da un `disco.json` che non si può usare: vero = dalle ultime confermate.
    Riparti(bool),
    /// Butta la bozza, e torna a quella scelta.
    TornaAScegliere,
    Rileggi,
}

/// Che cosa si sta scrivendo. `Some`: una che c'è già.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Che {
    Destinazione(Option<String>),
    Categoria(Option<String>),
    Quando,
    Soglie,
}

struct Modulo {
    che: Che,
    testi: Vec<String>,
    errori: Vec<String>,
    /// Già provata.
    cartella: Option<Destinazione>,
    provo: bool,
    /// Che cosa si sa di quella provata.
    va_bene: String,
    /// Perché l'ultima scelta non va.
    non_va: String,
    corrente: bool,
    destinazione: Option<String>,
}

impl Modulo {
    fn nuovo(che: Che, testi: Vec<String>) -> Self {
        Self { che, errori: vec![String::new(); testi.len()], testi, cartella: None, provo: false, va_bene: String::new(), non_va: String::new(), corrente: false, destinazione: None }
    }
}

/// Che cosa si sta aspettando.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Attende {
    /// Il disco, senza che cambi niente.
    Lettura,
    /// Si sta salvando: fino alla risposta non si fa altro.
    Salvataggio,
    /// La finestra di Windows, per questo elenco o per il modulo aperto.
    Scelta(Option<Elenco>),
}

/// Lo stato della sezione. Vuoto finché non si apre.
#[derive(Default)]
pub(super) struct Impostazioni {
    aperta: bool,
    /// Il numero dell'ultima richiesta: a una prima non si dà più retta.
    numero: u64,
    attende: Option<Attende>,
    serve: Arc<AtomicBool>,
    letto: Letto,
    dove: Dove,
    modulo: Option<Modulo>,
    conferma: Option<Voce>,
    esito: String,
    errore: bool,
    /// La persona ha cambiato qualcosa nella bozza.
    toccata: bool,
    /// La bozza toccata, mentre non si vede: sezione chiusa, o impostazioni che per ora non si leggono.
    tenuta: Option<Box<Quadro>>,
    mostrato: HashMap<String, Comando>,
    /// Il comando che prende il fuoco appena c'è.
    fuoco: Option<Comando>,
    /// La sezione l'ha chiesta un'altra parte di isola: il fuoco va dentro, appena c'è qualcosa.
    da_fuori: bool,
    /// Il fuoco va sul primo campo del modulo.
    fuoco_campo: bool,
    /// Le impostazioni sono cambiate mentre si aspettava altro: si rilegge appena si può.
    da_rileggere: bool,
}

impl Impostazioni {
    fn quadro(&self) -> Option<&Quadro> {
        if let Letto::Quadro(q) = &self.letto { Some(q) } else { None }
    }

    /// Le cartelle che «Comincia» farebbe guardare.
    #[cfg(test)]
    pub(super) fn guarda(&self) -> Vec<String> {
        self.quadro().map(|q| q.config.guarda.clone()).unwrap_or_default()
    }

    /// Una richiesta nuova: quelle di prima non contano più.
    fn chiede(&mut self, attende: Attende) -> (u64, Arc<AtomicBool>) {
        self.serve.store(false, Ordering::SeqCst);
        self.serve = Arc::new(AtomicBool::new(true));
        self.numero += 1;
        self.attende = Some(attende);
        (self.numero, self.serve.clone())
    }

    /// La bozza cambiata dalla persona, se c'è.
    fn bozza_toccata(&mut self) -> Option<Box<Quadro>> {
        let a_schermo = if let Letto::Quadro(q) = &self.letto { Some(q) } else { None };
        let bozza = a_schermo.cloned().or_else(|| self.tenuta.take());
        bozza.filter(|q| q.da_cominciare && self.toccata)
    }

    /// Si aspetta qualcosa che una rilettura butterebbe via.
    fn in_attesa(&self) -> bool {
        matches!(self.attende, Some(Attende::Salvataggio | Attende::Scelta(_))) || self.modulo.as_ref().is_some_and(|m| m.provo)
    }

    /// La cartella che si stava provando: la risposta non arriva più.
    fn non_provata(&mut self) {
        if let Some(m) = self.modulo.as_mut().filter(|m| m.provo) {
            (m.provo, m.non_va) = (false, NON_PROVATA.into());
        }
    }

    fn senza_bozza(&mut self) {
        (self.toccata, self.tenuta) = (false, None);
    }

    fn dice(&mut self, testo: impl Into<String>, errore: bool) {
        (self.esito, self.errore) = (testo.into(), errore);
    }

    fn davanti(&self) -> Option<Davanti> {
        let q = self.quadro()?;
        Some(match &q.visto {
            Some(v) if !q.da_cominciare => Davanti::Tutto(v.clone()),
            _ => Davanti::Bozza(Box::new(q.clone())),
        })
    }
}

/// Le frasi e i comandi di una pagina.
#[derive(Default)]
struct Schermo {
    chiave: String,
    indietro: String,
    segno_indietro: String,
    titolo: String,
    spiegazione: String,
    campi: Vec<DiscoImpCampo>,
    righe: Vec<DiscoImpRiga>,
    destinazioni: Vec<String>,
    vuoto: String,
    nota: String,
    aggiungi: String,
    segno_aggiungi: String,
    secondario: String,
    segno_secondario: String,
    primario: String,
    segno_primario: String,
    primario_spento: bool,
    fuoco: String,
}

/// «Foto», «Foto e Video», «Foto, Video e Musica».
fn elenca(nomi: &[String]) -> String {
    match nomi {
        [] => String::new(),
        [uno] => uno.clone(),
        [prime @ .., ultima] => format!("{} e {ultima}", prime.join(", ")),
    }
}

/// Lo stesso, coi primi tre e quanti altri.
fn riassunto(nomi: &[String]) -> String {
    match nomi.len() {
        0..=3 => elenca(nomi),
        n => format!("{} e altre {}", nomi[..2].join(", "), n - 2),
    }
}

fn nomi(percorsi: &[String]) -> Vec<String> {
    percorsi.iter().map(|p| nome_a_schermo(p)).collect()
}

const NESSUNA: &str = "Nessuna";

/// Dà a ogni comando il suo segno, e se li ricorda.
struct Segni {
    base: String,
    dati: HashMap<String, Comando>,
}

impl Segni {
    fn di(&mut self, c: Comando) -> String {
        let segno = vista::impronta(&(&self.base, &c));
        self.dati.insert(segno.clone(), c);
        segno
    }
}

/// La domanda, che cosa comporta, e il pulsante che lo fa.
fn conferma_di(v: &Voce, c: &ConfigDisco) -> (String, String, &'static str) {
    let resta = "I file restano dove sono.";
    match v {
        Voce::Cartella(Elenco::Guarda, p) => (format!("Non guardare più «{}»?", nome_a_schermo(p)), format!("Non ti proporrò più niente per i suoi file. {resta}"), "Non guardarla più"),
        Voce::Cartella(Elenco::Escluse, p) => (
            format!("Non escludere più «{}»?", nome_a_schermo(p)),
            format!("Se sta in una cartella da guardare la leggerò, e potrò proporti di spostare o togliere i suoi file. {resta}"),
            "Non escluderla più",
        ),
        Voce::Cartella(Elenco::Cloud, p) => (
            format!("Togliere il segno a «{}»?", nome_a_schermo(p)),
            format!("I suoi file mi sembreranno solo di questo PC, e potrò proporti di spostarli o toglierli. {resta}"),
            "Togli il segno",
        ),
        Voce::Destinazione(id) => {
            let nome = c.destinazioni.iter().find(|d| d.id == *id).map(|d| pulisci(&d.nome)).unwrap_or_default();
            let usata: Vec<String> = c.categorie.iter().filter(|g| g.destinazione.as_ref() == Some(id)).map(|g| pulisci(&g.nome)).collect();
            let senza = match usata.len() {
                0 => String::new(),
                1 => format!("{} resterà senza destinazione. ", usata[0]),
                _ => format!("{} resteranno senza destinazione. ", elenca(&usata)),
            };
            (format!("Togliere la destinazione «{nome}»?"), format!("{senza}{resta}"), "Togli")
        }
        Voce::Categoria(id) => {
            let nome = c.categorie.iter().find(|g| g.id == *id).map(|g| pulisci(&g.nome)).unwrap_or_default();
            (format!("Togliere la categoria «{nome}»?"), format!("Per quei tipi di file varrà quella che prende tutto il resto, se c'è. {resta}"), "Togli")
        }
    }
}

fn schermo(i: &Impostazioni) -> (Schermo, HashMap<String, Comando>) {
    let vuoto = Schermo { titolo: "Disco".into(), spiegazione: "Tiene in ordine le cartelle che scegli.".into(), ..Default::default() };
    let mut segni = Segni { base: i.quadro().map(|q| q.base.clone()).unwrap_or_default(), dati: HashMap::new() };
    let mut p = match &i.letto {
        // Nessuno ha risposto.
        Letto::Niente if i.errore && i.attende.is_none() => Schermo { chiave: "leggo".into(), secondario: "Riprova".into(), segno_secondario: segni.di(Comando::Rileggi), ..vuoto },
        Letto::Niente => Schermo { chiave: "leggo".into(), vuoto: "Leggo le impostazioni…".into(), ..vuoto },
        Letto::SenzaDati(e) => {
            let (frase, sotto) = carta::dati_rifiutati(*e);
            Schermo { chiave: "senza-dati".into(), vuoto: format!("{frase}. {sotto}"), secondario: "Riprova".into(), segno_secondario: segni.di(Comando::Rileggi), ..vuoto }
        }
        Letto::Ferma => Schermo {
            chiave: "ferma".into(),
            vuoto: "Le impostazioni sono cambiate da fuori, o non si leggono: prima di toccarle scegli che cosa farne, nella pagina Disco. Fino ad allora non controllo e non sposto niente.".into(),
            primario: "Apri la pagina Disco".into(),
            segno_primario: segni.di(Comando::PaginaDisco),
            ..vuoto
        },
        Letto::DaRiprendere(d) => {
            let perche = if d.si_sostituisce { format!("{} Scegli da dove ripartire: ti faccio vedere le cartelle, e comincio solo quando premi «Comincia».", d.perche) } else { d.perche.clone() };
            let mut p = Schermo { chiave: "riprendere".into(), vuoto: perche, ..vuoto };
            let mut da_capo = || ("Ricomincia da capo".to_owned(), segni.di(Comando::Riparti(false)));
            if d.si_sostituisce && d.di_prima {
                (p.secondario, p.segno_secondario) = da_capo();
                (p.primario, p.segno_primario) = ("Riprendi quelle di prima".into(), segni.di(Comando::Riparti(true)));
            } else {
                if d.si_sostituisce {
                    (p.primario, p.segno_primario) = da_capo();
                }
                (p.secondario, p.segno_secondario) = ("Riprova".into(), segni.di(Comando::Rileggi));
            }
            p
        }
        Letto::Quadro(q) => match &i.modulo {
            Some(m) => modulo(m, q, &mut segni),
            None => pagina(i, q, &mut segni, vuoto),
        },
    };
    p.fuoco = i.fuoco.as_ref().map(|c| segni.di_se_c_e(c)).unwrap_or_default();
    if i.fuoco_campo {
        p.fuoco = "campo0".into();
    }
    (p, segni.dati)
}

impl Segni {
    /// Il segno di un comando solo se è a schermo.
    fn di_se_c_e(&self, c: &Comando) -> String {
        self.dati.iter().find(|(_, d)| *d == c).map(|(s, _)| s.clone()).unwrap_or_default()
    }
}

/// Una riga con ciò che si può togliere: o il suo pulsante, o la conferma aperta.
fn togli(riga: DiscoImpRiga, v: Voce, i: &Impostazioni, q: &Quadro, segni: &mut Segni) -> DiscoImpRiga {
    if i.conferma.as_ref() == Some(&v) {
        let (domanda, conseguenza, fai) = conferma_di(&v, &q.config);
        // Senza gli altri comandi della riga: si risponde a questa.
        return DiscoImpRiga {
            gruppo: riga.gruppo,
            domanda: domanda.into(),
            conseguenza: conseguenza.into(),
            si_testo: fai.into(),
            si: segni.di(Comando::TogliSi(v)).into(),
            no: segni.di(Comando::Annulla).into(),
            indice: -1,
            ..Default::default()
        };
    }
    DiscoImpRiga { due_testo: "Togli…".into(), due_nome: format!("Togli {}, {}", riga.nome, riga.sotto).into(), due: segni.di(Comando::Togli(v)).into(), ..riga }
}

fn riga(nome: &str, sotto: &str) -> DiscoImpRiga {
    DiscoImpRiga { nome: nome.into(), sotto: sotto.into(), indice: -1, ..Default::default() }
}

fn perche(n: Option<&Option<NonSiLegge>>) -> String {
    match n {
        Some(Some(NonSiLegge::NonSiTrova)) => "Non si trova: per ora non la leggo.".into(),
        Some(Some(NonSiLegge::Dentro(e))) => format!("Non si legge: è dentro «{}».", nome_a_schermo(e)),
        Some(Some(NonSiLegge::NonSiPuo)) => "Non si può guardare: finché è in elenco non controllo niente. Toglila, o scegline un'altra.".into(),
        _ => String::new(),
    }
}

fn righe_cartelle(quale: Elenco, i: &Impostazioni, q: &Quadro, segni: &mut Segni) -> Vec<DiscoImpRiga> {
    let avviso = |n: usize| match quale {
        Elenco::Guarda => perche(q.non_si_leggono.get(n)),
        Elenco::Escluse | Elenco::Cloud => {
            let manca = q.mancano[usize::from(quale == Elenco::Cloud)].get(n) == Some(&true);
            if manca { "Non si trova: finché non so dove sta non controllo niente.".into() } else { String::new() }
        }
    };
    q.config
        .elenco(quale)
        .iter()
        .enumerate()
        .map(|(n, p)| {
            let r = DiscoImpRiga { avviso: avviso(n).into(), ..riga(&nome_a_schermo(p), &percorso_pulito(p)) };
            togli(r, Voce::Cartella(quale, p.clone()), i, q, segni)
        })
        .collect()
}

fn pagina(i: &Impostazioni, q: &Quadro, segni: &mut Segni, vuoto: Schermo) -> Schermo {
    let c = &q.config;
    // Nella bozza si torna alla prima accensione, se no alla pagina principale.
    let mut indietro = |a: Dove, testo: &str| (testo.to_owned(), segni.di(Comando::Vai(a)));
    match i.dove {
        Dove::Inizio => inizio(i, q, segni),
        Dove::Principale => {
            let (testo, segno) = if q.da_cominciare { indietro(Dove::Inizio, "‹ Prima di cominciare") } else { Default::default() };
            let mut apre = |gruppo: &str, nome: &str, quante: Option<usize>, sotto: String, avviso: String, c: Comando| DiscoImpRiga {
                gruppo: gruppo.into(),
                quante: quante.map(|n| n.to_string()).unwrap_or_default().into(),
                avviso: avviso.into(),
                apre: segni.di(c).into(),
                ..riga(nome, &sotto)
            };
            let non_lette = q.non_si_leggono.iter().flatten().count();
            let mancano = |k: usize| match q.mancano[k].iter().filter(|m| **m).count() {
                0 => String::new(),
                1 => "Una non si trova.".into(),
                n => format!("{n} non si trovano."),
            };
            let guardate = if c.guarda.is_empty() { "Nessuna: non controllo niente.".into() } else { riassunto(&nomi(&c.guarda)) };
            let escluse = if c.escluse.is_empty() { "Quelle di Windows e dei programmi.".into() } else { format!("{}, oltre a quelle di Windows e dei programmi.", riassunto(&nomi(&c.escluse))) };
            let cloud = if c.cloud.is_empty() { "OneDrive si riconosce da solo.".into() } else { format!("{}. OneDrive si riconosce da solo.", riassunto(&nomi(&c.cloud))) };
            let destinazioni: Vec<String> = c.destinazioni.iter().map(|d| pulisci(&d.nome)).collect();
            let destinazioni = if destinazioni.is_empty() { "Nessuna: non propongo di spostare niente.".into() } else { riassunto(&destinazioni) };
            let con = c.categorie.iter().filter(|g| g.destinazione.as_ref().is_some_and(|d| c.destinazioni.iter().any(|v| v.id == *d))).count();
            let categorie = match con {
                0 => "Dove va ogni tipo di file. Per ora nessuna ha una destinazione.".into(),
                1 => "Dove va ogni tipo di file. Una ha una destinazione.".into(),
                n => format!("Dove va ogni tipo di file. {n} hanno una destinazione."),
            };
            let corrente = if c.quando.solo_a_corrente { ", collegato alla corrente" } else { "" };
            let quando = format!("Una volta al giorno, dopo {} senza usare il PC{corrente}.", minuti(c.quando.inattivo_minuti));
            let soglie = format!("Avviso sotto il {} % libero, doppioni da {} KB.", c.soglie.spazio_percento, c.soglie.doppioni_kb);
            let righe = vec![
                apre("Cosa e dove", "Cartelle da guardare", Some(c.guarda.len()), guardate, match non_lette { 0 => String::new(), 1 => "Una non si legge.".into(), n => format!("{n} non si leggono.") }, Comando::Vai(Dove::Cartelle(Elenco::Guarda))),
                apre("", "Cartelle escluse", Some(c.escluse.len()), escluse, mancano(0), Comando::Vai(Dove::Cartelle(Elenco::Escluse))),
                apre("", "Cartelle nel cloud", Some(c.cloud.len()), cloud, mancano(1), Comando::Vai(Dove::Cartelle(Elenco::Cloud))),
                apre("", "Destinazioni", Some(c.destinazioni.len()), destinazioni, String::new(), Comando::Vai(Dove::Destinazioni)),
                apre("", "Categorie", Some(c.categorie.len()), categorie, String::new(), Comando::Vai(Dove::Categorie)),
                apre("Come", "Quando lavorare", None, quando, String::new(), Comando::Modulo(Che::Quando)),
                apre("", "Soglie", None, soglie, String::new(), Comando::Modulo(Che::Soglie)),
            ];
            Schermo {
                chiave: "principale".into(),
                indietro: testo,
                segno_indietro: segno,
                nota: if q.da_cominciare { "Non ho ancora salvato niente, e non leggo niente: lo faccio solo quando premi «Comincia».".into() } else { String::new() },
                righe,
                ..vuoto
            }
        }
        Dove::Cartelle(quale) => {
            let (testo, segno) = indietro(Dove::Principale, "‹ Disco");
            let (chiave, titolo, spiegazione, se_vuoto, nota) = match quale {
                Elenco::Guarda => ("guarda", "Cartelle da guardare", "Le leggo e ti propongo che cosa fare. Senza il tuo sì non sposto e non elimino niente.", "Nessuna: non controllo niente.", ""),
                Elenco::Escluse => ("escluse", "Cartelle escluse", "Qui dentro non leggo e non tocco niente, oltre che nelle cartelle di Windows e dei programmi.", "Nessuna, oltre a quelle di Windows e dei programmi.", ""),
                Elenco::Cloud => (
                    "cloud",
                    "Cartelle nel cloud",
                    "Dei file che stanno anche altrove non tocco niente. OneDrive si riconosce da solo.",
                    "Nessuna segnata a mano.",
                    "Google Drive e Dropbox possono non essere riconosciuti: se ne usi uno, aggiungi qui la sua cartella.",
                ),
            };
            Schermo {
                chiave: chiave.into(),
                indietro: testo,
                segno_indietro: segno,
                titolo: titolo.into(),
                spiegazione: spiegazione.into(),
                vuoto: if c.elenco(quale).is_empty() { se_vuoto.into() } else { String::new() },
                nota: nota.into(),
                aggiungi: "Aggiungi una cartella…".into(),
                segno_aggiungi: segni.di(Comando::Aggiungi(quale)),
                righe: righe_cartelle(quale, i, q, segni),
                ..Default::default()
            }
        }
        Dove::Destinazioni => {
            let (testo, segno) = indietro(Dove::Principale, "‹ Disco");
            let righe = c.destinazioni.iter().zip(&q.destinazioni).map(|(d, spazio)| {
                let (sotto, avviso) = match spazio {
                    None => (percorso_pulito(&d.percorso), "Non disponibile: la cartella non c'è, o dietro c'è un altro disco."),
                    Some(Some(s)) => (format!("{} · {} liberi", percorso_pulito(&d.percorso), quanto(s.libero)), ""),
                    Some(None) => (percorso_pulito(&d.percorso), ""),
                };
                let nome = pulisci(&d.nome);
                let r = DiscoImpRiga {
                    avviso: avviso.into(),
                    uno_testo: "Modifica".into(),
                    uno_nome: format!("Modifica {nome}").into(),
                    uno: segni.di(Comando::Modulo(Che::Destinazione(Some(d.id.clone())))).into(),
                    ..riga(&nome, &sotto)
                };
                togli(r, Voce::Destinazione(d.id.clone()), i, q, segni)
            });
            let righe = righe.collect();
            Schermo {
                chiave: "destinazioni".into(),
                indietro: testo,
                segno_indietro: segno,
                titolo: "Destinazioni".into(),
                spiegazione: "Dove posso spostare i file, sempre dopo il tuo sì.".into(),
                vuoto: if c.destinazioni.is_empty() { "Nessuna: finché non ne aggiungi una non propongo di spostare niente.".into() } else { String::new() },
                nota: "Per ora solo cartelle su questo PC.".into(),
                aggiungi: "Nuova destinazione…".into(),
                segno_aggiungi: segni.di(Comando::Modulo(Che::Destinazione(None))),
                righe,
                ..Default::default()
            }
        }
        Dove::Categorie => {
            let (testo, segno) = indietro(Dove::Principale, "‹ Disco");
            let righe = c.categorie.iter().map(|g| {
                let nome = pulisci(&g.nome);
                let r = DiscoImpRiga {
                    scelta: segni.di(Comando::DoveVa(g.id.clone())).into(),
                    scelta_nome: format!("Destinazione di {nome}").into(),
                    indice: posto_destinazione(c, g.destinazione.as_ref()),
                    uno_testo: "Modifica".into(),
                    uno_nome: format!("Modifica {nome}").into(),
                    uno: segni.di(Comando::Modulo(Che::Categoria(Some(g.id.clone())))).into(),
                    ..riga(&nome, &estensioni_a_schermo(g))
                };
                togli(r, Voce::Categoria(g.id.clone()), i, q, segni)
            });
            let righe = righe.collect();
            Schermo {
                chiave: "categorie".into(),
                indietro: testo,
                segno_indietro: segno,
                titolo: "Categorie".into(),
                spiegazione: "Dove va ogni tipo di file. Senza destinazione non propongo di spostarlo.".into(),
                destinazioni: voci_destinazioni(c),
                vuoto: if c.categorie.is_empty() { "Nessuna.".into() } else { String::new() },
                aggiungi: "Nuova categoria…".into(),
                segno_aggiungi: segni.di(Comando::Modulo(Che::Categoria(None))),
                righe,
                ..Default::default()
            }
        }
    }
}

fn minuti(n: u16) -> String {
    if n == 1 { "un minuto".into() } else { format!("{n} minuti") }
}

fn estensioni_a_schermo(g: &Categoria) -> String {
    let tipi = if g.estensioni.is_empty() { "Tutto ciò che non sta nelle altre".into() } else { pulisci(&g.estensioni.join(" ")) };
    // La sottocartella per prima: i tipi di file possono non starci tutti.
    if g.sotto.is_empty() { tipi } else { format!("In «{}» · {tipi}", percorso_pulito(&g.sotto)) }
}

/// «Nessuna» e poi le destinazioni.
fn voci_destinazioni(c: &ConfigDisco) -> Vec<String> {
    std::iter::once(NESSUNA.to_owned()).chain(c.destinazioni.iter().map(|d| pulisci(&d.nome))).collect()
}

fn posto_destinazione(c: &ConfigDisco, id: Option<&String>) -> i32 {
    id.and_then(|id| c.destinazioni.iter().position(|d| d.id == *id)).map_or(0, |n| n as i32 + 1)
}

/// Se `p` è `sopra`, o ci sta dentro, com'è scritto.
fn sta_in(p: &str, sopra: &str) -> bool {
    let (p, sopra) = (p.to_lowercase(), sopra.to_lowercase());
    p.strip_prefix(sopra.trim_end_matches('\\')).is_some_and(|resto| resto.is_empty() || resto.starts_with('\\'))
}

fn inizio(i: &Impostazioni, q: &Quadro, segni: &mut Segni) -> Schermo {
    let avviso = |c: &Cartella| match q.config.guarda.iter().find(|g| sta_in(&c.percorso, g)) {
        _ if c.accesa => perche(Some(&c.non_si_legge)),
        Some(g) => format!("La guardo lo stesso: è dentro «{}». Se non vuoi, aggiungila alle escluse.", nome_a_schermo(g)),
        None => String::new(),
    };
    let mut righe: Vec<DiscoImpRiga> = q
        .cartelle
        .iter()
        .map(|c| DiscoImpRiga {
            interruttore: segni.di(Comando::Commuta(c.percorso.clone())).into(),
            acceso: c.accesa,
            avviso: avviso(c).into(),
            ..riga(&nome_a_schermo(&c.percorso), &percorso_pulito(&c.percorso))
        })
        .collect();
    let mut escluse = righe_cartelle(Elenco::Escluse, i, q, segni);
    if let Some(prima) = escluse.first_mut() {
        prima.gruppo = "Qui non guardo mai".into();
    }
    righe.extend(escluse);
    // Fin qui non si è scritto niente: chi ha scelto per sbaglio torna indietro.
    let (indietro, segno_indietro) = if q.ripresa.is_some() { ("‹ Indietro".into(), segni.di(Comando::TornaAScegliere)) } else { Default::default() };
    Schermo {
        chiave: "inizio".into(),
        indietro,
        segno_indietro,
        titolo: "Quali cartelle posso guardare?".into(),
        spiegazione: "Non sposto e non elimino niente senza il tuo sì. Finché non premi «Comincia» non leggo niente.".into(),
        vuoto: if righe.is_empty() { "Aggiungi almeno una cartella.".into() } else { String::new() },
        righe,
        aggiungi: "Aggiungi una cartella…".into(),
        segno_aggiungi: segni.di(Comando::Aggiungi(Elenco::Guarda)),
        secondario: "Altre impostazioni".into(),
        segno_secondario: segni.di(Comando::Vai(Dove::Principale)),
        primario: "Comincia".into(),
        segno_primario: segni.di(Comando::Comincia),
        primario_spento: q.config.guarda.is_empty(),
        ..Default::default()
    }
}

fn modulo(m: &Modulo, q: &Quadro, segni: &mut Segni) -> Schermo {
    let campo = |n: usize, etichetta: &str, descrizione: &str| DiscoImpCampo {
        etichetta: etichetta.into(),
        descrizione: descrizione.into(),
        testo: m.testi[n].as_str().into(),
        errore: m.errori[n].as_str().into(),
    };
    let (chiave, titolo, spiegazione, campi, righe): (_, _, _, Vec<DiscoImpCampo>, Vec<DiscoImpRiga>) = match &m.che {
        Che::Destinazione(id) => {
            let (sotto, avviso) = match &m.cartella {
                _ if m.provo => ("Guardo se ci posso scrivere…".into(), String::new()),
                Some(d) => (format!("{}{}", percorso_pulito(&d.percorso), m.va_bene), m.non_va.clone()),
                None => ("Nessuna".into(), m.non_va.clone()),
            };
            let r = DiscoImpRiga { avviso: avviso.into(), uno_testo: "Sfoglia…".into(), uno_nome: "Sfoglia: scegli la cartella".into(), uno: segni.di(Comando::Sfoglia).into(), ..riga("Cartella", &sotto) };
            let titolo = if id.is_some() { "Modifica la destinazione" } else { "Nuova destinazione" };
            ("destinazione", titolo, "Per ora solo cartelle su questo PC.", vec![campo(0, "Nome", "Vuoto: il nome della cartella.")], vec![r])
        }
        Che::Categoria(id) => {
            let tutto_il_resto = id.as_ref().and_then(|id| q.config.categorie.iter().find(|g| g.id == *id)).is_some_and(|g| g.estensioni.is_empty());
            let tipi = if tutto_il_resto { "Vuoto: tutto ciò che non sta nelle altre." } else { "Separati da uno spazio: pdf docx odt." };
            let r = DiscoImpRiga {
                scelta: segni.di(Comando::DoveModulo).into(),
                scelta_nome: "Destinazione".into(),
                indice: posto_destinazione(&q.config, m.destinazione.as_ref()),
                ..riga("Destinazione", "Senza, non propongo di spostare questi file.")
            };
            let titolo = if id.is_some() { "Modifica la categoria" } else { "Nuova categoria" };
            let campi = vec![campo(0, "Nome", ""), campo(1, "Tipi di file", tipi), campo(2, "Sottocartella", "Nella destinazione. Vuoto: la destinazione stessa.")];
            ("categoria", titolo, "Quali file, e dove vanno.", campi, vec![r])
        }
        Che::Quando => {
            let r = DiscoImpRiga {
                interruttore: segni.di(Comando::Corrente).into(),
                acceso: m.corrente,
                ..riga("Solo se collegato alla corrente", "Se no lavoro anche a batteria.")
            };
            let aiuto = format!("Da {} a {}. Quando torni al PC mi fermo.", MINUTI.0, MINUTI.1);
            ("quando", "Quando lavorare", "Una volta al giorno, quando non usi il PC.", vec![campo(0, "Minuti senza usare il PC", &aiuto)], vec![r])
        }
        Che::Soglie => {
            let libero = format!("Da {} a {}. Sotto questa parte di disco libero ti avviso.", SPAZIO_PERCENTO.0, SPAZIO_PERCENTO.1);
            let doppioni = format!("Da {} a {}. I file più piccoli non li confronto.", DOPPIONI_KB.0, DOPPIONI_KB.1);
            ("soglie", "Soglie", "Quando avvisarti dello spazio, e quali doppioni cercare.", vec![campo(0, "Spazio libero, in %", &libero), campo(1, "Doppioni da, in KB", &doppioni)], Vec::new())
        }
    };
    let nuova = matches!(&m.che, Che::Destinazione(None) | Che::Categoria(None));
    Schermo {
        chiave: chiave.into(),
        titolo: titolo.into(),
        spiegazione: spiegazione.into(),
        destinazioni: voci_destinazioni(&q.config),
        campi,
        righe,
        secondario: "Annulla".into(),
        segno_secondario: segni.di(Comando::LasciaModulo),
        primario: if nuova { "Aggiungi" } else { "Salva" }.into(),
        segno_primario: segni.di(Comando::Salva),
        primario_spento: m.provo || matches!(m.che, Che::Destinazione(_)) && m.cartella.is_none(),
        ..Default::default()
    }
}

/// Il modulo diventa una modifica; se no gli errori, uno per campo.
fn compila(m: &Modulo, c: &ConfigDisco) -> Result<Cambio, Vec<String>> {
    let mut errori = vec![String::new(); m.testi.len()];
    let testo = |n: usize| m.testi[n].trim();
    let numero = |n: usize, (minimo, massimo): (u32, u32), errori: &mut Vec<String>| {
        let letto = testo(n).parse::<u32>().ok().filter(|v| (minimo..=massimo).contains(v));
        if letto.is_none() {
            errori[n] = format!("Scrivi un numero intero da {minimo} a {massimo}.");
        }
        letto.unwrap_or_default()
    };
    let cambio = match &m.che {
        Che::Destinazione(id) => {
            let mut d = m.cartella.clone().ok_or_else(|| errori.clone())?;
            if !testo(0).is_empty() {
                d.nome = testo(0).into();
            }
            if c.destinazioni.iter().any(|a| Some(&a.id) != id.as_ref() && stesso_nome(&a.nome, &d.nome)) || stesso_nome(&d.nome, NESSUNA) {
                errori[0] = "C'è già una destinazione con questo nome.".into();
            }
            Cambio::Destinazione(d, id.is_none())
        }
        Che::Categoria(id) => {
            let prima = id.as_ref().and_then(|id| c.categorie.iter().find(|g| g.id == *id));
            if testo(0).is_empty() {
                errori[0] = "Scrivi un nome.".into();
            } else if c.categorie.iter().any(|g| Some(&g.id) != id.as_ref() && stesso_nome(&g.nome, testo(0))) {
                errori[0] = "C'è già una categoria con questo nome.".into();
            }
            let mut tipi: Vec<String> = Vec::new();
            for t in testo(1).split(|c: char| c.is_whitespace() || c == ',' || c == ';').map(|t| t.trim_start_matches('.').to_lowercase()).filter(|t| !t.is_empty()) {
                let di_altri = c.categorie.iter().find(|g| Some(&g.id) != id.as_ref() && g.estensioni.contains(&t));
                if t.contains(['.', '\\']) || !sotto_valida(&format!("a.{t}")) {
                    errori[1] = format!("«{}» non è un tipo di file.", pulisci(&t));
                } else if let Some(g) = di_altri {
                    errori[1] = format!("«{}» è già in «{}».", pulisci(&t), pulisci(&g.nome));
                }
                if !tipi.contains(&t) {
                    tipi.push(t);
                }
            }
            if tipi.is_empty() && !prima.is_some_and(|g| g.estensioni.is_empty()) {
                errori[1] = "Scrivi almeno un tipo di file.".into();
            }
            let sotto = testo(2).replace('/', "\\").trim_end_matches('\\').to_owned();
            if !sotto_valida(&sotto) {
                errori[2] = "Questa sottocartella non si può usare.".into();
            }
            let id = id.clone().or_else(a_caso).unwrap_or_default();
            let extra = prima.map(|g| g.extra.clone()).unwrap_or_default();
            Cambio::Categoria(Categoria { id, nome: testo(0).into(), estensioni: tipi, destinazione: m.destinazione.clone(), sotto, extra }, prima.is_none())
        }
        Che::Quando => {
            let n = numero(0, (MINUTI.0.into(), MINUTI.1.into()), &mut errori);
            Cambio::Quando(n as u16, m.corrente)
        }
        Che::Soglie => {
            let percento = numero(0, (SPAZIO_PERCENTO.0.into(), SPAZIO_PERCENTO.1.into()), &mut errori);
            let kb = numero(1, DOPPIONI_KB, &mut errori);
            Cambio::Soglie(kb, percento as u8)
        }
    };
    if errori.iter().all(String::is_empty) { Ok(cambio) } else { Err(errori) }
}

/// Come si leggono: due nomi che a schermo sono uguali non si distinguono.
fn stesso_nome(a: &str, b: &str) -> bool {
    pulisci(a).to_lowercase() == pulisci(b).to_lowercase()
}

// ─── Nel ponte ───────────────────────────────────────────────────────────────────────────────────

impl Ponte {
    fn disco_acceso(&self) -> bool {
        self.casa.con_config(|c| attivo(&c.moduli, DISCO.id))
    }

    /// La finestra delle Impostazioni appena creata.
    pub(crate) fn collega_disco(&self, f: &FinestraImpostazioni) {
        f.set_disco_acceso(self.disco_acceso());
        let g = f.global::<DiscoImp>();
        g.on_aperta(|si, col_fuoco| {
            if let Some(p) = super::super::ponte() {
                p.disco_imp_aperta(si, col_fuoco);
            }
        });
        g.on_comando(|segno: slint::SharedString| {
            if let Some(p) = super::super::ponte() {
                p.disco_imp_comando(&segno, None);
            }
        });
        g.on_scegli(|segno: slint::SharedString, i| {
            if let Some(p) = super::super::ponte() {
                p.disco_imp_comando(&segno, Some(i));
            }
        });
        g.on_scritto(|campo, testo: slint::SharedString| {
            if let Some(p) = super::super::ponte() {
                p.disco_imp_scritto(campo, &testo);
            }
        });
        g.on_esci(|| super::super::ponte().is_some_and(|p| p.disco_imp_esci()));
    }

    /// Le Impostazioni sul punto giusto: la pagina principale, un elenco, o la prima accensione.
    pub(super) fn disco_apri_impostazioni(&self, elenco: Option<Elenco>) {
        {
            let mut i = self.disco.impostazioni.borrow_mut();
            if i.attende != Some(Attende::Salvataggio) {
                let casa = if i.quadro().is_some_and(|q| q.da_cominciare) { Dove::Inizio } else { Dove::Principale };
                (i.dove, i.modulo, i.conferma) = (elenco.map_or(casa, Dove::Cartelle), None, None);
            }
        }
        crate::finestra_impostazioni::apri_al_punto(crate::finestra_impostazioni::PUNTO_DISCO, || self.chiedi_impostazioni());
        // Già aperte lì, la sezione non cambia e nessuno la riscrive.
        self.disco_imp_scrivi();
    }

    /// La sezione si vede, o non si vede più. `col_fuoco`: la si è chiesta da un'altra parte, non dalla colonna.
    fn disco_imp_aperta(&self, si: bool, col_fuoco: bool) {
        if !si || !self.disco_acceso() {
            return self.disco_imp_chiusa();
        }
        let legge = {
            let mut i = self.disco.impostazioni.borrow_mut();
            if i.aperta && i.attende == Some(Attende::Salvataggio) {
                // La risposta porta già come sono dopo, e se non è riuscita lo dice.
                i.da_fuori |= col_fuoco;
                return;
            }
            let legge = i.aperta && i.modulo.is_none() && i.attende == Some(Attende::Lettura);
            i.aperta = true;
            (i.modulo, i.conferma) = (None, None);
            i.dice("", false);
            if col_fuoco {
                i.da_fuori = true;
            }
            legge
        };
        if !legge {
            self.disco_imp_rileggi();
        }
        self.disco_imp_scrivi();
    }

    /// Chiusa la sezione o la finestra, o spento il modulo: ciò che era ancora da provare non si salva più. Una bozza cambiata
    /// dalla persona aspetta che riapra, finché il modulo è acceso.
    pub(crate) fn disco_imp_chiusa(&self) {
        let acceso = self.disco_acceso();
        let mut i = self.disco.impostazioni.borrow_mut();
        i.serve.store(false, Ordering::SeqCst);
        let numero = i.numero + 1;
        *i = match i.bozza_toccata().filter(|_| acceso) {
            Some(b) => Impostazioni { numero, tenuta: Some(b), toccata: true, ..Default::default() },
            None => Impostazioni { numero, ..Default::default() },
        };
    }

    /// I thread di Disco sono ripartiti: ciò che si era chiesto a quelli di prima non arriva più.
    pub(super) fn disco_imp_da_capo(&self, acceso: bool) {
        if !acceso {
            return self.disco_imp_chiusa();
        }
        {
            let mut i = self.disco.impostazioni.borrow_mut();
            if !i.aperta {
                return;
            }
            if i.attende == Some(Attende::Salvataggio) {
                i.dice(NON_SO_SE_SALVATE, true);
            }
        }
        self.disco_imp_rileggi();
    }

    /// Le impostazioni sono cambiate da un'altra parte. Ciò che si sta salvando, scegliendo o provando qui non si butta: si
    /// rilegge dopo.
    fn disco_imp_rinfresca(&self) {
        {
            let mut i = self.disco.impostazioni.borrow_mut();
            i.da_rileggere = i.aperta;
        }
        self.disco_imp_se_serve();
    }

    fn disco_imp_se_serve(&self) {
        let adesso = {
            let i = self.disco.impostazioni.borrow();
            i.aperta && i.da_rileggere && !i.in_attesa()
        };
        if adesso {
            self.disco_imp_rileggi();
        }
    }

    fn disco_imp_rileggi(&self) {
        self.disco.impostazioni.borrow_mut().da_rileggere = false;
        self.disco_imp_chiedi(Cosa::Leggi, Attende::Lettura);
    }

    /// Chiede al thread dei lavori; se non c'è, perché manca la prima configurazione o si è fermato, a uno fatto apposta.
    fn disco_imp_chiedi(&self, cosa: Cosa, attende: Attende) {
        if !self.disco_acceso() {
            return;
        }
        let Some(m) = self.disco.mezzi.borrow().clone() else { return };
        let (numero, serve) = self.disco.impostazioni.borrow_mut().chiede(attende);
        let configurato = self.casa.con_config(|c| c.disco_configurato);
        let accensione = self.disco.accensione.get();
        let domanda = Domanda { numero, configurato, cosa, serve, a: Some((m.clone(), accensione)) };
        let domanda = {
            let d = self.disco.dentro.borrow();
            match d.officina.as_ref().filter(|o| !o.finita() && !matches!(d.stato, Stato::SenzaDati(_))) {
                Some(o) => match o.invio.send(Lavoro::Impostazioni(Box::new(domanda))) {
                    Ok(()) => return,
                    Err(mpsc::SendError(Lavoro::Impostazioni(d))) => *d,
                    Err(_) => return,
                },
                None => domanda,
            }
        };
        // Se non parte, la domanda cade e lo dice lei.
        let _ = std::thread::Builder::new().name("disco-impostazioni".into()).spawn(move || {
            let r = match (m.dati)(&*(m.sistema)()) {
                Ok(dati) => svolgi(&m, &dati, &domanda),
                Err(e) => Risultato { letto: Letto::SenzaDati(e), ..Default::default() },
            };
            domanda.rispondi(r);
        });
    }

    /// Una modifica chiesta dalla pagina Disco, che nomina una cartella sola. Falso se non c'è chi la fa.
    pub(super) fn disco_cambia_cartella(&self, cambio: Cambio) -> bool {
        let (d, m) = (self.disco.dentro.borrow(), self.disco.mezzi.borrow().clone());
        let (Some(o), Some(m)) = (&d.officina, m) else { return false };
        let a = Some((m, self.disco.accensione.get()));
        let domanda = Domanda { numero: DALLA_PAGINA, configurato: true, cosa: Cosa::Cambia(cambio, Davanti::SoloLei), serve: Arc::new(AtomicBool::new(true)), a };
        match o.invio.send(Lavoro::Impostazioni(Box::new(domanda))) {
            Ok(()) => true,
            Err(mpsc::SendError(l)) => {
                if let Lavoro::Impostazioni(mut d) = l {
                    // Mai arrivata: lo dice chi ha chiesto.
                    d.a = None;
                }
                false
            }
        }
    }

    /// Una modifica alle impostazioni che si vedono.
    fn disco_imp_cambia(&self, cambio: Cambio) {
        let Some(davanti) = self.disco.impostazioni.borrow().davanti() else { return };
        self.disco_imp_chiedi(Cosa::Cambia(cambio, davanti), Attende::Salvataggio);
    }

    /// La finestra di Windows per scegliere una cartella. Una per volta: con una già aperta non fa niente.
    pub(super) fn disco_scegli_cartella(&self, torna: impl FnOnce(CartellaScelta) -> Notizia + Send + 'static) {
        let Some(m) = self.disco.mezzi.borrow().clone() else { return };
        if self.disco.finestra_aperta.swap(true, Ordering::SeqCst) {
            return;
        }
        /// Se il thread della finestra non nasce, la risposta non arriva: si libera lo stesso.
        struct Libera(Arc<AtomicBool>);
        impl Drop for Libera {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let (libera, accensione, di) = (Libera(self.disco.finestra_aperta.clone()), self.disco.accensione.get(), m.clone());
        (m.scegli)(Box::new(move |scelta| {
            drop(libera);
            (di.torna)(accensione, torna(CartellaScelta(scelta)));
        }));
    }

    fn disco_imp_scegli(&self, per: Option<Elenco>) {
        if self.disco.finestra_aperta.load(Ordering::SeqCst) {
            // Quella aperta vale ancora per chi l'ha chiesta.
            return self.disco.impostazioni.borrow_mut().dice(GIA_APERTA, true);
        }
        let numero = self.disco.impostazioni.borrow_mut().chiede(Attende::Scelta(per)).0;
        self.disco_scegli_cartella(move |s| Notizia::ImpostazioniScelta(numero, s));
    }

    /// La cartella scelta. Se intanto la persona ha fatto altro non vale più.
    pub(super) fn disco_imp_scelta(&self, numero: u64, s: CartellaScelta) {
        let per = {
            let mut i = self.disco.impostazioni.borrow_mut();
            let (true, Some(Attende::Scelta(per))) = (i.numero == numero, i.attende) else { return };
            i.attende = None;
            i.dice("", false);
            per
        };
        let testo = s.0.map(|p| p.to_str().map(str::to_owned));
        match (testo, per) {
            // Annullato.
            (None, _) => {}
            (Some(None), _) => self.disco.impostazioni.borrow_mut().dice(NON_SI_USA, true),
            (Some(Some(p)), Some(elenco)) => self.disco_imp_cambia(Cambio::Aggiungi(elenco, p)),
            (Some(Some(p)), None) => {
                let davanti = self.disco.impostazioni.borrow().davanti();
                let id = {
                    let mut i = self.disco.impostazioni.borrow_mut();
                    let Some(Modulo { che: Che::Destinazione(id), provo, non_va, .. }) = &mut i.modulo else { return };
                    *provo = true;
                    non_va.clear();
                    id.clone()
                };
                if let Some(davanti) = davanti {
                    self.disco_imp_chiedi(Cosa::Prova(p, id, davanti), Attende::Lettura);
                }
            }
        }
        self.disco_imp_se_serve();
        self.disco_imp_scrivi();
    }

    /// Com'è andata. Ciò che è cambiato sul disco conta sempre; ciò che si vede solo se è l'ultima cosa chiesta.
    pub(super) fn disco_imp_arrivato(&self, numero: u64, r: Risultato) {
        if r.cominciato {
            self.casa.aggiorna_config(|c| c.disco_configurato = true);
        }
        let (cominciato, scritto, cartelle) = (r.cominciato, r.scritto.is_some(), r.scritto == Some(true));
        let (perso, nota) = (r.perso, (numero == DALLA_PAGINA).then(|| r.errore.clone()));
        let mia = {
            let mut i = self.disco.impostazioni.borrow_mut();
            let mia = i.aperta && i.numero == numero;
            if r.cominciato {
                i.senza_bozza();
                i.letto = Letto::Niente;
            }
            if mia {
                i.arrivato(r);
            }
            mia
        };
        if cominciato {
            self.disco_impostato();
        }
        if cominciato || cartelle {
            // R43: le proposte di prima non valgono più. Con un'azione in corso aspetta che finisca.
            self.disco_controlla_ora();
        }
        if perso && (nota.is_some() || mia && self.disco.impostazioni.borrow().da_rileggere) {
            // Il thread che doveva rispondere non c'è più.
            self.disco_da_capo();
        }
        if let Some(nota) = nota {
            // Per ultima: il controllo nuovo toglie quella di prima.
            self.disco.dentro.borrow_mut().nota_cartella = nota;
            self.disco_mostra();
        }
        if !mia && (cominciato || scritto) {
            // Cambiate dalla pagina Disco, o da una richiesta di prima: qui si vedono come sono adesso.
            self.disco_imp_rinfresca();
        }
        self.disco_imp_se_serve();
        if mia {
            self.disco_imp_scrivi();
        }
    }

    /// Le impostazioni valgono o non valgono più, visto dai lavori: la sezione aperta dice lo stesso.
    pub(super) fn disco_imp_segui(&self) {
        let da_rileggere = {
            let (d, i) = (self.disco.dentro.borrow(), self.disco.impostazioni.borrow());
            let uguali = match (&d.stato, &i.letto) {
                (Stato::Ferma(..), l) => matches!(l, Letto::Ferma),
                (Stato::SenzaDati(_), l) => matches!(l, Letto::SenzaDati(_)),
                (Stato::Pronta | Stato::Rifiutata(_), l) => matches!(l, Letto::Quadro(_)),
                _ => true,
            };
            // Un thread che non parte non risponde a ciò che gli si era chiesto.
            i.aperta && !uguali && (i.attende.is_none() || matches!(d.stato, Stato::SenzaDati(_)))
        };
        if da_rileggere {
            self.disco_imp_rileggi();
        }
    }

    /// Un comando a schermo. `scelta`: la voce presa da un selettore.
    fn disco_imp_comando(&self, segno: &str, scelta: Option<i32>) {
        let comando = {
            let mut i = self.disco.impostazioni.borrow_mut();
            // Mentre si salva si aspetta: ciò che si vede sta per cambiare.
            let libero = i.aperta && i.attende != Some(Attende::Salvataggio);
            let comando = i.mostrato.get(segno).filter(|_| libero).cloned();
            if comando.is_some() {
                i.dice("", false);
                (i.fuoco, i.fuoco_campo) = (None, false);
            }
            comando
        };
        if let Some(c) = comando.filter(|_| self.disco_acceso()) {
            self.disco_imp_fai(c, scelta);
            self.disco_imp_se_serve();
        }
        self.disco_imp_scrivi();
    }

    fn disco_imp_fai(&self, comando: Comando, scelta: Option<i32>) {
        let mut i = self.disco.impostazioni.borrow_mut();
        // La finestra di Windows ancora aperta, o una cartella ancora da provare, non rispondono a ciò che si guarda dopo.
        let lascia = |i: &mut Impostazioni| {
            if matches!(i.attende, Some(Attende::Scelta(_))) || i.modulo.as_ref().is_some_and(|m| m.provo) {
                i.numero += 1;
                i.attende = None;
            }
        };
        match comando {
            Comando::Vai(dove) => {
                lascia(&mut i);
                let da = std::mem::replace(&mut i.dove, dove);
                i.conferma = None;
                // Tornando indietro il fuoco va su ciò da cui si era entrati.
                i.fuoco = Some(match (dove, da) {
                    (Dove::Principale, Dove::Cartelle(_) | Dove::Destinazioni | Dove::Categorie) => Comando::Vai(da),
                    (Dove::Inizio, _) => Comando::Vai(Dove::Principale),
                    (Dove::Principale, _) => Comando::Vai(Dove::Inizio),
                    _ => Comando::Vai(Dove::Principale),
                });
            }
            Comando::Aggiungi(elenco) => {
                drop(i);
                self.disco_imp_scegli(Some(elenco));
            }
            Comando::Togli(v) => {
                lascia(&mut i);
                (i.conferma, i.fuoco) = (Some(v), Some(Comando::Annulla));
            }
            Comando::Annulla => i.fuoco = i.conferma.take().map(Comando::Togli),
            Comando::TogliSi(v) => {
                if i.conferma.take().as_ref() != Some(&v) {
                    return;
                }
                let (cambio, poi) = match v {
                    Voce::Cartella(quale, p) => (Cambio::Togli(quale, p), Comando::Aggiungi(if i.dove == Dove::Inizio { Elenco::Guarda } else { quale })),
                    Voce::Destinazione(id) => (Cambio::TogliDestinazione(id), Comando::Modulo(Che::Destinazione(None))),
                    Voce::Categoria(id) => (Cambio::TogliCategoria(id), Comando::Modulo(Che::Categoria(None))),
                };
                i.fuoco = Some(poi);
                drop(i);
                self.disco_imp_cambia(cambio);
            }
            Comando::Commuta(p) => i.commuta(&p),
            Comando::Comincia => {
                let Some(q) = i.quadro() else { return };
                let cosa = Cosa::Comincia(Box::new(q.clone()));
                drop(i);
                if self.impostazioni_non_lette() {
                    // Non si potrebbe ricordare che si è cominciato.
                    self.disco.impostazioni.borrow_mut().dice(super::super::FRASE_NON_LETTA, true);
                    return;
                }
                self.disco_imp_chiedi(cosa, Attende::Salvataggio);
            }
            Comando::Modulo(che) => {
                lascia(&mut i);
                i.apri_modulo(che);
            }
            Comando::LasciaModulo => {
                lascia(&mut i);
                i.lascia_modulo();
            }
            Comando::Sfoglia => {
                drop(i);
                self.disco_imp_scegli(None);
            }
            Comando::Corrente => {
                if let Some(m) = &mut i.modulo {
                    m.corrente = !m.corrente;
                }
            }
            Comando::DoveModulo => {
                let id = i.destinazione_scelta(scelta);
                if let (Some(m), Some(id)) = (&mut i.modulo, id) {
                    m.destinazione = id;
                }
            }
            Comando::DoveVa(categoria) => {
                let Some(id) = i.destinazione_scelta(scelta) else { return };
                let Some(g) = i.quadro().and_then(|q| q.config.categorie.iter().find(|g| g.id == categoria)) else { return };
                let cambio = Cambio::Categoria(Categoria { destinazione: id, ..g.clone() }, false);
                drop(i);
                self.disco_imp_cambia(cambio);
            }
            Comando::Salva => {
                let fatto = {
                    let i = &mut *i;
                    let (Some(m), Letto::Quadro(q)) = (&mut i.modulo, &i.letto) else { return };
                    if m.provo {
                        return;
                    }
                    let fatto = compila(m, &q.config);
                    m.errori = fatto.as_ref().err().cloned().unwrap_or_else(|| vec![String::new(); m.testi.len()]);
                    fatto
                };
                drop(i);
                if let Ok(cambio) = fatto {
                    self.disco_imp_cambia(cambio);
                }
            }
            Comando::PaginaDisco => {
                drop(i);
                self.disco_imp_pagina();
            }
            Comando::Riparti(da_prima) => {
                drop(i);
                self.disco_imp_chiedi(Cosa::Riparti(da_prima), Attende::Salvataggio);
            }
            Comando::TornaAScegliere => {
                let Some(ripresa) = i.quadro().and_then(|q| q.ripresa) else { return };
                lascia(&mut i);
                i.senza_bozza();
                (i.letto, i.conferma, i.fuoco) = (Letto::Niente, None, Some(Comando::Riparti(ripresa)));
                drop(i);
                self.disco_imp_rileggi();
            }
            Comando::Rileggi => {
                drop(i);
                self.disco_imp_rileggi();
            }
        }
    }

    /// Le impostazioni non vanno più: si sceglie nella pagina Disco. Prima di «Comincia» no, si sceglie qui.
    fn disco_imp_pagina(&self) {
        let pannello = self.pannello.borrow().upgrade();
        if let Some(p) = pannello {
            p.invoke_vai_alla_vista(DISCO.id.into());
        }
    }

    fn disco_imp_scritto(&self, campo: i32, testo: &str) {
        let mut i = self.disco.impostazioni.borrow_mut();
        let Some(m) = &mut i.modulo else { return };
        if let Some(t) = usize::try_from(campo).ok().and_then(|n| m.testi.get_mut(n)) {
            testo.clone_into(t);
        }
    }

    /// Esc: un livello per volta. Falso se non c'è niente da chiudere qui.
    fn disco_imp_esci(&self) -> bool {
        let comando = {
            let i = self.disco.impostazioni.borrow();
            let da_cominciare = i.quadro().is_some_and(|q| q.da_cominciare);
            match i.dove {
                _ if !i.aperta => return false,
                _ if i.attende == Some(Attende::Salvataggio) => return true,
                _ if i.modulo.is_some() => Comando::LasciaModulo,
                _ if i.conferma.is_some() => Comando::Annulla,
                Dove::Principale if da_cominciare => Comando::Vai(Dove::Inizio),
                Dove::Principale | Dove::Inizio => return false,
                _ => Comando::Vai(Dove::Principale),
            }
        };
        self.disco_imp_fai(comando, None);
        self.disco_imp_se_serve();
        self.disco_imp_scrivi();
        true
    }

    fn disco_imp_scrivi(&self) {
        let Some(f) = self.finestra.borrow().upgrade() else { return };
        let mut i = self.disco.impostazioni.borrow_mut();
        if !i.aperta {
            return;
        }
        let (n, mostrato) = schermo(&i);
        i.mostrato = mostrato;
        // Il fuoco chiesto vale appena c'è chi lo prende, e una volta sola.
        if !n.fuoco.is_empty() {
            (i.fuoco, i.fuoco_campo) = (None, false);
        }
        let (esito, errore, occupato) = (i.esito.clone(), i.errore, i.attende == Some(Attende::Salvataggio));
        drop(i);
        n.scrivi(&f, &esito, errore, occupato);
    }
}

impl Impostazioni {
    fn arrivato(&mut self, r: Risultato) {
        let salvava = self.attende.take() == Some(Attende::Salvataggio);
        if r.perso {
            self.non_provata();
            self.dice(if salvava { NON_SO_SE_SALVATE } else { NON_FUNZIONA }, true);
            // Una lettura persa no: si riprova a mano, se no si riproverebbe per sempre.
            self.da_rileggere = salvava;
            return;
        }
        if salvava {
            // È già com'è dopo il salvataggio.
            self.da_rileggere = false;
        }
        if let Some(prova) = r.prova {
            if let Some(m) = &mut self.modulo {
                m.provo = false;
                match prova {
                    Ok((d, spazio)) => {
                        m.cartella = Some(d);
                        m.va_bene = format!(" · si può scrivere{}", spazio.map(|s| format!(" · {} liberi", quanto(s.libero))).unwrap_or_default());
                    }
                    // Quella di prima resta, se c'era: non è cambiato niente.
                    Err(e) => m.non_va = e,
                }
                self.fuoco = Some(Comando::Sfoglia);
            }
            return;
        }
        self.non_provata();
        let (sbagliato, detto) = (!r.errore.is_empty(), !r.detto.is_empty());
        if sbagliato {
            self.dice(r.errore, true);
        } else if detto {
            self.dice(r.detto, false);
        }
        let prima = self.quadro().map(|q| q.visto.clone());
        let si_sceglieva = matches!(self.letto, Letto::DaRiprendere(_));
        if let (Some((visto, al_posto)), Letto::Quadro(q)) = (r.a_meta, &mut self.letto) {
            // Riprovando si finisce ciò che si è scritto a metà, e una rilettura non butta la bozza.
            (q.visto, q.al_posto) = (Some(visto), al_posto);
            self.toccata = true;
        }
        let mut rifatta = false;
        match r.letto {
            Letto::Niente => {}
            // La bozza com'è dopo una modifica della persona.
            Letto::Quadro(q) if q.da_cominciare && salvava && !sbagliato => {
                (self.toccata, self.tenuta) = (true, None);
                self.letto = Letto::Quadro(q);
                if prima.is_none() {
                    self.fuoco = Some(Comando::Aggiungi(Elenco::Guarda));
                }
            }
            letto => rifatta = self.riletto(letto),
        }
        if rifatta && !sbagliato {
            self.dice(CAMBIATE, true);
        }
        match &self.letto {
            Letto::Quadro(_) if !si_sceglieva || rifatta || sbagliato || detto => {}
            // Si torna a scegliere, o lo si deve ancora fare: non in silenzio.
            Letto::DaRiprendere(_) if self.tenuta.is_some() => self.dice(SCEGLI_DI_NUOVO, true),
            Letto::DaRiprendere(_) if sbagliato || prima.is_some() => self.dice(SCEGLI_ANCORA, true),
            // Ciò che si era detto era di un'altra pagina.
            _ => self.dice("", false),
        }
        let da_cominciare = self.quadro().is_some_and(|q| q.da_cominciare);
        if r.cominciato {
            self.dove = Dove::Principale;
            self.fuoco = Some(Comando::Vai(Dove::Cartelle(Elenco::Guarda)));
            self.dice("Fatto: comincio a guardare.", false);
        } else if da_cominciare && (rifatta || prima.is_none()) {
            self.dove = Dove::Inizio;
        } else if !da_cominciare && self.dove == Dove::Inizio {
            self.dove = Dove::Principale;
        }
        // Un modulo salvato si chiude; uno di impostazioni che nel frattempo sono cambiate non dice più il vero.
        let salvato = salvava && !sbagliato;
        if self.modulo.is_some() && (salvato || self.quadro().map(|q| &q.visto) != prima.as_ref()) {
            self.lascia_modulo();
            if !salvato && self.esito.is_empty() && self.quadro().is_some() {
                // Ciò che si era scritto si è perso.
                self.dice(CAMBIATE, true);
            }
        }
        if rifatta {
            // Chi stava per premere «Comincia» non lo prema su ciò che non ha ancora visto.
            self.conferma = None;
            self.fuoco = Some(Comando::Aggiungi(Elenco::Guarda));
        }
        if std::mem::take(&mut self.da_fuori) {
            // Il primo comando che c'è.
            self.fuoco = match (&self.letto, self.dove) {
                (Letto::Quadro(_), Dove::Inizio) => Some(Comando::Aggiungi(Elenco::Guarda)),
                (Letto::Quadro(_), Dove::Cartelle(e)) => Some(Comando::Aggiungi(e)),
                (Letto::Quadro(_), _) => Some(Comando::Vai(Dove::Cartelle(Elenco::Guarda))),
                (Letto::SenzaDati(_), _) => Some(Comando::Rileggi),
                (Letto::DaRiprendere(d), _) => Some(if d.si_sostituisce { Comando::Riparti(d.di_prima) } else { Comando::Rileggi }),
                _ => Some(Comando::PaginaDisco),
            };
        }
    }

    /// Ciò che si è riletto prende il posto di ciò che c'era, ma non di una bozza che la persona ha cambiato e che parte ancora
    /// dalle stesse impostazioni. Vero se una bozza va rifatta: ciò che si vedeva non è più ciò che c'è.
    fn riletto(&mut self, letto: Letto) -> bool {
        let vista = self.quadro().filter(|q| q.da_cominciare).map(|q| q.base.clone());
        let toccata = self.bozza_toccata();
        let Letto::Quadro(nuovo) = &letto else {
            if let (Letto::DaRiprendere(d), Some(b)) = (&letto, &toccata) {
                // La ripresa già scelta parte ancora da lì.
                if b.al_posto && b.visto.as_ref() == Some(&d.visto) {
                    self.letto = Letto::Quadro(b.clone());
                    return false;
                }
            }
            // Per ora non si leggono: la bozza aspetta.
            (self.letto, self.tenuta) = (letto, toccata);
            return false;
        };
        if let Some(b) = toccata.as_ref().filter(|b| nuovo.da_cominciare && (b.al_posto, &b.visto) == (nuovo.al_posto, &nuovo.visto)) {
            self.letto = Letto::Quadro(b.clone());
            return false;
        }
        let rifatta = toccata.is_some() || vista.is_some_and(|v| v != nuovo.base);
        self.senza_bozza();
        self.letto = letto;
        rifatta
    }

    fn commuta(&mut self, p: &String) {
        let Letto::Quadro(q) = &mut self.letto else { return };
        let Some(c) = q.cartelle.iter_mut().find(|c| c.percorso == *p) else { return };
        c.accesa = !c.accesa;
        q.accorda();
        self.toccata = true;
        self.fuoco = Some(Comando::Commuta(p.clone()));
    }

    /// La destinazione presa da un selettore: `Some(None)` = nessuna.
    fn destinazione_scelta(&self, scelta: Option<i32>) -> Option<Option<String>> {
        let n = usize::try_from(scelta?).ok()?;
        match n.checked_sub(1) {
            None => Some(None),
            Some(n) => self.quadro()?.config.destinazioni.get(n).map(|d| Some(d.id.clone())),
        }
    }

    fn apri_modulo(&mut self, che: Che) {
        let Some(q) = self.quadro() else { return };
        let c = &q.config;
        let m = match &che {
            Che::Destinazione(None) => Modulo::nuovo(che, vec![String::new()]),
            Che::Destinazione(Some(id)) => {
                let Some(d) = c.destinazioni.iter().find(|d| d.id == *id).cloned() else { return };
                Modulo { cartella: Some(d.clone()), ..Modulo::nuovo(che, vec![d.nome]) }
            }
            Che::Categoria(None) => Modulo::nuovo(che, vec![String::new(); 3]),
            Che::Categoria(Some(id)) => {
                let Some(g) = c.categorie.iter().find(|g| g.id == *id).cloned() else { return };
                Modulo { destinazione: g.destinazione, ..Modulo::nuovo(che, vec![g.nome, g.estensioni.join(" "), g.sotto]) }
            }
            Che::Quando => Modulo { corrente: c.quando.solo_a_corrente, ..Modulo::nuovo(che, vec![c.quando.inattivo_minuti.to_string()]) },
            Che::Soglie => Modulo::nuovo(che, vec![c.soglie.spazio_percento.to_string(), c.soglie.doppioni_kb.to_string()]),
        };
        (self.modulo, self.conferma, self.fuoco_campo) = (Some(m), None, true);
    }

    /// Il modulo si chiude, e il fuoco torna su ciò che l'aveva aperto.
    fn lascia_modulo(&mut self) {
        self.fuoco = self.modulo.take().map(|m| Comando::Modulo(m.che));
    }
}

impl Schermo {
    fn scrivi(self, f: &FinestraImpostazioni, esito: &str, errore: bool, occupato: bool) {
        let g = f.global::<DiscoImp>();
        fn modello<T: Clone + PartialEq + 'static>(prima: ModelRc<T>, voci: Vec<T>, scrivi: impl FnOnce(ModelRc<T>)) {
            match slint::Model::as_any(&prima).downcast_ref::<VecModel<T>>() {
                Some(m) => drop(crate::ponte::aggiorna_modello(m, voci)),
                None => scrivi(ModelRc::new(VecModel::from(voci))),
            }
        }
        // Un'altra pagina ricomincia dall'alto, e i campi riprendono il testo da qui.
        let nuova = g.get_chiave() != self.chiave.as_str();
        modello(g.get_campi(), self.campi, |m| g.set_campi(m));
        modello(g.get_righe(), self.righe, |m| g.set_righe(m));
        modello(g.get_destinazioni(), self.destinazioni.into_iter().map(Into::into).collect(), |m| g.set_destinazioni(m));
        g.set_indietro(self.indietro.into());
        g.set_segno_indietro(self.segno_indietro.into());
        g.set_titolo(self.titolo.into());
        g.set_spiegazione(self.spiegazione.into());
        g.set_vuoto(self.vuoto.into());
        g.set_nota(self.nota.into());
        g.set_aggiungi(self.aggiungi.into());
        g.set_segno_aggiungi(self.segno_aggiungi.into());
        g.set_secondario(self.secondario.into());
        g.set_segno_secondario(self.segno_secondario.into());
        g.set_primario(self.primario.into());
        g.set_segno_primario(self.segno_primario.into());
        g.set_primario_spento(self.primario_spento);
        g.set_esito(esito.into());
        g.set_esito_errore(errore);
        g.set_occupato(occupato);
        g.set_chiave(self.chiave.into());
        if nuova {
            g.set_volta(g.get_volta() + 1);
        }
        if !self.fuoco.is_empty() {
            g.set_fuoco(self.fuoco.into());
        }
    }
}
