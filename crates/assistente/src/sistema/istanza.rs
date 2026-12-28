//! Istanza unica. Su Windows un evento con nome fa da segno e da campanello insieme: il primo
//! avvio lo crea e un thread lo aspetta (bloccato, nessun costo); un secondo avvio lo trova già
//! creato, lo suona ed esce subito. Il primo, sentito il campanello, apre il pannello (come la
//! scorciatoia: rimette anche la pillola). Costa due handle e un thread fermo, quindi vale la pena
//! rispetto al solo «esce»: chi rilancia l'app dal menu Start la vede rispondere.
//!
//! L'istanza si può lasciare e riprendere (H4): chi installa un aggiornamento la lascia alla versione
//! nuova, e la riprende se quella non parte.
//!
//! Con `ITSYHOME_ASSISTENTE_DIR` (prove locali) il nome cambia con la cartella: una prova non
//! suona mai l'istanza vera, e due prove su cartelle diverse non si escludono.

use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

/// Ogni quanto si guarda se l'altro ha lasciato l'istanza.
#[cfg(windows)]
const FRA_I_TENTATIVI: Duration = Duration::from_millis(50);

/// Nome dell'evento (spazio dei nomi della sessione: `Local\`).
pub fn nome(cartella_prova: Option<&OsStr>) -> String {
    match cartella_prova.filter(|c| !c.is_empty()) {
        None => r"Local\itsyhome-assistente".into(),
        Some(c) => format!(r"Local\itsyhome-assistente-prova-{}", impronta(c)),
    }
}

/// Un nome breve per una cartella di prova.
pub(super) fn impronta(cartella: &OsStr) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    cartella.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// L'istanza presa: è di questo processo finché questo valore vive. Quando cade, il thread del
/// richiamo è finito e il nome è libero (se non lo tiene anche un altro: vedi `prendi_entro`).
pub struct Istanza {
    /// `None` se l'evento non si è potuto creare.
    #[cfg(windows)]
    evento: Option<Maniglia>,
    /// Chi aspetta i richiami: l'evento che lo ferma, e il suo thread.
    #[cfg(windows)]
    richiamo: Option<(Maniglia, std::thread::JoinHandle<()>)>,
}

/// Un evento di Windows, chiuso una volta sola. «The event object is destroyed when its last handle
/// has been closed», e la fine di un processo chiude le sue
/// (https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createeventw, letta il
/// 28/12/2026).
#[cfg(windows)]
struct Maniglia(isize);

#[cfg(windows)]
impl Drop for Maniglia {
    fn drop(&mut self) {
        // SAFETY: maniglia nostra, valida, chiusa solo qui.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(windows)]
impl Maniglia {
    /// Un evento a ripristino automatico, spento. Con un nome che esiste già dà quello, e `true`.
    fn evento(nome: Option<&str>) -> std::io::Result<(Maniglia, bool)> {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateEventW;
        let largo: Option<Vec<u16>> = nome.map(|n| n.encode_utf16().chain([0]).collect());
        let nome = largo.as_ref().map_or(std::ptr::null(), |l| l.as_ptr());
        // SAFETY: nome nullo, o terminato da zero e vivo per tutta la chiamata.
        let maniglia = unsafe { CreateEventW(std::ptr::null(), 0, 0, nome) };
        // SAFETY: letto subito dopo CreateEventW, nessun'altra chiamata in mezzo.
        let errore = unsafe { GetLastError() };
        if maniglia == 0 {
            return Err(std::io::Error::from_raw_os_error(errore as i32));
        }
        Ok((Maniglia(maniglia), errore == ERROR_ALREADY_EXISTS))
    }

    fn accendi(&self) {
        // SAFETY: maniglia nostra, valida finché vive `self`.
        unsafe { windows_sys::Win32::System::Threading::SetEvent(self.0) };
    }
}

/// Prende l'istanza. `None`: un'altra è già attiva (ed è stata avvisata): il processo esca.
#[cfg(test)]
pub fn prendi(nome: &str) -> Option<Istanza> {
    prendi_entro(nome, Duration::ZERO, false)
}

/// Prende l'istanza; se è di un altro aspetta che la lasci, al più per `limite`. Se non la lascia lo
/// avvisa e dà `None`: il processo esca.
///
/// Con `comunque` invece la prende insieme a lui: da lì il nome resta occupato finché ne vive uno dei
/// due, e un richiamo arriva a uno solo, non si sa quale.
#[cfg(windows)]
pub fn prendi_entro(nome: &str, limite: Duration, comunque: bool) -> Option<Istanza> {
    let inizio = Instant::now();
    loop {
        let evento = match Maniglia::evento(Some(nome)) {
            Ok((evento, false)) => evento,
            // La maniglia di troppo cade a ogni giro: terrebbe vivo l'evento dell'altro.
            Ok((_, true)) if inizio.elapsed() < limite => {
                std::thread::sleep(FRA_I_TENTATIVI);
                continue;
            }
            Ok((evento, true)) if comunque => evento,
            Ok((evento, true)) => {
                use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
                // SAFETY: nessun puntatore. Chi è appena stato lanciato può cedere il primo piano: così
                // il pannello della prima istanza si apre col fuoco.
                unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                evento.accendi();
                return None;
            }
            Err(e) => {
                // Non si sa: meglio un'istanza in più che nessuna.
                eprintln!("istanza unica non verificata: {e}");
                return Some(Istanza { evento: None, richiamo: None });
            }
        };
        return Some(Istanza { evento: Some(evento), richiamo: None });
    }
}

#[cfg(not(windows))]
pub fn prendi_entro(_nome: &str, _limite: Duration, _comunque: bool) -> Option<Istanza> {
    Some(Istanza {})
}

impl Istanza {
    /// A ogni nuovo avvio di un'altra istanza chiama `f` (da un thread a parte: `f` inoltri al
    /// ciclo eventi). Il thread resta fermo sull'evento finché vive questo valore.
    #[cfg(windows)]
    pub fn su_richiamo(&mut self, f: impl Fn() + Send + 'static) {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};

        self.ferma_richiamo();
        let Some(evento) = &self.evento else { return };
        // «Basta» per primo: se sono accesi tutti e due Windows dà l'indice più basso, e dopo
        // `ferma_richiamo` `f` non si chiama più.
        let avviato = Maniglia::evento(None).and_then(|(basta, _)| {
            let maniglie = [basta.0, evento.0];
            let thread = std::thread::Builder::new().name("istanza".into()).spawn(move || {
                // SAFETY: due maniglie valide per tutta l'attesa: le chiude solo chi ha già aspettato la
                // fine di questo thread (`ferma_richiamo`).
                while unsafe { WaitForMultipleObjects(2, maniglie.as_ptr(), 0, INFINITE) } == WAIT_OBJECT_0 + 1 {
                    f();
                }
            })?;
            Ok((basta, thread))
        });
        match avviato {
            Ok(richiamo) => self.richiamo = Some(richiamo),
            Err(e) => eprintln!("richiamo dell'istanza non attivo: {e}"),
        }
    }

    #[cfg(not(windows))]
    pub fn su_richiamo(&mut self, _f: impl Fn() + Send + 'static) {}

    /// Lascia l'istanza: al ritorno il thread del richiamo è finito e il nome è libero.
    pub fn rilascia(self) {
        // `self` cade qui: fa tutto il suo `Drop`.
    }

    #[cfg(windows)]
    fn ferma_richiamo(&mut self) {
        if let Some((basta, thread)) = self.richiamo.take() {
            basta.accendi();
            // Un `f` in panico ha già finito il thread: va bene lo stesso.
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
impl Drop for Istanza {
    fn drop(&mut self) {
        // Prima il thread, poi le maniglie: «If one of these handles is closed while the wait is still
        // pending, the function's behavior is undefined»
        // (https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-waitformultipleobjects,
        // letta il 28/12/2026).
        self.ferma_richiamo();
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn nome_vero_e_nomi_di_prova_diversi() {
        assert_eq!(nome(None), r"Local\itsyhome-assistente");
        assert_eq!(nome(Some(OsStr::new(""))), nome(None));
        let a = nome(Some(OsStr::new(r"C:\prova\a")));
        let b = nome(Some(OsStr::new(r"C:\prova\b")));
        assert!(a.starts_with(r"Local\itsyhome-assistente-prova-"));
        assert_ne!(a, b);
        assert_eq!(a, nome(Some(OsStr::new(r"C:\prova\a"))));
    }

    #[cfg(windows)]
    #[test]
    fn la_seconda_presa_dello_stesso_nome_esce_e_suona() {
        use std::sync::mpsc;
        let n = nome(Some(OsStr::new(&format!("test-istanza-{}", std::process::id()))));
        let mut prima = prendi(&n).expect("prima istanza");
        let (tx, rx) = mpsc::channel();
        prima.su_richiamo(move || {
            let _ = tx.send(());
        });
        assert!(prendi(&n).is_none(), "seconda istanza");
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("la prima sente il campanello");
    }

    #[cfg(windows)]
    fn nome_unico(prova: &str) -> String {
        nome(Some(OsStr::new(&format!("test-istanza-{prova}-{}", std::process::id()))))
    }

    /// Review Focus 1: lasciata, il nome è libero **subito**, e chi la lascia non sente più niente.
    #[cfg(windows)]
    #[test]
    fn rilasciata_si_riprende() {
        use std::sync::mpsc;
        let n = nome_unico("rilascio");
        let (vecchio, sentiti) = mpsc::channel();
        // Più volte: se `rilascia` non aspettasse il thread, ogni tanto andrebbe bene lo stesso.
        for giro in 0..50 {
            let mut prima = prendi(&n).unwrap_or_else(|| panic!("giro {giro}: il nome è ancora occupato"));
            let vecchio = vecchio.clone();
            prima.su_richiamo(move || {
                let _ = vecchio.send(());
            });
            prima.rilascia();
        }
        drop(vecchio);
        // Ogni thread di prima è finito e ha lasciato il suo capo del canale.
        assert_eq!(sentiti.try_recv(), Err(mpsc::TryRecvError::Disconnected), "un thread vive ancora, o ha sentito un richiamo");
        let mut dopo = prendi(&n).expect("di nuovo");
        let (nuovo, sente) = mpsc::channel();
        dopo.su_richiamo(move || {
            let _ = nuovo.send(());
        });
        assert!(prendi(&n).is_none());
        sente.recv_timeout(Duration::from_secs(5)).expect("il richiamo arriva a chi l'ha ora");
    }

    /// Un secondo `su_richiamo` prende il posto del primo.
    #[cfg(windows)]
    #[test]
    fn un_solo_richiamo_per_volta() {
        use std::sync::mpsc;
        let n = nome_unico("due-richiami");
        let mut mia = prendi(&n).unwrap();
        let (tx, primo) = mpsc::channel::<()>();
        mia.su_richiamo(move || {
            let _ = tx.send(());
        });
        let (tx, secondo) = mpsc::channel();
        mia.su_richiamo(move || {
            let _ = tx.send(());
        });
        assert_eq!(primo.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert!(prendi(&n).is_none());
        secondo.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    /// Chi la sta lasciando ci mette un attimo: si aspetta, senza suonargli il campanello.
    #[cfg(windows)]
    #[test]
    fn si_aspetta_chi_la_sta_lasciando() {
        use std::sync::mpsc;
        let n = nome_unico("attesa");
        let mut altrui = prendi(&n).unwrap();
        let (tx, sentiti) = mpsc::channel();
        altrui.su_richiamo(move || {
            let _ = tx.send(());
        });
        let lascia = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            altrui.rilascia();
        });
        let mia = prendi_entro(&n, Duration::from_secs(20), false);
        lascia.join().unwrap();
        assert!(mia.is_some());
        assert_eq!(sentiti.try_recv(), Err(mpsc::TryRecvError::Disconnected), "aspettando ha suonato");
        // Se non la lascia si rinuncia, a tempo scaduto e non prima.
        let inizio = Instant::now();
        assert!(prendi_entro(&n, Duration::from_millis(200), false).is_none());
        assert!(inizio.elapsed() >= Duration::from_millis(200));
    }

    /// Presa insieme a un altro che non se ne va: quando l'altro finisce il nome resta occupato, e
    /// un terzo avvio trova chi lo ha.
    #[cfg(windows)]
    #[test]
    fn presa_comunque_tiene_il_nome() {
        use std::sync::mpsc;
        let n = nome_unico("comunque");
        let altrui = prendi(&n).unwrap();
        let mut mia = prendi_entro(&n, Duration::from_millis(100), true).expect("comunque");
        altrui.rilascia();
        let (tx, sente) = mpsc::channel();
        mia.su_richiamo(move || {
            let _ = tx.send(());
        });
        assert!(prendi(&n).is_none(), "il nome è libero: partirebbe un'altra isola");
        sente.recv_timeout(Duration::from_secs(5)).unwrap();
        mia.rilascia();
        assert!(prendi(&n).is_some());
    }
}
