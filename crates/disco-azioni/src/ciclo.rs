//! Il processo: legge un ordine da stdin, lo esegue, riferisce su stdout ed esce.
//!
//! In uscita: 0 = ordine finito, stdin chiuso, o conferma scaduta (allora manca `Finito`); 2 = ordine non valido;
//! 1 = guasto interno, o nessuno legge più lo stdout.
//! Un file confermato si finisce sempre, senza un tempo massimo: uscire a metà lascerebbe il registro senza risposta. La
//! conferma invece si aspetta al più [`ATTESA`]: poi il file resta com'è, lo si dice e si esce senza passare al successivo.

use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
#[cfg(any(windows, test))]
use std::time::Instant;

use disco::motore::prossima;
use disco_protocollo::azioni::{ordine_da_riga, riga_da_evento_azione, risposta_da_riga, EventoAzione, Motivo, Ordine, Risposta};
use disco_protocollo::VERSIONE;

const FINITO: i32 = 0;
const GUASTO: i32 = 1;
const RIFIUTATO: i32 = 2;

/// Tutto ciò che si scrive su stderr per un errore interno: il messaggio di Rust può contenere un percorso.
const PANICO: &str = "azioni disco: errore interno";

/// Quanto si aspetta la conferma di un file, tenuto aperto: di norma arriva in pochi millisecondi. Se isola è viva ma non
/// risponde, il file non può restare bloccato.
const ATTESA: Duration = Duration::from_secs(60);

/// Esegue un ordine e dà il codice d'uscita. Va chiamata una volta sola, dal thread principale di un processo che non fa
/// altro. Chi chiama esca subito dopo: chi legge lo stdin è ancora lì.
pub fn esegui(ingresso: impl BufRead + Send + 'static, uscita: impl Write) -> i32 {
    // Non `eprintln!`: se lo stderr è chiuso andrebbe in panico anche lui.
    std::panic::set_hook(Box::new(|_| drop(writeln!(io::stderr(), "{PANICO}"))));
    esegui_con(ingresso, uscita, ATTESA, lavoro)
}

#[cfg(windows)]
fn lavoro(ordine: &Ordine, canale: &mut Canale<'_>) -> bool {
    crate::azioni::esegui(ordine, &crate::controlli::Ambiente::vero(), canale)
}

/// Fuori da Windows non si tocca niente.
#[cfg(not(windows))]
fn lavoro(ordine: &Ordine, canale: &mut Canale<'_>) -> bool {
    canale.avanti() && canale.rifiuta_da(0, quanti(ordine), Motivo::NonRiuscito)
}

/// Quante voci ha l'ordine.
#[cfg(any(test, not(windows)))]
fn quanti(ordine: &Ordine) -> usize {
    match ordine {
        Ordine::Cestina { lotto, .. } | Ordine::Sposta { lotto, .. } => lotto.file.len(),
        Ordine::Rimetti { voci, .. } => voci.len(),
    }
}

/// Lo stdout, e se si può cominciare un altro file.
pub(crate) struct Canale<'a> {
    dove: &'a mut dyn Write,
    /// Le conferme arrivate, dallo stdin.
    #[cfg_attr(not(windows), allow(dead_code))]
    conferme: mpsc::Receiver<u32>,
    /// Lo stdin si è chiuso: isola non c'è più.
    chiuso: Arc<AtomicBool>,
    /// Non legge più nessuno.
    rotto: bool,
    /// Il tempo massimo per una conferma.
    #[cfg_attr(not(windows), allow(dead_code))]
    attesa: Duration,
}

/// Com'è finita l'attesa di una conferma.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attesa {
    /// Il file si può toccare.
    Confermata,
    /// isola c'è, ma non ha risposto in tempo. Una conferma in ritardo non vale più.
    Scaduta,
    /// isola non c'è più, o non legge.
    Chiusa,
}

impl<'a> Canale<'a> {
    pub fn nuovo(dove: &'a mut dyn Write, chiuso: Arc<AtomicBool>, conferme: mpsc::Receiver<u32>, attesa: Duration) -> Self {
        Self { dove, conferme, chiuso, rotto: false, attesa }
    }

    /// Una riga intera, scritta in una volta e svuotata. `false` = non legge nessuno.
    pub fn scrivi(&mut self, e: &EventoAzione) -> bool {
        if !self.rotto {
            let mut riga = riga_da_evento_azione(e);
            riga.push('\n');
            self.rotto = self.dove.write_all(riga.as_bytes()).and_then(|()| self.dove.flush()).is_err();
        }
        !self.rotto
    }

    pub fn avanti(&self) -> bool {
        !self.rotto && !self.chiuso.load(Ordering::SeqCst)
    }

    /// Dice che si comincia e aspetta la conferma, al più `attesa`: isola la manda dopo averlo scritto nel registro. Il file si
    /// tocca solo con [`Attesa::Confermata`].
    #[cfg(any(windows, test))]
    pub fn comincio(&mut self, indice: usize, impronta: &str) -> Attesa {
        let indice = indice as u32;
        // Una arrivata prima di `Comincio` non dice niente del registro.
        while self.conferme.try_recv().is_ok() {}
        if !self.avanti() || !self.scrivi(&EventoAzione::Comincio { indice, impronta: Some(impronta.to_owned()) }) {
            return Attesa::Chiusa;
        }
        let fino = Instant::now() + self.attesa;
        loop {
            match self.conferme.recv_timeout(fino.saturating_duration_since(Instant::now())) {
                Ok(i) if i == indice => return Attesa::Confermata,
                // Quella di un'altra voce non allunga l'attesa.
                Ok(_) if Instant::now() < fino => {}
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => return Attesa::Scaduta,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Attesa::Chiusa,
            }
        }
    }

    /// Rifiuta le voci da una in poi. `false` = non legge nessuno.
    pub fn rifiuta_da(&mut self, da: usize, quante: usize, motivo: Motivo) -> bool {
        (da..quante).all(|indice| self.scrivi(&EventoAzione::Rifiutato { indice: indice as u32, motivo, ora_in: None, impronta: None, byte: None, perso: false }))
    }
}

/// `lavoro` esegue l'ordine e dice se è arrivato in fondo.
pub(crate) fn esegui_con(ingresso: impl BufRead + Send + 'static, mut uscita: impl Write, attesa: Duration, lavoro: impl FnOnce(&Ordine, &mut Canale<'_>) -> bool) -> i32 {
    let chiuso = Arc::new(AtomicBool::new(false));
    let (conferma, conferme) = mpsc::channel();
    let mut canale = Canale::nuovo(&mut uscita, chiuso.clone(), conferme, attesa);
    if !canale.scrivi(&EventoAzione::Pronto { versione: VERSIONE }) {
        return GUASTO;
    }
    let (manda, arrivi) = mpsc::channel();
    std::thread::spawn(move || ascolta(ingresso, &manda, &conferma, &chiuso));
    let ordine = match arrivi.recv() {
        Ok(Some(ordine)) => ordine,
        Ok(None) => return RIFIUTATO,
        // Chiuso prima di un ordine.
        Err(_) => return FINITO,
    };
    match catch_unwind(AssertUnwindSafe(|| lavoro(&ordine, &mut canale))) {
        Err(_) => return GUASTO,
        Ok(true) => _ = canale.scrivi(&EventoAzione::Finito),
        Ok(false) => {}
    }
    if canale.rotto { GUASTO } else { FINITO }
}

/// Alza la bandierina comunque finisca, anche con un panico.
struct Chiusura<'a>(&'a AtomicBool);

impl Drop for Chiusura<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Manda l'ordine, `None` se non è valido, e poi le conferme finché lo stdin non si chiude. Tutto il resto, anche un secondo
/// ordine, si ignora.
fn ascolta(mut ingresso: impl BufRead, manda: &mpsc::Sender<Option<Ordine>>, conferma: &mpsc::Sender<u32>, chiuso: &AtomicBool) {
    let _chiuso = Chiusura(chiuso);
    let mut riga = Vec::new();
    let Some(letta) = prossima(&mut ingresso, &mut riga) else { return };
    let ordine = letta.and_then(ordine_da_riga).ok();
    if manda.send(ordine).is_err() {
        return;
    }
    while let Some(letta) = prossima(&mut ingresso, &mut riga) {
        if let Ok(Risposta::Conferma { indice }) = letta.and_then(risposta_da_riga) {
            let _ = conferma.send(indice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disco_protocollo::azioni::{evento_azione_da_riga, riga_da_risposta, riga_da_ordine, Risposta, DaRimettere};
    use disco_protocollo::Richiesta;
    use std::io::{BufReader, Read};

    /// Uno stdin che resta aperto finché c'è chi manda.
    struct Aperto(mpsc::Receiver<Vec<u8>>, Vec<u8>);

    impl Read for Aperto {
        fn read(&mut self, dove: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                self.1 = self.0.recv().unwrap_or_default();
            }
            let n = self.1.len().min(dove.len());
            dove[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    fn aperto(testo: &str) -> (mpsc::Sender<Vec<u8>>, BufReader<Aperto>) {
        let (manda, arrivi) = mpsc::channel();
        manda.send(testo.as_bytes().to_vec()).unwrap();
        (manda, BufReader::new(Aperto(arrivi, Vec::new())))
    }

    fn due_voci() -> String {
        let voce = DaRimettere { ora_in: "segreto".into(), era_in: "segreto".into(), byte: 1, impronta: String::new(), nel_cestino: true };
        let perimetro = Richiesta { radici: vec![], escluse: vec![], dati: String::new(), minimo_byte: 0, cloud: vec![], parole_versione: vec![], ore_recente: 24, scaricati: vec![] };
        riga_da_ordine(&Ordine::Rimetti { voci: vec![voce; 2], perimetro }) + "\n"
    }

    fn eventi(uscita: &[u8]) -> Vec<EventoAzione> {
        std::str::from_utf8(uscita).unwrap().lines().map(|r| evento_azione_da_riga(r).unwrap()).collect()
    }

    const PRONTO: EventoAzione = EventoAzione::Pronto { versione: VERSIONE };

    #[test]
    fn un_ordine_poi_esce() {
        let (_aperto, ingresso) = aperto(&(due_voci() + &due_voci()));
        let mut uscita = Vec::new();
        let codice = esegui_con(ingresso, &mut uscita, ATTESA, |o, c| c.rifiuta_da(0, quanti(o), Motivo::NonRiuscito));
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None, perso: false };
        assert_eq!((codice, eventi(&uscita)), (0, vec![PRONTO, no(0), no(1), EventoAzione::Finito]));
    }

    #[cfg(not(windows))]
    #[test]
    fn altrove_ogni_ordine_non_riesce() {
        let (_aperto, ingresso) = aperto(&due_voci());
        let mut uscita = Vec::new();
        assert_eq!(esegui_con(ingresso, &mut uscita, ATTESA, lavoro), 0);
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None, perso: false };
        assert_eq!(eventi(&uscita), [PRONTO, no(0), no(1), EventoAzione::Finito]);
    }

    #[test]
    fn ordine_non_valido_non_fa_niente() {
        for (riga, atteso) in [("?\n", 2), ("{\"tipo\":\"finito\"}\n", 2), ("", 0), (due_voci().trim_end(), 0)] {
            let mut uscita = Vec::new();
            let codice = esegui_con(io::Cursor::new(riga.to_owned()), &mut uscita, ATTESA, |_, _| panic!("niente da fare"));
            assert_eq!((codice, eventi(&uscita)), (atteso, vec![PRONTO]), "{riga}");
        }
    }

    #[test]
    fn stdin_chiuso_si_vede() {
        let (manda, ingresso) = aperto(&due_voci());
        let mut uscita = Vec::new();
        let codice = esegui_con(ingresso, &mut uscita, ATTESA, move |_, c| {
            assert!(c.avanti());
            drop(manda);
            while c.avanti() {
                std::thread::yield_now();
            }
            false
        });
        assert_eq!((codice, eventi(&uscita)), (0, vec![PRONTO]), "senza `Finito`");
    }

    /// Chi risponde a `Comincio` con queste righe, e poi chiude lo stdin se non basta.
    struct Risponde {
        scritto: Vec<u8>,
        manda: Option<mpsc::Sender<Vec<u8>>>,
        righe: Vec<String>,
        chiude: bool,
    }

    impl Write for Risponde {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.scritto.extend_from_slice(b);
            if String::from_utf8_lossy(b).contains("comincio") {
                for r in &self.righe {
                    self.manda.as_ref().unwrap().send(format!("{r}\n").into_bytes()).unwrap();
                }
                if self.chiude {
                    self.manda = None;
                }
            }
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Si va avanti solo con la conferma di quella voce, arrivata dopo il suo `Comincio`.
    #[test]
    fn dopo_comincio_aspetta_la_conferma() {
        let si = |indice| riga_da_risposta(&Risposta::Conferma { indice });
        let rumore = || vec!["?".to_owned(), due_voci().trim_end().to_owned(), si(0), String::new()];
        let con = |altra: Vec<String>| rumore().into_iter().chain(altra).collect::<Vec<_>>();
        for (subito, righe, chiude, atteso) in [
            (String::new(), vec![si(1)], false, true),
            (String::new(), con(vec![si(1)]), false, true),
            // Chiuso subito dopo la conferma: la conferma vale.
            (String::new(), vec![si(1)], true, true),
            (String::new(), vec![], true, false),
            (String::new(), rumore(), true, false),
            // Data in anticipo non dice che il registro è scritto.
            (si(1) + "\n", vec![], true, false),
        ] {
            let (manda, ingresso) = aperto(&(due_voci() + &subito));
            let mut uscita = Risponde { scritto: vec![], manda: Some(manda), righe, chiude };
            let mut andato = None;
            let codice = esegui_con(ingresso, &mut uscita, ATTESA, |_, c| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                andato = Some(c.comincio(1, "f00d"));
                false
            });
            let comincio = EventoAzione::Comincio { indice: 1, impronta: Some("f00d".into()) };
            assert_eq!((codice, andato, eventi(&uscita.scritto)), (0, Some(if atteso { Attesa::Confermata } else { Attesa::Chiusa }), vec![PRONTO, comincio]), "{:?} {chiude}", uscita.righe);
        }
    }

    /// isola è viva, ma la conferma giusta non arriva: si smette da soli, e una in ritardo non conta.
    #[test]
    fn conferma_attesa_al_piu_un_tempo() {
        for righe in [vec![], vec![riga_da_risposta(&Risposta::Conferma { indice: 0 }); 3]] {
            let (manda, ingresso) = aperto(&due_voci());
            let mut uscita = Risponde { scritto: vec![], manda: Some(manda.clone()), righe, chiude: false };
            let da = Instant::now();
            // Se si aspettasse senza limite, la prova finirebbe così.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(5));
                let _ = manda.send(vec![]);
                drop(manda);
            });
            let mut andata = None;
            let codice = esegui_con(ingresso, &mut uscita, Duration::from_millis(100), |_, c| {
                andata = Some(c.comincio(1, "f00d"));
                false
            });
            assert_eq!((codice, andata), (0, Some(Attesa::Scaduta)));
            assert!((Duration::from_millis(100)..Duration::from_secs(4)).contains(&da.elapsed()));
        }
    }

    /// Scrive le prime righe, poi non legge più nessuno.
    struct Rotto(u32);

    impl Write for Rotto {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0 = self.0.checked_sub(1).ok_or(io::ErrorKind::BrokenPipe)?;
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn stdout_chiuso_si_ferma() {
        assert_eq!(esegui_con(io::empty(), Rotto(0), ATTESA, |_, _| panic!("niente da fare")), 1);
        let (_aperto, ingresso) = aperto(&due_voci());
        let codice = esegui_con(ingresso, Rotto(1), ATTESA, |_, c| {
            assert!(c.avanti() && !c.scrivi(&EventoAzione::Comincio { indice: 0, impronta: None }) && !c.avanti());
            false
        });
        assert_eq!(codice, 1);
    }

    /// In un processo a parte: ciò che un panico scrive vale per tutto il processo.
    #[test]
    fn panico_senza_percorsi() {
        const FIGLIO: &str = "AZIONI_PROVA_PANICO";
        struct Guasto;
        impl Read for Guasto {
            fn read(&mut self, _dove: &mut [u8]) -> io::Result<usize> {
                panic!(r"C:\segreto\nome.pdf")
            }
        }
        if std::env::var_os(FIGLIO).is_some() {
            assert_eq!(esegui(BufReader::new(Guasto), io::sink()), 0);
            let (_aperto, ingresso) = aperto(&due_voci());
            assert_eq!(esegui_con(ingresso, io::sink(), ATTESA, |_, _| panic!(r"C:\segreto\nome.pdf")), 1);
            return;
        }
        let esito = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "ciclo::tests::panico_senza_percorsi", "--nocapture"])
            .env(FIGLIO, "1")
            .output()
            .unwrap();
        let errori = String::from_utf8_lossy(&esito.stderr).into_owned();
        assert!(esito.status.success(), "{errori}");
        assert_eq!((errori.matches(PANICO).count(), errori.contains("segreto")), (2, false), "{errori}");
    }
}
