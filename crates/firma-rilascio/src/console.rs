//! La console: le righe per chi usa lo strumento, e la frase segreta letta senza mostrarla (D13).
//!
//! La frase si legge **solo da una console vera**: se l'ingresso è un tubo o un file si rifiuta, perché
//! allora la frase starebbe già scritta da qualche parte. Mai da argomenti o variabili d'ambiente.
//!
//! **La modalità della console si rimette sempre com'era**: alla fine, con un errore, con un panico (il
//! `Drop` di `Rimetti`), e con Ctrl+C o Ctrl+Interr, che chiudono il processo senza passare da lì
//! (`al_controllo`; se non si riesce a registrarlo, la frase non si chiede). Resta senza eco solo se il
//! processo è ucciso da fuori.
//!
//! Dalle pagine ufficiali, lette il 28/12/2026:
//! - `SetConsoleMode`: `ENABLE_ECHO_INPUT` vale solo con `ENABLE_LINE_INPUT`; con questo la lettura
//!   finisce all'Invio (https://learn.microsoft.com/en-us/windows/console/setconsolemode);
//! - `SetConsoleCtrlHandler`: i gestori si chiamano dall'ultimo registrato finché uno restituisce TRUE;
//!   se nessuno lo fa tocca a quello di serie, che chiama `ExitProcess`
//!   (https://learn.microsoft.com/en-us/windows/console/setconsolectrlhandler);
//! - `ReadConsole`: non riesce su un ingresso rediretto
//!   (https://learn.microsoft.com/en-us/windows/console/readconsole). Che cosa restituisca con Ctrl+C la
//!   pagina non lo dice: qui una riga senza Invio, anche vuota, vale «annullato».

use std::io::IsTerminal;
use zeroize::Zeroizing;

/// Con chi parla lo strumento: la console, o una finta nelle prove.
pub trait Console {
    /// Fa la domanda e legge una riga senza mostrarla.
    fn frase(&self, domanda: &str) -> Result<Zeroizing<String>, String>;
    /// Fa la domanda e legge una riga, che si vede. Solo da una console: niente deve poter confermare al
    /// posto di chi c'è davanti.
    fn conferma(&self, domanda: &str) -> Result<String, String>;
    /// Errore se la riga non si è potuta scrivere.
    fn dici(&self, riga: &str) -> Result<(), String>;
}

#[cfg(any(windows, test))]
const NON_CONSOLE: &str = "La frase segreta si scrive a mano in una finestra di terminale: qui l'ingresso è un file o un altro programma.";
#[cfg(any(windows, test))]
const ANNULLATO: &str = "Annullato.";
#[cfg(any(windows, test))]
const NON_LETTA: &str = "Non riesco a leggere dalla console.";
#[cfg(any(windows, test))]
const TROPPO_LUNGA: &str = "La frase segreta è troppo lunga.";
#[cfg(any(windows, test))]
const NON_TESTO: &str = "La frase segreta contiene un carattere che non è testo.";

const NON_SCRITTA: &str = "Non riesco a scrivere nel terminale.";

/// Il posto per una riga, fine riga compresa, in unità UTF-16.
#[cfg(any(windows, test))]
const MASSIMO: usize = 1024;

/// `ENABLE_PROCESSED_INPUT`, `ENABLE_LINE_INPUT`, `ENABLE_ECHO_INPUT`.
#[cfg(any(windows, test))]
const ELABORATA: u32 = 1;
#[cfg(any(windows, test))]
const A_RIGHE: u32 = 2;
#[cfg(any(windows, test))]
const ECO: u32 = 4;

/// L'ingresso della console, con le sue tre chiamate.
#[cfg(any(windows, test))]
trait Terminale {
    /// `None` se non è una console.
    fn modo(&self) -> Option<u32>;
    fn imposta(&self, modo: u32) -> bool;
    /// Quante unità ha scritto in `dove`; `None` se la lettura non riesce.
    fn leggi(&self, dove: &mut [u16]) -> Option<usize>;
    /// Da qui a `lascia`, Ctrl+C e Ctrl+Interr rimettono `modo` prima di chiudere il processo. `false` se
    /// non si può.
    fn sorveglia(&self, modo: u32) -> bool;
    fn lascia(&self);
}

/// Rimette la modalità di prima e lascia il gestore, comunque si esca.
#[cfg(any(windows, test))]
struct Rimetti<'a>(&'a dyn Terminale, u32);

#[cfg(any(windows, test))]
impl Drop for Rimetti<'_> {
    fn drop(&mut self) {
        self.0.imposta(self.1);
        self.0.lascia();
    }
}

/// Legge una riga senza mostrarla. `domanda` si fa a eco già spento.
#[cfg(any(windows, test))]
fn senza_eco(t: &dyn Terminale, domanda: &dyn Fn()) -> Result<Zeroizing<String>, String> {
    let prima = t.modo().ok_or(NON_CONSOLE)?;
    let muta = (prima & !ECO) | A_RIGHE | ELABORATA;
    // Prima il gestore: un Ctrl+C fra le due righe non deve lasciare l'eco spento.
    if !t.sorveglia(prima) {
        return Err(NON_LETTA.to_owned());
    }
    let _rimetti = Rimetti(t, prima);
    if !t.imposta(muta) || t.modo() != Some(muta) {
        return Err(NON_LETTA.to_owned());
    }
    domanda();
    let mut riga = Zeroizing::new(vec![0; MASSIMO]);
    let mut lunga = false;
    // Una riga più lunga del posto si legge fino in fondo e si butta: il resto finirebbe al terminale.
    let n = loop {
        let n = t.leggi(&mut riga).ok_or(NON_LETTA)?;
        if riga[..n].ends_with(&[u16::from(b'\n')]) {
            break n;
        }
        if n < riga.len() {
            return Err(ANNULLATO.to_owned());
        }
        lunga = true;
    };
    if lunga {
        return Err(TROPPO_LUNGA.to_owned());
    }
    let senza_fine = riga[..n - 1].strip_suffix(&[u16::from(b'\r')]).unwrap_or(&riga[..n - 1]);
    testo(senza_fine)
}

/// Da UTF-16. Il posto si prende tutto prima (un'unità sono al più 3 byte): crescendo, la stringa
/// lascerebbe nella memoria una copia di quello che c'era.
#[cfg(any(windows, test))]
fn testo(unita: &[u16]) -> Result<Zeroizing<String>, String> {
    let mut testo = Zeroizing::new(String::with_capacity(unita.len() * 3));
    for c in char::decode_utf16(unita.iter().copied()) {
        match c {
            Ok(c) if !c.is_control() => testo.push(c),
            _ => return Err(NON_TESTO.to_owned()),
        }
    }
    Ok(testo)
}

/// La console da cui è partito lo strumento.
pub struct ConsoleVera;

impl Console for ConsoleVera {
    #[cfg(windows)]
    fn frase(&self, domanda: &str) -> Result<Zeroizing<String>, String> {
        let ingresso = vera::Ingresso::dello_strumento();
        let letta = senza_eco(&ingresso, &|| drop(scrivi(&mut std::io::stderr(), &format!("{domanda} "))));
        if ingresso.modo().is_some() {
            // L'Invio non si è visto.
            let _ = scrivi(&mut std::io::stderr(), "\n");
        }
        letta
    }

    #[cfg(not(windows))]
    fn frase(&self, _domanda: &str) -> Result<Zeroizing<String>, String> {
        Err("isola-firma legge la frase segreta solo su Windows.".to_owned())
    }

    fn conferma(&self, domanda: &str) -> Result<String, String> {
        if !std::io::stdin().is_terminal() {
            return Err("La conferma si scrive a mano in una finestra di terminale.".to_owned());
        }
        scrivi(&mut std::io::stderr(), &format!("{domanda} ")).map_err(|_| NON_SCRITTA)?;
        let mut riga = String::new();
        std::io::stdin().read_line(&mut riga).map_err(|_| "Non riesco a leggere dalla console.")?;
        Ok(riga)
    }

    fn dici(&self, riga: &str) -> Result<(), String> {
        scrivi(&mut std::io::stdout(), &format!("{riga}\n")).map_err(|_| NON_SCRITTA.to_owned())
    }
}

/// `print!` andrebbe in panico se chi legge l'uscita se n'è andato.
fn scrivi(dove: &mut dyn std::io::Write, testo: &str) -> std::io::Result<()> {
    dove.write_all(testo.as_bytes()).and_then(|()| dove.flush())
}

#[cfg(windows)]
mod vera {
    use super::Terminale;
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use windows_sys::Win32::Foundation::{BOOL, FALSE, HANDLE, TRUE};
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, ReadConsoleW, SetConsoleCtrlHandler, SetConsoleMode, STD_INPUT_HANDLE,
    };

    pub struct Ingresso(pub HANDLE);

    impl Ingresso {
        pub fn dello_strumento() -> Ingresso {
            // SAFETY: nessun puntatore. Una maniglia che manca o non vale la rifiuta `GetConsoleMode`.
            Ingresso(unsafe { GetStdHandle(STD_INPUT_HANDLE) })
        }
    }

    impl Terminale for Ingresso {
        fn modo(&self) -> Option<u32> {
            let mut modo = 0;
            // SAFETY: `modo` è nostro; se la maniglia non è di una console la chiamata non riesce.
            (unsafe { GetConsoleMode(self.0, &mut modo) } != 0).then_some(modo)
        }

        fn imposta(&self, modo: u32) -> bool {
            // SAFETY: nessun puntatore.
            unsafe { SetConsoleMode(self.0, modo) != 0 }
        }

        fn leggi(&self, dove: &mut [u16]) -> Option<usize> {
            let mut letti = 0;
            // SAFETY: `dove` ha posto per `dove.len()` unità; il parametro di controllo può mancare.
            let riuscita = unsafe { ReadConsoleW(self.0, dove.as_mut_ptr().cast(), dove.len() as u32, &mut letti, std::ptr::null()) } != 0;
            riuscita.then_some((letti as usize).min(dove.len()))
        }

        fn sorveglia(&self, modo: u32) -> bool {
            INGRESSO.store(self.0, Ordering::SeqCst);
            MODO.store(modo, Ordering::SeqCst);
            // SAFETY: la funzione vive quanto il programma.
            unsafe { SetConsoleCtrlHandler(Some(al_controllo), TRUE) != 0 }
        }

        fn lascia(&self) {
            // SAFETY: come sopra.
            unsafe { SetConsoleCtrlHandler(Some(al_controllo), FALSE) };
        }
    }

    /// Che cosa rimettere se il processo si chiude da un'altra parte.
    static INGRESSO: AtomicIsize = AtomicIsize::new(0);
    static MODO: AtomicU32 = AtomicU32::new(0);

    /// Rimette la modalità e lascia fare al gestore di serie, che chiude il processo.
    unsafe extern "system" fn al_controllo(_segnale: u32) -> BOOL {
        // SAFETY: nessun puntatore, solo due valori. Il gestore si registra dopo averli scritti; se nel
        // frattempo la maniglia non valesse più la chiamata direbbe solo di no.
        SetConsoleMode(INGRESSO.load(Ordering::SeqCst), MODO.load(Ordering::SeqCst));
        FALSE
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    /// Una console finta: dà le frasi in ordine e ricorda ciò che le si dice.
    #[derive(Default)]
    pub struct ConsoleFinta {
        pub frasi: RefCell<VecDeque<String>>,
        /// Quello che si scrive alla conferma, e le domande fatte.
        pub conferma: String,
        pub conferme: RefCell<Vec<String>>,
        pub domande: RefCell<Vec<String>>,
        pub righe: RefCell<Vec<String>>,
        /// Dopo queste righe l'uscita è chiusa.
        pub chiusa_dopo: Option<usize>,
    }

    impl ConsoleFinta {
        pub fn con(frasi: &[&str]) -> ConsoleFinta {
            ConsoleFinta { frasi: RefCell::new(frasi.iter().map(|f| (*f).to_owned()).collect()), ..ConsoleFinta::default() }
        }

        pub fn detto(&self) -> String {
            self.righe.borrow().join("\n")
        }
    }

    impl Console for ConsoleFinta {
        fn frase(&self, domanda: &str) -> Result<Zeroizing<String>, String> {
            self.domande.borrow_mut().push(domanda.to_owned());
            self.frasi.borrow_mut().pop_front().map(Zeroizing::new).ok_or_else(|| ANNULLATO.to_owned())
        }

        fn conferma(&self, domanda: &str) -> Result<String, String> {
            self.conferme.borrow_mut().push(domanda.to_owned());
            Ok(format!("{}\r\n", self.conferma))
        }

        fn dici(&self, riga: &str) -> Result<(), String> {
            if self.chiusa_dopo.is_some_and(|n| self.righe.borrow().len() >= n) {
                return Err(NON_SCRITTA.to_owned());
            }
            self.righe.borrow_mut().push(riga.to_owned());
            Ok(())
        }
    }

    /// Un terminale finto: dà `pezzi` uno per lettura e tiene conto della modalità.
    struct Finto {
        modo: Cell<Option<u32>>,
        /// Se `imposta` cambia davvero la modalità.
        si_imposta: bool,
        pezzi: RefCell<VecDeque<Vec<u16>>>,
        /// La modalità a ogni lettura.
        letture: RefCell<Vec<u32>>,
        crolla: bool,
        /// Se il gestore di Ctrl+C si registra, e quante volte è registrato adesso.
        si_sorveglia: bool,
        sorvegliato: Cell<i32>,
    }

    /// Le modalità di una console di Windows appena aperta, più una che non ci riguarda.
    const PRIMA: u32 = 0x1F7;

    impl Finto {
        fn con(pezzi: &[&str]) -> Finto {
            let pezzi = pezzi.iter().map(|p| p.encode_utf16().collect()).collect();
            Finto { modo: Cell::new(Some(PRIMA)), si_imposta: true, pezzi: RefCell::new(pezzi), letture: RefCell::default(), crolla: false, si_sorveglia: true, sorvegliato: Cell::new(0) }
        }

        fn leggi_frase(&self) -> Result<String, String> {
            senza_eco(self, &|| ()).map(|f| f.to_string())
        }
    }

    impl Terminale for Finto {
        fn modo(&self) -> Option<u32> {
            self.modo.get()
        }

        fn imposta(&self, modo: u32) -> bool {
            if self.si_imposta {
                self.modo.set(Some(modo));
            }
            self.si_imposta
        }

        fn leggi(&self, dove: &mut [u16]) -> Option<usize> {
            self.letture.borrow_mut().push(self.modo.get().unwrap());
            assert!(!self.crolla, "crollo di prova");
            let pezzo = self.pezzi.borrow_mut().pop_front()?;
            assert_eq!(self.sorvegliato.get(), 1, "letta senza il gestore di Ctrl+C");
            dove[..pezzo.len()].copy_from_slice(&pezzo);
            Some(pezzo.len())
        }

        fn sorveglia(&self, modo: u32) -> bool {
            assert_eq!(modo, self.modo.get().unwrap(), "con Ctrl+C tornerebbe un'altra modalità");
            self.sorvegliato.set(self.sorvegliato.get() + i32::from(self.si_sorveglia));
            self.si_sorveglia
        }

        fn lascia(&self) {
            self.sorvegliato.set(self.sorvegliato.get() - 1);
        }
    }

    /// Senza il gestore, con Ctrl+C l'eco resterebbe spento: allora non si chiede niente.
    #[test]
    fn senza_gestore_non_si_chiede() {
        let t = Finto { si_sorveglia: false, ..Finto::con(&["una frase\r\n"]) };
        let chiesto = Cell::new(false);
        assert_eq!(senza_eco(&t, &|| chiesto.set(true)).map(|f| f.to_string()), Err(NON_LETTA.to_owned()));
        assert!(t.letture.borrow().is_empty() && !chiesto.get());
        assert_eq!((t.modo.get(), t.sorvegliato.get()), (Some(PRIMA), 0));
    }

    #[test]
    fn uscita_chiusa() {
        struct Chiusa;
        impl std::io::Write for Chiusa {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(scrivi(&mut Chiusa, "x").is_err());
        assert!(scrivi(&mut Vec::new(), "x").is_ok());
    }

    #[test]
    fn frase_letta_senza_eco() {
        let t = Finto::con(&["perché no? 🐎\r\n"]);
        let domanda = Cell::new(None);
        let letta = senza_eco(&t, &|| domanda.set(t.modo())).unwrap();
        assert_eq!(*letta, "perché no? 🐎");
        assert_eq!(*t.letture.borrow(), [PRIMA & !ECO], "letta con l'eco acceso");
        assert_eq!(domanda.get(), Some(PRIMA & !ECO), "domanda fatta con l'eco acceso");
        assert_eq!((t.modo.get(), t.sorvegliato.get()), (Some(PRIMA), 0));
        // Una console lasciata da altri a caratteri singoli: la riga serve, e poi torna com'era.
        let t = Finto::con(&["x\r\n"]);
        t.modo.set(Some(ECO));
        assert_eq!(t.leggi_frase().unwrap(), "x");
        assert_eq!((t.letture.borrow()[0], t.modo.get()), (ELABORATA | A_RIGHE, Some(ECO)));
    }

    #[test]
    fn da_un_tubo_si_rifiuta() {
        let t = Finto::con(&["una frase dentro un tubo\r\n"]);
        t.modo.set(None);
        assert_eq!(t.leggi_frase(), Err(NON_CONSOLE.to_owned()));
        assert!(t.letture.borrow().is_empty(), "ha letto lo stesso");
    }

    /// Se l'eco non si spegne non si chiede niente.
    #[test]
    fn eco_che_non_si_spegne() {
        let t = Finto { si_imposta: false, ..Finto::con(&["una frase\r\n"]) };
        let chiesto = Cell::new(false);
        assert_eq!(senza_eco(&t, &|| chiesto.set(true)).map(|f| f.to_string()), Err(NON_LETTA.to_owned()));
        assert!(t.letture.borrow().is_empty() && !chiesto.get());
    }

    #[test]
    fn modalita_rimessa_in_ogni_uscita() {
        let tutto = "a".repeat(MASSIMO);
        for (pezzi, errore) in [
            (vec![], NON_LETTA),
            (vec![""], ANNULLATO),
            (vec!["a metà"], ANNULLATO),
            (vec!["con\u{1b}[A freccia\r\n"], NON_TESTO),
            (vec!["\u{3}\r\n"], NON_TESTO),
            (vec![&tutto, &tutto, "fine\r\n"], TROPPO_LUNGA),
            (vec![&tutto], NON_LETTA),
        ] {
            let t = Finto::con(&pezzi);
            assert_eq!(t.leggi_frase(), Err(errore.to_owned()), "{}", pezzi.len());
            assert_eq!((t.modo.get(), t.sorvegliato.get()), (Some(PRIMA), 0), "{errore}");
            assert!(t.pezzi.borrow().is_empty(), "il resto della riga finirebbe al terminale: {errore}");
        }
        let t = Finto::con(&[]);
        t.pezzi.borrow_mut().push_back(vec![0xD800, 13, 10]);
        assert_eq!(t.leggi_frase(), Err(NON_TESTO.to_owned()));
        // Un panico durante la lettura.
        let t = Finto { crolla: true, ..Finto::con(&["x"]) };
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.leggi_frase())).is_err());
        assert_eq!((t.letture.borrow()[0], t.modo.get(), t.sorvegliato.get()), (PRIMA & !ECO, Some(PRIMA), 0));
    }

    /// Le chiamate vere, su un file: non è una console, e non se ne legge un byte.
    #[cfg(windows)]
    #[test]
    fn un_file_non_e_una_console() {
        use std::io::{Seek, SeekFrom, Write};
        use std::os::windows::io::AsRawHandle;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&"una frase in un file\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        let t = vera::Ingresso(file.as_raw_handle() as _);
        assert_eq!(senza_eco(&t, &|| panic!("chiede")).map(|f| f.to_string()), Err(NON_CONSOLE.to_owned()));
        assert_eq!(file.stream_position().unwrap(), 0);
    }
}
