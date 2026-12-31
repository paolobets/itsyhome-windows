//! Il processo: legge un ordine da stdin, lo esegue, riferisce su stdout ed esce.
//!
//! In uscita: 0 = ordine finito, o stdin chiuso; 2 = ordine non valido; 1 = guasto interno, o nessuno legge più lo stdout.
//! Un file cominciato si finisce sempre: niente tempo massimo, perché uscire a metà lascerebbe il registro senza risposta.

use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use disco::motore::prossima;
use disco_protocollo::azioni::{ordine_da_riga, riga_da_evento_azione, EventoAzione, Motivo, Ordine};
use disco_protocollo::VERSIONE;

const FINITO: i32 = 0;
const GUASTO: i32 = 1;
const RIFIUTATO: i32 = 2;

/// Tutto ciò che si scrive su stderr per un errore interno: il messaggio di Rust può contenere un percorso.
const PANICO: &str = "azioni disco: errore interno";

/// Esegue un ordine e dà il codice d'uscita. Va chiamata una volta sola, dal thread principale di un processo che non fa
/// altro. Chi chiama esca subito dopo: chi legge lo stdin è ancora lì.
pub fn esegui(ingresso: impl BufRead + Send + 'static, uscita: impl Write) -> i32 {
    // Non `eprintln!`: se lo stderr è chiuso andrebbe in panico anche lui.
    std::panic::set_hook(Box::new(|_| drop(writeln!(io::stderr(), "{PANICO}"))));
    esegui_con(ingresso, uscita, lavoro)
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
    /// Lo stdin si è chiuso: isola non c'è più.
    chiuso: Arc<AtomicBool>,
    /// Non legge più nessuno.
    rotto: bool,
}

impl<'a> Canale<'a> {
    pub fn nuovo(dove: &'a mut dyn Write, chiuso: Arc<AtomicBool>) -> Self {
        Self { dove, chiuso, rotto: false }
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

    /// Dice che si comincia. `false` = non toccare il file.
    #[cfg(windows)]
    pub fn comincio(&mut self, indice: usize) -> bool {
        self.avanti() && self.scrivi(&EventoAzione::Comincio { indice: indice as u32 })
    }

    /// Rifiuta le voci da una in poi. `false` = non legge nessuno.
    pub fn rifiuta_da(&mut self, da: usize, quante: usize, motivo: Motivo) -> bool {
        (da..quante).all(|indice| self.scrivi(&EventoAzione::Rifiutato { indice: indice as u32, motivo, ora_in: None, impronta: None, byte: None }))
    }
}

/// `lavoro` esegue l'ordine e dice se è arrivato in fondo.
pub(crate) fn esegui_con(ingresso: impl BufRead + Send + 'static, mut uscita: impl Write, lavoro: impl FnOnce(&Ordine, &mut Canale<'_>) -> bool) -> i32 {
    let chiuso = Arc::new(AtomicBool::new(false));
    let mut canale = Canale::nuovo(&mut uscita, chiuso.clone());
    if !canale.scrivi(&EventoAzione::Pronto { versione: VERSIONE }) {
        return GUASTO;
    }
    let (manda, arrivi) = mpsc::channel();
    std::thread::spawn(move || ascolta(ingresso, &manda, &chiuso));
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

/// Manda l'ordine, `None` se non è valido, e poi aspetta che lo stdin si chiuda: un secondo ordine non si legge.
fn ascolta(mut ingresso: impl BufRead, manda: &mpsc::Sender<Option<Ordine>>, chiuso: &AtomicBool) {
    let _chiuso = Chiusura(chiuso);
    let mut riga = Vec::new();
    let Some(letta) = prossima(&mut ingresso, &mut riga) else { return };
    let ordine = letta.and_then(ordine_da_riga).ok();
    if manda.send(ordine).is_ok() {
        let _ = io::copy(&mut ingresso, &mut io::sink());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disco_protocollo::azioni::{evento_azione_da_riga, riga_da_ordine, DaRimettere};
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
        let codice = esegui_con(ingresso, &mut uscita, |o, c| c.rifiuta_da(0, quanti(o), Motivo::NonRiuscito));
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None };
        assert_eq!((codice, eventi(&uscita)), (0, vec![PRONTO, no(0), no(1), EventoAzione::Finito]));
    }

    #[cfg(not(windows))]
    #[test]
    fn altrove_ogni_ordine_non_riesce() {
        let (_aperto, ingresso) = aperto(&due_voci());
        let mut uscita = Vec::new();
        assert_eq!(esegui_con(ingresso, &mut uscita, lavoro), 0);
        let no = |indice| EventoAzione::Rifiutato { indice, motivo: Motivo::NonRiuscito, ora_in: None, impronta: None, byte: None };
        assert_eq!(eventi(&uscita), [PRONTO, no(0), no(1), EventoAzione::Finito]);
    }

    #[test]
    fn ordine_non_valido_non_fa_niente() {
        for (riga, atteso) in [("?\n", 2), ("{\"tipo\":\"finito\"}\n", 2), ("", 0), (due_voci().trim_end(), 0)] {
            let mut uscita = Vec::new();
            let codice = esegui_con(io::Cursor::new(riga.to_owned()), &mut uscita, |_, _| panic!("niente da fare"));
            assert_eq!((codice, eventi(&uscita)), (atteso, vec![PRONTO]), "{riga}");
        }
    }

    #[test]
    fn stdin_chiuso_si_vede() {
        let (manda, ingresso) = aperto(&due_voci());
        let mut uscita = Vec::new();
        let codice = esegui_con(ingresso, &mut uscita, move |_, c| {
            assert!(c.avanti());
            drop(manda);
            while c.avanti() {
                std::thread::yield_now();
            }
            false
        });
        assert_eq!((codice, eventi(&uscita)), (0, vec![PRONTO]), "senza `Finito`");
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
        assert_eq!(esegui_con(io::empty(), Rotto(0), |_, _| panic!("niente da fare")), 1);
        let (_aperto, ingresso) = aperto(&due_voci());
        let codice = esegui_con(ingresso, Rotto(1), |_, c| {
            assert!(c.avanti() && !c.scrivi(&EventoAzione::Comincio { indice: 0 }) && !c.avanti());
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
            assert_eq!(esegui_con(ingresso, io::sink(), |_, _| panic!(r"C:\segreto\nome.pdf")), 1);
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
