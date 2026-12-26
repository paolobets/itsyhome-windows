//! Apertura di un collegamento nel browser predefinito del sistema (Task 14f): su Windows
//! `ShellExecuteW` col verbo «open», su macOS `open`, su Linux `xdg-open`. Mai nella finestra di
//! gestione, dove JavaScript è spento.
//!
//! Chi chiama passa solo indirizzi già controllati (`collegamenti::valida_indirizzo`: `http` o
//! `https`, niente spazi, virgolette o caratteri di controllo); `ammesso` è solo l'ultima difesa.
//! `ShellExecuteW` gira sul thread dell'interfaccia: di solito ritorna subito (il browser parte
//! per conto suo); con un'associazione rotta potrebbe mostrare «Come vuoi aprire?» e fermare
//! l'interfaccia finché non si risponde (accettato per M1). COM c'è già: winit chiama
//! `OleInitialize` sul thread principale.
//!
//! Le pagine di Windows (M2, Task 8, solo Windows) sono a parte: `apri_pagina` con URI fissi
//! `ms-settings:`, mai scritti da fuori, e `apri` resta solo `http`/`https` (rifiuta anche
//! `ms-settings:`). Fonte: learn.microsoft.com, «Launch Windows Settings»
//! (https://learn.microsoft.com/windows/apps/develop/launch/launch-settings, aggiornata il
//! 02/11/2026, riletta il 16/11/2026): sezione «Network and internet», riga «Wi-Fi» →
//! `ms-settings:network-wifi` («only available if the device has a wifi adapter»); sezione
//! «Devices», riga «Bluetooth» → `ms-settings:bluetooth`. Le pagine si aprono lanciando l'URI
//! (`Launcher.LaunchUriAsync` o, da un'app desktop, `ShellExecuteW` col verbo «open», che
//! risolve i protocolli registrati come `ms-settings:`).
//! «Reti Wi-Fi ›» apre la pagina Wi-Fi delle Impostazioni (da lì si vedono le reti disponibili):
//! l'URI `ms-availablenetworks:` del brief (il riquadro delle reti della barra) non è in quella
//! pagina né altrove su learn.microsoft.com, e un protocollo non registrato può far mostrare a
//! `ShellExecuteW` «Scegli un'app» invece di un errore; per questo non si usa (giro di
//! correzioni 1 del Task 8). Un URI non risolto fa restituire a `ShellExecuteW` un valore ≤ 32
//! (errore, scritto nel log).

/// Apre `url` nel browser predefinito. L'errore è per i dettagli tecnici.
pub fn apri(url: &str) -> Result<(), String> {
    if !ammesso(url) {
        return Err("indirizzo non ammesso".into());
    }
    lancia(url)
}

/// Nei test nessun lancio vero, qualunque sia l'indirizzo (H3, Task 4).
#[cfg(test)]
fn lancia(_url: &str) -> Result<(), String> {
    Err("nessun browser nei test".into())
}

#[cfg(all(windows, not(test)))]
fn lancia(url: &str) -> Result<(), String> {
    shell_execute(url)
}

#[cfg(all(not(windows), not(test)))]
fn lancia(url: &str) -> Result<(), String> {
    let comando = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut figlio = std::process::Command::new(comando)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{comando} non avviato: {e}"))?;
    // Lo si raccoglie su un thread a parte: niente processi zombie, l'interfaccia non aspetta.
    std::thread::spawn(move || {
        let _ = figlio.wait();
    });
    Ok(())
}

/// Le pagine della Console di Anthropic che il dettaglio delle API apre nel browser (M3, Task 11).
/// Indirizzi fissi, mai composti da testo che arriva da fuori: la finestra di gestione manda solo un
/// id (`da_id`) e ogni id che non è in elenco si ignora. Verificati il 18/11/2026 sul sito
/// (platform.claude.com, pagine della Console con la sua barra laterale: Cost, Usage, Rate limits,
/// Keys, Admin keys, Members, Organization).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaginaConsole {
    Spesa,
    Uso,
    Limiti,
    /// Le chiavi API (`/settings/keys`).
    Chiavi,
    /// Le chiavi da amministratore (`/settings/admin-keys`).
    ChiaviAdmin,
    Membri,
    Organizzazione,
}

impl PaginaConsole {
    /// La pagina dietro un id della finestra di gestione; ogni altro id (anche con un solo
    /// carattere in più) è `None`.
    pub fn da_id(id: &str) -> Option<PaginaConsole> {
        Some(match id {
            "console:spesa" => PaginaConsole::Spesa,
            "console:uso" => PaginaConsole::Uso,
            "console:limiti" => PaginaConsole::Limiti,
            "console:chiavi" => PaginaConsole::Chiavi,
            "console:chiavi-admin" => PaginaConsole::ChiaviAdmin,
            "console:membri" => PaginaConsole::Membri,
            "console:organizzazione" => PaginaConsole::Organizzazione,
            _ => return None,
        })
    }

    pub fn url(self) -> &'static str {
        match self {
            PaginaConsole::Spesa => "https://platform.claude.com/cost",
            PaginaConsole::Uso => "https://platform.claude.com/usage",
            PaginaConsole::Limiti => "https://platform.claude.com/usage/limits",
            PaginaConsole::Chiavi => "https://platform.claude.com/settings/keys",
            PaginaConsole::ChiaviAdmin => "https://platform.claude.com/settings/admin-keys",
            PaginaConsole::Membri => "https://platform.claude.com/settings/members",
            PaginaConsole::Organizzazione => "https://platform.claude.com/settings/organization",
        }
    }
}

/// Le pagine di Windows che il pannello apre (vista PC, Connessioni).
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaginaWindows {
    /// «Reti Wi-Fi ›»: la pagina Wi-Fi delle Impostazioni, con le reti disponibili (stesso URI di
    /// `ImpostazioniWifi`: l'elenco della barra non ha un URI documentato).
    RetiWifi,
    /// Le Impostazioni del Wi-Fi (dopo un rifiuto del Wi-Fi).
    ImpostazioniWifi,
    /// Le Impostazioni del Bluetooth («Dispositivi Bluetooth ›» e dopo un rifiuto).
    Bluetooth,
}

/// L'URI fisso di una pagina di Windows.
#[cfg(any(windows, test))]
pub fn uri(p: PaginaWindows) -> &'static str {
    match p {
        PaginaWindows::RetiWifi | PaginaWindows::ImpostazioniWifi => "ms-settings:network-wifi",
        PaginaWindows::Bluetooth => "ms-settings:bluetooth",
    }
}

/// Apre una pagina di Windows con `ShellExecuteW` sul suo URI fisso. L'errore è per i log.
#[cfg(windows)]
pub fn apri_pagina(p: PaginaWindows) -> Result<(), String> {
    #[cfg(test)]
    return lancia(uri(p));
    #[cfg(not(test))]
    shell_execute(uri(p))
}

/// `ShellExecuteW` col verbo «open» (browser o pagina di Windows).
#[cfg(all(windows, not(test)))]
fn shell_execute(cosa: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let largo = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verbo, file) = (largo("open"), largo(cosa));
    // SAFETY: le due stringhe terminano con lo zero e vivono fino al ritorno; gli altri puntatori
    // nulli sono ammessi (nessuna finestra madre, nessun parametro, cartella corrente).
    let esito = unsafe { ShellExecuteW(0, verbo.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    // Un valore oltre 32 vuol dire riuscito (documentazione di ShellExecuteW).
    if esito > 32 {
        Ok(())
    } else {
        Err(format!("il sistema non l'ha aperto (ShellExecuteW: {esito})"))
    }
}

/// Apre (o porta davanti) un'app impacchettata dal suo AUMID (G1.4, D7: l'app che suona): la
/// shell risolve `shell:AppsFolder\<AUMID>` col verbo «open» (`ShellExecuteW`, riuscito oltre 32).
/// Solo quell'inizio, niente spazi, virgolette né caratteri di controllo (`ammesso_app`).
#[cfg(all(windows, not(test)))]
pub fn apri_app(uri: &str) -> Result<(), String> {
    if !ammesso_app(uri) {
        return Err("app non ammessa".into());
    }
    shell_execute(uri)
}

/// L'unica forma che `apri_app` accetta: `shell:AppsFolder\` seguito da un AUMID (`aumid_valido`).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ammesso_app(uri: &str) -> bool {
    uri.strip_prefix("shell:AppsFolder\\").is_some_and(aumid_valido)
}

/// Un AUMID e niente altro: «pacchetto!app», con esattamente un «!», le due parti non vuote e solo
/// lettere e cifre ASCII, «.», «_» e «-» (niente separatori di percorso, «:», «%», spazi).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn aumid_valido(id: &str) -> bool {
    let ammesso = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    id.split_once('!').is_some_and(|(pacchetto, app)| {
        !pacchetto.is_empty() && !app.is_empty() && pacchetto.chars().all(ammesso) && app.chars().all(ammesso)
    })
}

/// Ultima difesa se in futuro qualcuno chiamasse `apri` senza passare da
/// `collegamenti::valida_indirizzo`: solo `http://` o `https://`, niente spazi né virgolette.
pub fn ammesso(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

#[cfg(test)]
mod test {
    use super::*;

    /// G1.4, D7: solo `shell:AppsFolder\<AUMID>`, senza nulla che la shell possa leggere come altro.
    #[test]
    fn solo_app_impacchettate() {
        assert!(ammesso_app("shell:AppsFolder\\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(ammesso_app("shell:AppsFolder\\Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"));
        for no in ["shell:AppsFolder\\", "shell:AppsFolder\\a b", "shell:AppsFolder\\a\"b", "shell:AppsFolder\\a\nb", "https://x", "Spotify.exe", "shell:Startup"] {
            assert!(!ammesso_app(no), "«{no}»");
        }
        // Revisione di G1.4: solo l'alfabeto di un AUMID, con esattamente un «!».
        for no in ["a!b\\..\\..\\x", "a!b:c", "%TEMP%!x", "a!!b", "a/b!c", "ab", "!b", "a!", "é!b"] {
            assert!(!ammesso_app(&format!("shell:AppsFolder\\{no}")), "«{no}»");
        }
    }

    #[test]
    fn solo_http_e_https() {
        assert!(ammesso("https://esempio.lan:8006/"));
        assert!(ammesso("http://192.0.2.10/admin"));
        for no in ["ms-settings:bluetooth", "ms-availablenetworks:", "file:///C:/x", "javascript:alert(1)", "calc.exe", "https://a b", "https://a\"b", "HTTPS://maiuscolo"] {
            assert!(!ammesso(no), "{no}");
        }
    }

    /// H3, Task 4: nei test nessun browser vero, nemmeno per un indirizzo ammesso.
    #[test]
    fn nei_test_nessun_browser() {
        assert_eq!(apri("https://accounts.google.com/"), Err("nessun browser nei test".into()));
        assert_eq!(apri("ms-settings:bluetooth"), Err("indirizzo non ammesso".into()), "prima il controllo");
    }

    #[test]
    fn pagine_di_windows_fisse() {
        // Solo URI documentati in «Launch Windows Settings» (learn.microsoft.com).
        assert_eq!(uri(PaginaWindows::RetiWifi), "ms-settings:network-wifi");
        assert_eq!(uri(PaginaWindows::ImpostazioniWifi), "ms-settings:network-wifi");
        assert_eq!(uri(PaginaWindows::Bluetooth), "ms-settings:bluetooth");
        for p in [PaginaWindows::RetiWifi, PaginaWindows::ImpostazioniWifi, PaginaWindows::Bluetooth] {
            assert!(uri(p).starts_with("ms-settings:"), "{p:?}");
        }
        // `apri` resta solo http/https: le pagine di Windows passano solo da `apri_pagina`.
        assert!(apri("ms-settings:bluetooth").is_err());
        assert!(apri("ms-settings:network-wifi").is_err());
    }
}
