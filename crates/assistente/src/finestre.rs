//! Dove stanno le finestre: pillola e pannello in alto al centro dell'area di lavoro del monitor
//! scelto (Task 6: il preferito, se c'è; altrimenti il principale).

use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
use slint::ComponentHandle;
use std::time::Duration;

/// Rettangolo in pixel fisici (coordinate dello schermo virtuale: possono essere negative).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RettangoloFisico {
    pub x: i32,
    pub y: i32,
    pub larghezza: i32,
    pub altezza: i32,
}

/// Distanza logica della finestra della pillola dal bordo alto dell'area di lavoro: negativa
/// quanto il margine, così la finestra sporge sopra lo schermo e il bordo superiore della
/// pillola (con le orecchie) tocca il bordo alto, come l'isola del pannello.
pub const MARGINE_LOGICO: f32 = -MARGINE_AURA;

/// Angolo in alto a sinistra (pixel fisici) di una finestra larga `larghezza_logica`,
/// centrata orizzontalmente in `area` e staccata di `margine_logico` dal suo bordo alto.
pub fn posizione_pillola(
    area: RettangoloFisico,
    scala: f32,
    larghezza_logica: f32,
    margine_logico: f32,
) -> (i32, i32) {
    let larghezza = (larghezza_logica * scala).round() as i32;
    let x = area.x + (area.larghezza - larghezza) / 2;
    let y = area.y + (margine_logico * scala).round() as i32;
    (x, y)
}

/// Margine logico attorno alla pillola nella sua finestra (`margine-aura` in pillola.slint). Il
/// nome viene dall'aura che c'era fino al ridisegno F4 (Task 3); resta per non toccare i test dei
/// permessi che lo usano. Sopra sporge dallo schermo, ai lati e sotto è fuori dal ritaglio.
pub const MARGINE_AURA: f32 = 8.0;
/// Pillola a riposo (`Faccia.larghezza-pillola` × `Faccia.altezza-pillola` in pillola.slint):
/// 116 × 32 come TwoCode (ridisegno F4, spec §5.8).
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const LARGHEZZA_PILLOLA: f32 = 116.0;
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_PILLOLA: f32 = 32.0;
/// Pillola che chiama (*attenzione*): icona della fonte, occhi, una riga, fino a 2 pulsanti.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const LARGHEZZA_ATTENZIONE: f32 = 400.0;
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_ATTENZIONE: f32 = 36.0;
/// Pillola dell'attività (`larghezza-attivita` in pillola.slint; ridisegno F4, Task 4, bozza
/// `tc-pill-lavora`): occhi piccoli, icona del modulo, nome e resto, cronometro e «+N»; ferma per
/// tipo, il testo che cambia non la fa ballare. I lati si nascondono.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const LARGHEZZA_ATTIVITA: f32 = 312.0;
/// Pillola del fatto (`larghezza-fatto`, bozza `tc-pill-fatto`): occhi ad arco, nome e resto, la
/// durata se c'è. Ferma anche lei.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const LARGHEZZA_FATTO: f32 = 260.0;
/// Altezza dell'attività e del fatto (`altezza-attivita`): 36, come la pillola che chiama.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_ATTIVITA: f32 = 36.0;
/// Pillola *bloccante*: 540 × 40, più larga e più alta di quella che chiama, ferma.
pub const LARGHEZZA_BLOCCANTE: f32 = 540.0;
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_BLOCCANTE: f32 = 40.0;
/// Finestra della pillola (`larghezza-finestra` × `altezza-finestra` in pillola.slint): la
/// pillola più grande (bloccante) con le orecchie, più il margine tutt'intorno. Fissa: cambiando
/// aspetto la pillola cresce o cala attorno al centro (in larghezza) e verso il basso (in altezza).
pub const LARGHEZZA_FINESTRA_PILLOLA: f32 = LARGHEZZA_BLOCCANTE + 2.0 * ORECCHIO + 2.0 * MARGINE_AURA;
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_FINESTRA_PILLOLA: f32 = ALTEZZA_BLOCCANTE + 2.0 * MARGINE_AURA;
/// Centro degli occhi della pillola che chiama rispetto a quello degli occhi del pannello appena
/// aperto, `(x, y)` logici (`scarto-occhi-attenzione` / `scarto-occhi-bloccante` in
/// pillola.slint): x rispetto al centro della finestra, y rispetto agli occhi della pillola a
/// riposo. Il pannello aperto da lì fa partire gli occhi da qui (più `SCARTO_OCCHI_PANNELLO_Y`).
/// Occhi al centro della fascia di 28 dopo il margine di 14 (ridisegno F4, Task 5, come
/// l'attività): x = -larghezza/2 + 28; y = metà della pillola meno metà della pillola a riposo.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const SCARTO_OCCHI_ATTENZIONE: (f32, f32) = (-172.0, 2.0);
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const SCARTO_OCCHI_BLOCCANTE: (f32, f32) = (-242.0, 4.0);
/// Altezza della riga alta del pannello (`altezza-riga` in pannello.slint, ridisegno F1): 44,
/// più alta della pillola a riposo (32). Gli occhi del pannello stanno a metà (22), quelli della
/// pillola a 16: all'apertura partono da lì (`SCARTO_OCCHI_PANNELLO_Y`) e scendono al loro posto.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_RIGA_PANNELLO: f32 = 44.0;
/// Gli occhi della pillola a riposo (metà dei suoi 32) rispetto a quelli del pannello (metà della
/// riga alta): la partenza degli occhi del pannello aperto dalla pillola, in altezza.
pub const SCARTO_OCCHI_PANNELLO_Y: f32 = ALTEZZA_PILLOLA / 2.0 - ALTEZZA_RIGA_PANNELLO / 2.0;
/// Larghezza logica dell'isola nera del pannello (`larghezza-isola` in pannello.slint).
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const LARGHEZZA_PANNELLO: f32 = 800.0;
/// Le orecchie dell'isola e della pillola (raccordi concavi in alto, ai due lati): 10 logici per
/// parte (`orecchio` in pillola.slint).
pub const ORECCHIO: f32 = 10.0;

/// Il ritaglio della pillola larga `larghezza` × `altezza` (`larghezza-visibile` ×
/// `altezza-visibile` in pillola.slint, che Rust legge da lì): le orecchie ai due lati, il margine
/// che sporge sopra lo schermo e la pillola; nient'altro sotto (ridisegno F4, Task 3: senza aura).
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub fn visibile_pillola(larghezza: f32, altezza: f32) -> (f32, f32) {
    (larghezza + 2.0 * ORECCHIO, MARGINE_AURA + altezza)
}
/// Larghezza logica della finestra del pannello (`width` di pannello.slint): l'isola più le
/// orecchie.
pub const LARGHEZZA_FINESTRA_PANNELLO: f32 = LARGHEZZA_PANNELLO + 2.0 * ORECCHIO;
/// Altezza logica del pannello (`height` di pannello.slint), uguale per ogni vista.
#[cfg_attr(not(test), allow(dead_code))] // confrontata con Slint in `test_ui`
pub const ALTEZZA_PANNELLO: f32 = 340.0;

/// Angolo in alto a sinistra (pixel fisici) del pannello: centrato come la pillola e con il
/// bordo alto dove sta il bordo alto della pillola (cioè sul bordo alto dell'area di lavoro),
/// così gli occhi del pannello cadono sotto quelli della pillola (6 px più in basso: la partenza).
pub fn posizione_pannello(area: RettangoloFisico, scala: f32) -> (i32, i32) {
    let larghezza = (LARGHEZZA_FINESTRA_PANNELLO * scala).round() as i32;
    let x = area.x + (area.larghezza - larghezza) / 2;
    let y = area.y + ((MARGINE_LOGICO + MARGINE_AURA) * scala).round() as i32;
    (x, y)
}

/// Un monitor collegato, come lo dà winit.
#[derive(Debug, Clone, PartialEq)]
pub struct InfoMonitor {
    /// Il nome di winit (`MonitorHandle::name()`, su Windows «\\.\DISPLAY2»): è un identificativo
    /// tecnico, ma sta solo nella configurazione, mai nei log.
    pub nome: String,
    pub principale: bool,
    /// Area di lavoro in pixel fisici dello schermo virtuale.
    pub area: RettangoloFisico,
    pub scala: f32,
    /// Risoluzione intera del monitor in pixel fisici (per l'etichetta del menu).
    pub larghezza_px: u32,
    pub altezza_px: u32,
}

/// Quale monitor usare: il preferito se c'è; altrimenti il principale; altrimenti il primo;
/// `None` solo con l'elenco vuoto. Il preferito non si dimentica quando manca: appena ricompare
/// nell'elenco lo si sceglie di nuovo (il controllo da 5 s dei servizi riposiziona la pillola).
pub fn scegli_monitor(monitor: &[InfoMonitor], preferito: Option<&str>) -> Option<usize> {
    preferito
        .filter(|n| !n.is_empty())
        .and_then(|n| monitor.iter().position(|m| m.nome == n))
        .or_else(|| monitor.iter().position(|m| m.principale))
        .or(if monitor.is_empty() { None } else { Some(0) })
}

/// Il testo di un monitor nel menu: «Schermo principale» o «Schermo N · 2560×1440», con N la
/// posizione (da 1) nell'elenco ordinato per `area.x` e poi `area.y`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn etichetta_monitor(monitor: &[InfoMonitor], i: usize) -> String {
    let Some(m) = monitor.get(i) else { return "Schermo".to_owned() };
    if m.principale {
        return "Schermo principale".to_owned();
    }
    let mut ordine: Vec<usize> = (0..monitor.len()).collect();
    ordine.sort_by_key(|&j| (monitor[j].area.x, monitor[j].area.y));
    let n = ordine.iter().position(|&j| j == i).unwrap_or(i) + 1;
    format!("Schermo {n} · {}×{}", m.larghezza_px, m.altezza_px)
}

thread_local! {
    /// Il monitor preferito (`Config.schermo`), scritto dai servizi (all'avvio e a ogni scelta) e
    /// letto da `schermo_di`: pillola, pannello, zona della linea della ritirata e controllo dello
    /// schermo intero lo seguono da soli. Solo il thread dell'interfaccia.
    static SCHERMO_PREFERITO: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Cambia il monitor preferito (`None` = il principale).
pub fn imposta_schermo_preferito(nome: Option<String>) {
    SCHERMO_PREFERITO.with(|p| *p.borrow_mut() = nome);
}

/// Quale dei `monitor` è in uso adesso (secondo la preferenza).
pub fn monitor_in_uso(monitor: &[InfoMonitor]) -> Option<usize> {
    SCHERMO_PREFERITO.with(|p| scegli_monitor(monitor, p.borrow().as_deref()))
}

/// I monitor collegati, ordinati per `area.x` e poi `area.y` (come li numera il menu), visti dalla
/// finestra winit di `finestra`. `None` finché la finestra winit non esiste (o, per la pillola,
/// mentre è nascosta e può non averla): allora non si sa, non che i monitor siano zero.
pub fn elenco_monitor(finestra: &slint::Window) -> Option<Vec<InfoMonitor>> {
    finestra.with_winit_window(|w| {
        let principale = w.primary_monitor();
        let mut elenco: Vec<InfoMonitor> = w
            .available_monitors()
            .map(|m| {
                let dim = m.size();
                InfoMonitor {
                    nome: m.name().unwrap_or_default(),
                    principale: principale.as_ref() == Some(&m),
                    area: area_di_lavoro(&m),
                    scala: m.scale_factor() as f32,
                    larghezza_px: dim.width,
                    altezza_px: dim.height,
                }
            })
            .collect();
        elenco.sort_by_key(|m| (m.area.x, m.area.y));
        elenco
    })
}

/// Area di lavoro e scala del monitor scelto (il preferito, se c'è; altrimenti il principale; se
/// non c'è, il primo), viste dalla finestra winit di `finestra`. `None` finché la finestra winit
/// non esiste.
pub fn schermo_di(finestra: &slint::Window) -> Option<(RettangoloFisico, f32)> {
    let monitor = elenco_monitor(finestra)?;
    let m = &monitor[monitor_in_uso(&monitor)?];
    Some((m.area, m.scala))
}

/// Scrive la scala della finestra nel tema (`Tema.scala`, per gli spessori sul pixel fisico),
/// solo se cambia.
pub fn scrivi_scala(tema: &crate::Tema<'_>, scala: f32) {
    if tema.get_scala() != scala {
        tema.set_scala(scala);
    }
}

/// Sposta la finestra in `(x, y)` solo se non è già lì: spostarla genera un altro `Moved`.
pub fn sposta(finestra: &slint::Window, (x, y): (i32, i32)) {
    let attuale = finestra.position();
    if (attuale.x, attuale.y) != (x, y) {
        finestra.set_position(slint::PhysicalPosition::new(x, y));
    }
}

/// Porta la pillola in alto al centro del monitor principale. Non fa nulla finché la finestra
/// winit non esiste o se è già al suo posto.
pub fn posiziona_pillola(finestra: &slint::Window) {
    if let Some((area, scala)) = schermo_di(finestra) {
        sposta(finestra, posizione_pillola(area, scala, LARGHEZZA_FINESTRA_PILLOLA, MARGINE_LOGICO));
    }
}

/// Chiama `al_cambio` appena nasce la finestra winit di `ui` e a ogni `Moved`, `Resized` e
/// `ScaleFactorChanged` (DPI o monitor cambiati), così la finestra resta al suo posto.
pub fn segui_schermo<C: ComponentHandle + 'static>(ui: &C, al_cambio: fn(&C)) {
    let debole = ui.as_weak();
    let ricalcola = move || {
        let debole = debole.clone();
        // Rimandato al giro successivo del ciclo: durante l'evento winit applica ancora
        // le sue dimensioni (es. il rettangolo suggerito da WM_DPICHANGED).
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = debole.upgrade() {
                al_cambio(&ui);
            }
        });
    };

    let al_evento = ricalcola.clone();
    ui.window().on_winit_window_event(move |_, evento| {
        if matches!(
            evento,
            winit::event::WindowEvent::Moved(_)
                | winit::event::WindowEvent::Resized(_)
                | winit::event::WindowEvent::ScaleFactorChanged { .. }
        ) {
            al_evento();
        }
        EventResult::Propagate
    });

    let debole = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let Some(ui) = debole.upgrade() else { return };
        if ui.window().winit_window().await.is_ok() {
            ricalcola();
        }
    });
}

/// Regione della finestra della pillola, `(sinistra, alto, destra, basso)` in pixel fisici della
/// finestra larga `larghezza` e alta `altezza`: la pillola con le sue orecchie, cioè una fascia
/// centrale larga `larghezza_logica` che parte sotto il margine e arriva a `altezza_logica`
/// dall'alto della finestra (`visibile_pillola`: margine + pillola; la fascia vuota che resta
/// sotto una pillola piccola ruberebbe clic). La finestra sporge di quel margine sopra l'area di
/// lavoro (`MARGINE_LOGICO`): quella striscia è fuori dallo schermo su un monitor solo, ma con un
/// monitor sopra o con la barra delle applicazioni in alto disegnerebbe e prenderebbe clic lì.
/// Il taglio è netto: tutto ciò che la pillola disegna (orecchie comprese) deve starci dentro
/// (vincolo scritto accanto a `margine-aura` in pillola.slint).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn regione_pillola(
    larghezza: i32,
    altezza: i32,
    scala: f32,
    larghezza_logica: f32,
    altezza_logica: f32,
) -> (i32, i32, i32, i32) {
    let fascia = ((larghezza_logica * scala).round() as i32).min(larghezza);
    let sinistra = (larghezza - fascia) / 2;
    let alto = ((MARGINE_AURA * scala).round() as i32).min(altezza);
    let basso = ((altezza_logica * scala).round() as i32).clamp(alto, altezza);
    (sinistra, alto, sinistra + fascia, basso)
}

/// Regione della finestra della pillola ritirata: la linea `LARGHEZZA_LINEA` × `ALTEZZA_LINEA`
/// al centro, attaccata al bordo alto dello schermo (sotto il margine che sporge).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn regione_linea(larghezza: i32, altezza: i32, scala: f32) -> (i32, i32, i32, i32) {
    use crate::sistema::ritirata::{ALTEZZA_LINEA, LARGHEZZA_LINEA};
    let fascia = ((LARGHEZZA_LINEA * scala).round() as i32).min(larghezza);
    let sinistra = (larghezza - fascia) / 2;
    let alto = ((MARGINE_AURA * scala).round() as i32).min(altezza);
    let basso = (alto + ((ALTEZZA_LINEA * scala).round() as i32).max(1)).min(altezza);
    (sinistra, alto, sinistra + fascia, basso)
}

/// Limita disegno e clic della finestra alla regione di `regione_pillola`: fuori dalla fascia
/// la finestra non esiste per il mouse. Così la finestra della pillola può restare sempre grande
/// quanto la pillola più grande senza rubare clic.
#[cfg(windows)]
pub fn ritaglia_alla_pillola(finestra: &slint::Window, (larghezza_logica, altezza_logica): (f32, f32)) {
    let dimensioni = finestra.size();
    let rettangolo = regione_pillola(
        dimensioni.width as i32,
        dimensioni.height as i32,
        finestra.scale_factor(),
        larghezza_logica,
        altezza_logica,
    );
    applica_regione(finestra, rettangolo);
}

/// Ritaglia la finestra della pillola alla linea della ritirata.
#[cfg(windows)]
pub fn ritaglia_a_linea(finestra: &slint::Window) {
    let dimensioni = finestra.size();
    let rettangolo = regione_linea(dimensioni.width as i32, dimensioni.height as i32, finestra.scale_factor());
    applica_regione(finestra, rettangolo);
}

#[cfg(windows)]
fn applica_regione(finestra: &slint::Window, rettangolo: (i32, i32, i32, i32)) {
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn};

    thread_local! {
        // Ultimo ritaglio applicato (hwnd, rettangolo): rifarlo uguale ridisegnerebbe per niente.
        static ULTIMO: std::cell::Cell<(isize, (i32, i32, i32, i32))> = const { std::cell::Cell::new((0, (0, 0, 0, 0))) };
    }
    let Some(hwnd) = maniglia(finestra) else { return };
    let chiave = (hwnd, rettangolo);
    if ULTIMO.with(|u| u.replace(chiave)) == chiave {
        return;
    }
    senza_barra_del_titolo(hwnd);
    let (sinistra, alto, destra, basso) = rettangolo;
    // SAFETY: hwnd valido finché esiste la finestra winit; dopo SetWindowRgn riuscita la
    // regione appartiene al sistema, se fallisce va liberata qui.
    unsafe {
        let regione = CreateRectRgn(sinistra, alto, destra, basso);
        if regione != 0 && SetWindowRgn(hwnd, regione, 1) == 0 {
            DeleteObject(regione);
        }
    }
}

/// L'HWND della finestra winit di `finestra` (`None` finché non esiste).
#[cfg(windows)]
pub fn maniglia(finestra: &slint::Window) -> Option<isize> {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    finestra
        .with_winit_window(|w| {
            let maniglia = w.window_handle().ok()?;
            match maniglia.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            }
        })
        .flatten()
}

/// All'uscita: toglie dallo schermo ogni finestra di isola, subito. Serve quando dopo il ciclo eventi il
/// processo vive ancora (un'installazione può durare più di 90 secondi): resterebbero lì, bloccate.
///
/// Funziona senza che nessuno legga più i messaggi: sul thread dell'interfaccia `hide()` arriva fino a
/// `ShowWindow(SW_HIDE)` nella chiamata stessa (winit 0.30.13: `Window::set_visible`,
/// `execute_in_thread`, `apply_diff`). Lasciar cadere una finestra invece non basta: Slint la tiene viva
/// finché è mostrata, e winit ne accoda la distruzione con un messaggio. Lo prova
/// `finestre_vere_via_dallo_schermo`.
pub fn nascondi_tutte(apertura: &crate::pannello::Apertura, pillola: &crate::Pillola) {
    nascondi_le_nostre(apertura, pillola);
    #[cfg(windows)]
    nascondi_le_altre();
}

/// Impostazioni, pannello e pillola. La pillola per ultima: il pannello, chiudendosi, la fa tornare.
fn nascondi_le_nostre(apertura: &crate::pannello::Apertura, pillola: &crate::Pillola) {
    crate::finestra_impostazioni::spegni();
    apertura.chiudi();
    let _ = pillola.hide();
}

/// Quelle che non sono nostre ma stanno nel processo: la scelta di un file, che ha un thread suo. A lei
/// si chiede soltanto, senza aspettarla.
#[cfg(windows)]
fn nascondi_le_altre() {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE};
    for (hwnd, thread) in visibili() {
        // SAFETY: nessun puntatore; una finestra sparita nel frattempo dà solo un errore.
        unsafe {
            if thread != GetCurrentThreadId() {
                ShowWindowAsync(hwnd, SW_HIDE);
            }
        }
    }
}

/// Le finestre di primo livello di questo processo segnate come visibili, col loro thread. C'è anche
/// quella di servizio di winit, che non mostra niente.
#[cfg(windows)]
fn visibili() -> Vec<(isize, u32)> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn una(hwnd: HWND, elenco: LPARAM) -> BOOL {
        let mut processo = 0;
        // SAFETY: `elenco` è il `Vec` qui sotto, vivo e non usato da altri finché `EnumWindows` non
        // ritorna; `processo` è locale. Una finestra sparita nel frattempo dà zero.
        unsafe {
            let thread = GetWindowThreadProcessId(hwnd, &mut processo);
            if processo == std::process::id() && IsWindowVisible(hwnd) != 0 {
                (*(elenco as *mut Vec<(isize, u32)>)).push((hwnd, thread));
            }
        }
        1
    }
    let mut elenco: Vec<(isize, u32)> = Vec::new();
    // SAFETY: la funzione ha la firma richiesta, e il puntatore vale per tutta la chiamata.
    unsafe { EnumWindows(Some(una), std::ptr::from_mut(&mut elenco) as LPARAM) };
    elenco
}

/// Rimette la finestra in cima a quelle «sempre in primo piano» senza attivarla né spostarla
/// (un'altra finestra sempre in primo piano può esserle passata sopra).
#[cfg(windows)]
pub fn metti_sopra(finestra: &slint::Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    };
    let Some(hwnd) = maniglia(finestra) else { return };
    // SAFETY: hwnd di una finestra viva di questo thread; nessun puntatore passato.
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

#[cfg(not(windows))]
pub fn metti_sopra(_finestra: &slint::Window) {}

/// Il monitor (HMONITOR) su cui sta la finestra; 0 se non si sa.
#[cfg(windows)]
pub fn monitor_di(finestra: &slint::Window) -> isize {
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
    // SAFETY: MonitorFromWindow accetta qualunque hwnd (anche nascosta) e non scrive nulla.
    maniglia(finestra).map(|h| unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }).unwrap_or(0)
}

#[cfg(not(windows))]
pub fn monitor_di(_finestra: &slint::Window) -> isize {
    0
}

/// Dov'è il mouse (pixel fisici dello schermo virtuale).
#[cfg(windows)]
pub fn cursore() -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: `p` è un POINT valido da riempire.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

#[cfg(not(windows))]
pub fn cursore() -> Option<(i32, i32)> {
    None
}

/// Clic passanti: con `si` il mouse attraversa la finestra e arriva a quella sotto (Windows:
/// `WS_EX_TRANSPARENT | WS_EX_LAYERED`, impostati da winit). Un layered senza attributi può non
/// essere disegnato: si fissa l'opacità piena (la linea è opaca e la regione la ritaglia esatta).
pub fn clic_passanti(finestra: &slint::Window, si: bool) {
    finestra.with_winit_window(|w| {
        if let Err(e) = w.set_cursor_hittest(!si) {
            eprintln!("clic passanti non impostati: {e}");
        }
    });
    #[cfg(windows)]
    if si {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetLayeredWindowAttributes, LWA_ALPHA};
        if let Some(hwnd) = maniglia(finestra) {
            // SAFETY: hwnd di una finestra viva di questo thread, ora layered.
            unsafe {
                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            }
        }
    }
}

/// Procedura che la pillola aveva prima della nostra. NON è la procedura di classe di winit:
/// prima di mostrare la finestra Slint vi installa AccessKit (`SubclassingAdapter` di
/// accesskit_windows), che a sua volta inoltra a winit. Va quindi inoltrato sempre a questa
/// (mai a `GetClassLongPtrW`, che salterebbe AccessKit). Solo la pillola la usa.
#[cfg(windows)]
static PROCEDURA_PRECEDENTE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Toglie la barra del titolo "classica" che Windows disegnerebbe sopra la pillola.
///
/// Le finestre di winit senza cornice tengono gli stili `WS_CAPTION | WS_BORDER` e allargano
/// l'area client a tutta la finestra. Finché la finestra non ha una regione, la cornice la
/// disegna DWM, e non si vede. Con `SetWindowRgn` DWM smette di disegnarla e a ogni cambio di
/// attivazione (`WM_NCACTIVATE`: clic sulla pillola, pannello che si chiude, clic altrove)
/// `DefWindowProc` dipinge con GDI la barra del titolo classica (una striscia chiara a gradiente)
/// sopra la pillola, che resta lì finché Slint non ridisegna quella zona. Con `lParam = -1`
/// `DefWindowProc` aggiorna lo stato di attivazione senza ridisegnare l'area non client (vedi la
/// documentazione di WM_NCACTIVATE); AccessKit e winit ricevono il messaggio come prima.
#[cfg(windows)]
fn senza_barra_del_titolo(hwnd: isize) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, GetWindowLongPtrW, SetWindowLongPtrW, GWLP_WNDPROC, WM_NCACTIVATE, WNDPROC,
    };
    use std::sync::atomic::Ordering;

    unsafe extern "system" fn procedura(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: il valore è la procedura precedente letta da GetWindowLongPtrW prima di
        // sostituirla (mai zero quando questa procedura è installata).
        let originale: WNDPROC = unsafe { std::mem::transmute(PROCEDURA_PRECEDENTE.load(Ordering::Relaxed)) };
        let lparam = if msg == WM_NCACTIVATE { -1 } else { lparam };
        unsafe { CallWindowProcW(originale, hwnd, msg, wparam, lparam) }
    }

    let nostra = procedura as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT as usize as isize;
    // SAFETY: hwnd è una finestra viva del thread dell'interfaccia; la procedura sostituita è
    // salvata prima dell'installazione, così nessun messaggio arriva a `procedura` senza di essa.
    unsafe {
        let attuale = GetWindowLongPtrW(hwnd, GWLP_WNDPROC);
        if attuale == 0 || attuale == nostra {
            return;
        }
        PROCEDURA_PRECEDENTE.store(attuale, Ordering::Relaxed);
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, nostra);
    }
}

/// Altrove la finestra resta intera (fascia trasparente cliccabile ai lati).
#[cfg(not(windows))]
pub fn ritaglia_alla_pillola(_finestra: &slint::Window, _visibile: (f32, f32)) {}

#[cfg(not(windows))]
pub fn ritaglia_a_linea(_finestra: &slint::Window) {}

#[cfg(windows)]
fn area_di_lavoro(monitor: &winit::monitor::MonitorHandle) -> RettangoloFisico {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    use winit::platform::windows::MonitorHandleExtWindows;

    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    // SAFETY: `hmonitor` viene da un MonitorHandle valido; `info` è inizializzata con cbSize.
    if unsafe { GetMonitorInfoW(monitor.hmonitor(), &mut info) } != 0 {
        let r = info.rcWork;
        return RettangoloFisico { x: r.left, y: r.top, larghezza: r.right - r.left, altezza: r.bottom - r.top };
    }
    monitor_intero(monitor)
}

#[cfg(not(windows))]
fn area_di_lavoro(monitor: &winit::monitor::MonitorHandle) -> RettangoloFisico {
    monitor_intero(monitor)
}

fn monitor_intero(monitor: &winit::monitor::MonitorHandle) -> RettangoloFisico {
    let p = monitor.position();
    let s = monitor.size();
    RettangoloFisico { x: p.x, y: p.y, larghezza: s.width as i32, altezza: s.height as i32 }
}

#[cfg(test)]
mod test {
    use super::*;

    fn area(x: i32, y: i32, larghezza: i32, altezza: i32) -> RettangoloFisico {
        RettangoloFisico { x, y, larghezza, altezza }
    }

    #[test]
    fn centrata_su_monitor_1920_scala_1() {
        assert_eq!(posizione_pillola(area(0, 0, 1920, 1040), 1.0, 456.0, MARGINE_LOGICO), (732, -8));
    }

    #[test]
    fn centrata_con_scala_175() {
        let (x, y) = posizione_pillola(area(0, 0, 2560, 1528), 1.75, 456.0, MARGINE_LOGICO);
        assert_eq!(x, (2560 - 798) / 2);
        // Margine 8 × 1,75: la finestra sporge di 14 px sopra lo schermo.
        assert_eq!(y, -14);
        // Un margine che non cade sul pixel (-10 × 1,75 = -17,5) si arrotonda lontano da zero.
        assert_eq!(posizione_pillola(area(0, 0, 2560, 1528), 1.75, 456.0, -10.0).1, -18);
    }

    fn aree() -> [(RettangoloFisico, f32); 4] {
        [
            (area(0, 0, 1920, 1040), 1.0),
            (area(0, 0, 2560, 1528), 1.75),
            (area(-1920, 0, 1920, 1080), 1.25),
            (area(0, 40, 1366, 728), 1.5),
        ]
    }

    #[test]
    fn misure_della_pillola_come_twocode() {
        // Ridisegno F4, Task 3 (spec §5.8): riposo 116 × 32, altezze 32 / 36 / 40, bloccante 540.
        assert_eq!((LARGHEZZA_PILLOLA, ALTEZZA_PILLOLA), (116.0, 32.0), "a riposo");
        assert_eq!((LARGHEZZA_ATTENZIONE, ALTEZZA_ATTENZIONE), (400.0, 36.0), "che chiama");
        assert_eq!((LARGHEZZA_BLOCCANTE, ALTEZZA_BLOCCANTE), (540.0, 40.0), "bloccante");
        // La finestra: la bloccante più le orecchie (10) e il margine (8) tutt'intorno.
        assert_eq!((ORECCHIO, MARGINE_AURA), (10.0, 8.0));
        assert_eq!((LARGHEZZA_FINESTRA_PILLOLA, ALTEZZA_FINESTRA_PILLOLA), (576.0, 56.0));
    }

    /// Ridisegno F4, Task 3: il ritaglio è la pillola con le sue orecchie (10 per parte), dal
    /// bordo alto dello schermo (sotto il margine che sporge) al fondo della pillola. Fuori, a
    /// destra e a sinistra delle orecchie e sotto la pillola, i clic passano.
    #[test]
    fn regione_comprende_le_orecchie() {
        assert_eq!(visibile_pillola(116.0, 32.0), (136.0, 40.0));
        assert_eq!(visibile_pillola(540.0, 40.0), (560.0, 48.0));
        // Finestra 576 × 56: a riposo la fascia va da 220 a 356 (116 + 2 × 10), alta fino a 40.
        let (l, a) = visibile_pillola(116.0, 32.0);
        assert_eq!(regione_pillola(576, 56, 1.0, l, a), (220, 8, 356, 40));
        // L'orecchio sinistro (210..220 logici nella finestra, pillola da 230) sta dentro.
        let (sinistra, _, destra, _) = regione_pillola(576, 56, 1.0, l, a);
        let bordo = (576.0 - 116.0) / 2.0;
        assert!(sinistra as f32 <= bordo - ORECCHIO && destra as f32 >= bordo + 116.0 + ORECCHIO);
        // Bloccante: 560 di 576, i margini ai lati restano fuori.
        let (l, a) = visibile_pillola(540.0, 40.0);
        assert_eq!(regione_pillola(576, 56, 1.0, l, a), (8, 8, 568, 48));
        // A 1,75 (finestra 1008 × 98): margine 14, riposo 238 × fino a 70.
        let (l, a) = visibile_pillola(116.0, 32.0);
        assert_eq!(regione_pillola(1008, 98, 1.75, l, a), (385, 14, 623, 70));
    }

    /// Ridisegno F1: finestra 820 × 340 (isola 800 più le orecchie di 10), centrata come la
    /// pillola; gli occhi del pannello (a metà della riga alta, 22) partono dove stavano quelli
    /// della pillola a riposo (16): `SCARTO_OCCHI_PANNELLO_Y` = 16 − 22. Al pixel fisico.
    #[test]
    fn pannello_820_per_340_e_occhi_alla_partenza() {
        assert_eq!((LARGHEZZA_FINESTRA_PANNELLO, ALTEZZA_PANNELLO), (820.0, 340.0));
        assert_eq!((LARGHEZZA_PANNELLO, ALTEZZA_RIGA_PANNELLO), (800.0, 44.0));
        assert_eq!(SCARTO_OCCHI_PANNELLO_Y, 16.0 - 22.0);
        for (a, scala) in aree().into_iter().chain([(area(0, 0, 1920, 1040), 1.25)]) {
            let (px, py) = posizione_pillola(a, scala, LARGHEZZA_FINESTRA_PILLOLA, MARGINE_LOGICO);
            let (qx, qy) = posizione_pannello(a, scala);
            let larghezza = (820.0 * scala).round() as i32;
            assert_eq!(qx, a.x + (a.larghezza - larghezza) / 2, "centrata per 820 a scala {scala}");
            let centro_pillola = px as f32 + (LARGHEZZA_FINESTRA_PILLOLA * scala).round() / 2.0;
            let centro_pannello = qx as f32 + larghezza as f32 / 2.0;
            assert!((centro_pillola - centro_pannello).abs() <= 1.0, "x a scala {scala}: {centro_pillola} vs {centro_pannello}");
            // Gli occhi della pillola a riposo: 16 sotto il suo bordo alto; quelli del pannello
            // partono da metà riga più lo scarto.
            let occhi_pillola = py as f32 + (MARGINE_AURA + 16.0) * scala;
            let partenza = qy as f32 + (ALTEZZA_RIGA_PANNELLO / 2.0 + SCARTO_OCCHI_PANNELLO_Y) * scala;
            assert!((occhi_pillola - partenza).abs() <= 1.0, "y a scala {scala}: {occhi_pillola} vs {partenza}");
            // Il pannello resta dentro l'area di lavoro.
            assert!(qx >= a.x && qy >= a.y);
            assert!(qx + larghezza <= a.x + a.larghezza);
        }
        for scala in [1.0, 1.25, 1.75] {
            assert_eq!(posizione_pannello(area(0, 0, 1920, 1040), scala).0, (1920 - (820.0 * scala).round() as i32) / 2);
        }
    }

    #[test]
    fn da_ti_cerca_gli_occhi_del_pannello_partono_da_quelli_della_pillola() {
        // Nella pillola che chiama gli occhi stanno a sinistra (ridisegno F4, Task 5): al centro
        // della fascia di 28 dopo il margine di 14, cioè a 28 px dal bordo. In altezza a metà
        // della pillola (36 o 40), che è più alta della riga del pannello (32). Il pannello, aperto
        // da lì, fa partire i suoi occhi da `partenza-occhi` = scarto rispetto al proprio centro,
        // poi li porta al centro.
        let occhi_dal_bordo = 14.0 + 28.0 / 2.0;
        for (larghezza, altezza, scarto, nome) in [
            (400.0, 36.0, SCARTO_OCCHI_ATTENZIONE, "attenzione"),
            (540.0, 40.0, SCARTO_OCCHI_BLOCCANTE, "bloccante"),
        ] {
            for (a, scala) in aree() {
                let (px, py) = posizione_pillola(a, scala, LARGHEZZA_FINESTRA_PILLOLA, MARGINE_LOGICO);
                let (qx, qy) = posizione_pannello(a, scala);
                let bordo_pillola = px as f32 + (LARGHEZZA_FINESTRA_PILLOLA - larghezza) / 2.0 * scala;
                let occhi_x = bordo_pillola + occhi_dal_bordo * scala;
                let centro_pannello = qx as f32 + (LARGHEZZA_FINESTRA_PANNELLO * scala).round() / 2.0;
                let partenza_x = centro_pannello + scarto.0 * scala;
                assert!((occhi_x - partenza_x).abs() <= 1.0, "{nome} x a scala {scala}: {occhi_x} vs {partenza_x}");
                // Lo scarto della pillola è rispetto ai suoi occhi a riposo; il pannello ci somma
                // `SCARTO_OCCHI_PANNELLO_Y` (la sua riga alta è più alta della pillola).
                let occhi_y = py as f32 + (MARGINE_AURA + altezza / 2.0) * scala;
                let partenza_y = qy as f32 + (ALTEZZA_RIGA_PANNELLO / 2.0 + SCARTO_OCCHI_PANNELLO_Y + scarto.1) * scala;
                assert!((occhi_y - partenza_y).abs() <= 1.0, "{nome} y a scala {scala}: {occhi_y} vs {partenza_y}");
            }
        }
    }

    #[test]
    fn pillola_e_pannello_attaccati_al_bordo_alto() {
        // Come il notch: il bordo superiore della pillola (sotto il margine) tocca il
        // bordo alto dell'area di lavoro e il pannello parte da lì. Entro mezzo pixel fisico.
        for (a, scala) in aree() {
            let (_, py) = posizione_pillola(a, scala, LARGHEZZA_FINESTRA_PILLOLA, MARGINE_LOGICO);
            let bordo_pillola = py as f32 + MARGINE_AURA * scala;
            assert!((bordo_pillola - a.y as f32).abs() <= 0.5, "pillola a scala {scala}: {bordo_pillola} vs {}", a.y);
            let (_, qy) = posizione_pannello(a, scala);
            assert_eq!(qy, a.y, "pannello a scala {scala}");
        }
    }

    #[test]
    fn regione_della_pillola_sotto_il_margine() {
        // Finestra 576 × 56 logici. La regione parte dove inizia lo schermo (sotto il margine che
        // sporge) e finisce in fondo alla pillola, non in fondo alla finestra (la fascia vuota
        // sotto ruberebbe clic). Che chiama: 400 + 20 di orecchie, fino a 8 + 36; pulsanti a
        // destra compresi.
        let (l, a) = visibile_pillola(400.0, 36.0);
        assert_eq!(regione_pillola(576, 56, 1.0, l, a), (78, 8, 498, 44));
        // Mai fuori dalla finestra.
        assert_eq!(regione_pillola(576, 56, 1.0, 700.0, 90.0), (0, 8, 576, 56));
        // L'alto della regione coincide col bordo alto dell'area di lavoro.
        let (_, py) = posizione_pillola(area(0, 0, 2560, 1528), 1.75, LARGHEZZA_FINESTRA_PILLOLA, MARGINE_LOGICO);
        assert_eq!(py + 14, 0);
    }

    #[test]
    fn regione_della_linea_al_bordo_alto() {
        // Finestra 576 × 56: linea 300 × 5 al centro, dal bordo alto dello schermo (y = 8).
        assert_eq!(regione_linea(576, 56, 1.0), (138, 8, 438, 13));
        // A 1,75 (1008 × 98): 525 × 9, sotto i 14 px di margine che sporgono.
        assert_eq!(regione_linea(1008, 98, 1.75), (241, 14, 766, 23));
    }

    fn monitor(nome: &str, principale: bool, x: i32, larghezza_px: u32, altezza_px: u32) -> InfoMonitor {
        InfoMonitor {
            nome: nome.to_owned(),
            principale,
            area: area(x, 0, larghezza_px as i32, altezza_px as i32 - 40),
            scala: 1.0,
            larghezza_px,
            altezza_px,
        }
    }

    const SECONDO: &str = "\\\\.\\DISPLAY2";

    #[test]
    fn senza_preferenza_il_principale() {
        let elenco = [monitor(SECONDO, false, -2560, 2560, 1440), monitor("\\\\.\\DISPLAY1", true, 0, 1920, 1080)];
        assert_eq!(scegli_monitor(&elenco, None), Some(1));
        // Un preferito vuoto (nome illeggibile) vale come nessuna preferenza.
        assert_eq!(scegli_monitor(&elenco, Some("")), Some(1));
    }

    #[test]
    fn preferito_presente_scelto() {
        let elenco = [monitor("\\\\.\\DISPLAY1", true, 0, 1920, 1080), monitor(SECONDO, false, 1920, 2560, 1440)];
        assert_eq!(scegli_monitor(&elenco, Some(SECONDO)), Some(1));
        assert_eq!(scegli_monitor(&elenco, Some("\\\\.\\DISPLAY1")), Some(0));
    }

    #[test]
    fn monitor_scollegato_usa_il_principale_e_poi_torna() {
        let principale = monitor("\\\\.\\DISPLAY1", true, 0, 1920, 1080);
        let secondo = monitor(SECONDO, false, 1920, 2560, 1440);
        // Il preferito manca: il principale (la preferenza resta com'è, la passa chi chiama).
        assert_eq!(scegli_monitor(std::slice::from_ref(&principale), Some(SECONDO)), Some(0));
        // L'elenco ha di nuovo il preferito: si torna a lui.
        assert_eq!(scegli_monitor(&[principale, secondo], Some(SECONDO)), Some(1));
    }

    #[test]
    fn nessun_principale_il_primo_ed_elenco_vuoto_nessuno() {
        let elenco = [monitor("A", false, 0, 1920, 1080), monitor("B", false, 1920, 1920, 1080)];
        assert_eq!(scegli_monitor(&elenco, None), Some(0));
        assert_eq!(scegli_monitor(&elenco, Some("C")), Some(0));
        assert_eq!(scegli_monitor(&[], None), None);
        assert_eq!(scegli_monitor(&[], Some(SECONDO)), None);
    }

    #[test]
    fn etichette_dei_monitor() {
        let elenco = [
            monitor("\\\\.\\DISPLAY1", true, 0, 1920, 1080),
            monitor(SECONDO, false, 1920, 2560, 1440),
            monitor("\\\\.\\DISPLAY3", false, -1280, 1280, 1024),
        ];
        assert_eq!(etichetta_monitor(&elenco, 0), "Schermo principale");
        // N conta dall'ordine per x: il terzo (x = -1280) è il numero 1, il principale il 2, questo il 3.
        assert_eq!(etichetta_monitor(&elenco, 1), "Schermo 3 · 2560×1440");
        assert_eq!(etichetta_monitor(&elenco, 2), "Schermo 1 · 1280×1024");
        // Il caso semplice: principale a sinistra, secondo a destra.
        assert_eq!(etichetta_monitor(&elenco[..2], 1), "Schermo 2 · 2560×1440");
        // Fuori elenco: niente panico.
        assert_eq!(etichetta_monitor(&elenco, 9), "Schermo");
    }

    #[test]
    fn la_preferenza_dei_servizi_guida_la_scelta() {
        let elenco = [monitor("\\\\.\\DISPLAY1", true, 0, 1920, 1080), monitor(SECONDO, false, 1920, 2560, 1440)];
        assert_eq!(monitor_in_uso(&elenco), Some(0));
        imposta_schermo_preferito(Some(SECONDO.to_owned()));
        assert_eq!(monitor_in_uso(&elenco), Some(1));
        imposta_schermo_preferito(None);
        assert_eq!(monitor_in_uso(&elenco), Some(0));
    }

    #[test]
    fn monitor_secondario_a_sinistra() {
        let (x, y) = posizione_pillola(area(-1920, 0, 1920, 1080), 1.0, 456.0, MARGINE_LOGICO);
        assert_eq!(x, -1920 + (1920 - 456) / 2);
        assert!(x < 0);
        assert_eq!(y, -8);
    }

    /// Pannello e Impostazioni aperti, all'uscita: non resta niente, nemmeno la pillola, che il pannello
    /// chiudendosi fa tornare.
    #[test]
    fn all_uscita_non_resta_nessuna_finestra() {
        use slint::ComponentHandle;
        let cartella = tempfile::tempdir().unwrap();
        let (_spegni, p, pillola, _a) = crate::ponte::test::ponte_su(cartella.path());
        let apertura = crate::pannello::Apertura::collega(&pillola, p);
        pillola.show().unwrap();
        apertura.apri();
        crate::finestra_impostazioni::apri_impostazioni();
        let impostazioni = crate::finestra_impostazioni::aperta().expect("aperte").upgrade().unwrap();
        let pannello = apertura.pannello_di_prova().expect("aperto");
        assert!(pannello.window().is_visible() && impostazioni.window().is_visible());
        nascondi_tutte(&apertura, &pillola);
        assert!(!impostazioni.window().is_visible(), "Impostazioni");
        assert!(!pannello.window().is_visible(), "pannello");
        assert!(!pillola.window().is_visible(), "pillola");
        assert!(crate::finestra_impostazioni::aperta().is_none() && !apertura.aperto());
    }

    /// I titoli di quelle che si vedono, tranne la finestra di servizio di winit.
    #[cfg(windows)]
    fn titoli() -> Vec<String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowTextW};
        let testo = |f: unsafe extern "system" fn(isize, windows_sys::core::PWSTR, i32) -> i32, hwnd| {
            let mut b = [0u16; 128];
            // SAFETY: il buffer è locale, con la sua lunghezza.
            let n = unsafe { f(hwnd, b.as_mut_ptr(), b.len() as i32) };
            String::from_utf16_lossy(&b[..n as usize])
        };
        let vere = visibili().into_iter().filter(|(h, _)| testo(GetClassNameW, *h) != "Winit Thread Event Target");
        let mut t: Vec<_> = vere.map(|(h, _)| testo(GetWindowTextW, h)).collect();
        t.sort();
        t
    }

    /// Le stesse, e la scelta di un file, vere, a ciclo eventi finito: Windows non le vede più.
    #[cfg(windows)]
    #[test]
    #[ignore = "apre finestre vere per un paio di secondi: si lancia a mano, da sola"]
    fn finestre_vere_via_dallo_schermo() {
        use slint::ComponentHandle;
        crate::test_ui::piattaforma_vera();
        let cartella = tempfile::tempdir().unwrap();
        let (_spegni, p, pillola, _a) = crate::ponte::test::ponte_su(cartella.path());
        let apertura = crate::pannello::Apertura::collega(&pillola, p);
        pillola.show().unwrap();
        let ap = apertura.clone();
        slint::Timer::single_shot(Duration::from_millis(200), move || {
            ap.apri_fisso();
            crate::finestra_impostazioni::apri_impostazioni();
            crate::sistema::scegli_file::scegli_json(Box::new(|_| ()));
        });
        // La scelta del file arriva quando vuole, dal suo thread.
        let aspetta = slint::Timer::default();
        let inizio = std::time::Instant::now();
        aspetta.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
            if titoli().len() == 3 || inizio.elapsed() > Duration::from_secs(10) {
                let _ = slint::quit_event_loop();
            }
        });
        slint::run_event_loop_until_quit().unwrap();
        let file = "Scegli il file del client";
        assert_eq!(titoli(), ["Impostazioni · isola", "ItsyHome — pannello", file], "finito il ciclo eventi sono ancora lì");
        nascondi_le_nostre(&apertura, &pillola);
        assert_eq!(titoli(), [file], "subito, senza leggere messaggi");
        nascondi_le_altre();
        let inizio = std::time::Instant::now();
        while !titoli().is_empty() {
            assert!(inizio.elapsed() < Duration::from_secs(5), "si vedono ancora: {:?}", titoli());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
