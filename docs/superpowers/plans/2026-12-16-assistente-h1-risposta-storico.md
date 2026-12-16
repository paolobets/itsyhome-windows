# H1 · Rispondere a Claude dall'isola + storico delle attività — piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** la configurazione che non perde i campi che non conosce (H1.a); poi Paolo risponde a una sessione di Claude Code ferma scrivendo nella pagina Agenti dell'isola (H1.1 tubo e aiutante, H1.2 casella); infine uno storico in chiaro dei lavori finiti, con vista per giorno, ricerca e tre numeri (H1.3).

**Architecture:** l'aiutante `isola-hook.exe` resta l'unico che parla con Claude Code. Per lo `Stop` apre una seconda attesa sul tubo verificato (al più 30 min, al più 4 insieme) e, se arriva un testo scritto da Paolo, lo scrive su stderr ed esce con 2: con `asyncRewake` Claude Code si sveglia e riceve il testo come promemoria di sistema. Isola non apre mai connessioni. Le decisioni sono funzioni pure (`evento`, `messaggio`, `installa`, `sessioni`, `storico`); il ponte tiene le attese per sessione e i lavori in corso. Slint disegna la casella (componente condiviso nuovo) e la vista Storico (secondo modo della pagina Agenti).

**Tech Stack:** Rust 2021 (1.94 in locale, 1.100 in CI), Slint `=1.18.1` (Skia software), `serde`/`serde_json` (`flatten`), `chrono` 0.4, `directories` 5 (già in `casa-core`), `windows-sys` 0.52 (tubo; per gli appunti si aggiungono le **feature** `Win32_System_DataExchange`, `Win32_System_Memory`, `Win32_System_Ole` ad `assistente`, nessun crate nuovo).

**Spec:** `docs/superpowers/specs/2026-12-16-assistente-punti-restanti-design.md` (§1 regole comuni, in particolare §1.5, §1.6, §1.7 e §1.8; §2 H1; §7 fette; §8–§10). Base del canale: spec M3 `2026-11-17-assistente-m3-claude-design.md` §10.

**Numerazione:** i task seguono le fette della spec: Task 1 = **H1.a**; Task 2–4 = **H1.1**; Task 5–6 = **H1.2**; Task 7–8 = **H1.3**; Task 9 = chiusura. CHANGELOG «H1, Task N», commit `(H1, Task N)`.

## Decisioni di Paolo (spec del 16/12, `.superpowers/brainstorm/2026-12-16-punti-restanti-decisioni.md`)

1. Alla sessione arriva **solo** testo scritto da Paolo nella casella, con Invio, al più 5000 caratteri, per il tubo protetto; attesa di 30 min poi la casella si chiude; risposta nel terminale → la casella sparisce. **Nessuna conferma** dopo Invio.
2. Storico **in chiaro** come TwoCode (progetto, esito, durata, file toccati, primi 240 caratteri della richiesta); la cifratura offerta è stata rifiutata.
3. **Un solo test dal vivo finale** (`docs/superpowers/test-finale-isola.md`); niente spike dal vivo di `asyncRewake` adesso (scelta C2, via (b)).
4. Push, tag e rilasci solo col suo ok; gli esecutori non fanno mai push.

## Decisioni del coordinatore (da confermare a Paolo nel test finale)

**H1.a — configurazione**
- **D1 · Tolleranza per campo ovunque.** Oggi un solo campo noto con un tipo sbagliato fuori da `focus` fa rileggere **tutta** `assistente.json` di serie, e il primo salvataggio cancella tutto (anche `extra`). Ogni campo di ogni struttura salvata si legge con `o_predefinito` (o `o_vero` per i campi veri di serie; `lista_tollerante` per gli elenchi di strutture, che scarta solo l'elemento illeggibile). Un file che non è JSON si rinomina `assistente.json.rotto` (sovrascrivendo un `.rotto` precedente) prima di ripartire di serie. *Costo*: un attributo per campo.
- **D2 · Chiavi dismesse scartate.** Con `flatten` le chiavi tolte nel tempo (`ultimoLayout`, `quadranti`, `massimiQuadranti` in radice; `porta` in `claude`) resterebbero per sempre: un elenco chiuso `CHIAVI_DISMESSE` le toglie da `extra` alla lettura. Il costruttore completa l'elenco con `git log -S` sui campi tolti da `config.rs` e lo scrive nel commento.
- **D3 · `Extra = serde_json::Map<String, Value>`.** `preserve_order` è acceso solo da `claude-hook`: l'ordine dei campi sconosciuti può cambiare, i test confrontano `Value`, mai testo.

**H1.1 — tubo, aiutante, voce `Stop`**
- **D4 · `asyncRewake` scritto insieme ad `async: true`.** La doc letta il 16/12 (code.claude.com/docs/en/hooks) dice: «If `true`, runs in the background and wakes Claude on exit code 2», «Claude Code still enforces `timeout` on a hook you run with `asyncRewake`», «The hook's stderr, or stdout if stderr is empty, is shown to Claude as a system reminder»; non dice se serve anche `async`. Con entrambe le chiavi il caso peggiore è un hook asincrono che non sveglia (rischio già accettato, §2.3); con `asyncRewake` da solo, se non fosse riconosciuto, lo `Stop` diventerebbe **sincrono** e bloccherebbe Claude fino a 30 min (anti-obiettivo). Voce di serie: `{"type":"command",…,"async":true,"asyncRewake":true,"timeout":1810}`. **Resta aperta fino al test finale**: `Piano.stop_async` (costante `STOP_CON_ASYNC = true` accanto a `FORMA_STOP`) permette di provare anche la voce senza `async`, con i suoi test, prima di togliere la casella.
- **D5 · Due forme della voce `Stop`.** `FormaStop { Exec, Shell }` in `Piano.forma_stop` (i test le provano entrambe); la costante `FORMA_STOP = Exec` è letta solo da chi costruisce il `Piano` (`collegamento.rs`). Shell = `"<percorso con / o corto 8.3> evento"` senza `args`; senza un percorso sicuro si scrive la forma exec. `genere()` riconosce **sempre** le due forme come nostre (altrimenti «Scollega» lascerebbe la shell e `unisci` la raddoppierebbe).
- **D6 · Il tetto delle attese sta nel gestore, come dice la spec §2.5** (pre-flight P9: la prima stesura lo metteva nel tubo; la spec vince). `tubo::ATTESE_MASSIME = 4` è la costante condivisa; `GestoreIsola` tiene sul lato delle connessioni (sotto un `Mutex`, quindi in modo sincrono dentro `attesa`, D8) la coda delle attese aperte `(id, Sender<RispostaUtente>)`: alla quinta manda `Annulla` alla più vecchia, `attesa_finita` toglie l'id. Il servitore non conta le attese: aspetta finché il canale risponde, cade o scade.
- **D6b · La durata dell'attesa la dà il gestore** (pre-flight P5): `AttesaRisposta { id, risposta, durata }`, e il servitore aspetta `durata.min(ATTESA_RISPOSTA)`. `ConfigTubo` **non cambia** (nessun suo letterale si tocca, compreso l'aiutante `config()` di `test_tubo` usato dai test dei permessi).
- **D6c · I dati nuovi viaggiano accanto all'evento, non dentro** (pre-flight P4): `EventoHook`, `Richiesta::Evento(RecordEvento)`, `Arrivo` e `Ponte::claude_evento(e, sequenza, ora)` restano come sono. `domanda`, `richiesta` e `file` stanno in `evento::DatiEvento` (`deny_unknown_fields`, `convalida(tipo)`, `Debug` a mano) e passano come `Richiesta::EventoConDati(RecordEvento, DatiEvento)`, mandata **solo** quando `DatiEvento` non è vuoto (altrimenti l'aiutante manda `Richiesta::Evento` come oggi). Il servitore li passa al gestore con due metodi a corpo di serie: `attesa(&self, a: &Arrivo, d: &DatiEvento)` e `evento_con_dati(&self, a: Arrivo, d: DatiEvento) { self.evento(a) }`.
- **D7 · Attesa lunga a passi di 250 ms** (`PASSO_ATTESA` dei permessi): il thread sente `fermato()`, `sys::chiuso(h)` e ciò che arriva sul canale (compreso l'`Annulla` del tetto, D6). Esiste **solo** mentre un'attesa è aperta (≤ 4 thread): non è un timer a riposo.
- **D8 · `Gestore::attesa` decide sul thread della connessione** (il `Ricevuto`/`Attendi` deve arrivare entro i 300 ms di `TEMPO_EVENTO`): `GestoreIsola` legge un `Arc<AtomicBool>` `rispondi_possibile`, che il ponte scrive. L'apertura dell'attesa arriva al thread dell'interfaccia **prima** dello `Stop` stesso (due `invoke_from_event_loop` in ordine).
- **D9 · Attesa solo con il collegamento `Aggiornato`.** `rispondi_possibile = config.claude.rispondi && collegamento_aggiornato(cx)`, dove `collegamento_aggiornato` è **positivo**: collegato, `settings.json` leggibile e `installa::stato(..) == Stato::Aggiornato` (pre-flight P11: `collegamento_da_aggiornare` dà `false` anche col file illeggibile, quindi `!da_aggiornare` aprirebbe attese senza voce `Stop` nuova). Ricalcolato all'avvio del tubo e dopo ogni collega/aggiorna/scollega. Con la voce `Stop` vecchia (`async`, 5 s) l'uscita 2 non sveglierebbe nessuno: niente casella.
- **D10 · Uscita dell'aiutante tipizzata, sopra `evento`** (pre-flight P1). `enum Uscita { Niente, Decisione(String), Risveglio(String) }` la restituisce la funzione **nuova** `esito(ingresso, destinazione) -> Uscita` (= `esito_con(…, ATTESA_RISPOSTA)`); `evento(ingresso, destinazione) -> Option<String>` **resta con la stessa firma** ed è la proiezione di `esito` sullo stdout (`Decisione(t)` → `Some(t)`, tutto il resto → `None`). Così i quattro test dei permessi dell'aiutante restano identici byte per byte. `principale` chiama `esito`, riceve anche lo stderr e restituisce il codice d'uscita; `isola-hook.exe` esce con quel codice (2 solo per `Risveglio`). Cambia anche `examples/aiutante_prova.rs`.
- **D11 · `Risposta` resta `Copy`; il testo ha un tipo suo** (pre-flight P2). `Risposta` guadagna solo `Attendi` (unità, ≤ 64 B, `in_byte(self)` invariato). Ciò che l'aiutante legge dopo `Attendi` è `messaggio::RispostaUtente { Annulla, Testo(String) }` (`Clone, PartialEq, Eq`, `Debug` a mano con la sola lunghezza), letto solo da `RispostaUtente::da_byte_risposta` (≤ `RISPOSTA_MASSIMA`, `Testo` solo se `testo_valido(t) == Some(t)`); è lo stesso tipo che il gestore manda sul canale (`tubo` lo riesporta: un tipo, non due). «`da_byte` non accetta mai `Testo`» diventa una proprietà del tipo. `Canale::ricevi` resta a 4 KB; `Canale::ricevi_risposta` legge fino a `RISPOSTA_MASSIMA`.
- **D12 · File toccati da `file_path` o `notebook_path`** per tutti e quattro gli strumenti (`Edit`, `Write`, `MultiEdit`, `NotebookEdit`): la doc del 16/12 non nomina i campi di `MultiEdit` e `NotebookEdit`.
- **D13 · Ordine degli eventi.** Come `Pendente.sequenza`: un evento annulla l'attesa della sua sessione solo se la sua `sequenza` è maggiore di quella dello `Stop` che l'ha aperta.

**H1.2 — casella**
- **D14 · `CasellaTesto`, componente condiviso nuovo** in `ui/componenti.slint` (multiriga, Invio → `invio`, Maiusc+Invio a capo, segnaposto, nota, errore): `CampoTesto` è a una riga con l'etichetta a sinistra. Nasce condiviso (H5 Riscrivi lo riusa).
- **D15 · Casella fissa nel pannello**, come `agenti-permesso` (un id dentro un `if` non si raggiunge da fuori): visibile solo con la riga della sua sessione scelta e senza permesso. Il testo resta nel `TextInput` durante la sospensione (§1.6); Rust lo legge **solo** all'Invio (callback `rispondi`) e lo svuota quando l'attesa si chiude.
- **D16 · Sospensione per un permesso** (§1.6): permesso della stessa sessione → la riga mostra il permesso, niente casella. Permesso di un'altra sessione con la casella mostrata → il pannello sceglie la riga del permesso (fuoco su «Nega», armamento di 600 ms, la strada di `chiedi_permesso`); risolto l'ultimo permesso, torna alla riga della casella col fuoco nella casella e il testo intatto.
- **D17 · Ripresa entro 60 s.** All'Invio una sveglia singola (`slint::Timer` a colpo unico); se la sessione non ha avuto eventi, `Sessioni::annulla_al_lavoro` la rimette com'era e la casella dice «Claude non ha ripreso: guarda nel terminale.».
- **D18 · Interruttori in `ConfigClaude`**: `rispondi` e `storico`, veri di serie (`o_vero`). «Rispondi dall'isola» spento → `rispondi_possibile` falso, **nessuna** scrittura di `settings.json`.
- **D19 · Pillola, Coda, Narrator.** `DallaPillola::Risposta(impronta)` con un «fatto» di una sessione con attesa aperta; `VistaPillola.rispondi` aggiunge «. Invio per rispondere» a `nome_parlato`; la voce «Claude ha finito» guadagna `PULSANTE_RISPONDI` («Rispondi», prima di «Apri il terminale») finché l'attesa è aperta.

**H1.3 — storico**
- **D20 · Cartella dei dati locali che segue la prova.** `avvio::cartella_locale(var)` (non `cartella_dati`: quel nome c'è già in `gestione.rs` con un altro senso, pre-flight P20): con `ITSYHOME_ASSISTENTE_DIR` la cartella di prova, altrimenti `casa_core::config::cartella_dati_locali()` (`ProjectDirs…data_local_dir()`). Senza, prove e misure scriverebbero nel `%LOCALAPPDATA%` vero.
- **D21 · Oscuramento senza `regex`** (nessun crate nuovo): riconoscitori scritti a mano per le sole forme note (Task 7, elenco chiuso con le lunghezze). Solo se la richiesta è arrivata tagliata (400 caratteri), un prefisso specifico (`sk-ant-`, `ghp_`…, `github_pat_`, `AKIA`, `xox?-`, `AIza`, `eyJ` seguito da un punto, `-----BEGIN`) che arriva **alla fine** si nasconde anche se è più corto della lunghezza minima (segreto tagliato a metà).
- **D22 · Scritture dello storico in fila.** Ogni scrittura su un thread di lavoro sotto un `static Mutex<()>`: leggi → aggiungi → scrivi atomico (temporaneo + rinomina). Due `Stop` insieme non perdono lavori. `formato` maggiore di 1 → il file non si legge, non si scrive e **non** si rinomina (vista: «Lo storico è di una versione più nuova di isola.»).
- **D23 · Vista Storico come modo della pagina Agenti.** `SintesiUi` guadagna `azione2-id`/`azione2-testo` («Storico» / «Sessioni»; vuoti nelle altre pagine). Le intestazioni dei giorni sono righe con `parola == "giorno"`, non sceglibili (la tastiera le salta, `id` vuoto); il campo Cerca è un `CampoTesto` in testa alla colonna; il filtro gira in Rust in memoria a ogni modifica, mai nei log.
- **D24 · «Copia richiesta» dietro il tratto `Appunti`** (spec §1.1), vero in `sistema/appunti.rs` (`OpenClipboard`/`SetClipboardData` `CF_UNICODETEXT`), finto nei test. Appunti normali: è un gesto di Paolo.
- **D25 · Casi di confine.** Uno `Stop` senza un `UserPromptSubmit` visto (isola avviata a metà) non registra nulla (durata ignota). Il giorno di un lavoro è il giorno locale di `fine`. Storico spento: i lavori in corso si buttano e il file resta com'è finché non si cancella. «Cancella lo storico» chiede conferma in linea, come «Scollega».

## Global Constraints

- Lingua: tutto in italiano (codice, commenti, testi, commit).
- **Commit**: ogni messaggio finisce con `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` e `Claude-Session: https://claude.ai/code/session_014N636e9JBCXCZnGtzFEZzt`.
- **Build**: solo da PowerShell, `$env:CARGO_BUILD_JOBS='4'` e `$env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'` (implementatori) o `target\revisore` (revisori). Suite in primo piano. Sorgenti solo con gli strumenti Edit/Write; **niente `cargo fmt`**.
- **Target condivisa fra commit diversi**: prima di costruire un commit diverso dall'ultimo nella stessa target, `cargo clean --release -p assistente -p casa-core -p claude-hook -p gestione-protocollo`, oppure una target a parte (`target\misura-<hash>`).
- **Prove solo con finti**, mai con le impostazioni vere di Paolo:
  - tubo con `nome_di_prova()`; nessun test lancia Claude Code né scrive `~/.claude/settings.json` (solo `tempfile` o un `CLAUDE_CONFIG_DIR` di prova);
  - storico e configurazione in cartelle temporanee; istanza di prova con `ITSYHOME_ASSISTENTE_DIR` in scratchpad;
  - appunti solo col finto; input sintetico solo `PostMessage`/UIA al **proprio** PID; processi fermati per PID dopo aver controllato il percorso, mai per nome.
- **Prima la documentazione**: `installa.rs` cita in testa la pagina degli hook letta (con la data) per `asyncRewake`, `async`, `timeout` e la forma exec; `sistema/appunti.rs` cita le pagine di learn.microsoft.com (`OpenClipboard`, `EmptyClipboard`, `SetClipboardData`, `GlobalAlloc`).
- **Permessi M3 intoccabili: nessun test dei permessi si cambia, nemmeno di un byte** (corpo della funzione uguale a `4583269`); gli aiutanti di test che usano tengono firma e comportamento (unica eccezione ammessa: `ServerGrezzo::nuovo` diventa una riga che delega a `con_messaggi`, stessa sequenza leggi → scrivi → aspetta la chiusura). Le estensioni sono **test nuovi** accanto, mai righe aggiunte ai vecchi. Per questo (pre-flight P1–P8): `aiutante::evento` tiene firma e tipo (D10), `Risposta` resta `Copy` (D11), `EventoHook`/`Richiesta::Evento`/`Arrivo`/`claude_evento`/`ConfigTubo` non cambiano forma (D6b, D6c), `ServerGrezzo::nuovo(nome, Option<Risposta>)` resta e si aggiunge un costruttore. Elenco chiuso (pre-flight, sezione «Test dei permessi»): in `claude-hook` i quattro di `aiutante.rs` (`senza_isola_esce_in_silenzio`, `server_falso_non_riceve_nulla`, `mai_decisioni_fuori_dal_permesso`, `stdin_illeggibile_o_troppo_grande`) con `ServerGrezzo`; `test_tubo::permesso_consenti_nega_scaduto_chiuso` con `Registro`, `config`, `evento`, `invia`; `tubo::test::debug_di_arrivo_senza_contenuto`; `messaggio::test::{decisione_json_unica_uscita, risposta_andata_e_ritorno, record_senza_campi_estranei, richiesta_riconvalidata}`; `evento::test::{solo_i_campi_necessari, tool_input_si_ignora_fuori_dal_permesso, riassunto_per_strumento}`; `installa::test::async_solo_dove_serve`; in `assistente` ogni `#[test]` col permesso/bloccante nel nome o nel soggetto (`arbitro`, `attenzione` con `aspetto_pillola` e `altri_bloccanti`, `claude` con `permesso`, `coda`, `con_claude` con `permesso`/`consenti`/`chiede`/`pannello_col_permesso`, `con_coda` con `permesso`/`permesso_vero`, `con_guardiano`, `con_moduli` con `chiedi_permesso`/`voce_bloccante`, `con_ricerca::indice_senza_permessi_ne_nascosti`, `ponte::voce_attesa_ui_col_permesso`, `pillola::permesso_col_testo_tagliato_nega_e_apri`, `pagina_agenti::riga_col_permesso`, `agenti::carta_col_permesso_come_la_pagina`, `guardiano::mai_col_permesso`, `sistema::bloccante_passa_lo_schermo_intero`, `ritirata::bloccante_esce_dalla_ritirata`, i `test_ui` del permesso fino a `invio_da_solo_non_consente`). **Controllo per task**: lo script del pre-flight confronta il corpo di ognuna con `4583269`; una differenza è un difetto bloccante. La funzione di produzione `riassunto()` di `evento.rs` e le regole di `claude_chiudi_permessi`/`claude_decidi` non si toccano.
- **Privacy dei log** (§1.5): nessun prompt, risposta, nome di file, percorso, cartella o testo cercato in `diagnosi.log`, `eprintln!` o in un `Debug` derivato. `DatiEvento`, `RispostaUtente`, `Lavoro`, `Lavori` (il lavoro in corso) e `Storico` hanno un `Debug` scritto a mano (tipi, booleani, conteggi), con un test `{:?}`/`{:#?}`. `EventoHook` tiene il `Debug` derivato (non porta nulla di nuovo, e `evento::test::solo_i_campi_necessari` lo legge: pre-flight P6); `AttesaAperta` non porta contenuti e non ne ha bisogno (P17). Lo storico è l'unico dato in chiaro, solo in `<dati locali>\storico-claude.json`.
- **Solo Windows** (§2.9): tubo e aiutante esistono solo lì. `storico.rs` e `ponte/con_storico.rs` sono `#[cfg(any(windows, test))]`, con le parti Win32 dentro `#[cfg(windows)]` (come `con_guardiano`); niente codice morto su Linux/macOS, clippy `-D warnings` verde sui tre sistemi.
- **Codice non ancora usato**: una voce creata in un task e usata in uno successivo ha `#[allow(dead_code)] // tolto in H1, Task N`, e il task che la usa ha un passo per toglierlo. Nessun `allow` resta a fine fetta.
- **Tastiera e Narrator** (ridisegno §5.9): pool fisso di bersagli (mai dentro `if`/`for`), nomi per Narrator composti in Rust, testo ≥ 12 px, bersagli ≥ 32 px, stato = colore + forma + parola. Colori solo da `ui/tema.slint`.
- **Leggerezza** (§1.2): nessun timer continuo; un thread per attesa aperta, solo mentre c'è; storico mai in memoria a riposo (letto all'apertura della vista e a ogni scrittura); casella disegnata solo a pagina aperta. Soglie a riposo: RAM privata ≤ partenza + 0,2 MB, CPU ≤ 0,05 %.
- Nessun crate nuovo. Ogni struttura salvata, anche nei file nuovi, ha `#[serde(flatten)] extra: Extra` (§1.7).
- Ogni task aggiorna `CHANGELOG.md` (Unreleased v3, «H1, Task N: …») nel proprio commit; `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` verdi.
- Prove dal vivo **non** durante la fetta: il Task 9 le scrive nella sezione «H1» del test finale.
- Ramo `v3-assistente`, BASE `4583269`; commit locali sì, niente `git stash`, niente push/tag/merge degli esecutori (il push per la sola CI lo fa il coordinatore a fine fetta).

## Modello delle minacce (OWASP ASVS L2 dove applicabile)

Beni: ciò che arriva a Claude Code a nome di Paolo, il terminale sempre usabile, i permessi (M3), le impostazioni salvate, il contenuto dello storico.

| # | Minaccia | Difesa | Test (task) |
|---|---|---|---|
| H1-1 | Un programma si finge isola e raccoglie richieste o risponde a Claude | verifica del server prima di ogni byte (M3 §10, invariata) | `stop_verso_server_falso_nessun_byte` (T3, nuovo accanto a `server_falso_non_riceve_nulla`, che resta identico) |
| H1-2 | Un programma si finge l'aiutante per far arrivare testo a Claude | a Claude scrive solo l'aiutante lanciato da Claude Code; isola non apre mai il tubo come cliente | `isola_non_apre_il_tubo_come_cliente` (T5) |
| H1-3 | Testo non scritto da Paolo diventa una risposta | `RispostaUtente::Testo` nasce solo in `claude_invia_risposta`, chiamata solo dal callback della casella | `unico_produttore_del_testo` (T5) |
| H1-4 | Risposta alla sessione sbagliata o a un'attesa vecchia | legata a `(impronta, id)`; una sola attesa per sessione | `risposta_a_sessione_o_id_sbagliati`, `nuovo_stop_annulla_il_precedente` (T5) |
| H1-5 | Caratteri nascosti o di direzione | `testo_pulito_a_capo` nei due capi; vuoto dopo la pulizia = non parte | `pulito_a_capo` (T2), `testo_vuoto_o_troppo_lungo` (T5), `risposte_nuove_andata_e_ritorno` (T2) |
| H1-6 | Le attese da 30 min tolgono posto ai permessi | `ATTESE_MASSIME = 4` nel gestore (D6) | `quinta_attesa_annulla_la_piu_vecchia` (T5), `quattro_attese_aperte_e_il_permesso_passa` (T3) |
| H1-7 | Claude Code bloccato per colpa di isola | `async` + `asyncRewake`; isola chiusa → uscita 0 in < 300 ms; 1800 s < 1810 s | `stop_senza_isola_esce_in_silenzio` (T3, nuovo accanto a `senza_isola_esce_in_silenzio`), `attesa_sotto_il_timeout_dell_hook` (T4) |
| H1-8 | Uscite che comandano Claude fuori dal previsto | stdout solo da `decisione_json`, stderr+2 solo da `testo_risveglio`, decisi solo in `principale` | `mai_uscite_fuori_dal_previsto` (T3: ogni evento × ogni risposta, come chiede la spec; `mai_decisioni_fuori_dal_permesso` resta identico, P3), `principale_unico_punto_delle_uscite` (T3) |
| H1-9 | Prompt o risposte nei log o nei `Debug` | `Debug` a mano | `debug_senza_contenuti` (T2, su `DatiEvento`), `debug_di_risposta_senza_testo` (T2), `debug_senza_testi` (T7), `ricerca_mai_nei_log` (T8) |
| H1-10 | Storico in chiaro letto da altri | scelta di Paolo; cartella locale non Roaming; 100 lavori, 240 caratteri; oscuramento; interruttore e «Cancella» | `oscura_le_forme_note`, `tetto_di_100_lavori_e_400_giorni` (T7), `cartella_locale_segue_la_prova`, `cancella_lo_storico` (T8) |
| H1-11 | File dello storico manomesso | tetto 1 MB, nessun panico, `.rotto` e ripartenza | `file_rotto_o_enorme` (T7), `file_rotto_rinominato` (T8) |
| H1-12 | `last_assistant_message` tenuto o inoltrato | visitatore che restituisce solo il booleano | `domanda_solo_booleano` (T2) |
| H1-13 | Una risposta che finge un promemoria di sistema | non è una minaccia: testo di Paolo, prefisso fisso | — (dichiarato) |
| H1-14 | Input sintetico di un altro programma nella casella | malware come Paolo, fuori portata (M3 §5) | — |
| H1-15 | Una versione vecchia butta le impostazioni nuove (ritorno di versione) | `extra` riscritto tale e quale, a ogni livello | `versione_futura_conserva_i_campi_sconosciuti`, `focus_conserva_i_campi_sconosciuti` (T1) |
| H1-16 | `assistente.json` con un campo storto o non JSON cancella tutto al salvataggio | tolleranza per campo (D1), `.rotto` | `campo_noto_storto_vale_il_default_e_tiene_il_resto`, `file_illeggibile_messo_da_parte` (T1) |
| H1-17 | Risposta partita verso un hook che non sveglia (voce `Stop` vecchia) | attesa solo col collegamento `Aggiornato` (D9) | `nessuna_attesa_col_collegamento_da_aggiornare` (T5) |

## Review Focus

1. **Collegamento non aggiornato** (voce `Stop` vecchia, o «Ho capito» sull'avviso di aggiornamento): nessuna casella, nessuna risposta che parte; la sezione Agenti continua a dire «Da aggiornare». → T5 `nessuna_attesa_col_collegamento_da_aggiornare`.
2. **Risposta in ritardo** (Paolo ha già risposto nel terminale, la sessione è ripartita, l'attesa è scaduta o l'aiutante è morto): nessun byte parte, la casella dice «Questa risposta non serve più: Claude è già ripartito.». → T5 `risposta_tardiva_non_parte`, T3 `aiutante_morto_chiude_l_attesa`.
3. **Permesso che arriva col testo già scritto nella casella**: il permesso si vede col fuoco su «Nega»; risolto, la casella torna col testo intatto e nessun Ctrl+Invio dato nel frattempo consente. → T6 `permesso_sospende_e_rende_la_casella`.
4. **Due sessioni che finiscono insieme** (o scritture dello storico che si accavallano): nessun lavoro perso, nessun file a metà. → T8 `due_lavori_insieme_nessuno_perso`.
5. **Uscita da isola o chiusura del tubo con attese aperte**: ogni aiutante esce 0 senza output, nessun thread resta, il nome del tubo si libera in tempo. → T3 `drop_chiude_le_attese`, T5 `uscita_di_isola_chiude_le_attese`.

## Mappa dei file

| File | Responsabilità | Task |
|---|---|---|
| `crates/casa-core/src/config.rs`, `src/types.rs` (`HaEnvironment`) | `Extra`, tolleranza per campo, chiavi dismesse, `.rotto`; `rispondi`/`storico`; `cartella_dati_locali` | 1, 5, 8 |
| `crates/gestione-protocollo/src/lib.rs` | `testo_pulito_a_capo` | 2 |
| `crates/assistente/src/avvio.rs` | `importa_se_serve` non reimporta la v2 dopo un `.rotto` (Task 1); `cartella_locale` (Task 8) | 1, 8 |
| `crates/claude-hook/src/evento.rs`, `messaggio.rs` | `DatiEvento` accanto all'evento, `Risposta::Attendi`, `RispostaUtente`, testo di risveglio | 2 |
| `crates/claude-hook/src/tubo.rs`, `tubo/test_tubo.rs`, `aiutante.rs`, `bin/isola-hook.rs`, `lib.rs`, `examples/aiutante_prova.rs` | attese di risposta, tetto, uscita tipizzata (nessun letterale di `ConfigTubo` cambia) | 3 |
| `crates/claude-hook/src/installa.rs`, `assistente/src/ponte/con_claude/collegamento.rs` | voce `Stop` nelle due forme | 4 |
| `crates/claude-hook/src/sessioni.rs`, `assistente/src/claude.rs`, `pillola.rs`, `ponte.rs`, `pannello.rs` (match di `DallaPillola`), `ponte/con_claude.rs`, `ponte/con_claude/collegamento.rs` | attese per sessione, invio, annulli, stato della casella, Coda, pillola | 5 |
| `crates/assistente/ui/{componenti,voci,pannello,interfaccia,impostazioni}.slint`, `ui/impianti/elenco_dettaglio.slint`, `src/moduli/pagina_agenti.rs`, `src/ponte.rs` (collega il callback `rispondi`, accanto a `on_azione_pagina`), `src/finestra_impostazioni.rs`, `src/impostazioni.rs` | casella, sospensione, riga «Rispondi» | 6 |
| `crates/assistente/src/storico.rs` (nuovo) | oscuramento, lavori, file, numeri, righe: puro | 7 |
| `crates/assistente/src/ponte/con_storico.rs` (nuovo), `src/sistema/appunti.rs` (nuovo), `src/avvio.rs`, `src/main.rs` + i file Slint e Impostazioni sopra | storico nel ponte, vista, Impostazioni | 8 |

---

### Task 1 (H1.a): campi sconosciuti conservati

**Files:**
- Modify: `crates/casa-core/src/config.rs` (`Config`, `ConfigClaude`, `ConfigModulo`, `Collegamento`, `LimiteVisto`, `ConfigFocus`, `ConfigModalita`, `ConfigCorsa`, `ConfigGuardiano`, `ConfigOggi`, `focus_tollerante`, `guardiano_tollerante`, `ConfigStore::leggi`, `importa_v2`, i `Default` scritti a mano di `Config` e `ConfigClaude`), `crates/casa-core/src/types.rs` (`HaEnvironment`, più `Default`), `crates/assistente/src/avvio.rs` (`importa_se_serve` non reimporta la v2 se c'è `assistente.json.rotto`: dopo la rinomina `assistente.json` manca e al riavvio la v2 riscriverebbe configurazione e token del portachiavi; pre-flight P13). **Campi con un valore di serie diverso da quello del tipo** non usano `o_predefinito` (darebbe 0): `soglia_limite` (80) ha la sua funzione (`o_soglia_limite`), i veri di serie `o_vero`; `LimiteVisto` ha i campi con `default` e deriva `Default` (pre-flight P12). `LimiteVisto` perde `Copy` (con `Extra` non può averlo): gli usi che lo copiano passano a `.clone()` o a un riferimento; `Eq` derivato su `ConfigModulo`, `Collegamento`, `ConfigOggi` regge (`serde_json::Map` è `Eq`), il costruttore lo verifica compilando.
- Modify: ogni letterale di queste strutture (`grep -rn "Collegamento {\|ConfigModulo {\|HaEnvironment {\|ConfigFocus {\|ConfigGuardiano {\|ConfigOggi {\|ConfigCorsa {\|ConfigModalita {\|LimiteVisto {\|ConfigClaude {\|Config {"`: circa 85 più quelli di `Config`, quasi tutti nei test di `assistente`) con `extra: Extra::new()`; i letterali che finiscono con `..Default::default()` non cambiano
- Test: `mod test` di `config.rs`

**Interfaces:**
- Produces:
  ```rust
  pub type Extra = serde_json::Map<String, Value>;
  // in ogni struttura salvata, ultimo campo:
  #[serde(flatten)] pub extra: Extra,
  // pubbliche: lo storico (Task 7) le riusa
  pub fn o_predefinito<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error>;
  pub fn o_vero<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error>;
  pub fn lista_tollerante<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error>;
  const CHIAVI_DISMESSE: &[&str];          // radice: ultimoLayout, quadranti, massimiQuadranti (+ D2)
  const CHIAVI_DISMESSE_CLAUDE: &[&str];   // porta (+ D2)
  impl ConfigStore { pub fn leggi(&self) -> Config; }   // invariata nella firma: D1 (.rotto) e D2 dentro
  ```
  `focus_tollerante` e `guardiano_tollerante` raccolgono in `extra` le chiavi che non conoscono, a ogni livello (`focus`, `guardiano`; `modalita[i]`, `corsa`, `oggi` hanno il loro `extra` via serde).

- [ ] **Step 1: test che falliscono** (`config::test`)
  - `versione_futura_conserva_i_campi_sconosciuti`: un JSON con una chiave in più (`"futuro": {"a": [1, "x"]}`) in radice, in `claude`, in `claude.ultimoCinqueOre`, in `moduli[0]`, `collegamenti[0]`, `environments[0]`, `focus`, `focus.guardiano`, `focus.oggi`, `focus.corsa`, `focus.modalita[0]` → `leggi`, `salva`, rilettura come `Value`: ogni chiave c'è, con lo stesso valore; i campi noti sono quelli di prima.
  - `campo_noto_storto_vale_il_default_e_tiene_il_resto`: `"volumeRotella": "boh"` → `true`; `"lanci": "x"` in un collegamento → 0 e il collegamento resta; `"claude": {"sogliaLimite": "x", "collegato": true}` → 80 e `collegato` vero; `"environments": 5` → vuoto ma `favorites` resta; `"moduli": [{"id": 3, "fissato": false}, {"id": "casa", "fissato": "x"}]` → due voci, la prima con `id` vuoto (il registro la scarta come oggi un id sconosciuto) e `fissato` falso, la seconda `casa` con `fissato` vero; `"collegamenti": [7, {…buono…}]` → resta il solo collegamento buono; le chiavi sconosciute del test sopra si conservano anche qui.
  - `chiavi_dismesse_non_tornano`: `ultimoLayout`, `quadranti`, `massimiQuadranti` in radice e `porta` in `claude` → assenti dopo `leggi` + `salva`.
  - `configurazione_nuova_senza_chiavi_in_piu`: `serde_json::to_value(Config::default())` ha esattamente le chiavi di prima (nessuna `extra`). L'elenco atteso è scritto nel test: il Task 5 ci aggiunge `rispondi` e `storico` sotto `claude` (passo esplicito del Task 5).
  - `file_illeggibile_messo_da_parte`: `assistente.json` = `"{ rotto"` (e, a parte, `"[1]"`: JSON ma non un oggetto) → `leggi` dà il default e `assistente.json.rotto` ha i byte di prima; il `salva` successivo non tocca `.rotto`.
  - `avvio::test::niente_import_dopo_un_file_rotto`: con `assistente.json.rotto` e senza `assistente.json`, `importa_se_serve` con un file v2 presente non importa e non tocca i segreti finti.
  - `focus_conserva_i_campi_sconosciuti`: chiavi sconosciute in `focus` e `focus.guardiano` con un campo noto storto accanto (`respiro: "x"`) → conservate e `respiro` 5.
- [ ] **Step 2: vederli fallire** — `cargo test -p casa-core config::test` → FAIL (campo `extra` assente).
- [ ] **Step 3: implementare** `Extra`, i tre aiutanti, `extra` in ogni struttura, D1 e D2 dentro `ConfigStore::leggi`; `importa_v2` e i letterali con `extra: Extra::new()`.
- [ ] **Step 4: suite e clippy verdi** (`cargo test --workspace`; i test esistenti del Focus e del guardiano restano verdi senza modifiche).
- [ ] **Step 5: CHANGELOG («H1, Task 1») e commit** `feat(config): i campi sconosciuti si conservano (H1, Task 1)`.

### Task 2 (H1.1): evento e messaggi del tubo

**Files:**
- Modify: `crates/gestione-protocollo/src/lib.rs`, `crates/claude-hook/src/evento.rs`, `crates/claude-hook/src/messaggio.rs`, `crates/claude-hook/src/tubo.rs` (il `match richiesta` del servitore accetta `EventoConDati` e per ora lo tratta come `Evento`), `crates/claude-hook/src/aiutante.rs` (solo il braccio `Risposta::Attendi` nel `match` esaustivo)
- **Nessun letterale di `EventoHook` cambia** (D6c, pre-flight P4): i 79 risultati di `grep -rn "EventoHook {"` restano come sono.
- Test: `mod test` dei tre file (solo test nuovi in `evento.rs` e `messaggio.rs`; quelli esistenti identici)

**Interfaces:**
- Produces:
  ```rust
  // gestione-protocollo
  /// Come `testo_pulito` ma tiene `\n` e `\t`: via `carattere_invisibile` e gli altri controlli
  /// C0/C1, `\r\n` e `\r` → `\n`, spazi ai lati tolti. Nessun taglio. Il filtro dei caratteri è
  /// una funzione privata condivisa con `testo_pulito` (che non cambia comportamento).
  pub fn testo_pulito_a_capo(testo: &str) -> String;
  // evento.rs — EventoHook, evento_da_json, riassunto() e convalida() NON cambiano (P4, P7)
  pub const MASSIMO_RICHIESTA: usize = 400;  pub const MASSIMO_FILE: usize = 80;
  #[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(deny_unknown_fields)]
  pub struct DatiEvento {
      #[serde(default)] pub domanda: bool,            // solo Stop: l'ultimo carattere non di spazio è «?» o «？»
      #[serde(default)] pub richiesta: Option<String>, // solo UserPromptSubmit: prompt ripulito con testo_pulito_a_capo POI tagliato a 400 (P16)
      #[serde(default)] pub file: Option<String> }     // solo PreToolUse di Edit/Write/MultiEdit/NotebookEdit: ultimo componente (D12)
  impl std::fmt::Debug for DatiEvento   // a mano: domanda, «richiesta: N caratteri», «file: sì/no»
  impl DatiEvento { pub fn vuoto(&self) -> bool; pub fn convalida(self, tipo: TipoEvento) -> Result<DatiEvento, ErroreEvento>; }
  pub fn evento_con_dati_da_json(corpo: &[u8]) -> Result<(EventoHook, DatiEvento), ErroreEvento>;  // evento_da_json = .0 di questa
  fn finisce_con_domanda<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error>;   // visitatore: nessuna String tenuta
  fn testo_tagliato<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error>; // pulito, poi al più MASSIMO_RICHIESTA caratteri
  fn file_di(strumento: &str, input: &RawValue) -> Option<String>;   // funzione NUOVA: `riassunto()` resta com'è (P7)
  // messaggio.rs
  pub const RISPOSTA_MASSIMA: usize = 24 * 1024;  pub const MASSIMO_TESTO: usize = 5000;
  pub const PREFISSO_RISVEGLIO: &str = "L'utente risponde dall'isola: ";
  pub enum Richiesta { Evento(RecordEvento), Barra(DatiBarra), EventoConDati(RecordEvento, DatiEvento) }   // la nuova solo se !dati.vuoto()
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]   // resta Copy (D11, P2)
  pub enum Risposta { Ricevuto, Consenti, Nega, Nessuna, Attendi }      // in_byte(self) e da_byte (≤ 64 B) invariati
  #[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub enum RispostaUtente { Annulla, Testo(String) }                    // Debug a mano: Testo → «Testo(N caratteri)»
  impl RispostaUtente {
      pub fn in_byte(&self) -> Vec<u8>;
      pub fn da_byte_risposta(b: &[u8]) -> Option<RispostaUtente>;   // ≤ RISPOSTA_MASSIMA; Testo solo se testo_valido(t) == Some(t)
  }
  pub fn testo_valido(t: &str) -> Option<String>;     // testo_pulito_a_capo, non vuoto, ≤ MASSIMO_TESTO caratteri
  pub fn testo_risveglio(t: &str) -> Option<String>;  // PREFISSO_RISVEGLIO + testo_valido(t)
  ```
  `DatiEvento::convalida`: `domanda` vero solo per `Stop`; `richiesta` solo per `UserPromptSubmit`, ≤ 400; `file` solo per `PreToolUse`, ≤ 80, senza `/` né `\`. `Richiesta::da_byte` riconvalida `EventoConDati` con `e.convalida()` e `d.convalida(e.tipo)`; `deny_unknown_fields` resta su tutte e due. Il modulo di `evento.rs` dice nell'intestazione che `prompt` e `last_assistant_message` ora si leggono, ma solo coi due visitatori.

- [ ] **Step 1: test che falliscono**
  - `gestione_protocollo::test::pulito_a_capo`: `"a\r\nb"` → `"a\nb"`; `"x\u{202E}y\u{200B}z"` → `"xyz"`; `"\u{7}a\tb"` → `"a\tb"`; `"  c  "` → `"c"`; `"\u{200B}\n "` → `""`.
  - `gestione_protocollo::test::pulito_resta_uguale`: `testo_pulito` dà gli stessi risultati di prima su `"a\r\nb"`, `"x\u{202E}y"`, `"  a   b "` (la funzione condivisa non lo cambia).
  - `evento::test::domanda_solo_booleano` (H1-12): `Stop` con `last_assistant_message` `"Vuoi che proceda?  \n"` → `dati.domanda` vero; `"…？"` → vero; `"Fatto."`, assente, numero → falso; né `{e:?}`, né `{d:?}`, né il record serializzato contengono «Vuoi».
  - `evento::test::richiesta_tagliata_a_400`: `UserPromptSubmit` con `prompt` di 1000 caratteri → 400; `prompt` con `"\u{200B}"` e `"\r\n"` in testa → pulito **prima** del taglio (400 caratteri visibili); lo stesso `prompt` su un `PreToolUse` → `None`.
  - `evento::test::solo_il_nome_del_file`: `Edit` con `file_path` `"C:\\Users\\segreto\\src\\lista.rs"` → `"lista.rs"`; `NotebookEdit` con `notebook_path`; `Write`; `MultiEdit`; `Bash` → `None`; un nome di 100 caratteri → 80; il record non contiene «segreto» né «Users».
  - `evento::test::dati_vuoti_senza_campi_nuovi`: un `PermissionRequest` e un `PreToolUse` di `Bash` danno `DatiEvento::default()` (l'aiutante manda `Richiesta::Evento` come oggi) e `evento_da_json` dà lo stesso `EventoHook` di `evento_con_dati_da_json(..).0`.
  - `evento::test::convalida_dei_campi_nuovi`: `domanda` vero su un `PreToolUse`, `richiesta` di 401, `richiesta` su uno `Stop`, `file` con `\`, `file` di 81, una chiave estranea in `DatiEvento` → `Err` (anche via `Richiesta::da_byte` di un `EventoConDati`).
  - `evento::test::debug_senza_contenuti` (H1-9): `{:?}` e `{:#?}` di un `DatiEvento` con richiesta e file pieni di «SEGRETO» non contengono «SEGRETO».
  - `messaggio::test::risposte_nuove_andata_e_ritorno`: `Attendi` con `Risposta::da_byte`; `RispostaUtente::Annulla` e `Testo("x")` con `da_byte_risposta`; i byte di `Testo("x")` → `Risposta::da_byte` `None`; 5000 × `'𝄞'` → `in_byte().len() ≤ RISPOSTA_MASSIMA` e riletto uguale; 5001 caratteri, `""`, `"a\u{202E}"` → `None`.
  - `messaggio::test::testo_risveglio_solo_dal_testo`: `testo_risveglio("ciao")` = `"L'utente risponde dall'isola: ciao"`; `"   "` → `None`; il risultato non contiene `hookSpecificOutput`, `decision`, `systemMessage`.
  - `messaggio::test::debug_di_risposta_senza_testo`: `{:?}` e `{:#?}` di `RispostaUtente::Testo("SEGRETO")` non contengono «SEGRETO».
  - **Restano identici** (test dei permessi): `solo_i_campi_necessari`, `tool_input_si_ignora_fuori_dal_permesso`, `riassunto_per_strumento`, `risposta_andata_e_ritorno`, `record_senza_campi_estranei`, `richiesta_riconvalidata`, `decisione_json_unica_uscita`.
- [ ] **Step 2: vederli fallire** — `cargo test -p claude-hook -p gestione-protocollo`.
- [ ] **Step 3: implementare**; il `match` su `Risposta` di `aiutante::evento` impara `Attendi` (→ nessuna decisione).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («H1, Task 2») e commit** `feat(claude-hook): domanda, richiesta, file e le risposte nuove sul tubo (H1, Task 2)`.

### Task 3 (H1.1): attese di risposta sul tubo e risveglio dall'aiutante

**Files:**
- Modify: `crates/claude-hook/src/tubo.rs`, `tubo/test_tubo.rs` (solo test nuovi, con un gestore di prova **nuovo** `ConAttese`: `Registro`, `Modo`, `config`, `evento`, `invia` servono al test dei permessi e non si toccano; attenzione al nome, `Modo::Attendi` esiste già e vuol dire «il permesso non decide mai»), `aiutante.rs`, `bin/isola-hook.rs`, `lib.rs` (esporta i tipi nuovi), `examples/aiutante_prova.rs`. **Nessun letterale di `ConfigTubo` cambia** (D6b; sono 6, non 10).

**Interfaces:**
- Consumes: `Risposta::Attendi`, `RispostaUtente`, `DatiEvento`, `Richiesta::EventoConDati`, `evento_con_dati_da_json`, `testo_risveglio`, `RISPOSTA_MASSIMA` (Task 2).
- Produces:
  ```rust
  // tubo.rs
  pub const ATTESA_RISPOSTA: Duration = Duration::from_secs(1800);
  pub const ATTESE_MASSIME: usize = 4;
  pub use crate::messaggio::RispostaUtente;   // un tipo solo per canale e tubo (D11)
  pub struct AttesaRisposta { pub id: u64, pub risposta: Receiver<RispostaUtente>, pub durata: Duration }  // D6b
  pub trait Gestore {   // + tre metodi con un corpo di serie: chi non li scrive non apre mai attese e non vede i dati
      fn attesa(&self, _a: &Arrivo, _d: &DatiEvento) -> Option<AttesaRisposta> { None }
      fn attesa_finita(&self, _id: u64) {}
      fn evento_con_dati(&self, a: Arrivo, _d: DatiEvento) { self.evento(a) }
  }
  impl Canale { pub fn ricevi_risposta(&self, tempo: Duration) -> Option<Vec<u8>>; }  // fino a RISPOSTA_MASSIMA
  // aiutante.rs (D10): `evento` NON cambia firma
  #[derive(Debug, PartialEq, Eq)] pub enum Uscita { Niente, Decisione(String), Risveglio(String) }
  pub fn principale(comando: Option<&str>, ingresso: impl Read, uscita: impl Write, errore: impl Write,
                    destinazione: Option<&Destinazione>) -> i32;   // 2 solo per Risveglio; chiama `esito`
  pub fn esito(ingresso: impl Read, destinazione: Option<&Destinazione>) -> Uscita;   // = esito_con(…, ATTESA_RISPOSTA)
  pub fn esito_con(ingresso: impl Read, destinazione: Option<&Destinazione>, attesa: Duration) -> Uscita;
  pub fn evento(ingresso: impl Read, destinazione: Option<&Destinazione>) -> Option<String>;  // invariata: Decisione(t) → Some(t), il resto → None
  ```
  Servitore, per un `Evento`/`EventoConDati` (i dati assenti valgono `DatiEvento::default()`): se è uno `Stop`, `gestore.attesa(&arrivo, &dati)`; `None` (o non `Stop`) → `Ricevuto`, poi `gestore.evento_con_dati(arrivo, dati)`; `Some(a)` → risponde `Attendi`, chiama `gestore.evento_con_dati(arrivo, dati)` e aspetta a passi di `PASSO_ATTESA` (D7) fino a `a.durata.min(ATTESA_RISPOSTA)`: `Testo` → scrive `RispostaUtente::Testo`; `Annulla`, annullo dal tetto, canale caduto o tempo scaduto → `RispostaUtente::Annulla`; aiutante sparito o fermo → niente. In ogni caso chiama `gestore.attesa_finita(id)`. Il ramo `PermissionRequest` (`attendi_permesso`) non cambia. Aiutante (`esito_con`): manda `Richiesta::Evento` se `DatiEvento::vuoto()`, altrimenti `EventoConDati`; per uno `Stop`, dopo `Attendi` legge **una** risposta con `ricevi_risposta(attesa)`; solo `RispostaUtente::Testo` → `Uscita::Risveglio(testo_risveglio(..)?)`; tutto il resto → `Niente`. Il ramo del permesso dà `Uscita::Decisione` dove oggi `evento` dà `Some`.

- [ ] **Step 1: test che falliscono**
  - `test_tubo::attesa_aperta_e_testo_consegnato`: il gestore `ConAttese` → il cliente manda uno `Stop`, riceve `Attendi`, il gestore manda `Testo("ciao")` → il cliente lo riceve con `ricevi_risposta`; `evento` e `attesa_finita(id)` chiamati una volta.
  - `test_tubo::senza_attesa_risponde_ricevuto`: un gestore che non scrive `attesa` → `Ricevuto` e l'evento arriva.
  - `test_tubo::quattro_attese_aperte_e_il_permesso_passa` (H1-6): con `ConAttese` e 4 `Stop` in attesa, un `PermissionRequest` riceve `Consenti` e `rifiutate() == 0`; il gestore che manda `Annulla` a un'attesa la chiude subito (`Annulla` all'aiutante, `attesa_finita`).
  - `test_tubo::attesa_scaduta_annulla`: `AttesaRisposta.durata` 1 s → `Annulla` e `attesa_finita`.
  - `test_tubo::dati_dell_evento_al_gestore`: un `EventoConDati` (Stop con `domanda`) → `attesa` riceve `domanda == true`; un `EventoConDati` storto (`richiesta` su uno `Stop`) → rifiutato come oggi un messaggio malformato.
  - `test_tubo::aiutante_morto_chiude_l_attesa`: il cliente chiude dopo `Attendi` → `attesa_finita` entro 1 s.
  - `test_tubo::drop_chiude_le_attese`: `Servitore` lasciato cadere con 2 attese aperte → il `drop` finisce entro 1 s, `attesa_finita` per entrambe, il nome si riprende (come `drop_ferma_e_libera_il_nome`).
  - `aiutante::test::stop_con_testo_risveglia`: `ServerGrezzo::con_messaggi` con `[Attendi, Testo("ciao")]` → `Uscita::Risveglio("L'utente risponde dall'isola: ciao")`; `[Attendi, Annulla]`, `[Attendi]` e chiusura, `[Ricevuto]` → `Niente`. `ServerGrezzo` guadagna `con_messaggi(nome, Vec<Vec<u8>>)`; `nuovo(nome, Option<Risposta>)` **tiene firma e comportamento** (una riga che chiama `con_messaggi` con zero o un messaggio, stessa sequenza leggi → scrivi → aspetta la chiusura).
  - `aiutante::test::mai_uscite_fuori_dal_previsto` (H1-8, è il «riscritto» della spec §2.7: test nuovo): i 7 tipi di evento × le risposte `Ricevuto`, `Consenti`, `Nega`, `Nessuna`, `Attendi` da solo, `RispostaUtente::Annulla`, `RispostaUtente::Testo("x")` come prima risposta, `Attendi`+`Testo("x")`, `Attendi`+`Annulla` → `Decisione` solo per (`PermissionRequest`, `Consenti`/`Nega`), `Risveglio` solo per (`Stop`, `Attendi`+`Testo`), `Niente` in tutti gli altri casi; e per ogni caso `evento(..)` (la funzione vecchia) è `Some` solo dove `esito` è `Decisione`.
  - `aiutante::test::principale_unico_punto_delle_uscite`: con un server finto e i tre esiti → `Risveglio`: stdout vuoto, stderr = testo, codice 2; `Decisione`: stdout = JSON, stderr vuoto, 0; `Niente`: entrambi vuoti, 0.
  - `aiutante::test::stop_senza_isola_esce_in_silenzio` (H1-7, nuovo): uno `Stop` senza destinazione e verso un tubo che non c'è → `Niente` in < 300 ms.
  - `aiutante::test::stop_verso_server_falso_nessun_byte` (H1-1, nuovo): uno `Stop` (anche con `domanda`, quindi `EventoConDati`) verso un server falso → `Niente` e il server non legge byte.
  - **Restano identici byte per byte**: `senza_isola_esce_in_silenzio`, `server_falso_non_riceve_nulla`, `mai_decisioni_fuori_dal_permesso`, `stdin_illeggibile_o_troppo_grande`, `test_tubo::permesso_consenti_nega_scaduto_chiuso` e gli altri del tubo.
- [ ] **Step 2: vederli fallire** — `cargo test -p claude-hook`.
- [ ] **Step 3: implementare.** `isola-hook.rs`: dopo `catch_unwind`, `std::process::exit(codice)` (un panico → 0, nessun output); il commento di testa dice che stderr si usa solo per il risveglio; `principale` fa `flush` di stdout e stderr prima di restituire il codice (`exit` non svuota i buffer). `config_tubo_da` non cambia.
- [ ] **Step 4: suite e clippy verdi sui tre sistemi** (fuori da Windows `ricevi_risposta` è uno stub che dà `None`).
- [ ] **Step 5: CHANGELOG («H1, Task 3») e commit** `feat(claude-hook): attese di risposta sul tubo e risveglio di Claude (H1, Task 3)`.

### Task 4 (H1.1): la voce `Stop` nelle due forme

**Files:**
- Modify: `crates/claude-hook/src/installa.rs` (intestazione con la doc del 16/12; `Piano`, `voce`, `genere`, `ASINCRONI`), `crates/assistente/src/ponte/con_claude/collegamento.rs` (`piano()` e i suoi due `Piano {` di prova)
- Test: `mod test` di `installa.rs` e di `collegamento.rs`

**Interfaces:**
- Consumes: `tubo::ATTESA_RISPOSTA` (Task 3).
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum FormaStop { Exec, Shell }
  pub const FORMA_STOP: FormaStop = FormaStop::Exec;   // la sceglie il test finale (D5); letta solo da collegamento.rs
  pub const STOP_CON_ASYNC: bool = true;               // D4, anch'essa decisa al test finale; letta solo da collegamento.rs
  pub const TIMEOUT_STOP: u32 = 1810;
  pub struct Piano { pub aiutante: PathBuf, pub comando_barra: Option<String>,
                     pub forma_stop: FormaStop, pub comando_stop_shell: Option<String>, pub stop_async: bool }
  pub fn comando_stop_shell(aiutante: &Path, corto: impl Fn(&Path) -> Option<PathBuf>) -> Option<String>;  // "<percorso> evento"
  ```
  Voce `Stop`: exec `{"type","command","args":["evento"],"async":true,"asyncRewake":true,"timeout":1810}`; shell `{"type","command":"<percorso> evento","async":true,"asyncRewake":true,"timeout":1810}`; `Shell` con `comando_stop_shell: None` → exec; `stop_async: false` → la stessa voce senza la chiave `async`. `ASINCRONI` perde `Stop` (ha la sua voce; con `stop_async: true` lo `Stop` scritto ha comunque `async: true`). I letterali di `Piano` (**11**: 8 in `installa.rs`, 3 in `collegamento.rs`, `grep -rnw "Piano {"`) prendono i tre campi nuovi; nessuno sta in un test dei permessi. `genere()` riconosce la forma shell come `Genere::Aiutante` (`command` = `<…isola-hook.exe> evento`, nessun `args`). `comando_barra` e `comando_stop_shell` condividono la funzione privata del percorso sicuro.

- [ ] **Step 1: leggere la documentazione** (code.claude.com/docs/en/hooks) e citarla in testa a `installa.rs` con la data: `asyncRewake`, `timeout` imposto, consegna di stderr, forma exec su Windows; D4 scritto nel commento.
- [ ] **Step 2: test che falliscono**
  - `voce_stop_exec`: con `FormaStop::Exec` lo `Stop` è esattamente la voce exec sopra; gli altri 6 eventi come oggi.
  - `voce_stop_shell`: con `Shell` e `comando_stop_shell: Some("C:/u/ISOLA-~1.EXE evento")` → la voce shell, senza `args`; con `Shell` e `None` → la voce exec.
  - `voce_stop_senza_async` (D4): con `stop_async: false`, in tutte e due le forme, lo `Stop` ha `asyncRewake` e `timeout` ma non `async`; un file scritto con `async` risulta `DaAggiornare` per questo piano.
  - `stato_con_le_due_forme`: file scritto con exec → `Aggiornato` col piano exec, `DaAggiornare` col piano shell, e viceversa; un file con lo `Stop` di oggi (`async`, 5 s) → `DaAggiornare`.
  - `anteprima_dice_la_voce_stop_nuova`: sul file di oggi `sostituite` nomina lo `Stop` vecchio e `testo` contiene `asyncRewake`.
  - `togli_toglie_entrambe_le_forme`: file con lo `Stop` in forma shell e gli altri in forma exec → `togli` dà l'originale; `unisci` due volte con la forma shell = una volta (nessun doppione).
  - `async_solo_dove_serve` **resta identico** (è un test dei permessi: `PermissionRequest` sincrono a 120 s) e passa così com'è, perché col piano di serie lo `Stop` ha ancora `async: true` (pre-flight P8). Le chiavi nuove le prova `asyncrewake_solo_sullo_stop` (nuovo): `asyncRewake` c'è solo nello `Stop`; `PreToolUse` e `PermissionRequest` non hanno né `async` né `asyncRewake`.
  - `attesa_sotto_il_timeout_dell_hook` (H1-7): il `timeout` **scritto** nella voce `Stop` di `unisci(json!({}), &piano())`, in entrambe le forme, è ≥ `ATTESA_RISPOSTA` + 5 s (lega la costante del tubo a ciò che finisce in `settings.json`, non due costanti fra loro).
  - `collegamento::test::piano_con_la_forma_scelta`: con un `Contesto` di prova il cui `corto` restituisce un percorso riconoscibile (`C:/PROVA~1/isola-hook.exe`), `piano().comando_stop_shell == Some("C:/PROVA~1/isola-hook.exe evento")` e `forma_stop`/`stop_async` valgono le costanti (il controllo del cablaggio vero è il percorso finto, non il confronto di una costante con sé stessa).
- [ ] **Step 3: vederli fallire, poi implementare.**
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («H1, Task 4») e commit** `feat(claude-hook): la voce Stop con asyncRewake, nelle due forme (H1, Task 4)`.

### Task 5 (H1.2): le attese nel ponte, la Coda e la pillola

**Files:**
- Modify: `crates/casa-core/src/config.rs` (`ConfigClaude.rispondi`, `.storico`, anche nel `Default` scritto a mano di `ConfigClaude`; l'elenco atteso di `configurazione_nuova_senza_chiavi_in_piu` del Task 1 guadagna le due chiavi), `crates/claude-hook/src/sessioni.rs` (`annulla_al_lavoro`), `crates/assistente/src/claude.rs` (`PULSANTE_RISPONDI`, `voce_sessione_con`; `voce_sessione(s, ora)` **resta** e chiama `voce_sessione_con(s, ora, false)`: 17 chiamanti invariati), `src/ponte/con_claude.rs` (`GestoreIsola`, attese, invio, annulli, stato della casella, `azione`; `claude_evento(e, sequenza, ora)` **tiene la firma**: lo chiama anche il test dei permessi `la_chiusura_vale_solo_per_i_permessi_arrivati_prima`), `src/ponte/con_claude/collegamento.rs` (`collegamento_aggiornato` positivo e `rispondi_possibile`, D9), `src/pillola.rs` (`VistaPillola.rispondi`, `nome_parlato`), `src/ponte.rs` (`DallaPillola::Risposta`, `apertura_dalla_pillola`, il pannello che si apre sulla casella), `src/pannello.rs` (il `match` esaustivo su `DallaPillola`, riga 750). `GestoreIsola::new(diagnosi, generazione)` **tiene la firma** (la usa `i_rifiuti_dell_ascoltatore_arrivano_alla_diagnosi`); il flag arriva con `.con_rispondi(Arc<AtomicBool>)`.
- Test: `mod test` di `con_claude.rs`, `claude.rs`, `sessioni.rs`, `pillola.rs`, `config.rs`

**Interfaces:**
- Consumes: `Gestore::attesa(&Arrivo, &DatiEvento)`/`attesa_finita`/`evento_con_dati`, `AttesaRisposta { durata }`, `ATTESA_RISPOSTA` (Task 3); `RispostaUtente`, `DatiEvento`, `testo_valido`, `MASSIMO_TESTO` (Task 2).
- Produces:
  ```rust
  // sessioni.rs
  pub fn annulla_al_lavoro(&mut self, id: &str, dal: Instant, prima: Stato) -> Vec<Cambio>;  // solo se Lavora e ultimo == dal
  // claude.rs
  pub const PULSANTE_RISPONDI: &str = "claude.rispondi";
  pub fn voce_sessione_con(s: &Sessione, ora: Instant, risposta: bool) -> Option<Voce>;  // Fatto + risposta → [Rispondi, Apri il terminale]
  // ponte/con_claude.rs
  pub(super) struct AttesaAperta { pub id: u64, tx: Sender<RispostaUtente>, pub sequenza: u64, pub domanda: bool,
                                   pub fino: chrono::DateTime<chrono::Local> }      // nessun contenuto: Debug derivato basta (P17)
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum EsitoRisposta { Inviata, Vuota, TroppoLunga, NonServePiu }
  /// Ciò che la casella di una sessione mostra (P14): vive con l'attesa aperta e, dopo l'Invio,
  /// fino al primo evento della sessione o al controllo dei 60 s; così «Inviata. Claude riparte.»,
  /// «Questa risposta non serve più…» e «Claude non ha ripreso…» hanno uno stato da cui nascere.
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub(crate) struct StatoCasella { pub id: Option<u64> /* None = attesa già chiusa */, pub domanda: bool,
                                   pub fino: String /* «15:42» */, pub esito: Option<EsitoRisposta>, pub non_ripreso: bool }
  impl Ponte {
      pub(super) fn claude_apri_attesa(&self, sessione: String, id: u64, tx: Sender<RispostaUtente>, sequenza: u64, domanda: bool);
      pub(super) fn claude_attesa_finita(&self, id: u64);
      pub(crate) fn claude_invia_risposta(&self, impronta: &str, id: u64, testo: &str, ora: Instant) -> EsitoRisposta;
      pub(super) fn claude_controlla_ripresa(&self, ora: Instant);   // la sveglia dei 60 s (D17)
      pub(crate) fn claude_casella_di(&self, impronta: &str) -> Option<StatoCasella>;   // al posto di claude_attesa_di
  }
  // GestoreIsola: + rispondi_possibile: Arc<AtomicBool> (D8, D9); `attesa(&a, &dati)`: per uno Stop con il flag acceso crea il
  // canale, manda claude_apri_attesa(…, dati.domanda) e restituisce Some(AttesaRisposta { durata: ATTESA_RISPOSTA, .. });
  // altrimenti None. `evento_con_dati(a, dati)` consegna l'evento come oggi (claude_evento) e tiene `dati` per lo storico
  // (Task 8); `evento(a)` resta il caso senza dati.
  // pillola.rs: VistaPillola { /* …, */ pub rispondi: bool }   // ponte.rs: DallaPillola::Risposta(String)
  ```
  Annulli (`Annulla` sul canale e attesa tolta): nuovo `claude_apri_attesa` della stessa sessione; `UserPromptSubmit`, `PreToolUse`, `StopFailure`, `SessionEnd` con `sequenza` maggiore (D13); `claude_ferma_tubo` (tutte). `claude_invia_risposta`: attesa di `(impronta, id)` assente → `NonServePiu`; `testo_valido` → `Vuota`/`TroppoLunga` (oltre 5000 dopo la pulizia); altrimenti manda `Testo` (se `send` fallisce, come in `claude_decidi`: `NonServePiu`), toglie l'attesa, `segna_al_lavoro`, arma la sveglia dei 60 s → `Inviata`. Le voci create qui e usate solo dalla UI del Task 6 portano `#[allow(dead_code)] // tolto in H1, Task 6`.

- [ ] **Step 1: test che falliscono**
  - `config::test::rispondi_e_storico_di_serie`: assenti → veri; `"rispondi": "x"` → vero.
  - `sessioni::test::annulla_al_lavoro_solo_senza_eventi`: `segna_al_lavoro` a `t`, `annulla_al_lavoro(id, t, Fatto)` → `Fatto`; con un evento a `t + 1 s` in mezzo → nessun cambio.
  - `con_claude::test::attesa_aperta_e_risposta_inviata`: gestore di prova col flag acceso, `Stop` di `s1` → `claude_casella_di` dà l'id; `claude_invia_risposta(impronta, id, "ciao")` → `Inviata`, il `Receiver` riceve `Testo("ciao")`, la sessione lavora, l'attesa non c'è più e `claude_casella_di` dice `id: None, esito: Some(Inviata)`.
  - `con_claude::test::flag_solo_col_collegamento_aggiornato` (D9, P11): `settings.json` di prova illeggibile → `rispondi_possibile` falso (con `!collegamento_da_aggiornare` sarebbe stato vero).
  - `nessuna_attesa_con_l_interruttore_spento` e `nessuna_attesa_col_collegamento_da_aggiornare` (H1-17): `attesa` → `None`, lo `Stop` arriva lo stesso (stato *fatto*).
  - `annullata_da_terminale_e_da_eventi`: dopo lo `Stop` (sequenza 10), `UserPromptSubmit`/`PreToolUse`/`StopFailure`/`SessionEnd` con sequenza 11 → `Annulla`; con sequenza 9 → nulla.
  - `quinta_attesa_annulla_la_piu_vecchia` (H1-6, D6): `GestoreIsola::attesa` per 5 sessioni diverse → il primo `Receiver` riceve `Annulla` subito (sul thread della chiamata, prima del ciclo eventi), gli altri 4 nulla; `attesa_finita` del primo libera il posto.
  - `nuovo_stop_annulla_il_precedente` (H1-4): secondo `Stop` di `s1` → il primo canale riceve `Annulla`, resta una sola attesa.
  - `risposta_a_sessione_o_id_sbagliati` (H1-4): attese su `s1` e `s2`; impronta di `s2` con l'id di `s1` → `NonServePiu` e nessun canale riceve nulla; un id già chiuso → `NonServePiu`.
  - `risposta_tardiva_non_parte` (Review 2): `UserPromptSubmit` dal terminale, poi `claude_invia_risposta` → `NonServePiu`.
  - `testo_vuoto_o_troppo_lungo` (H1-5): `"  \u{200B} "` → `Vuota`; 5001 caratteri → `TroppoLunga`; nulla parte; `"a\r\nb\u{202E}"` → parte `Testo("a\nb")`.
  - `sessione_non_riparte_entro_60_s`: `Inviata` a `t`, nessun evento, `claude_controlla_ripresa(t + 61 s)` → *fatto* di nuovo e `claude_casella_di(..).non_ripreso == true` (la frase la scrive il Task 6); con un `PreToolUse` prima → resta *lavora* e lo stato della casella sparisce.
  - `unico_produttore_del_testo` (H1-3): un test del sorgente (come `sorgente_senza_scritture`) legge `crates/assistente/src/**/*.rs` **fino al primo `mod test`** di ogni file, **saltando** i file che esistono solo nei test (`test_ui.rs`, che non ha `mod test`) e gli elementi marcati `#[cfg(test)]` sopra `mod test` (P19), e trova `RispostaUtente::Testo(` (ago composto con `concat!`) una volta sola, dentro `claude_invia_risposta`; e le chiamate `claude_invia_risposta(` **esclusa la definizione** `fn claude_invia_risposta(` in un solo punto, il callback `rispondi` della casella (Task 6; fino ad allora il conteggio atteso è 0 e il Task 6 lo porta a 1).
  - `isola_non_apre_il_tubo_come_cliente` (H1-2): nello stesso sorgente (fuori dai test) nessuno degli aghi esatti `tubo::collega`, `Destinazione::`, `Destinazione {`, `use claude_hook::tubo::{Canale`, `Canale::`.
  - `rispondi_nella_coda`: con l'attesa la voce «Claude ha finito» ha `[Rispondi, Apri il terminale]`, senza solo il terminale; `azione(PULSANTE_RISPONDI)` apre il pannello come `DallaPillola::Risposta`.
  - `clic_sulla_pillola_apre_la_casella`: `Mostra::Fatto` di una sessione con attesa → `DallaPillola::Risposta(impronta)`; senza → `Vista("agenti")` come oggi (`clic_sulla_pillola_apre_il_modulo_mostrato` invariato).
  - `pillola::test::nome_parlato_con_risposta`: «Claude ha finito, my-shop. Invio per rispondere.»; senza `rispondi` la frase di oggi.
  - (tolto `debug_dell_attesa_senza_testo`: `AttesaAperta` non porta testo e il `Debug` di `RispostaUtente` lo prova già il Task 2, P17)
  - `uscita_di_isola_chiude_le_attese` (Review 5): `claude_ferma_tubo` → ogni canale riceve `Annulla` o cade; nessuna attesa resta.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare.** `claude_attesa_finita` toglie l'attesa solo se l'id coincide (un `Stop` nuovo può averla già sostituita).
- [ ] **Step 4: suite e clippy verdi** (nessun test dei permessi toccato: lo script del pre-flight lo controlla).
- [ ] **Step 5: CHANGELOG («H1, Task 5») e commit** `feat(agenti): le attese di risposta nel ponte, nella Coda e nella pillola (H1, Task 5)`.

### Task 6 (H1.2): la casella nella pagina Agenti e Impostazioni › Agenti

**Files:**
- Modify: `crates/assistente/ui/componenti.slint` (`CasellaTesto`), `ui/voci.slint` (`RispostaUi`), `ui/impianti/elenco_dettaglio.slint` (posto della casella), `ui/pannello.slint` (casella fissa, tasti, callback), `ui/interfaccia.slint` (esporta), `ui/impostazioni.slint` (riga «Rispondi a Claude dall'isola»), `src/moduli/pagina_agenti.rs` (`risposta`), `src/ponte.rs` (collega `on_rispondi` del pannello, accanto a `on_azione_pagina`; P15), `src/ponte/con_claude.rs` (scrittura di `agenti-risposta`, sospensione D16; via gli `allow` del Task 5), `src/finestra_impostazioni.rs`, `src/impostazioni.rs`
- Test: `mod test` di `pagina_agenti.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: `claude_invia_risposta`, `claude_casella_di`, `StatoCasella`, `EsitoRisposta` (Task 5).
- Produces:
  ```rust
  // ui/voci.slint
  //   export struct RispostaUi { presente: bool, impronta: string, id: string, segnaposto: string, nome: string,
  //                              descrizione: string, fino: string, nota: string, inviata: bool }
  // ui/componenti.slint (D14)
  //   export component CasellaTesto { in property <string> suggerimento, nome-accessibile, descrizione, errore;
  //     in-out property <string> testo; callback invio(); public function prendi(); }   // Invio → invio(), Maiusc+Invio → a capo
  // ui/pannello.slint (D15)
  //   in property <RispostaUi> agenti-risposta; in-out property <string> risposta-testo;
  //   callback rispondi(string /*impronta*/, string /*id*/, string /*testo*/);
  // moduli/pagina_agenti.rs
  pub fn risposta(c: &StatoCasella, impronta: &str, nome: &str) -> RispostaUi;   // tutto da StatoCasella (Task 5, P14)
  ```
  Testi esatti (spec §2.4): segnaposto «Rispondi a Claude…» o «Claude ti ha chiesto qualcosa: rispondi qui…»; sotto «Invio invia · Maiusc+Invio va a capo» e «Puoi rispondere fino alle 15:42» (testo fisso, nessun conto alla rovescia); dopo l'invio «Inviata. Claude riparte.»; `NonServePiu` → «Questa risposta non serve più: Claude è già ripartito.». Narrator: nome «Rispondi a Claude, my-shop», descrizione «Invio invia, Maiusc+Invio va a capo, fino alle 15:42». **Contatore ed errore li calcola Slint** dal `character-count` di `risposta-testo` (così il testo non va a Rust a ogni tasto, D15): contatore solo da 4500 («4.812 / 5.000», separatore delle migliaia col punto), oltre 5000 l'errore «Troppo lungo: al massimo 5.000 caratteri.» e Invio non chiama `rispondi`; l'invio vero lo decide comunque Rust (`claude_invia_risposta`). Il callback converte `id` con `parse::<u64>()`: un id illeggibile vale `NonServePiu`. Impostazioni › Agenti: «Rispondi a Claude dall'isola» + «Dopo che Claude si ferma puoi scrivergli dalla pillola per 30 minuti.», solo su Windows; il cambio salva `claude.rispondi` e ricalcola `rispondi_possibile`.

- [ ] **Step 1: test che falliscono**
  - `pagina_agenti::test::testi_della_casella`: i testi sopra per `domanda` vero/falso, `fino` «15:42», ogni esito e `non_ripreso` («Claude non ha ripreso: guarda nel terminale.»).
  - `test_ui::casella_invio_e_a_capo`: Invio → `rispondi(impronta, id, testo)`; Maiusc+Invio → a capo, nessun callback.
  - `test_ui::contatore_e_troppo_lungo`: 4499 caratteri → nessun contatore; 4812 → «4.812 / 5.000»; 5001 → errore visibile e Invio non chiama `rispondi`.
  - `test_ui::casella_solo_senza_permesso`: riga con un permesso → il permesso nel dettaglio, la casella non si vede.
  - `test_ui::permesso_sospende_e_rende_la_casella` (§1.6, D16, Review 3): testo «bozza» nella casella; arriva un permesso di un'altra sessione → riga del permesso scelta, fuoco su «Nega», casella nascosta, un Ctrl+Invio nei primi 600 ms non consente; permesso risolto → di nuovo la riga della casella, `risposta-testo == "bozza"`, fuoco nella casella.
  - `test_ui::tab_nella_casella`: Tab dalla riga → casella → «Terminale ↗»; ruolo e nome per Narrator della casella.
  - `test_ui::riga_rispondi_in_agenti`: interruttore acceso di serie col testo esatto; spento → `claude.rispondi` falso nella configurazione e il `settings.json` di prova identico byte per byte (spec §2.5).
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare** la casella fissa nel pannello sopra il posto lasciato dall'impianto (come `agenti-permesso`, alle misure di `GeometriaElencoDettaglio`); la scrittura di `agenti-risposta` solo a vista `"agenti"`; la sospensione D16 con la strada di `chiedi_permesso` e il ritorno alla riga della casella quando `claude_permessi` si svuota. Via gli `allow(dead_code)` del Task 5; in `unico_produttore_del_testo` il numero atteso dei chiamanti di `claude_invia_risposta` passa da 0 a 1 (il callback `rispondi`).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («H1, Task 6») e commit** `feat(agenti): rispondere a Claude dalla pagina Agenti (H1, Task 6)`.

### Task 7 (H1.3): lo storico come funzione pura

**Files:**
- Create: `crates/assistente/src/storico.rs` (`#[cfg(any(windows, test))]`, con `mod test`; `#![allow(dead_code)]` provvisorio, tolto nel Task 8)
- Modify: `crates/assistente/src/main.rs` (`mod storico;` sotto cfg)

**Interfaces:**
- Consumes: `Extra`, `lista_tollerante` (Task 1); `MASSIMO_RICHIESTA` (Task 2); `testo_pulito`; `RigaModuloUi`.
- Produces:
  ```rust
  pub const FORMATO: u32 = 1;  pub const MASSIMO_LAVORI: usize = 100;  pub const MASSIMO_GIORNI: usize = 400;
  pub const MASSIMO_BYTE: usize = 1024 * 1024;  pub const TAGLIO_RICHIESTA: usize = 240;
  pub const MASSIMO_FILE_PER_LAVORO: usize = 20;  pub const MASSIMO_IN_CORSO: usize = 16;  pub const NASCOSTO: &str = "[nascosto]";
  pub fn oscura(testo: &str, troncato: bool) -> String;                  // D21; troncato = la richiesta era lunga MASSIMO_RICHIESTA (400)
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")]
  pub enum Esito { Fatto, Domanda, Errore }
  #[derive(Clone, PartialEq, Serialize, Deserialize)]                    // Debug a mano
  pub struct Lavoro { pub fine: String, pub durata_s: u64, pub progetto: String, pub esito: Esito,
                      pub richiesta: String, pub file: Vec<String>, #[serde(flatten)] pub extra: Extra }
  #[derive(Clone, PartialEq, Default, Serialize, Deserialize)]          // Debug a mano: conteggi, mai `extra` (P18)
  pub struct Storico { pub formato: u32 /* `aggiungi` lo porta a FORMATO: il Default dà 0 */, pub totale: u64, pub giorni: Vec<String>,
                       #[serde(deserialize_with = "lista_tollerante")] pub lavori: Vec<Lavoro>, #[serde(flatten)] pub extra: Extra }
  pub enum Letto { Vuoto, Pieno(Storico), Rotto, Futuro }
  pub fn leggi(byte: &[u8]) -> Letto;                                    // > MASSIMO_BYTE o JSON rotto → Rotto; formato > 1 → Futuro
  pub fn aggiungi(s: &mut Storico, l: Lavoro);                           // in testa; ≤ 100 lavori; giorno di `fine` in `giorni` (≤ 400, senza doppioni); totale + 1
  pub struct Lavori { /* sessione → InCorso { inizio: Instant, richiesta: String, file: BTreeSet<String> }, ≤ 16; Debug a mano */ }
  impl Lavori {
      pub fn inizia(&mut self, sessione: &str, richiesta: &str, ora: Instant);   // troncato = (caratteri ricevuti == MASSIMO_RICHIESTA), calcolato PRIMA di testo_pulito (P16) → testo_pulito → oscura(…, troncato) → taglio a 240
      pub fn file(&mut self, sessione: &str, nome: &str);                        // ≤ 20, senza doppioni
      pub fn finisci(&mut self, sessione: &str, esito: Esito, progetto: &str, ora: Instant,
                     fine: chrono::DateTime<chrono::FixedOffset>) -> Option<Lavoro>;   // None senza inizia (D25)
      pub fn togli(&mut self, sessione: &str);  pub fn svuota(&mut self);
  }
  pub struct Numeri { pub totale: u64, pub oggi: usize, pub di_fila: usize }
  pub fn numeri(s: &Storico, oggi: chrono::NaiveDate) -> Numeri;
  pub fn sintesi(n: &Numeri) -> String;                                  // «128 lavori finiti · 7 oggi · 5 giorni di fila» (singolari)
  pub fn righe(s: &Storico, cerca: &str, oggi: chrono::NaiveDate) -> Vec<RigaModuloUi>;  // intestazioni «OGGI», «IERI», «VEN 18 DIC» (parola "giorno")
  ```
  Nomi delle chiavi del file esattamente come la spec §2.6 (`formato`, `totale`, `giorni`, `lavori`, `fine`, `durata_s`, `progetto`, `esito`, `richiesta`, `file`). Riga di un lavoro: segno `^^`/`?`/`!` (con la parola dell'esito per Narrator), progetto, ora di fine, durata breve; dettaglio con capsula dell'esito, «my-shop · fatto · 4 min 12 s», «oggi alle 15:08», la richiesta tra « », «FILE  lista.rs · lista_test.rs · +2», azione «Copia richiesta».
  Forme oscurate (D21), sempre con un confine prima (inizio o carattere non alfanumerico): `sk-ant-` + ≥ 20; `sk-` + ≥ 32 di `[A-Za-z0-9_-]`; `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_` + ≥ 30; `github_pat_` + ≥ 20; `AKIA` + 16 `[A-Z0-9]`; `xoxa-`, `xoxb-`, `xoxp-` + ≥ 10; `AIza` + 35; JWT `eyJ` + tre parti base64url ≥ 10 separate da `.`; da `-----BEGIN ` … `KEY-----` fino a `-----END … KEY-----` o alla fine; `password`, `passwd`, `token`, `secret`, `api_key`, `apikey` (maiuscole indifferenti) seguiti da `=` o `:` → il valore fino a spazio o virgolette.

- [ ] **Step 1: test che falliscono** (`storico::test`)
  - `oscura_le_forme_note` (H1-10): un esempio per forma → contiene `[nascosto]`, non contiene il segreto, il testo intorno resta.
  - `oscura_segreto_tagliato`: `oscura("usa questa sk-ant-api03-ab", true)` → nascosto; con `troncato` falso → lasciato; lo stesso prefisso a metà testo e corto → lasciato; `oscura("installa sk-learn", true)` → lasciato (`sk-` da solo non è un prefisso che basta a nascondere un pezzo corto, solo `sk-ant-` e i prefissi con `_` lo sono).
  - `non_oscura_i_falsi_positivi`: hash di commit di 40 cifre esadecimali, `C:\Users\paolo\progetto\src\lista.rs`, un UUID, `task-1234`, `sk-learn`, `https://example.com/a?b=c`, `paolo@example.com`, «password» senza `=`, `eyJ` da solo → invariati.
  - `richiesta_oscurata_poi_tagliata`: 400 caratteri con una chiave fra il 230° e il 270° → nascosta e al più 240 caratteri.
  - `tetto_di_100_lavori_e_400_giorni` (H1-10): 105 lavori → 100, il più nuovo primo, `totale` 105; 410 giorni diversi → 400, i più recenti, senza doppioni.
  - `esiti_e_durata`: `StopFailure` → errore, `Stop` con domanda → domanda, altrimenti fatto; durata = fine − inizio; 25 file → 20 senza doppioni; `finisci` senza `inizia` → `None`; 17 sessioni → al più 16 in corso.
  - `file_rotto_o_enorme` (H1-11): 2 MB → `Rotto` senza panico; `"["` → `Rotto`; un lavoro con `"durata_s": "x"` o `"esito": "boh"` → scartato, gli altri restano; `"formato": 2` → `Futuro`.
  - `versione_futura_conserva_i_campi` (§1.7): chiavi in più in radice e in un lavoro → dopo `leggi` + `aggiungi` + serializzazione ci sono ancora.
  - `numeri_e_giorni_di_fila`: giorni `[oggi, ieri, l'altro ieri]` → 3; `[ieri, l'altro ieri]` → 2; `[oggi, l'altro ieri]` → 1; un lavoro finito alle 00:05 conta oggi; sintesi coi singolari («1 lavoro finito · 1 oggi · 1 giorno di fila»).
  - `righe_per_giorno_e_ricerca`: intestazioni «OGGI», «IERI», «VEN 18 DIC» (parola `giorno`, `id` vuoto); `cerca = "PAGIN"` tiene solo i lavori con «pagin» in richiesta o progetto e toglie le intestazioni rimaste vuote.
  - `debug_senza_testi` (H1-9): `{:?}`/`{:#?}` di `Lavoro`, di `Lavori` e di uno `Storico` con un lavoro e una chiave sconosciuta piena di «SEGRETO» senza richiesta, progetto, nomi di file né «SEGRETO».
  - `formato_scritto`: `aggiungi` su `Storico::default()` porta `formato` a 1.
- [ ] **Step 2: vederli fallire** — `cargo test -p assistente storico::test`.
- [ ] **Step 3: implementare** (nessun crate nuovo, D21).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («H1, Task 7») e commit** `feat(storico): lo storico delle attività come funzione pura (H1, Task 7)`.

### Task 8 (H1.3): lo storico nel ponte, la vista e Impostazioni

**Files:**
- Create: `crates/assistente/src/ponte/con_storico.rs` (`#[cfg(any(windows, test))]`), `crates/assistente/src/sistema/appunti.rs` (tratto + vero `#[cfg(windows)]`)
- Modify: `crates/casa-core/src/config.rs` (`cartella_dati_locali`), `crates/assistente/Cargo.toml` (feature di `windows-sys` per gli appunti), `src/avvio.rs` (`cartella_locale`), `src/main.rs`, `src/ponte.rs` (stato dello storico), `src/ponte/con_claude.rs` (la consegna di `evento_con_dati`/`evento` chiama `storico_evento` **dopo** `claude_evento`, che non cambia firma; `claude_invia_risposta` chiama `storico_risposta`), `src/ponte/con_moduli.rs` (`azione_pagina("agenti", …)` per Storico/Sessioni/Copia/Accendilo), `src/moduli/pagina_agenti.rs` (sintesi con «Storico», stati vuoto e spento), `src/storico.rs` (via l'`allow`), `ui/voci.slint` (`SintesiUi.azione2-*`), `ui/pannello.slint` (modo `agenti-modo`, Cerca, righe `giorno` saltate dalla tastiera), `ui/impianti/elenco_dettaglio.slint` (riga `giorno`), `ui/impostazioni.slint`, `src/finestra_impostazioni.rs`, `src/impostazioni.rs`
- Test: `mod test` di `con_storico.rs`, `avvio.rs`, `pagina_agenti.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: tutto il Task 7; `DatiEvento.richiesta`/`file`/`domanda` (Task 2, accanto all'evento); `Gestore::evento_con_dati` (Task 3); `claude_invia_risposta` (Task 5); `ConfigClaude.storico` (Task 5).
- Produces:
  ```rust
  // casa-core: pub fn cartella_dati_locali() -> PathBuf;   avvio.rs: pub fn cartella_locale(var: Option<OsString>) -> PathBuf;  (D20, P20)
  // sistema/appunti.rs (D24)
  pub trait Appunti { fn copia(&self, testo: &str) -> bool; }
  #[cfg(windows)] pub struct AppuntiWin;
  // ponte/con_storico.rs
  pub const FILE_STORICO: &str = "storico-claude.json";
  pub(crate) fn scrivi_lavoro(cartella: &Path, l: Lavoro) -> std::thread::JoinHandle<()>;  // D22: sotto STORICO_IN_SCRITTURA
  impl Ponte {
      pub(super) fn storico_evento(&self, e: &EventoHook, d: &DatiEvento, ora: Instant);   // UserPromptSubmit → inizia; PreToolUse+file → file; Stop/StopFailure → finisci + scrivi; SessionEnd → togli
      pub(super) fn storico_risposta(&self, sessione: &str, testo: &str, ora: Instant);  // «Risposta dall'isola: » + testo
      pub fn storico_apri(&self);  pub fn storico_chiudi(&self);  pub fn storico_cerca(&self, testo: &str);
      pub fn storico_copia(&self, riga: &str);  pub fn storico_cancella(&self);  pub(crate) fn storico_acceso(&self, si: bool);
      #[cfg(test)] pub(crate) fn con_storico(&self, cartella: PathBuf, appunti: Box<dyn Appunti>);
  }
  // pannello.slint: in-out property <string> agenti-modo: "sessioni"; in property <string> storico-cerca-nota;
  //   callback cerca-storico(string);   le righe con parola "giorno" non prendono fuoco (↑/↓ e Tab le saltano)
  ```
  Il file non resta in memoria: si legge in `storico_apri` (e da `scrivi_lavoro`), le righe si tengono solo a vista aperta (`storico_chiudi` le svuota); la ricerca filtra la copia in memoria della vista. Stati: vuoto «Nessun lavoro finito, per ora.»; spento «Lo storico è spento.» + «Accendilo» (apre Impostazioni › Agenti); `Futuro` (D22). Impostazioni › Agenti: «Storico delle attività» + «Salvato su questo PC senza cifratura: progetto, esito, durata, file toccati e l'inizio della richiesta. Le chiavi riconoscibili sono nascoste.» + «Cancella lo storico» con conferma in linea (D25). Fuori da Windows la vista, l'azione «Storico» e la riga non ci sono.

- [ ] **Step 1: leggere la documentazione** e citarla in `sistema/appunti.rs` (`OpenClipboard`, `EmptyClipboard`, `SetClipboardData` con `CF_UNICODETEXT`, `GlobalAlloc`/`GlobalLock`, chi libera la memoria dopo `SetClipboardData`).
- [ ] **Step 2: test che falliscono**
  - `avvio::test::cartella_locale_segue_la_prova` (D20): `cartella_locale(Some("X"))` = `X` (ovunque); con `None`, **solo sotto `cfg(windows)`**, il percorso contiene `itsyhome` e non è `cartella_config()` (P21: su Linux `ProjectDirs` non mette `itsyhome` nel percorso, su macOS configurazione e dati locali coincidono).
  - `con_storico::test::lavoro_dal_prompt_allo_stop`: `UserPromptSubmit` (richiesta), `PreToolUse` di `Edit` su `a.rs` due volte e `Write` su `b.rs`, `Stop` → il file ha un lavoro: progetto = `nome_visto`, esito fatto, file `["a.rs", "b.rs"]`, durata giusta; il file non contiene il `session_id` né la cartella completa.
  - `risposta_dall_isola_apre_un_lavoro`: `claude_invia_risposta(…, "ciao")` poi `Stop` → richiesta «Risposta dall'isola: ciao».
  - `due_lavori_insieme_nessuno_perso` (D22, Review 4): due sessioni con `Stop` nello stesso istante → 2 lavori; 20 `scrivi_lavoro` su thread insieme → 20 lavori, `totale` 20, nessun `.tmp` rimasto.
  - `storico_spento_non_scrive` (D25): `storico_acceso(false)` con un lavoro in corso → `Stop` non scrive e il file resta identico.
  - `cancella_lo_storico` (H1-10): file tolto; `storico_apri` mostra lo stato vuoto.
  - `file_rotto_rinominato` (H1-11): file non JSON → `.rotto` e il lavoro dopo scrive un file nuovo; file con `formato: 2` → non toccato, non rinominato, nessuna scrittura.
  - `copia_richiesta_usa_gli_appunti` (D24): il finto annota esattamente la richiesta della riga scelta.
  - `ricerca_mai_nei_log` (H1-9): dopo `storico_cerca("zzcercata")` e uno `Stop` con richiesta «zzrichiesta», `diagnosi.log` della cartella di prova non contiene né l'una né l'altra.
  - `vista_svuotata_alla_chiusura`: dopo `storico_chiudi` le righe del modello dello storico sono vuote.
  - `pagina_agenti::test::sintesi_con_storico`: su Windows l'azione2 è «Storico» (modo sessioni) / «Sessioni» (modo storico); con `windows = false` è vuota.
  - `test_ui::vista_storico`: «Storico» nella testata → sintesi «N lavori finiti · …», campo Cerca con etichetta visibile, ↓ salta le intestazioni dei giorni, il dettaglio mostra richiesta e file, «Sessioni» torna indietro; stato vuoto e stato spento con «Accendilo».
  - `test_ui::riga_storico_in_impostazioni`: interruttore acceso di serie col testo esatto; «Cancella lo storico» chiede conferma prima di cancellare.
- [ ] **Step 3: vederli fallire, poi implementare.** In produzione `main.rs` passa `avvio::cartella_locale(..)` e `AppuntiWin`; via l'`allow(dead_code)` di `storico.rs`.
- [ ] **Step 4: suite e clippy verdi sui tre sistemi.**
- [ ] **Step 5: CHANGELOG («H1, Task 8») e commit** `feat(storico): lo storico nella pagina Agenti e nelle Impostazioni (H1, Task 8)`.

### Task 9: chiusura di H1

- [ ] **Step 1: revisione finale (Opus)** sul diff `4583269..HEAD`, contro la spec (§1.5–§1.8, §2) e questo piano, **modello delle minacce compreso** (H1-1…H1-17: ogni riga ha il suo test o la sua nota) e Review Focus; **una sola ondata** di correzione in commit separati (`fix(…): … (revisione finale H1)`); ri-revisione delle sole correzioni.
- [ ] **Step 2: misure a riposo** con `tools\misura.ps1` (4 giri da 3 corse di 60 s, ordine che ruota, medie dal secondo 10, cartella finta nuova per corsa, `-Argomenti '--umore','calm'`), contro l'exe di **`4583269`** (stesso codice dell'ultimo commit di G3) costruito in `target\misura-4583269`, e l'exe di H1 in una target sua. Varianti:
  - partenza `4583269`, Claude collegato nella configurazione finta (tubo `-prova`, nessuna sessione);
  - H1 di serie (risposta e storico accesi), stessa configurazione (**soglia**: RAM ≤ +0,2 MB, CPU ≤ 0,05 %);
  - H1 con risposta e storico spenti (indistinguibile dal rumore).
  Esiti nel CHANGELOG («H1, chiusura: misure a riposo»).
- [ ] **Step 3: test finale**: sezione «H1 — Rispondere a Claude e storico (codice fino a <hash>)» in `docs/superpowers/test-finale-isola.md`:
  - **Da provare**: quale forma della voce `Stop` (exec / shell 8.3) sveglia davvero Claude e porta lo stderr come promemoria, poi si toglie l'altra (§2.3); che `async` + `asyncRewake` insieme non blocchino il terminale (D4); **se nessuna forma sveglia Claude, riprovare con `STOP_CON_ASYNC = false` (voce senza `async`) prima di togliere la casella**; che il turno successivo non sia limitato dal tetto di continuazioni degli `Stop`; i file di un `NotebookEdit` e di un `MultiEdit` nello storico (D12); risposta dal terminale con la casella aperta; risposta da isola e dal terminale quasi insieme (annotare cosa succede); chiusura del terminale con la X durante l'attesa; Windows Terminal e PowerShell da solo; tempo di ripartenza dopo Invio; un permesso con testo nella casella; clic sulla pillola e «Rispondi» nella Coda; Narrator sulla casella e sulla pillola; aggiornamento del collegamento (anteprima con lo `Stop` nuovo); storico con tre sessioni in parallelo (esiti, file, una chiave finta incollata e nascosta), ricerca, «Copia richiesta», «Cancella lo storico»; processo dell'aiutante dormiente nel Task Manager (~1 MB per sessione ferma, §2.8).
  - **Da decidere**: la forma della voce `Stop` (costanti `FORMA_STOP` e `STOP_CON_ASYNC`).
  - **Decisioni prese a nome di Paolo**: D1–D25 di questo piano, le P1–P28 del pre-flight (`.superpowers/sdd/2026-12-16-assistente-h1-risposta-storico/preflight.md`; P2, P3, P4 e P6 si scostano dalla lettera della spec §2.5/§2.7 per tenere intatti i test dei permessi), più quelle dei task; le scelte della spec §10 che riguardano H1 (2, 3, 4, 12, 13; C1, C2).
- [ ] **Step 4: commit** `docs(h1): chiusura della fetta risposta e storico` (CHANGELOG + test finale). Niente prova dal vivo; niente push dell'esecutore.
