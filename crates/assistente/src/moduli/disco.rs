//! Disco (I2, Task 7): la carta e le frasi della pagina. Tutto puro: la vita del modulo sta in `ponte::con_disco`.
//!
//! I nomi dei file e delle cartelle stanno solo nelle frasi della pagina, e ci arrivano già ripuliti da
//! [`nome_a_schermo`]; mai nella carta, né negli avvisi.

use disco_protocollo::azioni::{EventoAzione, Motivo};
use disco_protocollo::Contatori;

use super::pagina_disco::{FERMA_ORDINE, PAUSA, RIPRENDI, RITIRA};
use super::{riga, Azione, Riassunto, Tono, R1};
use crate::agente_disco::azioni::PercheNo;
use crate::agente_disco::config::{Girata, MotivoFermo, Riduzione};
use crate::agente_disco::processi::NonParte;
use crate::agente_disco::proposte::{nome_a_schermo, pulisci, quanto};
use crate::agente_disco::quando::Attesa;
use crate::agente_disco::registro::{Azione as AzioneDisco, StatoAzione};
use crate::agente_disco::ErroreDati;
use crate::sistema::risorse::Spazio;
use crate::SintesiUi;

/// «Apri le Impostazioni», sulla sezione di Disco.
pub const IMPOSTA: &str = "disco.imposta";
/// «Controlla ora».
pub const CONTROLLA: &str = "disco.controlla";

const DA_IMPOSTARE: &str = "Da impostare";
const LEGGO: &str = "Leggo le impostazioni";
const IN_ORDINE: &str = "Tutto in ordine";
/// Qualcosa non è stato letto: che sia in ordine non lo si sa.
const NIENTE: &str = "Niente da proporre";
const FERMO: &str = "Serve una tua scelta";

/// A che punto è il modulo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Punto {
    #[default]
    DaImpostare,
    Leggo,
    /// Nessun giro e nessuna azione finché la persona non sceglie.
    Fermo,
    Pronto,
}

/// Ciò che la carta e la testata sanno.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Vista {
    pub punto: Punto,
    pub proposte: usize,
    /// Il disco con meno spazio fra quelli guardati.
    pub spazio: Option<Spazio>,
    /// Quello spazio è sotto la soglia.
    pub poco: bool,
    /// C'è l'esito di un giro, da quando isola è aperta.
    pub controllato: bool,
    /// Quel giro ha letto tutto.
    pub tutto: bool,
    /// C'è un giro in corso; vero se è sospeso.
    pub giro: Option<bool>,
    /// Un'azione approvata non è ancora finita.
    pub azione: bool,
    /// È approvata, ma non è ancora cominciata: si può ritirare.
    pub attende: bool,
}

pub fn quante(n: usize) -> String {
    if n == 1 { "1 proposta".into() } else { format!("{n} proposte") }
}

fn liberi(v: &Vista) -> Option<String> {
    v.spazio.map(|s| format!("{} liberi", quanto(s.libero)))
}

pub fn riassunto(v: &Vista) -> Riassunto {
    let carta = |tono, titolo: String, sec: &str| Riassunto {
        tono,
        titolo_intero: None,
        titolo_numerico: false,
        sec: riga(sec, false),
        sec_intera: sec.into(),
        azione: None,
        r1: R1 { fatto: titolo.clone(), valore: String::new() },
        misura: None,
        titolo,
    };
    let numero = v.spazio.map(|s| quanto(s.libero));
    let sotto = |detto: &str| match &numero {
        Some(n) => Riassunto { titolo_numerico: true, r1: R1 { fatto: detto.into(), valore: String::new() }, ..carta(Tono::Calmo, n.clone(), detto) },
        None => carta(Tono::Calmo, detto.into(), ""),
    };
    match v.punto {
        Punto::DaImpostare => Riassunto {
            azione: Some(Azione { id: IMPOSTA, testo: "Imposta Disco".into(), icona: "spina", delicata: false }),
            ..Riassunto::primo_avvio(DA_IMPOSTARE)
        },
        Punto::Leggo => Riassunto::primo_avvio(LEGGO),
        Punto::Fermo => carta(Tono::Fermo, Tono::Fermo.parola().into(), FERMO),
        Punto::Pronto => {
            let r = match liberi(v) {
                Some(liberi) if v.poco => carta(Tono::Guarda, liberi, "Spazio quasi finito"),
                liberi if v.proposte > 0 => carta(Tono::Calmo, quante(v.proposte), liberi.as_deref().unwrap_or("Da guardare")),
                _ if v.controllato => sotto(if v.tutto { IN_ORDINE } else { NIENTE }),
                // Quello che si sapeva prima di chiudere isola non si tiene: «tutto in ordine» sarebbe un'invenzione.
                // Da titolo, senza lo spazio, la frase intera non ci sta.
                _ if v.spazio.is_none() => sotto("Da controllare"),
                _ => sotto("Ancora da controllare"),
            };
            // «Guarda» resta: lo spazio che finisce conta di più.
            match (v.azione, v.giro) {
                _ if v.poco => r,
                (true, _) => al_lavoro(r, "Sistemo i file"),
                (_, Some(false)) => al_lavoro(r, "Controllo in corso"),
                _ => r,
            }
        }
    }
}

fn al_lavoro(r: Riassunto, sec: &str) -> Riassunto {
    Riassunto { tono: Tono::Attivo, sec: riga(sec, false), sec_intera: sec.into(), ..r }
}

/// La testata della pagina. L'azione è quella che conta adesso: ritirare o fermare un ordine, se c'è; se no il controllo.
pub fn sintesi(v: &Vista) -> SintesiUi {
    let r = riassunto(v);
    let (titolo, sotto) = match v.punto {
        Punto::Pronto => {
            // Che cosa sta facendo, se fa qualcosa.
            let fa = match v.giro {
                _ if v.attende => Some("I file aspettano"),
                _ if v.azione => Some("Sistemo i file"),
                Some(false) => Some("Controllo in corso"),
                Some(true) if v.proposte == 0 => Some("Controllo sospeso"),
                _ => None,
            };
            // Senza proposte, e con spazio, è il titolo.
            let titolo = fa.filter(|_| v.proposte == 0 && !v.poco).map_or(r.r1.fatto, str::to_owned);
            let liberi = liberi(v).filter(|l| *l != titolo);
            let sotto = Some(fa.unwrap_or("Analizza e proponi").to_owned()).filter(|s| *s != titolo);
            (titolo, liberi.into_iter().chain(sotto).collect::<Vec<_>>().join(" · "))
        }
        Punto::Fermo => (r.r1.fatto, FERMO.to_lowercase()),
        Punto::DaImpostare => ("Disco".into(), "prima di cominciare".into()),
        Punto::Leggo => ("Disco".into(), String::new()),
    };
    testata(super::registro::tono_ui(r.tono), &titolo, &sotto, azione_testata(v))
}

/// La testata di «Fatto»: la stessa azione, e qui anche quella che nel controllo in corso sta nella pagina.
pub fn sintesi_fatto(v: &Vista, gruppi: Option<usize>) -> SintesiUi {
    let titolo = gruppi.map_or("Fatto".into(), |n| if n == 1 { "1 azione".into() } else { format!("{n} azioni") });
    let azione = match v.giro {
        Some(sospeso) if v.punto == Punto::Pronto && !v.azione && !v.attende => {
            Some(if sospeso { (RIPRENDI, "Riprendi", "Riprendi il controllo") } else { (PAUSA, "Pausa", "Sospendi il controllo") })
        }
        _ => azione_testata(v),
    };
    testata(super::registro::tono_ui(Tono::Calmo), &titolo, "ultimi 30 giorni", azione)
}

fn azione_testata(v: &Vista) -> Option<(&'static str, &'static str, &'static str)> {
    match v.punto {
        _ if v.attende => Some((RITIRA, "Annulla", "Annulla l'ordine che aspetta")),
        _ if v.azione => Some((FERMA_ORDINE, "Ferma", "Ferma dopo il file in corso")),
        // Il controllo ha i suoi pulsanti nella pagina.
        Punto::Pronto if v.giro == Some(true) && v.proposte == 0 => None,
        Punto::Pronto if v.giro == Some(false) => (v.proposte > 0).then_some((PAUSA, "Pausa", "Sospendi il controllo")),
        Punto::Pronto | Punto::Fermo => Some((CONTROLLA, "Controlla ora", "")),
        Punto::DaImpostare | Punto::Leggo => None,
    }
}

fn testata(tono: crate::TonoModuloUi, titolo: &str, sotto: &str, azione: Option<(&str, &str, &str)>) -> SintesiUi {
    let (id, testo, nome) = azione.unwrap_or_default();
    SintesiUi {
        tono,
        titolo: titolo.into(),
        sotto: if sotto.is_empty() { Default::default() } else { format!("· {sotto}").into() },
        azione_id: id.into(),
        azione_testo: testo.into(),
        azione_nome: nome.into(),
        // Mai l'`Image` vuota: non è uguale a se stessa.
        azione_icona: crate::pannello::icona("nessuna"),
        ..Default::default()
    }
}

/// Un percorso intero da mostrare, senza i caratteri che cambiano come si legge.
pub fn percorso_pulito(p: &str) -> String {
    p.split('\\').map(|parte| if parte.is_empty() { String::new() } else { pulisci(parte) }).collect::<Vec<_>>().join("\\")
}

/// Quanti file il giro non ha letto. I due numeri non si sommano: una cartella persa per strada conta in tutti e due.
fn non_letti(c: &Contatori) -> Option<String> {
    let almeno = if c.negati > 0 && c.cambiati > 0 { "Almeno " } else { "" };
    match c.negati.max(c.cambiati) {
        0 => None,
        1 => Some(format!("{almeno}1 file non si è potuto leggere")),
        n => Some(format!("{almeno}{n} file non si sono potuti leggere")),
    }
    .map(|f| format!("{}{}.", f[..1].to_uppercase(), &f[1..]))
}

/// Che cosa ha visto l'ultimo giro. «Nessun doppione» solo se ha visto tutto (O17).
pub fn visto(completo: bool, doppioni: usize, c: &Contatori, cartelle_saltate: &[String]) -> String {
    let mut frasi: Vec<String> = Vec::new();
    if !completo {
        frasi.push("Il controllo non è arrivato in fondo.".into());
    }
    frasi.extend(cartelle_saltate.iter().map(|n| format!("Non trovo la cartella «{n}»: l'ho saltata.")));
    frasi.extend(non_letti(c));
    if frasi.is_empty() && doppioni == 0 {
        frasi.push("Nessun doppione.".into());
    }
    frasi.join(" ")
}

fn ridotta(r: &Riduzione) -> String {
    let nome = |p: &str| nome_a_schermo(p);
    let girata = |tipo: &str, g: &Girata| format!("La cartella {tipo} «{}» ora porta in un altro posto", nome(&g.percorso));
    match r {
        Riduzione::EsclusaTolta(p) => format!("La cartella «{}» non è più fra quelle escluse", nome(p)),
        Riduzione::CloudTolto(p) => format!("La cartella «{}» non è più segnata come nel cloud", nome(p)),
        Riduzione::EsclusaAltrove(g) => girata("esclusa", g),
        Riduzione::CloudAltrove(g) => girata("nel cloud", g),
        Riduzione::GuardataAggiunta(p) => format!("C'è una cartella in più da guardare: «{}»", nome(p)),
        Riduzione::DestinazioneNuova { nome: n, percorso } => format!("C'è una destinazione nuova: «{}», in «{}»", pulisci(n), percorso_pulito(percorso)),
        Riduzione::DestinazioneCambiata { nome: n, percorso } => format!("La destinazione «{}» è cambiata: adesso è «{}»", pulisci(n), percorso_pulito(percorso)),
        Riduzione::MenoCopie { erano, sono } => format!("Le copie da tenere sono di meno: erano {erano}, ora {sono}"),
    }
}

/// Quale cartella è, per intero: due possono avere lo stesso nome. Se porta altrove, dove portava, se si sa, e dove porta.
fn dove_porta(r: &Riduzione) -> String {
    let g = match r {
        Riduzione::EsclusaAltrove(g) | Riduzione::CloudAltrove(g) => g,
        Riduzione::EsclusaTolta(p) | Riduzione::CloudTolto(p) | Riduzione::GuardataAggiunta(p) => return format!("È «{}». ", percorso_pulito(p)),
        _ => return String::new(),
    };
    let adesso = percorso_pulito(&g.porta);
    match g.portava.as_deref() {
        Some(p) => format!("Prima portava in «{}», adesso in «{adesso}». ", percorso_pulito(p)),
        None => format!("Adesso porta in «{adesso}». "),
    }
}

/// Ciò a cui si direbbe di sì con «Confermo», tutto. Vuoto se basta la frase di [`perche_fermo`].
pub fn che_cosa_e_cambiato(m: &MotivoFermo) -> Vec<String> {
    match m {
        MotivoFermo::Ridotta(r) if r.len() > 1 => r.iter().map(|r| format!("{}. {}", ridotta(r), dove_porta(r)).trim_end().to_owned()).collect(),
        MotivoFermo::NonConfermata(c) => {
            let voci = |titolo: &str, percorsi: &[String]| {
                let elenco = if percorsi.is_empty() { "nessuna".into() } else { percorsi.iter().map(|p| percorso_pulito(p)).collect::<Vec<_>>().join(", ") };
                format!("{titolo}: {elenco}.")
            };
            let mete: Vec<String> = c.destinazioni.iter().map(|d| d.percorso.clone()).collect();
            vec![
                voci("Cartelle da guardare", &c.guarda),
                voci("Cartelle escluse", &c.escluse),
                voci("Cartelle nel cloud", &c.cloud),
                voci("Destinazioni", &mete),
                format!("Copie da tenere: {}.", c.copie),
            ]
        }
        _ => Vec::new(),
    }
}

/// Perché il modulo è fermo: la frase, e che cosa vuol dire.
pub fn perche_fermo(m: &MotivoFermo) -> (String, String) {
    let (frase, sotto) = match m {
        MotivoFermo::Manca => ("Non trovo più le impostazioni di Disco".into(), "Finché non le rifai non controllo niente."),
        MotivoFermo::Illeggibile => ("Le impostazioni di Disco non si leggono".into(), "Finché non si leggono non controllo niente."),
        MotivoFermo::VersioneNuova => ("Le impostazioni di Disco sono di una versione più nuova di isola".into(), "Aggiorna isola: fino ad allora non controllo niente."),
        MotivoFermo::Ridotta(r) => (
            match &r[..] {
                [una] => ridotta(una),
                _ => "Le impostazioni di Disco sono cambiate".into(),
            },
            "Non l'hai cambiato da isola: finché non confermi non controllo niente.",
        ),
        MotivoFermo::NonConfermata(_) => ("Non so se le impostazioni di Disco sono ancora quelle scelte da te".into(), "Finché non le confermi non controllo niente."),
    };
    let dove = if let MotivoFermo::Ridotta(r) = m { if let [una] = &r[..] { dove_porta(una) } else { String::new() } } else { String::new() };
    (frase, dove + sotto)
}

/// Lo stesso, prima del primo «Comincia»: lì non c'è niente da confermare, e può essere stata anche isola, se si è fermata a
/// metà di un salvataggio.
pub fn perche_da_riprendere(m: &MotivoFermo) -> String {
    let (frase, sotto) = match m {
        MotivoFermo::Ridotta(r) => (perche_fermo(m).0, if let [una] = &r[..] { dove_porta(una) } else { String::new() }),
        _ => perche_fermo(m),
    };
    format!("{frase}. {sotto}").trim_end().to_owned()
}

/// Quale cartella delle impostazioni ha fermato il giro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualeCartella {
    Guardata,
    Esclusa,
    Cloud,
}

/// Il motore ha rifiutato una cartella, qui col suo percorso.
pub fn cartella_rifiutata(quale: Option<(QualeCartella, String)>) -> (String, String) {
    match quale.map(|(q, p)| (q, nome_a_schermo(&p))) {
        Some((QualeCartella::Esclusa, n)) => {
            (format!("Non trovo la cartella esclusa «{n}»"), "Finché non so dove sta non controllo niente, per non leggere ciò che volevi tenere fuori.".into())
        }
        Some((QualeCartella::Cloud, n)) => {
            (format!("Non trovo la cartella nel cloud «{n}»"), "Finché non so dove sta non controllo niente, per non toccare file che stanno anche altrove.".into())
        }
        Some((QualeCartella::Guardata, n)) => (format!("La cartella «{n}» non si può guardare"), "Toglila dalle cartelle da guardare, o scegline un'altra.".into()),
        None => ("Non riesco a controllare le cartelle scelte".into(), "Controlla nelle Impostazioni quali cartelle guardare.".into()),
    }
}

pub fn dati_rifiutati(e: ErroreDati) -> (String, String) {
    let sotto = match e {
        ErroreDati::NonSiCrea => "Non riesco a creare la cartella dove tenere le impostazioni e il registro.",
        ErroreDati::NonAmmessa => "La cartella dei dati di isola non è su un disco adatto di questo PC.",
        ErroreDati::NelCloud => "La cartella dei dati di isola sta nel cloud: i nomi dei tuoi file finirebbero lì.",
    };
    ("Disco non può lavorare su questo PC".into(), sotto.into())
}

/// Perché un file è rimasto dov'era.
pub fn perche(m: Motivo) -> &'static str {
    match m {
        Motivo::Cambiato => "È cambiato dopo il controllo: non l'ho toccato.",
        Motivo::Sparito => "Non c'è più.",
        Motivo::FuoriPerimetro => "Sta in una cartella dove non posso agire: non l'ho toccato.",
        Motivo::NelCloud => "Sta in una cartella nel cloud: non l'ho toccato.",
        Motivo::Recente => "È stato modificato nelle ultime 24 ore: non l'ho toccato.",
        Motivo::InUso => "Lo sta usando un altro programma: chiudilo e riprova.",
        Motivo::SenzaCestino => "Su questo disco il Cestino non c'è o è spento: non l'ho toccato.",
        Motivo::CestinoPieno => "Nel Cestino non c'è posto: svuotalo e riprova.",
        Motivo::EliminatoPerSempre => "Non c'è più, e non è nel Cestino: non si può recuperare.",
        Motivo::EsisteGia => "Nella cartella d'arrivo c'è già un file con questo nome.",
        Motivo::AltroDisco => "La cartella d'arrivo è su un altro disco: non l'ho toccato.",
        Motivo::StessoFile => "Questo file ha più di un nome sul disco: non l'ho toccato.",
        Motivo::FlussiNascosti => "Porta con sé altri dati che andrebbero persi: non l'ho toccato.",
        Motivo::SenzaRisposta => "Windows si è fermato a chiedere, o non ha risposto: il file è rimasto dov'è.",
        Motivo::Sostituito => "Il file di prima non c'è più: al suo posto ce n'è un altro, che non ho toccato.",
        Motivo::NonRiuscito => "Windows non ci è riuscito.",
    }
}

/// Com'è andata con un file, per la persona. `None` = non è ancora finita.
pub fn com_e_andata(a: &AzioneDisco, evento: Option<&EventoAzione>) -> Option<String> {
    let altrove = a.ora_in.as_deref().map(percorso_pulito);
    let altrove = altrove.as_deref();
    let dove = |p: &str| format!("Adesso è in «{p}».");
    Some(match a.stato {
        StatoAzione::Cominciata | StatoAzione::Toccata => return None,
        // Un «Rimetti» rifiutato la lascia com'era: il file è ancora dove l'aveva messo isola.
        StatoAzione::Fatta => match evento {
            Some(EventoAzione::Rifiutato { motivo, .. }) => perche_non_rimesso(*motivo),
            _ if a.a.is_empty() => "Nel Cestino.".into(),
            _ => "Spostato.".into(),
        },
        StatoAzione::Rimessa => match altrove {
            Some(p) => format!("Rimesso nella sua cartella, col nome «{}».", nome_a_schermo(p)),
            None => "Rimesso a posto.".into(),
        },
        // Col posto pieno il file della persona c'è: quello perso è un altro.
        StatoAzione::Rifiutata(Motivo::EliminatoPerSempre) if altrove.is_some() => {
            format!("Windows ha eliminato per sempre un altro file, creato in quell'istante con lo stesso nome. Il tuo è in «{}».", altrove.unwrap_or_default())
        }
        StatoAzione::Rifiutata(m) => match altrove {
            // «Non l'ho toccato» sarebbe falso.
            Some(p) => format!("Non è andata come doveva. {}", dove(p)),
            None => perche(m).into(),
        },
        // Il motivo, se c'è, può dire «non l'ho toccato»: qui non è detto.
        StatoAzione::NonSiSa => match altrove {
            // Si stava rimettendo a posto: `ora_in` è dov'era prima.
            Some(p) => {
                let forse = a.mosso_in.as_ref().filter(|m| **m != a.da).map(|m| format!(" Potrebbe essere in «{}».", percorso_pulito(m))).unwrap_or_default();
                format!("Non so se è tornato a posto: era in «{p}», doveva tornare in «{}».{forse} Guarda in questi posti.", percorso_pulito(&a.da))
            }
            None => "Non so com'è finita: controlla se il file c'è ancora.".into(),
        },
    })
}

/// Perché un «Rimetti» non ha rimesso il file: sta ancora dove l'aveva messo isola, o non si trova più.
fn perche_non_rimesso(m: Motivo) -> String {
    let perche = match m {
        Motivo::Sparito => return "Non l'ho rimesso a posto: non lo trovo più dove l'avevo messo.".into(),
        Motivo::EsisteGia => "Dov'era c'è già un file con lo stesso nome.",
        Motivo::AltroDisco => "La cartella dov'era adesso è su un altro disco.",
        m => perche(m),
    };
    format!("Non l'ho rimesso a posto. {perche}")
}

/// Un «Rimetti» interrotto, di cui il processo non ha detto niente: il file non si è mosso.
pub const NON_RIMESSO: &str = "Non l'ho rimesso a posto: mi sono interrotto prima di finire.";

/// Un «Rimetti» ritirato prima che cominciasse.
pub const RIMETTI_RITIRATO: &str = "Non l'ho rimesso a posto: l'hai annullato prima che cominciassi.";

/// Il registro non si scrive: mai «fatta».
pub const NON_SI_SCRIVE: &str = "Non riesco a scrivere nel registro com'è andata. Riprovo da solo.";
pub const RICEVUTA_NON_SI_LEGGE: &str = "Non riesco ancora a sapere com'è andata. Riprovo da solo.";
/// Le impostazioni che si volevano confermare non sono più quelle che si vedevano.
pub const IMPOSTAZIONI_CAMBIATE: &str = "Nel frattempo le impostazioni sono cambiate: non ho scritto niente. Guarda di nuovo.";
pub const IMPOSTAZIONI_NON_SCRITTE: &str = "Non sono riuscito a scrivere le impostazioni: riprova.";
pub const PRIMA_NON_C_E: &str = "Quelle di prima non le ho più: puoi ricominciare.";
/// «Vedi i file».
pub const NON_SI_APRE: &str = "Non sono riuscito ad aprire la cartella: forse il file non c'è più.";
/// La cartella scelta con «Cambia» non è più fra quelle buone.
pub const NON_PIU_LI: &str = "La cartella che avevi scelto non va più bene: ho rimesso quella di prima.";
/// Un permesso di Claude passa davanti.
pub const PERMESSO_PRIMA: &str = "Claude aspetta un permesso: prima rispondi a quello.";
/// «No», «Più tardi», «Va bene così» valgono finché isola è aperta.
pub const RISPOSTA_NON_SCRITTA: &str = "Non riesco a segnarmi la risposta: chiudendo isola la dimentico.";

/// Perché «Controlla ora» non comincia.
pub fn perche_aspetta(a: Attesa) -> &'static str {
    match a {
        Attesa::Memoria { si_sa: true } => "Aspetto che si liberi memoria: poi comincio da solo.",
        Attesa::Memoria { si_sa: false } => "Non riesco a sapere quanta memoria è libera: riprovo da solo.",
        Attesa::Azione => "Prima finisco di sistemare i file, poi controllo.",
    }
}

/// Fra il controllo e il sì è cambiato qualcosa.
pub const CAMBIATA: &str = "Nel frattempo qualcosa è cambiato: non ho toccato niente. Guarda di nuovo le proposte.";

/// L'ordine aspetta il suo turno.
pub const ASPETTO: &str = "Un altro lavoro sul disco sta finendo: comincio appena posso.";
pub const INTERROTTO: &str = "Mi sono interrotto prima di finire: guarda com'è andata file per file.";

/// L'ordine non è arrivato a chi lo deve fare.
pub const NON_LAVORO: &str = "Adesso Disco non può lavorare: non ho toccato niente. Premi «Controlla ora» per riprovare.";
/// Chi lo stava facendo non c'è più, e non ha detto com'è andata.
pub const NON_SO: &str = "Mi sono interrotto, e non so com'è finita: controlla se il file c'è ancora.";
pub const RISPOSTA_NON_PRESA: &str = "Non sono riuscito a segnarmi la risposta: riprova.";

/// I file di un ordine, da nominare: `nomi` sono già da mostrare.
pub fn quali_file(nomi: &[String]) -> String {
    let citati = |n: &[String]| n.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>().join(", ");
    match nomi {
        [uno] => uno.clone(),
        n if n.len() <= 3 => citati(n),
        n => format!("{} e altri {}", citati(&n[..2]), n.len() - 2),
    }
}

pub const NON_FINITO: &str = "Il controllo si è interrotto prima di finire. Puoi riprovare.";

/// Perché un controllo non è cominciato.
pub fn giro_non_parte(n: NonParte) -> &'static str {
    match n {
        NonParte::NessunaCartella => "Non trovo nessuna delle cartelle da guardare.",
        NonParte::TroppoLunga => "Le cartelle scelte sono troppe: togline qualcuna.",
        NonParte::Occupato(_) | NonParte::Chiuso | NonParte::NonAvviato => "Non sono riuscito a cominciare il controllo.",
    }
}

/// Perché un ordine non è partito. Nessun file è stato toccato.
pub fn non_partita(p: PercheNo) -> &'static str {
    match p {
        PercheNo::NonParte(_) => "Non sono riuscito a cominciare: non ho toccato niente. Riprova.",
        PercheNo::Registro => "Il registro non si scrive: senza non tocco niente. Riprova fra poco.",
        PercheNo::Ricevuta => "Non so ancora com'è finita l'ultima azione: prima di toccare altro devo saperlo. Riprova fra poco.",
        PercheNo::NonSiRimette => "Questo file non si può rimettere a posto.",
        PercheNo::Fermato => "Fermato prima di cominciare: non ho toccato niente.",
    }
}

#[cfg(test)]
mod tests {
    use super::super::{controlla, per_tessera, DISCO};
    use super::*;
    use crate::agente_disco::registro::Genere;
    use casa_core::config::Extra;

    const GB: u64 = 1 << 30;

    fn pronto() -> Vista {
        Vista { punto: Punto::Pronto, spazio: Some(Spazio { libero: 92 * GB, totale: 500 * GB }), controllato: true, tutto: true, ..Default::default() }
    }

    fn carta(v: &Vista) -> (Tono, String, String) {
        let r = riassunto(v);
        controlla(DISCO.id, &r).unwrap();
        controlla(DISCO.id, &per_tessera(r.clone())).unwrap();
        (r.tono, r.titolo, r.sec)
    }

    #[test]
    fn carta_in_ogni_stato() {
        let poco = Vista { poco: true, spazio: Some(Spazio { libero: 41 * GB, totale: 500 * GB }), ..pronto() };
        for (v, tono, titolo, sec) in [
            (Vista::default(), Tono::Vuoto, "—", "Da impostare"),
            (Vista { punto: Punto::Leggo, ..pronto() }, Tono::Vuoto, "—", "Leggo le impostazioni"),
            (Vista { punto: Punto::Fermo, proposte: 4, ..pronto() }, Tono::Fermo, "Fermo", "Serve una tua scelta"),
            (Vista { proposte: 4, ..pronto() }, Tono::Calmo, "4 proposte", "92 GB liberi"),
            (Vista { proposte: 1, ..pronto() }, Tono::Calmo, "1 proposta", "92 GB liberi"),
            (pronto(), Tono::Calmo, "92 GB", "Tutto in ordine"),
            // m5: ha letto solo in parte.
            (Vista { tutto: false, ..pronto() }, Tono::Calmo, "92 GB", "Niente da proporre"),
            (poco, Tono::Guarda, "41 GB liberi", "Spazio quasi finito"),
            (Vista { proposte: 4, giro: Some(false), ..poco }, Tono::Guarda, "41 GB liberi", "Spazio quasi finito"),
            (Vista { controllato: false, ..pronto() }, Tono::Calmo, "92 GB", "Ancora da controllare"),
            (Vista { giro: Some(false), ..pronto() }, Tono::Attivo, "92 GB", "Controllo in corso"),
            (Vista { giro: Some(true), ..pronto() }, Tono::Calmo, "92 GB", "Tutto in ordine"),
            (Vista { azione: true, proposte: 3, ..pronto() }, Tono::Attivo, "3 proposte", "Sistemo i file"),
            (Vista { spazio: None, ..pronto() }, Tono::Calmo, "Tutto in ordine", ""),
            // Appena acceso, o se nessun disco dice quanto spazio ha.
            (Vista { spazio: None, controllato: false, ..pronto() }, Tono::Calmo, "Da controllare", ""),
            (Vista { spazio: None, controllato: false, giro: Some(false), ..pronto() }, Tono::Attivo, "Da controllare", "Controllo in corso"),
            (Vista { proposte: 8888, ..pronto() }, Tono::Calmo, "8888 proposte", "92 GB liberi"),
            (Vista { spazio: Some(Spazio { libero: 888 << 20, totale: 500 * GB }), ..poco }, Tono::Guarda, "888 MB liberi", "Spazio quasi finito"),
        ] {
            assert_eq!(carta(&v), (tono, titolo.to_owned(), sec.to_owned()), "{v:?}");
        }
    }

    /// O17: «nessun doppione» solo se si è letto tutto; i due numeri non si sommano.
    #[test]
    fn nessun_doppione_solo_se_letto_tutto() {
        let c = |negati, cambiati| Contatori { negati, cambiati, recenti: 9, solo_cloud: 9, ..Default::default() };
        assert_eq!(visto(true, 0, &c(0, 0), &[]), "Nessun doppione.");
        assert_eq!(visto(true, 2, &c(0, 0), &[]), "");
        assert_eq!(visto(true, 0, &c(1, 0), &[]), "1 file non si è potuto leggere.");
        assert_eq!(visto(true, 0, &c(0, 14), &[]), "14 file non si sono potuti leggere.");
        assert_eq!(visto(true, 0, &c(3, 14), &[]), "Almeno 14 file non si sono potuti leggere.");
        assert_eq!(visto(false, 0, &c(0, 0), &[]), "Il controllo non è arrivato in fondo.");
        assert_eq!(visto(true, 0, &c(0, 0), &["Foto".into()]), "Non trovo la cartella «Foto»: l'ho saltata.");
    }

    fn azione(stato: StatoAzione, ora_in: Option<&str>) -> AzioneDisco {
        AzioneDisco {
            id: 1,
            quando: 1,
            genere: Genere::Installer,
            da: r"C:\inventata\a.bin".into(),
            a: String::new(),
            byte: 5,
            impronta: "aa".into(),
            stato,
            ora_in: ora_in.map(str::to_owned),
            mosso_in: None,
            indietro: false,
            toccata: true,
            ordine: 1,
            voce: 0,
            detto: None,
            guardata: None,
            extra: Extra::new(),
        }
    }

    #[test]
    fn eliminato_per_sempre_dice_quale() {
        let frase = |ora_in| com_e_andata(&azione(StatoAzione::Rifiutata(Motivo::EliminatoPerSempre), ora_in), None).unwrap();
        assert!(frase(None).contains("non si può recuperare"));
        let altro = frase(Some(r"C:\altrove\a.bin"));
        assert!(altro.contains("un altro file") && altro.contains(r"Il tuo è in «C:\altrove\a.bin»") && !altro.contains("recuperare"), "{altro}");
        let mosso = com_e_andata(&azione(StatoAzione::Rifiutata(Motivo::Cambiato), Some(r"C:\altrove\a.bin")), None).unwrap();
        assert!(mosso.contains(r"C:\altrove\a.bin") && !mosso.contains("non l'ho toccato"), "{mosso}");
        assert_eq!(com_e_andata(&azione(StatoAzione::Toccata, None), None), None);
    }

    /// Dei doppioni resta una copia; di un installer o di uno spostamento no. La frase è la stessa, e dev'essere vera per tutti.
    #[test]
    fn piu_nomi_vero_per_ogni_genere() {
        for (genere, a) in [(Genere::Doppioni, ""), (Genere::Installer, ""), (Genere::Sposta, r"C:\la\a.bin")] {
            let azione = AzioneDisco { genere, a: a.into(), ..azione(StatoAzione::Rifiutata(Motivo::StessoFile), None) };
            let f = com_e_andata(&azione, None).unwrap();
            assert!(f.contains("più di un nome") && f.contains("non l'ho toccato"), "{genere:?}: {f}");
            assert!(!f.contains("resta") && !f.contains("spazio"), "{genere:?}: {f}");
        }
    }

    #[test]
    fn quali_file_ne_nomina_pochi() {
        let nomi = |n: usize| (0..n).map(|i| format!("{i}.bin")).collect::<Vec<_>>();
        for (n, attesa) in [(1, "0.bin"), (3, "«0.bin», «1.bin», «2.bin»"), (4, "«0.bin», «1.bin» e altri 2")] {
            assert_eq!(quali_file(&nomi(n)), attesa);
        }
    }

    /// Ogni motivo che `Rimetti` può dare. Il file è rimasto dove l'aveva messo isola.
    #[test]
    fn rimetti_rifiutato_dice_perche() {
        use Motivo::*;
        let frase = |motivo, a: &str| {
            let evento = EventoAzione::Rifiutato { indice: 0, motivo, ora_in: None, impronta: None, byte: None, perso: false };
            let azione = AzioneDisco { a: a.into(), ..azione(StatoAzione::Fatta, Some(r"C:\$Recycle.Bin\$Ra.bin")) };
            com_e_andata(&azione, Some(&evento)).unwrap()
        };
        let tutti = [
            Cambiato, Sparito, FuoriPerimetro, NelCloud, Recente, InUso, SenzaCestino, CestinoPieno, EliminatoPerSempre, EsisteGia, AltroDisco, StessoFile, FlussiNascosti,
            SenzaRisposta, Sostituito, NonRiuscito,
        ];
        let mut viste = std::collections::HashSet::new();
        for m in tutti {
            for a in ["", r"C:\la\a.bin"] {
                let f = frase(m, a);
                let resto = f.strip_prefix("Non l'ho rimesso a posto").unwrap_or_else(|| panic!("{m:?}: {f}"));
                assert!(resto.len() > 10 && !f.contains("Spostato.") && !f.contains("Nel Cestino."), "{m:?}: {f}");
            }
            assert!(viste.insert(frase(m, "")), "{m:?} come un altro");
        }
        assert!(frase(Sparito, "").contains("non lo trovo più dove l'avevo messo"), "{}", frase(Sparito, ""));
        assert!(!frase(EsisteGia, "").contains("cartella d'arrivo"));
    }

    /// Di un «Rimetti» senza esito non si sa dove sta: si dicono i posti in cui guardare.
    #[test]
    fn rimetti_che_non_si_sa_dice_i_posti() {
        let mut a = AzioneDisco { indietro: true, ..azione(StatoAzione::NonSiSa, Some(r"C:\la\a.bin")) };
        let perso = EventoAzione::Rifiutato { indice: 0, motivo: Motivo::Cambiato, ora_in: None, impronta: None, byte: None, perso: true };
        for evento in [None, Some(&perso)] {
            let f = com_e_andata(&a, evento).unwrap();
            assert!(!f.contains("Adesso") && f.contains("Non so") && f.contains(r"era in «C:\la\a.bin»") && f.contains(r"tornare in «C:\inventata\a.bin»"), "{f}");
        }
        a.mosso_in = Some(r"C:\inventata\a (2).bin".into());
        let f = com_e_andata(&a, None).unwrap();
        assert!(f.contains(r"«C:\inventata\a (2).bin»") && f.contains(r"«C:\la\a.bin»"), "{f}");
    }

    /// Se è perso può essere stato toccato: il motivo da solo direbbe di no.
    #[test]
    fn perso_mai_non_toccato() {
        let evento = EventoAzione::Rifiutato { indice: 0, motivo: Motivo::Cambiato, ora_in: None, impronta: None, byte: None, perso: true };
        let f = com_e_andata(&azione(StatoAzione::NonSiSa, None), Some(&evento)).unwrap();
        assert_eq!(f, "Non so com'è finita: controlla se il file c'è ancora.");
    }

    #[test]
    fn rimesso_con_un_altro_nome() {
        let f = |ora_in| com_e_andata(&azione(StatoAzione::Rimessa, ora_in), None).unwrap();
        assert_eq!(f(None), "Rimesso a posto.");
        assert_eq!(f(Some(r"C:\inventata\a (2).bin")), "Rimesso nella sua cartella, col nome «a (2).bin».");
    }
}
