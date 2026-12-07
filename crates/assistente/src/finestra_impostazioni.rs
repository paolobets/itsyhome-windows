//! La finestra delle Impostazioni: nasce quando la si apre e viene distrutta alla chiusura (da
//! chiusa non tiene né finestra né buffer). Una sola alla volta: riaprirla la riporta davanti.
//! Dati e azioni li collega il `Ponte`; qui solo la vita della finestra.

use crate::{ponte, FinestraImpostazioni, Movimento};
use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Titolo della finestra: il gancio di winit in `main` la lascia nella barra delle applicazioni
/// (pillola e pannello no).
// Lo usa solo il codice di Windows.
#[cfg_attr(not(windows), allow(dead_code))]
pub const TITOLO: &str = "isola — Impostazioni";

/// `DWMWA_USE_IMMERSIVE_DARK_MODE`: l'attributo di `DwmSetWindowAttribute` che chiede la barra del
/// titolo scura (dalla build 18985 di Windows 10; prima il valore era 19, non documentato).
#[cfg_attr(not(windows), allow(dead_code))]
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

thread_local! {
    static FINESTRA: RefCell<Option<FinestraImpostazioni>> = const { RefCell::new(None) };
    /// Sezione da mostrare alla prossima apertura (voce «Informazioni» del menu).
    static SEZIONE: Cell<Option<i32>> = const { Cell::new(None) };
}

/// Sezioni delle Impostazioni: 0 Home Assistant, 1 Dispositivi, 2 Collegamenti, 3 Isola, 4 Claude,
/// 5 Sistema, 6 Informazioni. «Informazioni» la chiede il menu, «Collegamenti» il pannello,
/// «Claude» la voce «il collegamento va aggiornato» e la carta Agenti, le case (Home Assistant)
/// la carta Casa.
pub const SEZIONE_CASA: i32 = 0;
pub const SEZIONE_COLLEGAMENTI: i32 = 2;
pub const SEZIONE_CLAUDE: i32 = 4;
// Fuori da Windows non c'è il menu che la chiede: resta per i test.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SEZIONE_INFORMAZIONI: i32 = 6;

/// La prossima `apri_impostazioni` mostra questa sezione (la si chiede dal menu, prima che il
/// pannello si chiuda e la finestra si apra).
fn alla_sezione(sezione: i32) {
    SEZIONE.with(|s| s.set(Some(sezione)));
}

/// Chiede le Impostazioni su `sezione` (voce «Informazioni» del menu). `apri` dice se una
/// finestra si è aperta davvero: se no, la sezione si dimentica (la prossima apertura normale
/// non deve finire lì).
pub fn apri_alla_sezione(sezione: i32, apri: impl FnOnce() -> bool) {
    alla_sezione(sezione);
    if !apri() {
        dimentica_sezione();
    }
}

/// La finestra non si è aperta: la sezione chiesta non resta in sospeso.
fn dimentica_sezione() {
    SEZIONE.with(|s| s.set(None));
}

fn mostra_sezione_chiesta(f: &FinestraImpostazioni) {
    if let Some(s) = SEZIONE.with(Cell::take) {
        f.set_sezione(s);
    }
}

/// Chiede a Windows la barra del titolo scura per la finestra (come tutto il resto dell'isola).
/// Un errore si ignora, in silenzio: Windows più vecchi non conoscono l'attributo e la barra
/// resta chiara.
#[cfg(windows)]
fn barra_del_titolo_scura(finestra: &slint::Window) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let Some(hwnd) = crate::finestre::maniglia(finestra) else { return };
    let vero: i32 = 1;
    // SAFETY: hwnd di una finestra viva di questo thread; il puntatore è a un BOOL (4 byte) che
    // vive fino alla fine della chiamata.
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, std::ptr::from_ref(&vero).cast(), 4);
    }
}

#[cfg(not(windows))]
fn barra_del_titolo_scura(_finestra: &slint::Window) {}

/// Apre la finestra delle Impostazioni, o porta davanti quella già aperta. Va chiamata dal ciclo
/// eventi (anche dal menu, Task 12).
pub fn apri_impostazioni() {
    let aperta = FINESTRA.with(|f| f.borrow().as_ref().map(|w| w.as_weak()));
    if let Some(w) = aperta.and_then(|w| w.upgrade()) {
        // Ridotta a icona: prima la si rimette su, poi davanti.
        w.window().set_minimized(false);
        mostra_sezione_chiesta(&w);
        let _ = w.show();
        w.window().with_winit_window(|w| w.focus_window());
        return;
    }
    let finestra = match FinestraImpostazioni::new() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("impostazioni non aperte: {e}");
            dimentica_sezione();
            return;
        }
    };
    finestra.global::<Movimento>().set_ridotto(crate::sistema::servizi::movimento_ridotto());
    if let Some(p) = ponte::ponte() {
        p.collega_finestra(&finestra);
    }
    mostra_sezione_chiesta(&finestra);
    finestra.on_chiudi(chiudi_dopo);
    finestra.window().on_close_requested(|| {
        chiudi_dopo();
        slint::CloseRequestResponse::HideWindow
    });
    if let Err(e) = finestra.show() {
        eprintln!("impostazioni non mostrate: {e}");
        dimentica_sezione();
        return;
    }
    // La finestra di sistema c'è solo da `show()`: ora si può chiedere la barra scura.
    barra_del_titolo_scura(finestra.window());
    // Spessori sul pixel fisico: la scala di adesso e, se la finestra cambia monitor, la nuova.
    crate::finestre::scrivi_scala(&finestra.global::<crate::Tema>(), finestra.window().scale_factor());
    let debole = finestra.as_weak();
    finestra.window().on_winit_window_event(move |_, evento| {
        if let slint::winit_030::winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } = evento {
            if let Some(f) = debole.upgrade() {
                crate::finestre::scrivi_scala(&f.global::<crate::Tema>(), *scale_factor as f32);
            }
        }
        slint::winit_030::EventResult::Propagate
    });
    FINESTRA.with(|f| *f.borrow_mut() = Some(finestra));
}

/// Il movimento ridotto cambiato a finestra aperta (controllo da 5 s dei servizi).
pub fn movimento(ridotto: bool) {
    FINESTRA.with(|f| {
        if let Some(w) = f.borrow().as_ref() {
            if w.global::<Movimento>().get_ridotto() != ridotto {
                w.global::<Movimento>().set_ridotto(ridotto);
            }
        }
    });
}

/// Fuori dal gestore in corso: nasconde e distrugge la finestra.
fn chiudi_dopo() {
    slint::Timer::single_shot(Duration::ZERO, || {
        let finestra = FINESTRA.with(|f| f.borrow_mut().take());
        if let Some(f) = finestra {
            let _ = f.hide();
            if let Some(p) = ponte::ponte() {
                p.finestra_chiusa();
            }
            drop(f);
        }
    });
}

#[cfg(test)]
mod test {
    use super::*;

    fn in_attesa() -> Option<i32> {
        SEZIONE.with(Cell::get)
    }

    /// Giro grafico, Task 9: la finestra si chiama «isola — Impostazioni» (in Rust, per il gancio
    /// di winit, e in Slint, per la barra) e chiede la barra del titolo scura: su Windows,
    /// `DwmSetWindowAttribute` con `DWMWA_USE_IMMERSIVE_DARK_MODE` (20).
    #[test]
    fn titolo_isola_e_barra_scura() {
        assert_eq!(TITOLO, "isola — Impostazioni");
        let slint = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/impostazioni.slint")).expect("impostazioni.slint");
        assert!(slint.contains(&format!("title: \"{TITOLO}\";")), "il titolo della finestra Slint è TITOLO");
        assert_eq!(DWMWA_USE_IMMERSIVE_DARK_MODE, 20);
        // Il sorgente (senza questo modulo di prova): la chiamata sta sotto `cfg(windows)`, e la si
        // fa dopo `show()` (prima la finestra di sistema non c'è).
        let sorgente = include_str!("finestra_impostazioni.rs");
        let codice = sorgente.split("#[cfg(test)]\nmod test").next().expect("codice");
        let chiamata = codice.find("DwmSetWindowAttribute(").expect("la chiamata a DwmSetWindowAttribute");
        let prima = &codice[..chiamata];
        assert!(prima.rfind("#[cfg(windows)]").is_some_and(|i| prima[i..].contains("fn barra_del_titolo_scura")), "sotto cfg(windows)");
        assert!(codice.contains("DWMWA_USE_IMMERSIVE_DARK_MODE,"), "con l'attributo 20");
        let mostra = codice.find("finestra.show()").expect("show");
        let scura = codice.find("barra_del_titolo_scura(finestra.window())").expect("la barra scura si chiede");
        assert!(mostra < scura, "dopo show()");
    }

    #[test]
    fn sezione_dimenticata_se_non_si_apre_nulla() {
        // Il menu chiede «Informazioni» ma le Impostazioni non si aprono (nessuno sa aprirle):
        // la prossima apertura normale non deve finire su «Informazioni».
        apri_alla_sezione(SEZIONE_INFORMAZIONI, || false);
        assert_eq!(in_attesa(), None);
    }

    #[test]
    fn sezione_tenuta_per_la_finestra_che_si_apre() {
        let mut vista = None;
        apri_alla_sezione(SEZIONE_INFORMAZIONI, || {
            vista = in_attesa();
            true
        });
        assert_eq!(vista, Some(SEZIONE_INFORMAZIONI), "l'apertura la trova");
        SEZIONE.with(|s| s.set(None));
    }
}
