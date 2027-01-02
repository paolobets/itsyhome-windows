//! Le prove degli ordini interi, con la shell e il Cestino finti, in cartelle temporanee.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::{self, File, FileTimes};
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use disco::doppioni::secondi;
use disco::impronte::{completa, esadecimale, Lettura};
use disco::perimetro::risolto;
use disco::scorri::{Attributi, AttributiVeri, OneDrive, Trovato};
use disco::sistema::{self, Reparse};
use disco_protocollo::azioni::{
    evento_azione_da_riga, ricevuta_da_riga, riga_da_incarico, riga_da_risposta, DaRimettere, EventoAzione, GenereLotto, Incarico, Lotto, Motivo, Ordine, Prova,
    Risposta as Conferma, RICEVUTA,
};
use disco_protocollo::{Nuvola, Richiesta, VERSIONE};

use crate::ciclo::{da_solo, fino_all_uscita, Canale};
use crate::cestino::{riguarda, ATTESA_SHELL};
use crate::controlli::{apri, dove_sta, prendi_provato, riapri, volume_del, Ambiente, Presa, Sempre};
use crate::luogo::{altre_appdata, Luoghi};
use crate::shell::{vieta, Atteso, Esito, Fallita, Mossa, Risposta, Shell, ShellVera, CODICE};
use crate::sposta::rinomina;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Storage::FileSystem::{ReplaceFileW, DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows::Win32::UI::Shell::TSF_DELETE_RECYCLE_IF_POSSIBLE;
use windows_core::HSTRING;

type Uso = Box<dyn Fn(&Path, &Path, &Atteso) -> Esito>;

/// Ciò che succede mentre si aspetta la shell, e che cosa si sente.
type Passo = Box<dyn FnOnce() -> Result<Esito, RecvTimeoutError>>;

/// Una shell che risponde quando vuole, o mai: un passo per ogni volta che la si aspetta. Il tempo non passa davvero: una
/// scadenza è un passo che dice `Timeout`. Finiti i passi non dice più niente.
struct Copione {
    passi: RefCell<VecDeque<Passo>>,
    attese: Rc<RefCell<Vec<Duration>>>,
}

impl Risposta for Copione {
    fn entro(&self, quanto: Duration) -> Result<Esito, RecvTimeoutError> {
        self.attese.borrow_mut().push(quanto);
        assert!(self.attese.borrow().len() < 1000, "si aspetterebbe per sempre");
        let passo = self.passi.borrow_mut().pop_front();
        passo.map_or(Err(RecvTimeoutError::Timeout), |p| p())
    }
}

/// Ha risposto subito.
fn pronta(esito: Esito) -> Box<dyn Risposta> {
    let (manda, risposta) = mpsc::channel();
    manda.send(esito).unwrap();
    Box::new(risposta)
}

/// Non risponde ancora.
fn zitta() -> Passo {
    Box::new(|| Err(RecvTimeoutError::Timeout))
}

/// Il copione per un file, dato lui e la cartella del Cestino finto.
type Scrive = Box<dyn Fn(&Path, &Path) -> Vec<Passo>>;

/// La shell che segue un copione per ogni file.
struct Lenta {
    cestino: PathBuf,
    passi: Scrive,
    chiamate: Rc<Cell<u32>>,
    attese: Rc<RefCell<Vec<Duration>>>,
}

impl Shell for Lenta {
    fn cestina(&self, p: &Path, _: &Atteso) -> Box<dyn Risposta> {
        self.chiamate.set(self.chiamate.get() + 1);
        Box::new(Copione { passi: RefCell::new((self.passi)(p, &self.cestino).into()), attese: self.attese.clone() })
    }
    fn rimetti(&self, _: &Path, _: &Path, _: &Atteso) -> Esito {
        panic!("non si rimette niente")
    }
}

/// La shell finta: `cestina` riceve il file e la cartella del Cestino finto, `rimetti` da dove e verso dove.
struct Finta {
    cestino: PathBuf,
    cestina: Uso,
    rimetti: Uso,
    chiamate: Rc<Cell<u32>>,
}

impl Shell for Finta {
    fn cestina(&self, p: &Path, atteso: &Atteso) -> Box<dyn Risposta> {
        self.chiamate.set(self.chiamate.get() + 1);
        pronta((self.cestina)(p, &self.cestino, atteso))
    }
    fn rimetti(&self, da: &Path, a: &Path, atteso: &Atteso) -> Esito {
        self.chiamate.set(self.chiamate.get() + 1);
        (self.rimetti)(da, a, atteso)
    }
}

/// Lo stesso veto della shell vera, su ciò che c'è adesso. Il Cestino no: qui quello vero non si guarda.
fn veto(mossa: Mossa, p: &Path, atteso: &Atteso) -> Result<(), Fallita> {
    veto_col(&|_, _| Ok(()), mossa, p, atteso)
}

fn veto_col(posto: &dyn Fn(&Path, u64) -> Result<(), Motivo>, mossa: Mossa, p: &Path, atteso: &Atteso) -> Result<(), Fallita> {
    let flag = if mossa == Mossa::Cestina { TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 } else { 0 };
    vieta((mossa, mossa), flag, (p, atteso), (Some(p), Atteso::adesso(p)), posto).map_err(|motivo| Fallita { motivo, veto: true })
}

fn nel_cestino_finto(p: &Path, cestino: &Path) -> Result<PathBuf, Motivo> {
    let dove = cestino.join(format!("$R{}", p.file_name().unwrap().to_str().unwrap()));
    fs::rename(p, &dove).map_err(|_| Motivo::InUso)?;
    Ok(dove)
}

/// Attributi finti per nome: una cartella `cloud-finto` è sincronizzata, di `chissa` non si sa.
struct PerNome;

impl Attributi for PerNome {
    fn attributi(&self, m: &fs::Metadata) -> u32 {
        AttributiVeri.attributi(m)
    }
    fn reparse(&self, p: &Path) -> io::Result<Reparse> {
        AttributiVeri.reparse(p)
    }
    fn sincronizzata(&self, cartella: &Path) -> io::Result<bool> {
        if ha(cartella, "chissa") { Err(io::ErrorKind::Other.into()) } else { Ok(ha(cartella, "cloud-finto")) }
    }
}

fn ha(p: &Path, nome: &str) -> bool {
    p.iter().any(|c| c == nome)
}

/// Che cosa succede fra un `Comincio` e la sua conferma, che poi arriva se è `true`.
type Intanto = Box<dyn FnMut(u32) -> bool>;

/// Lo stdout, e isola che risponde a ogni `Comincio`.
#[derive(Clone, Default)]
struct Uscita(Rc<RefCell<Vec<u8>>>, Rc<RefCell<Option<Intanto>>>, Rc<RefCell<Option<mpsc::Sender<u32>>>>);

impl Write for Uscita {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        if let Ok(EventoAzione::Comincio { indice, .. }) = evento_azione_da_riga(std::str::from_utf8(b).unwrap()) {
            if self.1.borrow_mut().as_mut().is_none_or(|intanto| intanto(indice)) {
                self.2.borrow().as_ref().unwrap().send(indice).unwrap();
            } else {
                // Lo stdin si chiude.
                self.2.take();
            }
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Uscita {
    fn come_sono(&self) -> Vec<EventoAzione> {
        String::from_utf8(self.0.borrow().clone()).unwrap().lines().map(|r| evento_azione_da_riga(r).unwrap()).collect()
    }

    /// L'impronta dei `Comincio` la guarda una prova sola.
    fn eventi(&self) -> Vec<EventoAzione> {
        self.come_sono().into_iter().map(|e| if let EventoAzione::Comincio { indice, .. } = e { comincio(indice) } else { e }).collect()
    }
}

/// Una cartella temporanea con dentro `documenti` (la radice) e `cestino-finto`, e un sistema che non vede altro.
struct Banco {
    _t: tempfile::TempDir,
    base: PathBuf,
    a: Ambiente,
    uscita: Uscita,
    chiuso: Arc<AtomicBool>,
    /// Quanto si aspetta una conferma.
    attesa: Duration,
    chiamate: Rc<Cell<u32>>,
    /// Ciò che è finito nella ricevuta.
    ricevuta: Rc<RefCell<Vec<EventoAzione>>>,
    /// I file ripresi dopo una scadenza: il processo vero li tiene fino all'uscita.
    tenuti: Rc<RefCell<Vec<File>>>,
    /// Quanto si è aspettata ogni volta la shell lenta.
    attese: Rc<RefCell<Vec<Duration>>>,
}

impl Drop for Banco {
    fn drop(&mut self) {
        // Aperti impedirebbero di togliere la cartella.
        self.tenuti.take();
    }
}

const TRE_GIORNI: Duration = Duration::from_secs(3 * 24 * 60 * 60);

impl Banco {
    fn nuovo() -> Self {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        for c in ["documenti", "cestino-finto"] {
            fs::create_dir(base.join(c)).unwrap();
        }
        let dentro = base.clone();
        let tenuti: Rc<RefCell<Vec<File>>> = Rc::default();
        let mano = tenuti.clone();
        let a = Ambiente {
            luoghi: Luoghi {
                // La cartella temporanea sta in `AppData`.
                sistema: Ok(vec![]),
                fissa: sistema::unita_fissa,
                risolvi: sistema::percorso_risolto,
                // Fuori dalla cartella temporanea non si guarda.
                esiste: Box::new(move |p| if p.starts_with(&dentro) { sistema::esiste(p) } else { Ok(dentro.starts_with(p)) }),
                file_system: sistema::file_system,
                attributi: Box::new(PerNome),
                onedrive: OneDrive::default,
                volume_di_lettera: |p| !ha(p, "montato"),
                nel_cestino: |c| c.iter().any(|n| n == "cestino-finto"),
            },
            nell_elenco: Box::new(|p| fs::symlink_metadata(p).map(|m| AttributiVeri.attributi(&m))),
            adesso: SystemTime::now,
            volume: Box::new(|f| if ha(&dove_sta(f)?, "altro-disco") { Some(7) } else { volume_del(f) }),
            posto: Box::new(|_, _| Ok(())),
            shell: Box::new(ShellVera::nuova()),
            attesa_shell: ATTESA_SHELL,
            tieni: Box::new(move |f| mano.borrow_mut().push(f)),
        };
        let mut b = Self { _t: t, base, a, uscita: Uscita::default(), chiuso: Arc::default(), attesa: Duration::from_secs(60), chiamate: Rc::default(), ricevuta: Rc::default(), tenuti, attese: Rc::default() };
        b.shell(
            Box::new(|p, c, atteso| {
                veto(Mossa::Cestina, p, atteso)?;
                Ok(nel_cestino_finto(p, c)?)
            }),
            Box::new(|da, a, atteso| {
                veto(Mossa::Rimetti, da, atteso)?;
                assert!(!a.exists());
                fs::rename(da, a).map(|()| a.into()).map_err(|_| Motivo::InUso.into())
            }),
        );
        b
    }

    /// La shell vera non resta mai in un banco.
    fn shell(&mut self, cestina: Uso, rimetti: Uso) {
        self.a.shell = Box::new(Finta { cestino: self.base.join("cestino-finto"), cestina, rimetti, chiamate: self.chiamate.clone() });
    }

    fn cestina_cosi(&mut self, cestina: impl Fn(&Path, &Path) -> Result<PathBuf, Motivo> + 'static) {
        self.shell(Box::new(move |p, c, _| Ok(cestina(p, c)?)), Box::new(|_, _, _| panic!("non si rimette niente")));
    }

    /// Qui il primo passo è già la scadenza.
    fn lenta(&mut self, passi: impl Fn(&Path, &Path) -> Vec<Passo> + 'static) {
        self.a.attesa_shell = Duration::from_millis(200);
        self.a.shell = Box::new(Lenta { cestino: self.base.join("cestino-finto"), passi: Box::new(passi), chiamate: self.chiamate.clone(), attese: self.attese.clone() });
    }

    /// La stessa shell, ma la scadenza è quella vera: ciò che succede nei primi passi succede molto prima.
    fn lenta_davvero(&mut self, passi: impl Fn(&Path, &Path) -> Vec<Passo> + 'static) {
        self.lenta(passi);
        self.a.attesa_shell = ATTESA_SHELL;
    }

    /// Quanto si sarebbe aspettata la shell in tutto.
    fn aspettato(&self) -> Duration {
        self.attese.borrow().iter().sum()
    }

    /// Qualcuno tocca il file quando i controlli sono finiti e la shell sta per cominciare.
    fn prima_della_shell(&mut self, tocca: impl Fn(&Path) + 'static) {
        self.shell(
            Box::new(move |p, c, atteso| {
                tocca(p);
                veto(Mossa::Cestina, p, atteso)?;
                Ok(nel_cestino_finto(p, c)?)
            }),
            Box::new(|_, _, _| panic!("non si rimette niente")),
        );
    }

    /// Un file di tre giorni fa, con una data che non sta in secondi interi.
    fn file(&self, dove: &str, contenuto: &str) -> PathBuf {
        let p = self.base.join(dove);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, contenuto).unwrap();
        invecchia(&p, SystemTime::now() - TRE_GIORNI + Duration::from_nanos(123_456_700));
        p
    }

    fn doc(&self, nome: &str, contenuto: &str) -> PathBuf {
        self.file(&format!("documenti/{nome}").replace('/', "\\"), contenuto)
    }

    fn richiesta(&self) -> Richiesta {
        Richiesta {
            radici: vec![testo(&self.base.join("documenti"))],
            escluse: vec![],
            dati: String::new(),
            minimo_byte: 0,
            cloud: vec![],
            parole_versione: vec![],
            ore_recente: 1,
            scaricati: vec![],
        }
    }

    fn lotto(&self, file: &[&PathBuf], resta: Option<&PathBuf>) -> Lotto {
        Lotto { file: file.iter().map(|p| prova(p)).collect(), resta: resta.map(|p| prova(p)), perimetro: self.richiesta() }
    }

    fn installer(&self, file: &[&PathBuf]) -> Ordine {
        Ordine::Cestina { genere: GenereLotto::Installer, lotto: self.lotto(file, None) }
    }

    fn doppioni(&self, file: &[&PathBuf], resta: &PathBuf) -> Ordine {
        Ordine::Cestina { genere: GenereLotto::Doppioni, lotto: self.lotto(file, Some(resta)) }
    }

    fn sposta(&self, file: &[&PathBuf], dove: &str) -> Ordine {
        Ordine::Sposta { lotto: self.lotto(file, None), dove: testo(&self.base.join(dove)) }
    }

    /// Esegue e dà gli eventi di questo ordine, e se è finito.
    fn esegui(&self, o: &Ordine) -> (Vec<EventoAzione>, bool) {
        self.esegui_su(o, &mut self.uscita.clone())
    }

    fn esegui_su(&self, o: &Ordine, uscita: &mut dyn Write) -> (Vec<EventoAzione>, bool) {
        let finito = self.col_canale(uscita, |canale| crate::azioni::esegui(o, &self.a, canale));
        (self.uscita.eventi(), finito)
    }

    fn col_canale<T>(&self, uscita: &mut dyn Write, fai: impl FnOnce(&mut Canale<'_>) -> T) -> T {
        self.uscita.0.borrow_mut().clear();
        let (manda, conferme) = mpsc::channel();
        self.uscita.2.replace(Some(manda));
        let mut canale = Canale::nuovo(uscita, self.chiuso.clone(), conferme, self.attesa);
        self.ricevuta.borrow_mut().clear();
        let ricevuta = self.ricevuta.clone();
        canale.annota(move |e| ricevuta.borrow_mut().push(e.clone()));
        fai(&mut canale)
    }

    /// Fa qualcosa fra un `Comincio` e la conferma, che non arriva se dà `false`.
    fn intanto(&self, fai: impl FnMut(u32) -> bool + 'static) {
        self.uscita.1.replace(Some(Box::new(fai)));
    }

    /// Gli eventi di un ordine finito.
    fn fai(&self, o: &Ordine) -> Vec<EventoAzione> {
        let (eventi, finito) = self.esegui(o);
        assert!(finito);
        eventi
    }

    /// Un ordine da una voce che si rifiuta prima di toccare il file, senza chiamare la shell.
    #[track_caller]
    fn rifiuta(&self, o: &Ordine, motivo: Motivo) {
        assert_eq!((self.fai(o), self.chiamate.get()), (vec![no(0, motivo)], 0));
    }
}

fn testo(p: &Path) -> String {
    p.to_str().unwrap().to_owned()
}

fn invecchia(p: &Path, quando: SystemTime) {
    File::options().write(true).open(p).unwrap().set_times(FileTimes::new().set_modified(quando)).unwrap();
    aspetta_libero(p);
}

/// Un antivirus può tenere per un attimo un file appena scritto: aspetta al più due secondi che nessuno lo abbia aperto.
pub(crate) fn aspetta_libero(p: &Path) {
    let fino = Instant::now() + Duration::from_secs(2);
    while apri(p, GENERIC_READ.0, 0, 0).is_err() && Instant::now() < fino {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn prova(p: &Path) -> Prova {
    let m = fs::metadata(p).unwrap();
    let modificato = m.modified().unwrap();
    let t = Trovato { percorso: p.into(), byte: m.len(), modificato, nuvola: Nuvola::No, nascosto: false };
    let Lettura::Fatta(i) = completa(&t, &Sempre) else { panic!("file di prova illeggibile") };
    Prova { percorso: testo(p), byte: m.len(), modificato: secondi(modificato), impronta: Some(esadecimale(&i)) }
}

fn no(indice: u32, motivo: Motivo) -> EventoAzione {
    EventoAzione::Rifiutato { indice, motivo, ora_in: None, impronta: None, byte: None, perso: false }
}

/// `contenuto` è ciò che c'è in `ora_in`; `None` = non si può leggere.
fn no_ed_e_in(indice: u32, motivo: Motivo, ora_in: &Path, contenuto: Option<&str>) -> EventoAzione {
    EventoAzione::Rifiutato { indice, motivo, ora_in: Some(testo(ora_in)), impronta: contenuto.map(sha), byte: contenuto.map(|c| c.len() as u64), perso: false }
}

pub(crate) fn sha(contenuto: &str) -> String {
    let t = tempfile::tempdir().unwrap();
    let p = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0.join("contenuto");
    fs::write(&p, contenuto).unwrap();
    prova(&p).impronta.unwrap()
}

fn comincio(indice: u32) -> EventoAzione {
    EventoAzione::Comincio { indice, impronta: None }
}

fn fatto(indice: u32, ora_in: &Path, contenuto: &Prova) -> EventoAzione {
    EventoAzione::Fatto { indice, ora_in: testo(ora_in), impronta: contenuto.impronta.clone().unwrap() }
}

fn sola_lettura(p: &Path, si: bool) {
    let mut permessi = fs::metadata(p).unwrap().permissions();
    permessi.set_readonly(si);
    fs::set_permissions(p, permessi).unwrap();
}

fn letto(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn giunzione(da: &Path, a: &Path) {
    let esito = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).args([da, a]).output().unwrap();
    assert!(esito.status.success());
}

// ---- Cestinare

#[test]
fn doppioni_nel_cestino() {
    let b = Banco::nuovo();
    let (uno, due, resta) = (b.doc("uno.pdf", "uguale"), b.doc("sotto/due.pdf", "uguale"), b.doc("resta.pdf", "uguale"));
    let o = b.doppioni(&[&uno, &due], &resta);
    let p = prova(&resta);
    let dove = |n: &str| b.base.join("cestino-finto").join(n);
    let attesi = vec![comincio(0), fatto(0, &dove("$Runo.pdf"), &p), comincio(1), fatto(1, &dove("$Rdue.pdf"), &p)];
    assert_eq!(b.fai(&o), attesi);
    assert_eq!((letto(&resta), letto(&dove("$Runo.pdf")), uno.exists(), due.exists()), ("uguale".into(), "uguale".into(), false, false));
    // Ripetuto non trova più niente, e non tocca chi resta.
    assert_eq!(b.fai(&o), [no(0, Motivo::Sparito), no(1, Motivo::Sparito)]);
}

#[test]
fn comincio_prima_di_toccare() {
    let mut b = Banco::nuovo();
    let f = b.doc("a.exe", "x");
    let uscita = b.uscita.clone();
    b.cestina_cosi(move |p, c| {
        assert_eq!(uscita.eventi(), [comincio(0)]);
        nel_cestino_finto(p, c)
    });
    assert_eq!(b.fai(&b.installer(&[&f])).len(), 2);
}

#[test]
fn un_rifiuto_non_ferma_gli_altri() {
    let b = Banco::nuovo();
    let (a, c, d) = (b.doc("a", "1"), b.doc("c", "2"), b.doc("d", "3"));
    let o = b.installer(&[&a, &c, &d]);
    fs::write(&c, "cambiato").unwrap();
    invecchia(&c, SystemTime::now() - TRE_GIORNI);
    let eventi = b.fai(&o);
    assert_eq!((eventi.len(), &eventi[2]), (5, &no(1, Motivo::Cambiato)));
    assert_eq!((a.exists(), c.exists(), d.exists()), (false, true, false));
}

#[test]
fn doppione_senza_resta_rifiutato() {
    let b = Banco::nuovo();
    let (uno, due, resta) = (b.doc("uno", "uguale"), b.doc("due", "uguale"), b.doc("resta", "uguale"));
    let con = |cambia: &dyn Fn(&mut Lotto)| {
        let mut lotto = b.lotto(&[&uno, &due], Some(&resta));
        cambia(&mut lotto);
        b.fai(&Ordine::Cestina { genere: GenereLotto::Doppioni, lotto })
    };
    let tutti = [no(0, Motivo::Cambiato), no(1, Motivo::Cambiato)];
    assert_eq!(con(&|l| l.resta = None), tutti);
    assert_eq!(con(&|l| l.resta.as_mut().unwrap().impronta = None), tutti);
    assert_eq!(con(&|l| l.file[1].impronta = None), tutti);
    assert_eq!(con(&|l| l.file[1].impronta = Some("0".repeat(64))), tutti);
    assert_eq!(con(&|l| l.file[1].byte += 1), tutti);
    // Tutti d'accordo su un'impronta falsa: la smentisce la rilettura di chi resta.
    let falsa = |p: &mut Prova| p.impronta = Some("0".repeat(64));
    assert_eq!(con(&|l| l.file.iter_mut().chain(&mut l.resta).for_each(falsa)), tutti);
    assert_eq!((b.chiamate.get(), uno.exists(), due.exists()), (0, true, true));
}

/// Chi resta non si può cambiare né togliere finché il lotto non è finito.
#[test]
fn chi_resta_cambia() {
    let mut b = Banco::nuovo();
    let (uno, due, resta) = (b.doc("uno", "uguale"), b.doc("due", "uguale"), b.doc("resta", "uguale"));
    let r = resta.clone();
    b.cestina_cosi(move |p, c| {
        assert!(fs::write(&r, "altro").is_err() && fs::remove_file(&r).is_err() && fs::rename(&r, r.with_extension("x")).is_err());
        assert_eq!(letto(&r), "uguale");
        nel_cestino_finto(p, c)
    });
    let o = b.doppioni(&[&uno, &due], &resta);
    assert_eq!(b.fai(&o).len(), 4);
    assert_eq!((letto(&resta), b.chiamate.get()), ("uguale".into(), 2));
    // Dopo è libero; e se è cambiato prima, non si tocca niente.
    let tre = b.doc("tre", "uguale");
    let o = b.doppioni(&[&tre], &resta);
    fs::write(&resta, "divers").unwrap();
    invecchia(&resta, SystemTime::now() - 2 * TRE_GIORNI);
    assert_eq!(b.fai(&o), [no(0, Motivo::Cambiato)]);
    assert!(tre.exists());
}

/// Ciò che si può cambiare anche se è aperto basta a fermare gli altri.
#[test]
fn chi_resta_toccato_a_meta_lotto() {
    let mut b = Banco::nuovo();
    let (uno, due, resta) = (b.doc("uno", "uguale"), b.doc("due", "uguale"), b.doc("resta", "uguale"));
    let r = resta.clone();
    b.cestina_cosi(move |p, c| {
        sola_lettura(&r, true);
        nel_cestino_finto(p, c)
    });
    assert_eq!(b.fai(&b.doppioni(&[&uno, &due], &resta))[2..], [no(1, Motivo::Cambiato)]);
    assert!(due.exists() && resta.exists());
    sola_lettura(&resta, false);
}

#[test]
fn chi_resta_sparito() {
    let b = Banco::nuovo();
    let (uno, due, resta) = (b.doc("uno", "uguale"), b.doc("due", "uguale"), b.doc("resta", "uguale"));
    let o = b.doppioni(&[&uno, &due], &resta);
    fs::remove_file(&resta).unwrap();
    assert_eq!(b.fai(&o), [no(0, Motivo::Sparito), no(1, Motivo::Sparito)]);
    assert_eq!((b.chiamate.get(), uno.exists(), due.exists()), (0, true, true));
}

/// Chi resta può stare nel cloud, ma solo se il contenuto è già sul disco; e se non si sa, no.
#[test]
fn chi_resta_nel_cloud() {
    let mut b = Banco::nuovo();
    let (uno, due, tre) = (b.doc("uno", "uguale"), b.doc("due", "uguale"), b.doc("tre", "uguale"));
    let (nel_cloud, non_si_sa) = (b.doc("cloud-finto/resta", "uguale"), b.doc("chissa/resta", "uguale"));
    assert_eq!(b.fai(&b.doppioni(&[&uno], &nel_cloud)).len(), 2);
    assert_eq!(b.fai(&b.doppioni(&[&due], &non_si_sa)), [no(0, Motivo::NelCloud)]);
    b.a.nell_elenco = Box::new(|p| Ok(if ha(p, "cloud-finto") { 0x40_0000 } else { 0x20 }));
    assert_eq!(b.fai(&b.doppioni(&[&tre], &nel_cloud)), [no(0, Motivo::NelCloud)]);
    assert!(due.exists() && tre.exists());
}

#[test]
fn stdin_chiuso_finisce_il_file_in_corso_e_si_ferma() {
    let mut b = Banco::nuovo();
    let (uno, manca, due) = (b.doc("uno", "1"), b.doc("manca", ""), b.doc("due", "2"));
    let o = b.installer(&[&uno, &manca, &due]);
    fs::remove_file(manca).unwrap();
    let chiuso = b.chiuso.clone();
    b.cestina_cosi(move |p, c| {
        chiuso.store(true, Ordering::SeqCst);
        nel_cestino_finto(p, c)
    });
    let p = prova(&uno);
    // Degli altri non si dice niente, nemmeno di quello che si rifiuterebbe.
    assert_eq!(b.esegui(&o), (vec![comincio(0), fatto(0, &b.base.join(r"cestino-finto\$Runo"), &p)], false));
    assert!(due.exists());
}

/// Si chiude mentre si controlla un file: non si comincia.
#[test]
fn stdin_chiuso_durante_i_controlli() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let chiuso = b.chiuso.clone();
    b.a.posto = Box::new(move |_, _| {
        chiuso.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(b.esegui(&b.installer(&[&f])), (vec![], false));
    assert!(f.exists() && b.chiamate.get() == 0);
}

// ---- Fra `Comincio` e la conferma

/// Le tre mosse su un file `documenti\a` (per rimettere, dal Cestino a lì).
fn tre_mosse(b: &Banco) -> [(PathBuf, Ordine); 3] {
    let (uno, due, tre) = (b.doc("uno", "x"), b.doc("due", "x"), b.di_adesso(r"cestino-finto\$Rtre"));
    let rimetti = b.rimetti(&tre, &b.base.join(r"documenti\nuova\tre"), true);
    [(uno.clone(), b.installer(&[&uno])), (due.clone(), b.sposta(&[&due], r"documenti\nuova")), (tre, rimetti)]
}

#[test]
fn comincio_porta_l_impronta() {
    let b = Banco::nuovo();
    for (_, o) in tre_mosse(&b) {
        b.fai(&o);
        assert_eq!(b.uscita.come_sono()[0], EventoAzione::Comincio { indice: 0, impronta: Some(sha("x")) });
    }
}

/// Lo stdin si chiude al posto della conferma: non si tocca niente, e nessun altro file si comincia.
#[test]
fn senza_conferma_non_si_tocca() {
    let b = Banco::nuovo();
    for (f, o) in tre_mosse(&b) {
        let qui = f.clone();
        b.intanto(move |_| {
            // Mentre si aspetta nessuno lo può cambiare né togliere.
            assert!(fs::write(&qui, "y").is_err() && fs::remove_file(&qui).is_err() && fs::rename(&qui, qui.with_extension("x")).is_err());
            false
        });
        assert_eq!(b.esegui(&o), (vec![comincio(0)], false));
        assert_eq!((letto(&f), b.chiamate.get()), ("x".into(), 0));
        assert!(!b.base.join(r"documenti\nuova").exists());
    }
    let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
    b.intanto(|i| i == 0);
    let (eventi, finito) = b.esegui(&b.installer(&[&uno, &due]));
    assert_eq!((eventi.len(), &eventi[2], finito, uno.exists(), due.exists()), (3, &comincio(1), false, false, true));
}

/// isola è viva ma non risponde: allo scadere non si tocca niente, lo si dice, e il file dopo non si comincia nemmeno.
#[test]
fn conferma_in_ritardo_non_vale() {
    let mut b = Banco::nuovo();
    b.attesa = Duration::from_millis(100);
    let mut tutte: Vec<_> = tre_mosse(&b).into_iter().map(|(f, o)| (vec![f], o)).collect();
    let (uno, due) = (b.doc("primo", "1"), b.doc("secondo", "2"));
    tutte.push((vec![uno.clone(), due.clone()], b.installer(&[&uno, &due])));
    for (file, o) in tutte {
        let risponde = b.uscita.2.clone();
        let (fatto, aspetta) = mpsc::channel();
        b.intanto(move |i| {
            let (manda, fatto) = (risponde.borrow().clone().unwrap(), fatto.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                let _ = manda.send(i);
                let _ = fatto.send(());
            });
            false
        });
        assert_eq!(b.esegui(&o), (vec![comincio(0), no(0, Motivo::NonRiuscito)], false));
        aspetta.recv().unwrap();
        assert!(file.iter().all(|f| f.exists()) && b.chiamate.get() == 0);
        assert!(!b.base.join(r"documenti\nuova").exists());
        // Il file non è più bloccato.
        fs::rename(&file[0], file[0].with_extension("x")).unwrap();
    }
}

/// Dopo la conferma, dove si mette il file c'è già qualcosa: lo dice il ricontrollo, prima di provare la rinomina.
#[test]
fn arrivo_occupato_dopo_la_conferma() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let verso = b.base.join(r"archivio\a");
    let confermata = Rc::new(Cell::new(false));
    let (occupato, detto) = (verso.clone(), confermata.clone());
    let vero = std::mem::replace(&mut b.a.esiste, Box::new(|_| Ok(false)));
    // Solo per finta: se non lo si richiedesse, la rinomina riuscirebbe.
    b.a.esiste = Box::new(move |p| if p == occupato && detto.get() { Ok(true) } else { vero(p) });
    b.intanto(move |_| !confermata.replace(true));
    assert_eq!(b.fai(&b.sposta(&[&f], "archivio")), [comincio(0), no(0, Motivo::EsisteGia)]);
    assert!(f.exists() && !verso.exists() && !b.base.join("archivio").exists());
}

/// Mentre si aspettava la conferma il posto è cambiato: vale ciò che c'è adesso.
#[test]
fn il_posto_si_ricontrolla_dopo_la_conferma() {
    // Un repository sopra il file, o sopra l'arrivo.
    for quale in 0..3 {
        let b = Banco::nuovo();
        let (f, o) = tre_mosse(&b).into_iter().nth(quale).unwrap();
        let git = b.base.join(r"documenti\.git");
        b.intanto(move |_| fs::create_dir(&git).is_ok());
        assert_eq!(b.fai(&o), [comincio(0), no(0, Motivo::FuoriPerimetro)], "{quale}");
        assert!(f.exists() && b.chiamate.get() == 0 && !b.base.join(r"documenti\nuova").exists());
    }
    // Un repository sopra il solo file di partenza.
    let b = Banco::nuovo();
    let (f, g) = (b.doc("a", "x"), b.di_adesso(r"altrove\g"));
    for (f, o, sopra) in [(&f, b.sposta(&[&f], "archivio"), "documenti"), (&g, b.rimetti(&g, &b.base.join(r"archivio\g"), false), "altrove")] {
        let git = b.base.join(sopra).join(".git");
        b.intanto(move |_| fs::create_dir(&git).is_ok());
        assert_eq!(b.fai(&o), [comincio(0), no(0, Motivo::FuoriPerimetro)], "{sopra}");
        assert!(f.exists() && !b.base.join("archivio").exists());
    }
    // Sopra il solo arrivo, che prima non c'era.
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let git = b.base.join(r"archivio\.git");
    b.intanto(move |_| fs::create_dir_all(&git).is_ok());
    assert_eq!(b.fai(&b.sposta(&[&f], "archivio")), [comincio(0), no(0, Motivo::FuoriPerimetro)]);
    assert!(f.exists() && !b.base.join(r"archivio\a").exists());
}

#[test]
fn cloud_cestino_e_arrivo_si_ricontrollano_dopo_la_conferma() {
    /// Tutto è sincronizzato, da un certo momento.
    struct DaAdesso(Rc<Cell<bool>>);
    impl Attributi for DaAdesso {
        fn attributi(&self, m: &fs::Metadata) -> u32 {
            AttributiVeri.attributi(m)
        }
        fn reparse(&self, p: &Path) -> io::Result<Reparse> {
            AttributiVeri.reparse(p)
        }
        fn sincronizzata(&self, _: &Path) -> io::Result<bool> {
            Ok(self.0.get())
        }
    }
    for quale in 0..3 {
        let mut b = Banco::nuovo();
        let acceso = Rc::new(Cell::new(false));
        b.a.attributi = Box::new(DaAdesso(acceso.clone()));
        let (f, o) = tre_mosse(&b).into_iter().nth(quale).unwrap();
        b.intanto(move |_| !acceso.replace(true));
        assert_eq!(b.fai(&o), [comincio(0), no(0, Motivo::NelCloud)], "{quale}");
        assert!(f.exists() && b.chiamate.get() == 0);
    }
    // Il Cestino si è riempito.
    let mut b = Banco::nuovo();
    let pieno = Rc::new(Cell::new(false));
    let detto = pieno.clone();
    b.a.posto = Box::new(move |_, _| if detto.get() { Err(Motivo::CestinoPieno) } else { Ok(()) });
    b.intanto(move |_| !pieno.replace(true));
    let f = b.doc("a", "x");
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), no(0, Motivo::CestinoPieno)]);
    assert!(f.exists() && b.chiamate.get() == 0);
    // Dove si rimette è nato un altro file: la shell non si chiama nemmeno.
    let b = Banco::nuovo();
    let (ora, era) = (b.di_adesso(r"cestino-finto\$Ra"), b.base.join(r"documenti\a"));
    let nato = era.clone();
    b.intanto(move |_| fs::write(&nato, "nato adesso").is_ok());
    assert_eq!(b.fai(&b.rimetti(&ora, &era, true)), [comincio(0), no(0, Motivo::EsisteGia)]);
    assert_eq!((letto(&era), ora.exists(), b.chiamate.get()), ("nato adesso".into(), true, 0));
}

/// Chi resta è stato toccato mentre si aspettava: il doppione resta.
#[test]
fn chi_resta_si_ricontrolla_dopo_la_conferma() {
    let b = Banco::nuovo();
    let (uno, resta) = (b.doc("uno", "uguale"), b.doc("resta", "uguale"));
    let r = resta.clone();
    b.intanto(move |_| {
        assert!(fs::write(&r, "altro").is_err() && fs::remove_file(&r).is_err());
        sola_lettura(&r, true);
        true
    });
    assert_eq!(b.fai(&b.doppioni(&[&uno], &resta)), [comincio(0), no(0, Motivo::Cambiato)]);
    assert!(uno.exists() && b.chiamate.get() == 0);
    sola_lettura(&resta, false);
}

// ---- Un motivo per volta

#[test]
fn cambiato() {
    let b = Banco::nuovo();
    let f = b.doc("a", "contenuto");
    let con = |cambia: &dyn Fn(&mut Prova)| {
        let mut lotto = b.lotto(&[&f], None);
        cambia(&mut lotto.file[0]);
        b.rifiuta(&Ordine::Cestina { genere: GenereLotto::Installer, lotto }, Motivo::Cambiato);
    };
    con(&|p| p.byte += 1);
    con(&|p| p.modificato += 1);
    con(&|p| p.impronta = Some("0".repeat(64)));
    // Stessa dimensione e stessa data, altro contenuto.
    let o = b.installer(&[&f]);
    let data = fs::metadata(&f).unwrap().modified().unwrap();
    fs::write(&f, "CONTENUTO").unwrap();
    invecchia(&f, data);
    b.rifiuta(&o, Motivo::Cambiato);
    // Al suo posto c'è una cartella.
    fs::remove_file(&f).unwrap();
    fs::create_dir(&f).unwrap();
    b.rifiuta(&o, Motivo::Cambiato);
}

#[test]
fn sparito() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let o = b.installer(&[&f]);
    fs::remove_file(&f).unwrap();
    b.rifiuta(&o, Motivo::Sparito);
}

#[test]
fn fuori_perimetro() {
    let b = Banco::nuovo();
    let f = b.doc("sotto/a", "x");
    let con = |cambia: &dyn Fn(&mut Lotto)| {
        let mut lotto = b.lotto(&[&f], None);
        cambia(&mut lotto);
        b.rifiuta(&Ordine::Cestina { genere: GenereLotto::Installer, lotto }, Motivo::FuoriPerimetro);
    };
    con(&|l| l.perimetro.escluse = vec![testo(f.parent().unwrap())]);
    con(&|l| l.perimetro.radici = vec![testo(&b.base.join("cestino-finto"))]);
    con(&|l| l.perimetro.escluse = vec![testo(&b.base.join("manca"))]);
    con(&|l| l.file[0].percorso = r"documenti\sotto\a".into());
    con(&|l| l.file[0].percorso.push('.'));
    con(&|l| l.file[0].percorso = l.file[0].percorso.replace(r"\sotto\", r"\sotto\..\sotto\"));
    con(&|l| l.file[0].percorso = format!(r"\\?\{}", l.file[0].percorso));
    // Un nome scritto con altre maiuscole potrebbe essere un altro file.
    con(&|l| l.file[0].percorso = l.file[0].percorso.replace(r"\sotto\a", r"\sotto\A"));
    b.rifiuta(&b.installer(&[&b.file("altrove\\a", "x")]), Motivo::FuoriPerimetro);
    b.rifiuta(&b.installer(&[&b.doc("montato/a", "x")]), Motivo::FuoriPerimetro);
}

/// Git, repository bare e `AppData` sotto un altro nome, in qualunque cartella sopra.
#[test]
fn cartelle_dove_non_si_agisce() {
    let b = Banco::nuovo();
    for dentro in [&[".git"][..], &["HEAD", "objects", "refs"], &["Local", "LocalLow", "Roaming"]] {
        let f = b.doc("progetto/x/y/a", "x");
        for nome in dentro {
            fs::create_dir(b.base.join(r"documenti\progetto").join(nome)).unwrap();
        }
        b.rifiuta(&b.installer(&[&f]), Motivo::FuoriPerimetro);
        fs::remove_dir_all(b.base.join(r"documenti\progetto")).unwrap();
    }
    // Uno solo dei nomi non basta.
    let f = b.doc("progetto/a", "x");
    fs::create_dir(b.base.join(r"documenti\progetto\objects")).unwrap();
    assert_eq!(b.fai(&b.installer(&[&f])).len(), 2);
}

/// La cartella del file è diventata una giunzione, dentro il perimetro.
#[test]
fn giunzione_sopra_il_file() {
    let b = Banco::nuovo();
    let f = b.doc("vera/a", "x");
    let mut o = b.installer(&[&f]);
    giunzione(&b.base.join(r"documenti\finta"), &b.base.join(r"documenti\vera"));
    let Ordine::Cestina { lotto, .. } = &mut o else { unreachable!() };
    lotto.file[0].percorso = testo(&b.base.join(r"documenti\finta\a"));
    b.rifiuta(&o, Motivo::FuoriPerimetro);
    assert!(f.exists());
}

#[test]
fn nel_cloud() {
    let mut b = Banco::nuovo();
    b.rifiuta(&b.installer(&[&b.doc("cloud-finto/a", "x")]), Motivo::NelCloud);
    b.rifiuta(&b.installer(&[&b.doc("chissa/a", "x")]), Motivo::NelCloud);
    let f = b.doc("a", "x");
    let mut lotto = b.lotto(&[&f], None);
    lotto.perimetro.cloud = lotto.perimetro.radici.clone();
    b.rifiuta(&Ordine::Sposta { lotto, dove: testo(&b.base.join(r"documenti\b")) }, Motivo::NelCloud);
    // Solo nel cloud: non si apre nemmeno.
    let o = b.installer(&[&f]);
    b.a.nell_elenco = Box::new(|_| Ok(0x4_0000));
    b.rifiuta(&o, Motivo::NelCloud);
}

/// Mai meno di 24 ore, anche se la richiesta ne dice una; di più, se lo dice.
#[test]
fn recente() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let ore = |n: u64| Duration::from_secs(n * 60 * 60);
    for quando in [SystemTime::now() - ore(23), SystemTime::now() + ore(1)] {
        invecchia(&f, quando);
        b.rifiuta(&b.installer(&[&f]), Motivo::Recente);
    }
    invecchia(&f, SystemTime::now() - ore(25));
    let mut lotto = b.lotto(&[&f], None);
    lotto.perimetro.ore_recente = 48;
    b.rifiuta(&Ordine::Cestina { genere: GenereLotto::Installer, lotto }, Motivo::Recente);
    assert_eq!(b.fai(&b.installer(&[&f])).len(), 2);
}

/// Anche chi lo tiene solo in lettura basta a fermare.
#[test]
fn in_uso() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let cestina = b.installer(&[&f]);
    let sposta = b.sposta(&[&f], r"documenti\b");
    let _aperto = File::open(&f).unwrap();
    b.rifiuta(&cestina, Motivo::InUso);
    b.rifiuta(&sposta, Motivo::InUso);
    assert!(!b.base.join(r"documenti\b").exists());
}

/// Il conto del Cestino si rifà prima di ogni file, col suo disco e la sua misura.
#[test]
fn senza_cestino_e_cestino_pieno() {
    let mut b = Banco::nuovo();
    let (uno, due, tre) = (b.doc("uno", "1"), b.doc("due", "22"), b.doc("tre", "333"));
    let o = b.installer(&[&uno, &due, &tre]);
    b.a.posto = Box::new(|p, byte| match byte {
        1 => Ok(()),
        2 => Err(Motivo::SenzaCestino),
        _ => {
            assert!(p.ends_with("tre"));
            Err(Motivo::CestinoPieno)
        }
    });
    let eventi = b.fai(&o);
    assert_eq!(eventi[2..], [no(1, Motivo::SenzaCestino), no(2, Motivo::CestinoPieno)]);
    assert!(!uno.exists() && due.exists() && tre.exists());
}

/// Se succede si dice, qualunque cosa racconti la shell, e il Cestino non si usa più.
#[test]
fn eliminato_per_sempre() {
    for racconto in [Ok(PathBuf::from(r"C:\inventato")), Err(Motivo::EliminatoPerSempre), Err(Motivo::NonRiuscito)] {
        let mut b = Banco::nuovo();
        let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
        let o = b.installer(&[&uno, &due]);
        b.cestina_cosi(move |p, _| {
            fs::remove_file(p).unwrap();
            racconto.clone()
        });
        assert_eq!(b.fai(&o), [comincio(0), no(0, Motivo::EliminatoPerSempre), no(1, Motivo::SenzaCestino)]);
        assert_eq!((due.exists(), b.chiamate.get()), (true, 1));
    }
}

#[test]
fn stesso_file() {
    let b = Banco::nuovo();
    let (f, resta) = (b.doc("a", "x"), b.doc("resta", "x"));
    b.rifiuta(&b.doppioni(&[&resta], &resta), Motivo::StessoFile);
    fs::hard_link(&f, b.base.join("altro-nome")).unwrap();
    b.rifiuta(&b.doppioni(&[&f], &resta), Motivo::StessoFile);
    // Un altro nome di chi resta.
    let nome = b.base.join(r"documenti\nome");
    fs::hard_link(&resta, &nome).unwrap();
    b.rifiuta(&b.doppioni(&[&nome], &resta), Motivo::StessoFile);
    // Se ha più nomi, chi resta va bene lo stesso.
    let g = b.doc("g", "x");
    assert_eq!(b.fai(&b.doppioni(&[&g], &resta)).len(), 2);
    // O9: con più nomi non si tocca nemmeno un installer, e non si sposta.
    b.chiamate.set(0);
    b.rifiuta(&b.installer(&[&f]), Motivo::StessoFile);
    b.rifiuta(&b.sposta(&[&f], r"documenti\b"), Motivo::StessoFile);
    assert!(f.exists() && !b.base.join(r"documenti\b").exists());
}

/// Quanto costa rileggere un file dopo la mossa, col Cestino finto e file appena scritti, quindi già in memoria:
/// `cargo test --release tempi_della_doppia_lettura -- --ignored --nocapture`.
#[test]
#[ignore = "misura: scrive 1,8 GB di file temporanei"]
fn tempi_della_doppia_lettura() {
    for mb in [1, 100, 500] {
        let mut b = Banco::nuovo();
        let segni = Rc::new(RefCell::new(Vec::new()));
        let (pronto, mossa) = (segni.clone(), segni.clone());
        b.intanto(move |_| {
            pronto.borrow_mut().push(Instant::now());
            true
        });
        b.cestina_cosi(move |p, c| {
            let dove = nel_cestino_finto(p, c);
            mossa.borrow_mut().push(Instant::now());
            dove
        });
        let contenuto = "x".repeat(mb << 20);
        for n in 0..3 {
            let f = b.doc(&format!("{n}.bin"), &contenuto);
            let o = b.installer(&[&f]);
            segni.borrow_mut().clear();
            let da = Instant::now();
            assert!(matches!(b.fai(&o)[..], [EventoAzione::Comincio { .. }, EventoAzione::Fatto { .. }]));
            let fine = Instant::now();
            let [pronto, mosso] = segni.borrow()[..] else { panic!("due momenti") };
            println!("{mb} MB: prima della mossa {:?}, conferma e mossa {:?}, rilettura {:?}, tutto {:?}", pronto - da, mosso - pronto, fine - mosso, fine - da);
        }
    }
}

#[test]
fn flussi_nascosti() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let flusso = |nome: &str| {
        let data = fs::metadata(&f).unwrap().modified().unwrap();
        fs::write(format!("{}:{nome}", testo(&f)), "note").unwrap();
        invecchia(&f, data);
    };
    flusso("Zone.Identifier");
    assert_eq!(b.fai(&b.sposta(&[&f], r"documenti\b")).len(), 2);
    let f = b.doc("a", "x");
    flusso("segreto");
    b.rifiuta(&b.installer(&[&f]), Motivo::FlussiNascosti);
    b.rifiuta(&b.sposta(&[&f], r"documenti\c"), Motivo::FlussiNascosti);
}

/// La shell non fa niente, o lo mette altrove, o lo dice nel Cestino quando non c'è.
#[test]
fn non_riuscito() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let o = b.installer(&[&f]);
    for (racconto, motivo) in [
        (Ok(b.base.join(r"cestino-finto\$Ra")), Motivo::NonRiuscito),
        (Err(Motivo::NonRiuscito), Motivo::NonRiuscito),
        (Err(Motivo::EliminatoPerSempre), Motivo::NonRiuscito),
        (Err(Motivo::SenzaCestino), Motivo::SenzaCestino),
        (Err(Motivo::InUso), Motivo::InUso),
    ] {
        b.cestina_cosi(move |_, _| racconto.clone());
        assert_eq!(b.fai(&o), [comincio(0), no(0, motivo)]);
        assert!(f.exists());
    }
    let altrove = b.base.join("altrove");
    let li = altrove.clone();
    b.cestina_cosi(move |p, _| {
        fs::rename(p, &li).unwrap();
        Ok(li.clone())
    });
    assert_eq!(b.fai(&o), [comincio(0), no_ed_e_in(0, Motivo::NonRiuscito, &altrove, Some("x"))]);
    assert_eq!(letto(&altrove), "x");
}

/// Mentre lo si dà alla shell nessuno lo può scrivere; se lei non lo sopporta aperto si riprova col file chiuso, una
/// volta sola.
#[test]
fn shell_che_vuole_il_file_chiuso() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let p = prova(&f);
    let o = b.installer(&[&f]);
    b.cestina_cosi(|p, c| match File::options().append(true).open(p) {
        Err(_) => Err(Motivo::InUso),
        Ok(chiuso) => {
            drop(chiuso);
            nel_cestino_finto(p, c)
        }
    });
    assert_eq!(b.fai(&o), [comincio(0), fatto(0, &b.base.join(r"cestino-finto\$Ra"), &p)]);
    assert_eq!(b.chiamate.get(), 2);
}

/// Fra un tentativo e l'altro qualcuno lo ha cambiato: non si riprova.
#[test]
fn cambiato_fra_un_tentativo_e_l_altro() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let o = b.installer(&[&f]);
    b.cestina_cosi(|p, _| {
        // Gli attributi si possono cambiare anche se è aperto.
        sola_lettura(p, true);
        Err(Motivo::InUso)
    });
    assert_eq!(b.fai(&o), [comincio(0), no(0, Motivo::Cambiato)]);
    assert_eq!((b.chiamate.get(), f.exists()), (1, true));
    sola_lettura(&f, false);
}

/// Il primo tentativo vuole il file chiuso; fra i due il Cestino si riempie, e lo vede il veto del secondo.
#[test]
fn il_posto_si_rifa_nel_veto_a_ogni_chiamata() {
    for motivo in [Motivo::CestinoPieno, Motivo::SenzaCestino] {
        let mut b = Banco::nuovo();
        let (f, due) = (b.doc("a", "xyz"), b.doc("due", "2"));
        let domande = Rc::new(RefCell::new(Vec::new()));
        let chieste = domande.clone();
        b.shell(
            Box::new(move |p, c, atteso| {
                let posto = |q: &Path, byte: u64| {
                    chieste.borrow_mut().push((q.to_path_buf(), byte));
                    if chieste.borrow().len() == 2 { Err(motivo) } else { Ok(()) }
                };
                veto_col(&posto, Mossa::Cestina, p, atteso)?;
                // Chiede di leggere da solo: col file aperto non riesce.
                drop(File::options().append(true).open(p).map_err(|_| Motivo::InUso)?);
                Ok(nel_cestino_finto(p, c)?)
            }),
            Box::new(|_, _, _| panic!("non si rimette niente")),
        );
        assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), no(0, motivo)]);
        assert_eq!((b.chiamate.get(), letto(&f)), (2, "xyz".into()));
        assert_eq!(*domande.borrow(), [(f.clone(), 3), (f.clone(), 3)]);
        // Per gli altri si rifà da capo.
        assert!(matches!(b.fai(&b.installer(&[&due]))[..], [EventoAzione::Comincio { .. }, EventoAzione::Fatto { .. }]));
    }
}

// ---- La shell si ferma a chiedere

/// «No»: il file resta, e non la si richiama, né per lui né per gli altri, se no comparirebbe un'altra finestra.
#[test]
fn no_della_persona_ferma_il_lotto() {
    let mut b = Banco::nuovo();
    let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
    b.cestina_cosi(|p, c| if p.ends_with("uno") { Err(Motivo::SenzaRisposta) } else { nel_cestino_finto(p, c) });
    let tre = b.doc("tre", "3");
    let attesi = [comincio(0), no(0, Motivo::SenzaRisposta), no(1, Motivo::SenzaRisposta), no(2, Motivo::SenzaRisposta)];
    assert_eq!((b.fai(&b.installer(&[&uno, &due, &tre])), b.chiamate.get()), (attesi.into(), 1));
    assert_eq!((letto(&uno), letto(&due), letto(&tre), b.tenuti.borrow().len()), ("1".into(), "2".into(), "3".into(), 0));
}

/// Un programma salva come fanno in molti: la versione nuova prende il posto, e la vecchia non c'è più.
fn salva(p: &Path) {
    let nuova = p.with_extension("tmp");
    fs::write(&nuova, "versione nuova").unwrap();
    // SAFETY: i testi finiscono con uno zero e vivono per tutta la chiamata.
    unsafe { ReplaceFileW(&HSTRING::from(p), &HSTRING::from(nuova.as_path()), None, Default::default(), None, None) }.unwrap();
}

/// Mentre la finestra era aperta un programma ha salvato: Windows non ha eliminato niente, e non lo si dice.
#[test]
fn no_dopo_un_salvataggio() {
    let mut b = Banco::nuovo();
    let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
    b.cestina_cosi(|p, _| {
        salva(p);
        Err(Motivo::SenzaRisposta)
    });
    assert_eq!(b.fai(&b.installer(&[&f, &due])), [comincio(0), no(0, Motivo::Sostituito), no(1, Motivo::SenzaRisposta)]);
    assert_eq!((letto(&f), letto(&due), b.chiamate.get()), ("versione nuova".into(), "2".into(), 1));
}

/// Il file non c'è più e al suo posto non c'è niente: il «No» della shell non basta a dire che non è stata lei.
#[test]
fn no_ma_il_file_non_c_e_piu() {
    let mut b = Banco::nuovo();
    let (f, due) = (b.doc("a", "x"), b.doc("due", "2"));
    b.cestina_cosi(|p, _| {
        fs::remove_file(p).unwrap();
        Err(Motivo::SenzaRisposta)
    });
    assert_eq!(b.fai(&b.installer(&[&f, &due])), [comincio(0), no(0, Motivo::EliminatoPerSempre), no(1, Motivo::SenzaCestino)]);
    assert!(due.exists() && b.chiamate.get() == 1);
}

/// Nessuno lo può eliminare né rinominare: servirebbe aprirlo così.
fn e_tenuto(p: &Path) -> bool {
    p.exists() && apri(p, DELETE.0, (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0, 0).is_err()
}

/// Un programma salva con la finestra aperta: la shell lavora per nome, e un «Sì» eliminerebbe la versione nuova, mai
/// controllata. La si tiene, e si esce subito.
#[test]
fn salvato_con_la_finestra_aperta() {
    let mut b = Banco::nuovo();
    let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
    b.lenta_davvero(|p, _| {
        let p = p.to_path_buf();
        vec![zitta(), Box::new(move || {
            salva(&p);
            Err(RecvTimeoutError::Timeout)
        })]
    });
    assert_eq!(b.esegui(&b.installer(&[&f, &due])), (vec![comincio(0), no(0, Motivo::Sostituito), no(1, Motivo::SenzaRisposta)], false));
    assert!(b.aspettato() < Duration::from_secs(5) && b.chiamate.get() == 1);
    assert!(e_tenuto(&f));
    assert_eq!((letto(&f), letto(&due), b.tenuti.borrow().len()), ("versione nuova".into(), "2".into(), 1));
}

/// Qualcuno lo rinomina con la finestra aperta, e a volte ne mette un altro al suo posto: si tiene tutto ciò che c'è.
#[test]
fn rinominato_con_la_finestra_aperta() {
    for un_altro in [false, true] {
        let mut b = Banco::nuovo();
        let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
        let di_lato = b.base.join(r"documenti\a.bak");
        let li = di_lato.clone();
        b.lenta_davvero(move |p, _| {
            let (p, li) = (p.to_path_buf(), li.clone());
            vec![zitta(), Box::new(move || {
                fs::rename(&p, li).unwrap();
                if un_altro {
                    fs::write(p, "nuovo").unwrap();
                }
                Err(RecvTimeoutError::Timeout)
            })]
        });
        let atteso = no_ed_e_in(0, Motivo::SenzaRisposta, &di_lato, Some("vecchio"));
        assert_eq!(b.esegui(&b.installer(&[&f, &due])), (vec![comincio(0), atteso, no(1, Motivo::SenzaRisposta)], false));
        assert!(b.aspettato() < Duration::from_secs(5) && b.chiamate.get() == 1);
        assert!(e_tenuto(&di_lato) && f.exists() == un_altro && (!un_altro || e_tenuto(&f)));
        assert_eq!((letto(&di_lato), b.tenuti.borrow().len(), due.exists()), ("vecchio".into(), 1 + usize::from(un_altro), true));
    }
}

/// Salva in due passi: toglie di mezzo il vecchio, e il nuovo nasce solo dopo che si è guardato. Si tiene appena c'è, e se chi
/// lo scrive non lo lascia prendere si aspetta, anche più dell'ultima attesa.
#[test]
fn salvato_in_due_passi() {
    for occupato in [0, 14] {
        let mut b = Banco::nuovo();
        let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
        let di_lato = b.base.join(r"documenti\a.bak");
        let li = di_lato.clone();
        b.lenta_davvero(move |p, _| {
            let (p, nuovo, li) = (p.to_path_buf(), p.to_path_buf(), li.clone());
            let per_se: Rc<RefCell<Option<File>>> = Rc::default();
            let lascia = per_se.clone();
            let mut passi: Vec<Passo> = vec![
                Box::new(move || {
                    fs::rename(p, li).unwrap();
                    Err(RecvTimeoutError::Timeout)
                }),
                Box::new(move || {
                    fs::write(&nuovo, "nuovo").unwrap();
                    if occupato > 0 {
                        *per_se.borrow_mut() = Some(apri(&nuovo, DELETE.0, (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0, 0).unwrap());
                    }
                    Err(RecvTimeoutError::Timeout)
                }),
            ];
            passi.extend((0..occupato).map(|_| zitta()));
            passi.push(Box::new(move || {
                lascia.take();
                Err(RecvTimeoutError::Timeout)
            }));
            passi
        });
        let atteso = no_ed_e_in(0, Motivo::SenzaRisposta, &di_lato, Some("vecchio"));
        assert_eq!(b.esegui(&b.installer(&[&f, &due])), (vec![comincio(0), atteso, no(1, Motivo::SenzaRisposta)], false));
        assert!(e_tenuto(&f) && e_tenuto(&di_lato) && b.chiamate.get() == 1);
        assert_eq!((letto(&f), b.tenuti.borrow().len()), ("nuovo".into(), 2));
        assert!(b.aspettato() < Duration::from_secs(5) && b.attese.borrow().iter().all(|a| *a <= Duration::from_millis(250)));
    }
}

/// Il caso normale: è già nel Cestino, la shell sta finendo, e un programma ne crea subito un altro con quel nome. Non è una
/// rinomina: si aspetta la shell, e il lotto va avanti.
#[test]
fn nel_cestino_e_un_altro_con_quel_nome() {
    let mut b = Banco::nuovo();
    let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
    let (p, p_due) = (prova(&f), prova(&due));
    b.lenta_davvero(|p, c| {
        let (p, dove) = (p.to_path_buf(), c.join(format!("$R{}", p.file_name().unwrap().to_str().unwrap())));
        let ora = dove.clone();
        vec![
            Box::new(move || {
                fs::rename(&p, ora).unwrap();
                fs::write(p, "nato adesso").unwrap();
                Err(RecvTimeoutError::Timeout)
            }),
            zitta(),
            zitta(),
            Box::new(move || Ok(Ok(dove))),
        ]
    });
    let qui = |n: &str| b.base.join("cestino-finto").join(n);
    assert_eq!(b.fai(&b.installer(&[&f, &due])), [comincio(0), fatto(0, &qui("$Ra"), &p), comincio(1), fatto(1, &qui("$Rdue"), &p_due)]);
    assert_eq!((letto(&f), b.tenuti.borrow().len(), b.chiamate.get()), ("nato adesso".into(), 0, 2));
}

/// In movimento, e non si sa dove: si aspetta la shell.
#[test]
fn non_si_sa_dove_con_la_finestra_aperta() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let p = prova(&f);
    let strano = PathBuf::from(format!(r"\\?\{}", testo(&b.base.join("strano."))));
    b.lenta_davvero(move |p, c| {
        let (p, strano, dove) = (p.to_path_buf(), strano.clone(), c.join("$Ra"));
        let li = strano.clone();
        vec![
            Box::new(move || {
                fs::rename(p, li).unwrap();
                Err(RecvTimeoutError::Timeout)
            }),
            zitta(),
            Box::new(move || {
                fs::rename(strano, &dove).unwrap();
                Ok(Ok(dove))
            }),
        ]
    });
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), fatto(0, &b.base.join(r"cestino-finto\$Ra"), &p)]);
    assert!(b.tenuti.borrow().is_empty());
}

/// La shell risponde nell'istante in cui si sta tenendo ciò che c'è: vale ciò che dice, e non si riprova comunque.
#[test]
fn risponde_mentre_si_tiene() {
    for (risposta, motivo) in [
        // Lo ha eliminato lei, e un programma ne ha creato subito un altro: «cambiato» sarebbe falso.
        (Motivo::EliminatoPerSempre.into(), Motivo::EliminatoPerSempre),
        (Motivo::SenzaRisposta.into(), Motivo::Sostituito),
        (Fallita { motivo: Motivo::Cambiato, veto: true }, Motivo::Sostituito),
        // Il «Sì» ha trovato la versione nuova, tenuta da noi: non ha eliminato niente.
        (Motivo::InUso.into(), Motivo::Sostituito),
        // Questo può voler dire «non si sa».
        (Motivo::NonRiuscito.into(), Motivo::EliminatoPerSempre),
    ] {
        let mut b = Banco::nuovo();
        let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
        b.lenta_davvero(move |p, _| {
            let p = p.to_path_buf();
            vec![
                Box::new(move || {
                    fs::remove_file(&p).unwrap();
                    fs::write(p, "nuovo").unwrap();
                    Err(RecvTimeoutError::Timeout)
                }),
                Box::new(move || Ok(Err(risposta))),
            ]
        });
        assert_eq!(b.esegui(&b.installer(&[&f, &due])), (vec![comincio(0), no(0, motivo), no(1, Motivo::SenzaRisposta)], false));
        assert!(e_tenuto(&f) && due.exists() && b.chiamate.get() == 1);
    }
}

/// Uno dei due non si riesce a tenere: un programma lo ha aperto per sé. Si riprova finché non lo lascia, anche oltre la
/// scadenza, e intanto l'altro è già tenuto.
#[test]
fn si_riprova_a_tenere() {
    for occupato in ["a", "a.bak"] {
        let mut b = Banco::nuovo();
        let f = b.doc("a", "vecchio");
        let di_lato = b.base.join(r"documenti\a.bak");
        let (li, chi) = (di_lato.clone(), b.base.join("documenti").join(occupato));
        b.lenta(move |p, _| {
            let (p, li, chi) = (p.to_path_buf(), li.clone(), chi.clone());
            let per_se: Rc<RefCell<Option<File>>> = Rc::default();
            let lascia = per_se.clone();
            let p2 = p.clone();
            vec![
                Box::new(move || {
                    fs::rename(&p, li).unwrap();
                    fs::write(&p, "nuovo").unwrap();
                    *per_se.borrow_mut() = Some(apri(&chi, DELETE.0, (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0, 0).unwrap());
                    Err(RecvTimeoutError::Timeout)
                }),
                zitta(),
                zitta(),
                Box::new(move || {
                    assert_eq!(e_tenuto(&p2), occupato == "a.bak");
                    lascia.take();
                    Err(RecvTimeoutError::Timeout)
                }),
            ]
        });
        assert_eq!(b.esegui(&b.installer(&[&f])), (vec![comincio(0), no_ed_e_in(0, Motivo::SenzaRisposta, &di_lato, Some("vecchio"))], false));
        assert!(e_tenuto(&f) && e_tenuto(&di_lato) && b.tenuti.borrow().len() == 2 && b.attese.borrow().len() >= 4);
    }
}

/// Un panico mentre la shell può essere ancora ferma: il processo lo sa, e si termina invece di uscire.
#[test]
fn panico_con_la_shell_ferma() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    b.lenta(|_, _| vec![]);
    b.a.tieni = Box::new(|_| panic!("inventato"));
    let o = b.installer(&[&f]);
    let smesso = b.col_canale(&mut b.uscita.clone(), |c| {
        assert!(catch_unwind(AssertUnwindSafe(|| crate::azioni::esegui(&o, &b.a, c))).is_err());
        c.smesso()
    });
    assert!(smesso);
}

/// Uno stdout che, a ogni esito, guarda che nella ricevuta ci sia già.
struct DopoLaRicevuta(Uscita, Rc<RefCell<Vec<EventoAzione>>>, u32);

impl Write for DopoLaRicevuta {
    fn write(&mut self, riga: &[u8]) -> io::Result<usize> {
        let e = evento_azione_da_riga(std::str::from_utf8(riga).unwrap()).unwrap();
        if matches!(e, EventoAzione::Rifiutato { .. } | EventoAzione::Fatto { .. }) {
            assert_eq!(self.1.borrow().last(), Some(&e));
            self.2 += 1;
        }
        self.0.write(riga)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Non risponde: il file si riprende e resta in mano, lo si dice prima nella ricevuta, e ci si ferma lì.
#[test]
fn shell_che_non_risponde() {
    let mut b = Banco::nuovo();
    let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
    b.lenta_davvero(|_, _| vec![]);
    let mut dove = DopoLaRicevuta(b.uscita.clone(), b.ricevuta.clone(), 0);
    let detto = b.esegui_su(&b.installer(&[&uno, &due]), &mut dove);
    assert_eq!((detto, dove.2), ((vec![comincio(0), no(0, Motivo::SenzaRisposta), no(1, Motivo::SenzaRisposta)], false), 2));
    assert_eq!((b.chiamate.get(), b.aspettato(), b.tenuti.borrow().len()), (1, Duration::from_secs(120), 1));
    // Fra un'occhiata e l'altra passa poco.
    assert!(b.attese.borrow().iter().all(|a| *a <= Duration::from_millis(250)));
    // Il «Sì» premuto adesso: chi elimina o sposta deve poterlo aprire, e non può.
    assert!(fs::remove_file(&uno).is_err() && fs::rename(&uno, uno.with_extension("x")).is_err());
    assert!(apri(&uno, DELETE.0, (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0, 0).is_err());
    assert_eq!((letto(&uno), letto(&due)), ("1".into(), "2".into()));
    b.tenuti.take();
    fs::remove_file(&uno).unwrap();
}

/// Anche alla seconda chiamata, quella col file chiuso: una terza non c'è.
#[test]
fn shell_che_non_risponde_la_seconda_volta() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let gia = Cell::new(false);
    b.lenta(move |_, _| if gia.replace(true) { vec![] } else { vec![Box::new(|| Ok(Err(Motivo::InUso.into())))] });
    assert_eq!(b.esegui(&b.installer(&[&f])), (vec![comincio(0), no(0, Motivo::SenzaRisposta)], false));
    assert_eq!((b.chiamate.get(), b.tenuti.borrow().len()), (2, 1));
    assert!(fs::remove_file(&f).is_err());
}

/// Risponde proprio mentre scade, dopo che il file è già in mano: non si riprova, e si dice il motivo nostro se c'è.
#[test]
fn risposta_arrivata_alla_scadenza() {
    for (risposta, motivo) in [
        (Err(Fallita { motivo: Motivo::CestinoPieno, veto: true }), Motivo::CestinoPieno),
        (Err(Motivo::InUso.into()), Motivo::SenzaRisposta),
        (Err(Motivo::EliminatoPerSempre.into()), Motivo::SenzaRisposta),
        (Ok(PathBuf::from(r"C:\inventato")), Motivo::SenzaRisposta),
    ] {
        let mut b = Banco::nuovo();
        let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
        b.lenta(move |_, _| {
            let risposta = risposta.clone();
            vec![zitta(), Box::new(move || Ok(risposta))]
        });
        assert_eq!(b.esegui(&b.installer(&[&uno, &due])), (vec![comincio(0), no(0, motivo), no(1, Motivo::SenzaRisposta)], false));
        assert_eq!((b.chiamate.get(), b.tenuti.borrow().len(), letto(&uno), due.exists()), (1, 1, "1".into(), true));
    }
}

/// Alla scadenza il file è già in movimento: non si esce e non si dice «rimasto», si aspetta com'è andata davvero.
#[test]
fn in_movimento_alla_scadenza() {
    for arriva in [true, false] {
        let mut b = Banco::nuovo();
        let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
        let p = prova(&uno);
        b.lenta(move |p, c| {
            // Aperto per muoverlo, come fa la shell.
            let tutto = (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0;
            let (muove, dove) = (apri(p, DELETE.0, tutto, 0).unwrap(), c.join("$Runo"));
            vec![zitta(), zitta(), zitta(), Box::new(move || {
                if arriva {
                    rinomina(&muove, &dove).unwrap();
                    return Ok(Ok(dove));
                }
                // Lo lascia, e non dice niente: adesso si può riprendere.
                drop(muove);
                Err(RecvTimeoutError::Timeout)
            })]
        });
        let nel_cestino = b.base.join(r"cestino-finto\$Runo");
        let atteso = if arriva { fatto(0, &nel_cestino, &p) } else { no(0, Motivo::SenzaRisposta) };
        assert_eq!(b.esegui(&b.installer(&[&uno, &due])), (vec![comincio(0), atteso, no(1, Motivo::SenzaRisposta)], false));
        assert_eq!((uno.exists(), nel_cestino.exists(), b.tenuti.borrow().len()), (!arriva, arriva, usize::from(!arriva)));
        assert!(due.exists() && b.chiamate.get() == 1);
    }
}

/// Allo scadere il file non c'è più: non si dice mai che è rimasto.
#[test]
fn gia_eliminato_allo_scadere() {
    for risposta in [Ok(Err(Motivo::EliminatoPerSempre.into())), Err(RecvTimeoutError::Disconnected)] {
        let mut b = Banco::nuovo();
        let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
        b.lenta(move |p, _| {
            let (p, risposta) = (p.to_path_buf(), risposta.clone());
            vec![
                Box::new(move || {
                    fs::remove_file(p).unwrap();
                    Err(RecvTimeoutError::Timeout)
                }),
                zitta(),
                Box::new(move || risposta),
            ]
        });
        assert_eq!(b.esegui(&b.installer(&[&uno, &due])), (vec![comincio(0), no(0, Motivo::EliminatoPerSempre), no(1, Motivo::SenzaRisposta)], false));
        assert_eq!((b.chiamate.get(), b.tenuti.borrow().len(), due.exists()), (1, 0, true));
    }
}

/// Al suo posto c'è un altro file: si tengono tutti e due, e non si dice che è rimasto.
#[test]
fn alla_scadenza_c_e_un_altro_file() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "vecchio");
    let di_lato = b.base.join(r"documenti\a.bak");
    let li = di_lato.clone();
    b.lenta(move |p, _| {
        let (p, li) = (p.to_path_buf(), li.clone());
        vec![
            Box::new(move || {
                fs::rename(&p, li).unwrap();
                fs::write(p, "nuovo").unwrap();
                Err(RecvTimeoutError::Timeout)
            }),
            zitta(),
            Box::new(|| Ok(Err(Motivo::SenzaRisposta.into()))),
        ]
    });
    assert_eq!(b.esegui(&b.installer(&[&f])), (vec![comincio(0), no_ed_e_in(0, Motivo::SenzaRisposta, &di_lato, Some("vecchio"))], false));
    assert_eq!((letto(&f), b.tenuti.borrow().len()), ("nuovo".into(), 2));
}

/// Il thread della shell è finito senza rispondere: non si sa, e ci si ferma.
#[test]
fn shell_caduta() {
    let mut b = Banco::nuovo();
    let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
    b.lenta(|_, _| vec![Box::new(|| Err(RecvTimeoutError::Disconnected))]);
    assert_eq!(b.esegui(&b.installer(&[&uno, &due])), (vec![comincio(0), no(0, Motivo::NonRiuscito), no(1, Motivo::SenzaRisposta)], false));
    assert!(uno.exists() && due.exists() && b.chiamate.get() == 1);
}

/// Con un thread vero che muove il file intorno alla scadenza: chiunque arrivi prima, ciò che si dice è ciò che è successo.
#[test]
fn la_corsa_dice_sempre_il_vero() {
    struct Corsa(PathBuf, Cell<u64>);
    impl Shell for Corsa {
        fn cestina(&self, p: &Path, _: &Atteso) -> Box<dyn Risposta> {
            let (manda, risposta) = mpsc::channel();
            let (p, c, n) = (p.to_path_buf(), self.0.clone(), self.1.get());
            self.1.set(n + 1);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_micros(n % 50 * 200));
                let _ = manda.send(nel_cestino_finto(&p, &c).map_err(Fallita::from));
            });
            Box::new(risposta)
        }
        fn rimetti(&self, _: &Path, _: &Path, _: &Atteso) -> Esito {
            panic!("non si rimette niente")
        }
    }
    let mut b = Banco::nuovo();
    b.a.attesa_shell = Duration::from_millis(5);
    b.a.shell = Box::new(Corsa(b.base.join("cestino-finto"), Cell::new(0)));
    for n in 0..100 {
        let f = b.doc(&format!("{n}"), "x");
        let nel_cestino = b.base.join(format!(r"cestino-finto\$R{n}"));
        let (eventi, _) = b.esegui(&b.installer(&[&f]));
        let dove = (f.exists(), nel_cestino.exists());
        match &eventi[1] {
            EventoAzione::Fatto { .. } => assert_eq!(dove, (false, true)),
            no => assert!(matches!(no, EventoAzione::Rifiutato { ora_in: None, motivo: Motivo::SenzaRisposta | Motivo::InUso, .. }) && dove == (true, false), "{no:?} {dove:?}"),
        }
    }
}

const FERMO: &str = "AZIONI_PROVA_FERMO";
const ANCORA_VIVO: &str = "ANCORA VIVO";

/// Tutto il processo delle azioni su una cartella temporanea, con questa shell e i nostri controlli del Cestino che dicono
/// sempre di sì. Non torna, se la shell non risponde entro `attesa`.
fn processo_intero(base: &Path, shell: Box<dyn Shell>, attesa: Duration, uscita: impl Write) {
    let mut a = Ambiente::di_prova(base.into());
    a.attributi = Box::new(PerNome);
    a.posto = Box::new(|_, _| Ok(()));
    a.shell = shell;
    a.attesa_shell = attesa;
    fino_all_uscita(io::BufReader::new(io::stdin()), uscita, |i, c| da_solo(i, c, |c| crate::azioni::esegui(&i.ordine, &a, c)));
    let _ = writeln!(io::stderr(), "{ANCORA_VIVO}");
}

/// Dà l'ordine al processo di prova `nome` e conferma ogni file. Dà i suoi eventi, quando è uscito **da solo**; oltre il limite lo
/// termina, e la prova cade.
fn segui_il_processo(nome: &str, b: &Banco, o: Ordine) -> Vec<EventoAzione> {
    let (eventi, scritte, codice) = segui(nome, b, o);
    assert_eq!((&scritte[..], codice), (&eventi[2..], Some(0)), "la ricevuta");
    eventi
}

/// Gli eventi, ciò che è rimasto nella ricevuta, e il codice d'uscita.
fn segui(nome: &str, b: &Banco, mut o: Ordine) -> (Vec<EventoAzione>, Vec<EventoAzione>, Option<i32>) {
    let dati = b.base.join("dati");
    fs::create_dir(&dati).unwrap();
    let Ordine::Cestina { lotto, .. } = &mut o else { unreachable!() };
    lotto.perimetro.dati = testo(&dati);
    let con_tubo = Stdio::piped;
    let mut figlio = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", nome, "--nocapture"])
        .env(FERMO, &b.base)
        .stdin(con_tubo())
        .stdout(con_tubo())
        .stderr(con_tubo())
        .spawn()
        .unwrap();
    let mut ordini = figlio.stdin.take().unwrap();
    writeln!(ordini, "{}", riga_da_incarico(&Incarico { id: 7, ordine: o })).unwrap();
    let (righe, uscita) = (figlio.stdout.take().unwrap(), mpsc::channel());
    let chi_legge = std::thread::spawn(move || {
        for riga in io::BufReader::new(righe).lines().map_while(Result::ok) {
            // La cornice delle prove scrive sullo stesso stdout, anche senza andare a capo.
            let Some(Ok(e)) = riga.find('{').map(|da| evento_azione_da_riga(&riga[da..])) else { continue };
            if uscita.0.send(e).is_err() {
                return;
            }
        }
    });
    let fino = Instant::now() + Duration::from_secs(60);
    let mut eventi = Vec::new();
    // Il canale si chiude quando il processo è uscito.
    loop {
        match uscita.1.recv_timeout(fino.saturating_duration_since(Instant::now())) {
            Ok(e) => {
                if let EventoAzione::Comincio { indice, .. } = e {
                    writeln!(ordini, "{}", riga_da_risposta(&Conferma::Conferma { indice })).unwrap();
                    eventi.push(comincio(indice));
                } else {
                    eventi.push(e);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                // Per maniglia: solo quel processo.
                let _ = figlio.kill();
                ripeti_i_codici(&figlio.wait_with_output().unwrap());
                panic!("il processo non esce da solo: {eventi:?}");
            }
        }
    }
    let fine = figlio.wait_with_output().unwrap();
    ripeti_i_codici(&fine);
    chi_legge.join().unwrap();
    let errori = String::from_utf8_lossy(&fine.stderr).into_owned();
    assert!(!errori.contains(ANCORA_VIVO), "{:?} {errori}", fine.status);
    let scritte = fs::read_to_string(dati.join(RICEVUTA)).unwrap();
    let scritte: Vec<_> = scritte.lines().filter_map(|r| ricevuta_da_riga(r).ok()).map(|r| r.evento).collect();
    (eventi, scritte, fine.status.code())
}

/// Che cosa ha risposto la shell vera a un processo di prova: se no resterebbe nel suo stderr.
fn ripeti_i_codici(fine: &Output) {
    for riga in String::from_utf8_lossy(&fine.stderr).lines().filter(|r| r.starts_with(CODICE)) {
        let _ = io::stderr().write_all(format!("\n{riga}\n").as_bytes());
    }
}

/// Ciò che dice un processo di prova quando esce. Oltre `limite` lo termina, per maniglia, e dà `None`: con un thread della
/// shell fermo può non uscire mai.
fn uscita_entro(mut figlio: Child, limite: Duration) -> Option<Output> {
    let fino = Instant::now() + limite;
    // Scrivono poche righe: nei tubi ci stanno.
    while figlio.try_wait().unwrap().is_none() {
        if Instant::now() >= fino {
            figlio.kill().unwrap();
            figlio.wait().unwrap();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Some(figlio.wait_with_output().unwrap())
}

/// Non è una prova: è un processo che ci mette molto più di quanto lo si aspetta.
#[test]
fn figlio_che_non_esce() {
    if std::env::var_os(FERMO).is_some() {
        std::thread::sleep(Duration::from_secs(20));
    }
}

#[test]
fn un_figlio_non_si_aspetta_per_sempre() {
    let figlio = |fermo: bool| {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "prove::figlio_che_non_esce"]).stdout(Stdio::piped()).stderr(Stdio::piped());
        if fermo {
            c.env(FERMO, "1");
        }
        c.spawn().unwrap()
    };
    assert!(uscita_entro(figlio(true), Duration::from_secs(1)).is_none());
    assert!(uscita_entro(figlio(false), Duration::from_secs(60)).is_some_and(|u| u.status.success()));
}

/// Non è una prova: è il processo delle azioni con una shell finta che non risponde mai.
#[test]
fn figlio_con_la_shell_ferma() {
    let Some(base) = std::env::var_os(FERMO) else { return };
    processo_intero(Path::new(&base), Box::new(Muta), Duration::from_millis(200), io::stdout().lock());
}

struct Muta;

impl Shell for Muta {
    fn cestina(&self, _: &Path, _: &Atteso) -> Box<dyn Risposta> {
        let (manda, risposta) = mpsc::channel();
        // Un thread fermo, come quello di una finestra aperta.
        std::thread::spawn(move || {
            let _manda: mpsc::Sender<Esito> = manda;
            loop {
                std::thread::park();
            }
        });
        Box::new(risposta)
    }
    fn rimetti(&self, _: &Path, _: &Path, _: &Atteso) -> Esito {
        panic!("non si rimette niente")
    }
}

/// Una shell che risponde subito «No».
struct DiceDiNo;

impl Shell for DiceDiNo {
    fn cestina(&self, _: &Path, _: &Atteso) -> Box<dyn Risposta> {
        pronta(Err(Motivo::SenzaRisposta.into()))
    }
    fn rimetti(&self, _: &Path, _: &Path, _: &Atteso) -> Esito {
        panic!("non si rimette niente")
    }
}

/// Uno stdout che nessuno legge più: pieno, non torna. Succede alla voce 1.
struct Pieno(io::StdoutLock<'static>);

impl Write for Pieno {
    fn write(&mut self, riga: &[u8]) -> io::Result<usize> {
        if let Ok(EventoAzione::Rifiutato { indice: 1, .. }) = evento_azione_da_riga(std::str::from_utf8(riga).unwrap()) {
            loop {
                std::thread::park();
            }
        }
        self.0.write(riga)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Non sono prove: sono i due processi di `si_esce_se_nessuno_legge`.
#[test]
fn figlio_che_nessuno_legge_shell_ferma() {
    let Some(base) = std::env::var_os(FERMO) else { return };
    processo_intero(Path::new(&base), Box::new(Muta), Duration::from_millis(200), Pieno(io::stdout().lock()));
}

#[test]
fn figlio_che_nessuno_legge_dopo_un_no() {
    let Some(base) = std::env::var_os(FERMO) else { return };
    processo_intero(Path::new(&base), Box::new(DiceDiNo), ATTESA_SHELL, Pieno(io::stdout().lock()));
}

/// Mentre si dice degli altri file lo stdout si riempie: il processo esce lo stesso, e ciò che era successo è nella ricevuta.
#[test]
fn si_esce_se_nessuno_legge() {
    for figlio in ["prove::figlio_che_nessuno_legge_shell_ferma", "prove::figlio_che_nessuno_legge_dopo_un_no"] {
        let b = Banco::nuovo();
        let (uno, due, tre) = (b.doc("uno", "1"), b.doc("due", "2"), b.doc("tre", "3"));
        let (eventi, scritte, codice) = segui(figlio, &b, b.installer(&[&uno, &due, &tre]));
        let no = |i| no(i, Motivo::SenzaRisposta);
        assert_eq!(eventi, [EventoAzione::Pronto { versione: VERSIONE }, comincio(0), no(0)]);
        assert_eq!((scritte, codice), (vec![no(0), no(1)], Some(1)));
        assert!(uno.exists() && due.exists() && tre.exists());
    }
}

/// Uno stdout rotto: gli altri file finiscono lo stesso tutti nella ricevuta, che isola legge quando si riapre.
#[test]
fn gli_altri_nella_ricevuta_anche_se_nessuno_legge() {
    struct Rotto(Uscita);
    impl Write for Rotto {
        fn write(&mut self, riga: &[u8]) -> io::Result<usize> {
            let rifiutato = matches!(evento_azione_da_riga(std::str::from_utf8(riga).unwrap()), Ok(EventoAzione::Rifiutato { .. }));
            if rifiutato { Err(io::ErrorKind::BrokenPipe.into()) } else { self.0.write(riga) }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut b = Banco::nuovo();
    let (uno, due, tre) = (b.doc("uno", "1"), b.doc("due", "2"), b.doc("tre", "3"));
    b.lenta(|_, _| vec![]);
    let (_, finito) = b.esegui_su(&b.installer(&[&uno, &due, &tre]), &mut Rotto(b.uscita.clone()));
    assert_eq!((finito, b.ricevuta.borrow().clone()), (false, [0, 1, 2].map(|i| no(i, Motivo::SenzaRisposta)).to_vec()));
}

/// Il processo esce da solo anche se il thread della shell è fermo, e solo allora il file torna libero.
#[test]
fn si_esce_con_la_shell_ferma() {
    let b = Banco::nuovo();
    let (uno, due) = (b.doc("uno", "1"), b.doc("due", "2"));
    let eventi = segui_il_processo("prove::figlio_con_la_shell_ferma", &b, b.installer(&[&uno, &due]));
    assert_eq!(eventi, [EventoAzione::Pronto { versione: VERSIONE }, comincio(0), no(0, Motivo::SenzaRisposta), no(1, Motivo::SenzaRisposta)]);
    assert_eq!((letto(&uno), letto(&due)), ("1".into(), "2".into()));
    fs::remove_file(&uno).unwrap();
}

// ---- Qualcuno tocca il file mentre la shell lavora

/// Un programma salva: rinomina il vecchio, o lo toglie, e ne mette uno nuovo con lo stesso nome. Il nuovo non si tocca.
#[test]
fn scambiato_prima_della_shell() {
    for resta_il_vecchio in [true, false] {
        let mut b = Banco::nuovo();
        let (f, altro) = (b.doc("a", "vecchio"), b.doc("altro", "x"));
        let o = b.installer(&[&f, &altro]);
        let vecchio = b.base.join(r"documenti\a.bak");
        let di_lato = vecchio.clone();
        b.prima_della_shell(move |p| {
            if p.ends_with("a") {
                if resta_il_vecchio { fs::rename(p, &di_lato).unwrap() } else { fs::remove_file(p).unwrap() }
                fs::write(p, "appena salvato").unwrap();
            }
        });
        let eventi = b.fai(&o);
        let atteso = if resta_il_vecchio { no_ed_e_in(0, Motivo::Cambiato, &vecchio, Some("vecchio")) } else { no(0, Motivo::Sostituito) };
        // Un veto non si riprova, e gli altri vanno avanti.
        assert_eq!((&eventi[..2], eventi.len(), b.chiamate.get()), (&[comincio(0), atteso][..], 4, 2));
        assert_eq!((letto(&f), vecchio.exists(), altro.exists()), ("appena salvato".into(), resta_il_vecchio, false));
    }
}

/// Un errore si riprova, un veto no, qualunque sia il motivo.
#[test]
fn un_veto_non_si_riprova() {
    for (veto, chiamate) in [(false, 2), (true, 1)] {
        for motivo in [Motivo::InUso, Motivo::NonRiuscito] {
            let mut b = Banco::nuovo();
            let f = b.doc("a", "x");
            b.shell(Box::new(move |_, _, _| Err(Fallita { motivo, veto })), Box::new(|_, _, _| panic!("non si rimette niente")));
            assert_eq!((b.fai(&b.installer(&[&f])), b.chiamate.get()), (vec![comincio(0), no(0, motivo)], chiamate));
        }
    }
}

/// La shell vuole il file chiuso, e subito prima che lo tocchi un programma ci scrive: il veto vede la data.
#[test]
fn scritto_prima_della_shell() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "vecchio");
    b.shell(
        Box::new(|p, c, atteso| {
            fs::write(p, "nuovo!!").map_err(|_| Motivo::InUso)?;
            veto(Mossa::Cestina, p, atteso)?;
            Ok(nel_cestino_finto(p, c)?)
        }),
        Box::new(|_, _, _| panic!("non si rimette niente")),
    );
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), no(0, Motivo::Cambiato)]);
    assert_eq!((letto(&f), b.chiamate.get()), ("nuovo!!".into(), 2));
}

/// Scritto dopo il veto: è già nel Cestino, e torna dov'era.
#[test]
fn scritto_durante_la_mossa() {
    for posto_occupato in [false, true] {
        let mut b = Banco::nuovo();
        let f = b.doc("a", "vecchio");
        b.cestina_cosi(move |p, c| {
            fs::write(p, "nuovo!!").map_err(|_| Motivo::InUso)?;
            let dove = nel_cestino_finto(p, c)?;
            if posto_occupato {
                fs::write(p, "un altro").unwrap();
            }
            Ok(dove)
        });
        let nel_cestino = b.base.join(r"cestino-finto\$Ra");
        let (atteso, qui) = if posto_occupato { (no_ed_e_in(0, Motivo::Cambiato, &nel_cestino, Some("nuovo!!")), "un altro") } else { (no(0, Motivo::Cambiato), "nuovo!!") };
        assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), atteso]);
        assert_eq!((letto(&f), nel_cestino.exists()), (qui.to_owned(), posto_occupato));
        if posto_occupato {
            assert_eq!(letto(&nel_cestino), "nuovo!!");
        }
    }
}

/// Se nel posto nuovo non si riesce a rileggerlo, non si dice `Fatto`: si dice dov'è.
#[test]
fn non_si_rilegge_nel_posto_nuovo() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    let tenuto = Rc::new(RefCell::new(None));
    let presa = tenuto.clone();
    b.cestina_cosi(move |p, c| {
        // Al secondo tentativo, col file chiuso: chi lo apre in scrittura non lo lascia più.
        let aperto = File::options().read(true).append(true).open(p).map_err(|_| Motivo::InUso)?;
        *presa.borrow_mut() = Some(aperto);
        nel_cestino_finto(p, c)
    });
    let nel_cestino = b.base.join(r"cestino-finto\$Ra");
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), no_ed_e_in(0, Motivo::NonRiuscito, &nel_cestino, None)]);
    drop(tenuto.take());
}

/// R42: dov'è finito si scrive nella ricevuta prima di rileggerlo, che può volerci secondi. isola lo sa solo dall'esito.
#[test]
fn posto_scritto_prima_di_rileggere() {
    let mosso = |ora_in: &Path| EventoAzione::Mosso { indice: 0, ora_in: testo(ora_in) };
    let mut b = Banco::nuovo();
    let (f, nel_cestino) = (b.doc("a", "x"), b.base.join(r"cestino-finto\$Ra"));
    let p = prova(&f);
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), fatto(0, &nel_cestino, &p)]);
    assert_eq!(*b.ricevuta.borrow(), [mosso(&nel_cestino), fatto(0, &nel_cestino, &p)]);
    assert_eq!(b.fai(&b.rimetti(&nel_cestino, &f, true)), [comincio(0), fatto(0, &f, &p)]);
    assert_eq!(*b.ricevuta.borrow(), [mosso(&f), fatto(0, &f, &p)]);
    // Non si riesce a rileggerlo: il posto era già scritto.
    invecchia(&f, SystemTime::now() - TRE_GIORNI);
    let tenuto = Rc::new(RefCell::new(None));
    let presa = tenuto.clone();
    b.cestina_cosi(move |p, c| {
        *presa.borrow_mut() = Some(File::options().read(true).append(true).open(p).map_err(|_| Motivo::InUso)?);
        nel_cestino_finto(p, c)
    });
    let no = no_ed_e_in(0, Motivo::NonRiuscito, &nel_cestino, None);
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), no.clone()]);
    assert_eq!(*b.ricevuta.borrow(), [mosso(&nel_cestino), no]);
    drop(tenuto.take());
}

/// Nel posto nuovo c'è un file uguale, ma non è lui.
#[test]
fn riguarda_vuole_proprio_lui() {
    let b = Banco::nuovo();
    let (f, copia) = (b.doc("a", "uguale"), b.doc("copia", "uguale"));
    let preso = prendi_provato(&b.a, &b.richiesta(), &prova(&f), Presa::Cestino, None).unwrap_or_else(|m| panic!("{m:?}"));
    assert_eq!(riguarda(&preso, &copia, true), Err(Motivo::NonRiuscito.into()));
    assert!(copia.exists());
}

/// Un antivirus che tiene il file per un attimo non basta a fallire.
#[test]
fn riapre_dopo_un_attimo() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let tenuto = apri(&f, GENERIC_READ.0, 0, 0).unwrap();
    let chi = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(tenuto);
    });
    assert!(riapri(&f).is_ok());
    chi.join().unwrap();
}

/// Fra il veto e la mossa la shell ha tolto un file mai controllato: si dice dov'è.
#[test]
fn la_shell_ne_toglie_un_altro() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "vecchio");
    let di_lato = b.base.join(r"documenti\a.bak");
    b.cestina_cosi(move |p, c| {
        fs::rename(p, &di_lato).unwrap();
        fs::write(p, "appena salvato").unwrap();
        nel_cestino_finto(p, c)
    });
    let nel_cestino = b.base.join(r"cestino-finto\$Ra");
    assert_eq!(b.fai(&b.installer(&[&f])), [comincio(0), no_ed_e_in(0, Motivo::Cambiato, &nel_cestino, Some("appena salvato"))]);
    assert_eq!(letto(&nel_cestino), "appena salvato");
}

/// Lo stesso, ma quel file la shell lo ha eliminato per sempre: si dice, e il Cestino non si usa più.
#[test]
fn la_shell_ne_elimina_un_altro() {
    let mut b = Banco::nuovo();
    let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
    let vecchio = b.base.join(r"documenti\a.bak");
    let di_lato = vecchio.clone();
    b.cestina_cosi(move |p, _| {
        fs::rename(p, &di_lato).unwrap();
        fs::write(p, "appena salvato").unwrap();
        fs::remove_file(p).unwrap();
        Err(Motivo::EliminatoPerSempre)
    });
    let attesi = [comincio(0), no_ed_e_in(0, Motivo::EliminatoPerSempre, &vecchio, Some("vecchio")), no(1, Motivo::SenzaCestino)];
    assert_eq!(b.fai(&b.installer(&[&f, &due])), attesi);
    assert!(due.exists() && b.chiamate.get() == 1);
}

/// Il nostro non c'è più e al suo posto c'è un altro file: senza un veto non si può dire che la shell non c'entri.
#[test]
fn sostituito_senza_un_veto() {
    let mut b = Banco::nuovo();
    let (f, due) = (b.doc("a", "vecchio"), b.doc("due", "2"));
    b.cestina_cosi(|p, _| {
        fs::remove_file(p).unwrap();
        fs::write(p, "appena salvato").unwrap();
        Err(Motivo::NonRiuscito)
    });
    let attesi = [comincio(0), no(0, Motivo::EliminatoPerSempre), no(1, Motivo::SenzaCestino)];
    assert_eq!(b.fai(&b.installer(&[&f, &due])), attesi);
    assert_eq!((letto(&f), due.exists()), ("appena salvato".into(), true));
}

/// Il Cestino si svuota fra la mossa e la rilettura.
#[test]
fn eliminato_prima_di_rileggerlo() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    let mut preso = prendi_provato(&b.a, &b.richiesta(), &prova(&f), Presa::Cestino, None).unwrap_or_else(|m| panic!("{m:?}"));
    preso.allenta().unwrap_or_else(|m| panic!("{m:?}"));
    let ora = nel_cestino_finto(&f, &b.base.join("cestino-finto")).unwrap();
    fs::remove_file(&ora).unwrap();
    assert_eq!(riguarda(&preso, &ora, true), Err(Motivo::EliminatoPerSempre.into()));
}

/// Non si sa più dov'è: gli altri non si toccano.
#[test]
fn posto_sconosciuto_ferma_il_lotto() {
    let mut b = Banco::nuovo();
    let due = b.doc("due", "2");
    let strano = format!(r"\\?\{}", testo(&b.base.join("strano.")));
    let li = strano.clone();
    // Se la shell dice di avere eliminato qualcosa si dice anche quello.
    for (racconto, motivo, altri) in [(Ok(li.into()), Motivo::NonRiuscito, Motivo::NonRiuscito), (Err(Motivo::EliminatoPerSempre), Motivo::EliminatoPerSempre, Motivo::SenzaCestino)] {
        let (li, uno) = (strano.clone(), b.doc("uno", "1"));
        b.cestina_cosi(move |p, _| {
            fs::rename(p, &li).unwrap();
            racconto.clone()
        });
        let perso = EventoAzione::Rifiutato { indice: 0, motivo, ora_in: None, impronta: None, byte: None, perso: true };
        assert_eq!(b.fai(&b.installer(&[&uno, &due])), [comincio(0), perso, no(1, altri)]);
        assert!(due.exists() && b.chiamate.take() == 1);
        fs::remove_file(&strano).unwrap();
    }
}

// ---- Le `AppData` degli altri

#[test]
fn appdata_degli_altri() {
    let mut b = Banco::nuovo();
    let f = b.file(r"documenti\dati-spostati\programma\a", "x");
    let profili = b.base.join("profili");
    for p in [r"profili\primo\AppData", r"profili\secondo"] {
        fs::create_dir_all(b.base.join(p)).unwrap();
    }
    giunzione(&profili.join(r"primo\AppData\Local"), &b.base.join(r"documenti\dati-spostati"));
    let elenco = vec![profili.join("primo"), profili.join("secondo"), profili.join("manca")];
    let vietate = altre_appdata(Ok(elenco), sistema::percorso_risolto).unwrap();
    assert_eq!(vietate, [profili.join(r"primo\AppData"), b.base.join(r"documenti\dati-spostati")]);
    let o = b.installer(&[&f]);
    b.a.sistema = Ok(vietate);
    b.rifiuta(&o, Motivo::FuoriPerimetro);
    // Se non si sa quali sono i profili, niente da nessuna parte.
    b.a.sistema = altre_appdata(Err(io::ErrorKind::PermissionDenied.into()), sistema::percorso_risolto);
    b.rifiuta(&b.installer(&[&b.doc("a", "x")]), Motivo::FuoriPerimetro);
    b.rifiuta(&b.sposta(&[&b.doc("c", "x")], "archivio"), Motivo::FuoriPerimetro);
    b.rifiuta(&b.rimetti(&b.di_adesso(r"cestino-finto\$Rb"), &b.base.join(r"documenti\b"), true), Motivo::FuoriPerimetro);
}

// ---- Spostare

#[test]
fn cartella_di_arrivo_creata() {
    let b = Banco::nuovo();
    let f = b.doc("a.pdf", "x");
    let p = prova(&f);
    // Anche fuori da ciò che si legge.
    let dove = b.base.join(r"archivio\2026\vari\a.pdf");
    assert_eq!(b.fai(&b.sposta(&[&f], r"archivio\2026\vari")), [comincio(0), fatto(0, &dove, &p)]);
    assert_eq!((letto(&dove), f.exists(), b.chiamate.get()), ("x".into(), false, 0));
    assert_eq!(prova(&dove).modificato, p.modificato);
}

#[test]
fn mai_sopra_un_altro() {
    let b = Banco::nuovo();
    let (f, altro) = (b.doc("a", "mio"), b.file(r"archivio\a", "altro"));
    b.rifiuta(&b.sposta(&[&f], "archivio"), Motivo::EsisteGia);
    // Sopra sé stesso.
    b.rifiuta(&b.sposta(&[&f], "documenti"), Motivo::EsisteGia);
    // Due file con lo stesso nome nello stesso ordine.
    let (c, d) = (b.doc("c/n", "1"), b.doc("d/n", "2"));
    let eventi = b.fai(&b.sposta(&[&c, &d], "archivio"));
    assert_eq!((eventi.len(), &eventi[2]), (3, &no(1, Motivo::EsisteGia)));
    assert_eq!((letto(&f), letto(&altro), letto(&d)), ("mio".into(), "altro".into(), "2".into()));
}

/// Nato fra il controllo e la rinomina: `esiste` non lo vede, Windows sì.
#[test]
fn mai_sopra_un_altro_nato_adesso() {
    let mut b = Banco::nuovo();
    let (f, altro) = (b.doc("a", "mio"), b.file(r"archivio\a", "altro"));
    let nascosto = altro.clone();
    let vero = std::mem::replace(&mut b.a.esiste, Box::new(|_| Ok(false)));
    b.a.esiste = Box::new(move |p| if p == nascosto { Ok(false) } else { vero(p) });
    assert_eq!(b.fai(&b.sposta(&[&f], "archivio")), [comincio(0), no(0, Motivo::EsisteGia)]);
    assert_eq!((letto(&f), letto(&altro)), ("mio".into(), "altro".into()));
}

#[test]
fn altro_volume() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    fs::create_dir(b.base.join("altro-disco")).unwrap();
    b.rifiuta(&b.sposta(&[&f], r"altro-disco\nuova"), Motivo::AltroDisco);
    assert!(f.exists() && !b.base.join(r"altro-disco\nuova").exists());
}

#[test]
fn arrivo_nel_cloud_rifiutato() {
    let b = Banco::nuovo();
    let f = b.doc("a", "x");
    for c in ["cloud-finto", "chissa", "segnata"] {
        fs::create_dir(b.base.join(c)).unwrap();
    }
    b.rifiuta(&b.sposta(&[&f], r"cloud-finto\nuova"), Motivo::NelCloud);
    b.rifiuta(&b.sposta(&[&f], "chissa"), Motivo::NelCloud);
    let mut lotto = b.lotto(&[&f], None);
    lotto.perimetro.cloud = vec![testo(&b.base.join("segnata"))];
    b.rifiuta(&Ordine::Sposta { lotto, dove: testo(&b.base.join(r"segnata\nuova")) }, Motivo::NelCloud);
    assert!(f.exists() && !b.base.join(r"cloud-finto\nuova").exists());
}

#[test]
fn arrivo_fuori_perimetro() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    for c in ["vera", r"progetto\.git", "montato", "esclusa"] {
        fs::create_dir_all(b.base.join(c)).unwrap();
    }
    giunzione(&b.base.join("finta"), &b.base.join("vera"));
    for dove in ["finta", r"finta\nuova", r"progetto\nuova", r"nuova\.git", r"montato\nuova", r"cestino-finto\nuova", "punto.", r"a\..\b", r"vera\nul"] {
        b.rifiuta(&b.sposta(&[&f], dove), Motivo::FuoriPerimetro);
    }
    let mut lotto = b.lotto(&[&f], None);
    lotto.perimetro.escluse = vec![testo(&b.base.join("esclusa"))];
    b.rifiuta(&Ordine::Sposta { lotto, dove: testo(&b.base.join(r"esclusa\nuova")) }, Motivo::FuoriPerimetro);
    // Vietata per nome anche se non c'è ancora.
    let o = b.sposta(&[&f], r"nuova\AppData\x");
    b.a.sistema = Ok(vec![r"*:\nome-inventato".into(), b.base.join("nuova")]);
    b.rifiuta(&o, Motivo::FuoriPerimetro);
    assert!(f.exists() && !b.base.join("nuova").exists() && !b.base.join(r"vera\nuova").exists());
}

/// Una cartella appena creata porta altrove prima che ci si metta il file.
#[test]
fn arrivo_diventato_giunzione() {
    let mut b = Banco::nuovo();
    let f = b.doc("a", "x");
    fs::create_dir(b.base.join("vera")).unwrap();
    let (nuova, vera) = (b.base.join("nuova"), b.base.join("vera"));
    let prima = std::mem::replace(&mut b.a.esiste, Box::new(|_| Ok(false)));
    let (qui, uscita) = (nuova.clone(), b.uscita.clone());
    b.a.esiste = Box::new(move |p| {
        // Dopo `Comincio`, alla prima domanda, qualcun altro mette lì una giunzione, ma la risposta è ancora «non c'è».
        if p == qui && !uscita.eventi().is_empty() && !qui.exists() {
            giunzione(&qui, &vera);
            return Ok(false);
        }
        prima(p)
    });
    assert_eq!(b.fai(&b.sposta(&[&f], "nuova")), [comincio(0), no(0, Motivo::FuoriPerimetro)]);
    assert!(f.exists() && !b.base.join(r"vera\a").exists());
}

// ---- Rimettere

impl Banco {
    fn rimetti(&self, ora: &Path, era: &Path, nel_cestino: bool) -> Ordine {
        let p = prova(ora);
        let voce = DaRimettere { ora_in: p.percorso, era_in: testo(era), byte: p.byte, impronta: p.impronta.unwrap(), nel_cestino };
        Ordine::Rimetti { voci: vec![voce], perimetro: self.richiesta() }
    }

    /// Un file di adesso: da rimettere va bene lo stesso.
    fn di_adesso(&self, dove: &str) -> PathBuf {
        let f = self.file(dove, "x");
        invecchia(&f, SystemTime::now());
        f
    }
}

#[test]
fn rimetti_dal_cestino_e_da_un_altra_cartella() {
    let b = Banco::nuovo();
    let era = b.base.join(r"documenti\sotto\a.pdf");
    let ora = b.di_adesso(r"cestino-finto\$Ra.pdf");
    let p = prova(&ora);
    // La cartella d'origine non c'è più: si ricrea.
    assert_eq!(b.fai(&b.rimetti(&ora, &era, true)), [comincio(0), fatto(0, &era, &p)]);
    assert_eq!((letto(&era), b.chiamate.get()), ("x".into(), 1));
    let altra = b.base.join("a.pdf");
    assert_eq!(b.fai(&b.rimetti(&era, &altra, false)), [comincio(0), fatto(0, &altra, &p)]);
    assert_eq!((letto(&altra), era.exists(), b.chiamate.get()), ("x".into(), false, 1));
}

#[test]
fn rimetti_non_copre_un_file_nato_dopo() {
    let mut b = Banco::nuovo();
    let era = b.doc("a", "nato dopo");
    for nel_cestino in [true, false] {
        let ora = b.di_adesso(if nel_cestino { r"cestino-finto\$Ra" } else { r"archivio\a" });
        b.rifiuta(&b.rimetti(&ora, &era, nel_cestino), Motivo::EsisteGia);
        assert!(ora.exists());
    }
    // Nato proprio adesso: la shell gli dà un altro nome accanto, e si dice quello vero.
    let ora = b.di_adesso(r"cestino-finto\$Ra");
    let o = b.rimetti(&ora, &b.base.join(r"documenti\b"), true);
    b.shell(Box::new(|_, _, _| panic!("non si cestina")), Box::new(|da, a, _| {
        fs::write(a, "nato adesso").unwrap();
        let accanto = a.with_file_name("b (2)");
        fs::rename(da, &accanto).unwrap();
        Ok(accanto)
    }));
    let p = prova(&ora);
    assert_eq!(b.fai(&o), [comincio(0), fatto(0, &b.base.join(r"documenti\b (2)"), &p)]);
    assert_eq!((letto(&era), letto(&b.base.join(r"documenti\b"))), ("nato dopo".into(), "nato adesso".into()));
}

/// Il nome chiesto è già preso, e la shell indica quello invece del nostro: conta dov'è il nostro.
#[test]
fn rimettendo_la_shell_indica_un_altro() {
    for dove in ["accanto", "fermo", "di lato"] {
        let mut b = Banco::nuovo();
        let (ora, era) = (b.di_adesso(r"cestino-finto\$Ra"), b.base.join(r"documenti\a"));
        let (o, p) = (b.rimetti(&ora, &era, true), prova(&ora));
        b.shell(Box::new(|_, _, _| panic!("non si cestina")), Box::new(move |da, a, _| {
            fs::write(a, "nato adesso").unwrap();
            match dove {
                "accanto" => fs::rename(da, a.with_file_name("a (2)")).unwrap(),
                "di lato" => fs::rename(da, da.with_file_name("$Rb")).unwrap(),
                _ => {}
            }
            Ok(a.into())
        }));
        let atteso = match dove {
            "accanto" => fatto(0, &b.base.join(r"documenti\a (2)"), &p),
            "di lato" => no_ed_e_in(0, Motivo::NonRiuscito, &b.base.join(r"cestino-finto\$Rb"), Some("x")),
            _ => no(0, Motivo::NonRiuscito),
        };
        assert_eq!(b.fai(&o), [comincio(0), atteso], "{dove}");
        assert_eq!(letto(&era), "nato adesso");
    }
}

/// Scritto mentre torna: resta dov'era in origine, dove lo si vede, e lo si dice.
#[test]
fn rimesso_ma_scritto_intanto() {
    let mut b = Banco::nuovo();
    let (ora, era) = (b.di_adesso(r"cestino-finto\$Ra"), b.base.join(r"documenti\a"));
    let o = b.rimetti(&ora, &era, true);
    b.shell(Box::new(|_, _, _| panic!("non si cestina")), Box::new(|da, a, _| {
        fs::write(da, "y").map_err(|_| Motivo::InUso)?;
        fs::rename(da, a).unwrap();
        Ok(a.into())
    }));
    assert_eq!(b.fai(&o), [comincio(0), no_ed_e_in(0, Motivo::Cambiato, &era, Some("y"))]);
    assert_eq!(letto(&era), "y");
}

#[test]
fn rimetti_solo_cio_che_era() {
    let b = Banco::nuovo();
    let era = b.base.join(r"documenti\a");
    let ora = b.di_adesso(r"cestino-finto\$Ra");
    let con = |motivo, cambia: &dyn Fn(&mut DaRimettere, &mut Richiesta)| {
        let mut o = b.rimetti(&ora, &era, true);
        let Ordine::Rimetti { voci, perimetro } = &mut o else { unreachable!() };
        cambia(&mut voci[0], perimetro);
        b.rifiuta(&o, motivo);
    };
    con(Motivo::Cambiato, &|v, _| v.impronta = "0".repeat(64));
    con(Motivo::Cambiato, &|v, _| v.byte += 1);
    con(Motivo::Sparito, &|v, _| v.ora_in.push('x'));
    con(Motivo::FuoriPerimetro, &|v, _| v.nel_cestino = false);
    con(Motivo::FuoriPerimetro, &|v, _| v.era_in = "a".into());
    con(Motivo::FuoriPerimetro, &|v, _| v.era_in = r"C:\".into());
    con(Motivo::FuoriPerimetro, &|_, r| r.escluse = r.radici.clone());
    con(Motivo::NelCloud, &|_, r| r.cloud = r.radici.clone());
    con(Motivo::FuoriPerimetro, &|v, _| v.era_in = v.era_in.replace(r"\a", r"\.git\a"));
    assert!(ora.exists());
    // Un file fuori dal Cestino non si fa passare per uno del Cestino.
    let fuori = b.di_adesso(r"archivio\a");
    b.rifiuta(&b.rimetti(&fuori, &era, true), Motivo::FuoriPerimetro);
    let nel_cloud = b.di_adesso(r"cloud-finto\a");
    b.rifiuta(&b.rimetti(&nel_cloud, &era, false), Motivo::NelCloud);
}

// ---- La shell vera: solo su GitHub Actions

mod gira {
    use super::*;
    use crate::cestino::{Letture, LettureVere, Ramo, BITBUCKET};
    use std::sync::{Mutex, MutexGuard};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_CREATED_NEW_KEY,
        REG_DWORD, REG_OPTION_NON_VOLATILE,
    };

    const FIGLIO: &str = "AZIONI_PROVA_SHELL";

    fn di(cosa: &str) {
        let _ = io::stderr().write_all(format!("\n{cosa}\n").as_bytes());
    }

    /// `None` = saltata. Una per volta: le impostazioni del Cestino sono di tutti.
    fn solo_su_github() -> Option<MutexGuard<'static, ()>> {
        static UNA: Mutex<()> = Mutex::new(());
        let gira = std::env::var_os("CI").is_some();
        let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (usa il Cestino vero)" };
        di(&format!("{che_cosa}: {}", std::thread::current().name().unwrap_or_default()));
        gira.then(|| UNA.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Conta le chiamate alla shell vera: una = ha lavorato col file aperto, due = l'ha voluto chiuso.
    struct Contata(Rc<Cell<u32>>);

    impl Shell for Contata {
        fn cestina(&self, p: &Path, atteso: &Atteso) -> Box<dyn Risposta> {
            self.0.set(self.0.get() + 1);
            ShellVera::nuova().cestina(p, atteso)
        }
        fn rimetti(&self, da: &Path, a: &Path, atteso: &Atteso) -> Esito {
            self.0.set(self.0.get() + 1);
            ShellVera::nuova().rimetti(da, a, atteso)
        }
    }

    /// Un banco col Cestino e la shell veri.
    fn vero() -> Banco {
        let mut b = Banco::nuovo();
        let a = Ambiente::vero();
        assert!(a.sistema.is_ok(), "l'elenco dei profili non si legge");
        b.a.nel_cestino = a.nel_cestino;
        b.a.posto = a.posto;
        b.a.nell_elenco = a.nell_elenco;
        b.a.shell = Box::new(Contata(b.chiamate.clone()));
        b
    }

    fn strada(b: &Banco, cosa: &str) {
        di(&format!("STRADA ({cosa}): {}", if b.chiamate.take() == 1 { "file aperto" } else { "file chiuso all'ultimo" }));
    }

    #[track_caller]
    fn arrivo(eventi: &[EventoAzione]) -> PathBuf {
        let [EventoAzione::Comincio { .. }, EventoAzione::Fatto { ora_in, .. }] = eventi else { panic!("{eventi:?}") };
        ora_in.into()
    }

    #[test]
    fn nel_cestino_e_ritorno_identico() {
        let Some(_uno) = solo_su_github() else { return };
        let b = vero();
        let f = b.doc("pagina.html", "contenuto inventato");
        let collegata = b.doc("pagina_files/a.txt", "non toccare");
        let data = fs::metadata(&f).unwrap().modified().unwrap();
        fs::write(format!("{}:Zone.Identifier", testo(&f)), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        invecchia(&f, data);
        let prima = prova(&f);
        let nel_cestino = arrivo(&b.fai(&b.installer(&[&f])));
        strada(&b, "cestinare");
        assert!(!f.exists() && ha(&nel_cestino, "$Recycle.Bin") && nel_cestino.exists());
        assert_eq!(letto(&collegata), "non toccare");
        assert_eq!(arrivo(&b.fai(&b.rimetti(&nel_cestino, &f, true))), f);
        strada(&b, "rimettere");
        assert_eq!((prova(&f), fs::metadata(&f).unwrap().modified().unwrap()), (prima, data));
        assert!(letto(Path::new(&format!("{}:Zone.Identifier", testo(&f)))).contains("ZoneId=3"));
        assert!(!nel_cestino.exists());
        let nota = nel_cestino.with_file_name(nel_cestino.file_name().unwrap().to_str().unwrap().replacen("$R", "$I", 1));
        di(&format!("NOTA DEL CESTINO dopo il ritorno: {}", if nota.exists() { "resta" } else { "tolta" }));
    }

    /// La shell da sola, senza i controlli prima: non copre comunque chi c'è già.
    #[test]
    fn ripristino_su_un_nome_esistente() {
        let Some(_uno) = solo_su_github() else { return };
        let b = vero();
        let f = b.doc("a.txt", "mio");
        let nel_cestino = arrivo(&b.fai(&b.installer(&[&f])));
        let altro = b.doc("a.txt", "nato dopo");
        b.rifiuta_senza_contare(&b.rimetti(&nel_cestino, &f, true), Motivo::EsisteGia);
        let esito = ShellVera::nuova().rimetti(&nel_cestino, &f, &Atteso::adesso(&nel_cestino).unwrap());
        di(&format!("RIPRISTINO SU UN NOME ESISTENTE: {}", detto(&esito)));
        assert_eq!(letto(&altro), "nato dopo");
        // Un altro nome, o il nostro veto: ogni altro errore vorrebbe dire che non si è provato niente.
        let mio = match esito {
            Ok(accanto) => accanto,
            Err(e) => {
                assert_eq!(e.motivo, Motivo::EsisteGia);
                nel_cestino
            }
        };
        assert_eq!(letto(&mio), "mio");
        assert_ne!(mio, altro);
    }

    impl Banco {
        #[track_caller]
        fn rifiuta_senza_contare(&self, o: &Ordine, motivo: Motivo) {
            assert_eq!(self.fai(o), [no(0, motivo)]);
        }
    }

    /// Un esito della shell in una parola, senza percorsi.
    fn detto(esito: &Esito) -> String {
        esito.as_ref().map_or_else(|e| format!("{:?}", e.motivo), |_| "Ok".to_owned())
    }

    /// La shell vera da sola, senza i controlli prima. Col veto intero non deve mai fermarsi a chiedere. Solo in un altro
    /// processo: se si fermasse, questo potrebbe non uscire più.
    fn da_sola(p: &Path, atteso: &Atteso) -> Esito {
        ShellVera::nuova().cestina(p, atteso).entro(Duration::from_secs(60)).expect("la shell non risponde")
    }

    /// Un'unità di rete non ha Cestino: il file resta. È il caso che ferma solo la shell.
    #[test]
    fn volume_senza_cestino() {
        let Some(_uno) = solo_su_github() else { return };
        let b = vero();
        let f = b.doc("a.txt", "x");
        let prima = prova(&f);
        let (unita, resto) = f.to_str().unwrap().split_once(":\\").unwrap();
        let in_rete = PathBuf::from(format!(r"\\localhost\{unita}$\{resto}"));
        assert!(Atteso::adesso(&in_rete).is_some(), "NON GIRA: la condivisione di prova non c'è");
        let esito = in_un_altro_processo(&in_rete);
        di(&format!("SENZA CESTINO: {esito}"));
        assert!(f.exists(), "il file non c'è più");
        assert_eq!((esito, prova(&f)), ("SenzaCestino".to_owned(), prima));
    }

    /// Un numero del registro cambiato per una prova: quando esce rimette ciò che c'era, anche se la prova fallisce.
    struct Impostazione {
        chiave: String,
        nome: &'static str,
        prima: Option<u32>,
        nuova: bool,
    }

    fn scrivi(chiave: &str, nome: &str, n: Option<u32>) -> Result<bool, u32> {
        let (mut aperta, mut com_era) = (HKEY::default(), Default::default());
        // SAFETY: i testi finiscono con uno zero, i dati sono scrivibili, e la chiave si chiude una volta sola.
        unsafe {
            let esito = RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(chiave), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut aperta, Some(&mut com_era));
            if esito != ERROR_SUCCESS {
                return Err(esito.0);
            }
            let esito = match n {
                Some(n) => RegSetValueExW(aperta, &HSTRING::from(nome), None, REG_DWORD, Some(&n.to_ne_bytes())),
                None => RegDeleteValueW(aperta, &HSTRING::from(nome)),
            };
            let _ = RegCloseKey(aperta);
            if esito == ERROR_SUCCESS || n.is_none() && esito == ERROR_FILE_NOT_FOUND { Ok(com_era == REG_CREATED_NEW_KEY) } else { Err(esito.0) }
        }
    }

    impl Impostazione {
        fn cambia(unita: &Path, nome: &'static str, n: u32) -> Self {
            let chiave = format!(r"{BITBUCKET}\Volume\{}", LettureVere.guid(unita).unwrap());
            let prima = LettureVere.numero(Ramo::Utente, &chiave, nome).unwrap();
            // Prima della scrittura: se fallisce a metà si rimette lo stesso.
            let mut questa = Self { chiave, nome, prima, nuova: false };
            questa.nuova = scrivi(&questa.chiave, nome, Some(n)).unwrap();
            questa
        }
    }

    impl Drop for Impostazione {
        fn drop(&mut self) {
            if let Err(e) = scrivi(&self.chiave, self.nome, self.prima) {
                di(&format!("IMPOSTAZIONE NON RIMESSA: {e}"));
            }
            if self.nuova {
                // SAFETY: il testo finisce con uno zero. Toglie solo la chiave creata qui, che non ne ha altre dentro.
                let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(self.chiave.as_str())) };
            }
        }
    }

    /// Non è una prova: è il processo che dà un file alla shell vera, senza i controlli prima. In un processo nuovo
    /// perché la shell può ricordarsi le impostazioni.
    #[test]
    fn figlio() {
        let Some(p) = std::env::var_os(FIGLIO).filter(|_| std::env::var_os("CI").is_some()) else { return };
        let p = Path::new(&p);
        di(&format!("{ESITO}{}", detto(&da_sola(p, &Atteso::adesso(p).unwrap()))));
    }

    const ESITO: &str = "ESITO DELLA SHELL: ";

    /// Ciò che ha stampato il figlio. `None` = niente: la prova non ha provato.
    fn esito_in(errori: &str) -> Option<String> {
        errori.lines().find_map(|r| r.strip_prefix(ESITO)).map(str::to_owned)
    }

    #[test]
    fn esito_del_figlio() {
        assert_eq!(esito_in(&format!("\naltro\r\n{ESITO}SenzaCestino\r\n")).as_deref(), Some("SenzaCestino"));
        assert_eq!(esito_in("altro\n"), None);
        assert_eq!((detto(&Err(Motivo::SenzaCestino.into())), detto(&Ok("x".into()))), ("SenzaCestino".into(), "Ok".into()));
    }

    fn in_un_altro_processo(p: &Path) -> String {
        let figlio = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "prove::gira::figlio", "--nocapture"])
            .env(FIGLIO, p)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Più di quanto aspetta `da_sola`.
        let esito = uscita_entro(figlio, Duration::from_secs(90)).expect("il processo con la shell non esce");
        let errori = String::from_utf8_lossy(&esito.stderr);
        ripeti_i_codici(&esito);
        assert!(esito.status.success(), "{errori}");
        esito_in(&errori).expect("il figlio non ha detto niente")
    }

    /// Con un'impostazione del Cestino che farebbe eliminare: i controlli prima rifiutano, e il veto della shell da sola anche, per
    /// lo stesso motivo.
    fn resta_al_suo_posto(nome: &'static str, n: u32, motivo: Motivo) {
        let b = vero();
        let f = b.doc("a.bin", &"x".repeat(3 << 20));
        let prima = prova(&f);
        // Senza l'impostazione lo stesso processo ci riesce: dopo, se rifiuta, è per quella.
        let di_controllo = b.doc("controllo.bin", &"x".repeat(3 << 20));
        assert_eq!(in_un_altro_processo(&di_controllo), "Ok");
        assert!(!di_controllo.exists());
        let unita = f.ancestors().last().unwrap().to_path_buf();
        let messa = Impostazione::cambia(&unita, nome, n);
        b.rifiuta_senza_contare(&b.installer(&[&f]), motivo);
        assert_eq!(b.chiamate.get(), 0);
        let esito = in_un_altro_processo(&f);
        drop(messa);
        di(&format!("{nome}={n}: {esito}; il file {}", if f.exists() { "resta" } else { "NON C'È PIÙ" }));
        assert!(f.exists(), "il veto non basta: {esito}");
        assert_eq!((esito, prova(&f)), (detto(&Err(motivo.into())), prima));
    }

    #[test]
    fn cestino_spento() {
        let Some(_uno) = solo_su_github() else { return };
        resta_al_suo_posto("NukeOnDelete", 1, Motivo::SenzaCestino);
    }

    #[test]
    fn capienza_ridotta() {
        let Some(_uno) = solo_su_github() else { return };
        resta_al_suo_posto("MaxCapacity", 1, Motivo::CestinoPieno);
    }

    /// Non è una prova: è il processo delle azioni con la shell vera, e i nostri due controlli del Cestino che sbagliano.
    #[test]
    fn figlio_coi_controlli_sbagliati() {
        let Some(base) = std::env::var_os(FERMO).filter(|_| std::env::var_os("CI").is_some()) else { return };
        processo_intero(Path::new(&base), Box::new(ShellVera::con_posto(|_, _| Ok(()))), Duration::from_secs(5), io::stdout().lock());
    }

    /// Né `posto` prima né quello nel veto fermano un file che non ci sta: lo ferma l'avviso di Windows. Nessuno risponde, e il
    /// processo esce da solo lasciando il file dov'è, anche dopo che la finestra è sparita con lui.
    #[test]
    fn l_avviso_di_windows_ferma_la_shell() {
        let Some(_uno) = solo_su_github() else { return };
        let b = vero();
        let (f, due) = (b.doc("a.bin", &"x".repeat(3 << 20)), b.doc("due.bin", &"y".repeat(3 << 20)));
        let prima = (prova(&f), prova(&due));
        let messa = Impostazione::cambia(f.ancestors().last().unwrap(), "MaxCapacity", 1);
        let da = Instant::now();
        let eventi = segui_il_processo("prove::gira::figlio_coi_controlli_sbagliati", &b, b.installer(&[&f, &due]));
        di(&format!("AVVISO DI WINDOWS: {eventi:?} in {} ms; il file {}", da.elapsed().as_millis(), if f.exists() { "resta" } else { "NON C'È PIÙ" }));
        assert_eq!(eventi, [EventoAzione::Pronto { versione: VERSIONE }, comincio(0), no(0, Motivo::SenzaRisposta), no(1, Motivo::SenzaRisposta)]);
        // Un attimo dopo l'uscita, con la stessa impostazione.
        std::thread::sleep(Duration::from_secs(2));
        drop(messa);
        assert_eq!((prova(&f), prova(&due)), prima);
    }
}
