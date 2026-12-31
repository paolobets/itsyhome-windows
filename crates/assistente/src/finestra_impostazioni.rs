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
pub const TITOLO: &str = "Impostazioni · isola";

/// `DWMWA_USE_IMMERSIVE_DARK_MODE`: l'attributo di `DwmSetWindowAttribute` che chiede la barra del
/// titolo scura (dalla build 18985 di Windows 10; prima il valore era 19, non documentato).
#[cfg_attr(not(windows), allow(dead_code))]
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

thread_local! {
    static FINESTRA: RefCell<Option<FinestraImpostazioni>> = const { RefCell::new(None) };
    /// Sezione da mostrare alla prossima apertura (voce «Informazioni» del menu).
    static SEZIONE: Cell<Option<i32>> = const { Cell::new(None) };
    /// Il campo da mettere a fuoco nella sezione chiesta («Impostazioni di …»).
    static CAMPO: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Sezioni delle Impostazioni (identificativi interni, che non cambiano): 0 Home Assistant, 1
/// Dispositivi, 2 Collegamenti, 3 Isola, 4 Claude (Agenti), 5 Sistema, 6 Informazioni. L'ordine in
/// cui la finestra le mostra è un altro (Giro grafico, Task 11b: Isola, Agenti, Casa, Dispositivi,
/// Collegamenti, Sistema, Informazioni) e sta in `impostazioni.slint`. «Informazioni» la chiede il
/// menu, «Collegamenti» il pannello, «Claude» la voce «il collegamento va aggiornato» e la carta
/// Agenti, le case (Home Assistant) la carta Casa.
pub const SEZIONE_CASA: i32 = 0;
pub const SEZIONE_COLLEGAMENTI: i32 = 2;
pub const SEZIONE_CLAUDE: i32 = 4;
// Fuori da Windows non c'è il menu che la chiede: resta per i test.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SEZIONE_INFORMAZIONI: i32 = 6;
/// Impostazioni › Focus (G3.5, D21): il guardiano, dopo Isola, solo su Windows (dove il guardiano
/// esiste: fuori la voce non c'è, `con-focus` falso). Nessun punto la chiede ancora: esiste solo
/// nei test, che la confrontano con Slint (`sezione == 7`).
#[cfg(test)]
pub const SEZIONE_FOCUS: i32 = 7;
/// Impostazioni › Avvisi (H2, Task 5, D18): le regole degli avvisi per tipo, subito dopo Isola, su
/// ogni sistema. Come per il Focus nessun punto la chiede ancora: esiste solo nei test, che la
/// confrontano con Slint (`sezione == 8`).
#[cfg(test)]
pub const SEZIONE_AVVISI: i32 = 8;

/// Impostazioni › Account Google (H3, Task 4, D8): file del client, collega e scollega; dopo Agenti,
/// solo su Windows (dove c'è la cassaforte: fuori la voce non c'è, `con-focus` falso).
#[cfg(any(windows, test))]
pub const SEZIONE_GOOGLE: i32 = 9;

/// Impostazioni › Disco (I2, Task 9): dopo Collegamenti, solo su Windows e a modulo acceso.
#[cfg(any(windows, test))]
pub const SEZIONE_DISCO: i32 = 10;

/// La versione di Slint che compare in «Informazioni»; il test la tiene uguale a quella del Cargo.toml.
pub const VERSIONE_SLINT: &str = "1.18.1";

/// Un punto delle Impostazioni: la sezione e il campo che prende il fuoco. I nomi dei campi sono
/// quelli che `impostazioni.slint` legge in `campo-chiesto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Punto {
    pub sezione: i32,
    pub campo: &'static str,
}

/// «Impostazioni di Casa» e «Collega» della carta: l'invito ad aggiungere una casa.
pub const PUNTO_CASA: Punto = Punto { sezione: SEZIONE_CASA, campo: "aggiungi-casa" };
/// «Impostazioni di Claude» e «Collega» di Agenti: il pulsante che collega o aggiorna Claude Code.
pub const PUNTO_CLAUDE: Punto = Punto { sezione: SEZIONE_CLAUDE, campo: "collega-claude" };
/// «Chiave» di Agenti: la casella della chiave da amministratore.
pub const PUNTO_CHIAVE: Punto = Punto { sezione: SEZIONE_CLAUDE, campo: "chiave" };
/// «Accendilo» dello storico spento (H1, Task 8): l'interruttore «Storico delle attività».
#[cfg(any(windows, test))]
pub const PUNTO_STORICO: Punto = Punto { sezione: SEZIONE_CLAUDE, campo: "storico" };
/// «Ricollega» della voce «Ricollega Google» (H3, Task 4): il pulsante che collega l'account; senza
/// un file del client, quello che lo fa scegliere.
#[cfg(any(windows, test))]
pub const PUNTO_GOOGLE: Punto = Punto { sezione: SEZIONE_GOOGLE, campo: "collega-google" };
/// «Note» e «Installa» della voce «isola 3.1.0 è pronta» (H4): il pulsante che installa.
#[cfg(any(windows, test))]
pub const PUNTO_AGGIORNAMENTO: Punto = Punto { sezione: SEZIONE_INFORMAZIONI, campo: "installa" };
/// «Scegli le cartelle» e «Apri Impostazioni» di Disco: quale pagina mostrare lo sa il ponte.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub const PUNTO_DISCO: Punto = Punto { sezione: SEZIONE_DISCO, campo: "disco" };
/// «Aggiungi» e «Modifica» di Collegamenti: l'invito ad aggiungere un collegamento.
pub const PUNTO_COLLEGAMENTI: Punto = Punto { sezione: SEZIONE_COLLEGAMENTI, campo: "aggiungi-collegamento" };

/// La prossima `apri_impostazioni` mostra questa sezione (la si chiede dal menu, prima che il
/// pannello si chiuda e la finestra si apra). Il menu c'è solo su Windows; altrove resta per i test.
#[cfg(any(windows, test))]
fn alla_sezione(sezione: i32) {
    SEZIONE.with(|s| s.set(Some(sezione)));
    CAMPO.with(|c| c.set(None));
}

/// Chiede le Impostazioni su un punto (sezione e campo); `apri` dice se una finestra si è aperta
/// davvero: se no, la richiesta si dimentica, come per `apri_alla_sezione`.
pub fn apri_al_punto(punto: Punto, apri: impl FnOnce() -> bool) {
    SEZIONE.with(|s| s.set(Some(punto.sezione)));
    CAMPO.with(|c| c.set(Some(punto.campo)));
    if !apri() {
        dimentica_sezione();
    }
}

/// Il punto chiesto e non ancora preso da una finestra (lo si prende: per le prove).
#[cfg(test)]
pub fn punto_in_attesa() -> Option<Punto> {
    let sezione = SEZIONE.with(Cell::take)?;
    let campo = CAMPO.with(Cell::take)?;
    Some(Punto { sezione, campo })
}

/// Chiede le Impostazioni su `sezione` (voce «Informazioni» del menu). `apri` dice se una
/// finestra si è aperta davvero: se no, la sezione si dimentica (la prossima apertura normale
/// non deve finire lì). Solo il menu di Windows la chiede; altrove resta per i test.
#[cfg(any(windows, test))]
pub fn apri_alla_sezione(sezione: i32, apri: impl FnOnce() -> bool) {
    alla_sezione(sezione);
    if !apri() {
        dimentica_sezione();
    }
}

/// La finestra non si è aperta: la sezione chiesta non resta in sospeso.
fn dimentica_sezione() {
    SEZIONE.with(|s| s.set(None));
    CAMPO.with(|c| c.set(None));
}

pub(crate) fn mostra_sezione_chiesta(f: &FinestraImpostazioni) {
    let campo = CAMPO.with(Cell::take);
    if let Some(s) = SEZIONE.with(Cell::take) {
        // Prima il campo, poi la sezione: il controllo nasce con la richiesta già scritta.
        f.set_campo_chiesto(campo.unwrap_or("").into());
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
pub fn chiudi_dopo() {
    slint::Timer::single_shot(Duration::ZERO, spegni);
}

/// Nasconde e distrugge la finestra, subito: anche a ciclo eventi finito, quando un `Timer` non scatta
/// più. Mai da un suo callback.
pub fn spegni() {
    let finestra = FINESTRA.with(|f| f.borrow_mut().take());
    if let Some(f) = finestra {
        let _ = f.hide();
        if let Some(p) = ponte::ponte() {
            p.finestra_chiusa();
        }
        drop(f);
    }
}

/// La finestra aperta, per le prove.
#[cfg(test)]
pub fn aperta() -> Option<slint::Weak<FinestraImpostazioni>> {
    FINESTRA.with(|f| f.borrow().as_ref().map(|w| w.as_weak()))
}

#[cfg(test)]
mod test {
    use super::*;

    fn in_attesa() -> Option<i32> {
        SEZIONE.with(Cell::get)
    }

    fn in_attesa_campo() -> Option<&'static str> {
        CAMPO.with(Cell::get)
    }

    /// Giro grafico, Task 9 e 11b: la finestra si chiama «Impostazioni · isola» (la bozza approvata
    /// vince sul «isola — Impostazioni» del Task 9; in Rust, per il gancio di winit, e in Slint,
    /// per la barra) e chiede la barra del titolo scura: su Windows, `DwmSetWindowAttribute` con
    /// `DWMWA_USE_IMMERSIVE_DARK_MODE` (20).
    #[test]
    fn titolo_isola_e_barra_scura() {
        assert_eq!(TITOLO, "Impostazioni · isola");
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

    /// Giro grafico, Task 11b: «Impostazioni di …» chiede un punto, la sezione e il campo; la
    /// finestra che nasce lo trova, una che non nasce lo dimentica.
    #[test]
    fn il_punto_si_tiene_per_la_finestra_che_si_apre() {
        let mut visto = None;
        apri_al_punto(PUNTO_CHIAVE, || {
            visto = in_attesa_campo();
            true
        });
        assert_eq!(visto, Some(PUNTO_CHIAVE.campo), "l'apertura trova il campo");
        assert_eq!(in_attesa(), Some(PUNTO_CHIAVE.sezione));
        // Presa la richiesta, non resta.
        let finestra_vera = SEZIONE.with(Cell::take);
        CAMPO.with(|c| c.set(None));
        assert_eq!(finestra_vera, Some(SEZIONE_CLAUDE));
        apri_al_punto(PUNTO_CASA, || false);
        assert_eq!((in_attesa(), in_attesa_campo()), (None, None), "non si apre nulla: né sezione né campo in sospeso");
        // Una sezione chiesta senza campo (la voce «Informazioni» del menu) non porta un campo vecchio.
        apri_al_punto(PUNTO_CHIAVE, || false);
        apri_alla_sezione(SEZIONE_INFORMAZIONI, || {
            assert_eq!(in_attesa_campo(), None, "nessun campo");
            true
        });
        SEZIONE.with(|s| s.set(None));
    }

    /// G3.5, D21: «Impostazioni › Focus» si chiede come le altre sezioni; la finestra che nasce la
    /// mostra, con la voce «Focus» scelta (`sezione == 7` in Slint).
    #[test]
    fn sezione_focus_si_apre() {
        use i_slint_backend_testing::{AccessibleRole, ElementHandle};
        assert_eq!(SEZIONE_FOCUS, 7);
        let mut vista = None;
        apri_alla_sezione(SEZIONE_FOCUS, || {
            vista = in_attesa();
            true
        });
        assert_eq!(vista, Some(SEZIONE_FOCUS), "l'apertura la trova");
        crate::test_ui::piattaforma_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_con_focus(true);
        mostra_sezione_chiesta(&f);
        assert_eq!((f.get_sezione(), in_attesa()), (SEZIONE_FOCUS, None), "presa dalla finestra");
        f.show().expect("mostrata nel backend di prova");
        let voce = ElementHandle::find_by_accessible_label(&f, "Focus")
            .find(|e| e.accessible_role() == Some(AccessibleRole::Tab))
            .expect("la voce «Focus»");
        assert_eq!(voce.accessible_item_selected(), Some(true));
        assert!(
            ElementHandle::find_by_accessible_label(&f, "Guardiano sempre acceso").any(|e| e.accessible_role() == Some(AccessibleRole::Switch)),
            "il contenuto della sezione Focus"
        );
    }

    /// G3.5 (preflight 39): `focus-acceso` si rilegge a ogni `scrivi_interruttori`, lo stesso punto
    /// che riscrive l'interruttore del Focus in Isola › MODULI: spento con la finestra aperta, la
    /// sezione Focus lo sa subito; riacceso, anche.
    #[test]
    fn focus_acceso_segue_moduli() {
        let (_s, p, _pl, _d) = crate::ponte::test::ponte_di_prova();
        let f = FinestraImpostazioni::new().expect("impostazioni");
        f.set_focus_acceso(false);
        p.collega_focus_di_prova(&f);
        assert!(f.get_focus_acceso(), "acceso di serie");
        p.cambia_modulo_attivo("focus", false);
        assert!(!f.get_focus_acceso(), "spento in Isola › MODULI");
        p.cambia_modulo_attivo("focus", true);
        assert!(f.get_focus_acceso(), "riacceso");
    }

    /// «Informazioni» mostra la data della costruzione (gg/mm/aaaa, da `build.rs`): ben formata e
    /// non quella del 1970 che darebbe un orologio mancante.
    #[test]
    fn data_della_costruzione_ben_formata() {
        let parti: Vec<i32> = env!("ISOLA_DATA_COSTRUZIONE").split('/').map(|p| p.parse().expect("un numero")).collect();
        assert_eq!(parti.len(), 3, "gg/mm/aaaa");
        assert!((1..=31).contains(&parti[0]) && (1..=12).contains(&parti[1]) && parti[2] >= 2026, "{parti:?}");
        assert_eq!(env!("ISOLA_DATA_COSTRUZIONE").len(), 10);
    }
}
