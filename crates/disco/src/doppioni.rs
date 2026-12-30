//! I file dal contenuto identico, e i tetti dell'esito (comuni a doppioni e versioni).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::time::SystemTime;

use disco_protocollo::{Contatori, Gruppo, VoceFile, FILE_PER_GRUPPO, GRUPPI_MASSIMI};

use crate::impronte::{self, esadecimale, Impronta, Lettura, Stato};
use crate::indice::{nanosecondi, Indice};
use crate::scorri::{Controllo, Trovato};

/// Quanti gruppi si tengono al più mentre si confronta. Non meno di [`GRUPPI_MASSIMI`]; qualcuno in più, per non
/// rifare i conti a ogni gruppo.
const GRUPPI_IN_MEMORIA: usize = GRUPPI_MASSIMI + 100;

/// I gruppi di file identici fra i candidati: prima per dimensione, poi per impronta parziale, e solo chi
/// resta si legge intero. «Identici» vuol dire stesso SHA-256 di tutto il contenuto, letto in questo giro o,
/// se dimensione, data e `ChangeTime` sono ancora quelli, in uno passato. Non è una garanzia sul contenuto
/// di adesso: prima di eliminare un file si ricalcola.
///
/// Prima di uscire ogni gruppo si riguarda, senza leggere: chi nel frattempo è sparito o cambiato non c'è.
///
/// Un file che non si è potuto leggere si conta una volta in `n`, e gli altri si confrontano lo stesso. Due
/// nomi dello stesso file (collegamenti fisici) valgono per uno: resta il primo che si riesce a leggere, in
/// ordine di percorso.
///
/// `false` = interrotta: escono i gruppi già pronti, e le impronte calcolate restano nell'indice.
///
/// Ogni gruppo esce già coi soli primi [`FILE_PER_GRUPPO`] file, in ordine di percorso; quanti sono gli altri si
/// aggiunge a `fuori`, e `byte_recuperabili` è del gruppo intero. Il tetto dei gruppi tocca applicarlo a chi chiama,
/// con [`entro_i_tetti`], che conta i file dei gruppi che toglie: quelli già in `fuori` non li vede più. I gruppi escono
/// in un ordine qualunque, e se sono tantissimi i più leggeri sono già in `fuori`.
pub fn gruppi(mut candidati: Vec<Trovato>, i: &mut Indice, c: &dyn Controllo, n: &mut Contatori, fuori: &mut u64) -> (Vec<Gruppo>, bool) {
    // I vuoti sono tutti uguali, ma non c'è spazio da liberare. Un nome non Unicode la visita non lo dà.
    candidati.retain(|t| t.byte > 0 && t.percorso.to_str().is_some());
    candidati.sort_by(|a, b| b.byte.cmp(&a.byte).then_with(|| a.percorso.cmp(&b.percorso)));
    let mut fatti = Vec::new();
    for stessi in candidati.chunk_by(|a, b| a.byte == b.byte).filter(|s| s.len() > 1) {
        if confronta(stessi, i, c, n, &mut fatti, fuori).is_break() {
            return (fatti, false);
        }
    }
    (fatti, true)
}

/// Un file da confrontare, con tutti i suoi nomi.
struct Candidato<'a> {
    t: &'a Trovato,
    /// Quello del file quando se ne è presa l'impronta.
    stato: Stato,
    completa: Option<Impronta>,
    /// Gli altri nomi, se `t` non si riesce più a leggere.
    altri: VecDeque<&'a Trovato>,
}

/// Confronta file della stessa dimensione, e aggiunge i gruppi a `fatti` e i file tagliati a `fuori`. `Break` = fermati.
fn confronta(stessi: &[Trovato], i: &mut Indice, c: &dyn Controllo, n: &mut Contatori, fatti: &mut Vec<Gruppo>, fuori: &mut u64) -> ControlFlow<()> {
    // Con tutte le impronte complete già note, o con file che la parziale copre interi, si confrontano
    // subito quelle. Se no servono le parziali di tutti, anche di chi ha già la completa.
    let basta = impronte::parziale_basta(stessi[0].byte);
    let si_confrontano_le_complete = basta || stessi.iter().all(|t| i.conosce(t));
    // Se si è letto o aspettato, i file visti prima possono essere cambiati. Se no riaprirli non serve.
    let mut da_riguardare = false;
    let mut visti: HashMap<(u64, u64), VecDeque<&Trovato>> = HashMap::new();
    let mut simili: BTreeMap<Impronta, Vec<Candidato>> = BTreeMap::new();
    for t in stessi {
        let avanti = c.subito().unwrap_or_else(|| {
            da_riguardare = true;
            c.prosegui()
        });
        if !avanti {
            return ControlFlow::Break(());
        }
        // Si apre anche chi è nell'indice: solo il file aperto dice se è ancora quello, o un altro nome di uno
        // già visto.
        let (file, mut stato) = match impronte::apri(t) {
            Ok(aperto) => aperto,
            Err(l) => {
                esito(l, n)?;
                continue;
            }
        };
        if let Some(altri) = visti.get_mut(&stato.identita) {
            altri.push_back(t);
            continue;
        }
        let mut completa = i.cerca(t, stato.cambio);
        let impronta = match completa.filter(|_| si_confrontano_le_complete) {
            Some(nota) => nota,
            None => {
                da_riguardare = true;
                let letta = if si_confrontano_le_complete && !basta {
                    // Era nell'indice, ma da allora è cambiato qualcosa: agli altri manca la parziale.
                    impronte::intero((file, stato), t, c).map_or_else(|l| l, |(letta, di)| {
                        stato = di;
                        Lettura::Fatta(letta)
                    })
                } else {
                    impronte::parziale_della(&file, t, stato, &|byte| c.letti(byte))
                };
                let Some(letta) = esito(letta, n)? else { continue };
                if si_confrontano_le_complete {
                    completa = Some(letta);
                    // Un errore di scrittura costa solo una rilettura al prossimo giro.
                    let _ = i.aggiungi(t, stato.cambio, letta);
                }
                letta
            }
        };
        // Solo adesso che si è letto: se non ci si riesce, tocca al suo prossimo nome.
        visti.insert(stato.identita, VecDeque::new());
        simili.entry(impronta).or_default().push(Candidato { t, stato, completa, altri: VecDeque::new() });
    }
    let mut simili: Vec<Vec<Candidato>> = simili.into_values().filter(|s| s.len() > 1).collect();
    for f in simili.iter_mut().flatten() {
        f.altri = visti.remove(&f.stato.identita).unwrap_or_default();
    }
    // Con molte copie pesa, e non serve più.
    drop(visti);
    for simili in simili {
        let identici = if si_confrontano_le_complete {
            // Raggruppati per impronta completa: sono già identici, e un altro elenco peserebbe quanto questo.
            vec![simili]
        } else {
            let mut identici: BTreeMap<Impronta, Vec<Candidato>> = BTreeMap::new();
            for mut f in simili {
                let impronta = match f.completa {
                    Some(nota) => nota,
                    None => {
                        let Some(letta) = leggi_intero(&mut f, i, c, n)? else { continue };
                        f.completa = Some(letta);
                        letta
                    }
                };
                identici.entry(impronta).or_default().push(f);
            }
            identici.into_values().collect()
        };
        for mut g in identici.into_iter().filter(|g| g.len() > 1) {
            if da_riguardare {
                riguarda(&mut g, c, n)?;
            }
            if g.len() > 1 {
                let recuperabili = g[0].t.byte.saturating_mul(g.len() as u64 - 1);
                raccogli(fatti, gruppo(g.iter().map(|f| f.t), recuperabili, g[0].completa.as_ref(), fuori), fuori);
            }
        }
    }
    ControlFlow::Continue(())
}

/// L'impronta completa del file, dal primo dei suoi nomi che si riesce a leggere, che diventa il suo.
fn leggi_intero(f: &mut Candidato, i: &mut Indice, c: &dyn Controllo, n: &mut Contatori) -> ControlFlow<(), Option<Impronta>> {
    loop {
        match impronte::apri(f.t).and_then(|aperto| impronte::intero(aperto, f.t, c)) {
            Ok((letta, stato)) => {
                f.stato = stato;
                let _ = i.aggiungi(f.t, stato.cambio, letta);
                return ControlFlow::Continue(Some(letta));
            }
            Err(l) => esito(l, n)?,
        };
        let Some(altro) = f.altri.pop_front() else { return ControlFlow::Continue(None) };
        f.t = altro;
    }
}

/// Riapre i file di un gruppo, senza leggerli: fra il primo e l'ultimo possono essere passate ore. Resta chi è
/// ancora com'era quando se ne è presa l'impronta, e una volta sola anche se intanto due sono diventati lo
/// stesso file. Dopo una pausa si ricomincia: anche chi era già stato riguardato può essere cambiato. `Break` = fermati.
fn riguarda(g: &mut Vec<Candidato>, c: &dyn Controllo, n: &mut Contatori) -> ControlFlow<()> {
    loop {
        let mut visti = HashSet::new();
        let mut avanti = Some(true);
        g.retain(|f| {
            // Fermati o in pausa: gli altri restano come sono, senza aprirli.
            if avanti == Some(true) {
                avanti = c.subito();
            }
            if avanti != Some(true) {
                return true;
            }
            match impronte::apri(f.t) {
                Ok((_, stato)) if stato == f.stato => visti.insert(stato.identita),
                altro => {
                    // Non legge, quindi non può fermarsi.
                    let _ = esito(altro.err().unwrap_or(Lettura::Cambiato), n);
                    false
                }
            }
        });
        match avanti {
            Some(true) => return ControlFlow::Continue(()),
            None if c.prosegui() => {}
            _ => return ControlFlow::Break(()),
        }
    }
}

/// Conta un file che non si è letto. `None` = si va avanti senza.
fn esito(l: Lettura, n: &mut Contatori) -> ControlFlow<(), Option<Impronta>> {
    match l {
        Lettura::Fatta(i) => return ControlFlow::Continue(Some(i)),
        Lettura::Interrotta => return ControlFlow::Break(()),
        Lettura::Cambiato => n.cambiati += 1,
        Lettura::Negata => n.negati += 1,
    }
    ControlFlow::Continue(None)
}

/// Aggiunge un gruppo, e ogni tanto butta quelli che non entrerebbero nell'esito: percorsi e impronte in esadecimale si
/// tengono solo per chi può uscire. L'ordine dei tetti è totale: chi resta fuori adesso resterebbe fuori anche alla fine.
fn raccogli(fatti: &mut Vec<Gruppo>, nuovo: Gruppo, fuori: &mut u64) {
    fatti.push(nuovo);
    if fatti.len() > GRUPPI_IN_MEMORIA {
        let (restano, tolti) = entro_i_tetti(std::mem::take(fatti));
        *fatti = restano;
        *fuori += tolti;
    }
}

/// Un gruppo coi primi [`FILE_PER_GRUPPO`] di questi file, che hanno tutti la stessa `impronta`, se si sa; quanti sono gli
/// altri si aggiunge a `fuori`. Si taglia prima di copiare i percorsi: con centinaia di migliaia di copie peserebbero
/// decine di MB, per poi buttarli.
pub(crate) fn gruppo<'a>(
    file: impl ExactSizeIterator<Item = &'a Trovato>,
    byte_recuperabili: u64,
    impronta: Option<&Impronta>,
    fuori: &mut u64,
) -> Gruppo {
    *fuori += file.len().saturating_sub(FILE_PER_GRUPPO) as u64;
    Gruppo { file: file.take(FILE_PER_GRUPPO).map(|t| voce(t, impronta)).collect(), byte_recuperabili }
}

/// Mette i gruppi in ordine, dal più pesante, e applica i tetti dell'esito: [`GRUPPI_MASSIMI`] gruppi e
/// [`FILE_PER_GRUPPO`] file ciascuno, i primi nell'ordine in cui sono. Il numero è quanti file restano
/// fuori, di gruppi interi o oltre il tetto del loro, fra quelli che ci sono: chi è già stato tolto da [`gruppo`]
/// lo ha contato lui. `byte_recuperabili` resta quello del gruppo intero.
pub fn entro_i_tetti(mut gruppi: Vec<Gruppo>) -> (Vec<Gruppo>, u64) {
    // A parità di peso decidono i percorsi: lo stesso disco dà sempre lo stesso esito.
    fn percorsi(g: &Gruppo) -> impl Iterator<Item = &str> {
        g.file.iter().map(|f| f.percorso.as_str())
    }
    gruppi.sort_by(|a, b| b.byte_recuperabili.cmp(&a.byte_recuperabili).then_with(|| percorsi(a).cmp(percorsi(b))));
    let quanti = |g: &[Gruppo]| g.iter().map(|g| g.file.len() as u64).sum::<u64>();
    let tutti = quanti(&gruppi);
    gruppi.truncate(GRUPPI_MASSIMI);
    for g in &mut gruppi {
        g.file.truncate(FILE_PER_GRUPPO);
    }
    let fuori = tutti - quanti(&gruppi);
    (gruppi, fuori)
}

/// Il file com'è nell'esito.
pub(crate) fn voce(t: &Trovato, impronta: Option<&Impronta>) -> VoceFile {
    VoceFile {
        percorso: t.percorso.to_string_lossy().into_owned(),
        byte: t.byte,
        modificato: secondi(t.modificato),
        nuvola: t.nuvola,
        impronta: impronta.map(esadecimale),
    }
}

/// Secondi Unix interi, arrotondati verso il passato.
pub fn secondi(t: SystemTime) -> i64 {
    i64::try_from(nanosecondi(t).div_euclid(1_000_000_000)).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    use disco_protocollo::Nuvola;

    use crate::prove::{cambia_data, cambio, crea, data, domande, in_pausa, scatta, trovato, vera};

    const DUECENTO_KB: usize = 200 * 1024;

    struct Prova {
        _t: tempfile::TempDir,
        file: PathBuf,
        dati: PathBuf,
    }

    impl Prova {
        fn nuova() -> Self {
            let t = tempfile::tempdir().unwrap();
            let base = vera(t.path());
            let (file, dati) = (base.join("file"), base.join("dati"));
            fs::create_dir(&file).unwrap();
            fs::create_dir(&dati).unwrap();
            Self { _t: t, file, dati }
        }

        fn crea(&self, nome: &str, contenuto: &[u8]) -> Trovato {
            crea(&self.file.join(nome), contenuto)
        }

        /// Tutti i file, come li avrebbe trovati la visita.
        fn tutti(&self) -> Vec<Trovato> {
            fs::read_dir(&self.file).unwrap().map(|v| trovato(&v.unwrap().path())).collect()
        }

        fn indice(&self) -> Indice {
            Indice::apri(&self.dati).unwrap()
        }

        /// Per i gruppi che stanno nel tetto dei file.
        fn gruppi_con(&self, candidati: Vec<Trovato>, c: &dyn Controllo) -> (Vec<Gruppo>, bool, Contatori) {
            let (mut n, mut fuori) = (Contatori::default(), 0);
            let (g, finito) = gruppi(candidati, &mut self.indice(), c, &mut n, &mut fuori);
            assert_eq!(fuori, 0);
            (g, finito, n)
        }

        fn gruppi(&self) -> (Vec<Gruppo>, Contatori) {
            let (g, finito, n) = self.gruppi_con(self.tutti(), &domande(|_| true));
            assert!(finito);
            (g, n)
        }
    }

    fn nomi(g: &[Gruppo]) -> Vec<Vec<&str>> {
        g.iter().map(|g| g.file.iter().map(|f| f.percorso.rsplit(['\\', '/']).next().unwrap()).collect()).collect()
    }

    /// Un byte diverso nella posizione data.
    fn con(lungo: usize, dove: usize) -> Vec<u8> {
        let mut c = vec![7; lungo];
        c[dove] = 8;
        c
    }

    #[test]
    fn uguali_raggruppati() {
        let p = Prova::nuova();
        for nome in ["c", "a", "b"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        p.crea("altro", &[7; DUECENTO_KB + 1]);
        let mut candidati = p.tutti();
        candidati.iter_mut().find(|t| t.percorso.ends_with("b")).unwrap().nuvola = Nuvola::Si;
        let d = domande(|_| true);
        let (g, finito, n) = p.gruppi_con(candidati, &d);
        assert!(finito);
        assert_eq!(nomi(&g), [["a", "b", "c"]]);
        assert_eq!(d.0.get(), 9, "tre parziali, tre blocchi e tre sguardi: `altro`, solo della sua dimensione, non si apre");
        assert_eq!(g[0].byte_recuperabili, 2 * DUECENTO_KB as u64);
        assert_eq!(n, Contatori::default());
        let Lettura::Fatta(impronta) = impronte::completa(&trovato(&p.file.join("a")), &domande(|_| true)) else { panic!() };
        let attesa = |nome: &str, nuvola| VoceFile {
            percorso: p.file.join(nome).to_str().unwrap().into(),
            byte: DUECENTO_KB as u64,
            modificato: 1_700_000_000,
            nuvola,
            impronta: Some(esadecimale(&impronta)),
        };
        assert!(g[0].file == [attesa("a", Nuvola::No), attesa("b", Nuvola::Si), attesa("c", Nuvola::No)]);
    }

    #[test]
    fn stessa_dimensione_contenuto_diverso() {
        let p = Prova::nuova();
        for (nome, dove) in [("a", 0), ("b", DUECENTO_KB - 1), ("c", 1)] {
            p.crea(nome, &con(DUECENTO_KB, dove));
        }
        let d = domande(|_| true);
        let (g, _, n) = p.gruppi_con(p.tutti(), &d);
        assert_eq!((g.len(), n), (0, Contatori::default()));
        assert_eq!(d.0.get(), 3, "basta la parziale: nessuno si legge intero");
    }

    /// Il caso che l'impronta parziale non vede.
    #[test]
    fn diversi_solo_al_centro() {
        let p = Prova::nuova();
        p.crea("a", &con(DUECENTO_KB, 100 * 1024));
        p.crea("b", &con(DUECENTO_KB, 100 * 1024 + 1));
        assert_eq!(p.gruppi(), (vec![], Contatori::default()));
        // Una coppia uguale fra loro si vede lo stesso.
        p.crea("c", &con(DUECENTO_KB, 100 * 1024));
        assert_eq!(nomi(&p.gruppi().0), [["a", "c"]]);
    }

    /// Un file piccolo è già tutto nella parziale: una domanda per file, più una per riguardarlo, nessuna per i blocchi.
    #[test]
    fn piccoli_letti_una_volta_sola() {
        let p = Prova::nuova();
        p.crea("a", &[7; 131_072]);
        p.crea("b", &[7; 131_072]);
        let d = domande(|_| true);
        let (g, ..) = p.gruppi_con(p.tutti(), &d);
        assert_eq!(nomi(&g), [["a", "b"]]);
        assert_eq!(d.0.get(), 4);
        // E la loro impronta, che è completa, si conserva.
        assert!(p.tutti().iter().all(|t| p.indice().conosce(t)));
        // Appena più grandi, la parziale non basta e non va nell'indice.
        let p = Prova::nuova();
        p.crea("a", &con(131_073, 0));
        p.crea("b", &con(131_073, 1));
        assert_eq!(p.gruppi().0.len(), 0);
        assert!(p.tutti().iter().all(|t| !p.indice().conosce(t)));
    }

    #[test]
    fn collegamento_fisico_non_e_doppione() {
        let p = Prova::nuova();
        for (nome, lungo) in [("grande", DUECENTO_KB), ("piccolo", 10)] {
            p.crea(nome, &vec![7; lungo]);
            fs::hard_link(p.file.join(nome), p.file.join(format!("{nome}-legato"))).unwrap();
        }
        // Anche al secondo giro, quando l'impronta è nell'indice.
        for _ in 0..2 {
            assert_eq!(p.gruppi(), (vec![], Contatori::default()));
            let mut i = p.indice();
            for t in p.tutti() {
                let Lettura::Fatta(impronta) = impronte::completa(&t, &domande(|_| true)) else { panic!() };
                i.aggiungi(&t, cambio(&t.percorso), impronta).unwrap();
            }
        }
        // Con una copia vera i nomi in più non aumentano lo spazio che si libera.
        p.crea("vera", &[7; DUECENTO_KB]);
        let (g, _) = p.gruppi();
        assert_eq!(nomi(&g), [["grande", "vera"]]);
        assert_eq!(g[0].byte_recuperabili, DUECENTO_KB as u64);
    }

    #[test]
    fn cambiato_durante() {
        let p = Prova::nuova();
        for nome in ["a", "b", "c"] {
            p.crea(nome, &vec![7; 5 << 19]);
        }
        let a = p.file.join("a");
        // Tre domande per le parziali, poi una per blocco: la quinta è fra i primi due blocchi di `a`.
        let d = domande(|n| {
            if n == 5 {
                let riscritto = fs::write(&a, vec![9; 5 << 19]);
                // Su Windows chi legge non lascia scrivere; la data invece può cambiare sempre.
                assert_eq!(riscritto.is_err(), cfg!(windows));
                cambia_data(&a, data() + Duration::from_secs(1));
            }
            true
        });
        let (g, finito, n) = p.gruppi_con(p.tutti(), &d);
        assert!(finito);
        assert_eq!(nomi(&g), [["b", "c"]]);
        assert_eq!(n, Contatori { cambiati: 1, ..Default::default() });
        assert!(!p.indice().conosce(&trovato(&a)));
    }

    /// Spariti prima o dopo l'impronta parziale: contati una volta sola, e gli altri si raggruppano.
    #[test]
    fn sparito() {
        for quando in [0, 3] {
            let p = Prova::nuova();
            for nome in ["a", "b", "c"] {
                p.crea(nome, &[7; DUECENTO_KB]);
            }
            let candidati = p.tutti();
            let togli = || fs::remove_file(p.file.join("a")).unwrap();
            if quando == 0 {
                togli();
            }
            let d = domande(|n| {
                if n == quando {
                    togli();
                }
                true
            });
            let (g, finito, n) = p.gruppi_con(candidati, &d);
            assert!(finito);
            assert_eq!(nomi(&g), [["b", "c"]], "{quando}");
            assert_eq!(n, Contatori { cambiati: 1, ..Default::default() });
        }
    }

    /// Con l'impronta nell'indice il file non si legge, ma si guarda che sia ancora lui.
    #[test]
    fn nell_indice_ma_sparito() {
        let p = Prova::nuova();
        for nome in ["a", "b", "c"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        p.gruppi();
        let candidati = p.tutti();
        fs::remove_file(p.file.join("a")).unwrap();
        cambia_data(&p.file.join("b"), data() + Duration::from_secs(1));
        let (g, _, n) = p.gruppi_con(candidati, &domande(|_| true));
        assert_eq!((g.len(), n), (0, Contatori { cambiati: 2, ..Default::default() }));
    }

    #[cfg(windows)]
    #[test]
    fn aperto_in_scrittura_da_altri() {
        let p = Prova::nuova();
        for nome in ["a", "b", "c"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        let _altri = fs::File::options().append(true).open(p.file.join("b")).unwrap();
        let (g, n) = p.gruppi();
        assert_eq!(nomi(&g), [["a", "c"]]);
        assert_eq!(n, Contatori { negati: 1, ..Default::default() });
    }

    #[test]
    fn secondo_giro_dall_indice() {
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        let quante = || {
            let d = domande(|_| true);
            let (g, ..) = p.gruppi_con(p.tutti(), &d);
            assert_eq!(g.len(), 1);
            d.0.get()
        };
        assert_eq!(quante(), 6, "due parziali, due blocchi e due sguardi");
        assert_eq!(quante(), 2, "niente da leggere");
        // Uno nuovo si confronta con quelli già noti, che non si rileggono interi.
        p.crea("c", &[7; DUECENTO_KB]);
        let d = domande(|_| true);
        let (g, ..) = p.gruppi_con(p.tutti(), &d);
        assert_eq!(nomi(&g), [["a", "b", "c"]]);
        assert_eq!(d.0.get(), 7, "tre parziali, un blocco e tre sguardi");
    }

    /// Chi è nell'indice non si rilegge, nemmeno in cima e in fondo: un'impronta finta lo fa vedere. Dei file
    /// piccoli vale anche se accanto ce n'è uno nuovo.
    #[test]
    fn noti_non_si_rileggono() {
        for (lungo, uno_nuovo) in [(DUECENTO_KB, false), (10, false), (10, true)] {
            let p = Prova::nuova();
            let mut i = p.indice();
            for (dove, nome) in ["a", "b"].into_iter().enumerate() {
                let t = p.crea(nome, &con(lungo, dove));
                i.aggiungi(&t, cambio(&t.percorso), [9; 32]).unwrap();
            }
            if uno_nuovo {
                p.crea("c", &con(lungo, 2));
            }
            assert_eq!(nomi(&p.gruppi().0), [["a", "b"]], "{lungo} {uno_nuovo}");
        }
    }

    /// `a` e `b` già noti, uguali in cima e in fondo ma diversi al centro; il nuovo è uguale a uno solo.
    #[test]
    fn nuovo_fra_noti_diversi_al_centro() {
        let p = Prova::nuova();
        p.crea("a", &con(DUECENTO_KB, 100 * 1024));
        p.crea("b", &con(DUECENTO_KB, 100 * 1024 + 1));
        assert_eq!(p.gruppi().0.len(), 0);
        assert!(p.tutti().iter().all(|t| p.indice().conosce(t)));
        p.crea("c", &con(DUECENTO_KB, 100 * 1024));
        assert_eq!(nomi(&p.gruppi().0), [["a", "c"]]);
    }

    /// Stessa dimensione e stessa data, ma un altro contenuto: l'indice non inganna.
    #[test]
    fn contenuto_cambiato_con_la_data_rimessa() {
        for lungo in [DUECENTO_KB, 10] {
            let p = Prova::nuova();
            for nome in ["a", "b", "c"] {
                p.crea(nome, &vec![7; lungo]);
            }
            assert_eq!(p.gruppi().0.len(), 1);
            let prima = trovato(&p.file.join("b"));
            scatta();
            let dopo = p.crea("b", &con(lungo, lungo / 2));
            assert_eq!((prima.byte, prima.modificato), (dopo.byte, dopo.modificato));
            // Tre per le parziali, forse un blocco, e due per riguardare `a` e `c`; la seconda volta non si legge.
            for domande_attese in [if lungo == 10 { 5 } else { 6 }, 3] {
                let d = domande(|_| true);
                let (g, _, n) = p.gruppi_con(p.tutti(), &d);
                assert_eq!((nomi(&g), n), (vec![vec!["a", "c"]], Contatori::default()));
                assert_eq!(d.0.get(), domande_attese, "si rilegge solo `b`, e una volta sola");
            }
        }
    }

    /// `a` è nell'indice e nessuno lo rilegge: mentre si legge `b` sparisce, o cambia e si rimette la data.
    #[test]
    fn sparito_o_cambiato_dopo_il_confronto() {
        for (resta, sparisce) in [(false, true), (true, true), (true, false)] {
            let p = Prova::nuova();
            let a = p.crea("a", &[7; DUECENTO_KB]);
            let Lettura::Fatta(impronta) = impronte::completa(&a, &domande(|_| true)) else { panic!() };
            p.indice().aggiungi(&a, cambio(&a.percorso), impronta).unwrap();
            p.crea("b", &[7; DUECENTO_KB]);
            if resta {
                p.crea("c", &[7; DUECENTO_KB]);
            }
            let parziali = p.tutti().len() as u32;
            let d = domande(|n| {
                if n == parziali + 1 && sparisce {
                    fs::remove_file(&a.percorso).unwrap();
                } else if n == parziali + 1 {
                    scatta();
                    p.crea("a", &con(DUECENTO_KB, 100 * 1024));
                }
                true
            });
            let (g, finito, n) = p.gruppi_con(p.tutti(), &d);
            assert!(finito);
            assert_eq!(nomi(&g), if resta { vec![vec!["b", "c"]] } else { vec![] });
            assert_eq!(n, Contatori { cambiati: 1, ..Default::default() });
        }
    }

    /// Tutti nell'indice, niente da leggere: ma dopo una pausa si riguarda lo stesso.
    #[test]
    fn sparito_durante_la_pausa() {
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        assert_eq!(p.gruppi().0.len(), 1);
        let (g, finito, n) = p.gruppi_con(p.tutti(), &in_pausa(2, || {
            fs::remove_file(p.file.join("a")).unwrap();
            true
        }));
        assert!(finito);
        assert_eq!((g.len(), n), (0, Contatori { cambiati: 1, ..Default::default() }));
        // Fermati mentre si è in pausa.
        assert!(!p.gruppi_con(vec![trovato(&p.file.join("b")), p.crea("a", &[7; DUECENTO_KB])], &in_pausa(1, || false)).1);
    }

    /// Fermati mentre si riguarda `a, b, c`: quel gruppo non esce, `x, y` che era già finito sì.
    #[test]
    fn fermato_mentre_si_riguarda() {
        for ultima in 12..=14 {
            let p = Prova::nuova();
            for (nome, lungo) in [("a", 1), ("b", 1), ("c", 1), ("x", 2), ("y", 2)] {
                p.crea(nome, &vec![7; lungo * DUECENTO_KB]);
            }
            // Per `x` e `y` due parziali, due blocchi e due sguardi; per gli altri tre di ognuno.
            let d = domande(|n| {
                if n > ultima {
                    // Chi non si riguarda più non si apre: se no `c` risulterebbe cambiato.
                    fs::remove_file(p.file.join("c")).unwrap();
                }
                n <= ultima
            });
            let (g, finito, n) = p.gruppi_con(p.tutti(), &d);
            assert_eq!((nomi(&g), finito, n), (vec![vec!["x", "y"]], false, Contatori::default()), "{ultima}");
            assert_eq!(d.0.get(), ultima + 1, "fermati subito");
            // Le letture già fatte restano nell'indice.
            assert!(p.indice().conosce(&trovato(&p.file.join("b"))));
        }
    }

    /// In pausa mentre si riguarda `c`: nessun file resta aperto, e `a`, già riguardato, si riguarda ancora.
    #[test]
    fn in_pausa_mentre_si_riguarda() {
        for riprende in [true, false] {
            let p = Prova::nuova();
            for nome in ["a", "b", "c"] {
                p.crea(nome, &[7; DUECENTO_KB]);
            }
            let pause = Cell::new(0);
            // Tre parziali, tre blocchi, `a`, `b`.
            let c = in_pausa(9, || {
                pause.set(pause.get() + 1);
                for nome in ["b", "c"] {
                    assert!(fs::File::options().append(true).open(p.file.join(nome)).is_ok(), "`{nome}` è rimasto aperto");
                }
                fs::remove_file(p.file.join("a")).unwrap();
                riprende
            });
            let (g, finito, n) = p.gruppi_con(p.tutti(), &c);
            assert_eq!((pause.get(), finito), (1, riprende));
            assert_eq!(nomi(&g), if riprende { vec![vec!["b", "c"]] } else { vec![] });
            assert_eq!(n, Contatori { cambiati: riprende.into(), ..Default::default() });
        }
    }

    /// Riscritto uguale durante la pausa: vale lo stato del file riletto, non quello di prima.
    #[test]
    fn riscritto_uguale_durante_la_pausa() {
        let p = Prova::nuova();
        let mut i = p.indice();
        for nome in ["a", "b"] {
            // Noto ma con un `ChangeTime` vecchio: si legge intero subito.
            i.aggiungi(&p.crea(nome, &[7; DUECENTO_KB]), Some(1), [9; 32]).unwrap();
        }
        let (g, _, n) = p.gruppi_con(p.tutti(), &in_pausa(2, || {
            scatta();
            p.crea("a", &[7; DUECENTO_KB]);
            true
        }));
        assert_eq!((nomi(&g), n), (vec![vec!["a", "b"]], Contatori::default()));
    }

    /// Un altro programma mette al posto della copia un collegamento fisico: spazio da liberare non ce n'è più.
    #[test]
    fn diventati_lo_stesso_file() {
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        // Dopo le due parziali, prima di leggere `a` intero.
        let (g, finito, n) = p.gruppi_con(p.tutti(), &in_pausa(3, || {
            fs::remove_file(p.file.join("b")).unwrap();
            fs::hard_link(p.file.join("a"), p.file.join("b")).unwrap();
            true
        }));
        assert!(finito);
        assert_eq!((g, n), (vec![], Contatori::default()));
    }

    /// Il primo nome non si riesce più a leggere: il file c'è ancora, con l'altro.
    #[test]
    fn si_prova_con_gli_altri_nomi() {
        // La seconda volta tutti sono nell'indice, ma con un `ChangeTime` vecchio.
        for nell_indice in [false, true] {
            let p = Prova::nuova();
            p.crea("a", &[7; DUECENTO_KB]);
            fs::hard_link(p.file.join("a"), p.file.join("a2")).unwrap();
            p.crea("b", &[7; DUECENTO_KB]);
            if nell_indice {
                let mut i = p.indice();
                for t in p.tutti() {
                    i.aggiungi(&t, Some(1), [9; 32]).unwrap();
                }
            }
            let d = domande(|n| {
                if n == if nell_indice { 2 } else { 4 } {
                    fs::rename(p.file.join("a"), p.dati.join("z")).unwrap();
                }
                true
            });
            let (g, finito, n) = p.gruppi_con(p.tutti(), &d);
            assert!(finito);
            assert_eq!(nomi(&g), [["a2", "b"]], "{nell_indice}");
            assert_eq!(n, Contatori { cambiati: 1, ..Default::default() });
        }
    }

    #[test]
    fn interrotto_conserva_le_impronte() {
        let p = Prova::nuova();
        for nome in ["a", "b", "c"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        // Un gruppo più pesante, già finito quando ci si ferma.
        for nome in ["x", "y"] {
            p.crea(nome, &[7; 2 * DUECENTO_KB]);
        }
        let (g, finito, n) = p.gruppi_con(p.tutti(), &domande(|n| n < 12));
        assert!(!finito);
        assert_eq!(nomi(&g), [["x", "y"]], "i gruppi già pronti escono");
        assert_eq!(n, Contatori::default(), "fermarsi non è un errore del file");
        let i = p.indice();
        assert_eq!(["a", "b", "c"].map(|nome| i.conosce(&trovato(&p.file.join(nome)))), [true, true, false]);
        // Anche fermandosi prima di cominciare.
        let (g, finito, _) = p.gruppi_con(p.tutti(), &domande(|_| false));
        assert_eq!((g.len(), finito), (0, false));
    }

    /// Un disco pieno costa tempo al giro dopo, non il risultato di questo.
    #[test]
    fn indice_che_non_si_scrive() {
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, &[7; DUECENTO_KB]);
        }
        let mut i = p.indice();
        i.rompi();
        assert!(i.aggiungi(&trovato(&p.file.join("a")), Some(1), [0; 32]).is_err());
        let mut i = p.indice();
        i.rompi();
        let (g, finito) = gruppi(p.tutti(), &mut i, &domande(|_| true), &mut Contatori::default(), &mut 0);
        assert!(finito);
        assert_eq!(nomi(&g), [["a", "b"]]);
    }

    #[test]
    fn vuoti_non_sono_doppioni() {
        let p = Prova::nuova();
        p.crea("a", b"");
        p.crea("b", b"");
        let d = domande(|_| panic!("non c'è niente da liberare"));
        assert_eq!(p.gruppi_con(p.tutti(), &d).0.len(), 0);
    }

    #[test]
    fn ordine_e_tetti() {
        let p = Prova::nuova();
        for lungo in 1..=501 {
            for nome in ["a", "b"] {
                p.crea(&format!("{lungo:03}{nome}"), &vec![7; lungo]);
            }
        }
        let (g, n) = p.gruppi();
        assert_eq!((g.len(), n), (501, Contatori::default()));
        let (g, fuori) = entro_i_tetti(g);
        assert_eq!((g.len(), fuori), (500, 2));
        assert!(g.iter().map(|g| g.byte_recuperabili).eq((2..=501).rev()));
        assert_eq!(nomi(&g[..1]), [["501a", "501b"]]);
    }

    fn finto(nome: &str, quanti: usize, byte_recuperabili: u64) -> Gruppo {
        let file = |i| VoceFile { percorso: format!("{nome}{i:03}"), byte: 1, modificato: 0, nuvola: Nuvola::No, impronta: None };
        Gruppo { file: (0..quanti).map(file).collect(), byte_recuperabili }
    }

    #[test]
    fn tetto_dei_file_e_conto_di_chi_resta_fuori() {
        let mut g: Vec<_> = (0..500).map(|i| finto(&format!("g{i:03}-"), 2, 10)).collect();
        g.push(finto("leggero", 7, 9));
        g.push(finto("pesante", 103, 11));
        let (dentro, fuori) = entro_i_tetti(g);
        assert_eq!(dentro.len(), 500);
        // Il pesante perde 3 file ma non il suo peso; restano fuori il leggero e l'ultimo di quelli da 10.
        assert!(dentro[0] == Gruppo { byte_recuperabili: 11, ..finto("pesante", 100, 0) });
        assert_eq!(fuori, 3 + 7 + 2);
        assert_eq!(dentro[499].file[0].percorso, "g498-000");
        assert_eq!(entro_i_tetti(vec![]), (vec![], 0));
        assert_eq!(entro_i_tetti(vec![finto("a", 100, 1)]).1, 0);
    }

    /// In esadecimale, e quella giusta comunque ci si arrivi: file piccoli, grandi, già nell'indice, o uno solo nuovo.
    #[test]
    fn gruppi_con_l_impronta() {
        // SHA-256 di «abc», da FIPS 180-2.
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let p = Prova::nuova();
        for nome in ["a", "b"] {
            p.crea(nome, b"abc");
            p.crea(&format!("grande {nome}"), &[7; DUECENTO_KB]);
        }
        let Lettura::Fatta(grande) = impronte::completa(&trovato(&p.file.join("grande a")), &domande(|_| true)) else { panic!() };
        let attese = |g: &[Gruppo]| {
            assert_eq!(g.len(), 2);
            for (g, attesa) in g.iter().zip([&esadecimale(&grande), ABC]) {
                assert!(g.file.iter().all(|f| f.impronta.as_deref() == Some(attesa)), "{:?}", g.file[0].impronta);
            }
        };
        attese(&p.gruppi().0);
        attese(&p.gruppi().0);
        p.crea("grande c", &[7; DUECENTO_KB]);
        p.crea("c", b"abc");
        attese(&p.gruppi().0);
    }

    /// Buttare man mano i gruppi più leggeri dà lo stesso esito, e in mezzo non se ne tengono più di quelli.
    #[test]
    fn raccogli_come_tutti_insieme() {
        // I più leggeri per primi: ognuno ne manda fuori uno già accettato.
        let tutti: Vec<Gruppo> = (0..3 * GRUPPI_IN_MEMORIA as u64).map(|n| finto(&format!("{n:04} "), 2 + n as usize % 3, n / 2)).collect();
        let (mut fatti, mut fuori) = (Vec::new(), 0);
        for g in tutti.clone() {
            raccogli(&mut fatti, g, &mut fuori);
            assert!(fatti.len() <= GRUPPI_IN_MEMORIA);
        }
        let (fatti, altri) = entro_i_tetti(fatti);
        assert!((fatti, fuori + altri) == entro_i_tetti(tutti));
    }

    /// Tagliare prima di copiare dà lo stesso esito che costruire tutto e poi applicare i tetti.
    #[test]
    fn tagliati_prima_come_dopo() {
        let p = Prova::nuova();
        // Dimensione, quanti, contenuto. I più leggeri restano fuori interi, tagliati o no.
        let mut specie: Vec<(usize, usize, u8)> = vec![(1, 105, 7), (2, 101, 7), (3, 2, 7), (4, 100, 7), (4, 103, 8), (900, 102, 7), (900, 2, 8), (DUECENTO_KB, 104, 7)];
        // Tutti dello stesso peso: decide il percorso.
        specie.extend((0..=255).map(|c| (700, 2, c)));
        specie.extend((0..=255).map(|c| (350, 3, c)));
        let mut interi = Vec::new();
        for (dove, (byte, quanti, contenuto)) in specie.into_iter().enumerate() {
            let file: Vec<Trovato> = (0..quanti).map(|n| p.crea(&format!("{:03} {n:03}", dove * 7 % 520), &vec![contenuto; byte])).collect();
            let Lettura::Fatta(impronta) = impronte::completa(&file[0], &domande(|_| true)) else { panic!() };
            interi.push(Gruppo { file: file.iter().map(|t| voce(t, Some(&impronta))).collect(), byte_recuperabili: (byte * (quanti - 1)) as u64 });
        }
        assert_eq!(interi.len(), 520);
        let atteso = entro_i_tetti(interi.clone());

        // La seconda volta senza rileggere.
        let mut i = p.indice();
        for _ in 0..2 {
            let (mut n, mut fuori) = (Contatori::default(), 0);
            let (g, finito) = gruppi(p.tutti(), &mut i, &domande(|_| true), &mut n, &mut fuori);
            assert!(finito && n == Contatori::default());
            assert!(g.iter().all(|g| g.file.len() <= FILE_PER_GRUPPO), "tagliati prima dei tetti");
            assert_eq!(fuori, 5 + 1 + 3 + 2 + 4);
            let (g, altri) = entro_i_tetti(g);
            assert!(g == atteso.0);
            assert_eq!(fuori + altri, atteso.1);
        }

        // Fermati a metà: contano solo i gruppi usciti.
        let (mut n, mut fuori) = (Contatori::default(), 0);
        let (g, finito) = gruppi(p.tutti(), &mut p.indice(), &domande(|n| n <= 150), &mut n, &mut fuori);
        assert!(!finito);
        interi.retain(|i| i.byte_recuperabili > 1 << 20);
        assert_eq!((g.len(), interi.len(), fuori), (1, 1, 4), "solo quello da 200 KB");
        let atteso = entro_i_tetti(interi);
        let (g, altri) = entro_i_tetti(g);
        assert!((g, fuori + altri) == atteso);
    }

    /// A parità di peso conta il percorso, non l'ordine d'arrivo.
    #[test]
    fn ordine_ripetibile() {
        let dritti: Vec<_> = (0..9).map(|i| finto(&format!("g{i}"), 2, i % 2)).collect();
        let rovesci = dritti.iter().rev().cloned().collect();
        let dritti = entro_i_tetti(dritti).0;
        assert!(dritti == entro_i_tetti(rovesci).0);
        assert_eq!(dritti[0].file[0].percorso, "g1000");
        // E così i file di un gruppo.
        let p = Prova::nuova();
        for nome in ["b", "a", "d", "c"] {
            p.crea(nome, b"x");
        }
        let visti = RefCell::new(p.tutti());
        for _ in 0..4 {
            visti.borrow_mut().rotate_left(1);
            let candidati = visti.borrow().iter().map(|t| trovato(&t.percorso)).collect();
            assert_eq!(nomi(&p.gruppi_con(candidati, &domande(|_| true)).0), [["a", "b", "c", "d"]]);
        }
    }

    #[test]
    fn secondi_unix() {
        let epoca = SystemTime::UNIX_EPOCH;
        assert_eq!(secondi(epoca + Duration::from_millis(1999)), 1);
        assert_eq!(secondi(epoca), 0);
        assert_eq!(secondi(epoca - Duration::from_millis(1500)), -2);
    }
}
