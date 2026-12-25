//! Il suono di un avviso senza toast (H2, Task 4; D15). Con il toast suona il toast
//! (`notifiche::mostra_con_suono`); qui solo il suono, per le regole senza notifica di Windows e
//! per «Focus finito». Se suonare lo decide prima il `Suonatore` del ponte (H2-4, un suono ogni
//! 10 s in tutto): `suona` obbedisce e basta.
//!
//! Pagine lette il 25/12/2026 su learn.microsoft.com:
//! - PlaySound (`previous-versions/dd743680(v=vs.85)`): `PlaySoundW` sta in `Winmm.dll`;
//!   `SND_ALIAS` = il nome è un evento di sistema del registro; `SND_ASYNC` = ritorna subito;
//!   `SND_NODEFAULT` = se il suono non c'è non suona il «ding» di ripiego; `SND_SYSTEM` = il suono va
//!   nella sessione audio dei suoni di sistema (il cursore del mixer lo governa); `hmod` «must be
//!   NULL unless SND_RESOURCE is specified»; ritorna `FALSE` se non riesce. Per nome la pagina
//!   elenca solo gli alias `System*` (con `SND_ALIAS_ID`).
//! - Schema dei toast, elemento `audio` (`uwp/schemas/tiles/toastschema/element-audio`): fra i
//!   valori di `src` c'è `ms-winsoundevent:Notification.Default`. Che il suono di serie del toast
//!   e l'alias `Notification.Default` di PlaySound siano lo stesso suono la pagina non lo dice: si
//!   verifica al test finale.
//! - LoadLibraryExW (`windows/win32/api/libloaderapi/nf-libloaderapi-loadlibraryexw`):
//!   `LOAD_LIBRARY_SEARCH_SYSTEM32` (0x800) = «%windows%\system32 is searched for the DLL and its
//!   dependencies. Directories in the standard search path are not searched»; `hFile` «must be
//!   NULL»; ritorna NULL se non riesce.
//!
//! Così `winmm.dll` si carica al primo suono (mai all'avvio, §1.2) e solo
//! da System32 (H2-6), e non si scarica più: nessun collegamento statico, che la caricherebbe
//! all'avvio e la cercherebbe anche fuori da System32. L'evento è `Notification.Default` se il registro
//! dell'utente gli dà un suono (`HKCU\AppEvents\Schemes\Apps\.Default\Notification.Default\.Current`,
//! letto in sola lettura, una volta), altrimenti `SystemAsterisk`, l'alias documentato. Sempre un
//! alias di sistema, mai un file. Che suoni davvero si prova al test finale (D15). Fuori da
//! Windows non suona nulla; nei test conta soltanto.

#[cfg(test)]
thread_local! {
    /// Quante volte questo test (questo thread) ha chiesto un suono senza toast: nessuno è partito.
    pub static SUONI_PROVA: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Il suono delle notifiche di Windows, senza toast (D15). Non blocca (SND_ASYNC); un errore resta nel log, senza dettagli.
#[cfg(test)]
pub fn suona() {
    // Nei test mai un suono vero: si conta soltanto.
    SUONI_PROVA.with(|c| c.set(c.get() + 1));
}

/// Il suono delle notifiche di Windows, senza toast (D15). Non blocca (SND_ASYNC); un errore resta nel log, senza dettagli.
#[cfg(all(windows, not(test)))]
pub fn suona() {
    vero::suona();
}

/// Fuori da Windows non suona nulla (D15).
#[cfg(all(not(windows), not(test)))]
pub fn suona() {}

#[cfg(all(windows, not(test)))]
mod vero {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{BOOL, HMODULE};
    use windows_sys::Win32::Media::Audio::{SND_ALIAS, SND_ASYNC, SND_FLAGS, SND_NODEFAULT, SND_SYSTEM};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    use windows_sys::{s, w};

    /// `PlaySoundW` di winmm.dll, presa a mano al primo suono.
    type FnPlaySound = unsafe extern "system" fn(*const u16, HMODULE, SND_FLAGS) -> BOOL;

    /// Ciò che serve per suonare, preparato una volta.
    struct Pronto {
        play: FnPlaySound,
        /// L'evento da suonare (`alias()`).
        alias: Alias,
    }

    /// Gli eventi di sistema che si possono suonare: sempre un alias, mai un file (H2-6).
    #[derive(Clone, Copy)]
    enum Alias {
        Notifica,
        Asterisco,
    }

    impl Alias {
        /// Il nome, statico e terminato da zero: con `SND_ASYNC` vive più della chiamata.
        fn nome(self) -> *const u16 {
            match self {
                Alias::Notifica => w!("Notification.Default"),
                Alias::Asterisco => w!("SystemAsterisk"),
            }
        }
    }

    /// Riempito al primo `suona()`; `None` se winmm.dll o `PlaySoundW` mancano (allora mai più).
    static PRONTO: OnceLock<Option<Pronto>> = OnceLock::new();

    pub(super) fn suona() {
        let Some(p) = PRONTO.get_or_init(carica) else { return };
        // SAFETY: `play` è `PlaySoundW` presa da winmm.dll, che resta caricata; l'alias è una
        // stringa statica terminata da zero; `hmod` nullo come vuole la doc senza SND_RESOURCE.
        let ok = unsafe { (p.play)(p.alias.nome(), 0, SND_ALIAS | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM) };
        if ok == 0 {
            eprintln!("suono non riprodotto");
        }
    }

    /// Carica winmm.dll solo da System32 e prende `PlaySoundW`.
    fn carica() -> Option<Pronto> {
        // SAFETY: nome statico terminato da zero; `hFile` nullo come vuole la doc.
        let h = unsafe { LoadLibraryExW(w!("winmm.dll"), 0, LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if h == 0 {
            eprintln!("suoni non disponibili (libreria assente)");
            return None;
        }
        // SAFETY: `h` è un modulo caricato; nome statico terminato da zero.
        let Some(f) = (unsafe { GetProcAddress(h, s!("PlaySoundW")) }) else {
            eprintln!("suoni non disponibili (funzione assente)");
            return None;
        };
        // SAFETY: `PlaySoundW` ha proprio la firma di `FnPlaySound` (BOOL PlaySoundW(LPCWSTR,
        // HMODULE, DWORD), pagina di PlaySound e `windows-sys` 0.52).
        let play = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, FnPlaySound>(f) };
        Some(Pronto { play, alias: alias() })
    }

    /// L'evento da suonare (D15, P15): `Notification.Default` se il valore predefinito di
    /// `HKCU\AppEvents\Schemes\Apps\.Default\Notification.Default\.Current` non è vuoto (letto in
    /// sola lettura, senza suonare), altrimenti `SystemAsterisk`, l'alias documentato.
    fn alias() -> Alias {
        let con_suono = windows_registry::CURRENT_USER
            .open(r"AppEvents\Schemes\Apps\.Default\Notification.Default\.Current")
            .and_then(|k| k.get_string(""))
            .is_ok_and(|v| !v.trim().is_empty());
        if con_suono {
            Alias::Notifica
        } else {
            Alias::Asterisco
        }
    }
}

#[cfg(test)]
mod test {
    /// Il sorgente di questo file fino ai test (aghi composti con `concat!`, così il test non trova
    /// se stesso).
    fn codice() -> &'static str {
        let tutto = include_str!("suoni.rs");
        let fine = tutto.find(concat!("mod ", "test {")).expect("il modulo dei test");
        &tutto[..fine]
    }

    /// Le istruzioni (fino al `;`) che cominciano con `ago`.
    fn istruzioni<'a>(codice: &'a str, ago: &str) -> Vec<&'a str> {
        codice.match_indices(ago).map(|(i, _)| codice[i..].split(';').next().unwrap_or_default()).collect()
    }

    /// H2-6: `winmm.dll` si carica solo da System32 e solo al primo suono. Nessun collegamento
    /// statico (`link!` o `#[link(name = "winmm")]`, che la caricherebbe all'avvio e la cercherebbe
    /// anche fuori da System32) e nessun `PlaySoundW` preso da `windows_sys`.
    #[test]
    fn winmm_solo_da_system32_al_primo_suono() {
        let c = codice();
        let carica = istruzioni(c, concat!("LoadLibrary", "ExW("));
        assert_eq!(carica.len(), 1, "un solo caricamento della DLL");
        assert!(carica[0].contains(concat!("LOAD_LIBRARY_", "SEARCH_SYSTEM32")), "solo da System32: {}", carica[0]);
        assert!(carica[0].contains(concat!("\"win", "mm.dll\"")), "è winmm: {}", carica[0]);
        assert!(!c.contains(concat!("LoadLibrary", "W(")) && !c.contains(concat!("LoadLibrary", "A(")), "nessun caricamento con la ricerca di serie");
        assert!(!c.contains(concat!("link", "!")), "nessun link! statico");
        for attributo in istruzioni(c, concat!("#[", "link")) {
            assert!(!attributo.contains(concat!("win", "mm")), "nessun #[link] a winmm: {attributo}");
        }
        for uso in istruzioni(c, concat!("use ", "windows_sys")) {
            assert!(!uso.contains(concat!("PlaySound", "W")), "PlaySoundW non viene da windows_sys: {uso}");
        }
        assert!(!c.contains(concat!("Audio::", "PlaySound")), "nemmeno per percorso");
        // Il caricamento sta nella funzione che riempie il OnceLock, chiamata solo da `suona`.
        let carica_fn = c.find(concat!("fn ", "carica(")).expect("fn carica");
        let i = c.find(concat!("LoadLibrary", "ExW(")).expect("LoadLibraryExW");
        assert!(i > carica_fn, "LoadLibraryExW dentro `carica`");
        assert_eq!(c.matches(concat!("get_or_init(", "carica)")).count(), 1, "`carica` solo dal OnceLock");
        assert_eq!(c.matches(concat!("vero::", "suona()")).count(), 1, "`suona` è l'unica porta");
        // Nessun altro file del crate nomina la DLL.
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut altri = Vec::new();
        let mut cartelle = vec![src];
        while let Some(d) = cartelle.pop() {
            for e in std::fs::read_dir(&d).expect("cartella dei sorgenti").flatten() {
                let p = e.path();
                if p.is_dir() {
                    cartelle.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("suoni.rs") {
                    let testo = std::fs::read_to_string(&p).unwrap_or_default();
                    if testo.to_lowercase().contains(concat!("win", "mm")) {
                        altri.push(p);
                    }
                }
            }
        }
        assert!(altri.is_empty(), "winmm nominata altrove: {altri:?}");
    }

    /// Nei test `suona` conta e basta (mai un suono vero).
    #[test]
    fn nei_test_suona_conta_soltanto() {
        let prima = super::SUONI_PROVA.with(std::cell::Cell::get);
        super::suona();
        assert_eq!(super::SUONI_PROVA.with(std::cell::Cell::get), prima + 1);
    }
}
