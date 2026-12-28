//! I file di un rilascio firmato su disco, verificati mentre arrivano (spec §5.5, punto 2).
//!
//! Ogni file si scrive a pezzi in `<nome>.parte` e prende il suo nome solo con la dimensione e lo
//! SHA-256 del manifest. Manifest e firma si salvano per ultimi: se ci sono, la cartella è
//! completa.

use crate::client::{Client, Corpo, ErroreAggiornamento, ErroreRete};
use crate::impronta::{impronta, impronta_file, Interrotta};
use crate::manifest::{FileManifest, Firmato};
use crate::versione::{FILE, FIRMA, MANIFEST};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Lo spazio che deve restare oltre ai file.
const MARGINE: u64 = 32 << 20;

/// Scarica i tre eseguibili di `m` in `in_cartella`, la cartella di quella versione, e poi salva
/// manifest e firma. Un file già lì con l'impronta giusta non si riscarica.
///
/// `NonValido` vuole dire che il contenuto non è quello firmato, e svuota la cartella. Con ogni altro
/// errore i file già buoni restano, per riprendere da lì.
///
/// `spazio_libero` dà i byte liberi dove sta la cartella, che a quel punto esiste; `None` se non si
/// sa, e allora si prova lo stesso. Si chiede solo se manca almeno un file.
pub fn scarica(
    c: &Client,
    m: &Firmato,
    in_cartella: &Path,
    spazio_libero: &dyn Fn(&Path) -> Option<u64>,
) -> Result<(), ErroreAggiornamento> {
    std::fs::create_dir_all(in_cartella).map_err(|_| ErroreAggiornamento::Disco)?;
    let giusto = |f: &&FileManifest| impronta_file(&in_cartella.join(&f.nome), f.dimensione) == Ok(f.sha256);
    let mancanti: Vec<&FileManifest> = m.manifest().file.iter().filter(|f| !giusto(f)).collect();
    if !mancanti.is_empty() {
        // Prima di tutto il resto: una cartella incompleta non ha mai manifest e firma.
        for nome in [MANIFEST, FIRMA].into_iter().chain(mancanti.iter().map(|f| f.nome.as_str())) {
            togli(&in_cartella.join(nome))?;
        }
        // I resti di un giro interrotto: occupano lo spazio che si sta per misurare.
        for nome in FILE.into_iter().chain([MANIFEST, FIRMA]) {
            let _ = std::fs::remove_file(parte(in_cartella, nome));
        }
        let serve = mancanti.iter().map(|f| f.dimensione).sum::<u64>() + MARGINE;
        if spazio_libero(in_cartella).is_some_and(|liberi| liberi < serve) {
            let _ = std::fs::remove_dir(in_cartella); // riesce solo se è vuota
            return Err(ErroreAggiornamento::Spazio);
        }
    }
    let esito = completa(c, m, &mancanti, in_cartella);
    if esito == Err(ErroreAggiornamento::NonValido) {
        svuota(in_cartella);
    }
    esito
}

fn completa(c: &Client, m: &Firmato, mancanti: &[&FileManifest], cartella: &Path) -> Result<(), ErroreAggiornamento> {
    let entro = c.entro_lungo();
    let versione = m.manifest().versione;
    for file in mancanti {
        uno(c.eseguibile(versione, &file.nome, entro)?, file, cartella)?;
    }
    salva(cartella, MANIFEST, |f| scrivi(f, m.byte()))?;
    salva(cartella, FIRMA, |f| scrivi(f, m.firma().as_bytes()))
}

impl Client {
    /// Lo zip del rilascio, verificato come gli eseguibili. Serve solo a `isola-firma`: isola non lo
    /// scarica mai. Il resto della cartella, che deve esistere, non si tocca.
    pub fn scarica_zip(&self, m: &Firmato, in_cartella: &Path) -> Result<(), ErroreAggiornamento> {
        let m = m.manifest();
        uno(self.zip(m.versione, self.entro_lungo())?, &m.zip, in_cartella)
    }
}

/// Mette accanto agli eseguibili installati manifest e firma del loro rilascio (spec §5.5, 8), se le
/// impronte tornano. `NonValido`: i file installati non sono quelli di `m`, e non si scrive niente.
pub fn completa_propria(app: &Path, m: &Firmato) -> Result<(), ErroreAggiornamento> {
    crate::scambio::verifica_file(app, m)?;
    salva(app, MANIFEST, |f| scrivi(f, m.byte()))?;
    salva(app, FIRMA, |f| scrivi(f, m.firma().as_bytes()))
}

/// Un file solo: prende il suo nome soltanto se dimensione e impronta sono quelle del manifest.
fn uno(corpo: Corpo, atteso: &FileManifest, cartella: &Path) -> Result<(), ErroreAggiornamento> {
    if corpo.dichiarata().is_some_and(|n| n != atteso.dimensione) {
        return Err(ErroreAggiornamento::NonValido);
    }
    salva(cartella, &atteso.nome, |file| {
        match impronta(corpo, atteso.dimensione, |pezzo| scrivi(file, pezzo)) {
            Ok(sua) if sua == atteso.sha256 => Ok(()),
            Ok(_) | Err(Interrotta::Dimensione) => Err(ErroreAggiornamento::NonValido),
            Err(Interrotta::Lettura) => Err(ErroreAggiornamento::Rete(ErroreRete::Rete)),
            Err(Interrotta::Pezzo(e)) => Err(e),
        }
    })
}

/// Scrive `<nome>.parte`, lo porta sul disco e solo allora lo rinomina in `<nome>`. Se qualcosa non
/// riesce il file a metà si cancella.
fn salva(
    cartella: &Path,
    nome: &str,
    riempi: impl FnOnce(&mut File) -> Result<(), ErroreAggiornamento>,
) -> Result<(), ErroreAggiornamento> {
    let disco = |_| ErroreAggiornamento::Disco;
    let parte = parte(cartella, nome);
    let _ = std::fs::remove_file(&parte); // il resto di un giro interrotto
    let mut file = File::create_new(&parte).map_err(disco)?;
    let esito = riempi(&mut file).and_then(|()| file.sync_all().map_err(disco));
    drop(file); // si rinomina, o si cancella, un file già chiuso
    let esito = esito.and_then(|()| std::fs::rename(&parte, cartella.join(nome)).map_err(disco));
    if esito.is_err() {
        let _ = std::fs::remove_file(&parte);
    }
    esito
}

fn scrivi(file: &mut File, byte: &[u8]) -> Result<(), ErroreAggiornamento> {
    file.write_all(byte).map_err(|_| ErroreAggiornamento::Disco)
}

/// I byte che questo utente può ancora scrivere sul disco dove sta la cartella `p`, che deve
/// esistere; `None` se non si sa. È quello da passare a `scarica`.
#[cfg(windows)]
pub fn spazio_libero(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let largo: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut liberi = 0;
    // SAFETY: percorso terminato da zero, un solo puntatore valido; gli altri due possono mancare.
    let riuscita = unsafe { GetDiskFreeSpaceExW(largo.as_ptr(), &mut liberi, std::ptr::null_mut(), std::ptr::null_mut()) } != 0;
    riuscita.then_some(liberi)
}

#[cfg(not(windows))]
pub fn spazio_libero(_p: &Path) -> Option<u64> {
    None
}

/// Toglie un file; se non c'è va già bene.
fn togli(p: &Path) -> Result<(), ErroreAggiornamento> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ErroreAggiornamento::Disco),
        _ => Ok(()),
    }
}

fn parte(cartella: &Path, nome: &str) -> PathBuf {
    cartella.join(format!("{nome}.parte"))
}

/// Toglie i file di un rilascio e poi la cartella. Per nome, non tutto quello che c'è: se dentro
/// resta un file di altri, resta anche la cartella.
pub(crate) fn svuota(cartella: &Path) {
    for nome in FILE.into_iter().chain([MANIFEST, FIRMA]) {
        let _ = std::fs::remove_file(cartella.join(nome));
        let _ = std::fs::remove_file(parte(cartella, nome));
    }
    let _ = std::fs::remove_dir(cartella);
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::client::Limiti;
    use crate::manifest::verifica;
    use crate::prova::{firma, pubblica, Rilascio, SEME};
    use crate::server_finto::{Andatura, Risposta, ServerFinto};
    use crate::versione::nome_zip;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn firmato(r: &Rilascio) -> Firmato {
        verifica(&r.manifest, std::str::from_utf8(&r.firma).unwrap(), &[pubblica(&SEME)]).unwrap()
    }

    fn cliente(s: &ServerFinto) -> Client {
        Client::di_prova(&s.base(), Limiti { breve: Duration::from_secs(10), lungo: Duration::from_secs(10) })
    }

    fn tanto(_: &Path) -> Option<u64> {
        Some(u64::MAX)
    }

    /// I nomi nella cartella, in ordine.
    fn dentro(cartella: &Path) -> Vec<String> {
        let mut nomi: Vec<String> = std::fs::read_dir(cartella).unwrap().map(|v| v.unwrap().file_name().into_string().unwrap()).collect();
        nomi.sort();
        nomi
    }

    /// Un server che dà il rilascio, tranne `nome`, a cui risponde `guasta`.
    fn guasto(r: &Rilascio, nome: &'static str, guasta: impl Fn(&Rilascio) -> Risposta + Send + Sync + 'static) -> ServerFinto {
        let r = r.clone();
        ServerFinto::avvia(move |q| if q.bersaglio == r.percorso(nome) { guasta(&r) } else { r.risposta(&q.bersaglio) })
    }

    /// Come fa GitHub: ogni file rinvia a un altro host. Lì non arrivano le intestazioni dell'API.
    #[test]
    fn scarica_tre_file() {
        let r = Rilascio::nuovo("3.1.0");
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| match q.bersaglio.strip_prefix("/deposito").and_then(|b| b.strip_suffix("?sig=a%2Fb")) {
            Some(percorso) => dato.risposta(percorso),
            None => Risposta::rinvio(&format!("https://release-assets.githubusercontent.com/deposito{}?sig=a%2Fb", q.bersaglio)),
        });
        let base = tempfile::tempdir().unwrap();
        // La cartella della versione non c'è ancora, e nemmeno quella sopra.
        let cartella = base.path().join(".aggiornamento").join("3.1.0");
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &cartella, &tanto), Ok(()));
        for (nome, byte) in FILE.iter().zip(&r.file) {
            assert_eq!(&std::fs::read(cartella.join(nome)).unwrap(), byte, "{nome}");
        }
        assert_eq!(dentro(&cartella), ["assistente.exe", "isola-hook.exe", "isola-manifest.json", "isola-manifest.json.sig", "itsyhome-gestione.exe"]);
        // Manifest e firma sul disco si verificano da soli, come farà lo scambio.
        let byte = std::fs::read(cartella.join(MANIFEST)).unwrap();
        let firma = std::fs::read_to_string(cartella.join(FIRMA)).unwrap();
        assert_eq!(byte, r.manifest);
        assert!(verifica(&byte, &firma, &[pubblica(&SEME)]).is_ok());
        let richieste = s.richieste();
        assert!(richieste.iter().all(|q| q.metodo == "GET" && q.intestazione("x-github-api-version").is_none() && q.intestazione("user-agent") == Some("isola")));
        let attesi: Vec<String> = FILE.iter().flat_map(|n| [r.percorso(n), format!("/deposito{}?sig=a%2Fb", r.percorso(n))]).collect();
        assert_eq!(s.bersagli(), attesi);
    }

    /// La versione installata a mano: solo gli eseguibili. Se sono quelli del rilascio la cartella poi
    /// si verifica da sola, come vuole il ritorno manuale; se no resta com'era.
    #[test]
    fn manifest_della_versione_installata() {
        let r = Rilascio::nuovo("3.0.0");
        let chiavi = [pubblica(&SEME)];
        let app = tempfile::tempdir().unwrap();
        let metti = |file: &[Vec<u8>; 3]| FILE.iter().zip(file).for_each(|(nome, byte)| std::fs::write(app.path().join(nome), byte).unwrap());
        let mut altri = r.file.clone();
        altri[1][7] ^= 1;
        metti(&altri);
        assert_eq!(completa_propria(app.path(), &firmato(&r)), Err(ErroreAggiornamento::NonValido));
        assert_eq!(dentro(app.path()).len(), 3, "niente manifest accanto a file diversi");
        metti(&r.file);
        assert_eq!(completa_propria(app.path(), &firmato(&r)), Ok(()));
        assert_eq!(crate::verifica_cartella(app.path(), &chiavi).unwrap().manifest().versione, r.versione);
        std::fs::remove_file(app.path().join(FILE[0])).unwrap();
        assert_eq!(completa_propria(app.path(), &firmato(&r)), Err(ErroreAggiornamento::NonValido), "manca un file");
    }

    #[test]
    fn un_byte_cambiato_scarta_il_file() {
        let r = Rilascio::nuovo("3.1.0");
        let s = guasto(&r, FILE[2], |r| {
            let mut byte = r.file[2].clone();
            byte[150_000] ^= 1;
            Risposta::ok(byte)
        });
        let base = tempfile::tempdir().unwrap();
        let cartella = base.path().join("3.1.0");
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &cartella, &tanto), Err(ErroreAggiornamento::NonValido));
        assert_eq!(s.bersagli().len(), 3, "i primi due erano buoni");
        assert!(!cartella.exists(), "la cartella della versione resta");
        assert!(base.path().exists());
    }

    /// Lo scarto toglie i soli file di un rilascio: mai quello che non ha scritto isola.
    #[test]
    fn lo_scarto_non_tocca_altri_file() {
        let r = Rilascio::nuovo("3.1.0");
        let s = guasto(&r, FILE[1], |_| Risposta::ok("altro"));
        let cartella = tempfile::tempdir().unwrap();
        for nome in ["mio.txt", MANIFEST, "isola-manifest.json.sig.parte", FILE[2]] {
            std::fs::write(cartella.path().join(nome), "x").unwrap();
        }
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella.path(), &tanto), Err(ErroreAggiornamento::NonValido));
        assert_eq!(dentro(cartella.path()), ["mio.txt"]);
    }

    #[test]
    fn piu_corto_e_piu_lungo() {
        let r = Rilascio::nuovo("3.1.0");
        for lungo in [r.file[1].len() - 1, r.file[1].len() + 1, 0] {
            for dichiarata in [true, false] {
                let s = guasto(&r, FILE[1], move |r| {
                    let mut byte = r.file[1].clone();
                    byte.resize(lungo, 0);
                    Risposta { lunghezza: dichiarata.then_some(lungo as u64), ..Risposta::ok(byte) }
                });
                let base = tempfile::tempdir().unwrap();
                let cartella = base.path().join("3.1.0");
                assert_eq!(scarica(&cliente(&s), &firmato(&r), &cartella, &tanto), Err(ErroreAggiornamento::NonValido), "{lungo} {dichiarata}");
                assert!(!cartella.exists());
            }
        }
    }

    /// Firmato male da noi: impronta giusta, dimensione no. Vale la dimensione, come per lo scambio.
    #[test]
    fn dimensione_e_impronta_insieme() {
        let mut r = Rilascio::nuovo("3.1.0");
        let testo = String::from_utf8(r.manifest.clone()).unwrap();
        r.manifest = testo.replacen("\"dimensione\":5000,", "\"dimensione\":5001,", 1).into_bytes();
        assert_ne!(r.manifest, testo.into_bytes());
        r.firma = firma(&SEME, &r.manifest).into_bytes();
        let s = guasto(&r, FILE[1], |r| Risposta { lunghezza: None, ..Risposta::ok(r.file[1].clone()) });
        let base = tempfile::tempdir().unwrap();
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &base.path().join("v"), &tanto), Err(ErroreAggiornamento::NonValido));
        assert_eq!(s.bersagli().len(), 2);
    }

    /// Un file che non finisce mai si ferma alla sua dimensione; uno che si dichiara smisurato non si
    /// comincia nemmeno. Senza i due controlli sarebbe `Rete`: la scadenza, o la connessione caduta.
    #[test]
    fn tetti_di_dimensione_dei_file() {
        let r = Rilascio::nuovo("3.1.0");
        let prove: [fn(&Rilascio) -> Risposta; 2] =
            [|_| Risposta::senza_fine(), |_| Risposta { lunghezza: Some(1 << 40), ..Risposta::ok("") }];
        for prova in prove {
            let s = guasto(&r, FILE[0], prova);
            let base = tempfile::tempdir().unwrap();
            let c = Client::di_prova(&s.base(), Limiti { breve: Duration::from_secs(3), lungo: Duration::from_secs(3) });
            assert_eq!(scarica(&c, &firmato(&r), &base.path().join("v"), &tanto), Err(ErroreAggiornamento::NonValido));
        }
    }

    #[test]
    fn server_lento_scade_sui_file() {
        let r = Rilascio::nuovo("3.1.0");
        let scadenza = |s: &ServerFinto, millis| {
            Client::di_prova(&s.base(), Limiti { breve: Duration::from_secs(10), lungo: Duration::from_millis(millis) })
        };
        let rete = Err(ErroreAggiornamento::Rete(ErroreRete::Rete));
        // A goccia: 5.000 byte in più di 50 s.
        let s = guasto(&r, FILE[1], |r| Risposta { andatura: Andatura::Goccia(Duration::from_millis(10)), ..Risposta::ok(r.file[1].clone()) });
        let base = tempfile::tempdir().unwrap();
        let inizio = Instant::now();
        assert_eq!(scarica(&scadenza(&s, 500), &firmato(&r), base.path(), &tanto), rete);
        assert!(inizio.elapsed() < Duration::from_secs(5), "{:?}", inizio.elapsed());
        assert_eq!(dentro(base.path()), ["isola-hook.exe"], "il file intero resta, quello a metà no");
        // La scadenza è una per i tre file: ognuno da solo ci starebbe.
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| Risposta { attesa: Duration::from_millis(400), ..dato.risposta(&q.bersaglio) });
        let base = tempfile::tempdir().unwrap();
        assert_eq!(scarica(&scadenza(&s, 1_000), &firmato(&r), base.path(), &tanto), rete);
    }

    #[test]
    fn spazio_insufficiente() {
        let r = Rilascio::nuovo("3.1.0");
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| dato.risposta(&q.bersaglio));
        let base = tempfile::tempdir().unwrap();
        let cartella = base.path().join("v");
        // 10 + 5.000 + 200.000 byte, più 32 MB.
        let serve = 205_010 + 33_554_432;
        let chiesta = Mutex::new(Vec::new());
        let poco = |p: &Path| {
            chiesta.lock().unwrap().push((p.to_owned(), p.is_dir()));
            Some(serve - 1)
        };
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &cartella, &poco), Err(ErroreAggiornamento::Spazio));
        assert!(s.richieste().is_empty(), "nessuna richiesta parte");
        // Windows misura lo spazio di una cartella che esiste.
        assert_eq!(*chiesta.lock().unwrap(), [(cartella.clone(), true)]);
        assert!(!cartella.exists(), "la cartella vuota resta");
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &cartella, &|_| Some(serve)), Ok(()));
        // Spazio sconosciuto: si prova, e un disco pieno darà `Disco`.
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &base.path().join("w"), &|_| None), Ok(()));
    }

    /// I resti di un giro interrotto dal PC spento occupano lo spazio che si sta per misurare: a quel
    /// punto non ci sono già più, nemmeno quello di un file che intanto è diventato buono.
    #[test]
    fn i_resti_si_tolgono_prima_di_misurare_lo_spazio() {
        let r = Rilascio::nuovo("3.1.0");
        let s = ServerFinto::avvia(|_| Risposta::nuova(404, ""));
        let cartella = tempfile::tempdir().unwrap();
        std::fs::write(cartella.path().join(FILE[0]), &r.file[0]).unwrap();
        for nome in FILE.into_iter().chain([MANIFEST, FIRMA]) {
            std::fs::write(parte(cartella.path(), nome), "x").unwrap();
        }
        let visti = Mutex::new(None);
        let poco = |p: &Path| {
            *visti.lock().unwrap() = Some(dentro(p));
            Some(0)
        };
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella.path(), &poco), Err(ErroreAggiornamento::Spazio));
        assert_eq!(visti.lock().unwrap().as_deref(), Some(&[FILE[0].to_owned()][..]));
    }

    /// Un file sbagliato che non si lascia togliere ferma lo scaricamento prima di ogni richiesta. Al
    /// suo posto c'è una cartella, che nessun sistema toglie come un file.
    #[test]
    fn file_che_non_si_toglie() {
        let r = Rilascio::nuovo("3.1.0");
        let s = ServerFinto::avvia(|_| Risposta::nuova(404, ""));
        for nome in [MANIFEST, FILE[1]] {
            let cartella = tempfile::tempdir().unwrap();
            std::fs::create_dir(cartella.path().join(nome)).unwrap();
            assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella.path(), &tanto), Err(ErroreAggiornamento::Disco), "{nome}");
            assert!(s.richieste().is_empty(), "{nome}");
        }
    }

    /// Riprendendo si conta solo quello che manca; se non manca niente lo spazio non si guarda.
    #[test]
    fn spazio_dei_soli_file_mancanti() {
        let r = Rilascio::nuovo("3.1.0");
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| dato.risposta(&q.bersaglio));
        let base = tempfile::tempdir().unwrap();
        let cartella = base.path();
        std::fs::write(cartella.join(FILE[2]), &r.file[2]).unwrap();
        let serve = 10 + 5_000 + 33_554_432;
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella, &|_| Some(serve - 1)), Err(ErroreAggiornamento::Spazio));
        assert_eq!(dentro(cartella), ["assistente.exe"], "il file buono resta");
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella, &|_| Some(serve)), Ok(()));
        s.bersagli();
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella, &|_| Some(0)), Ok(()));
        assert!(s.bersagli().is_empty());
    }

    /// Manifest e firma nella cartella vogliono dire che è completa: se un file va riscaricato si
    /// tolgono prima, col file sbagliato, e una rete che cade non li lascia lì.
    #[test]
    fn cartella_incompleta_senza_manifest() {
        let r = Rilascio::nuovo("3.1.0");
        let cartella = tempfile::tempdir().unwrap();
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| dato.risposta(&q.bersaglio));
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella.path(), &tanto), Ok(()));
        std::fs::write(cartella.path().join(FILE[1]), "rovinato").unwrap();
        let cade = guasto(&r, FILE[1], |_| Risposta { lunghezza: Some(5_000), ..Risposta::ok("") });
        assert_eq!(scarica(&cliente(&cade), &firmato(&r), cartella.path(), &tanto), Err(ErroreAggiornamento::Rete(ErroreRete::Rete)));
        assert_eq!(dentro(cartella.path()), ["assistente.exe", "isola-hook.exe"]);
        assert_eq!(scarica(&cliente(&s), &firmato(&r), cartella.path(), &tanto), Ok(()));
        assert_eq!(dentro(cartella.path()).len(), 5);
    }

    #[test]
    fn cartella_non_creabile() {
        let r = Rilascio::nuovo("3.1.0");
        let s = ServerFinto::avvia(|_| Risposta::nuova(404, ""));
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(scarica(&cliente(&s), &firmato(&r), &file.join("v"), &tanto), Err(ErroreAggiornamento::Disco));
        assert!(s.richieste().is_empty());
    }

    /// Una connessione caduta a metà non è un file falso: i file buoni restano e si riprende da lì.
    #[test]
    fn riprende_senza_riscaricare() {
        let r = Rilascio::nuovo("3.1.0");
        let cade = Arc::new(Mutex::new(true));
        let (dato, c) = (r.clone(), cade.clone());
        let s = ServerFinto::avvia(move |q| {
            let mut risposta = dato.risposta(&q.bersaglio);
            if q.bersaglio == dato.percorso(FILE[1]) && *c.lock().unwrap() {
                risposta.corpo.truncate(2_000);
            }
            risposta
        });
        let base = tempfile::tempdir().unwrap();
        let cartella = base.path();
        // Un resto di un giro interrotto dal PC spento.
        std::fs::write(cartella.join("isola-hook.exe.parte"), vec![0; 50_000]).unwrap();
        let giro = || scarica(&cliente(&s), &firmato(&r), cartella, &tanto);
        assert_eq!(giro(), Err(ErroreAggiornamento::Rete(ErroreRete::Rete)));
        assert_eq!(dentro(cartella), ["isola-hook.exe"]);
        assert_eq!(s.bersagli(), [r.percorso(FILE[0]), r.percorso(FILE[1])]);
        *cade.lock().unwrap() = false;
        assert_eq!(giro(), Ok(()));
        assert_eq!(s.bersagli(), [r.percorso(FILE[1]), r.percorso(FILE[2])]);
        assert_eq!(giro(), Ok(()));
        assert!(s.bersagli().is_empty(), "tutto già lì");
        // Stessa dimensione, contenuto diverso: si riscarica solo quello.
        std::fs::write(cartella.join(FILE[0]), [2; 10]).unwrap();
        assert_eq!(giro(), Ok(()));
        assert_eq!(s.bersagli(), [r.percorso(FILE[0])]);
        assert_eq!(std::fs::read(cartella.join(FILE[0])).unwrap(), r.file[0]);
    }

    #[test]
    fn errori_del_servizio_sui_file() {
        let r = Rilascio::nuovo("3.1.0");
        for (codice, atteso) in [(429, ErroreRete::TroppeRichieste), (404, ErroreRete::Servizio(404)), (206, ErroreRete::Servizio(206))] {
            let s = guasto(&r, FILE[1], move |_| Risposta::nuova(codice, ""));
            let base = tempfile::tempdir().unwrap();
            assert_eq!(scarica(&cliente(&s), &firmato(&r), base.path(), &tanto), Err(ErroreAggiornamento::Rete(atteso)));
            assert_eq!(dentro(base.path()), ["isola-hook.exe"]);
        }
    }

    #[test]
    fn zip_verificato() {
        let r = Rilascio::nuovo("3.1.0");
        let nome = nome_zip(r.versione);
        let dato = r.clone();
        let s = ServerFinto::avvia(move |q| dato.risposta(&q.bersaglio));
        let base = tempfile::tempdir().unwrap();
        assert_eq!(cliente(&s).scarica_zip(&firmato(&r), base.path()), Ok(()));
        assert_eq!(std::fs::read(base.path().join(&nome)).unwrap(), r.zip);
        assert_eq!(s.bersagli(), [r.percorso(&nome)]);
        // Uno falso si scarta senza toccare il resto della cartella, che è di chi chiama.
        let mut falso = r.clone();
        falso.zip[0] ^= 1;
        let s = ServerFinto::avvia(move |q| falso.risposta(&q.bersaglio));
        let base = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join(FILE[0]), "x").unwrap();
        assert_eq!(cliente(&s).scarica_zip(&firmato(&r), base.path()), Err(ErroreAggiornamento::NonValido));
        assert_eq!(dentro(base.path()), [FILE[0]]);
    }

    #[cfg(windows)]
    #[test]
    fn spazio_libero_vero() {
        use std::os::windows::ffi::OsStrExt;
        let base = tempfile::tempdir().unwrap();
        let liberi = spazio_libero(base.path()).unwrap();
        // Libero, non quello del disco intero: qualcosa di occupato c'è sempre.
        let largo: Vec<u16> = base.path().as_os_str().encode_wide().chain([0]).collect();
        let mut intero = 0;
        // SAFETY: percorso terminato da zero e un solo u64 valido; gli altri due puntatori possono mancare.
        unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(largo.as_ptr(), std::ptr::null_mut(), &mut intero, std::ptr::null_mut()) };
        assert!(0 < liberi && liberi < intero, "{liberi} di {intero}");
        assert_eq!(spazio_libero(&base.path().join("manca")), None);
    }
}
