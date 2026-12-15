# G2 · Focus + G3 · guardiano — piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** aggiungere il modulo **Focus** (timer con quattro modalità Lavoro, Studio, Sonno e Gioco, che accendono ciò che deve tacere; carta, pillola e pagina Elenco + dettaglio), poi il **guardiano**: una pausa gentile con un velo a schermo intero quando arriva davanti un sito o un'app che distrae.

**Architecture:** come in G1, le decisioni sono funzioni pure in Rust e Slint disegna. G2 aggiunge il modulo puro `moduli::focus`, `ModuloFocus` (secondo utente del contratto `Modulo`, `ponte::con_focus`) e la pagina sull'impianto Elenco + dettaglio, con un dettaglio condiviso nuovo (`DettaglioValore`). Gli effetti di una modalità (Non disturbare interno di isola, pausa della musica, ritirata della pillola, guardiano) passano tutti dal tratto `EffettiFocus`, che nei test è finto. G3 parte con la prova di misura del velo, poi costruisce il guardiano puro (`moduli::guardiano`), la lettura della finestra davanti (`sistema::primo_piano`), il guardiano nel ponte dietro il tratto `MostraVelo`, il velo vero (`sistema::velo` + `ui/velo.slint`) e Impostazioni › Focus.

**Tech Stack:** Rust 2021, Slint `=1.18.1` (Skia software), crate `windows` 0.62.2 (servizio media, già con `Media_Control`), windows-sys 0.52 (`Win32_UI_WindowsAndMessaging`, `Win32_UI_Accessibility`, `Win32_Graphics_Gdi`: già presenti), chrono 0.4 (ora locale, già presente), casa-core (configurazione).

**Spec:** `docs/superpowers/specs/2026-12-11-assistente-focus-musica-design.md` (§2, §3, §6, §7 Focus, §8 guardiano, §9 leggerezza, §10) e `docs/superpowers/specs/2026-11-20-assistente-ridisegno-design.md` §5.5 (Panoramica), §5.6 (impianti), §5.8 (pillola), §5.9 (tastiera e Narrator), §5.10 (contratto della carta).

## Decisioni di Paolo (spec dell'11/12/2026 e domande del 15/12)

1. Focus **come TwoCode**: timer, quattro modalità con i valori di spec §7.1, pagina con impianto **Elenco + dettaglio**; tutti i valori si cambiano per modalità e si salvano in locale.
2. Guardiano come **pausa gentile**, mai blocco vero: niente app chiuse, niente `hosts`, niente estensioni.
3. **Velo a schermo intero** (scelta A), **solo dopo** la prova di misura di spec §8.2. Se la prova non passa, decide Paolo (vedi «Punto di arresto di Paolo» in G3.0).
4. L'arbitro segue **l'ordine dell'utente**; ordine predefinito **Agenti → Focus → Musica → Casa → PC → Collegamenti**.
5. Il Focus si **spegne** in Impostazioni › Isola › MODULI come la Musica; acceso al primo avvio.
6. Un permesso bloccante passa sempre: durante il Focus e anche sopra il velo (spec §3, §8.1).
7. **Un solo test dal vivo finale** (test-finale-isola.md, 15/12): ogni fetta aggiunge lì le sue voci e decisioni.

## Decisioni del coordinatore (da confermare a Paolo nel test finale)

**G2**
- **D1 · Identità del Focus**: `FOCUS = Identita { id: "focus", nome: "Focus", nome_breve: "Focus", icona: "focus", pagina: true }`, su **tutti** i sistemi; `disponibili()` su Windows `[AGENTI, FOCUS, MUSICA, CASA, PC, COLLEGAMENTI]`, altrove `[AGENTI, FOCUS, CASA, PC, COLLEGAMENTI]`; `spegnibile("focus")`; descrizione in MODULI «Timer e modalità per concentrarti.». Il gruppo MODULI compare ora anche su Linux e macOS. *Costo se sbagliata*: due righe e tre test.
- **D2 · Il Focus conta col tempo di muro**, non con `Instant`: l'ora di fine è in millisecondi Unix, l'ora locale (chrono) serve per «fino alle 7:00» e per i testi. Così il timer sopravvive al riavvio e alla sospensione del PC. L'orologio entra come `Orologio` (iniettato: fisso nei test). *Costo*: conversioni in un solo file.
- **D3 · Contratto `Modulo` esteso** con due metodi che di serie non fanno nulla: `fatti(&self, ora) -> Vec<Fatto>` e `fatti_visti(&mut self)`. `attivita_e_fatti` raccoglie anche i fatti dei moduli vivi, e `segna_visti_i_fatti` li segna come visti (la sfumatura resta del ponte). La Musica non cambia. *Costo*: due metodi.
- **D4 · Conto alla rovescia nella pillola**: un campo nuovo `Attivita.rovescia: Option<Rovescia>`, con `enum Rovescia { Fino(Instant), Fermo(Duration) }`. Quando c'è, il cronometro mostra il tempo che resta: fermo in pausa, ridisegnato al secondo solo se mostrato e visibile (stesso `timer_attivita`). Tutti i costruttori ricevono `rovescia: None`, come per `copertina` in G1.5. *Costo*: un campo in ogni costruttore.
- **D5 · Gli effetti come «fonti»**, così non serve ricordare com'era prima: `NonDisturbare` riceve la fonte `focus`, accanto a manuale, Windows e schermo intero (è lo stato **interno di isola**, non «Non disturbare» di Windows: nessun effetto sul sistema); `Ritirata` riceve `per_focus`; il guardiano riceve la fonte `focus` (G3). Lo Stop spegne solo la fonte del Focus. Se la ritirata del Gioco viene tolta da un bloccante o dal mouse, non torna più fino alla corsa successiva. *Costo*: un booleano per fonte.
- **D6 · Pausa della musica**: comando nuovo `ComandoMedia::Pausa` (`TryPauseAsync`), mandato solo se il brano **suona** (`AvviaPausa` è un commutatore e farebbe partire una musica ferma). La musica non riparte mai da sola (spec §7.3). Mentre il timer è in pausa gli effetti restano accesi (come TwoCode: la pausa ferma solo il timer). *Costo*: una variante e un test.
- **D7 · Riavvio di isola**: una corsa salvata e non finita riprende, con gli effetti rimessi tranne la pausa della musica (che non si ripete). Una corsa finita mentre isola era chiusa torna «pronto», senza «fatto» e senza effetti. Una corsa che dice di durare ancora più di `TETTO = 34 h` (24 h del Sonno più i 600 min massimi; orologio spostato, file manomesso) si scarta, e «+5 min» non supera mai il tetto. *Costo*: un ramo.
- **D8 · Cambiare il tempo**: la rotella sul tempo vale ±5 min a scatto, entro 5–600 min (come TwoCode); per il Sonno sposta l'ora di fine di 30 min a scatto, da 0:00 a 23:30. Da tastiera si usano ↑/↓ sul tempo col fuoco, che ha `accessible-role: spinbox` con le azioni aumenta/diminuisci. Il tempo si cambia solo da fermo, e il valore si salva per modalità. *Costo*: due costanti.
- **D9 · Testi** (titolo ≤ 15, `sec` ≤ 22, `r0` ≤ 24):
  - **fermo**: titolo «Focus pronto», `sec` «Lavoro · 50 min» o «Sonno · fino alle 7:00» (22 caratteri), tono Calmo, azione «Avvia» (icona `play`);
  - **in corsa**: titolo = modalità, `sec` «fino alle 15:42», tono Attivo, azione «Ferma» (icona `square`);
  - **in pausa**: titolo = modalità, `sec` «In pausa · 42 min», tono Calmo, azione «Ferma».
  - Testata della pagina (`r1.fatto`): «Focus pronto», «Lavoro fino alle 15:42», «Lavoro in pausa».
  - Pulsanti della pagina: «Avvia», «Pausa»/«Riprendi», «+5 min», «Ferma».
  - Interruttori: «Blocca YouTube, TikTok +7» (i primi due della lista accesa + «+N»; con la lista vuota «Blocca le distrazioni»), «Solo Claude ti disturba», «La musica resta accesa»; per il Gioco la nota «La pillola si ritira finché dura».
  - Attività nella pillola: `nome` = modalità, `resto` vuoto in corsa e «in pausa» in pausa; Narrator «Focus, Lavoro, mancano 42 minuti».
  - *Costo*: solo testi.
- **D10 · Dettaglio condiviso nuovo, `DettaglioValore`** (spec §7.2: «nasce condiviso, motivato nel piano»). Il `DettaglioRiga` di Agenti ha capsula, tre campi in sola lettura e un'azione, e non regge un valore che si cambia, tre pulsanti e tre interruttori. Il nuovo dettaglio contiene: valore grande mono 40, una riga sotto, al più **3 pulsanti** e al più **3 righe-interruttore** (pool fisso, come le card di Comandi), una nota. Sta in `ui/impianti/elenco_dettaglio.slint` accanto a `DettaglioRiga`; l'impianto riceve `dettaglio-valore: bool`. Il modello dell'elenco resta uno per impianto (`elenco-righe`, riempito solo a pagina aperta) e porta `elenco-modulo`, come `comandi-modulo`, perché le righe di Agenti e del Focus non si mescolino. *Costo*: un componente.
- **D11 · Fuori da Windows** mancano le righe «Blocca…» e «La musica resta accesa». Su Windows «Blocca…» c'è già in G2 e si salva, ma agisce solo da G3: in G2 `EffettiFocus::guardiano` non fa nulla. L'elenco dei siti di «Blocca…» in G2 è quello predefinito di spec §8.1. *Costo*: nessuno, il test è unico alla fine.
- **D12 · «Focus finito»**: un fatto con `nome` «Focus finito», `resto` = modalità e `durata` = durata della corsa, solo alla fine naturale (mai allo Stop, allo spegnimento o al riavvio). Il modulo lo tiene finché il ponte non lo segna visto. *Costo*: un campo.
- **D13 · Timer della pagina**: un `slint::Timer` da 1 s nel ponte, acceso solo con la pagina Focus aperta **e** la corsa che corre; la carta non ha timer (`carte_senza_ridisegno_al_secondo` si estende al Focus). La fine della corsa usa la sveglia singola dei moduli (`prossimo_cambio`). *Costo*: un timer.
- **D14 · Focus spento mentre corre = Stop**: effetti tolti, corsa cancellata anche dal disco, niente «fatto». Uscire da isola toglie gli effetti ma tiene la corsa sul disco (D7). *Costo*: un ramo.
- **D25 · Il Focus passa il suo stesso Non disturbare**: con Non disturbare acceso (qualunque fonte) e una corsa del Focus, la pillola mostra **l'attività del Focus**, col «+N» delle altre attività; nessun'altra attività, attenzione o fatto (tranne «Focus finito») si allarga, e il bloccante passa sempre. Senza questa regola il timer non si vedrebbe mai, perché «Solo Claude» è acceso in tutte le modalità predefinite (spec §7.4 e §6, «timer con +1 per la musica»). In codice: `arbitro::scegli` riceve `passa: Option<&str>`. *Costo*: un parametro; se Paolo vuole il silenzio vero, la pillola resta a riposo durante il Focus.
- **D26 · Gli effetti si applicano fuori dai prestiti**: `ModuloFocus` non chiama il ponte, ma mette i cambi in una coda (`CambioEffetto`); il ponte la svuota con `focus_applica_effetti()` dopo aver lasciato `moduli_vivi.borrow_mut()`. Senza, la pausa della musica (che riprende `moduli_vivi`) e `non_disturbare` → `aggiorna_umore` → `attivita_e_fatti` andrebbero in panico per un `RefCell` già in prestito. *Costo*: una coda.
- **D27 · La fine si controlla anche ogni 5 s**: la sveglia singola di Slint può non scattare al risveglio dalla sospensione, quindi il controllo da 5 s già esistente dei servizi chiama `focus_controlla_fine()` (nulla senza corsa: niente lavoro in più a riposo). *Costo*: una chiamata.

**G3**
- **D15 · Il guardiano sente anche i cambi di titolo** della finestra davanti. Cambiare scheda o navigare nel browser già davanti non fa scattare `EVENT_SYSTEM_FOREGROUND` (TwoCode, in `media-session.ps1`, rilegge titolo e programma ogni 400 ms a guardiano acceso). Qui si aggiunge un secondo gancio `EVENT_OBJECT_NAMECHANGE`, limitato al **processo** della finestra davanti (rimesso a ogni cambio di primo piano) e solo a guardiano acceso, e si tengono solo gli eventi `OBJID_WINDOW` della finestra davanti stessa. Senza, una scheda YouTube aperta nel browser già davanti non verrebbe mai fermata. *Costo*: un gancio; se Paolo non lo vuole, si toglie e il guardiano vede solo i cambi di finestra (spec alla lettera).
- **D16 · La prova di misura non copre il desktop di Paolo** (vincolo a). Il velo si misura **invisibile e trasparente ai clic** (alfa 0, `WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED`), alla misura vera del monitor e a 3840 × 2160: la resa di Skia è la stessa, ma non si vede nulla e non si ruba il primo piano. Si misura anche la **variante B** (velo Win32 a tinta unita con alfa costante + card Slint 420 × 440 al centro), così Paolo ha i numeri dell'alternativa se A non passa. Il fuoco della tastiera sopra un browser e la resa visibile si provano solo **col sì di Paolo**, in un programma a parte che si chiude da solo dopo 5 s ed esce con Esc; altrimenti vanno nel test finale. *Costo*: una variante in più nella prova.
- **D17 · Il codice non dà per scontato il fuoco della tastiera**: a ogni velo prova `SetForegroundWindow`, poi controlla `GetForegroundWindow() == velo`. Se non l'ha ottenuto, non riprova in ciclo: il velo resta usabile col mouse e con Narrator, e Invio/Esc non arrivano. *Costo*: nessuno.
- **D18 · Durata massima del velo**: `VELO_MASSIMO = 120 s` senza scelta → si chiude senza contare nulla (uscita sicura se qualcosa resta appeso). «Torna indietro» è abilitato da subito, come il fuoco iniziale. *Costo*: una costante.
- **D19 · Liste**: siti e app di spec §8.1 con i riconoscimenti di TwoCode (X solo da « / X» in fondo al titolo o da «twitter»; Netflix e Discord anche dal programma); browser `chrome, msedge, firefox, brave, opera, opera_gx, vivaldi, arc, librewolf, waterfox, thorium, floorp, zen, iexplore`. Dal titolo si toglie il nome del browser in coda (« - Google Chrome», « — Mozilla Firefox», ecc.). Il processo di isola non è mai guardato. «Apri comunque» vale solo in memoria (il riavvio lo dimentica). *Costo*: tabelle.
- **D20 · Conteggi del giorno** in `ConfigFocus.oggi` (data locale «AAAA-MM-GG»), azzerati al primo conteggio di un giorno nuovo e quando si leggono di un altro giorno. Nella pagina, in fondo al dettaglio: «Oggi: 3 fermate · 2 volte indietro» (« · 1 aperta comunque» solo se > 0); la riga manca se le fermate sono 0 o fuori da Windows. «Fermate» invece del «pause» del bozzetto, perché «Pausa» è già un pulsante del timer. *Costo*: testi.
- **D21 · Impostazioni › Focus** è una sezione nuova (`SEZIONE_FOCUS = 7`) dopo Isola, solo su Windows (dove il guardiano esiste). Con il Focus spento dice «Il Focus è spento in Isola › Moduli» e i controlli sono inattivi. Parole proprie: al più 300 caratteri in tutto, ≥ 2 caratteri ciascuna, al più 20 parole (le altre si ignorano e lo si dice sotto il campo). *Costo*: una sezione.
- **D22 · Il guardiano è parte del Focus**: Focus spento → guardiano spento, anche con «Guardiano sempre acceso». *Costo*: un controllo.
- **D23 · «Torna indietro» riduce a icona solo la finestra che ha fatto scattare il velo**, se `IsWindow` dice che esiste ancora **e** appartiene allo stesso processo con lo stesso eseguibile: un hwnd può essere stato riusato. Mai finestre di isola né della shell (`Progman`, `WorkerW`, `Shell_TrayWnd`, `Shell_SecondaryTrayWnd`). Una finestra elevata rifiuta in silenzio (UIPI) e va bene così. Il velo va sul monitor della finestra (`MonitorFromWindow`, `MONITOR_DEFAULTTONEAREST`). *Costo*: controlli.
- **D24 · Movimento ridotto**: col sistema che lo chiede (`sistema::movimento::ridotto`) il cerchio del respiro resta fermo e cambia solo la parola («Inspira», poi «Espira» a metà). *Costo*: un ramo in Slint.
- **D28 · Sorvegliante del velo** (T3): `VELO_MASSIMO` gira sul thread dell'interfaccia e non salva da un'interfaccia bloccata. Un thread `sorvegliante`, vivo **solo** a velo aperto, guarda un battito che il thread dell'interfaccia aggiorna ogni secondo; se il battito manca da `BLOCCO_MASSIMO = 10 s`, isola si chiude (il velo muore col processo) dopo una riga senza titoli in `diagnosi.log`. *Costo*: un thread a velo aperto; se Paolo preferisce l'uscita a mano (Ctrl+Alt+Canc), si toglie.

## Global Constraints

- Lingua: tutto in italiano (codice, commenti, testi, commit).
- **Commit** (vincolo e): ogni messaggio finisce con
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` e `Claude-Session: https://claude.ai/code/session_014N636e9JBCXCZnGtzFEZzt`.
- **Build** (vincolo c): solo da PowerShell, con `$env:CARGO_BUILD_JOBS='4'` e `$env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'` (implementatori) o `target\revisore` (revisori). Suite in primo piano; sorgenti solo con gli strumenti Edit/Write. Rust 1.94 in locale e 1.100 in CI.
- **Target condivisa fra commit diversi** (vincolo b): prima di costruire un commit diverso dall'ultimo nella stessa target (revisore su un altro HEAD, exe di misura di `750b211`), `cargo clean --release -p assistente -p casa-core` (aggiungere `-p` per ogni crate del workspace toccato), oppure una target a parte (`target\misura-<hash>`). Cargo ha già riusato crate compilati da un altro commit.
- **Nessun effetto reale sul sistema nei test e nelle prove** (vincolo a):
  - ciò che una modalità fa all'avvio e allo Stop passa da `EffettiFocus`: Non disturbare interno, pausa della musica, ritirata, guardiano;
  - il velo passa da `MostraVelo`, la riduzione a icona da `RiduciFinestra`, la lettura della finestra davanti da `FinestraDavanti`;
  - nei test sono tutti finti che annotano le chiamate; nessun test mette in pausa la musica vera, riduce una finestra vera o apre un velo vero;
  - mai cambiare lo stato vero del PC di Paolo, mai coprire il suo desktop, mai rubargli il primo piano;
  - prove solo sull'istanza di prova con `ITSYHOME_ASSISTENTE_DIR` su una cartella finta in scratchpad, input solo `PostMessage`/UIA al **proprio** PID, processi fermati per PID dopo aver controllato il percorso;
  - un'istanza di prova ha la **Musica spenta** nella configurazione (`{"moduli":[{"id":"musica","fissato":true,"attivo":false}]}`): il servizio media è quello vero e un Sonno metterebbe in pausa la musica di Paolo;
  - un'istanza di prova col guardiano acceso ha **tutti i siti spenti** e una sola parola che non corrisponde a nulla (`zzprovaisola`), così non ferma e non riduce mai le finestre di Paolo;
  - mai l'Home Assistant vero.
- **Prima la documentazione, poi il codice** (spec §3): ogni file che chiama API di Windows cita in testa le pagine di learn.microsoft.com lette, con la data, come `sistema::non_disturbare` e `sistema::media`.
- **Contratto della carta** (ridisegno §5.10, `moduli::controlla`): testi misurati in pixel; **niente cronometri e niente `Timer` nelle carte** (`carte_senza_ridisegno_al_secondo` resta e si estende al Focus); assenza ≠ zero.
- **Pillola** (ridisegno §5.8): precedenza bloccante → attenzione nuova → fatto → attività del primo modulo nell'ordine dell'utente → riposo; con Non disturbare passa solo il bloccante. Le regole dei permessi M3 sono **intoccabili**: nessun test dei permessi si cambia o si toglie.
- **Tastiera e Narrator** (ridisegno §5.9): pool **fisso** di bersagli di fuoco (mai dentro `if`/`for`); l'ordine di Tab viene da una funzione pura testata; i nomi per Narrator si compongono in Rust.
- **Leggerezza** (spec §9): nessun timer continuo a riposo; proprietà Slint scritte solo quando cambiano; il timer del Focus corre solo se mostrato e visibile (pillola o pagina). **Soglie a riposo** (Focus fermo, guardiano spento, Musica accesa senza nulla che suona, pannello chiuso): RAM privata ≤ partenza + 0,2 MB, CPU ≤ 0,05 %. Partenza = exe di **`750b211`**, rimisurata nello stesso giro a schermo sbloccato, col metodo di `.superpowers/sdd/2026-12-11-assistente-g0-g1-panoramica-musica/misure-report.md` (`tools\misura.ps1 -Exe <exe> -Argomenti '--umore','calm' -Secondi 60`, 4 giri a rotazione, medie dal secondo 10, cartella finta nuova per corsa).
- Colori solo come token di `ui/tema.slint`; icone nuove da Lucide (ISC, `assets/icone/lucide/`): `timer`, `briefcase`, `book-open`, `shield`, `bell`, `square` (`moon`, `gamepad-2`, `music`, `play`, `pause`, `plus` ci sono già). Testo ≥ 12 px, bersagli ≥ 32 px, stato = colore + forma + parola.
- Codice solo-Windows dietro `#[cfg(windows)]`, nessun codice morto su Linux/macOS; CI verde sui tre sistemi.
- Su disco solo configurazione, ora di fine del timer (o tempo rimasto) e conteggi del giorno: **mai titoli di finestre, siti o app aperti**, né nella configurazione né in `diagnosi.log` né in `eprintln!`. Niente rete.
- Ogni task aggiorna `CHANGELOG.md` (Unreleased v3, «G2, Task N: …» / «G3, Task N: …») nel proprio commit; `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` verdi.
- **Prove dal vivo** (vincolo d): **non** a fine fetta. Il task di chiusura di ogni fetta aggiunge le sue voci da provare e le sue decisioni a `docs/superpowers/test-finale-isola.md`, che Paolo usa per l'unico test finale.
- Ramo `v3-assistente`, BASE `03a7358`; commit locali sì. **Gli esecutori non fanno mai push, tag né merge** (il push per la CI lo decidono il coordinatore e Paolo); niente `git stash`.

## Modello delle minacce (OWASP ASVS L2 dove applicabile)

Beni da proteggere: il desktop e il fuoco di Paolo, i titoli delle sue finestre (dato personale), i permessi di Claude (sicurezza M3), la configurazione locale.

| # | Minaccia | Contromisura (task) |
|---|---|---|
| T1 | **Velo appeso** (errore di logica, stato perso) | `VELO_MASSIMO` 120 s → chiusura senza scelta (D18); Esc e «Torna indietro» attivi da subito; un solo velo alla volta (G3.1, G3.3) |
| T2 | **isola crasha col velo aperto** | il velo è una finestra del processo: Windows la distrugge col processo; sul disco non resta nulla da rimettere (né velo né «apri comunque»); al riavvio solo la corsa del Focus riprende (D7) |
| T3 | **Interfaccia bloccata col velo aperto** | un **sorvegliante** su un altro thread, vivo solo a velo aperto (D28): se il thread dell'interfaccia non batte per `BLOCCO_MASSIMO` = 10 s chiude isola (il velo muore col processo, T2), con una riga senza titoli in `diagnosi.log`; in più il velo è `WS_EX_TOPMOST` normale, non al livello del salvaschermo, e Ctrl+Alt+Canc resta sempre raggiungibile (G3.4) |
| T4 | **Modalità non annullata allo Stop** | effetti come fonti (D5) spenti da una sola funzione `togli_effetti` chiamata da **ogni** uscita: Stop, fine (sveglia o controllo da 5 s), Focus spento, uscita da isola (prima di spegnere i servizi). Gli effetti sono interni a isola (muoiono col processo), tranne la pausa della musica, che è voluta e una tantum (G2.3, G2.4) |
| T5 | **Velo confuso con un attacco o usato per ingannare** | testo fisso con il nome dalla **lista** (mai il titolo grezzo); occhi dell'isola; nessun campo di testo, nessuna richiesta di dati; mai sopra un permesso di Claude (G3.1, G3.3, G3.4) |
| T6 | **Pagina che si fa fermare apposta** (titolo con «youtube») | effetto massimo: una pausa e una riduzione a icona **di quella stessa finestra**; anti-ripetizione 2,5 s (G3.1) |
| T7 | **Riduzione della finestra sbagliata** (hwnd riusato, shell, isola) | controllo di hwnd + processo + eseguibile prima di `ShowWindow(SW_MINIMIZE)`; shell e isola esclusi (D23, G3.2) |
| T8 | **Invio digitato nel browser che finisce sul velo** | «Torna indietro» è la scelta innocua (riduce la finestra che distrae); «Apri comunque» non si attiva da tastiera prima della fine del respiro né con Invio (solo clic o azione di Narrator a pulsante abilitato) (G3.3) |
| T9 | **Furto del fuoco** | il velo prova il primo piano una volta sola, solo alla corrispondenza (D17); mai mentre un permesso aspetta (G3.4) |
| T10 | **Privacy dei titoli** (ASVS V8.3, V7.1) | titolo ed eseguibile vivono solo in memoria durante la corrispondenza; mai su disco, nei log o in rete; un test controlla che la configurazione salvata non contenga il titolo (G3.4) |
| T11 | **Configurazione manomessa** (ASVS V5.1) | valori riportati nei limiti: minuti 5–600, ora di fine 0:00–23:30, respiro ∈ {3, 5, 10}, «apri comunque» ∈ {5, 15, 30}, parole come D21, corsa scartata se l'ora di fine è impossibile (D7) (G2.2, G3.5) |
| T12 | **Raffica di corrispondenze** (sfarfallio, titolo che cambia ogni secondo) | anti-ripetizione 2,5 s per voce, un velo alla volta, gancio dei titoli solo a guardiano acceso (G3.1, G3.2) |

## Review Focus

1. **Riavvio o crash di isola col Focus in corsa, o finito mentre isola era chiusa**: la corsa riprende con l'ora di fine giusta e gli effetti rimessi (senza ripetere la pausa della musica); se è finita torna «Focus pronto», senza «fatto». → G2.3 `corsa_ripresa_dopo_il_riavvio`, `finita_a_isola_chiusa_senza_fatto`.
2. **Orologio che salta** (sospensione del PC, cambio d'ora, mezzanotte nel Sonno): la fine resta ancorata all'ora di muro; il Sonno avviato alle 23:00 finisce alle 7:00 del giorno dopo e alle 6:59 vale un minuto; dopo la sospensione la corsa finisce al più tardi al controllo da 5 s, anche se la sveglia di Slint non scatta. → G2.1 `sonno_oltre_la_mezzanotte`, G2.3 `sveglia_dopo_la_sospensione`.
3. **Uscite a corsa in corso** (Ferma, Focus spento in MODULI, uscita da isola): gli effetti tornano come prima, il Non disturbare manuale e una ritirata manuale restano. → G2.4 `stop_rimette_com_era`, G2.3 `spegnere_il_focus_ferma_la_corsa`, G2.4 `uscita_toglie_gli_effetti`.
4. **Permesso bloccante col velo aperto o in arrivo**: il velo si chiude senza scelta e non conta nulla; non si riapre finché il permesso aspetta; risolto il permesso, la finestra che è ancora davanti viene fermata di nuovo. → G3.3 `permesso_chiude_il_velo`, `velo_non_si_apre_col_permesso`, `dopo_il_permesso_si_ferma_di_nuovo`.
5. **Titoli che sfarfallano o cambiano a raffica**, o velo già aperto: una sola richiesta entro 2,5 s, mai due veli, nessun velo per le finestre di isola o della shell. → G3.1 `non_chiede_due_volte_entro_due_secondi_e_mezzo`, G3.3 `mai_due_veli`, G3.2 `finestre_escluse`.

## Mappa dei file

| File | Responsabilità | Task |
|---|---|---|
| `crates/assistente/src/moduli/focus.rs` (nuovo) | modalità, regole, durata, tempo della corsa, testi di carta/pillola/pagina, effetti dovuti: tutto puro | G2.1 |
| `crates/casa-core/src/config.rs` | `ConfigFocus` (+ guardiano e conteggi in G3) | G2.2, G3.1 |
| `crates/assistente/src/moduli/mod.rs`, `modulo.rs`, `registro.rs` | `FOCUS`, `disponibili()`, `spegnibile`, contratto `fatti` | G2.3 |
| `crates/assistente/src/arbitro.rs` | `Attivita.rovescia`, `Rovescia` | G2.1 |
| `crates/assistente/src/pillola.rs` | conto alla rovescia nella pillola | G2.3 |
| `crates/assistente/src/ponte/con_focus.rs` (nuovo) | `ModuloFocus`, `EffettiFocus`, salvataggio, sveglia | G2.3, G2.4 |
| `crates/assistente/src/sistema/{non_disturbare,ritirata,servizi,media}.rs` | fonte `focus`, `per_focus`, `ComandoMedia::Pausa` | G2.4 |
| `crates/assistente/ui/impianti/elenco_dettaglio.slint`, `ui/voci.slint`, `ui/pannello.slint`, `src/ponte/con_pagine.rs` | pagina Focus, `DettaglioValore` | G2.5 |
| `crates/assistente/src/moduli/guardiano.rs` (nuovo) | liste, corrispondenza, stato del velo, conteggi: puro | G3.1 |
| `crates/assistente/src/sistema/primo_piano.rs` | titolo ed eseguibile della finestra davanti, gancio dei titoli, riduzione | G3.2 |
| `crates/assistente/src/ponte/con_guardiano.rs` (nuovo) | il guardiano nel ponte, `MostraVelo` | G3.3 |
| `crates/assistente/src/sistema/velo.rs`, `ui/velo.slint` (nuovi) | il velo vero | G3.4 |
| `crates/assistente/ui/impostazioni.slint`, `src/finestra_impostazioni.rs` | Impostazioni › Focus | G3.5 |

---

## G2 · Focus

### Task G2.1: il Focus come funzione pura

**Files:**
- Create: `crates/assistente/src/moduli/focus.rs` (con `mod test`); icone `crates/assistente/assets/icone/lucide/{timer,briefcase,book-open,shield,bell,square}.svg` e la loro voce in `pannello::icona` (`focus` → `timer.svg`)
- Modify: `crates/assistente/src/moduli/mod.rs` (`pub mod focus;`), `crates/assistente/src/arbitro.rs` (`Rovescia`, `Attivita.rovescia`) e ogni costruttore di `Attivita` (`claude::attivita_di_agenti`, `moduli::musica::attivita`, test di `arbitro.rs`, `pillola.rs`, `ponte`)

**Interfaces:**
- Consumes: `Riassunto`, `R1`, `Azione`, `Tono`, `riga`, `controlla` (`moduli/mod.rs`); `misura::accorcia`; `arbitro::{Attivita, Fatto}`.
- Produces:
  ```rust
  pub const AVVIA: &str = "focus.avvia";   pub const FERMA: &str = "focus.ferma";
  pub const PAUSA: &str = "focus.pausa";   pub const RIPRENDI: &str = "focus.riprendi";
  pub const PIU_CINQUE: &str = "focus.piu5"; pub const SCEGLI: &str = "focus.scegli";
  pub const INTERRUTTORE: &str = "focus.interruttore";      // riga = "blocca" | "solo_claude" | "musica"
  pub const MINUTI_MIN: u32 = 5; pub const MINUTI_MAX: u32 = 600; pub const PASSO_MINUTI: u32 = 5;
  pub const PASSO_FINE_MIN: u32 = 30;                       // Sonno, minuti dalla mezzanotte
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Modalita { Lavoro, Studio, Sonno, Gioco }
  impl Modalita { pub const TUTTE: [Modalita; 4]; pub fn id(self) -> &'static str; pub fn nome(self) -> &'static str;
                  pub fn da_id(id: &str) -> Option<Modalita>; pub fn icona(self) -> &'static str }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Durata { Minuti(u32), FinoAlle(u32) } // FinoAlle: minuti da 0:00
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub struct Regole { pub durata: Durata, pub blocca: bool, pub solo_claude: bool, pub musica: bool, pub nascondi: bool }
  pub fn predefinite(m: Modalita) -> Regole;                // tabella di spec §7.1
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Tempo { Corre { fine_ms: i64 }, Pausa { rimasto_ms: i64 } }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub struct Corsa { pub modalita: Modalita, pub regole: Regole, pub tempo: Tempo, pub durata_ms: i64 }
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Adesso { pub unix_ms: i64, pub locale: chrono::NaiveDateTime }
  pub fn avvia(m: Modalita, r: Regole, adesso: Adesso) -> Corsa;
  pub fn rimasto_ms(c: &Corsa, adesso_ms: i64) -> i64;      // ≥ 0
  pub fn finita(c: &Corsa, adesso_ms: i64) -> bool;
  pub fn pausa(c: Corsa, adesso_ms: i64) -> Corsa; pub fn riprendi(c: Corsa, adesso_ms: i64) -> Corsa;
  pub const TETTO_MS: i64 = 34 * 3_600_000;                // D7
  pub fn piu_cinque(c: Corsa, adesso_ms: i64) -> Corsa;     // +5 min, anche in pausa, mai oltre TETTO_MS
  pub fn ruota(r: Regole, scatti: i32) -> Regole;           // D8
  pub fn tempo_testo(ms: i64) -> String;                    // "42:10", "1:05:00", "0:59"
  pub fn ora_di_fine(c: &Corsa, adesso: Adesso) -> String;  // "15:42"
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
  pub struct Effetti { pub solo_claude: bool, pub pausa_musica: bool, pub ritirata: bool, pub guardiano: bool }
  pub fn effetti(r: &Regole, windows: bool) -> Effetti;     // fuori da Windows niente musica né guardiano
  pub fn riassunto(scelta: Modalita, regole: &Regole, corsa: Option<&Corsa>, adesso: Adesso) -> Riassunto;  // D9
  pub fn attivita(corsa: Option<&Corsa>, adesso: Adesso, ora: Instant) -> Option<Attivita>;   // modulo «focus», rovescia (D4)
  pub fn fatto(c: &Corsa, finito: Instant) -> Fatto;        // D12
  pub fn nome_parlato(corsa: &Corsa, adesso_ms: i64) -> String; // «Focus, Lavoro, mancano 42 minuti»
  pub fn sito_riassunto(nomi: &[&str]) -> String;           // «Blocca YouTube, TikTok +7» / «Blocca le distrazioni»
  ```
  G2.1 aggiunge il tipo `Rovescia` e il campo `Attivita.rovescia` in `arbitro.rs`, con `rovescia: None` in tutti i costruttori esistenti; il disegno nella pillola è di G2.3.

- [ ] **Step 1: test che falliscono** (`moduli::focus::test`)
  - `predefinite_come_la_spec`: Lavoro 50 min con blocca, solo_claude e musica; Studio 25; Sonno `FinoAlle(420)`, blocca e musica falsi; Gioco 120 con `nascondi`.
  - `corsa_conta_alla_rovescia`: Lavoro avviato a `t` → `rimasto_ms` a `t + 10 min` = 40 min; `finita` a `t + 50 min`, non a `t + 49:59`.
  - `pausa_ferma_il_tempo`: pausa a `t + 10 min`, ripresa a `t + 30 min` → fine a `t + 70 min`; `piu_cinque` in pausa aggiunge 5 min al rimasto.
  - `sonno_oltre_la_mezzanotte`: avvio alle 23:00 → fine alle 7:00 del giorno dopo (8 h); avvio alle 6:59 → 1 min; avvio alle 7:00 → 24 h.
  - `rotella_nei_limiti`: Lavoro 50 + 3 scatti = 65; 5 − 1 = 5; 600 + 1 = 600; Sonno 7:00 + 1 = 7:30, 23:30 + 1 = 23:30, 0:00 − 1 = 0:00.
  - `tempo_testo_breve`: 2 530 000 ms → «42:10»; 3 900 000 → «1:05:00»; 59 000 → «0:59»; negativo → «0:00».
  - `effetti_per_modalita_e_sistema`: Lavoro su Windows → solo_claude, guardiano, nessuna pausa musica, nessuna ritirata; Sonno → pausa_musica; Gioco → ritirata; Lavoro fuori da Windows → guardiano falso.
  - `testi_della_carta`: pronto «Focus pronto» / «Lavoro · 50 min» / azione `AVVIA` «Avvia»; Sonno pronto «Sonno · fino alle 7:00»; in corsa titolo «Lavoro», `sec` «fino alle 15:42», tono Attivo, azione `FERMA`; in pausa «In pausa · 42 min»; tutti `controlla("focus", …)` `Ok`.
  - `carte_senza_ridisegno_al_secondo` esteso al Focus: il riassunto in corsa è uguale a `t` e a `t + 59 s` (stesso minuto di fine) e non contiene «n:nn» oltre all'ora di fine.
  - `attivita_con_rovescia`: in corsa `rovescia == Some(Rovescia::Fino(ora + rimasto))`, `nome` «Lavoro», `resto` vuoto; in pausa `Rovescia::Fermo(rimasto)`, `resto` «in pausa»; nessuna corsa → `None`.
  - `fatto_alla_fine`: `fatto(&c, t)` → nome «Focus finito», resto «Lavoro», durata 50 min.
  - `riassunto_dei_siti`: `["YouTube","TikTok","Instagram"]` → «Blocca YouTube, TikTok +1»; `[]` → «Blocca le distrazioni».
- [ ] **Step 2: eseguirli e vederli fallire** — `cargo test -p assistente moduli::focus::test` → FAIL (modulo assente).
- [ ] **Step 3: implementare** le funzioni in `moduli/focus.rs`, il tipo `Rovescia` e il campo `Attivita.rovescia` (`None` ovunque); per `avvia` col Sonno, l'ora di fine è la prossima `FinoAlle` strettamente dopo `adesso.locale`, convertita in ms con la differenza in minuti (non con il fuso).
- [ ] **Step 4: tutta la suite verde** — `cargo test --workspace` e clippy → PASS.
- [ ] **Step 5: CHANGELOG («G2, Task 1») e commit** `feat(focus): il Focus come funzione pura (G2.1)`.

### Task G2.2: configurazione del Focus

**Files:**
- Modify: `crates/casa-core/src/config.rs` (`ConfigFocus`, campo `focus` in `Config`), `crates/assistente/src/moduli/focus.rs` (conversioni)
- Test: `mod test` di `casa-core/src/config.rs` e di `moduli/focus.rs`

**Interfaces:**
- Consumes: `Modalita`, `Regole`, `Durata`, `Corsa`, `Tempo` (G2.1).
- Produces:
  ```rust
  // casa-core/src/config.rs  (serde camelCase, default)
  pub struct ConfigFocus { pub scelta: String, pub modalita: Vec<ConfigModalita>, pub corsa: Option<ConfigCorsa> }
  pub struct ConfigModalita { pub id: String, pub minuti: Option<u32>, pub fino_alle: Option<u32>,
                              pub blocca: bool, pub solo_claude: bool, pub musica: bool }
  pub struct ConfigCorsa { pub id: String, pub fine_ms: Option<i64>, pub rimasto_ms: Option<i64>, pub durata_ms: i64,
                           pub blocca: bool, pub solo_claude: bool, pub musica: bool, pub minuti: Option<u32>, pub fino_alle: Option<u32> }
  // moduli/focus.rs
  pub fn regole_da_config(c: &ConfigFocus, m: Modalita) -> Regole;          // assente/strano → predefinite o limiti
  pub fn scelta_da_config(c: &ConfigFocus) -> Modalita;                     // sconosciuta → Lavoro
  pub fn corsa_da_config(c: &ConfigFocus, adesso_ms: i64) -> Option<Corsa>; // D7: finita o impossibile → None
  pub fn in_config(scelta: Modalita, regole: &[Regole; 4], corsa: Option<&Corsa>) -> ConfigFocus;
  ```
  Si salvano solo le modalità diverse dalle predefinite (come `fissato`: configurazione pulita).

- [ ] **Step 1: test che falliscono**
  - `config::test::focus_assente_vale_vuoto`: un JSON senza `focus` legge `ConfigFocus::default()`.
  - `focus::test::andata_e_ritorno`: `in_config` → `regole_da_config`/`scelta_da_config`/`corsa_da_config` restituiscono gli stessi valori (corsa che corre e corsa in pausa).
  - `focus::test::configurazione_strana_riportata_nei_limiti`: `minuti: 0` → 5, `100000` → 600, `fino_alle: 2000` → 1410, id sconosciuto → ignorato, `scelta: "boh"` → Lavoro, corsa con `fine_ms` e `rimasto_ms` entrambi assenti → `None`, `fine_ms` oltre adesso + 34 h + 1 min → `None`, un Sonno con 23 h 59 min rimasti → `Some`.
  - `focus::test::corsa_finita_non_riprende`: `fine_ms` < adesso → `None`.
  - `focus::test::predefinite_non_si_salvano`: `in_config` con le quattro predefinite → `modalita` vuoto.
- [ ] **Step 2: eseguirli e vederli fallire.**
- [ ] **Step 3: implementare** `ConfigFocus` (salvataggio atomico già di `ConfigStore::salva`) e le conversioni.
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G2, Task 2») e commit** `feat(focus): la configurazione del Focus (G2.2)`.

### Task G2.3: il Focus nel ponte, nella carta e nella pillola

**Files:**
- Create: `crates/assistente/src/ponte/con_focus.rs`
- Modify:
  - `crates/assistente/src/moduli/mod.rs` (`FOCUS`, `disponibili()`), `moduli/modulo.rs` (`spegnibile`, `descrizione`, D3: `fatti`, `fatti_visti`);
  - `crates/assistente/src/arbitro.rs:93-140` (`scegli`: parametro `passa`, D25), `crates/assistente/src/ponte.rs:1510-1525` (`scegli_pillola` passa `Some("focus")` con una corsa);
  - `crates/assistente/src/ponte/con_claude.rs:1379-1427` (`attivita_e_fatti` e `segna_visti_i_fatti` coi moduli vivi), `ponte/con_moduli.rs:88-154, 599` (azioni della carta `("focus", AVVIA | FERMA)`, `cambia_modulo_attivo`, sveglia: effetti applicati **dopo** il prestito, D26);
  - `crates/assistente/src/pillola.rs` (`cronometro`, `nome_parlato`, `prossimo_ridisegno` con `rovescia`);
  - `crates/assistente/src/sistema/servizi.rs:441` (`controlla` chiama `ponte.focus_controlla_fine()`, D27);
  - `crates/assistente/src/main.rs`: `ponte.avvia_focus()` **dopo** `sistema::servizi::avvia` (riga 182, perché gli effetti di una corsa ripresa trovino i servizi); all'uscita `ponte.focus_all_uscita()` **prima** di `sistema::servizi::spegni()` (riga 223).
- Test: `mod test` di `con_focus.rs`, `modulo.rs`, `registro.rs`, `arbitro.rs`, `pillola.rs`; `test_ui.rs`. I test che oggi usano `disponibili()` per dire «i quattro di F1» passano a `di_f1()`; quelli che contano i moduli di questo sistema si aggiornano (fuori da Windows ora sono 5, quindi due righe in Griglia).

**Interfaces:**
- Consumes: tutto G2.1–G2.2; `Modulo`, `attivo`, `con_attivo` (G1); `arma_sveglia_moduli`, `moduli_aggiorna`, `aggiorna_umore_a` (ponte).
- Produces:
  ```rust
  // moduli/modulo.rs (D3)
  fn fatti(&self, _ora: Instant) -> Vec<Fatto> { Vec::new() }
  fn fatti_visti(&mut self) {}
  // arbitro.rs (D25)
  pub fn scegli(&mut self, attese: &Attese, attivita: &[Attivita], fatti: &[Fatto], ordine: &[&'static str],
                non_disturbare: bool, passa: Option<&str>, ora: Instant) -> Mostra;
  // ponte/con_focus.rs
  pub type Orologio = Box<dyn Fn() -> focus::Adesso>;
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum CambioEffetto { NonDisturbare(bool), PausaMusica, Ritirata(bool), Guardiano(bool) }
  pub trait EffettiFocus {                         // vincolo a: nei test un finto che annota; lo tiene il ponte
      fn non_disturbare(&self, acceso: bool);
      fn pausa_musica(&self);
      fn ritirata(&self, acceso: bool);
      fn guardiano(&self, acceso: bool);
  }
  pub struct ModuloFocus { /* orologio, scelta, regole: [Regole; 4], corsa, accesi: Effetti, coda: Vec<CambioEffetto>, fatto */ }
  impl ModuloFocus {
      pub fn nuovo(config: &ConfigFocus, orologio: Orologio) -> ModuloFocus;
      pub fn corsa(&self) -> Option<&Corsa>; pub fn scelta(&self) -> Modalita; pub fn regole(&self, m: Modalita) -> Regole;
      pub fn esegui(&mut self, azione: &str, riga: &str) -> bool;   // AVVIA, FERMA, PAUSA, RIPRENDI, PIU_CINQUE, SCEGLI, INTERRUTTORE
      pub fn ruota(&mut self, scatti: i32);                          // D8, solo da fermo
      pub fn controlla_fine(&mut self, ora: Instant) -> bool;        // vero se è appena finita (fatto + effetti in coda da togliere)
      pub fn in_config(&self) -> ConfigFocus;
      pub fn prendi_effetti(&mut self) -> Vec<CambioEffetto>;        // D26: la coda, svuotata
      fn togli_effetti(&mut self);                                   // T4: mette in coda lo spegnimento di ciò che è acceso
  }
  impl Modulo for ModuloFocus { /* avvia: in coda gli effetti di una corsa ripresa (D7, senza pausa musica);
                                   ferma: D14; riassunto, azione (= esegui con riga ""), attivita, prossimo_cambio = fine, fatti, fatti_visti */ }
  impl Ponte {
      pub fn avvia_focus(&self);                                     // da main, con EffettiIsola (G2.4) e orologio vero
      pub fn focus_esegui(&self, azione: &str, riga: &str);          // carta e pagina; salva in config se cambia
      pub fn focus_ruota(&self, scatti: i32);
      pub fn focus_controlla_fine(&self);                            // dal controllo da 5 s dei servizi; nulla senza corsa
      pub fn focus_all_uscita(&self);                                // effetti tolti, corsa tenuta su disco
      pub(super) fn focus_applica_effetti(&self);                    // D26: svuota la coda fuori da ogni prestito di `moduli_vivi`
      #[cfg(test)] pub(crate) fn con_focus(&self, adesso: Rc<Cell<focus::Adesso>>) -> Rc<RefCell<Vec<String>>>;
  }
  ```
  `sveglia_moduli_scattata_alle` chiama `controlla_fine` del Focus prima di aggiornare carte e pillola. Ogni percorso che tocca il Focus dentro `moduli_vivi.borrow_mut()` (azione della carta, `avvia_o_ferma`, sveglia, controllo da 5 s) chiama `focus_applica_effetti()` **dopo** aver lasciato il prestito.

- [ ] **Step 1: test che falliscono**
  - `modulo::test::spegnibili_solo_i_nuovi` **aggiornato**: `spegnibile("focus")` e `spegnibile("musica")` veri; F1 falsi.
  - `modulo::test::interruttori_dei_moduli_spegnibili` **aggiornato**: su Windows [focus, musica] nell'ordine predefinito; altrove [focus]; descrizione del Focus «Timer e modalità per concentrarti.».
  - `test_ui::interruttore_musica_in_isola` **aggiornato** → `interruttori_in_isola`: il gruppo «MODULI» c'è su tutti i sistemi, con «Focus» (e «Musica» solo su Windows).
  - `registro::test::focus_entra_dopo_agenti`: config salvata `[agenti, musica, casa, pc, collegamenti]` → ordine con `focus` subito dopo `agenti`; config `[collegamenti, claude, casa, pc]` → `[collegamenti, agenti, focus, …]`.
  - `registro::test::dock_con_focus` (spec §6, limite di 6): coi moduli di Windows le schede del dock sono Agenti, Focus, Casa, PC, Collegamenti (5: la Musica non ha pagina); F6 non serve ancora.
  - `arbitro::test::focus_passa_col_non_disturbare` (D25): `non_disturbare: true`, `passa: Some("focus")`, attività di Focus e Musica → `Mostra::Attivita { id: focus, altre: [musica] }`; un'attenzione nuova o un fatto di Agenti → non si allargano; `passa: None` → riposo come oggi; un bloccante vince sempre.
  - `con_focus::test::avvio_dalla_carta`: `azione_modulo("focus", AVVIA)` → carta «Lavoro» / «fino alle HH:MM», pillola in attività Focus, finto effetti `["non_disturbare true", "guardiano true"]` (Lavoro su Windows; fuori solo il primo), corsa salvata in configurazione.
  - `con_focus::test::timer_visibile_col_suo_non_disturbare` (D25): ponte di prova con `non_disturbare(true)` (la fonte del Focus accesa davvero) e Lavoro in corsa → la pillola mostra l'attività del Focus.
  - `con_focus::test::fine_naturale_col_fatto`: a fine corsa la sveglia singola scatta → pillola `Mostra::Fatto` con id «focus», effetti `… false`, carta «Focus pronto», `corsa` assente dalla configurazione.
  - `con_focus::test::ferma_senza_fatto`: `FERMA` → nessun fatto, effetti spenti.
  - `con_focus::test::corsa_ripresa_dopo_il_riavvio`: config con `fine_ms` fra 20 min (modalità Sonno) → `ModuloFocus::nuovo` + `avvia` → corsa con 20 min, effetti `non_disturbare true` **senza** `pausa_musica`.
  - `con_focus::test::finita_a_isola_chiusa_senza_fatto`: config con `fine_ms` passata → «Focus pronto», nessun fatto, nessun effetto.
  - `con_focus::test::spegnere_il_focus_ferma_la_corsa`: in corsa, `cambia_modulo_attivo("focus", false)` → effetti spenti, corsa tolta dalla configurazione, niente attività né carta.
  - `con_focus::test::sveglia_dopo_la_sospensione` (D27): orologio finto oltre la fine di 2 h e **nessuna** sveglia scattata → `focus_controlla_fine()` (il percorso del controllo da 5 s) chiude la corsa con un fatto; una seconda chiamata non ne fa un altro.
  - `con_focus::test::claude_prima_del_focus` e `focus_prima_della_musica`: con l'ordine predefinito la pillola mostra Claude con «+1» sul Focus, e il Focus con «+1» sulla Musica che suona.
  - `pillola::test::rovescia_nel_cronometro`: `Rovescia::Fino(t + 42:10)` a `t` → «42:10»; `Fermo(42 min)` → «42:00» e `prossimo_ridisegno` = `None`; `Fino` e pillola visibile → 1 s; Narrator «Focus, Lavoro, mancano 42 minuti».
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare**:
  - `FOCUS` in `disponibili()`, il contratto esteso, `passa` nell'arbitro (le chiamate esistenti ricevono `None` senza cambiare asserzioni).
  - `ModuloFocus` accende gli effetti secondo `focus::effetti` e li annota in `accesi`, così `togli_effetti` mette in coda lo spegnimento solo di quelli. La pausa della musica entra in coda solo all'avvio vero (non in `avvia` dopo un riavvio).
  - `ModuloFocus` non tocca mai il ponte: il ponte svuota la coda e chiama `EffettiFocus`.
  - Ogni cambio salva `in_config()` con `casa.aggiorna_config`; la fine arriva con la sveglia singola via `prossimo_cambio` e, come riserva, col controllo da 5 s.
  - La carta si riscrive solo ad avvio, pausa, +5, stop, fine e cambio di scelta o di regole.
  - In produzione l'orologio è `chrono::Local::now()`; `EffettiIsola` arriva in G2.4 (qui il ponte usa un `EffettiNulli` provvisorio, tolto in G2.4).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G2, Task 3») e commit** `feat(focus): il Focus nel ponte, nella carta e nella pillola (G2.3)`.

### Task G2.4: gli effetti veri delle modalità

**Files:**
- Modify:
  - `crates/assistente/src/sistema/non_disturbare.rs` (fonte `focus`), `sistema/ritirata.rs` (`per_focus`), `sistema/servizi.rs` (`focus_non_disturbare`, `focus_ritirata`);
  - `crates/assistente/src/sistema/media.rs` (`ComandoMedia::Pausa`, `TryPauseAsync`, documentazione in testa), `ponte/con_musica.rs` (`Ponte::musica_pausa`: solo se `Suona`);
  - `crates/assistente/src/ponte/con_focus.rs` (`EffettiIsola`, via `EffettiNulli`).
- Test: `mod test` di `non_disturbare.rs`, `ritirata.rs`, `media.rs` (parte pura), `con_musica.rs`, `con_focus.rs`

**Interfaces:**
- Consumes: `EffettiFocus` (G2.3), `ServizioMedia` e il suo finto (G1.4).
- Produces:
  ```rust
  impl NonDisturbare { pub fn da_focus(&mut self, acceso: bool); }      // attivo() = manuale || windows || schermo_intero || focus
  impl Ritirata { pub fn per_focus(&mut self, acceso: bool); }          // attiva() = attiva || per_focus; esci() e commuta() da attiva spengono entrambe
  pub fn focus_non_disturbare(acceso: bool);  pub fn focus_ritirata(acceso: bool);   // sistema::servizi
  pub enum ComandoMedia { AvviaPausa, Pausa, Ferma }
  impl Ponte { pub(crate) fn musica_pausa(&self); }                     // ComandoMedia::Pausa solo se il brano suona
  pub struct EffettiIsola;  impl EffettiFocus for EffettiIsola { /* servizi + ponte; guardiano: nulla fino a G3 (D11) */ }
  ```

- [ ] **Step 1: leggere la documentazione** e citarla in `sistema/media.rs`: `GlobalSystemMediaTransportControlsSession.TryPauseAsync` (cosa restituisce se la sessione non accetta la pausa).
- [ ] **Step 2: test che falliscono**
  - `non_disturbare::test::fonte_del_focus`: `da_focus(true)` → attivo; con manuale acceso, `da_focus(false)` lascia attivo e `manuale()` vero.
  - `ritirata::test::ritirata_del_focus`: `per_focus(true)` → attiva; `per_focus(false)` dopo una `commuta()` manuale → resta attiva; un bloccante (`arriva(Bloccante)`) spegne anche `per_focus`; il mouse sulla linea 450 ms idem; «Mostra» del menu (`commuta()` a ritirata attiva solo per il Focus) fa tornare la pillola e spegne `per_focus`.
  - `con_musica::test::pausa_solo_se_suona`: lettura «suona» → `musica_pausa()` manda `Pausa` al finto; in pausa o senza sessione non manda nulla; Musica spenta → nulla.
  - `con_focus::test::stop_rimette_com_era`: Gioco avviato → finto `["non_disturbare true", "ritirata true"]`; Stop → `["non_disturbare false", "ritirata false"]` e nient'altro: si spegne solo la fonte del Focus. Che il manuale resti acceso lo provano `fonte_del_focus` e `ritirata_del_focus` sulle fonti stesse.
  - `con_focus::test::effetti_fuori_dal_prestito` (D26): `EffettiIsola` vero (servizi assenti nei test: le loro funzioni non fanno nulla) e la Musica finta che suona; Sonno avviato da `azione_modulo`, fermato da `cambia_modulo_attivo("focus", false)` e una seconda corsa finita dalla sveglia → nessun panico per `RefCell` già in prestito, il finto media annota `Pausa` una volta.
  - `con_focus::test::uscita_toglie_gli_effetti`: in corsa, `focus_all_uscita()` → finto `["… false"]` per ogni effetto acceso, corsa ancora nella configurazione.
  - `con_focus::test::sonno_mette_in_pausa_la_musica`: Musica che suona (finto) + Sonno avviato → il finto media annota `Pausa`; Stop → nessun `AvviaPausa` (la musica non riparte).
- [ ] **Step 3: vederli fallire, poi implementare.** `servizi::focus_*` aggiornano la fonte e chiamano gli stessi `ponte.non_disturbare(..)`/`applica` di oggi; la ritirata del Gioco usa lo stesso percorso del menu (linea in alto, uscita del bloccante già garantita da `Ritirata::arriva`).
- [ ] **Step 4: suite e clippy verdi sui tre sistemi.**
- [ ] **Step 5: CHANGELOG («G2, Task 4») e commit** `feat(focus): Non disturbare, ritirata e pausa della musica delle modalità (G2.4)`.

### Task G2.5: la pagina Focus

**Files:**
- Modify:
  - `crates/assistente/ui/voci.slint` (`DettaglioValoreUi`, `PulsanteDettaglioUi`, `InterruttoreDettaglioUi`), `ui/impianti/elenco_dettaglio.slint` (`DettaglioValore`, `dettaglio-valore`);
  - `crates/assistente/ui/pannello.slint` (vista `"focus"`, `elenco-modulo`, callback `ruota-valore(string, int)`, tasti), `ui/interfaccia.slint` (esporta i tipi);
  - `crates/assistente/src/moduli/focus.rs` (righe e dettaglio puri), `src/ponte/con_pagine.rs` (`vista_pagina("focus")`, `scrivi_pagina_focus`), `src/ponte/con_focus.rs` (timer della pagina, D13), `src/ponte/con_moduli.rs:617` (`azione_pagina("focus", …)`).
- Test: `mod test` di `moduli/focus.rs` e `con_focus.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: `ModuloFocus` (G2.3), `RigaModuloUi`, `ImpiantoElencoDettaglio`, `azione-pagina` (esistenti).
- Produces:
  ```rust
  // moduli/focus.rs
  pub struct DettaglioFocus { pub valore: String, pub narratore_valore: String, pub sotto: String, pub ruotabile: bool,
                              pub pulsanti: Vec<(&'static str, String, bool)>,        // (id, testo, primario) ≤ 3
                              pub interruttori: Vec<(&'static str, &'static str, String, bool, bool)>, // (id, icona, testo, acceso, attivo) ≤ 3
                              pub nota: String }
  pub fn righe_pagina(scelta: Modalita, corsa: Option<&Corsa>) -> Vec<RigaModuloUi>;     // 4 righe, id = Modalita::id
  pub fn dettaglio(scelta: Modalita, r: &Regole, corsa: Option<&Corsa>, adesso: Adesso, windows: bool, siti: &[&str]) -> DettaglioFocus;
  /// Ordine di Tab nel dettaglio: valore (se ruotabile), pulsanti, interruttori attivi.
  pub fn ordine_dettaglio(d: &DettaglioFocus) -> Vec<i32>;  // 0 = valore, 10+i pulsanti, 20+i interruttori
  ```
  In Slint: `DettaglioValoreUi { valore, narratore-valore, sotto, ruotabile: bool, pulsanti: [PulsanteDettaglioUi], interruttori: [InterruttoreDettaglioUi], nota }`; proprietà del pannello `focus-dettaglio: DettaglioValoreUi`, `elenco-modulo: string`, `in-out property <int> dettaglio-fuoco`; la scelta di una riga a vista `"focus"` chiama `azione-pagina("focus", "focus.scegli", <id>)`; un pulsante `azione-pagina("focus", <id>, "")`; un interruttore `azione-pagina("focus", "focus.interruttore", <id>)`; rotella o ↑/↓ sul valore `ruota-valore("focus", ±n)`.

- [ ] **Step 1: test che falliscono**
  - `focus::test::dettaglio_da_fermo`: Lavoro pronto su Windows → valore «50:00», ruotabile, pulsanti `[(AVVIA, "Avvia", true)]`, tre interruttori attivi (blocca, solo_claude, musica); fuori da Windows solo `solo_claude`.
  - `focus::test::dettaglio_in_corsa`: valore = rimasto, `sotto` «fino alle 15:42», non ruotabile, pulsanti Pausa (primario), «+5 min», Ferma; interruttori presenti ma non attivi; in pausa «Riprendi».
  - `focus::test::dettaglio_di_gioco_e_sonno`: nota «La pillola si ritira finché dura»; Sonno: valore «7:00», narratore «Sonno, fino alle 7:00, usa su e giù per cambiare».
  - `focus::test::ordine_di_tab_del_dettaglio`: fermo → `[0, 10, 20, 21, 22]`; in corsa → `[10, 11, 12]`.
  - `con_focus::test::timer_della_pagina_solo_se_serve`: pagina aperta e corsa che corre → timer da 1 s acceso; in pausa, pagina chiusa o pannello chiuso → fermo; a riposo nessun timer.
  - `con_focus::test::scegli_e_ruota_si_salvano`: `focus.scegli studio` + `ruota(+2)` → la configurazione ha `scelta: "studio"` e Studio a 35 min; in corsa `ruota` non cambia nulla.
  - `test_ui::pagina_focus_elenco_e_dettaglio`: vista `"focus"` → 4 righe a sinistra (Lavoro scelta), a destra valore mono, «Avvia» e tre righe-interruttore (`accessible-role: switch`, `accessible-checked`); il valore ha `accessible-role: spinbox` e un nome per Narrator.
  - `test_ui::tab_nella_pagina_focus`: Tab dalla riga scelta → valore → «Avvia» → interruttori; ↑ sul valore → `ruota-valore("focus", 1)`; clic su una riga → `azione-pagina focus focus.scegli studio`.
  - `test_ui::agenti_e_focus_non_si_mescolano`: con le righe del Focus scritte e la vista `"agenti"` nessuna riga del Focus si vede (`elenco-modulo`).
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare** `DettaglioValore` (valore mono 40 a sinistra in alto, pulsanti a destra alla stessa quota, righe-interruttore alte 40 col filo come in `misure.slint`, nota 12 tenue; pool fisso di 1 + 3 + 3 bersagli), le funzioni pure, la vista nel pannello e la scrittura della pagina solo a pagina aperta (`aggiorna_modello`, `scrivi_se_cambia`); il valore che corre si riscrive al tick del timer della pagina.
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G2, Task 5») e commit** `feat(focus): la pagina Focus su Elenco + dettaglio (G2.5)`.

### Task G2.6: chiusura di G2

- [ ] **Step 1: revisione finale (Opus)** sul diff `03a7358..HEAD` contro la spec (§6, §7, §9) e questo piano, compreso il modello delle minacce (T4, T11); **una sola ondata** di correzione in commit separati; ri-revisione delle sole correzioni.
- [ ] **Step 2: misure a riposo** contro l'exe di `750b211` (vincolo b: target pulita o separata per ciascun exe), metodo e soglie delle Global Constraints. Varianti:
  - partenza `{}`;
  - G2 col Focus acceso e fermo `{}`;
  - G2 col Focus spento.
  Dato a parte, senza soglia: il Focus in corsa (corsa Lavoro scritta in `assistente.json`, senza blocca né pausa della musica), pannello chiuso, con la pillola che mostra il conto alla rovescia. Esiti nel CHANGELOG («G2, chiusura»).
- [ ] **Step 3: test finale**: aggiungere a `docs/superpowers/test-finale-isola.md` la sezione «G2 — Focus», con «Da provare» (le quattro modalità; carta e pillola; pagina con rotella e tastiera; Narrator; Pausa, +5 min, Ferma; fine col «fatto»; riavvio a corsa in corso; Gioco con la ritirata e il permesso che la fa uscire; Sonno con la musica in pausa che non riparte; Focus spento a corsa in corso), «Da decidere» (numeri della corsa visibile) e «Decisioni prese a nome di Paolo» (D1–D14 e D25–D27, più le decisioni dei task).
- [ ] **Step 4: commit** `docs(g2): chiusura della fetta Focus` (CHANGELOG + test finale). Niente prova dal vivo, niente push.

---

## G3 · guardiano

### Task G3.0: prova di misura del velo (da buttare) — **si ferma se la soglia non è rispettata**

**Files:**
- Create (fuori dal repo, in scratchpad): `…\scratchpad\prova-velo\` (piccolo crate Slint con lo stesso `Cargo.lock` di Slint 1.18.1, renderer Skia software); niente nel repo tranne il riepilogo nel CHANGELOG.

**Interfaces:** nessuna (spike).

**Soglia (spec §8.2):** **ritorno** ≤ partenza + 0,2 MB entro 5 s dalla chiusura del velo, sia dopo la **prima** apertura sia dopo la **quarta** (per distinguere il costo del primo uso da una perdita; il velo della ricerca di F5 lasciò +1,69 MB al primo uso). Il **picco** e la CPU durante il velo **si riportano** con i numeri, senza soglia.

- [ ] **Step 1: costruire lo spike**: una finestra «isola finta» a riposo (pillola 116 × 32) e il velo di spec §8.1 (fondo scuro, card 420 col cerchio del respiro animato e due pulsanti), creato su richiesta e distrutto alla chiusura (come sarà in G3.4). Variante **A** = velo Slint a schermo intero; variante **B** = finestra Win32 a tinta unita con alfa costante (`WS_EX_LAYERED`, `SetLayeredWindowAttributes`, nessuna resa Skia) + card Slint 420 × 440 al centro (D16). Entrambe invisibili e trasparenti ai clic (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`, alfa 0) per la misura automatica: mai coprire il desktop né rubare il primo piano.
- [ ] **Step 2: validare il surrogato** prima di fidarsi dei numeri:
  - con `GetClientRect` l'area client del velo invisibile è davvero quella chiesta (monitor vero e 3840 × 2160, anche se il monitor è più piccolo);
  - con `Window::set_rendering_notifier` (`AfterRendering`) si contano i fotogrammi disegnati durante il respiro: devono essere > 0 e paragonabili a quelli di un velo di confronto alla stessa misura ma piccolo e visibile in un angolo dello schermo dell'agente (200 × 200, alfa pieno, 3 s).

  Se i fotogrammi non si disegnano, o l'area è tagliata, l'esito è **«misura non valida»**: si porta a Paolo con la proposta di una corsa visibile (col suo sì), e G3 non prosegue.
- [ ] **Step 3: misurare** con `tools\misura.ps1` (memoria privata, CPU normalizzata), 4 corse per variante: riposo 20 s → velo aperto 10 s (respiro in corso) → chiuso → 10 s; ripetere quattro aperture nella stessa istanza; sul monitor vero e a 3840 × 2160 (finestra di quella misura anche se il monitor è più piccolo).
- [ ] **Step 4 (solo col sì esplicito di Paolo, altrimenti si salta e va nel test finale):** un programma a parte con velo **visibile** che si chiude da solo dopo 5 s ed esce con Esc. Si apre un browser con una pagina vuota e si controlla se `GetForegroundWindow()` diventa il velo (D17).
- [ ] **Step 5: esito nel CHANGELOG** («G3, Task 0: prova di misura del velo»), con la tabella di riposo, picco, CPU e ritorno dopo la 1ª e la 4ª apertura, per A e B, sul monitor vero e a 4K. Lo spike non entra nel repo. Commit `docs(g3): esito della prova di misura del velo`.
- [ ] **Step 6: cancello.**
  - Surrogato valido e ritorno rispettato in A → si prosegue con G3.1.
  - Misura non valida (Step 2) → **punto di arresto di Paolo**, come sotto.
  - **Ritorno NON rispettato in A → PUNTO DI ARRESTO DI PAOLO.** Non è una decisione del coordinatore: l'esecuzione di G3 si ferma e il coordinatore porta a Paolo i numeri e le tre strade:
    - (A) velo Slint a schermo intero comunque;
    - (B) velo Win32 a tinta unita + card Slint, misurato nello stesso giro;
    - (C) card nella pillola senza velo (l'alternativa scartata in spec §8.2).

    G3 riprende solo dopo la scelta di Paolo, con G3.4 adattato a quella scelta.

### Task G3.1: il guardiano come funzione pura

**Files:**
- Create: `crates/assistente/src/moduli/guardiano.rs` (con `mod test`)
- Modify: `crates/assistente/src/moduli/mod.rs` (`pub mod guardiano;`), `crates/casa-core/src/config.rs` (`ConfigGuardiano`, `ConfigOggi` dentro `ConfigFocus`)

**Interfaces:**
- Produces:
  ```rust
  pub const NON_RICHIEDERE: Duration = Duration::from_millis(2500);
  pub const VELO_MASSIMO: Duration = Duration::from_secs(120);              // D18
  pub const RESPIRI: [u32; 3] = [3, 5, 10]; pub const PERMESSI_MIN: [u32; 3] = [5, 15, 30];
  pub struct Sito { pub id: &'static str, pub nome: &'static str }
  pub const SITI: [Sito; 9];                                                // youtube … discord (spec §8.1)
  pub struct Finestra { pub hwnd: isize, pub pid: u32, pub exe: String, pub titolo: String }   // solo in memoria
  #[derive(Debug, Clone, PartialEq, Eq)] pub struct Voce { pub id: String, pub nome: String }  // «youtube»/«YouTube», «parola:serie»/«Serie»
  pub fn e_browser(exe: &str) -> bool;
  pub fn titolo_senza_browser(titolo: &str) -> &str;
  pub fn corrisponde(f: &Finestra, siti: &[&str], parole: &[String]) -> Option<Voce>;
  pub fn parole(testo: &str) -> (Vec<String>, bool);                        // D21: (parole valide, qualcuna ignorata)
  #[derive(Debug, Clone, PartialEq)] pub enum Decisione { Niente, Apri { voce: Voce, finestra: Finestra } }
  pub struct Guardiano { /* acceso_sempre, acceso_focus, siti, parole, respiro, permesso, aperta: Option<(Voce, Finestra, Instant)>,
                           chiesto: HashMap<String, Instant>, permessi: HashMap<String, Instant> */ }
  impl Guardiano {
      pub fn da_config(c: &ConfigGuardiano) -> Guardiano;
      pub fn acceso(&self) -> bool;                                          // sempre || focus
      pub fn imposta_focus(&mut self, acceso: bool);
      pub fn davanti(&mut self, f: Finestra, bloccante: bool, ora: Instant) -> Decisione;
      pub fn indietro(&mut self) -> Option<Finestra>;                       // da ridurre a icona
      pub fn comunque(&mut self, ora: Instant) -> bool;                     // vero solo dopo il respiro
      pub fn chiudi_senza_scelta(&mut self);                                // permesso, VELO_MASSIMO
      pub fn respiro_finito(&self, ora: Instant) -> bool;
      pub fn scadenza(&self, ora: Instant) -> Option<Duration>;             // VELO_MASSIMO o fine del respiro
  }
  // conteggi (D20)
  pub fn conta(oggi: &mut ConfigOggi, data: &str, cosa: Conteggio);         // Fermata | Indietro | Comunque
  pub fn conteggi_di(oggi: &ConfigOggi, data: &str) -> (u32, u32, u32);
  pub fn riga_conteggi(fermate: u32, indietro: u32, comunque: u32) -> Option<String>;
  // casa-core
  pub struct ConfigGuardiano { pub sempre: bool, pub siti: Option<Vec<String>>, pub parole: String, pub respiro: u32, pub permesso_min: u32 }
  pub struct ConfigOggi { pub data: String, pub fermate: u32, pub indietro: u32, pub comunque: u32 }
  ```
  `siti: None` = tutti i siti della lista (default); `respiro` e `permesso_min` fuori dai valori ammessi → 5.

- [ ] **Step 1: test che falliscono** (`moduli::guardiano::test`)
  - `sito_solo_nel_browser`: `chrome.exe`, «YouTube - Google Chrome» → YouTube; `notepad.exe` con «youtube.txt - Blocco note» → nessuna voce.
  - `app_dal_programma`: `Discord.exe` (titolo qualunque) → Discord; `netflix.exe` → Netflix.
  - `x_solo_dal_suffisso`: «Home / X - Microsoft Edge» → X; «Xbox - Microsoft Edge» → niente; «twitter» nel titolo → X.
  - `nome_del_browser_tolto`: «Reddit — Mozilla Firefox» → si confronta «Reddit»; un sito che si chiama come il browser non scatta dal suffisso.
  - `parole_dell_utente`: `parole("serie, a, ,tv ")` → `(["serie","tv"], true)`; «serie» trova «Serie A - Chrome» nel titolo del browser e `serie.exe` nel programma; 25 parole → al più 20, `true`.
  - `non_chiede_due_volte_entro_due_secondi_e_mezzo`: due `davanti` uguali a 1 s → la seconda `Niente`; a 2,6 s dopo la chiusura → `Apri`.
  - `apri_comunque_vale_per_minuti`: `comunque` prima della fine del respiro → falso; dopo → vero; la stessa voce fino a 5 min dopo → `Niente`; a 5 min + 1 s → `Apri`.
  - `mai_col_permesso`: `davanti(.., bloccante: true, ..)` → `Niente`; con un velo aperto `chiudi_senza_scelta` → nessun conteggio, la voce si può richiedere subito.
  - `spento_non_guarda`: sempre falso e focus falso → `Niente` per ogni finestra.
  - `conteggi_azzerati_al_cambio_di_giorno`: conta al 15/12, poi al 16/12 → (1, 0, 0) del 16; `conteggi_di` del 15 letti il 16 → (0, 0, 0); `riga_conteggi(3, 2, 0)` → «Oggi: 3 fermate · 2 volte indietro»; `(1, 1, 1)` → «Oggi: 1 fermata · 1 volta indietro · 1 aperta comunque» (singolari); `(0, …)` → `None`.
  - `config::test::guardiano_assente_vale_predefinito`: JSON senza `guardiano` → `sempre: false`, `siti: None`, `respiro: 5`, `permesso_min: 5`; `respiro: 7` → 5.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare** (stringhe confrontate in minuscolo; niente `regex`, nessun crate nuovo).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G3, Task 1») e commit** `feat(guardiano): il guardiano come funzione pura (G3.1)`.

### Task G3.2: la finestra davanti e la riduzione a icona

**Files:**
- Modify: `crates/assistente/src/sistema/primo_piano.rs` (titolo, gancio dei titoli D15, riduzione D23), `sistema/servizi.rs` (consegna al ponte solo a guardiano acceso)
- Test: `mod test` di `primo_piano.rs`

**Interfaces:**
- Consumes: `guardiano::Finestra` (G3.1), `exe_della_finestra` (oggi privata).
- Produces:
  ```rust
  pub trait FinestraDavanti { fn leggi(&self) -> Option<Finestra>; }        // vincolo a: finto nei test
  pub trait RiduciFinestra { fn riduci(&self, f: &Finestra) -> bool; }
  #[cfg(windows)] pub struct DavantiVera; #[cfg(windows)] pub struct RiduciVera;
  pub fn esclusa(classe: &str, pid: u32, mio_pid: u32) -> bool;              // shell e isola (parte pura)
  pub fn ancora_lei(f: &Finestra, pid_ora: Option<u32>, exe_ora: Option<&str>) -> bool;  // D23 (parte pura)
  #[cfg(windows)] pub fn segui_titoli(acceso: bool);                         // D15: gancio NAMECHANGE sul processo davanti
  ```
  `al_cambio` resta `fn()`: chi ascolta poi chiede `FinestraDavanti::leggi()`.

- [ ] **Step 1: leggere la documentazione** e citarla in testa: `GetForegroundWindow`, `GetWindowTextW`/`GetWindowTextLengthW`, `GetClassNameW`, `GetWindowThreadProcessId`, `IsWindow`, `ShowWindow` (`SW_MINIMIZE`; cosa succede con una finestra di un processo elevato, UIPI), `SetWinEventHook` con `EVENT_OBJECT_NAMECHANGE` e `idProcess` (`OBJID_WINDOW`, `CHILDID_SELF`), `UnhookWinEvent`.
- [ ] **Step 2: test che falliscono**
  - `finestre_escluse`: `esclusa("Shell_TrayWnd", 10, 99)`, `("Progman",…)`, `("WorkerW",…)`, `("Shell_SecondaryTrayWnd",…)` veri; pid uguale a `mio_pid` vero; `("Chrome_WidgetWin_1", 10, 99)` falso.
  - `riduce_solo_se_e_ancora_lei`: stessa finestra, stesso pid ed exe → vero; pid diverso o exe diverso (hwnd riusato) o finestra sparita (`None`) → falso.
  - `il_gancio_dei_titoli_si_mette_e_si_toglie` (solo Windows, come `il_gancio_si_installa_e_si_toglie`): `segui_titoli(true)` due volte → un solo gancio; `segui_titoli(false)` lo toglie.
- [ ] **Step 3: vederli fallire, poi implementare.** La callback NAMECHANGE scarta tutto ciò che non è `OBJID_WINDOW`/`CHILDID_SELF` della finestra davanti e chiama lo stesso `al_cambio`. Il gancio si rimette sul processo nuovo a ogni cambio di primo piano, solo mentre `segui_titoli(true)`. Il titolo si legge solo dentro `DavantiVera::leggi` e non si scrive mai altrove.
- [ ] **Step 4: suite e clippy verdi sui tre sistemi** (fuori da Windows solo le parti pure, usate dai test).
- [ ] **Step 5: CHANGELOG («G3, Task 2») e commit** `feat(guardiano): la finestra davanti, i suoi titoli e la riduzione a icona (G3.2)`.

### Task G3.3: il guardiano nel ponte

**Files:**
- Create: `crates/assistente/src/ponte/con_guardiano.rs`
- Modify: `crates/assistente/src/ponte/con_focus.rs` (`EffettiIsola::guardiano` → `Ponte::guardiano_da_focus`), `src/ponte.rs` (stato; all'arrivo di un bloccante → `velo_chiudi_senza_scelta`; quando l'ultimo bloccante è risolto → `guardiano_davanti()`), `src/moduli/focus.rs` + `ponte/con_pagine.rs` (riga dei conteggi nel dettaglio, D20; siti accesi in «Blocca…»), `src/sistema/servizi.rs` (`primo_piano_cambiato` → `ponte.guardiano_davanti()`)
- Test: `mod test` di `con_guardiano.rs`

**Interfaces:**
- Consumes: `Guardiano`, `Decisione`, `conta`, `riga_conteggi` (G3.1); `FinestraDavanti`, `RiduciFinestra`, `segui_titoli` (G3.2); `ModuloFocus` (G2).
- Produces:
  ```rust
  pub trait MostraVelo {                                       // vincolo a: finto nei test; vero in G3.4
      fn apri(&self, nome: &str, finestra: &Finestra, respiro: Duration);
      fn respiro_finito(&self);                                // abilita «Apri comunque»
      fn chiudi(&self, contento: bool);                        // contento = occhi ^ ^ (Torna indietro)
  }
  impl Ponte {
      pub fn guardiano_davanti(&self);                          // dal gancio: leggi → davanti → apri il velo
      pub fn velo_indietro(&self);  pub fn velo_comunque(&self);
      pub(crate) fn velo_chiudi_senza_scelta(&self);            // permesso bloccante, VELO_MASSIMO, Focus spento
      pub(crate) fn guardiano_da_focus(&self, acceso: bool);
      pub fn guardiano_config_cambiata(&self);                  // dalle Impostazioni (G3.5)
      #[cfg(test)] pub(crate) fn con_guardiano(&self, davanti: Rc<RefCell<Option<Finestra>>>) -> Rc<RefCell<Vec<String>>>;
  }
  ```
  Una sveglia singola (`scadenza`) abilita «Apri comunque» a fine respiro e chiude il velo a `VELO_MASSIMO`.

- [ ] **Step 1: test che falliscono** (finti: davanti, riduci, velo, effetti; registro delle chiamate)
  - `fermata_e_torna_indietro`: guardiano «sempre» acceso, YouTube davanti → finto velo `apri YouTube 5s`, conteggio fermate 1; `velo_indietro` → `riduci` della stessa finestra, `chiudi contento`, indietro 1.
  - `apri_comunque_dopo_il_respiro`: `velo_comunque` prima della sveglia → ignorato; dopo → `chiudi`, comunque 1, la stessa voce davanti per 5 min → nessun velo.
  - `permesso_chiude_il_velo`: velo aperto, arriva un bloccante → `chiudi` senza contare, pillola sul permesso.
  - `velo_non_si_apre_col_permesso`: bloccante in attesa, YouTube davanti → nessun velo.
  - `dopo_il_permesso_si_ferma_di_nuovo`: permesso risolto con YouTube ancora davanti → il ponte richiama `guardiano_davanti()` e apre il velo (spec §8.1: «si aspetta che sia risolto»); la stessa finestra che torna davanti più tardi → velo di nuovo.
  - `mai_due_veli`: velo aperto, Reddit davanti → nessun secondo `apri`.
  - `velo_massimo_chiude`: nessuna scelta per 120 s → `chiudi` senza contare.
  - `blocca_del_focus_accende_e_spegne`: Lavoro avviato → `segui_titoli true` e velo per YouTube; Stop → `segui_titoli false`, velo aperto chiuso senza scelta, nessun velo dopo.
  - `focus_spento_spegne_il_guardiano` (D22): «sempre» acceso, Focus spento in MODULI → nessun velo.
  - `titoli_mai_salvati` (T10): dopo una fermata la configurazione serializzata non contiene il titolo né l'exe della finestra; solo i conteggi.
  - `conteggi_nella_pagina`: due fermate e un indietro → il dettaglio del Focus ha «Oggi: 2 fermate · 1 volta indietro»; fuori da Windows la riga non c'è.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare**: il gancio dei titoli segue `Guardiano::acceso()`; ogni conteggio salva `ConfigFocus.oggi` con la data locale; «Torna indietro» passa da `RiduciFinestra` (che ricontrolla D23). In produzione `MostraVelo` è un `VeloNullo` fino a G3.4.
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G3, Task 3») e commit** `feat(guardiano): il guardiano nel ponte e nel Focus (G3.3)`.

### Task G3.4: il velo vero

*(Si adatta alla scelta di Paolo se G3.0 si è fermato.)*

**Files:**
- Create: `crates/assistente/ui/velo.slint` (`export component Velo inherits Window`), `crates/assistente/src/sistema/velo.rs` (`VeloVero: MostraVelo`, solo Windows)
- Modify: `crates/assistente/ui/interfaccia.slint` (esporta `Velo`), `src/ponte/con_guardiano.rs` (via `VeloNullo`), `src/main.rs`
- Test: `test_ui.rs` (componente `Velo` senza finestra vera), `mod test` di `velo.rs` (parti pure)

**Interfaces:**
- Consumes: `MostraVelo` (G3.3), `finestre::RettangoloFisico`, `sistema::movimento::ridotto`, i token di `ui/tema.slint`, gli occhi di `faccia.slint`.
- Produces:
  ```rust
  // ui/velo.slint
  //   in property <string> nome; in property <int> respiro-ms; in property <bool> comunque-attivo; in property <bool> contento;
  //   in property <bool> movimento-ridotto; in property <bool> con-tastiera;
  //   callback indietro(); callback comunque();
  // sistema/velo.rs
  pub fn testi(nome: &str, secondi_rimasti: u32, permesso_min: u32) -> (String, String);   // titolo, «Apri comunque»
  pub fn rettangolo_del_monitor(finestra: isize) -> RettangoloFisico;   // MonitorFromWindow (D23)
  #[cfg(windows)] pub struct VeloVero { /* Option<Velo> creato in apri, distrutto in chiudi; Option<Sorvegliante> */ }
  pub const BLOCCO_MASSIMO: Duration = Duration::from_secs(10);   // D28
  pub fn bloccata(ultimo_battito_ms: u64, adesso_ms: u64) -> bool; // parte pura del sorvegliante
  pub struct Sorvegliante { /* thread «sorvegliante», battito: Arc<AtomicU64>, ferma: Arc<AtomicBool> */ }
  impl Sorvegliante { pub fn avvia(alla_fine: fn()) -> Sorvegliante; pub fn batti(&self); }   // Drop: ferma + join
  // il battito: uno slint::Timer da 1 s vivo solo a velo aperto
  ```
  Testi: titolo «Stai aprendo YouTube», sotto «Fai un respiro. Ti serve davvero adesso?», respiro «Inspira» / «Espira», pulsanti «Torna indietro» (primario, fuoco iniziale) e «Apri YouTube comunque · 4», poi «Apri YouTube comunque (5 min)». Narrator: il velo è `accessible-role: dialog` (o `groupbox` se Slint 1.18 non ha `dialog`) col titolo come nome.

- [ ] **Step 1: leggere la documentazione** e citarla in `velo.rs`: `SetWindowPos` (`HWND_TOPMOST`), `SetForegroundWindow` (condizioni del blocco del primo piano), `GetForegroundWindow`, `MonitorFromWindow`/`GetMonitorInfoW`, `WS_EX_TOOLWINDOW` (niente pulsante nella barra).
- [ ] **Step 2: test che falliscono**
  - `velo::test::testi_del_velo`: `testi("YouTube", 4, 5)` → («Stai aprendo YouTube», «Apri YouTube comunque · 4»); a 0 → «Apri YouTube comunque (5 min)»; un nome di 60 caratteri si accorcia a 40 con «…».
  - `test_ui::velo_fuoco_su_indietro`: il `Velo` creato ha il fuoco su «Torna indietro»; Invio ed Esc → `indietro`; Invio su «Apri comunque» non attivo → nulla.
  - `test_ui::comunque_solo_a_respiro_finito`: con `comunque-attivo: false` il clic su «Apri comunque» non chiama `comunque`; con `true` sì.
  - `test_ui::respiro_fermo_col_movimento_ridotto`: `movimento-ridotto: true` → il cerchio non ha animazione e la parola passa a «Espira» a metà di `respiro-ms`.
  - `test_ui::velo_per_narrator`: ruolo e nome del velo, «Apri YouTube comunque · 4» letto come pulsante non attivo.
  - `velo::test::sorvegliante_decide`: `bloccata(0, 9_999)` falso, `bloccata(0, 10_000)` vero.
  - `velo::test::sorvegliante_chiama_alla_fine`: `Sorvegliante::avvia(finto)` senza battiti → `finto` chiamato una volta entro 11 s (con `BLOCCO_MASSIMO` ridotto nei test); con `batti()` ogni 100 ms → mai; il `Drop` chiude il thread entro 500 ms.
- [ ] **Step 3: vederli fallire, poi implementare**: `VeloVero::apri` crea `Velo` sul monitor della finestra, a tutto schermo, `HWND_TOPMOST`, `WS_EX_TOOLWINDOW`, prova `SetForegroundWindow` una volta e controlla di averlo (D17: `con-tastiera` falso altrimenti); `chiudi` mostra gli occhi contenti per 260 ms se `contento` e poi **distrugge** la finestra (nessuna finestra nascosta tenuta in memoria); nessun timer né thread a velo chiuso; il respiro anima solo il cerchio. In produzione `alla_fine` scrive la riga in `diagnosi.log` (senza titoli) e chiama `std::process::exit(1)`. Nessun test apre il velo vero né chiude il processo (vincolo a).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G3, Task 4») e commit** `feat(guardiano): il velo a schermo intero (G3.4)`.

### Task G3.5: Impostazioni › Focus

**Files:**
- Modify: `crates/assistente/ui/impostazioni.slint` (sezione 7 dopo Isola, D21), `crates/assistente/src/finestra_impostazioni.rs` (`SEZIONE_FOCUS`, cablaggio), `src/ponte/con_guardiano.rs` (`guardiano_config_cambiata`)
- Test: `test_ui.rs`; `mod test` di `finestra_impostazioni.rs`

**Interfaces:**
- Consumes: `ConfigGuardiano`, `parole`, `SITI`, `RESPIRI`, `PERMESSI_MIN` (G3.1); `guardiano_config_cambiata` (G3.3).
- Produces: `pub const SEZIONE_FOCUS: i32 = 7;` In Slint: `in property <bool> focus-acceso; in property <bool> guardiano-sempre; in property <[SitoUi]> siti; in property <string> parole; in property <string> parole-nota; in property <int> respiro; in property <int> permesso-min;` callback `cambia-guardiano-sempre(bool)`, `cambia-sito(string, bool)`, `cambia-parole(string)` (alla perdita del fuoco e a Invio), `cambia-respiro(int)`, `cambia-permesso(int)`.

- [ ] **Step 1: test che falliscono**
  - `test_ui::sezione_focus_su_windows`: la voce «Focus» è dopo «Isola»; contiene l'interruttore «Guardiano sempre acceso», nove caselle coi nomi della lista, il campo «Parole tue» con etichetta visibile, le scelte 3/5/10 s e 5/15/30 min; fuori da Windows la voce non c'è.
  - `test_ui::focus_spento_controlli_inattivi`: `focus-acceso: false` → «Il Focus è spento in Isola › Moduli» e i controlli non rispondono.
  - `test_ui::parole_troppe_dice_perche`: 25 parole → la nota «Valgono le prime 20 parole di almeno 2 lettere»; il valore salvato ha al più 300 caratteri.
  - `finestra_impostazioni::test::sezione_focus_si_apre`: `apri_alla_sezione(SEZIONE_FOCUS, …)` la trova.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare** la sezione con i componenti esistenti (`CardRiga`, `Interruttore`, `EtichettaGruppo`, campo di testo delle Impostazioni). Ogni cambio salva `ConfigGuardiano` e chiama `guardiano_config_cambiata` (un velo aperto resta col suo respiro; da «sempre» spento senza Focus il gancio dei titoli si toglie).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G3, Task 5») e commit** `feat(guardiano): Impostazioni › Focus (G3.5)`.

### Task G3.6: chiusura di G3

- [ ] **Step 1: revisione finale (Opus)** sul diff dall'ultimo commit di G2 a HEAD, contro la spec (§8, §9) e questo piano, **modello delle minacce compreso** (T1–T12: ogni riga ha il suo test o la sua nota); **una sola ondata** di correzione in commit separati; ri-revisione delle sole correzioni.
- [ ] **Step 2: misure a riposo** contro l'exe di `750b211` (vincolo b), metodo e soglie delle Global Constraints. Varianti:
  - partenza;
  - G3 col guardiano spento (**soglia**);
  - G3 col guardiano «sempre acceso» con tutti i siti spenti e la sola parola `zzprovaisola` (costo dei due ganci, dato a parte: nessun velo può aprirsi sul desktop di Paolo).
  Esiti nel CHANGELOG («G3, chiusura»).
- [ ] **Step 3: test finale**: sezione «G3 — guardiano» in `docs/superpowers/test-finale-isola.md`:
  - **Da provare**:
    - YouTube in Chrome/Edge da una finestra nuova **e** da una scheda nuova nel browser già davanti (D15);
    - Discord come app;
    - X;
    - una parola propria;
    - «Torna indietro» con Invio, con Esc e col clic;
    - «Apri comunque» dopo 3/5/10 s e la finestra lasciata stare per 5/15/30 min;
    - fuoco della tastiera sopra un browser appena aperto (D17, se non provato in G3.0);
    - un permesso di Claude col velo aperto;
    - due monitor;
    - Narrator sul velo;
    - movimento ridotto;
    - conteggi nella pagina;
    - Impostazioni › Focus;
  - **Da decidere**:
    - picco di RAM e CPU del velo di G3.0;
    - costo dei ganci del guardiano acceso;
  - **Decisioni prese a nome di Paolo**: D15–D24 e D28, più le decisioni dei task.
- [ ] **Step 4: commit** `docs(g3): chiusura della fetta guardiano`. Niente prova dal vivo, niente push.
