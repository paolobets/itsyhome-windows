# H2 · Regole degli avvisi per tipo — piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Paolo decide per ogni **tipo** di avviso dove compare (Pillola e Windows · Solo pillola · Solo Windows · Solo Coda · Niente), per quanto la pillola resta larga, se suona, se passa durante il Focus e quanto testo va nella notifica di Windows. Ci sono due interruttori generali («Notifiche di Windows», «Suoni») e un «Prova» per tipo. Con le regole di serie isola si comporta **esattamente come oggi**.

**Architecture:** tutte le decisioni stanno in un modulo puro nuovo, `crates/assistente/src/avvisi.rs`. Contiene l'elenco chiuso `TipoAvviso`, la tabella delle predefinite, `tipo_di(voce)`, `esito(…)`, il testo della notifica, il limite dei suoni e l'insieme dei tipi ammessi nel Focus. Il ponte calcola l'esito quando arriva una voce nuova e tiene accanto alla voce, dentro `Attese`, il tipo, la durata della pillola larga e se la voce è nascosta. L'arbitro legge quei dati al posto della costante dei 20 s e di `passa: Option<&str>`. Le regole si salvano come stringhe in `casa-core` (`ConfigAvvisi`), che conserva anche ciò che non conosce; `assistente` le interpreta. Il suono va col toast (`notify-rust`) oppure, senza toast, con `PlaySoundW` (solo Windows, `winmm.dll` caricata al primo suono). La sezione Impostazioni › Avvisi è nuova (id 8, dopo Isola).

**Tech Stack:** Rust 2021, 1.100 in locale e stable (1.101) in CI con `clippy -D warnings` su Windows, Linux e macOS. Slint `=1.18.1` (Skia software); `serde`/`serde_json`; `notify-rust` 4.19 (c'è già); `windows-sys` 0.52 con in più la **feature** `Win32_Media_Audio` (solo le costanti `SND_*`). **Nessun crate nuovo.**

**Spec:** `docs/superpowers/specs/2026-12-16-assistente-punti-restanti-design.md`: §1 (regole comuni, in particolare §1.1, §1.2, §1.5, §1.7, §1.8), §3 (H2 intero, minacce H2-1…H2-5), §7 (fetta 4), §10 (scelta 5 e C4). Decisioni di Paolo e di H1: `docs/superpowers/test-finale-isola.md`.

**Numerazione:** Task 1–6 = H2, Task 7 = chiusura. Nel CHANGELOG si scrive «H2, Task N», nei commit `(H2, Task N)`.

## Decisioni di Paolo che toccano H2 (test-finale-isola.md, «Decisioni di Paolo»)

1. Durante il Focus con «Solo Claude ti disturba» la pillola mostra il conto alla rovescia del Focus (con «+N») e passano solo i permessi di Claude (D25 di G2). Con le regole di serie resta così.
2. Un solo test dal vivo, alla fine; durante lo sviluppo nessuna domanda e nessuna prova dal vivo.
3. Push, tag e rilasci solo col suo ok. Gli esecutori non fanno mai push: il push per la sola CI a fine fetta lo fa il coordinatore.
4. Mai un'azione rumorosa senza il suo ok: nessun test e nessun esecutore riproduce un suono vero o mostra un toast vero. Si usano solo i finti.

## Decisioni del piano (da confermare a Paolo nel test finale)

**Modello**
- **D1 · Il tipo esplicito sta accanto alla voce, non dentro `Voce`** (scostamento dalla lettera della spec §3.5: «campo `tipo: Option<TipoAvviso>` in `Voce`»). `con_moduli::test::voce_bloccante` è un letterale `Voce { … }` completo, senza `..`, ed è protetto byte per byte (il nome contiene «bloccant»). Un campo in più in `Voce` non compilerebbe senza cambiarne il corpo. Come fece H1 con `DatiEvento`, il dato nuovo viaggia accanto: `attenzione::Accanto { tipo, larga, nascosta }`, tenuto da `Attese` per id e scritto da `Attese::metti_con(v, accanto)`. Le voci nuove (la prova di H2; poi H3, H4, H5) entrano con `Ponte::metti_voce_tipo(v, Some(tipo), avvisa)`, e il tipo esplicito vince su `tipo_di`. `Voce`, `Attese::metti(v)` e `Ponte::metti_voce(v, avvisa)` non cambiano.
- **D2 · L'«accanto» si calcola quando la voce è una novità** (`Attese::e_novita`: id nuovo, o livello salito). Un aggiornamento con lo stesso id tiene quello di prima. Così una regola cambiata «vale dalla voce successiva» (§3.6) e un aggiornamento non fa ripartire né sparire una pillola già larga. `Attese::metti(v)` senza «accanto» usa `Accanto::di_oggi(&v)`: tipo da `tipo_di`, 20 s per l'attenzione, niente per gli altri livelli, non nascosta. È la regola di oggi, e quindi tutti i test che costruiscono `Attese` a mano restano veri.
- **D3 · «Niente» nasconde la voce ma la tiene come stato.** Diverse fonti rileggono la propria voce da `Attese`: `Ponte::batteria` (`presente` decide l'isteresi), `aggiorna_casa_offline` (`prima`), la pagina Agenti (`ID_AGGIORNA` → «Claude Code da aggiornare»), `con_claude` (il confronto `uguale` prima di rimettere una voce). Se la voce non entrasse proprio, queste macchine cambierebbero comportamento. Quindi una voce «Niente» entra con `nascosta: true` e `Attese::ordinate()` la salta. Spariscono così, da un solo punto, Coda, conteggi, puntino, pillola, umore, livello della linea e ricerca. `voce(id)` e `contiene(id)` continuano invece a trovarla. Nessuna notifica e nessun suono. Chi **enumera** le proprie voci per stato non può usare `ordinate()`, che salta le nascoste: le cuffie (`Ponte::batterie_bt`, i `presenti` con `PREFISSO_BT`) passano al nuovo `Attese::ids_con_prefisso(prefisso)`, che vede anche le nascoste. Nel Task 3 un passo classifica ogni uso di `ordinate()` fuori dai test come «mostra» o «stato». Una voce nascosta che torna dopo essere stata tolta è una novità e prende la regola di adesso.
- **D4 · La batteria si divide in due tipi** (manca nella tabella §3.4). `pc.batteria` è un id solo con due livelli: attenzione sotto il 10 %, informazione con «Archivia» sotto il 20 %. Oggi la prima fa il toast e allarga la pillola, la seconda resta nella Coda. Con un tipo solo, la voce del 20 % cambierebbe comportamento. Si applica la regola della spec stessa («i tipi si dividono dove oggi i comportamenti differiscono»): **«Batteria quasi scarica»** (attenzione, Pillola e Windows · 20 s) e **«Batteria bassa»** (informazione, Solo Coda).
- **D5 · Tabella del collegamento, dagli id veri di `claude.rs`.** `ID_COLLEGAMENTO` (attenzione: il tubo non è partito) → «Collegamento con Claude non disponibile». `ID_AGGIORNA`, `ID_TERMINALE_MANCANTE`, `ID_DECISIONE_TARDIVA` (informazione) → «Collegamento con Claude, informazioni».
- **D6 · I tipi di H3, H4 e H5 sono già nell'elenco**, con id e predefinite della tabella §3.4, ma `TipoAvviso::disponibile()` è falso finché la loro fetta non li accende: niente riga nelle Impostazioni, nessuna voce. `tipo_di` non li restituisce mai, per costruzione e per test: «mai ricavato dal prefisso». Così l'elenco è chiuso subito e i test «nessuna attenzione Solo Coda» e «testo della notifica» li coprono già.
- **D7 · Il Non disturbare di isola governa pillola e suono, non le notifiche di Windows.** Oggi `metti_voce` manda il toast con qualunque Non disturbare di isola (manuale, schermo intero, Focus), e il Non disturbare di Windows lo tiene nel Centro notifiche (la spec §3.8 se lo aspetta proprio così). Se `esito` spegnesse Windows durante il Non disturbare, isola cambierebbe comportamento senza che Paolo tocchi nulla (anti-obiettivo §3.2). La regola §3.5 («passa solo il bloccante») vale quindi per l'allargamento della pillola e per il suono. → «Da decidere».
- **D8 · Da dove viene il Non disturbare.** Il ponte riceve oggi solo `non_disturbare(bool)`. Si aggiungono `NonDisturbare::solo_focus()` (il Focus acceso e nessun'altra fonte) e `Ponte::non_disturbare_solo_focus(bool)`, che i servizi chiamano nei quattro punti dove già chiamano `non_disturbare_manuale`. `avvisi::FonteNd { Focus, Altro }`: `Focus` solo se il Focus è l'**unica** fonte. Col Focus più un'altra fonte passa solo il bloccante (la scelta più prudente).

**Arbitro**
- **D9 · `passa: Option<&str>` diventa `ammessi: &Ammessi`** (C4, cambio dichiarato). `Ammessi { attivita: Option<&'static str>, tipi: Vec<TipoAvviso> }`. Le attività passano per modulo, come in D25, e le passa solo il Focus. Voci e fatti passano per tipo. `avvisi::ammessi(regole, nd, focus_passa)` riproduce D25 alla lettera: con `Ponte::focus_passa(..)` vero, `attivita = Some("focus")` e `tipi ∋ FocusFinito` (con qualunque fonte, come oggi); col solo Non disturbare del Focus entrano in più i tipi con «anche durante il Focus». `Arbitro::scegli` (`#[cfg(test)]`, a 6 argomenti, chiamato dai test protetti) **non cambia firma** e passa `&Ammessi::default()`. I tre test non protetti che chiamano `scegli_con` (`focus_passa_col_non_disturbare`, `focus_finito_passa_col_non_disturbare`, `senza_passa_la_scelta_di_sempre`) cambiano solo l'argomento (`Some("focus")` → `&Ammessi::del_focus()`, `None` → `&Ammessi::default()`): asserzioni identiche.
- **D10 · La pillola si allarga per la durata scritta nell'«accanto», a qualunque livello non bloccante.** Oggi si allarga solo `Livello::Attenzione`, per `ALLARGATA_PER`. `e_nuova`, `larga_ora` e `prossimo_cambio` leggono `attese.larga(&v.id)`: `None` = mai larga. Una regola «Solo pillola · 5 s» su un tipo informazione (Nuove mail di H3; Spesa API insolita, se Paolo la sceglie) allarga quindi la pillola, mostrata come `Mostra::Attenzione`. Restano invariati `ALLARGATA_PER` (= 20 s, la predefinita), `RIALLARGA_DOPO` per modulo e la precedenza del bloccante (passo 1).
- **D11 · I fatti.** Per «Claude ha finito» e «Focus finito» la regola filtra i fatti in `Ponte::scegli_pillola` **prima** dell'arbitro (`avvisi::fatto_in_pillola`), così sparisce anche il loro `prossimo_cambio`. Il suono di «Claude ha finito» parte dalla sua voce (`claude.<impronta>.fatto`, messa con `metti_voce(v, true)` in `con_claude`). Quello di «Focus finito» parte nei due punti del ponte dove `ModuloFocus::controlla_fine` dà `true` e il ponte prosegue: `focus_controlla_fine_alle` e `focus_alla_sveglia`, con `Ponte::avvisa_fatto(TipoAvviso::FocusFinito, ora)`. Una corsa chiusa da un'azione (`esegui`) è un gesto di Paolo e non suona.
- **D12 · Le righe fisse.** Permesso: «Dove» è fisso su «Pillola e Windows», con la nota «I permessi si vedono sempre: è una regola di sicurezza.»; Windows si spegne solo con l'interruttore generale; si possono cambiare Suono e Testo nella notifica; non hanno righe «Per quanto» (la pillola è ferma) né «Anche durante il Focus» (passa sempre). Focus finito: «Dove» fra «Solo pillola» e «Niente», senza «Per quanto» e senza «Anche durante il Focus» (passa sempre, D25 confermata). Claude ha finito: tutte e cinque le scelte (la regola vale per la sua voce, Coda e Windows, e per il suo fatto, pillola), senza «Per quanto».

**Configurazione**
- **D13 · In `casa-core` le regole si salvano come stringhe, con `extra`.** `ConfigAvvisi { notifiche_windows, suoni, regole: BTreeMap<String, ConfigRegola>, extra }` e `ConfigRegola { dove, secondi, suono, focus, testo: Option<…>, extra }`, letti campo per campo (`o_predefinito`, `o_vero`), come per il Focus: `casa-core` legge e scrive e basta. `assistente` interpreta (`Regole::da_config`): un id sconosciuto (anche di una versione futura) si ignora ma resta sul disco; un valore fuori elenco vale la predefinita **di quel campo** e resta sul disco finché Paolo non cambia quel tipo; allora si scrive la regola intera di quel tipo (`Regole::scrivi_in`). Così §3.6 («ignorati») e §1.7 («conservati») valgono insieme.
- **D14 · Le regole stanno in memoria nel ponte** (`regole_avvisi: RefCell<Regole>`): calcolate all'avvio e a ogni modifica, mai rilette dal disco per ogni voce. È una struttura fissa, di pochi byte.

**Suono**
- **D15 · Come suona.**
  - Con la notifica, suona la notifica: `Notification::sound_name("Default")` solo su Windows. In notify-rust 4.19.0, `windows.rs::build_toast` mappa `"Default"` su `winrt_notification::Sound::Default`, che `create_template` scrive come `ms-winsoundevent:Notification.{sound}` col `Display` «Default», cioè `ms-winsoundevent:Notification.Default` dello schema del toast (tauri-winrt-notification 0.8.1, letti `impl Display for Sound` e `create_template`); senza `sound_name` scrive `<audio silent="true"/>` (tauri-winrt-notification 0.8.1, `create_template`, e il test `create_template_xml_simple`). Per questo i toast di oggi sono muti.
  - Senza notifica, `PlaySoundW(w"Notification.Default", 0, SND_ALIAS | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM)`, lo stesso evento di sistema che lo schema del toast documenta. `SND_NODEFAULT`: se l'alias manca non suona nulla (mai il «ding» di ripiego). `SND_SYSTEM`: il cursore «suoni di sistema» del mixer lo governa. Pagine lette il 25/12/2026: PlaySound (learn.microsoft.com/previous-versions/dd743680(v=vs.85)) e l'elemento `audio` dello schema dei toast (learn.microsoft.com/uwp/schemas/tiles/toastschema/element-audio). La pagina di PlaySound elenca per nome solo gli alias `System*` (con `SND_ALIAS_ID`). Per questo `suoni::alias()` legge (in sola lettura, senza suonare, con `windows-registry`, che c'è già) il valore predefinito di `HKCU\AppEvents\Schemes\Apps\.Default\Notification.Default\.Current`: se non è vuoto usa `Notification.Default`, altrimenti `SystemAsterisk`, l'alias documentato. Che suoni davvero si prova al test finale. → «Da decidere».
  - `winmm.dll` si carica **al primo suono**, con `LoadLibraryExW(…, LOAD_LIBRARY_SEARCH_SYSTEM32)` e `GetProcAddress`, e non si scarica più. Un `link!` statico di `windows-sys` la caricherebbe all'avvio (costo a riposo, §1.2) e la cercherebbe anche fuori da System32.
  - Fuori da Windows non suona nulla e la riga «Suono» non c'è (§3.5: «solo se il sistema lo regge»; `sound_name` fuori da Windows non è stato letto né si prova).
- **D16 · Al più un suono ogni 10 s in tutto** (`avvisi::Suonatore`, puro, col tempo dato dal chiamante), contando insieme toast sonori e `PlaySoundW`. Se il limite toglie il suono a un toast, il toast parte muto.
- **D17 · Pannello aperto: niente notifica di Windows (come oggi) e niente suono.** La voce compare nel pannello che Paolo sta guardando.

**Impostazioni e prova**
- **D18 · Sezione «Avvisi», id 8, subito dopo Isola e prima del Focus.** Ordine con il Focus: `[3, 8, 7, 4, 0, 1, 2, 5, 6]`; senza: `[3, 8, 4, 0, 1, 2, 5, 6]`. Icona `assets/icone/lucide/bell.svg`, che c'è già. Righe divise per gruppo (AGENTI, CASA, PC, FOCUS, SISTEMA), una sola riga aperta alla volta, Esc chiude la riga prima della finestra, ogni modifica si salva subito. L'interruttore «Avvisa quando le cuffie Bluetooth sono scariche» resta in Isola com'è: spento, le voci non nascono; il tipo «Cuffie scariche» decide dove vanno quelle che nascono. → «Da decidere» (se unirli).
- **D19 · «Prova».** Dopo 2 s (sveglia singola; una seconda prova sostituisce la prima; la voce `prova.<id>` ancora in attesa si **toglie prima**, così la nuova è una novità con pillola, toast e suono) arriva la voce `prova.<id del tipo>` con `metti_voce_tipo(…, Some(tipo), true)`: stesso esito di una voce vera, compresi toast, suono e Focus. Fonte Prova, destinazione «coda», livello del tipo, **solo «Archivia»**, nessun dato di permesso (H2-5). Per i due tipi che sono fatti si aggiunge per 30 s un fatto finto `prova.<id>` del loro modulo (`Ponte::fatto_di_prova`): Focus finito ha **solo** il fatto. Se il pannello è aperto quando la prova scatta, vale la regola del pannello aperto (D17); la prova non lo chiude. Un clic sulla pillola mostrata da una prova porta alla Coda. Il limite «una volta ogni 10 min per modulo» (`RIALLARGA_DOPO`) non vale per le voci `prova.<id di un tipo>` (non per `prova.avviso` né per le altre voci di fonte Prova): tutte le prove hanno il modulo «prova», e altrimenti una seconda prova di un altro tipo non allargherebbe. Il limite dei suoni (10 s) vale anche per le prove.
- **D20 · Nei log niente titoli delle notifiche** (§1.5). `notifiche::mostra` oggi scrive il titolo in `eprintln!` quando la coda è piena o il canale è chiuso. Visto che H2 tocca quel file, il titolo si toglie.

## Global Constraints

- Lingua: tutto in italiano (codice, commenti, testi, commit).
- **Commit**: ogni messaggio finisce con la sola riga `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Build e test solo da PowerShell**: `$env:CARGO_BUILD_JOBS='4'; $env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'` per gli implementatori, `target\revisore` per i revisori. Suite in primo piano. Sorgenti solo con gli strumenti Edit/Write; **niente `cargo fmt`**.
- **Comandi del cancello di ogni task** (tutti verdi prima del commit):
  - `cargo test --workspace`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `python -I .superpowers/sdd/2026-12-16-assistente-h1-risposta-storico/verifica_permessi.py` → `0 test/aiutanti dei permessi cambiati`
- **CI 1.101 e tre sistemi.** In locale c'è 1.100: un clippy locale verde non basta (vedi `68d8444`, un lint di 1.101). **I test non dipendono dal sistema**: in produzione `suoni_possibili` vale `cfg!(windows)`, nei test `cfg!(any(windows, test))` (il finto conta ovunque); `TipoAvviso::disponibile()` non guarda il sistema, che decide `avvisi::righe(.., windows: bool)` e riceve `cfg!(windows)` dal ponte e un valore esplicito dai test; i `test_ui` che toccano «Suono» o «Suoni» chiamano `set_suoni_disponibili(true)`, come `set_con_focus(true)`. Codice solo Windows sotto `#[cfg(windows)]`, con stub che compilano altrove o con `#[cfg_attr(not(windows), allow(dead_code))]` come in `non_disturbare.rs`; `avvisi.rs` e `ponte/con_avvisi.rs` sono per tutti i sistemi. `sistema/suoni.rs`: `suona()` esiste ovunque; il corpo vero sta in `#[cfg(all(windows, not(test)))]`, il finto in `#[cfg(test)]`, e altrove non fa nulla. Le costanti `SND_*` e `LOAD_LIBRARY_SEARCH_SYSTEM32` solo sotto `cfg(windows)`. `transmute` dell'indirizzo di `GetProcAddress` con i tipi scritti (`std::mem::transmute::<_, FnPlaySound>`: lint `missing_transmute_annotations`).
- **Partenza**: ramo `v3-assistente`. **BASE = l'ultimo commit di H1 quando parte H2**: al 25/12 `f4cf370`, che sta dopo le correzioni H1-bis `3da7496` e `f4cf370` su `crates/casa-core/src/config.rs` e `crates/assistente/src/storico.rs`. Se l'altro agente aggiunge altri commit, BASE è il loro ultimo. Il Task 1 non parte finché `git status` mostra modifiche non salvate in quei due file. Commit locali sì; **mai `git stash`**; niente push, tag o merge degli esecutori. Il piano cita `config.rs` per simbolo, non per riga.
- **Permessi M3 intoccabili** (spec §1.7 dei permessi, regola di H1): nessun test protetto cambia di un byte, e lo script li confronta con `4583269`. H2 lavora proprio accanto (arbitro, attese, toast, Non disturbare). Per questo **non cambiano firma né comportamento con le regole di serie**:
  - `Voce` (D1), `Attese::metti(v)` (D2), `Arbitro::scegli(attese, attivita, fatti, ordine, nd, ora)` (D9);
  - `Ponte::metti_voce(v, avvisa)`, `Ponte::non_disturbare(bool)`, `attenzione::testo_notifica(&Voce) -> (String, String)`, `attenzione::voce_di_prova(livello, lungo, ora)`, `attenzione::toast`, `merita_notifica_di_sistema`, `ALLARGATA_PER`;
  - `notifiche::mostra(titolo, messaggio)` e `notifiche::CHIAMATE_PROVA`, che continua a contare un toast per chiamata.
  - Il passo 1 dell'arbitro (bloccante prima di tutto, anche in Non disturbare) non si tocca: `Ammessi` entra solo dal passo 2.
  - I test nuovi stanno **accanto**, mai righe aggiunte ai vecchi; H2-5 («test esistente esteso») diventa un test nuovo.
  - I test non protetti che cambiano sono solo quelli di D9 e, nel Task 5, quelli dell'ordine delle sezioni delle Impostazioni: cambia solo ciò che la sezione nuova sposta, ed è dichiarato nel rapporto.
- **Prove solo con finti** (spec §1.1): toast contati da `CHIAMATE_PROVA` e dal nuovo `SUONI_TOAST_PROVA`, suoni contati da `suoni::SUONI_PROVA` (thread-local, come oggi). Nessun test e nessun esecutore riproduce un suono vero, mostra un toast vero o legge la configurazione vera di Paolo (cartelle temporanee, `ITSYHOME_ASSISTENTE_DIR` in scratchpad). Input sintetico solo al proprio PID.
- **Privacy dei log** (§1.5): nessun titolo, dettaglio o testo di voce in `diagnosi.log`, `eprintln!` o `Debug` (D20). I tipi nuovi (`TipoAvviso`, `Regola`, `Regole`, `Esito`, `Accanto`, `Ammessi`, `ConfigAvvisi`) non portano contenuti e tengono il `Debug` derivato.
- **Leggerezza** (§1.2): nessun timer continuo. L'unica sveglia nuova è quella singola della prova (2 s, poi 30 s per il fatto). Regole in memoria (D14), `winmm.dll` al primo suono (D15). A riposo: RAM privata ≤ BASE + 0,2 MB, CPU ≤ 0,05 %.
- **Tastiera e Narrator** (ridisegno §5.9): testo ≥ 12 px, bersagli ≥ 32 px, colori solo da `ui/tema.slint`, nomi per Narrator composti in Rust.
- **Codice non ancora usato**: ciò che nasce in un task e si usa in uno successivo porta `#[allow(dead_code)] // tolto in H2, Task N`, e il task che lo usa ha un passo per toglierlo. A fine fetta non ne resta nessuno.
- Nessun crate nuovo. Ogni struttura salvata nuova ha `#[serde(flatten)] extra: Extra` (§1.7).
- Ogni task aggiorna `CHANGELOG.md` (Unreleased v3, «H2, Task N: …») nel proprio commit.

## Modello delle minacce (OWASP ASVS L2 dove applicabile)

Beni da proteggere: i permessi di Claude, che si devono vedere sempre; ciò che compare a schermo bloccato e nel Centro notifiche; la configurazione salvata; la quiete di Paolo (niente suoni a raffica).

| # | Minaccia | Difesa | Test (task) |
|---|---|---|---|
| H2-1 | Una regola, o un file manomesso, nasconde un permesso | Il bloccante è fisso dentro `esito` (`Pillola::Ferma`, sempre in Coda, passa ogni Non disturbare); `Regole::da_config` forza la regola del Permesso; l'arbitro sceglie il bloccante prima di guardare `Ammessi`; la UI non offre «Dove» per il Permesso | `permesso_sempre_in_pillola_con_ogni_regola` (T2), `permesso_con_regola_manomessa_resta_in_pillola` (T3) |
| H2-2 | Dati riservati a schermo bloccato o nel Centro notifiche | Il comando del permesso non c'è mai (`testo_notifica`, invariata); «solo la fonte» = («isola», nome del tipo); Mail senza mittente né oggetto per costruzione (H3) | `testo_notifica_per_ogni_tipo_e_scelta` (T2); il protetto `la_notifica_di_un_permesso_non_ha_il_comando` resta identico |
| H2-3 | Configurazione manomessa (valori assurdi) | Enum chiusi, durate in elenco, sconosciuto = predefinita del campo; lettura campo per campo; nessun panico | `avvisi_tolleranti_e_conservati` (T1), `regole_fuori_elenco_valgono_la_predefinita` (T2), `valori_fuori_elenco_dalla_ui_ignorati` (T5) |
| H2-4 | Suoni a raffica (dispetto o errore) | `Suonatore`: un suono ogni 10 s in tutto, toast compresi | `un_suono_ogni_dieci_secondi` (T2), `dieci_voci_in_un_secondo_un_suono` (T4) |
| H2-5 | «Prova» usata per fingere un permesso vero | Le voci di prova sono fonte Prova, id `prova.`, senza `DatiPermesso`, con il solo «Archivia» | `prova_di_ogni_tipo_senza_permesso_ne_consenti` (T6, nuovo accanto ai test della prova di oggi) |
| H2-6 | Un suono come canale nascosto, o una DLL caricata da una cartella non di sistema | Si suona solo l'alias di sistema (mai un file); `winmm.dll` solo da System32, al primo uso | `winmm_solo_da_system32_al_primo_suono` (T4) |
| H2-7 | Titoli delle notifiche nei log | `eprintln!` senza titolo (D20) | `notifiche_senza_titoli_nei_log` (T4) |

## Review Focus

1. **Regola cambiata con voci già presenti.** Una voce già in attesa tiene l'esito che aveva; un aggiornamento con lo stesso id non la nasconde, non la riallarga e non rifà il toast; la voce **successiva** segue la regola nuova. → T3 `regola_nuova_vale_dalla_voce_successiva`.
2. **«Niente» su una voce che una fonte rilegge come stato** (batteria, casa irraggiungibile, «Claude Code da aggiornare»): la fonte continua come prima, nessun toast ripetuto a ogni lettura, la pagina Agenti dice ancora «da aggiornare», e Coda, numeri e puntino non la vedono. → T3 `niente_nasconde_ma_tiene_lo_stato`.
3. **Focus e Non disturbare insieme.** Il Focus da solo fa passare «Claude ti aspetta» se la sua regola lo dice. Il Focus più il Non disturbare manuale (o uno schermo intero) lascia passare solo il bloccante. La pillola col conto alla rovescia del Focus e «Focus finito» restano come oggi. → T3 `aspetta_passa_nel_focus_solo_se_la_regola_lo_dice`, `focus_e_manuale_insieme_passa_solo_il_bloccante`.
4. **Una prova mentre c'è un permesso vero.** La pillola resta sul permesso vero, che è il bloccante più vecchio; «Archivia» della prova non tocca il permesso; nessun «Consenti» da nessuna parte. → T6 `prova_non_copre_un_permesso_vero`.
5. **Un file da una versione più nuova** (tipi e valori che questa non conosce): si legge, le righe di questa versione usano le predefinite dove serve, e un salvataggio conserva tutto ciò che non conosce. → T1 `avvisi_tolleranti_e_conservati`, T5 `tipo_futuro_conservato_dopo_una_modifica`.

## Mappa dei file

| File | Responsabilità | Task |
|---|---|---|
| `crates/casa-core/src/config.rs` | `ConfigAvvisi`, `ConfigRegola`, campo `Config.avvisi`, `Default` scritto a mano | 1 |
| `crates/assistente/src/avvisi.rs` (nuovo), `src/main.rs` (`mod avvisi;`) | tipi, predefinite, `tipo_di`, `Regole`, `esito`, testo, `Suonatore`, `ammessi`, fatti, righe e riassunti | 2 (righe: 5) |
| `crates/assistente/src/attenzione.rs` | `Accanto`, `Attese::metti_con`/`tipo`/`larga`, `ordinate` senza le nascoste, `testo_notifica_con`, `notifica_sistema_con`, `voce_di_prova_tipo` | 3, 4, 6 |
| `crates/assistente/src/arbitro.rs` | `Ammessi`, `scegli_con(…, &Ammessi, …)`, durata per voce | 3 |
| `crates/assistente/src/ponte.rs`, `src/ponte/con_avvisi.rs` (nuovo), `src/ponte/con_focus.rs`, `src/sistema/non_disturbare.rs`, `src/sistema/servizi.rs` | regole nel ponte, `metti_voce_tipo`, fonte del Non disturbare, fatti filtrati, suono dei fatti, Impostazioni, prova | 3, 4, 5, 6 |
| `crates/assistente/src/sistema/suoni.rs` (nuovo), `src/sistema/mod.rs`, `src/sistema/notifiche.rs`, `crates/assistente/Cargo.toml` (feature `Win32_Media_Audio`) | suono senza toast, toast col suono, log senza titoli | 4 |
| `crates/assistente/ui/voci.slint` (`RigaAvvisoUi`), `ui/interfaccia.slint` (export), `ui/impostazioni.slint` (sezione 8), `ui/icone.slint` (`sezioni[8]`), `src/finestra_impostazioni.rs` (`SEZIONE_AVVISI`), `src/test_ui.rs` | sezione Avvisi | 5, 6 |

---

### Task 1: la configurazione degli avvisi in `casa-core`

**Files:**
- Modify: `crates/casa-core/src/config.rs`: strutture nuove accanto a `ConfigClaude`; campo `avvisi` in `Config` e nel suo `Default` scritto a mano; l'elenco atteso di `configurazione_nuova_senza_chiavi_in_piu` guadagna `"avvisi"`, più un'asserzione sulle chiavi di `v["avvisi"]`. Le strutture letterali di `Config` senza `..Default::default()` (`grep -rn "[^a-zA-Z_]Config {$" crates`) guadagnano `avvisi: ConfigAvvisi::default()`; lo verifica il compilatore.
- Test: `mod test` di `config.rs`

**Interfaces:**
- Produces:
  ```rust
  /// Le regole degli avvisi (H2). `casa-core` legge e scrive e basta: i valori li interpreta
  /// l'assistente (`avvisi::Regole::da_config`). Un tipo o un valore sconosciuto resta com'è.
  #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
  #[serde(rename_all = "camelCase", default)]
  pub struct ConfigAvvisi {
      #[serde(default = "vero", deserialize_with = "o_vero")] pub notifiche_windows: bool,
      #[serde(deserialize_with = "o_predefinito")] pub suoni: bool,
      #[serde(deserialize_with = "regole_tolleranti")] pub regole: BTreeMap<String, ConfigRegola>,
      #[serde(flatten)] pub extra: Extra,
  }
  impl Default for ConfigAvvisi   // notifiche_windows: true, suoni: false, regole vuote
  #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
  #[serde(rename_all = "camelCase")]
  pub struct ConfigRegola {   // ogni campo: default, deserialize_with = "o_predefinito", skip_serializing_if = "Option::is_none"
      pub dove: Option<String>, pub secondi: Option<u32>, pub suono: Option<bool>,
      pub focus: Option<bool>, pub testo: Option<String>,
      #[serde(flatten)] pub extra: Extra,
  }
  /// Una mappa id → regola in cui si scarta solo la voce che non è un oggetto; un valore che non
  /// è una mappa vale vuoto.
  fn regole_tolleranti<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, ConfigRegola>, D::Error>;
  // Config: #[serde(deserialize_with = "o_predefinito")] pub avvisi: ConfigAvvisi,  (prima di `extra`)
  ```
  Chiavi su disco: `avvisi.notificheWindows`, `avvisi.suoni`, `avvisi.regole.<id>.{dove, secondi, suono, focus, testo}`.

- [ ] **Step 1: test che falliscono** (`config::test`)
  - `avvisi_di_serie`: senza la chiave `avvisi` → `notifiche_windows` vero, `suoni` falso, `regole` vuote; `serde_json::to_value(ConfigAvvisi::default())` ha esattamente le chiavi `notificheWindows`, `suoni`, `regole`.
  - `avvisi_tolleranti_e_conservati` (H2-3, Review 5): `{"avvisi": {"notificheWindows": "x", "suoni": 3, "regole": {"claude-aspetta": {"dove": "pillola", "secondi": "venti", "focus": true, "futuro": 1}, "tipo-del-2030": {"dove": "ologramma"}, "rotto": 7}, "altro": [1]}}`. Dopo `leggi` + `salva` + rilettura come `Value`: `notificheWindows` vero e `suoni` falso (valori storti); `claude-aspetta` ha `dove == "pillola"`, niente `secondi` e conserva `futuro`; `tipo-del-2030` c'è, intatto; `rotto` non c'è; `altro` c'è. Inoltre `"avvisi": 5` → default, senza toccare il resto del file.
  - `configurazione_nuova_senza_chiavi_in_piu`: il passo esplicito qui sopra.
- [ ] **Step 2: vederli fallire** — `cargo test -p casa-core config::test` → FAIL (campo `avvisi` assente).
- [ ] **Step 3: implementare** le strutture, `regole_tolleranti` e il campo, con i letterali.
- [ ] **Step 4: cancello verde** (i tre comandi delle Global Constraints).
- [ ] **Step 5: CHANGELOG («H2, Task 1») e commit** `feat(config): le regole degli avvisi si salvano e si conservano (H2, Task 1)`.

### Task 2: tipi, regole ed esito come funzioni pure

**Files:**
- Create: `crates/assistente/src/avvisi.rs` (in testa: «Regole degli avvisi per tipo (H2, spec §3). Logica pura: il tempo arriva dal chiamante.»)
- Modify: `crates/assistente/src/main.rs` (`mod avvisi;`)
- Test: `mod test` di `avvisi.rs`

**Interfaces:**
- Consumes: `ConfigAvvisi`, `ConfigRegola` (Task 1); `attenzione::{Voce, Livello, ID_*, PREFISSO_*}`, `claude::{PREFISSO_PERMESSO, impronta_da_voce, ID_*}`, `attenzione::testo_notifica`.
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
  pub enum TipoAvviso { Permesso, ClaudeAspetta, ClaudeFinito, ClaudeErrore, ClaudeLimiti, ClaudeSpesa,
      ClaudeSpesaInsolita, CollegamentoAttenzione, CollegamentoInformazione, NotificheCasa,
      CasaIrraggiungibile, BatteriaScarica, BatteriaBassa, Cuffie, FocusFinito, Scorciatoia,
      AggiornamentoPronto, AggiornamentoFallito, GoogleRicollega, AgendaEvento, MailNuove, DocumentiRevisione }
  pub const TUTTI: [TipoAvviso; 22];   // in quest'ordine, che è l'ordine delle righe
  impl TipoAvviso {
      pub fn id(self) -> &'static str;        // stabili, minuscoli: vedi tabella
      pub fn da_id(s: &str) -> Option<TipoAvviso>;
      pub fn nome(self) -> &'static str;      // per Paolo: vedi tabella
      pub fn gruppo(self) -> &'static str;    // "AGENTI", "CASA", "PC", "FOCUS", "SISTEMA", "ACCOUNT GOOGLE", "AGENDA", "MAIL", "DOCUMENTI"
      pub fn modulo(self) -> &'static str;    // "agenti", "casa", "pc", "focus", "sistema", "aggiornamento", "google", "agenda", "mail", "documenti"
      pub fn livello(self) -> Livello;
      pub fn e_fatto(self) -> bool;           // ClaudeFinito, FocusFinito
      pub fn disponibile(self) -> bool;       // falso per i sei di H3/H4/H5 (D6); non guarda il sistema
      pub fn solo_windows(self) -> bool;      // Cuffie, Scorciatoia (le loro fonti esistono solo su Windows)
  }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Dove { PillolaWindows, Pillola, Windows, Coda, Niente }
  //   id "pillola-windows" | "pillola" | "windows" | "coda" | "niente"; parola «Pillola e Windows» | «Solo pillola» | «Solo Windows» | «Solo Coda» | «Niente»
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Durata { S5, S10, S20, S30 }   // secondi 5/10/20/30; da_secondi(u32) -> Option<Durata>
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Testo { Completo, Fonte }       // id "completo" | "fonte"
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub struct Regola { pub dove: Dove, pub per: Durata, pub suono: bool, pub focus: bool, pub testo: Testo }
  pub fn predefinita(t: TipoAvviso) -> Regola;
  pub fn scelte_dove(t: TipoAvviso) -> &'static [Dove];   // Permesso: [PillolaWindows]; FocusFinito: [Pillola, Niente]; gli altri: tutte e cinque
  #[derive(Debug, Clone, PartialEq)]
  pub struct Regole { pub notifiche_windows: bool, pub suoni: bool, per_tipo: [Regola; 22] }
  impl Default for Regole   // = da_config(&ConfigAvvisi::default())
  impl Regole {
      pub fn da_config(c: &ConfigAvvisi) -> Regole;   // id sconosciuti ignorati; campo fuori elenco o fuori da scelte_dove = predefinita del campo; Permesso forzato (H2-1)
      pub fn regola(&self, t: TipoAvviso) -> Regola;
      pub fn regola_per(&self, t: Option<TipoAvviso>, l: Livello) -> Regola;  // None: Bloccante → predefinita(Permesso), Attenzione → Pillola e Windows · 20 s, Informazione → Solo Coda
      pub fn scrivi_in(&self, t: TipoAvviso, c: &mut ConfigAvvisi);   // la regola intera di `t`, tenendo l'`extra` della voce già salvata
  }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum FonteNd { Focus, Altro }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Contesto { pub pannello_aperto: bool, pub non_disturbare: Option<FonteNd>, pub suoni_possibili: bool }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Pillola { Niente, Per(Duration), Ferma }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub struct Esito { pub coda: bool, pub pillola: Pillola, pub windows: bool, pub suono: bool, pub testo_pieno: bool }
  pub fn tipo_di(v: &Voce) -> Option<TipoAvviso>;
  pub fn tipo_di_fatto(modulo: &str) -> Option<TipoAvviso>;   // "agenti" → ClaudeFinito, "focus" → FocusFinito
  pub fn esito(tipo: Option<TipoAvviso>, livello: Livello, regole: &Regole, c: &Contesto) -> Esito;
  pub fn fatto_in_pillola(regole: &Regole, modulo: &str) -> bool;   // dove ∈ {PillolaWindows, Pillola}; modulo senza tipo → vero
  pub fn ammessi(regole: &Regole, nd: Option<FonteNd>, focus_passa: bool) -> crate::arbitro::Ammessi;   // D9
  pub fn testo_notifica_con(v: &Voce, tipo: Option<TipoAvviso>, pieno: bool) -> (String, String);
  #[derive(Debug, Default)] pub struct Suonatore { ultimo: Option<Instant> }
  impl Suonatore { pub fn concedi(&mut self, ora: Instant) -> bool; }   // vero se nessun suono negli ultimi 10 s, e allora lo registra
  pub const SUONO_OGNI: Duration = Duration::from_secs(10);
  ```
  `Ammessi` nasce in questo task in `arbitro.rs`, solo come tipo: `pub struct Ammessi { pub attivita: Option<&'static str>, pub tipi: Vec<TipoAvviso> }` con `Default`, `del_focus()` (`attivita: Some("focus")`, `tipi: vec![FocusFinito]`), `passa(&self, t: Option<TipoAvviso>) -> bool` e `passa_fatto(&self, modulo: &str) -> bool`. L'arbitro lo usa dal Task 3. Fino ad allora tutto ciò che è nuovo porta `#[allow(dead_code)] // tolto in H2, Task 3`.

  **Tipi, id, nomi e predefinite** (la colonna «predefinita» è il comportamento di oggi; `suono` sempre no, `testo` sempre Completo):

  | Tipo | id | nome | livello | predefinita |
  |---|---|---|---|---|
  | Permesso | `permesso` | Permesso di Claude | Bloccante | PillolaWindows · focus sì (fisso) |
  | ClaudeAspetta | `claude-aspetta` | Claude ti aspetta | Attenzione | PillolaWindows · 20 s · focus no |
  | ClaudeFinito | `claude-finito` | Claude ha finito | Informazione | Pillola |
  | ClaudeErrore | `claude-errore` | Errore di Claude | Attenzione | PillolaWindows · 20 s |
  | ClaudeLimiti | `claude-limiti` | Limiti dell'abbonamento | Attenzione | PillolaWindows · 20 s |
  | ClaudeSpesa | `claude-spesa` | Spesa API | Attenzione | PillolaWindows · 20 s |
  | ClaudeSpesaInsolita | `claude-spesa-insolita` | Spesa API insolita | Informazione | Coda |
  | CollegamentoAttenzione | `claude-collegamento` | Collegamento con Claude non disponibile | Attenzione | PillolaWindows · 20 s |
  | CollegamentoInformazione | `claude-collegamento-info` | Collegamento con Claude, informazioni | Informazione | Coda |
  | NotificheCasa | `casa-notifiche` | Notifiche di Home Assistant | Informazione | Windows |
  | CasaIrraggiungibile | `casa-irraggiungibile` | Casa irraggiungibile | Attenzione | PillolaWindows · 20 s |
  | BatteriaScarica | `pc-batteria-scarica` | Batteria quasi scarica | Attenzione | PillolaWindows · 20 s |
  | BatteriaBassa | `pc-batteria-bassa` | Batteria bassa | Informazione | Coda |
  | Cuffie | `pc-cuffie` | Cuffie scariche | Informazione | Coda |
  | FocusFinito | `focus-finito` | Focus finito | Informazione | Pillola · focus sì (fisso) |
  | Scorciatoia | `sistema-scorciatoia` | Scorciatoia occupata | Informazione | Coda |
  | AggiornamentoPronto | `aggiornamento-pronto` | Aggiornamento pronto | Informazione | Coda |
  | AggiornamentoFallito | `aggiornamento-fallito` | Aggiornamento non riuscito | Attenzione | PillolaWindows · 20 s |
  | GoogleRicollega | `google-ricollega` | Ricollega Google | Attenzione | PillolaWindows · 20 s |
  | AgendaEvento | `agenda-evento` | Evento tra poco | Attenzione | PillolaWindows · 20 s |
  | MailNuove | `mail-nuove` | Nuove mail | Informazione | Pillola · 5 s |
  | DocumentiRevisione | `documenti-revisione` | Revisione pronta | Informazione | Pillola · 10 s |

  Dove la tabella non dice la durata, vale 20 s (non si usa finché «Dove» non ha la pillola). `tipo_di` è l'unico punto in cui il prefisso dice il tipo, ed è un elenco chiuso:
  ```rust
  pub fn tipo_di(v: &Voce) -> Option<TipoAvviso> {
      use TipoAvviso::*;
      let id = v.id.as_str();
      if id.starts_with(claude::PREFISSO_PERMESSO) { return Some(Permesso); }
      if claude::impronta_da_voce(id).is_some() {
          return Some(match id.rsplit('.').next() { Some("aspetta") => ClaudeAspetta, Some("errore") => ClaudeErrore, _ => ClaudeFinito });
      }
      match id {
          claude::ID_LIMITE_5H | claude::ID_LIMITE_7G => Some(ClaudeLimiti),
          claude::ID_SPESA => Some(ClaudeSpesa),
          claude::ID_SPESA_INSOLITA => Some(ClaudeSpesaInsolita),
          claude::ID_COLLEGAMENTO => Some(CollegamentoAttenzione),
          claude::ID_AGGIORNA | claude::ID_TERMINALE_MANCANTE | claude::ID_DECISIONE_TARDIVA => Some(CollegamentoInformazione),
          attenzione::ID_CASA_OFFLINE | attenzione::ID_CASA_TOKEN => Some(CasaIrraggiungibile),
          attenzione::ID_BATTERIA if v.livello == Livello::Attenzione => Some(BatteriaScarica),
          attenzione::ID_BATTERIA => Some(BatteriaBassa),
          _ if id.starts_with(attenzione::PREFISSO_NOTIFICA) => Some(NotificheCasa),
          _ if id.starts_with(attenzione::PREFISSO_BT) => Some(Cuffie),
          _ if id.starts_with(attenzione::PREFISSO_SISTEMA) => Some(Scorciatoia),
          _ => None,
      }
  }
  ```
  `esito` (regole fisse dentro, nessun ramo le scavalca):
  - livello `Bloccante` oppure tipo `Permesso` → `coda: true`, `pillola: Ferma`, `windows = notifiche_windows && !pannello_aperto`, `suono = r.suono && suoni && suoni_possibili && !pannello_aperto` (passa ogni Non disturbare), `testo_pieno = r.testo == Completo`, con `r = regole.regola_per(tipo, livello)`;
  - altrimenti `r.dove == Niente` → `Esito { coda: false, pillola: Niente, windows: false, suono: false, testo_pieno: true }`;
  - altrimenti `coda: true`; `pillola = Per(r.per)` se `dove ∈ {PillolaWindows, Pillola}`, sennò `Niente`; `windows = dove ∈ {PillolaWindows, Windows} && notifiche_windows && !pannello_aperto` (il Non disturbare non conta, D7); `suono = r.suono && suoni && suoni_possibili && !pannello_aperto && passa_nd`, con `passa_nd` = nessun Non disturbare, oppure `FonteNd::Focus` con `r.focus`. Il Non disturbare per la pillola lo applica l'arbitro (D9).

  `testo_notifica_con`: con `pieno`, o senza tipo, dà `attenzione::testo_notifica(v)` (il comando del permesso non c'è mai); altrimenti `("isola".into(), tipo.nome().into())`.

- [ ] **Step 1: test che falliscono** (`avvisi::test`)
  - `elenco_chiuso_e_id_stabili`: `TUTTI` ha 22 tipi diversi; `da_id(t.id()) == Some(t)` per ognuno; gli id sono esattamente quelli della tabella (scritti nel test); `da_id("PERMESSO")`, `da_id("")` → `None`.
  - `tipo_di_dalle_voci_vere`: le voci dei costruttori veri (`claude::voce_permesso`, `voce_sessione` nei tre stati, `avviso_limite`, la spesa, `voce_insolita`, `voce_decisione_tardiva`, `voce_terminale_mancante`, la voce di `ID_AGGIORNA`, `attenzione::voce_notifica`, `SorveglianzaCasa::voce` offline e token, `SorveglianzaBatteria::osserva` al 9 % e al 15 %, `batterie_bt::voce_bt`, `scorciatoie::voce_non_attiva`) danno il tipo della tabella. `prova.avviso` e `casa.garage` → `None`.
  - `tipi_nuovi_mai_dal_prefisso` (D6): per gli id `aggiornamento.x`, `google.x`, `agenda.x`, `mail.x`, `documenti.x` e per ogni `t.id()` usato come id di voce, `tipo_di` non dà mai uno dei sei tipi di H3, H4 e H5; nessuno di quei sei è `disponibile()`.
  - `nessuna_attenzione_solo_coda_di_serie` (C4): per ogni tipo con `livello() == Attenzione`, `predefinita(t).dove` non è `Coda` né `Niente`.
  - `predefinite_come_oggi` (§3.4, la tabella confrontata col comportamento di oggi): per ogni voce di `tipo_di_dalle_voci_vere`, più una voce generica per livello con id sconosciuto, × pannello aperto/chiuso × **ogni** `Option<FonteNd>` (D7: il Non disturbare non cambia `windows`), `esito(tipo_di(&v), v.livello, &Regole::default(), &c)` dà `windows == attenzione::toast(&v, aperto)`; `pillola == Ferma` per il bloccante, `Per(ALLARGATA_PER)` per l'attenzione, `Niente` per l'informazione, con un'eccezione: «Claude ha finito» dà `Per(20 s)` perché la sua regola ha la pillola, ma la pillola la usa il **fatto**, e la sua voce non si allarga (lo prova il Task 3 con `Accanto::da_esito(.., fatto: true)`, uguale a `Accanto::di_oggi`). Inoltre `suono == false` e `coda == true`.
  - `permesso_sempre_in_pillola_con_ogni_regola` (H2-1): per ogni `Dove` × `Durata` × suono × focus × testo, scritti in un `ConfigAvvisi` sotto `"permesso"` e letti con `da_config`, × pannello × ogni `Option<FonteNd>` × `notifiche_windows` → `esito(Some(Permesso), Bloccante, …)` ha `pillola == Ferma` e `coda == true`. Lo stesso per un bloccante senza tipo (`None`) e per un id «permesso» con `livello` Informazione nella voce: il tipo `Permesso` basta.
  - `regole_fuori_elenco_valgono_la_predefinita` (H2-3): `dove: "ologramma"`, `secondi: 7`, `secondi: 0`, `testo: "tutto"` → i campi della predefinita, gli altri campi tenuti; `focus-finito` con `dove: "coda"` (fuori da `scelte_dove`) → `Pillola`; un id sconosciuto non cambia nessuna regola.
  - `scrivi_in_conserva_l_extra`: una voce salvata con `futuro: 1` riscritta con `scrivi_in` tiene `futuro` e ha i cinque campi.
  - `niente_non_entra_da_nessuna_parte`: `Dove::Niente` → `coda: false`, `windows: false`, `suono: false`, `pillola: Niente`.
  - `suono_solo_con_le_due_scelte_e_fuori_dal_non_disturbare`: `suoni` falso, `r.suono` falso, `suoni_possibili` falso, pannello aperto → `suono` falso; `FonteNd::Altro` → falso; `FonteNd::Focus` → vero solo con `r.focus`.
  - `testo_notifica_per_ogni_tipo_e_scelta` (H2-2): per ogni tipo, una voce con titolo «Titolo segreto» e dettaglio «Dettaglio segreto»: con `Fonte` → esattamente `("isola", t.nome())`, senza «segreto»; con `Completo` → `testo_notifica(&v)`; per un permesso vero (`claude::voce_permesso` col comando `rm -rf segreto`) il comando non c'è con nessuna delle due scelte.
  - `un_suono_ogni_dieci_secondi` (H2-4): `concedi(t)` vero; `t + 1 s`…`t + 9,9 s` falsi (10 chiamate nel primo secondo: un solo vero); `t + 10 s` vero; un rifiuto non sposta la finestra.
  - `fatti_in_pillola`: di serie veri per `agenti` e `focus`; `claude-finito` su `Coda`, `Windows` o `Niente` → falso per `agenti`; un modulo senza tipo (`musica`) → vero.
  - `ammessi_come_d25`: senza Non disturbare del Focus e con `focus_passa` → `Ammessi::del_focus()`; senza `focus_passa` e con `FonteNd::Altro` → vuoto; `FonteNd::Focus` con `claude-aspetta.focus = true` → contiene `ClaudeAspetta`, mai `Permesso`, e mai un tipo con «Niente».
- [ ] **Step 2: vederli fallire** — `cargo test -p assistente avvisi::test` → FAIL (modulo assente).
- [ ] **Step 3: implementare** `avvisi.rs` e `Ammessi` in `arbitro.rs`, con gli `allow` temporanei.
- [ ] **Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG («H2, Task 2») e commit** `feat(avvisi): tipi, regole ed esito come funzioni pure (H2, Task 2)`.

### Task 3: le regole nel ponte e nell'arbitro

**Files:**
- Modify: `crates/assistente/src/attenzione.rs` (`Accanto`, `Attese`), `src/arbitro.rs` (`scegli_con`, `e_nuova`, `larga_ora`, `prossimo_cambio`; i tre test di D9), `src/ponte.rs` (`metti_voce`, `metti_voce_tipo`, `scegli_pillola`, campi `regole_avvisi` e `nd_solo_focus`), `src/ponte/con_avvisi.rs` (nuovo: `regole_avvisi_ricalcola`, chiamata all'avvio e dal Task 5), `src/ponte/mod` o `ponte.rs` (`mod con_avvisi;`), `src/sistema/non_disturbare.rs` (`solo_focus`), `src/sistema/servizi.rs` (i quattro punti di D8)
- Test: `mod test` di `attenzione.rs`, `arbitro.rs`, `non_disturbare.rs`, `ponte/con_avvisi.rs`

**Interfaces:**
- Consumes: tutto il Task 2.
- Produces:
  ```rust
  // attenzione.rs
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub struct Accanto { pub tipo: Option<TipoAvviso>, pub larga: Option<Duration>, pub nascosta: bool }
  impl Accanto {
      pub fn di_oggi(v: &Voce) -> Accanto;   // tipo_di(v); larga = Some(ALLARGATA_PER) solo per l'attenzione; nascosta falso
      /// Dall'esito: larga = Per(d) → Some(d), altrimenti None (la voce di un fatto non si allarga: la pillola mostra il fatto);
      /// nascosta = !esito.coda.
      pub fn da_esito(tipo: Option<TipoAvviso>, e: &Esito, fatto: bool) -> Accanto;
  }
  impl Attese {
      pub fn metti(&mut self, v: Voce);                    // = metti_con(v, Accanto::di_oggi(&v)): comportamento di oggi
      pub fn metti_con(&mut self, v: Voce, a: Accanto);    // novità → `a`; aggiornamento → tiene l'Accanto di prima (D2)
      pub fn tipo(&self, id: &str) -> Option<TipoAvviso>;
      pub fn larga(&self, id: &str) -> Option<Duration>;
      // ordinate(): salta le nascoste (D3); voce(), contiene(), e_novita() le vedono; togli() toglie anche l'Accanto
  }
  // arbitro.rs
  pub fn scegli_con(&mut self, attese: &Attese, attivita: &[Attivita], fatti: &[Fatto], ordine: &[&'static str],
                    non_disturbare: bool, ammessi: &Ammessi, ora: Instant) -> Mostra;
  //   passo 1 invariato; passo 2: col Non disturbare solo le voci con ammessi.passa(attese.tipo(&v.id));
  //   passo 3: fatti con !nd || ammessi.passa_fatto(f.modulo); passo 4: attività con !nd || ammessi.attivita == Some(a.modulo);
  //   e_nuova: livello non bloccante, attese.larga(id) = Some(d), età < d, più RIALLARGA_DOPO per modulo.
  // non_disturbare.rs
  impl NonDisturbare { pub fn solo_focus(&self) -> bool; }   // focus && !manuale && !windows && !schermo_intero
  // ponte.rs
  pub fn metti_voce_tipo(&self, v: Voce, tipo: Option<TipoAvviso>, avvisa: bool);
  pub fn metti_voce(&self, v: Voce, avvisa: bool);         // = metti_voce_tipo(v, None, avvisa)
  pub fn non_disturbare_solo_focus(&self, solo: bool);     // salva e, se cambia, aggiorna_umore
  pub(crate) fn fonte_nd(&self) -> Option<FonteNd>;        // None se !non_disturbare; Focus se solo_focus; sennò Altro
  // con_avvisi.rs
  pub(crate) fn regole_avvisi_ricalcola(&self);            // Regole::da_config(&config.avvisi) in `regole_avvisi`
  ```
  **Codice che resta solo per i test.** `assistente` è un binario: una `pub fn` che resta usata solo dai test fa fallire clippy. Dopo questo task diventano `#[cfg(test)]`, con un commento «riferimento del comportamento di prima (H2): lo confronta `predefinite_come_oggi`», come `Arbitro::scegli`: `attenzione::toast`, `merita_notifica_di_sistema` e, se il compilatore lo dice, `Attese::metti`. `Accanto::di_oggi` resta usata da `metti`. Nel Task 4 lo stesso vale per `notifica_sistema` (sostituita da `notifica_sistema_con`); `notifiche::mostra` resta per `notifica_sistema` nei test o diventa `#[cfg(test)]` anch'essa. **Non si cancellano**: i test protetti e quello di parità li chiamano.

  `metti_voce_tipo`: `tipo = tipo.or_else(|| tipo_di(&v))`, `e = esito(tipo, v.livello, &regole, &Contesto { pannello_aperto, non_disturbare: self.fonte_nd(), suoni_possibili: cfg!(any(windows, test)) })`. Se è una novità, `accanto = Accanto::da_esito(tipo, &e, tipo.is_some_and(TipoAvviso::e_fatto))`, e con `avvisa && e.windows` parte `notifica_sistema(&v)`: il testo e il suono arrivano nel Task 4, qui cambia solo **se** parte il toast. Poi `attese.metti_con(v, accanto)`, `attese_cambiate()`, `servizi::voce_arrivata(livello)` solo se novità **e** non nascosta. `scegli_pillola`: `fatti.retain(|f| avvisi::fatto_in_pillola(&regole, f.modulo))` prima di tutto, poi `let ammessi = avvisi::ammessi(&regole, self.fonte_nd(), Self::focus_passa(&attivita, &fatti).is_some())`. `focus_passa` non cambia.

- [ ] **Step 1: test che falliscono**
  - `attenzione::test::nascosta_fuori_da_ordinate_ma_presente` (D3): `metti_con(v, Accanto { nascosta: true, .. })` → `ordinate()`, `piu_urgente()`, `livello_massimo` non la vedono; `voce(id)` e `contiene(id)` sì; `togli` la toglie.
  - `attenzione::test::aggiornamento_tiene_l_accanto` (D2): novità con `larga: Some(5 s)`, poi lo stesso id, stesso livello, con `Accanto { larga: None, nascosta: true, .. }` → restano 5 s e visibile; con il livello che sale vale il nuovo.
  - `attenzione::test::accanto_di_serie_uguale_a_oggi`: per le voci di `avvisi::test::tipo_di_dalle_voci_vere`, `Accanto::da_esito(tipo, &esito(.. Regole::default() ..), tipo.is_some_and(TipoAvviso::e_fatto)) == Accanto::di_oggi(&v)` (pannello chiuso, nessun Non disturbare). Le voci sono esposte da un aiutante `#[cfg(test)] pub(crate) fn voci_vere() -> Vec<Voce>` in `avvisi::test`.
  - `arbitro::test::larga_per_la_durata_dell_accanto` (D10): un'informazione con `larga: Some(5 s)` → `Mostra::Attenzione` a 4,9 s, riposo col puntino a 5 s; `prossimo_cambio` a 1 s = 4 s; un'attenzione con `larga: None` → mai larga, puntino.
  - `arbitro::test::senza_accanto_come_oggi`: `attese(vec![…])` con `metti` → stesse scelte di `attenzione_larga_20_s_poi_puntino` (valori scritti nel test).
  - `arbitro::test::ammessi_fanno_passare_il_tipo`: Non disturbare, attenzione `claude.<impronta>.aspetta` (tipo dall'accanto) → con `Ammessi { tipi: vec![ClaudeAspetta], .. }` è `Attenzione`, con `Ammessi::default()` è riposo col puntino; un fatto di `agenti` passa solo con `ClaudeFinito` fra i tipi.
  - I tre test di D9 convertiti (stesse asserzioni).
  - `non_disturbare::test::solo_focus_solo_col_focus`: focus → vero; focus + manuale, + Windows, + schermo intero → falso; nessuna fonte → falso.
  - `con_avvisi::test::predefinite_come_oggi_nel_ponte`: ponte di prova, pannello chiuso: un permesso vero, un'attenzione di casa (`casa.connessione`), una notifica di HA, un'informazione (`sistema.scorciatoia-x`), poi pannello aperto e un'altra attenzione → `CHIAMATE_PROVA` sale di 3 (come `toast()`), la pillola mostra il bloccante, poi l'attenzione per 20 s.
  - `permesso_con_regola_manomessa_resta_in_pillola` (H2-1): configurazione di prova con `"permesso": {"dove": "niente", "focus": false}` e `"suoni": true`, Non disturbare manuale acceso → un permesso vero: pillola `StatoPillolaUi::Bloccante`, voce nella Coda, toast partito.
  - `niente_nasconde_ma_tiene_lo_stato` (Review 2): `claude-collegamento-info` e `pc-batteria-scarica` su «Niente».
    - `ID_AGGIORNA`: non nella Coda, non nei conteggi, nessun puntino; la pagina Agenti dice «Claude Code da aggiornare».
    - Due letture di batteria al 9 % di fila: un solo `metti_voce`, perché la seconda vede `presente == Some(Attenzione)`, e nessun toast.
    - `casa.connessione` con «Niente» ricalcolata due volte: nessun toast.
  - `niente_sulle_cuffie_si_toglie_lo_stesso` (D3): `pc-cuffie` su «Niente», una voce `pc.bt.x` nascosta; la lettura dopo, con le cuffie cariche, la toglie (`ids_con_prefisso` la vede); il giorno dopo la voce nuova segue la regola di quel momento.
  - Passo di controllo (D3): `grep -n "ordinate()" crates/assistente/src` fuori dai test; ogni uso si annota nel rapporto come «mostra» (resta) o «stato» (passa a `ids_con_prefisso`, `voce` o `contiene`).
  - `regola_nuova_vale_dalla_voce_successiva` (Review 1): `claude-aspetta` di serie, arriva la voce di `s1` (larga); la regola passa a «Niente» e la stessa voce si aggiorna (titolo nuovo) → resta visibile, nessun toast in più; la voce di `s2` arriva nascosta.
  - `aspetta_passa_nel_focus_solo_se_la_regola_lo_dice` (Review 3): `non_disturbare_solo_focus(true)` + `non_disturbare(true)`; «Claude ti aspetta» di serie → riposo col puntino; con `focus: true` → la pillola la mostra larga.
  - `focus_e_manuale_insieme_passa_solo_il_bloccante` (Review 3): con `focus: true` ma `non_disturbare_solo_focus(false)` (manuale acceso) → riposo; un permesso → bloccante.
  - `claude_finito_fuori_dalla_pillola`: `claude-finito` su «Solo Coda» → lo `Stop` di `s1` non dà `Mostra::Fatto`, la voce «Claude ha finito» è nella Coda; su «Niente» non c'è nemmeno lì.
  - `tipo_esplicito_vince_sul_prefisso` (§3.5): `metti_voce_tipo(voce con id "claude.spesa", Some(AggiornamentoFallito), true)` → `attese.tipo("claude.spesa") == Some(AggiornamentoFallito)`, e l'esito è quello di `AggiornamentoFallito`.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare.** Nei servizi, ovunque oggi ci sono le due righe `s.ponte.non_disturbare_manuale(nd.manuale()); s.ponte.non_disturbare(nd.attivo());` se ne aggiunge una prima: `s.ponte.non_disturbare_solo_focus(nd.solo_focus());`. Si tolgono gli `allow` del Task 2 che ora servono.
- [ ] **Step 4: cancello verde.** Lo script dei permessi dà 0: `Arbitro::scegli`, `Attese::metti`, `metti_voce` e `voce_bloccante` sono intatti.
- [ ] **Step 5: CHANGELOG («H2, Task 3») e commit** `feat(avvisi): le regole per tipo decidono pillola, Coda e notifiche (H2, Task 3)`.

### Task 4: i suoni

**Files:**
- Create: `crates/assistente/src/sistema/suoni.rs`. In testa le due pagine lette il 25/12/2026 (D15) e quella di `LoadLibraryExW` con `LOAD_LIBRARY_SEARCH_SYSTEM32`, da leggere su learn.microsoft.com prima di scrivere e da citare con la data.
- Modify: `crates/assistente/Cargo.toml` (feature `Win32_Media_Audio` con un commento «Suono senza toast (H2, Task 4): solo le costanti SND_*»), `src/sistema/mod.rs` (`pub mod suoni;`), `src/sistema/notifiche.rs` (la coda porta `(String, String, bool)`, `mostra_con_suono`, D20), `src/attenzione.rs` (`notifica_sistema_con`), `src/ponte.rs` (`suonatore`, il suono in `metti_voce_tipo`), `src/ponte/con_avvisi.rs` (`avvisa_fatto`), `src/ponte/con_focus.rs` (i due punti di D11)
- Test: `mod test` di `notifiche.rs`, `suoni.rs`, `con_avvisi.rs`, `con_focus.rs`

**Interfaces:**
- Consumes: `Suonatore`, `esito`, `testo_notifica_con` (Task 2); `metti_voce_tipo`, `fonte_nd` (Task 3).
- Produces:
  ```rust
  // sistema/suoni.rs
  /// Il suono delle notifiche di Windows, senza toast (D15). Non blocca (SND_ASYNC); un errore resta nel log, senza dettagli.
  pub fn suona();
  #[cfg(test)] thread_local! { pub static SUONI_PROVA: Cell<usize> }   // nei test suona() conta soltanto
  // sistema/notifiche.rs
  pub fn mostra(titolo: &str, messaggio: &str);                          // invariata: = mostra_con_suono(.., false)
  pub fn mostra_con_suono(titolo: &str, messaggio: &str, suono: bool);   // Windows: suono → n.sound_name("Default")
  #[cfg(test)] thread_local! { pub static SUONI_TOAST_PROVA: Cell<usize> }   // CHIAMATE_PROVA conta come oggi
  // attenzione.rs
  pub fn notifica_sistema_con(v: &Voce, tipo: Option<TipoAvviso>, pieno: bool, suono: bool);
  // ponte
  suonatore: RefCell<Suonatore>,
  pub(crate) fn avvisa_fatto(&self, tipo: TipoAvviso, ora: Instant);   // esito del fatto: solo suono, con Suonatore
  ```
  In `metti_voce_tipo`, per una novità con `avvisa`: `let suono = e.suono && self.suonatore.borrow_mut().concedi(ora);`. Se `e.windows` → `notifica_sistema_con(&v, tipo, e.testo_pieno, suono)`; altrimenti, se `suono` → `suoni::suona()`. `avvisa_fatto` usa `esito(Some(tipo), tipo.livello(), …)` e, se `fatto_in_pillola` e `e.suono` e `concedi`, chiama `suoni::suona()`. In `suoni.rs` su Windows (fuori dai test) c'è un `OnceLock<Option<FnPlaySound>>` riempito al primo `suona()`:
  - `LoadLibraryExW(w!("winmm.dll"), 0, LOAD_LIBRARY_SEARCH_SYSTEM32)`;
  - `GetProcAddress(h, s!("PlaySoundW"))`;
  - chiamata con `SND_ALIAS | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM` e `hmod` nullo (la doc: «must be NULL unless SND_RESOURCE»).
  Un `FALSE` scrive solo «suono non riprodotto».

- [ ] **Step 1: test che falliscono**
  - `con_avvisi::test::suono_col_toast_o_da_solo`: `suoni` acceso.
    - `claude-aspetta` con suono → un toast (`CHIAMATE_PROVA` + 1), `SUONI_TOAST_PROVA` + 1, `SUONI_PROVA` invariato.
    - Dopo 10 s, `claude-errore` su «Solo pillola» con suono → `SUONI_PROVA` + 1, nessun toast.
  - `dieci_voci_in_un_secondo_un_suono` (H2-4): dieci attenzioni diverse con suono nello stesso secondo → toast 10, suoni in tutto (toast sonori + `SUONI_PROVA`) 1.
  - `nessun_suono_senza_le_due_scelte`: `suoni` spento o regola senza suono → 0 suoni; il toast parte muto.
  - `nessun_suono_a_pannello_aperto_o_in_non_disturbare`: pannello aperto → 0; Non disturbare manuale → 0 per un'attenzione, 1 per un permesso con suono; Non disturbare del solo Focus con `focus: true` → 1.
  - `con_focus::test::focus_finito_suona_se_la_regola_lo_dice`: corsa che finisce (con `focus_controlla_fine_alle` e con `focus_alla_sveglia`) → con `focus-finito.suono` e `suoni` accesi `SUONI_PROVA` + 1; di serie 0; con «Niente» nessun fatto in pillola e 0.
  - `notifiche::test::notifiche_senza_titoli_nei_log` (H2-7, D20): nel sorgente di `notifiche.rs` fino a `mod test`, nessun `eprintln!` contiene `titolo` o `messaggio` (aghi composti con `concat!`).
  - `suoni::test::winmm_solo_da_system32_al_primo_suono` (H2-6): nel sorgente, fuori dai test, `LOAD_LIBRARY_SEARCH_SYSTEM32` c'è, `link!` e `"winmm"` dentro un attributo `#[link` no; `suona` è l'unico punto che carica la DLL.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare.** In `con_focus.rs` `avvisa_fatto(FocusFinito, ora)` va subito dopo `if finita {` nei due punti di D11. Nessun altro.
- [ ] **Step 4: cancello verde.** In più, a mano: `cargo build --release -p assistente` in `target\agente`, nessun avvio dell'exe.
- [ ] **Step 5: CHANGELOG («H2, Task 4») e commit** `feat(avvisi): il suono, al più uno ogni 10 secondi (H2, Task 4)`.

### Task 5: Impostazioni › Avvisi

**Files:**
- Modify: `crates/assistente/ui/voci.slint` (`RigaAvvisoUi`), `ui/interfaccia.slint` (export), `ui/icone.slint` (`sezioni` con un nono elemento, `bell.svg`), `ui/impostazioni.slint` (`nomi-sezioni`, `ordine-sezioni`, `posto-sezione`, la sezione 8, la riga aperta e l'Esc), `src/finestra_impostazioni.rs` (`pub const SEZIONE_AVVISI: i32 = 8`), `src/avvisi.rs` (righe e riassunti), `src/ponte/con_avvisi.rs` (`collega_avvisi`, `riempi_avvisi`, `cambia_avviso`), `src/ponte.rs` (`collega_finestra` chiama `collega_avvisi`), `src/ponte/con_moduli.rs` (`scrivi_interruttori` riscrive anche le righe: un modulo spento toglie le sue), `src/test_ui.rs`
- Test: `mod test` di `avvisi.rs` e `con_avvisi.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: `Regole`, `scelte_dove`, `TipoAvviso::*` (Task 2); `regole_avvisi_ricalcola` (Task 3).
- Produces:
  ```rust
  // avvisi.rs
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct RigaAvviso { pub tipo: TipoAvviso, pub intestazione: Option<&'static str>, pub riassunto: String,
                          pub aperta: bool, pub con_durata: bool, pub con_suono: bool, pub con_focus: bool, pub con_testo: bool }
  pub fn righe(regole: &Regole, presente: impl Fn(TipoAvviso) -> bool, aperta: Option<TipoAvviso>, suoni_possibili: bool) -> Vec<RigaAvviso>;
  pub fn riassunto(t: TipoAvviso, r: &Regola, suoni_possibili: bool) -> String;
  pub const CAMPI: [&str; 5] = ["dove", "durata", "suono", "focus", "testo"];
  ```
  ```slint
  // ui/voci.slint
  export struct RigaAvvisoUi { id: string, intestazione: string, nome: string, riassunto: string, aperta: bool,
      scelte-dove: [string], dove: int, dove-fisso: bool, nota: string,
      con-durata: bool, durata: int, con-suono: bool, suono: bool, con-focus: bool, focus: bool,
      con-testo: bool, testo: int, nome-apri: string, nome-prova: string }
  // ui/impostazioni.slint, FinestraImpostazioni
  in property <[RigaAvvisoUi]> righe-avvisi;
  in-out property <bool> avvisi-windows: true;
  in-out property <bool> avvisi-suoni: false;
  in property <bool> suoni-disponibili: false;
  callback cambia-avvisi-windows(bool);
  callback cambia-avvisi-suoni(bool);
  callback apri-avviso(string);                 // "" chiude la riga aperta
  callback cambia-avviso(string, string, int);  // tipo, campo di CAMPI, indice (interruttori: 0/1)
  callback prova-avviso(string);                // collegato nel Task 6
  ```
  **Testi esatti.**
  - Testata: «Avvisi» con «Dove arriva ogni avviso, per quanto resta, se suona.».
  - Card: «Notifiche di Windows» con «Gli avvisi che lo prevedono compaiono anche fra le notifiche di Windows.»; «Suoni» (solo con `suoni-disponibili`, cioè `cfg!(windows)`) con «Un suono breve per gli avvisi che lo prevedono, al più uno ogni 10 secondi.».
  - Etichette dei gruppi da `gruppo()`.
  - Selettori: Dove con le parole di `Dove`; «Per quanto» con «5 s», «10 s», «20 s», «30 s»; interruttori «Suono» e «Anche durante il Focus»; «Testo nella notifica» con «Completo», «Solo la fonte».
  - Riassunto: la parola di «Dove»; più « · N s» se c'è la pillola e il tipo ha la durata; « · suono» se c'è il suono e il sistema lo regge; « · anche nel Focus» se `focus` e la riga c'è. Permesso: «Pillola, sempre · Windows» (spec §3.6: «Pillola, sempre»), più « · suono»; nella riga aperta «Dove» è il testo fisso «Pillola, sempre».
  - Nota del Permesso: «I permessi si vedono sempre: è una regola di sicurezza.».
  - Narrator: la riga «<nome>, <riassunto>»; il «›» è `nome-apri` = «Apri le regole di <nome>» / «Chiudi le regole di <nome>»; «Prova» è `nome-prova` = «Prova: <nome>».

  Righe presenti (`avvisi::righe(.., windows)`): `t.disponibile()`, `!t.solo_windows() || windows`, e il modulo c'è (`agenti`, `casa`, `pc` e `sistema` sempre; `focus` solo se acceso nel registro). `con_durata`: non per Permesso né per i fatti, e solo se «Dove» ha la pillola. `con_suono`: `suoni_possibili`. `con_focus`: non per Permesso né per FocusFinito. `con_testo`: «Dove» con Windows. `cambia_avviso` controlla tipo (`da_id`), campo (`CAMPI`) e indice (nelle scelte del tipo); se qualcosa non va, ignora e riscrive le righe come sono. Altrimenti `Regole::scrivi_in` + `aggiorna_config`, poi `regole_avvisi_ricalcola` e `riempi_avvisi`.

- [ ] **Step 1: test che falliscono**
  - `avvisi::test::righe_per_gruppo_e_presenza`: di serie, con `windows: true` e il Focus acceso, righe nell'ordine di `TUTTI` senza i sei di H3/H4/H5; `intestazione` solo sulla prima di ogni gruppo; col Focus spento niente «Focus finito» e niente gruppo FOCUS; con `windows: false` niente «Cuffie scariche» né «Scorciatoia occupata», ma «Focus finito» c'è (il Focus esiste ovunque).
  - `avvisi::test::riassunti_esatti`: «Pillola e Windows · 20 s» (claude-aspetta), «Solo pillola» (claude-finito), «Solo Windows» (casa-notifiche), «Solo Coda» (pc-cuffie), «Pillola, sempre · Windows» (permesso); con suono e Focus «Pillola e Windows · 10 s · suono · anche nel Focus»; senza `suoni_possibili` nessun « · suono».
  - `con_avvisi::test::cambia_avviso_salva_e_vale_subito`: `cambia_avviso("claude-aspetta", "dove", <indice di Windows>)` → configurazione `avvisi.regole["claude-aspetta"].dove == "windows"`, `regole_avvisi` aggiornate, la voce successiva non allarga la pillola.
  - `valori_fuori_elenco_dalla_ui_ignorati` (H2-3): tipo `"boh"`, campo `"colore"`, indice 9 o −1, «dove» del Permesso → configurazione identica, righe riscritte uguali.
  - `tipo_futuro_conservato_dopo_una_modifica` (Review 5): configurazione con `"tipo-del-2030": {…}` → una modifica a `claude-errore` lo lascia com'è sul disco.
  - `test_ui::sezione_avvisi_dopo_isola`: nella colonna delle sezioni «Isola», «Avvisi», «Focus»…; Narrator «scheda 2 di 9» su Avvisi; `apri_alla_sezione(SEZIONE_AVVISI)` la apre.
  - `test_ui::riga_si_apre_e_tab_ci_entra`: Invio su «›» di «Claude ti aspetta» → riga aperta, Tab passa per Dove, Per quanto, Suono, Anche durante il Focus, Testo nella notifica; aprendone un'altra la prima si chiude; Esc chiude la riga e la finestra resta.
  - `test_ui::permesso_dove_fisso_con_la_nota`: la riga aperta del Permesso non ha il selettore Dove né «Per quanto» né «Anche durante il Focus», e mostra la nota esatta.
  - `test_ui::interruttori_generali_degli_avvisi`: «Notifiche di Windows» spento → `avvisi.notificheWindows` falso; «Suoni» acceso → vero.
  - I test esistenti sull'ordine delle sezioni (cercare in `test_ui.rs` e `finestra_impostazioni.rs` `ordine-sezioni`, «scheda » e `set_sezione`) si aggiornano solo dove la sezione nuova sposta un posto o un conteggio; l'elenco va nel rapporto.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare.** La sezione sta in uno `Scorrevole` come Isola; ogni riga è una `CardRiga` con il pulsante «Prova» (`Bottone`, collegato nel Task 6) e il «›» (`BottoneIcona` con `chevron-right`/`chevron-down`); sotto, con `aperta`, ci sono `RigaScelta` e `Interruttore` con `con-tastiera`. `fuoco-preso` porta in vista come in Isola.
- [ ] **Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG («H2, Task 5») e commit** `feat(impostazioni): la sezione Avvisi, regole per tipo (H2, Task 5)`.

### Task 6: «Prova» per ogni tipo

**Files:**
- Modify: `crates/assistente/src/arbitro.rs` (`e_nuova`: `RIALLARGA_DOPO` non vale per le voci `prova.<id di un TipoAvviso>`, cioè `id.strip_prefix(PREFISSO_PROVA).and_then(TipoAvviso::da_id).is_some()`, D19; `prova.avviso` di `--prova-avviso` e le voci di prova dei test restano come oggi), `crates/assistente/src/attenzione.rs` (`voce_di_prova_tipo`), `src/ponte/con_avvisi.rs` (`prova_tipo`, la sveglia della prova, il fatto di prova), `src/ponte/con_claude.rs` (`attivita_e_fatti` aggiunge il fatto di prova), `src/ponte.rs` (`apertura_dalla_pillola`: un fatto `prova.` → `DallaPillola::Vista("coda")`), `ui/impostazioni.slint` (il `Bottone` «Prova» chiama `prova-avviso`), `src/test_ui.rs`
- Test: `mod test` di `attenzione.rs` e `con_avvisi.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: `metti_voce_tipo` (Task 3); `avvisa_fatto` (Task 4); il callback `prova-avviso` (Task 5).
- Produces:
  ```rust
  pub const PREFISSO_PROVA: &str = "prova.";
  /// La voce di prova di un tipo (D19, H2-5): fonte Prova, id `prova.<id del tipo>`, livello del tipo,
  /// destinazione "coda", solo «Archivia», mai dati di permesso.
  pub fn voce_di_prova_tipo(t: TipoAvviso, ora: Instant) -> Voce;
  // ponte
  pub(crate) fn prova_tipo(&self, t: TipoAvviso);   // sveglia singola di 2 s (sostituisce la precedente), poi metti_voce_tipo(.., Some(t), true)
  fatto_di_prova: RefCell<Option<(Fatto, Instant /*fine*/)>>,   // solo ClaudeFinito e FocusFinito, 30 s, poi via (sveglia singola)
  ```
  Testi: titolo «Prova · <nome>», dettaglio «Così arriva un avviso di questo tipo. Archivialo quando vuoi.»; il fatto di prova ha il nome «Prova · <nome>». Il suono del fatto di prova passa da `avvisa_fatto`. «Focus finito» non mette la voce.

- [ ] **Step 1: test che falliscono**
  - `attenzione::test::prova_di_ogni_tipo_senza_permesso_ne_consenti` (H2-5, test nuovo accanto a quelli di `voce_di_prova`, che restano identici): per ogni tipo tranne FocusFinito, la voce ha `fonte == Prova`, `permesso == None`, un solo pulsante (`PULSANTE_ARCHIVIA`) e nessun pulsante `delicato`, id `prova.<id>` (mai `claude.permesso.`), destinazione «coda» e il livello del tipo. Quella del Permesso è bloccante e il suo toast (`testo_notifica`) non dice «chiede un permesso».
  - `con_avvisi::test::prova_arriva_dopo_due_secondi_col_suo_esito`: `prova_tipo(ClaudeAspetta)` → niente a 1,9 s; a 2 s la voce c'è, la pillola è larga, un toast. Con «Solo Windows» la pillola non si allarga. Una seconda prova prima dei 2 s sostituisce la prima (una voce sola).
  - `due_prove_di_fila`: `prova_tipo(ClaudeAspetta)`, a 2 s larga e un toast; `prova_tipo(CasaIrraggiungibile)` subito dopo → a 4 s anche questa larga (il limite per modulo non vale per le prove) e un toast; `prova_tipo(ClaudeAspetta)` di nuovo con la prima ancora in attesa → la voce vecchia si toglie e la nuova fa di nuovo toast e pillola.
  - `prova_non_copre_un_permesso_vero` (Review 4): un permesso vero, poi `prova_tipo(Permesso)` → la pillola mostra il permesso vero (`Mostra::Bloccante` col suo id, `altri: 1`); «Archivia» della prova toglie solo la prova.
  - `prova_di_un_fatto_per_trenta_secondi`: `prova_tipo(FocusFinito)` → a 2 s `Mostra::Fatto { id: "prova.focus-finito", .. }`, a 32 s non c'è più, nessuna voce nella Coda. `prova_tipo(ClaudeFinito)` → voce nella Coda e fatto in pillola.
  - `test_ui::pulsante_prova`: Invio su «Prova» di «Casa irraggiungibile» → il callback `prova-avviso("casa-irraggiungibile")`; nome per Narrator «Prova: Casa irraggiungibile».
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare.**
- [ ] **Step 4: cancello verde.** Nessun `#[allow(dead_code)] // tolto in H2` deve restare (`grep -rn "tolto in H2" crates` → nulla).
- [ ] **Step 5: CHANGELOG («H2, Task 6») e commit** `feat(avvisi): «Prova» per ogni tipo (H2, Task 6)`.

### Task 7: chiusura di H2

- [ ] **Step 1: revisione finale su Opus** sul diff `BASE..HEAD`, contro la spec (§1.1, §1.2, §1.5, §1.7, §3) e questo piano, compresi il modello delle minacce (H2-1…H2-7: ogni riga ha il suo test), le decisioni D1–D20 e la Review Focus. Si fa **una sola ondata** di correzioni, in commit separati `fix(…): … (revisione finale H2)`; poi si ri-revisionano solo le correzioni. Lo script dei permessi deve dare 0 anche alla fine.
- [ ] **Step 2: misure a riposo** con `tools\misura.ps1`: 4 giri da 3 corse di 60 s, ordine che ruota, medie dal secondo 10, una cartella finta nuova per corsa, `-Argomenti '--umore','calm'`. Si confronta l'exe di **BASE** (ultimo commit di H1, oggi `68d8444`), costruito in `target\misura-<hash di BASE>`, con l'exe di H2 in una target sua. Varianti:
  - BASE con la configurazione finta di sempre (Claude collegato, tubo `-prova`, nessuna sessione);
  - H2 di serie (regole predefinite, Suoni spenti), stessa configurazione. **Soglia**: RAM ≤ +0,2 MB, CPU ≤ 0,05 %;
  - H2 con «Suoni» acceso e il suono su «Claude ti aspetta» (a riposo nessun suono: `winmm.dll` non deve comparire fra i moduli caricati del processo, **rispetto a BASE**: se l'exe di BASE la carica già per un'altra dipendenza, lo si annota e il controllo non vale. Si guarda con `Get-Process -Id <pid> | % Modules` sul **proprio** PID). Deve essere indistinguibile dalla variante precedente.

  Gli esiti vanno nel CHANGELOG («H2, chiusura: misure a riposo»).
- [ ] **Step 3: test finale.** Nuova sezione «H2 — Regole degli avvisi per tipo (codice fino a <hash>)» in `docs/superpowers/test-finale-isola.md`:
  - **Da provare** (spec §3.8, più D15–D19):
    - suono con la notifica e senza (Solo pillola); che `Notification.Default` con `SND_ALIAS` suoni davvero, altrimenti ripiego su `SystemAsterisk`;
    - volume a zero e muto: nessun suono;
    - il cursore «suoni di sistema» del mixer governa il suono senza toast;
    - dieci avvisi di fila: un suono solo;
    - Centro notifiche e schermata di blocco con «Solo la fonte» («isola» / «Claude ti aspetta»);
    - Focus con «Anche durante il Focus» su «Claude ti aspetta», e Focus più Non disturbare manuale (passa solo il permesso);
    - notifica soppressa dal Non disturbare di Windows (Windows la tiene nel Centro notifiche);
    - «Prova» di ogni tipo, compresi il Permesso (nessun «Consenti») e Focus finito (fatto per 30 s);
    - «Niente» su «Cuffie scariche» e su «Batteria quasi scarica» (nessun toast ripetuto);
    - tastiera ed Esc nella sezione Avvisi;
    - Narrator sulle righe, su «›» e su «Prova»;
    - nessuna `winmm.dll` caricata finché non suona nulla.
  - **Da sapere**: due prove (o due avvisi con suono) entro 10 s danno un suono solo (D16).
  - **Da decidere**: i punti della sezione «Da decidere al test finale» qui sotto.
  - **Decisioni prese a nome di Paolo**: D1–D20 di questo piano, con lo scostamento di D1 dalla lettera della spec §3.5 (il tipo esplicito sta accanto alla voce, non in `Voce`, per tenere intatti i test dei permessi); le scelte della spec §10 che riguardano H2 (5; C4); le decisioni del controllore durante i task.
- [ ] **Step 4: commit** `docs(h2): chiusura della fetta avvisi per tipo` (CHANGELOG + test finale). Niente prova dal vivo e niente push dell'esecutore.

## Da decidere al test finale

1. **Il Non disturbare di isola deve trattenere anche le notifiche di Windows?** Oggi no, e il piano lo lascia così (D7): con «Solo Claude ti disturba» la pillola resta quieta, ma una notifica di Home Assistant o una «Claude ti aspetta» arriva lo stesso fra le notifiche di Windows. Se sì, le trattiene `esito` per i tipi che non passano.
2. **«Claude ti aspetta» durante il Focus**: di serie resta ferma come oggi (spec §10.5), benché la modalità si chiami «Solo Claude ti disturba». La si accende di serie?
3. **Il suono senza notifica**: `Notification.Default` (lo stesso dei toast) se la chiave c'è e al test suona; altrimenti `SystemAsterisk`, l'alias documentato.
4. **«Cuffie scariche»**: l'interruttore in Isola («Avvisa quando le cuffie Bluetooth sono scariche») e la regola nella sezione Avvisi fanno quasi la stessa cosa. Si toglie l'interruttore e resta solo la regola («Niente» = mai)?
5. **Batteria in due tipi** (D4) invece di uno come nella tabella della spec: va bene, o un tipo solo con la regola dell'attenzione anche al 20 %?
6. **Permesso: la notifica di Windows si spegne solo con l'interruttore generale** (D12). Serve anche «Solo pillola» per i soli permessi?
