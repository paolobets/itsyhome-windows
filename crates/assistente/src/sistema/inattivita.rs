//! Da quanto l'utente non tocca tastiera e mouse (per l'umore «dorme»). Si legge ogni 5 s dal
//! timer dei servizi: una chiamata di sistema, nessun gancio. Serve anche all'agente disco, che lavora mentre nessuno usa il PC.
//!
//! Pagina ufficiale, letta il 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getlastinputinfo):
//! l'ora dell'ultimo input «is not guaranteed to be incremental. In some cases, the value might be less than the tick count of
//! a prior event», per esempio con `SendInput`, «which supplies its own tick count». Quindi può anche essere avanti.

use std::time::Duration;

/// Windows: `GetLastInputInfo` (ultimo input della sessione). Altrove `None`.
#[cfg(windows)]
pub fn durata() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `info` inizializzata con cbSize.
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return None;
    }
    // SAFETY: nessun argomento.
    let ora = unsafe { GetTickCount() };
    Some(da_quanto(ora, info.dwTime))
}

/// Quanto è passato fra due letture del contatore dei millisecondi, che ricomincia da zero ogni 49,7 giorni. Un input fino a
/// un giorno avanti è appena arrivato: preso alla lettera sarebbero settimane di inattività.
#[cfg(any(windows, test))]
fn da_quanto(ora: u32, ultimo: u32) -> Duration {
    const UN_GIORNO: u32 = 86_400_000;
    if ultimo.wrapping_sub(ora) <= UN_GIORNO {
        return Duration::ZERO;
    }
    // Differenza modulare: vale anche se nel mezzo ha ricominciato.
    Duration::from_millis(u64::from(ora.wrapping_sub(ultimo)))
}

#[cfg(not(windows))]
pub fn durata() -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contatore_che_ricomincia() {
        for (ora, ultimo, atteso) in [
            (5000, 2000, 3000),
            (7, 7, 0),
            // Ha ricominciato da zero nel mezzo.
            (1000, u32::MAX - 999, 2000),
            // Un po' avanti: è appena successo, anche a cavallo dello zero.
            (5000, 5016, 0),
            (u32::MAX, 15, 0),
            (0, 60_000, 0),
            // Quarantotto giorni fermo sono davvero quarantotto giorni.
            (48 * 86_400_000, 0, 48 * 86_400_000),
        ] {
            assert_eq!(da_quanto(ora, ultimo), Duration::from_millis(atteso), "{ora} {ultimo}");
        }
    }
}
