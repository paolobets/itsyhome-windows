//! La finestra in primo piano. Due usi:
//! - il gancio sul cambio di primo piano: lo schermo intero si coglie appena cambia, non al giro
//!   dei 5 s (e il ripiego di «Apri il terminale», M3);
//! - la finestra davanti per il guardiano del Focus (G3.2): titolo, programma e processo
//!   (`FinestraDavanti`), il gancio dei cambi di titolo (D15) e la riduzione a icona di «Torna
//!   indietro» (`RiduciFinestra`, D23).
//!
//! Il guardiano esiste solo su Windows: fuori da Windows il modulo c'è solo nei test, con le parti
//! pure (`esclusa`, `ancora_lei`, i tratti e i loro finti). Tutto il Win32 è `#[cfg(windows)]`.
//!
//! Documentazione Microsoft letta prima di scrivere (learn.microsoft.com, 16/11/2026):
//!
//! `SetWinEventHook` (winuser.h, user32):
//! - firma `SetWinEventHook(eventMin, eventMax, hmodWinEventProc, pfnWinEventProc, idProcess,
//!   idThread, dwFlags) -> HWINEVENTHOOK`; zero se non riesce;
//! - `WINEVENT_OUTOFCONTEXT`: la funzione NON è mappata nel processo che genera l'evento; il
//!   sistema accoda gli eventi (asincrono, ma in ordine) e `hmodWinEventProc` è NULL;
//! - «per gli eventi out-of-context l'evento è consegnato sullo stesso thread che ha chiamato
//!   `SetWinEventHook`», e quel thread **deve avere un ciclo di messaggi** per riceverli (qui il
//!   thread dell'interfaccia, che ha quello di winit/Slint);
//! - `WINEVENT_SKIPOWNPROCESS`: niente eventi generati da questo processo (la pillola, il pannello);
//! - `idProcess = 0` e `idThread = 0`: eventi da tutti i processi e thread del desktop corrente;
//! - la callback può rientrare mentre ne gestisce un'altra: la nostra si limita a chiamare
//!   `al_cambio`, che non pompa messaggi.
//!
//! `UnhookWinEvent` (winuser.h):
//! - `UnhookWinEvent(hook) -> BOOL`; fallisce se l'handle è nullo o non valido, se è già stato
//!   tolto, o se è chiamata **da un thread diverso** da quello che ha installato il gancio;
//! - se il thread finisce, il sistema la chiama da sé; dopo il ritorno la callback non arriva più.
//!
//! Scelte: solo `EVENT_SYSTEM_FOREGROUND` (scatta quando cambia la finestra in primo piano, poche
//! volte al minuto); niente `EVENT_OBJECT_LOCATIONCHANGE`, che scatta a ogni movimento del cursore
//! e sveglierebbe l'app di continuo. L'F11 di un browser non cambia la finestra in primo piano:
//! per quello resta il controllo da 5 s.
//!
//! Lo stesso gancio ricorda l'ultima finestra in primo piano il cui eseguibile è un terminale
//! (`terminale::e_terminale`): il ripiego di «Apri il terminale» (M3, Task 10) quando la catena
//! dei processi di una sessione non porta a nessuna finestra. Il nome dell'eseguibile si legge con
//! `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` (basta il
//! permesso limitato; fallisce per i processi protetti, che non sono terminali).
//!
//! ## G3.2 · la finestra davanti, i suoi titoli e la riduzione a icona
//!
//! Pagine rilette o lette il 16/12/2026 (learn.microsoft.com):
//!
//! - **`GetForegroundWindow`**: restituisce la finestra davanti; «può essere NULL in certi casi,
//!   per esempio mentre una finestra perde l'attivazione» → `leggi` dà `None`.
//! - **`GetWindowThreadProcessId`**: scrive il PID del processo che ha creato la finestra e
//!   restituisce l'id del thread; zero con un handle non valido.
//! - **`GetClassNameW`**: copia il nome della classe (troncato a `nMaxCount - 1` caratteri) e
//!   restituisce i caratteri copiati, zero se fallisce. I nomi di classe stanno in 256 caratteri.
//! - **`GetWindowTextLengthW`**: lunghezza del titolo; «in certi casi può essere maggiore» della
//!   lunghezza vera, ma mai minore: serve solo a dimensionare il buffer. Con una finestra di
//!   **questo** processo manda `WM_GETTEXTLENGTH`. Non si usa (giro 1): una sola `GetWindowTextW`
//!   con un buffer fisso di `TITOLO_MASSIMO + 1` caratteri basta e non ha corse fra le due letture.
//! - **`GetWindowTextW`**: con una finestra di un **altro** processo legge il titolo memorizzato
//!   senza mandare messaggi (non si blocca se quel processo non risponde); con una finestra di
//!   **questo** processo manda `WM_GETTEXT`. Restituisce i caratteri copiati senza il terminatore,
//!   zero se il titolo è vuoto o l'handle non valido. Per questo `leggi` scarta le finestre di
//!   isola (`esclusa`) **prima** di leggere il titolo.
//! - **`IsWindow`**: dice se l'handle identifica una finestra esistente; «poiché gli handle delle
//!   finestre vengono riciclati, l'handle potrebbe persino indicare un'altra finestra» → oltre a
//!   `IsWindow` si confrontano processo ed eseguibile (`ancora_lei`, D23, T7).
//! - **`ShowWindow`**: `SW_MINIMIZE` (6) «riduce a icona la finestra e attiva la successiva nell'ordine
//!   Z»; il valore restituito dice se la finestra era visibile prima, **non** se il comando è
//!   riuscito. La pagina non parla dei processi elevati né di finestre di altri thread.
//! - **`ShowWindowAsync`**: «manda un evento di visualizzazione alla coda dei messaggi della
//!   finestra», per non bloccarsi aspettando un'applicazione che non risponde; restituisce non zero
//!   se l'operazione è stata avviata. Si usa questa al posto di `ShowWindow` (stesso `SW_MINIMIZE`):
//!   la riduzione parte dal thread dell'interfaccia e un browser appeso non deve fermare isola
//!   (né far scattare il sorvegliante del velo, D28).
//! - **UIPI** (pagine «Mandatory Integrity Control» e `ChangeWindowMessageFilter`): un processo a
//!   integrità più bassa non può mandare messaggi alle finestre di uno a integrità più alta (isola
//!   gira a integrità media, una finestra «come amministratore» è alta). Nessuna pagina dice in
//!   modo esplicito che cosa fa `ShowWindow`/`ShowWindowAsync` verso una finestra elevata: D23 dà
//!   per buono che rifiuti **in silenzio**, e così si tratta (nessun ripiego, nessun errore).
//! - **`EVENT_OBJECT_NAMECHANGE`** (0x800C, «Event Constants»): «è cambiata la proprietà Name di un
//!   oggetto»; il sistema lo manda anche per l'oggetto finestra (il titolo). Lo mandano anche il
//!   cursore e molti controlli: la callback tiene solo `idObject == OBJID_WINDOW` e
//!   `idChild == CHILDID_SELF` della finestra davanti (D15). `EVENT_SYSTEM_FOREGROUND` ha sempre
//!   `OBJID_WINDOW`/`CHILDID_SELF`.
//! - **`SetWinEventHook` con `idProcess`**: «se `idProcess` non è zero e `idThread` è zero, la
//!   funzione riceve gli eventi da tutti i thread di quel processo». Il gancio dei titoli si mette
//!   così, sul **solo** processo della finestra davanti, e si rimette a ogni cambio di primo piano;
//!   mai con `idProcess = 0` (sarebbero i titoli di tutto il desktop). Si possono avere più ganci
//!   nello stesso thread («chiamare `SetWinEventHook` più volte»).

#[cfg(windows)]
use std::cell::Cell;
#[cfg(windows)]
use std::marker::PhantomData;
use super::terminale::e_terminale;
use crate::moduli::guardiano::Finestra;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
#[cfg(windows)]
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindow, ShowWindowAsync,
    EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND, SW_MINIMIZE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

/// Le classi delle finestre della shell (scrivania, barra delle applicazioni): mai guardate né
/// ridotte (D23).
const CLASSI_SHELL: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// Il titolo si legge al più fino a tanti caratteri (un titolo lunghissimo non pesa in memoria).
#[cfg(windows)]
const TITOLO_MASSIMO: usize = 2048;

/// `idObject` dell'oggetto finestra (`OBJID_WINDOW`) e `idChild` dell'oggetto stesso
/// (`CHILDID_SELF`): qui come numeri, così il filtro dei titoli è puro e si prova ovunque (un test
/// su Windows controlla che coincidano con le costanti di windows-sys).
const OGGETTO_FINESTRA: i32 = 0;
const FIGLIO_SE_STESSO: i32 = 0;

/// D15: un cambio di nome è da tenere solo se è il titolo (`OBJID_WINDOW`, `CHILDID_SELF`) della
/// finestra davanti (`hwnd == davanti`, mai 0) e il guardiano segue i titoli (`acceso`). Il resto
/// (cursore, controlli, finestre dietro dello stesso processo) si scarta. Parte pura.
fn titolo_da_tenere(id_oggetto: i32, id_figlio: i32, hwnd: isize, davanti: isize, acceso: bool) -> bool {
    id_oggetto == OGGETTO_FINESTRA && id_figlio == FIGLIO_SE_STESSO && hwnd != 0 && hwnd == davanti && acceso
}

/// D15: il processo su cui mettere il gancio dei titoli, dato quello della finestra davanti. Mai
/// nessuno (0, che vorrebbe dire tutto il desktop) e mai isola stessa. Parte pura.
fn pid_da_seguire(pid: Option<u32>, mio_pid: u32) -> Option<u32> {
    pid.filter(|&p| p != 0 && p != mio_pid)
}

/// Chi legge la finestra davanti (vincolo a: nei test è un finto).
pub trait FinestraDavanti {
    /// La finestra davanti, se c'è e non è esclusa (shell, isola). L'unico posto dove si legge un
    /// titolo (T10): il titolo resta in memoria, nella `Finestra` restituita.
    fn leggi(&self) -> Option<Finestra>;
    /// Accende o spegne il gancio dei cambi di titolo (D15), solo a guardiano acceso.
    fn segui_titoli(&self, acceso: bool);
}

/// Chi riduce a icona la finestra che ha fatto scattare il velo (vincolo a: nei test è un finto).
pub trait RiduciFinestra {
    /// `true` se la finestra è ancora lei (D23) e la riduzione è stata chiesta a Windows; una
    /// finestra elevata può rifiutarla in silenzio (UIPI) e va bene così.
    fn riduci(&self, f: &Finestra) -> bool;
}

/// Una finestra che il guardiano non guarda e non riduce mai: la shell e isola stessa (una parola
/// dell'utente come «assistente» fermerebbe isola). Parte pura.
pub fn esclusa(classe: &str, pid: u32, mio_pid: u32) -> bool {
    pid == mio_pid || CLASSI_SHELL.contains(&classe)
}

/// L'eseguibile della finestra di gestione di ItsyHome (`itsyhome-gestione`, accanto a quello di
/// isola): come isola, mai guardata né ridotta (ruling del coordinatore, G3.3). Si confronta il
/// solo nome del file, senza cartella, «.exe» e maiuscole. Parte pura.
pub fn exe_escluso(exe: &str) -> bool {
    let senza = |s: &str| {
        let nome = nome_file(s);
        nome.get(nome.len().saturating_sub(4)..)
            .filter(|coda| coda.eq_ignore_ascii_case(".exe"))
            .map_or(nome, |_| &nome[..nome.len() - 4])
            .to_owned()
    };
    senza(exe).eq_ignore_ascii_case(&senza(crate::gestione::NOME_ESEGUIBILE))
}

/// La finestra che ha fatto scattare il velo è ancora lei (D23, T7): esiste (`pid_ora` non è
/// `None`), è dello stesso processo e dello stesso eseguibile. Un hwnd riusato da un altro
/// processo, o un PID riusato da un altro programma, non passa. Parte pura.
///
/// Un hwnd riusato **dentro lo stesso processo** (il browser chiude la finestra e ne apre un'altra
/// con lo stesso numero) passa: si riduce un'altra finestra dello stesso programma, che è
/// l'effetto massimo già accettato in T6.
pub fn ancora_lei(f: &Finestra, pid_ora: Option<u32>, exe_ora: Option<&str>) -> bool {
    pid_ora == Some(f.pid) && exe_ora.is_some_and(|e| e.eq_ignore_ascii_case(&f.exe))
}

#[cfg(windows)]
thread_local! {
    /// Chi avvisare: la callback di sistema non porta dati, ma arriva sul thread che ha messo il
    /// gancio, quindi basta un valore di questo thread.
    static AL_CAMBIO: Cell<Option<fn()>> = const { Cell::new(None) };
    /// Chi avvisare a un cambio di titolo della finestra davanti (D15). È un'altra funzione (G3.3,
    /// N1 della revisione di G3.2): un titolo non cambia lo schermo intero, e i titoli a raffica il
    /// ponte li raccoglie con un ritardo.
    static AL_TITOLO: Cell<Option<fn()>> = const { Cell::new(None) };
    /// L'ultima finestra in primo piano il cui eseguibile è un terminale.
    static ULTIMO_TERMINALE: Cell<Option<isize>> = const { Cell::new(None) };
    /// Claude Code è collegato: solo allora si cerca il terminale a ogni cambio di finestra (chi
    /// non lo usa non paga `OpenProcess` a ogni cambio).
    static RICORDA_TERMINALI: Cell<bool> = const { Cell::new(false) };
    /// Il guardiano vuole i cambi di titolo (D15): solo allora c'è il gancio dei titoli.
    static SEGUI_TITOLI: Cell<bool> = const { Cell::new(false) };
    /// Il gancio dei titoli (0 = nessuno) e il processo su cui è messo.
    static GANCIO_TITOLI: Cell<HWINEVENTHOOK> = const { Cell::new(0) };
    static PID_TITOLI: Cell<u32> = const { Cell::new(0) };
}

#[cfg(all(windows, test))]
thread_local! {
    /// Quante volte si è messo un gancio dei titoli (solo nei test: «due volte → un gancio»).
    static GANCI_MESSI: Cell<u32> = const { Cell::new(0) };
}

/// Accende o spegne la memoria dell'ultimo terminale (sul thread del gancio): si accende quando
/// Claude Code si collega, si spegne e dimentica quando si scollega.
#[cfg(windows)]
pub fn ricorda_terminali(si: bool) {
    RICORDA_TERMINALI.with(|c| c.set(si));
    if !si {
        ULTIMO_TERMINALE.with(|c| c.set(None));
    }
}

/// Il nome del file di un percorso di Windows (da «...\pwsh.exe» a «pwsh.exe»).
fn nome_file(percorso: &str) -> &str {
    percorso.rsplit(['\\', '/']).next().unwrap_or(percorso)
}

/// Il PID del processo che possiede la finestra, se si riesce a leggere.
#[cfg(windows)]
fn pid_della_finestra(hwnd: HWND) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: lettura del PID di una finestra; con un handle non valido restituisce zero.
    if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0 || pid == 0 {
        return None;
    }
    Some(pid)
}

/// Il nome dell'eseguibile di un processo («chrome.exe»), se si riesce a leggere.
#[cfg(windows)]
fn exe_del_processo(pid: u32) -> Option<String> {
    // SAFETY: handle chiuso sempre; il buffer ha `n` caratteri e il sistema ne scrive al più tanti.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(h);
        if !ok {
            return None;
        }
        String::from_utf16(&buf[..n as usize]).ok().map(|p| nome_file(&p).to_owned())
    }
}

/// Il nome dell'eseguibile del processo che possiede la finestra, se si riesce a leggere.
#[cfg(windows)]
fn exe_della_finestra(hwnd: HWND) -> Option<String> {
    exe_del_processo(pid_della_finestra(hwnd)?)
}

/// Il nome della classe della finestra, se si riesce a leggere.
#[cfg(windows)]
fn classe_della_finestra(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 256];
    // SAFETY: il buffer ha 256 caratteri e il sistema ne scrive al più 255 più il terminatore.
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

/// Il titolo della finestra (vuoto se non c'è). Chiamata solo da `DavantiVera::leggi`, dopo aver
/// escluso le finestre di isola (che riceverebbero `WM_GETTEXT`).
#[cfg(windows)]
fn titolo_della_finestra(hwnd: HWND) -> String {
    // Una sola lettura con un buffer fisso: niente `GetWindowTextLengthW` (una chiamata in meno e
    // nessuna corsa fra la lunghezza e la lettura).
    let mut buf = vec![0u16; TITOLO_MASSIMO + 1];
    // SAFETY: il buffer ha `buf.len()` caratteri, terminatore compreso; il sistema tronca.
    let letti = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..(letti.max(0) as usize).min(buf.len())])
}

/// L'ultima finestra di un terminale che è stata in primo piano, se esiste ancora.
#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
pub fn ultimo_terminale() -> Option<isize> {
    let h = ULTIMO_TERMINALE.with(Cell::get)?;
    // SAFETY: `IsWindow` accetta qualunque valore.
    if unsafe { IsWindow(h) } == 0 {
        return None;
    }
    // Un numero di finestra può essere stato riusato da un'altra: si controlla che sia ancora un terminale.
    exe_della_finestra(h).is_some_and(|e| e_terminale(&e)).then_some(h)
}

/// Toglie il gancio dei titoli, se c'è (sul thread che lo ha messo).
#[cfg(windows)]
fn togli_gancio_titoli() {
    let g = GANCIO_TITOLI.with(|c| c.replace(0));
    PID_TITOLI.with(|c| c.set(0));
    if g != 0 {
        // SAFETY: handle valido (non nullo, tolto una volta sola: la cella è già a zero), stesso thread.
        unsafe {
            UnhookWinEvent(g);
        }
    }
}

/// Mette il gancio dei titoli sul processo `pid`; se c'è già su quel processo non fa nulla (un
/// solo gancio). Mai con `pid = 0`, che vorrebbe dire tutto il desktop.
#[cfg(windows)]
fn aggancia_titoli(pid: u32) {
    if pid == 0 {
        togli_gancio_titoli();
        return;
    }
    if GANCIO_TITOLI.with(Cell::get) != 0 && PID_TITOLI.with(Cell::get) == pid {
        return;
    }
    togli_gancio_titoli();
    // SAFETY: come in `ascolta`; l'handle si toglie in `togli_gancio_titoli`, sullo stesso thread.
    let g = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_NAMECHANGE,
            EVENT_OBJECT_NAMECHANGE,
            0,
            Some(callback_titoli),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if g != 0 {
        GANCIO_TITOLI.with(|c| c.set(g));
        PID_TITOLI.with(|c| c.set(pid));
        #[cfg(test)]
        GANCI_MESSI.with(|c| c.set(c.get() + 1));
    }
}

/// Il gancio dei titoli segue la finestra davanti `hwnd`: sul suo processo, mai su isola.
#[cfg(windows)]
fn rimetti_gancio_titoli(hwnd: HWND) {
    match pid_da_seguire(pid_della_finestra(hwnd), std::process::id()) {
        Some(pid) => aggancia_titoli(pid),
        None => togli_gancio_titoli(),
    }
}

/// D15: accende o spegne il gancio dei cambi di titolo sul processo della finestra davanti. Da
/// chiamare sul thread dell'interfaccia (quello di `ascolta`). Acceso, il gancio si rimette sul
/// processo nuovo a ogni cambio di primo piano (`callback`).
///
/// Senza il gancio di primo piano su questo thread (`ascolta` fallito, già spento, o chiamata da
/// un altro thread) non fa nulla: un gancio dei titoli lì non si sposterebbe mai, non avviserebbe
/// nessuno e nessun `Drop` lo toglierebbe.
#[cfg(windows)]
fn segui_titoli(acceso: bool) {
    if acceso && AL_CAMBIO.with(Cell::get).is_none() {
        return;
    }
    SEGUI_TITOLI.with(|c| c.set(acceso));
    if acceso {
        // SAFETY: nessun argomento; può restituire zero, gestito da `rimetti_gancio_titoli`.
        rimetti_gancio_titoli(unsafe { GetForegroundWindow() });
    } else {
        togli_gancio_titoli();
    }
}

/// I cambi di titolo: solo il titolo (`OBJID_WINDOW`, `CHILDID_SELF`) della finestra davanti;
/// il resto (cursore, controlli, finestre dietro) si scarta subito.
#[cfg(windows)]
unsafe extern "system" fn callback_titoli(_: HWINEVENTHOOK, _: u32, hwnd: HWND, id_oggetto: i32, id_figlio: i32, _: u32, _: u32) {
    if !titolo_da_tenere(id_oggetto, id_figlio, hwnd, GetForegroundWindow(), SEGUI_TITOLI.with(Cell::get)) {
        return;
    }
    if let Some(f) = AL_TITOLO.with(Cell::get) {
        f();
    }
}

/// La finestra davanti vera.
#[cfg(windows)]
pub struct DavantiVera;

#[cfg(windows)]
impl FinestraDavanti for DavantiVera {
    fn leggi(&self) -> Option<Finestra> {
        // SAFETY: nessun argomento; zero se nessuna finestra è davanti.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd == 0 {
            return None;
        }
        let pid = pid_della_finestra(hwnd)?;
        let classe = classe_della_finestra(hwnd)?;
        // Prima di leggere il titolo: una finestra di isola riceverebbe `WM_GETTEXT`.
        if esclusa(&classe, pid, std::process::id()) {
            return None;
        }
        let exe = exe_del_processo(pid)?;
        // La finestra di gestione di ItsyHome, come isola (ruling del coordinatore, G3.3).
        if exe_escluso(&exe) {
            return None;
        }
        let titolo = titolo_della_finestra(hwnd);
        Some(Finestra { hwnd, pid, exe, titolo })
    }

    fn segui_titoli(&self, acceso: bool) {
        segui_titoli(acceso);
    }
}

/// La riduzione a icona vera (D23). Nei test non si costruisce mai (vincolo a: il ponte di prova
/// usa i finti), da qui l'`allow` solo nei test.
#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
pub struct RiduciVera;

#[cfg(windows)]
impl RiduciFinestra for RiduciVera {
    fn riduci(&self, f: &Finestra) -> bool {
        // SAFETY: `IsWindow` accetta qualunque valore.
        if f.hwnd == 0 || unsafe { IsWindow(f.hwnd) } == 0 {
            return false;
        }
        let pid_ora = pid_della_finestra(f.hwnd);
        let exe_ora = pid_ora.and_then(exe_del_processo);
        if !ancora_lei(f, pid_ora, exe_ora.as_deref()) || exe_escluso(&f.exe) {
            return false;
        }
        let Some(classe) = classe_della_finestra(f.hwnd) else { return false };
        if esclusa(&classe, f.pid, std::process::id()) {
            return false;
        }
        // SAFETY: handle controllato sopra; asincrona, non aspetta una finestra che non risponde.
        unsafe { ShowWindowAsync(f.hwnd, SW_MINIMIZE) != 0 }
    }
}

/// Il gancio installato: toglierlo (`Drop`) spetta al thread che lo ha messo, per questo non è
/// `Send`.
#[cfg(windows)]
pub struct GanciPrimoPiano {
    gancio: HWINEVENTHOOK,
    _stesso_thread: PhantomData<*const ()>,
}

#[cfg(windows)]
unsafe extern "system" fn callback(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    if hwnd != 0 && RICORDA_TERMINALI.with(Cell::get) && exe_della_finestra(hwnd).is_some_and(|e| e_terminale(&e)) {
        ULTIMO_TERMINALE.with(|c| c.set(Some(hwnd)));
    }
    // D15: il gancio dei titoli segue il processo della finestra nuova (prima di avvisare, così
    // chi ascolta trova già il gancio giusto).
    if SEGUI_TITOLI.with(Cell::get) {
        rimetti_gancio_titoli(hwnd);
    }
    if let Some(f) = AL_CAMBIO.with(Cell::get) {
        f();
    }
}

/// Chiama `al_cambio` (sul thread dell'interfaccia) a ogni cambio della finestra in primo piano, e
/// `al_titolo` a ogni cambio di titolo della finestra davanti mentre il guardiano segue i titoli
/// (D15). `None` se Windows rifiuta il gancio: resta il controllo da 5 s.
#[cfg(windows)]
pub fn ascolta(al_cambio: fn(), al_titolo: fn()) -> Option<GanciPrimoPiano> {
    AL_CAMBIO.with(|c| c.set(Some(al_cambio)));
    AL_TITOLO.with(|c| c.set(Some(al_titolo)));
    // SAFETY: la callback è una funzione `extern "system"` statica; out-of-context quindi nessun
    // modulo da mappare (hmod = 0); l'handle restituito si toglie in `Drop`, sullo stesso thread.
    let gancio = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            0,
            Some(callback),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if gancio == 0 {
        AL_CAMBIO.with(|c| c.set(None));
        AL_TITOLO.with(|c| c.set(None));
        return None;
    }
    Some(GanciPrimoPiano { gancio, _stesso_thread: PhantomData })
}

#[cfg(windows)]
impl Drop for GanciPrimoPiano {
    fn drop(&mut self) {
        // SAFETY: handle valido (non nullo, tolto una volta sola), stesso thread dell'installazione.
        unsafe {
            UnhookWinEvent(self.gancio);
        }
        SEGUI_TITOLI.with(|c| c.set(false));
        togli_gancio_titoli();
        AL_CAMBIO.with(|c| c.set(None));
        AL_TITOLO.with(|c| c.set(None));
        ULTIMO_TERMINALE.with(|c| c.set(None));
    }
}

/// I finti dei due tratti, per i test (qui e nel ponte, G3.3): annotano le chiamate e non toccano
/// nessuna finestra vera (vincolo a).
#[cfg(test)]
pub mod finti {
    use super::{FinestraDavanti, Finestra, RiduciFinestra};
    use std::cell::RefCell;

    /// Restituisce la finestra impostata e annota «segui_titoli true/false» (C15).
    #[derive(Default)]
    pub struct DavantiFinta {
        pub finestra: RefCell<Option<Finestra>>,
        pub note: RefCell<Vec<String>>,
    }

    impl FinestraDavanti for DavantiFinta {
        fn leggi(&self) -> Option<Finestra> {
            self.finestra.borrow().clone()
        }

        fn segui_titoli(&self, acceso: bool) {
            self.note.borrow_mut().push(format!("segui_titoli {acceso}"));
        }
    }

    /// Annota «riduci <hwnd>» e restituisce `esito`.
    #[derive(Default)]
    pub struct RiduciFinta {
        pub esito: bool,
        pub note: RefCell<Vec<String>>,
    }

    impl RiduciFinestra for RiduciFinta {
        fn riduci(&self, f: &Finestra) -> bool {
            self.note.borrow_mut().push(format!("riduci {}", f.hwnd));
            self.esito
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn fin(pid: u32, exe: &str) -> Finestra {
        Finestra { hwnd: 10, pid, exe: exe.into(), titolo: "YouTube - Google Chrome".into() }
    }

    #[test]
    fn il_nome_del_file_da_un_percorso() {
        assert_eq!(nome_file(r"C:\Program Files\PowerShell\pwsh.exe"), "pwsh.exe");
        assert_eq!(nome_file("cmd.exe"), "cmd.exe");
        assert!(e_terminale(nome_file(r"C:\Windows\System32\conhost.exe")));
    }

    /// D23 e revisione di G3.1: la shell e isola stessa non arrivano mai al guardiano (con una
    /// parola dell'utente come «assistente» isola fermerebbe se stessa).
    #[test]
    fn finestre_escluse() {
        for classe in ["Shell_TrayWnd", "Progman", "WorkerW", "Shell_SecondaryTrayWnd"] {
            assert!(esclusa(classe, 10, 99), "{classe}");
        }
        assert!(esclusa("Chrome_WidgetWin_1", 99, 99), "isola stessa, qualunque classe");
        assert!(esclusa("Winit Thread Event Target", 99, 99));
        assert!(!esclusa("Chrome_WidgetWin_1", 10, 99));
        assert!(!esclusa("shell_traywnd", 10, 99), "le classi si confrontano esatte");
    }

    /// Ruling del coordinatore (G3.3): anche la finestra di gestione di ItsyHome (l'eseguibile
    /// `itsyhome-gestione`, accanto a quello di isola) non arriva mai al guardiano, come isola.
    #[test]
    fn la_gestione_e_esclusa() {
        for exe in [
            "itsyhome-gestione.exe",
            "ITSYHOME-GESTIONE.EXE",
            "itsyhome-gestione",
            r"C:\Program Files\ItsyHome\itsyhome-gestione.exe",
            crate::gestione::NOME_ESEGUIBILE,
        ] {
            assert!(exe_escluso(exe), "{exe}");
        }
        for exe in ["chrome.exe", "itsyhome-gestione-vecchia.exe", "gestione.exe", ""] {
            assert!(!exe_escluso(exe), "{exe}");
        }
    }

    /// D23, T7: si riduce solo la finestra che ha fatto scattare il velo, se è ancora lei.
    #[test]
    fn riduce_solo_se_e_ancora_lei() {
        let f = fin(20, "chrome.exe");
        assert!(ancora_lei(&f, Some(20), Some("chrome.exe")));
        assert!(ancora_lei(&f, Some(20), Some("Chrome.EXE")), "stesso eseguibile, maiuscole diverse");
        assert!(!ancora_lei(&f, Some(21), Some("chrome.exe")), "pid diverso: hwnd riusato");
        assert!(!ancora_lei(&f, Some(20), Some("notepad.exe")), "exe diverso: pid riusato");
        assert!(!ancora_lei(&f, None, Some("chrome.exe")), "finestra sparita");
        assert!(!ancora_lei(&f, Some(20), None), "eseguibile illeggibile");
        assert!(!ancora_lei(&f, None, None));
    }

    #[test]
    fn i_finti_annotano_le_chiamate() {
        use finti::{DavantiFinta, RiduciFinta};
        let d = DavantiFinta::default();
        assert_eq!(d.leggi(), None);
        *d.finestra.borrow_mut() = Some(fin(20, "chrome.exe"));
        assert_eq!(d.leggi(), Some(fin(20, "chrome.exe")));
        d.segui_titoli(true);
        d.segui_titoli(false);
        assert_eq!(*d.note.borrow(), ["segui_titoli true", "segui_titoli false"]);
        let r = RiduciFinta { esito: true, ..RiduciFinta::default() };
        assert!(r.riduci(&fin(20, "chrome.exe")));
        assert_eq!(*r.note.borrow(), ["riduci 10"]);
    }

    #[cfg(windows)]
    #[test]
    fn il_gancio_si_installa_e_si_toglie() {
        let g = ascolta(|| {}, || {}).expect("gancio installato");
        assert!(AL_CAMBIO.with(|c| c.get().is_some()));
        assert!(AL_TITOLO.with(|c| c.get().is_some()));
        drop(g);
        assert!(AL_CAMBIO.with(|c| c.get().is_none()));
        assert!(AL_TITOLO.with(|c| c.get().is_none()));
    }

    /// D15: acceso due volte → un solo gancio; spento → nessun gancio. La finestra davanti può
    /// mancare (CI senza desktop): allora nessun gancio, mai uno su tutto il desktop. Il caso
    /// deterministico passa da `aggancia_titoli` con un processo sicuro (questo: con
    /// `WINEVENT_SKIPOWNPROCESS` non arriva nulla).
    #[cfg(windows)]
    #[test]
    fn il_gancio_dei_titoli_si_mette_e_si_toglie() {
        let gancio = || GANCIO_TITOLI.with(Cell::get);
        let messi = || GANCI_MESSI.with(Cell::get);
        let _primo_piano = ascolta(|| {}, || {}).expect("gancio di primo piano");
        DavantiVera.segui_titoli(true);
        assert!(SEGUI_TITOLI.with(Cell::get));
        let primo = gancio();
        DavantiVera.segui_titoli(true);
        assert!(messi() <= 1, "due volte → al più un gancio");
        assert_eq!(gancio(), primo);
        DavantiVera.segui_titoli(false);
        assert!(!SEGUI_TITOLI.with(Cell::get));
        assert_eq!(gancio(), 0, "spento: nessun gancio");

        let prima = messi();
        aggancia_titoli(std::process::id());
        aggancia_titoli(std::process::id());
        assert_eq!(messi(), prima + 1, "stesso processo: un solo gancio");
        assert_ne!(gancio(), 0);
        aggancia_titoli(0);
        assert_eq!(gancio(), 0, "processo 0 (tutto il desktop): nessun gancio");
        aggancia_titoli(std::process::id());
        DavantiVera.segui_titoli(false);
        assert_eq!(gancio(), 0);
        assert_eq!(PID_TITOLI.with(Cell::get), 0);
    }

    /// Revisione G3.2, I1: allo spegnimento (`servizi::spegni` → drop del gancio di primo piano)
    /// non resta nessun gancio dei titoli e il guardiano non segue più i titoli.
    #[cfg(windows)]
    #[test]
    fn lo_spegnimento_toglie_il_gancio_dei_titoli() {
        let g = ascolta(|| {}, || {}).expect("gancio di primo piano");
        SEGUI_TITOLI.with(|c| c.set(true));
        aggancia_titoli(std::process::id());
        assert_ne!(GANCIO_TITOLI.with(Cell::get), 0);
        drop(g);
        assert_eq!(GANCIO_TITOLI.with(Cell::get), 0, "nessun gancio dei titoli dopo lo spegnimento");
        assert_eq!(PID_TITOLI.with(Cell::get), 0);
        assert!(!SEGUI_TITOLI.with(Cell::get));
    }

    /// Revisione G3.2, M1: senza il gancio di primo piano su questo thread, `segui_titoli(true)`
    /// non mette un gancio dei titoli orfano.
    #[cfg(windows)]
    #[test]
    fn senza_primo_piano_nessun_gancio_dei_titoli() {
        DavantiVera.segui_titoli(true);
        assert!(!SEGUI_TITOLI.with(Cell::get));
        assert_eq!(GANCIO_TITOLI.with(Cell::get), 0);
        assert_eq!(GANCI_MESSI.with(Cell::get), 0);
    }

    /// Revisione G3.2, I2 (Step 3): si tiene solo il titolo della finestra davanti, a guardiano
    /// che segue i titoli.
    #[test]
    fn il_filtro_dei_titoli() {
        assert!(titolo_da_tenere(0, 0, 5, 5, true), "titolo della finestra davanti");
        assert!(!titolo_da_tenere(-4, 0, 5, 5, true), "OBJID_CLIENT: non è la finestra");
        assert!(!titolo_da_tenere(-9, 0, 5, 5, true), "OBJID_CURSOR");
        assert!(!titolo_da_tenere(0, 3, 5, 5, true), "un figlio, non la finestra stessa");
        assert!(!titolo_da_tenere(0, 0, 0, 0, true), "hwnd 0, anche se nessuna finestra è davanti");
        assert!(!titolo_da_tenere(0, 0, 6, 5, true), "finestra dietro dello stesso processo");
        assert!(!titolo_da_tenere(0, 0, 5, 5, false), "il guardiano non segue i titoli");
    }

    /// Revisione G3.2, I2: il gancio dei titoli non va mai su isola né su tutto il desktop.
    #[test]
    fn il_gancio_dei_titoli_mai_su_isola() {
        assert_eq!(pid_da_seguire(Some(10), 99), Some(10));
        assert_eq!(pid_da_seguire(Some(99), 99), None, "isola stessa");
        assert_eq!(pid_da_seguire(Some(0), 99), None, "0 = tutto il desktop");
        assert_eq!(pid_da_seguire(None, 99), None, "nessuna finestra davanti");
    }

    #[cfg(windows)]
    #[test]
    fn i_numeri_del_filtro_sono_quelli_di_windows() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CHILDID_SELF, OBJID_WINDOW};
        assert_eq!(OGGETTO_FINESTRA, OBJID_WINDOW);
        assert_eq!(FIGLIO_SE_STESSO, CHILDID_SELF as i32);
    }
}
