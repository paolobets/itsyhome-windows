//! I programmi esterni di `rilascia`, `pubblica` e `verifica`: `git`, `gh`, `cargo` e il `tar` di Windows.
//!
//! - **Mai una shell:** gli argomenti passano come lista a un `.exe` col percorso completo. Un `.cmd` o un
//!   `.bat` passerebbe da `cmd.exe`, e non si usa.
//! - **Mai dalla cartella corrente:** `git`, `gh` e `cargo` si cercano da qui, solo nelle cartelle
//!   assolute di `PATH`; `tar` sta nella cartella di sistema, chiesta a Windows. Ai programmi che questi
//!   avviano a loro volta si dà lo stesso `PATH` ripulito e `NoDefaultCurrentDirectoryInExePath`.
//! - **L'ambiente è un elenco chiuso** (`ambiente`): la compilazione di un rilascio non eredita
//!   `RUSTFLAGS`, `RUSTC_WRAPPER`, `CARGO_PROFILE_*`, `CC`, `CL`, `SKIA_*` e simili, e i token di GitHub
//!   non arrivano agli script delle dipendenze. `git` non eredita `GIT_DIR` e simili.
//!   `rustc` riceve solo le opzioni che gli dà lo strumento (`ambiente_di_compilazione`).
//! - **Un tempo massimo** per ogni programma, e un tetto a ciò che scrive.
//! - **`CARGO_HOME` è una cartella nuova**, che dà `rilascia`: i sorgenti delle dipendenze si scaricano per
//!   quel rilascio, e non sono quelli di una cartella in cui può aver scritto un altro programma.
//! - **Le configurazioni di cargo fuori dal repository** possono cambiare che cosa si compila:
//!   `config_di_cargo` le trova, e `rilascia` si ferma. Cargo legge `.cargo/config.toml` dalla cartella in
//!   cui lavora in su, e in `CARGO_HOME`, che qui è vuota
//!   (https://doc.rust-lang.org/cargo/reference/config.html#hierarchical-structure).

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Programma {
    Git,
    Gh,
    Cargo,
    Tar,
}

impl Programma {
    pub fn nome(self) -> &'static str {
        match self {
            Programma::Git => "git",
            Programma::Gh => "gh",
            Programma::Cargo => "cargo",
            Programma::Tar => "tar",
        }
    }

    /// Quanto può durare. Una rete muta non deve lasciarlo fermo per sempre: con Ctrl+C non si pulisce.
    fn tempo(self) -> Duration {
        Duration::from_secs(60 * match self {
            Programma::Tar => 10,
            Programma::Git => 15,
            // Carica e scarica fino a 200 MiB.
            Programma::Gh => 60,
            Programma::Cargo => 240,
        })
    }
}

/// Com'è finito un programma.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uscita {
    /// Codice di uscita 0.
    pub riuscito: bool,
    pub testo: Vec<u8>,
    /// Quello che ha scritto fra gli errori; per `cargo` è vuoto, perché si vede mentre lavora.
    pub errori: String,
}

pub trait Strumenti {
    /// Esegue un programma e ne aspetta la fine. `Err` se non è nemmeno partito.
    fn esegui(&self, programma: Programma, argomenti: &[&str], cartella: &Path) -> Result<Uscita, String>;
    /// `cargo`, con la sua cartella e queste opzioni per `rustc` (`percorsi::rimappatura`).
    fn compila(&self, argomenti: &[&str], cartella: &Path, cargo_home: &Path, opzioni: &str) -> Result<Uscita, String>;
}

/// Quello che un programma scrive, se riesce. Se no, `che_cosa` non è riuscito e le sue prime parole.
pub fn chiedi(s: &dyn Strumenti, programma: Programma, argomenti: &[&str], cartella: &Path, che_cosa: &str) -> Result<Vec<u8>, String> {
    riuscita(s.esegui(programma, argomenti, cartella)?, programma, che_cosa)
}

/// Come `chiedi`, per la compilazione.
pub fn compila(s: &dyn Strumenti, argomenti: &[&str], cartella: &Path, cargo_home: &Path, opzioni: &str, che_cosa: &str) -> Result<(), String> {
    riuscita(s.compila(argomenti, cartella, cargo_home, opzioni)?, Programma::Cargo, che_cosa).map(drop)
}

fn riuscita(u: Uscita, programma: Programma, che_cosa: &str) -> Result<Vec<u8>, String> {
    if u.riuscito {
        return Ok(u.testo);
    }
    let detto = pulito(&u.errori);
    let detto: String = detto.lines().filter(|r| !r.trim().is_empty()).take(4).collect::<Vec<_>>().join(" · ").chars().take(600).collect();
    Err(format!("{che_cosa}: {} non è riuscito. {detto}", programma.nome()))
}

/// `chiedi`, come testo e senza spazi ai lati.
pub fn testo(s: &dyn Strumenti, programma: Programma, argomenti: &[&str], cartella: &Path, che_cosa: &str) -> Result<String, String> {
    let byte = chiedi(s, programma, argomenti, cartella, che_cosa)?;
    String::from_utf8(byte).map(|t| t.trim().to_owned()).map_err(|_| format!("{che_cosa}: {} ha risposto con qualcosa che non è testo.", programma.nome()))
}

/// Senza i caratteri che comandano il terminale, a capo escluso.
pub fn pulito(testo: &str) -> String {
    testo.chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

/// Le variabili che ogni programma riceve, se ci sono. Il confronto è senza maiuscole, come in Windows.
const DI_BASE: [&str; 29] = [
    "SystemRoot", "windir", "SystemDrive", "ComSpec", "PATHEXT", "OS", "TEMP", "TMP", "HOME", "HOMEDRIVE", "HOMEPATH", "USERPROFILE", "USERNAME", "USERDOMAIN",
    "COMPUTERNAME", "APPDATA", "LOCALAPPDATA", "ProgramData", "ALLUSERSPROFILE", "PUBLIC", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles",
    "CommonProgramFiles(x86)", "CommonProgramW6432", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "PROCESSOR_IDENTIFIER",
];
/// Dove sta il compilatore e quanti lavori insieme: niente che cambi ciò che si compila.
const DI_CARGO: [&str; 2] = ["RUSTUP_HOME", "CARGO_BUILD_JOBS"];
/// La rete e l'accesso. Non `GH_HOST` né `GH_REPO`: il repository si passa sempre per intero.
const DI_GIT: [&str; 5] = ["HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "SSH_AUTH_SOCK", "XDG_CONFIG_HOME"];
const DI_GH: [&str; 3] = ["GH_TOKEN", "GITHUB_TOKEN", "GH_CONFIG_DIR"];

/// L'ambiente di un programma: solo gli elenchi qui sopra, `PATH` ripulito e tre variabili nostre.
fn ambiente(programma: Programma, tutte: impl Iterator<Item = (OsString, OsString)>, path: &OsStr) -> Vec<(OsString, OsString)> {
    let sue: &[&[&str]] = match programma {
        Programma::Tar => &[&DI_BASE],
        Programma::Cargo => &[&DI_BASE, &DI_CARGO],
        Programma::Git => &[&DI_BASE, &DI_GIT],
        Programma::Gh => &[&DI_BASE, &DI_GIT, &DI_GH],
    };
    let ammessa = |nome: &OsStr| nome.to_str().is_some_and(|n| sue.concat().iter().any(|a| a.eq_ignore_ascii_case(n)));
    // Nessuna domanda a cui qui non si può rispondere.
    let nostre = [("PATH", path), ("NoDefaultCurrentDirectoryInExePath", "1".as_ref()), ("GIT_TERMINAL_PROMPT", "0".as_ref()), ("GH_PROMPT_DISABLED", "1".as_ref())];
    tutte.filter(|(nome, _)| ammessa(nome)).chain(nostre.map(|(n, v)| (n.into(), v.to_owned()))).collect()
}

/// L'ambiente di una compilazione, con la nostra `CARGO_HOME` e le nostre opzioni per `rustc`.
fn ambiente_di_compilazione(tutte: impl Iterator<Item = (OsString, OsString)>, path: &OsStr, cargo_home: &Path, opzioni: &str) -> Vec<(OsString, OsString)> {
    let mut a = ambiente(Programma::Cargo, tutte, path);
    a.push(("CARGO_HOME".into(), cargo_home.into()));
    // Vince su `RUSTFLAGS` e sul `build.rustflags` di una configurazione.
    a.push(("CARGO_ENCODED_RUSTFLAGS".into(), opzioni.into()));
    a
}

/// Se l'ambiente di una compilazione contiene la variabile `nome`, il suo valore.
pub fn per_cargo(nome: &str) -> Option<OsString> {
    let passa = DI_BASE.iter().chain(&DI_CARGO).any(|n| n.eq_ignore_ascii_case(nome));
    std::env::var_os(nome).filter(|_| passa)
}

/// Le cartelle in cui la compilazione può trovare un programma: quelle di `PATH`, e quella di sistema.
pub fn dove_cerca_cargo() -> Vec<PathBuf> {
    let corrente = std::env::current_dir().unwrap_or_default();
    cartelle(&std::env::var_os("PATH").unwrap_or_default(), &corrente).into_iter().chain(cartella_di_sistema()).collect()
}

/// Le cartelle di `PATH` in cui si cerca: assolute, e non quella corrente.
fn cartelle(path: &OsStr, corrente: &Path) -> Vec<PathBuf> {
    let vera = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    let corrente = vera(corrente);
    std::env::split_paths(path).filter(|p| p.is_absolute() && vera(p) != corrente).collect()
}

/// Il primo `<nome>.exe` in quelle cartelle.
fn trova(nome: &str, cartelle: &[PathBuf]) -> Option<PathBuf> {
    let file = format!("{nome}{}", std::env::consts::EXE_SUFFIX);
    cartelle.iter().map(|c| c.join(&file)).find(|p| p.is_file())
}

/// Le configurazioni di cargo che varrebbero per una cartella nuova dentro `cartella`.
pub fn config_di_cargo(cartella: &Path) -> Vec<PathBuf> {
    let dove = cartella.ancestors().map(|c| c.join(".cargo"));
    dove.flat_map(|c| ["config.toml", "config"].map(|f| c.join(f))).filter(|f| std::fs::symlink_metadata(f).is_ok()).collect()
}

/// Il massimo che si tiene di ciò che un programma scrive: un file del rilascio, e poco più.
const TETTO: u64 = aggiornamento::TETTO_FILE + 1024;

/// I programmi veri.
pub struct StrumentiVeri;

impl Strumenti for StrumentiVeri {
    fn esegui(&self, programma: Programma, argomenti: &[&str], cartella: &Path) -> Result<Uscita, String> {
        StrumentiVeri::lancia(programma, argomenti, cartella, None)
    }

    fn compila(&self, argomenti: &[&str], cartella: &Path, cargo_home: &Path, opzioni: &str) -> Result<Uscita, String> {
        StrumentiVeri::lancia(Programma::Cargo, argomenti, cartella, Some((cargo_home, opzioni)))
    }
}

impl StrumentiVeri {
    fn lancia(programma: Programma, argomenti: &[&str], cartella: &Path, compilazione: Option<(&Path, &str)>) -> Result<Uscita, String> {
        let nome = programma.nome();
        let corrente = std::env::current_dir().map_err(|_| "Non so qual è la cartella corrente.")?;
        let buone = cartelle(&std::env::var_os("PATH").unwrap_or_default(), &corrente);
        let eseguibile = match programma {
            Programma::Tar => cartella_di_sistema().map(|c| c.join("tar.exe")).filter(|p| p.is_file()).ok_or("Lo zip si crea e si controlla solo su Windows, col suo tar.exe.")?,
            _ => trova(nome, &buone).ok_or_else(|| format!("Non trovo {nome}: deve stare in una cartella di PATH."))?,
        };
        let path = std::env::join_paths(&buone).map_err(|_| "PATH contiene una cartella che non si può passare ad altri.")?;
        let suo = match compilazione {
            Some((cargo_home, opzioni)) => ambiente_di_compilazione(std::env::vars_os(), &path, cargo_home, opzioni),
            None => ambiente(programma, std::env::vars_os(), &path),
        };
        let limiti = Limiti { tempo: programma.tempo(), tetto: TETTO, errori_a_vista: programma == Programma::Cargo };
        avvia(nome, &eseguibile, argomenti, cartella, &suo, &limiti)
    }
}

/// Quanto un programma può durare e scrivere.
struct Limiti {
    tempo: Duration,
    tetto: u64,
    /// Gli errori vanno sullo schermo invece che in `Uscita`.
    errori_a_vista: bool,
}

/// Lancia proprio questo eseguibile, con questo ambiente e nient'altro, e ne aspetta la fine. Se dura o scrive
/// troppo lo ferma: lui, non i programmi che ha avviato.
fn avvia(nome: &str, eseguibile: &Path, argomenti: &[&str], cartella: &Path, ambiente: &[(OsString, OsString)], limiti: &Limiti) -> Result<Uscita, String> {
    let non_va = |e: std::io::Error| format!("Non riesco a usare {nome}: {e}");
    let mut comando = Command::new(eseguibile);
    comando.args(argomenti).current_dir(cartella).env_clear().envs(ambiente.iter().map(|(n, v)| (n, v)));
    comando.stdin(Stdio::null()).stdout(Stdio::piped());
    comando.stderr(if limiti.errori_a_vista { Stdio::inherit() } else { Stdio::piped() });
    let mut figlio = comando.spawn().map_err(non_va)?;
    // Ognuno col suo filo: chi riempie un tubo che nessuno legge resta fermo.
    let tetto = limiti.tetto;
    let testo = figlio.stdout.take().map(|o| in_disparte(move || {
        let mut byte = Vec::new();
        o.take(tetto + 1).read_to_end(&mut byte).map(|_| byte)
    }));
    let errori = figlio.stderr.take().map(|mut e| in_disparte(move || {
        let mut byte = Vec::new();
        e.by_ref().take(64 * 1024).read_to_end(&mut byte)?;
        // Il resto si legge e si butta.
        std::io::copy(&mut e, &mut std::io::sink()).map(|_| byte)
    }));
    let inizio = Instant::now();
    let mut letto = None;
    let stato = loop {
        if letto.is_none() {
            letto = testo.as_ref().and_then(|t| t.try_recv().ok());
        }
        let troppo = matches!(&letto, Some(Ok(byte)) if byte.len() as u64 > tetto);
        let tardi = inizio.elapsed() > limiti.tempo;
        if troppo || tardi {
            let _ = figlio.kill();
            let _ = figlio.wait();
            return Err(if troppo { format!("{nome} ha scritto troppo.") } else { format!("{nome} ci ha messo troppo tempo, e l'ho fermato.") });
        }
        match figlio.try_wait().map_err(non_va)? {
            Some(stato) => break stato,
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    // Finito lui, i tubi si chiudono; se li tiene aperti un programma che ha lasciato in giro, non si aspetta.
    const CODA: Duration = Duration::from_secs(30);
    let ancora = |r: Option<Receiver<std::io::Result<Vec<u8>>>>| match r.map(|r| r.recv_timeout(CODA)) {
        None => Ok(Vec::new()),
        Some(Ok(byte)) => byte.map_err(non_va),
        Some(Err(_)) => Err(format!("{nome} è finito, ma non riesco a leggere tutto quello che ha scritto.")),
    };
    let testo = letto.map_or_else(|| ancora(testo), |l| l.map_err(non_va))?;
    if testo.len() as u64 > tetto {
        return Err(format!("{nome} ha scritto troppo."));
    }
    let errori = ancora(errori).map(|e| String::from_utf8_lossy(&e).into_owned()).unwrap_or_default();
    Ok(Uscita { riuscito: stato.success(), testo, errori })
}

/// Il risultato di un lavoro fatto in un altro filo.
fn in_disparte<T: Send + 'static>(lavoro: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (manda, ricevi) = channel();
    std::thread::spawn(move || manda.send(lavoro()));
    ricevi
}

/// `C:\Windows\System32`, da Windows e non dall'ambiente.
#[cfg(windows)]
fn cartella_di_sistema() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut nome = [0u16; 260];
    // SAFETY: il posto è nostro, con la sua misura. Torna quante unità ha scritto; 0 o più del posto se non
    // è riuscita.
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(nome.as_mut_ptr(), nome.len() as u32) } as usize;
    (n > 0 && n < nome.len()).then(|| OsString::from_wide(&nome[..n]).into())
}

#[cfg(not(windows))]
fn cartella_di_sistema() -> Option<PathBuf> {
    None
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use aggiornamento::{FILE, FIRMA, MANIFEST, REPO};
    use serde_json::{json, Value};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    /// Il posto dello zip nelle prove: `(nome, byte)` uno dopo l'altro, in un formato che capisce solo il
    /// `tar` finto. Quello vero non si avvia mai.
    pub fn zip_finto(voci: &[(&str, &[u8])]) -> Vec<u8> {
        serde_json::to_vec(voci).unwrap()
    }

    /// L'archivio che la compilazione finta «scarica»: nome e byte.
    pub const ARCHIVIO: (&str, &[u8]) = ("skia-binaries-finto.tar.gz", b"le librerie di Skia");

    /// Il registro del build script di Skia quando tutto va bene: quello vero della 0.153.3, senza le righe
    /// `cargo:`.
    pub const REGISTRO: &str = "cargo:rerun-if-env-changed=DOCS_RS\nTRYING TO DOWNLOAD AND INSTALL SKIA BINARIES: 0.153.3/finto\n  FROM: https://github.com/rust-skia/skia-binaries/releases/download/0.153.3/skia-binaries-finto.tar.gz\nUNPACKING ARCHIVE INTO: C:\\giro\\out\\skia\nDOWNLOAD AND INSTALL SUCCEEDED\ncargo:rustc-link-lib=skia\n";

    pub const COMMIT: &str = "c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0";
    pub const ALTRO_COMMIT: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
    /// L'oggetto del tag annotato.
    pub const OGGETTO: &str = "7a97a97a97a97a97a97a97a97a97a97a97a97a97";

    /// Un rilascio su GitHub, com'è scritto da `gh`.
    #[derive(Clone)]
    pub struct SuGitHub {
        pub tag: String,
        pub bozza: bool,
        pub anteprima: bool,
        pub commit: String,
        pub latest: bool,
        /// Provvisorio finché è una bozza.
        pub indirizzo: String,
        pub file: Vec<(String, Vec<u8>)>,
        /// Cambia a ogni file sostituito.
        pub giro: u32,
        /// Se `gh` dice le impronte dei file.
        pub impronte: bool,
    }

    /// Il repository, GitHub e la compilazione, finti.
    pub struct Mondo {
        pub repo: PathBuf,
        pub origine: String,
        pub spinta: String,
        pub ramo: String,
        pub stato: String,
        pub remoto: String,
        /// I file del commit.
        pub commit: BTreeMap<String, Vec<u8>>,
        /// Quelli di `ALTRO_COMMIT`.
        pub altro_commit: BTreeMap<String, Vec<u8>>,
        /// Oggetto, commit e tipo.
        pub tag: Option<(String, String, String)>,
        pub tag_su_origin: Option<String>,
        pub github: Vec<SuGitHub>,
        pub corse: Value,
        /// Nell'ordine di `FILE`.
        pub prodotti: [Vec<u8>; 3],
        pub worktree: Option<PathBuf>,
        pub stato_del_worktree: String,
        /// `worktree add` finisce con un errore dopo averlo creato, come con un hook che non riesce.
        pub worktree_a_meta: bool,
        /// Che cosa lascia la compilazione di Skia nella sua cartella, archivio e registro: percorso e byte.
        pub archivi: Vec<(String, Vec<u8>)>,
        /// L'ultima `CARGO_HOME` data a cargo.
        pub casa: Option<PathBuf>,
        /// Se c'è, un percorso della cartella di compilazione finisce nel terzo eseguibile.
        pub scrive_la_cartella: bool,
        /// Che cosa mette `tar` nello zip al posto di ciò che gli si dà.
        pub zip: Option<Vec<u8>>,
        pub latest_sbagliato: bool,
    }

    type Azione = Box<dyn Fn(&mut Mondo)>;

    pub struct Finto {
        pub mondo: RefCell<Mondo>,
        /// Ogni comando, su una riga: programma e argomenti.
        pub comandi: RefCell<Vec<String>>,
        /// Le cartelle da cui sono partiti, nello stesso ordine.
        pub cartelle: RefCell<Vec<PathBuf>>,
        /// Il primo comando che comincia così non riesce.
        pub guasto: RefCell<Option<String>>,
        /// Non riesce il comando in questo posto della lista.
        pub guasto_al: Cell<Option<usize>>,
        /// Le opzioni per `rustc` di ogni compilazione.
        pub opzioni: RefCell<Vec<String>>,
        /// Appena prima di un comando che comincia così, una volta.
        pub prima_di: RefCell<Vec<(String, Azione)>>,
    }

    impl Finto {
        pub fn nuovo(mondo: Mondo) -> Finto {
            Finto { mondo: RefCell::new(mondo), comandi: RefCell::default(), cartelle: RefCell::default(), guasto: RefCell::default(), guasto_al: Cell::default(), opzioni: RefCell::default(), prima_di: RefCell::default() }
        }

        /// Un mondo in cui serve solo `tar`.
        pub fn solo_tar() -> Finto {
            Finto::nuovo(Mondo::di(Path::new("nessuno")))
        }

        pub fn prima_di(&self, comando: &str, azione: impl Fn(&mut Mondo) + 'static) {
            self.prima_di.borrow_mut().push((comando.to_owned(), Box::new(azione)));
        }

        pub fn visti(&self, inizio: &str) -> usize {
            self.comandi.borrow().iter().filter(|c| c.starts_with(inizio)).count()
        }

        pub fn posto(&self, inizio: &str) -> usize {
            self.comandi.borrow().iter().position(|c| c.starts_with(inizio)).unwrap_or_else(|| panic!("mai visto: {inizio}"))
        }
    }

    impl Mondo {
        pub fn di(repo: &Path) -> Mondo {
            Mondo {
                repo: repo.to_owned(),
                origine: format!("https://github.com/{REPO}.git"),
                spinta: format!("https://github.com/{REPO}.git"),
                ramo: "v3-assistente".into(),
                stato: String::new(),
                remoto: COMMIT.into(),
                commit: BTreeMap::new(),
                altro_commit: BTreeMap::new(),
                tag: None,
                tag_su_origin: None,
                github: Vec::new(),
                corse: json!([{ "status": "completed", "conclusion": "success", "headSha": COMMIT, "event": "push" }]),
                prodotti: [vec![1; 10], vec![2; 70_000], (0..90_000u32).map(|n| (n / 7) as u8).collect()],
                worktree: None,
                stato_del_worktree: String::new(),
                worktree_a_meta: false,
                archivi: vec![
                    (format!("release/build/skia-bindings/ab12/out/.cache/{}", ARCHIVIO.0), ARCHIVIO.1.to_vec()),
                    ("release/build/skia-bindings/ab12/run/stdout".into(), REGISTRO.into()),
                    ("release/build/skia-bindings/ab12/run/stderr".into(), b"fatal: not a git repository\n".to_vec()),
                ],
                scrive_la_cartella: false,
                zip: None,
                latest_sbagliato: false,
                casa: None,
            }
        }

        fn del_tag(&mut self, tag: &str) -> &mut SuGitHub {
            self.github.iter_mut().find(|r| r.tag == tag).expect("nessun rilascio con questo tag")
        }

        fn git(&mut self, a: &[&str], cartella: &Path) -> Result<Vec<u8>, String> {
            let riga = |s: &str| Ok(format!("{s}\n").into_bytes());
            let no = |s: &str| Err(s.to_owned());
            let in_worktree = self.worktree.as_deref() == Some(cartella);
            match a {
                ["rev-parse", "--show-toplevel"] => riga(self.repo.to_str().unwrap()),
                ["remote", "get-url", "--all", "origin"] => riga(&self.origine),
                ["remote", "get-url", "--push", "--all", "origin"] => riga(&self.spinta),
                ["branch", "--show-current"] => riga(&self.ramo),
                ["status", "--porcelain=v1", "-z", "--untracked-files=normal"] => Ok(if in_worktree { &self.stato_del_worktree } else { &self.stato }.clone().into_bytes()),
                ["fetch", "--no-tags", "origin"] => Ok(Vec::new()),
                ["rev-parse", "--verify", "HEAD^{commit}"] => riga(COMMIT),
                ["rev-parse", "--verify", "refs/remotes/origin/v3-assistente^{commit}"] => riga(&self.remoto),
                ["cat-file", "blob", dove] => {
                    let (commit, file) = dove.split_once(':').unwrap();
                    let suoi = if commit == COMMIT { &self.commit } else { &self.altro_commit };
                    suoi.get(file).cloned().ok_or_else(|| format!("fatal: path '{file}' does not exist"))
                }
                ["tag", "--list", tag] => Ok(self.tag.iter().flat_map(|_| format!("{tag}\n").into_bytes()).collect()),
                ["ls-remote", "origin", _] => Ok(self.tag_su_origin.iter().flat_map(|t| format!("{t}\trefs/tags/v3.1.0\n").into_bytes()).collect()),
                ["worktree", "add", "--detach", dove, COMMIT] => {
                    std::fs::create_dir(dove).unwrap();
                    std::fs::write(Path::new(dove).join(".git"), "gitdir").unwrap();
                    self.worktree = Some(dove.into());
                    if self.worktree_a_meta { no("fatal: post-checkout hook failed") } else { Ok(Vec::new()) }
                }
                ["worktree", "list", "--porcelain"] => {
                    let righe = self.worktree.iter().map(|w| format!("worktree {}\nHEAD {COMMIT}\ndetached\n\n", w.display()).replace('\\', "/"));
                    Ok(righe.collect::<String>().into_bytes())
                }
                ["worktree", "remove", dove] if self.worktree.is_none() => Err(format!("fatal: '{dove}' is not a working tree")),
                ["worktree", "remove", dove] => {
                    assert_eq!(self.worktree.take(), Some(dove.into()), "un worktree di un altro");
                    std::fs::remove_dir_all(dove).unwrap();
                    Ok(Vec::new())
                }
                ["tag", "--annotate", "--message", _, _, commit] => {
                    assert!(self.tag.is_none(), "tag già presente");
                    self.tag = Some((OGGETTO.into(), (*commit).into(), "tag".into()));
                    Ok(Vec::new())
                }
                ["cat-file", "-t", _] => self.tag.as_ref().map_or(no("fatal: Not a valid object name"), |t| riga(&t.2)),
                ["rev-parse", "--verify", "refs/tags/v3.1.0"] => self.tag.as_ref().map_or(no("fatal: Needed a single revision"), |t| riga(&t.0)),
                ["rev-parse", "--verify", "refs/tags/v3.1.0^{commit}"] => self.tag.as_ref().map_or(no("fatal: Needed a single revision"), |t| riga(&t.1)),
                ["update-ref", "-d", "refs/tags/v3.1.0", oggetto] => {
                    if self.tag.as_ref().is_none_or(|t| t.0 != *oggetto) {
                        return no("error: cannot lock ref");
                    }
                    self.tag = None;
                    Ok(Vec::new())
                }
                ["push", "--no-follow-tags", "origin", cosa] | ["push", "origin", cosa] => {
                    let (oggetto, dove) = cosa.split_once(':').unwrap();
                    assert_eq!(dove, "refs/tags/v3.1.0", "si spinge solo il tag");
                    self.tag_su_origin = Some(oggetto.into());
                    Ok(Vec::new())
                }
                altro => panic!("git {altro:?}"),
            }
        }

        fn gh(&mut self, a: &[&str], cartella: &Path) -> Result<Vec<u8>, String> {
            let repo = format!("github.com/{REPO}");
            let i = a.iter().position(|x| *x == "--repo").expect("senza --repo");
            assert_eq!(a[i + 1], repo);
            let a: Vec<&str> = a[..i].iter().chain(&a[i + 2..]).copied().collect();
            let valore = |nome: &str| a.iter().position(|x| *x == nome).map(|i| a[i + 1]);
            let json = |v: Value| Ok(v.to_string().into_bytes());
            match a[..2] {
                ["run", "list"] => {
                    assert_eq!((valore("--workflow"), valore("--commit")), (Some("v3-build.yml"), Some(COMMIT)));
                    json(self.corse.clone())
                }
                ["release", "list"] => json(self.github.iter().map(|r| json!({ "tagName": r.tag, "isDraft": r.bozza, "isLatest": r.latest })).collect()),
                ["release", "create"] => {
                    let da = a.iter().position(|x| *x == "--").unwrap() + 1;
                    let file = a[da..].iter().map(|f| ((*f).to_owned(), std::fs::read(cartella.join(f)).unwrap())).collect();
                    assert!(valore("--notes-file").is_some_and(|f| Path::new(f).is_file()));
                    let commit = valore("--target").unwrap().to_owned();
                    self.github.push(SuGitHub { tag: a[2].into(), bozza: a.contains(&"--draft"), anteprima: false, commit, latest: false, indirizzo: "https://github.com/x/releases/tag/untagged-1".into(), file, giro: 0, impronte: true });
                    Ok(b"https://github.com/x/releases/tag/untagged-1\n".to_vec())
                }
                ["release", "view"] => {
                    let r = self.del_tag(a[2]).clone();
                    let file: Vec<Value> = r.file.iter().enumerate().map(|(n, (nome, byte))| {
                        let impronta: String = ring::digest::digest(&ring::digest::SHA256, byte).as_ref().iter().map(|b| format!("{b:02x}")).collect();
                        let mut f = json!({ "name": nome, "size": byte.len(), "state": "uploaded", "id": format!("RA_{}_{n}", r.giro), "updatedAt": format!("2026-12-28T10:00:{:02}Z", r.giro) });
                        if r.impronte {
                            f["digest"] = json!(format!("sha256:{impronta}"));
                        }
                        f
                    }).collect();
                    json(json!({ "tagName": r.tag, "isDraft": r.bozza, "isPrerelease": r.anteprima, "targetCommitish": r.commit, "url": r.indirizzo, "assets": file }))
                }
                ["release", "download"] => {
                    let dove = PathBuf::from(valore("--dir").unwrap());
                    for (nome, byte) in &self.del_tag(a[2]).file {
                        std::fs::write(dove.join(nome), byte).unwrap();
                    }
                    Ok(Vec::new())
                }
                ["release", "edit"] => {
                    // Come quello vero: `--verify-tag` da solo non guarda niente, e senza il tag GitHub ne crea uno.
                    if a.contains(&"--verify-tag") && valore("--tag").is_some() && self.tag_su_origin.is_none() {
                        return Err(format!("tag {} doesn't exist in the repo, aborting due to --verify-tag flag", a[2]));
                    }
                    assert!(valore("--tag").is_none_or(|t| t == a[2]), "cambia il tag");
                    let latest = a.contains(&"--latest") != self.latest_sbagliato;
                    let r = self.del_tag(a[2]);
                    r.bozza = !a.contains(&"--draft=false");
                    r.latest = latest;
                    Ok(Vec::new())
                }
                _ => panic!("gh {a:?}"),
            }
        }

        fn cargo(&mut self, a: &[&str], cartella: &Path) -> Result<Vec<u8>, String> {
            assert_eq!(Some(cartella), self.worktree.as_deref(), "si compila solo nel worktree");
            let scaricato = self.casa.as_ref().unwrap().join("registry").join("src").join("ring.rs");
            if a[0] == "fetch" {
                std::fs::create_dir_all(scaricato.parent().unwrap()).unwrap();
                std::fs::write(scaricato, "x").unwrap();
                return Ok(Vec::new());
            }
            assert!(scaricato.is_file(), "compila senza le dipendenze appena scaricate");
            let i = a.iter().position(|x| *x == "--target-dir").unwrap();
            let dove = Path::new(a[i + 1]).join("release");
            std::fs::create_dir_all(&dove).unwrap();
            for (nome, byte) in FILE.iter().zip(&self.prodotti) {
                std::fs::write(dove.join(nome), byte).unwrap();
            }
            for (nome, byte) in &self.archivi {
                let file = Path::new(a[i + 1]).join(nome);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, byte).unwrap();
            }
            if self.scrive_la_cartella {
                let byte = [&self.prodotti[2][..], a[i + 1].to_uppercase().as_bytes()].concat();
                std::fs::write(dove.join(FILE[2]), byte).unwrap();
            }
            Ok(Vec::new())
        }

        fn tar(&mut self, a: &[&str], cartella: &Path) -> Result<Vec<u8>, String> {
            let leggi = |nome: &str| -> Result<Vec<(String, Vec<u8>)>, String> {
                let byte = std::fs::read(cartella.join(nome)).map_err(|e| e.to_string())?;
                serde_json::from_slice(&byte).map_err(|_| "tar.exe: Error opening archive: Unrecognized archive format".to_owned())
            };
            match a {
                ["--format", "zip", "-cf", nome, file @ ..] => {
                    let voci: Vec<(&str, Vec<u8>)> = file.iter().map(|f| (*f, std::fs::read(cartella.join(f)).unwrap())).collect();
                    let voci: Vec<(&str, &[u8])> = voci.iter().map(|(n, b)| (*n, b.as_slice())).collect();
                    std::fs::write(cartella.join(nome), self.zip.clone().unwrap_or_else(|| zip_finto(&voci))).unwrap();
                    Ok(Vec::new())
                }
                ["-tf", nome] => Ok(leggi(nome)?.iter().flat_map(|(n, _)| format!("{n}\r\n").into_bytes()).collect()),
                // Come quello vero: tutte le voci con quel nome, una dopo l'altra.
                ["-xOf", nome, file] => Ok(leggi(nome)?.into_iter().filter(|(n, _)| n == file).flat_map(|(_, b)| b).collect()),
                altro => panic!("tar {altro:?}"),
            }
        }
    }

    impl Strumenti for Finto {
        fn esegui(&self, programma: Programma, argomenti: &[&str], cartella: &Path) -> Result<Uscita, String> {
            let riga = format!("{} {}", programma.nome(), argomenti.join(" "));
            let mut m = self.mondo.borrow_mut();
            let quale = self.prima_di.borrow().iter().position(|(inizio, _)| riga.starts_with(inizio));
            if let Some(n) = quale {
                self.prima_di.borrow_mut().remove(n).1(&mut m);
            }
            self.comandi.borrow_mut().push(riga.clone());
            self.cartelle.borrow_mut().push(cartella.to_owned());
            let al_posto = self.guasto_al.get() == Some(self.comandi.borrow().len() - 1);
            if al_posto || self.guasto.borrow().as_ref().is_some_and(|g| riga.starts_with(g)) {
                *self.guasto.borrow_mut() = None;
                return Ok(Uscita { errori: "fatal: guasto di prova\u{1b}[31m".into(), ..Uscita::default() });
            }
            let esito = match programma {
                Programma::Git => m.git(argomenti, cartella),
                Programma::Gh => m.gh(argomenti, cartella),
                Programma::Cargo => m.cargo(argomenti, cartella),
                Programma::Tar => m.tar(argomenti, cartella),
            };
            Ok(match esito {
                Ok(testo) => Uscita { riuscito: true, testo, errori: String::new() },
                Err(errori) => Uscita { errori, ..Uscita::default() },
            })
        }

        fn compila(&self, argomenti: &[&str], cartella: &Path, cargo_home: &Path, opzioni: &str) -> Result<Uscita, String> {
            self.opzioni.borrow_mut().push(opzioni.to_owned());
            self.mondo.borrow_mut().casa = Some(cargo_home.to_owned());
            self.esegui(Programma::Cargo, argomenti, cartella)
        }
    }

    /// I nomi dei sei file di un rilascio, in ordine.
    pub fn sei_nomi() -> Vec<String> {
        let mut nomi: Vec<String> = FILE.into_iter().chain([MANIFEST, FIRMA, "isola-3.1.0-windows-x64.zip"]).map(str::to_owned).collect();
        nomi.sort();
        nomi
    }

    #[test]
    fn ambiente_chiuso() {
        let tutte = [
            "Path", "SYSTEMROOT", "UserProfile", "ProgramFiles(x86)", "CARGO_HOME", "CARGO_BUILD_JOBS", "GH_TOKEN", "HTTPS_PROXY", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER", "RUSTC", "RUSTC_BOOTSTRAP", "RUSTUP_TOOLCHAIN", "CARGO_TARGET_DIR", "CARGO_BUILD_RUSTFLAGS", "CARGO_PROFILE_RELEASE_LTO", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER",
            "CC", "CL", "_CL_", "LINK", "SKIA_BINARIES_URL", "SLINT_STYLE", "SOURCE_DATE_EPOCH", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_CONFIG_COUNT", "GIT_SSH_COMMAND", "GH_HOST", "GH_REPO", "CI",
        ];
        let nomi = |p| -> Vec<String> {
            let mut n: Vec<String> = ambiente(p, tutte.iter().map(|n| (n.into(), "x".into())), "pulito".as_ref()).into_iter().map(|(n, v)| {
                assert!(n != "PATH" || v == "pulito");
                n.into_string().unwrap()
            }).collect();
            n.sort();
            n
        };
        let nostre = ["GH_PROMPT_DISABLED", "GIT_TERMINAL_PROMPT", "NoDefaultCurrentDirectoryInExePath", "PATH"];
        let base = ["ProgramFiles(x86)", "SYSTEMROOT", "UserProfile"];
        for (p, sue) in [(Programma::Tar, vec![]), (Programma::Cargo, vec!["CARGO_BUILD_JOBS"]), (Programma::Git, vec!["HTTPS_PROXY"]), (Programma::Gh, vec!["GH_TOKEN", "HTTPS_PROXY"])] {
            let mut attese = [&nostre[..], &base, &sue].concat();
            attese.sort_unstable();
            assert_eq!(nomi(p), attese, "{p:?}");
        }
    }

    /// Il figlio delle prove qui sotto: da solo non fa niente.
    #[test]
    fn figlio() {
        use std::io::Write;
        let Some(che_cosa) = std::env::var_os("ISOLA_FIRMA_FIGLIO") else { return };
        match che_cosa.to_str().unwrap() {
            "ambiente" => {
                for (nome, _) in std::env::vars_os() {
                    println!("AMBIENTE {}", nome.to_string_lossy());
                }
                println!("CARTELLA {}", std::env::current_dir().unwrap().display());
            }
            // Più di quanto sta in un tubo, prima di qua e poi di là: chi legge uno solo si ferma.
            "piene" => {
                for _ in 0..200 {
                    std::io::stderr().write_all(&[b'e'; 1024]).unwrap();
                }
                for _ in 0..200 {
                    std::io::stdout().write_all(&[b'u'; 1024]).unwrap();
                }
            }
            "male" => {
                eprintln!("ecco perché");
                std::process::exit(3);
            }
            "senza_fine" => loop {
                if std::io::stdout().write_all(&[b'x'; 4096]).is_err() {
                    std::process::exit(1);
                }
            },
            "muto" => std::thread::sleep(Duration::from_secs(20)),
            altro => panic!("{altro}"),
        }
    }

    fn con_un_figlio(che_cosa: &str, cartella: &Path, limiti: &Limiti) -> Result<Uscita, String> {
        // Senza `SystemRoot` in Windows un programma può non partire.
        let mut suo = vec![("ISOLA_FIRMA_FIGLIO".into(), che_cosa.into())];
        suo.extend(std::env::var_os("SystemRoot").map(|v| ("SystemRoot".into(), v)));
        let io = std::env::current_exe().unwrap();
        avvia("figlio", &io, &["--exact", "strumenti::test::figlio", "--nocapture", "--test-threads=1"], cartella, &suo, limiti)
    }

    const LARGHI: Limiti = Limiti { tempo: Duration::from_secs(60), tetto: 1 << 20, errori_a_vista: false };

    #[test]
    fn uscite_piene_e_tetto() {
        let qui = tempfile::tempdir().unwrap();
        let u = con_un_figlio("piene", qui.path(), &LARGHI).unwrap();
        assert!(u.riuscito);
        assert_eq!(u.testo.iter().filter(|b| **b == b'u').count() / 1024, 200);
        assert!(u.errori.len() >= 60_000, "{}", u.errori.len());
        let u = con_un_figlio("male", qui.path(), &LARGHI).unwrap();
        assert!(!u.riuscito && u.errori.contains("ecco perché"), "{u:?}");
        let prima = std::time::Instant::now();
        let errore = con_un_figlio("senza_fine", qui.path(), &LARGHI).unwrap_err();
        assert!(errore.contains("troppo") && prima.elapsed() < LARGHI.tempo / 2, "{errore}");
        assert!(avvia("niente", &qui.path().join("non c'è"), &[], qui.path(), &[], &LARGHI).unwrap_err().contains("niente"));
    }

    /// Riceve proprio l'ambiente dato, e lavora nella cartella data.
    #[test]
    fn ambiente_e_cartella_del_figlio() {
        let qui = tempfile::tempdir().unwrap();
        let u = con_un_figlio("ambiente", qui.path(), &LARGHI).unwrap();
        let testo = String::from_utf8(u.testo).unwrap();
        let nomi: Vec<&str> = testo.lines().filter_map(|r| r.split_once("AMBIENTE ")).map(|(_, n)| n).collect();
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some() && std::env::var_os("PATH").is_some());
        assert!(nomi.contains(&"ISOLA_FIRMA_FIGLIO"), "{testo}");
        assert!(!nomi.iter().any(|n| n.eq_ignore_ascii_case("PATH") || n.starts_with("CARGO")), "{testo}");
        let sua = testo.lines().find_map(|r| r.split_once("CARTELLA ")).unwrap().1;
        assert_eq!(std::fs::canonicalize(sua).unwrap(), std::fs::canonicalize(qui.path()).unwrap());
    }

    #[test]
    fn chi_tace_si_ferma() {
        let qui = tempfile::tempdir().unwrap();
        let prima = std::time::Instant::now();
        let errore = con_un_figlio("muto", qui.path(), &Limiti { tempo: Duration::from_secs(2), ..LARGHI });
        assert!(errore.as_ref().is_err_and(|e| e.contains("troppo tempo")), "{errore:?}");
        assert!(prima.elapsed() < Duration::from_secs(15));
    }

    /// `rustc` riceve solo le opzioni dello strumento, mai quelle dell'ambiente.
    #[test]
    fn opzioni_solo_nostre() {
        let tutte = || ["CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS"].map(|n| (n.into(), "-Cestranea".into())).into_iter();
        let sue = |a: Vec<(OsString, OsString)>| -> Vec<(OsString, OsString)> { a.into_iter().filter(|(n, _)| n.to_str().unwrap().contains("RUSTFLAGS")).collect() };
        assert_eq!(sue(ambiente(Programma::Cargo, tutte(), "x".as_ref())), []);
        assert_eq!(sue(ambiente_di_compilazione(tutte(), "x".as_ref(), Path::new("casa"), "a\x1fb")), [("CARGO_ENCODED_RUSTFLAGS".into(), "a\x1fb".into())]);
    }

    /// La `CARGO_HOME` dell'utente non arriva mai a cargo, comunque sia scritta: una sola, la nostra.
    #[test]
    fn cargo_home_solo_nostra() {
        let tutte = ["CARGO_HOME", "cargo_home", "RUSTUP_HOME"].map(|n| (n.into(), "dell'utente".into())).into_iter();
        let a = ambiente_di_compilazione(tutte, "x".as_ref(), Path::new("nostra"), "");
        let sue: Vec<_> = a.iter().filter(|(n, _)| n.eq_ignore_ascii_case("CARGO_HOME")).collect();
        assert_eq!(sue, [&("CARGO_HOME".into(), "nostra".into())]);
        assert!(a.contains(&("RUSTUP_HOME".into(), "dell'utente".into())), "il compilatore resta quello installato");
    }

    #[test]
    fn mai_dalla_cartella_corrente() {
        let base = tempfile::tempdir().unwrap();
        let [corrente, buona, altra] = ["corrente", "buona", "altra"].map(|n| base.path().join(n));
        let exe = format!("git{}", std::env::consts::EXE_SUFFIX);
        for c in [&corrente, &buona, &altra] {
            std::fs::create_dir(c).unwrap();
        }
        std::fs::write(corrente.join(&exe), "x").unwrap();
        // Un nome che passerebbe da una shell, e una cartella.
        std::fs::write(altra.join("git.cmd"), "x").unwrap();
        std::fs::create_dir(altra.join(&exe)).unwrap();
        let path = std::env::join_paths([PathBuf::new(), ".".into(), "relativa".into(), corrente.clone(), altra.join("..").join("corrente"), altra.clone(), buona.clone()]).unwrap();
        let dove = cartelle(&path, &corrente);
        assert_eq!(dove, [altra, buona.clone()]);
        assert_eq!(trova("git", &dove), None);
        std::fs::write(buona.join(&exe), "x").unwrap();
        assert_eq!(trova("git", &dove), Some(buona.join(&exe)));
    }

    #[test]
    fn config_di_cargo_fuori_dal_repository() {
        let base = tempfile::tempdir().unwrap();
        let sotto = base.path().join("a").join("b");
        std::fs::create_dir_all(&sotto).unwrap();
        let prima = config_di_cargo(&sotto);
        let sopra = [sotto.join(".cargo"), base.path().join(".cargo")];
        for c in &sopra {
            std::fs::create_dir(c).unwrap();
        }
        std::fs::write(sopra[0].join("config.toml"), "").unwrap();
        std::fs::write(sopra[1].join("config"), "").unwrap();
        let nuove: Vec<PathBuf> = config_di_cargo(&sotto).into_iter().filter(|p| !prima.contains(p)).collect();
        assert_eq!(nuove, [sopra[0].join("config.toml"), sopra[1].join("config")]);
    }

    /// Le parole di un programma non comandano il terminale e non riempiono lo schermo.
    #[test]
    fn errori_ripuliti() {
        let f = Finto::solo_tar();
        *f.guasto.borrow_mut() = Some("git fetch".into());
        let errore = chiedi(&f, Programma::Git, &["fetch", "--no-tags", "origin"], Path::new("."), "Aggiornare").unwrap_err();
        assert_eq!(errore, "Aggiornare: git non è riuscito. fatal: guasto di prova[31m");
    }

    #[cfg(windows)]
    #[test]
    fn tar_di_windows() {
        let c = cartella_di_sistema().unwrap();
        assert!(c.is_absolute() && c.file_name().is_some_and(|n| n.eq_ignore_ascii_case("system32")) && c.join("tar.exe").is_file(), "{}", c.display());
    }
}
