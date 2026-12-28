//! La tastiera letta dal sistema, per il pannello (ridisegno F5, Task 2).
//!
//! Sulla tastiera italiana AltGr arriva a Slint come Ctrl+Alt e, se nasce un carattere, Slint
//! toglie i due modificatori (§13.2): AltGr+è («[») sembrerebbe una «[» senza modificatori e
//! aprirebbe la ricerca scrivendo. Perciò il pannello legge lo stato vero di Alt prima delle
//! scorciatoie e di «comincia a scrivere».

/// Alt (o AltGr, che Windows conta come Ctrl+Alt) è premuto adesso: `GetKeyState(VK_MENU)`, bit
/// alto. Fuori da Windows non c'è questa ambiguità: sempre falso.
#[cfg(windows)]
pub fn alt_premuto() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_MENU};
    // SAFETY: nessun puntatore, solo un codice di tasto; legge lo stato del thread chiamante.
    unsafe { GetKeyState(i32::from(VK_MENU)) < 0 }
}

#[cfg(not(windows))]
pub fn alt_premuto() -> bool {
    false
}

/// Quanto può passare fra i due clic di un doppio clic, come l'ha scelto l'utente in Windows.
#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
pub fn doppio_clic() -> std::time::Duration {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
    // SAFETY: nessun argomento; legge un'impostazione del sistema.
    std::time::Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
}

#[cfg(not(windows))]
#[cfg_attr(test, allow(dead_code))]
pub fn doppio_clic() -> std::time::Duration {
    std::time::Duration::from_millis(500)
}

/// Il testo di un tasto è un carattere da scrivere: uno solo, non di controllo, non Spazio (che
/// resta al gesto «attiva») e non uno dei tasti speciali di Slint (frecce, Home, F1…, modificatori:
/// stanno nell'area privata U+F700…U+F8FF o sono caratteri di controllo).
pub fn carattere_stampabile(testo: &str) -> bool {
    let mut caratteri = testo.chars();
    let (Some(c), None) = (caratteri.next(), caratteri.next()) else { return false };
    c != ' ' && !c.is_control() && !('\u{E000}'..='\u{F8FF}').contains(&c)
}

#[cfg(test)]
mod test {
    use super::*;
    use slint::platform::Key;

    #[test]
    fn lettere_cifre_e_simboli_sono_da_scrivere() {
        for t in ["l", "L", "è", "7", "?", "€", "ß"] {
            assert!(carattere_stampabile(t), "«{t}»");
        }
    }

    #[test]
    fn spazio_vuoto_e_tasti_speciali_non_lo_sono() {
        assert!(!carattere_stampabile(""));
        assert!(!carattere_stampabile("ab"));
        assert!(!carattere_stampabile(" "));
        for k in [
            Key::Return, Key::Tab, Key::Backtab, Key::Escape, Key::Backspace, Key::Delete, Key::Shift, Key::Control, Key::Alt,
            Key::AltGr, Key::Meta, Key::CapsLock, Key::UpArrow, Key::DownArrow, Key::LeftArrow, Key::RightArrow, Key::Home,
            Key::End, Key::PageUp, Key::PageDown, Key::F1, Key::F12, Key::Insert, Key::Space,
        ] {
            let testo: slint::SharedString = k.into();
            assert!(!carattere_stampabile(&testo), "{:?}", testo.chars().next());
        }
    }
}
