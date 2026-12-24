//! Gli appunti di Windows per «Copia richiesta» dello storico (H1, Task 8; D24, spec §1.1): un
//! tratto (`Appunti`), il vero (`AppuntiWin`, solo Windows) e un finto per i test. Sono gli appunti
//! normali: copiare è un gesto di Paolo, nessun testo ci finisce da solo.
//!
//! Documentazione letta il 24/12/2026 (learn.microsoft.com):
//! - `OpenClipboard` (winuser.h): «If this parameter is NULL, the open clipboard is associated
//!   with the current task.» — «An application should call the CloseClipboard function after
//!   every successful call to OpenClipboard.» — «If an application calls OpenClipboard with hwnd
//!   set to NULL, EmptyClipboard sets the clipboard owner to NULL; this causes SetClipboardData
//!   to fail.» Per questo si apre con una finestra vera: una finestra di soli messaggi
//!   (`HWND_MESSAGE`), nata per la copia e distrutta subito dopo la chiusura degli appunti.
//! - `EmptyClipboard`: «Empties the clipboard and frees handles to data in the clipboard. The
//!   function then assigns ownership of the clipboard to the window that currently has the
//!   clipboard open.» — «Before calling EmptyClipboard, an application must open the clipboard».
//! - `SetClipboardData`: «If SetClipboardData succeeds, the system owns the object identified by
//!   the hMem parameter. The application may not write to or free the data once ownership has
//!   been transferred to the system […] (The memory must be unlocked before the Clipboard is
//!   closed.) If the hMem parameter identifies a memory object, the object must have been
//!   allocated using the function with the GMEM_MOVEABLE flag.» — «If the function fails, the
//!   return value is NULL.» Quindi: riuscita → la memoria è del sistema e non si libera mai;
//!   fallita → è ancora nostra e la si libera con `GlobalFree`.
//! - Standard Clipboard Formats: «CF_UNICODETEXT 13 — Unicode text format. Each line ends with a
//!   carriage return/linefeed (CR-LF) combination. A null character signals the end of the data.»
//! - `GlobalAlloc` (winbase.h): «GMEM_MOVEABLE […] The return value is a handle to the memory
//!   object. To translate the handle into a pointer, use the GlobalLock function.» — «If the
//!   function fails, the return value is NULL.» — gli appunti sono uno dei casi in cui la doc
//!   chiede ancora le funzioni globali.
//! - `GlobalLock`: «If the function fails, the return value is NULL.» — «Each successful call that
//!   a process makes to GlobalLock for an object must be matched by a corresponding call to
//!   GlobalUnlock.»
//! - `GlobalUnlock`: «If the memory object is unlocked after decrementing the lock count, the
//!   function returns zero and GetLastError returns NO_ERROR.» (lo zero di ritorno qui non è un
//!   errore: lo si ignora).
//! - `GlobalFree`: «If the function succeeds, the return value is NULL.»
//! - `CloseClipboard`: «Do not place an object on the clipboard after calling CloseClipboard.»
//!
//! Privacy (§1.5): il testo copiato non va mai nei log; un errore dice solo che la copia non è
//! riuscita.

/// Chi copia un testo negli appunti. `false`: non è riuscito (appunti occupati da un altro
/// programma, memoria finita).
pub trait Appunti {
    fn copia(&self, testo: &str) -> bool;
}

/// Gli appunti veri di Windows (`CF_UNICODETEXT`).
#[cfg(windows)]
pub struct AppuntiWin;

#[cfg(windows)]
impl Appunti for AppuntiWin {
    fn copia(&self, testo: &str) -> bool {
        // CF_UNICODETEXT: ogni riga finisce con CR-LF e il testo con un carattere nullo.
        let mut utf16: Vec<u16> = testo.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().collect();
        utf16.push(0);
        let Some(finestra) = vero::Finestra::nuova() else { return false };
        // SAFETY: le chiamate Win32 seguono la sequenza della doc citata sopra; chi possiede la
        // memoria in ogni momento è detto riga per riga dentro `vero::copia`.
        let riuscita = unsafe { vero::copia(finestra.0, &utf16) };
        drop(finestra);
        riuscita
    }
}

#[cfg(windows)]
mod vero {
    use windows_sys::Win32::Foundation::{GlobalFree, HWND};
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};

    /// La finestra di soli messaggi che possiede gli appunti durante la copia (con `NULL`
    /// `SetClipboardData` fallirebbe: vedi la doc in testa). Classe di sistema «STATIC»: nessuna
    /// classe da registrare, nessuna procedura nostra. Si distrugge uscendo di scena.
    pub(super) struct Finestra(pub(super) HWND);

    impl Finestra {
        pub(super) fn nuova() -> Option<Finestra> {
            let classe: Vec<u16> = "STATIC\0".encode_utf16().collect();
            // SAFETY: classe di sistema esistente, nome di finestra nullo, genitore HWND_MESSAGE
            // (finestra di soli messaggi, mai visibile); nessun puntatore resta dopo la chiamata.
            let h = unsafe {
                CreateWindowExW(0, classe.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, 0, 0, std::ptr::null())
            };
            (h != 0).then_some(Finestra(h))
        }
    }

    impl Drop for Finestra {
        fn drop(&mut self) {
            // SAFETY: la finestra è nostra, creata in `nuova` su questo thread. I dati già messi
            // negli appunti sono del sistema: distruggere il vecchio proprietario non li toglie.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    /// Apre gli appunti con `proprietario`, li svuota e ci mette `utf16` (già con lo zero finale)
    /// come `CF_UNICODETEXT`; chiude sempre gli appunti aperti.
    ///
    /// # Safety
    /// `proprietario` è una finestra valida di questo thread.
    pub(super) unsafe fn copia(proprietario: HWND, utf16: &[u16]) -> bool {
        // Nessuno ha ancora nulla: se gli appunti non si aprono (un altro programma li tiene) non
        // c'è niente da chiudere né da liberare.
        if OpenClipboard(proprietario) == 0 {
            return false;
        }
        // Gli appunti sono aperti da qui in poi: ogni uscita passa da `CloseClipboard`.
        if EmptyClipboard() == 0 {
            CloseClipboard();
            return false;
        }
        let byte = std::mem::size_of_val(utf16);
        // La memoria nasce nostra (GMEM_MOVEABLE, come vuole SetClipboardData).
        let memoria = GlobalAlloc(GMEM_MOVEABLE, byte);
        if memoria.is_null() {
            // Nessuna memoria da liberare: solo gli appunti da chiudere.
            CloseClipboard();
            return false;
        }
        // Ancora nostra: il puntatore vale solo fra GlobalLock e GlobalUnlock.
        let punto = GlobalLock(memoria) as *mut u16;
        if punto.is_null() {
            // Non bloccata, ancora nostra: la si libera, poi si chiudono gli appunti.
            GlobalFree(memoria);
            CloseClipboard();
            return false;
        }
        // Il blocco è grande almeno `byte` (GlobalAlloc ne dà almeno tanti) e allineato a 8.
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), punto, utf16.len());
        // Sbloccata prima di passarla (e prima di chiudere gli appunti). Lo zero di ritorno con
        // NO_ERROR vuol dire «sbloccata del tutto»: non è un errore.
        GlobalUnlock(memoria);
        // Riuscita: da qui la memoria è del sistema, mai più liberata né scritta da noi.
        // Fallita (NULL): è ancora nostra e la si libera.
        let riuscita = SetClipboardData(u32::from(CF_UNICODETEXT), memoria as isize) != 0;
        if !riuscita {
            GlobalFree(memoria);
        }
        CloseClipboard();
        riuscita
    }
}

/// Il finto dei test: annota ciò che si copierebbe, mai gli appunti veri.
#[cfg(test)]
pub mod finti {
    use super::Appunti;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    pub struct AppuntiFinti {
        pub copiati: Rc<RefCell<Vec<String>>>,
    }

    impl Appunti for AppuntiFinti {
        fn copia(&self, testo: &str) -> bool {
            self.copiati.borrow_mut().push(testo.to_owned());
            true
        }
    }
}
