//! `isola-firma rilascia X.Y.Z` (spec «punti restanti» §5.6): compila il commit, firma e prepara la bozza
//! su GitHub. Non pubblica niente.
//!
//! **Prima tutti i controlli**, poi la compilazione, e solo alla fine la frase segreta: la chiave è aperta
//! il tempo di una firma. Tutto viene dal commit, non dalla cartella di lavoro: versione, note, chiavi
//! pubbliche, `LEGGIMI.txt` e sorgenti, questi in un worktree temporaneo con una cartella di compilazione
//! nuova. Prima della domanda sulla frase worktree e compilazione sono già stati tolti: con Ctrl+C in quel
//! punto resta solo una cartella temporanea coi file del rilascio.
//!
//! **Se qualcosa non riesce** si toglie solo ciò che questo giro ha creato: il worktree, la cartella
//! temporanea e il tag locale, quest'ultimo solo se è ancora lo stesso oggetto. Una bozza rimasta a metà su
//! GitHub non si cancella: si dice.
//!
//! `gh`, dalle pagine ufficiali lette il 28/12/2026:
//! - `release create`: `--draft`, `--latest=false`, `--target` (ramo o commit intero), `--notes-file`. Non
//!   `--verify-tag`: vuole il tag già su GitHub, e lì ce lo mette `pubblica`
//!   (https://cli.github.com/manual/gh_release_create);
//! - `run list`: `--commit`, `--workflow`, `--json status,conclusion,headSha,event`
//!   (https://cli.github.com/manual/gh_run_list);
//! - `release list`: `--json tagName,isDraft,isLatest`, bozze comprese se non si escludono
//!   (https://cli.github.com/manual/gh_release_list).

use crate::chiave::{self, Parametri};
use crate::console::Console;
use crate::deposito;
use crate::strumenti::{chiedi, pulito, testo, Programma, Strumenti};
use crate::verifica::{self, Temporanea};
use aggiornamento::{nome_zip, ripulite, Versione, FILE, FIRMA, MANIFEST, NOTE_MASSIME, REPO, TETTO_FILE, TETTO_TOTALE};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const RAMO: &str = "v3-assistente";
const WORKFLOW: &str = "v3-build.yml";
/// La versione più vecchia che può saltare a questa. Si alza solo quando serve un passaggio intermedio.
const MINIMA: &str = "3.0.0";
pub const LEGGIMI: &str = "LEGGIMI.txt";
const FILE_LEGGIMI: &str = "crates/firma-rilascio/LEGGIMI.txt";
const FILE_CHIAVI: &str = "crates/aggiornamento/src/chiavi.rs";
/// Quante volte si può sbagliare la frase: prima c'è stata una compilazione lunga.
const TENTATIVI: usize = 3;

/// Con che cosa si lavora.
pub struct Banco<'a> {
    pub strumenti: &'a dyn Strumenti,
    pub console: &'a dyn Console,
    /// Le chiavi pubbliche di questo eseguibile.
    pub chiavi: &'a [[u8; 32]],
    /// Una cartella dentro il repository.
    pub qui: &'a Path,
    /// Il file della chiave privata.
    pub chiave: &'a Path,
    pub temporanei: &'a Path,
    /// Le configurazioni di cargo fuori dal repository (`strumenti::config_di_cargo`).
    pub config: &'a [PathBuf],
    /// `AAAA-MM-GG`.
    pub oggi: &'a str,
    pub costo: Parametri,
}

/// Il repository, con le domande che `rilascia` e `pubblica` fanno uguali.
pub struct Repo<'a> {
    pub b: &'a Banco<'a>,
    pub radice: PathBuf,
}

/// `[HOST/]OWNER/REPO`: scritto per intero non dipende da `GH_HOST`.
pub fn repo_di_gh() -> String {
    format!("github.com/{REPO}")
}

/// Il nome completo di un oggetto di git.
fn oggetto(testo: String, che_cosa: &str) -> Result<String, String> {
    let esadecimale = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if ![40, 64].contains(&testo.len()) || !testo.bytes().all(esadecimale) {
        return Err(format!("{che_cosa}: git ha risposto con qualcosa che non è un commit."));
    }
    Ok(testo)
}

impl<'a> Repo<'a> {
    /// Il repository in cui si è, se è quello di isola e spinge lì.
    pub fn apri(b: &'a Banco<'a>) -> Result<Repo<'a>, String> {
        let radice = testo(b.strumenti, Programma::Git, &["rev-parse", "--show-toplevel"], b.qui, "Cercare il repository")?;
        let repo = Repo { b, radice: radice.into() };
        for argomenti in [&["remote", "get-url", "--all", "origin"][..], &["remote", "get-url", "--push", "--all", "origin"]] {
            // L'indirizzo non si ripete: potrebbe contenere una password.
            if !di_isola(&repo.git(argomenti, "Leggere l'indirizzo di origin")?) {
                return Err(format!("origin non è github.com/{REPO}: lancia isola-firma dal repository di isola."));
            }
        }
        Ok(repo)
    }

    pub fn git(&self, argomenti: &[&str], che_cosa: &str) -> Result<String, String> {
        testo(self.b.strumenti, Programma::Git, argomenti, &self.radice, che_cosa)
    }

    pub fn gh(&self, argomenti: &[&str], che_cosa: &str) -> Result<Vec<u8>, String> {
        chiedi(self.b.strumenti, Programma::Gh, argomenti, &self.radice, che_cosa)
    }

    pub fn commit(&self, nome: &str, che_cosa: &str) -> Result<String, String> {
        oggetto(self.git(&["rev-parse", "--verify", nome], che_cosa)?, che_cosa)
    }

    /// Un file com'è in quel commit.
    fn file(&self, commit: &str, percorso: &str) -> Result<String, String> {
        let byte = chiedi(self.b.strumenti, Programma::Git, &["cat-file", "blob", &format!("{commit}:{percorso}")], &self.radice, &format!("Leggere {percorso} dal commit"))?;
        String::from_utf8(byte).map(|t| t.replace("\r\n", "\n")).map_err(|_| format!("{percorso} nel commit non è testo."))
    }

    /// L'oggetto del tag `v` su origin, se c'è.
    pub fn tag_su_origin(&self, v: Versione) -> Result<Option<String>, String> {
        let nome = format!("refs/tags/{}", v.tag());
        let risposta = self.git(&["ls-remote", "origin", &nome], "Cercare il tag su origin")?;
        let suo = risposta.lines().filter_map(|r| r.split_once('\t')).find(|(_, n)| *n == nome);
        suo.map(|(o, _)| oggetto(o.to_owned(), "Cercare il tag su origin")).transpose()
    }

    /// I rilasci di GitHub col tag di `v`, bozze comprese.
    pub fn rilasci(&self, v: Versione) -> Result<Vec<InElenco>, String> {
        const CHE_COSA: &str = "Leggere i rilasci di GitHub";
        let byte = self.gh(&["release", "list", "--repo", &repo_di_gh(), "--limit", "1000", "--json", "tagName,isDraft,isLatest"], CHE_COSA)?;
        let tutti: Vec<InElenco> = da_gh(&byte, CHE_COSA)?;
        Ok(tutti.into_iter().filter(|r| r.tag_name == v.tag()).collect())
    }

    /// Le chiavi pubbliche del commit sono quelle di questo eseguibile: la verifica della propria firma vale
    /// per l'isola che esce, e non per una compilata prima di una rotazione.
    pub fn stesse_chiavi(&self, commit: &str) -> Result<(), String> {
        if self.file(commit, FILE_CHIAVI)? != include_str!("../../aggiornamento/src/chiavi.rs").replace("\r\n", "\n") {
            return Err(format!("Questo isola-firma ha un {FILE_CHIAVI} diverso da quello del commit: ricompilalo da lì."));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InElenco {
    tag_name: String,
    pub is_draft: bool,
    pub is_latest: bool,
}

pub fn da_gh<T: serde::de::DeserializeOwned>(byte: &[u8], che_cosa: &str) -> Result<T, String> {
    serde_json::from_slice(byte).map_err(|_| format!("{che_cosa}: gh ha risposto in un modo che non mi aspettavo."))
}

/// Se gli indirizzi, uno per riga, portano tutti al repository di isola.
fn di_isola(indirizzi: &str) -> bool {
    let uno = |i: &str| {
        let i = i.strip_suffix(".git").unwrap_or(i);
        ["https://github.com/", "git@github.com:", "ssh://git@github.com/"].iter().any(|inizio| i.strip_prefix(inizio) == Some(REPO))
    };
    !indirizzi.is_empty() && indirizzi.lines().all(uno)
}

/// Che cosa si rilascia, a controlli superati.
struct Piano {
    commit: String,
    /// Il testo del CHANGELOG, per la pagina del rilascio.
    novita: String,
    /// Le righe per isola.
    note: String,
    leggimi: String,
}

/// I controlli di §5.6, in quell'ordine. Non compila, non chiede niente e non cambia niente.
fn controlla(v: Versione, r: &Repo) -> Result<Piano, String> {
    let tag = v.tag();
    let ramo = r.git(&["branch", "--show-current"], "Leggere il ramo")?;
    if ramo != RAMO {
        return Err(format!("Si rilascia dal ramo {RAMO}, qui sei su «{}».", pulito(&ramo)));
    }
    let stato = r.git(&["status", "--porcelain=v1", "-z", "--untracked-files=normal"], "Leggere le modifiche")?;
    let (nuovi, cambiati): (Vec<&str>, Vec<&str>) = stato.split('\0').filter(|x| !x.is_empty()).partition(|x| x.starts_with("?? "));
    if !cambiati.is_empty() {
        return Err(format!("Ci sono modifiche non salvate in un commit:\n  {}", pulito(&cambiati.join("\n  "))));
    }
    if !nuovi.is_empty() {
        let nuovi: Vec<&str> = nuovi.iter().map(|x| &x[3..]).collect();
        r.b.console.dici(&format!("File fuori da git, che nel rilascio non entrano:\n  {}", pulito(&nuovi.join("\n  "))))?;
    }
    r.git(&["fetch", "--no-tags", "origin"], "Aggiornare da origin")?;
    let commit = r.commit("HEAD^{commit}", "Leggere il commit")?;
    if r.commit(&format!("refs/remotes/origin/{RAMO}^{{commit}}"), "Leggere il ramo di origin")? != commit {
        return Err(format!("{RAMO} qui e su origin non sono allo stesso commit."));
    }
    let sua = versione_di(&r.file(&commit, "crates/assistente/Cargo.toml")?);
    if sua != Some(v) {
        return Err(format!("Nel Cargo.toml di assistente la versione è {}, non {v}.", sua.map_or("illeggibile".to_owned(), |s| s.to_string())));
    }
    let novita = sezione(&r.file(&commit, "CHANGELOG.md")?, v).ok_or_else(|| format!("Nel CHANGELOG manca la sezione «## [{v}]»."))?;
    let note = presentazione(&novita)?;
    if !r.git(&["tag", "--list", &tag], "Cercare il tag")?.is_empty() {
        return Err(format!("Il tag {tag} c'è già in locale. Se è di un giro interrotto e su GitHub non c'è la sua bozza, toglilo con: git tag -d {tag}"));
    }
    if r.tag_su_origin(v)?.is_some() {
        return Err(format!("Il tag {tag} c'è già su origin: serve una versione più alta."));
    }
    if let Some(gia) = r.rilasci(v)?.first() {
        return Err(match gia.is_draft {
            true => format!("Su GitHub c'è già una bozza {tag}: se è di un giro andato male, cancellala dalla pagina dei rilasci e ripeti."),
            false => format!("Su GitHub c'è già il rilascio {tag}: serve una versione più alta."),
        });
    }
    ci_verde(r, &commit)?;
    let pubblica = chiave::pubblica_dichiarata(&deposito::leggi(r.b.chiave)?).map_err(|e| e.to_string())?;
    if !r.b.chiavi.contains(&pubblica) {
        return Err(format!("La chiave pubblica di {} non è in chiavi.rs: isola rifiuterebbe questo rilascio.", r.b.chiave.display()));
    }
    r.stesse_chiavi(&commit)?;
    if !r.b.config.is_empty() {
        let quali: Vec<String> = r.b.config.iter().map(|c| c.display().to_string()).collect();
        return Err(format!("Fuori dal repository c'è una configurazione di cargo che cambierebbe la compilazione: spostala e ripeti.\n  {}", quali.join("\n  ")));
    }
    let leggimi = r.file(&commit, FILE_LEGGIMI)?;
    Ok(Piano { commit, novita, note, leggimi })
}

/// La versione in `[package]`.
fn versione_di(cargo_toml: &str) -> Option<Versione> {
    let dentro = cargo_toml.lines().map(str::trim).skip_while(|r| *r != "[package]").skip(1).take_while(|r| !r.starts_with('['));
    let mut righe = dentro.filter_map(|r| r.split_once('=')).filter(|(nome, _)| nome.trim() == "version");
    let (_, valore) = righe.next()?;
    Versione::leggi(valore.trim().strip_prefix('"')?.strip_suffix('"')?)
}

/// Il testo sotto `## [X.Y.Z]`, fino alla sezione dopo.
fn sezione(changelog: &str, v: Versione) -> Option<String> {
    let titolo = format!("## [{v}]");
    let mut righe = changelog.lines().skip_while(|r| !r.starts_with(&titolo));
    righe.next()?;
    let testo: Vec<&str> = righe.take_while(|r| !r.starts_with("## ")).collect();
    Some(testo.join("\n").trim().to_owned())
}

/// Le note per isola: il primo capoverso della sezione, che deve essere testo semplice. Sono quelle che
/// isola mostra, già ripulite come farebbe lei.
fn presentazione(novita: &str) -> Result<String, String> {
    let primo: Vec<&str> = novita.lines().take_while(|r| !r.trim().is_empty() && !r.starts_with(['#', '-', '*'])).collect();
    let primo = primo.join(" ");
    let note = ripulite(&primo);
    if note.is_empty() || primo.chars().count() > NOTE_MASSIME {
        return Err(format!("Nel CHANGELOG, subito sotto il titolo della versione, serve una riga di testo semplice, al più {NOTE_MASSIME} caratteri: è quella che isola mostra."));
    }
    Ok(note)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Corsa {
    status: String,
    conclusion: Option<String>,
    head_sha: String,
    event: String,
}

/// Ogni corsa di `v3-build.yml` su questo commit è finita bene, e almeno una è del commit com'è: quella di
/// una pull request prova un'unione.
fn ci_verde(r: &Repo, commit: &str) -> Result<(), String> {
    const CHE_COSA: &str = "Leggere le prove di GitHub";
    let byte = r.gh(&["run", "list", "--repo", &repo_di_gh(), "--workflow", WORKFLOW, "--commit", commit, "--limit", "100", "--json", "status,conclusion,headSha,event"], CHE_COSA)?;
    let corse: Vec<Corsa> = da_gh(&byte, CHE_COSA)?;
    let sue: Vec<&Corsa> = corse.iter().filter(|c| c.head_sha == commit).collect();
    if sue.iter().any(|c| c.status != "completed") {
        return Err(format!("Le prove su GitHub ({WORKFLOW}) non sono ancora finite per questo commit: aspetta e ripeti."));
    }
    if sue.iter().any(|c| c.conclusion.as_deref() != Some("success")) {
        return Err(format!("Le prove su GitHub ({WORKFLOW}) non sono tutte verdi per questo commit."));
    }
    if !sue.iter().any(|c| ["push", "workflow_dispatch"].contains(&c.event.as_str())) {
        return Err(format!("Su GitHub non ci sono prove ({WORKFLOW}) di questo commit."));
    }
    Ok(())
}

/// Ciò che questo giro ha creato, da togliere se non riesce.
#[derive(Default)]
struct Fatto {
    radice: PathBuf,
    temporanea: Option<Temporanea>,
    worktree: Option<String>,
    /// Nome e oggetto.
    tag: Option<(String, String)>,
}

impl Fatto {
    fn togli_worktree(&mut self, b: &Banco) -> Result<(), String> {
        let Some(dove) = self.worktree.take() else { return Ok(()) };
        chiedi(b.strumenti, Programma::Git, &["worktree", "remove", &dove], &self.radice, "Togliere il worktree")
            .map(drop)
            .map_err(|e| format!("{e} La cartella {dove} la tolgo io; git la dimentica con: git worktree prune"))
    }

    /// Toglie tutto e dice com'è andata.
    fn disfa(mut self, b: &Banco) -> String {
        let mut detto = String::new();
        if let Some((nome, oggetto)) = self.tag.take() {
            // Con l'oggetto atteso: se nel frattempo il tag è un altro, resta.
            let tolto = chiedi(b.strumenti, Programma::Git, &["update-ref", "-d", &format!("refs/tags/{nome}"), &oggetto], &self.radice, "Togliere il tag");
            detto += &match tolto {
                Ok(_) => format!("\nHo tolto il tag locale {nome}."),
                Err(e) => format!("\n{e} Il tag locale {nome} resta: toglilo con: git tag -d {nome}"),
            };
        }
        if self.worktree.is_some() {
            detto += &match self.togli_worktree(b) {
                Ok(()) => "\nHo tolto il worktree.".to_owned(),
                Err(e) => format!("\n{e}"),
            };
        }
        detto
    }
}

/// Un file del rilascio, come sta nel manifest.
#[derive(Clone, Serialize)]
struct Voce {
    nome: String,
    dimensione: u64,
    sha256: String,
}

impl Voce {
    fn di(nome: &str, byte: &[u8]) -> Voce {
        Voce { nome: nome.to_owned(), dimensione: byte.len() as u64, sha256: verifica::esadecimale(&verifica::sha256(byte)) }
    }
}

/// Il manifest di §5.4, più il commit da cui viene: isola i campi che non conosce li ignora.
#[derive(Serialize)]
struct DaFirmare<'a> {
    formato: u32,
    prodotto: &'a str,
    piattaforma: &'a str,
    versione: String,
    pubblicata: &'a str,
    minima: &'a str,
    commit: &'a str,
    file: &'a [Voce],
    zip: Voce,
    note: &'a str,
}

/// Una bozza pronta.
struct Bozza {
    commit: String,
    file: Vec<Voce>,
    indirizzo: String,
}

pub fn rilascia(v: Versione, b: &Banco) -> Result<(), String> {
    let mut fatto = Fatto::default();
    let bozza = match prepara(v, b, &mut fatto) {
        Ok(bozza) => bozza,
        Err(e) => return Err(format!("{e}{}", fatto.disfa(b))),
    };
    // Da qui la bozza c'è: un errore a dirlo non deve disfare niente.
    let dici = |riga: String| b.console.dici(&riga);
    dici(format!("La bozza di isola {v} è su GitHub, non ancora pubblicata: {}", pulito(&bozza.indirizzo)))?;
    dici(format!("  commit {}, tag locale {}", bozza.commit, v.tag()))?;
    for f in &bozza.file {
        dici(format!("  {} ({} byte) {}", f.nome, f.dimensione, f.sha256))?;
    }
    dici(format!("Guardala, e poi: isola-firma pubblica {v}"))?;
    dici(format!("Per rinunciare: cancella la bozza su GitHub e togli il tag con: git tag -d {}", v.tag()))
}

fn prepara(v: Versione, b: &Banco, fatto: &mut Fatto) -> Result<Bozza, String> {
    let r = Repo::apri(b)?;
    fatto.radice = r.radice.clone();
    let piano = controlla(v, &r)?;
    b.console.dici("Controlli a posto. Compilo da zero in una copia pulita del commit: ci vogliono diversi minuti.")?;
    let base = fatto.temporanea.insert(Temporanea::nuova(b.temporanei)?).0.clone();
    // Nomi corti: le cartelle di compilazione hanno percorsi lunghi, e Windows ha un limite.
    let [sorgenti, compilati, per_zip, pronti] = ["s", "t", "z", "r"].map(|n| base.join(n));
    for c in [&per_zip, &pronti] {
        std::fs::create_dir(c).map_err(|e| format!("Non riesco a creare {}: {e}", c.display()))?;
    }

    let dove = percorso(&sorgenti)?;
    r.git(&["worktree", "add", "--detach", dove, &piano.commit], "Copiare il commit")?;
    fatto.worktree = Some(dove.to_owned());
    let compila = ["build", "--release", "--locked", "-p", "assistente", "-p", "gestione", "-p", "claude-hook", "--target-dir", percorso(&compilati)?];
    chiedi(b.strumenti, Programma::Cargo, &compila, &sorgenti, "Compilare")?;
    // Uno script di compilazione non deve aver cambiato i sorgenti.
    let stato = testo(b.strumenti, Programma::Git, &["status", "--porcelain=v1", "-z", "--untracked-files=normal"], &sorgenti, "Ricontrollare i sorgenti")?;
    if !stato.is_empty() {
        return Err("La compilazione ha cambiato i sorgenti: quello che ne è uscito non è il commit.".to_owned());
    }

    let mut voci = Vec::new();
    for nome in FILE {
        let byte = leggi(&compilati.join("release").join(nome))?;
        voci.push(Voce::di(nome, &byte));
        for c in [&per_zip, &pronti] {
            scrivi(&c.join(nome), &byte)?;
        }
    }
    if voci.iter().map(|f| f.dimensione).sum::<u64>() > TETTO_TOTALE {
        return Err("I tre eseguibili insieme superano il limite che isola accetta.".to_owned());
    }
    // Il resto non serve più: se da qui ci si interrompe, di grosso non resta niente.
    if let Err(e) = fatto.togli_worktree(b) {
        b.console.dici(&e)?;
    }
    for c in [&sorgenti, &compilati] {
        let _ = std::fs::remove_dir_all(c); // ci riprova `Temporanea`
    }

    let zip = nome_zip(v);
    scrivi(&per_zip.join(LEGGIMI), piano.leggimi.as_bytes())?;
    chiedi(b.strumenti, Programma::Tar, &["--format", "zip", "-cf", &zip, FILE[0], FILE[1], FILE[2], LEGGIMI], &per_zip, "Fare lo zip")?;
    let byte = leggi(&per_zip.join(&zip))?;
    scrivi(&pronti.join(&zip), &byte)?;
    let voce_zip = Voce::di(&zip, &byte);
    let manifest = DaFirmare {
        formato: 1,
        prodotto: "isola",
        piattaforma: "windows-x86_64",
        versione: v.to_string(),
        pubblicata: b.oggi,
        minima: MINIMA,
        commit: &piano.commit,
        file: &voci,
        zip: voce_zip.clone(),
        note: &piano.note,
    };
    let mut manifest = serde_json::to_vec_pretty(&manifest).map_err(|_| "Non riesco a scrivere il manifest.")?;
    manifest.push(b'\n');
    // Prima di firmare: nello zip ci sono proprio i file che si firmano.
    let attesi: Vec<_> = voci.iter().map(|f| (f.nome.as_str(), f.dimensione, f.sha256.clone())).collect();
    verifica::zip(b.strumenti, &pronti, &zip, &attesi, Some(piano.leggimi.as_bytes()))?;

    let firma = firma(v, b, &manifest)?;
    scrivi(&pronti.join(MANIFEST), &manifest)?;
    scrivi(&pronti.join(FIRMA), firma.as_bytes())?;
    let esito = verifica::cartella(&pronti, b.chiavi, b.strumenti)?;
    let m = esito.firmato.manifest();
    if m.versione != v || m.note != piano.note || !esito.altri.is_empty() {
        return Err("Il rilascio appena firmato non è quello preparato.".to_owned());
    }

    let tag = v.tag();
    r.git(&["tag", "--annotate", "--message", &format!("isola {v}"), &tag, &piano.commit], "Creare il tag")?;
    let suo = r.commit(&format!("refs/tags/{tag}"), "Leggere il tag").map_err(|e| format!("{e} Ho creato il tag locale {tag}: toglilo con: git tag -d {tag}"))?;
    fatto.tag = Some((tag.clone(), suo));
    let novita = base.join("novita.md");
    scrivi(&novita, piano.novita.as_bytes())?;
    let repo = repo_di_gh();
    // I file per nome, dalla loro cartella: in un percorso un «#» per `gh` comincerebbe un'etichetta.
    let bozza = [
        "release", "create", &tag, "--repo", &repo, "--draft", "--latest=false", "--target", &piano.commit, "--title", &tag, "--notes-file", percorso(&novita)?, "--",
        FILE[0], FILE[1], FILE[2], &zip, MANIFEST, FIRMA,
    ];
    b.console.dici("Firmato e verificato. Carico la bozza su GitHub.")?;
    let indirizzo = testo(b.strumenti, Programma::Gh, &bozza, &pronti, "Creare la bozza")
        .map_err(|e| format!("{e}\nSu GitHub può essere rimasta una bozza {tag} a metà: guarda nella pagina dei rilasci e, se c'è, cancellala a mano."))?;
    voci.push(voce_zip);
    Ok(Bozza { commit: piano.commit, file: voci, indirizzo })
}

/// Chiede la frase e firma. La chiave vive solo qui dentro.
fn firma(v: Versione, b: &Banco, manifest: &[u8]) -> Result<String, String> {
    let file = deposito::leggi(b.chiave)?;
    for resta in (0..TENTATIVI).rev() {
        let frase = b.console.frase(&format!("Frase segreta per firmare isola {v}:"))?;
        match chiave::decifra(&file, &frase, b.costo) {
            // Il file è riletto adesso: la chiave potrebbe non essere più quella dei controlli.
            Ok(k) if !b.chiavi.contains(&k.pubblica()) => return Err("La chiave privata non è una di quelle in chiavi.rs.".to_owned()),
            Ok(k) => return Ok(k.firma(manifest)),
            Err(e) if resta == 0 || e != chiave::ErroreChiave::FraseSbagliata => return Err(e.to_string()),
            Err(e) => b.console.dici(&format!("{e} Riprova."))?,
        }
    }
    Err("Nessuna frase.".to_owned())
}

/// Un percorso da passare a un programma.
pub fn percorso(p: &Path) -> Result<&str, String> {
    p.to_str().ok_or_else(|| format!("Il percorso {} ha un nome che non si può passare ad altri programmi.", p.display()))
}

fn leggi(file: &Path) -> Result<Vec<u8>, String> {
    let dimensione = std::fs::metadata(file).map_err(|e| format!("Non trovo {}: {e}", file.display()))?.len();
    if dimensione == 0 || dimensione > TETTO_FILE {
        return Err(format!("{} è di {dimensione} byte: isola non lo accetterebbe.", file.display()));
    }
    std::fs::read(file).map_err(|e| format!("Non riesco a leggere {}: {e}", file.display()))
}

fn scrivi(file: &Path, byte: &[u8]) -> Result<(), String> {
    std::fs::write(file, byte).map_err(|e| format!("Non riesco a scrivere {}: {e}", file.display()))
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::chiave::test::{contiene, FRASE};
    use crate::chiave::{cifra, ChiavePrivata};
    use crate::console::test::ConsoleFinta;
    use crate::strumenti::test::{sei_nomi, zip_finto, Finto, Mondo, SuGitHub, ALTRO_COMMIT, COMMIT, OGGETTO};
    use serde_json::json;
    use tempfile::TempDir;

    const PROVA: Parametri = Parametri::di_prova();
    const NOVITA: &str = "# Changelog\n\n## [Unreleased]\n\n## [3.1.0] — 2026-12-28\n\nRispondi a Claude dall'isola.\nStorico delle attività.\n\n### Added\n- **Una cosa**.\n\n## [3.0.0]\n\nLa prima.\n";

    pub fn versione() -> Versione {
        Versione::leggi("3.1.0").unwrap()
    }

    /// Un repository a posto, una chiave cifrata e una console che sa la frase.
    pub struct Prova {
        base: TempDir,
        pub finto: Finto,
        pub console: ConsoleFinta,
        pub chiavi: Vec<[u8; 32]>,
        pub config: Vec<PathBuf>,
        file_della_chiave: Vec<u8>,
    }

    impl Prova {
        pub fn nuova() -> Prova {
            let base = tempfile::tempdir().unwrap();
            for c in ["repo", "temporanei"] {
                std::fs::create_dir(base.path().join(c)).unwrap();
            }
            let k = ChiavePrivata::genera().unwrap();
            let file_della_chiave = cifra(&k, FRASE, PROVA).unwrap();
            std::fs::write(base.path().join("chiave"), &file_della_chiave).unwrap();
            let mut mondo = Mondo::di(&base.path().join("repo"));
            let chiavi_rs = include_str!("../../aggiornamento/src/chiavi.rs").replace("\r\n", "\n");
            for (nome, testo) in [
                ("crates/assistente/Cargo.toml", "[package]\nname = \"assistente\"\nversion = \"3.1.0\"\n\n[dependencies]\nversion = \"9.9.9\"\n"),
                ("CHANGELOG.md", NOVITA),
                (FILE_CHIAVI, &chiavi_rs),
                (FILE_LEGGIMI, "Come si installa isola.\n"),
            ] {
                mondo.commit.insert(nome.to_owned(), testo.as_bytes().to_vec());
            }
            Prova { finto: Finto::nuovo(mondo), console: ConsoleFinta::con(&[FRASE]), chiavi: vec![k.pubblica()], config: Vec::new(), file_della_chiave, base }
        }

        pub fn temporanei(&self) -> PathBuf {
            self.base.path().join("temporanei")
        }

        fn chiave(&self) -> PathBuf {
            self.base.path().join("chiave")
        }

        pub fn al_banco(&self, fai: impl FnOnce(&Banco) -> Result<(), String>) -> Result<(), String> {
            fai(&Banco {
                strumenti: &self.finto,
                console: &self.console,
                chiavi: &self.chiavi,
                qui: self.base.path(),
                chiave: &self.chiave(),
                temporanei: &self.temporanei(),
                config: &self.config,
                oggi: "2026-12-28",
                costo: PROVA,
            })
        }

        pub fn rilascia(&self) -> Result<(), String> {
            self.al_banco(|b| rilascia(versione(), b))
        }

        pub fn mondo(&self, cambia: impl FnOnce(&mut Mondo)) {
            cambia(&mut self.finto.mondo.borrow_mut());
        }

        /// Né worktree, né cartelle, né tag.
        fn pulito(&self) -> bool {
            let m = self.finto.mondo.borrow();
            m.worktree.is_none() && m.tag.is_none() && std::fs::read_dir(self.temporanei()).unwrap().next().is_none()
        }
    }

    fn github(bozza: bool) -> SuGitHub {
        SuGitHub { tag: "v3.1.0".into(), bozza, anteprima: false, commit: COMMIT.into(), latest: false, file: Vec::new(), giro: 0, impronte: true }
    }

    fn corsa(stato: &str, esito: &str, commit: &str, evento: &str) -> serde_json::Value {
        json!({ "status": stato, "conclusion": esito, "headSha": commit, "event": evento })
    }

    #[test]
    fn un_controllo_fallito_ferma_tutto() {
        type Guasta = Box<dyn FnOnce(&mut Prova)>;
        fn m(cambia: impl FnOnce(&mut Mondo) + 'static) -> Guasta {
            Box::new(|p: &mut Prova| p.mondo(cambia))
        }
        fn changelog(testo: &'static str) -> Guasta {
            m(move |m| drop(m.commit.insert("CHANGELOG.md".into(), testo.into())))
        }
        let casi: Vec<(&str, &str, Guasta)> = vec![
            ("un altro repository", "origin non è", m(|m| m.origine = "https://github.com/altri/itsyhome-windows.git".into())),
            ("si spinge altrove", "origin non è", m(|m| m.spinta = "https://github.com/paolobets/itsyhome-windows.git\nhttps://example.com/x.git".into())),
            ("un altro ramo", "Si rilascia dal ramo v3-assistente", m(|m| m.ramo = "main".into())),
            ("senza ramo", "Si rilascia dal ramo", m(|m| m.ramo = String::new())),
            ("modifiche", "modifiche non salvate", m(|m| m.stato = " M README.md\0?? nuovo.md\0".into())),
            ("non allineato", "non sono allo stesso commit", m(|m| m.remoto = ALTRO_COMMIT.into())),
            ("un'altra versione", "la versione è 3.0.0, non 3.1.0", m(|m| drop(m.commit.insert("crates/assistente/Cargo.toml".into(), b"[package]\nversion = \"3.0.0\"\n".to_vec())))),
            ("versione illeggibile", "illeggibile", m(|m| drop(m.commit.insert("crates/assistente/Cargo.toml".into(), b"[package]\nversion.workspace = true\n[x]\nversion = \"3.1.0\"\n".to_vec())))),
            ("senza sezione", "manca la sezione", changelog("## [3.1.01]\n\nx\n## [Unreleased] 3.1.0\n\nx\n")),
            ("senza presentazione", "riga di testo semplice", changelog("## [3.1.0]\n\n### Added\n- x\n")),
            ("solo un collegamento", "riga di testo semplice", changelog("## [3.1.0]\n\nhttps://example.com\n")),
            ("tag in locale", "c'è già in locale", m(|m| m.tag = Some((OGGETTO.into(), COMMIT.into(), "tag".into())))),
            ("tag su origin", "c'è già su origin", m(|m| m.tag_su_origin = Some(OGGETTO.into()))),
            ("bozza su GitHub", "c'è già una bozza", m(|m| m.github.push(github(true)))),
            ("rilascio su GitHub", "c'è già il rilascio", m(|m| m.github.push(github(false)))),
            ("CI rossa", "non sono tutte verdi", m(|m| m.corse[0]["conclusion"] = json!("failure"))),
            ("chiave estranea", "non è in chiavi.rs", Box::new(|p| p.chiavi = vec![[1; 32]])),
            ("nessuna chiave pubblica", "non è in chiavi.rs", Box::new(|p| p.chiavi.clear())),
            ("nessun file di chiave", "Non riesco a leggere", Box::new(|p| std::fs::remove_file(p.chiave()).unwrap())),
            ("file che non è una chiave", "Non è un file di chiave", Box::new(|p| std::fs::write(p.chiave(), "x").unwrap())),
            ("strumento di un altro commit", "ricompilalo", m(|m| drop(m.commit.insert(FILE_CHIAVI.into(), b"pub const CHIAVI: &[[u8; 32]] = &[[1; 32]];\n".to_vec())))),
            ("configurazione di cargo", "configurazione di cargo", Box::new(|p| p.config.push("C:/altrove/.cargo/config.toml".into()))),
            ("senza LEGGIMI", "Leggere crates/firma-rilascio/LEGGIMI.txt", m(|m| drop(m.commit.remove(FILE_LEGGIMI)))),
        ];
        for (caso, frase, guasta) in casi {
            let mut p = Prova::nuova();
            guasta(&mut p);
            let tag = p.finto.mondo.borrow().tag.clone();
            let errore = p.rilascia().unwrap_err();
            assert!(errore.contains(frase), "{caso}: {errore}");
            assert_eq!(p.finto.visti("cargo") + p.finto.visti("git worktree") + p.finto.visti("git tag --annotate") + p.finto.visti("gh release create"), 0, "{caso}");
            assert!(p.console.domande.borrow().is_empty(), "{caso}: ha chiesto la frase");
            assert_eq!(p.finto.mondo.borrow().tag, tag, "{caso}: ha toccato un tag non suo");
            assert_eq!(std::fs::read_dir(p.temporanei()).unwrap().count(), 0, "{caso}");
        }
        // Anche un programma che non riesce ferma tutto, qualunque sia.
        let buona = Prova::nuova();
        buona.rilascia().unwrap();
        let controlli = buona.finto.posto("git worktree add");
        assert!(controlli >= 15, "{controlli}");
        for comando in &buona.finto.comandi.borrow()[..controlli] {
            let p = Prova::nuova();
            let comando = comando.replace(buona.base.path().to_str().unwrap(), p.base.path().to_str().unwrap());
            *p.finto.guasto.borrow_mut() = Some(comando.clone());
            assert!(p.rilascia().unwrap_err().contains("guasto di prova"), "{comando}");
            assert!(p.finto.visti("cargo") == 0 && p.console.domande.borrow().is_empty() && p.pulito(), "{comando}");
        }
    }

    #[test]
    fn ci_in_corso_o_rossa() {
        let (ok, push) = ("success", "push");
        for (caso, corse, frase) in [
            ("nessuna", json!([]), "non ci sono prove"),
            ("in corso", json!([corsa("in_progress", "", COMMIT, push)]), "non sono ancora finite"),
            ("in coda", json!([corsa("queued", "", COMMIT, push)]), "non sono ancora finite"),
            ("rossa", json!([corsa("completed", "failure", COMMIT, push)]), "non sono tutte verdi"),
            ("annullata", json!([corsa("completed", "cancelled", COMMIT, push)]), "non sono tutte verdi"),
            ("senza esito", json!([{ "status": "completed", "conclusion": null, "headSha": COMMIT, "event": push }]), "non sono tutte verdi"),
            ("una verde e una rossa", json!([corsa("completed", ok, COMMIT, push), corsa("completed", "failure", COMMIT, push)]), "non sono tutte verdi"),
            ("una verde e una in corso", json!([corsa("completed", ok, COMMIT, push), corsa("in_progress", "", COMMIT, push)]), "non sono ancora finite"),
            ("verde di un altro commit", json!([corsa("completed", ok, ALTRO_COMMIT, push)]), "non ci sono prove"),
            ("verde solo in una pull request", json!([corsa("completed", ok, COMMIT, "pull_request")]), "non ci sono prove"),
            ("risposta strana", json!({ "message": "x" }), "non mi aspettavo"),
        ] {
            let p = Prova::nuova();
            p.mondo(|m| m.corse = corse);
            let errore = p.rilascia().unwrap_err();
            assert!(errore.contains(frase), "{caso}: {errore}");
            assert_eq!(p.finto.visti("cargo"), 0, "{caso}");
        }
        let p = Prova::nuova();
        p.mondo(|m| m.corse = json!([corsa("completed", ok, COMMIT, "pull_request"), corsa("completed", ok, COMMIT, "workflow_dispatch")]));
        assert_eq!(p.rilascia(), Ok(()));
    }

    /// I file fuori da git si dicono, e non fermano: il worktree parte dal commit.
    #[test]
    fn file_non_tracciati_elencati() {
        let p = Prova::nuova();
        p.mondo(|m| m.stato = "?? note.md\0?? bozze/\0".into());
        assert_eq!(p.rilascia(), Ok(()));
        assert!(p.console.righe.borrow()[0].contains("note.md") && p.console.righe.borrow()[0].contains("bozze/"), "{}", p.console.detto());
    }

    #[test]
    fn comandi_della_bozza() {
        let p = Prova::nuova();
        assert_eq!(p.rilascia(), Ok(()));
        let f = &p.finto;
        let comandi = f.comandi.borrow();
        let bozza = &comandi[f.posto("gh release create")];
        let (testa, coda) = bozza.split_once(" --notes-file ").unwrap();
        assert_eq!(testa, format!("gh release create v3.1.0 --repo github.com/paolobets/itsyhome-windows --draft --latest=false --target {COMMIT} --title v3.1.0"));
        assert_eq!(coda.split_once(" -- ").unwrap().1, "isola-hook.exe itsyhome-gestione.exe assistente.exe isola-3.1.0-windows-x64.zip isola-manifest.json isola-manifest.json.sig");
        assert_eq!(comandi[f.posto("git tag --annotate")], format!("git tag --annotate --message isola 3.1.0 v3.1.0 {COMMIT}"));
        assert!(f.posto("git tag --annotate") < f.posto("gh release create"));
        // La compilazione: solo i tre, niente `--all-targets`, in una cartella nuova che non è del repository.
        let cargo = f.posto("cargo");
        let (testa, dove) = comandi[cargo].split_once(" --target-dir ").unwrap();
        assert_eq!(testa, "cargo build --release --locked -p assistente -p gestione -p claude-hook");
        assert!(Path::new(dove).starts_with(p.temporanei()), "{dove}");
        assert!(f.cartelle.borrow()[cargo].starts_with(p.temporanei()));
        // Niente si pubblica, niente si forza.
        assert_eq!(f.visti("git push") + f.visti("gh release edit") + f.visti("gh release delete"), 0);
        assert!(comandi.iter().all(|c| !c.contains("--force") && !c.contains(" -f ") && !c.contains("--verify-tag")));
        // Il tag resta, per `pubblica`; il resto no.
        let m = f.mondo.borrow();
        assert_eq!(m.tag, Some((OGGETTO.into(), COMMIT.into(), "tag".into())));
        assert!(m.worktree.is_none() && std::fs::read_dir(p.temporanei()).unwrap().next().is_none());
        assert!(m.github[0].bozza && m.github[0].commit == COMMIT);
        let detto = p.console.detto();
        assert!(detto.contains("isola-firma pubblica 3.1.0") && detto.contains(COMMIT) && detto.contains("untagged-1"), "{detto}");
    }

    /// La frase si chiede a compilazione finita e tolta, con lo zip già controllato.
    #[test]
    fn frase_chiesta_per_ultima() {
        let p = Prova::nuova();
        // Senza frase ci si ferma lì: i comandi visti sono quelli di prima della domanda.
        p.console.frasi.borrow_mut().clear();
        let errore = p.rilascia().unwrap_err();
        assert!(errore.starts_with("Annullato."), "{errore}");
        let f = &p.finto;
        assert_eq!(p.console.domande.borrow().len(), 1);
        assert!(f.posto("cargo") < f.posto("git worktree remove") && f.posto("git worktree remove") < f.posto("tar -xOf"));
        assert_eq!((f.visti("git tag --annotate"), f.visti("gh release create")), (0, 0));
        assert!(p.pulito());
    }

    #[test]
    fn frase_sbagliata_si_ripete() {
        let mut p = Prova::nuova();
        p.console = ConsoleFinta::con(&["un'altra frase qualunque", "ancora una sbagliata", FRASE]);
        assert_eq!(p.rilascia(), Ok(()));
        assert_eq!(p.console.domande.borrow().len(), 3);
        let mut p = Prova::nuova();
        p.console = ConsoleFinta::con(&["un'altra frase qualunque", "ancora una sbagliata", "e la terza anche", FRASE]);
        assert!(p.rilascia().unwrap_err().contains("frase segreta è sbagliata"));
        assert!(p.console.domande.borrow().len() == 3 && p.pulito());
    }

    #[test]
    fn fallimento_dopo_il_tag_pulisce() {
        let p = Prova::nuova();
        *p.finto.guasto.borrow_mut() = Some("gh release create".into());
        let errore = p.rilascia().unwrap_err();
        assert!(errore.contains("guasto di prova") && errore.contains("bozza v3.1.0 a metà") && errore.contains("Ho tolto il tag locale v3.1.0"), "{errore}");
        assert!(p.pulito());
        let comandi = p.finto.comandi.borrow();
        assert_eq!(*comandi.last().unwrap(), format!("git update-ref -d refs/tags/v3.1.0 {OGGETTO}"));
        // Il tag nel frattempo è diventato un altro: non è più nostro, e resta.
        let p = Prova::nuova();
        *p.finto.guasto.borrow_mut() = Some("gh release create".into());
        p.finto.prima_di("gh release create", |m| m.tag = Some((ALTRO_COMMIT.into(), COMMIT.into(), "tag".into())));
        let errore = p.rilascia().unwrap_err();
        assert!(errore.contains("resta") && !errore.contains("Ho tolto il tag"), "{errore}");
        assert_eq!(p.finto.mondo.borrow().tag.as_ref().unwrap().0, ALTRO_COMMIT);
    }

    /// Ogni comando dopo i controlli, uno per volta: l'errore si vede e di nostro non resta niente.
    #[test]
    fn fallimento_in_ogni_punto_pulisce() {
        let buona = Prova::nuova();
        buona.rilascia().unwrap();
        let da = buona.finto.posto("git worktree add");
        let mut visti = 0;
        for comando in &buona.finto.comandi.borrow()[da..] {
            let inizio: String = comando.split(' ').take(3).collect::<Vec<_>>().join(" ");
            if inizio == "git worktree remove" {
                continue; // sotto
            }
            let p = Prova::nuova();
            *p.finto.guasto.borrow_mut() = Some(if inizio.starts_with("cargo") { "cargo".into() } else { inizio.clone() });
            let errore = p.rilascia().unwrap_err();
            assert!(errore.contains("guasto di prova"), "{inizio}: {errore}");
            if inizio != "git rev-parse --verify" {
                assert!(p.pulito(), "{inizio}");
            }
            visti += 1;
        }
        assert!(visti >= 14, "{visti}");
        // Il worktree che non si toglie non ferma il rilascio: la cartella va via lo stesso, e si dice.
        let p = Prova::nuova();
        *p.finto.guasto.borrow_mut() = Some("git worktree remove".into());
        assert_eq!(p.rilascia(), Ok(()));
        assert!(p.console.detto().contains("git worktree prune"), "{}", p.console.detto());
        assert_eq!(std::fs::read_dir(p.temporanei()).unwrap().count(), 0);
        // Il terminale chiuso a bozza fatta: errore, ma il tag serve ancora.
        let mut p = Prova::nuova();
        p.console.chiusa_dopo = Some(2);
        assert!(p.rilascia().is_err());
        assert!(p.finto.mondo.borrow().tag.is_some() && p.finto.mondo.borrow().github.len() == 1);
    }

    /// Né la chiave né la frase finiscono in un argomento, in un errore, in ciò che si dice o in un file.
    #[test]
    fn mai_la_chiave_negli_argomenti() {
        for guasto in [None, Some("gh release create")] {
            let p = Prova::nuova();
            *p.finto.guasto.borrow_mut() = guasto.map(str::to_owned);
            let nei_file = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let (visti, dove) = (nei_file.clone(), p.temporanei());
            // Tutti i file che ci sono mentre lavora chi li potrebbe leggere.
            p.finto.prima_di("gh release create", move |_| {
                let mut resto = vec![dove.clone()];
                while let Some(c) = resto.pop() {
                    for voce in std::fs::read_dir(c).unwrap() {
                        let voce = voce.unwrap().path();
                        if voce.is_dir() { resto.push(voce) } else { visti.borrow_mut().push(std::fs::read(voce).unwrap()) }
                    }
                }
            });
            let esito = p.rilascia();
            assert_eq!(esito.is_ok(), guasto.is_none());
            let mut testi = nei_file.take();
            assert!(testi.len() >= 10, "{}", testi.len());
            testi.push(p.finto.comandi.borrow().join("\n").into_bytes());
            testi.push(p.console.detto().into_bytes());
            testi.push(p.console.domande.borrow().join("\n").into_bytes());
            testi.push(esito.err().unwrap_or_default().into_bytes());
            let cifrato = serde_json::from_slice::<serde_json::Value>(&p.file_della_chiave).unwrap()["cifrato"].as_str().unwrap().to_owned();
            let chiave = p.chiave().to_str().unwrap().to_owned();
            for (n, testo) in testi.iter().enumerate() {
                for segreto in [FRASE, &cifrato, &chiave] {
                    assert!(!contiene(testo, segreto.as_bytes()), "{n}");
                }
            }
        }
    }

    /// Dai file caricati nella bozza: li accetta il codice di isola, e ci si può aggiornare.
    #[test]
    fn manifest_prodotto_accettato_da_isola() {
        let p = Prova::nuova();
        p.rilascia().unwrap();
        let m = p.finto.mondo.borrow();
        let mut nomi: Vec<String> = m.github[0].file.iter().map(|(n, _)| n.clone()).collect();
        nomi.sort();
        assert_eq!(nomi, sei_nomi());
        let dove = tempfile::tempdir().unwrap();
        for (nome, byte) in &m.github[0].file {
            std::fs::write(dove.path().join(nome), byte).unwrap();
        }
        let firmato = aggiornamento::verifica_cartella(dove.path(), &p.chiavi).unwrap();
        let suo = firmato.manifest();
        assert_eq!((suo.versione, suo.pubblicata.as_str(), suo.note.as_str()), (versione(), "2026-12-28", "Rispondi a Claude dall'isola. Storico delle attività."));
        assert_eq!(aggiornamento::ammessa(suo, Versione::leggi("3.0.0").unwrap(), &[]), Ok(()));
        for (n, prodotto) in m.prodotti.iter().enumerate() {
            assert_eq!((suo.file[n].nome.as_str(), suo.file[n].dimensione, suo.file[n].sha256), (FILE[n], prodotto.len() as u64, verifica::sha256(prodotto)));
        }
        let grezzo: serde_json::Value = serde_json::from_slice(firmato.byte()).unwrap();
        assert_eq!(grezzo["commit"], COMMIT);
        assert!(aggiornamento::verifica_cartella(dove.path(), &[[1; 32]]).is_err());
    }

    #[test]
    fn sha_dello_zip_nel_manifest() {
        let p = Prova::nuova();
        p.rilascia().unwrap();
        let m = p.finto.mondo.borrow();
        let file = |nome: &str| &m.github[0].file.iter().find(|(n, _)| n == nome).unwrap().1;
        let firmato = aggiornamento::verifica(file(MANIFEST), std::str::from_utf8(file(FIRMA)).unwrap(), &p.chiavi).unwrap();
        let zip = file("isola-3.1.0-windows-x64.zip");
        assert_eq!((firmato.manifest().zip.dimensione, firmato.manifest().zip.sha256), (zip.len() as u64, verifica::sha256(zip)));
        let [a, b, c] = &m.prodotti;
        assert_eq!(*zip, zip_finto(&[(FILE[0], a), (FILE[1], b), (FILE[2], c), (LEGGIMI, b"Come si installa isola.\n")]));
    }

    /// Lo zip che non contiene i file compilati si scopre prima di chiedere la frase.
    #[test]
    fn zip_sbagliato_mai_firmato() {
        let p = Prova::nuova();
        let [a, b, _] = p.finto.mondo.borrow().prodotti.clone();
        let l = (LEGGIMI, &b"Come si installa isola.\n"[..]);
        for zip in [zip_finto(&[(FILE[0], &a), (FILE[1], &b), (FILE[2], &b), l]), zip_finto(&[(FILE[0], &a), (FILE[1], &b), l]), b"altro".to_vec()] {
            let p = Prova::nuova();
            p.mondo(|m| m.zip = Some(zip));
            assert!(p.rilascia().is_err());
            assert!(p.console.domande.borrow().is_empty() && p.pulito());
        }
        let [a, b, c] = p.finto.mondo.borrow().prodotti.clone();
        p.mondo(|m| m.zip = Some(zip_finto(&[(FILE[0], &a), (FILE[1], &b), (FILE[2], &c), (LEGGIMI, b"un altro")])));
        assert!(p.rilascia().unwrap_err().contains(LEGGIMI) && p.console.domande.borrow().is_empty());
    }

    #[test]
    fn compilazione_che_non_va() {
        for (caso, frase) in [("vuoto", "non lo accetterebbe"), ("grande", "non lo accetterebbe"), ("sorgenti", "ha cambiato i sorgenti")] {
            let p = Prova::nuova();
            p.mondo(|m| if caso == "sorgenti" {
                m.stato_del_worktree = " M crates/x.rs\0".into();
            } else {
                m.prodotti[1] = vec![1; if caso == "vuoto" { 0 } else { TETTO_FILE as usize + 1 }];
            });
            let errore = p.rilascia().unwrap_err();
            assert!(errore.contains(frase), "{caso}: {errore}");
            assert!(p.console.domande.borrow().is_empty() && p.pulito(), "{caso}");
        }
    }

    #[test]
    fn indirizzi_di_origin() {
        for si in ["https://github.com/paolobets/itsyhome-windows", "https://github.com/paolobets/itsyhome-windows.git", "git@github.com:paolobets/itsyhome-windows.git", "ssh://git@github.com/paolobets/itsyhome-windows.git"] {
            assert!(di_isola(si), "{si}");
        }
        for no in ["", "https://github.com/paolobets/itsyhome-windows2", "http://github.com/paolobets/itsyhome-windows", "https://github.com.example.com/paolobets/itsyhome-windows", "https://u:p@github.com/paolobets/itsyhome-windows", "C:/altro", "https://github.com/paolobets/itsyhome-windows\nhttps://example.com"] {
            assert!(!di_isola(no), "{no}");
        }
        let p = Prova::nuova();
        p.mondo(|m| m.origine = "https://io:segretissima@github.com/altri/x".into());
        assert!(!p.rilascia().unwrap_err().contains("segretissima"));
    }

    #[test]
    fn note_dal_changelog() {
        let sua = |testo: &str| sezione(testo, versione()).and_then(|s| presentazione(&s).ok());
        assert_eq!(sua(NOVITA).as_deref(), Some("Rispondi a Claude dall'isola. Storico delle attività."));
        assert_eq!(sua("## [3.1.0]\nSubito sotto.\n### Added\n- x").as_deref(), Some("Subito sotto."));
        assert_eq!(sua(&format!("## [3.1.0]\n\n{}\n", "è".repeat(500))).map(|n| n.chars().count()), Some(500));
        assert_eq!(sua(&format!("## [3.1.0]\n\n{}\n", "è".repeat(501))), None);
        assert_eq!(sua("## [3.1.0]\n## [3.0.0]\n\nLa prima.\n"), None, "le note di un'altra versione");
        assert_eq!(sezione(NOVITA, versione()).unwrap(), "Rispondi a Claude dall'isola.\nStorico delle attività.\n\n### Added\n- **Una cosa**.");
    }

    /// I file veri del repository hanno la forma che `rilascia` si aspetta.
    #[test]
    fn file_del_repository_leggibili() {
        assert!(versione_di(&include_str!("../../assistente/Cargo.toml").replace("\r\n", "\n")).is_some());
        assert!(include_str!("../../../CHANGELOG.md").contains("\n## [Unreleased]"));
    }
}
