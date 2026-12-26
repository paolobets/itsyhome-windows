//! Lo schermo è bloccato? (H3, Task 7; D21.) A schermo bloccato la Mail non si legge: lo chiede il thread di
//! lettura, solo quando è ora di leggerla. Solo lettura, solo Windows.
//!
//! `SHQueryUserNotificationState` dice `QUNS_NOT_PRESENT` quando c'è il salvaschermo, il PC è bloccato o la
//! sessione non è quella attiva: in tutti e tre i casi nessuno guarda
//! (https://learn.microsoft.com/windows/win32/api/shellapi/ne-shellapi-query_user_notification_state).

/// Un errore vale «non bloccato»: si legge come al solito.
#[cfg(not(test))]
pub fn bloccato() -> bool {
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_NOT_PRESENT};
    let mut stato = 0;
    // SAFETY: scrive solo in `stato`, che vive per tutta la chiamata.
    let esito = unsafe { SHQueryUserNotificationState(&mut stato) };
    esito >= 0 && stato == QUNS_NOT_PRESENT
}

/// Nei test mai lo stato vero del PC: chi lo prova passa il suo a `con_google::esegui`.
#[cfg(test)]
pub fn bloccato() -> bool {
    false
}
