//! «Vedi i file» di Disco (I2, Task 8): Esplora file sulla cartella che contiene un file, col file scelto. Non esegue e non apre
//! mai il file: a Windows si chiede di mostrarlo, e il percorso non passa da nessuna riga di comando.
//!
//! Fonti, lette il 31/12/2026:
//! - https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shopenfolderandselectitems: con `cidl` 0
//!   «This function opens the parent folder and selects that item»; COM va inizializzato prima;
//! - https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shparsedisplayname: l'elemento che dà
//!   si libera con `CoTaskMemFree`.

/// Se si può chiedere: un percorso intero con la sua lettera, senza caratteri di controllo. Mai `\\?\`, `shell:` o la rete.
fn si_puo(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\" && !p.chars().any(char::is_control) && !p[2..].contains(':')
}

/// Può metterci secondi: su un thread suo. Falso se non si apre, o se il file non c'è.
#[cfg(windows)]
pub fn mostra(percorso: &str) -> bool {
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName};
    if !si_puo(percorso) {
        return false;
    }
    let nome = windows::core::HSTRING::from(percorso);
    // SAFETY: chi chiama è un thread nato per questo; ogni inizializzazione riuscita si bilancia in fondo. `elemento` lo alloca
    // Windows solo se la prima chiamata riesce, resta valido durante la seconda e si libera una volta.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
            return false;
        }
        let mut elemento = std::ptr::null_mut();
        let aperta = SHParseDisplayName(&nome, None, &mut elemento, 0, None).is_ok() && SHOpenFolderAndSelectItems(elemento, None, 0).is_ok();
        CoTaskMemFree((!elemento.is_null()).then_some(elemento.cast_const().cast()));
        CoUninitialize();
        aperta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mai con un file: aprirebbe davvero Esplora file.
    #[test]
    fn solo_percorsi_interi_di_questo_pc() {
        assert!(si_puo(r"C:\inventata\a.exe"));
        for p in ["", "a.exe", r"C:", r"C:\", r"\\server\x\a", r"\\?\C:\x\a", "shell:startup", "C:/x/a", "C:\\x\\a\nb", r"C:\x\a.txt:flusso", "https://x.it/a"] {
            assert!(!si_puo(p), "{p:?}");
            #[cfg(windows)]
            assert!(!mostra(p), "{p:?}");
        }
    }
}
