//! Impronte dei file. È l'unico posto del motore che apre i file dell'utente, sempre in sola lettura.
//!
//! Fra la visita e la lettura possono passare ore, e l'elenco di una cartella può essere vecchio: per
//! questo ogni file si ricontrolla sulla maniglia aperta, prima di leggerne un byte e di nuovo alla fine.
//!
//! Pagine ufficiali, lette il 30/12/2026 (https://learn.microsoft.com/en-us/windows/win32/…):
//! - `CreateFileW` (api/fileapi/nf-fileapi-createfilew): senza `FILE_SHARE_WRITE` l'apertura fallisce se il
//!   file «has been opened for write access or has a file mapping with write access», e finché è aperto
//!   nessuno lo può aprire in scrittura; `FILE_SHARE_DELETE` lascia che altri lo eliminino o rinominino;
//!   «access requests to attributes or extended attributes are not affected by this flag», quindi la data
//!   può cambiare lo stesso. `FILE_FLAG_OPEN_NO_RECALL`: il contenuto «should continue to be located in
//!   remote storage. It should not be transported back to local storage».
//!   Niente `FILE_FLAG_OPEN_REPARSE_POINT` per leggere: «normal reparse point processing will not occur».
//! - «Creating and Opening Files» (fileio/creating-and-opening-files): quali aperture convivono.
//! - `GetFinalPathNameByHandleW` (api/fileapi/nf-fileapi-getfinalpathnamebyhandlew): il percorso
//!   «returned when a path is fully resolved».
//! - «Hard Links and Junctions» (fileio/hard-links-and-junctions): «the directory entry size and attribute
//!   information of the file are visibly updated only at the link through which the change was made».

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};

use ring::digest::{Context, SHA256};

use crate::perimetro::{componenti, risolto};
use crate::scorri::{Attributi, AttributiVeri, Controllo, Trovato, PUNTO_DI_ANALISI};
use crate::sistema::{self, Reparse};

/// SHA-256.
pub type Impronta = [u8; 32];

/// 64 cifre esadecimali minuscole.
pub fn esadecimale(i: &Impronta) -> String {
    i.iter().map(|b| format!("{b:02x}")).collect()
}

/// Quanto si legge in cima e in fondo per l'impronta parziale.
const CAPO: u64 = 64 * 1024;
const BLOCCO: u64 = 1024 * 1024;

/// Com'è andata la lettura di un file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lettura {
    Fatta(Impronta),
    /// Sparito, spostato, finito solo nel cloud, o diverso da com'era nell'elenco.
    Cambiato,
    Interrotta,
    /// Aperto da altri in scrittura, illeggibile, o di cui il sistema non dice chi è.
    Negata,
}

/// Se l'impronta parziale copre il file intero: allora è anche quella completa.
pub(crate) fn parziale_basta(byte: u64) -> bool {
    byte <= 2 * CAPO
}

/// Chi è il file aperto, e quando è cambiato l'ultima volta: se dopo è uguale, è ancora lui e il contenuto è
/// quello, salvo programmi che falsano apposta anche il `ChangeTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stato {
    pub identita: (u64, u64),
    pub cambio: Option<i64>,
}

/// L'impronta dei primi e degli ultimi 64 KB. Fino a 128 KB è lo SHA-256 di tutto il file.
pub fn parziale(t: &Trovato) -> Lettura {
    match apri(t) {
        Ok((file, stato)) => parziale_della(&file, t, stato, &|_| {}),
        Err(l) => l,
    }
}

/// Come [`parziale`], su un file già aperto con [`apri`]. `letti` riceve i byte man mano che si leggono.
pub(crate) fn parziale_della(file: &File, t: &Trovato, stato: Stato, letti: &dyn Fn(u64)) -> Lettura {
    // In un file corto i due pezzi si toccano, senza ripetere niente.
    let coda = t.byte.saturating_sub(CAPO).max(CAPO).min(t.byte);
    let pezzi = [(0, t.byte.min(CAPO)), (coda, t.byte - coda)];
    leggi(file, t, stato, pezzi, &|| Some(true), letti).unwrap_or(Lettura::Interrotta)
}

/// Lo SHA-256 di tutto il file. `c` si chiede prima di ogni blocco: in pausa il file si chiude, e alla ripresa
/// si ricomincia da capo.
pub fn completa(t: &Trovato, c: &dyn Controllo) -> Lettura {
    match apri(t).and_then(|aperto| intero(aperto, t, c)) {
        Ok((impronta, _)) => Lettura::Fatta(impronta),
        Err(l) => l,
    }
}

/// Come [`completa`], su un file già aperto con [`apri`]. Lo stato è quello del file letto davvero: dopo una
/// pausa può non essere quello di partenza.
pub(crate) fn intero(mut aperto: (File, Stato), t: &Trovato, c: &dyn Controllo) -> Result<(Impronta, Stato), Lettura> {
    loop {
        let (file, stato) = aperto;
        match intero_della(&file, t, stato, c) {
            Some(Lettura::Fatta(impronta)) => return Ok((impronta, stato)),
            Some(l) => return Err(l),
            None => {}
        }
        // In pausa, anche per ore: aperto, il file non lo potrebbe scrivere nessuno.
        drop(file);
        if !c.prosegui() {
            return Err(Lettura::Interrotta);
        }
        aperto = apri(t)?;
    }
}

/// Lo SHA-256 di tutto il file aperto, che resta aperto: `stato` è quello di [`controlla`]. `None` = `c` è in pausa.
pub fn intero_della(file: &File, t: &Trovato, stato: Stato, c: &dyn Controllo) -> Option<Lettura> {
    let blocchi = (0..t.byte.div_ceil(BLOCCO)).map(|n| (n * BLOCCO, BLOCCO.min(t.byte - n * BLOCCO)));
    leggi(file, t, stato, blocchi, &|| c.subito(), &|byte| c.letti(byte))
}

/// Apre il file in sola lettura e lo controlla, senza leggerne niente. Finché resta aperto nessun altro lo
/// può aprire in scrittura (su Windows): va tenuto il meno possibile.
pub(crate) fn apri(t: &Trovato) -> Result<(File, Stato), Lettura> {
    // Un collegamento non si apre: porterebbe altrove, anche sulla rete. Un file solo nel cloud nemmeno:
    // potrebbe bastare quello a scaricarlo. Su Unix un tubo bloccherebbe l'apertura. Qui si guardano solo i
    // metadati; ciò che cambia da qui in poi lo vede `controlla`.
    let prima = fs::symlink_metadata(&t.percorso).map_err(|e| da_errore(&e))?;
    if !prima.is_file() || sistema::solo_cloud(AttributiVeri.attributi(&prima)) {
        return Err(Lettura::Cambiato);
    }
    let file = in_lettura().open(&t.percorso).map_err(|e| da_errore(&e))?;
    let stato = controlla(&file, t)?;
    Ok((file, stato))
}

fn in_lettura() -> fs::OpenOptions {
    let mut come = File::options();
    come.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_NO_RECALL, FILE_SHARE_DELETE, FILE_SHARE_READ};
        come.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).custom_flags(FILE_FLAG_OPEN_NO_RECALL);
    }
    come
}

/// Un flusso del file, oltre al contenuto: tutto, se non passa `massimo` byte. `None` anche se non c'è, o se nel
/// frattempo con quel nome c'è un altro file: `stato` è quello del file aperto con [`apri`].
#[cfg(windows)]
pub(crate) fn flusso(t: &Trovato, stato: Stato, nome: &str, massimo: usize) -> Option<Vec<u8>> {
    let mut percorso = t.percorso.clone().into_os_string();
    percorso.push(":");
    percorso.push(nome);
    let file = in_lettura().open(percorso).ok()?;
    if sistema::identita(&file) != Some(stato.identita) {
        return None;
    }
    let mut byte = Vec::new();
    file.take(massimo as u64 + 1).read_to_end(&mut byte).ok()?;
    (byte.len() <= massimo).then_some(byte)
}

/// Altrove i flussi non ci sono, e `file:nome` sarebbe un altro file.
#[cfg(not(windows))]
pub(crate) fn flusso(_t: &Trovato, _stato: Stato, _nome: &str, _massimo: usize) -> Option<Vec<u8>> {
    None
}

/// Se il file aperto con [`apri`] è rimasto quello, e nessuno lo ha cambiato.
pub fn ancora_lui(file: &File, t: &Trovato, stato: Stato) -> Result<(), Lettura> {
    if controlla(file, t)? == stato { Ok(()) } else { Err(Lettura::Cambiato) }
}

/// Se il file aperto è quello dell'elenco: normale, col contenuto sul disco, con la stessa dimensione e la
/// stessa data, e ancora dove dice il percorso, l'unico controllato dal perimetro.
pub fn controlla(file: &File, t: &Trovato) -> Result<Stato, Lettura> {
    let m = file.metadata().map_err(|e| da_errore(&e))?;
    let uguale = m.is_file()
        && si_legge(AttributiVeri.attributi(&m), || sistema::reparse_della(file))
        && m.len() == t.byte
        && m.modified().is_ok_and(|quando| quando == t.modificato)
        && al_suo_posto(file, t);
    if !uguale {
        return Err(Lettura::Cambiato);
    }
    // Senza identità potrebbe essere lo stesso file di un altro: nel dubbio non si propone.
    let identita = sistema::identita(file).ok_or(Lettura::Negata)?;
    Ok(Stato { identita, cambio: sistema::cambio_della(file) })
}

fn si_legge(attributi: u32, reparse: impl FnOnce() -> io::Result<Reparse>) -> bool {
    !sistema::solo_cloud(attributi) && (attributi & PUNTO_DI_ANALISI == 0 || matches!(reparse(), Ok(Reparse::Nessuno | Reparse::Cloud)))
}

fn al_suo_posto(file: &File, t: &Trovato) -> bool {
    let vero = sistema::percorso_della(file, &t.percorso).ok().and_then(risolto);
    vero.is_some_and(|(_, vero)| componenti(&t.percorso) == Some(vero))
}

/// L'impronta dei pezzi (da dove, quanti byte), nell'ordine. `None` = `prosegui` è in pausa.
fn leggi(
    mut file: &File,
    t: &Trovato,
    stato: Stato,
    pezzi: impl IntoIterator<Item = (u64, u64)>,
    prosegui: &dyn Fn() -> Option<bool>,
    letti: &dyn Fn(u64),
) -> Option<Lettura> {
    let mut somma = Context::new(&SHA256);
    let mut pezzo = Vec::new();
    for (da, quanti) in pezzi {
        if !prosegui()? {
            return Some(Lettura::Interrotta);
        }
        // Al più `BLOCCO`.
        pezzo.resize(quanti as usize, 0);
        if let Err(e) = file.seek(SeekFrom::Start(da)).and_then(|_| file.read_exact(&mut pezzo)) {
            return Some(da_errore(&e));
        }
        somma.update(&pezzo);
        letti(quanti);
    }
    if let Err(l) = ancora_lui(file, t, stato) {
        return Some(l);
    }
    let mut impronta = [0; 32];
    impronta.copy_from_slice(somma.finish().as_ref());
    Some(Lettura::Fatta(impronta))
}

fn da_errore(e: &io::Error) -> Lettura {
    match e.kind() {
        // Sparito, o più corto di prima.
        io::ErrorKind::NotFound | io::ErrorKind::UnexpectedEof => Lettura::Cambiato,
        _ => Lettura::Negata,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    use crate::prove::{cambia_data, collega, crea, data, domande, in_pausa, scatta, vera};

    fn sha(b: &[u8]) -> Lettura {
        Lettura::Fatta(ring::digest::digest(&SHA256, b).as_ref().try_into().unwrap())
    }

    /// Byte che non si ripetono a blocchi: uno scambio di posizione si vede.
    fn contenuto(quanti: usize) -> Vec<u8> {
        (0..quanti as u32).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).take(quanti).collect()
    }

    /// Cartella temporanea e il suo percorso risolto, come quello delle radici.
    fn cartella() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let p = vera(t.path());
        (t, p)
    }

    /// `Cambiato` da tutte e due le letture, e senza aver letto niente: prima di ogni blocco c'è una domanda.
    fn cambiato_senza_leggere(t: &Trovato) {
        assert_eq!(completa(t, &domande(|_| panic!("letto"))), Lettura::Cambiato);
        assert_eq!(parziale(t), Lettura::Cambiato);
    }

    #[test]
    fn sha256_del_contenuto() {
        let (_t, p) = cartella();
        for quanti in [0, 1, 65_535, 65_536, 65_537, 131_072, 131_073, 1 << 20, (5 << 19) + 3] {
            let c = contenuto(quanti);
            let t = crea(&p.join("f"), &c);
            let d = domande(|_| true);
            assert_eq!(completa(&t, &d), sha(&c), "{quanti}");
            assert_eq!(d.0.get() as usize, quanti.div_ceil(1 << 20), "una domanda per blocco");
            assert_eq!(parziale_basta(quanti as u64), quanti <= 131_072);
            let attesa = if quanti <= 131_072 { c } else { [&c[..65_536], &c[quanti - 65_536..]].concat() };
            assert_eq!(parziale(&t), sha(&attesa), "{quanti}");
        }
        assert_eq!(completa(&crea(&p.join("abc"), b"abc"), &domande(|_| true)), {
            let noto = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
            Lettura::Fatta(std::array::from_fn(|i| u8::from_str_radix(&noto[2 * i..][..2], 16).unwrap()))
        });
    }

    /// Chi mostra l'avanzamento vede i byte man mano, anche di quelli riletti dopo una pausa.
    #[test]
    fn byte_letti_man_mano() {
        struct Conta(std::cell::RefCell<Vec<u64>>);
        impl Controllo for Conta {
            fn prosegui(&self) -> bool {
                true
            }
            fn letti(&self, byte: u64) {
                self.0.borrow_mut().push(byte);
            }
        }
        let (_t, p) = cartella();
        let c = Conta(Default::default());
        completa(&crea(&p.join("f"), &contenuto((5 << 19) + 3)), &c);
        assert_eq!(c.0.take(), [1 << 20, 1 << 20, (1 << 19) + 3]);
    }

    #[test]
    fn interrotta_fra_due_blocchi() {
        let (_t, p) = cartella();
        let t = crea(&p.join("f"), &contenuto(3 << 20));
        let d = domande(|n| n < 3);
        assert_eq!(completa(&t, &d), Lettura::Interrotta);
        assert_eq!(d.0.get(), 3);
    }

    /// L'elenco di una cartella può essere vecchio: ciò che conta è il file aperto.
    #[test]
    fn diverso_da_come_era_nell_elenco() {
        let (_t, p) = cartella();
        let f = p.join("f");
        for (byte, passati) in [(6, 0), (8, 0), (7, 1), (7, -1)] {
            let mut t = crea(&f, b"1234567");
            t.byte = byte;
            t.modificato = if passati < 0 { data() - Duration::from_secs(1) } else { data() + Duration::from_secs(passati as u64) };
            cambiato_senza_leggere(&t);
        }
    }

    #[test]
    fn sparito_o_non_piu_un_file() {
        let (_t, p) = cartella();
        let f = p.join("sotto").join("f");
        fs::create_dir(p.join("sotto")).unwrap();
        let t = crea(&f, b"x");
        fs::remove_file(&f).unwrap();
        cambiato_senza_leggere(&t);
        fs::create_dir(&f).unwrap();
        cambiato_senza_leggere(&t);
        fs::remove_dir_all(p.join("sotto")).unwrap();
        cambiato_senza_leggere(&t);
    }

    /// Su Unix una cartella si apre come un file: se prende il posto del file dopo il primo sguardo, lo dice la maniglia.
    #[test]
    fn cartella_aperta_non_e_un_file() {
        let (_t, p) = cartella();
        let mut come = File::options();
        come.read(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut come, windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS);
        assert_eq!(controlla(&come.open(&p).unwrap(), &crate::prove::trovato(&p)), Err(Lettura::Cambiato));
    }

    /// Il file dietro il collegamento è proprio lo stesso: solo il percorso dice che sta altrove.
    #[test]
    fn antenato_scambiato_con_un_collegamento() {
        let (_t, p) = cartella();
        fs::create_dir_all(p.join("a").join("b")).unwrap();
        let t = crea(&p.join("a").join("b").join("f"), b"x");
        assert_eq!(parziale(&t), sha(b"x"));
        fs::rename(p.join("a"), p.join("altrove")).unwrap();
        collega(&p.join("a"), &p.join("altrove"));
        assert_eq!(fs::read(&t.percorso).unwrap(), b"x");
        cambiato_senza_leggere(&t);
    }

    /// Un collegamento non si apre nemmeno: potrebbe portare sulla rete.
    #[test]
    fn file_scambiato_con_un_collegamento() {
        let (_t, p) = cartella();
        let f = p.join("f");
        let t = crea(&f, b"x");
        fs::remove_file(&f).unwrap();
        fs::create_dir(p.join("altrove")).unwrap();
        collega(&f, &p.join("altrove"));
        cambiato_senza_leggere(&t);
    }

    #[cfg(unix)]
    #[test]
    fn collegamento_simbolico_e_tubo() {
        let (_t, p) = cartella();
        let (f, vero) = (p.join("f"), p.join("vero"));
        let t = crea(&vero, b"x");
        std::os::unix::fs::symlink(&vero, &f).unwrap();
        cambiato_senza_leggere(&Trovato { percorso: f.clone(), ..t });
        fs::remove_file(&f).unwrap();
        // Aprirlo aspetterebbe per sempre qualcuno che scrive.
        assert!(std::process::Command::new("mkfifo").arg(&f).status().unwrap().success());
        cambiato_senza_leggere(&crate::prove::trovato(&f));
    }

    /// Cambia, si sposta o sparisce fra due blocchi: lo si vede dopo la lettura.
    #[test]
    fn cambiato_mentre_si_legge() {
        let (_t, p) = cartella();
        let (f, g) = (p.join("f"), p.join("g"));
        let casi: [(&str, &dyn Fn()); 4] = [
            ("data rimessa", &|| {
                scatta();
                cambia_data(&f, data() + Duration::from_secs(1));
                cambia_data(&f, data());
            }),
            ("data", &|| cambia_data(&f, data() + Duration::from_secs(1))),
            ("nome", &|| fs::rename(&f, &g).unwrap()),
            ("tolto", &|| fs::remove_file(&f).unwrap()),
        ];
        for (nome, caso) in casi {
            let t = crea(&f, &contenuto(2 << 20));
            let d = domande(|n| {
                if n == 2 {
                    caso();
                }
                true
            });
            assert_eq!(completa(&t, &d), Lettura::Cambiato, "{nome}");
            assert_eq!(d.0.get(), 2);
        }
    }

    /// In pausa il file è di tutti; alla ripresa si ricontrolla e si rilegge dall'inizio.
    #[test]
    fn pausa_a_meta_del_file() {
        let (_t, p) = cartella();
        let f = p.join("f");
        let (prima, mut dopo) = (contenuto(3 << 20), contenuto(3 << 20));
        dopo[0] ^= 1;
        let scrivibile = || drop(File::options().append(true).open(&f).unwrap());

        let c = in_pausa(2, || {
            scrivibile();
            true
        });
        assert_eq!(completa(&crea(&f, &prima), &c), sha(&prima));
        assert_eq!(c.domande.get(), 5, "un blocco, la pausa, e tutti e tre da capo");

        // Cambiato intanto.
        let c = in_pausa(2, || {
            fs::write(&f, &dopo).unwrap();
            true
        });
        assert_eq!(completa(&crea(&f, &prima), &c), Lettura::Cambiato);
        assert_eq!(c.domande.get(), 2, "non si rilegge");
        // Con la data rimessa: l'impronta è del contenuto nuovo, non di mezzo e mezzo.
        let c = in_pausa(2, || {
            crea(&f, &dopo);
            true
        });
        assert_eq!(completa(&crea(&f, &prima), &c), sha(&dopo));
        // Fermati durante la pausa.
        let c = in_pausa(2, || {
            scrivibile();
            false
        });
        assert_eq!(completa(&crea(&f, &prima), &c), Lettura::Interrotta);
    }

    /// Su Windows chi legge così non lascia scrivere; altrove il file si può accorciare o allungare.
    #[cfg(unix)]
    #[test]
    fn dimensione_cambiata_mentre_si_legge() {
        let (_t, p) = cartella();
        let f = p.join("f");
        for lungo in [1 << 20, 3 << 20] {
            let t = crea(&f, &contenuto(2 << 20));
            let d = domande(|n| {
                if n == 2 {
                    File::options().write(true).open(&f).unwrap().set_len(lungo).unwrap();
                    cambia_data(&f, data());
                }
                true
            });
            assert_eq!(completa(&t, &d), Lettura::Cambiato);
        }
    }

    #[cfg(windows)]
    #[test]
    fn aperto_da_altri() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_t, p) = cartella();
        let f = p.join("f");
        let t = crea(&f, b"x");
        let letture = || (parziale(&t), completa(&t, &domande(|_| true)));
        {
            // In scrittura, anche se chi scrive lascerebbe leggere.
            let _altri = File::options().append(true).open(&f).unwrap();
            assert_eq!(letture(), (Lettura::Negata, Lettura::Negata));
        }
        {
            let _altri = File::options().read(true).share_mode(0).open(&f).unwrap();
            assert_eq!(letture(), (Lettura::Negata, Lettura::Negata), "tutto per sé");
        }
        {
            let _altri = File::open(&f).unwrap();
            assert_eq!(letture(), (sha(b"x"), sha(b"x")), "in lettura");
        }
        // Mentre si legge altri leggono, ma non scrivono.
        let d = domande(|_| {
            assert!(File::open(&f).is_ok());
            assert!(File::options().append(true).open(&f).is_err());
            true
        });
        assert_eq!(completa(&t, &d), sha(b"x"));
        assert_eq!(d.0.get(), 1);
    }

    /// Solo nel cloud: non si apre nemmeno. L'attributo si può mettere anche a un file normale.
    #[cfg(windows)]
    #[test]
    fn solo_cloud_non_si_apre() {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE};
        let (_t, p) = cartella();
        let f = p.join("f");
        let t = crea(&f, b"x");
        let largo: Vec<u16> = f.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `largo` finisce con uno zero e vive per tutta la chiamata.
        assert_ne!(unsafe { SetFileAttributesW(largo.as_ptr(), FILE_ATTRIBUTE_OFFLINE) }, 0);
        cambiato_senza_leggere(&t);
        // Anche se lo diventa un attimo dopo il primo sguardo.
        assert_eq!(controlla(&File::open(&f).unwrap(), &t), Err(Lettura::Cambiato));
        // Aprirlo darebbe `Negata`: nessuno ci ha provato.
        let _altri = File::options().read(true).share_mode(0).open(&f).unwrap();
        cambiato_senza_leggere(&t);
    }

    #[test]
    fn attributi_del_file_aperto() {
        let mai = || -> io::Result<Reparse> { panic!("il tag non serve") };
        assert!(si_legge(0x20, mai));
        for solo_cloud in [0x1000, 0x4_0000, 0x40_0000, 0x40_0400] {
            assert!(!si_legge(solo_cloud, mai), "{solo_cloud:#x}");
        }
        assert!(si_legge(0x420, || Ok(Reparse::Cloud)));
        for altro in [Reparse::Altro, Reparse::Sconosciuto] {
            assert!(!si_legge(0x420, || Ok(altro)), "{altro:?}");
        }
        assert!(!si_legge(0x420, || Err(io::ErrorKind::Other.into())));
    }
}
