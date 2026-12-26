//! La cassaforte dei segreti nuovi (H3, Task 1; spec §1.3): un file per segreto in
//! `<dati locali>\segreti\<nome>.bin`, cifrato con DPAPI nell'ambito dell'utente. Token di Home
//! Assistant e chiave da amministratore restano nel portachiavi. Solo Windows: altrove le funzioni
//! che la usano non esistono; nei test, ovunque, c'è `CassaforteMemoria`.
//!
//! Se DPAPI non cifra non si scrive nulla: mai un ripiego in chiaro. Un programma che gira come lo
//! stesso utente può decifrare questi file (l'entropia è solo un ostacolo): resta fuori portata.
//!
//! Fonti, lette il 26/12/2026:
//! - https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata:
//!   descrizione facoltativa (NULL), `CRYPTPROTECT_UI_FORBIDDEN` (nessuna finestra, si fallisce),
//!   uscita da liberare con `LocalFree`;
//! - https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptunprotectdata: stessa
//!   entropia della cifratura; «in some cases may succeed with corrupted output», quindi serve un
//!   controllo d'integrità nostro (D1).
//!
//! Il testo cifrato contiene (D1): `isola1`, SHA-256 del segreto, segreto. Alla lettura si
//! ricontrolla tutto; se qualcosa non torna l'errore è `Rotta`, mai un valore.
//!
//! Il file è: SHA-256 del cifrato, cifrato. DPAPI da sola non si accorge di ogni byte cambiato:
//! provato qui il 26/12/2026, ignora i byte 4–19 della sua uscita e restituisce lo stesso il
//! segreto giusto. L'impronta fuori non protegge da chi vuole falsificare il file (la può
//! ricalcolare): dice solo che è rovinato, senza dipendere dal formato interno di DPAPI.

use zeroize::Zeroizing;

/// Il segreto più lungo che si salva.
const MAX_SEGRETO: usize = 8 * 1024;
/// Il file più grande che si legge: oltre non si decifra nemmeno.
#[cfg(windows)]
const MAX_FILE: usize = 16 * 1024;
const INTESTAZIONE: &[u8] = b"isola1";
/// I byte prima del segreto: intestazione e SHA-256.
const PRIMA: usize = INTESTAZIONE.len() + IMPRONTA;
/// I byte di uno SHA-256.
const IMPRONTA: usize = 32;

/// Byte segreti: azzerati al Drop, `Debug` senza il valore, niente `Display`, niente `Clone`.
pub struct Segreto(Zeroizing<Vec<u8>>);

impl Segreto {
    pub fn nuovo(v: Vec<u8>) -> Segreto {
        Segreto(Zeroizing::new(v))
    }

    pub fn byte(&self) -> &[u8] {
        &self.0
    }

    /// Il segreto come testo; `None` se non è UTF-8.
    pub fn testo(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }
}

impl std::fmt::Debug for Segreto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Segreto(…)")
    }
}

/// I segreti che la cassaforte conosce: elenco chiuso, da qui i nomi dei file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NomeSegreto {
    GoogleRefresh,
    GoogleClient,
}

impl NomeSegreto {
    fn nome(self) -> &'static str {
        match self {
            NomeSegreto::GoogleRefresh => "google.refresh",
            NomeSegreto::GoogleClient => "google.client",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreCassaforte {
    /// Il segreto non si è potuto cifrare (DPAPI in errore, o più di 8 KB): non è stato scritto.
    NonDisponibile,
    /// Il file c'è ma non si decifra, o ciò che contiene non torna. Può dipendere anche dal profilo
    /// Windows: chi la riceve non cancella il file.
    Rotta,
    /// Lettura, scrittura o cancellazione del file non riuscita.
    Disco,
}

impl std::fmt::Display for ErroreCassaforte {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreCassaforte::NonDisponibile => "il segreto non si è potuto proteggere: non è stato salvato",
            ErroreCassaforte::Rotta => "il segreto salvato non è leggibile",
            ErroreCassaforte::Disco => "il file del segreto non si legge o non si scrive",
        })
    }
}

impl std::error::Error for ErroreCassaforte {}

pub trait Cassaforte: Send + Sync {
    fn salva(&self, nome: NomeSegreto, valore: &Segreto) -> Result<(), ErroreCassaforte>;
    /// `Ok(None)` se quel segreto non è mai stato salvato.
    fn leggi(&self, nome: NomeSegreto) -> Result<Option<Segreto>, ErroreCassaforte>;
    /// Un segreto assente è già cancellato: `Ok`.
    fn cancella(&self, nome: NomeSegreto) -> Result<(), ErroreCassaforte>;
}

/// Il testo da cifrare: intestazione, SHA-256 del segreto, segreto (D1). Oltre [`MAX_SEGRETO`] non
/// si salva. La capacità è esatta: un vettore che cresce lascerebbe copie non azzerate.
fn chiudi(segreto: &Segreto) -> Result<Zeroizing<Vec<u8>>, ErroreCassaforte> {
    let s = segreto.byte();
    if s.len() > MAX_SEGRETO {
        return Err(ErroreCassaforte::NonDisponibile);
    }
    let mut chiaro = Zeroizing::new(Vec::with_capacity(PRIMA + s.len()));
    chiaro.extend_from_slice(INTESTAZIONE);
    chiaro.extend_from_slice(impronta(s).as_ref());
    chiaro.extend_from_slice(s);
    Ok(chiaro)
}

/// Il contrario di [`chiudi`]: il segreto solo se intestazione, lunghezza e impronta tornano.
fn apri(chiaro: &[u8]) -> Result<Segreto, ErroreCassaforte> {
    if chiaro.len() < PRIMA || chiaro.len() > PRIMA + MAX_SEGRETO {
        return Err(ErroreCassaforte::Rotta);
    }
    let (prima, segreto) = chiaro.split_at(PRIMA);
    let (intestazione, attesa) = prima.split_at(INTESTAZIONE.len());
    if intestazione != INTESTAZIONE || attesa != impronta(segreto).as_ref() {
        return Err(ErroreCassaforte::Rotta);
    }
    Ok(Segreto::nuovo(segreto.to_vec()))
}

fn impronta(byte: &[u8]) -> ring::digest::Digest {
    ring::digest::digest(&ring::digest::SHA256, byte)
}

/// La cassaforte vera: DPAPI e un file per segreto.
#[cfg(windows)]
pub struct CassaforteWindows {
    cartella: std::path::PathBuf,
}

#[cfg(windows)]
impl CassaforteWindows {
    /// `dati_locali` è `avvio::cartella_locale(..)`, in prova la cartella di prova; i file vanno
    /// nella sua `segreti`, creata al primo salvataggio.
    pub fn nuova(dati_locali: &std::path::Path) -> CassaforteWindows {
        CassaforteWindows { cartella: dati_locali.join("segreti") }
    }

    /// Il file del segreto e il temporaneo della scrittura atomica. I nomi contengono un punto:
    /// `with_extension` ne mangerebbe metà.
    fn file(&self, nome: NomeSegreto) -> (std::path::PathBuf, std::path::PathBuf) {
        let nome = nome.nome();
        (self.cartella.join(format!("{nome}.bin")), self.cartella.join(format!("{nome}.bin.tmp")))
    }
}

#[cfg(windows)]
impl Cassaforte for CassaforteWindows {
    fn salva(&self, nome: NomeSegreto, valore: &Segreto) -> Result<(), ErroreCassaforte> {
        let cifrato = dpapi::cifra(&chiudi(valore)?, nome)?;
        let (file, temporaneo) = self.file(nome);
        std::fs::create_dir_all(&self.cartella).map_err(|_| ErroreCassaforte::Disco)?;
        let scrivi = || {
            use std::io::Write;
            let mut f = std::fs::File::create(&temporaneo)?;
            f.write_all(impronta(&cifrato).as_ref())?;
            f.write_all(&cifrato)?;
            // Sul disco prima della rinomina: un'interruzione non deve lasciare un file vuoto al
            // posto del segreto di prima.
            f.sync_all()?;
            drop(f);
            std::fs::rename(&temporaneo, &file)
        };
        scrivi().map_err(|_: std::io::Error| {
            let _ = std::fs::remove_file(&temporaneo);
            ErroreCassaforte::Disco
        })
    }

    fn leggi(&self, nome: NomeSegreto) -> Result<Option<Segreto>, ErroreCassaforte> {
        use std::io::Read;
        let f = match std::fs::File::open(self.file(nome).0) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(ErroreCassaforte::Disco),
        };
        let mut tutto = Vec::new();
        f.take(MAX_FILE as u64 + 1).read_to_end(&mut tutto).map_err(|_| ErroreCassaforte::Disco)?;
        if tutto.len() <= IMPRONTA || tutto.len() > MAX_FILE {
            return Err(ErroreCassaforte::Rotta);
        }
        let (attesa, cifrato) = tutto.split_at(IMPRONTA);
        if attesa != impronta(cifrato).as_ref() {
            return Err(ErroreCassaforte::Rotta);
        }
        dpapi::decifra(cifrato, nome).map(Some)
    }

    fn cancella(&self, nome: NomeSegreto) -> Result<(), ErroreCassaforte> {
        // Anche il temporaneo di una scrittura interrotta: contiene un segreto valido. Si provano
        // tutti e due prima di dire com'è andata.
        let (file, temporaneo) = self.file(nome);
        let via = [file, temporaneo].map(|f| match std::fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ErroreCassaforte::Disco),
            _ => Ok(()),
        });
        via.into_iter().collect()
    }
}

#[cfg(windows)]
mod dpapi {
    use super::{apri, ErroreCassaforte, NomeSegreto, Segreto};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use zeroize::Zeroize;

    /// Un'uscita di DPAPI: azzerata e liberata comunque vada (dopo `CryptUnprotectData` è in chiaro).
    struct Uscita(CRYPT_INTEGER_BLOB);

    impl Uscita {
        fn vuota() -> Uscita {
            Uscita(CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() })
        }

        fn byte(&mut self) -> &mut [u8] {
            if self.0.pbData.is_null() {
                return &mut [];
            }
            // SAFETY: DPAPI ha allocato `cbData` byte a `pbData`; restano nostri fino a `LocalFree`
            // nel Drop, e il prestito esclusivo di `self` esclude altri riferimenti.
            unsafe { std::slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize) }
        }
    }

    impl Drop for Uscita {
        fn drop(&mut self) {
            self.byte().zeroize();
            if !self.0.pbData.is_null() {
                // SAFETY: il puntatore viene da DPAPI, che chiede `LocalFree`; si libera una volta sola.
                unsafe { LocalFree(self.0.pbData.cast()) };
            }
        }
    }

    /// DPAPI legge soltanto gli ingressi, anche se il tipo vuole un puntatore `*mut`. Le lunghezze
    /// stanno in un `u32`: chi chiama ha già i limiti di 8 e 16 KB.
    fn ingresso(byte: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: byte.len() as u32, pbData: byte.as_ptr().cast_mut() }
    }

    /// Lega il file al suo nome: quello di un segreto non si apre al posto di un altro.
    pub(super) fn entropia(nome: NomeSegreto) -> Vec<u8> {
        [b"isola/cassaforte/1/", nome.nome().as_bytes()].concat()
    }

    pub fn cifra(chiaro: &[u8], nome: NomeSegreto) -> Result<Vec<u8>, ErroreCassaforte> {
        let entropia = entropia(nome);
        let mut uscita = Uscita::vuota();
        // SAFETY: gli ingressi vivono fino al ritorno; descrizione, riservato e finestra possono
        // essere nulli; `uscita` è scrivibile.
        let riuscito = unsafe {
            CryptProtectData(
                &ingresso(chiaro),
                std::ptr::null(),
                &ingresso(&entropia),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut uscita.0,
            )
        };
        if riuscito == 0 || uscita.byte().is_empty() {
            return Err(ErroreCassaforte::NonDisponibile);
        }
        Ok(uscita.byte().to_vec())
    }

    /// Ogni rifiuto di DPAPI è `Rotta`: un file toccato dà codici diversi secondo il byte.
    pub fn decifra(cifrato: &[u8], nome: NomeSegreto) -> Result<Segreto, ErroreCassaforte> {
        let entropia = entropia(nome);
        let mut uscita = Uscita::vuota();
        // SAFETY: come in `cifra`; con la descrizione nulla DPAPI non alloca altro.
        let riuscito = unsafe {
            CryptUnprotectData(
                &ingresso(cifrato),
                std::ptr::null_mut(),
                &ingresso(&entropia),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut uscita.0,
            )
        };
        if riuscito == 0 {
            return Err(ErroreCassaforte::Rotta);
        }
        apri(uscita.byte())
    }
}

/// Il finto dei test: in memoria, conta le letture e fallisce a comando.
#[cfg(test)]
#[derive(Default)]
pub struct CassaforteMemoria {
    valori: std::sync::Mutex<std::collections::HashMap<&'static str, Zeroizing<Vec<u8>>>>,
    letture: std::sync::atomic::AtomicUsize,
    errore: std::sync::Mutex<Option<ErroreCassaforte>>,
}

#[cfg(test)]
impl CassaforteMemoria {
    pub fn nuova() -> CassaforteMemoria {
        CassaforteMemoria::default()
    }

    /// Quante volte è stata chiamata `leggi`, anche con l'errore a comando.
    pub fn letture(&self) -> usize {
        self.letture.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Con `Some` ogni operazione fallisce così e non cambia nulla; con `None` torna a funzionare.
    pub fn fallisci(&self, errore: Option<ErroreCassaforte>) {
        *self.errore.lock().unwrap() = errore;
    }

    fn esito(&self) -> Result<(), ErroreCassaforte> {
        self.errore.lock().unwrap().map_or(Ok(()), Err)
    }
}

#[cfg(test)]
impl Cassaforte for CassaforteMemoria {
    fn salva(&self, nome: NomeSegreto, valore: &Segreto) -> Result<(), ErroreCassaforte> {
        self.esito()?;
        let chiaro = chiudi(valore)?;
        self.valori.lock().unwrap().insert(nome.nome(), chiaro);
        Ok(())
    }

    fn leggi(&self, nome: NomeSegreto) -> Result<Option<Segreto>, ErroreCassaforte> {
        self.letture.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.esito()?;
        self.valori.lock().unwrap().get(nome.nome()).map(|c| apri(c)).transpose()
    }

    fn cancella(&self, nome: NomeSegreto) -> Result<(), ErroreCassaforte> {
        self.esito()?;
        self.valori.lock().unwrap().remove(nome.nome());
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::NomeSegreto::{GoogleClient, GoogleRefresh};
    use super::*;

    const VALORE: &[u8] = b"1//finto-refresh-token-di-prova";

    fn segreto(v: &[u8]) -> Segreto {
        Segreto::nuovo(v.to_vec())
    }

    fn letto(c: &dyn Cassaforte, nome: NomeSegreto) -> Option<Vec<u8>> {
        c.leggi(nome).unwrap().map(|s| s.byte().to_vec())
    }

    /// Il contratto, uguale per la cassaforte vera e per il finto.
    fn contratto(c: &dyn Cassaforte) {
        assert_eq!(letto(c, GoogleRefresh), None, "mai scritto");
        c.salva(GoogleRefresh, &segreto(VALORE)).unwrap();
        assert_eq!(letto(c, GoogleRefresh).as_deref(), Some(VALORE));
        assert_eq!(letto(c, GoogleClient), None, "un nome non riempie l'altro");
        c.salva(GoogleClient, &segreto(b"client")).unwrap();
        c.salva(GoogleRefresh, &segreto(b"nuovo")).unwrap();
        assert_eq!(letto(c, GoogleRefresh).as_deref(), Some(&b"nuovo"[..]), "sovrascritto");
        assert_eq!(letto(c, GoogleClient).as_deref(), Some(&b"client"[..]));
        // Il limite: 8 KB esatti passano, uno in più no e il valore di prima resta.
        let pieno = vec![0xA5; 8 * 1024];
        c.salva(GoogleClient, &segreto(&pieno)).unwrap();
        assert_eq!(letto(c, GoogleClient).as_deref(), Some(&pieno[..]));
        assert_eq!(c.salva(GoogleClient, &segreto(&vec![1; 8 * 1024 + 1])), Err(ErroreCassaforte::NonDisponibile));
        assert_eq!(letto(c, GoogleClient).as_deref(), Some(&pieno[..]));
        c.cancella(GoogleRefresh).unwrap();
        assert_eq!(letto(c, GoogleRefresh), None);
        c.cancella(GoogleRefresh).expect("cancellare due volte va bene");
        assert_eq!(letto(c, GoogleClient).as_deref(), Some(&pieno[..]), "l'altro resta");
    }

    /// H3-5: né il testo né i byte del segreto escono dal `Debug`.
    #[test]
    fn segreto_senza_valore_nel_debug() {
        let byte = format!("{VALORE:?}");
        let byte = byte.trim_matches(['[', ']']);
        for testo in [format!("{:?}", segreto(VALORE)), format!("{:?}", Some(segreto(VALORE))), format!("{:#?}", segreto(VALORE))] {
            assert!(testo.contains("Segreto(…)"), "{testo}");
            assert!(!testo.contains("finto-refresh") && !testo.contains(byte), "{testo}");
        }
        assert_eq!(segreto(VALORE).testo().map(str::as_bytes), Some(VALORE));
        assert_eq!(segreto(&[0xFF]).testo(), None);
    }

    /// D1, senza DPAPI: ciò che si chiude si riapre uguale, e ogni byte cambiato si vede.
    #[test]
    fn integrita_nostra() {
        for v in [VALORE, &b"x"[..], &b""[..]] {
            let chiaro = chiudi(&segreto(v)).unwrap();
            assert_eq!(apri(&chiaro).unwrap().byte(), v);
            for i in 0..chiaro.len() {
                let mut rotto = chiaro.to_vec();
                rotto[i] ^= 1;
                assert_eq!(apri(&rotto).err(), Some(ErroreCassaforte::Rotta), "byte {i}");
                assert_eq!(apri(&chiaro[..i]).err(), Some(ErroreCassaforte::Rotta), "troncato a {i}");
            }
            let mut lungo = chiaro.to_vec();
            lungo.push(0);
            assert_eq!(apri(&lungo).err(), Some(ErroreCassaforte::Rotta), "un byte in più");
        }
        let chiaro = chiudi(&segreto(b"abc")).unwrap();
        assert_eq!(&chiaro[..6], b"isola1");
        assert_eq!(chiaro[6..10], [0xba, 0x78, 0x16, 0xbf], "SHA-256 di «abc» (FIPS 180-2)");
        assert_eq!(&chiaro[38..], b"abc");
    }

    #[test]
    fn finto_come_la_vera() {
        let c = CassaforteMemoria::nuova();
        contratto(&c);
        let prima = c.letture();
        c.fallisci(Some(ErroreCassaforte::Disco));
        assert_eq!(c.leggi(GoogleClient).err(), Some(ErroreCassaforte::Disco));
        assert_eq!(c.salva(GoogleClient, &segreto(b"no")), Err(ErroreCassaforte::Disco));
        assert_eq!(c.cancella(GoogleClient), Err(ErroreCassaforte::Disco));
        c.fallisci(None);
        assert_eq!(letto(&c, GoogleClient).map(|v| v.len()), Some(8 * 1024), "l'errore non cambia nulla");
        assert_eq!(c.letture(), prima + 2);
    }

    /// La cassaforte vera (DPAPI), sempre e solo in una cartella temporanea.
    #[cfg(windows)]
    mod vera {
        use super::*;
        use std::path::PathBuf;

        fn cassaforte() -> (tempfile::TempDir, CassaforteWindows, PathBuf) {
            let dir = tempfile::tempdir().unwrap();
            let c = CassaforteWindows::nuova(dir.path());
            let segreti = dir.path().join("segreti");
            (dir, c, segreti)
        }

        fn nomi(cartella: &std::path::Path) -> Vec<String> {
            let mut n: Vec<String> =
                std::fs::read_dir(cartella).unwrap().map(|v| v.unwrap().file_name().into_string().unwrap()).collect();
            n.sort();
            n
        }

        #[test]
        fn andata_e_ritorno() {
            let (_dir, c, segreti) = cassaforte();
            contratto(&c);
            assert_eq!(nomi(&segreti), ["google.client.bin"], "nessun .tmp rimasto");
            c.salva(GoogleRefresh, &segreto(VALORE)).unwrap();
            assert_eq!(nomi(&segreti), ["google.client.bin", "google.refresh.bin"]);
            // Una scrittura interrotta: il temporaneo non vale come segreto e va via col segreto.
            std::fs::rename(segreti.join("google.refresh.bin"), segreti.join("google.refresh.bin.tmp")).unwrap();
            assert_eq!(letto(&c, GoogleRefresh), None);
            c.cancella(GoogleRefresh).unwrap();
            assert_eq!(nomi(&segreti), ["google.client.bin"]);
        }

        /// H3-5.
        #[test]
        fn file_senza_testo_in_chiaro() {
            let (_dir, c, segreti) = cassaforte();
            c.salva(GoogleRefresh, &segreto(VALORE)).unwrap();
            let file = std::fs::read(segreti.join("google.refresh.bin")).unwrap();
            assert!(file.len() > VALORE.len());
            for chiaro in [VALORE, b"isola1"] {
                assert!(!file.windows(chiaro.len()).any(|f| f == chiaro));
            }
        }

        /// D1: un file toccato non dà mai un valore, nemmeno quello giusto.
        #[test]
        fn file_rotto_mai_un_valore() {
            let (_dir, c, segreti) = cassaforte();
            c.salva(GoogleRefresh, &segreto(VALORE)).unwrap();
            assert_eq!(letto(&c, GoogleRefresh).as_deref(), Some(VALORE), "intero si legge");
            let file = segreti.join("google.refresh.bin");
            let buono = std::fs::read(&file).unwrap();
            let mut passati = Vec::new();
            for i in 0..buono.len() {
                let mut rotto = buono.clone();
                rotto[i] ^= 1;
                std::fs::write(&file, &rotto).unwrap();
                if c.leggi(GoogleRefresh).err() != Some(ErroreCassaforte::Rotta) {
                    passati.push(i);
                }
            }
            assert!(passati.is_empty(), "byte girati che non danno Rotta: {passati:?} su {}", buono.len());
            for rotto in [&buono[..buono.len() - 1], &buono[..buono.len() / 2], &buono[..1], &[], &vec![0; 1024 * 1024]] {
                std::fs::write(&file, rotto).unwrap();
                assert_eq!(c.leggi(GoogleRefresh).err(), Some(ErroreCassaforte::Rotta), "{} byte", rotto.len());
            }
        }

        /// Senza l'impronta del file, da DPAPI in poi: un cifrato toccato dà `Rotta` o, dove DPAPI
        /// non guarda, il segreto giusto; mai un valore diverso.
        #[test]
        fn cifrato_toccato_mai_un_valore_diverso() {
            let buono = dpapi::cifra(&chiudi(&segreto(VALORE)).unwrap(), GoogleRefresh).unwrap();
            assert_eq!(dpapi::decifra(&buono, GoogleRefresh).unwrap().byte(), VALORE);
            let mut rifiutati = 0;
            for i in 0..buono.len() {
                let mut rotto = buono.clone();
                rotto[i] ^= 1;
                match dpapi::decifra(&rotto, GoogleRefresh) {
                    Ok(s) => assert_eq!(s.byte(), VALORE, "byte {i}"),
                    Err(e) => {
                        assert_eq!(e, ErroreCassaforte::Rotta, "byte {i}");
                        rifiutati += 1;
                    }
                }
            }
            assert!(rifiutati > buono.len() / 2, "{rifiutati} su {}", buono.len());
            // Un cifrato valido il cui contenuto non è nel nostro formato (D1).
            let estraneo = dpapi::cifra(VALORE, GoogleRefresh).unwrap();
            assert_eq!(dpapi::decifra(&estraneo, GoogleRefresh).err(), Some(ErroreCassaforte::Rotta));
        }

        /// Entropia e formato del file sono fissati: cambiarli renderebbe illeggibili i segreti già
        /// salvati, e gli altri test (cifrano e decifrano con lo stesso codice) non lo vedrebbero.
        #[test]
        fn entropia_e_formato_fissi() {
            assert_eq!(dpapi::entropia(GoogleRefresh), b"isola/cassaforte/1/google.refresh");
            assert_eq!(dpapi::entropia(GoogleClient), b"isola/cassaforte/1/google.client");
            let (_dir, c, segreti) = cassaforte();
            c.salva(GoogleRefresh, &segreto(VALORE)).unwrap();
            let file = std::fs::read(segreti.join("google.refresh.bin")).unwrap();
            let sha = ring::digest::digest(&ring::digest::SHA256, &file[32..]);
            assert_eq!(&file[..32], sha.as_ref(), "SHA-256 del resto del file");
        }

        #[test]
        fn un_file_non_vale_per_un_altro_nome() {
            let (_dir, c, segreti) = cassaforte();
            c.salva(GoogleClient, &segreto(VALORE)).unwrap();
            std::fs::copy(segreti.join("google.client.bin"), segreti.join("google.refresh.bin")).unwrap();
            assert_eq!(c.leggi(GoogleRefresh).err(), Some(ErroreCassaforte::Rotta));
            assert_eq!(letto(&c, GoogleClient).as_deref(), Some(VALORE));
        }

        /// Il disco che non collabora è `Disco`, e il temporaneo non resta.
        #[test]
        fn errori_del_disco() {
            let (_dir, c, segreti) = cassaforte();
            std::fs::create_dir_all(segreti.join("google.refresh.bin")).unwrap();
            assert_eq!(c.salva(GoogleRefresh, &segreto(VALORE)), Err(ErroreCassaforte::Disco));
            assert_eq!(nomi(&segreti), ["google.refresh.bin"], "nessun .tmp");
            assert_eq!(c.leggi(GoogleRefresh).err(), Some(ErroreCassaforte::Disco));
            assert_eq!(c.cancella(GoogleRefresh), Err(ErroreCassaforte::Disco));
        }
    }
}
