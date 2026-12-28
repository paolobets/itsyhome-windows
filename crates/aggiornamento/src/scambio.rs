//! Lo scambio dei file installati con quelli di una versione pronta, e il ritorno (spec §5.5,
//! punti 4–8; D8, D9, D12).
//!
//! Dentro la cartella di isola:
//! - `.aggiornamento\<versione>\`: una versione scaricata, con manifest e firma;
//! - `.precedente\`: i file tolti dall'ultimo scambio, per tornare indietro;
//! - `.scartata\`: file da cancellare appena nessuno li usa più.
//!
//! # Che cosa trova chi riparte
//!
//! L'ordine è: verifica, `.precedente` vuota, registro (`scambio` in `aggiornamento.json`), e poi per
//! ogni file di `ORDINE` due rinomine: quello installato in `.precedente`, quello nuovo al suo posto.
//! `assistente.exe` è l'ultimo, quindi la versione che riparte dice da sola a che punto si era.
//!
//! | Interruzione | Riparte | Trova | `riprendi` |
//! |---|---|---|---|
//! | prima del registro | la vecchia | i suoi file; `.precedente` vuota o a metà | `Niente` |
//! | dal registro alla prima rinomina | la vecchia | i suoi file | `RimessoAPosto`, senza spostare nulla |
//! | fra le due rinomine di un altro file | la vecchia | quel file manca, i precedenti sono nuovi | `RimessoAPosto` |
//! | prima di `assistente.exe` | la vecchia | tutti gli altri file nuovi | `RimessoAPosto` |
//! | fra le due rinomine di `assistente.exe` | nessuna | l'eseguibile manca: caso scoperto (D9) | — |
//! | dopo l'ultima rinomina, o in prova | la nuova | tutti i file nuovi | `Completato` |
//! | nel ritorno, prima di toccare `assistente.exe` | la nuova | tutti i file nuovi; è già esclusa | `Completato` |
//! | nel ritorno, fra le due rinomine di `assistente.exe` | nessuna | come sopra: caso scoperto | — |
//! | nel ritorno, dopo `assistente.exe` | la vecchia | gli altri file ancora nuovi | `RimessoAPosto` |
//!
//! Due cose reggono la tabella:
//! - `.precedente` si svuota **prima** di scrivere il registro. Al contrario, uno spegnimento in mezzo
//!   farebbe rimettere al posto dei file installati quelli di due versioni fa.
//! - Un file di `.precedente` che non si riesce né a cancellare né a spostare non si confonde con
//!   quelli dello scambio: si passa a una cartella nuova, `.precedente-2` e così via. Vale quella col
//!   numero più alto, e finché c'è il registro non si toglie.
//!
//! Se la ripresa non riesce (`NonRiuscita`) il registro resta e si riprova all'avvio dopo. Al posto di
//! un file che non si è lasciato rimettere va quello nuovo o, se nemmeno quello si sposta, una copia
//! del vecchio.

use crate::client::ErroreAggiornamento;
use crate::impronta::{impronta_file, ErroreFile};
use crate::manifest::{verifica, ErroreManifest, Firmato};
use crate::stato::{ScambioInCorso, Stato};
use crate::versione::{Versione, FILE, FIRMA, MANIFEST, TETTO_MANIFEST};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// L'ordine dello scambio: `assistente.exe` è l'ultimo (D9).
const ORDINE: [&str; 5] = [FILE[0], FILE[1], MANIFEST, FIRMA, FILE[2]];
const PRINCIPALE: &str = FILE[2];
/// Quante cartelle `.precedente` si provano al più, contando la prima.
const PRECEDENTI: u32 = 9;
/// Una firma Ed25519 in base64 è di 88 caratteri.
const TETTO_FIRMA: usize = 1024;
/// Rimettendo a posto si riprova: un altro programma può tenere un file per un attimo.
const TENTATIVI: u32 = 4;
const FRA_I_TENTATIVI: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 100 });

/// Le cartelle dello scambio. Quella di isola la dice chi chiama: qui non si ricava mai.
pub struct Cartelle {
    app: PathBuf,
}

impl Cartelle {
    pub fn nuova(app: PathBuf) -> Cartelle {
        Cartelle { app }
    }

    pub fn app(&self) -> &Path {
        &self.app
    }

    /// Dove sta una versione scaricata.
    pub fn pronta(&self, v: Versione) -> PathBuf {
        self.pronte().join(v.to_string())
    }

    /// I file tolti dall'ultimo scambio: quasi sempre `.precedente`, vedi in testa al modulo.
    pub fn precedente(&self) -> PathBuf {
        self.precedente_numero(self.ultima_precedente().unwrap_or(1))
    }

    pub fn scartata(&self) -> PathBuf {
        self.app.join(".scartata")
    }

    fn pronte(&self) -> PathBuf {
        self.app.join(".aggiornamento")
    }

    fn precedente_numero(&self, n: u32) -> PathBuf {
        self.app.join(if n == 1 { ".precedente".to_owned() } else { format!(".precedente-{n}") })
    }

    fn ultima_precedente(&self) -> Option<u32> {
        (1..=PRECEDENTI).rev().find(|n| self.precedente_numero(*n).is_dir())
    }
}

/// La rinomina, dietro un'interfaccia: i test la fanno fallire o interrompere dove serve.
pub trait Rinomina {
    fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()>;
}

pub struct RinominaVera;

impl Rinomina for RinominaVera {
    fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()> {
        std::fs::rename(da, a)
    }
}

/// Perché non si è installato. Frasi fisse, senza percorsi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErroreScambio {
    /// I file pronti non sono (più) quelli firmati, o non sono della versione chiesta.
    Verifica(ErroreAggiornamento),
    /// Il registro non si scrive o non si legge: nessun file è stato toccato.
    Registro,
    /// Un file non si è lasciato spostare; quelli di prima sono di nuovo al loro posto.
    File,
    /// Uno scambio di prima non si riesce a rimettere a posto: non se ne comincia un altro.
    InSospeso,
    /// Il ritorno è rimasto a metà: ci riprova il prossimo avvio, con `riprendi`.
    RitornoIncompleto,
    /// Non si può sapere se la versione nuova parte: nessun file è stato toccato.
    Sorvegliante,
}

impl std::fmt::Display for ErroreScambio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreScambio::Verifica(e) => return e.fmt(f),
            ErroreScambio::Registro => "non riesco a scrivere lo stato dell'aggiornamento",
            ErroreScambio::File => "un file di isola è in uso o non si può sostituire",
            ErroreScambio::InSospeso => "un aggiornamento di prima è rimasto a metà",
            ErroreScambio::RitornoIncompleto => "non riesco a rimettere tutti i file di prima",
            ErroreScambio::Sorvegliante => "non riesco a controllare l'avvio della versione nuova",
        })
    }
}

impl std::error::Error for ErroreScambio {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EsitoInstalla {
    /// La versione nuova gira e lo ha detto.
    Sano,
    /// La versione nuova non è partita: ci sono di nuovo i file di prima. Riavviarli spetta a chi
    /// chiama.
    TornatoIndietro,
    NonFatto(ErroreScambio),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ripresa {
    Niente,
    /// Ci sono di nuovo tutti i file della versione vecchia.
    RimessoAPosto,
    /// Lo scambio era completo.
    Completato,
    /// Qualcosa non si è lasciato rimettere, o lo stato non si legge: si riprova al prossimo avvio.
    NonRiuscita,
}

pub struct Installazione<'a> {
    pub cartelle: &'a Cartelle,
    /// La cartella di `aggiornamento.json`.
    pub dati: &'a Path,
    pub da: Versione,
    pub a: Versione,
    pub chiavi: &'a [[u8; 32]],
    /// Il nome dell'evento con cui la versione nuova dice di essere sana.
    pub evento: &'a str,
    /// Quanto la si aspetta.
    pub limite: Duration,
    pub rinomina: &'a dyn Rinomina,
}

/// Se nella cartella di isola si possono creare e togliere file.
pub fn scrivibile(app: &Path) -> bool {
    let prova = app.join(format!(".isola-prova-{}", std::process::id()));
    std::fs::File::create_new(&prova).is_ok() && std::fs::remove_file(&prova).is_ok()
}

/// Se è una cartella di compilazione di cargo (D11), che ci tiene il suo `.cargo-lock`.
pub fn di_sviluppo(app: &Path) -> bool {
    app.join(".cargo-lock").exists()
}

/// Rifà sul disco la firma del manifest e le impronte dei tre eseguibili. Un file che manca o è
/// diverso è `NonValido`; uno che c'è e non si legge è `Disco`.
pub fn verifica_cartella(dir: &Path, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreAggiornamento> {
    let firmato = manifest_di(dir, chiavi)?;
    for file in &firmato.manifest().file {
        let p = dir.join(&file.nome);
        match impronta_file(&p, file.dimensione) {
            Ok(sua) if sua == file.sha256 => {}
            Err(ErroreFile::Lettura) if !matches!(p.try_exists(), Ok(false)) => return Err(ErroreAggiornamento::Disco),
            _ => return Err(ErroreAggiornamento::NonValido),
        }
    }
    Ok(firmato)
}

/// Il manifest di una cartella, con la firma verificata; gli eseguibili non si guardano.
fn manifest_di(dir: &Path, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreAggiornamento> {
    let byte = leggi_entro(&dir.join(MANIFEST), TETTO_MANIFEST)?;
    let firma = leggi_entro(&dir.join(FIRMA), TETTO_FIRMA)?;
    let firma = std::str::from_utf8(&firma).map_err(|_| ErroreAggiornamento::Manifest(ErroreManifest::Firma))?;
    verifica(&byte, firma, chiavi).map_err(ErroreAggiornamento::Manifest)
}

/// I byte di un file, al più uno oltre il tetto: basta perché chi li controlla lo rifiuti.
fn leggi_entro(p: &Path, tetto: usize) -> Result<Vec<u8>, ErroreAggiornamento> {
    let mut byte = Vec::new();
    let letto = std::fs::File::open(p).and_then(|f| f.take(tetto as u64 + 1).read_to_end(&mut byte));
    match letto {
        Ok(_) => Ok(byte),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(ErroreAggiornamento::NonValido),
        Err(_) => Err(ErroreAggiornamento::Disco),
    }
}

/// Mette i file di `a` al posto di quelli installati. Se riesce il registro resta, finché non si sa
/// se la versione nuova parte: lo chiudono `conferma`, `torna_indietro` o `riprendi`.
pub(crate) fn scambia(i: &Installazione) -> Result<(), ErroreScambio> {
    let c = i.cartelle;
    // Prima di tutto: con uno scambio a metà `.precedente` ha le sole copie dei file di prima.
    let stato = Stato::carica(i.dati).map_err(|_| ErroreScambio::Registro)?;
    if stato.scambio.is_some() && riprendi(c, i.dati, i.da, i.rinomina) == Ripresa::NonRiuscita {
        return Err(ErroreScambio::InSospeso);
    }
    let pronta = c.pronta(i.a);
    // H4-9: chiunque giri come questo utente può aver cambiato i file dopo lo scaricamento.
    let firmato = verifica_cartella(&pronta, i.chiavi).map_err(ErroreScambio::Verifica)?;
    if firmato.manifest().versione != i.a || i.a == i.da {
        return Err(ErroreScambio::Verifica(ErroreAggiornamento::NonValido));
    }
    let precedente = precedente_vuota(c).ok_or(ErroreScambio::File)?;
    let registro = ScambioInCorso { da: i.da, a: i.a, extra: Default::default() };
    Stato::aggiorna(i.dati, |s| s.scambio = Some(registro)).map_err(|_| ErroreScambio::Registro)?;
    if metti(c.app(), &precedente, &pronta, i.rinomina).is_ok() {
        return Ok(());
    }
    annulla(c, i.a, i.rinomina).map_err(|_| ErroreScambio::RitornoIncompleto)?;
    chiudi(c, i.dati, |_| {});
    Err(ErroreScambio::File)
}

fn metti(app: &Path, precedente: &Path, pronta: &Path, r: &dyn Rinomina) -> io::Result<()> {
    for nome in ORDINE {
        let installato = app.join(nome);
        // Manifest e firma possono mancare: la prima versione si installa a mano, senza.
        if FILE.contains(&nome) || installato.try_exists()? {
            r.rinomina(&installato, &precedente.join(nome))?;
        }
        r.rinomina(&pronta.join(nome), &installato)?;
    }
    Ok(())
}

/// La versione nuova è sana: lo scambio è chiuso.
pub(crate) fn conferma(dati: &Path) {
    // Se non si scrive ci pensa `riprendi` al prossimo avvio.
    let _ = Stato::aggiorna(dati, completato);
}

fn completato(s: &mut Stato) {
    s.scambio = None;
    s.pronta = None;
}

/// La versione nuova, già ferma, non è partita: tornano i file di prima, i suoi vanno in `.scartata`
/// e non si riprova.
pub(crate) fn torna_indietro(i: &Installazione) -> EsitoInstalla {
    let escludi = |s: &mut Stato| {
        escludi(s, i.a);
        if s.pronta == Some(i.a) {
            s.pronta = None;
        }
    };
    // Prima dei file: se il PC si spegne nel mezzo, è già esclusa. Se non si scrive si torna indietro
    // lo stesso, e lo riscrive `chiudi`.
    let _ = Stato::aggiorna(i.dati, escludi);
    if annulla(i.cartelle, i.a, i.rinomina).is_err() {
        return EsitoInstalla::NonFatto(ErroreScambio::RitornoIncompleto);
    }
    chiudi(i.cartelle, i.dati, escludi);
    let pronta = i.cartelle.pronta(i.a);
    for nome in ORDINE {
        let _ = scarta(i.cartelle, &pronta.join(nome));
    }
    let _ = std::fs::remove_dir(pronta);
    EsitoInstalla::TornatoIndietro
}

fn escludi(s: &mut Stato, v: Versione) {
    if !s.escluse.contains(&v) {
        s.escluse.push(v);
    }
}

/// I file di prima sono al loro posto: toglie il registro, e solo dopo la cartella `.precedente`
/// rimasta vuota (vedi in testa al modulo).
fn chiudi(c: &Cartelle, dati: &Path, cambia: impl FnOnce(&mut Stato)) {
    let scritto = Stato::aggiorna(dati, |s| {
        s.scambio = None;
        cambia(s);
    });
    if scritto.is_ok() {
        let _ = std::fs::remove_dir(c.precedente());
    }
}

/// Rifà al contrario quello che dello scambio verso `a` è stato fatto. Lo ricava dal disco, quindi si
/// può ripetere da qualunque punto. Comincia da `assistente.exe`: se quello non torna, gli altri
/// restano come sono e non nasce un misto con la versione nuova.
fn annulla(c: &Cartelle, a: Versione, r: &dyn Rinomina) -> io::Result<()> {
    let (precedente, pronta) = (c.precedente(), c.pronta(a));
    std::fs::create_dir_all(&pronta)?;
    let mut esito = Ok(());
    for nome in ORDINE.into_iter().rev() {
        let suo = rimetti(c, &precedente, &pronta, nome, r);
        if suo.is_err() {
            esito = suo;
            if nome == PRINCIPALE {
                break;
            }
        }
    }
    esito
}

fn rimetti(c: &Cartelle, precedente: &Path, pronta: &Path, nome: &str, r: &dyn Rinomina) -> io::Result<()> {
    let (installato, vecchio, nuovo) = (c.app().join(nome), precedente.join(nome), pronta.join(nome));
    if !vecchio.try_exists()? {
        // Non ancora toccato, o già rimesso. Oppure un manifest che la versione vecchia non aveva: se
        // quello pronto non c'è più, è quello installato.
        let aggiunto = !FILE.contains(&nome) && installato.try_exists()? && !nuovo.try_exists()?;
        return if aggiunto { con_pazienza(r, &installato, &nuovo) } else { Ok(()) };
    }
    if installato.try_exists()? {
        // Con anche il nuovo al suo posto in `pronta`, quello installato è la copia fatta qui sotto.
        let dove = if nuovo.try_exists()? { posto_in_scartata(c, nome)? } else { nuovo.clone() };
        con_pazienza(r, &installato, &dove)?;
    }
    let esito = con_pazienza(r, &vecchio, &installato);
    if esito.is_err() && r.rinomina(&nuovo, &installato).is_err() {
        // Meglio una copia di niente: senza `assistente.exe` isola non riparte più.
        let _ = std::fs::copy(&vecchio, &installato);
    }
    esito
}

fn con_pazienza(r: &dyn Rinomina, da: &Path, a: &Path) -> io::Result<()> {
    for _ in 1..TENTATIVI {
        if r.rinomina(da, a).is_ok() {
            return Ok(());
        }
        std::thread::sleep(FRA_I_TENTATIVI);
    }
    r.rinomina(da, a)
}

/// All'avvio, prima di tutto: chiude lo scambio rimasto aperto, se c'è. Non fallisce mai in un modo
/// che impedisca a isola di partire.
pub fn riprendi(c: &Cartelle, dati: &Path, propria: Versione, r: &dyn Rinomina) -> Ripresa {
    let scambio = match Stato::carica(dati) {
        Ok(Stato { scambio: Some(s), .. }) => s,
        Ok(_) => return Ripresa::Niente,
        Err(_) => return Ripresa::NonRiuscita,
    };
    if propria == scambio.a {
        conferma(dati);
        Ripresa::Completato
    } else if propria == scambio.da {
        if annulla(c, scambio.a, r).is_err() {
            return Ripresa::NonRiuscita;
        }
        chiudi(c, dati, |_| {});
        Ripresa::RimessoAPosto
    } else {
        // Isola è stata reinstallata a mano: il registro parla di file che non ci sono più.
        let _ = Stato::aggiorna(dati, |s| s.scambio = None);
        Ripresa::Niente
    }
}

/// Il ritorno manuale (D8): riverifica `.precedente` e ne fa una versione pronta, da passare a
/// `installa`. Quella che gira ora non si ripropone.
pub fn prepara_ritorno(c: &Cartelle, dati: &Path, chiavi: &[[u8; 32]]) -> Result<Versione, ErroreAggiornamento> {
    let precedente = c.precedente();
    let versione = verifica_cartella(&precedente, chiavi)?.manifest().versione;
    // Solo il manifest: gli eseguibili che si abbandonano non serve che siano buoni. Se non si legge
    // il ritorno si fa lo stesso, e quella versione si riproporrà.
    if let Ok(attuale) = manifest_di(c.app(), chiavi) {
        Stato::aggiorna(dati, |s| escludi(s, attuale.manifest().versione)).map_err(|_| ErroreAggiornamento::Disco)?;
    }
    let pronta = c.pronta(versione);
    crate::scarica::svuota(&pronta);
    std::fs::create_dir_all(c.pronte()).and_then(|()| std::fs::rename(&precedente, &pronta)).map_err(|_| ErroreAggiornamento::Disco)?;
    Ok(versione)
}

/// Toglie quello che non serve più: `.scartata`, le `.precedente` superate e le versioni scaricate
/// tranne `tieni`. Quello che è in uso resta per la prossima volta. Cancella i file per nome: ciò che
/// isola non ha messo lì non si tocca.
pub fn pulisci(c: &Cartelle, tieni: Option<Versione>) {
    for n in 1..c.ultima_precedente().unwrap_or(1) {
        libera(c, &c.precedente_numero(n));
    }
    for voce in voci(&c.pronte()) {
        let versione = voce.file_name().and_then(|n| n.to_str()).and_then(Versione::leggi);
        if versione.is_some() && versione != tieni {
            crate::scarica::svuota(&voce);
        }
    }
    let _ = std::fs::remove_dir(c.pronte());
    for voce in voci(&c.scartata()) {
        let nostro = |n: &str| ORDINE.iter().any(|nome| n.strip_prefix(nome).is_some_and(numerato));
        if voce.file_name().and_then(|n| n.to_str()).is_some_and(nostro) {
            let _ = std::fs::remove_file(voce);
        }
    }
    let _ = std::fs::remove_dir(c.scartata());
}

fn voci(cartella: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(cartella).map(|v| v.flatten().map(|v| v.path()).collect()).unwrap_or_default()
}

/// Quello che `posto_in_scartata` può aggiungere a un nome: niente, o `.N`.
fn numerato(coda: &str) -> bool {
    coda.is_empty() || coda.strip_prefix('.').is_some_and(|n| n.parse::<u32>().is_ok())
}

/// Una `.precedente` senza nessuno dei nostri file, che da qui in poi è quella che dà
/// `Cartelle::precedente`. `None` se non si riesce ad averla.
fn precedente_vuota(c: &Cartelle) -> Option<PathBuf> {
    for n in (1..=PRECEDENTI).rev() {
        libera(c, &c.precedente_numero(n));
    }
    let n = match c.ultima_precedente() {
        None => 1,
        Some(n) if ORDINE.iter().all(|nome| matches!(c.precedente_numero(n).join(nome).try_exists(), Ok(false))) => n,
        Some(n) if n < PRECEDENTI => n + 1,
        Some(_) => return None,
    };
    let cartella = c.precedente_numero(n);
    std::fs::create_dir_all(&cartella).ok()?;
    Some(cartella)
}

/// Toglie i nostri file da una `.precedente`: li cancella, o li sposta se girano ancora (D12). E la
/// cartella, se resta vuota.
fn libera(c: &Cartelle, cartella: &Path) {
    for nome in ORDINE {
        let file = cartella.join(nome);
        if std::fs::remove_file(&file).is_err() {
            let _ = scarta(c, &file);
        }
    }
    let _ = std::fs::remove_dir(cartella);
}

fn scarta(c: &Cartelle, file: &Path) -> io::Result<()> {
    if !file.try_exists()? {
        return Ok(());
    }
    let nome = file.file_name().and_then(|n| n.to_str()).ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::rename(file, posto_in_scartata(c, nome)?)
}

/// Un nome libero in `.scartata`, che si crea se manca.
fn posto_in_scartata(c: &Cartelle, nome: &str) -> io::Result<PathBuf> {
    let cartella = c.scartata();
    std::fs::create_dir_all(&cartella)?;
    let mut posto = cartella.join(nome);
    let mut n = 0u32;
    while posto.try_exists()? {
        n += 1;
        posto = cartella.join(format!("{nome}.{n}"));
    }
    Ok(posto)
}

/// Una cartella installata e una versione pronta, tutto in una cartella temporanea.
#[cfg(test)]
pub(crate) mod banco {
    use super::*;
    use crate::prova::{pubblica, Rilascio, SEME};
    use crate::stato::Stato;

    pub struct Banco {
        pub cartelle: Cartelle,
        pub dati: PathBuf,
        pub vecchio: Rilascio,
        pub nuovo: Rilascio,
        pub evento: String,
        pub limite: Duration,
        chiavi: [[u8; 32]; 1],
        /// La versione installata ha manifest e firma accanto.
        con_manifest: bool,
        // Ultima: si cancella dopo tutto il resto.
        pub base: tempfile::TempDir,
    }

    /// I cinque file di una cartella, nell'ordine dello scambio.
    pub fn dentro(cartella: &Path) -> [Option<Vec<u8>>; 5] {
        ORDINE.map(|nome| std::fs::read(cartella.join(nome)).ok())
    }

    pub fn di(r: &Rilascio) -> [Option<Vec<u8>>; 5] {
        [&r.file[0], &r.file[1], &r.manifest, &r.firma, &r.file[2]].map(|b| Some(b.clone()))
    }

    pub fn vuota() -> [Option<Vec<u8>>; 5] {
        [const { None }; 5]
    }

    pub fn metti(cartella: &Path, r: &Rilascio) {
        std::fs::create_dir_all(cartella).unwrap();
        for (nome, byte) in ORDINE.iter().zip(di(r)) {
            std::fs::write(cartella.join(nome), byte.unwrap()).unwrap();
        }
    }

    impl Banco {
        /// Installata la 3.0.0, pronta la 3.1.0: tutti i file diversi fra loro.
        pub fn nuovo() -> Banco {
            Banco::con([vec![21; 30], vec![22; 4_000], vec![23; 90_000]], Rilascio::nuovo("3.1.0").file)
        }

        pub fn con(vecchi: [Vec<u8>; 3], nuovi: [Vec<u8>; 3]) -> Banco {
            let base = tempfile::tempdir().unwrap();
            let cartelle = Cartelle::nuova(base.path().join("isola"));
            let (vecchio, nuovo) = (Rilascio::con_file("3.0.0", vecchi), Rilascio::con_file("3.1.0", nuovi));
            metti(cartelle.app(), &vecchio);
            metti(&cartelle.pronta(nuovo.versione), &nuovo);
            let b = Banco {
                cartelle,
                dati: base.path().join("dati"),
                vecchio,
                nuovo,
                evento: String::new(),
                limite: Duration::from_secs(2),
                chiavi: [pubblica(&SEME)],
                con_manifest: true,
                base,
            };
            b.stato_prima().salva(&b.dati).unwrap();
            b
        }

        /// Lo stato prima dello scambio. I campi che lo scambio non deve toccare sono tutti pieni.
        pub fn stato_prima(&self) -> Stato {
            Stato {
                ultimo_controllo: Some(77),
                pronta: Some(self.nuovo.versione),
                al_prossimo_avvio: Some(Versione::leggi("3.2.0").unwrap()),
                escluse: vec![Versione::leggi("2.9.9").unwrap()],
                propria_verificata: Some(self.vecchio.versione),
                extra: serde_json::from_str(r#"{"domani":{"x":1}}"#).unwrap(),
                ..Stato::default()
            }
        }

        pub fn installazione<'a>(&'a self, rinomina: &'a dyn Rinomina) -> Installazione<'a> {
            Installazione {
                cartelle: &self.cartelle,
                dati: &self.dati,
                da: self.vecchio.versione,
                a: self.nuovo.versione,
                chiavi: &self.chiavi,
                evento: &self.evento,
                limite: self.limite,
                rinomina,
            }
        }

        pub fn chiavi(&self) -> &[[u8; 32]] {
            &self.chiavi
        }

        pub fn stato(&self) -> Stato {
            Stato::leggi(&self.dati)
        }

        pub fn app(&self) -> [Option<Vec<u8>>; 5] {
            dentro(self.cartelle.app())
        }

        pub fn pronta(&self) -> [Option<Vec<u8>>; 5] {
            dentro(&self.cartelle.pronta(self.nuovo.versione))
        }

        pub fn precedente(&self) -> [Option<Vec<u8>>; 5] {
            dentro(&self.cartelle.precedente())
        }

        /// I file della versione installata prima dello scambio.
        pub fn vecchi(&self) -> [Option<Vec<u8>>; 5] {
            let mut file = di(&self.vecchio);
            if !self.con_manifest {
                (file[2], file[3]) = (None, None);
            }
            file
        }

        /// Senza manifest accanto agli eseguibili, come la prima versione installata a mano.
        pub fn senza_manifest(mut self) -> Banco {
            for nome in [MANIFEST, FIRMA] {
                std::fs::remove_file(self.cartelle.app().join(nome)).unwrap();
            }
            self.con_manifest = false;
            self
        }
    }
}

#[cfg(test)]
mod test {
    use super::banco::{dentro, di, metti, vuota, Banco};
    use super::*;
    use crate::manifest::ErroreManifest;
    use crate::prova::{pubblica, Rilascio, ALTRO_SEME};
    use crate::stato::{ScambioInCorso, Stato};
    use std::cell::RefCell;
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

    #[derive(Clone, Copy, PartialEq)]
    enum Guasto {
        Nessuno,
        /// Solo la rinomina numero `n` (da 0) non riesce.
        Alla(usize),
        /// Dalla numero `n` in poi non ne riesce più nessuna.
        Dalla(usize),
        /// Il PC si spegne quando ne sono riuscite `n`: da lì non gira più niente, nemmeno i rimedi.
        SpentoDopo(usize),
    }

    /// Rinomina davvero, si guasta quando le si dice, e ricorda che cosa le è stato chiesto.
    struct Finta {
        guasto: Guasto,
        chieste: RefCell<Vec<(PathBuf, PathBuf)>>,
    }

    impl Finta {
        fn nuova(guasto: Guasto) -> Finta {
            Finta { guasto, chieste: RefCell::new(Vec::new()) }
        }

        fn quante(&self) -> usize {
            self.chieste.borrow().len()
        }
    }

    impl Rinomina for Finta {
        fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()> {
            let n = self.quante();
            if self.guasto == Guasto::SpentoDopo(n) {
                // Senza passare dal messaggio di panico: qui è voluto.
                resume_unwind(Box::new("spento"));
            }
            self.chieste.borrow_mut().push((da.to_owned(), a.to_owned()));
            match self.guasto {
                Guasto::Alla(g) if n == g => Err(io::Error::other("guasto")),
                Guasto::Dalla(g) if n >= g => Err(io::Error::other("guasto")),
                _ => std::fs::rename(da, a),
            }
        }
    }

    /// Vero se il PC «si è spento» durante `f`.
    fn spento<T>(f: impl FnOnce() -> T) -> bool {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(_) => false,
            Err(p) => {
                assert_eq!(p.downcast_ref::<&str>(), Some(&"spento"), "un panico vero");
                true
            }
        }
    }

    fn banchi() -> [Banco; 2] {
        [Banco::nuovo(), Banco::nuovo().senza_manifest()]
    }

    /// Quante rinomine fa uno scambio intero.
    fn quante(b: &Banco) -> usize {
        if b.vecchi()[2].is_some() { 10 } else { 8 }
    }

    /// Il registro, com'è sul disco durante uno scambio.
    fn registro(b: &Banco) -> Option<ScambioInCorso> {
        Some(ScambioInCorso { da: b.vecchio.versione, a: b.nuovo.versione, extra: Default::default() })
    }

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    #[test]
    fn scambio_riuscito() {
        for b in banchi() {
            // Un ritorno manuale di prima: lascia il posto.
            metti(&b.cartelle.precedente(), &Rilascio::con_file("2.9.0", [vec![31; 9], vec![32; 9], vec![33; 9]]));
            /// Guarda il registro al momento della prima rinomina.
            struct Guarda<'a>(&'a Banco, Finta, RefCell<Option<ScambioInCorso>>);
            impl Rinomina for Guarda<'_> {
                fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()> {
                    if self.1.quante() == 0 {
                        *self.2.borrow_mut() = self.0.stato().scambio;
                        assert!(self.0.precedente() == vuota(), "la precedente si svuota prima");
                    }
                    self.1.rinomina(da, a)
                }
            }
            let guarda = Guarda(&b, Finta::nuova(Guasto::Nessuno), RefCell::default());
            assert_eq!(scambia(&b.installazione(&guarda)), Ok(()));
            assert_eq!(*guarda.2.borrow(), registro(&b), "il registro c'è già alla prima rinomina");
            assert!(b.app() == di(&b.nuovo));
            assert!(b.precedente() == b.vecchi());
            assert!(b.pronta() == vuota());
            let chieste = guarda.1.chieste.borrow();
            assert_eq!(chieste.len(), quante(&b));
            // D9: quando si tocca `assistente.exe` tutto il resto è già a posto.
            let suoi: Vec<bool> = chieste.iter().map(|(_, a)| a.file_name().unwrap() == "assistente.exe").collect();
            assert_eq!(suoi.iter().position(|s| *s), Some(chieste.len() - 2));
            // Finché la versione nuova non è sana il registro resta; il resto dello stato è intatto.
            assert_eq!(b.stato(), Stato { scambio: registro(&b), ..b.stato_prima() });
            conferma(&b.dati);
            assert_eq!(b.stato(), Stato { pronta: None, ..b.stato_prima() });
        }
    }

    #[test]
    fn errore_a_ogni_passo_torna_come_prima() {
        for senza in [false, true] {
            let banco = || if senza { Banco::nuovo().senza_manifest() } else { Banco::nuovo() };
            for n in 0..quante(&banco()) {
                let b = banco();
                assert_eq!(scambia(&b.installazione(&Finta::nuova(Guasto::Alla(n)))), Err(ErroreScambio::File), "{n}");
                assert!(b.app() == b.vecchi(), "{n}: i file installati");
                assert!(b.pronta() == di(&b.nuovo), "{n}: la versione pronta");
                assert!(b.precedente() == vuota(), "{n}");
                assert_eq!(b.stato(), b.stato_prima(), "{n}");
                // Si può riprovare subito.
                assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()), "{n}");
            }
            // Oltre l'ultima rinomina non c'è nulla che possa guastarsi.
            let b = banco();
            assert_eq!(scambia(&b.installazione(&Finta::nuova(Guasto::Alla(quante(&b))))), Ok(()));
        }
    }

    /// Nemmeno i rimedi riescono: `assistente.exe` c'è lo stesso, intero, e il registro resta per il
    /// prossimo avvio, che rimette tutto a posto.
    #[test]
    fn guasto_che_resta_lascia_un_isola_che_parte() {
        for n in 1..10 {
            let b = Banco::nuovo();
            assert_eq!(scambia(&b.installazione(&Finta::nuova(Guasto::Dalla(n)))), Err(ErroreScambio::RitornoIncompleto), "{n}");
            assert!(b.app()[4] == b.vecchi()[4], "{n}: l'eseguibile di prima");
            assert_eq!(b.stato(), Stato { scambio: registro(&b), ..b.stato_prima() }, "{n}");
            // La ripresa stessa fallisce: niente panico, e isola resta quella che è appena partita.
            let da = b.vecchio.versione;
            assert_eq!(riprendi(&b.cartelle, &b.dati, da, &Finta::nuova(Guasto::Dalla(0))), Ripresa::NonRiuscita, "{n}");
            assert!(b.app()[4] == b.vecchi()[4], "{n}: dopo la ripresa fallita");
            assert_eq!(b.stato().scambio, registro(&b), "{n}");
            // Con lo scambio in sospeso non se ne comincia un altro: svuoterebbe `.precedente`.
            let ferma = Finta::nuova(Guasto::Dalla(0));
            assert_eq!(scambia(&b.installazione(&ferma)), Err(ErroreScambio::InSospeso), "{n}");
            assert!(b.app()[4] == b.vecchi()[4]);
            assert_eq!(riprendi(&b.cartelle, &b.dati, da, &RinominaVera), Ripresa::RimessoAPosto, "{n}");
            assert!(b.app() == b.vecchi(), "{n}");
            assert!(b.pronta() == di(&b.nuovo), "{n}");
            assert_eq!(b.stato(), b.stato_prima(), "{n}");
        }
        // Alla prima non c'è ancora niente da rimettere.
        let b = Banco::nuovo();
        assert_eq!(scambia(&b.installazione(&Finta::nuova(Guasto::Dalla(0)))), Err(ErroreScambio::File));
        assert!(b.app() == b.vecchi());
    }

    /// H4-9: la cartella è scrivibile dall'utente, e fra lo scaricamento e «Installa» passa tempo.
    #[test]
    fn file_cambiato_dopo_la_verifica() {
        for nome in ORDINE {
            for togli in [false, true] {
                let b = Banco::nuovo();
                let file = b.cartelle.pronta(b.nuovo.versione).join(nome);
                // Prima era buona: quello che si vede dopo è l'effetto del cambio.
                assert!(verifica_cartella(file.parent().unwrap(), b.chiavi()).is_ok());
                if togli {
                    std::fs::remove_file(&file).unwrap();
                } else {
                    let mut byte = std::fs::read(&file).unwrap();
                    byte[5] ^= 1;
                    std::fs::write(&file, byte).unwrap();
                }
                let di_prima = Rilascio::con_file("2.9.0", [vec![31; 9], vec![32; 9], vec![33; 9]]);
                metti(&b.cartelle.precedente(), &di_prima);
                let conta = Finta::nuova(Guasto::Nessuno);
                let atteso = match (nome, togli) {
                    (MANIFEST | FIRMA, false) => ErroreAggiornamento::Manifest(ErroreManifest::Firma),
                    _ => ErroreAggiornamento::NonValido,
                };
                assert_eq!(scambia(&b.installazione(&conta)), Err(ErroreScambio::Verifica(atteso)), "{nome} {togli}");
                assert_eq!(conta.quante(), 0, "{nome} {togli}");
                assert!(b.app() == b.vecchi());
                assert!(b.precedente() == di(&di_prima), "il ritorno manuale resta");
                assert_eq!(b.stato(), b.stato_prima());
            }
        }
    }

    #[test]
    fn verifica_con_altre_chiavi_o_altra_versione() {
        let b = Banco::nuovo();
        let pronta = b.cartelle.pronta(b.nuovo.versione);
        assert_eq!(verifica_cartella(&pronta, b.chiavi()).unwrap().manifest().versione, v("3.1.0"));
        let firma = ErroreAggiornamento::Manifest(ErroreManifest::Firma);
        assert_eq!(verifica_cartella(&pronta, &[pubblica(&ALTRO_SEME)]).unwrap_err(), firma);
        assert_eq!(verifica_cartella(&pronta, &[]).unwrap_err(), firma);
        // Autentica, ma non è quella che si è chiesto di installare.
        metti(&pronta, &Rilascio::nuovo("3.0.9"));
        let conta = Finta::nuova(Guasto::Nessuno);
        assert_eq!(scambia(&b.installazione(&conta)), Err(ErroreScambio::Verifica(ErroreAggiornamento::NonValido)));
        // E non si scambia una versione con se stessa.
        metti(&pronta, &b.nuovo);
        let stessa = Installazione { da: b.nuovo.versione, ..b.installazione(&conta) };
        assert_eq!(scambia(&stessa), Err(ErroreScambio::Verifica(ErroreAggiornamento::NonValido)));
        assert_eq!(conta.quante(), 0);
    }

    /// Un manifest smisurato non si legge fino in fondo, e si rifiuta.
    #[test]
    fn manifest_smisurato() {
        let b = Banco::nuovo();
        let pronta = b.cartelle.pronta(b.nuovo.versione);
        std::fs::write(pronta.join(MANIFEST), vec![b' '; 70_000]).unwrap();
        assert_eq!(verifica_cartella(&pronta, b.chiavi()).unwrap_err(), ErroreAggiornamento::Manifest(ErroreManifest::TroppoGrande));
    }

    /// Senza registro non si comincia: dopo uno spegnimento nessuno saprebbe rimettere a posto.
    #[test]
    fn registro_non_scrivibile() {
        let mut b = Banco::nuovo();
        b.dati = b.base.path().join("file");
        std::fs::write(&b.dati, "x").unwrap();
        metti(&b.cartelle.precedente(), &Rilascio::nuovo("2.9.0"));
        let conta = Finta::nuova(Guasto::Nessuno);
        assert_eq!(scambia(&b.installazione(&conta)), Err(ErroreScambio::Registro));
        assert_eq!(conta.quante(), 0);
        assert!(b.app() == b.vecchi());
        // Era già vuota quando si è provato a scrivere il registro: è l'ordine che regge la ripresa.
        assert!(b.precedente() == vuota());
    }

    /// Dopo lo spegnimento riparte l'`assistente.exe` che c'è: finché è il vecchio si torna indietro,
    /// appena è il nuovo lo scambio è completo. Il caso scoperto (D9) è uno solo.
    fn spegni_e_riprendi(prepara: impl Fn(&Banco)) {
        for senza in [false, true] {
            let banco = || {
                let b = if senza { Banco::nuovo().senza_manifest() } else { Banco::nuovo() };
                prepara(&b);
                b
            };
            let tutte = quante(&banco());
            for n in 0..=tutte {
                let b = banco();
                assert_eq!(spento(|| scambia(&b.installazione(&Finta::nuova(Guasto::SpentoDopo(n))))), n < tutte, "{n}");
                assert_eq!(b.stato().scambio, registro(&b), "{n}");
                let (da, a) = (b.vecchio.versione, b.nuovo.versione);
                if n == tutte {
                    assert!(b.app() == di(&b.nuovo), "{n}: la nuova è completa");
                    assert_eq!(riprendi(&b.cartelle, &b.dati, a, &RinominaVera), Ripresa::Completato);
                    assert!(b.app() == di(&b.nuovo));
                    assert!(b.precedente() == b.vecchi(), "{n}: il ritorno manuale c'è");
                    assert_eq!(b.stato(), Stato { pronta: None, ..b.stato_prima() });
                    assert_eq!(riprendi(&b.cartelle, &b.dati, a, &RinominaVera), Ripresa::Niente, "una volta sola");
                    continue;
                }
                if n == tutte - 1 {
                    assert!(b.app()[4].is_none(), "{n}: l'istante scoperto");
                } else {
                    assert!(b.app()[4] == b.vecchi()[4], "{n}: parte la vecchia");
                }
                assert_eq!(riprendi(&b.cartelle, &b.dati, da, &RinominaVera), Ripresa::RimessoAPosto, "{n}");
                assert!(b.app() == b.vecchi(), "{n}");
                assert!(b.pronta() == di(&b.nuovo), "{n}");
                assert_eq!(b.stato(), b.stato_prima(), "{n}");
                assert_eq!(riprendi(&b.cartelle, &b.dati, da, &RinominaVera), Ripresa::Niente, "{n}: una volta sola");
                assert!(b.app() == b.vecchi(), "{n}");
            }
        }
    }

    #[test]
    fn ripresa_dopo_interruzione() {
        spegni_e_riprendi(|_| {});
        // Con un ritorno manuale di prima, che non deve mai tornare al posto dei file installati.
        spegni_e_riprendi(|b| metti(&b.cartelle.precedente(), &Rilascio::con_file("2.9.0", [vec![31; 9], vec![32; 9], vec![33; 9]])));
    }

    /// Spento durante il ritorno (la nuova non è partita): chi riparte lo finisce, o tiene la nuova
    /// se non era ancora cominciato. Mai un misto.
    #[test]
    fn ritorno_interrotto_si_riprende() {
        for n in 0..10 {
            let b = Banco::nuovo();
            assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
            assert!(spento(|| torna_indietro(&b.installazione(&Finta::nuova(Guasto::SpentoDopo(n))))), "{n}");
            assert!(b.stato().escluse.contains(&b.nuovo.versione), "{n}: non si ripropone");
            if n == 0 {
                assert!(b.app() == di(&b.nuovo));
                continue;
            }
            assert_eq!(b.app()[4].is_none(), n == 1, "{n}: l'istante scoperto");
            assert_eq!(riprendi(&b.cartelle, &b.dati, b.vecchio.versione, &RinominaVera), Ripresa::RimessoAPosto, "{n}");
            assert!(b.app() == b.vecchi(), "{n}");
            assert_eq!(b.stato().scambio, None);
        }
    }

    #[test]
    fn ritorno_scarta_i_file_nuovi() {
        for b in banchi() {
            assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
            // La cartella vuota può averla tolta `pulisci`.
            std::fs::remove_dir(b.cartelle.pronta(b.nuovo.versione)).unwrap();
            assert_eq!(torna_indietro(&b.installazione(&RinominaVera)), EsitoInstalla::TornatoIndietro);
            assert!(b.app() == b.vecchi());
            assert!(dentro(&b.cartelle.scartata()) == di(&b.nuovo));
            assert!(b.pronta() == vuota() && b.precedente() == vuota());
            let mut escluse = b.stato_prima().escluse;
            escluse.push(b.nuovo.versione);
            assert_eq!(b.stato(), Stato { pronta: None, escluse, ..b.stato_prima() });
        }
    }

    /// `assistente.exe` non torna: gli altri non si toccano, e resta la versione nuova intera, non
    /// una nuova con i file della vecchia.
    #[test]
    fn ritorno_impossibile_lascia_la_nuova_intera() {
        /// La vecchia non si lascia rinominare.
        struct Bloccata(PathBuf);
        impl Rinomina for Bloccata {
            fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()> {
                if da == self.0 {
                    return Err(io::Error::other("bloccata"));
                }
                std::fs::rename(da, a)
            }
        }
        let b = Banco::nuovo();
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        let bloccata = Bloccata(b.cartelle.precedente().join(FILE[2]));
        assert_eq!(torna_indietro(&b.installazione(&bloccata)), EsitoInstalla::NonFatto(ErroreScambio::RitornoIncompleto));
        assert!(b.app() == di(&b.nuovo));
        assert!(b.precedente() == b.vecchi());
        assert_eq!(b.stato().scambio, registro(&b));
    }

    /// Il registro è di versioni che non c'entrano con quella che gira (isola reinstallata a mano):
    /// i file non si toccano.
    #[test]
    fn registro_di_altre_versioni() {
        let b = Banco::nuovo();
        assert!(spento(|| scambia(&b.installazione(&Finta::nuova(Guasto::SpentoDopo(3))))));
        let prima = b.app();
        let conta = Finta::nuova(Guasto::Nessuno);
        assert_eq!(riprendi(&b.cartelle, &b.dati, v("3.5.0"), &conta), Ripresa::Niente);
        assert_eq!(conta.quante(), 0);
        assert!(b.app() == prima);
        assert_eq!(b.stato(), b.stato_prima());
    }

    #[test]
    fn senza_registro_non_si_tocca_niente() {
        let b = Banco::nuovo();
        metti(&b.cartelle.precedente(), &Rilascio::nuovo("2.9.0"));
        let conta = Finta::nuova(Guasto::Nessuno);
        assert_eq!(riprendi(&b.cartelle, &b.dati, b.vecchio.versione, &conta), Ripresa::Niente);
        assert_eq!(conta.quante(), 0);
        assert!(b.app() == b.vecchi());
    }

    /// Un nuovo «Installa» dopo uno scambio interrotto: prima si rimette a posto, poi si scambia.
    #[test]
    fn scambio_dopo_uno_interrotto() {
        let b = Banco::nuovo();
        assert!(spento(|| scambia(&b.installazione(&Finta::nuova(Guasto::SpentoDopo(5))))));
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        assert!(b.app() == di(&b.nuovo));
        assert!(b.precedente() == b.vecchi());
    }

    /// D12. Un file aperto senza condivisione della cancellazione non si cancella, non si sposta e
    /// tiene ferma la sua cartella (errori 32 e 5).
    #[cfg(windows)]
    mod in_uso {
        use super::*;
        use std::fs::File;
        use std::os::windows::fs::OpenOptionsExt;

        fn apri(file: &Path) -> File {
            const FILE_SHARE_READ: u32 = 1;
            std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(file).unwrap()
        }

        #[test]
        fn precedente_in_uso_non_blocca() {
            let b = Banco::nuovo();
            let ferma = b.cartelle.app().join(".precedente");
            let di_prima = Rilascio::con_file("2.9.0", [vec![31; 9], vec![32; 9], vec![33; 9]]);
            metti(&ferma, &di_prima);
            let aperto = apri(&ferma.join(FILE[0]));
            assert!(std::fs::remove_file(ferma.join(FILE[0])).is_err(), "la prova non blocca niente");
            assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
            assert!(b.app() == di(&b.nuovo));
            assert!(b.precedente() == b.vecchi(), "la precedente è quella appena tolta");
            assert_eq!(std::fs::read(ferma.join(FILE[0])).unwrap(), di_prima.file[0]);
            conferma(&b.dati);
            // Finché è in uso resta lì; libero, se ne va, e la precedente buona no.
            pulisci(&b.cartelle, None);
            assert!(ferma.join(FILE[0]).exists());
            drop(aperto);
            pulisci(&b.cartelle, None);
            assert!(!ferma.exists());
            assert!(b.precedente() == b.vecchi());
            // E allo scambio dopo si torna al nome di sempre.
            metti(&b.cartelle.pronta(v("3.2.0")), &Rilascio::nuovo("3.2.0"));
            let poi = Installazione { da: v("3.1.0"), a: v("3.2.0"), ..b.installazione(&RinominaVera) };
            assert_eq!(scambia(&poi), Ok(()));
            assert_eq!(b.cartelle.precedente(), ferma);
            assert!(b.precedente() == di(&b.nuovo));
        }

        /// Il file rimasto lì ha lo stesso nome di quello da rimettere, ma è di un'altra versione.
        #[test]
        fn ripresa_con_precedente_in_uso() {
            let aperti = RefCell::new(Vec::new());
            spegni_e_riprendi(|b| {
                let ferma = b.cartelle.precedente();
                metti(&ferma, &Rilascio::con_file("2.9.0", [vec![31; 9], vec![32; 9], vec![33; 9]]));
                for nome in [FILE[0], FILE[2]] {
                    aperti.borrow_mut().push(apri(&ferma.join(nome)));
                }
            });
        }

        /// Un file nuovo tenuto fermo da un altro programma: errore vero, non finto.
        #[test]
        fn nuovo_in_uso_torna_come_prima() {
            let b = Banco::nuovo();
            let _aperto = apri(&b.cartelle.pronta(b.nuovo.versione).join(FILE[2]));
            assert_eq!(scambia(&b.installazione(&RinominaVera)), Err(ErroreScambio::File));
            assert!(b.app() == b.vecchi());
            assert_eq!(b.stato(), b.stato_prima());
        }
    }

    #[test]
    fn ritorno_manuale_scambia_le_versioni() {
        let b = Banco::nuovo();
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        conferma(&b.dati);
        // Un resto della 3.0.0 di quando fu scaricata.
        metti(&b.cartelle.pronta(v("3.0.0")), &Rilascio::nuovo("3.0.0"));
        assert_eq!(prepara_ritorno(&b.cartelle, &b.dati, b.chiavi()), Ok(v("3.0.0")));
        assert_eq!(b.stato().escluse, [v("2.9.9"), v("3.1.0")]);
        assert!(b.app() == di(&b.nuovo), "ancora nessuno scambio");
        let indietro = Installazione { da: v("3.1.0"), a: v("3.0.0"), ..b.installazione(&RinominaVera) };
        assert_eq!(scambia(&indietro), Ok(()));
        conferma(&b.dati);
        assert!(b.app() == di(&b.vecchio));
        assert!(b.precedente() == di(&b.nuovo));
        // E di nuovo avanti: la stessa versione non si esclude due volte.
        assert_eq!(prepara_ritorno(&b.cartelle, &b.dati, b.chiavi()), Ok(v("3.1.0")));
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        assert_eq!(prepara_ritorno(&b.cartelle, &b.dati, b.chiavi()), Ok(v("3.0.0")));
        assert_eq!(b.stato().escluse, [v("2.9.9"), v("3.1.0"), v("3.0.0")]);
    }

    #[test]
    fn ritorno_con_precedente_manomesso() {
        for rovina in [|p: &Path| std::fs::write(p.join(FILE[1]), "altro").unwrap(), |p: &Path| std::fs::remove_file(p.join(FIRMA)).unwrap()] {
            let b = Banco::nuovo();
            assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
            conferma(&b.dati);
            let stato = b.stato();
            rovina(&b.cartelle.precedente());
            let com_era = b.precedente();
            assert_eq!(prepara_ritorno(&b.cartelle, &b.dati, b.chiavi()), Err(ErroreAggiornamento::NonValido));
            assert!(b.precedente() == com_era && b.app() == di(&b.nuovo));
            assert_eq!(b.stato(), stato);
        }
        // La versione di prima installata a mano non ha manifest: niente ritorno.
        let b = Banco::nuovo().senza_manifest();
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        assert_eq!(prepara_ritorno(&b.cartelle, &b.dati, b.chiavi()), Err(ErroreAggiornamento::NonValido));
        // E nemmeno senza `.precedente`.
        let b = Banco::nuovo();
        assert_eq!(prepara_ritorno(&b.cartelle, &b.dati, b.chiavi()), Err(ErroreAggiornamento::NonValido));
    }

    #[test]
    fn pulisci_tiene_solo_quello_che_serve() {
        let b = Banco::nuovo();
        let c = &b.cartelle;
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        metti(&c.pronta(v("3.2.0")), &Rilascio::nuovo("3.2.0"));
        metti(&c.pronta(v("3.0.5")), &Rilascio::nuovo("3.0.5"));
        std::fs::write(c.pronta(v("3.0.5")).join("assistente.exe.parte"), "x").unwrap();
        metti(&c.scartata(), &b.nuovo);
        std::fs::write(c.scartata().join("isola-hook.exe.1"), "x").unwrap();
        // Quello che isola non ha messo resta.
        std::fs::create_dir_all(c.app().join(".aggiornamento").join("mia")).unwrap();
        std::fs::write(c.app().join("LEGGIMI.txt"), "x").unwrap();
        pulisci(c, Some(v("3.2.0")));
        assert!(!c.scartata().exists());
        assert!(!c.pronta(v("3.0.5")).exists() && !c.pronta(v("3.1.0")).exists());
        assert!(dentro(&c.pronta(v("3.2.0"))) == di(&Rilascio::nuovo("3.2.0")));
        assert!(b.app() == di(&b.nuovo) && b.precedente() == b.vecchi());
        assert!(c.app().join(".aggiornamento").join("mia").exists() && c.app().join("LEGGIMI.txt").exists());
        std::fs::remove_dir(c.app().join(".aggiornamento").join("mia")).unwrap();
        pulisci(c, None);
        assert!(!c.app().join(".aggiornamento").exists());
        pulisci(c, None);
        pulisci(&Cartelle::nuova(b.base.path().join("manca")), None);
        assert!(!b.base.path().join("manca").exists());
    }

    #[test]
    fn copia_di_cargo_riconosciuta() {
        let b = Banco::nuovo();
        assert!(!di_sviluppo(b.cartelle.app()));
        std::fs::write(b.cartelle.app().join(".cargo-lock"), "").unwrap();
        assert!(di_sviluppo(b.cartelle.app()));
        // Il nome è quello che cargo usa davvero: questa prova gira da una sua cartella. Solo letta.
        assert!(std::env::current_exe().unwrap().ancestors().any(di_sviluppo));
    }

    #[test]
    fn cartella_scrivibile() {
        let b = Banco::nuovo();
        let voci = || std::fs::read_dir(b.cartelle.app()).unwrap().count();
        let prima = voci();
        assert!(scrivibile(b.cartelle.app()));
        assert_eq!(voci(), prima, "la prova non lascia file");
        assert!(!scrivibile(&b.base.path().join("manca")));
        assert!(!scrivibile(&b.cartelle.app().join(FILE[0])));
    }
}
