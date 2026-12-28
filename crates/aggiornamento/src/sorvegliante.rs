//! Il sorvegliante (spec §5.5, punti 4e e 4f): scambia i file, avvia la versione nuova e aspetta che
//! dica di essere sana. Se non lo fa la ferma e rimette quella di prima.
//!
//! Isola nuova lo dice accendendo un evento con nome, che il sorvegliante crea prima di toccare i
//! file. Che Windows lasci rinominare l'eseguibile di un processo vivo, quello del sorvegliante
//! compreso, non è scritto in nessuna pagina ufficiale trovata: lo dimostra la prova
//! `rinomina_mentre_gira`.
//!
//! Fuori da Windows l'evento non si può creare, quindi `installa` non tocca nulla.

use crate::scambio::{conferma, scambia, torna_indietro, EsitoInstalla, ErroreScambio, Installazione};
use crate::versione::FILE;
use std::io;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// L'argomento con cui parte la versione nuova.
const ARGOMENTO: &str = "--dopo-aggiornamento";

/// Verifica di nuovo i file pronti, li scambia, avvia la versione nuova e aspetta il suo esito. Dopo
/// `TornatoIndietro` e `NonFatto` riavviare isola spetta a chi chiama.
pub fn installa(i: &Installazione) -> EsitoInstalla {
    let Ok(evento) = EventoSano::crea(i.evento) else {
        return EsitoInstalla::NonFatto(ErroreScambio::Sorvegliante);
    };
    if let Err(e) = scambia(i) {
        return EsitoInstalla::NonFatto(e);
    }
    if parte(i, &evento) {
        conferma(i.dati);
        EsitoInstalla::Sano
    } else {
        torna_indietro(i)
    }
}

/// Vero se la versione nuova ha detto di essere sana. Altrimenti al ritorno non gira più.
fn parte(i: &Installazione, evento: &EventoSano) -> bool {
    let avviata = Command::new(i.cartelle.app().join(FILE[2]))
        .arg(ARGOMENTO)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut nuova) = avviata else { return false };
    if evento.prima_del_processo(&nuova, i.limite) {
        return true;
    }
    // Con la sua maniglia, mai per nome. Se è già uscita non c'è niente da fermare.
    if nuova.kill().is_ok() {
        let _ = nuova.wait();
    }
    false
}

/// L'evento con cui la versione nuova dice di essere sana.
pub struct EventoSano {
    #[cfg(windows)]
    maniglia: isize,
}

#[cfg(windows)]
impl EventoSano {
    /// Lo crea, spento. Uno con lo stesso nome che c'è già è un errore: potrebbe essere acceso, o di
    /// un altro sorvegliante.
    pub fn crea(nome: &str) -> io::Result<EventoSano> {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateEventW;
        let largo = largo(nome);
        // SAFETY: nome terminato da zero; ripristino manuale (acceso resta acceso), spento.
        let maniglia = unsafe { CreateEventW(std::ptr::null(), 1, 0, largo.as_ptr()) };
        // SAFETY: letto subito dopo, nessun'altra chiamata in mezzo.
        let errore = unsafe { GetLastError() };
        if maniglia == 0 {
            return Err(io::Error::from_raw_os_error(errore as i32));
        }
        // Da qui la maniglia si chiude comunque, col `Drop`.
        let evento = EventoSano { maniglia };
        if errore == ERROR_ALREADY_EXISTS {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(evento)
    }

    /// Lo accende; falso se nessuno lo aspetta.
    pub fn segnala(nome: &str) -> bool {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        let largo = largo(nome);
        // SAFETY: nome terminato da zero; la maniglia aperta è nostra e si chiude una volta.
        unsafe {
            let evento = OpenEventW(EVENT_MODIFY_STATE, 0, largo.as_ptr());
            if evento == 0 {
                return false;
            }
            let acceso = SetEvent(evento) != 0;
            CloseHandle(evento);
            acceso
        }
    }

    /// Aspetta che si accenda, che `figlio` esca o che passi `limite`; vero solo nel primo caso.
    fn prima_del_processo(&self, figlio: &Child, limite: Duration) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForMultipleObjects;
        // L'evento per primo: se tutti e due sono pronti Windows dà l'indice più basso, e chi ha
        // detto di essere sano e poi è uscito resta sano (D10).
        let maniglie = [self.maniglia, figlio.as_raw_handle() as isize];
        // `u32::MAX` vorrebbe dire senza limite.
        let millis = u32::try_from(limite.as_millis()).unwrap_or(u32::MAX).min(u32::MAX - 1);
        // SAFETY: due maniglie valide per tutta l'attesa: `self` e `figlio` sono in prestito.
        unsafe { WaitForMultipleObjects(2, maniglie.as_ptr(), 0, millis) == WAIT_OBJECT_0 }
    }
}

#[cfg(windows)]
impl Drop for EventoSano {
    fn drop(&mut self) {
        // SAFETY: maniglia nostra, valida, chiusa solo qui.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.maniglia) };
    }
}

#[cfg(windows)]
fn largo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(not(windows))]
impl EventoSano {
    pub fn crea(_nome: &str) -> io::Result<EventoSano> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn segnala(_nome: &str) -> bool {
        false
    }

    fn prima_del_processo(&self, _figlio: &Child, _limite: Duration) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
mod test {
    use super::*;
    use crate::scambio::banco::{dentro, di, vuota, Banco};
    use crate::scambio::{scambia, RinominaVera};
    use crate::stato::Stato;
    use crate::versione::FILE;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Instant;

    /// Quanto si aspetta ciò che deve arrivare: il primo avvio di un eseguibile nuovo può essere lento.
    const LARGO: Duration = Duration::from_secs(20);

    /// Le prove che avviano o sostituiscono eseguibili girano solo su GitHub Actions, che imposta
    /// `CI`: su un PC con un antivirus che guarda i comportamenti possono sembrare un attacco (è
    /// successo il 27/12/2026). `None` = saltata. Scrive su stderr senza passare da `eprintln!`, che
    /// `cargo test` nasconde quando la prova riesce: nel log si deve vedere che cosa è girato.
    fn solo_su_github() -> Option<()> {
        let gira = std::env::var_os("CI").is_some();
        let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (avvia e sostituisce eseguibili)" };
        // In una scrittura sola e su una riga sua: le altre prove scrivono insieme.
        let riga = format!("\n{che_cosa}: {}\n", std::thread::current().name().unwrap_or_default());
        let _ = io::stderr().write_all(riga.as_bytes());
        gira.then_some(())
    }

    /// L'esempio `nuovo_finto`, trovato come `aiutante_prova` in `claude-hook`: `cargo test
    /// --workspace` lo compila, `--lib` da solo no. Se la prova deve girare e lui manca, fallisce.
    fn nuovo_finto() -> Option<Vec<u8>> {
        solo_su_github()?;
        let test = std::env::current_exe().unwrap();
        let trovato = test.ancestors().map(|d| d.join("examples").join("nuovo_finto.exe")).find(|p| p.exists());
        Some(std::fs::read(trovato.expect("examples/nuovo_finto.exe non compilato")).unwrap())
    }

    fn evento_unico() -> String {
        static N: AtomicU32 = AtomicU32::new(0);
        let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        format!(r"Local\isola-sano-test-{}-{}-{ora}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
    }

    /// Windows non apre in scrittura l'eseguibile di un processo vivo (errore 32).
    fn in_esecuzione(exe: &Path) -> bool {
        std::fs::OpenOptions::new().write(true).open(exe).is_err_and(|e| e.raw_os_error() == Some(32))
    }

    /// Aspetta al più 10 secondi: chi controlla i file (un antivirus) può tenerli per un attimo. Il
    /// finto vive più a lungo, quindi uno rimasto vivo si vede lo stesso.
    fn entro_poco(vero: impl Fn() -> bool) -> bool {
        let inizio = Instant::now();
        while !vero() {
            if inizio.elapsed() > Duration::from_secs(10) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Un banco la cui versione nuova è `nuovo_finto`, coi tre nomi. Alla fine, anche se la prova
    /// fallisce, dice basta al processo finto e aspetta che sia finito davvero.
    struct Prova {
        b: Banco,
    }

    impl Prova {
        fn nuova(comportamento: &str) -> Option<Prova> {
            let exe = nuovo_finto()?;
            // Un byte in coda non cambia che cosa fa un eseguibile, ma i tre file sono diversi.
            let nuovi = [1, 2, 3].map(|n| [exe.as_slice(), &[n]].concat());
            let mut b = Banco::con([vec![21; 30], vec![22; 4_000], vec![23; 90_000]], nuovi);
            b.evento = evento_unico();
            std::fs::write(b.cartelle.app().join("comportamento.txt"), comportamento.replace("EVENTO", &b.evento)).unwrap();
            Some(Prova { b })
        }

        fn argomenti(&self) -> String {
            std::fs::read_to_string(self.b.cartelle.app().join("argomenti.txt")).unwrap()
        }

        fn tornata_indietro(&self) {
            let b = &self.b;
            assert!(b.app() == b.vecchi(), "i file di prima");
            let scartati = b.cartelle.scartata();
            assert!(dentro(&scartati) == di(&b.nuovo), "i nuovi in .scartata");
            assert!(entro_poco(|| !in_esecuzione(&scartati.join(FILE[2]))), "la versione nuova gira ancora");
            let mut escluse = b.stato_prima().escluse;
            escluse.push(b.nuovo.versione);
            assert_eq!(b.stato(), Stato { pronta: None, escluse, ..b.stato_prima() });
        }
    }

    impl Drop for Prova {
        fn drop(&mut self) {
            let c = &self.b.cartelle;
            let _ = std::fs::write(c.app().join("basta.txt"), "");
            let posti = [c.app().to_owned(), c.scartata(), c.precedente(), c.pronta(self.b.nuovo.versione)];
            let inizio = Instant::now();
            // Da solo il finto finisce in 30 secondi.
            while posti.iter().any(|p| in_esecuzione(&p.join(FILE[2]))) && inizio.elapsed() < Duration::from_secs(35) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Un processo della prova: fermato con la sua maniglia comunque vada.
    struct Figlio(Child);

    impl Drop for Figlio {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn avvia(exe: &Path) -> Figlio {
        Figlio(Command::new(exe).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
    }

    #[test]
    fn nuovo_sano() {
        let Some(mut p) = Prova::nuova("sano\nEVENTO") else { return };
        p.b.limite = LARGO;
        let b = &p.b;
        assert_eq!(installa(&b.installazione(&RinominaVera)), EsitoInstalla::Sano);
        assert!(b.app() == di(&b.nuovo));
        assert!(b.precedente() == b.vecchi());
        assert_eq!(b.stato(), Stato { pronta: None, ..b.stato_prima() });
        assert_eq!(p.argomenti(), "--dopo-aggiornamento");
        assert!(in_esecuzione(&b.cartelle.app().join(FILE[2])), "la versione sana resta aperta");
    }

    #[test]
    fn nuovo_che_esce() {
        for codice in [1, 0] {
            let Some(mut p) = Prova::nuova(&format!("esce\n{codice}")) else { return };
            p.b.limite = LARGO;
            let inizio = Instant::now();
            assert_eq!(installa(&p.b.installazione(&RinominaVera)), EsitoInstalla::TornatoIndietro, "{codice}");
            assert!(inizio.elapsed() < LARGO, "{codice}: ha aspettato il limite invece dell'uscita");
            assert_eq!(p.argomenti(), "--dopo-aggiornamento");
            p.tornata_indietro();
        }
    }

    #[test]
    fn nuovo_muto() {
        let Some(p) = Prova::nuova("muto") else { return };
        let inizio = Instant::now();
        assert_eq!(installa(&p.b.installazione(&RinominaVera)), EsitoInstalla::TornatoIndietro);
        let durata = inizio.elapsed();
        assert!(p.b.limite <= durata && durata < LARGO, "{durata:?}");
        p.tornata_indietro();
    }

    #[test]
    fn nuovo_non_eseguibile() {
        if solo_su_github().is_none() {
            return;
        }
        let mut b = Banco::con([vec![21; 30], vec![22; 4_000], vec![23; 90_000]], [vec![1; 9], vec![2; 9], b"non sono un programma".to_vec()]);
        b.evento = evento_unico();
        b.limite = LARGO;
        let p = Prova { b };
        let inizio = Instant::now();
        assert_eq!(installa(&p.b.installazione(&RinominaVera)), EsitoInstalla::TornatoIndietro);
        assert!(inizio.elapsed() < LARGO);
        p.tornata_indietro();
    }

    /// L'unica dimostrazione che Windows lascia rinominare un eseguibile mentre gira (nessuna pagina
    /// ufficiale lo dice): è quello che fa isola con se stessa.
    #[test]
    fn rinomina_mentre_gira() {
        let Some(exe) = nuovo_finto() else { return };
        let vecchi = [4, 5, 6].map(|n| [exe.as_slice(), &[n]].concat());
        let p = Prova { b: Banco::con(vecchi, [vec![1; 9], vec![2; 9], vec![3; 9]]) };
        let b = &p.b;
        std::fs::write(b.cartelle.app().join("comportamento.txt"), "muto").unwrap();
        // Tutti e tre girano, come isola, la gestione e un aiutante in attesa.
        let mut vivi = FILE.map(|nome| avvia(&b.cartelle.app().join(nome)));
        assert_eq!(scambia(&b.installazione(&RinominaVera)), Ok(()));
        assert!(b.app() == di(&b.nuovo));
        let precedente: PathBuf = b.cartelle.precedente();
        for (nome, vivo) in FILE.iter().zip(&mut vivi) {
            assert!(vivo.0.try_wait().unwrap().is_none(), "{nome} non gira più: la prova non dimostra niente");
            assert!(in_esecuzione(&precedente.join(nome)), "{nome}");
        }
        assert!(b.precedente() == b.vecchi());
    }

    /// Come `rinomina_mentre_gira`, al contrario: D12, un aiutante che gira ancora da `.precedente`.
    #[test]
    fn precedente_che_gira_va_in_scartata() {
        let Some(exe) = nuovo_finto() else { return };
        let p = Prova { b: Banco::nuovo() };
        let c = &p.b.cartelle;
        let fermo = c.precedente();
        std::fs::create_dir_all(&fermo).unwrap();
        std::fs::write(fermo.join(FILE[0]), exe).unwrap();
        std::fs::write(fermo.join("comportamento.txt"), "muto").unwrap();
        let vivo = avvia(&fermo.join(FILE[0]));
        assert_eq!(scambia(&p.b.installazione(&RinominaVera)), Ok(()));
        assert_eq!(c.precedente(), fermo, "il posto di sempre si è liberato");
        assert!(p.b.precedente() == p.b.vecchi());
        assert!(in_esecuzione(&c.scartata().join(FILE[0])));
        crate::scambio::pulisci(c, None);
        assert!(c.scartata().join(FILE[0]).exists(), "in uso: si riprova al prossimo avvio");
        drop(vivo);
        assert!(entro_poco(|| {
            crate::scambio::pulisci(c, None);
            !c.scartata().exists()
        }));
    }

    /// D10: chi ha detto di essere sano e poi è uscito resta sano, anche se le due cose si vedono
    /// insieme.
    #[test]
    fn sano_e_poi_uscito_vale_sano() {
        let Some(p) = Prova::nuova("esce\n0") else { return };
        let app = p.b.cartelle.app();
        std::fs::write(app.join(FILE[2]), nuovo_finto().unwrap()).unwrap();
        let mut finito = avvia(&app.join(FILE[2]));
        finito.0.wait().unwrap();
        let evento = EventoSano::crea(&p.b.evento).unwrap();
        assert!(!evento.prima_del_processo(&finito.0, LARGO), "uscito senza dire nulla");
        assert!(EventoSano::segnala(&p.b.evento));
        assert!(evento.prima_del_processo(&finito.0, LARGO));
    }

    /// Un evento che c'è già potrebbe essere già acceso, o di un altro sorvegliante: non si scambia.
    #[test]
    fn evento_solo_se_nostro() {
        let nome = evento_unico();
        assert!(!EventoSano::segnala(&nome), "non c'è nessuno");
        let evento = EventoSano::crea(&nome).unwrap();
        assert!(EventoSano::crea(&nome).is_err());
        assert!(EventoSano::segnala(&nome));
        let mut b = Banco::nuovo();
        b.evento = nome.clone();
        assert_eq!(installa(&b.installazione(&RinominaVera)), EsitoInstalla::NonFatto(ErroreScambio::Sorvegliante));
        assert!(b.app() == b.vecchi() && b.precedente() == vuota());
        drop(evento);
        assert!(!EventoSano::segnala(&nome));
        assert!(EventoSano::crea(&nome).is_ok());
    }
}
