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
//! - **Le configurazioni di cargo fuori dal repository** possono cambiare che cosa si compila:
//!   `config_di_cargo` le trova, e `rilascia` si ferma. Cargo legge `.cargo/config.toml` dalla cartella in
//!   cui lavora in su, e in `CARGO_HOME`
//!   (https://doc.rust-lang.org/cargo/reference/config.html#hierarchical-structure).

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
}

/// Quello che un programma scrive, se riesce. Se no, `che_cosa` non è riuscito e le sue prime parole.
pub fn chiedi(s: &dyn Strumenti, programma: Programma, argomenti: &[&str], cartella: &Path, che_cosa: &str) -> Result<Vec<u8>, String> {
    let u = s.esegui(programma, argomenti, cartella)?;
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
/// Dove sta cargo e quanti lavori insieme: niente che cambi ciò che si compila.
const DI_CARGO: [&str; 3] = ["CARGO_HOME", "RUSTUP_HOME", "CARGO_BUILD_JOBS"];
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
pub fn config_di_cargo(cartella: &Path, cargo_home: Option<&Path>) -> Vec<PathBuf> {
    let dove = cartella.ancestors().map(|c| c.join(".cargo")).chain(cargo_home.map(Path::to_owned));
    let mut trovate: Vec<PathBuf> = dove.flat_map(|c| ["config.toml", "config"].map(|f| c.join(f))).filter(|f| std::fs::symlink_metadata(f).is_ok()).collect();
    trovate.sort();
    trovate.dedup();
    trovate
}

/// Il massimo che si tiene di ciò che un programma scrive: un file del rilascio, e poco più.
const TETTO: u64 = aggiornamento::TETTO_FILE + 1024;

/// I programmi veri.
pub struct StrumentiVeri;

impl Strumenti for StrumentiVeri {
    fn esegui(&self, programma: Programma, argomenti: &[&str], cartella: &Path) -> Result<Uscita, String> {
        let nome = programma.nome();
        let corrente = std::env::current_dir().map_err(|_| "Non so qual è la cartella corrente.")?;
        let buone = cartelle(&std::env::var_os("PATH").unwrap_or_default(), &corrente);
        let eseguibile = match programma {
            Programma::Tar => cartella_di_sistema().map(|c| c.join("tar.exe")).filter(|p| p.is_file()).ok_or("Lo zip si crea e si controlla solo su Windows, col suo tar.exe.")?,
            _ => trova(nome, &buone).ok_or_else(|| format!("Non trovo {nome}: deve stare in una cartella di PATH."))?,
        };
        let path = std::env::join_paths(&buone).map_err(|_| "PATH contiene una cartella che non si può passare ad altri.")?;
        let mut comando = Command::new(eseguibile);
        comando.args(argomenti).current_dir(cartella).env_clear().envs(ambiente(programma, std::env::vars_os(), &path));
        comando.stdin(Stdio::null()).stdout(Stdio::piped());
        comando.stderr(if programma == Programma::Cargo { Stdio::inherit() } else { Stdio::piped() });
        let non_va = |e: std::io::Error| format!("Non riesco a usare {nome}: {e}");
        let mut figlio = comando.spawn().map_err(non_va)?;
        // Gli errori si leggono a parte: chi riempie un tubo che nessuno legge resta fermo.
        let errori = figlio.stderr.take().map(|mut e| {
            std::thread::spawn(move || {
                let mut byte = Vec::new();
                let _ = e.by_ref().take(64 * 1024).read_to_end(&mut byte);
                let _ = std::io::copy(&mut e, &mut std::io::sink());
                String::from_utf8_lossy(&byte).into_owned()
            })
        });
        let mut byte = Vec::new();
        let letto = figlio.stdout.take().map_or(Ok(0), |o| o.take(TETTO + 1).read_to_end(&mut byte));
        let troppo = byte.len() as u64 > TETTO;
        if letto.is_err() || troppo {
            let _ = figlio.kill();
        }
        let stato = figlio.wait().map_err(non_va)?;
        letto.map_err(non_va)?;
        if troppo {
            return Err(format!("{nome} ha scritto troppo."));
        }
        let errori = errori.and_then(|e| e.join().ok()).unwrap_or_default();
        Ok(Uscita { riuscito: stato.success(), testo: byte, errori })
    }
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
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// Il posto dello zip nelle prove: `(nome, byte)` uno dopo l'altro, in un formato che capisce solo il
    /// `tar` finto. Quello vero non si avvia mai.
    pub fn zip_finto(voci: &[(&str, &[u8])]) -> Vec<u8> {
        serde_json::to_vec(voci).unwrap()
    }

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
        /// Appena prima di un comando che comincia così, una volta.
        pub prima_di: RefCell<Vec<(String, Azione)>>,
    }

    impl Finto {
        pub fn nuovo(mondo: Mondo) -> Finto {
            Finto { mondo: RefCell::new(mondo), comandi: RefCell::default(), cartelle: RefCell::default(), guasto: RefCell::default(), prima_di: RefCell::default() }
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
                zip: None,
                latest_sbagliato: false,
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
                    Ok(Vec::new())
                }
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
                ["push", "origin", cosa] => {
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
                    self.github.push(SuGitHub { tag: a[2].into(), bozza: a.contains(&"--draft"), anteprima: false, commit, latest: false, file, giro: 0, impronte: true });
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
                    json(json!({ "tagName": r.tag, "isDraft": r.bozza, "isPrerelease": r.anteprima, "targetCommitish": r.commit, "url": "https://github.com/x/releases/tag/untagged-1", "assets": file }))
                }
                ["release", "download"] => {
                    let dove = PathBuf::from(valore("--dir").unwrap());
                    for (nome, byte) in &self.del_tag(a[2]).file {
                        std::fs::write(dove.join(nome), byte).unwrap();
                    }
                    Ok(Vec::new())
                }
                ["release", "edit"] => {
                    assert!(self.tag_su_origin.is_some(), "--verify-tag: il tag non c'è");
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
            let i = a.iter().position(|x| *x == "--target-dir").unwrap();
            let dove = Path::new(a[i + 1]).join("release");
            std::fs::create_dir_all(&dove).unwrap();
            for (nome, byte) in FILE.iter().zip(&self.prodotti) {
                std::fs::write(dove.join(nome), byte).unwrap();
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
            if self.guasto.borrow().as_ref().is_some_and(|g| riga.starts_with(g)) {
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
    }

    /// I nomi dei sei file di un rilascio.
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
        for (p, sue) in [(Programma::Tar, vec![]), (Programma::Cargo, vec!["CARGO_BUILD_JOBS", "CARGO_HOME"]), (Programma::Git, vec!["HTTPS_PROXY"]), (Programma::Gh, vec!["GH_TOKEN", "HTTPS_PROXY"])] {
            let mut attese = [&nostre[..], &base, &sue].concat();
            attese.sort_unstable();
            assert_eq!(nomi(p), attese, "{p:?}");
        }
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
        let (sotto, casa) = (base.path().join("a").join("b"), base.path().join("casa"));
        std::fs::create_dir_all(&sotto).unwrap();
        let prima = config_di_cargo(&sotto, Some(&casa));
        let sopra = base.path().join("a").join(".cargo");
        std::fs::create_dir(&sopra).unwrap();
        std::fs::create_dir(&casa).unwrap();
        std::fs::write(sopra.join("config.toml"), "").unwrap();
        std::fs::write(casa.join("config"), "").unwrap();
        let nuove: Vec<PathBuf> = config_di_cargo(&sotto, Some(&casa)).into_iter().filter(|p| !prima.contains(p)).collect();
        assert_eq!(nuove, [sopra.join("config.toml"), casa.join("config")]);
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
