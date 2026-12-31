//! Quando parte un giro del motore, e quando si sospende (D11, spec §5). Il giro è uno solo, completo, ogni giorno (R37): con
//! l'indice rilegge solo i file cambiati. [`mossa`] è pura: ciò che si sa del PC e l'ora
//! arrivano da chi chiama, e ciò che non si sa vale «non adesso». «Controlla ora» guarda solo la memoria libera.
//!
//! Accanto c'è [`Storia`], in `disco-giri.json`: quando si sono fatti gli ultimi giri e quanti di fila sono finiti male. Un
//! motore che muore sempre sullo stesso file non riparte all'infinito, nemmeno riaprendo isola. Dentro ci sono solo numeri.

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use casa_core::config::{leggi_riprovando, scrivi_atomico};
use serde::{Deserialize, Serialize};

use super::config::Quando;
use super::processi::NovitaGiro;

const FILE: &str = "disco-giri.json";

/// La memoria disponibile che serve per partire: 2 GB.
pub const RAM_MINIMA: u64 = 2 << 30;
/// Dopo tanti giri di fila finiti male non si parte più da soli.
pub const FALLITI_MASSIMI: u8 = 3;

const GIORNO: i64 = 24 * 3600;
/// Quanto si aspetta dopo un giro finito male, o rifiutato.
const RITENTA: i64 = 3600;
/// Di quanto l'orologio può tornare indietro senza che le ore già scritte perdano valore.
const CORREZIONE: i64 = 3600;
/// Ogni quanto guardare con un giro in corso: chi torna al PC non deve trovare i suoi file occupati.
const IN_CORSO: Duration = Duration::from_secs(5);
/// Ogni quanto guardare ciò che cambia senza dirlo: corrente, Focus, schermo intero, memoria.
const RIGUARDA: Duration = Duration::from_secs(60);
/// L'attesa più lunga: intanto il PC può dormire, o l'orologio cambiare.
const AL_PIU: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mossa {
    /// Va bene così. Si richiede fra `fino`, mai zero, o prima se succede qualcosa.
    Niente { fino: Duration },
    Avvia,
    Pausa,
    Riprendi,
}

/// Chi ha sospeso il giro in corso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sospeso {
    /// [`mossa`]: riprende da solo.
    DaSolo,
    /// La persona: riprende solo lei, anche con «Controlla ora».
    DallaPersona,
}

/// Il giro in corso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GiroInCorso {
    pub sospeso: Option<Sospeso>,
}

/// Ciò che si sa adesso. `None` = non si sa.
#[derive(Debug, Clone, Copy)]
pub struct Situazione<'a> {
    pub quando: &'a Quando,
    pub storia: &'a Storia,
    /// Da quanto nessuno tocca tastiera e mouse: letto adesso, mai sommato.
    pub inattivo: Option<Duration>,
    pub a_corrente: Option<bool>,
    pub focus: Option<bool>,
    pub schermo_intero: Option<bool>,
    /// Byte di memoria disponibile.
    pub ram_libera: Option<u64>,
    /// La persona ha premuto «Controlla ora»: resta vero finché quel giro non finisce, o non si sa che non può partire. Se poi
    /// è lei a sospendere torna falso: altrimenti il giro riprenderebbe subito.
    pub chiesto: bool,
    pub giro: Option<GiroInCorso>,
    /// C'è un'azione sui file in corso: uno solo per volta.
    pub azione: bool,
}

/// Che cosa fare adesso. `ora` è in secondi Unix.
pub fn mossa(s: &Situazione, ora: i64) -> Mossa {
    let niente = |fino: Duration| Mossa::Niente { fino: fino.clamp(Duration::from_secs(1), AL_PIU) };
    if let Some(giro) = s.giro {
        return match giro.sospeso {
            Some(Sospeso::DallaPersona) if !s.chiesto => niente(AL_PIU),
            Some(_) => pronto(s).map_or_else(niente, |()| Mossa::Riprendi),
            // La memoria qui non si guarda: una parte la usa lui.
            None if s.chiesto || tranquillo(s).is_ok() => niente(IN_CORSO),
            None => Mossa::Pausa,
        };
    }
    if s.azione {
        return niente(IN_CORSO);
    }
    let tocca = if s.chiesto { Ok(()) } else { dovuto(s.storia, ora) };
    tocca.and_then(|()| pronto(s)).map_or_else(niente, |()| Mossa::Avvia)
}

/// Se un giro può partire o riprendere; se no, fra quanto riguardare.
fn pronto(s: &Situazione) -> Result<(), Duration> {
    if !s.chiesto {
        tranquillo(s)?;
    }
    s.ram_libera.filter(|r| *r >= RAM_MINIMA).map(|_| ()).ok_or(RIGUARDA)
}

/// Perché un controllo chiesto dalla persona non comincia adesso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attesa {
    /// Ce n'è poca, o non si sa.
    Memoria { si_sa: bool },
    /// Un'azione sta finendo.
    Azione,
}

/// Le stesse regole di [`mossa`], per dirlo. `None` se nessuno l'ha chiesto, o se niente lo ferma.
pub fn aspetta(s: &Situazione) -> Option<Attesa> {
    match s.giro {
        _ if !s.chiesto => None,
        Some(GiroInCorso { sospeso: None }) => None,
        None if s.azione => Some(Attesa::Azione),
        _ => pronto(s).err().map(|_| Attesa::Memoria { si_sa: s.ram_libera.is_some() }),
    }
}

/// Se il PC non serve a nessuno.
fn tranquillo(s: &Situazione) -> Result<(), Duration> {
    let soglia = Duration::from_secs(u64::from(s.quando.inattivo_minuti) * 60);
    let inattivo = s.inattivo.ok_or(RIGUARDA)?;
    if inattivo < soglia {
        return Err(soglia - inattivo);
    }
    let corrente = !s.quando.solo_a_corrente || s.a_corrente == Some(true);
    if corrente && s.focus == Some(false) && s.schermo_intero == Some(false) { Ok(()) } else { Err(RIGUARDA) }
}

/// Se il giro di oggi è da fare; se no, fra quanto lo sarà. Di quelli saltati non si tiene il conto: se ne fa uno.
fn dovuto(storia: &Storia, ora: i64) -> Result<(), Duration> {
    if storia.fermo() {
        return Err(AL_PIU);
    }
    // Quanto manca. Poco nel futuro è adesso: Windows ha corretto l'orologio. Molto non vale: è come mai.
    let manca = |ultima: i64, ogni: i64| match ora.saturating_sub(ultima) {
        _ if ultima <= 0 => 0,
        passati if passati <= -CORREZIONE => 0,
        passati => (ogni - passati.max(0)).max(0),
    };
    match manca(storia.tentativo, RITENTA).max(manca(storia.ultimo, GIORNO)) {
        0 => Ok(()),
        manca => Err(Duration::from_secs(manca.unsigned_abs())),
    }
}

/// Come sono andati i giri. Le ore sono in secondi Unix; 0 = mai.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Storia {
    /// L'ultimo andato fino all'esito.
    ultimo: i64,
    /// L'ultimo tentativo finito male o rifiutato, se dopo non ne è andato bene nessuno.
    tentativo: i64,
    /// Quanti di fila sono finiti male.
    falliti: u8,
    /// Quando si è avvisato che lo spazio sta per finire: resta qui perché riaprendo isola non si ripeta.
    spazio: i64,
}

impl Storia {
    /// Quella di `dati`. Se manca o non si capisce si ricomincia: al più si fa un giro prima del tempo.
    pub fn leggi(dati: &Path) -> Self {
        let letta = leggi_riprovando(|| fs::read(dati.join(FILE))).ok().flatten();
        letta.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Da chiamare dopo ogni [`segna`](Self::segna), fuori dal thread dell'interfaccia. Con un errore vale finché isola è aperta.
    pub fn salva(&self, dati: &Path) -> io::Result<()> {
        scrivi_atomico(&dati.join(FILE), &serde_json::to_vec(self)?)
    }

    /// Segna com'è finito un giro. Uno fermato dalla persona, o che ha perso un disco per strada, conta come fatto: non deve
    /// ripartire subito. Uno chiuso da isola non dà nessuna novità, e così resta da fare. Un rifiuto, o Windows che si
    /// chiude, non è un giro finito male.
    pub fn segna(&mut self, com_e_finito: &NovitaGiro, ora: i64) {
        match com_e_finito {
            NovitaGiro::Avanzamento { .. } => {}
            NovitaGiro::Esito(_) => *self = Self { ultimo: ora, spazio: self.spazio, ..Self::default() },
            NovitaGiro::Rifiutato { .. } | NovitaGiro::SessioneChiusa => self.tentativo = ora,
            NovitaGiro::Interrotto => {
                self.tentativo = ora;
                self.falliti = self.falliti.saturating_add(1);
            }
        }
    }

    /// Segna che un giro non è nemmeno partito, e il posto era libero: si ritenta, ma non subito.
    pub fn non_partito(&mut self, ora: i64) {
        self.tentativo = ora;
    }

    /// L'ora dell'ultimo andato fino all'esito, in secondi Unix. 0 = mai.
    pub fn ultimo(&self) -> i64 {
        self.ultimo
    }

    /// Troppi giri di fila finiti male: non si riparte finché la persona non chiede «Controlla ora».
    pub fn fermo(&self) -> bool {
        self.falliti >= FALLITI_MASSIMI
    }

    /// Segna che si avvisa adesso dello spazio che sta per finire. Falso se lo si è già fatto da meno di un giorno.
    pub fn avvisa_spazio(&mut self, ora: i64) -> bool {
        // Come in `dovuto`: un'ora molto nel futuro è di un orologio sbagliato, e non vale.
        let nuovo = self.spazio <= 0 || !(-CORREZIONE..GIORNO).contains(&ora.saturating_sub(self.spazio));
        if nuovo {
            self.spazio = ora;
        }
        nuovo
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use casa_core::config::Extra;
    use disco_protocollo::{Codice, Esito};

    const ORA: i64 = 1_800_000_000;
    const MINUTO: Duration = Duration::from_secs(60);

    fn quando() -> Quando {
        Quando { inattivo_minuti: 10, solo_a_corrente: true, extra: Extra::new() }
    }

    const FATTI: Storia = Storia { ultimo: ORA, tentativo: 0, falliti: 0, spazio: 0 };

    /// Si può partire, e il giro è dovuto.
    fn buona<'a>(quando: &'a Quando, storia: &'a Storia) -> Situazione<'a> {
        Situazione {
            quando,
            storia,
            inattivo: Some(10 * MINUTO),
            a_corrente: Some(true),
            focus: Some(false),
            schermo_intero: Some(false),
            ram_libera: Some(RAM_MINIMA),
            chiesto: false,
            giro: None,
            azione: false,
        }
    }

    fn niente(m: Mossa) -> bool {
        matches!(m, Mossa::Niente { fino } if fino > Duration::ZERO && fino <= AL_PIU)
    }

    const VA: Option<GiroInCorso> = Some(GiroInCorso { sospeso: None });
    const SOSPESO: Option<GiroInCorso> = Some(GiroInCorso { sospeso: Some(Sospeso::DaSolo) });

    /// Ogni modo di non essere pronti, memoria esclusa.
    fn ostacoli<'a>(b: Situazione<'a>) -> [Situazione<'a>; 8] {
        [
            Situazione { inattivo: Some(10 * MINUTO - Duration::from_millis(1)), ..b },
            Situazione { inattivo: None, ..b },
            Situazione { a_corrente: Some(false), ..b },
            Situazione { a_corrente: None, ..b },
            Situazione { focus: Some(true), ..b },
            Situazione { focus: None, ..b },
            Situazione { schermo_intero: Some(true), ..b },
            Situazione { schermo_intero: None, ..b },
        ]
    }

    /// D11, una condizione per volta: ferma la partenza, sospende un giro in corso e non lo lascia riprendere.
    #[test]
    fn ogni_condizione_conta() {
        let (q, mai) = (quando(), Storia::default());
        let b = buona(&q, &mai);
        assert_eq!(mossa(&b, ORA), Mossa::Avvia);
        for s in ostacoli(b) {
            assert!(niente(mossa(&s, ORA)), "{s:?}");
            assert_eq!(mossa(&Situazione { giro: VA, ..s }, ORA), Mossa::Pausa, "{s:?}");
            assert!(niente(mossa(&Situazione { giro: SOSPESO, ..s }, ORA)), "{s:?}");
        }
        // Chi ha detto di lavorare anche a batteria non aspetta la corrente, e nemmeno di saperlo.
        let sempre = Quando { solo_a_corrente: false, ..quando() };
        for a_corrente in [Some(false), None] {
            assert_eq!(mossa(&Situazione { quando: &sempre, a_corrente, ..b }, ORA), Mossa::Avvia);
        }
    }

    #[test]
    fn almeno_due_gb_di_ram() {
        let (q, mai) = (quando(), Storia::default());
        for ram_libera in [Some(RAM_MINIMA - 1), Some(0), None] {
            let s = Situazione { ram_libera, ..buona(&q, &mai) };
            assert!(niente(mossa(&s, ORA)), "{ram_libera:?}");
            assert!(niente(mossa(&Situazione { giro: SOSPESO, ..s }, ORA)), "non riprende: {ram_libera:?}");
            assert!(niente(mossa(&Situazione { giro: VA, ..s }, ORA)), "uno in corso ne usa lui: {ram_libera:?}");
        }
    }

    #[test]
    fn controlla_ora_ignora_inattivita_e_corrente_non_la_ram() {
        let q = quando();
        for storia in [FATTI, Storia { falliti: FALLITI_MASSIMI, tentativo: ORA, ..FATTI }] {
            let b = Situazione { chiesto: true, ..buona(&q, &storia) };
            for s in ostacoli(b) {
                assert_eq!(mossa(&s, ORA), Mossa::Avvia, "{s:?}");
                assert!(niente(mossa(&Situazione { giro: VA, ..s }, ORA)), "non si sospende: {s:?}");
                // Era un giro partito da solo e sospeso: chiedendolo riprende.
                assert_eq!(mossa(&Situazione { giro: SOSPESO, ..s }, ORA), Mossa::Riprendi, "{s:?}");
                for ram_libera in [Some(RAM_MINIMA - 1), None] {
                    assert!(niente(mossa(&Situazione { ram_libera, ..s }, ORA)), "{s:?}");
                }
            }
        }
    }

    #[test]
    fn torna_al_pc_pausa() {
        let q = quando();
        let s = |inattivo, giro| mossa(&Situazione { inattivo: Some(inattivo), giro, ..buona(&q, &FATTI) }, ORA);
        assert_eq!(s(Duration::ZERO, VA), Mossa::Pausa);
        // Quanto manca ai dieci minuti, né prima né dopo.
        assert_eq!(s(4 * MINUTO, SOSPESO), Mossa::Niente { fino: 6 * MINUTO });
        assert_eq!(s(10 * MINUTO, SOSPESO), Mossa::Riprendi);
        // Con un giro in corso si guarda spesso.
        assert_eq!(s(10 * MINUTO, VA), Mossa::Niente { fino: IN_CORSO });
        let mai = Storia::default();
        assert_eq!(mossa(&Situazione { inattivo: Some(9 * MINUTO), ..buona(&q, &mai) }, ORA), Mossa::Niente { fino: MINUTO });
    }

    /// Chi l'ha sospeso a mano lo riprende a mano: anche con «Controlla ora», se c'è la memoria.
    #[test]
    fn sospeso_dalla_persona_riprende_solo_lei() {
        let q = quando();
        let giro = Some(GiroInCorso { sospeso: Some(Sospeso::DallaPersona) });
        let b = Situazione { giro, ..buona(&q, &FATTI) };
        assert!(niente(mossa(&b, ORA)));
        for s in ostacoli(Situazione { chiesto: true, ..b }) {
            assert_eq!(mossa(&s, ORA), Mossa::Riprendi, "{s:?}");
            assert!(niente(mossa(&Situazione { ram_libera: Some(RAM_MINIMA - 1), ..s }, ORA)), "{s:?}");
        }
    }

    #[test]
    fn mai_insieme_a_un_azione() {
        let (q, mai) = (quando(), Storia::default());
        for chiesto in [false, true] {
            assert!(niente(mossa(&Situazione { azione: true, chiesto, ..buona(&q, &mai) }, ORA)));
        }
    }

    /// R37: uno al giorno, sempre uguale.
    #[test]
    fn uno_al_giorno() {
        let q = quando();
        let dopo = |giorni: i64, secondi: i64| mossa(&buona(&q, &FATTI), ORA + giorni * GIORNO + secondi);
        assert!(niente(dopo(0, 0)) && niente(dopo(1, -1)));
        assert_eq!(dopo(1, -60), Mossa::Niente { fino: MINUTO });
        assert_eq!([dopo(1, 0), dopo(7, 0)], [Mossa::Avvia; 2]);
    }

    /// Fermato dalla persona, o con un disco staccato per strada: l'esito c'è, e per oggi basta. Uno interrotto no.
    #[test]
    fn incompleto_vale_come_fatto() {
        let q = quando();
        for completo in [true, false] {
            let mut s = Storia::default();
            s.segna(&NovitaGiro::Esito(Esito { completo, ..Esito::default() }), ORA);
            assert_eq!(s, FATTI);
        }
        let mut s = Storia::default();
        s.segna(&NovitaGiro::Interrotto, ORA);
        assert_eq!(mossa(&buona(&q, &s), ORA + RITENTA), Mossa::Avvia);
    }

    /// Dopo settimane a PC spento se ne fa uno, non uno per ogni giorno perso.
    #[test]
    fn giro_saltato_una_volta_sola() {
        let (q, mut storia, dopo) = (quando(), FATTI, ORA + 40 * GIORNO);
        assert_eq!(mossa(&buona(&q, &storia), dopo), Mossa::Avvia);
        storia.segna(&NovitaGiro::Esito(Esito::default()), dopo);
        assert!(niente(mossa(&buona(&q, &storia), dopo + 1)));
        assert_eq!(mossa(&buona(&q, &storia), dopo + GIORNO), Mossa::Avvia);
    }

    /// Un giro fatto con l'orologio avanti di anni non blocca quelli dopo; e un'ora sbagliata non li fa ripetere.
    #[test]
    fn orologio_indietro() {
        let q = quando();
        for storia in [Storia { ultimo: ORA + RITENTA, ..FATTI }, Storia { ultimo: i64::MAX, tentativo: i64::MAX, falliti: 1, spazio: 0 }] {
            assert_eq!(mossa(&buona(&q, &storia), ORA), Mossa::Avvia);
            let mut dopo = storia;
            dopo.segna(&NovitaGiro::Esito(Esito::default()), ORA);
            assert!(niente(mossa(&buona(&q, &dopo), ORA + 1)));
        }
        let guasta = Storia { ultimo: i64::MIN, tentativo: i64::MIN, falliti: 0, spazio: i64::MIN };
        assert_eq!(mossa(&buona(&q, &guasta), ORA), Mossa::Avvia);
    }

    /// Windows corregge l'orologio di poco: il giro appena fatto resta fatto, e uno appena fallito aspetta.
    #[test]
    fn orologio_indietro_di_poco() {
        let q = quando();
        for avanti in [1, RITENTA - 1] {
            for storia in [Storia { ultimo: ORA + avanti, ..FATTI }, Storia { tentativo: ORA + avanti, falliti: 1, ..Storia::default() }] {
                assert!(niente(mossa(&buona(&q, &storia), ORA)), "{storia:?}");
            }
        }
    }

    /// Windows si sta chiudendo: non è un giro finito male, ma se poi resta aperto non si riparte subito.
    #[test]
    fn sessione_chiusa_non_e_un_giro_finito_male() {
        let (q, mut s) = (quando(), Storia::default());
        s.segna(&NovitaGiro::SessioneChiusa, ORA);
        assert_eq!(s, Storia { tentativo: ORA, ..Storia::default() });
        assert!(niente(mossa(&buona(&q, &s), ORA + 1)));
    }

    #[test]
    fn dopo_tre_finiti_male_si_ferma() {
        let t = tempfile::tempdir().unwrap();
        let (q, mut ora) = (quando(), ORA);
        for volta in 1..=FALLITI_MASSIMI {
            let mut s = Storia::leggi(t.path());
            assert!(!s.fermo());
            assert_eq!(mossa(&buona(&q, &s), ora), Mossa::Avvia, "{volta}");
            s.segna(&NovitaGiro::Interrotto, ora);
            s.salva(t.path()).unwrap();
            // Non subito.
            assert!(niente(mossa(&buona(&q, &s), ora + RITENTA - 1)));
            ora += RITENTA;
        }
        // Il conto resta anche riaprendo isola.
        let mut s = Storia::leggi(t.path());
        assert!(s.fermo() && niente(mossa(&buona(&q, &s), ora + 100 * GIORNO)));
        // Se va male anche quello chiesto dalla persona resta fermo; se va bene si ricomincia.
        s.segna(&NovitaGiro::Interrotto, ora);
        assert!(s.fermo());
        s.segna(&NovitaGiro::Esito(Esito::default()), ora);
        assert!(!s.fermo());
        assert_eq!(mossa(&buona(&q, &s), ora + GIORNO), Mossa::Avvia);
    }

    /// Di fila: uno andato bene azzera il conto, un rifiuto non lo cambia ma fa aspettare.
    #[test]
    fn rifiuto_non_e_un_giro_finito_male() {
        let (q, mut s) = (quando(), Storia::default());
        s.segna(&NovitaGiro::Interrotto, ORA);
        let prima = s;
        for i in 1..10 {
            s.segna(&NovitaGiro::Rifiutato { codice: Codice::RadiceRifiutata, quale: None }, ORA + i);
            s.segna(&NovitaGiro::Avanzamento { file: 1, byte: 1 }, ORA + i);
        }
        assert_eq!(s, Storia { tentativo: ORA + 9, ..prima });
        assert!(!s.fermo() && niente(mossa(&buona(&q, &s), ORA + 10)));
        assert_eq!(mossa(&buona(&q, &s), ORA + 9 + RITENTA), Mossa::Avvia);
    }

    #[test]
    fn non_partito_si_ritenta_piu_tardi() {
        let (q, mut s) = (quando(), Storia::default());
        s.non_partito(ORA);
        assert!(!s.fermo() && niente(mossa(&buona(&q, &s), ORA + RITENTA - 1)));
        assert_eq!(mossa(&buona(&q, &s), ORA + RITENTA), Mossa::Avvia);
    }

    #[test]
    fn storia_rovinata_si_ricomincia() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(Storia::leggi(t.path()), Storia::default());
        for testo in ["", "{", "[]", r#"{"falliti":-1}"#] {
            fs::write(t.path().join(FILE), testo).unwrap();
            assert_eq!(Storia::leggi(t.path()), Storia::default(), "{testo}");
        }
        fs::write(t.path().join(FILE), r#"{"falliti":3,"di domani":1}"#).unwrap();
        assert!(Storia::leggi(t.path()).fermo());
        assert!(FATTI.salva(&t.path().join("manca")).is_err());
    }
}
