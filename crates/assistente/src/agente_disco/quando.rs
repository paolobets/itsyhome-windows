//! Quando parte un giro del motore, e quando si sospende (D11, spec §5). [`mossa`] è pura: ciò che si sa del PC e l'ora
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
/// Ogni quanto guardare con un giro in corso: chi torna al PC non deve trovare i suoi file occupati.
const IN_CORSO: Duration = Duration::from_secs(5);
/// Ogni quanto guardare ciò che cambia senza dirlo: corrente, Focus, schermo intero, memoria.
const RIGUARDA: Duration = Duration::from_secs(60);
/// L'attesa più lunga: intanto il PC può dormire, o l'orologio cambiare.
const AL_PIU: Duration = Duration::from_secs(3600);

/// Che giro è dovuto. La richiesta al motore è la stessa per tutti e due, perché il motore ne sa fare uno solo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoGiro {
    Leggero,
    /// Vale anche come leggero.
    Profondo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mossa {
    /// Va bene così. Si richiede fra `fino`, mai zero, o prima se succede qualcosa.
    Niente { fino: Duration },
    Avvia(TipoGiro),
    Pausa,
    Riprendi,
}

/// Chi ha sospeso il giro in corso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sospeso {
    /// [`mossa`]: riprende da solo.
    DaSolo,
    /// La persona: riprende solo lei.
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
    /// La persona ha premuto «Controlla ora»: resta vero finché quel giro non finisce, o non si sa che non può partire.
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
            Some(Sospeso::DallaPersona) => niente(AL_PIU),
            Some(Sospeso::DaSolo) => pronto(s).map_or_else(niente, |()| Mossa::Riprendi),
            // La memoria qui non si guarda: una parte la usa lui.
            None if s.chiesto || tranquillo(s).is_ok() => niente(IN_CORSO),
            None => Mossa::Pausa,
        };
    }
    if s.azione {
        return niente(IN_CORSO);
    }
    let tipo = if s.chiesto { Ok(TipoGiro::Profondo) } else { dovuto(s.quando, s.storia, ora) };
    tipo.and_then(|t| pronto(s).map(|()| t)).map_or_else(niente, Mossa::Avvia)
}

/// Se un giro può partire o riprendere; se no, fra quanto riguardare.
fn pronto(s: &Situazione) -> Result<(), Duration> {
    if !s.chiesto {
        tranquillo(s)?;
    }
    s.ram_libera.filter(|r| *r >= RAM_MINIMA).map(|_| ()).ok_or(RIGUARDA)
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

/// Il giro dovuto adesso; se no, fra quanto lo sarà. Di quelli saltati non si tiene il conto: se ne fa uno.
fn dovuto(q: &Quando, storia: &Storia, ora: i64) -> Result<TipoGiro, Duration> {
    if storia.fermo() {
        return Err(AL_PIU);
    }
    // Quanto manca. Un'ora nel futuro, scritta con l'orologio avanti, non vale: è come mai.
    let manca = |ultima: i64, ogni: i64| if ultima <= 0 || ultima > ora { 0 } else { (ogni - (ora - ultima)).max(0) };
    let giorni = |g: u8| i64::from(g.max(1)) * GIORNO;
    let secondi = |s: i64| Duration::from_secs(s.unsigned_abs());
    let (ritenta, profondo, leggero) = (manca(storia.tentativo, RITENTA), manca(storia.profondo, giorni(q.profondo_giorni)), manca(storia.leggero, giorni(q.leggero_giorni)));
    match (ritenta, profondo, leggero) {
        (1.., ..) => Err(secondi(ritenta)),
        (_, 0, _) => Ok(TipoGiro::Profondo),
        (_, _, 0) => Ok(TipoGiro::Leggero),
        _ => Err(secondi(profondo.min(leggero))),
    }
}

/// Come sono andati i giri. Le ore sono in secondi Unix; 0 = mai.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Storia {
    leggero: i64,
    profondo: i64,
    /// L'ultimo finito male o rifiutato, se dopo non ne è andato bene nessuno.
    tentativo: i64,
    /// Quanti di fila sono finiti male.
    falliti: u8,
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
    /// ripartire subito. Uno chiuso da isola non dà nessuna novità, e così resta da fare. Un rifiuto non è un giro finito male.
    pub fn segna(&mut self, tipo: TipoGiro, com_e_finito: &NovitaGiro, ora: i64) {
        match com_e_finito {
            NovitaGiro::Avanzamento { .. } => {}
            NovitaGiro::Esito(_) => {
                let profondo = if tipo == TipoGiro::Profondo { ora } else { self.profondo };
                *self = Self { leggero: ora, profondo, ..Self::default() };
            }
            NovitaGiro::Rifiutato { .. } => self.tentativo = ora,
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

    /// Troppi giri di fila finiti male: non si riparte finché la persona non chiede «Controlla ora».
    pub fn fermo(&self) -> bool {
        self.falliti >= FALLITI_MASSIMI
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
        Quando { leggero_giorni: 1, profondo_giorni: 7, inattivo_minuti: 10, solo_a_corrente: true, extra: Extra::new() }
    }

    const FATTI: Storia = Storia { leggero: ORA, profondo: ORA, tentativo: 0, falliti: 0 };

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
        assert_eq!(mossa(&b, ORA), Mossa::Avvia(TipoGiro::Profondo));
        for s in ostacoli(b) {
            assert!(niente(mossa(&s, ORA)), "{s:?}");
            assert_eq!(mossa(&Situazione { giro: VA, ..s }, ORA), Mossa::Pausa, "{s:?}");
            assert!(niente(mossa(&Situazione { giro: SOSPESO, ..s }, ORA)), "{s:?}");
        }
        // Chi ha detto di lavorare anche a batteria non aspetta la corrente, e nemmeno di saperlo.
        let sempre = Quando { solo_a_corrente: false, ..quando() };
        for a_corrente in [Some(false), None] {
            assert_eq!(mossa(&Situazione { quando: &sempre, a_corrente, ..b }, ORA), Mossa::Avvia(TipoGiro::Profondo));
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
                assert_eq!(mossa(&s, ORA), Mossa::Avvia(TipoGiro::Profondo), "{s:?}");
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

    /// Chi l'ha sospeso a mano lo riprende a mano.
    #[test]
    fn sospeso_dalla_persona_resta_sospeso() {
        let q = quando();
        for chiesto in [false, true] {
            let giro = Some(GiroInCorso { sospeso: Some(Sospeso::DallaPersona) });
            assert!(niente(mossa(&Situazione { giro, chiesto, ..buona(&q, &FATTI) }, ORA)));
        }
    }

    #[test]
    fn mai_insieme_a_un_azione() {
        let (q, mai) = (quando(), Storia::default());
        for chiesto in [false, true] {
            assert!(niente(mossa(&Situazione { azione: true, chiesto, ..buona(&q, &mai) }, ORA)));
        }
    }

    #[test]
    fn frequenze() {
        let q = quando();
        let dopo = |storia: Storia, giorni: i64, secondi: i64| mossa(&buona(&q, &storia), ORA + giorni * GIORNO + secondi);
        assert!(niente(dopo(FATTI, 0, 0)) && niente(dopo(FATTI, 1, -1)));
        assert_eq!(dopo(FATTI, 1, -60), Mossa::Niente { fino: MINUTO });
        assert_eq!(dopo(FATTI, 1, 0), Mossa::Avvia(TipoGiro::Leggero));
        // I leggeri non rimandano il profondo; il profondo vale anche come leggero.
        let leggero = Storia { leggero: ORA + 6 * GIORNO, ..FATTI };
        assert!(niente(dopo(leggero, 7, -1)));
        assert_eq!(dopo(leggero, 7, 0), Mossa::Avvia(TipoGiro::Profondo));
        let mut fatto = Storia::default();
        fatto.segna(TipoGiro::Profondo, &NovitaGiro::Esito(Esito::default()), ORA);
        assert!(niente(dopo(fatto, 1, -1)));
        let altre = Quando { leggero_giorni: 3, profondo_giorni: 30, ..quando() };
        assert!(niente(mossa(&buona(&altre, &FATTI), ORA + 3 * GIORNO - 1)));
        assert_eq!(mossa(&buona(&altre, &FATTI), ORA + 3 * GIORNO), Mossa::Avvia(TipoGiro::Leggero));
    }

    /// Dopo settimane a PC spento se ne fa uno, non uno per ogni giorno perso.
    #[test]
    fn giro_saltato_una_volta_sola() {
        let (q, mut storia, dopo) = (quando(), FATTI, ORA + 40 * GIORNO);
        assert_eq!(mossa(&buona(&q, &storia), dopo), Mossa::Avvia(TipoGiro::Profondo));
        storia.segna(TipoGiro::Profondo, &NovitaGiro::Esito(Esito::default()), dopo);
        assert!(niente(mossa(&buona(&q, &storia), dopo + 1)));
        assert_eq!(mossa(&buona(&q, &storia), dopo + GIORNO), Mossa::Avvia(TipoGiro::Leggero));
    }

    /// Un giro fatto con l'orologio avanti di anni non blocca quelli dopo; e un'ora sbagliata non li fa ripetere.
    #[test]
    fn orologio_indietro() {
        let q = quando();
        for storia in [Storia { leggero: ORA + 1, profondo: ORA + 1, ..FATTI }, Storia { leggero: i64::MAX, profondo: i64::MAX, tentativo: i64::MAX, falliti: 1 }] {
            assert_eq!(mossa(&buona(&q, &storia), ORA), Mossa::Avvia(TipoGiro::Profondo));
            let mut dopo = storia;
            dopo.segna(TipoGiro::Profondo, &NovitaGiro::Esito(Esito::default()), ORA);
            assert!(niente(mossa(&buona(&q, &dopo), ORA + 1)));
        }
        let guasta = Storia { leggero: i64::MIN, profondo: i64::MIN, tentativo: i64::MIN, falliti: 0 };
        assert_eq!(mossa(&buona(&q, &guasta), ORA), Mossa::Avvia(TipoGiro::Profondo));
        // Solo l'ultimo leggero è nel futuro: il profondo di ieri vale ancora.
        let uno = Storia { leggero: i64::MAX, profondo: ORA - 2 * GIORNO, ..FATTI };
        assert_eq!(mossa(&buona(&q, &uno), ORA), Mossa::Avvia(TipoGiro::Leggero));
    }

    #[test]
    fn dopo_tre_finiti_male_si_ferma() {
        let t = tempfile::tempdir().unwrap();
        let (q, mut ora) = (quando(), ORA);
        for volta in 1..=FALLITI_MASSIMI {
            let mut s = Storia::leggi(t.path());
            assert!(!s.fermo());
            assert_eq!(mossa(&buona(&q, &s), ora), Mossa::Avvia(TipoGiro::Profondo), "{volta}");
            s.segna(TipoGiro::Profondo, &NovitaGiro::Interrotto, ora);
            s.salva(t.path()).unwrap();
            // Non subito.
            assert!(niente(mossa(&buona(&q, &s), ora + RITENTA - 1)));
            ora += RITENTA;
        }
        // Il conto resta anche riaprendo isola.
        let mut s = Storia::leggi(t.path());
        assert!(s.fermo() && niente(mossa(&buona(&q, &s), ora + 100 * GIORNO)));
        // Se va male anche quello chiesto dalla persona resta fermo; se va bene si ricomincia.
        s.segna(TipoGiro::Profondo, &NovitaGiro::Interrotto, ora);
        assert!(s.fermo());
        s.segna(TipoGiro::Profondo, &NovitaGiro::Esito(Esito::default()), ora);
        assert!(!s.fermo());
        assert_eq!(mossa(&buona(&q, &s), ora + GIORNO), Mossa::Avvia(TipoGiro::Leggero));
    }

    /// Di fila: uno andato bene azzera il conto, un rifiuto non lo cambia ma fa aspettare.
    #[test]
    fn rifiuto_non_e_un_giro_finito_male() {
        let (q, mut s) = (quando(), Storia::default());
        s.segna(TipoGiro::Profondo, &NovitaGiro::Interrotto, ORA);
        let prima = s;
        for i in 1..10 {
            s.segna(TipoGiro::Profondo, &NovitaGiro::Rifiutato { codice: Codice::RadiceRifiutata, quale: None }, ORA + i);
            s.segna(TipoGiro::Profondo, &NovitaGiro::Avanzamento { file: 1, byte: 1 }, ORA + i);
        }
        assert_eq!(s, Storia { tentativo: ORA + 9, ..prima });
        assert!(!s.fermo() && niente(mossa(&buona(&q, &s), ORA + 10)));
        assert_eq!(mossa(&buona(&q, &s), ORA + 9 + RITENTA), Mossa::Avvia(TipoGiro::Profondo));
    }

    #[test]
    fn non_partito_si_ritenta_piu_tardi() {
        let (q, mut s) = (quando(), Storia::default());
        s.non_partito(ORA);
        assert!(!s.fermo() && niente(mossa(&buona(&q, &s), ORA + RITENTA - 1)));
        assert_eq!(mossa(&buona(&q, &s), ORA + RITENTA), Mossa::Avvia(TipoGiro::Profondo));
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
