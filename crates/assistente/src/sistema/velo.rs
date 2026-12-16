//! Il velo del guardiano (G3, Task 4; spec Focus §8.1–§8.2), variante B scelta da Paolo il 16/12:
//! un **fondo** Win32 a tinta unita su tutto il monitor della finestra fermata (alfa costante, niente
//! Skia) e sopra, al centro, la **card** Slint `Velo` 420 × 440 (`ui/velo.slint`). Nascono alla
//! corrispondenza e muoiono insieme alla scelta: nessuna finestra nascosta resta in memoria, nessun
//! timer né thread a velo chiuso.
//!
//! Qui le parti pure (testi, fondo, posizione della card, sorvegliante) e, solo su Windows,
//! `VeloVero`, il `MostraVelo` di produzione. Nessun test apre il velo vero (vincolo a): i test
//! usano la card col backend di prova di Slint e le parti pure.
//!
//! **Sorvegliante** (D28, T3): un thread vivo solo a velo aperto guarda un battito che il thread
//! dell'interfaccia dà ogni secondo; se manca da `BLOCCO_MASSIMO` (10 s di tempo **sveglio**), isola
//! si chiude e il velo muore col processo (T2). Il tempo sveglio lo conta il sorvegliante coi suoi
//! giri: un salto fra due giri più lungo di `SALTO_SOSPENSIONE` è una sospensione del PC e non conta
//! (dubbio 6 della revisione di G3.3), così alla ripresa isola non si chiude per un battito «fermo».
//!
//! Documentazione letta il 16/12/2026 (learn.microsoft.com):
//! - `SetWindowPos` (nf-winuser-setwindowpos): `HWND_TOPMOST` mette la finestra sopra tutte quelle
//!   non topmost e ce la tiene anche disattivata; `SWP_NOACTIVATE` non la attiva.
//! - `SetForegroundWindow` (nf-winuser-setforegroundwindow): il sistema limita chi può portare una
//!   finestra in primo piano (processo in primo piano, ultimo input ricevuto, timeout del blocco…)
//!   e può rifiutare anche quando le condizioni ci sono; restituisce zero se non l'ha portata
//!   davanti. Per questo si prova una volta sola e si controlla con `GetForegroundWindow` (D17).
//! - `GetForegroundWindow` (nf-winuser-getforegroundwindow): la finestra in primo piano; può essere
//!   NULL mentre una finestra perde l'attivazione (allora `con-tastiera` resta falso).
//! - `SetWindowLongPtrW` (nf-winuser-setwindowlongptrw), `GWL_EXSTYLE`: alcuni dati sono in cache e
//!   il cambio vale solo dopo `SetWindowPos` (qui con `SWP_FRAMECHANGED`, la prima volta).
//! - `RegisterClassW` (nf-winuser-registerclassw): zero se fallisce; le classi registrate da un exe
//!   si tolgono all'uscita (la classe del fondo si registra una volta e resta).
//! - `CreateWindowExW` (nf-winuser-createwindowexw): NULL se fallisce; la classe dev'essere del
//!   modulo che crea la finestra (`GetModuleHandleW(NULL)` per entrambe); `WS_EX_NOACTIVATE` non
//!   basta contro l'attivazione al clic: serve `WM_MOUSEACTIVATE` (vedi sotto).
//! - `MonitorFromWindow` (nf-winuser-monitorfromwindow), con `MONITOR_DEFAULTTONEAREST`: il monitor
//!   che interseca di più la finestra, o il più vicino; per una finestra ridotta usa il rettangolo di
//!   prima. `GetMonitorInfoW` (nf-winuser-getmonitorinfow): `cbSize` da impostare prima; `rcMonitor`
//!   è il monitor intero (il velo lo copre tutto, barra compresa).
//! - Extended Window Styles: `WS_EX_TOOLWINDOW` (né barra delle applicazioni né Alt+Tab),
//!   `WS_EX_NOACTIVATE` (un clic non la porta in primo piano), `WS_EX_LAYERED`, `WS_EX_TOPMOST`
//!   (si cambia con `SetWindowPos`). Il fondo NON ha `WS_EX_TRANSPARENT`: prende i clic e li ferma.
//! - `SetLayeredWindowAttributes` (nf-winuser-setlayeredwindowattributes): `LWA_ALPHA` con l'alfa
//!   costante (0 trasparente, 255 opaca); il colore è un `COLORREF` (0x00BBGGRR).
//! - `WM_MOUSEACTIVATE` (inputdev/wm-mouseactivate): `MA_NOACTIVATEANDEAT` non attiva e scarta il
//!   clic: un clic sul fondo non fa nulla e non lo porta sopra la card.
//! - `DestroyWindow` (nf-winuser-destroywindow): manda `WM_DESTROY`/`WM_NCDESTROY` subito e va
//!   chiamata dal thread che ha creato la finestra (il thread dell'interfaccia).
//! - `SetTimer` (nf-winuser-settimer): finestra del thread chiamante, id non zero; senza
//!   `TIMERPROC` il sistema mette `WM_TIMER` nella coda e `DispatchMessage` lo porta alla
//!   procedura della finestra; zero se il timer non nasce. `WM_TIMER` (winmsg/wm-timer): messaggio
//!   a bassa priorità, generato solo con la coda senza messaggi più urgenti; si risponde zero.
//!   `KillTimer` (nf-winuser-killtimer): non toglie i `WM_TIMER` già in coda (innocui: il
//!   sorvegliante è già fermo).
//!
//! Non rilette oggi, usate come nello spike di G3.0 (`scratchpad\prova-velo`) e senza contratti
//! nuovi: `GetModuleHandleW(NULL)`, `LoadCursorW(IDC_ARROW)`, `CreateSolidBrush`,
//! `ShowWindow(SW_SHOWNOACTIVATE)`, `GetWindowLongPtrW`, `GetWindowRect`, `DeleteObject`.
//!
//! Letto nei sorgenti di winit 0.30.13 (16/12/2026, revisione G3.4): `set_enabled_buttons` cambia i
//! flag e `apply_diff` riscrive `GWL_STYLE` **e** `GWL_EXSTYLE` dai flag (per questo
//! `WS_EX_TOOLWINDOW` si aggiunge dopo); la riduzione a icona arriva come `Resized` col
//! `WM_SIZE` a 0 × 0; su Windows `Occluded` non c'è.

use crate::finestre::RettangoloFisico;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// D28: senza battito per tanto tempo sveglio l'interfaccia è bloccata e isola si chiude.
pub const BLOCCO_MASSIMO: Duration = Duration::from_secs(10);

/// Un salto fra due giri del sorvegliante più lungo di questo è una sospensione del PC: un thread
/// che dorme al più 250 ms non resta fermo 2 s se il PC è sveglio.
pub const SALTO_SOSPENSIONE: Duration = Duration::from_secs(2);

/// Il giro più lungo del sorvegliante (più corto con un limite piccolo, come nei test).
const GIRO_MASSIMO: Duration = Duration::from_millis(250);

/// Il nome della voce oltre questi caratteri si accorcia con «…» (la lista ha nomi corti; le parole
/// dell'utente possono essere lunghe).
pub const NOME_MAX: usize = 40;

/// Il titolo della card (`title` di `ui/velo.slint`): il gancio degli attributi di winit in
/// `main.rs` la riconosce e la mostra senza attivarla (m5 di G3.4: il primo piano si prova una
/// volta sola, in `quando_pronta`, D17).
pub const TITOLO: &str = "Pausa del Focus";

/// La card della variante B, in pixel logici (come `width`/`height` di `ui/velo.slint`).
pub const LARGHEZZA_CARD: i32 = 420;
pub const ALTEZZA_CARD: i32 = 440;

/// Il colore del fondo, `(r, g, b)`: il token `Tema.nero` (lo controlla un test sul tema).
pub const FONDO_RGB: (u8, u8, u8) = (0, 0, 0);
/// L'alfa costante del fondo: `Tema.velo-alfa` (0,94) × 255, arrotondato.
pub const ALFA_FONDO: u8 = 240;

// Gli stili estesi del fondo (Extended Window Styles), coi valori della documentazione: qui come
// numeri perché la parte pura si prova anche fuori da Windows; su Windows un test li confronta con
// `windows-sys`.
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

/// Titolo e testo di «Apri comunque»: «Stai aprendo YouTube» e «Apri YouTube comunque · 4» mentre
/// il respiro conta, «Apri YouTube comunque (5 min)» a respiro finito (`secondi_rimasti` = 0). C21:
/// `permesso_min` sono i minuti fissati all'apertura del velo.
pub fn testi(nome: &str, secondi_rimasti: u32, permesso_min: u32) -> (String, String) {
    let nome: String = if nome.chars().count() > NOME_MAX {
        nome.chars().take(NOME_MAX - 1).chain(['…']).collect()
    } else {
        nome.to_owned()
    };
    let comunque = if secondi_rimasti > 0 {
        format!("Apri {nome} comunque · {secondi_rimasti}")
    } else {
        format!("Apri {nome} comunque ({permesso_min} min)")
    };
    (format!("Stai aprendo {nome}"), comunque)
}

/// La parte pura del sorvegliante: l'interfaccia è bloccata se dall'ultimo battito sono passati
/// almeno `limite` di tempo sveglio (i due istanti in millisecondi svegli).
pub fn bloccata(ultimo_battito_ms: u64, adesso_ms: u64, limite: Duration) -> bool {
    adesso_ms.saturating_sub(ultimo_battito_ms) >= limite.as_millis() as u64
}

/// Il tempo sveglio fra due giri del sorvegliante: quello trascorso, o zero se è un salto da
/// sospensione (più di `SALTO_SOSPENSIONE`).
pub fn passo_sveglio(trascorso: Duration) -> Duration {
    if trascorso > SALTO_SOSPENSIONE {
        Duration::ZERO
    } else {
        trascorso
    }
}

/// Il `COLORREF` del fondo (0x00BBGGRR).
pub fn colore_fondo() -> u32 {
    let (r, g, b) = FONDO_RGB;
    u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
}

/// Gli stili estesi del fondo: a strati (alfa costante), mai attivo, niente barra, sempre sopra;
/// senza `WS_EX_TRANSPARENT` (prende i clic: il velo ferma i clic sull'app sotto).
pub fn stili_fondo() -> u32 {
    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST
}

/// L'angolo in alto a sinistra della card larga `larghezza` × `altezza` pixel fisici al centro del
/// `monitor`.
pub fn posizione_card(monitor: RettangoloFisico, larghezza: i32, altezza: i32) -> (i32, i32) {
    (monitor.x + (monitor.larghezza - larghezza) / 2, monitor.y + (monitor.altezza - altezza) / 2)
}

// I messaggi che la procedura del fondo tratta (Winuser.h), come numeri per la parte pura; su
// Windows un test li confronta con `windows-sys`.
const WM_CLOSE: u32 = 0x0010;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_TIMER: u32 = 0x0113;
const MA_NOACTIVATEANDEAT: isize = 4;

/// La procedura del fondo senza Win32: `Some(risultato)` per i messaggi suoi, `None` per quelli
/// della procedura di serie.
pub fn al_messaggio_fondo(msg: u32, battito: &AtomicU64) -> Option<isize> {
    match msg {
        // Il battito (I1 di G3.4): il solo timer del fondo è quello del battito.
        WM_TIMER => {
            battito.fetch_add(1, Ordering::Relaxed);
            Some(0)
        }
        // Il clic non attiva il fondo e si scarta: non passa sopra la card né arriva all'app sotto.
        WM_MOUSEACTIVATE => Some(MA_NOACTIVATEANDEAT),
        // Non si chiude da solo: lo distrugge solo `VeloVero`, insieme alla card.
        WM_CLOSE => Some(0),
        _ => None,
    }
}

/// La card è stata ridotta a icona (winit la riporta come `Resized` a 0 × 0).
pub fn card_ridotta(larghezza: u32, altezza: u32) -> bool {
    larghezza == 0 || altezza == 0
}

/// I secondi interi che mancano alla fine del `respiro` dopo `passato` (arrotondati in su: «· 5»
/// appena aperto, «· 1» nell'ultimo secondo, 0 alla fine).
pub fn secondi_rimasti(respiro: Duration, passato: Duration) -> u32 {
    let resto = respiro.saturating_sub(passato);
    let secondi = resto.as_secs() + u64::from(resto.subsec_nanos() > 0);
    u32::try_from(secondi).unwrap_or(u32::MAX)
}

/// Fondo e card vivono e muoiono insieme: chi tiene la coppia non può chiudere l'uno senza l'altra
/// (nessun fondo orfano sopra il desktop, nessuna card senza il fondo).
pub struct Coppia<C, F> {
    pub card: C,
    /// Muore con la coppia. Il trattino basso: fuori da Windows (nei test) nessuno lo legge; su
    /// Windows `VeloVero` ci ferma il battito al congedo.
    pub _fondo: F,
}

/// Il thread «sorvegliante», vivo solo a velo aperto (D28). `Drop` lo ferma e lo aspetta.
pub struct Sorvegliante {
    ferma: Arc<AtomicBool>,
    filo: Option<JoinHandle<()>>,
}

impl Sorvegliante {
    /// Guarda `battito`, un contatore che sale a ogni battito dell'interfaccia: in produzione il
    /// `WM_TIMER` del fondo (I1 di G3.4: la pompa dei messaggi gira anche nei cicli modali di
    /// Windows, i timer di Slint no), nei test il test. Se non sale per `limite` di tempo sveglio
    /// chiama `alla_fine` (in produzione `BLOCCO_MASSIMO` e l'uscita; C22: nei test una `fn` finta,
    /// mai `process::exit`), al più una volta, poi il thread finisce.
    pub fn avvia_con(limite: Duration, battito: Arc<AtomicU64>, alla_fine: fn()) -> Sorvegliante {
        let ferma = Arc::new(AtomicBool::new(false));
        let giro = GIRO_MASSIMO.min(limite / 4).max(Duration::from_millis(1));
        let (b, f) = (battito, ferma.clone());
        let filo = std::thread::Builder::new()
            .name("sorvegliante".into())
            .spawn(move || {
                // Il tempo sveglio dall'avvio (ms) e quello dell'ultimo battito visto.
                let (mut sveglio, mut al_battito) = (0u64, 0u64);
                let mut visto = b.load(Ordering::Relaxed);
                let mut prima = Instant::now();
                loop {
                    // Si sveglia prima se il `Drop` lo chiama (unpark).
                    std::thread::park_timeout(giro);
                    if f.load(Ordering::Relaxed) {
                        return;
                    }
                    let ora = Instant::now();
                    sveglio += passo_sveglio(ora.saturating_duration_since(prima)).as_millis() as u64;
                    prima = ora;
                    let adesso = b.load(Ordering::Relaxed);
                    if adesso != visto {
                        visto = adesso;
                        al_battito = sveglio;
                    }
                    if bloccata(al_battito, sveglio, limite) {
                        alla_fine();
                        return;
                    }
                }
            });
        if let Err(e) = &filo {
            // Senza sorvegliante il velo resta usabile e `VELO_MASSIMO` lo chiude comunque (T1).
            eprintln!("sorvegliante del velo non avviato: {e}");
        }
        Sorvegliante { ferma, filo: filo.ok() }
    }
}

impl Drop for Sorvegliante {
    fn drop(&mut self) {
        self.ferma.store(true, Ordering::Relaxed);
        if let Some(filo) = self.filo.take() {
            filo.thread().unpark();
            let _ = filo.join();
        }
    }
}

#[cfg(windows)]
pub use vero::VeloVero;

/// Il velo vero (solo Windows): fondo Win32 e card Slint. Mai creato nei test (vincolo a): lo
/// costruisce solo `main.rs`.
#[cfg(windows)]
mod vero {
    use super::{
        al_messaggio_fondo, card_ridotta, colore_fondo, posizione_card, secondi_rimasti, stili_fondo, testi, Coppia,
        Sorvegliante, ALFA_FONDO, ALTEZZA_CARD, BLOCCO_MASSIMO, LARGHEZZA_CARD,
    };
    use crate::finestre::{self, RettangoloFisico};
    use crate::moduli::guardiano::Finestra;
    use crate::ponte::con_guardiano::MostraVelo;
    use crate::ponte::Ponte;
    use crate::Velo;
    use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
    use slint::ComponentHandle;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicU64;
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTOPRIMARY,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
        KillTimer, LoadCursorW, RegisterClassW, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SW_SHOWNOACTIVATE, WNDCLASSW,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    /// Gli occhi contenti dopo «Torna indietro» restano tanto, poi la coppia si distrugge.
    const CONGEDO: Duration = Duration::from_millis(260);
    /// Il conto di «Apri comunque» (timer di Slint), solo a velo aperto.
    const CONTO: Duration = Duration::from_secs(1);
    /// Il battito per il sorvegliante: il `WM_TIMER` del fondo, ogni secondo, solo a velo aperto.
    const ID_BATTITO: usize = 1;
    const BATTITO_MS: u32 = 1000;
    /// Quanto aspettare la finestra winit della card (nasce al giro del ciclo eventi), a passi.
    const PASSO_ATTESA: Duration = Duration::from_millis(10);
    const ATTESE_MASSIME: u32 = 300;

    /// `diagnosi.log`, per la riga del sorvegliante (che è una `fn`, senza stato).
    static DIAGNOSI: OnceLock<PathBuf> = OnceLock::new();

    /// Il battito dell'interfaccia (I1 di G3.4): lo fa salire il `WM_TIMER` del fondo, smistato dalla
    /// pompa dei messaggi del thread dell'interfaccia; anche dentro i cicli modali di Windows (menu
    /// della tray, menu di sistema, trascinamento), dove i timer di Slint non scattano. Un thread
    /// bloccato davvero non smista nulla e il battito si ferma. Lo legge il sorvegliante.
    static BATTITO_FONDO: OnceLock<Arc<AtomicU64>> = OnceLock::new();

    fn battito_fondo() -> &'static Arc<AtomicU64> {
        BATTITO_FONDO.get_or_init(|| Arc::new(AtomicU64::new(0)))
    }

    /// D28, in produzione: una riga senza titoli in `diagnosi.log`, poi isola si chiude e il velo
    /// muore col processo (T2). Gira sul thread del sorvegliante: niente Slint, niente ponte.
    fn interfaccia_bloccata() {
        if let Some(file) = DIAGNOSI.get() {
            let ora = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let riga = format!("{ora} velo_interfaccia_bloccata=1 blocco_s={} uscita=1", BLOCCO_MASSIMO.as_secs());
            let _ = crate::diagnosi::scrivi(file, &riga, crate::diagnosi::TETTO);
        }
        std::process::exit(1);
    }

    /// Il monitor intero (`rcMonitor`) su cui sta `finestra` (D23); se la finestra non c'è più, il
    /// principale.
    fn rettangolo_del_monitor(finestra: isize) -> RettangoloFisico {
        fn rettangolo(r: RECT) -> RettangoloFisico {
            RettangoloFisico { x: r.left, y: r.top, larghezza: r.right - r.left, altezza: r.bottom - r.top }
        }
        for (hwnd, modo) in [(finestra, MONITOR_DEFAULTTONEAREST), (0, MONITOR_DEFAULTTOPRIMARY)] {
            // SAFETY: MonitorFromWindow accetta qualunque hwnd (anche non più valido) e non scrive
            // nulla; `info` è locale con `cbSize` impostato come chiede GetMonitorInfoW.
            unsafe {
                let monitor = MonitorFromWindow(hwnd, modo);
                let mut info: MONITORINFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if monitor != 0 && GetMonitorInfoW(monitor, &mut info) != 0 {
                    return rettangolo(info.rcMonitor);
                }
            }
        }
        RettangoloFisico { x: 0, y: 0, larghezza: 1920, altezza: 1080 }
    }

    /// La procedura del fondo (la decisione è in `al_messaggio_fondo`, provata): un clic non lo
    /// attiva e si scarta, `WM_CLOSE` si ignora (lo distrugge solo `VeloVero`, insieme alla card),
    /// `WM_TIMER` batte. Non tocca nessun `RefCell` e non può andare in panico.
    unsafe extern "system" fn procedura_fondo(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match al_messaggio_fondo(msg, battito_fondo()) {
            Some(r) => r,
            // SAFETY: inoltro dei parametri ricevuti alla procedura di serie.
            None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn largo(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// Il fondo Win32: a tinta unita (il pennello della classe, `WM_ERASEBKGND` di serie), alfa
    /// costante, nessun disegno di Skia. Si distrugge col `Drop`.
    struct Fondo(HWND);

    impl Fondo {
        fn crea(r: RettangoloFisico) -> Option<Fondo> {
            thread_local!(static CLASSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
            let classe = largo("IsolaVeloFondo");
            // SAFETY: classe e finestra del thread dell'interfaccia; le stringhe vivono per tutta la
            // chiamata; la classe si registra una volta (il pennello resta suo per sempre; se la
            // registrazione fallisce si cancella, m1 di G3.4).
            unsafe {
                let modulo = GetModuleHandleW(std::ptr::null());
                if !CLASSE.with(|c| c.get()) {
                    let pennello = CreateSolidBrush(colore_fondo());
                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(procedura_fondo),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: modulo,
                        hIcon: 0,
                        hCursor: LoadCursorW(0, IDC_ARROW),
                        hbrBackground: pennello,
                        lpszMenuName: std::ptr::null(),
                        lpszClassName: classe.as_ptr(),
                    };
                    if RegisterClassW(&wc) == 0 {
                        if pennello != 0 {
                            DeleteObject(pennello);
                        }
                        return None;
                    }
                    CLASSE.with(|c| c.set(true));
                }
                let titolo = largo("");
                let hwnd = CreateWindowExW(
                    stili_fondo(),
                    classe.as_ptr(),
                    titolo.as_ptr(),
                    WS_POPUP,
                    r.x,
                    r.y,
                    r.larghezza,
                    r.altezza,
                    0,
                    0,
                    modulo,
                    std::ptr::null(),
                );
                if hwnd == 0 {
                    return None;
                }
                // Senza il battito il sorvegliante chiuderebbe isola: niente timer, niente velo.
                if SetTimer(hwnd, ID_BATTITO, BATTITO_MS, None) == 0 {
                    DestroyWindow(hwnd);
                    return None;
                }
                SetLayeredWindowAttributes(hwnd, 0, ALFA_FONDO, LWA_ALPHA);
                // Nasce nascosto: lo mostra `mostra`, solo dopo che la card è nata (M2 della
                // revisione finale: una card che non nasce non fa lampeggiare il monitor).
                Some(Fondo(hwnd))
            }
        }

        /// Mostra il fondo senza attivarlo. Sotto la card: `centra` (in `quando_pronta`) porta poi
        /// la card in cima ai topmost.
        fn mostra(&self) {
            // SAFETY: finestra nostra, viva, di questo thread.
            unsafe {
                ShowWindow(self.0, SW_SHOWNOACTIVATE);
            }
        }

        /// Ferma il battito (il timer muore comunque con `DestroyWindow`; qui per il congedo).
        fn ferma_battito(&self) {
            // SAFETY: timer e finestra nostri, di questo thread.
            unsafe {
                KillTimer(self.0, ID_BATTITO);
            }
        }
    }

    impl Drop for Fondo {
        fn drop(&mut self) {
            // SAFETY: finestra creata da questo thread (DestroyWindow lo richiede); dopo, l'hwnd non
            // si usa più. I messaggi che manda vanno a `procedura_fondo`, che non tocca stato.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    /// Il velo aperto: la coppia (card e fondo, che batte), il conto e il sorvegliante.
    struct Aperto {
        coppia: Coppia<Velo, Fondo>,
        nome: String,
        permesso_min: u32,
        conto: slint::Timer,
        sorvegliante: Option<Sorvegliante>,
    }

    impl Aperto {
        /// Fermi battito, conto e sorvegliante: a velo chiuso (anche durante il congedo) nessun
        /// thread.
        fn ferma(&mut self) {
            self.conto.stop();
            self.sorvegliante = None;
            self.coppia._fondo.ferma_battito();
        }
    }

    impl Drop for Aperto {
        fn drop(&mut self) {
            // Poi i campi: la card (componente lasciato → finestra distrutta) e il fondo.
            let _ = self.coppia.card.hide();
        }
    }

    /// Il `MostraVelo` di produzione. Un velo alla volta: `apri` lascia quello di prima (anche nel
    /// congedo di 260 ms).
    pub struct VeloVero {
        aperto: RefCell<Option<Aperto>>,
        /// Il congedo dopo «Torna indietro»: tiene la coppia per `CONGEDO`, poi la lascia.
        congedo: RefCell<Option<slint::Timer>>,
    }

    impl VeloVero {
        /// `cartella`: quella della configurazione (per `diagnosi.log`).
        pub fn nuovo(cartella: &Path) -> VeloVero {
            let _ = DIAGNOSI.set(cartella.join(crate::diagnosi::FILE));
            VeloVero { aperto: RefCell::new(None), congedo: RefCell::new(None) }
        }

        /// Lascia il velo aperto e il congedo, fuori dai prestiti (`DestroyWindow` e `hide` fanno
        /// girare i messaggi).
        fn lascia(&self) {
            let aperto = self.aperto.borrow_mut().take();
            let congedo = self.congedo.borrow_mut().take();
            drop(aperto);
            drop(congedo);
        }
    }

    impl Drop for VeloVero {
        fn drop(&mut self) {
            self.lascia();
        }
    }

    /// I callback della card non chiamano il ponte dentro di sé: chiudere il velo distrugge la card,
    /// e non la si distrugge mentre esegue un suo callback. Si rimanda al giro dopo.
    fn rimanda(f: fn(&Ponte)) {
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(p) = crate::ponte::ponte() {
                f(&p);
            }
        });
    }

    /// Porta la card al centro del monitor, sopra il fondo, e scrive la scala nel tema. `stile`:
    /// solo la prima volta, dopo il cambio di stile (`SWP_FRAMECHANGED`); ai ricentri no, perché
    /// non generi un altro ridimensionamento.
    fn centra(card: &Velo, monitor: RettangoloFisico, stile: bool) {
        let Some(hwnd) = finestre::maniglia(card.window()) else { return };
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: hwnd della card, viva, di questo thread; `r` è locale.
        unsafe {
            if GetWindowRect(hwnd, &mut r) == 0 {
                return;
            }
        }
        let (x, y) = posizione_card(monitor, r.right - r.left, r.bottom - r.top);
        let cornice = if stile { SWP_FRAMECHANGED } else { 0 };
        // SAFETY: come sopra; nessun prestito di `VeloVero` è aperto qui.
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | cornice);
        }
        finestre::scrivi_scala(&card.global::<crate::Tema>(), card.window().scale_factor());
    }

    /// La finestra winit della card esiste (al giro del ciclo eventi): stili, posto, primo piano.
    /// Se non nasce entro 3 s il velo si chiude senza scelta (nessun fondo che resta lì da solo).
    fn quando_pronta(debole: slint::Weak<Velo>, monitor: RettangoloFisico, tentativi: u32) {
        let Some(card) = debole.upgrade() else { return };
        let Some(hwnd) = finestre::maniglia(card.window()) else {
            if tentativi >= ATTESE_MASSIME {
                rimanda(|p| p.guardiano_chiudi_senza_scelta());
            } else {
                slint::Timer::single_shot(PASSO_ATTESA, move || quando_pronta(debole, monitor, tentativi + 1));
            }
            return;
        };
        // I2 di G3.4: la card non si riduce a icona (né si ingrandisce), così il fondo non resta
        // orfano; resta solo la chiusura (Alt+F4 = «Torna indietro»). Con l'API di winit, che
        // ricalcola gli stili dai suoi flag e **riscrive anche quelli estesi**: per questo prima,
        // e `WS_EX_TOOLWINDOW` dopo.
        card.window().with_winit_window(|w| w.set_enabled_buttons(winit::window::WindowButtons::CLOSE));
        // SAFETY: hwnd della card, viva, di questo thread. WS_EX_TOOLWINDOW: fuori da Alt+Tab
        // (la barra la toglie già il gancio di winit, `with_skip_taskbar`); `SWP_FRAMECHANGED` in
        // `centra` applica lo stile cambiato. Il topmost lo dà `SetWindowPos` (`HWND_TOPMOST`).
        unsafe {
            let stili = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (stili | WS_EX_TOOLWINDOW) as isize);
        }
        // Monitor con un'altra scala: winit ridimensiona la card al cambio di DPI, e si ricentra.
        // Registrato prima del primo spostamento, che può essere proprio quello che cambia scala.
        // Ridotta comunque a icona (Win+M e simili, `Resized` a 0 × 0): si chiude tutto il velo.
        let debole = card.as_weak();
        card.window().on_winit_window_event(move |_, evento| {
            match evento {
                winit::event::WindowEvent::Resized(d) if card_ridotta(d.width, d.height) => {
                    rimanda(|p| p.guardiano_chiudi_senza_scelta());
                }
                winit::event::WindowEvent::Resized(_) | winit::event::WindowEvent::ScaleFactorChanged { .. } => {
                    let debole = debole.clone();
                    slint::Timer::single_shot(Duration::ZERO, move || {
                        if let Some(card) = debole.upgrade() {
                            centra(&card, monitor, false);
                        }
                    });
                }
                _ => {}
            }
            EventResult::Propagate
        });
        centra(&card, monitor, true);
        // D17: il primo piano si prova una volta sola e si controlla; senza, niente tastiera.
        // SAFETY: chiamate su una finestra nostra viva; nessun prestito aperto.
        let tastiera = unsafe { SetForegroundWindow(hwnd) != 0 && GetForegroundWindow() == hwnd };
        card.set_con_tastiera(tastiera);
    }

    impl MostraVelo for VeloVero {
        fn apri(&self, nome: &str, finestra: &Finestra, respiro: Duration, permesso: Duration) -> bool {
            self.lascia();
            let monitor = rettangolo_del_monitor(finestra.hwnd);
            // Prima il fondo (nascosto), poi la card; il fondo si mostra solo a card nata (M2 della
            // revisione finale). Senza l'uno o l'altra niente velo: nulla copre il desktop, nemmeno
            // per un lampo (il fondo locale, mai mostrato, si distrugge) e `false` dice al ponte di
            // non contare e di non riprovare subito (m1 di G3.4).
            let Some(fondo) = Fondo::crea(monitor) else {
                eprintln!("velo: fondo non creato");
                return false;
            };
            let card = match Velo::new() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("velo: card non creata: {e}");
                    return false;
                }
            };
            let permesso_min = u32::try_from(permesso.as_secs() / 60).unwrap_or(u32::MAX);
            let (titolo, comunque) = testi(nome, secondi_rimasti(respiro, Duration::ZERO), permesso_min);
            card.set_titolo(titolo.into());
            card.set_testo_comunque(comunque.into());
            card.set_respiro_ms(i32::try_from(respiro.as_millis()).unwrap_or(i32::MAX));
            card.set_movimento_ridotto(crate::sistema::movimento::ridotto());
            card.on_indietro(|| rimanda(|p| p.guardiano_indietro()));
            card.on_comunque(|| rimanda(|p| p.guardiano_comunque()));
            // Alt+F4 o la chiusura dal sistema: la via innocua, e la coppia si chiude insieme.
            card.window().on_close_requested(|| {
                rimanda(|p| p.guardiano_indietro());
                slint::CloseRequestResponse::KeepWindowShown
            });
            // Nasce fuori dallo schermo: si vede solo quando è al centro del monitor giusto.
            card.window().set_position(slint::PhysicalPosition::new(-32000, -32000));
            card.window().set_size(slint::LogicalSize::new(LARGHEZZA_CARD as f32, ALTEZZA_CARD as f32));
            if let Err(e) = card.show() {
                eprintln!("velo: card non mostrata: {e}");
                return false;
            }
            fondo.mostra();
            let sorvegliante = Sorvegliante::avvia_con(BLOCCO_MASSIMO, battito_fondo().clone(), interfaccia_bloccata);
            let conto = slint::Timer::default();
            let (c, dal, voce) = (card.as_weak(), Instant::now(), nome.to_owned());
            conto.start(slint::TimerMode::Repeated, CONTO, move || {
                // Il conto di «Apri comunque» finché il ponte non dice che il respiro è finito.
                if let Some(c) = c.upgrade().filter(|c| !c.get_comunque_attivo()) {
                    let testo = testi(&voce, secondi_rimasti(respiro, dal.elapsed()).max(1), permesso_min).1;
                    if c.get_testo_comunque() != testo.as_str() {
                        c.set_testo_comunque(testo.into());
                    }
                }
            });
            let debole = card.as_weak();
            *self.aperto.borrow_mut() = Some(Aperto {
                coppia: Coppia { card, _fondo: fondo },
                nome: nome.to_owned(),
                permesso_min,
                conto,
                sorvegliante: Some(sorvegliante),
            });
            slint::Timer::single_shot(Duration::ZERO, move || quando_pronta(debole, monitor, 0));
            true
        }

        fn respiro_finito(&self) {
            let Some((card, nome, minuti)) =
                self.aperto.borrow().as_ref().map(|a| (a.coppia.card.clone_strong(), a.nome.clone(), a.permesso_min))
            else {
                return;
            };
            card.set_testo_comunque(testi(&nome, 0, minuti).1.into());
            card.set_comunque_attivo(true);
        }

        fn chiudi(&self, contento: bool) {
            // Senza scelta (permesso bloccante, uscita…): via tutto subito, anche un congedo in corso
            // (m2 di G3.4: mai sopra un permesso, nemmeno per 260 ms).
            if !contento {
                self.lascia();
                return;
            }
            let Some(mut aperto) = self.aperto.borrow_mut().take() else { return };
            // Subito: niente battito né sorvegliante a velo chiuso, anche durante il congedo.
            aperto.ferma();
            aperto.coppia.card.set_contento(true);
            let mut tenuto = Some(aperto);
            let congedo = slint::Timer::default();
            congedo.start(slint::TimerMode::SingleShot, CONGEDO, move || drop(tenuto.take()));
            let prima = self.congedo.borrow_mut().replace(congedo);
            drop(prima);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Spec §8.1, C21: titolo e «Apri comunque» col conto, poi coi minuti; un nome lungo si
    /// accorcia a 40 caratteri con «…».
    #[test]
    fn testi_del_velo() {
        assert_eq!(testi("YouTube", 4, 5), ("Stai aprendo YouTube".to_string(), "Apri YouTube comunque · 4".to_string()));
        assert_eq!(testi("YouTube", 0, 5).1, "Apri YouTube comunque (5 min)");
        assert_eq!(testi("Discord", 0, 15).1, "Apri Discord comunque (15 min)");
        let lungo = "a".repeat(60);
        let (titolo, comunque) = testi(&lungo, 3, 5);
        let corto = format!("{}…", "a".repeat(39));
        assert_eq!(corto.chars().count(), 40);
        assert_eq!(titolo, format!("Stai aprendo {corto}"));
        assert_eq!(comunque, format!("Apri {corto} comunque · 3"));
        // Esattamente 40 resta com'è; i caratteri non ASCII contano uno.
        let quaranta = "è".repeat(40);
        assert_eq!(testi(&quaranta, 0, 5).0, format!("Stai aprendo {quaranta}"));
    }

    /// Il conto di «Apri comunque»: 5 appena aperto (respiro di 5 s), 1 nell'ultimo secondo, poi 0.
    #[test]
    fn conto_del_respiro() {
        let cinque = Duration::from_secs(5);
        assert_eq!(secondi_rimasti(cinque, Duration::ZERO), 5);
        assert_eq!(secondi_rimasti(cinque, Duration::from_millis(1)), 5);
        assert_eq!(secondi_rimasti(cinque, Duration::from_millis(1000)), 4);
        assert_eq!(secondi_rimasti(cinque, Duration::from_millis(4500)), 1);
        assert_eq!(secondi_rimasti(cinque, cinque), 0);
        assert_eq!(secondi_rimasti(cinque, Duration::from_secs(9)), 0);
    }

    /// D28: 9,999 s senza battito vanno bene, 10 s no.
    #[test]
    fn sorvegliante_decide() {
        assert!(!bloccata(0, 9_999, BLOCCO_MASSIMO));
        assert!(bloccata(0, 10_000, BLOCCO_MASSIMO));
        assert!(!bloccata(5_000, 14_999, BLOCCO_MASSIMO));
        // Un battito «dal futuro» (giri sfasati) non è un blocco.
        assert!(!bloccata(20_000, 10_000, BLOCCO_MASSIMO));
    }

    /// Dubbio 6 di G3.3: un salto da sospensione (un'ora fra due giri) conta zero tempo sveglio,
    /// quindi alla ripresa l'interfaccia non risulta bloccata; un giro normale conta tutto.
    #[test]
    fn la_sospensione_non_conta() {
        assert_eq!(passo_sveglio(Duration::from_millis(250)), Duration::from_millis(250));
        assert_eq!(passo_sveglio(SALTO_SOSPENSIONE), SALTO_SOSPENSIONE);
        assert_eq!(passo_sveglio(Duration::from_secs(3600)), Duration::ZERO);
        // 8 s svegli dall'ultimo battito, poi un'ora di sospensione: non bloccata.
        let sveglio = 8_000 + passo_sveglio(Duration::from_secs(3600)).as_millis() as u64;
        assert!(!bloccata(0, sveglio, BLOCCO_MASSIMO));
    }

    static CHIAMATE_SENZA_BATTITI: AtomicUsize = AtomicUsize::new(0);
    fn finto_senza_battiti() {
        CHIAMATE_SENZA_BATTITI.fetch_add(1, Ordering::SeqCst);
    }

    static CHIAMATE_COI_BATTITI: AtomicUsize = AtomicUsize::new(0);
    fn finto_coi_battiti() {
        CHIAMATE_COI_BATTITI.fetch_add(1, Ordering::SeqCst);
    }

    /// C22: senza battiti la `fn` finta si chiama una volta entro 1,5 s (limite 600 ms); con un
    /// battito ogni 100 ms per 1,2 s mai (m4 di G3.4: margine largo per la CI carica); il `Drop`
    /// chiude il thread entro 500 ms. Il battito è un contatore di fuori (I1 di G3.4: in produzione
    /// lo fa salire il `WM_TIMER` del fondo, qui il test).
    #[test]
    fn sorvegliante_chiama_alla_fine() {
        let limite = Duration::from_millis(600);
        let s = Sorvegliante::avvia_con(limite, Arc::new(AtomicU64::new(0)), finto_senza_battiti);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(CHIAMATE_SENZA_BATTITI.load(Ordering::SeqCst), 1, "una volta, entro 1,5 s");
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(CHIAMATE_SENZA_BATTITI.load(Ordering::SeqCst), 1, "una volta sola");
        drop(s);

        let battito = Arc::new(AtomicU64::new(0));
        let s = Sorvegliante::avvia_con(limite, battito.clone(), finto_coi_battiti);
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(100));
            battito.fetch_add(1, Ordering::Relaxed);
        }
        assert_eq!(CHIAMATE_COI_BATTITI.load(Ordering::SeqCst), 0, "coi battiti mai");
        let t = Instant::now();
        drop(s);
        assert!(t.elapsed() < Duration::from_millis(500), "il Drop ferma il thread: {:?}", t.elapsed());
        assert_eq!(CHIAMATE_COI_BATTITI.load(Ordering::SeqCst), 0);
    }

    /// Il colore del fondo è quello del tema: `Tema.nero` con l'alfa `Tema.velo-alfa`; il COLORREF
    /// è in ordine BGR.
    #[test]
    fn fondo_dal_tema() {
        let tema = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/tema.slint")).expect("tema.slint");
        let valore = |nome: &str| {
            let cerca = format!("{nome}: ");
            let i = tema.find(&cerca).unwrap_or_else(|| panic!("token {nome}")) + cerca.len();
            tema[i..].split(';').next().unwrap_or("").trim().to_string()
        };
        let (r, g, b) = FONDO_RGB;
        assert_eq!(valore("out property <color> nero"), format!("#{r:02x}{g:02x}{b:02x}"));
        let alfa: f32 = valore("out property <float> velo-alfa").parse().expect("velo-alfa");
        assert_eq!(ALFA_FONDO, (alfa * 255.0).round() as u8);
        assert_eq!(colore_fondo(), u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16));
    }

    /// Il fondo è a strati, mai attivo, senza pulsante in barra e sempre sopra, e prende i clic (non
    /// è trasparente ai clic).
    #[test]
    fn stili_del_fondo() {
        let s = stili_fondo();
        assert_eq!(s, WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST);
        const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
        assert_eq!(s & WS_EX_TRANSPARENT, 0, "il fondo ferma i clic");
    }

    /// I numeri degli stili e dei messaggi sono quelli di `windows-sys`.
    #[cfg(windows)]
    #[test]
    fn stili_come_windows() {
        use windows_sys::Win32::UI::WindowsAndMessaging as w;
        assert_eq!((WS_EX_TOPMOST, WS_EX_TOOLWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE), (w::WS_EX_TOPMOST, w::WS_EX_TOOLWINDOW, w::WS_EX_LAYERED, w::WS_EX_NOACTIVATE));
        assert_eq!((WM_CLOSE, WM_MOUSEACTIVATE, WM_TIMER), (w::WM_CLOSE, w::WM_MOUSEACTIVATE, w::WM_TIMER));
        assert_eq!(MA_NOACTIVATEANDEAT, w::MA_NOACTIVATEANDEAT as isize);
    }

    /// I1 di G3.4: la procedura del fondo batte a ogni `WM_TIMER` (anche dentro i cicli modali di
    /// Windows, che smistano i messaggi), scarta il clic senza attivarsi, ignora `WM_CLOSE` e lascia
    /// il resto alla procedura di serie (`None`); solo il `WM_TIMER` tocca il battito.
    #[test]
    fn il_fondo_batte_al_timer() {
        let battito = AtomicU64::new(0);
        assert_eq!(al_messaggio_fondo(WM_TIMER, &battito), Some(0));
        assert_eq!(al_messaggio_fondo(WM_TIMER, &battito), Some(0));
        assert_eq!(battito.load(Ordering::Relaxed), 2);
        assert_eq!(al_messaggio_fondo(WM_MOUSEACTIVATE, &battito), Some(MA_NOACTIVATEANDEAT));
        assert_eq!(al_messaggio_fondo(WM_CLOSE, &battito), Some(0));
        const WM_PAINT: u32 = 0x000F;
        assert_eq!(al_messaggio_fondo(WM_PAINT, &battito), None);
        assert_eq!(battito.load(Ordering::Relaxed), 2);
    }

    /// I2 di G3.4: winit riporta la riduzione a icona come un `Resized` a 0 × 0 (`WM_SIZE` con
    /// `SIZE_MINIMIZED`): allora tutto il velo si chiude, niente fondo orfano.
    #[test]
    fn card_ridotta_chiude_il_velo() {
        assert!(card_ridotta(0, 0));
        assert!(card_ridotta(0, 440));
        assert!(card_ridotta(420, 0));
        assert!(!card_ridotta(420, 440));
        assert!(!card_ridotta(735, 770));
    }

    /// La card al centro del monitor, anche a sinistra del principale (coordinate negative) e a
    /// 175 % (735 × 770 fisici su 4K, come in G3.0).
    #[test]
    fn card_al_centro_del_monitor() {
        let m = RettangoloFisico { x: 0, y: 0, larghezza: 1920, altezza: 1080 };
        assert_eq!(posizione_card(m, 420, 440), (750, 320));
        let m = RettangoloFisico { x: -3840, y: 0, larghezza: 3840, altezza: 2160 };
        assert_eq!(posizione_card(m, 735, 770), (-3840 + 1552, 695));
        assert_eq!(posizione_card(RettangoloFisico { x: 0, y: 40, larghezza: 1366, altezza: 728 }, 420, 440), (473, 184));
    }

    /// Nessun fondo orfano: lasciata la coppia, card e fondo se ne vanno insieme.
    #[test]
    fn fondo_e_card_insieme() {
        use std::rc::Rc;
        struct Annota(&'static str, Rc<std::cell::RefCell<Vec<&'static str>>>);
        impl Drop for Annota {
            fn drop(&mut self) {
                self.1.borrow_mut().push(self.0);
            }
        }
        let note = Rc::new(std::cell::RefCell::new(Vec::new()));
        let coppia = Coppia { card: Annota("card", note.clone()), _fondo: Annota("fondo", note.clone()) };
        assert!(note.borrow().is_empty());
        assert_eq!(coppia.card.0, "card");
        drop(coppia);
        assert_eq!(*note.borrow(), ["card", "fondo"], "prima la card, poi il fondo");
    }
}
