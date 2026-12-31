//! Corrente, memoria e spazio sul disco, chiesti a Windows una volta: servono all'agente disco, che lavora solo se il PC può
//! permetterselo. Ciò che non si sa è `None`. Solo Windows.
//!
//! Pagine ufficiali, lette il 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/api/…):
//! - `SYSTEM_POWER_STATUS` (winbase/ns-winbase-system_power_status): `ACLineStatus` è 0 «Offline», 1 «Online», 255 «Unknown
//!   status». Un PC senza batteria sta a 1, e il thread della batteria di `pc_stats` lì non dà niente.
//! - `MEMORYSTATUSEX` (sysinfoapi/ns-sysinfoapi-memorystatusex): `dwLength` si scrive prima di chiamare; `ullAvailPhys` è la
//!   memoria «that can be immediately reused without having to write its contents to disk first».
//! - `GetDiskFreeSpaceExW` (fileapi/nf-fileapi-getdiskfreespaceexw): va bene una cartella qualsiasi del disco; liberi e totali
//!   sono quelli dell'utente, se ci sono delle quote.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Se il PC è attaccato alla corrente.
pub fn a_corrente() -> Option<bool> {
    // SAFETY: solo numeri: tutti zeri è un valore valido.
    let mut stato: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: `stato` è valido per tutta la chiamata.
    let riuscita = unsafe { GetSystemPowerStatus(&mut stato) } != 0;
    riuscita.then_some(stato.ACLineStatus).and_then(corrente)
}

fn corrente(linea: u8) -> Option<bool> {
    match linea {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// I byte di memoria disponibile.
pub fn ram_libera() -> Option<u64> {
    // SAFETY: solo numeri: tutti zeri è un valore valido.
    let mut stato: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    stato.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `stato` è valido per tutta la chiamata, e dice la sua misura.
    let riuscita = unsafe { GlobalMemoryStatusEx(&mut stato) } != 0;
    riuscita.then_some(stato.ullAvailPhys)
}

/// Quanto spazio c'è su un disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spazio {
    pub libero: u64,
    pub totale: u64,
}

impl Spazio {
    /// Quanto è libero, in percento, per difetto.
    pub fn percento(self) -> u8 {
        (u128::from(self.libero) * 100).checked_div(u128::from(self.totale)).map_or(0, |p| p.min(100) as u8)
    }
}

/// Lo spazio del disco dove sta `cartella`. Un disco lento può metterci un po': fuori dal thread dell'interfaccia.
pub fn spazio(cartella: &Path) -> Option<Spazio> {
    let largo: Vec<u16> = cartella.as_os_str().encode_wide().chain([0]).collect();
    let mut s = Spazio { libero: 0, totale: 0 };
    // SAFETY: percorso terminato da zero, due numeri validi per tutta la chiamata; il terzo può mancare.
    let riuscita = unsafe { GetDiskFreeSpaceExW(largo.as_ptr(), &mut s.libero, &mut s.totale, std::ptr::null_mut()) } != 0;
    (riuscita && s.totale > 0).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrente_che_non_si_sa() {
        assert_eq!([0, 1, 255, 7].map(corrente), [Some(false), Some(true), None, None]);
    }

    #[test]
    fn percento_per_difetto() {
        for (libero, totale, atteso) in [(0, 100, 0), (149, 1000, 14), (150, 1000, 15), (u64::MAX, u64::MAX, 100), (5, 0, 0)] {
            assert_eq!(Spazio { libero, totale }.percento(), atteso);
        }
    }
}
