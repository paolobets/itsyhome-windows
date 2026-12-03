# Ridisegno F5 · servizi del guscio — piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** i tre servizi del guscio che mancano: la **ricerca** (Ctrl+K, «comincia a scrivere», risultati da moduli, oggetti e risposte, riga «Chiedi a HIRIS» inerte), la **Coda completa** (livelli a sinistra, raggruppamento, «vai» alla destinazione) e l'**azione delicata** (tieni premuto 4 s), usata per garage, cancelli e serrature della Casa.

**Architecture:** come in F4, le decisioni sono funzioni pure in Rust e Slint disegna: `src/ricerca.rs` (indice e risultati), `src/coda.rs` (righe, gruppi, conteggi dei livelli), `src/delicata.rs` (la guardia dei 4 s). Il ponte costruisce l'indice all'apertura della ricerca, ricalcola i risultati a ogni tasto e scrive i modelli solo se cambiano. In Slint arrivano un velo nuovo (`ui/guscio/ricerca.slint`), la Coda sull'impianto Elenco con la colonna dei filtri di Comandi e un componente `TieniPremuto` (`ui/guscio/tieni.slint`). La Casa guadagna i comandi di garage, cancelli e serrature, solo come azione delicata.

**Tech Stack:** Rust 2021, Slint `=1.18.1` (renderer Skia software), windows-sys (feature `Win32_UI_Input_KeyboardAndMouse`, già presente), casa-core (client Home Assistant).

**Spec:** `docs/superpowers/specs/2026-11-20-assistente-ridisegno-design.md` (§5.7 servizi del guscio, §5.9 tastiera e Narrator, §5.10 contratto, §6 «Restano», §7 sicurezza, §8 fette, §11 verifica, §13 esiti dello spike: §13.1 fuoco, §13.2 AltGr). Bozze: `.superpowers/ux/studio/bozze/screenshot/tc-cerca.png`, `tc-coda.png`; misure in `bozze/tc-isola.css` (ricerca 356–364, 133–142; Coda 266–283, 320–333, 173–176, 183–184, 405–407) e `bozze/tc-isola.js` (322–340). Studio: `.superpowers/ux/studio/11-spike.md` (Ctrl+K 85–95, fuoco del velo 52–53, regole 209–214, AltGr 245).

## Decisioni di Paolo (03/12/2026)

1. **Azione delicata in questa fetta: garage, cancelli e serrature.** Tieni premuto 4 s per aprire o chiudere garage e cancelli (`cover` con `device_class` `garage` o `gate`) e per chiudere o aprire le serrature (`lock`). **L'allarme resta in sola lettura** (il codice dentro isola è un tema di sicurezza a parte); tapparelle, tende e termostati restano come oggi.
2. **Risposte dei moduli nella ricerca con parole chiave**: ogni modulo dichiara poche parole; se la ricerca ne contiene una, compare una riga con la risposta pronta; Invio apre la pagina del modulo.

## Decisioni del coordinatore (da confermare a Paolo nel messaggio finale)

- **D1 · Dalla ricerca nessun comando diretto.** Invio su un dispositivo, una sessione o una risposta **apre la pagina** del modulo con quell'elemento scelto; solo il collegamento si lancia (come la sua card). Una scena o una luce non partono mai dalla ricerca (azioni rumorose). *Costo se sbagliata*: un ramo in `apri_risultato`.
- **D2 · La riga «Chiedi a HIRIS» non conta negli 8 risultati** ed è sempre l'ultima, anche senza risultati; con testo vuoto non c'è. *Costo*: una costante.
- **D3 · Le voci raggruppate si aprono sul posto**: più di 2 voci con lo stesso `raggruppa_come` diventano una riga («Notifiche di Casa: 3 avvisi»); Invio o clic la apre e mostra le sue voci sotto, un altro Invio la richiude. **Un permesso non si raggruppa mai** (va letto intero, §7). *Costo*: cambiare cosa fa il clic sulla riga raggruppata.
- **D4 · Tieni premuto anche da tastiera con Spazio** (tenuto giù 4 s; la ripetizione automatica non conta, il rilascio annulla); **mai con Invio** (§5.7). La guardia vera è in Rust: l'azione vale solo se Rust ha visto la pressione da almeno 4 s, sullo stesso elemento, senza rilasci in mezzo. *Costo*: togliere Spazio se Paolo non lo vuole.
- **D5 · Nessuna voce nuova «Garage aperto da 40 min»** (c'è nella bozza della Coda): vorrebbe una sorveglianza dello stato nel tempo, che oggi non esiste. Rimandata. *Costo*: una voce in più in una fetta futura.

## Global Constraints

- Lingua: tutto in italiano (codice, commenti, testi, commit). Commit con `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Compilare solo da PowerShell, con `$env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'` (implementatori) o `target\revisore` (revisori); suite in primo piano; **sorgenti solo con gli strumenti Edit/Write**, mai da PowerShell o da script. Rust 1.94 in locale e 1.100 in CI.
- Ricerca (§5.7): velo col fondo all'**82 %** (colore con alfa, token nuovo `Tema.velo`), campo alto **40** r 12 con bordo `Tema` ≥ 3:1, testo 15, icona 18; righe dei risultati alte **36**; intestazione di gruppo alta 24 in mono 11 maiuscolo (tracking .08em); **al più 8 risultati**, in quest'ordine: moduli, oggetti (dispositivi, collegamenti, sessioni), risposte; **Invio solo sulla riga scelta**; **«Chiedi a HIRIS: …» sempre ultima, con Ctrl+Invio**, luce bianca tenue; la riga HIRIS apre l'impianto Conversazione con «HIRIS non è ancora disponibile» (nessun dato, nessun processo).
- «Comincia a scrivere»: un carattere stampabile **senza modificatori**, fuori da campi e menu, **Spazio escluso**, apre la ricerca con quel carattere già scritto. **AltGr escluso leggendo lo stato vero di Alt** (`GetKeyState(VK_MENU)`, falso fuori da Windows) prima di scorciatoie e «comincia a scrivere» (§13.2). **Ctrl+K senza badare alle maiuscole; Ctrl+Maiusc+K vale come Ctrl+K.** Solo nel pannello: nessuna scorciatoia globale nuova.
- Fuoco (§13.1): ogni contenitore che fa sparire un bersaglio (velo, righe dei risultati, righe della Coda, gruppi) ha una regola esplicita in `changed` che sposta il fuoco sul più vicino; chiudere il velo (Esc, Invio, clic fuori, da Rust) riporta il fuoco su `tasti` o sul pulsante della ricerca se il velo era stato aperto da lì con la tastiera.
- Coda (§5.7, `tc-coda.png`): impianto Elenco; colonna dei filtri larga **172** a sinistra (stesso componente dei filtri di Casa), elenco a **188**; filtri «Tutte», separatore, «Aspetta te», «Guarda presto», «Quando vuoi», ciascuno col numero mono; righe alte **44** (riga 40 + 4); intestazioni di livello alte 24 nel filtro «Tutte»; ogni voce: segno + icona del modulo + titolo che decide + ≤ 2 pulsanti + **«vai»** alla destinazione (pulsante secondario con la freccia `Path`); le voci *informazione* vivono solo qui.
- Azione delicata (§5.7): **tieni premuto 4 s** con riempimento (bianco al 22 %, da sinistra, lineare 4000 ms), **mai con Invio**, annullata al rilascio, quando il puntatore esce, quando l'elemento cambia stato o sparisce, quando il pannello si chiude; col movimento ridotto il riempimento è un numero di secondi che scende («4», «3»…), non un'animazione. Nome per Narrator: «Tieni premuto 4 secondi: <verbo>».
- Regole M3 dei permessi **intoccabili**: nessun test dei permessi si cambia o si toglie (elenco in fondo al piano); «Nega» e «Consenti» neutri; «Consenti» solo col testo intero; guardia di 600 ms in Rust; Ctrl+Invio esatto; il comando **mai** nella notifica di Windows. **Un permesso non compare mai nei risultati della ricerca e non si raggruppa nella Coda.**
- Leggerezza (§3, §11): **nessun timer continuo** e nessuna animazione continua (resta il battito degli occhi); ammessi solo il timer **una tantum** del tieni premuto (parte alla pressione, si ferma al rilascio) e le animazioni durante una transizione; proprietà Slint scritte **solo quando cambiano**; indice della ricerca costruito **all'apertura del velo** e buttato alla chiusura; modelli della Coda riempiti solo a Coda aperta. Soglie a riposo: RAM privata ≤ partenza + 0,2 MB (oltre al thread di «Non disturbare», decisione di Paolo del 03/12), CPU ≤ 0,05 %; partenza = exe di `ceab748` rimisurata nello stesso giro a schermo sbloccato.
- Colori solo come token di `ui/tema.slint` (`ui_senza_colori_a_mano` resta); simboli SVG o `Path` (mai glifi Unicode, icone nuove da Lucide in `assets/icone/lucide/`); testo ≥ 12 px (mono maiuscolo ≥ 11 con tracking .07em); contrasto parola ≥ 4,5:1, segno e bordo ≥ 3:1; stato = colore + forma + parola; bersagli ≥ 32 px.
- Nomi per Narrator composti in Rust; pool di fuoco fisso (mai bersagli di fuoco dentro `if`/`for` che spariscono senza regola).
- **Mai l'Home Assistant vero** nei test, nelle misure e nelle foto (`finto_ha`, `ponte::test::{luce, interruttore, scena, sensore, serratura, menu}`); **mai provare garage, cancelli o serrature veri senza il sì di Paolo** (azioni rumorose).
- Prove desktop: input solo con `PostMessage`/UIA al **proprio** PID, istanza di prova con `ITSYHOME_ASSISTENTE_DIR` su una cartella finta; mai sull'isola vera di Paolo (`%LOCALAPPDATA%\isola-m3-prova`); nessun Invio se il primo piano non è la propria finestra; processi fermati per PID dopo aver controllato il percorso.
- Ogni task aggiorna `CHANGELOG.md` (Unreleased v3, «Ridisegno F5, Task N: …») nel proprio commit; `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` verdi; codice solo-Windows dietro `#[cfg(windows)]`, nessun codice morto su Linux/macOS.
- Ramo `v3-assistente`, BASE di F5 `ceab748`; `main` non si tocca; commit locali sì, push/tag/merge no.

## Review Focus

1. **AltGr su tastiera italiana**: AltGr+è («[») e AltGr+E («€») non aprono la ricerca e non scrivono nulla; Ctrl+K con Bloc Maiusc acceso apre la ricerca. → test in Task 2 (`altgr_non_apre_la_ricerca`, `ctrl_k_con_bloc_maiusc`).
2. **Scrivere con un menu o un permesso aperti**: con il menu «⋯» aperto o col permesso aperto nella Coda, una lettera non apre la ricerca; Esc chiude prima il livello più interno. → test in Task 2 (`lettera_col_menu_aperto_non_cerca`, `lettera_col_permesso_aperto_non_cerca`).
3. **Il risultato scelto sparisce mentre scrivi** (la sessione finisce, una luce esce dal menu di HA): la scelta passa al risultato più vicino, Invio non apre mai una riga diversa da quella evidenziata. → test in Task 1 (`scelta_segue_l_id_non_l_indice`) e Task 3 (`risultato_che_sparisce_sposta_la_scelta`).
4. **Tieni premuto interrotto**: rilascio a 3,9 s, puntatore che esce, stato del garage che cambia da HA, pannello che si chiude: nessuna azione. Due pressioni brevi di fila non sommano il tempo. → test in Task 6 (`rilascio_prima_di_4_s_non_agisce`, `pressioni_brevi_non_si_sommano`, `cambio_di_stato_annulla`) e Task 7 (`garage_cambiato_durante_la_pressione`).
5. **Accenti, maiuscole e molti risultati**: «citta» trova «Città», «CUCINA» trova «Luce cucina», 40 luci che corrispondono danno 8 righe più HIRIS, testo vuoto mostra solo i moduli. → test in Task 1 (`senza_accenti_ne_maiuscole`, `al_piu_otto_piu_hiris`, `testo_vuoto_solo_moduli`).

---

### Task 1: la ricerca come funzione pura

**Files:**
- Create: `crates/assistente/src/ricerca.rs` (con `mod test`)
- Modify: `crates/assistente/src/main.rs` (`mod ricerca;`), `crates/assistente/src/moduli/{pc,casa,agenti}.rs` (parole chiave e risposte)

**Interfaces:**
- Consumes: `moduli::MODULI` / `Identita` (`src/moduli/mod.rs:103-116`).
- Produces:
  ```rust
  pub const MASSIMO_RISULTATI: usize = 8;

  #[derive(Debug, Clone, PartialEq)]
  pub enum Destinazione {
      Modulo(&'static str),                                         // apre la pagina
      Dispositivo { filtro: String, entity_id: String },            // Casa: area_id o FILTRO_ALTRO
      Collegamento(String),                                         // si lancia
      Sessione(String),                                             // id della sessione
      Hiris,                                                        // impianto Conversazione inerte
  }

  #[derive(Debug, Clone, PartialEq)]
  pub enum Genere { Modulo, Oggetto, Risposta, Hiris }

  #[derive(Debug, Clone, PartialEq)]
  pub struct Voce { pub id: String, pub genere: Genere, pub modulo: &'static str, pub titolo: String,
                    pub sotto: String, pub parole: Vec<String>, pub destinazione: Destinazione }

  #[derive(Debug, Clone, PartialEq)]
  pub struct Risposta { pub modulo: &'static str, pub parole: &'static [&'static str], pub testo: String }

  #[derive(Debug, Default)]
  pub struct Indice { voci: Vec<Voce> }   // moduli + oggetti, nell'ordine dei moduli

  impl Indice {
      pub fn new(voci: Vec<Voce>, risposte: Vec<Risposta>) -> Self;
      pub fn cerca(&self, testo: &str) -> Vec<Voce>;   // ≤ 8 + la riga Hiris in fondo se testo non vuoto
  }
  pub fn normalizza(s: &str) -> String;                // minuscole, senza accenti (à è é ì ò ù ç…)
  pub fn scelta_dopo(prima: Option<&str>, risultati: &[Voce]) -> usize; // indice della scelta per id
  ```
  Risposte per modulo (`pub fn risposte(...) -> Vec<ricerca::Risposta>` in ciascun modulo, dai dati che il modulo ha già; nessuna lettura nuova): **PC** «batteria» → «Batteria 80 %», «disco» → «Disco 120 GB liberi», «memoria» → «Memoria 62 %», «cpu»/«processore» → «CPU 12 %»; **Casa** «luci» → «N luci accese»; **Agenti** «limiti»/«limite» → il limite più alto col nome («Claude 7 giorni 61 %»), «spesa» → la spesa API se configurata. Dato assente = nessuna riga.

- [ ] **Step 1: scrivere i test che falliscono** (`ricerca::test`):
  - `testo_vuoto_solo_moduli`: indice con 4 moduli e 10 oggetti, `cerca("")` → i 4 moduli nell'ordine dei moduli, nessuna riga Hiris.
  - `ordine_moduli_oggetti_risposte`: «casa» con il modulo Casa, la luce «Casa sull'albero» e una risposta con parola «casa» → generi `[Modulo, Oggetto, Risposta, Hiris]`.
  - `senza_accenti_ne_maiuscole`: «citta» trova «Città»; «CUCINA» trova «Luce cucina»; ogni parola del testo deve essere l'inizio di una parola di `titolo` o `sotto` (la stanza): «luce cu» trova «Luce cucina», «uce» no.
  - `al_piu_otto_piu_hiris`: 40 luci «Luce 1…40», `cerca("luce")` → 8 oggetti + Hiris (9 righe), l'ultima `Genere::Hiris` con titolo `Chiedi a HIRIS: «luce»`.
  - `risposta_solo_con_la_parola`: risposta PC con parole `["batteria"]` → presente per «batt», assente per «disco».
  - `scelta_segue_l_id_non_l_indice` (Review Focus 3): scelta su `id = "b"` in `[a, b, c]`; nuovi risultati `[a, c]` → `scelta_dopo(Some("b"), …) == 1` (il più vicino, cioè `c`); `[c, b]` → 1; nessun risultato tranne Hiris → 0.
  - Per ciascun modulo, `risposte_<modulo>_dai_dati`: dati finti → testi esatti sopra; dato assente → vettore senza quella risposta.
- [ ] **Step 2: eseguire** `cargo test -p assistente ricerca::` → FAIL (modulo inesistente).
- [ ] **Step 3: implementare** `ricerca.rs` e le tre `risposte`; a parità di genere l'ordine è quello di inserimento (moduli nell'ordine dell'utente, oggetti nell'ordine del modulo); le risposte non contano doppio se un modulo ne ha due che corrispondono (entrambe, dentro gli 8).
- [ ] **Step 4: eseguire** `cargo test -p assistente ricerca::` e i test dei moduli → PASS; poi suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): ricerca, indice e risultati come funzione pura`

### Task 2: il velo della ricerca e i tasti

**Files:**
- Create: `crates/assistente/ui/guscio/ricerca.slint` (`VeloRicerca`, `RigaRisultato`), `crates/assistente/src/sistema/tastiera.rs` (`alt_premuto()`)
- Modify: `crates/assistente/ui/pannello.slint` (gestore `capture-key-pressed` 1422–1495, zona `ricerca`, istanza fissa del velo come ultimo figlio di `corpo` dopo `MenuScuro`), `ui/guscio/cornice.slint` (`PulsanteRicerca` 305–348: TouchArea, `accessible-label: "Cerca, Ctrl K"`), `ui/tema.slint` (`velo`), `ui/voci.slint` o file dei tipi (`RisultatoUi`), `src/pannello.rs` (collegamento del callback `alt-premuto`), `src/test_ui.rs`

**Interfaces:**
- Consumes: niente da Task 1 (il modello si riempie a mano nei test).
- Produces (Slint, usati dal Task 3):
  ```slint
  export struct RisultatoUi { id: string, genere: int /* 0 modulo 1 oggetto 2 risposta 3 hiris */,
                              icona: image, titolo: string, sotto: string, narratore: string }
  // in Pannello:
  in property <[RisultatoUi]> risultati;
  in-out property <int> risultato-scelto;
  in-out property <bool> ricerca-aperta;
  in-out property <string> testo-ricerca;
  callback cerca(string);                 // a ogni cambio del testo
  callback apri-risultato(string, bool);  // id, ctrl (true solo per Ctrl+Invio sulla riga Hiris)
  callback ricerca-chiusa();
  pure callback alt-premuto() -> bool;    // da Rust: sistema::tastiera::alt_premuto()
  public function apri-ricerca(iniziale: string, tastiera: bool);
  public function chiudi-ricerca();
  ```
  `sistema::tastiera::alt_premuto() -> bool`: `GetKeyState(VK_MENU) < 0` su Windows, `false` altrove.

- [ ] **Step 1: test che falliscono** (`test_ui.rs`, backend di prova, tasti con `con_modificatori`):
  - `ctrl_k_apre_la_ricerca`, `ctrl_maiusc_k_apre_la_ricerca`, `ctrl_k_con_bloc_maiusc` (testo «K»): `ricerca-aperta` vero, fuoco nel campo.
  - `altgr_non_apre_la_ricerca` (Review Focus 1): Ctrl+Alt+K e `Key::AltGr`+«è» con `alt-premuto` che restituisce vero → velo chiuso, `testo-ricerca` vuoto.
  - `comincia_a_scrivere`: «l» con fuoco su una carta → velo aperto, `testo-ricerca == "l"`, `cerca("l")` chiamato una volta; Spazio non apre; «l» con Ctrl non apre.
  - `lettera_col_menu_aperto_non_cerca`, `lettera_col_permesso_aperto_non_cerca` (Review Focus 2).
  - `frecce_scelgono_invio_apre_la_scelta`: 3 risultati, ↓ ↓ Invio → `apri-risultato("<id del terzo>", false)`; Invio senza risultati → nulla.
  - `ctrl_invio_solo_hiris`: Ctrl+Invio con la scelta su un oggetto → `apri-risultato(<id riga hiris>, true)`; la riga Hiris si sceglie anche con le frecce e Invio.
  - `esc_chiude_e_riporta_il_fuoco`: aperto da tastiera col pulsante «Ctrl K» → Esc → fuoco sul pulsante della ricerca; aperto scrivendo → Esc → fuoco su `tasti`; `ricerca-chiusa` chiamato.
  - `velo_geometria`: velo dentro il pannello 800 × 340, campo alto 40, righe alte 36, nessuna riga sotto la barra bassa; testo dei risultati in ellissi a 100 % e 175 %.
  - `velo_fondo_all_82`: il token `Tema.velo` ha alfa 0,82 (± 0,01).
- [ ] **Step 2: eseguire** i test nuovi → FAIL.
- [ ] **Step 3: implementare.** Nel gestore dei tasti, nell'ordine: ramo del menu aperto (invariato) → ramo della ricerca aperta (Esc chiude, ↑/↓ scelgono, Invio/Ctrl+Invio aprono, il resto va al campo) → Ctrl+K (prima del `reject` di riga 1474, solo se `!alt-premuto()`) → «comincia a scrivere» (testo di un carattere stampabile, nessun modificatore, `!alt-premuto()`, nessun permesso aperto, zona diversa da `menu`) → resto invariato. Il velo segue `tc-cerca.png` e le misure CSS citate nella spec del piano; la riga Hiris ha la luce bianca tenue (componente `Luce` di F1 col colore bianco). Il velo è un'istanza fissa, nascosta con `visible`; i bersagli delle righe sono un pool fisso di 9 righe che seguono un indice.
- [ ] **Step 4: eseguire** i test → PASS; i test dei permessi invariati verdi; suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): velo della ricerca, Ctrl+K e «comincia a scrivere»`

### Task 3: il ponte cerca e apre i risultati

**Files:**
- Modify: `crates/assistente/src/ponte.rs` (indice all'apertura, `cerca`, `apri_risultato`), `src/ponte/con_pagine.rs` (`chiedi_card`), `src/ponte/con_claude.rs` (`chiedi_sessione`), `ui/pannello.slint` (vista `hiris`), `ui/impianti/conversazione.slint` (nuovo, solo lo stato vuoto), `src/test_ui.rs`, test del ponte

**Interfaces:**
- Consumes: Task 1 (`ricerca::{Indice, Voce, Destinazione, scelta_dopo}`, `risposte` dei moduli), Task 2 (callback e proprietà Slint).
- Produces:
  ```rust
  impl Ponte {
      fn indice_ricerca(&self) -> ricerca::Indice;            // moduli attivi + dispositivi visibili (stanze e preferiti del menu, niente catalogo nascosto)
                                                              // + collegamenti + sessioni (mai i permessi) + risposte
      pub fn cerca(&self, testo: &str);                       // scrive `risultati` e `risultato-scelto` solo se cambiano
      pub fn apri_risultato(&self, id: &str, ctrl: bool);
      pub fn chiedi_card(&self, filtro: &str, entity_id: &str); // Casa: filtro + card a fuoco alla prima scrittura
      pub fn chiedi_sessione(&self, id: &str);                  // Agenti: riga scelta alla prima scrittura
  }
  ```
  Destinazioni (D1): `Modulo` → la pagina; `Dispositivo` → Casa col filtro della stanza (o `FILTRO_ALTRO`) e la card a fuoco; `Collegamento` → `lancia_collegamento` (chiude il pannello come la card); `Sessione` → Agenti con la riga scelta; `Hiris` → vista `hiris` (impianto Conversazione: titolo «HIRIS», stato vuoto «HIRIS non è ancora disponibile», pulsante «Torna alla Panoramica»). Ogni apertura chiude il velo.

- [ ] **Step 1: test che falliscono:**
  - `indice_senza_permessi_ne_nascosti`: ponte di prova con un permesso in attesa, una luce nascosta nel catalogo e una visibile → l'indice ha la visibile e la sessione, non il permesso né la nascosta.
  - `cerca_scrive_solo_se_cambia`: due `cerca("lu")` di fila → il modello è scritto una volta (contatore delle scritture come nei test di F4).
  - `invio_su_dispositivo_apre_casa_sulla_card`: luce «Luce cucina» nella stanza `cucina` → `apri_risultato` → vista `casa`, filtro `cucina`, card a fuoco = quella luce, **nessun comando** mandato al finto HA.
  - `invio_su_scena_non_la_attiva` (D1): stessa cosa per una scena → nessuna chiamata a `turn_on`.
  - `invio_su_sessione_apre_agenti_sulla_riga`, `invio_su_collegamento_lo_lancia` (contatore dei lanci +1), `invio_su_risposta_apre_il_modulo`.
  - `ctrl_invio_apre_hiris`: vista `hiris` con il testo «HIRIS non è ancora disponibile»; nessun processo avviato, nessun dato scritto.
  - `risultato_che_sparisce_sposta_la_scelta` (Review Focus 3): scelta sulla sessione «b», la sessione finisce, nuovo `cerca` con lo stesso testo → `risultato-scelto` sulla riga più vicina.
  - `indice_buttato_alla_chiusura`: dopo `ricerca-chiusa` l'indice non è più in memoria (`Option` vuota).
- [ ] **Step 2: eseguire** → FAIL.
- [ ] **Step 3: implementare** (indice in `RefCell<Option<Indice>>` costruito ad `apri-ricerca`, rimesso a `None` a `ricerca-chiusa` e alla chiusura del pannello).
- [ ] **Step 4: eseguire** → PASS; suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): la ricerca trova moduli, dispositivi, collegamenti, sessioni e risposte`

### Task 4: voci con destinazione e Coda come funzione pura

**Files:**
- Create: `crates/assistente/src/coda.rs` (con `mod test`)
- Modify: `crates/assistente/src/attenzione.rs` (`Voce`: `destinazione`, `raggruppa_come`), chi crea voci (`attenzione.rs`, `claude.rs`, `sistema/batterie_bt.rs`, `sistema/scorciatoie.rs`, `ponte/con_claude.rs`, `ponte/con_claude/collegamento.rs`), `src/ponte.rs` (la closure `pagina(fonte)` di `apertura_dalla_pillola` usa `voce.destinazione`)

**Interfaces:**
- Consumes: `attenzione::{Voce, Livello, Fonte, Attese}`.
- Produces:
  ```rust
  // attenzione.rs
  pub struct Voce { /* campi di oggi */ pub destinazione: &'static str /* vista: "agenti" | "casa" | "pc" | "coda" … */,
                    pub raggruppa_come: Option<String> }
  // coda.rs
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum FiltroCoda { Tutte, Livello(Livello) }

  #[derive(Debug, Clone, PartialEq)]
  pub enum RigaCoda {
      Intestazione(Livello),                                    // solo col filtro Tutte
      Voce { id: String },
      Gruppo { chiave: String, livello: Livello, modulo: &'static str, quante: usize, aperto: bool },
  }
  pub fn righe(attese: &Attese, filtro: FiltroCoda, aperti: &HashSet<String>) -> Vec<RigaCoda>;
  pub fn conteggi(attese: &Attese) -> [usize; 4];               // Tutte, Aspetta te, Guarda presto, Quando vuoi
  pub fn titolo_gruppo(modulo_nome: &str, quante: usize) -> String; // «Notifiche di Casa: 3 avvisi»
  ```
  Valori di `raggruppa_come` oggi: `casa.notifica` per le notifiche di HA, `pc.bt` per le batterie Bluetooth, `sistema.scorciatoia` per le scorciatoie; tutte le altre `None`. `destinazione`: Casa → `"casa"`, PC → `"pc"`, Claude → `"agenti"`, Prova → `"coda"`.

- [ ] **Step 1: test che falliscono** (`coda::test`):
  - `tutte_con_intestazioni_per_livello`: 1 bloccante, 2 attenzioni, 1 informazione → `[Intestazione(Bloccante), Voce, Intestazione(Attenzione), Voce, Voce, Intestazione(Informazione), Voce]` nell'ordine di `Attese::ordinate`.
  - `filtro_di_livello_senza_intestazioni`.
  - `tre_uguali_diventano_un_gruppo` / `due_uguali_restano_due`: 3 notifiche di Casa → un `Gruppo { quante: 3, aperto: false }` al posto della più recente; con 2 → due `Voce`.
  - `gruppo_aperto_mostra_le_voci`: chiave in `aperti` → `Gruppo { aperto: true }` seguito dalle sue 3 voci.
  - `permesso_mai_raggruppato` (D3): 3 permessi con `raggruppa_come` forzato → 3 `Voce`.
  - `conteggi_per_livello`.
  - `destinazione_dalle_voci`: per ogni costruttore di voce di oggi, la destinazione e la chiave attese (tabella sopra).
  - Il test di F4 `clic_sulla_pillola_apre_il_modulo_mostrato` e `dalla_pillola_alla_destinazione` restano **invariati** e verdi.
- [ ] **Step 2: eseguire** → FAIL.
- [ ] **Step 3: implementare.**
- [ ] **Step 4: eseguire** → PASS; suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): voci con destinazione e Coda come funzione pura`

### Task 5: la Coda completa

**Files:**
- Modify: `crates/assistente/ui/impianti/elenco.slint` (`ImpiantoElenco` con colonna dei filtri facoltativa, righe 44, intestazioni, riga di gruppo, pulsante «vai»), `ui/impianti/comandi.slint` (`FiltroComandi`: proprietà `livello: LivelloUi` che, se diversa da `nessuno`, disegna `SegnoLivello` al posto dell'icona della stanza), `ui/pannello.slint` (vista `coda`), `src/ponte.rs` (`attese_cambiate` usa `coda::righe`), `src/test_ui.rs`

**Interfaces:**
- Consumes: Task 4 (`coda::{righe, conteggi, titolo_gruppo, FiltroCoda, RigaCoda}`).
- Produces (Slint):
  ```slint
  export struct RigaCodaUi { genere: int /* 0 intestazione 1 voce 2 gruppo */, voce: VoceAttesaUi,
                             titolo: string, quante: int, aperto: bool, destinazione: string, narratore: string }
  in property <[RigaCodaUi]> righe-coda;
  in property <[FiltroUi]> filtri-coda;
  in-out property <int> filtro-coda;
  callback scegli-filtro-coda(int);
  callback apri-gruppo(string);           // apre o chiude
  callback vai-voce(string);              // id della voce → la sua destinazione
  ```

- [ ] **Step 1: test che falliscono** (backend di prova):
  - `coda_filtri_a_sinistra`: filtri a x 0 larghi 172, elenco a x 188; «Tutte» col totale, poi separatore e i tre livelli col numero; segni dei livelli al posto delle icone.
  - `coda_righe_44_e_intestazioni_24`.
  - `vai_porta_alla_destinazione`: «vai» su una voce della batteria → vista `pc`.
  - `gruppo_si_apre_e_si_chiude`: Invio sul gruppo → `apri-gruppo(chiave)`; il fuoco resta sul gruppo.
  - `voce_che_sparisce_passa_il_fuoco` (§13.1): fuoco sulla seconda riga, la riga sparisce → fuoco sulla riga che ne prende il posto (o sulla precedente se era l'ultima), mai perso.
  - `tab_nella_coda`: filtri → righe (riga → suoi pulsanti → «vai») → barra.
  - **Tutti i test dei permessi della Coda** (elenco in fondo) verdi e invariati: la riga col permesso resta «Apri» e apre il `Permesso` fisso.
- [ ] **Step 2: eseguire** → FAIL.
- [ ] **Step 3: implementare** seguendo `tc-coda.png`; la colonna dei filtri riusa `FiltroComandi` e `GeometriaComandi`; nome per Narrator della riga di gruppo «Notifiche di Casa, 3 avvisi, raggruppate, premi Invio per aprirle».
- [ ] **Step 4: eseguire** → PASS; foto a 100 % e 175 % in `task-5-foto\` confrontate con `tc-coda.png`; suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): Coda completa con livelli, gruppi e «vai»`

### Task 6: tieni premuto (componente e guardia)

**Files:**
- Create: `crates/assistente/src/delicata.rs` (con `mod test`), `crates/assistente/ui/guscio/tieni.slint` (`TieniPremuto`)
- Modify: `crates/assistente/src/moduli/mod.rs` (`Azione.delicata: bool`), `ui/guscio/carta.slint` (azione delicata della carta), `ui/impianti/elenco.slint` (pulsante delicato di una voce non-permesso), `src/ponte.rs` (callback), `src/test_ui.rs`

**Interfaces:**
- Produces:
  ```rust
  pub const TIENI_PER: Duration = Duration::from_secs(4);
  #[derive(Debug, Default)]
  pub struct Delicata { premuto: Option<(String, Instant)> }
  impl Delicata {
      pub fn premi(&mut self, id: &str, ora: Instant);          // una nuova pressione riparte da zero
      pub fn rilascia(&mut self);
      pub fn annulla_se(&mut self, id: &str);                   // l'elemento è cambiato o sparito
      pub fn conferma(&mut self, id: &str, ora: Instant) -> bool; // vero solo se premuto lo stesso id da ≥ 4 s; poi azzera
  }
  ```
  ```slint
  export component TieniPremuto {  // larghezza dal genitore, alto 32 o 40
      in property <string> verbo;  in property <bool> ridotto;  in property <bool> attivo: true;
      callback premuto(); callback rilasciato(); callback completato();
      // riempimento bianco al 22 % da sinistra, `animate width` 4000 ms lineare solo mentre è premuto;
      // Timer una tantum `interval: 4s; running: premendo` → completato(); Spazio giù/su come il puntatore,
      // ripetizione automatica ignorata; Invio ignorato; col movimento ridotto il testo «4», «3», «2», «1».
  }
  ```
  `completato()` chiama Rust, che esegue solo se `Delicata::conferma` è vero.

- [ ] **Step 1: test che falliscono:**
  - `delicata::test`: `rilascio_prima_di_4_s_non_agisce` (premi a `t`, rilascia a `t+3,9s`, conferma a `t+4s` → falso), `quattro_secondi_agisce` (vero a `t+4s`, poi falso: una sola volta), `pressioni_brevi_non_si_sommano` (2 s + 2 s → falso), `altro_id_non_conferma`, `cambio_di_stato_annulla` (`annulla_se` a metà → falso).
  - `test_ui`: `tieni_premuto_riempie_e_completa` (backend di prova: pressione, `update_timers_and_animations` dopo 4 s → `completato` una volta), `rilascio_ferma_il_riempimento`, `invio_non_tiene_premuto`, `spazio_tenuto_completa`, `movimento_ridotto_conta_i_secondi`, `nome_per_narrator_del_tieni_premuto` («Tieni premuto 4 secondi: Chiudi»), `uscita_del_puntatore_annulla`.
  - `carta_con_azione_delicata`: modulo di prova con `Azione { delicata: true }` → la carta mostra `TieniPremuto` al posto del bottone tondo; senza `delicata` il bottone tondo di oggi.
  - `pannello_chiuso_annulla`: pressione in corso, `aperto` a falso → `rilasciato` e nessun `completato`.
- [ ] **Step 2: eseguire** → FAIL.
- [ ] **Step 3: implementare.**
- [ ] **Step 4: eseguire** → PASS; misura veloce: a riposo il componente non disegna fotogrammi; suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): tieni premuto 4 s per le azioni delicate`

### Task 7: garage, cancelli e serrature nella Casa

**Files:**
- Modify: `crates/casa-core/src/types.rs` e `ha/mapper.rs` (se `Cover` non porta `device_class`, aggiungerlo letto da `attributes.device_class`), `crates/assistente/src/ponte.rs` (`comando_per`, `preferito`, `voce_toccabile`), `src/moduli/pagina_casa.rs` (tipo di card `Delicata` con verbo dallo stato), `ui/impianti/comandi.slint` (card delicata = `TieniPremuto` grande quanto la card), `src/bin/finto_ha.rs` o il finto HA dei test (cover garage, cancello, serratura), `src/test_ui.rs`

**Interfaces:**
- Consumes: Task 6 (`Delicata`, `TieniPremuto`).
- Produces: `TipoCardUi::Delicata`; comandi `cover.open_cover` / `cover.close_cover` per `device_class` `garage` e `gate` (verbo «Apri» se chiuso, «Chiudi» se aperto; in movimento o non disponibile → card in lettura, niente tieni premuto); `lock.lock` / `lock.unlock` (verbo «Chiudi» se aperta, «Apri» se chiusa; «Bloccata»/non disponibile → lettura). Alarm, tapparelle (altre `device_class`), termostati: invariati in lettura.

- [ ] **Step 1: test che falliscono:**
  - `card_per_genere` (aggiornato **solo** nelle righe di serratura e cover garage, che diventano `Delicata`; le altre righe invariate) e `tapparella_resta_lettura`, `allarme_resta_lettura`.
  - `verbo_dallo_stato`: garage `closed` → «Apri», `open` → «Chiudi», `opening` → lettura «In apertura…»; serratura `unlocked` → «Chiudi», `locked` → «Apri», `jammed` → lettura «Bloccata».
  - `garage_si_chiude_dopo_4_s` (finto HA): pressione, 4 s, `completato` → una chiamata `cover.close_cover` con quell'`entity_id`; prima dei 4 s nessuna chiamata.
  - `garage_cambiato_durante_la_pressione` (Review Focus 4): durante la pressione lo stato passa da `open` a `closing` → `annulla_se`, nessuna chiamata.
  - `nessun_comando_da_invio`: Invio sulla card delicata → nessuna chiamata.
  - `nome_per_narrator_della_card_delicata`: «Garage, aperta, tieni premuto 4 secondi per chiudere».
- [ ] **Step 2: eseguire** → FAIL.
- [ ] **Step 3: implementare.**
- [ ] **Step 4: eseguire** → PASS; foto della pagina Casa con un garage e una serratura finti (100 % e 175 %) in `task-7-foto\`; suite + clippy.
- [ ] **Step 5: commit** `feat(assistente): garage, cancelli e serrature con tieni premuto`

### Task 8: misure, fotogrammi, foto e chiusura

**Files:**
- Modify: `CHANGELOG.md`, spec §8 («F5 fatta»), `docs/superpowers/plans/2026-11-20-assistente-ridisegno-f1-rimandati.md` («Dopo F5»)

- [ ] **Step 1: verifiche**: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo build --release -p assistente`. Expected: verdi.
- [ ] **Step 2: misure a schermo sbloccato** (controllo dello sblocco prima e dopo ogni scenario; script nella cartella di lavoro): partenza = exe di `ceab748` nello stesso giro, almeno 4 corse per exe, `--umore calm`; riposo RAM ≤ partenza + 0,2 MB e CPU ≤ 0,05 %; ricerca aperta con 40 oggetti e 10 tasti al secondo per 10 s: CPU media e picco annotati, RAM dopo la chiusura del velo ≤ riposo + 0,2 MB entro 2 s. In più: provare ad attribuire il circa +1 MB in attività rimasto da F4 (build usa e getta), solo misura.
- [ ] **Step 3: fotogrammi** (build usa e getta mai committata): velo fermo = solo battito; Coda ferma = solo battito; tieni premuto = fotogrammi solo durante la pressione.
- [ ] **Step 4: foto** della sola finestra di prova a 100 % e 175 %: ricerca (vuota, con risultati, con la riga HIRIS scelta, vista HIRIS), Coda (Tutte, un livello, gruppo aperto), card delicata a metà pressione; confrontate con `tc-cerca.png` e `tc-coda.png`; differenze nel CHANGELOG.
- [ ] **Step 5: commit locale** `docs: misure di chiusura del ridisegno F5`
- [ ] **Step 6 (coordinatore con Paolo): prova dal vivo** sull'isola di Paolo dopo che l'ha chiusa: Ctrl+K e «comincia a scrivere» su tastiera italiana (con AltGr), ricerca di una luce, una sessione e un collegamento, Ctrl+Invio su HIRIS, Coda con le notifiche vere di Casa, «vai»; **garage, cancello e serratura veri solo col suo sì**; Narrator sulla ricerca e sul tieni premuto; poi chiusura, push con il suo ok, CI sui 3 sistemi.

---

## Test dei permessi da non toccare (M3)

In `src/test_ui.rs`: `permesso_mostra_comando_e_cartella`, `permesso_senza_dati_mostra_il_dettaglio`, `permesso_lungo_su_una_riga_si_legge_tutto`, `permesso_che_cambia_posto_resta_aperto`, `decisioni_del_permesso_passano_dalla_guardia`, `permesso_inerte_per_600_ms`, `permesso_inerte_all_apertura`, `voce_inerte_per_600_ms`, `coda_righe_col_permesso_inerti`, `pulsanti_del_permesso_fuori_dai_bersagli_di_prima`, `consenti_disegnato_neutro_come_nega`, `visto_riparte_con_un_altro_permesso`, `permesso_fisso_fuori_dagli_if`, `coda_entra_su_nega`, `permesso_aperto_si_legge_intero`, `nega_non_si_sposta_quando_compare_consenti`, `consenti_non_nasce_sotto_apri`, `dalla_pillola_il_permesso_si_apre_intero`, `coda_nega_e_consenti_sono_neutri`, `voce_consenti_solo_con_ctrl_invio_esatto`, `voce_invio_su_consenti_non_concede`, `altre_in_attesa_lontano_dai_nega_della_coda`, `invio_non_consente_anche_col_fuoco_sul_pulsante`, `coda_consenti_solo_con_ctrl_invio_esatto`, `invio_da_solo_non_consente`, `agenti_permesso_nel_dettaglio`, `agenti_entra_su_nega`, `agenti_consenti_solo_con_ctrl_invio_esatto`, `agenti_invio_su_consenti_non_concede`, `agenti_dettaglio_che_diventa_permesso_riarma`, `dalla_pillola_il_permesso_nella_pagina_agenti`, `dalla_pillola_la_guardia_vale_una_volta`, `permesso_risolto_col_fuoco_sul_dettaglio`, `agenti_permesso_di_un_altro_non_si_mostra`, `agenti_nega_fermo_e_posto_di_consenti_vuoto`, `consenti_a_posto_fisso_col_testo_che_cambia`, `riga_col_permesso_non_taglia_la_cosa`, `agenti_permesso_sostituito_col_fuoco_su_nega`, `pillola_inerte_nei_primi_600_ms`. In `src/ponte/con_claude.rs`: `dalla_pillola_alla_destinazione`, `dal_permesso_della_pillola_la_riga_scelta`, `pillola_ignora_i_clic_nei_600_ms`, `azione_voce_ignorata_appena_dopo_il_cambio`, `pannello_che_si_apre_durante_la_guardia_conta_un_armamento` e il test che fissa `ARMAMENTO_CONSENTI` a 600 ms.
