//! I file scaricati: da che sito vengono e, per programmi e pacchetti, che cosa installano.
//!
//! Nessun file si esegue, nemmeno per leggerne le risorse. Un file può essere rovinato apposta: di ogni cosa si legge
//! al più un tanto, e ciò che non torna vale «non si sa». L'ordine e il tetto li decide [`Raccolta`], senza aprire
//! niente; poi ogni file rimasto si apre come fa [`impronte`], uno per volta.
//!
//! Pagine ufficiali, lette il 30/12/2026 (https://learn.microsoft.com/en-us/…):
//! - «PE Format» (windows/win32/debug/pe-format): dove stanno le risorse di un `.exe`. L'albero ha tre livelli, «Type Name
//!   Language»; le posizioni «are relative to the address in the IMAGE_DIRECTORY_ENTRY_RESOURCE DataDirectory», e il bit alto
//!   dice se portano a un'altra tabella. «The Windows loader limits the number of sections to 96».
//! - `VS_VERSIONINFO` e `String` (windows/win32/menurc/vs-versioninfo, …/string-str): com'è fatta la risorsa della versione. La
//!   lunghezza è una `WORD`, quindi non passa mai i 64 KB, e i valori sono allineati a 32 bit.
//!   Si legge da qui e non con `GetFileVersionInfoExW` (windows/win32/api/winver/nf-winver-getfileversioninfoexw), che vuole un
//!   nome di file e lo riapre da sé: non sarebbe più il file controllato, e non si potrebbe dire quanto leggerne.
//! - `MsiOpenDatabaseW` (windows/win32/api/msiquery/nf-msiquery-msiopendatabasew): `MSIDBOPEN_READONLY`, «open a database
//!   read-only, no persistent changes». Apre la base di dati del pacchetto, non lo installa. Riapre il file per nome: intanto
//!   lo teniamo aperto anche noi, così nessuno lo può scrivere, e alla fine si ricontrolla che sia ancora lui.
//! - `MsiRecordGetStringW` (…/nf-msiquery-msirecordgetstringw): se lo spazio non basta dà `ERROR_MORE_DATA`.
//! - «Property Table» (windows/win32/msi/property-table): le colonne `Property` e `Value`.
//! - «File Streams» (windows/win32/fileio/file-streams): un flusso si apre come `file:nome`.
//! - MS-FSCC, «Zone.Identifier Stream Name» (openspecs/windows_protocols/ms-fscc/6e3f7352-d11c-4d76-8c39-2516a9df36e8): «a simple
//!   text stream» con la sezione `[ZoneTransfer]`. La pagina mostra solo `ZoneId`; `HostUrl` lo scrivono i browser e non è
//!   documentato lì: se manca, il sito non si sa.

use std::cell::Cell;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use disco_protocollo::{Installer, Scaricato, SCARICATI_MASSIMI};

use crate::doppioni::voce;
use crate::impronte::{self, Lettura};
use crate::scorri::{Controllo, Recenti, Trovato};

/// Il flusso dove Windows e i browser scrivono da dove viene un file, e quanto se ne legge al più.
const ZONA: &str = "Zone.Identifier";
const ZONA_MASSIMA: usize = 4 * 1024;
/// Un nome o una versione più lunghi, in caratteri, non sono di un programma: nemmeno `Uninstall` li tiene.
const TESTO_MASSIMO: usize = 256;
/// Quanto si aspetta la libreria dei pacchetti su un `.msi`: di norma risponde in pochi millesimi di secondo.
const ATTESA_MSI: Duration = Duration::from_secs(10);

/// I più pesanti fra i file trovati nelle cartelle degli scaricati, una cartella alla volta: al più [`SCARICATI_MASSIMI`].
#[derive(Default)]
pub(crate) struct Raccolta {
    file: Vec<Trovato>,
    /// Quanti restano fuori dal tetto.
    pub fuori: u64,
    /// Quanti non ci sono perché recenti.
    pub recenti: u64,
}

impl Raccolta {
    /// L'ordine è totale: chi resta fuori adesso resterebbe fuori anche alla fine.
    pub(crate) fn aggiungi(&mut self, file: Vec<Trovato>, recenti: &Recenti) {
        for t in file {
            if recenti.comprende(t.modificato) {
                self.recenti += 1;
            } else {
                self.file.push(t);
            }
        }
        self.file.sort_unstable_by(|a, b| b.byte.cmp(&a.byte).then_with(|| a.percorso.cmp(&b.percorso)));
        self.fuori += self.file.len().saturating_sub(SCARICATI_MASSIMI) as u64;
        self.file.truncate(SCARICATI_MASSIMI);
        self.file.shrink_to_fit();
    }

    /// Apre i file uno per uno e mette in `fatti` ciò che ne sa; quelli spariti o cambiati vanno a `cambiato`. `c` si
    /// chiede prima di ogni file, quando non ce n'è nessuno aperto: `false` = fermata.
    pub(crate) fn guarda(&self, c: &dyn Controllo, fatti: &mut Vec<Scaricato>, cambiato: &mut dyn FnMut(&Trovato)) -> bool {
        let msi_bloccata = Cell::new(false);
        for t in &self.file {
            if !c.prosegui() {
                return false;
            }
            match esamina(t, &msi_bloccata) {
                Some(s) => fatti.push(s),
                None => cambiato(t),
            }
        }
        true
    }
}

/// Ciò che si sa di un file, o `None` se non è più quello dell'elenco. Se non si può aprire, per esempio perché un
/// altro programma lo sta scrivendo, resta nell'elenco senza sito né installer. `msi_bloccata` diventa vero se la libreria
/// dei pacchetti non risponde: da lì in poi non le si chiede più niente.
fn esamina(t: &Trovato, msi_bloccata: &Cell<bool>) -> Option<Scaricato> {
    let solo_il_file = || Scaricato { file: voce(t, None), sito: None, installer: None };
    let (file, stato) = match impronte::apri(t) {
        Ok(aperto) => aperto,
        Err(Lettura::Cambiato) => return None,
        Err(_) => return Some(solo_il_file()),
    };
    let sito = impronte::flusso(t, stato, ZONA, ZONA_MASSIMA).and_then(|byte| sito(&byte));
    let tipo = t.percorso.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let installer = if tipo.eq_ignore_ascii_case("exe") {
        da_exe(&mut &file)
    } else if tipo.eq_ignore_ascii_case("msi") && !msi_bloccata.get() {
        let percorso = t.percorso.clone();
        a_tempo(ATTESA_MSI, move || da_msi(&percorso)).unwrap_or_else(|| {
            msi_bloccata.set(true);
            None
        })
    } else {
        None
    };
    match impronte::ancora_lui(&file, t, stato) {
        Ok(()) => Some(Scaricato { sito, installer, ..solo_il_file() }),
        Err(Lettura::Cambiato) => None,
        Err(_) => Some(solo_il_file()),
    }
}

/// Il nome del sito in `HostUrl`, senza il resto dell'indirizzo: lì ci possono essere nomi, chiavi e parole segrete.
fn sito(zona: &[u8]) -> Option<String> {
    let testo = std::str::from_utf8(zona).ok()?;
    let mut nella_sezione = false;
    for riga in testo.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if riga.starts_with('[') {
            nella_sezione = riga.eq_ignore_ascii_case("[ZoneTransfer]");
        } else if let Some((chiave, valore)) = riga.split_once('=').filter(|_| nella_sezione) {
            if chiave.trim().eq_ignore_ascii_case("HostUrl") {
                return host(valore.trim());
            }
        }
    }
    None
}

/// Il sito di un indirizzo `http` o `https`, in minuscolo. Un nome che non è fatto di lettere, cifre, punti e trattini
/// (i browser scrivono così anche quelli internazionali) non vale.
fn host(indirizzo: &str) -> Option<String> {
    let (schema, resto) = indirizzo.split_once("://")?;
    if !schema.eq_ignore_ascii_case("https") && !schema.eq_ignore_ascii_case("http") {
        return None;
    }
    // Per i browser `\` vale `/`.
    let autorita = resto.split(['/', '\\', '?', '#']).next()?;
    let con_porta = autorita.rsplit('@').next()?;
    let nome = con_porta.split_once(':').map_or(con_porta, |(nome, _)| nome);
    let nome = nome.strip_suffix('.').unwrap_or(nome);
    let pezzo = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (nome.len() <= 253 && nome.split('.').all(pezzo)).then(|| nome.to_ascii_lowercase())
}

/// Nome e versione, se ci sono tutti e due e sono di una lunghezza sensata.
fn installer(nome: &[u16], versione: &[u16]) -> Option<Installer> {
    let testo = |t: &[u16]| {
        let t = String::from_utf16(t).ok()?.trim().to_owned();
        (!t.is_empty() && t.chars().count() <= TESTO_MASSIMO).then_some(t)
    };
    Some(Installer { nome: testo(nome)?, versione: testo(versione)? })
}

/// Il risultato di `f`, se arriva entro `quanto`. Se no `f` continua da sola, e finisce al più tardi col processo.
fn a_tempo<T: Send + 'static>(quanto: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (manda, arriva) = mpsc::channel();
    thread::Builder::new().spawn(move || drop(manda.send(f()))).ok()?;
    arriva.recv_timeout(quanto).ok()
}

fn u16_in(b: &[u8], dove: usize) -> Option<u16> {
    b.get(dove..)?.first_chunk().map(|b| u16::from_le_bytes(*b))
}

fn u32_in(b: &[u8], dove: usize) -> Option<u32> {
    b.get(dove..)?.first_chunk().map(|b| u32::from_le_bytes(*b))
}

/// I caratteri prima del primo zero.
fn fino_a_zero(b: &[u8]) -> Vec<u16> {
    b.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect()
}

/// `quanti` byte da `dove`: chi chiama ne chiede al più 64 KB.
fn pezzo(file: &mut (impl Read + Seek), dove: u64, quanti: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; quanti];
    file.seek(SeekFrom::Start(dove)).and_then(|_| file.read_exact(&mut b)).ok()?;
    Some(b)
}

/// Nome e versione dalle risorse di un `.exe`, a 32 o 64 bit. Si legge come un file qualunque, meno di 300 KB in tutto.
fn da_exe(file: &mut (impl Read + Seek)) -> Option<Installer> {
    let risorsa = risorsa_della_versione(file)?;
    let radice = Blocco::leggi(&risorsa, 0, risorsa.len())?;
    let testi = radice.figli(&risorsa).filter(|b| b.si_chiama("StringFileInfo"));
    let mut lingue = testi.flat_map(|t| t.figli(&risorsa));
    // La prima che li ha tutti e due.
    let trovato = lingue.find_map(|lingua| {
        let valore = |chiave: &str| lingua.figli(&risorsa).find(|b| b.si_chiama(chiave)).map(|b| b.testo(&risorsa));
        installer(&valore("ProductName")?, &valore("ProductVersion")?)
    });
    trovato
}

/// I byte della risorsa `RT_VERSION`: la prima, nella prima lingua.
fn risorsa_della_versione(file: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    const RT_VERSION: u32 = 16;
    const SEZIONI_MASSIME: usize = 96;
    const ALTA: u32 = 1 << 31;

    let dos = pezzo(file, 0, 64)?;
    let pe = u64::from(u32_in(&dos, 0x3C)?);
    let coff = pezzo(file, pe, 24)?;
    if !dos.starts_with(b"MZ") || !coff.starts_with(b"PE\0\0") {
        return None;
    }
    let (sezioni, lunga) = (usize::from(u16_in(&coff, 6)?), usize::from(u16_in(&coff, 20)?));
    if sezioni > SEZIONI_MASSIME {
        return None;
    }
    let testata = pezzo(file, pe + 24, lunga)?;
    // Dove comincia l'elenco delle cartelle di dati, preceduto da quante sono: a 32 e a 64 bit.
    let elenco = match u16_in(&testata, 0)? {
        0x10B => 96,
        0x20B => 112,
        _ => return None,
    };
    // Le risorse sono la terza, di 8 byte ciascuna.
    if u32_in(&testata, elenco - 4)? < 3 {
        return None;
    }
    let risorse = u32_in(&testata, elenco + 16)?;
    let sezioni = pezzo(file, pe + 24 + lunga as u64, sezioni * 40)?;
    // Da un indirizzo in memoria al posto nel file.
    let nel_file = |indirizzo: u32| {
        sezioni.as_chunks::<40>().0.iter().find_map(|s| {
            let dentro = indirizzo.checked_sub(u32_in(s, 12)?)?;
            (dentro < u32_in(s, 16)?).then_some(u64::from(u32_in(s, 20)?) + u64::from(dentro))
        })
    };
    let albero = nel_file(risorse)?;

    let tipi = voci(file, albero)?;
    let mut porta = tipi.iter().find(|v| v.0 == RT_VERSION)?.1;
    // Il nome, poi la lingua.
    for _ in 0..2 {
        let sotto = (porta & ALTA != 0).then_some(porta & !ALTA)?;
        porta = voci(file, albero + u64::from(sotto))?.first()?.1;
    }
    if porta & ALTA != 0 {
        return None;
    }
    let foglia = pezzo(file, albero + u64::from(porta), 8)?;
    // La sua lunghezza sta in una `WORD`: ciò che c'è oltre non le appartiene.
    let quanti = u32_in(&foglia, 4)?.min(u16::MAX.into());
    pezzo(file, nel_file(u32_in(&foglia, 0)?)?, quanti as usize)
}

/// Le voci di una tabella delle risorse: identificativo e a che cosa porta. Dei tipi con un nome al posto del numero il
/// primo ha il bit alto, e non è mai uno di quelli cercati.
fn voci(file: &mut (impl Read + Seek), dove: u64) -> Option<Vec<(u32, u32)>> {
    /// Un programma vero ne ha poche decine per tabella.
    const VOCI_MASSIME: usize = 4096;
    let testa = pezzo(file, dove, 16)?;
    let quante = usize::from(u16_in(&testa, 12)?) + usize::from(u16_in(&testa, 14)?);
    if quante > VOCI_MASSIME {
        return None;
    }
    let tabella = pezzo(file, dove + 16, quante * 8)?;
    tabella.as_chunks::<8>().0.iter().map(|v| Some((u32_in(v, 0)?, u32_in(v, 4)?))).collect()
}

/// Uno dei pezzi, uno dentro l'altro, di cui è fatta la risorsa della versione. Le posizioni sono nella risorsa.
struct Blocco {
    chiave: String,
    valore: usize,
    /// `wValueLength`: in byte, o in caratteri se il valore è un testo.
    lungo: usize,
    fine: usize,
}

impl Blocco {
    /// Quello che comincia in `da`, se sta tutto prima di `limite`.
    fn leggi(b: &[u8], da: usize, limite: usize) -> Option<Self> {
        let fine = da + usize::from(u16_in(b, da)?);
        let b = b.get(..fine.min(limite))?;
        let chiave = fino_a_zero(b.get(da + 6..)?);
        let valore = (da + 6 + 2 * (chiave.len() + 1)).next_multiple_of(4);
        (fine <= limite).then_some(Self { chiave: String::from_utf16_lossy(&chiave), valore, lungo: u16_in(b, da + 2)?.into(), fine })
    }

    fn si_chiama(&self, nome: &str) -> bool {
        self.chiave.eq_ignore_ascii_case(nome)
    }

    /// I pezzi dentro questo, dopo il suo valore. Ognuno è lungo almeno 6 byte: si finisce sempre.
    fn figli<'a>(&self, b: &'a [u8]) -> impl Iterator<Item = Blocco> + 'a {
        let (mut da, fine) = ((self.valore + self.lungo).next_multiple_of(4), self.fine);
        std::iter::from_fn(move || {
            let figlio = Self::leggi(b, da, fine)?;
            da = figlio.fine.next_multiple_of(4);
            Some(figlio)
        })
    }

    /// Il valore come testo, fino al primo zero. Senza `lungo`: chi compila lo scrive in caratteri o in byte.
    fn testo(&self, b: &[u8]) -> Vec<u16> {
        fino_a_zero(b.get(self.valore..self.fine).unwrap_or_default())
    }
}

/// Nome e versione dalle proprietà di un `.msi`.
#[cfg(windows)]
fn da_msi(p: &Path) -> Option<Installer> {
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{MsiOpenDatabaseW, MSIDBOPEN_READONLY};
    let percorso = crate::sistema::largo(p)?;
    let mut base = Maniglia(0);
    // SAFETY: `percorso` finisce con uno zero e vive per tutta la chiamata; la maniglia si chiude quando si butta `base`.
    if unsafe { MsiOpenDatabaseW(percorso.as_ptr(), MSIDBOPEN_READONLY, &mut base.0) } != 0 {
        return None;
    }
    installer(&proprieta(&base, "ProductName")?, &proprieta(&base, "ProductVersion")?)
}

#[cfg(not(windows))]
fn da_msi(_p: &Path) -> Option<Installer> {
    None
}

/// Una maniglia della libreria dei pacchetti; zero = nessuna.
#[cfg(windows)]
struct Maniglia(u32);

#[cfg(windows)]
impl Drop for Maniglia {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: la maniglia è nostra e si chiude una volta sola, nello stesso thread che l'ha aperta.
            unsafe { windows_sys::Win32::System::ApplicationInstallationAndServicing::MsiCloseHandle(self.0) };
        }
    }
}

/// Il valore di una proprietà; `None` se non c'è o è troppo lungo.
#[cfg(windows)]
fn proprieta(base: &Maniglia, nome: &str) -> Option<Vec<u16>> {
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{MsiDatabaseOpenViewW, MsiRecordGetStringW, MsiViewExecute, MsiViewFetch};
    let domanda = format!("SELECT `Value` FROM `Property` WHERE `Property` = '{nome}'");
    let domanda: Vec<u16> = domanda.encode_utf16().chain([0]).collect();
    // Il doppio di ciò che vale, per gli spazi intorno e i caratteri che ne occupano due.
    let mut valore = [0u16; 2 * TESTO_MASSIMO + 1];
    let mut lungo = valore.len() as u32;
    let (mut vista, mut riga) = (Maniglia(0), Maniglia(0));
    // SAFETY: `domanda` finisce con uno zero; `valore` è scrivibile per i `lungo` posti dichiarati; le maniglie sono
    // aperte, e si chiudono quando si buttano. Nessun puntatore resta alla libreria.
    let riuscito = unsafe {
        MsiDatabaseOpenViewW(base.0, domanda.as_ptr(), &mut vista.0) == 0
            && MsiViewExecute(vista.0, 0) == 0
            && MsiViewFetch(vista.0, &mut riga.0) == 0
            && MsiRecordGetStringW(riga.0, 1, valore.as_mut_ptr(), &mut lungo) == 0
    };
    riuscito.then(|| valore.get(..lungo as usize).map(<[u16]>::to_vec)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};
    use std::path::PathBuf;
    use std::time::SystemTime;

    use crate::prove::{crea, domande, vera};

    fn sito_di(testo: &str) -> Option<String> {
        sito(testo.as_bytes())
    }

    fn di(nome: &str, versione: &str) -> Option<Installer> {
        Some(Installer { nome: nome.into(), versione: versione.into() })
    }

    #[test]
    fn sito_solo_host() {
        for (indirizzo, atteso) in [
            ("https://a.example/x?token=1", "a.example"),
            ("http://a.example", "a.example"),
            ("HTTPS://Scarica.A.Example:8443/x", "scarica.a.example"),
            ("https://chi:segreto@a.example/x", "a.example"),
            ("https://chi@x:segreto@a.example/x", "a.example"),
            ("https://a.example?x=@b.example", "a.example"),
            ("https://a.example#@b.example", "a.example"),
            (r"https://a.example\@b.example", "a.example"),
            ("https://a.example./x", "a.example"),
            ("https://xn--caff-8oa.example/x", "xn--caff-8oa.example"),
            ("https://192.0.2.7/x", "192.0.2.7"),
        ] {
            for testo in [
                format!("[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://altro.example/\r\nHostUrl={indirizzo}\r\n"),
                format!("\u{feff}[zonetransfer]\nhosturl = {indirizzo}"),
                format!("[Altro]\nHostUrl=https://no.example/\n[ZoneTransfer]\nHostUrl={indirizzo}\nHostUrl=https://no.example/\n[Altro]\n"),
            ] {
                assert_eq!(sito_di(&testo).as_deref(), Some(atteso), "{testo}");
            }
        }
    }

    #[test]
    fn zone_enorme_o_rotta() {
        for testo in [
            "",
            "[ZoneTransfer]",
            "[ZoneTransfer]\nZoneId=3",
            "HostUrl=https://a.example/",
            "[ZoneTransfer]\nReferrerUrl=https://a.example/",
            "[ZoneTransfer]\n[Altro]\nHostUrl=https://a.example/",
        ] {
            assert_eq!(sito_di(testo), None, "{testo}");
        }
        for indirizzo in [
            "", "about:internet", "file:///C:/segreto/a.exe", "blob:https://a.example/x", "a.example", "https://", "https:///x", "https://:80/", "https://chi@/",
            "https://a..example/", "https://.a.example/", "https://a_b.example/", "https://a b.example/", "https://à.example/", "https://[2001:db8::1]/", "https://a%2e.example/",
            r"\\server\cartella\a.exe",
        ] {
            assert_eq!(sito_di(&format!("[ZoneTransfer]\nHostUrl={indirizzo}")), None, "{indirizzo}");
        }
        assert_eq!(sito_di(&format!("[ZoneTransfer]\nHostUrl=https://{}example/", "a.".repeat(200))), None, "nessun nome di sito è così lungo");
        assert_eq!(sito(b"[ZoneTransfer]\nHostUrl=https://a.example/\xFF"), None);
    }

    /// Un file di una cartella temporanea, com'era all'inizio della visita.
    fn cartella() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let p = vera(t.path());
        (t, p)
    }

    /// Il flusso vero di un file vero.
    #[cfg(windows)]
    #[test]
    fn zona_del_file() {
        let (_t, p) = cartella();
        let f = p.join("a.zip");
        let con = |zona: &str| {
            crea(&f, b"x");
            std::fs::write(p.join("a.zip:Zone.Identifier"), zona).unwrap();
            crate::prove::cambia_data(&f, crate::prove::data());
            esamina(&crate::prove::trovato(&f), &Cell::new(false)).unwrap().sito
        };
        let giusta = "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://a.example/x?token=1\r\n";
        assert_eq!(con(giusta).as_deref(), Some("a.example"));
        let riempita = |byte: usize| format!("{giusta}{}", "x".repeat(byte - giusta.len()));
        assert_eq!(con(&riempita(4096)).as_deref(), Some("a.example"));
        assert_eq!(con(&riempita(4097)), None);
        // Senza flusso.
        assert_eq!(esamina(&crea(&p.join("b.zip"), b"x"), &Cell::new(false)).unwrap().sito, None);
    }

    /// Una voce di VERSIONINFO: `valore` è già in byte, `lungo` è la sua misura come la scrive chi compila.
    fn blocco(chiave: &str, tipo: u16, valore: &[u8], lungo: u16, figli: &[Vec<u8>]) -> Vec<u8> {
        let mut b = [0, 0].to_vec();
        b.extend(lungo.to_le_bytes());
        b.extend(tipo.to_le_bytes());
        b.extend(largo(chiave));
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(valore);
        for f in figli {
            b.resize(b.len().next_multiple_of(4), 0);
            b.extend(f);
        }
        let misura = (b.len() as u16).to_le_bytes();
        b[..2].copy_from_slice(&misura);
        b
    }

    /// Con lo zero finale.
    fn largo(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    /// Una tabella di testi, una lingua.
    fn tabella(lingua: &str, testi: &[(&str, &str)]) -> Vec<u8> {
        let testi: Vec<_> = testi.iter().map(|(c, v)| blocco(c, 1, &largo(v), v.encode_utf16().count() as u16 + 1, &[])).collect();
        blocco(lingua, 1, &[], 0, &testi)
    }

    fn versione(tabelle: &[Vec<u8>]) -> Vec<u8> {
        let mut fissa = vec![0; 52];
        fissa[..4].copy_from_slice(&0xFEEF_04BD_u32.to_le_bytes());
        fissa[4..8].copy_from_slice(&0x1_0000_u32.to_le_bytes());
        let lingue = blocco("VarFileInfo", 1, &[], 0, &[blocco("Translation", 0, &[0x09, 0x04, 0xB0, 0x04], 4, &[])]);
        blocco("VS_VERSION_INFO", 0, &fissa, 52, &[blocco("StringFileInfo", 1, &[], 0, tabelle), lingue])
    }

    /// Un eseguibile senza codice, con la sola risorsa della versione: 64 bit o 32.
    fn exe(bit64: bool, versione: &[u8]) -> Vec<u8> {
        let mut e = vec![0; 0x400];
        let metti = |e: &mut Vec<u8>, dove: usize, valore: u32, byte: usize| e[dove..dove + byte].copy_from_slice(&valore.to_le_bytes()[..byte]);
        e[..2].copy_from_slice(b"MZ");
        metti(&mut e, 0x3C, 0x80, 4);
        e[0x80..0x84].copy_from_slice(b"PE\0\0");
        let (macchina, testata, forma, cartelle) = if bit64 { (0x8664, 240, 0x20B, 112) } else { (0x14C, 224, 0x10B, 96) };
        let lunga = (0x58 + versione.len()).next_multiple_of(0x200) as u32;
        for (dove, valore, byte) in [(0x84, macchina, 2), (0x86, 1, 2), (0x94, testata, 2), (0x96, 0x22, 2)] {
            metti(&mut e, dove, valore, byte);
        }
        let opz = 0x98;
        // Allineamenti, versione di Windows, dimensioni, sottosistema e quante cartelle di dati.
        for (dove, valore, byte) in [(0, forma, 2), (32, 0x1000, 4), (36, 0x200, 4), (40, 6, 2), (48, 6, 2), (56, 0x1000 + lunga.next_multiple_of(0x1000), 4), (60, 0x200, 4), (68, 2, 2)] {
            metti(&mut e, opz + dove, valore, byte);
        }
        metti(&mut e, opz + cartelle - 4, 16, 4);
        metti(&mut e, opz + cartelle + 16, 0x1000, 4);
        metti(&mut e, opz + cartelle + 20, lunga, 4);
        let sezione = opz + testata as usize;
        e[sezione..sezione + 5].copy_from_slice(b".rsrc");
        for (dove, valore) in [(8, lunga), (12, 0x1000), (16, lunga), (20, 0x200), (36, 0x4000_0040)] {
            metti(&mut e, sezione + dove, valore, 4);
        }
        // Tre livelli con una voce ciascuno: versione (16), nome 1, inglese. Poi la foglia, e i dati.
        for (livello, (id, porta)) in [(16, 0x8000_0018), (1, 0x8000_0030), (0x409, 0x48)].into_iter().enumerate() {
            let qui = 0x200 + livello * 0x18;
            metti(&mut e, qui + 14, 1, 2);
            metti(&mut e, qui + 16, id, 4);
            metti(&mut e, qui + 20, porta, 4);
        }
        metti(&mut e, 0x248, 0x1058, 4);
        metti(&mut e, 0x24C, versione.len() as u32, 4);
        e.truncate(0x258);
        e.extend(versione);
        e.resize(0x200 + lunga as usize, 0);
        e
    }

    const TESTI: [(&str, &str); 4] = [("CompanyName", "Nessuno"), ("FileVersion", "9.9"), ("ProductName", "Programma finto è"), ("ProductVersion", "3.10.2")];

    fn letto(e: &[u8]) -> Option<Installer> {
        da_exe(&mut Cursor::new(e))
    }

    /// Ciò che ne legge Windows: dice se quello delle prove è fatto come i veri.
    #[cfg(windows)]
    fn secondo_windows(p: &Path, chiave: &str) -> Option<String> {
        use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VerQueryValueW, FILE_VER_GET_NEUTRAL};
        let zero = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (p, cosa) = (zero(p.to_str().unwrap()), zero(&format!(r"\StringFileInfo\040904b0\{chiave}")));
        let (mut ignorato, mut dove, mut quanti) = (0, std::ptr::null_mut(), 0);
        // SAFETY: i testi finiscono con uno zero; `dati` è lungo quanto si dichiara e vive finché si legge il valore, che ci sta dentro.
        unsafe {
            let mut dati = vec![0u8; GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, p.as_ptr(), &mut ignorato) as usize];
            if dati.is_empty() || GetFileVersionInfoExW(FILE_VER_GET_NEUTRAL, p.as_ptr(), 0, dati.len() as u32, dati.as_mut_ptr().cast()) == 0 {
                return None;
            }
            if VerQueryValueW(dati.as_ptr().cast(), cosa.as_ptr(), &mut dove, &mut quanti) == 0 {
                return None;
            }
            let testo = std::slice::from_raw_parts(dove.cast::<u16>(), quanti as usize);
            Some(String::from_utf16(testo).unwrap().trim_end_matches('\0').to_owned())
        }
    }

    #[test]
    fn exe_con_versione() {
        let (_t, p) = cartella();
        for bit64 in [true, false] {
            let e = exe(bit64, &versione(&[tabella("040904b0", &TESTI)]));
            assert_eq!(letto(&e), di("Programma finto è", "3.10.2"));
            for nome in ["Prova.exe", "PROVA.EXE"] {
                let t = crea(&p.join(nome), &e);
                #[cfg(windows)]
                assert_eq!(secondo_windows(&t.percorso, "ProductName").as_deref(), Some("Programma finto è"));
                assert_eq!(esamina(&t, &Cell::new(false)).unwrap().installer, di("Programma finto è", "3.10.2"));
            }
        }
        // Vale l'estensione.
        let t = crea(&p.join("prova.dat"), &exe(true, &versione(&[tabella("040904b0", &TESTI)])));
        assert_eq!(esamina(&t, &Cell::new(false)).unwrap().installer, None);
        // Gli spazi intorno li lascia chi compila; la lingua è la prima che li ha tutti e due.
        let spazi = [("ProductName", "  Finto  "), ("ProductVersion", "1.0          ")];
        assert_eq!(letto(&exe(true, &versione(&[tabella("040904b0", &TESTI[..3]), tabella("041004b0", &spazi)]))), di("Finto", "1.0"));
    }

    #[test]
    fn exe_finto() {
        let (_t, p) = cartella();
        for contenuto in [&b""[..], b"MZ", b"ciao, sono un testo", &[0; 5000], &[0xFF; 5000]] {
            assert_eq!(letto(contenuto), None);
            let s = esamina(&crea(&p.join("finto.exe"), contenuto), &Cell::new(false)).unwrap();
            assert_eq!((s.installer, s.file.byte), (None, contenuto.len() as u64));
        }
        let con = |testi: &[(&str, &str)]| letto(&exe(true, &versione(&[tabella("040904b0", testi)])));
        // Ne manca uno, è vuoto o è smisurato.
        assert_eq!(con(&TESTI[..3]), None);
        assert_eq!(con(&[("ProductName", " "), ("ProductVersion", "1")]), None);
        assert_eq!(con(&[("ProductName", ""), ("ProductVersion", "1")]), None);
        assert_eq!(con(&[("ProductName", &"x".repeat(256)), ("ProductVersion", "1")]), di(&"x".repeat(256), "1"));
        assert_eq!(con(&[("ProductName", &"x".repeat(257)), ("ProductVersion", "1")]), None);
        assert_eq!(letto(&exe(true, &versione(&[]))), None);
    }

    /// Un file rovinato apposta: qualunque risposta va bene, purché arrivi subito e si sia letto poco.
    #[test]
    fn exe_rovinato_non_ferma() {
        /// Conta quanto si legge.
        struct Conta<'a>(Cursor<&'a [u8]>, usize);
        impl Read for Conta<'_> {
            fn read(&mut self, dove: &mut [u8]) -> io::Result<usize> {
                let n = self.0.read(dove)?;
                self.1 += n;
                Ok(n)
            }
        }
        impl Seek for Conta<'_> {
            fn seek(&mut self, dove: SeekFrom) -> io::Result<u64> {
                self.0.seek(dove)
            }
        }
        let buono = exe(true, &versione(&[tabella("040904b0", &TESTI)]));
        let prova = |e: &[u8]| {
            let mut c = Conta(Cursor::new(e), 0);
            da_exe(&mut c);
            assert!(c.1 < 300 * 1024, "{}", c.1);
        };
        for n in 0..buono.len() {
            prova(&buono[..n]);
            for valore in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut e = buono.clone();
                e[n] = valore;
                prova(&e);
                e[n..].iter_mut().take(4).for_each(|b| *b = valore);
                prova(&e);
            }
        }
        // Elenchi e risorsa lunghissimi, con un file abbastanza grande da contenerli.
        for (dove, quanto) in [(0x20C, 4), (0x24C, 4), (0x94, 2), (0x86, 2)] {
            let mut e = buono.clone();
            e.resize(4 << 20, 1);
            e[0x188 + 16..0x188 + 20].copy_from_slice(&(3_u32 << 20).to_le_bytes());
            e[dove..dove + quanto].fill(0xFF);
            prova(&e);
        }
    }

    #[cfg(windows)]
    mod pacchetti {
        use super::*;
        use windows_sys::Win32::System::ApplicationInstallationAndServicing::*;

        /// Un `.msi` vero, fatto dalla libreria di Windows, con le sole proprietà indicate.
        fn msi(p: &Path, proprieta: &[(&str, &str)]) -> Trovato {
            let largo = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let percorso = largo(p.to_str().unwrap());
            let mut base = 0;
            // SAFETY: i testi finiscono con uno zero e vivono per tutta la chiamata; ogni maniglia si chiude una volta.
            unsafe {
                assert_eq!(MsiOpenDatabaseW(percorso.as_ptr(), MSIDBOPEN_CREATE, &mut base), 0);
                let mut righe = vec!["CREATE TABLE `Property` (`Property` CHAR(72) NOT NULL, `Value` LONGCHAR NOT NULL LOCALIZABLE PRIMARY KEY `Property`)".to_owned()];
                righe.extend(proprieta.iter().map(|(c, v)| format!("INSERT INTO `Property` (`Property`, `Value`) VALUES ('{c}', '{v}')")));
                for riga in righe {
                    let mut vista = 0;
                    assert_eq!(MsiDatabaseOpenViewW(base, largo(&riga).as_ptr(), &mut vista), 0, "{riga}");
                    assert_eq!(MsiViewExecute(vista, 0), 0, "{riga}");
                    MsiCloseHandle(vista);
                }
                assert_eq!(MsiDatabaseCommit(base), 0);
                MsiCloseHandle(base);
            }
            crate::prove::cambia_data(p, crate::prove::data());
            crate::prove::trovato(p)
        }

        fn installer(t: &Trovato) -> Option<Installer> {
            let bloccati = Cell::new(false);
            let i = esamina(t, &bloccati).unwrap().installer;
            assert!(!bloccati.get());
            i
        }

        #[test]
        fn msi_con_versione() {
            let (_t, p) = cartella();
            let t = msi(&p.join("Prova.MSI"), &[("Manufacturer", "Nessuno"), ("ProductName", "Pacchetto finto"), ("ProductVersion", " 3.10.2 ")]);
            let prima = std::fs::read(&t.percorso).unwrap();
            assert_eq!(installer(&t), di("Pacchetto finto", "3.10.2"));
            assert_eq!(std::fs::read(&t.percorso).unwrap(), prima);
            assert_eq!(crate::prove::trovato(&t.percorso).modificato, t.modificato);
            assert_eq!(std::fs::read_dir(&p).unwrap().count(), 1, "nessun file in più");
            // Chiuso davvero: si può scrivere e togliere.
            std::fs::File::options().write(true).open(&t.percorso).unwrap();
            std::fs::remove_file(&t.percorso).unwrap();
        }

        #[test]
        fn msi_finto() {
            let (_t, p) = cartella();
            for contenuto in [&b""[..], b"ciao", &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1], &[0xFF; 5000]] {
                assert_eq!(installer(&crea(&p.join("finto.msi"), contenuto)), None);
            }
            assert_eq!(installer(&msi(&p.join("senza.msi"), &[("ProductName", "Finto")])), None);
            let lungo = |n: usize| msi(&p.join(format!("{n}.msi")), &[("ProductName", &"x".repeat(n)), ("ProductVersion", "1")]);
            assert_eq!(installer(&lungo(256)), di(&"x".repeat(256), "1"));
            assert_eq!(installer(&lungo(257)), None);
            assert_eq!(installer(&lungo(5000)), None);
            // Tagliato e rovinato in punti diversi: qualunque risposta va bene, purché arrivi.
            let buono = std::fs::read(msi(&p.join("buono.msi"), &[("ProductName", "Finto"), ("ProductVersion", "1")]).percorso).unwrap();
            for n in (0..buono.len()).step_by(buono.len() / 40) {
                installer(&crea(&p.join("tagliato.msi"), &buono[..n]));
                let mut rovinato = buono.clone();
                rovinato[n..].iter_mut().take(64).for_each(|b| *b = !*b);
                installer(&crea(&p.join("rovinato.msi"), &rovinato));
            }
        }
    }

    /// Una libreria che non risponde non ferma il giro, e nemmeno un suo guasto.
    #[test]
    fn a_tempo_non_aspetta_per_sempre() {
        assert_eq!(a_tempo(Duration::from_secs(60), || 7), Some(7));
        let (_lascia, aspetta) = mpsc::channel::<()>();
        assert_eq!(a_tempo(Duration::from_millis(50), move || aspetta.recv().is_ok()), None);
    }

    #[test]
    fn fermata_fra_due_file() {
        let (_t, p) = cartella();
        let mut r = Raccolta::default();
        r.aggiungi((0..4).map(|n| crea(&p.join(n.to_string()), b"x")).collect(), &Recenti::nuovi(SystemTime::now(), 24));
        let mut fatti = Vec::new();
        assert!(!r.guarda(&domande(|n| n < 3), &mut fatti, &mut |_| panic!("nessuno è cambiato")));
        assert_eq!(fatti.len(), 2);
        fatti.clear();
        assert!(r.guarda(&domande(|_| true), &mut fatti, &mut |_| panic!("nessuno è cambiato")));
        assert_eq!(fatti.len(), 4);
    }

    #[test]
    fn sparito_cambiato_o_in_uso() {
        let (_t, p) = cartella();
        let e = exe(true, &versione(&[tabella("040904b0", &TESTI)]));
        let mut r = Raccolta::default();
        r.aggiungi(["sparito.exe", "cambiato.exe", "in uso.exe"].map(|n| crea(&p.join(n), &e)).into(), &Recenti::nuovi(SystemTime::now(), 24));
        std::fs::remove_file(p.join("sparito.exe")).unwrap();
        crea(&p.join("cambiato.exe"), b"altro");
        let _scrive = std::fs::File::options().append(true).open(p.join("in uso.exe")).unwrap();
        let (mut fatti, mut cambiati) = (Vec::new(), 0);
        assert!(r.guarda(&domande(|_| true), &mut fatti, &mut |_| cambiati += 1));
        assert_eq!((fatti.len(), cambiati), (1, 2));
        assert!(fatti[0].file.percorso.ends_with("in uso.exe"));
        // Altrove aprire un file non lo tiene fermo.
        assert_eq!(fatti[0].installer.is_none(), cfg!(windows));
    }

    /// I più pesanti, qualunque sia l'ordine delle cartelle; a pari peso decide il nome.
    #[test]
    fn tetto_500() {
        let vecchio = SystemTime::UNIX_EPOCH;
        let file = |nome: String, byte| Trovato { percorso: nome.into(), byte, modificato: vecchio, nuvola: disco_protocollo::Nuvola::No };
        let recenti = Recenti::nuovi(vecchio + Duration::from_secs(24 * 3600), 24);
        let mut r = Raccolta::default();
        r.aggiungi((0..400).map(|n| file(format!("a{n:03}"), 10)).collect(), &recenti);
        r.aggiungi((0..400).map(|n| file(format!("b{n:03}"), n)).collect(), &recenti);
        r.aggiungi(vec![file("ultimo".into(), 5000), Trovato { modificato: vecchio + Duration::from_secs(1), ..file("recente".into(), 9000) }], &recenti);
        assert_eq!((r.file.len(), r.fuori, r.recenti), (SCARICATI_MASSIMI, 301, 1));
        assert_eq!((r.file[0].byte, r.file[1].byte), (5000, 399));
        assert!(r.file.windows(2).all(|f| (f[1].byte, &f[0].percorso) < (f[0].byte, &f[1].percorso)));
        // 1 + 389 da 11 in su, e i primi 110 da 10 byte.
        assert_eq!(r.file.last().unwrap().percorso, Path::new("a109"));
    }
}
