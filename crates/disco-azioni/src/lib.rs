//! Le azioni dell'agente disco: mettere nel Cestino, spostare, rimettere a posto. È il solo codice di isola che tocca i
//! file dell'utente, e gira in un processo a parte. Ogni dubbio si risolve non toccando il file.
//!
//! - [`ciclo`]: legge un ordine, riferisce ed esce;
//! - `ricevuta`: com'è andato ogni file, scritto sul disco prima di dirlo;
//! - `azioni`: un file alla volta, dai controlli all'esito;
//! - `controlli`: tutto ciò che si ricontrolla prima di toccare un file, con le regole di `disco`;
//! - `luogo`: in quali cartelle si può agire; in sola lettura, lo usa anche isola;
//! - `sposta`: la rinomina sul file aperto, mai sopra un altro;
//! - `cestino`: se nel Cestino c'è posto, e dov'è finito davvero un file dato alla shell;
//! - `shell`: la shell di Windows (`IFileOperation`).
//!
//! Fuori da Windows ogni ordine dà `NonRiuscito`.

pub mod ciclo;

#[cfg(windows)]
mod azioni;
#[cfg(windows)]
mod cestino;
#[cfg(windows)]
mod controlli;
#[cfg(windows)]
pub mod luogo;
#[cfg(windows)]
mod ricevuta;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod sposta;

#[cfg(all(test, windows))]
mod prove;

pub use ciclo::esegui;

/// Il primo argomento di `assistente.exe` che esegue un'azione al posto di aprire isola.
pub const ARGOMENTO: &str = "--azioni-disco";
