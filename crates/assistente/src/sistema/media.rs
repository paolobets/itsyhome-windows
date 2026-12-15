//! Il servizio media di Windows (G1, Task 3; spec Focus + Musica §5.1 e §9): cosa suona sul PC,
//! letto dalla sessione multimediale corrente di Windows (quella dei tasti multimediali e del
//! riquadro del volume), e il comando avvia/pausa. Solo su Windows: fuori da Windows il modulo
//! c'è solo nei test, per la parte pura.
//!
//! Documentazione Microsoft letta prima di scrivere (learn.microsoft.com, 11/12/2026), con i
//! vincoli che questo modulo rispetta:
//!
//! - `GlobalSystemMediaTransportControlsSessionManager` (uwp/api/windows.media.control.
//!   globalsystemmediatransportcontrolssessionmanager): «Provides access to playback sessions
//!   throughout the system». Requisiti: Windows 10 1809 (10.0.17763), UniversalApiContract v7;
//!   capacità `globalMediaControl` (del manifesto delle app impacchettate: un'app desktop non
//!   impacchettata non ha manifesto di capacità, e `Windows.Media.Control` non è fra le API che
//!   chiedono l'identità del pacchetto nella pagina «WinRT APIs not supported in desktop apps»).
//!   Attributi: `MarshalingBehavior(Agile)`, `Threading(Both)`: si usa da un thread dell'
//!   appartamento multithread, come i thread `audio` e `rete`. `RequestAsync()` dà il gestore
//!   (`IAsyncOperation`); `GetCurrentSession()` dà «the session the system believes the user would
//!   most likely want to control» (senza sessioni: nulla → errore → `consegna(None)`);
//!   `CurrentSessionChanged` (`TypedEventHandler<Manager, CurrentSessionChangedEventArgs>`) si
//!   registra con un token e si toglie con `RemoveCurrentSessionChanged(token)`.
//! - `GlobalSystemMediaTransportControlsSession` (…session): `Agile`, stessi requisiti.
//!   `SourceAppUserModelId` (l'id dell'app: un AUMID o un `nome.exe`); `TryGetMediaPropertiesAsync`
//!   (`IAsyncOperation<MediaProperties>`: `Title`, `Artist`, `Thumbnail`, un
//!   `IRandomAccessStreamReference`); `GetPlaybackInfo()` («accurate to the time of the call»:
//!   `PlaybackStatus`); `GetTimelineProperties()`; `TryTogglePlayPauseAsync()`
//!   (`IAsyncOperation<bool>`, «start or pause playback, based on its current playback state»,
//!   vero = riuscito). Eventi `MediaPropertiesChanged`, `PlaybackInfoChanged`,
//!   `TimelinePropertiesChanged`, ciascuno col suo `Remove…(token)`.
//! - G2.4 (letta il 15/12/2026, pagina aggiornata il 21/11/2025): `TryPauseAsync()` («Attempts to
//!   request the session to pause», `IAsyncOperation<bool>`, `RemoteAsync`, capacità
//!   `globalMediaControl` come le altre). Il valore restituito: «True indicates success; False
//!   otherwise». La pagina **non dice** cosa succede se la sessione non accetta la pausa: per
//!   `GlobalSystemMediaTransportControlsSessionPlaybackControls.IsPauseEnabled` («Whether the
//!   session currently supports the pause command», stessa data) una sessione può non
//!   supportarla; qui si tratta come un falso qualunque (una riga di diagnosi, nessun nuovo
//!   tentativo). A differenza di `TryTogglePlayPauseAsync` non è un commutatore: non fa mai
//!   partire una musica ferma (D6). Il ponte la manda comunque solo se il brano suona.
//! - `GlobalSystemMediaTransportControlsSessionPlaybackStatus`: Closed 0, Opened 1, Changing 2,
//!   Stopped 3, Playing 4, Paused 5 (vedi `riproduzione_da`).
//! - `GlobalSystemMediaTransportControlsSessionTimelineProperties`: `StartTime` ed `EndTime` del
//!   brano, `Position` «current as of LastUpdatedTime», `LastUpdatedTime` in UTC. Quindi a brano
//!   che suona la posizione si porta avanti di quanto è passato da `LastUpdatedTime`
//!   (`posizione_ora`), e `tempo_da` scarta le posizioni oltre la fine.
//! - `BitmapDecoder.CreateAsync(IRandomAccessStream)` («automatically determines the correct
//!   bitmap decoder»), `BitmapFrame.GetPixelDataAsync(BitmapPixelFormat, BitmapAlphaMode,
//!   BitmapTransform, ExifOrientationMode, ColorManagementMode)` (`IAsyncOperation<PixelDataProvider>`,
//!   i byte con `DetachPixelData`) e `BitmapTransform` (`ScaledWidth`/`ScaledHeight` nello spazio
//!   dell'immagine d'origine, `InterpolationMode`, `Bounds` dopo la scala: ordine scala → flip →
//!   rotazione → ritaglio). Qui: scala col lato corto a 64, ritaglio centrale 64 × 64
//!   (`ritaglio`), EXIF ignorato (così scala e ritaglio stanno nello stesso spazio), sRGB, BGRA
//!   con alfa diritta. **Avvertenza**: la pagina «WinRT APIs not supported in desktop apps»
//!   (aggiornata il 22/07/2026) mette `Windows.Graphics.Imaging` fra le classi che chiedono
//!   l'identità del pacchetto, nella stessa lista dove compaiono `AsyncOperationCompletedHandler`
//!   ed `EventHandler<T>`, che le app non impacchettate usano di continuo (`attendi` qui sotto
//!   compreso); la lista dice di sé «might not be comprehensive». Il test
//!   `copertina_dal_decodificatore_di_windows` prova la decodifica in questo processo non
//!   impacchettato; se fallisce, la copertina manca (`None`) e il resto funziona.
//! - Gli eventi: le pagine non dicono su che thread arrivano (gli oggetti sono `Agile`, quindi un
//!   thread di Windows qualsiasi): i gestori fanno solo un `send` sul canale del thread `media`,
//!   che rilegge e consegna; nessun lavoro sul thread di Windows.
//! - Crate `windows` 0.62 (`windows-future` 0.3): le operazioni asincrone
//!   (`windows_future::IAsyncOperation`) hanno `join()`, che aspetta senza limite su un evento del
//!   kernel, e `when()` (cioè `SetCompleted`), `GetResults()` e `Cancel()`. Qui non si usa `join()`:
//!   `attendi` aspetta il completamento con `recv_timeout` e alla scadenza annulla l'operazione,
//!   solo sul thread `media`. I gestori nascono con `TypedEventHandler::new(|_, _| …)`, la
//!   registrazione dà un token `i64` e `Remove…(token)` li toglie.
//!
//! Leggerezza (spec §9): nessun timer; il thread `media` dorme su `recv()` finché Windows non
//! segnala un cambio (due eccezioni, ciascuna una rilettura singola e limitata: dopo un cambio di
//! brano con la linea del tempo ancora del brano di prima, alla fine di `LINEA_ASSESTA`; con la
//! sessione in Changing, alla fine di `TETTO_PASSAGGIO`, dopo il quale vale ferma). Le proprietà del brano (`TryGetMediaPropertiesAsync`, fuori processo) si
//! rileggono solo al cambio di sessione o di proprietà; la copertina solo con le proprietà appena
//! rilette e secondo `rileggi_copertina` (brano nuovo, primi 5 s dopo, o copertina mancante); ogni
//! lettura si consegna solo se diversa dall'ultima. La chiusura aspetta il thread al più
//! `ATTESA_CHIUSURA`.

// Fuori da Windows il modulo c'è solo per i test, che ne usano la parte pura: costanti, tipi e
// varianti usati solo da `mod winrt` resterebbero codice morto (clippy `-D warnings` in CI).
#![cfg_attr(not(windows), allow(dead_code))]

use crate::moduli::musica::Riproduzione;
use std::time::Duration;

/// Il lato della copertina in memoria (D6): 64 × 64.
pub const LATO_COPERTINA: u32 = 64;
/// Quanto la posizione può passare la fine ed essere ancora buona (arrotondamenti delle app).
const TOLLERANZA_FINE: Duration = Duration::from_secs(2);
/// Per quanto dopo un cambio di brano ogni `MediaPropertiesChanged` rilegge la copertina: molte app
/// (Chromium/Edge, Spotify) mandano prima titolo e artista e poi la miniatura, con la stessa chiave.
pub const COPERTINA_ASSESTA: Duration = Duration::from_secs(5);
/// Oltre questa proporzione (lato lungo / lato corto) nessuna copertina: niente scale enormi.
const PROPORZIONE_MASSIMA: u32 = 8;
/// Quanto la chiusura del servizio aspetta il thread `media`; poi lo lascia finire da solo.
pub const ATTESA_CHIUSURA: Duration = Duration::from_millis(500);

/// Una lettura della sessione multimediale corrente di Windows.
#[derive(Debug, Clone, PartialEq)]
pub struct LetturaMedia {
    pub titolo: String,
    pub artista: String,
    pub app_id: String,
    /// `None`: Windows sta cambiando la sorgente (Changing, uno stato di passaggio di qualche
    /// centinaio di millisecondi); chi riceve tiene la riproduzione di prima (`ModuloMusica::leggi`).
    pub riproduzione: Option<Riproduzione>,
    /// Posizione e durata del brano (`tempo_da`); `None` se Windows non lo sa (dirette).
    pub tempo: Option<(Duration, Duration)>,
    pub copertina: Option<Copertina>,
}

/// La copertina ridotta a `lato` × `lato` (64), pixel BGRA con alfa diritta, righe dall'alto.
#[derive(Debug, Clone, PartialEq)]
pub struct Copertina {
    pub lato: u32,
    pub bgra: Vec<u8>,
}

/// I comandi del thread `media`: avvia/pausa (commutatore) o solo pausa sulla sessione corrente
/// (G2.4, D6: la pausa del Sonno, che non fa mai partire una musica ferma), o `Ferma`, che non è
/// un comando al lettore ma la chiusura del thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComandoMedia {
    AvviaPausa,
    Pausa,
    Ferma,
}

/// Parte pura del giro del thread `media`: un comando arrivato in un gruppo di segnali. I comandi
/// al lettore si tengono nell'ordine d'arrivo (si eseguono dopo l'eventuale ricollegamento alla
/// sessione di adesso); `Ferma` chiude il thread e ciò che resta non si esegue. Vero se il thread
/// deve chiudersi.
pub fn raccogli(chiesti: &mut Vec<ComandoMedia>, c: ComandoMedia) -> bool {
    match c {
        ComandoMedia::Ferma => true,
        al_lettore => {
            chiesti.push(al_lettore);
            false
        }
    }
}

/// Parte pura: dagli stati di Windows (`GlobalSystemMediaTransportControlsSessionPlaybackStatus`) ai nostri.
/// Playing (4) suona, Paused (5) è in pausa; Changing (2) è un passaggio (`None`: l'app sta
/// cambiando sorgente, e la prova automatica lo ha visto durare ~340 ms prima di tornare a
/// Playing); Closed, Opened, Stopped e i valori che non conosciamo sono fermi.
pub fn riproduzione_da(stato: i32) -> Option<Riproduzione> {
    match stato {
        2 => None,
        4 => Some(Riproduzione::Suona),
        5 => Some(Riproduzione::Pausa),
        _ => Some(Riproduzione::Ferma),
    }
}

/// Parte pura: tempo valido solo se la durata è > 0 e la posizione ≤ durata + 2 s.
/// Posizione e durata si contano da `inizio`; una posizione appena oltre la fine si ferma alla fine.
pub fn tempo_da(inizio: Duration, fine: Duration, posizione: Duration) -> Option<(Duration, Duration)> {
    let durata = fine.saturating_sub(inizio);
    let posizione = posizione.saturating_sub(inizio);
    if durata.is_zero() || posizione > durata + TOLLERANZA_FINE {
        return None;
    }
    Some((posizione.min(durata), durata))
}

/// Un intervallo di Windows (`TimeSpan`, tick da 100 ns) come `Duration`; negativo vale zero.
pub fn durata_da_tick(tick: i64) -> Duration {
    let tick = u64::try_from(tick).unwrap_or(0);
    Duration::from_secs(tick / 10_000_000) + Duration::from_nanos(tick % 10_000_000 * 100)
}

/// La posizione adesso: Windows la dà «current as of LastUpdatedTime»; se il brano suona si porta
/// avanti del tempo passato da allora (`aggiornata` e `ora` in tick UTC di Windows). In pausa, senza
/// `LastUpdatedTime` (zero) o con un orologio che va indietro resta quella letta.
pub fn posizione_ora(posizione: Duration, aggiornata: i64, ora: i64, suona: bool) -> Duration {
    if !suona || aggiornata <= 0 {
        return posizione;
    }
    posizione + durata_da_tick(ora.saturating_sub(aggiornata))
}

/// Come ridurre un'immagine `larghezza` × `altezza` a un quadrato di `lato` senza deformarla: il
/// lato corto va a `lato`, il lungo in proporzione, poi un ritaglio centrale. Restituisce
/// (larghezza scalata, altezza scalata, x, y del ritaglio); `None` per un'immagine vuota o più
/// allungata di `PROPORZIONE_MASSIMA`:1 (una striscia non è una copertina, e la scala sarebbe enorme).
pub fn ritaglio(larghezza: u32, altezza: u32, lato: u32) -> Option<(u32, u32, u32, u32)> {
    if larghezza == 0 || altezza == 0 || lato == 0 {
        return None;
    }
    let (lungo, corto) = (larghezza.max(altezza), larghezza.min(altezza));
    if u64::from(lungo) > u64::from(corto) * u64::from(PROPORZIONE_MASSIMA) {
        return None;
    }
    let corto = u64::from(larghezza.min(altezza));
    let scala = |l: u32| -> u32 {
        let s = (u64::from(l) * u64::from(lato) + corto / 2) / corto;
        u32::try_from(s).unwrap_or(u32::MAX).max(lato)
    };
    let (sl, sa) = (scala(larghezza), scala(altezza));
    Some((sl, sa, (sl - lato) / 2, (sa - lato) / 2))
}

/// Chi è il brano: titolo, artista e app. Quando cambia, la copertina in memoria si azzera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chiave {
    pub titolo: String,
    pub artista: String,
    pub app_id: String,
}

/// La copertina va riletta? Si decide solo a proprietà del brano appena rilette (cambio di
/// sessione o `MediaPropertiesChanged`), e solo se Windows ha una miniatura (`windows_ne_ha`):
/// (a) il brano è cambiato (`chiave_cambiata`; la copertina in memoria è già stata azzerata);
/// (b) siamo entro `COPERTINA_ASSESTA` dal cambio di brano (`da_cambio`): la miniatura può
///     arrivare dopo il titolo, o il primo evento può portare ancora quella vecchia;
/// (c) non c'è una copertina in memoria (`ho_copertina` falso) e Windows ora ne ha una.
pub fn rileggi_copertina(chiave_cambiata: bool, da_cambio: Duration, ho_copertina: bool, windows_ne_ha: bool) -> bool {
    windows_ne_ha && (chiave_cambiata || da_cambio < COPERTINA_ASSESTA || !ho_copertina)
}

/// Per quanto, dopo un cambio di brano, una linea del tempo rimasta quella del brano di prima si
/// scarta (`LineeViste::vale`); poi vale quello che Windows dice.
pub const LINEA_ASSESTA: Duration = Duration::from_secs(5);

/// Gli aggiornamenti della linea del tempo visti (`LastUpdatedTime`, tick UTC di Windows): il più
/// recente del brano attuale e quello del brano di prima. La prova automatica ha visto Windows dare
/// per ~1,5 s dopo il cambio di brano le proprietà nuove con la linea del brano di prima (fine 300 e
/// posizione 242 invece di 360 e ~0): la si riconosce perché non è stata aggiornata dopo l'ultima
/// vista col brano di prima.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LineeViste {
    attuale: Option<i64>,
    prima: Option<i64>,
}

impl LineeViste {
    /// Un'altra sessione (un'altra app): le sue linee non si confrontano con quelle di prima.
    pub fn cambio_di_sessione(&mut self) {
        *self = LineeViste::default();
    }

    /// Un brano nuovo (titolo, artista o app diversi): quelle viste finora sono del brano di prima.
    /// Senza una linea vista nel mezzo (due cambi di fila) resta l'ultima vista prima.
    pub fn cambio_di_brano(&mut self) {
        if let Some(a) = self.attuale.take() {
            self.prima = Some(a);
        }
    }

    /// La linea letta, aggiornata alle `aggiornata`, vale per il brano attuale? No solo se entro
    /// `LINEA_ASSESTA` dal cambio di brano (`da_cambio`) non è più recente dell'ultima vista col
    /// brano di prima; senza un brano di prima (la prima lettura, un'altra sessione) o senza
    /// `LastUpdatedTime` (zero) vale sempre.
    pub fn vale(&mut self, aggiornata: i64, da_cambio: Duration) -> bool {
        let del_brano_prima = aggiornata > 0 && da_cambio < LINEA_ASSESTA && self.prima.is_some_and(|p| aggiornata <= p);
        // Una linea senza `LastUpdatedTime` non dice quando è stata vista: non si ricorda.
        if !del_brano_prima && aggiornata > 0 {
            self.attuale = Some(self.attuale.map_or(aggiornata, |a| a.max(aggiornata)));
        }
        !del_brano_prima
    }
}

/// Per quanto una sessione può restare in Changing (stato di passaggio, `riproduzione_da`) prima di
/// valere ferma: oltre, un'app che non carica la sorgente non resta «al lavoro» per sempre.
pub const TETTO_PASSAGGIO: Duration = Duration::from_secs(5);

/// Cosa fare di una lettura in Changing (`passaggio_con_tetto`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passaggio {
    /// Non è in passaggio.
    No,
    /// In passaggio da meno di `TETTO_PASSAGGIO`: si rilegge a quest'ora (una volta sola).
    Entro(std::time::Instant),
    /// In passaggio da `TETTO_PASSAGGIO` o più: vale fermo.
    Scaduto,
}

/// `dal` è dall'ora in cui la sessione è in Changing (`None` se non lo è); `in_passaggio` dice se la
/// lettura di `ora` è in Changing. Fuori dal passaggio `dal` si azzera.
pub fn passaggio_con_tetto(dal: &mut Option<std::time::Instant>, in_passaggio: bool, ora: std::time::Instant) -> Passaggio {
    if !in_passaggio {
        *dal = None;
        return Passaggio::No;
    }
    let inizio = *dal.get_or_insert(ora);
    let scade = inizio + TETTO_PASSAGGIO;
    if ora >= scade {
        Passaggio::Scaduto
    } else {
        Passaggio::Entro(scade)
    }
}

/// Aspetta la fine di `thread` per al più `limite`: il segnale su `finito` arriva alla fine del
/// thread (o il canale si chiude se il thread cade). Finito: lo raccoglie (`join`) e dà vero;
/// scaduto: il `JoinHandle` si lascia cadere (thread staccato, finirà da sé) e dà falso.
pub fn chiudi_con_limite(finito: &std::sync::mpsc::Receiver<()>, thread: std::thread::JoinHandle<()>, limite: Duration) -> bool {
    use std::sync::mpsc::RecvTimeoutError;
    match finito.recv_timeout(limite) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            let _ = thread.join();
            true
        }
        Err(RecvTimeoutError::Timeout) => false,
    }
}

/// Le proprietà del brano quando rileggerle fallisce (errore o scadenza): (quelle da usare per
/// questa lettura, quelle da tenere in memoria). Con una lettura precedente (`precedenti`, della
/// stessa sessione: al cambio di sessione si azzerano) restano quelle, così titolo, chiave e
/// copertina non sfarfallano; senza una lettura precedente valgono vuote solo per questa lettura e
/// in memoria non resta nulla, così il primo evento dopo (anche solo `Stato`) riprova (M3).
pub fn proprieta_dopo_errore<P: Default + Clone>(precedenti: Option<P>) -> (P, Option<P>) {
    match precedenti {
        Some(p) => (p.clone(), Some(p)),
        None => (P::default(), None),
    }
}

/// La lettura `letta` va consegnata? Sì se diversa dall'ultima consegnata (`ultima`, aggiornata);
/// la prima sempre.
pub fn da_consegnare(ultima: &mut Option<Option<LetturaMedia>>, letta: &Option<LetturaMedia>) -> bool {
    if ultima.as_ref() == Some(letta) {
        return false;
    }
    *ultima = Some(letta.clone());
    true
}

// Lo avvia il ponte (`ponte::con_musica`, G1.4).
#[cfg(windows)]
pub use winrt::Media;

/// Il thread `media`: WinRT nell'appartamento multithread, mai sul thread dell'interfaccia.
#[cfg(windows)]
mod winrt {
    use super::{
        chiudi_con_limite, da_consegnare, durata_da_tick, posizione_ora, proprieta_dopo_errore, raccogli, riproduzione_da,
        rileggi_copertina, ritaglio,
        passaggio_con_tetto, tempo_da, Chiave, ComandoMedia, Copertina, LetturaMedia, LineeViste, Passaggio, ATTESA_CHIUSURA,
        LATO_COPERTINA, LINEA_ASSESTA,
    };
    use crate::moduli::musica::Riproduzione;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows::core::{Error, Interface, Result, HRESULT};
    use windows::Win32::Foundation::ERROR_TIMEOUT;
    use windows_core::{AgileReference, RuntimeType};
    use windows_future::IAsyncOperation;
    use windows::Foundation::TypedEventHandler;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
        ColorManagementMode, ExifOrientationMode,
    };
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Sessione,
        GlobalSystemMediaTransportControlsSessionManager as Gestore,
    };
    use windows::Storage::Streams::{IRandomAccessStream, IRandomAccessStreamReference};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    /// Chi riceve ogni lettura (dal thread `media`): deve solo accodarla al ciclo eventi
    /// (`slint::invoke_from_event_loop`). `None` = nessuna sessione.
    type Consegna = fn(Option<LetturaMedia>);

    /// Cosa arriva al thread `media`: i segnali dei gestori di Windows e i comandi.
    enum Messaggio {
        /// `CurrentSessionChanged`: ci si ricollega alla nuova sessione.
        Sessione,
        /// `MediaPropertiesChanged`: titolo, artista, copertina.
        Proprieta,
        /// `PlaybackInfoChanged` o `TimelinePropertiesChanged`.
        Stato,
        Comando(ComandoMedia),
    }

    /// Quanto il thread `media` aspetta un'operazione di Windows (proprietà del brano, avvia/pausa,
    /// copertina: la miniatura può essere un indirizzo scaricato dalla rete); poi la annulla.
    const LIMITE_OPERAZIONE: Duration = Duration::from_secs(3);

    /// Attende `op` per al più `LIMITE_OPERAZIONE`: il gestore di completamento (`when`, cioè
    /// `SetCompleted`) riceve il risultato (`when` chiama già `GetResults`) e lo manda sul canale;
    /// il thread lo aspetta con `recv_timeout`. Il risultato si legge **una volta sola**: le
    /// operazioni scritte in C++/WinRT possono spostarlo alla prima lettura, e una seconda darebbe
    /// errore. Alla scadenza l'operazione si annulla (`Cancel`) ed è un errore `ERROR_TIMEOUT`. Se
    /// l'operazione è già finita, WinRT chiama subito il gestore.
    fn attendi<T: RuntimeType + Send + 'static>(op: IAsyncOperation<T>) -> Result<T> {
        attendi_e(op, Ok)
    }

    /// Come `attendi`, per i risultati che non passano da un thread all'altro (un'interfaccia non
    /// `Agile`, come il flusso della miniatura): `converti` li trasforma nel gestore, sul thread di
    /// Windows, in qualcosa che passa (un `AgileReference`), sempre con una lettura sola.
    fn attendi_e<T: RuntimeType + 'static, R: Send + 'static>(
        op: IAsyncOperation<T>,
        converti: impl FnOnce(T) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let (fatto, finito) = mpsc::channel();
        op.when(move |risultato| {
            let _ = fatto.send(risultato.and_then(converti));
        })?;
        match finito.recv_timeout(LIMITE_OPERAZIONE) {
            Ok(risultato) => risultato,
            Err(_) => {
                let _ = op.Cancel();
                Err(Error::from_hresult(HRESULT::from_win32(ERROR_TIMEOUT.0)))
            }
        }
    }

    /// Il servizio: il thread `media`, il canale dei comandi e il segnale di fine del thread.
    pub struct Media {
        invia: Sender<Messaggio>,
        thread: Option<(JoinHandle<()>, Receiver<()>)>,
    }

    impl Media {
        /// Avvia il thread `media`: la prima lettura (o `None` senza sessione) arriva appena
        /// collegato, poi una a ogni cambio segnalato da Windows.
        pub fn avvia(consegna: fn(Option<LetturaMedia>)) -> Media {
            let (invia, ricevi) = mpsc::channel();
            let per_i_gestori = invia.clone();
            let (fatto, finito) = mpsc::channel();
            let thread = std::thread::Builder::new().name("media".into()).spawn(move || {
                gira(consegna, per_i_gestori, ricevi);
                let _ = fatto.send(());
            });
            let thread = match thread {
                Ok(t) => Some((t, finito)),
                Err(e) => {
                    eprintln!("servizio media non avviato: {e}");
                    None
                }
            };
            Media { invia, thread }
        }

        /// Un comando al thread `media` (non aspetta: lo esegue il thread).
        pub fn comanda(&self, c: ComandoMedia) {
            let _ = self.invia.send(Messaggio::Comando(c));
        }
    }

    impl Drop for Media {
        /// `Ferma`, poi si aspetta che il thread tolga i gestori, chiuda WinRT e finisca, ma al più
        /// `ATTESA_CHIUSURA`: se è fermo dentro un'operazione di Windows, resta staccato e si
        /// chiude da sé (COM con lui) appena l'operazione finisce o scade.
        fn drop(&mut self) {
            let _ = self.invia.send(Messaggio::Comando(ComandoMedia::Ferma));
            if let Some((t, finito)) = self.thread.take() {
                if !chiudi_con_limite(&finito, t, ATTESA_CHIUSURA) {
                    eprintln!("media: il thread non si è chiuso in tempo, resta staccato");
                }
            }
        }
    }

    fn gira(consegna: Consegna, invia: Sender<Messaggio>, ricevi: Receiver<Messaggio>) {
        // SAFETY: COM/WinRT su questo thread, multithread; chiuso alla fine con `CoUninitialize`,
        // dopo che `lavora` ha rilasciato ogni oggetto WinRT.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            eprintln!("media: COM non inizializzato: {e}");
            consegna(None);
            return;
        }
        lavora(consegna, invia, &ricevi);
        // SAFETY: bilancia il `CoInitializeEx` riuscito qui sopra, sullo stesso thread.
        unsafe { CoUninitialize() };
    }

    /// La sessione corrente con i suoi tre gestori; lasciandola (`Drop`) i gestori si tolgono.
    struct Collegata {
        sessione: Sessione,
        gettoni: [Option<i64>; 3],
    }

    impl Collegata {
        fn nuova(sessione: Sessione, invia: &Sender<Messaggio>) -> Collegata {
            let segnale = |m: fn() -> Messaggio| {
                let invia = invia.clone();
                move || {
                    let _ = invia.send(m());
                }
            };
            let proprieta = segnale(|| Messaggio::Proprieta);
            let stato = segnale(|| Messaggio::Stato);
            let tempo = segnale(|| Messaggio::Stato);
            let gettoni = [
                sessione
                    .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        proprieta();
                        Ok(())
                    }))
                    .ok(),
                sessione
                    .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                        stato();
                        Ok(())
                    }))
                    .ok(),
                sessione
                    .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        tempo();
                        Ok(())
                    }))
                    .ok(),
            ];
            if gettoni.iter().any(Option::is_none) {
                eprintln!("media: alcuni cambi della sessione non si vedranno");
            }
            Collegata { sessione, gettoni }
        }
    }

    impl Drop for Collegata {
        fn drop(&mut self) {
            let [proprieta, stato, tempo] = self.gettoni;
            if let Some(g) = proprieta {
                let _ = self.sessione.RemoveMediaPropertiesChanged(g);
            }
            if let Some(g) = stato {
                let _ = self.sessione.RemovePlaybackInfoChanged(g);
            }
            if let Some(g) = tempo {
                let _ = self.sessione.RemoveTimelinePropertiesChanged(g);
            }
        }
    }

    /// Quello che si tiene fra una lettura e l'altra.
    #[derive(Default)]
    struct Memoria {
        /// Titolo e artista dell'ultima lettura delle proprietà (riletti solo quando cambiano).
        proprieta: Option<(String, String, Option<IRandomAccessStreamReference>)>,
        /// Il brano attuale e da quando (per `COPERTINA_ASSESTA`).
        chiave: Option<(Chiave, Instant)>,
        /// La copertina del brano attuale (azzerata a ogni cambio di brano).
        copertina: Option<Copertina>,
        /// Gli aggiornamenti della linea del tempo visti (brano attuale e brano di prima).
        linee: LineeViste,
        /// Una linea del tempo scartata perché del brano di prima: a quest'ora (fine di
        /// `LINEA_ASSESTA`) si rilegge una volta, anche se Windows non segnala nulla.
        ricontrolla: Option<Instant>,
        /// Da quando la sessione è in Changing (`passaggio_con_tetto`).
        passaggio_dal: Option<Instant>,
        ultima: Option<Option<LetturaMedia>>,
    }

    /// Il prossimo segnale (`None`: canale chiuso). Con una linea da ricontrollare si aspetta al più
    /// fino a quell'ora, poi vale un `Stato`: una rilettura sola, poi di nuovo solo gli eventi.
    fn prossimo(ricevi: &Receiver<Messaggio>, ricontrolla: Option<Instant>) -> Option<Messaggio> {
        let Some(quando) = ricontrolla else { return ricevi.recv().ok() };
        match ricevi.recv_timeout(quando.saturating_duration_since(Instant::now())) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => Some(Messaggio::Stato),
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    fn lavora(consegna: Consegna, invia: Sender<Messaggio>, ricevi: &Receiver<Messaggio>) {
        let gestore = match Gestore::RequestAsync().and_then(attendi) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("media: gestore delle sessioni non disponibile: {e}");
                consegna(None);
                return;
            }
        };
        let per_la_sessione = invia.clone();
        let gettone = gestore
            .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                let _ = per_la_sessione.send(Messaggio::Sessione);
                Ok(())
            }))
            .map_err(|e| eprintln!("media: il cambio di sessione non si vedrà: {e}"))
            .ok();

        let mut memoria = Memoria::default();
        // Prima i gestori, poi la lettura: un cambio fra le due non va perso.
        let mut collegata = gestore.GetCurrentSession().ok().map(|s| Collegata::nuova(s, &invia));
        rileggi(collegata.as_ref(), true, &mut memoria, consegna);

        // Fermo qui finché Windows non segnala qualcosa: nessun sondaggio (al più una rilettura
        // singola dopo un cambio di brano, `ricontrolla`).
        'segnali: while let Some(primo) = prossimo(ricevi, memoria.ricontrolla) {
            let (mut sessione, mut proprieta, mut stato) = (false, false, false);
            let mut chiesti = Vec::new();
            // I segnali arrivati insieme fanno una lettura sola.
            for messaggio in std::iter::once(primo).chain(ricevi.try_iter()) {
                match messaggio {
                    Messaggio::Comando(c) => {
                        if raccogli(&mut chiesti, c) {
                            break 'segnali;
                        }
                    }
                    Messaggio::Sessione => sessione = true,
                    Messaggio::Proprieta => proprieta = true,
                    Messaggio::Stato => stato = true,
                }
            }
            if sessione {
                // Il vecchio collegamento toglie i suoi gestori prima del nuovo; le proprietà della
                // sessione vecchia non valgono per la nuova (`proprieta_dopo_errore`).
                drop(collegata.take());
                memoria.proprieta = None;
                memoria.linee.cambio_di_sessione();
                memoria.passaggio_dal = None;
                collegata = gestore.GetCurrentSession().ok().map(|s| Collegata::nuova(s, &invia));
            }
            // Dopo il ricollegamento: il comando va alla sessione di adesso, non a quella vecchia.
            for c in chiesti {
                match c {
                    ComandoMedia::AvviaPausa => avvia_pausa(collegata.as_ref()),
                    ComandoMedia::Pausa => pausa(collegata.as_ref()),
                    // Non arriva qui: `raccogli` lo trasforma nella chiusura del thread.
                    ComandoMedia::Ferma => {}
                }
            }
            if sessione || proprieta || stato {
                rileggi(collegata.as_ref(), sessione || proprieta, &mut memoria, consegna);
            }
        }

        drop(collegata);
        if let Some(g) = gettone {
            let _ = gestore.RemoveCurrentSessionChanged(g);
        }
    }

    /// Avvia o mette in pausa la sessione corrente (se c'è); l'esito torna con `PlaybackInfoChanged`.
    fn avvia_pausa(collegata: Option<&Collegata>) {
        let Some(c) = collegata else { return };
        match c.sessione.TryTogglePlayPauseAsync().and_then(attendi) {
            Ok(true) => {}
            Ok(false) => eprintln!("media: la sessione ha rifiutato avvia/pausa"),
            Err(e) => eprintln!("media: avvia/pausa non riuscito: {e}"),
        }
    }

    /// Solo pausa sulla sessione corrente (se c'è; G2.4, D6). La documentazione dice soltanto
    /// «True indicates success; False otherwise»: un rifiuto (per esempio una sessione che non
    /// accetta la pausa, `IsPauseEnabled` falso) o un errore fanno una riga di diagnosi, senza
    /// titoli e senza riprovare.
    fn pausa(collegata: Option<&Collegata>) {
        let Some(c) = collegata else { return };
        match c.sessione.TryPauseAsync().and_then(attendi) {
            Ok(true) => {}
            Ok(false) => eprintln!("media: la sessione ha rifiutato la pausa"),
            Err(e) => eprintln!("media: pausa non riuscita: {e}"),
        }
    }

    /// Rilegge la sessione (le proprietà solo se `proprieta`) e consegna se la lettura è cambiata.
    fn rileggi(collegata: Option<&Collegata>, proprieta: bool, memoria: &mut Memoria, consegna: Consegna) {
        let letta = collegata.and_then(|c| leggi(&c.sessione, proprieta, memoria));
        if letta.is_none() {
            memoria.proprieta = None;
            memoria.ricontrolla = None;
            memoria.passaggio_dal = None;
        }
        if da_consegnare(&mut memoria.ultima, &letta) {
            consegna(letta);
        }
    }

    fn leggi(sessione: &Sessione, rileggi_proprieta: bool, memoria: &mut Memoria) -> Option<LetturaMedia> {
        let app_id = sessione.SourceAppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
        // Vero solo con le proprietà appena lette davvero: la miniatura è quella di adesso.
        let mut riletta = false;
        let proprieta = if rileggi_proprieta || memoria.proprieta.is_none() {
            match sessione.TryGetMediaPropertiesAsync().and_then(attendi) {
                Ok(p) => {
                    let lette = (
                        p.Title().map(|s| s.to_string_lossy()).unwrap_or_default(),
                        p.Artist().map(|s| s.to_string_lossy()).unwrap_or_default(),
                        p.Thumbnail().ok(),
                    );
                    memoria.proprieta = Some(lette.clone());
                    riletta = true;
                    Some(lette)
                }
                Err(e) => {
                    eprintln!("media: proprietà del brano non lette: {e}");
                    // Stessa sessione: restano quelle di prima (niente sfarfallio); la lettura
                    // cambia solo se cambia lo stato o il tempo.
                    let (usa, tieni) = proprieta_dopo_errore(memoria.proprieta.take());
                    memoria.proprieta = tieni;
                    // Senza una lettura di prima le vuote valgono solo per questa consegna: la
                    // memoria resta vuota e il primo evento dopo riprova (M3).
                    Some(usa)
                }
            }
        } else {
            memoria.proprieta.clone()
        };
        let (titolo, artista, miniatura) = proprieta?;
        let stato = sessione.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|s| s.0);
        let mut riproduzione = match stato {
            Ok(s) => riproduzione_da(s),
            Err(e) => {
                eprintln!("media: stato della riproduzione non letto: {e}");
                return None;
            }
        };
        let chiave = Chiave { titolo: titolo.clone(), artista: artista.clone(), app_id: app_id.clone() };
        let chiave_cambiata = memoria.chiave.as_ref().map(|(k, _)| k) != Some(&chiave);
        if chiave_cambiata {
            // Brano nuovo: la copertina vecchia non si mostra mai sotto il titolo nuovo, né la linea
            // del tempo vecchia sotto il brano nuovo (`LineeViste`).
            memoria.copertina = None;
            memoria.chiave = Some((chiave, Instant::now()));
            memoria.linee.cambio_di_brano();
        }
        let da_cambio = memoria.chiave.as_ref().map_or(Duration::ZERO, |(_, dal)| dal.elapsed());
        memoria.ricontrolla = None;
        // Un Changing che non finisce vale fermo dopo `TETTO_PASSAGGIO`: una rilettura sola alla fine.
        match passaggio_con_tetto(&mut memoria.passaggio_dal, riproduzione.is_none(), Instant::now()) {
            Passaggio::No => {}
            Passaggio::Entro(quando) => memoria.ricontrolla = Some(quando),
            Passaggio::Scaduto => riproduzione = Some(Riproduzione::Ferma),
        }
        let tempo = match leggi_linea(sessione) {
            Some(linea) if memoria.linee.vale(linea.aggiornata, da_cambio) => linea.tempo(riproduzione == Some(Riproduzione::Suona)),
            // Ancora la linea del brano di prima: niente avanzamento (assenza, non uno sbagliato)
            // finché Windows non manda quella nuova, o finché non passa `LINEA_ASSESTA`.
            Some(_) => {
                let linea = memoria.chiave.as_ref().map(|(_, dal)| *dal + LINEA_ASSESTA);
                memoria.ricontrolla = match (memoria.ricontrolla, linea) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                None
            }
            None => None,
        };
        // Solo con le proprietà appena rilette: la miniatura è quella di adesso.
        if riletta && rileggi_copertina(chiave_cambiata, da_cambio, memoria.copertina.is_some(), miniatura.is_some()) {
            if let Some(m) = &miniatura {
                match leggi_copertina(m) {
                    Ok(c) => memoria.copertina = Some(c),
                    Err(e) => eprintln!("media: copertina non letta: {e}"),
                }
            }
        }
        let copertina = memoria.copertina.clone();
        Some(LetturaMedia { titolo, artista, app_id, riproduzione, tempo, copertina })
    }

    /// La linea del tempo come la dà Windows; `aggiornata` è `LastUpdatedTime` (0 se manca).
    struct Linea {
        inizio: Duration,
        fine: Duration,
        posizione: Duration,
        aggiornata: i64,
    }

    impl Linea {
        /// Posizione e durata adesso (`tempo_da`), con la posizione portata avanti se suona.
        fn tempo(&self, suona: bool) -> Option<(Duration, Duration)> {
            tempo_da(self.inizio, self.fine, posizione_ora(self.posizione, self.aggiornata, ora_in_tick(), suona))
        }
    }

    fn leggi_linea(sessione: &Sessione) -> Option<Linea> {
        let t = sessione.GetTimelineProperties().ok()?;
        Some(Linea {
            inizio: durata_da_tick(t.StartTime().ok()?.Duration),
            fine: durata_da_tick(t.EndTime().ok()?.Duration),
            posizione: durata_da_tick(t.Position().ok()?.Duration),
            aggiornata: t.LastUpdatedTime().map(|d| d.UniversalTime).unwrap_or(0),
        })
    }

    /// L'ora UTC in tick da 100 ns dal 1° gennaio 1601 (il `DateTime` di Windows).
    fn ora_in_tick() -> i64 {
        /// Dal 1601 al 1970, in tick.
        const DAL_1601_AL_1970: i64 = 116_444_736_000_000_000;
        let dal_1970 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        i64::try_from(dal_1970.as_nanos() / 100).map_or(i64::MAX, |t| t.saturating_add(DAL_1601_AL_1970))
    }

    /// La copertina dalla miniatura della sessione (un riferimento nullo non arriva qui: `Thumbnail()`
    /// dà errore e la miniatura è `None`). Ogni passo asincrono ha il suo limite (`attendi`).
    fn leggi_copertina(miniatura: &IRandomAccessStreamReference) -> Result<Copertina> {
        let flusso = attendi_e(miniatura.OpenReadAsync()?, |f| AgileReference::new(&f))?.resolve()?;
        riduci(&flusso.cast()?)
    }

    /// Decodifica l'immagine del flusso col decodificatore di Windows e la riduce a 64 × 64.
    pub(super) fn riduci(flusso: &IRandomAccessStream) -> Result<Copertina> {
        let decodificatore = attendi(BitmapDecoder::CreateAsync(flusso)?)?;
        let (l, a) = (decodificatore.PixelWidth()?, decodificatore.PixelHeight()?);
        let Some((sl, sa, x, y)) = ritaglio(l, a, LATO_COPERTINA) else {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG));
        };
        let trasforma = BitmapTransform::new()?;
        trasforma.SetScaledWidth(sl)?;
        trasforma.SetScaledHeight(sa)?;
        trasforma.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
        trasforma.SetBounds(BitmapBounds { X: x, Y: y, Width: LATO_COPERTINA, Height: LATO_COPERTINA })?;
        let pixel = attendi(decodificatore.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &trasforma,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?)?;
        let bgra = pixel.DetachPixelData()?.to_vec();
        if bgra.len() != (LATO_COPERTINA * LATO_COPERTINA * 4) as usize {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_UNEXPECTED));
        }
        Ok(Copertina { lato: LATO_COPERTINA, bgra })
    }

    #[cfg(test)]
    mod test {
        use super::{prossimo, riduci, Messaggio};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        /// Revisione delle correzioni M6: senza rilettura da fare `prossimo` aspetta un segnale vero
        /// (niente sondaggio); con una rilettura la scadenza vale un `Stato`; il canale chiuso finisce.
        #[test]
        fn prossimo_segnale_e_rilettura_unica() {
            let (invia, ricevi) = mpsc::channel();
            invia.send(Messaggio::Proprieta).expect("invio");
            assert!(matches!(prossimo(&ricevi, None), Some(Messaggio::Proprieta)), "un messaggio in coda: lo dà");
            // Con una rilettura da fare un messaggio in coda passa avanti alla scadenza.
            invia.send(Messaggio::Sessione).expect("invio");
            assert!(matches!(prossimo(&ricevi, Some(Instant::now() + Duration::from_secs(60))), Some(Messaggio::Sessione)));
            // Coda vuota: alla scadenza (+20 ms) arriva `Stato`, e non prima.
            let inizio = Instant::now();
            let m = prossimo(&ricevi, Some(inizio + Duration::from_millis(20)));
            assert!(matches!(m, Some(Messaggio::Stato)), "la scadenza vale uno Stato");
            assert!(inizio.elapsed() >= Duration::from_millis(20), "non prima della scadenza");
            // Scadenza già passata: subito.
            assert!(matches!(prossimo(&ricevi, Some(Instant::now() - Duration::from_secs(1))), Some(Messaggio::Stato)));
            // Mittente chiuso: `None`, con o senza rilettura.
            drop(invia);
            assert!(prossimo(&ricevi, None).is_none());
            assert!(prossimo(&ricevi, Some(Instant::now() + Duration::from_secs(60))).is_none());
        }

        /// D6 in questo processo non impacchettato: l'icona della tray (PNG 32 × 32) passa dal
        /// decodificatore di Windows e torna 64 × 64 BGRA, non tutta trasparente. Nessuna
        /// sessione multimediale vera: solo byte in memoria.
        #[test]
        fn copertina_dal_decodificatore_di_windows() {
            // SAFETY: COM/WinRT multithread su questo thread di test; non si chiude (il thread
            // finisce col test).
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let png = include_bytes!("../../assets/tray.png");
            let scrittore = DataWriter::new().expect("DataWriter");
            scrittore.WriteBytes(png).expect("byte");
            let buffer = scrittore.DetachBuffer().expect("buffer");
            let flusso = InMemoryRandomAccessStream::new().expect("flusso");
            flusso.WriteAsync(&buffer).and_then(|op| op.join()).expect("scrittura");
            flusso.Seek(0).expect("all'inizio");
            let c = riduci(&flusso.into()).expect("decodifica");
            assert_eq!(c.lato, 64);
            assert_eq!(c.bgra.len(), 64 * 64 * 4);
            assert!(c.bgra.chunks(4).any(|p| p[3] > 0), "qualche pixel visibile");
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// G2.4: i comandi al lettore di un giro restano nell'ordine d'arrivo (avvia/pausa e pausa non
    /// si confondono); `Ferma` chiude il thread e non è un comando al lettore.
    #[test]
    fn comandi_del_giro_in_ordine() {
        let mut chiesti = Vec::new();
        assert!(!raccogli(&mut chiesti, ComandoMedia::Pausa));
        assert!(!raccogli(&mut chiesti, ComandoMedia::AvviaPausa));
        assert!(!raccogli(&mut chiesti, ComandoMedia::Pausa));
        assert_eq!(chiesti, [ComandoMedia::Pausa, ComandoMedia::AvviaPausa, ComandoMedia::Pausa]);
        assert!(raccogli(&mut chiesti, ComandoMedia::Ferma), "Ferma chiude il thread");
        assert_eq!(chiesti.len(), 3, "Ferma non va al lettore");
    }

    /// Revisione finale M1 e prova automatica: Changing (2) è un passaggio (la sostituzione della
    /// sorgente, ~340 ms), non un brano fermo: vale `None` e chi riceve tiene la riproduzione di prima.
    #[test]
    fn stati_di_windows() {
        assert_eq!(riproduzione_da(4), Some(Riproduzione::Suona));
        assert_eq!(riproduzione_da(5), Some(Riproduzione::Pausa));
        assert_eq!(riproduzione_da(2), None, "Changing: di passaggio");
        for altro in [0, 1, 3] {
            assert_eq!(riproduzione_da(altro), Some(Riproduzione::Ferma), "stato {altro}");
        }
        for sconosciuto in [-1, 6, 99, i32::MAX] {
            assert_eq!(riproduzione_da(sconosciuto), Some(Riproduzione::Ferma), "stato sconosciuto {sconosciuto}");
        }
    }

    #[test]
    fn tempo_valido_solo_con_durata_e_posizione_sensata() {
        let s = Duration::from_secs;
        assert_eq!(tempo_da(s(0), s(0), s(0)), None, "durata 0: una diretta o nessun dato");
        assert_eq!(tempo_da(s(10), s(10), s(10)), None, "inizio = fine");
        assert_eq!(tempo_da(s(0), s(200), s(210)), None, "oltre la fine di 10 s");
        assert_eq!(tempo_da(s(0), s(200), s(45)), Some((s(45), s(200))));
        // Entro 2 s oltre la fine: vale, ferma alla fine.
        assert_eq!(tempo_da(s(0), s(200), s(201)), Some((s(200), s(200))));
        // Inizio non zero: posizione e durata si contano dall'inizio.
        assert_eq!(tempo_da(s(30), s(230), s(75)), Some((s(45), s(200))));
    }

    #[test]
    fn tick_di_windows() {
        assert_eq!(durata_da_tick(0), Duration::ZERO);
        assert_eq!(durata_da_tick(-5), Duration::ZERO, "negativo: zero");
        assert_eq!(durata_da_tick(10_000_000), Duration::from_secs(1));
        assert_eq!(durata_da_tick(15_000_001), Duration::from_nanos(1_500_000_100));
    }

    #[test]
    fn posizione_portata_avanti_solo_se_suona() {
        let s = Duration::from_secs;
        let (allora, dopo_3s) = (1_000_000_000_i64, 1_030_000_000_i64);
        assert_eq!(posizione_ora(s(40), allora, dopo_3s, true), s(43));
        assert_eq!(posizione_ora(s(40), allora, dopo_3s, false), s(40), "in pausa resta");
        assert_eq!(posizione_ora(s(40), 0, dopo_3s, true), s(40), "senza LastUpdatedTime resta");
        assert_eq!(posizione_ora(s(40), dopo_3s, allora, true), s(40), "orologio indietro: resta");
        // Una posizione vecchia portata oltre la fine non è un tempo valido.
        assert_eq!(tempo_da(s(0), s(40), posizione_ora(s(40), allora, dopo_3s, true)), None);
    }

    #[test]
    fn ritaglio_quadrato_senza_deformare() {
        assert_eq!(ritaglio(32, 32, 64), Some((64, 64, 0, 0)));
        assert_eq!(ritaglio(640, 640, 64), Some((64, 64, 0, 0)));
        // 16:9 (le miniature dei video): lato corto a 64, ritaglio al centro.
        assert_eq!(ritaglio(1280, 720, 64), Some((114, 64, 25, 0)));
        assert_eq!(ritaglio(720, 1280, 64), Some((64, 114, 0, 25)));
        assert_eq!(ritaglio(0, 10, 64), None);
        // Mai sotto il lato, fino a 8:1.
        let (sl, sa, x, y) = ritaglio(800, 100, 64).expect("8:1");
        assert!(sl == 512 && sa == 64 && x + 64 <= sl && y == 0);
    }

    /// La copertina in due tempi (revisione, giro 1): molte app mandano prima titolo e artista e poi
    /// la miniatura, con la stessa chiave.
    #[test]
    fn copertina_in_due_tempi() {
        let s = Duration::from_secs;
        // (a) Brano nuovo: sì (se Windows ne ha una).
        assert!(rileggi_copertina(true, Duration::ZERO, false, true));
        assert!(!rileggi_copertina(true, Duration::ZERO, false, false), "Windows non ne ha: niente da leggere");
        // (b) Ogni cambio di proprietà entro 5 s dal cambio di brano, anche con la copertina già letta
        // (il primo evento può portare ancora la miniatura vecchia).
        assert!(rileggi_copertina(false, s(1), true, true));
        assert!(rileggi_copertina(false, COPERTINA_ASSESTA - Duration::from_millis(1), true, true));
        assert!(!rileggi_copertina(false, COPERTINA_ASSESTA, true, true), "dopo 5 s, con la copertina: no");
        assert!(!rileggi_copertina(false, s(60), true, true));
        // (c) Senza copertina in memoria e Windows ora ne ha una: sì, anche dopo 5 s.
        assert!(rileggi_copertina(false, s(60), false, true));
        assert!(!rileggi_copertina(false, s(60), false, false));
    }

    /// Prova automatica, punto 4: dopo un cambio di brano la linea del tempo del brano di prima
    /// (non aggiornata da allora) non vale; quella nuova sì. Al primo brano e dopo un cambio di
    /// sessione vale ogni linea, anche aggiornata molto prima (ci si collega a brano iniziato).
    #[test]
    fn linea_del_brano_prima_scartata() {
        let ms = Duration::from_millis;
        let mut l = LineeViste::default();
        l.cambio_di_brano();
        assert!(l.vale(1_000, ms(0)), "primo brano: vale");
        assert!(l.vale(2_000, ms(10)));
        l.cambio_di_brano();
        assert!(!l.vale(2_000, ms(100)), "brano nuovo, la stessa linea di prima: no");
        assert!(!l.vale(1_500, ms(200)), "più vecchia ancora: no");
        assert!(l.vale(2_001, ms(1_500)), "aggiornata dopo: è quella nuova");
        assert!(l.vale(2_001, ms(1_600)), "e resta buona");
        // Windows non aggiorna mai la linea: passato `LINEA_ASSESTA` vale quello che dice.
        l.cambio_di_brano();
        assert!(!l.vale(2_001, LINEA_ASSESTA - ms(1)));
        assert!(l.vale(2_001, LINEA_ASSESTA));
        // Senza LastUpdatedTime non si può dire: vale.
        l.cambio_di_brano();
        assert!(l.vale(0, ms(0)));
        // Un'altra sessione: una linea più vecchia di quelle viste prima vale lo stesso.
        let mut l = LineeViste::default();
        l.cambio_di_brano();
        assert!(l.vale(5_000, ms(0)));
        l.cambio_di_sessione();
        l.cambio_di_brano();
        assert!(l.vale(1_000, ms(0)), "un'altra app: vale");
    }

    /// Due cambi di brano di fila (doppio salto, o un'app che manda titolo e artista in due tempi)
    /// senza una linea nuova nel mezzo: la linea vecchia resta del brano di prima. Una lettura senza
    /// `LastUpdatedTime` non conta come linea vista.
    #[test]
    fn linea_vecchia_anche_dopo_due_cambi() {
        let ms = Duration::from_millis;
        let mut l = LineeViste::default();
        l.cambio_di_brano();
        assert!(l.vale(2_000, ms(0)));
        l.cambio_di_brano();
        l.cambio_di_brano();
        assert!(!l.vale(2_000, ms(100)), "due cambi senza linea nuova: ancora quella vecchia");
        assert!(l.vale(2_001, ms(200)));
        l.cambio_di_brano();
        assert!(l.vale(0, ms(0)), "senza LastUpdatedTime vale");
        l.cambio_di_brano();
        assert!(!l.vale(2_001, ms(100)), "lo zero non ha preso il posto dell'ultima vista");
    }

    /// Revisione delle correzioni M3: un Changing che dura oltre `TETTO_PASSAGGIO` vale fermo; prima
    /// si rilegge una volta, alla fine del tetto; ogni altro stato azzera il conto.
    #[test]
    fn changing_con_tetto() {
        use std::time::Instant;
        let t = Instant::now();
        let s = Duration::from_secs;
        let mut dal = None;
        assert_eq!(passaggio_con_tetto(&mut dal, false, t), Passaggio::No);
        assert_eq!(dal, None);
        assert_eq!(passaggio_con_tetto(&mut dal, true, t), Passaggio::Entro(t + TETTO_PASSAGGIO), "la rilettura è a +5 s dall'inizio");
        let quasi = t + TETTO_PASSAGGIO - Duration::from_millis(1);
        assert_eq!(passaggio_con_tetto(&mut dal, true, quasi), Passaggio::Entro(t + TETTO_PASSAGGIO), "l'inizio non si sposta");
        assert_eq!(passaggio_con_tetto(&mut dal, true, t + TETTO_PASSAGGIO), Passaggio::Scaduto);
        assert_eq!(passaggio_con_tetto(&mut dal, true, t + s(60)), Passaggio::Scaduto, "resta fermo");
        // Un altro stato: il conto si azzera, e il Changing dopo riparte da capo.
        assert_eq!(passaggio_con_tetto(&mut dal, false, t + s(61)), Passaggio::No);
        assert_eq!(dal, None);
        assert_eq!(passaggio_con_tetto(&mut dal, true, t + s(62)), Passaggio::Entro(t + s(62) + TETTO_PASSAGGIO));
    }

    #[test]
    fn proporzioni_estreme_senza_copertina() {
        assert!(ritaglio(64 * 8, 64, 64).is_some(), "8:1 ancora sì");
        assert_eq!(ritaglio(64 * 8 + 1, 64, 64), None, "oltre 8:1 no");
        assert_eq!(ritaglio(1, 10_000, 64), None);
        assert_eq!(ritaglio(10_000, 1, 64), None, "niente scala enorme");
    }

    /// La chiusura non aspetta un thread fermo oltre il limite: il thread resta staccato.
    #[test]
    fn chiusura_con_limite() {
        use std::sync::mpsc;
        use std::time::Instant;
        // Un thread che finisce subito: si aspetta e si raccoglie.
        let (fatto, finito) = mpsc::channel();
        let t = std::thread::spawn(move || {
            let _ = fatto.send(());
        });
        assert!(chiudi_con_limite(&finito, t, Duration::from_secs(5)));
        // Un thread caduto senza segnale (panic): il canale si chiude, si raccoglie lo stesso.
        let (fatto, finito) = mpsc::channel::<()>();
        let t = std::thread::spawn(move || drop(fatto));
        assert!(chiudi_con_limite(&finito, t, Duration::from_secs(5)));
        // Un thread bloccato (come dentro un `join()` di Windows): si torna dopo il limite.
        let (sblocca, bloccato) = mpsc::channel::<()>();
        let (fatto, finito) = mpsc::channel();
        let t = std::thread::spawn(move || {
            let _ = bloccato.recv();
            let _ = fatto.send(());
        });
        let inizio = Instant::now();
        assert!(!chiudi_con_limite(&finito, t, Duration::from_millis(50)), "scaduto: staccato");
        assert!(inizio.elapsed() < Duration::from_secs(2), "non aspetta il thread bloccato");
        drop(sblocca);
    }

    /// Un errore nel rileggere le proprietà tiene quelle di prima (stessa sessione): niente titolo
    /// vuoto per un attimo, niente copertina azzerata. Senza una lettura di prima (revisione
    /// finale, M3): vuote solo per questa lettura, e in memoria niente, così il primo evento dopo
    /// (anche solo `Stato`) riprova a leggerle.
    #[test]
    fn proprieta_tenute_se_la_lettura_fallisce() {
        let prima = ("Bohemian Rhapsody".to_string(), "Queen".to_string());
        assert_eq!(proprieta_dopo_errore(Some(prima.clone())), (prima.clone(), Some(prima)));
        let vuote = (String::new(), String::new());
        assert_eq!(proprieta_dopo_errore::<(String, String)>(None), (vuote, None), "nessuna lettura da tenere: si riprova");
    }

    #[test]
    fn si_consegnano_solo_le_letture_cambiate() {
        let lettura = |riproduzione| LetturaMedia {
            titolo: "Bohemian Rhapsody".into(),
            artista: "Queen".into(),
            app_id: "Spotify.exe".into(),
            riproduzione: Some(riproduzione),
            tempo: None,
            copertina: None,
        };
        let mut ultima = None;
        assert!(da_consegnare(&mut ultima, &None), "la prima sempre, anche senza sessione");
        assert!(!da_consegnare(&mut ultima, &None));
        assert!(da_consegnare(&mut ultima, &Some(lettura(Riproduzione::Suona))));
        assert!(!da_consegnare(&mut ultima, &Some(lettura(Riproduzione::Suona))));
        assert!(da_consegnare(&mut ultima, &Some(lettura(Riproduzione::Pausa))));
        assert!(da_consegnare(&mut ultima, &None));
    }
}
