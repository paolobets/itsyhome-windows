//! Notifiche di sistema (toast su Windows) con `notify-rust`. Mai un errore visibile: se il
//! sistema non le mostra (notifiche spente, «Non disturbare», servizio assente) resta solo una
//! riga nel log.
//!
//! Un solo thread per tutti i toast, con una coda corta (mostrare un toast passa da WinRT e non
//! deve fermare l'interfaccia; una raffica oltre la coda si scarta, scrivendolo nel log).
//!
//! Su Windows i toast escono a nome «ItsyHome»: l'app registra il proprio identificativo
//! (AUMID) sotto `HKCU\Software\Classes\AppUserModelId\ItsyHome.Assistente` con `DisplayName` e
//! `IconUri`, come fanno le app non pacchettizzate. Senza registrazione (prove locali) escono a
//! nome di Windows PowerShell, l'identificativo predefinito di notify-rust. Il clic sul toast non
//! apre nulla (servirebbe un attivatore COM).
//!
//! Il suono (H2, Task 4; D15, P14). Su Windows un toast col suono chiede
//! `Notification::sound_name("Default")`: notify-rust 4.19.0 (`windows.rs::build_toast`) lo mappa su
//! `winrt_notification::Sound::Default`, e tauri-winrt-notification 0.8.1 (`create_template`, ramo
//! `if sound != Sound::Default`) per `Sound::Default` **non scrive nessun elemento `<audio>`**:
//! Windows suona allora il suono predefinito del toast. Senza `sound_name` scrive
//! `<audio silent="true"/>` (test `create_template_xml_simple`): per questo i toast di prima di H2
//! erano muti, e lo restano quando il suono non c'è. Schema del toast, elemento `audio`
//! (learn.microsoft.com/uwp/schemas/tiles/toastschema/element-audio, letto il 25/12/2026):
//! `silent` vale `false` di serie, e senza `src` suona il suono predefinito. Fuori da Windows
//! `sound_name` non si usa (non è stato letto né provato: D15). Il suono va concesso prima dal
//! `Suonatore` del ponte (H2-4); qui si obbedisce e basta.
//!
//! Nei log mai titoli o testi delle notifiche (D20, H2-7).

use std::path::Path;
// La coda e il thread dei toast non esistono nei test (`mostra_con_suono` conta e basta).
#[cfg(not(test))]
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
#[cfg(any(windows, not(test)))]
use std::sync::OnceLock;

/// Identificativo dei toast dell'assistente.
// Lo usa solo il codice di Windows.
#[cfg_attr(not(windows), allow(dead_code))]
pub const AUMID: &str = "ItsyHome.Assistente";
/// Quanti toast possono aspettare il loro turno.
#[cfg(not(test))]
const CODA: usize = 8;

/// L'AUMID registrato con successo (altrimenti i toast usano quello di PowerShell).
#[cfg(windows)]
static REGISTRATO: OnceLock<String> = OnceLock::new();
#[cfg(not(test))]
static INVIO: OnceLock<Option<SyncSender<(String, String, bool)>>> = OnceLock::new();

/// Registra l'identificativo dei toast in HKCU con nome e icona (scritta in `cartella`).
#[cfg(windows)]
pub fn registra(cartella: &Path) -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    let icona = cartella.join("icona-notifiche.png");
    let png: &[u8] = include_bytes!("../../assets/tray.png");
    if std::fs::read(&icona).ok().as_deref() != Some(png) {
        std::fs::create_dir_all(cartella)
            .and_then(|_| std::fs::write(&icona, png))
            .map_err(|e| format!("icona delle notifiche non scritta: {e}"))?;
    }
    let chiave = CURRENT_USER
        .create(format!(r"Software\Classes\AppUserModelId\{AUMID}"))
        .map_err(|e| format!("identificativo delle notifiche non registrato: {e}"))?;
    chiave
        .set_string("DisplayName", "ItsyHome")
        .and_then(|_| chiave.set_string("IconUri", icona.to_string_lossy()))
        .map_err(|e| format!("identificativo delle notifiche non registrato: {e}"))?;
    let _ = REGISTRATO.set(AUMID.to_owned());
    Ok(())
}

#[cfg(not(windows))]
pub fn registra(_cartella: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(not(test))]
fn coda() -> Option<&'static SyncSender<(String, String, bool)>> {
    INVIO
        .get_or_init(|| {
            let (tx, rx) = sync_channel::<(String, String, bool)>(CODA);
            let avviato = std::thread::Builder::new().name("notifiche".into()).spawn(move || {
                for (titolo, messaggio, suono) in rx {
                    let mut n = notify_rust::Notification::new();
                    n.appname("ItsyHome").summary(&titolo).body(&messaggio);
                    #[cfg(windows)]
                    if let Some(id) = REGISTRATO.get() {
                        n.app_id(id);
                    }
                    // Il suono predefinito del toast (vedi in testa); senza, il toast è muto.
                    #[cfg(windows)]
                    if suono {
                        n.sound_name("Default");
                    }
                    // Fuori da Windows il suono non c'è (D15, P15).
                    #[cfg(not(windows))]
                    let _ = suono;
                    if let Err(e) = n.show() {
                        eprintln!("notifica di sistema non mostrata: {e}");
                    }
                }
            });
            match avviato {
                Ok(_) => Some(tx),
                Err(e) => {
                    eprintln!("notifiche di sistema non disponibili: {e}");
                    None
                }
            }
        })
        .as_ref()
}

/// Mette un toast in coda, col suono delle notifiche se `suono`. Ritorna subito.
#[cfg(test)]
pub fn mostra_con_suono(titolo: &str, messaggio: &str, suono: bool) {
    // Nei test mai una notifica vera (finirebbe nel centro notifiche dell'utente) né un suono: si
    // conta soltanto, un toast per chiamata come prima di H2.
    CHIAMATE_PROVA.with(|c| c.set(c.get() + 1));
    if suono {
        SUONI_TOAST_PROVA.with(|c| c.set(c.get() + 1));
    }
    let _ = (titolo, messaggio);
}

#[cfg(test)]
thread_local! {
    /// Quante volte questo test (questo thread) ha chiesto una notifica: nessuna è partita. Per
    /// thread, così un altro test in parallelo non altera il conto.
    pub static CHIAMATE_PROVA: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Quante di quelle notifiche avrebbero suonato (H2, Task 4).
    pub static SUONI_TOAST_PROVA: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Mette un toast in coda, col suono delle notifiche se `suono` (solo Windows). Ritorna subito.
/// Il log dice solo che cosa è successo, mai il titolo (D20).
#[cfg(not(test))]
pub fn mostra_con_suono(titolo: &str, messaggio: &str, suono: bool) {
    let Some(tx) = coda() else { return };
    match tx.try_send((titolo.to_owned(), messaggio.to_owned(), suono)) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => eprintln!("notifica di sistema scartata (troppe in coda)"),
        Err(TrySendError::Disconnected(_)) => eprintln!("notifica di sistema non mostrata (coda chiusa)"),
    }
}

#[cfg(test)]
mod test {
    /// H2-7, D20: nei log niente titoli né testi delle notifiche. Nel sorgente fino ai test nessun
    /// `eprintln!` nomina `titolo` o `messaggio` (aghi composti con `concat!`, così il test non
    /// trova se stesso).
    #[test]
    fn notifiche_senza_titoli_nei_log() {
        let tutto = include_str!("notifiche.rs");
        let fine = tutto.find(concat!("mod ", "test {")).expect("il modulo dei test");
        let codice = &tutto[..fine];
        let righe: Vec<&str> = codice.match_indices(concat!("eprint", "ln!(")).map(|(i, _)| codice[i..].split(';').next().unwrap_or_default()).collect();
        assert!(!righe.is_empty(), "il file scrive nel log");
        for r in righe {
            for ago in [concat!("tito", "lo"), concat!("messa", "ggio")] {
                assert!(!r.contains(ago), "{ago} nel log: {r}");
            }
        }
    }

    /// `CHIAMATE_PROVA` conta un toast per chiamata, con o senza suono; `SUONI_TOAST_PROVA` solo
    /// quelli col suono.
    #[test]
    fn toast_contati_col_suono() {
        let conta = || (super::CHIAMATE_PROVA.with(std::cell::Cell::get), super::SUONI_TOAST_PROVA.with(std::cell::Cell::get));
        let (t, s) = conta();
        super::mostra_con_suono("a", "b", false);
        assert_eq!(conta(), (t + 1, s));
        super::mostra_con_suono("a", "b", true);
        assert_eq!(conta(), (t + 2, s + 1));
    }
}
